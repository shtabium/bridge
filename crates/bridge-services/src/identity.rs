//! Public-client Keycloak SSO. Browser credentials and tokens never enter the renderer.
mod callback;
use crate::hosted::CoreClient;
use bridge_core::UiLanguage;
use bridge_platform::vault::{CredentialVault, Secret};
use openidconnect::{
    AuthenticationFlow, AuthorizationCode, ClientId, CsrfToken, HttpClientError, IssuerUrl, Nonce,
    OAuth2TokenResponse, PkceCodeChallenge, RedirectUrl, RefreshToken, RequestTokenError, Scope,
    core::{
        CoreClient as OidcClient, CoreErrorResponseType, CoreProviderMetadata, CoreResponseType,
    },
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use url::Url;

/// Public production issuer. This is intentionally a non-secret default so a
/// packaged Windows build can start from Explorer without injected env vars.
const DEFAULT_KEYCLOAK_ISSUER: &str = "https://auth.shtabium.com/realms/shtabium";
const DESKTOP_CLIENT_ID: &str = "shtabium-desktop";
const OFFLINE_ACCESS: &str = "offline_access";

struct Settings {
    issuer: Url,
    client_id: String,
    callback: Url,
    namespace: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    issuer: String,
    subject: String,
    customer_id: String,
    expires_at: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    offline: bool,
    #[serde(default, skip_serializing_if = "RefreshState::verified")]
    refresh_state: RefreshState,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum RefreshState {
    #[default]
    Verified,
    Exchanging,
    Validating,
}
impl RefreshState {
    fn verified(&self) -> bool {
        *self == Self::Verified
    }
}
impl Settings {
    fn configured() -> Result<Self, String> {
        let issuer = Url::parse(
            &std::env::var("SHTABIUM_KEYCLOAK_ISSUER")
                .unwrap_or_else(|_| DEFAULT_KEYCLOAK_ISSUER.into()),
        )
        .map_err(|_| "Invalid Keycloak issuer")?;
        validate_issuer(&issuer)?;
        let callback = Url::parse(
            &std::env::var("SHTABIUM_KEYCLOAK_CALLBACK")
                .unwrap_or_else(|_| "http://127.0.0.1:43127/callback".into()),
        )
        .map_err(|_| "Invalid registered callback")?;
        if callback.scheme() != "http"
            || callback.host_str() != Some("127.0.0.1")
            || callback.port().is_none_or(|port| port < 1024)
            || callback.path() != "/callback"
            || callback.query().is_some()
            || callback.fragment().is_some()
            || !callback.username().is_empty()
            || callback.password().is_some()
        {
            return Err("SSO requires an exact registered 127.0.0.1 callback on /callback".into());
        }
        let client_id = std::env::var("SHTABIUM_KEYCLOAK_CLIENT_ID")
            .unwrap_or_else(|_| DESKTOP_CLIENT_ID.into());
        if client_id.is_empty() || client_id.len() > 128 || client_id.chars().any(char::is_control)
        {
            return Err("Invalid public Keycloak client ID".into());
        }
        CoreClient::configured()?;
        let core = std::env::var("SHTABIUM_CORE_ORIGIN")
            .unwrap_or_else(|_| "https://api.shtabium.com".into());
        let hash =
            bridge_storage::securefs::hash(format!("{core}\n{issuer}\n{client_id}").as_bytes());
        Ok(Self {
            issuer,
            client_id,
            callback,
            namespace: format!("core-{}", &hash[..32]),
        })
    }
    fn key(&self, suffix: &str) -> String {
        format!("{}-{suffix}", self.namespace)
    }
    fn requests_offline_access(&self) -> bool {
        self.client_id == DESKTOP_CLIENT_ID
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn validate_issuer(issuer: &Url) -> Result<(), String> {
    let local = matches!(issuer.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if !(issuer.scheme() == "https" || issuer.scheme() == "http" && local)
        || !issuer.username().is_empty()
        || issuer.password().is_some()
        || issuer.query().is_some()
        || issuer.fragment().is_some()
        || issuer.host_str().is_none()
    {
        return Err(
            "Keycloak issuer requires HTTPS (loopback HTTP is allowed for local development)"
                .into(),
        );
    }
    Ok(())
}
fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| "SSO transport unavailable".into())
}
fn record(vault: &impl CredentialVault, settings: &Settings) -> Result<Session, String> {
    let value = vault
        .get(&settings.key("session"))
        .map_err(|_| "Sign in to Shtabium")?;
    let session: Session =
        serde_json::from_slice(value.expose()).map_err(|_| "Invalid stored Shtabium session")?;
    if session.issuer != settings.issuer.as_str() {
        return Err("Stored issuer differs from configured SSO".into());
    }
    Ok(session)
}
pub fn signed_in(vault: &impl CredentialVault) -> bool {
    let Ok(settings) = Settings::configured() else {
        return false;
    };
    let Ok(session) = record(vault, &settings) else {
        return false;
    };
    session_available(vault, &settings, &session)
}
fn session_available(vault: &impl CredentialVault, settings: &Settings, session: &Session) -> bool {
    (session.expires_at > now() && vault.get(&settings.key("access")).is_ok())
        || vault.get(&settings.key("refresh")).is_ok()
}
fn save_session(
    vault: &mut impl CredentialVault,
    settings: &Settings,
    session: &Session,
) -> Result<(), String> {
    let value = serde_json::to_vec(session).map_err(|_| "Session metadata unavailable")?;
    save_credential(vault, settings, "session", value)
}
fn save_credential(
    vault: &mut impl CredentialVault,
    settings: &Settings,
    suffix: &str,
    value: Vec<u8>,
) -> Result<(), String> {
    vault
        .put(
            &settings.key(suffix),
            Secret::new(value).map_err(|_| "Credential exceeds secure storage limits")?,
        )
        .map_err(|_| "Secure credential storage unavailable".into())
}
fn persist(
    vault: &mut impl CredentialVault,
    settings: &Settings,
    session: &Session,
    access: &str,
    refresh: Option<&str>,
    id_token: Option<&str>,
) -> Result<(), String> {
    // Publish the session record last. A failed/partial vault write cannot
    // advertise an authenticated account with mismatched credentials.
    vault
        .remove(&settings.key("session"))
        .map_err(|_| "Secure session storage unavailable")?;
    vault
        .put(
            &settings.key("access"),
            Secret::new(access.as_bytes().to_vec())
                .map_err(|_| "Access token exceeds secure storage limits")?,
        )
        .map_err(|_| "Secure credential storage unavailable")?;
    if let Some(refresh) = refresh {
        vault
            .put(
                &settings.key("refresh"),
                Secret::new(refresh.as_bytes().to_vec())
                    .map_err(|_| "Refresh token exceeds secure storage limits")?,
            )
            .map_err(|_| "Secure refresh storage unavailable")?;
    } else {
        vault
            .remove(&settings.key("refresh"))
            .map_err(|_| "Secure refresh storage unavailable")?;
    }
    if let Some(id_token) = id_token {
        vault
            .put(
                &settings.key("id-token"),
                Secret::new(id_token.as_bytes().to_vec())
                    .map_err(|_| "ID token exceeds secure storage limits")?,
            )
            .map_err(|_| "Secure ID token storage unavailable")?;
    }
    save_session(vault, settings, session)
}

pub async fn login(vault: &mut impl CredentialVault, language: &UiLanguage) -> Result<(), String> {
    authenticate(vault, None, language).await
}
pub async fn reauthenticate(
    vault: &mut impl CredentialVault,
    customer: &str,
    language: &UiLanguage,
) -> Result<(), String> {
    let settings = Settings::configured()?;
    let previous = record(vault, &settings)?;
    if previous.customer_id != customer {
        return Err("Account changed before reauthentication".into());
    }
    authenticate(vault, Some(previous), language).await
}
async fn authenticate(
    vault: &mut impl CredentialVault,
    previous: Option<Session>,
    language: &UiLanguage,
) -> Result<(), String> {
    let settings = Settings::configured()?;
    let http = http()?;
    let issuer = IssuerUrl::new(settings.issuer.to_string()).map_err(|_| "Invalid issuer")?;
    let metadata = CoreProviderMetadata::discover_async(issuer, &http)
        .await
        .map_err(|_| "Keycloak discovery unavailable")?;
    for endpoint in [
        metadata.authorization_endpoint().url(),
        metadata.jwks_uri().url(),
    ] {
        if endpoint.origin() != settings.issuer.origin() {
            return Err("Keycloak discovery changed service origin".into());
        }
    }
    if metadata
        .token_endpoint()
        .is_none_or(|endpoint| endpoint.url().origin() != settings.issuer.origin())
    {
        return Err("Keycloak token endpoint changed service origin".into());
    }
    let client = OidcClient::from_provider_metadata(
        metadata,
        ClientId::new(settings.client_id.clone()),
        None,
    )
    .set_redirect_uri(
        RedirectUrl::new(settings.callback.to_string()).map_err(|_| "Invalid callback")?,
    );
    let listener = TcpListener::bind((
        "127.0.0.1",
        settings.callback.port().ok_or("Callback port required")?,
    ))
    .await
    .map_err(|_| "The registered sign-in callback port is busy")?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let started_at = now();
    let mut request = client
        .authorize_url(
            AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("email".into()))
        .set_pkce_challenge(challenge);
    let offline = settings.requests_offline_access();
    if offline {
        request = request.add_scope(Scope::new(OFFLINE_ACCESS.into()));
    }
    let (mut authorize, state, nonce) = request.url();
    if previous.is_some() {
        authorize
            .query_pairs_mut()
            .append_pair("max_age", "0")
            .append_pair("prompt", "login");
    }
    open_browser(authorize.as_str())?;
    let (code, mut callback_stream) = tokio::time::timeout(
        Duration::from_secs(300),
        receive_callback(listener, &settings, &state, language),
    )
    .await
    .map_err(|_| "Browser sign-in timed out; start again")??;
    let result = async {
        let response = client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|_| "Token exchange unavailable")?
            .set_pkce_verifier(verifier)
            .request_async(&http)
            .await
            .map_err(|_| "Keycloak did not confirm sign-in; start again")?;
        if offline
            && !(response.refresh_token().is_some()
                && response.scopes().is_some_and(|scopes| {
                    scopes.iter().any(|scope| scope.as_str() == OFFLINE_ACCESS)
                }))
        {
            return Err("Keycloak did not grant a persistent Bridge session".into());
        }
        let id = response
            .extra_fields()
            .id_token()
            .ok_or("Keycloak did not return an identity token")?;
        let claims = id
            .claims(&client.id_token_verifier(), &nonce)
            .map_err(|_| "Keycloak identity validation failed")?;
        let subject = claims.subject().as_str().to_owned();
        let core = CoreClient::configured()?;
        if let Some(old) = &previous {
            validate_reauthentication(
                old,
                settings.issuer.as_str(),
                &subject,
                claims.auth_time().map(|v| v.timestamp()),
                started_at,
            )?;
        } else {
            core.register(response.access_token().secret()).await?;
        }
        let me = core.me(response.access_token().secret()).await?;
        if me.identity.issuer != settings.issuer.as_str()
            || me.identity.subject != subject
            || me.state != "active"
        {
            return Err("Core account does not match the signed-in identity".into());
        }
        if previous
            .as_ref()
            .is_some_and(|old| old.customer_id != me.id)
        {
            return Err("Reauthentication changed the customer; original session retained".into());
        }
        let session = Session {
            issuer: settings.issuer.to_string(),
            subject,
            customer_id: me.id,
            offline,
            refresh_state: RefreshState::Verified,
            expires_at: now()
                + response
                    .expires_in()
                    .unwrap_or(Duration::from_secs(300))
                    .as_secs()
                    .min(86400),
        };
        persist(
            vault,
            &settings,
            &session,
            response.access_token().secret(),
            response
                .refresh_token()
                .map(|token| token.secret().as_str()),
            Some(&id.to_string()),
        )
    }
    .await;
    // Never announce success or start the close timer before token validation,
    // Core account checks and secure session persistence have completed.
    send_callback_result(&mut callback_stream, result.is_ok(), language).await;
    result
}

fn validate_reauthentication(
    old: &Session,
    issuer: &str,
    subject: &str,
    auth_time: Option<i64>,
    started_at: u64,
) -> Result<(), String> {
    if old.issuer != issuer || old.subject != subject {
        return Err("Reauthentication must use the original Shtabium account".into());
    }
    let fresh = auth_time
        .and_then(|t| u64::try_from(t).ok())
        .is_some_and(|t| t.saturating_add(5) >= started_at && t <= now().saturating_add(5));
    if !fresh {
        return Err("Keycloak did not confirm fresh authentication".into());
    }
    Ok(())
}

pub async fn access_token(vault: &mut impl CredentialVault) -> Result<Secret, String> {
    let settings = Settings::configured()?;
    session_access_token(vault, &settings, CoreClient::configured).await
}

async fn session_access_token(
    vault: &mut impl CredentialVault,
    settings: &Settings,
    core: impl FnOnce() -> Result<CoreClient, String>,
) -> Result<Secret, String> {
    let mut session = record(vault, settings)?;
    if session.refresh_state == RefreshState::Exchanging {
        // Every writer holds the same account lock. Finding this marker on
        // entry means the previous process lost the rotation outcome.
        return invalidate_session(
            vault,
            settings,
            "Session refresh was interrupted; sign in again",
        );
    }
    if session.refresh_state == RefreshState::Validating && session.expires_at > now() {
        return validate_refreshed_session(vault, settings, &core()?, session).await;
    }
    if session.expires_at > now() + 30 {
        return vault
            .get(&settings.key("access"))
            .map_err(|_| "Sign in to Shtabium".into());
    }
    let refresh = match vault.get(&settings.key("refresh")) {
        Ok(refresh) => refresh,
        Err(bridge_platform::vault::VaultError::Missing) if session.expires_at > now() => {
            return vault
                .get(&settings.key("access"))
                .map_err(|_| "Sign in to Shtabium".into());
        }
        Err(_) => return Err("Sign in again to refresh this session".into()),
    };
    let refresh = std::str::from_utf8(refresh.expose()).map_err(|_| "Invalid stored session")?;
    let core = core()?;
    let http = http()?;
    let metadata = CoreProviderMetadata::discover_async(
        IssuerUrl::new(settings.issuer.to_string()).map_err(|_| "Invalid issuer")?,
        &http,
    )
    .await
    .map_err(|_| "Keycloak discovery unavailable")?;
    if metadata
        .token_endpoint()
        .is_none_or(|endpoint| endpoint.url().origin() != settings.issuer.origin())
    {
        return Err("Keycloak token endpoint changed service origin".into());
    }
    let client = OidcClient::from_provider_metadata(
        metadata,
        ClientId::new(settings.client_id.clone()),
        None,
    );
    let refresh_token = RefreshToken::new(refresh.to_owned());
    let request = client
        .exchange_refresh_token(&refresh_token)
        .map_err(|_| "Session refresh unavailable")?;
    let previous_state = session.refresh_state;
    session.refresh_state = RefreshState::Exchanging;
    save_session(vault, settings, &session)?;
    let response = match request.request_async(&http).await {
        Ok(response) => response,
        Err(RequestTokenError::Request(HttpClientError::Reqwest(error))) if error.is_connect() => {
            session.refresh_state = previous_state;
            save_session(vault, settings, &session)?;
            return Err("Cannot reach Keycloak to refresh this session".into());
        }
        Err(RequestTokenError::ServerResponse(error))
            if error.error() == &CoreErrorResponseType::InvalidGrant =>
        {
            return invalidate_session(vault, settings, "Shtabium session expired; sign in again");
        }
        Err(_) => {
            return invalidate_session(
                vault,
                settings,
                "Session refresh was not confirmed; sign in again",
            );
        }
    };
    // Store the successful rotation before the independent, retryable Core
    // identity read. A Core outage must not discard the new refresh token.
    if let Some(refresh) = response.refresh_token() {
        save_credential(
            vault,
            settings,
            "refresh",
            refresh.secret().as_bytes().to_vec(),
        )?;
    }
    save_credential(
        vault,
        settings,
        "access",
        response.access_token().secret().as_bytes().to_vec(),
    )?;
    session.expires_at = now()
        + response
            .expires_in()
            .unwrap_or(Duration::from_secs(300))
            .as_secs()
            .min(86400);
    session.refresh_state = RefreshState::Validating;
    save_session(vault, settings, &session)?;
    validate_refreshed_session(vault, settings, &core, session).await
}

async fn validate_refreshed_session(
    vault: &mut impl CredentialVault,
    settings: &Settings,
    core: &CoreClient,
    mut session: Session,
) -> Result<Secret, String> {
    let token = vault
        .get(&settings.key("access"))
        .map_err(|_| "Secure session unavailable")?;
    let value = std::str::from_utf8(token.expose()).map_err(|_| "Invalid stored session")?;
    let me: crate::hosted::CustomerView = match core
        .request_outcome(reqwest::Method::GET, "/v1/me", None, None, Some(value))
        .await
    {
        Ok(me) => me,
        Err(error) if matches!(error.status, Some(401 | 403)) => {
            return invalidate_session(vault, settings, &error.message);
        }
        Err(error) => return Err(error.message),
    };
    if me.id != session.customer_id
        || me.identity.issuer != session.issuer
        || me.identity.subject != session.subject
        || me.state != "active"
    {
        return invalidate_session(
            vault,
            settings,
            "Refreshed session does not match the original account",
        );
    }
    session.refresh_state = RefreshState::Verified;
    save_session(vault, settings, &session)?;
    Ok(token)
}

fn invalidate_session(
    vault: &mut impl CredentialVault,
    settings: &Settings,
    message: &str,
) -> Result<Secret, String> {
    vault
        .remove(&settings.key("session"))
        .map_err(|_| "Secure session storage unavailable")?;
    Err(message.into())
}
pub fn logout(vault: &mut impl CredentialVault) -> Result<(), String> {
    let settings = Settings::configured()?;
    crate::access::clear_credentials(vault, &settings.namespace)?;
    for suffix in ["session", "access", "refresh", "id-token"] {
        vault
            .remove(&settings.key(suffix))
            .map_err(|_| "Secure session cleanup failed")?;
    }
    Ok(())
}

pub struct PendingLogout {
    browser: Url,
    offline: Option<(Url, String, Secret)>,
}

impl PendingLogout {
    /// Remote work starts only after local credentials and Desktop admission
    /// have been cleared. Browser logout alone cannot revoke offline tokens.
    pub fn finish(self) -> Result<(), String> {
        let revocation = self.offline.map_or(Ok(()), |(url, client, token)| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Keycloak logout transport unavailable".to_string())?;
            runtime.block_on(revoke_offline(url, &client, &token))
        });
        let browser = open_browser(self.browser.as_str()).map_err(|error| {
            format!("Local session cleared, but browser SSO logout could not start: {error}")
        });
        revocation.and(browser)
    }
}

async fn revoke_offline(url: Url, client: &str, token: &Secret) -> Result<(), String> {
    let error = "Local session cleared, but Keycloak could not confirm revocation; end the session in Shtabium account settings";
    let token = std::str::from_utf8(token.expose()).map_err(|_| error)?;
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|_| error)?;
    let response = http
        .post(url)
        .form(&[
            ("client_id", client),
            ("token", token),
            ("token_type_hint", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|_| error)?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(error.into())
    }
}

/// Clears the local credentials and hands the scoped server/browser work to
/// the caller so it can release the Desktop state lock first.
pub fn begin_logout(vault: &mut impl CredentialVault) -> Result<PendingLogout, String> {
    let settings = Settings::configured()?;
    let offline = if record(vault, &settings).is_ok_and(|session| session.offline) {
        vault
            .get(&settings.key("refresh"))
            .ok()
            .map(|token| {
                let endpoint = realm_endpoint(&settings.issuer, "protocol/openid-connect/revoke")?;
                Ok::<_, String>((endpoint, settings.client_id.clone(), token))
            })
            .transpose()?
    } else {
        None
    };
    let id_token = vault
        .get(&settings.key("id-token"))
        .ok()
        .and_then(|value| String::from_utf8(value.expose().to_vec()).ok());
    let mut endpoint = realm_endpoint(&settings.issuer, "protocol/openid-connect/logout")?;
    {
        let mut query = endpoint.query_pairs_mut();
        if let Some(id_token) = id_token.as_deref() {
            query.append_pair("id_token_hint", id_token);
        }
        query.append_pair("client_id", &settings.client_id);
    }
    logout(vault)?;
    Ok(PendingLogout {
        browser: endpoint,
        offline,
    })
}

// URL::join treats an issuer without a trailing slash as a file and would
// replace the realm name. Realm endpoints are children of the complete issuer.
fn realm_endpoint(issuer: &Url, path: &str) -> Result<Url, String> {
    validate_issuer(issuer)?;
    let mut base = issuer.clone();
    base.set_path(&format!("{}/", issuer.path().trim_end_matches('/')));
    base.join(path)
        .map_err(|_| "Keycloak endpoint unavailable".into())
}

/// Other-device session termination is confirmed in Keycloak's account UI.
/// Opening it is not a claim that any session has already ended.
pub fn manage_sessions() -> Result<(), String> {
    let settings = Settings::configured()?;
    let mut endpoint = realm_endpoint(&settings.issuer, "account/")?;
    endpoint.set_fragment(Some("sessions"));
    open_browser(endpoint.as_str())
}

pub fn access_context(vault: &impl CredentialVault) -> Result<(String, String), String> {
    let settings = Settings::configured()?;
    let session = record(vault, &settings)?;
    Ok((settings.namespace, session.customer_id))
}

fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        let mut c = std::process::Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(url)
        .spawn()
        .map_err(|_| "Cannot open the system browser")?;
    Ok(())
}
async fn receive_callback(
    listener: TcpListener,
    settings: &Settings,
    state: &CsrfToken,
    language: &UiLanguage,
) -> Result<(String, TcpStream), String> {
    for _ in 0..32 {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|_| "Sign-in callback unavailable")?;
        let request = tokio::time::timeout(Duration::from_secs(5), async {
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 1024];
            while bytes.len() <= 8192 && !bytes.windows(4).any(|v| v == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).await?;
                if read == 0 {
                    break;
                }
                bytes.extend_from_slice(&chunk[..read]);
            }
            Ok::<_, std::io::Error>(bytes)
        })
        .await;
        let Ok(Ok(request)) = request else { continue };
        let result = callback_code(&request, &settings.callback, &settings.issuer, state);
        match result {
            Ok(code) => return Ok((code, stream)),
            Err(error) => {
                send_callback_result(&mut stream, false, language).await;
                if error == "Browser sign-in cancelled" {
                    return Err(error);
                }
            }
        }
    }
    Err("Sign-in callback validation failed; start again".into())
}
async fn send_callback_result(stream: &mut TcpStream, success: bool, language: &UiLanguage) {
    let body = callback::page(success, language);
    let status = if success { "200 OK" } else { "400 Bad Request" };
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    // A closed/slow tab cannot undo a confirmed account or stall the helper.
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        stream.write_all(reply.as_bytes()).await?;
        stream.shutdown().await
    })
    .await;
}

fn callback_code(
    request: &[u8],
    callback: &Url,
    issuer: &Url,
    state: &CsrfToken,
) -> Result<String, String> {
    if request.len() > 8192 {
        return Err("Invalid callback".into());
    }
    let request = std::str::from_utf8(request).map_err(|_| "Invalid callback")?;
    let mut lines = request.split("\r\n");
    let first = lines.next().ok_or("Invalid callback")?;
    let parts: Vec<_> = first.split(' ').collect();
    if parts.len() != 3
        || parts[0] != "GET"
        || !parts[1].starts_with("/callback?")
        || parts[2] != "HTTP/1.1"
    {
        return Err("Invalid callback".into());
    }
    let expected_host = format!("127.0.0.1:{}", callback.port().ok_or("Invalid callback")?);
    let hosts: Vec<_> = lines
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.eq_ignore_ascii_case("host"))
        .collect();
    if hosts.len() != 1 || hosts[0].1.trim() != expected_host {
        return Err("Invalid callback host".into());
    }
    let url = callback.join(parts[1]).map_err(|_| "Invalid callback")?;
    if url.path() != callback.path() || url.fragment().is_some() {
        return Err("Invalid callback path".into());
    }
    let pairs: Vec<_> = url.query_pairs().collect();
    let states: Vec<_> = pairs.iter().filter(|(key, _)| key == "state").collect();
    if states.len() != 1 || !CsrfToken::new(states[0].1.to_string()).eq(state) {
        return Err("Invalid callback state".into());
    }
    let issuers: Vec<_> = pairs.iter().filter(|(key, _)| key == "iss").collect();
    if issuers.len() > 1
        || issuers
            .first()
            .is_some_and(|(_, value)| value.as_ref() != issuer.as_str())
    {
        return Err("Invalid callback issuer".into());
    }
    if pairs.iter().any(|(key, _)| key == "error") {
        return Err("Browser sign-in cancelled".into());
    }
    let codes: Vec<_> = pairs.iter().filter(|(key, _)| key == "code").collect();
    if codes.len() != 1 || codes[0].1.is_empty() || codes[0].1.len() > 4096 {
        return Err("Invalid callback code".into());
    }
    Ok(codes[0].1.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bridge_platform::vault::InMemoryDeveloperVault;

    #[tokio::test]
    async fn a_core_outage_preserves_the_rotated_session_and_retries_only_identity_validation() {
        use axum::{
            Json, Router,
            http::{HeaderMap, StatusCode},
            routing::{get, post},
        };
        use serde_json::json;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let issuer = format!("{origin}/realms/test");
        let settings = Settings {
            issuer: Url::parse(&issuer).unwrap(),
            client_id: "desktop-test".into(),
            callback: Url::parse("http://127.0.0.1:43127/callback").unwrap(),
            namespace: "rotation-test".into(),
        };
        let discovery = json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"),
            "jwks_uri": format!("{issuer}/keys"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256"],
        });
        let exchanges = Arc::new(AtomicUsize::new(0));
        let token_calls = exchanges.clone();
        let identity_reads = Arc::new(AtomicUsize::new(0));
        let reads = identity_reads.clone();
        let app = Router::new()
            .route(
                "/realms/test/.well-known/openid-configuration",
                get(async move || Json(discovery)),
            )
            .route("/realms/test/keys", get(async || Json(json!({"keys": []}))))
            .route(
                "/realms/test/token",
                post(async move || {
                    if token_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        (
                            StatusCode::OK,
                            Json(json!({
                                "access_token": "current-access",
                                "refresh_token": "rotated-refresh",
                                "token_type": "Bearer",
                                "expires_in": 300,
                            })),
                        )
                    } else {
                        (
                            StatusCode::BAD_REQUEST,
                            Json(json!({"error": "invalid_grant"})),
                        )
                    }
                }),
            )
            .route(
                "/v1/me",
                get(async move |headers: HeaderMap| {
                    assert_eq!(headers["authorization"], "Bearer current-access");
                    if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                        (StatusCode::SERVICE_UNAVAILABLE, Json(json!({})))
                    } else {
                        (
                            StatusCode::OK,
                            Json(json!({
                                "id": "customer",
                                "state": "active",
                                "identity": {"issuer": issuer, "subject": "original"},
                            })),
                        )
                    }
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut vault = InMemoryDeveloperVault::default();
        let old = Session {
            issuer: settings.issuer.to_string(),
            subject: "original".into(),
            customer_id: "customer".into(),
            expires_at: now() - 1,
            offline: true,
            refresh_state: RefreshState::Verified,
        };
        persist(
            &mut vault,
            &settings,
            &old,
            "old-access",
            Some("old-refresh"),
            None,
        )
        .unwrap();
        let core = || CoreClient::new(&origin);
        assert!(
            session_access_token(&mut vault, &settings, core)
                .await
                .is_err()
        );
        let pending = record(&vault, &settings).unwrap();
        assert!(pending.refresh_state == RefreshState::Validating);
        assert!(pending.offline);
        assert!(session_available(&vault, &settings, &pending));
        assert_eq!(
            vault.get(&settings.key("refresh")).unwrap().expose(),
            b"rotated-refresh",
        );
        assert_eq!(
            session_access_token(&mut vault, &settings, core)
                .await
                .unwrap()
                .expose(),
            b"current-access",
        );
        assert_eq!(exchanges.load(Ordering::SeqCst), 1);
        assert_eq!(identity_reads.load(Ordering::SeqCst), 2);
        let mut verified = record(&vault, &settings).unwrap();
        assert!(verified.refresh_state.verified());
        verified.expires_at = now() - 1;
        save_session(&mut vault, &settings, &verified).unwrap();
        assert_eq!(
            session_access_token(&mut vault, &settings, core)
                .await
                .err()
                .as_deref(),
            Some("Shtabium session expired; sign in again")
        );
        assert!(record(&vault, &settings).is_err());
        server.abort();
    }

    #[tokio::test]
    async fn an_interrupted_rotation_is_visible_until_reconciled_and_never_reuses_its_token() {
        let settings = Settings {
            issuer: Url::parse("https://identity.example/realms/shtabium").unwrap(),
            client_id: "desktop-test".into(),
            callback: Url::parse("http://127.0.0.1:43127/callback").unwrap(),
            namespace: "rotation-test".into(),
        };
        let mut vault = InMemoryDeveloperVault::default();
        let session = Session {
            issuer: settings.issuer.to_string(),
            subject: "original".into(),
            customer_id: "customer".into(),
            expires_at: now(),
            offline: false,
            refresh_state: RefreshState::Exchanging,
        };
        persist(
            &mut vault,
            &settings,
            &session,
            "old-access",
            Some("old-refresh"),
            None,
        )
        .unwrap();
        assert!(session_available(
            &vault,
            &settings,
            &record(&vault, &settings).unwrap()
        ));
        let result =
            session_access_token(&mut vault, &settings, || panic!("never retry rotation")).await;
        assert_eq!(
            result.err().as_deref(),
            Some("Session refresh was interrupted; sign in again")
        );
        assert!(record(&vault, &settings).is_err());
    }

    #[test]
    fn legacy_session_records_remain_online() {
        let session: Session = serde_json::from_str(
            r#"{"issuer":"https://example.test","subject":"original","customer_id":"customer","expires_at":300}"#,
        ).unwrap();
        assert!(!session.offline);
    }

    #[tokio::test]
    async fn offline_logout_posts_only_to_the_issuer_and_never_follows_a_redirect() {
        use axum::{Form, Router, http::StatusCode, response::Redirect, routing::post};
        use std::collections::HashMap;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/revoke",
                post(|Form(body): Form<HashMap<String, String>>| async move {
                    assert_eq!(body.len(), 3);
                    assert_eq!(body["client_id"], DESKTOP_CLIENT_ID);
                    assert_eq!(body["token_type_hint"], "refresh_token");
                    assert_eq!(body["token"], "fixture-token");
                    StatusCode::OK
                }),
            )
            .route(
                "/redirect",
                post(|| async { Redirect::temporary("/revoke") }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let token = Secret::new(b"fixture-token".to_vec()).unwrap();
        assert!(
            revoke_offline(
                Url::parse(&format!("{origin}/revoke")).unwrap(),
                DESKTOP_CLIENT_ID,
                &token
            )
            .await
            .is_ok()
        );
        let error = revoke_offline(
            Url::parse(&format!("{origin}/redirect")).unwrap(),
            DESKTOP_CLIENT_ID,
            &token,
        )
        .await
        .unwrap_err();
        assert!(error.contains("could not confirm revocation"));
        assert!(!error.contains("fixture-token"));
        server.abort();
    }

    #[test]
    fn realm_endpoints_preserve_the_complete_realm_with_or_without_trailing_slash() {
        for issuer in [
            "https://identity.example/realms/shtabium",
            "https://identity.example/realms/shtabium/",
        ] {
            let issuer = Url::parse(issuer).unwrap();
            assert_eq!(
                realm_endpoint(&issuer, "protocol/openid-connect/logout")
                    .unwrap()
                    .as_str(),
                "https://identity.example/realms/shtabium/protocol/openid-connect/logout"
            );
            assert_eq!(
                realm_endpoint(&issuer, "account/").unwrap().as_str(),
                "https://identity.example/realms/shtabium/account/"
            );
        }
    }

    #[tokio::test]
    async fn accepted_callback_stays_pending_until_the_verified_result_is_published() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let settings = Settings {
            issuer: Url::parse("https://identity.example/realms/shtabium").unwrap(),
            client_id: "test".into(),
            callback: Url::parse(&format!("http://{address}/callback")).unwrap(),
            namespace: "test".into(),
        };
        let language = UiLanguage {
            preference: "en".into(),
            revision: 0,
            system_languages: vec![],
        };
        let receiver_language = language.clone();
        let receiver = tokio::spawn(async move {
            receive_callback(
                listener,
                &settings,
                &CsrfToken::new("expected".into()),
                &receiver_language,
            )
            .await
            .unwrap()
        });
        let mut browser = TcpStream::connect(address).await.unwrap();
        browser
            .write_all(
                format!(
                    "GET /callback?state=expected&code=one HTTP/1.1\r\nHost: {address}\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let (code, mut stream) = receiver.await.unwrap();
        assert_eq!(code, "one");
        let mut first_byte = [0u8; 1];
        assert!(
            tokio::time::timeout(Duration::from_millis(20), browser.read(&mut first_byte))
                .await
                .is_err()
        );
        send_callback_result(&mut stream, true, &language).await;
        let mut reply = String::new();
        browser.read_to_string(&mut reply).await.unwrap();
        assert!(reply.starts_with("HTTP/1.1 200 OK"));
        assert!(reply.contains("Signed in to Shtabium"));
        assert!(reply.contains("\"success\":true"));
        let error = callback::page(false, &language);
        assert!(error.contains("Sign-in was not completed"));
        assert!(error.contains("\"success\":false"));
    }

    #[test]
    fn fresh_authentication_rejects_account_switch_stale_and_missing_auth_time() {
        let old = Session {
            issuer: "https://identity.example/realms/shtabium".into(),
            subject: "original".into(),
            customer_id: "customer".into(),
            expires_at: now() + 300,
            offline: false,
            refresh_state: RefreshState::Verified,
        };
        let started = now();
        assert!(
            validate_reauthentication(&old, &old.issuer, "original", Some(started as i64), started)
                .is_ok()
        );
        assert!(
            validate_reauthentication(
                &old,
                &old.issuer,
                "different",
                Some(started as i64),
                started
            )
            .is_err()
        );
        assert!(
            validate_reauthentication(
                &old,
                "https://other.example",
                "original",
                Some(started as i64),
                started
            )
            .is_err()
        );
        assert!(validate_reauthentication(&old, &old.issuer, "original", None, started).is_err());
        assert!(
            validate_reauthentication(
                &old,
                &old.issuer,
                "original",
                Some(started as i64 - 60),
                started
            )
            .is_err()
        );
        assert!(
            validate_reauthentication(
                &old,
                &old.issuer,
                "original",
                Some(started as i64 + 60),
                started
            )
            .is_err()
        );
    }
    #[test]
    fn callback_requires_matching_host_state_and_single_code() {
        let callback = Url::parse("http://127.0.0.1:43127/callback").unwrap();
        let issuer = Url::parse("https://identity.example/realms/shtabium").unwrap();
        let state = CsrfToken::new("expected-state".into());
        let request = |query: &str, host: &str| {
            format!("GET /callback?{query} HTTP/1.1\r\nHost: {host}\r\n\r\n")
        };
        let valid = request("state=expected-state&code=one-time-code", "127.0.0.1:43127");
        assert_eq!(
            callback_code(valid.as_bytes(), &callback, &issuer, &state).unwrap(),
            "one-time-code"
        );
        for invalid in [
            request("state=other&code=one-time-code", "127.0.0.1:43127"),
            request("state=expected-state&code=one&code=two", "127.0.0.1:43127"),
            request("state=expected-state&code=one", "attacker.example"),
            request(
                "state=expected-state&code=one&iss=https://attacker.example",
                "127.0.0.1:43127",
            ),
        ] {
            assert!(callback_code(invalid.as_bytes(), &callback, &issuer, &state).is_err());
        }
    }
}

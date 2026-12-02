//! Account admission for hosted runtime versus explicitly selected demo mode.
pub use bridge_core::support::{SupportReply, SupportRequest};
use bridge_platform::vault::PlatformVault;
use bridge_services::{hosted::BackendMode, identity};
use std::{
    fs::{File, OpenOptions},
    path::Path,
};

fn lock_file(base: &Path) -> Result<File, String> {
    bridge_storage::securefs::protected_dir(base).map_err(|_| "Account storage unavailable")?;
    let path = base.join("core-session.lock");
    if !path.exists() {
        let _ = bridge_storage::securefs::create_protected(&path, b"");
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_| "Account lock unavailable")?;
    Ok(file)
}
fn lock(base: &Path) -> Result<File, String> {
    let file = lock_file(base)?;
    fs2::FileExt::try_lock_exclusive(&file)
        .map_err(|_| "Another Shtabium sign-in operation is running")?;
    Ok(file)
}
/// Concurrent readers briefly serialize credential capture, including token refresh.
/// Contention is not a failed Core request. Release before performing service I/O.
async fn session_lock(base: &Path) -> Result<File, String> {
    session_lock_until(base, std::time::Duration::from_secs(10)).await
}
async fn session_lock_until(base: &Path, timeout: std::time::Duration) -> Result<File, String> {
    let file = lock_file(base)?;
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        match fs2::FileExt::try_lock_exclusive(&file) {
            Ok(()) => return Ok(file),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                if tokio::time::Instant::now() >= deadline {
                    return Err("Account credentials are busy; checking again automatically".into());
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(_) => return Err("Account lock unavailable".into()),
        }
    }
}
pub fn signed_in(base: &Path) -> bool {
    match BackendMode::configured() {
        Ok(BackendMode::Demo) => return crate::preview_account::signed_in(base),
        Ok(BackendMode::Hosted) => {}
        Err(_) => return false,
    }
    // Unit fixtures must not inherit the developer's live file-backed session.
    // This path is excluded from the packaged helper.
    #[cfg(test)]
    {
        crate::preview_account::signed_in(base)
    }
    #[cfg(not(test))]
    {
        identity::signed_in(&PlatformVault::default())
    }
}
pub async fn browser_login(base: &Path) -> Result<(), String> {
    if BackendMode::configured()? != BackendMode::Hosted {
        return Err("Browser SSO is unavailable in demo mode".into());
    }
    let _lock = lock(base)?;
    identity::login(&mut PlatformVault::default(), &crate::language::read(base)).await?;
    Ok(())
}
pub async fn access_token(base: &Path) -> Result<bridge_platform::vault::Secret, String> {
    if BackendMode::configured()? != BackendMode::Hosted {
        return Err("Demo mode has no hosted credentials".into());
    }
    let _lock = session_lock(base).await?;
    identity::access_token(&mut PlatformVault::default()).await
}
pub async fn provision(base: &Path) -> Result<bridge_services::access::AccessView, String> {
    if BackendMode::configured()? != BackendMode::Hosted {
        return Err("Demo mode has no hosted access".into());
    }
    let _lock = session_lock(base).await?;
    let mut vault = PlatformVault::default();
    let token = identity::access_token(&mut vault).await?;
    let (namespace, customer_id) = identity::access_context(&vault)?;
    bridge_services::access::ensure(
        &bridge_services::hosted::CoreClient::configured()?,
        &mut vault,
        &namespace,
        &customer_id,
        std::str::from_utf8(token.expose()).map_err(|_| "Invalid stored session")?,
    )
    .await
}
pub(crate) fn identity_key() -> Result<(String, String), String> {
    identity::access_context(&PlatformVault::default())
}
pub(crate) fn inference_endpoint(
    catalog: &bridge_core::hosted::HostedCatalog,
) -> Result<(String, String), String> {
    let (namespace, customer) = identity_key()?;
    if customer != catalog.customer_id {
        return Err("Account changed; refresh Shtabium access".into());
    }
    bridge_services::access::inference_endpoint(
        &PlatformVault::default(),
        &namespace,
        &customer,
        &catalog.access_id,
    )
}
pub(crate) async fn receipt(
    base: &Path,
    customer: &str,
    access: &str,
    request: &str,
) -> Result<bridge_services::receipts::CostObservation, String> {
    let token = {
        let _lock = session_lock(base).await?;
        let mut vault = PlatformVault::default();
        let token = identity::access_token(&mut vault).await?;
        if identity::access_context(&vault)?.1 != customer {
            return Err("Account changed during receipt reconciliation".into());
        }
        token
    };
    bridge_services::receipts::read(
        &bridge_services::hosted::CoreClient::configured()?,
        std::str::from_utf8(token.expose()).map_err(|_| "Invalid stored session")?,
        customer,
        access,
        request,
    )
    .await
}
pub(crate) async fn support_command(
    base: &Path,
    request: &bridge_core::support::SupportRequest,
) -> Result<bridge_core::support::SupportReply, String> {
    let (token, service_scope) = {
        let _lock = session_lock(base).await?;
        let mut vault = PlatformVault::default();
        if let bridge_core::support::SupportAction::Feed {
            request: bridge_core::feed::FeedAction::Session,
        } = &request.action
        {
            let (scope, customer) = identity::access_context(&vault)?;
            if customer != request.customer_id {
                return Err("Feed account changed".into());
            }
            return Ok(bridge_core::support::SupportReply {
                customer_id: customer,
                request_id: request.request_id.clone(),
                result: bridge_core::support::SupportResult::Feed {
                    value: Box::new(bridge_core::feed::FeedResult::Session { scope }),
                },
            });
        }
        if let bridge_core::support::SupportAction::Referral {
            request: bridge_core::referrals::ReferralAction::Session,
        } = &request.action
        {
            let (scope, customer) = identity::access_context(&vault)?;
            if customer != request.customer_id {
                return Err("Referral account changed".into());
            }
            return Ok(bridge_core::support::SupportReply {
                customer_id: customer,
                request_id: request.request_id.clone(),
                result: bridge_core::support::SupportResult::Referral {
                    value: Box::new(bridge_core::referrals::ReferralResult::Session { scope }),
                },
            });
        }
        if let bridge_core::support::SupportAction::Referral {
            request: bridge_core::referrals::ReferralAction::Reauthenticate,
        } = &request.action
        {
            identity::reauthenticate(
                &mut vault,
                &request.customer_id,
                &crate::language::read(base),
            )
            .await?;
            return Ok(bridge_core::support::SupportReply {
                customer_id: request.customer_id.clone(),
                request_id: request.request_id.clone(),
                result: bridge_core::support::SupportResult::Referral {
                    value: Box::new(bridge_core::referrals::ReferralResult::Reauthenticated),
                },
            });
        }
        let token = identity::access_token(&mut vault).await?;
        let (scope, customer) = identity::access_context(&vault)?;
        if customer != request.customer_id {
            return Err("Account changed during support request".into());
        }
        (token, scope)
    };
    let token = std::str::from_utf8(token.expose()).map_err(|_| "Invalid stored session")?;
    let client = bridge_services::hosted::CoreClient::configured()?;
    dispatch_support(base, &service_scope, &client, token, request).await
}

async fn dispatch_support(
    base: &Path,
    service_scope: &str,
    client: &bridge_services::hosted::CoreClient,
    token: &str,
    request: &bridge_core::support::SupportRequest,
) -> Result<bridge_core::support::SupportReply, String> {
    use bridge_core::support::{SupportAction, SupportReply, SupportResult};
    if matches!(request.action, SupportAction::Tickets { .. }) {
        crate::support_outbox::retire_legacy(base)?;
    }
    if let SupportAction::TopupOpen { .. } = &request.action {
        let reply = bridge_services::support::command(client, token, request).await?;
        if let SupportResult::TopupAttempt {
            order_id,
            attempt_id: Some(attempt_id),
            checkout_url: Some(url),
            ..
        } = &reply.result
        {
            crate::payment_return::open(
                base,
                service_scope,
                &request.customer_id,
                order_id,
                attempt_id,
                url,
            )?;
        } else {
            return Err("Checkout page is not ready".into());
        }
        return Ok(reply);
    }
    if !matches!(
        request.action,
        SupportAction::Send { .. }
            | SupportAction::RecoverSend { .. }
            | SupportAction::DiscardSend { .. }
    ) {
        return bridge_services::support::command(client, token, request).await;
    }
    let outbox = crate::support_outbox::Outbox::open(base, service_scope, request)?;
    if let SupportAction::DiscardSend { submission_key } = &request.action {
        outbox.remove(submission_key)?;
        return Ok(SupportReply {
            customer_id: request.customer_id.clone(),
            request_id: request.request_id.clone(),
            result: SupportResult::Accepted {
                operation_id: request.request_id.clone(),
            },
        });
    }
    if matches!(request.action, SupportAction::Send { .. }) {
        outbox.save(request)?;
    }
    let mut reply = bridge_services::support::command(client, token, request).await?;
    let key = match &request.action {
        SupportAction::Send { .. } => Some(request.request_id.as_str()),
        SupportAction::RecoverSend { submission_key } => Some(submission_key.as_str()),
        _ => None,
    };
    if let SupportAction::RecoverSend { submission_key } = &request.action
        && matches!(&reply.result, SupportResult::PendingSend{state, ..} if state == "not_found")
        && let Some(mut original) = outbox.load(submission_key)?
    {
        if original.customer_id != request.customer_id {
            return Err("Support draft account changed".into());
        }
        original.context = request.context.clone();
        let recovered = bridge_services::support::command(client, token, &original).await?;
        reply.result = recovered.result;
    }
    if matches!(reply.result, SupportResult::Sent { .. })
        && let Some(key) = key
    {
        outbox.remove(key)?;
    }
    Ok(reply)
}
/// One protected credential capture for each background observation cycle.
/// Independent network readers share this owned snapshot, not vault locks.
pub(crate) struct ObservationSession {
    token: bridge_platform::vault::Secret,
    customer_id: String,
    access_id: String,
    revision: u64,
    client: bridge_services::hosted::CoreClient,
}
impl ObservationSession {
    pub(crate) async fn capture(base: &Path, expected: &(String, String)) -> Result<Self, String> {
        let _lock = session_lock(base).await?;
        let mut vault = PlatformVault::default();
        let token = identity::access_token(&mut vault).await?;
        let (namespace, customer_id) = identity::access_context(&vault)?;
        if (&namespace, &customer_id) != (&expected.0, &expected.1) {
            return Err("Account changed during observation setup".into());
        }
        let (access_id, revision) =
            bridge_services::access::installed_access(&vault, &namespace, &customer_id)?;
        Ok(Self {
            token,
            customer_id,
            access_id,
            revision,
            client: bridge_services::hosted::CoreClient::configured()?,
        })
    }
    fn token(&self) -> Result<&str, String> {
        std::str::from_utf8(self.token.expose()).map_err(|_| "Invalid stored session".into())
    }
    pub(crate) async fn observe(
        &self,
    ) -> Result<bridge_services::observations::Observations, String> {
        bridge_services::observations::fetch(
            &self.client,
            self.token()?,
            &self.customer_id,
            &self.access_id,
            self.revision,
        )
        .await
    }
    pub(crate) async fn events(
        &self,
        after: Option<&str>,
        changed: impl FnMut(String),
        active: impl Fn() -> bool,
    ) -> Result<(), String> {
        self.client
            .events(self.token()?, after, changed, active)
            .await
    }
    pub(crate) async fn balance(&self) -> Result<bridge_core::Balance, String> {
        bridge_services::observations::balance(
            &self.client,
            self.token()?,
            &self.customer_id,
            &self.access_id,
        )
        .await
    }
    pub(crate) async fn feed(
        &self,
        previous: Option<&bridge_core::hosted::HostedFeed>,
    ) -> Result<bridge_core::hosted::HostedFeed, String> {
        bridge_services::feed::fetch(&self.client, self.token()?, &self.customer_id, previous).await
    }
    pub(crate) async fn referral(&self) -> Result<bridge_core::hosted::HostedReferral, String> {
        bridge_services::referrals::fetch(&self.client, self.token()?, &self.customer_id).await
    }
}
pub(crate) struct PendingLogout {
    // Keep sign-in and token refresh serialized until the revocation ends.
    _lock: File,
    remote: identity::PendingLogout,
}

impl PendingLogout {
    pub(crate) fn finish(self) -> Result<(), String> {
        self.remote.finish()
    }
}

pub(crate) fn begin_logout(base: &Path) -> Result<Option<PendingLogout>, String> {
    bridge_services::support_files::clear_transfers();
    let lock = lock(base)?;
    if BackendMode::configured()? == BackendMode::Demo {
        return crate::preview_account::logout(base).map(|()| None);
    }
    #[cfg(test)]
    {
        drop(lock);
        crate::preview_account::logout(base).map(|()| None)
    }
    #[cfg(not(test))]
    {
        let remote = identity::begin_logout(&mut PlatformVault::default())?;
        Ok(Some(PendingLogout {
            _lock: lock,
            remote,
        }))
    }
}

pub fn logout(base: &Path) -> Result<(), String> {
    begin_logout(base)?.map_or(Ok(()), PendingLogout::finish)
}

pub fn manage_sessions(base: &Path) -> Result<(), String> {
    if BackendMode::configured()? != BackendMode::Hosted || !signed_in(base) {
        return Err("Sign in to Shtabium to manage sessions".into());
    }
    identity::manage_sessions()
}

async fn widget_session(
    base: &Path,
    guest_only: bool,
) -> Result<(bridge_services::hosted::CoreClient, String, String), String> {
    use bridge_platform::vault::{CredentialVault, Secret, VaultError};
    use bridge_services::widget::GuestSession;
    let client = bridge_services::hosted::CoreClient::configured()?;
    let _lock = session_lock(base).await?;
    let mut vault = PlatformVault::default();
    if identity::signed_in(&vault) {
        if guest_only {
            return Err("Support account changed. Reopen support to switch chats.".into());
        }
        let token = identity::access_token(&mut vault).await?;
        let (_, account) = identity::access_context(&vault)?;
        return Ok((
            client,
            String::from_utf8(token.expose().to_vec()).map_err(|_| "Invalid stored session")?,
            account,
        ));
    }
    let reference = format!(
        "support.widget.guest.{}",
        bridge_storage::securefs::hash(client.transfer_scope().as_bytes())
    );
    let session: GuestSession = match vault.get(&reference) {
        Ok(value) => serde_json::from_slice(value.expose())
            .map_err(|_| "Invalid support guest credential")?,
        Err(VaultError::Missing) => {
            let session = client.create_support_guest().await?;
            let bytes =
                serde_json::to_vec(&session).map_err(|_| "Invalid support guest session")?;
            vault
                .put(
                    &reference,
                    Secret::new(bytes).map_err(|_| "Invalid support guest session")?,
                )
                .map_err(|_| "Support credential storage unavailable")?;
            session
        }
        Err(_) => return Err("Support credential storage unavailable".into()),
    };
    Ok((
        client.with_widget_guest(session.token),
        String::new(),
        session.id,
    ))
}

pub async fn launcher_support_session(base: &Path) -> Result<String, String> {
    if BackendMode::configured()? != BackendMode::Hosted {
        return Err("Support is unavailable in demo mode".into());
    }
    let (_, _, owner) = widget_session(base, false).await?;
    Ok(owner)
}

/// A return URL has no authority to authenticate, provision or credit.
pub async fn payment_return_state(
    base: &Path,
    receipt: &crate::payment_return::Receipt,
) -> Result<String, String> {
    if BackendMode::configured()? != BackendMode::Hosted {
        return Err("Payment return is unavailable in demo mode".into());
    }
    let token = {
        let _lock = session_lock(base).await?;
        let mut vault = PlatformVault::default();
        let token = identity::access_token(&mut vault).await?;
        if !receipt.owns(&identity::access_context(&vault)?) {
            return Err("Sign in with the account that started this checkout".into());
        }
        token
    };
    let state = bridge_services::support::payment_return_state(
        &bridge_services::hosted::CoreClient::configured()?,
        std::str::from_utf8(token.expose()).map_err(|_| "Invalid stored session")?,
        receipt.order(),
        receipt.attempt(),
    )
    .await?;
    if !receipt.owns(&identity_key()?) {
        return Err("Account changed during payment reconciliation".into());
    }
    Ok(state)
}

pub async fn launcher_support(
    base: &Path,
    request: &bridge_core::support::SupportRequest,
) -> Result<bridge_core::support::SupportReply, String> {
    widget_command(base, request, false).await
}

pub(crate) async fn widget_command(
    base: &Path,
    request: &SupportRequest,
    guest_only: bool,
) -> Result<SupportReply, String> {
    use bridge_core::support::{SupportAction, SupportResult};
    if BackendMode::configured()? != BackendMode::Hosted {
        return Err("Support is unavailable in demo mode".into());
    }
    let discover_guest = guest_only
        && matches!(request.action, SupportAction::WidgetSession)
        && request.customer_id == "guest";
    if !discover_guest
        && !matches!(
            request.action,
            SupportAction::Files { .. }
                | SupportAction::Ticket { .. }
                | SupportAction::Tickets { .. }
                | SupportAction::Messages { .. }
                | SupportAction::Send { .. }
                | SupportAction::Read { .. }
                | SupportAction::RecoverSend { .. }
                | SupportAction::DiscardSend { .. }
                | SupportAction::Feed {
                    request: bridge_core::feed::FeedAction::Session
                }
        )
    {
        return Err("Unsupported Launcher support action".into());
    }
    let (client, token, contact) = widget_session(base, guest_only).await?;
    if discover_guest {
        return Ok(SupportReply {
            customer_id: request.customer_id.clone(),
            request_id: request.request_id.clone(),
            result: SupportResult::WidgetSession { owner_id: contact },
        });
    }
    if contact != request.customer_id {
        return Err("Support account changed. Reopen support to switch chats.".into());
    }
    if let SupportAction::Feed {
        request: bridge_core::feed::FeedAction::Session,
    } = &request.action
    {
        return Ok(SupportReply {
            customer_id: contact,
            request_id: request.request_id.clone(),
            result: SupportResult::Feed {
                value: Box::new(bridge_core::feed::FeedResult::Session {
                    scope: format!(
                        "core-{}",
                        &bridge_storage::securefs::hash(client.transfer_scope().as_bytes())[..32]
                    ),
                }),
            },
        });
    }
    dispatch_support(base, client.transfer_scope(), &client, &token, request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_credential_captures_wait_without_failing_or_holding_the_executor() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let root = tempfile::tempdir().unwrap();
            let guard = lock(root.path()).unwrap();
            let capture = session_lock_until(root.path(), std::time::Duration::from_secs(1));
            let release = async {
                tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                drop(guard);
            };
            let (result, ()) = tokio::join!(capture, release);
            let captured = result.expect("ordinary concurrent readers must wait for credentials");
            assert!(lock(root.path()).is_err(), "capture remains exclusive");
            assert!(
                session_lock_until(root.path(), std::time::Duration::from_millis(25))
                    .await
                    .is_err(),
                "a stuck sign-in is bounded"
            );
            drop(captured);
            assert!(
                session_lock_until(root.path(), std::time::Duration::from_millis(25))
                    .await
                    .is_ok()
            );
        });
    }
    #[test]
    fn observation_readers_share_snapshot_without_reopening_the_vault() {
        use axum::{
            Router,
            extract::State,
            http::{HeaderMap, StatusCode},
            routing::get,
        };
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let calls = Arc::new(AtomicUsize::new(0));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = bridge_services::hosted::CoreClient::new(&format!(
                "http://{}",
                listener.local_addr().unwrap()
            ))
            .unwrap();
            let app = Router::new()
                .fallback(get(
                    |State(calls): State<Arc<AtomicUsize>>, headers: HeaderMap| async move {
                        assert_eq!(headers["authorization"], "Bearer observation-owned-token");
                        calls.fetch_add(1, Ordering::SeqCst);
                        StatusCode::SERVICE_UNAVAILABLE
                    },
                ))
                .with_state(calls.clone());
            let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            let session = ObservationSession {
                token: bridge_platform::vault::Secret::new(b"observation-owned-token".to_vec())
                    .unwrap(),
                customer_id: "4183ec4d-e60c-46db-87f5-718ad6319422".into(),
                access_id: "2f51529d-9152-43d7-8fdd-8eed5a13a29c".into(),
                revision: 2,
                client,
            };
            let root = tempfile::tempdir().unwrap();
            let _guard = lock(root.path()).unwrap();
            assert!(
                lock(root.path()).is_err(),
                "Concurrent vault captures would contend"
            );
            let (observed, balance, feed, referral) = tokio::join!(
                session.observe(),
                session.balance(),
                session.feed(None),
                session.referral()
            );
            assert!(observed.is_err() && balance.is_err() && feed.is_err() && referral.is_err());
            assert!(
                calls.load(Ordering::SeqCst) >= 5,
                "All independent readers must reach HTTP while the vault lock is held"
            );
            server.abort();
        });
    }
}

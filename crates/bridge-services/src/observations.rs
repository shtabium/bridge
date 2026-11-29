//! Read-only NewAPI observations through Core; never creates a local wallet.
use crate::hosted::CoreClient;
use bridge_core::{Authority, Balance, Money, Rounding, hosted::HostedCatalog};
use chrono::{DateTime, Utc};
use reqwest::Method;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wallet {
    access_id: String,
    customer_id: String,
    source: String,
    balance_usd: String,
    observed_at: String,
    stale: bool,
}
pub struct Observations {
    pub catalog: HostedCatalog,
    pub balance: Balance,
}
pub fn unavailable_balance() -> Balance {
    Balance {
        amount: None,
        observed_at: None,
        stale: true,
        authority: Authority::ServerAuthoritative,
    }
}
fn instant(value: &str) -> Result<i64, String> {
    DateTime::parse_from_rfc3339(value)
        .map(|date| date.timestamp())
        .map_err(|_| "Invalid observation timestamp".into())
}
pub(crate) fn decimal_scale(value: &str) -> Option<u8> {
    let value = value.strip_prefix('-').unwrap_or(value);
    let mut parts = value.split('.');
    let integer = parts.next()?;
    if integer.is_empty()
        || integer.len() > 20
        || !integer.bytes().all(|b| b.is_ascii_digit())
        || integer.len() > 1 && integer.starts_with('0')
    {
        return None;
    }
    let fraction = parts.next();
    if parts.next().is_some()
        || fraction
            .is_some_and(|v| v.is_empty() || v.len() > 18 || !v.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some(fraction.map_or(0, str::len) as u8)
}
fn hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub async fn fetch(
    client: &CoreClient,
    token: &str,
    customer_id: &str,
    access_id: &str,
    revision: u64,
) -> Result<Observations, String> {
    // Validate before interpolating an identity into a management URL.
    uuid::Uuid::parse_str(access_id).map_err(|_| "Invalid access identity")?;
    uuid::Uuid::parse_str(customer_id).map_err(|_| "Invalid customer identity")?;
    let catalog_path = format!("/v1/access/{access_id}/catalog");
    let catalog_request =
        client.request::<HostedCatalog>(Method::GET, &catalog_path, None, None, Some(token));
    let (catalog, wallet) = tokio::join!(
        catalog_request,
        balance(client, token, customer_id, access_id)
    );
    let catalog = catalog?;
    let now = Utc::now().timestamp();
    let observed = instant(&catalog.observed_at)?;
    let valid = instant(&catalog.valid_until)?;
    if catalog.access_id != access_id
        || catalog.customer_id != customer_id
        || u64::from(catalog.revision) < revision
        || !hash(&catalog.access_revision)
        || !hash(&catalog.catalog_revision)
        || observed > now + 30
        || valid <= now
        || valid < observed
        || catalog.routes.len() > 256
    {
        return Err("Core catalog identity, revision or validity mismatch".into());
    }
    let mut routes = std::collections::HashSet::new();
    for route in &catalog.routes {
        if !route.id.starts_with("group:")
            || route.id.len() > 128
            || !route.id[6..]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            || route.id.len() == 6
            || !routes.insert(&route.id)
            || route.models.len() > 10000
        {
            return Err("Invalid token route catalog".into());
        }
        let mut models = std::collections::HashSet::new();
        for model in &route.models {
            if model.id.is_empty()
                || model.id.len() > 256
                || model.id.chars().any(char::is_control)
                || !models.insert(&model.id)
                || model.price.currency != "USD"
                || !["known", "conditional", "unknown"].contains(&model.price.state.as_str())
            {
                return Err("Invalid token model catalog".into());
            }
        }
    }
    // Wallet availability is independent of discovery. An unavailable balance
    // must not discard a successful, owned catalog observation.
    let balance = wallet.unwrap_or_else(|_| unavailable_balance());
    Ok(Observations { catalog, balance })
}
pub async fn balance(
    client: &CoreClient,
    token: &str,
    customer_id: &str,
    access_id: &str,
) -> Result<Balance, String> {
    uuid::Uuid::parse_str(access_id).map_err(|_| "Invalid access identity")?;
    uuid::Uuid::parse_str(customer_id).map_err(|_| "Invalid customer identity")?;
    let wallet = client
        .request::<Wallet>(
            Method::GET,
            &format!("/v1/access/{access_id}/balance"),
            None,
            None,
            Some(token),
        )
        .await?;
    wallet_balance(wallet, customer_id, access_id)
}
fn wallet_balance(wallet: Wallet, customer_id: &str, access_id: &str) -> Result<Balance, String> {
    let scale = decimal_scale(&wallet.balance_usd).ok_or("Invalid exact wallet amount")?;
    if wallet.access_id != access_id
        || wallet.customer_id != customer_id
        || wallet.source != "newapi_user_wallet"
        || wallet.stale
        || instant(&wallet.observed_at)? > Utc::now().timestamp() + 30
    {
        return Err("Wallet observation does not belong to the current account".into());
    }
    Ok(Balance {
        amount: Some(Money {
            decimal: wallet.balance_usd,
            currency: "USD".into(),
            scale,
            rounding: Rounding::HalfEven,
        }),
        observed_at: Some(wallet.observed_at),
        stale: false,
        authority: Authority::ServerAuthoritative,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_wallet_amount_keeps_precision_and_negative_debt() {
        assert_eq!(
            decimal_scale("-12345678901234567890.123456789012345678"),
            Some(18)
        );
        assert_eq!(decimal_scale("0"), Some(0));
        for invalid in [
            "01",
            "1e2",
            "NaN",
            "1.",
            ".1",
            "+1",
            "0.1234567890123456789",
        ] {
            assert_eq!(decimal_scale(invalid), None);
        }
    }
    #[tokio::test]
    async fn owned_observations_preserve_dynamic_models_and_reject_foreign_or_expired_catalogs() {
        use axum::{Json, Router, extract::State, http::HeaderMap, routing::get};
        use serde_json::json;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        const ACCESS: &str = "2f51529d-9152-43d7-8fdd-8eed5a13a29c";
        const CUSTOMER: &str = "4183ec4d-e60c-46db-87f5-718ad6319422";
        async fn catalog(
            State(mode): State<Arc<AtomicUsize>>,
            headers: HeaderMap,
        ) -> Json<serde_json::Value> {
            assert_eq!(headers["authorization"], "Bearer owned-token");
            let mode = mode.load(Ordering::SeqCst);
            Json(
                json!({"accessId":ACCESS,"customerId":if mode == 1 {ACCESS} else {CUSTOMER},"revision":if mode == 3 {3} else {2},"usable":true,"restriction":null,"accessRevision":"a".repeat(64),"catalogRevision":"b".repeat(64),"observedAt":Utc::now().to_rfc3339(),"validUntil":(Utc::now()+chrono::Duration::seconds(if mode == 2 {-60} else {60})).to_rfc3339(),"limitations":[],"routes":[{"id":"group:custom_route","displayName":"My current route","description":"Dynamic route","models":[{"id":"new-model-without-client-release","protocols":["responses"],"price":{"state":"known","currency":"USD","unit":"per_million_tokens","billingModel":"new-model-without-client-release","components":{"input":"0.123456789"},"groupMultiplier":"0.5","conditions":[],"limitations":[]},"parameters":[],"contextLimit":"1000000","outputLimit":null,"limitations":[]}]}]}),
            )
        }
        async fn wallet(
            State(mode): State<Arc<AtomicUsize>>,
            headers: HeaderMap,
        ) -> Json<serde_json::Value> {
            assert_eq!(headers["authorization"], "Bearer owned-token");
            Json(
                json!({"accessId":ACCESS,"customerId":if mode.load(Ordering::SeqCst) == 4 {ACCESS} else {CUSTOMER},"source":"newapi_user_wallet","balanceUsd":"-12.123456789012345678","observedAt":Utc::now().to_rfc3339(),"stale":false}),
            )
        }
        let mode = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let router = Router::new()
            .route(&format!("/v1/access/{ACCESS}/catalog"), get(catalog))
            .route(&format!("/v1/access/{ACCESS}/balance"), get(wallet))
            .with_state(mode.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let observed = fetch(&client, "owned-token", CUSTOMER, ACCESS, 2)
            .await
            .unwrap();
        assert_eq!(
            observed.catalog.routes[0].models[0].id,
            "new-model-without-client-release"
        );
        assert_eq!(
            observed.balance.amount.unwrap().decimal,
            "-12.123456789012345678"
        );
        assert_eq!(observed.balance.authority, Authority::ServerAuthoritative);
        mode.store(4, Ordering::SeqCst);
        let observed = fetch(&client, "owned-token", CUSTOMER, ACCESS, 2)
            .await
            .unwrap();
        assert!(observed.balance.stale);
        assert!(observed.balance.amount.is_none());
        assert_eq!(observed.catalog.customer_id, CUSTOMER);
        assert!(!observed.catalog.routes.is_empty());
        mode.store(3, Ordering::SeqCst);
        assert_eq!(
            fetch(&client, "owned-token", CUSTOMER, ACCESS, 2)
                .await
                .unwrap()
                .catalog
                .revision,
            3
        );
        for invalid in [1, 2] {
            mode.store(invalid, Ordering::SeqCst);
            assert!(
                fetch(&client, "owned-token", CUSTOMER, ACCESS, 2)
                    .await
                    .is_err()
            );
        }
        server.abort();
    }
}

//! Read-only customer referral projection from Core. Monetary strings stay exact here;
//! the renderer may format them but never mutates or credits this projection.
use crate::hosted::CoreClient;
use bridge_core::hosted::HostedReferral;
use chrono::Utc;
use reqwest::Method;
use serde::Deserialize;

pub async fn fetch_copy(client: &CoreClient) -> Result<ReferralCopy, String> {
    #[derive(Deserialize)]
    struct PublicPolicy {
        referrals: PublicReferrals,
    }
    #[derive(Deserialize)]
    struct PublicReferrals {
        // Older Core deployments return the referral policy without copy.
        #[serde(default)]
        copy: ReferralCopy,
    }
    let policy: PublicPolicy = client
        .request(Method::GET, "/v1/public/policy", None, None, None)
        .await?;
    Ok(policy.referrals.copy)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    link_code: Option<String>,
    link: Option<String>,
    invited_count: u32,
    earned_usd: String,
    available_usd: String,
    revision: u64,
}
fn money(value: &str) -> Result<(), String> {
    let mut parts = value.split('.');
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next();
    if whole.is_empty()
        || whole.len() > 20
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || whole.len() > 1 && whole.starts_with('0')
        || fraction
            .is_some_and(|v| v.is_empty() || v.len() > 18 || !v.bytes().all(|b| b.is_ascii_digit()))
        || parts.next().is_some()
    {
        return Err("Invalid referral money projection".into());
    }
    Ok(())
}
pub async fn fetch(
    client: &CoreClient,
    token: &str,
    customer: &str,
) -> Result<HostedReferral, String> {
    uuid::Uuid::parse_str(customer).map_err(|_| "Invalid referral owner")?;
    let view: View = client
        .request(Method::GET, "/v1/referrals", None, None, Some(token))
        .await?;
    if let Some(code) = &view.link_code
        && (!(32..=128).contains(&code.len())
            || !code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
    {
        return Err("Invalid referral link code".into());
    }
    if let Some(link) = &view.link {
        let parsed = url::Url::parse(link).map_err(|_| "Invalid referral link")?;
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || !parsed.path().starts_with("/invite/")
        {
            return Err("Invalid referral link".into());
        }
    }
    money(&view.earned_usd)?;
    money(&view.available_usd)?;
    Ok(HostedReferral {
        customer_id: customer.into(),
        link_code: view.link_code,
        link: view.link,
        invited_count: view.invited_count,
        earned_usd: view.earned_usd,
        available_usd: view.available_usd,
        revision: view.revision,
        observed_at: Utc::now().to_rfc3339(),
        stale: false,
    })
}

// Financial commands share the authenticated transient channel, never snapshots.
use crate::hosted::OperationReceipt;
use bridge_core::referrals::*;
use serde::de::DeserializeOwned;
use serde_json::json;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    items: Vec<T>,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
struct Owned<T> {
    item: Option<T>,
}
fn id(value: &str) -> Result<(), String> {
    uuid::Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| "Invalid referral identity".into())
}
fn revision(value: u32) -> Result<(), String> {
    if value == 0 {
        return Err("Invalid referral revision".into());
    }
    Ok(())
}
fn resource(value: &str) -> Result<(), String> {
    if !["transfers", "withdrawals"].contains(&value) {
        return Err("Invalid referral resource".into());
    }
    Ok(())
}
fn date(value: &str) -> Result<(), String> {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|_| ())
        .map_err(|_| "Invalid referral date".into())
}
fn transfer(value: &ReferralTransfer) -> Result<(), String> {
    id(&value.id)?;
    id(&value.operation_id)?;
    money(&value.amount_usd)?;
    revision(value.reservation_revision)?;
    date(&value.created_at)?;
    if value.state.is_empty() || value.reservation_state.is_empty() {
        return Err("Missing transfer state".into());
    }
    Ok(())
}
fn withdrawal(value: &ReferralWithdrawal) -> Result<(), String> {
    id(&value.id)?;
    id(&value.ticket_id)?;
    revision(value.revision)?;
    money(&value.reservation.amount_usd)?;
    date(&value.created_at)?;
    address(&value.address)?;
    if value.state.is_empty()
        || value.asset_id.is_empty()
        || value.chain_id.is_empty()
        || !value.chain_id.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("Invalid withdrawal projection".into());
    }
    for payout in &value.payouts {
        if let Some(hash) = &payout.transaction_hash
            && (hash.len() != 66
                || !hash.starts_with("0x")
                || !hash[2..].bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("Invalid payout evidence".into());
        }
        if let Some(at) = &payout.finalized_at {
            date(at)?;
        }
    }
    Ok(())
}
fn address(value: &str) -> Result<(), String> {
    if value.len() != 42
        || !value.starts_with("0x")
        || !value[2..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Invalid withdrawal address".into());
    }
    Ok(())
}
async fn page<T: DeserializeOwned>(
    client: &CoreClient,
    token: &str,
    name: &str,
    after: &Option<String>,
) -> Result<Page<T>, String> {
    if let Some(value) = after {
        id(value)?;
    }
    let path = format!(
        "/v1/referrals/{name}?limit=50{}",
        after
            .as_ref()
            .map_or(String::new(), |v| format!("&after={v}"))
    );
    let page: Page<T> = client
        .request(Method::GET, &path, None, None, Some(token))
        .await?;
    if page.items.len() > 50
        || page
            .next_cursor
            .as_ref()
            .is_some_and(|v| Some(v) == after.as_ref())
    {
        return Err("Invalid referral page progression".into());
    }
    if let Some(value) = &page.next_cursor {
        id(value)?;
    }
    Ok(page)
}
fn page_ids<'a>(
    ids: impl Iterator<Item = &'a String>,
    next: &Option<String>,
    after: &Option<String>,
) -> Result<(), String> {
    let values: Vec<_> = ids.collect();
    let mut seen = std::collections::HashSet::new();
    if values
        .iter()
        .any(|v| !seen.insert(*v) || Some(*v) == after.as_ref())
        || next
            .as_ref()
            .is_some_and(|v| values.last().copied() != Some(v))
    {
        return Err("Invalid referral page identities".into());
    }
    Ok(())
}
pub async fn command(
    client: &CoreClient,
    token: &str,
    request_id: &str,
    action: &ReferralAction,
) -> Result<ReferralResult, String> {
    let (path, body) = match action {
        ReferralAction::Overview => {
            let view: ReferralOverview = client
                .request(Method::GET, "/v1/referrals", None, None, Some(token))
                .await?;
            // Reuse the exact-money/link validator, without a second network request.
            validate_link(view.link_code.as_deref(), view.link.as_deref())?;
            for value in [
                &view.earned_usd,
                &view.available_usd,
                &view.reserved_usd,
                &view.withdrawal.minimum_usd,
                &view.rate_schedule.before_fraction,
                &view.rate_schedule.at_or_after_fraction,
            ] {
                money(value)?;
            }
            if let Some(max) = &view.withdrawal.maximum_usd {
                money(max)?;
            }
            revision(view.revision)?;
            if view.withdrawal.mode != "manual_support"
                || view.withdrawal.chain_id.is_empty()
                || !view.withdrawal.chain_id.bytes().all(|b| b.is_ascii_digit())
                || view.withdrawal.asset_id.is_empty()
            {
                return Err("Unsupported withdrawal policy".into());
            }
            return Ok(ReferralResult::Overview { value: view });
        }
        ReferralAction::Limits => {
            let value: ReferralLimits = client
                .request(
                    Method::GET,
                    "/v1/referrals/transfer-limits",
                    None,
                    None,
                    Some(token),
                )
                .await?;
            for amount in [&value.minimum_usd, &value.maximum_usd, &value.increment_usd] {
                money(amount)?;
            }
            revision(value.revision)?;
            return Ok(ReferralResult::Limits { value });
        }
        ReferralAction::Transfers { after } => {
            let p = page::<ReferralTransfer>(client, token, "transfers", after).await?;
            for value in &p.items {
                transfer(value)?;
            }
            page_ids(p.items.iter().map(|v| &v.id), &p.next_cursor, after)?;
            return Ok(ReferralResult::Transfers {
                items: p.items,
                next_cursor: p.next_cursor,
            });
        }
        ReferralAction::Withdrawals { after } => {
            let p = page::<ReferralWithdrawal>(client, token, "withdrawals", after).await?;
            for value in &p.items {
                withdrawal(value)?;
            }
            page_ids(p.items.iter().map(|v| &v.id), &p.next_cursor, after)?;
            return Ok(ReferralResult::Withdrawals {
                items: p.items,
                next_cursor: p.next_cursor,
            });
        }
        ReferralAction::Invitees { after } => {
            let p = page::<ReferralInvitee>(client, token, "invitees", after).await?;
            for value in &p.items {
                id(&value.id)?;
                date(&value.created_at)?;
                if let Some(earned) = &value.earned_usd {
                    money(earned)?;
                }
            }
            page_ids(p.items.iter().map(|v| &v.id), &p.next_cursor, after)?;
            return Ok(ReferralResult::Invitees {
                items: p.items,
                next_cursor: p.next_cursor,
            });
        }
        ReferralAction::Recover {
            resource: name,
            id: value,
        } => {
            resource(name)?;
            id(value)?;
            let path = format!("/v1/referrals/{name}/{value}");
            let (transfer, withdrawal) = if name == "transfers" {
                let row: Owned<ReferralTransfer> = client
                    .request(Method::GET, &path, None, None, Some(token))
                    .await?;
                if let Some(row) = &row.item {
                    transfer(row)?;
                    if row.id != *value {
                        return Err("Transfer identity mismatch".into());
                    }
                }
                (row.item, None)
            } else {
                let row: Owned<ReferralWithdrawal> = client
                    .request(Method::GET, &path, None, None, Some(token))
                    .await?;
                if let Some(row) = &row.item {
                    withdrawal(row)?;
                    if row.id != *value {
                        return Err("Withdrawal identity mismatch".into());
                    }
                }
                (None, row.item)
            };
            return Ok(ReferralResult::Recovered {
                resource: name.clone(),
                id: value.clone(),
                transfer,
                withdrawal,
            });
        }
        ReferralAction::Transfer {
            transfer_id,
            amount_usd,
            expected_revision,
        } => {
            id(transfer_id)?;
            money(amount_usd)?;
            revision(*expected_revision)?;
            (
                "/v1/referrals/transfers".into(),
                json!({"transferId":transfer_id,"amountUsd":amount_usd,"expectedRevision":expected_revision}),
            )
        }
        ReferralAction::Withdraw {
            withdrawal_id,
            amount_usd,
            expected_revision,
            address: target,
            chain_id,
            asset_id,
            network_asset_confirmed,
        } => {
            id(withdrawal_id)?;
            money(amount_usd)?;
            revision(*expected_revision)?;
            address(target)?;
            if !network_asset_confirmed
                || chain_id.is_empty()
                || chain_id.len() > 20
                || chain_id.starts_with('0')
                || !chain_id.bytes().all(|b| b.is_ascii_digit())
                || asset_id.is_empty()
                || asset_id.len() > 128
            {
                return Err("Confirm the withdrawal network and asset".into());
            }
            (
                "/v1/referrals/withdrawals".into(),
                json!({"withdrawalId":withdrawal_id,"amountUsd":amount_usd,"expectedRevision":expected_revision,"address":target,"chainId":chain_id,"assetId":asset_id,"networkAssetConfirmed":true,"diagnostics":crate::widget::diagnostics()}),
            )
        }
        ReferralAction::Cancel {
            resource: name,
            id: value,
            expected_revision,
        } => {
            resource(name)?;
            id(value)?;
            revision(*expected_revision)?;
            (
                format!("/v1/referrals/{name}/{value}/cancel"),
                json!({"expectedRevision":expected_revision}),
            )
        }
        ReferralAction::Session | ReferralAction::Reauthenticate => {
            return Err("Fresh browser authentication must run in the helper".into());
        }
    };
    let receipt: OperationReceipt = match client
        .request_outcome(
            Method::POST,
            &path,
            Some(request_id),
            Some(&body),
            Some(token),
        )
        .await
    {
        Ok(value) => value,
        Err(error) => {
            if let Some(code) = error.rejection {
                return Ok(ReferralResult::Rejected { code });
            }
            return Err(error.message);
        }
    };
    id(&receipt.operation_id)?;
    if !["pending", "running", "succeeded", "rejected", "unknown"].contains(&receipt.state.as_str())
        || receipt.location != format!("/v1/operations/{}", receipt.operation_id)
    {
        return Err("Invalid referral operation receipt".into());
    }
    Ok(ReferralResult::Accepted {
        operation_id: receipt.operation_id,
        state: receipt.state,
    })
}
fn validate_link(code: Option<&str>, link: Option<&str>) -> Result<(), String> {
    if let Some(code) = code
        && (code.len() != 32
            || !code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
    {
        return Err("Invalid referral code".into());
    }
    if code.is_some() != link.is_some() {
        return Err("Incomplete referral link".into());
    }
    if let Some(value) = link {
        let u = url::Url::parse(value).map_err(|_| "Invalid referral link")?;
        if u.scheme() != "https"
            || u.host_str().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
            || u.path() != format!("/invite/{}", code.unwrap_or_default())
        {
            return Err("Invalid referral link".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::State, http::HeaderMap, routing::get};
    use serde_json::json;
    use std::sync::Arc;
    const CUSTOMER: &str = "22f51529-9152-43d7-8fdd-8eed5a13a29c";
    #[tokio::test]
    async fn financial_requests_preserve_exact_payload_and_original_recovery_identity() {
        use axum::routing::post;
        let transfer_id = "11111111-1111-4111-8111-111111111111";
        let operation_id = "22222222-2222-4222-8222-222222222222";
        let app = Router::new()
            .route("/v1/referrals/transfers", post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
                assert_eq!(headers["authorization"], "Bearer scoped");
                assert_eq!(headers["idempotency-key"], "referral-write-original-request");
                assert_eq!(body, json!({"transferId":"11111111-1111-4111-8111-111111111111", "amountUsd":"9007199254740993.000000000000000123", "expectedRevision":7}));
                Json(json!({"operationId":"22222222-2222-4222-8222-222222222222","state":"unknown","location":"/v1/operations/22222222-2222-4222-8222-222222222222"}))
            }))
            .route("/v1/referrals/transfers/{id}", get(|axum::extract::Path(id): axum::extract::Path<String>, headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer scoped");
                Json(json!({"item":{"id":id,"state":"unknown","amountUsd":"9007199254740993.000000000000000123","reservationRevision":8,"reservationState":"unknown","operationId":"22222222-2222-4222-8222-222222222222","createdAt":"2026-10-23T00:00:00Z"}}))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let action = ReferralAction::Transfer {
            transfer_id: transfer_id.into(),
            amount_usd: "9007199254740993.000000000000000123".into(),
            expected_revision: 7,
        };
        for _ in 0..2 {
            let result = command(
                &client,
                "scoped",
                "referral-write-original-request",
                &action,
            )
            .await
            .unwrap();
            assert!(
                matches!(result, ReferralResult::Accepted { operation_id: value, state } if value == operation_id && state == "unknown")
            );
        }
        let result = command(
            &client,
            "scoped",
            "read",
            &ReferralAction::Recover {
                resource: "transfers".into(),
                id: transfer_id.into(),
            },
        )
        .await
        .unwrap();
        assert!(
            matches!(result, ReferralResult::Recovered { transfer: Some(value), .. } if value.id == transfer_id && value.reservation_state == "unknown")
        );
        assert!(
            command(
                &client,
                "scoped",
                "read",
                &ReferralAction::Recover {
                    resource: "../other".into(),
                    id: transfer_id.into()
                }
            )
            .await
            .is_err()
        );
        server.abort();
    }
    #[tokio::test]
    async fn only_explicit_transaction_refusals_are_classified_as_rejections() {
        use axum::http::StatusCode;
        let app = Router::new().route(
            "/v1/rejection/{code}",
            get(
                |axum::extract::Path(code): axum::extract::Path<String>| async move {
                    (
                        StatusCode::CONFLICT,
                        Json(json!({"error":{"code":code},"requestId":"server-request"})),
                    )
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        for code in [
            "revision_conflict",
            "transfer_cannot_cancel",
            "semantic_id_conflict",
            "idempotency_conflict",
            "internal_error",
        ] {
            let failure = client
                .request_outcome::<serde_json::Value>(
                    Method::GET,
                    &format!("/v1/rejection/{code}"),
                    None,
                    None,
                    Some("token"),
                )
                .await
                .unwrap_err();
            assert_eq!(
                failure.rejection.as_deref(),
                if ["revision_conflict", "transfer_cannot_cancel"].contains(&code) {
                    Some(code)
                } else {
                    None
                }
            );
            assert!(failure.message.contains(code));
        }
        server.abort();
    }
    #[test]
    fn financial_projection_rejects_bad_pages_links_and_amounts() {
        assert!(page_ids(["one".to_string(), "one".to_string()].iter(), &None, &None).is_err());
        assert!(page_ids(["one".to_string()].iter(), &Some("different".into()), &None).is_err());
        assert!(
            validate_link(
                Some(&"a".repeat(32)),
                Some("https://example.com/invite/other")
            )
            .is_err()
        );
        for value in ["-1", "1e3", "00.5", "1.0000000000000000001"] {
            assert!(money(value).is_err());
        }
        assert!(address("0xnot-an-address").is_err());
    }
    #[tokio::test]
    async fn exact_owned_referral_projection_rejects_invalid_money_and_identity() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let app = Router::new().route("/v1/referrals", get(|State(value): State<Arc<String>>, headers: HeaderMap| async move {
            assert_eq!(headers["authorization"], "Bearer token");
            Json(serde_json::from_str::<serde_json::Value>(&value).unwrap())
        })).with_state(Arc::new(json!({"linkCode":"A".repeat(32),"invitedCount":3,"earnedUsd":"0.000000000000000123","availableUsd":"12.50","revision":4}).to_string()));
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let value = fetch(&client, "token", CUSTOMER).await.unwrap();
        assert_eq!(value.earned_usd, "0.000000000000000123");
        assert!(fetch(&client, "token", "foreign").await.is_err());
        server.abort();
    }
}

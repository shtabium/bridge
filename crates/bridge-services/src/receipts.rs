//! Read-only, owner-verified final costs. Transport completion never settles money.
use crate::hosted::CoreClient;
use bridge_core::{CostState, Money, Rounding};
use reqwest::Method;
use serde::Deserialize;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    state: String,
    access_id: String,
    customer_id: String,
    request_id: String,
    actual_cost_usd: Option<String>,
    billing_state: Option<String>,
    revision: Option<u64>,
    settled: Option<bool>,
}
pub struct CostObservation {
    pub state: CostState,
    pub cost: Option<Money>,
    pub revision: u64,
    pub terminal: bool,
}
pub async fn read(
    client: &CoreClient,
    token: &str,
    customer: &str,
    access: &str,
    request: &str,
) -> Result<CostObservation, String> {
    uuid::Uuid::parse_str(access).map_err(|_| "Invalid receipt access")?;
    if request.is_empty()
        || request.len() > 128
        || !request
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err("Invalid receipt identity".into());
    }
    let receipt: Receipt = client
        .request(
            Method::GET,
            &format!("/v1/access/{access}/inference/{request}"),
            None,
            None,
            Some(token),
        )
        .await?;
    if receipt.access_id != access
        || receipt.customer_id != customer
        || receipt.request_id != request
    {
        return Err("Inference receipt belongs to a different request".into());
    }
    if receipt.state == "not_observed" {
        return Ok(CostObservation {
            state: CostState::Pending,
            cost: None,
            revision: 0,
            terminal: false,
        });
    }
    if receipt.state != "observed" {
        return Err("Unknown inference receipt state".into());
    }
    let revision = receipt
        .revision
        .filter(|v| *v > 0)
        .ok_or("Missing receipt revision")?;
    let billing = receipt
        .billing_state
        .as_deref()
        .ok_or("Missing billing state")?;
    let terminal = matches!(billing, "settled" | "refunded");
    if receipt.settled != Some(terminal)
        || !matches!(
            billing,
            "reserved" | "decision_pending" | "settled" | "refunded"
        )
    {
        return Err("Inconsistent inference billing state".into());
    }
    let cost = if terminal {
        receipt
            .actual_cost_usd
            .map(|decimal| {
                let scale = crate::observations::decimal_scale(&decimal)
                    .filter(|_| !decimal.starts_with('-'))
                    .ok_or("Invalid receipt amount")?;
                if billing == "refunded" && decimal.bytes().any(|b| b != b'0' && b != b'.') {
                    return Err("Refunded receipt has nonzero cost");
                }
                Ok(Money {
                    decimal,
                    currency: "USD".into(),
                    scale,
                    rounding: Rounding::HalfEven,
                })
            })
            .transpose()
            .map_err(str::to_owned)?
    } else {
        None
    };
    let state = if !terminal {
        CostState::Pending
    } else if billing == "refunded" {
        CostState::Reversed
    } else if cost.is_some() {
        CostState::Settled
    } else {
        CostState::Unavailable
    };
    Ok(CostObservation {
        state,
        cost,
        revision,
        terminal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::State, http::HeaderMap, routing::get};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    #[tokio::test]
    async fn only_owned_final_receipts_can_supply_a_charge() {
        const ACCESS: &str = "2f51529d-9152-43d7-8fdd-8eed5a13a29c";
        async fn receipt(
            State(mode): State<Arc<AtomicUsize>>,
            headers: HeaderMap,
        ) -> Json<serde_json::Value> {
            assert_eq!(headers["authorization"], "Bearer scoped-session");
            let mode = mode.load(Ordering::SeqCst);
            Json(if mode == 0 {
                serde_json::json!({"state":"not_observed","accessId":ACCESS,"customerId":"customer","requestId":"owner_receipt"})
            } else {
                serde_json::json!({"state":"observed","accessId":ACCESS,"customerId":if mode==3{"foreign"}else{"customer"},"requestId":"owner_receipt","billingState":if mode==1{"reserved"}else{"settled"},"actualCostUsd":"0.000000123456789012","revision":2,"settled":mode!=1})
            })
        }
        let mode = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let app = Router::new()
            .route(
                &format!("/v1/access/{ACCESS}/inference/owner_receipt"),
                get(receipt),
            )
            .with_state(mode.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        for pending in [0, 1] {
            mode.store(pending, Ordering::SeqCst);
            let value = read(
                &client,
                "scoped-session",
                "customer",
                ACCESS,
                "owner_receipt",
            )
            .await
            .unwrap();
            assert!(!value.terminal);
            assert!(value.cost.is_none());
        }
        mode.store(2, Ordering::SeqCst);
        let value = read(
            &client,
            "scoped-session",
            "customer",
            ACCESS,
            "owner_receipt",
        )
        .await
        .unwrap();
        assert!(value.terminal);
        assert_eq!(value.cost.unwrap().decimal, "0.000000123456789012");
        mode.store(3, Ordering::SeqCst);
        assert!(
            read(
                &client,
                "scoped-session",
                "customer",
                ACCESS,
                "owner_receipt"
            )
            .await
            .is_err()
        );
        server.abort();
    }
}

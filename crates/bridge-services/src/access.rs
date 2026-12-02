//! Durable Core provisioning. Only public status may leave the helper.
use crate::hosted::{CoreClient, OperationReceipt};
use bridge_platform::vault::{CredentialVault, Secret, VaultError};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    installation_id: Uuid,
    request_id: Uuid,
    operation_id: Option<Uuid>,
    access_id: Option<Uuid>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Operation {
    operation_id: Uuid,
    state: String,
    result: Option<AccessResult>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccessResult {
    access_id: Uuid,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccessStatus {
    access_id: Uuid,
    state: String,
    revision: u64,
    generation: u64,
    usable: bool,
    delivery_operation_id: Option<Uuid>,
    delivery_expires_at: Option<String>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Credentials {
    access_id: Uuid,
    generation: u64,
    revision: u64,
    key: String,
    usable: bool,
    inference_origin: String,
}
#[derive(Serialize)]
pub struct AccessView {
    pub access_id: Option<Uuid>,
    pub state: String,
    pub credential_stored: bool,
}
fn save(
    vault: &mut impl CredentialVault,
    reference: &str,
    value: &impl Serialize,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "Access state cannot be encoded")?;
    vault
        .put(
            reference,
            Secret::new(bytes).map_err(|_| "Access state exceeds secure storage")?,
        )
        .map_err(|_| "Secure access storage unavailable".into())
}
pub fn clear_credentials(vault: &mut impl CredentialVault, namespace: &str) -> Result<(), String> {
    // Retain the per-account journal: signing out must not lose operation identity
    // or create a new installation/key on the next login.
    vault
        .remove(&format!("{namespace}-inference"))
        .map_err(|_| "Secure access cleanup failed".into())
}
pub fn installed_access(
    vault: &impl CredentialVault,
    namespace: &str,
    customer_id: &str,
) -> Result<(String, u64), String> {
    let customer_id = Uuid::parse_str(customer_id).map_err(|_| "Invalid Core customer identity")?;
    let journal = vault
        .get(&format!("{namespace}-{customer_id}-access-journal"))
        .map_err(|_| "Application access pending")?;
    let journal: Journal =
        serde_json::from_slice(journal.expose()).map_err(|_| "Invalid stored access journal")?;
    let credential = vault
        .get(&format!("{namespace}-inference"))
        .map_err(|_| "Application credential unavailable")?;
    let credential: Credentials = serde_json::from_slice(credential.expose())
        .map_err(|_| "Invalid stored application credential")?;
    if journal.access_id != Some(credential.access_id) || !credential.usable {
        return Err("Application credential does not match this account".into());
    }
    Ok((credential.access_id.to_string(), credential.revision))
}
pub fn inference_endpoint(
    vault: &impl CredentialVault,
    namespace: &str,
    customer_id: &str,
    access_id: &str,
) -> Result<(String, String), String> {
    if installed_access(vault, namespace, customer_id)?.0 != access_id {
        return Err("Access belongs to a different account".into());
    }
    let reference = format!("{namespace}-inference");
    let raw = vault
        .get(&reference)
        .map_err(|_| "Application credential unavailable")?;
    let credentials: Credentials =
        serde_json::from_slice(raw.expose()).map_err(|_| "Invalid application credential")?;
    CoreClient::new(&credentials.inference_origin)?;
    Ok((
        format!(
            "{}/v1/responses",
            credentials.inference_origin.trim_end_matches('/')
        ),
        reference,
    ))
}
pub fn inference_secret(
    vault: &impl CredentialVault,
    reference: &str,
    access_id: &str,
    endpoint: &str,
) -> Result<Secret, String> {
    let raw = vault
        .get(reference)
        .map_err(|_| "Application credential unavailable")?;
    let credentials: Credentials =
        serde_json::from_slice(raw.expose()).map_err(|_| "Invalid application credential")?;
    if credentials.access_id.to_string() != access_id
        || !credentials.usable
        || !crate::managed::trusted_inference_endpoint(
            &format!(
                "{}/v1/responses",
                credentials.inference_origin.trim_end_matches('/')
            ),
            endpoint,
        )
    {
        return Err("Application credential or inference origin changed".into());
    }
    Secret::new(credentials.key.into_bytes()).map_err(|_| "Invalid application credential".into())
}
pub async fn ensure(
    client: &CoreClient,
    vault: &mut impl CredentialVault,
    namespace: &str,
    customer_id: &str,
    token: &str,
) -> Result<AccessView, String> {
    let customer_id = Uuid::parse_str(customer_id).map_err(|_| "Invalid Core customer identity")?;
    let reference = format!("{namespace}-{customer_id}-access-journal");
    let mut journal: Journal = match vault.get(&reference) {
        Ok(value) => {
            serde_json::from_slice(value.expose()).map_err(|_| "Invalid stored access journal")?
        }
        Err(VaultError::Missing) => {
            let journal = Journal {
                installation_id: Uuid::new_v4(),
                request_id: Uuid::new_v4(),
                operation_id: None,
                access_id: None,
            };
            // Save before the first network mutation, including on lost replies.
            save(vault, &reference, &journal)?;
            journal
        }
        Err(_) => return Err("Secure access storage unavailable".into()),
    };
    if journal.operation_id.is_none() {
        let receipt: OperationReceipt = match client
            .request_outcome(
                Method::POST,
                "/v1/apps/bridge/access",
                Some(&journal.request_id.to_string()),
                Some(&json!({"installationId": journal.installation_id, "intent": "provision"})),
                Some(token),
            )
            .await
        {
            Ok(receipt) => receipt,
            Err(failure) if failure.code.as_deref() == Some("customer_binding_pending") => {
                return Ok(AccessView {
                    access_id: None,
                    state: "pending".into(),
                    credential_stored: false,
                });
            }
            Err(failure) => return Err(failure.message),
        };
        let operation_id = Uuid::parse_str(&receipt.operation_id)
            .map_err(|_| "Invalid access operation receipt")?;
        if receipt.location != format!("/v1/operations/{operation_id}") {
            return Err("Access receipt location mismatch".into());
        }
        journal.operation_id = Some(operation_id);
        save(vault, &reference, &journal)?;
    }
    let operation_id = journal.operation_id.ok_or("Missing access operation")?;
    // The launcher owns the retry interval. A single observation here keeps
    // provisioning within Core's authenticated-request budget.
    let operation: Operation = client
        .request(
            Method::GET,
            &format!("/v1/operations/{operation_id}"),
            None,
            None,
            Some(token),
        )
        .await?;
    if operation.operation_id != operation_id {
        return Err("Access operation identity mismatch".into());
    }
    match operation.state.as_str() {
        "succeeded" => {}
        "pending" | "running" | "unknown" => {
            return Ok(AccessView {
                access_id: journal.access_id,
                state: operation.state,
                credential_stored: false,
            });
        }
        _ => return Err("Shtabium access provisioning was rejected. Contact support.".into()),
    }
    let access_id = operation
        .result
        .ok_or("Access operation has no result")?
        .access_id;
    if journal.access_id.is_some_and(|id| id != access_id) {
        return Err("Access identity changed unexpectedly".into());
    }
    journal.access_id = Some(access_id);
    save(vault, &reference, &journal)?;
    let status: AccessStatus = client
        .request(
            Method::GET,
            &format!("/v1/access/{access_id}"),
            None,
            None,
            Some(token),
        )
        .await?;
    if status.access_id != access_id {
        return Err("Access status identity mismatch".into());
    }
    if status.state != "active" || !status.usable {
        clear_credentials(vault, namespace)?;
        return Ok(AccessView {
            access_id: Some(access_id),
            state: status.state,
            credential_stored: false,
        });
    }
    match vault.get(&format!("{namespace}-inference")) {
        Ok(value) => {
            let stored: Credentials = serde_json::from_slice(value.expose())
                .map_err(|_| "Invalid stored application credential")?;
            if stored.access_id == access_id
                && stored.generation == status.generation
                && stored.revision == status.revision
                && stored.usable
            {
                return Ok(AccessView {
                    access_id: Some(access_id),
                    state: "active".into(),
                    credential_stored: true,
                });
            }
        }
        Err(VaultError::Missing) => {}
        Err(_) => return Err("Secure access storage unavailable".into()),
    }
    // Core delivery blobs are short-lived. A successful delivery operation
    // can still race with the status projection (or an expired escrow can be
    // observed after the operation was accepted). Re-read the authoritative
    // access identity and issue one fresh delivery operation in that bounded
    // case. Reusing the old revision-scoped idempotency key would replay the
    // broken operation forever.
    let mut force_new_delivery = false;
    let (status, credentials) = loop {
        let current_status: AccessStatus = client
            .request(
                Method::GET,
                &format!("/v1/access/{access_id}"),
                None,
                None,
                Some(token),
            )
            .await?;
        if current_status.access_id != access_id {
            return Err("Access status identity mismatch".into());
        }
        let delivery_id = current_status.delivery_operation_id.filter(|_| {
            !force_new_delivery
                && current_status
                    .delivery_expires_at
                    .as_deref()
                    .is_some_and(|expires| {
                        chrono::DateTime::parse_from_rfc3339(expires)
                            .is_ok_and(|value| value.timestamp() > chrono::Utc::now().timestamp())
                    })
        });
        let delivery_id = if let Some(delivery_id) = delivery_id {
            delivery_id
        } else {
            let key = if force_new_delivery {
                format!(
                    "delivery-{access_id}-{}-{}",
                    current_status.revision,
                    Uuid::new_v4()
                )
            } else {
                format!("delivery-{access_id}-{}", current_status.revision)
            };
            let delivery: OperationReceipt = match client
                .request_outcome(
                    Method::POST,
                    &format!("/v1/access/{access_id}/delivery"),
                    Some(&key),
                    Some(&json!({"expectedRevision": current_status.revision})),
                    Some(token),
                )
                .await
            {
                Ok(delivery) => delivery,
                Err(failure)
                    if !force_new_delivery
                        && failure.code.as_deref() == Some("revision_conflict") =>
                {
                    force_new_delivery = true;
                    continue;
                }
                Err(failure) => return Err(failure.message),
            };
            let delivery_id = Uuid::parse_str(&delivery.operation_id)
                .map_err(|_| "Invalid access delivery operation receipt")?;
            if delivery.location != format!("/v1/operations/{delivery_id}") {
                return Err("Access delivery receipt location mismatch".into());
            }
            let mut completed = false;
            for _ in 0..8 {
                let operation: Operation = client
                    .request(
                        Method::GET,
                        &format!("/v1/operations/{delivery_id}"),
                        None,
                        None,
                        Some(token),
                    )
                    .await?;
                if operation.operation_id != delivery_id {
                    return Err("Access delivery operation identity mismatch".into());
                }
                match operation.state.as_str() {
                    "succeeded" => {
                        completed = true;
                        break;
                    }
                    "pending" | "running" | "unknown" => {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await
                    }
                    _ => return Err("Shtabium access delivery was rejected. Try again.".into()),
                }
            }
            if !completed {
                return Err(
                    "Shtabium access delivery is still processing; try again shortly".into(),
                );
            }
            delivery_id
        };
        let credentials = client
            .request_outcome::<Credentials>(
                Method::POST,
                &format!("/v1/access/{access_id}/credentials"),
                Some(&format!(
                    "credentials-{access_id}-{}-{delivery_id}",
                    current_status.revision
                )),
                Some(&json!({
                    "expectedRevision": current_status.revision,
                    "deliveryOperationId": delivery_id
                })),
                Some(token),
            )
            .await;
        match credentials {
            Ok(credentials) => break (current_status, credentials),
            Err(failure)
                if !force_new_delivery
                    && matches!(
                        failure.code.as_deref(),
                        Some("key_delivery_expired" | "revision_conflict")
                    ) =>
            {
                force_new_delivery = true;
            }
            Err(failure) => return Err(failure.message),
        }
    };
    if credentials.access_id != access_id
        || credentials.generation != status.generation
        || credentials.revision != status.revision
        || !credentials.usable
        || credentials.key.len() != 51
        || !credentials.key.starts_with("sk-")
        || !credentials.key[3..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric())
    {
        return Err("Core returned inconsistent application credentials".into());
    }
    // Origin-only validation is shared with management transport; no renderer
    // or untrusted URL selects where an inference key is sent.
    CoreClient::new(&credentials.inference_origin)?;
    save(vault, &format!("{namespace}-inference"), &credentials)?;
    Ok(AccessView {
        access_id: Some(access_id),
        state: "active".into(),
        credential_stored: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        extract::State,
        http::{HeaderMap, StatusCode},
        routing::{get, post},
    };
    use bridge_platform::vault::InMemoryDeveloperVault;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    const ACCESS: &str = "2f51529d-9152-43d7-8fdd-8eed5a13a29c";
    const OP: &str = "4183ec4d-e60c-46db-87f5-718ad6319422";
    #[derive(Default)]
    struct Server {
        requests: Mutex<Vec<(String, serde_json::Value)>>,
        phase: AtomicUsize,
        deliveries: AtomicUsize,
        operation_reads: AtomicUsize,
    }
    #[tokio::test]
    async fn waits_for_customer_binding_without_changing_provision_identity() {
        async fn provision(
            State(state): State<Arc<Server>>,
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> (StatusCode, Json<serde_json::Value>) {
            let mut requests = state.requests.lock().unwrap();
            requests.push((
                headers["idempotency-key"].to_str().unwrap().to_owned(),
                body,
            ));
            if requests.len() == 1 {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({"error":{"code":"customer_binding_pending"}})),
                )
            } else {
                (
                    StatusCode::ACCEPTED,
                    Json(
                        json!({"operationId":OP,"state":"pending","location":format!("/v1/operations/{OP}")}),
                    ),
                )
            }
        }
        async fn operation() -> Json<serde_json::Value> {
            Json(json!({"operationId":OP,"state":"pending"}))
        }
        let state = Arc::new(Server::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let router = Router::new()
            .route("/v1/apps/bridge/access", post(provision))
            .route(&format!("/v1/operations/{OP}"), get(operation))
            .with_state(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut vault = InMemoryDeveloperVault::default();
        let customer = "4183ec4d-e60c-46db-87f5-718ad6319423";
        let first = ensure(&client, &mut vault, "binding-test", customer, "owned-token")
            .await
            .unwrap();
        assert_eq!(first.state, "pending");
        assert!(first.access_id.is_none());
        let second = ensure(&client, &mut vault, "binding-test", customer, "owned-token")
            .await
            .unwrap();
        assert_eq!(second.state, "pending");
        let requests = state.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0], requests[1]);
        server.abort();
    }

    #[tokio::test]
    async fn lost_reply_reuses_identity_and_revocation_clears_only_credentials() {
        async fn provision(
            State(state): State<Arc<Server>>,
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> Result<Json<serde_json::Value>, StatusCode> {
            assert_eq!(headers["authorization"], "Bearer owned-token");
            let mut requests = state.requests.lock().unwrap();
            requests.push((
                headers["idempotency-key"].to_str().unwrap().to_owned(),
                body,
            ));
            if requests.len() == 1 {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            assert_eq!(requests[0], requests[1]);
            Ok(Json(
                json!({"operationId":OP,"state":"pending","location":format!("/v1/operations/{OP}")}),
            ))
        }
        async fn operation(State(state): State<Arc<Server>>) -> Json<serde_json::Value> {
            state.operation_reads.fetch_add(1, Ordering::SeqCst);
            Json(
                json!({"operationId":OP,"state":if state.phase.load(Ordering::SeqCst) == 0 {"pending"} else {"succeeded"},"result":{"accessId":ACCESS}}),
            )
        }
        async fn status(State(state): State<Arc<Server>>) -> Json<serde_json::Value> {
            let revoked = state.phase.load(Ordering::SeqCst) == 2;
            Json(
                json!({"accessId":ACCESS,"state":if revoked {"revoked"} else {"active"},"revision":2,"generation":1,"usable":!revoked,"deliveryOperationId":OP,"deliveryExpiresAt":(chrono::Utc::now()+chrono::Duration::minutes(5)).to_rfc3339()}),
            )
        }
        async fn credentials(
            State(state): State<Arc<Server>>,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            assert_eq!(body, json!({"expectedRevision":2,"deliveryOperationId":OP}));
            state.deliveries.fetch_add(1, Ordering::SeqCst);
            Json(
                json!({"accessId":ACCESS,"revision":2,"generation":1,"usable":true,"key":format!("sk-{}", "a".repeat(48)),"inferenceOrigin":"https://inference.example.com"}),
            )
        }
        let state = Arc::new(Server::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let router = Router::new()
            .route("/v1/apps/bridge/access", post(provision))
            .route(&format!("/v1/operations/{OP}"), get(operation))
            .route(&format!("/v1/access/{ACCESS}"), get(status))
            .route(
                &format!("/v1/access/{ACCESS}/credentials"),
                post(credentials),
            )
            .with_state(state.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let mut vault = InMemoryDeveloperVault::default();
        let customer = "4183ec4d-e60c-46db-87f5-718ad6319423";
        assert!(
            ensure(&client, &mut vault, "test", customer, "owned-token")
                .await
                .is_err()
        );
        assert_eq!(
            ensure(&client, &mut vault, "test", customer, "owned-token")
                .await
                .unwrap()
                .state,
            "pending"
        );
        assert_eq!(state.operation_reads.load(Ordering::SeqCst), 1);
        state.phase.store(1, Ordering::SeqCst);
        let view = ensure(&client, &mut vault, "test", customer, "owned-token")
            .await
            .unwrap();
        assert!(view.credential_stored);
        assert!(!serde_json::to_string(&view).unwrap().contains("sk-"));
        assert!(
            ensure(&client, &mut vault, "test", customer, "owned-token")
                .await
                .unwrap()
                .credential_stored
        );
        assert_eq!(state.deliveries.load(Ordering::SeqCst), 1);
        state.phase.store(2, Ordering::SeqCst);
        assert!(
            !ensure(&client, &mut vault, "test", customer, "owned-token")
                .await
                .unwrap()
                .credential_stored
        );
        assert!(vault.get("test-inference").is_err());
        assert_eq!(state.requests.lock().unwrap().len(), 2);
        server.abort();
    }

    #[tokio::test]
    async fn expired_delivery_reconciles_and_uses_a_new_delivery_identity() {
        use axum::extract::Path;

        const DELIVERY_ONE: &str = "9f7f1c2d-3a14-4df1-9d11-39b1e1e7ec01";
        const DELIVERY_TWO: &str = "9f7f1c2d-3a14-4df1-9d11-39b1e1e7ec02";
        #[derive(Default)]
        struct RetryServer {
            delivery_keys: Mutex<Vec<String>>,
            credential_calls: AtomicUsize,
        }
        async fn operation(Path(id): Path<String>) -> Json<serde_json::Value> {
            let result = if id == OP {
                json!({"accessId":ACCESS})
            } else {
                json!({"accessId":ACCESS,"state":"active","usable":true,"revision":2,"generation":1})
            };
            Json(json!({
                "operationId": id,
                "state": "succeeded",
                "result": result
            }))
        }
        async fn status() -> Json<serde_json::Value> {
            Json(json!({
                "accessId":ACCESS,
                "state":"active",
                "revision":2,
                "generation":1,
                "usable":true,
                "deliveryOperationId":null,
                "deliveryExpiresAt":null
            }))
        }
        async fn delivery(
            State(state): State<Arc<RetryServer>>,
            headers: HeaderMap,
        ) -> Json<serde_json::Value> {
            let key = headers["idempotency-key"].to_str().unwrap().to_owned();
            let mut keys = state.delivery_keys.lock().unwrap();
            keys.push(key);
            let operation_id = if keys.len() == 1 {
                DELIVERY_ONE
            } else {
                DELIVERY_TWO
            };
            Json(json!({
                "operationId":operation_id,
                "state":"succeeded",
                "location":format!("/v1/operations/{operation_id}")
            }))
        }
        async fn credentials(
            State(state): State<Arc<RetryServer>>,
        ) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
            if state.credential_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err((
                    StatusCode::CONFLICT,
                    Json(json!({"error":{"code":"key_delivery_expired"}})),
                ));
            }
            Ok(Json(json!({
                "accessId":ACCESS,
                "revision":2,
                "generation":1,
                "usable":true,
                "key":format!("sk-{}", "a".repeat(48)),
                "inferenceOrigin":"https://inference.example.com"
            })))
        }
        let state = Arc::new(RetryServer::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let router = Router::new()
            .route("/v1/operations/{id}", get(operation))
            .route(&format!("/v1/access/{ACCESS}"), get(status))
            .route(&format!("/v1/access/{ACCESS}/delivery"), post(delivery))
            .route(
                &format!("/v1/access/{ACCESS}/credentials"),
                post(credentials),
            )
            .with_state(state.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let mut vault = InMemoryDeveloperVault::default();
        let customer = "4183ec4d-e60c-46db-87f5-718ad6319423";
        save(
            &mut vault,
            &format!("test-{customer}-access-journal"),
            &Journal {
                installation_id: Uuid::new_v4(),
                request_id: Uuid::new_v4(),
                operation_id: Some(Uuid::parse_str(OP).unwrap()),
                access_id: Some(Uuid::parse_str(ACCESS).unwrap()),
            },
        )
        .unwrap();
        let view = ensure(&client, &mut vault, "test", customer, "owned-token")
            .await
            .unwrap();
        assert!(view.credential_stored);
        let keys = state.delivery_keys.lock().unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], format!("delivery-{ACCESS}-2"));
        assert!(keys[1].starts_with(&format!("delivery-{ACCESS}-2-")));
        assert_eq!(state.credential_calls.load(Ordering::SeqCst), 2);
        server.abort();
    }
}

use bridge_core::Context;
use bridge_core::support::{CheckoutJournalView, SupportAction, SupportResult};
use bridge_storage::Store;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Journal {
    version: u8,
    customer_id: String,
    currency: String,
    amount: String,
    #[serde(default)]
    beta_payment: bool,
    quote_request: String,
    order_request: String,
    attempt_request: String,
    #[serde(default)]
    quote_id: Option<String>,
    #[serde(default)]
    tos_revision: Option<String>,
    #[serde(default)]
    order_id: Option<String>,
    #[serde(default)]
    expected_revision: Option<u32>,
}

fn key(context: &Context, customer: &str) -> String {
    format!("{}:{}", context.installation_id.0, customer)
}
fn order_key(context: &Context, customer: &str, order_id: &str) -> String {
    format!("{}:order:{order_id}", key(context, customer))
}
fn random_key(step: &str) -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "Checkout identity unavailable")?;
    Ok(format!(
        "topup-{step}-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}
fn new(customer: &str, currency: &str, amount: &str) -> Result<Journal, String> {
    Ok(Journal {
        version: 1,
        customer_id: customer.into(),
        currency: currency.into(),
        amount: amount.into(),
        beta_payment: false,
        quote_request: random_key("quote")?,
        order_request: random_key("order")?,
        attempt_request: random_key("attempt")?,
        quote_id: None,
        tos_revision: None,
        order_id: None,
        expected_revision: None,
    })
}
fn valid(journal: &Journal, customer: &str) -> bool {
    let mut parts = journal.amount.split('.');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next();
    journal.version == 1
        && journal.customer_id == customer
        && ["RUB", "USD"].contains(&journal.currency.as_str())
        && (!journal.beta_payment || journal.currency == "USD")
        && journal.amount.len() <= 40
        && !whole.is_empty()
        && (whole == "0" || !whole.starts_with('0'))
        && whole.bytes().all(|c| c.is_ascii_digit())
        && fraction.is_none_or(|value| {
            !value.is_empty() && value.len() <= 2 && value.bytes().all(|c| c.is_ascii_digit())
        })
        && parts.next().is_none()
        && journal.amount.bytes().any(|c| (b'1'..=b'9').contains(&c))
        && [&journal.quote_id, &journal.order_id].iter().all(|id| {
            id.as_ref().is_none_or(|id| {
                id.len() == 36
                    && id.bytes().enumerate().all(|(index, byte)| {
                        if [8, 13, 18, 23].contains(&index) {
                            byte == b'-'
                        } else {
                            byte.is_ascii_hexdigit()
                        }
                    })
            })
        })
        && journal
            .tos_revision
            .as_ref()
            .is_none_or(|value| !value.is_empty() && value.len() <= 128)
        && journal
            .expected_revision
            .is_none_or(|revision| revision > 0)
        && (journal.expected_revision.is_none() || journal.order_id.is_some())
        && (journal.tos_revision.is_none()
            || journal.quote_id.is_some()
            || journal.order_id.is_some())
        && (journal.order_id.is_none() || journal.tos_revision.is_some())
        && [
            &journal.quote_request,
            &journal.order_request,
            &journal.attempt_request,
        ]
        .iter()
        .all(|value| {
            (22..=128).contains(&value.len())
                && value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        })
}
pub(crate) fn load(
    store: &Store,
    context: &Context,
    customer: &str,
) -> Result<Option<Journal>, String> {
    store
        .checkout_journal(&key(context, customer))
        .map_err(|_| "Checkout recovery storage unavailable".to_owned())?
        .filter(|value| value.get("forgotten") != Some(&serde_json::Value::Bool(true)))
        .map(|value| {
            let journal: Journal = serde_json::from_value(value)
                .map_err(|_| "Saved checkout needs review".to_owned())?;
            if !valid(&journal, customer) {
                return Err("Saved checkout needs review".into());
            }
            Ok(journal)
        })
        .transpose()
}
pub(crate) fn save(store: &mut Store, context: &Context, journal: &Journal) -> Result<(), String> {
    let value = serde_json::to_value(journal).map_err(|_| "Checkout persistence unavailable")?;
    store
        .put_checkout_journal(&key(context, &journal.customer_id), &value)
        .map_err(|_| "Checkout persistence unavailable".into())
}
pub(crate) fn import(
    store: &mut Store,
    context: &Context,
    customer: &str,
    legacy: &str,
) -> Result<Option<Journal>, String> {
    if store
        .checkout_journal(&key(context, customer))
        .map_err(|_| "Checkout recovery storage unavailable")?
        .is_some_and(|value| value.get("forgotten") == Some(&serde_json::Value::Bool(true)))
    {
        return Ok(None);
    }
    if let Some(existing) = load(store, context, customer)? {
        return Ok(Some(existing));
    }
    let Ok(journal) = serde_json::from_str::<Journal>(legacy) else {
        return Ok(None);
    };
    if !valid(&journal, customer) {
        return Ok(None);
    }
    save(store, context, &journal)?;
    Ok(Some(journal))
}
pub(crate) fn view(journal: &Journal) -> CheckoutJournalView {
    CheckoutJournalView {
        currency: journal.currency.clone(),
        amount: journal.amount.clone(),
        beta_payment: journal.beta_payment.then_some(true),
        quote_id: journal.quote_id.clone(),
        tos_revision: journal.tos_revision.clone(),
        order_id: journal.order_id.clone(),
        expected_revision: journal.expected_revision,
    }
}
pub(crate) fn pending_order(journal: &Journal) -> Option<(String, String, String)> {
    Some((
        journal.order_request.clone(),
        journal.quote_id.as_ref()?.clone(),
        journal.tos_revision.as_ref()?.clone(),
    ))
    .filter(|_| journal.order_id.is_none())
}
pub(crate) fn quote_expired(error: &str) -> bool {
    error.contains("(Core code: quote_expired)") || error.contains("(Core code: quote_expired;")
}
pub(crate) fn terminal_order_state(state: &str) -> bool {
    matches!(state, "credited" | "expired" | "cancelled")
}
pub(crate) fn prepare(
    store: &mut Store,
    context: &Context,
    customer: &str,
    action: &SupportAction,
) -> Result<String, String> {
    let mut journal = load(store, context, customer)?;
    match action {
        SupportAction::TopupQuote {
            currency,
            amount,
            beta_payment,
        } => {
            let beta = beta_payment == &Some(true);
            if journal.is_none() {
                let mut draft = new(customer, currency, amount)?;
                draft.beta_payment = beta;
                journal = Some(draft);
            }
            let current = journal.as_ref().unwrap();
            if current.currency != *currency
                || current.amount != *amount
                || current.beta_payment != beta
                || current.order_id.is_some()
            {
                return Err("Resume the original checkout before starting another".into());
            }
            save(store, context, current)?;
            Ok(current.quote_request.clone())
        }
        SupportAction::TopupOrder {
            quote_id,
            tos_revision,
        } => {
            let mut current = journal.ok_or("Get a quote first")?;
            if current.quote_id.as_deref() != Some(quote_id) || current.order_id.is_some() {
                return Err("Checkout quote changed; refresh its status".into());
            }
            if current
                .tos_revision
                .as_ref()
                .is_some_and(|old| old != tos_revision)
            {
                return Err("Checkout terms changed; review the original order".into());
            }
            current.tos_revision = Some(tos_revision.clone());
            save(store, context, &current)?;
            Ok(current.order_request)
        }
        SupportAction::TopupAttempt {
            order_id,
            expected_revision,
        } => {
            let mut current = journal.ok_or("Resume the original checkout")?;
            if current.order_id.as_deref() != Some(order_id) {
                return Err("Checkout order changed".into());
            }
            if current
                .expected_revision
                .is_some_and(|old| old != *expected_revision)
            {
                return Err("Refresh the original checkout status".into());
            }
            current.expected_revision = Some(*expected_revision);
            save(store, context, &current)?;
            Ok(current.attempt_request)
        }
        _ => Err("Not a checkout mutation".into()),
    }
}
pub(crate) fn complete(
    store: &mut Store,
    context: &Context,
    customer: &str,
    result: &SupportResult,
) -> Result<(), String> {
    let Some(mut current) = load(store, context, customer)? else {
        return Err("Checkout journal unavailable".into());
    };
    match result {
        SupportResult::TopupQuote { quote_id, .. } => current.quote_id = Some(quote_id.clone()),
        SupportResult::TopupOrder { order_id, .. } => current.order_id = Some(order_id.clone()),
        SupportResult::TopupAttempt {
            order_id,
            attempt_id,
            ..
        } => {
            if current.order_id.as_ref() != Some(order_id) {
                return Err("Checkout order changed".into());
            }
            if attempt_id.is_some() {
                current.expected_revision = None;
            }
        }
        _ => return Err("Unexpected checkout result".into()),
    }
    save(store, context, &current)
}
pub(crate) fn adopt(
    store: &mut Store,
    context: &Context,
    customer: &str,
    currency: &str,
    amount: &str,
    order_id: &str,
) -> Result<Journal, String> {
    if let Some(current) = load(store, context, customer)? {
        if current.order_id.as_deref() == Some(order_id) {
            return Ok(current);
        }
        if current.order_id.is_some() || current.tos_revision.is_some() {
            return Err("Resolve the current checkout before selecting another".into());
        }
    }
    if let Some(saved) = store
        .checkout_journal(&order_key(context, customer, order_id))
        .map_err(|_| "Checkout recovery storage unavailable")?
    {
        let journal: Journal =
            serde_json::from_value(saved).map_err(|_| "Saved checkout needs review")?;
        if !valid(&journal, customer) || journal.order_id.as_deref() != Some(order_id) {
            return Err("Saved checkout needs review".into());
        }
        save(store, context, &journal)?;
        return Ok(journal);
    }
    let mut journal = new(customer, currency, amount)?;
    journal.order_id = Some(order_id.into());
    journal.tos_revision = Some("recovered".into());
    save(store, context, &journal)?;
    Ok(journal)
}
/// Move the local draft slot away from a known Core order. Persist any uncertain
/// attempt before releasing the slot so a restart can replay its original identity.
pub(crate) fn leave(
    store: &mut Store,
    context: &Context,
    customer: &str,
    order_id: &str,
) -> Result<(), String> {
    let Some(journal) = load(store, context, customer)? else {
        return Ok(());
    };
    if journal.order_id.as_deref() != Some(order_id) {
        return Err("Checkout order changed".into());
    }
    if journal.expected_revision.is_some() {
        let value =
            serde_json::to_value(journal).map_err(|_| "Checkout persistence unavailable")?;
        store
            .put_checkout_journal(&order_key(context, customer, order_id), &value)
            .map_err(|_| "Checkout persistence unavailable")?;
    }
    forget(store, context, customer)
}

pub(crate) fn forget(store: &mut Store, context: &Context, customer: &str) -> Result<(), String> {
    store
        .put_checkout_journal(
            &key(context, customer),
            &serde_json::json!({"forgotten":true}),
        )
        .map_err(|_| "Checkout persistence unavailable".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bridge_core::{HostId, InstallationId};

    fn context() -> Context {
        Context {
            installation_id: InstallationId("install".into()),
            host_id: HostId("window".into()),
            thread_id: None,
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        }
    }
    #[test]
    fn checkout_keys_survive_restart_and_two_window_requests_cannot_change_amount() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let mut store = Store::open(&path).unwrap();
        let context = context();
        let customer = "11111111-1111-4111-8111-111111111111";
        let quote = SupportAction::TopupQuote {
            currency: "USD".into(),
            amount: "20.00".into(),
            beta_payment: Some(true),
        };
        let key = prepare(&mut store, &context, customer, &quote).unwrap();
        let mut second_window = context.clone();
        second_window.host_id = HostId("second-window".into());
        assert_eq!(
            prepare(&mut store, &second_window, customer, &quote).unwrap(),
            key
        );
        assert_eq!(
            prepare(&mut store, &context, customer, &quote).unwrap(),
            key
        );
        assert!(
            prepare(
                &mut store,
                &context,
                customer,
                &SupportAction::TopupQuote {
                    currency: "USD".into(),
                    amount: "30.00".into(),
                    beta_payment: Some(true),
                }
            )
            .is_err()
        );
        assert!(
            prepare(
                &mut store,
                &context,
                customer,
                &SupportAction::TopupQuote {
                    currency: "USD".into(),
                    amount: "20.00".into(),
                    beta_payment: None,
                }
            )
            .is_err()
        );
        drop(store);
        let mut store = Store::open(&path).unwrap();
        let saved = load(&store, &context, customer).unwrap().unwrap();
        assert_eq!(view(&saved).beta_payment, Some(true));
        assert_eq!(
            prepare(&mut store, &context, customer, &quote).unwrap(),
            key
        );
        complete(
            &mut store,
            &context,
            customer,
            &SupportResult::TopupQuote {
                operation_id: "22222222-2222-4222-8222-222222222222".into(),
                quote_id: "33333333-3333-4333-8333-333333333333".into(),
                paid_usd: "20".into(),
                credit_usd: "20".into(),
                bonus_usd: None,
                payment_currency: "USD".into(),
                payment_amount: "20.00".into(),
                expires_at: "2026-12-01T00:00:00Z".into(),
                policy_revision: "test".into(),
                tos_revision: "test".into(),
                beta_payment: Some(true),
            },
        )
        .unwrap();
        let order = SupportAction::TopupOrder {
            quote_id: "33333333-3333-4333-8333-333333333333".into(),
            tos_revision: "test".into(),
        };
        let order_key = prepare(&mut store, &context, customer, &order).unwrap();
        assert_eq!(
            prepare(&mut store, &context, customer, &order).unwrap(),
            order_key
        );
        assert_eq!(
            pending_order(&load(&store, &context, customer).unwrap().unwrap()),
            Some((
                order_key.clone(),
                "33333333-3333-4333-8333-333333333333".into(),
                "test".into()
            ))
        );
        complete(
            &mut store,
            &context,
            customer,
            &SupportResult::TopupOrder {
                operation_id: "44444444-4444-4444-8444-444444444444".into(),
                order_id: "55555555-5555-4555-8555-555555555555".into(),
            },
        )
        .unwrap();
        assert!(pending_order(&load(&store, &context, customer).unwrap().unwrap()).is_none());
        let attempt = SupportAction::TopupAttempt {
            order_id: "55555555-5555-4555-8555-555555555555".into(),
            expected_revision: 7,
        };
        let attempt_key = prepare(&mut store, &context, customer, &attempt).unwrap();
        assert_eq!(
            prepare(&mut store, &context, customer, &attempt).unwrap(),
            attempt_key
        );
        assert!(
            prepare(
                &mut store,
                &context,
                customer,
                &SupportAction::TopupAttempt {
                    order_id: "55555555-5555-4555-8555-555555555555".into(),
                    expected_revision: 8
                }
            )
            .is_err()
        );
        assert!(
            view(&load(&store, &context, customer).unwrap().unwrap())
                .order_id
                .is_some()
        );
    }
    #[test]
    fn leaving_an_order_keeps_its_uncertain_attempt_identity_after_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let mut store = Store::open(&path).unwrap();
        let context = context();
        let customer = "11111111-1111-4111-8111-111111111111";
        let order_id = "33333333-3333-4333-8333-333333333333";
        let other_order = "44444444-4444-4444-8444-444444444444";
        adopt(&mut store, &context, customer, "USD", "20.00", order_id).unwrap();
        let attempt = SupportAction::TopupAttempt {
            order_id: order_id.into(),
            expected_revision: 7,
        };
        let original_key = prepare(&mut store, &context, customer, &attempt).unwrap();
        assert!(leave(&mut store, &context, customer, other_order).is_err());
        leave(&mut store, &context, customer, order_id).unwrap();
        assert!(load(&store, &context, customer).unwrap().is_none());

        adopt(&mut store, &context, customer, "USD", "30.00", other_order).unwrap();
        assert!(leave(&mut store, &context, customer, order_id).is_err());
        leave(&mut store, &context, customer, other_order).unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        let original = adopt(&mut store, &context, customer, "USD", "20.00", order_id).unwrap();
        assert_eq!(view(&original).expected_revision, Some(7));
        assert_eq!(
            prepare(&mut store, &context, customer, &attempt).unwrap(),
            original_key
        );
    }

    #[test]
    fn only_a_definitive_expired_quote_can_release_a_pending_order() {
        assert!(quote_expired("Core rejected (Core code: quote_expired)."));
        assert!(quote_expired(
            "Core rejected (Core code: quote_expired; reference: abc)."
        ));
        assert!(!quote_expired(
            "Core unavailable (Core code: dependency_unavailable)."
        ));
        assert!(!quote_expired("Core returned an invalid receipt"));
    }
    #[test]
    fn only_terminal_owned_order_states_release_a_checkout_journal() {
        for state in ["credited", "expired", "cancelled"] {
            assert!(terminal_order_state(state));
        }
        for state in [
            "awaiting_payment",
            "invoice_pending",
            "credit_pending",
            "needs_review",
            "unknown",
        ] {
            assert!(!terminal_order_state(state));
        }
    }
    #[test]
    fn malformed_legacy_is_preserved_and_a_valid_journal_is_imported_once() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(&root.path().join("bridge.db")).unwrap();
        let context = context();
        let customer = "11111111-1111-4111-8111-111111111111";
        assert!(
            import(&mut store, &context, customer, "{damaged")
                .unwrap()
                .is_none()
        );
        assert!(load(&store, &context, customer).unwrap().is_none());
        let legacy = serde_json::to_string(&new(customer, "RUB", "500.00").unwrap()).unwrap();
        let imported = import(&mut store, &context, customer, &legacy)
            .unwrap()
            .unwrap();
        assert_eq!(view(&imported).amount, "500.00");
        let again = import(&mut store, &context, customer, "{damaged")
            .unwrap()
            .unwrap();
        assert_eq!(again.quote_request, imported.quote_request);
    }

    #[test]
    fn malformed_legacy_fields_cannot_poison_durable_checkout_recovery() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(&root.path().join("bridge.db")).unwrap();
        let context = context();
        let customer = "11111111-1111-4111-8111-111111111111";
        let original = serde_json::to_value(new(customer, "USD", "20.00").unwrap()).unwrap();
        for (field, value) in [
            ("quoteId", serde_json::json!("bad-id")),
            ("orderId", serde_json::json!("bad-id")),
            ("tosRevision", serde_json::json!("")),
            ("expectedRevision", serde_json::json!(0)),
            ("expectedRevision", serde_json::json!(7)),
            ("amount", serde_json::json!("0.00")),
        ] {
            let mut damaged = original.clone();
            damaged[field] = value;
            assert!(
                import(&mut store, &context, customer, &damaged.to_string())
                    .unwrap()
                    .is_none()
            );
            assert!(load(&store, &context, customer).unwrap().is_none());
        }
        let mut valid = original;
        valid["quoteId"] = serde_json::json!("33333333-3333-4333-8333-333333333333");
        valid["tosRevision"] = serde_json::json!("test");
        assert!(
            import(&mut store, &context, customer, &valid.to_string())
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn forgotten_checkout_cannot_be_reimported_from_renderer_storage() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(&root.path().join("bridge.db")).unwrap();
        let context = context();
        let customer = "11111111-1111-4111-8111-111111111111";
        let legacy = serde_json::to_string(&new(customer, "RUB", "500.00").unwrap()).unwrap();
        assert!(
            import(&mut store, &context, customer, &legacy)
                .unwrap()
                .is_some()
        );
        forget(&mut store, &context, customer).unwrap();
        assert!(
            import(&mut store, &context, customer, &legacy)
                .unwrap()
                .is_none()
        );
        assert!(load(&store, &context, customer).unwrap().is_none());
    }
}

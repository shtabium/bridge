//! Authenticated support content, kept outside Bridge snapshots and operation journals.
use crate::hosted::{CoreClient, OperationReceipt};
use bridge_core::support::{
    RubTopupAmountOption, SupportAction, SupportAttachment, SupportMessage, SupportReply,
    SupportRequest, SupportResult, SupportTicket, TopupAmountOption, TopupCreditHistoryItem,
    TopupHistoryPayment,
};
use bridge_core::support_files::MAX_FILE_BYTES;
use chrono::DateTime;
use reqwest::Method;
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tickets {
    items: Vec<SupportTicket>,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: String,
    sequence: String,
    author_type: String,
    text: String,
    created_at: String,
    delivery_state: String,
    attachments: Vec<Attachment>,
    #[serde(default)]
    visibility: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attachment {
    id: String,
    filename: String,
    #[serde(alias = "expectedBytes")]
    bytes: Option<String>,
    content_type: String,
    detected_type: Option<String>,
    state: String,
    rejection_code: Option<String>,
}

impl Attachment {
    fn project(self) -> Result<SupportAttachment, String> {
        id(&self.id)?;
        if self.filename.len() > 1024
            || ![
                "pending",
                "uploading",
                "quarantined",
                "scanning",
                "ready",
                "rejected",
                "expired",
                "fetching",
                "fetch_failed",
            ]
            .contains(&self.state.as_str())
        {
            return Err("Invalid support attachment projection".into());
        }
        let size = self
            .bytes
            .as_deref()
            .map(|bytes| {
                bytes
                    .parse::<u64>()
                    .ok()
                    .filter(|size| *size > 0)
                    .ok_or("Invalid support attachment size")
            })
            .transpose()?;
        let oversized = size.is_some_and(|size| size > u64::from(MAX_FILE_BYTES));
        Ok(SupportAttachment {
            id: self.id,
            filename: self.filename,
            content_type: self.content_type,
            detected_type: self.detected_type,
            expected_bytes: self.bytes,
            state: if oversized {
                "rejected".into()
            } else {
                self.state
            },
            rejection_code: if oversized {
                Some("file_size_exceeded".into())
            } else {
                self.rejection_code
            },
        })
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Messages {
    items: Vec<Message>,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OperationView {
    operation_id: String,
    location: String,
    state: String,
    result: Option<serde_json::Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrderView {
    id: String,
    state: String,
    revision: u32,
    paid_usd: String,
    credit_usd: String,
    payment_currency: String,
    payment_amount: String,
    expires_at: String,
    invoice_expires_at: Option<String>,
    attempts: Vec<AttemptView>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttemptView {
    id: String,
    state: String,
    checkout_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Policy {
    enabled: bool,
    beta_payment_enabled: Option<bool>,
    amount_options: Option<Vec<TopupAmountOption>>,
    rub_amount_options: Option<Vec<RubTopupAmountOption>>,
    rub_enabled: bool,
    prefer_rub: Option<bool>,
    tos_revision: String,
    tos_url: Option<String>,
    checkout_origin: Option<String>,
    min_paid_usd: Option<String>,
    max_paid_usd: Option<String>,
}
fn decimal(value: &str) -> Result<(), String> {
    let mut parts = value.split('.');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next();
    if whole.is_empty()
        || whole.len() > 20
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction
            .is_some_and(|f| f.is_empty() || f.len() > 18 || !f.bytes().all(|b| b.is_ascii_digit()))
        || parts.next().is_some()
    {
        return Err("Invalid exact USD amount".into());
    }
    Ok(())
}
fn checkout_atoms(value: &str) -> Option<u128> {
    decimal(value).ok()?;
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.len() > 1 && whole.starts_with('0') {
        return None;
    }
    let fraction_atoms = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<u128>().ok()? * 10u128.pow(18 - fraction.len() as u32)
    };
    Some(whole.parse::<u128>().ok()? * 10u128.pow(18) + fraction_atoms)
}

fn valid_usd_presets(options: &[TopupAmountOption], min: u128, max: u128) -> Option<()> {
    let mut previous = 0;
    for option in options {
        let amount = checkout_atoms(&option.amount_usd)?;
        let credit = checkout_atoms(&option.credit_usd)?;
        let bonus = checkout_atoms(&option.bonus_usd)?;
        if amount <= previous
            || amount < min
            || amount > max
            || amount % 10u128.pow(16) != 0
            || amount.checked_add(bonus) != Some(credit)
        {
            return None;
        }
        previous = amount;
    }
    (options.len() <= 20).then_some(())
}

fn valid_rub_presets(options: &[RubTopupAmountOption]) -> Option<()> {
    for option in options {
        let amount = checkout_atoms(&option.amount_rub)?;
        if amount % 10u128.pow(16) != 0 || checkout_atoms(&option.based_on_usd)? == 0 {
            return None;
        }
    }
    (options.len() <= 20).then_some(())
}

fn https_url(value: &str, origin: Option<&str>) -> Result<(), String> {
    let url = reqwest::Url::parse(value).map_err(|_| "Invalid checkout URL")?;
    let local_test = std::env::var("BRIDGE_HOSTED_TEST_MODE").ok().as_deref() == Some("true")
        && url.scheme() == "http"
        && matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    if value.len() > 8192
        || !(url.scheme() == "https" || local_test)
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || origin.is_some_and(|o| url.origin().ascii_serialization() != o)
    {
        return Err("Untrusted checkout URL".into());
    }
    Ok(())
}
fn valid_order_state(state: &str) -> bool {
    matches!(
        state,
        "awaiting_payment"
            | "invoice_pending"
            | "credit_pending"
            | "credited"
            | "needs_review"
            | "expired"
            | "cancelled"
    )
}

fn validate_topup(result: &SupportResult) -> Result<(), String> {
    match result {
        SupportResult::TopupQuote {
            quote_id,
            paid_usd,
            credit_usd,
            bonus_usd,
            payment_currency,
            payment_amount,
            expires_at,
            policy_revision,
            tos_revision,
            ..
        } => {
            id(quote_id)?;
            decimal(paid_usd)?;
            decimal(credit_usd)?;
            if let Some(bonus) = bonus_usd {
                let total = checkout_atoms(paid_usd)
                    .zip(checkout_atoms(bonus))
                    .and_then(|(paid, bonus)| paid.checked_add(bonus));
                if total.is_none() || total != checkout_atoms(credit_usd) {
                    return Err("Invalid Core quote bonus".into());
                }
            }
            decimal(payment_amount)?;
            timestamp(expires_at)?;
            if !["RUB", "USD"].contains(&payment_currency.as_str())
                || policy_revision.is_empty()
                || tos_revision.is_empty()
            {
                return Err("Invalid Core quote".into());
            }
        }
        SupportResult::TopupOrder { order_id, .. } => id(order_id)?,
        SupportResult::TopupAttempt {
            order_id,
            attempt_id,
            attempt_state,
            state,
            revision,
            paid_usd,
            credit_usd,
            payment_currency,
            payment_amount,
            expires_at,
            ..
        } => {
            id(order_id)?;
            decimal(paid_usd)?;
            decimal(credit_usd)?;
            decimal(payment_amount)?;
            timestamp(expires_at)?;
            if !["RUB", "USD"].contains(&payment_currency.as_str()) {
                return Err("Invalid Core payment currency".into());
            }
            if let Some(attempt) = attempt_id {
                id(attempt)?;
            }
            if *revision == 0
                || !valid_order_state(state)
                || attempt_state.as_ref().is_some_and(|s| {
                    ![
                        "pending",
                        "creating",
                        "unknown",
                        "open",
                        "awaiting_event",
                        "expired",
                        "cancelled",
                        "paid",
                    ]
                    .contains(&s.as_str())
                })
            {
                return Err("Invalid Core order state".into());
            }
        }
        _ => {}
    }
    Ok(())
}

fn operation_id(value: &str) -> Result<(), String> {
    uuid::Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| "Invalid operation identity".into())
}
fn value_string(value: &serde_json::Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("Core operation missing {key}"))
}
async fn operation(client: &CoreClient, token: &str, id: &str) -> Result<OperationView, String> {
    operation_id(id)?;
    let view: OperationView = client
        .request(
            Method::GET,
            &format!("/v1/operations/{id}"),
            None,
            None,
            Some(token),
        )
        .await?;
    if view.operation_id != id
        || view.location != format!("/v1/operations/{id}")
        || !["pending", "running", "succeeded", "rejected", "unknown"]
            .contains(&view.state.as_str())
    {
        return Err("Invalid Core operation response".into());
    }
    Ok(view)
}
fn completed(view: OperationView) -> Result<serde_json::Value, String> {
    if view.state != "succeeded" {
        return Err(format!("Core operation is {}", view.state));
    }
    view.result
        .ok_or_else(|| "Core operation has no result".into())
}
fn id(value: &str) -> Result<(), String> {
    if value.len() != 36 || uuid::Uuid::parse_str(value).is_err() {
        return Err("Invalid support resource identity".into());
    }
    Ok(())
}
fn timestamp(value: &str) -> Result<(), String> {
    DateTime::parse_from_rfc3339(value)
        .map(|_| ())
        .map_err(|_| "Invalid support timestamp".into())
}
fn sequence(value: &str) -> Result<u64, String> {
    if value.is_empty()
        || value.len() > 19
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("Invalid support cursor".into());
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|v| *v <= i64::MAX as u64)
        .ok_or_else(|| "Invalid support cursor".into())
}
fn tickets(page: Tickets, after: Option<&str>) -> Result<SupportResult, String> {
    if page.items.len() > 20 {
        return Err("Oversized support ticket page".into());
    }
    let mut ids = HashSet::new();
    for item in &page.items {
        id(&item.id)?;
        if !ids.insert(&item.id)
            || Some(item.id.as_str()) == after
            || item.revision == 0
            || ![
                "open",
                "awaiting_customer",
                "awaiting_support",
                "resolved",
                "reopened",
            ]
            .contains(&item.state.as_str())
            || !["chat", "contact", "withdrawal", "recovery"].contains(&item.channel.as_str())
        {
            return Err("Invalid support ticket projection".into());
        }
        timestamp(&item.created_at)?;
        if let Some(time) = &item.resolved_at {
            timestamp(time)?;
        }
        sequence(&item.read_sequence)?;
        sequence(&item.unread_count)?;
    }
    if let Some(cursor) = &page.next_cursor {
        id(cursor)?;
        if page.items.last().is_none_or(|t| t.id != *cursor) {
            return Err("Support ticket cursor did not advance".into());
        }
    }
    Ok(SupportResult::Tickets {
        items: page.items,
        next_cursor: page.next_cursor,
    })
}
const SUPPORT_MESSAGE_PAGE_SIZE: usize = 20;

fn messages(page: Messages, ticket_id: &str, after: Option<&str>) -> Result<SupportResult, String> {
    if page.items.len() > SUPPORT_MESSAGE_PAGE_SIZE {
        return Err("Oversized support message page".into());
    }
    let mut previous = after.map(sequence).transpose()?.unwrap_or(0);
    let mut ids = HashSet::new();
    let mut projected = Vec::new();
    for item in page.items {
        id(&item.id)?;
        let next = sequence(&item.sequence)?;
        if next <= previous
            || !ids.insert(item.id.clone())
            || item.visibility.as_deref().is_some_and(|v| v != "public")
            || !["customer", "staff", "system"].contains(&item.author_type.as_str())
            || ![
                "queued", "sending", "sent", "unknown", "blocked", "received", "recorded",
            ]
            .contains(&item.delivery_state.as_str())
            || item.text.encode_utf16().count() > 20000
            || item.attachments.len() > 10
        {
            return Err("Invalid public support message".into());
        }
        timestamp(&item.created_at)?;
        let attachments = item
            .attachments
            .into_iter()
            .map(Attachment::project)
            .collect::<Result<Vec<_>, _>>()?;
        previous = next;
        projected.push(SupportMessage {
            id: item.id,
            sequence: item.sequence,
            author_type: item.author_type,
            text: item.text,
            created_at: item.created_at,
            delivery_state: item.delivery_state,
            attachments,
        });
    }
    if page
        .next_cursor
        .as_deref()
        .map(sequence)
        .transpose()?
        .is_some_and(|n| projected.is_empty() || n != previous)
    {
        return Err("Support message cursor did not advance".into());
    }
    // A page may contain several maximum-size messages. Split at message boundaries,
    // never truncate text, and return a cursor for every omitted message.
    let mut next_cursor = page.next_cursor;
    while serde_json::to_vec(&projected)
        .map_err(|_| "Invalid support encoding")?
        .len()
        > 58000
    {
        if projected.len() <= 1 {
            return Err("Support message exceeded the content channel limit".into());
        }
        projected.pop();
        next_cursor = projected.last().map(|m| m.sequence.clone());
    }
    Ok(SupportResult::Messages {
        ticket_id: ticket_id.into(),
        items: projected,
        next_cursor,
    })
}
fn widget_receipt(view: crate::widget::WidgetReceipt) -> Result<SupportResult, String> {
    if view.state != "succeeded" {
        if !["not_found", "pending", "rejected"].contains(&view.state.as_str()) {
            return Err("Invalid support recovery state".into());
        }
        return Ok(SupportResult::PendingSend {
            state: view.state,
            notice: view.notice,
        });
    }
    let operation_id = view.operation_id.ok_or("Missing support operation")?;
    let ticket_id = view.ticket_id.ok_or("Missing support ticket")?;
    let message_id = view.message_id.ok_or("Missing support message")?;
    let cursor = view.sequence.ok_or("Missing support sequence")?;
    id(&operation_id)?;
    id(&ticket_id)?;
    id(&message_id)?;
    if sequence(&cursor)? == 0 {
        return Err("Invalid support cursor".into());
    }
    Ok(SupportResult::Sent {
        operation_id,
        ticket_id,
        message_id,
        sequence: cursor,
    })
}

pub async fn command(
    client: &CoreClient,
    token: &str,
    request: &SupportRequest,
) -> Result<SupportReply, String> {
    bridge_core::support::validate_request(request, &request.context)?;
    id(&request.customer_id)?;
    let result = match &request.action {
        SupportAction::WidgetSession => return Err("Support session is managed by Bridge".into()),
        SupportAction::ReferralCopy => return Err("Use the public Core policy read".into()),
        SupportAction::DiscardSend { .. } => {
            return Err("Local support outbox action required".into());
        }
        SupportAction::Files { request: action } => SupportResult::Files {
            value: Box::new(crate::support_files::command(client, token, request, action).await?),
        },
        SupportAction::Feed { request: action } => SupportResult::Feed {
            value: Box::new(
                crate::feed::command(client, token, &request.request_id, action).await?,
            ),
        },
        SupportAction::Referral { request: action } => SupportResult::Referral {
            value: Box::new(
                crate::referrals::command(client, token, &request.request_id, action).await?,
            ),
        },
        SupportAction::Ticket { ticket_id } => {
            id(ticket_id)?;
            let ticket: SupportTicket = client
                .request(
                    Method::GET,
                    &format!("/v1/support/widget/tickets/{ticket_id}"),
                    None,
                    None,
                    Some(token),
                )
                .await?;
            if ticket.id != *ticket_id {
                return Err("Support returned a different ticket".into());
            }
            tickets(
                Tickets {
                    items: vec![ticket],
                    next_cursor: None,
                },
                None,
            )?
        }
        SupportAction::Tickets { after } => {
            if let Some(cursor) = after {
                id(cursor)?;
            }
            let path = after
                .as_ref()
                .map_or("/v1/support/widget/tickets?limit=20".into(), |cursor| {
                    format!("/v1/support/widget/tickets?limit=20&after={cursor}")
                });
            let page: Tickets = client
                .request(Method::GET, &path, None, None, Some(token))
                .await?;
            tickets(page, after.as_deref())?
        }
        SupportAction::Messages { ticket_id, after } => {
            id(ticket_id)?;
            if let Some(cursor) = after
                && sequence(cursor)? == 0
            {
                return Err("Invalid support cursor".into());
            }
            let path = after.as_ref().map_or(
                format!("/v1/support/widget/tickets/{ticket_id}/messages?limit={SUPPORT_MESSAGE_PAGE_SIZE}"),
                |cursor| {
                    format!(
                        "/v1/support/widget/tickets/{ticket_id}/messages?limit={SUPPORT_MESSAGE_PAGE_SIZE}&after={cursor}"
                    )
                },
            );
            let page: Messages = client
                .request(Method::GET, &path, None, None, Some(token))
                .await?;
            messages(page, ticket_id, after.as_deref())?
        }
        SupportAction::Send {
            ticket_id,
            text,
            attachment_ids,
        } => {
            if let Some(ticket) = ticket_id {
                id(ticket)?;
            }
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            widget_receipt(client.request(
                Method::POST,
                "/v1/support/widget/messages",
                Some(&request.request_id),
                Some(&serde_json::json!({
                    "text": text, "attachmentIds": attachment_ids, "diagnostics": crate::widget::diagnostics(),
                })),
                Some(token),
            ).await?)?
        }
        SupportAction::RecoverSend { submission_key } => widget_receipt(
            client
                .request(
                    Method::GET,
                    &format!("/v1/support/widget/submissions/{submission_key}"),
                    None,
                    None,
                    Some(token),
                )
                .await?,
        )?,
        SupportAction::Change { .. } => {
            return Err("Support statuses are managed in HelpDesk".into());
        }
        SupportAction::Read {
            ticket_id,
            sequence: cursor,
        } => {
            id(ticket_id)?;
            sequence(cursor)?;
            let accepted: serde_json::Value = client
                .request(
                    Method::POST,
                    &format!("/v1/support/widget/tickets/{ticket_id}/read"),
                    Some(&request.request_id),
                    Some(&serde_json::json!({"sequence":cursor})),
                    Some(token),
                )
                .await?;
            if accepted["accepted"] != true {
                return Err("Core has not confirmed the support read".into());
            }
            SupportResult::Accepted {
                operation_id: request.request_id.clone(),
            }
        }
        SupportAction::TopupQuote {
            currency,
            amount,
            beta_payment,
        } => {
            let (method, field) = match currency.as_str() {
                "RUB" => ("rub", "amountRub"),
                "USD" => ("crypto", "amountUsd"),
                _ => return Err("Invalid top-up currency".into()),
            };
            let mut body = serde_json::json!({"method":method, (field):amount});
            if *beta_payment == Some(true) {
                body["betaPayment"] = serde_json::json!(true);
            }
            let accepted: OperationReceipt = client
                .request(
                    Method::POST,
                    "/v1/topups/quotes",
                    Some(&request.request_id),
                    Some(&body),
                    Some(token),
                )
                .await?;
            operation_id(&accepted.operation_id)?;
            let op = operation(client, token, &accepted.operation_id).await?;
            let result = completed(op)?;
            let confirmed_beta = result.get("betaPayment").and_then(|value| value.as_bool());
            if confirmed_beta.unwrap_or(false) != beta_payment.unwrap_or(false) {
                return Err("Core returned a different checkout mode".into());
            }
            SupportResult::TopupQuote {
                operation_id: accepted.operation_id,
                quote_id: value_string(&result, "quoteId")?,
                paid_usd: value_string(&result, "paidUsd")?,
                credit_usd: value_string(&result, "creditUsd")?,
                bonus_usd: result
                    .get("bonusUsd")
                    .map(|_| value_string(&result, "bonusUsd"))
                    .transpose()?,
                payment_currency: value_string(&result, "paymentCurrency")?,
                payment_amount: value_string(&result, "paymentAmount")?,
                expires_at: value_string(&result, "expiresAt")?,
                policy_revision: value_string(&result, "policyRevision")?,
                tos_revision: value_string(&result, "tosRevision")?,
                beta_payment: confirmed_beta,
            }
        }
        SupportAction::TopupPolicy => {
            let policy: Policy = client
                .request(Method::GET, "/v1/topups/policy", None, None, Some(token))
                .await?;
            if !policy.enabled && !policy.rub_enabled && policy.beta_payment_enabled != Some(true) {
                return Err("Top-ups are currently unavailable".into());
            }
            let tos_url = policy.tos_url.ok_or("Top-up terms are unavailable")?;
            let checkout_origin = policy
                .checkout_origin
                .ok_or("Checkout origin unavailable")?;
            https_url(&tos_url, None)?;
            https_url(&checkout_origin, None)?;
            let min_paid_usd = policy.min_paid_usd;
            let max_paid_usd = policy.max_paid_usd;
            if policy.enabled {
                decimal(
                    min_paid_usd
                        .as_deref()
                        .ok_or("Top-up minimum unavailable")?,
                )?;
                decimal(
                    max_paid_usd
                        .as_deref()
                        .ok_or("Top-up maximum unavailable")?,
                )?;
            }
            if policy.tos_revision.is_empty() || policy.tos_revision.len() > 128 {
                return Err("Invalid top-up policy".into());
            }
            let amount_options = policy.amount_options.filter(|options| {
                min_paid_usd
                    .as_deref()
                    .and_then(checkout_atoms)
                    .zip(max_paid_usd.as_deref().and_then(checkout_atoms))
                    .is_some_and(|(min, max)| valid_usd_presets(options, min, max).is_some())
            });
            let rub_amount_options = policy
                .rub_amount_options
                .filter(|options| valid_rub_presets(options).is_some());
            SupportResult::TopupPolicy {
                rub_enabled: policy.rub_enabled,
                prefer_rub: policy.prefer_rub,
                usd_enabled: policy.enabled,
                beta_payment_enabled: policy.beta_payment_enabled,
                amount_options,
                rub_amount_options,
                tos_revision: policy.tos_revision,
                tos_url,
                checkout_origin,
                min_paid_usd,
                max_paid_usd,
            }
        }
        SupportAction::TopupOrder {
            quote_id,
            tos_revision,
        } => {
            let accepted: OperationReceipt = client
                .request(
                    Method::POST,
                    "/v1/topups/orders",
                    Some(&request.request_id),
                    Some(&serde_json::json!({"quoteId":quote_id,"tosRevision":tos_revision})),
                    Some(token),
                )
                .await?;
            operation_id(&accepted.operation_id)?;
            let op = operation(client, token, &accepted.operation_id).await?;
            let result = completed(op)?;
            SupportResult::TopupOrder {
                operation_id: accepted.operation_id,
                order_id: value_string(&result, "orderId")?,
            }
        }
        SupportAction::TopupAttempt {
            order_id,
            expected_revision,
        } => {
            let accepted: OperationReceipt = client
                .request(
                    Method::POST,
                    &format!("/v1/topups/orders/{order_id}/attempts"),
                    Some(&request.request_id),
                    Some(&serde_json::json!({"expectedRevision":expected_revision})),
                    Some(token),
                )
                .await?;
            operation_id(&accepted.operation_id)?;
            let op = operation(client, token, &accepted.operation_id).await?;
            if ["rejected"].contains(&op.state.as_str()) {
                return Err("Core payment attempt requires review".into());
            }
            let order: OrderView = client
                .request(
                    Method::GET,
                    &format!("/v1/topups/orders/{order_id}"),
                    None,
                    None,
                    Some(token),
                )
                .await?;
            if order.id != *order_id {
                return Err("Core returned a different top-up order".into());
            }
            let attempt = order.attempts.first();
            SupportResult::TopupAttempt {
                operation_id: Some(accepted.operation_id),
                attempt_state: attempt.map(|a| a.state.clone()),
                order_id: order.id,
                attempt_id: attempt.map(|a| a.id.clone()),
                state: order.state,
                checkout_url: attempt.and_then(|a| a.checkout_url.clone()),
                revision: order.revision,
                paid_usd: order.paid_usd,
                credit_usd: order.credit_usd,
                payment_currency: order.payment_currency,
                payment_amount: order.payment_amount,
                expires_at: order.expires_at,
                invoice_expires_at: order.invoice_expires_at,
            }
        }
        SupportAction::TopupRead { order_id } | SupportAction::TopupOpen { order_id } => {
            let order = read_topup(client, token, order_id).await?;
            let attempt = order.attempts.first();
            SupportResult::TopupAttempt {
                operation_id: None,
                attempt_state: attempt.map(|a| a.state.clone()),
                order_id: order.id,
                attempt_id: attempt.map(|a| a.id.clone()),
                state: order.state,
                checkout_url: attempt.and_then(|a| a.checkout_url.clone()),
                revision: order.revision,
                paid_usd: order.paid_usd,
                credit_usd: order.credit_usd,
                payment_currency: order.payment_currency,
                payment_amount: order.payment_amount,
                expires_at: order.expires_at,
                invoice_expires_at: order.invoice_expires_at,
            }
        }
        SupportAction::TopupList { cursor } => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Page {
                items: Vec<bridge_core::support::RecoverableTopup>,
                next_cursor: Option<String>,
            }
            let path = cursor
                .as_ref()
                .map_or("/v1/topups/orders?limit=50".to_owned(), |value| {
                    format!("/v1/topups/orders?limit=50&cursor={value}")
                });
            let page: Page = client
                .request_outcome(Method::GET, &path, None, None, Some(token))
                .await
                .map_err(|failure| {
                    if failure.status == Some(404) {
                        "Core payment recovery is unavailable. New checkout is paused; contact support or retry after Core is updated.".to_owned()
                    } else {
                        failure.message
                    }
                })?;
            if page.items.iter().any(|item| {
                id(&item.id).is_err()
                    || decimal(&item.payment_amount).is_err()
                    || timestamp(&item.created_at).is_err()
                    || !["RUB", "USD"].contains(&item.payment_currency.as_str())
            }) || page
                .next_cursor
                .as_ref()
                .is_some_and(|value| id(value).is_err())
            {
                return Err("Invalid Core top-up recovery list".into());
            }
            SupportResult::TopupList {
                items: page.items,
                next_cursor: page.next_cursor,
            }
        }
        SupportAction::TopupHistory { after } => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Page {
                items: Vec<Item>,
                next_cursor: Option<String>,
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Item {
                id: String,
                source: String,
                amount_usd: String,
                state: String,
                created_at: String,
                application: Option<Application>,
                #[serde(default)]
                payment: Option<Payment>,
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Application {
                receipt_id: String,
                applied_at: String,
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Payment {
                currency: String,
                amount: String,
                order_state: String,
                order_created_at: String,
            }
            let path = after
                .as_ref()
                .map_or("/v1/credits?limit=50".to_owned(), |value| {
                    format!("/v1/credits?limit=50&after={value}")
                });
            let page: Page = client
                .request_outcome(Method::GET, &path, None, None, Some(token))
                .await
                .map_err(|failure| failure.message)?;
            if page.items.iter().any(|item| {
                id(&item.id).is_err()
                    || item.source.is_empty()
                    || item.source.len() > 64
                    || decimal(&item.amount_usd).is_err()
                    || !["pending", "applied", "unknown", "rejected"].contains(&item.state.as_str())
                    || timestamp(&item.created_at).is_err()
                    || item.application.as_ref().is_some_and(|application| {
                        application.receipt_id.is_empty()
                            || application.receipt_id.len() > 256
                            || timestamp(&application.applied_at).is_err()
                    })
                    || item.payment.as_ref().is_some_and(|payment| {
                        !["RUB", "USD"].contains(&payment.currency.as_str())
                            || decimal(&payment.amount).is_err()
                            || ![
                                "awaiting_payment",
                                "invoice_pending",
                                "credit_pending",
                                "credited",
                                "needs_review",
                                "expired",
                                "cancelled",
                            ]
                            .contains(&payment.order_state.as_str())
                            || timestamp(&payment.order_created_at).is_err()
                    })
            }) || page
                .next_cursor
                .as_ref()
                .is_some_and(|value| id(value).is_err())
            {
                return Err("Invalid Core credit history".into());
            }
            SupportResult::TopupHistory {
                items: page
                    .items
                    .into_iter()
                    .map(|item| {
                        let (receipt_id, applied_at) = item
                            .application
                            .map(|application| {
                                (Some(application.receipt_id), Some(application.applied_at))
                            })
                            .unwrap_or_default();
                        TopupCreditHistoryItem {
                            id: item.id,
                            source: item.source,
                            amount_usd: item.amount_usd,
                            state: item.state,
                            created_at: item.created_at,
                            receipt_id,
                            applied_at,
                            payment: item.payment.map(|payment| TopupHistoryPayment {
                                currency: payment.currency,
                                amount: payment.amount,
                                order_state: payment.order_state,
                                order_created_at: payment.order_created_at,
                            }),
                        }
                    })
                    .collect(),
                next_cursor: page.next_cursor,
            }
        }
        SupportAction::TopupRecovery { .. }
        | SupportAction::TopupSelect { .. }
        | SupportAction::TopupLeave { .. }
        | SupportAction::TopupForget => {
            return Err("Checkout recovery must run in Bridge helper".into());
        }
    };
    validate_topup(&result)?;
    if let SupportResult::TopupAttempt {
        checkout_url: Some(url),
        ..
    } = &result
    {
        let policy: Policy = client
            .request(Method::GET, "/v1/topups/policy", None, None, Some(token))
            .await?;
        https_url(
            url,
            Some(
                &policy
                    .checkout_origin
                    .ok_or("Checkout origin unavailable")?,
            ),
        )?;
        if matches!(&request.action, SupportAction::TopupOpen { .. })
            && !matches!(&result, SupportResult::TopupAttempt { state, attempt_state: Some(attempt), .. }
                if state == "awaiting_payment" && attempt == "open")
        {
            return Err("Checkout page is not available for this order".into());
        }
    }
    if matches!(&request.action, SupportAction::TopupOpen { .. })
        && !matches!(
            &result,
            SupportResult::TopupAttempt {
                checkout_url: Some(_),
                ..
            }
        )
    {
        return Err("Checkout page is not ready".into());
    }
    Ok(SupportReply {
        customer_id: request.customer_id.clone(),
        request_id: request.request_id.clone(),
        result,
    })
}

async fn read_topup(client: &CoreClient, token: &str, order_id: &str) -> Result<OrderView, String> {
    id(order_id)?;
    let order: OrderView = client
        .request(
            Method::GET,
            &format!("/v1/topups/orders/{order_id}"),
            None,
            None,
            Some(token),
        )
        .await?;
    if order.id != order_id {
        return Err("Core returned a different top-up order".into());
    }
    Ok(order)
}

/// Read the exact owned order and match its merchant attempt, even if it is no longer current.
pub async fn payment_return_state(
    client: &CoreClient,
    token: &str,
    order_id: &str,
    attempt_id: &str,
) -> Result<String, String> {
    let order = read_topup(client, token, order_id).await?;
    if !order
        .attempts
        .iter()
        .any(|attempt| attempt.id == attempt_id)
    {
        return Err("Core returned a different payment attempt".into());
    }
    if !valid_order_state(&order.state) {
        return Err("Invalid Core order state".into());
    }
    Ok(order.state)
}

/// Only plain Pay links get a browser return fragment. Other legacy rails are unchanged.
pub fn with_pay_return(url: &str, fragment: &str) -> Option<String> {
    let mut parsed = url::Url::parse(url).ok()?;
    let (route, token) = parsed.path().strip_prefix('/')?.split_once('/')?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !matches!(route, "pay" | "checkout")
        || token.len() != 43
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return None;
    }
    parsed.set_fragment(Some(fragment));
    Some(parsed.into())
}

#[cfg(windows)]
pub fn open_checkout_browser(url: &str) -> Result<(), String> {
    use std::ptr::null;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let file: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    // ShellExecuteW reports whether Windows accepted the handoff to the URL handler.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            null(),
            file.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err("System browser rejected checkout".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn open_checkout_browser(url: &str) -> Result<(), String> {
    if !std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .map_err(|_| "System browser unavailable")?
        .success()
    {
        return Err("System browser rejected checkout".into());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn open_checkout_browser(_url: &str) -> Result<(), String> {
    Err("System browser checkout requires macOS or Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        routing::{get, post},
    };
    use bridge_core::{Context, HostId, InstallationId};

    #[tokio::test]
    async fn payment_return_reads_an_owned_order_and_the_exact_attempt() {
        let app = Router::new().route(
            "/v1/topups/orders/123e4567-e89b-12d3-a456-426614174000",
            get(|headers: HeaderMap| async move {
                assert_eq!(
                    headers.get("authorization").unwrap(),
                    "Bearer fixture-session"
                );
                Json(serde_json::json!({
                    "id": "123e4567-e89b-12d3-a456-426614174000", "state": "credit_pending", "revision": 3,
                    "paidUsd": "20", "creditUsd": "20.4", "paymentCurrency": "USD",
                    "paymentAmount": "20", "expiresAt": "2026-11-26T12:00:00Z",
                    "attempts": [{ "id": "newer-attempt", "state": "open" }, {
                        "id": "returned-attempt", "state": "paid"
                    }]
                }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        assert_eq!(
            payment_return_state(
                &client,
                "fixture-session",
                "123e4567-e89b-12d3-a456-426614174000",
                "returned-attempt"
            )
            .await
            .unwrap(),
            "credit_pending"
        );
        assert!(
            payment_return_state(
                &client,
                "fixture-session",
                "123e4567-e89b-12d3-a456-426614174000",
                "other-attempt"
            )
            .await
            .is_err()
        );
        server.abort();
    }

    #[test]
    fn core_checkout_presets_keep_exact_bonus_and_allow_legacy_policy() {
        let mut policy = serde_json::json!({
            "enabled": true,
            "rubEnabled": false,
            "tosRevision": "1",
            "minPaidUsd": "3",
            "maxPaidUsd": "500",
        });
        let legacy: Policy = serde_json::from_value(policy.clone()).unwrap();
        assert!(legacy.amount_options.is_none());
        assert!(legacy.rub_amount_options.is_none());
        policy["amountOptions"] = serde_json::json!([
            {"amountUsd":"3","creditUsd":"3.06","bonusUsd":"0.06"},
            {"amountUsd":"50","creditUsd":"51.250000000000000001","bonusUsd":"1.250000000000000001"},
            {"amountUsd":"500","creditUsd":"525","bonusUsd":"25"},
        ]);
        policy["rubAmountOptions"] = serde_json::json!([{"amountRub":"250","basedOnUsd":"3"}]);
        let current: Policy = serde_json::from_value(policy).unwrap();
        let mut options = current.amount_options.unwrap();
        let min = checkout_atoms("3").unwrap();
        let max = checkout_atoms("500").unwrap();
        assert!(valid_usd_presets(&options, min, max).is_some());
        assert!(valid_rub_presets(&current.rub_amount_options.unwrap()).is_some());
        options[1].bonus_usd = "1.25".into();
        assert!(valid_usd_presets(&options, min, max).is_none());
    }

    #[tokio::test]
    async fn core_checkout_projects_bonus_from_completed_quote_operation() {
        const OP: &str = "22222222-2222-4222-8222-222222222222";
        let location = format!("/v1/operations/{OP}");
        let router = Router::new()
            .route(
                "/v1/topups/quotes",
                post(|Json(body): Json<serde_json::Value>| async move {
                    assert_eq!(body, serde_json::json!({"method":"crypto","amountUsd":"3.01","betaPayment":true}));
                    (
                        StatusCode::ACCEPTED,
                        Json(serde_json::json!({
                            "operationId":OP,"location":format!("/v1/operations/{OP}"),"state":"pending"
                        })),
                    )
                }),
            )
            .route(
                &location,
                get(|| async {
                    Json(serde_json::json!({
                        "operationId":OP,"location":format!("/v1/operations/{OP}"),"state":"succeeded",
                        "result":{
                            "quoteId":"33333333-3333-4333-8333-333333333333",
                            "paymentAmount":"3.01","paymentCurrency":"USD",
                            "paidUsd":"3.01","creditUsd":"3.0702","bonusUsd":"0.0602",
                            "betaPayment":true,
                            "expiresAt":"2026-11-20T00:00:00Z","policyRevision":"1","tosRevision":"1"
                        }
                    }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let request = SupportRequest {
            api_version: 1,
            context: Context {
                installation_id: InstallationId("test".into()),
                host_id: HostId("test".into()),
                thread_id: None,
                session_id: None,
                process_generation: 1,
                target_id: None,
                renderer_generation: None,
            },
            customer_id: "11111111-1111-4111-8111-111111111111".into(),
            request_id: "topup-quote-12345678901234567890".into(),
            action: SupportAction::TopupQuote {
                currency: "USD".into(),
                amount: "3.01".into(),
                beta_payment: Some(true),
            },
        };
        let mut result = command(&client, "private-token", &request)
            .await
            .unwrap()
            .result;
        let SupportResult::TopupQuote {
            bonus_usd,
            beta_payment,
            ..
        } = &mut result
        else {
            panic!("expected a checkout quote");
        };
        assert_eq!(bonus_usd.as_deref(), Some("0.0602"));
        assert_eq!(*beta_payment, Some(true));
        *bonus_usd = Some("0.06".into());
        assert_eq!(
            validate_topup(&result).unwrap_err(),
            "Invalid Core quote bonus"
        );
        server.abort();
    }

    #[test]
    fn closed_order_states_are_valid_for_checkout_recovery() {
        for state in ["expired", "cancelled"] {
            let result = SupportResult::TopupAttempt {
                operation_id: None,
                attempt_state: None,
                order_id: "11111111-1111-4111-8111-111111111111".into(),
                attempt_id: None,
                state: state.into(),
                checkout_url: None,
                revision: 2,
                paid_usd: "20".into(),
                credit_usd: "20".into(),
                payment_currency: "USD".into(),
                payment_amount: "20.00".into(),
                expires_at: "2026-11-13T00:00:00Z".into(),
                invoice_expires_at: None,
            };
            assert!(validate_topup(&result).is_ok());
        }
    }

    #[tokio::test]
    async fn absent_recovery_route_blocks_checkout_with_a_clear_error() {
        async fn missing(headers: HeaderMap) -> (StatusCode, Json<serde_json::Value>) {
            assert_eq!(headers["authorization"], "Bearer private-token");
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":{"code":"not_found"}})),
            )
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route("/v1/topups/orders", get(missing)),
            )
            .await
            .unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let request = SupportRequest {
            api_version: 1,
            context: Context {
                installation_id: InstallationId("test".into()),
                host_id: HostId("test".into()),
                thread_id: None,
                session_id: None,
                process_generation: 1,
                target_id: None,
                renderer_generation: None,
            },
            customer_id: "11111111-1111-4111-8111-111111111111".into(),
            request_id: "topup-list-12345678901234567890".into(),
            action: SupportAction::TopupList { cursor: None },
        };
        let error = match command(&client, "private-token", &request).await {
            Ok(_) => panic!("missing recovery route must block checkout"),
            Err(error) => error,
        };
        assert!(error.contains("New checkout is paused"));
        assert!(!error.contains("not_found"));
        server.abort();
    }

    #[tokio::test]
    async fn credit_history_returns_validated_topup_payment_details() {
        async fn history(
            headers: HeaderMap,
            axum::extract::Query(query): axum::extract::Query<
                std::collections::HashMap<String, String>,
            >,
        ) -> Json<serde_json::Value> {
            assert_eq!(headers["authorization"], "Bearer private-token");
            assert_eq!(query.get("limit").map(String::as_str), Some("50"));
            Json(serde_json::json!({
                "items": [{
                    "id": "22222222-2222-4222-8222-222222222222",
                    "source": "paid_topup",
                    "amountUsd": "22.5",
                    "state": "applied",
                    "createdAt": "2026-11-19T10:00:00Z",
                    "application": {
                        "receiptId": "receipt-1",
                        "appliedAt": "2026-11-19T10:00:02Z"
                    },
                    "payment": {
                        "currency": "RUB",
                        "amount": "125.00",
                        "orderState": "credited",
                        "orderCreatedAt": "2026-11-19T09:59:00Z"
                    }
                }],
                "nextCursor": null
            }))
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/v1/credits", get(history)))
                .await
                .unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let request = SupportRequest {
            api_version: 1,
            context: Context {
                installation_id: InstallationId("test".into()),
                host_id: HostId("test".into()),
                thread_id: None,
                session_id: None,
                process_generation: 1,
                target_id: None,
                renderer_generation: None,
            },
            customer_id: "11111111-1111-4111-8111-111111111111".into(),
            request_id: "credit-history-12345678901234567890".into(),
            action: SupportAction::TopupHistory { after: None },
        };
        let reply = command(&client, "private-token", &request).await.unwrap();
        let SupportResult::TopupHistory { items, next_cursor } = reply.result else {
            panic!("expected credit history");
        };
        assert!(next_cursor.is_none());
        assert_eq!(items[0].source, "paid_topup");
        assert_eq!(items[0].amount_usd, "22.5");
        assert_eq!(items[0].payment.as_ref().unwrap().amount, "125.00");
        server.abort();
    }

    #[tokio::test]
    async fn pending_checkout_ignores_provider_options_and_returns_owned_status() {
        const ORDER: &str = "33333333-3333-4333-8333-333333333333";
        const OP: &str = "44444444-4444-4444-8444-444444444444";
        async fn submit(
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            assert_eq!(headers["authorization"], "Bearer private-token");
            assert_eq!(
                headers["idempotency-key"],
                "topup-attempt-12345678901234567890"
            );
            assert_eq!(body["expectedRevision"], 7);
            Json(
                serde_json::json!({"operationId":OP,"state":"pending","location":format!("/v1/operations/{OP}")}),
            )
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let routes = Router::new()
                .route(&format!("/v1/topups/orders/{ORDER}/attempts"), post(submit))
                .route(&format!("/v1/operations/{OP}"), get(|| async {Json(serde_json::json!({"operationId":OP,"state":"pending","location":format!("/v1/operations/{OP}"),"result":null}))}))
                .route(
                    &format!("/v1/topups/orders/{ORDER}"),
                    get(|| async {
                        Json(serde_json::json!({
                            "id": ORDER,
                            "state": "invoice_pending",
                            "revision": 8,
                            "paidUsd": "20",
                            "creditUsd": "20",
                            "paymentCurrency": "USD",
                            "paymentAmount": "20.00",
                            "expiresAt": "2026-10-23T22:00:00Z",
                            "attempts": [{
                                "id": OP,
                                "state": "pending",
                                "checkoutUrl": null,
                                "providerSnapshot": {
                                    "paymentOptions": [{"asset": "BTC", "network": "Bitcoin"}]
                                }
                            }]
                        }))
                    }),
                );
            axum::serve(listener, routes).await.unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let request = SupportRequest {
            api_version: 1,
            context: Context {
                installation_id: InstallationId("test".into()),
                host_id: HostId("test".into()),
                thread_id: None,
                session_id: None,
                process_generation: 1,
                target_id: None,
                renderer_generation: None,
            },
            customer_id: "11111111-1111-4111-8111-111111111111".into(),
            request_id: "topup-attempt-12345678901234567890".into(),
            action: SupportAction::TopupAttempt {
                order_id: ORDER.into(),
                expected_revision: 7,
            },
        };
        let reply = command(&client, "private-token", &request).await.unwrap();
        let SupportResult::TopupAttempt {
            state,
            operation_id,
            checkout_url,
            attempt_state,
            ..
        } = reply.result
        else {
            panic!("Expected checkout status");
        };
        assert_eq!(state, "invoice_pending");
        assert_eq!(operation_id.as_deref(), Some(OP));
        assert_eq!(attempt_state.as_deref(), Some("pending"));
        assert!(checkout_url.is_none());
        let read = SupportRequest {
            action: SupportAction::TopupRead {
                order_id: ORDER.into(),
            },
            ..request
        };
        let reply = command(&client, "private-token", &read).await.unwrap();
        assert!(matches!(
            reply.result,
            SupportResult::TopupAttempt {
                operation_id: None,
                ..
            }
        ));
        server.abort();
    }

    #[tokio::test]
    async fn support_send_and_restart_recovery_return_the_same_private_receipt() {
        const OP: &str = "44444444-4444-4444-8444-444444444444";
        const TICKET: &str = "22222222-2222-4222-8222-222222222222";
        const MESSAGE: &str = "33333333-3333-4333-8333-333333333333";
        const KEY: &str = "support-send-12345678901234567890";
        async fn submit(
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            assert_eq!(headers["idempotency-key"], KEY);
            assert_eq!(headers["authorization"], "Bearer session-token");
            assert_eq!(body["text"], "private reply");
            assert!(body["diagnostics"]["version"].is_string());
            Json(
                serde_json::json!({"state":"succeeded","operationId":OP,"ticketId":TICKET,"messageId":MESSAGE,"sequence":"2"}),
            )
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new()
                .route("/v1/support/widget/messages", post(submit))
                .route(&format!("/v1/support/widget/submissions/{KEY}"), get(|| async {Json(serde_json::json!({"state":"succeeded","operationId":OP,"ticketId":TICKET,"messageId":MESSAGE,"sequence":"2"}))})))
                .await.unwrap();
        });
        let client = CoreClient::new(&format!("http://{address}")).unwrap();
        let request = SupportRequest {
            api_version: 1,
            context: Context {
                installation_id: InstallationId("test".into()),
                host_id: HostId("test".into()),
                thread_id: None,
                session_id: None,
                process_generation: 1,
                target_id: None,
                renderer_generation: None,
            },
            customer_id: "11111111-1111-4111-8111-111111111111".into(),
            request_id: KEY.into(),
            action: SupportAction::Send {
                attachment_ids: vec![],
                ticket_id: None,
                text: "private reply".into(),
            },
        };
        for action in [
            request.action.clone(),
            SupportAction::RecoverSend {
                submission_key: KEY.into(),
            },
        ] {
            let reply = command(
                &client,
                "session-token",
                &SupportRequest {
                    action,
                    ..request.clone()
                },
            )
            .await
            .unwrap();
            assert!(
                matches!(reply.result, SupportResult::Sent {ticket_id, message_id, sequence, ..} if ticket_id == TICKET && message_id == MESSAGE && sequence == "2")
            );
        }
        server.abort();
    }

    #[test]
    fn widget_history_projects_file_metadata_without_rejecting_the_page() {
        let file = |id: &str, bytes: String| {
            serde_json::json!({
                "id": id,
                "filename": "report.pdf",
                "bytes": bytes,
                "contentType": "application/pdf",
                "state": "ready",
                "thumbnail": null,
                "rejectionCode": null
            })
        };
        let page: Messages = serde_json::from_value(serde_json::json!({
            "items": [{
                "id": "00000000-0000-4000-8000-000000000001",
                "sequence": "1",
                "authorType": "staff",
                "text": "Here are the reports.",
                "createdAt": "2026-11-24T10:00:00Z",
                "visibility": "public",
                "deliveryState": "received",
                "attachments": [
                    file("00000000-0000-4000-8000-000000000002", "4096".into()),
                    file("00000000-0000-4000-8000-000000000003", (MAX_FILE_BYTES + 1).to_string())
                ]
            }],
            "nextCursor": null
        }))
        .unwrap();
        let SupportResult::Messages { items, .. } = messages(page, "ticket", None).unwrap() else {
            panic!("Expected messages");
        };
        assert_eq!(items[0].text, "Here are the reports.");
        let attachments = &items[0].attachments;
        assert_eq!(attachments[0].expected_bytes.as_deref(), Some("4096"));
        assert_eq!(attachments[0].content_type, "application/pdf");
        assert_eq!(attachments[0].state, "ready");
        assert_eq!(attachments[1].state, "rejected");
        assert_eq!(
            attachments[1].rejection_code.as_deref(),
            Some("file_size_exceeded")
        );
    }

    #[test]
    fn support_history_preserves_full_messages_and_rejects_private_or_regressing_pages() {
        let message = |sequence: &str, visibility: &str, text: String| Message {
            id: format!(
                "00000000-0000-4000-8000-{:012}",
                sequence.parse::<u64>().unwrap()
            ),
            sequence: sequence.into(),
            author_type: "staff".into(),
            text,
            created_at: "2026-10-23T10:00:00Z".into(),
            delivery_state: "received".into(),
            attachments: vec![],
            visibility: Some(visibility.into()),
        };
        assert!(
            messages(
                Messages {
                    items: vec![message("1", "internal", "private note".into())],
                    next_cursor: None
                },
                "ticket",
                None
            )
            .is_err()
        );
        assert!(
            messages(
                Messages {
                    items: vec![message("1", "public", "reply".into())],
                    next_cursor: None
                },
                "ticket",
                Some("1")
            )
            .is_err()
        );
        let text = "😃".repeat(8000);
        let result = messages(
            Messages {
                items: vec![
                    message("1", "public", text.clone()),
                    message("2", "public", text.clone()),
                ],
                next_cursor: None,
            },
            "ticket",
            None,
        )
        .unwrap();
        let SupportResult::Messages {
            items, next_cursor, ..
        } = result
        else {
            panic!("Expected messages");
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text, text);
        assert_eq!(next_cursor.as_deref(), Some("1"));
    }

    #[test]
    fn checkout_urls_and_amounts_fail_closed() {
        for url in [
            "http://pay.test/invoice",
            "https://pay.test.evil/invoice",
            "https://user:pass@pay.test/invoice",
        ] {
            assert!(https_url(url, Some("https://pay.test")).is_err());
        }
        assert!(
            https_url(
                "https://pay.test/invoice?token=secret",
                Some("https://pay.test")
            )
            .is_ok()
        );
        for amount in ["", "1.2.3", "-1", "1e2", "2."] {
            assert!(decimal(amount).is_err());
        }
        assert!(decimal("100000.010000000000000001").is_ok());
    }
}

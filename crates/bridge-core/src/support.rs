//! Private, transient support content. Never store message text in operations or snapshots.
use crate::*;

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct SupportRequest {
    pub api_version: u8,
    pub context: Context,
    pub customer_id: String,
    pub request_id: String,
    pub action: SupportAction,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum SupportAction {
    WidgetSession,
    ReferralCopy,
    Files {
        request: crate::support_files::FileAction,
    },
    Feed {
        request: feed::FeedAction,
    },
    Referral {
        request: referrals::ReferralAction,
    },
    Ticket {
        ticket_id: String,
    },
    Tickets {
        after: Option<String>,
    },
    Messages {
        ticket_id: String,
        after: Option<String>,
    },
    Send {
        ticket_id: Option<String>,
        text: String,
        #[serde(default)]
        attachment_ids: Vec<String>,
    },
    RecoverSend {
        submission_key: String,
    },
    /// Forget only a local outgoing draft; never delete a delivered Core message.
    DiscardSend {
        submission_key: String,
    },
    Change {
        ticket_id: String,
        expected_revision: u32,
        state: String,
    },
    Read {
        ticket_id: String,
        sequence: String,
    },
    TopupQuote {
        currency: String,
        amount: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        beta_payment: Option<bool>,
    },
    TopupPolicy,
    TopupOrder {
        quote_id: String,
        tos_revision: String,
    },
    TopupAttempt {
        order_id: String,
        expected_revision: u32,
    },
    TopupRead {
        order_id: String,
    },
    TopupOpen {
        order_id: String,
    },
    TopupRecovery {
        currency: String,
        legacy: Option<String>,
    },
    TopupSelect {
        order_id: String,
    },
    TopupLeave {
        order_id: String,
    },
    TopupForget,
    TopupList {
        cursor: Option<String>,
    },
    TopupHistory {
        after: Option<String>,
    },
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckoutJournalView {
    pub currency: String,
    pub amount: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub beta_payment: Option<bool>,
    pub quote_id: Option<String>,
    pub tos_revision: Option<String>,
    pub order_id: Option<String>,
    pub expected_revision: Option<u32>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoverableTopup {
    pub id: String,
    pub state: String,
    pub revision: u32,
    pub created_at: String,
    pub payment_currency: String,
    pub payment_amount: String,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TopupHistoryPayment {
    pub currency: String,
    pub amount: String,
    pub order_state: String,
    pub order_created_at: String,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TopupAmountOption {
    pub amount_usd: String,
    pub credit_usd: String,
    pub bonus_usd: String,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RubTopupAmountOption {
    pub amount_rub: String,
    pub based_on_usd: String,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TopupCreditHistoryItem {
    pub id: String,
    pub source: String,
    pub amount_usd: String,
    pub state: String,
    pub created_at: String,
    pub receipt_id: Option<String>,
    pub applied_at: Option<String>,
    pub payment: Option<TopupHistoryPayment>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct SupportReply {
    pub customer_id: String,
    pub request_id: String,
    pub result: SupportResult,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SupportResult {
    WidgetSession {
        owner_id: String,
    },
    ReferralCopy {
        value: referrals::ReferralCopy,
    },
    Files {
        value: Box<crate::support_files::FileResult>,
    },
    Feed {
        value: Box<feed::FeedResult>,
    },
    Referral {
        value: Box<referrals::ReferralResult>,
    },
    Tickets {
        items: Vec<SupportTicket>,
        next_cursor: Option<String>,
    },
    Messages {
        ticket_id: String,
        items: Vec<SupportMessage>,
        next_cursor: Option<String>,
    },
    Accepted {
        operation_id: String,
    },
    PendingSend {
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        notice: Option<String>,
    },
    Sent {
        operation_id: String,
        ticket_id: String,
        message_id: String,
        sequence: String,
    },
    TopupQuote {
        operation_id: String,
        quote_id: String,
        paid_usd: String,
        credit_usd: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        bonus_usd: Option<String>,
        payment_currency: String,
        payment_amount: String,
        expires_at: String,
        policy_revision: String,
        tos_revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        beta_payment: Option<bool>,
    },
    TopupPolicy {
        rub_enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        prefer_rub: Option<bool>,
        usd_enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        beta_payment_enabled: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        amount_options: Option<Vec<TopupAmountOption>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        rub_amount_options: Option<Vec<RubTopupAmountOption>>,
        tos_revision: String,
        tos_url: String,
        checkout_origin: String,
        min_paid_usd: Option<String>,
        max_paid_usd: Option<String>,
    },
    TopupOrder {
        operation_id: String,
        order_id: String,
    },
    TopupRecovery {
        journal: Option<CheckoutJournalView>,
        candidates: Vec<RecoverableTopup>,
    },
    TopupList {
        items: Vec<RecoverableTopup>,
        next_cursor: Option<String>,
    },
    TopupHistory {
        items: Vec<TopupCreditHistoryItem>,
        next_cursor: Option<String>,
    },
    TopupAttempt {
        operation_id: Option<String>,
        attempt_state: Option<String>,
        order_id: String,
        attempt_id: Option<String>,
        state: String,
        checkout_url: Option<String>,
        revision: u32,
        paid_usd: String,
        credit_usd: String,
        payment_currency: String,
        payment_amount: String,
        expires_at: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        invoice_expires_at: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SupportTicket {
    pub id: String,
    pub state: String,
    pub revision: u32,
    pub channel: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub read_sequence: String,
    pub unread_count: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SupportMessage {
    pub id: String,
    pub sequence: String,
    pub author_type: String,
    pub text: String,
    pub created_at: String,
    pub delivery_state: String,
    pub attachments: Vec<SupportAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SupportAttachment {
    pub id: String,
    pub content_type: String,
    pub expected_bytes: Option<String>,
    pub detected_type: Option<String>,
    pub rejection_code: Option<String>,
    pub filename: String,
    pub state: String,
}

pub fn validate_request(request: &SupportRequest, context: &Context) -> Result<(), String> {
    if request.api_version != 1
        || &request.context != context
        || !(22..=128).contains(&request.request_id.len())
        || !request
            .request_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err("Invalid or stale support request".into());
    }
    if let SupportAction::Send {
        text,
        attachment_ids,
        ..
    } = &request.action
        && ((text.trim().is_empty() && attachment_ids.is_empty())
            || attachment_ids.len() > 10
            || attachment_ids
                .iter()
                .any(|id| uuid::Uuid::parse_str(id).is_err())
            || attachment_ids
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != attachment_ids.len()
            || text
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .encode_utf16()
                .count()
                > 20000
            || text.contains('\0'))
    {
        return Err("Support message is empty or exceeds 20,000 characters".into());
    }
    match &request.action {
        SupportAction::ReferralCopy if request.customer_id != "public" => {
            return Err("Invalid public policy request".into());
        }
        SupportAction::Files { request } => crate::support_files::validate(request)?,
        SupportAction::Ticket { ticket_id } => {
            if uuid::Uuid::parse_str(ticket_id).is_err() {
                return Err("Invalid support ticket".into());
            }
        }
        SupportAction::RecoverSend { submission_key }
        | SupportAction::DiscardSend { submission_key } => {
            if !(22..=128).contains(&submission_key.len())
                || !submission_key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err("Invalid support submission identity".into());
            }
        }
        SupportAction::Change {
            ticket_id,
            expected_revision,
            state,
        } => {
            if uuid::Uuid::parse_str(ticket_id).is_err()
                || *expected_revision == 0
                || !["resolved", "reopened"].contains(&state.as_str())
            {
                return Err("Invalid support state change".into());
            }
        }
        SupportAction::TopupPolicy => {}
        SupportAction::TopupQuote {
            currency,
            amount,
            beta_payment,
        } => {
            if !["RUB", "USD"].contains(&currency.as_str())
                || beta_payment.is_some_and(|enabled| !enabled || currency != "USD")
                || amount.is_empty()
                || amount.len() > 40
                || !amount.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || amount.matches('.').count() > 1
                || amount.starts_with('.')
                || amount.ends_with('.')
                || amount
                    .split('.')
                    .next_back()
                    .is_some_and(|fraction| amount.contains('.') && fraction.len() > 2)
            {
                return Err("Invalid top-up amount".into());
            }
        }
        SupportAction::TopupOrder {
            quote_id,
            tos_revision,
        } => {
            if uuid::Uuid::parse_str(quote_id).is_err()
                || tos_revision.is_empty()
                || tos_revision.len() > 128
            {
                return Err("Invalid top-up order request".into());
            }
        }
        SupportAction::TopupAttempt {
            order_id,
            expected_revision,
        } => {
            if uuid::Uuid::parse_str(order_id).is_err() || *expected_revision == 0 {
                return Err("Invalid top-up attempt request".into());
            }
        }
        SupportAction::TopupRead { order_id } | SupportAction::TopupOpen { order_id } => {
            if uuid::Uuid::parse_str(order_id).is_err() {
                return Err("Invalid top-up order".into());
            }
        }
        SupportAction::TopupRecovery { currency, legacy } => {
            if !["RUB", "USD"].contains(&currency.as_str())
                || legacy.as_ref().is_some_and(|v| v.len() > 4096)
            {
                return Err("Invalid checkout recovery request".into());
            }
        }
        SupportAction::TopupSelect { order_id } | SupportAction::TopupLeave { order_id } => {
            if uuid::Uuid::parse_str(order_id).is_err() {
                return Err("Invalid top-up order".into());
            }
        }
        SupportAction::TopupList { cursor } => {
            if cursor
                .as_ref()
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
            {
                return Err("Invalid top-up cursor".into());
            }
        }
        SupportAction::TopupHistory { after } => {
            if after
                .as_ref()
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
            {
                return Err("Invalid top-up history cursor".into());
            }
        }
        SupportAction::TopupForget => {}
        _ => {}
    }
    Ok(())
}

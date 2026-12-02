//! Exact, transient customer referral commands. Core remains the financial authority.
use crate::*;
use std::collections::BTreeMap;

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema, TS)]
pub struct ReferralCopy {
    pub description: BTreeMap<String, String>,
    pub rules: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReferralAction {
    Session,
    Overview,
    Limits,
    Transfers {
        after: Option<String>,
    },
    Withdrawals {
        after: Option<String>,
    },
    Invitees {
        after: Option<String>,
    },
    Transfer {
        transfer_id: String,
        amount_usd: String,
        expected_revision: u32,
    },
    Withdraw {
        withdrawal_id: String,
        amount_usd: String,
        expected_revision: u32,
        address: String,
        chain_id: String,
        asset_id: String,
        network_asset_confirmed: bool,
    },
    Recover {
        resource: String,
        id: String,
    },
    Cancel {
        resource: String,
        id: String,
        expected_revision: u32,
    },
    Reauthenticate,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReferralResult {
    Rejected {
        code: String,
    },
    Session {
        scope: String,
    },
    Overview {
        value: ReferralOverview,
    },
    Limits {
        value: ReferralLimits,
    },
    Transfers {
        items: Vec<ReferralTransfer>,
        next_cursor: Option<String>,
    },
    Withdrawals {
        items: Vec<ReferralWithdrawal>,
        next_cursor: Option<String>,
    },
    Invitees {
        items: Vec<ReferralInvitee>,
        next_cursor: Option<String>,
    },
    Accepted {
        operation_id: String,
        state: String,
    },
    Recovered {
        resource: String,
        id: String,
        transfer: Option<ReferralTransfer>,
        withdrawal: Option<ReferralWithdrawal>,
    },
    Reauthenticated,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralOverview {
    pub link_code: Option<String>,
    pub link: Option<String>,
    pub invited_count: u32,
    pub earned_usd: String,
    pub available_usd: String,
    pub reserved_usd: String,
    pub revision: u32,
    pub paid_topup_cap: u32,
    pub rate_schedule: ReferralSchedule,
    pub withdrawal: ReferralWithdrawalPolicy,
    pub policy_revision: String,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
pub struct ReferralSchedule {
    pub timezone: String,
    pub cutoff_local: String,
    pub before_fraction: String,
    pub at_or_after_fraction: String,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralWithdrawalPolicy {
    pub minimum_usd: String,
    pub maximum_usd: Option<String>,
    pub mode: String,
    pub chain_id: String,
    pub asset_id: String,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralLimits {
    pub minimum_usd: String,
    pub maximum_usd: String,
    pub increment_usd: String,
    pub can_transfer: bool,
    pub revision: u32,
    pub conversion_revision: String,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralTransfer {
    pub id: String,
    pub state: String,
    pub amount_usd: String,
    pub reservation_revision: u32,
    pub reservation_state: String,
    pub operation_id: String,
    pub created_at: String,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralWithdrawal {
    pub id: String,
    pub ticket_id: String,
    pub state: String,
    pub revision: u32,
    pub address: String,
    pub chain_id: String,
    pub asset_id: String,
    pub created_at: String,
    pub reservation: ReferralReservation,
    pub payouts: Vec<ReferralPayout>,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralReservation {
    pub amount_usd: String,
    pub state: String,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralPayout {
    pub transaction_hash: Option<String>,
    pub log_index: Option<String>,
    pub finalized_at: Option<String>,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReferralInvitee {
    pub id: String,
    pub created_at: String,
    #[serde(default)]
    pub top_ups: Option<u32>,
    #[serde(default)]
    pub earned_usd: Option<String>,
}

//! Declarative BYOK tariff snapshots; separate from hosted billing and wallets.
use crate::Money;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokPricePolicy {
    pub source_url: String,
    pub checked_at: String,
    pub note: String,
    pub variants: Vec<ByokPriceVariant>,
    /// Frozen at request admission, never at stream completion.
    pub admitted_at: Option<String>,
    pub service_tier: String,
    pub cache_mode: String,
    /// Unknown billable tools/modalities/storage cannot produce a complete token estimate.
    pub complete: bool,
    pub holiday_calendar_through: Option<String>,
    pub holidays: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokPriceVariant {
    pub id: String,
    pub min_input_tokens: Option<u32>,
    pub max_input_tokens: Option<u32>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub schedule: String,
    pub service_tier: String,
    pub input: Money,
    pub output: Money,
    pub cache_read: Option<Money>,
    pub cache_write: Option<Money>,
    pub cache_write_5m: Option<Money>,
    pub cache_write_1h: Option<Money>,
    pub cache_write_30m: Option<Money>,
    pub cache_write_12h: Option<Money>,
    /// Informational: persistent cache storage is billed outside inference.
    pub cache_storage_per_million_hour: Option<Money>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ByokCostDetails {
    pub pricing_variant: Option<String>,
    pub pricing_source: String,
    pub cache_creation_input_tokens: Option<u32>,
    pub cache_creation_5m_input_tokens: Option<u32>,
    pub cache_creation_1h_input_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct ByokRequestOptions {
    pub cache_mode: String,
    pub cache_modes: Vec<String>,
    pub source_url: String,
    pub reasoning_effort: Option<String>,
    pub thinking: Option<bool>,
}

//! Public, token-scoped Core observations. No credentials or executable expressions.
use crate::*;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedNotice {
    pub id: String,
    pub sequence: String,
    pub notice_type: String,
    pub source_outcome: String,
    pub created_at: String,
    pub read_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub credit: Option<crate::feed::FeedCredit>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedNews {
    pub id: String,
    pub title: String,
    pub text: String,
    pub published_at: String,
    pub read_at: Option<String>,
}
/// Bounded in-memory observation, never an expense or notification database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedFeed {
    #[serde(default)]
    #[ts(optional)]
    pub summary: Option<crate::feed::FeedSummary>,
    pub customer_id: String,
    pub notices: Vec<HostedNotice>,
    pub news: Vec<HostedNews>,
    pub last_sequence: String,
    pub more_notices: bool,
    pub more_news: bool,
    pub observed_at: String,
    pub stale: bool,
    pub news_stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedReferral {
    pub customer_id: String,
    pub link_code: Option<String>,
    pub link: Option<String>,
    pub invited_count: u32,
    pub earned_usd: String,
    pub available_usd: String,
    pub revision: u64,
    pub observed_at: String,
    pub stale: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostedSelection {
    pub access_id: String,
    pub route_id: String,
    pub catalog_revision: String,
}
// Older local snapshots/intents may contain the removed backup selection.
// Discard only that known legacy field; never serialize it or apply its policy.
impl<'de> Deserialize<'de> for HostedSelection {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct StoredSelection {
            access_id: String,
            route_id: String,
            catalog_revision: String,
            #[serde(default, rename = "fallback")]
            _removed_fallback: Option<serde::de::IgnoredAny>,
        }
        let stored = StoredSelection::deserialize(deserializer)?;
        Ok(Self {
            access_id: stored.access_id,
            route_id: stored.route_id,
            catalog_revision: stored.catalog_revision,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostedPriceMultiplier {
    pub condition: String,
    pub multiplier: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedPrice {
    #[serde(default)]
    #[ts(optional)]
    pub expression: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub expression_semantics: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub tool_charges: Option<BTreeMap<String, String>>,
    #[serde(default)]
    #[ts(optional)]
    pub tool_charge_unit: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub request_multipliers: Option<Vec<HostedPriceMultiplier>>,
    pub state: String,
    pub currency: String,
    pub unit: String,
    pub billing_model: String,
    #[serde(default)]
    #[ts(optional)]
    pub base_source: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub base_components: Option<BTreeMap<String, String>>,
    pub components: BTreeMap<String, String>,
    pub group_multiplier: String,
    pub conditions: Vec<String>,
    pub limitations: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedParameter {
    pub id: String,
    pub display_name: String,
    pub kind: String,
    pub wire_paths: BTreeMap<String, String>,
    pub values: Vec<String>,
    pub minimum: Option<String>,
    pub maximum: Option<String>,
    pub step: Option<String>,
    pub default_value: Option<String>,
}
/// Server-qualified provider dialect, independent of the selected upstream channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct HostedAdapter {
    pub provider: String,
    pub protocol: String,
}
impl HostedAdapter {
    pub fn wire_protocol(&self) -> Result<ProviderProtocol, &'static str> {
        match (self.provider.as_str(), self.protocol.as_str()) {
            ("gemini", "gemini") => Ok(ProviderProtocol::GeminiGenerateContent),
            ("anthropic", "anthropic") => Ok(ProviderProtocol::AnthropicMessages),
            ("xai" | "deepseek" | "kimi", "openai-response") => Ok(ProviderProtocol::Responses),
            ("kimi" | "deepseek", "openai") => Ok(ProviderProtocol::ChatCompletions),
            _ => Err("Unqualified provider adapter"),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedModel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub adapter: Option<HostedAdapter>,
    pub id: String,
    pub protocols: Vec<String>,
    pub price: HostedPrice,
    pub parameters: Vec<HostedParameter>,
    pub context_limit: Option<String>,
    pub output_limit: Option<String>,
    pub limitations: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedRoute {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub models: Vec<HostedModel>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct HostedCatalog {
    pub access_id: String,
    pub customer_id: String,
    pub revision: u32,
    pub usable: bool,
    pub restriction: Option<String>,
    pub access_revision: String,
    pub catalog_revision: String,
    pub observed_at: String,
    pub valid_until: String,
    pub routes: Vec<HostedRoute>,
    pub limitations: Vec<String>,
}

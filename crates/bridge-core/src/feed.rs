//! Server-authoritative notifications/news. Acknowledging these never reads a support ticket.
use crate::*;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FeedAction {
    Session,
    Summary,
    Notice { id: String },
    NewsItem { id: String },
    Notices { after: Option<String> },
    News { after: Option<String> },
    NoticeStates { ids: Vec<String> },
    Read { resource: String, ids: Vec<String> },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FeedResult {
    Session {
        scope: String,
    },
    Summary {
        value: FeedSummary,
    },
    Notice {
        value: FeedNotice,
    },
    NewsItem {
        value: FeedNews,
    },
    Notices {
        items: Vec<FeedNotice>,
        next_cursor: Option<String>,
        last_sequence: String,
    },
    News {
        items: Vec<FeedNews>,
        next_cursor: Option<String>,
        stale: bool,
    },
    NoticeStates {
        items: Vec<FeedReadState>,
    },
    Acknowledged {
        operation_id: String,
        resource: String,
        ids: Vec<String>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct FeedSummary {
    pub service_unread: String,
    pub news_unread: Option<String>,
    pub news_source_stale: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct FeedReadState {
    pub id: String,
    pub read_at: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct FeedNotice {
    pub id: String,
    pub sequence: String,
    #[serde(rename = "type")]
    pub notice_type: String,
    pub source_outcome: String,
    pub created_at: String,
    pub read_at: Option<String>,
    pub target: FeedTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub credit: Option<FeedCredit>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct FeedCredit {
    pub amount_usd: String,
    pub topup: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "screen", rename_all = "snake_case", deny_unknown_fields)]
pub enum FeedTarget {
    Support {
        #[serde(rename = "ticketId")]
        ticket_id: String,
    },
    Access {
        #[serde(rename = "accessId")]
        access_id: String,
    },
    Credits {
        #[serde(rename = "creditId")]
        credit_id: Option<String>,
    },
    Referrals,
    Notifications,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct FeedNews {
    pub id: String,
    pub current: bool,
    pub current_item_id: Option<String>,
    pub title: String,
    pub text: String,
    pub format: String,
    pub category: String,
    pub link: Option<String>,
    pub published_at: String,
    pub read_at: Option<String>,
}

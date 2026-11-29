//! Authenticated Core observations. No renderer token, HTML, or local read receipts.
use crate::hosted::CoreClient;
use bridge_core::hosted::{HostedFeed, HostedNews, HostedNotice};
use chrono::{DateTime, Utc};
use reqwest::Method;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Notice {
    id: String,
    sequence: String,
    #[serde(rename = "type")]
    notice_type: String,
    source_outcome: String,
    created_at: String,
    read_at: Option<String>,
    payload: Option<serde_json::Value>,
}

fn credit_projection(kind: &str, payload: Option<&serde_json::Value>) -> Option<FeedCredit> {
    if !matches!(
        kind,
        "credit.applied" | "credit.completed" | "referral.transfer.completed"
    ) {
        return None;
    }
    let payload = payload?;
    let amount = payload.get("amountUsd")?.as_str()?;
    let (whole, fraction) = amount.split_once('.').unwrap_or((amount, ""));
    if whole.is_empty()
        || whole.len() > 20
        || (whole.len() > 1 && whole.starts_with('0'))
        || fraction.len() > 18
        || amount.ends_with('.')
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
        || !amount.bytes().any(|b| matches!(b, b'1'..=b'9'))
    {
        return None;
    }
    Some(FeedCredit {
        amount_usd: amount.into(),
        topup: matches!(
            payload.get("source").and_then(serde_json::Value::as_str),
            Some("paid_topup" | "beta_credit")
        ),
    })
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NoticePage {
    items: Vec<Notice>,
    next_cursor: Option<String>,
    last_sequence: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct News {
    id: String,
    current: bool,
    title: String,
    text: String,
    format: String,
    published_at: String,
    read_at: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewsPage {
    items: Vec<News>,
    next_cursor: Option<String>,
    visibility_rule: String,
    source: NewsSource,
}
#[derive(Deserialize)]
struct NewsSource {
    stale: bool,
}
fn sequence(value: &str) -> Result<u64, String> {
    if value.is_empty()
        || !value.bytes().all(|b| b.is_ascii_digit())
        || value.len() > 19
        || value.len() > 1 && value.starts_with('0')
    {
        return Err("Invalid notification cursor".into());
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|v| *v <= i64::MAX as u64)
        .ok_or_else(|| "Invalid notification cursor".into())
}
fn timestamp(value: &str) -> Result<(), String> {
    DateTime::parse_from_rfc3339(value)
        .map(|_| ())
        .map_err(|_| "Invalid notification timestamp".into())
}
fn read_at(value: &Option<String>) -> Result<(), String> {
    value.as_deref().map(timestamp).transpose().map(|_| ())
}
pub async fn fetch(
    client: &CoreClient,
    token: &str,
    customer: &str,
    previous: Option<&HostedFeed>,
) -> Result<HostedFeed, String> {
    uuid::Uuid::parse_str(customer).map_err(|_| "Invalid feed owner")?;
    let mut feed = previous
        .filter(|p| p.customer_id == customer)
        .cloned()
        .unwrap_or_else(|| HostedFeed {
            summary: None,
            customer_id: customer.into(),
            notices: vec![],
            news: vec![],
            last_sequence: "0".into(),
            more_notices: false,
            more_news: false,
            observed_at: Utc::now().to_rfc3339(),
            stale: false,
            news_stale: true,
        });
    for _ in 0..4 {
        let before = sequence(&feed.last_sequence)?;
        let path = if before == 0 {
            "/v1/notifications?limit=50".into()
        } else {
            format!("/v1/notifications?limit=50&after={before}")
        };
        let page: NoticePage = client
            .request(Method::GET, &path, None, None, Some(token))
            .await?;
        if page.items.len() > 50 {
            return Err("Oversized notification page".into());
        }
        let mut last = before;
        let mut additions = Vec::new();
        for item in page.items {
            let next = sequence(&item.sequence)?;
            if next <= last
                || uuid::Uuid::parse_str(&item.id).is_err()
                || item.notice_type.is_empty()
                || item.notice_type.len() > 128
                || item.source_outcome.len() > 128
                || item
                    .notice_type
                    .chars()
                    .chain(item.source_outcome.chars())
                    .any(char::is_control)
            {
                return Err("Invalid notification identity or order".into());
            }
            timestamp(&item.created_at)?;
            read_at(&item.read_at)?;
            last = next;
            additions.push(HostedNotice {
                credit: credit_projection(&item.notice_type, item.payload.as_ref()),
                id: item.id,
                sequence: item.sequence,
                notice_type: item.notice_type,
                source_outcome: item.source_outcome,
                created_at: item.created_at,
                read_at: item.read_at,
            });
        }
        if sequence(&page.last_sequence)? != last
            || page
                .next_cursor
                .as_deref()
                .map(sequence)
                .transpose()?
                .is_some_and(|v| v != last || v == before)
        {
            return Err("Notification cursor did not match the returned page".into());
        }
        feed.notices.extend(additions);
        if feed.notices.len() > 20 {
            feed.notices.drain(..feed.notices.len() - 20);
        }
        feed.last_sequence = page.last_sequence;
        feed.more_notices = page.next_cursor.is_some();
        if !feed.more_notices {
            break;
        }
    }
    // Re-read retained visible states in one bounded request. Forward-only event
    // cursors cannot observe a read acknowledgement from another device.
    if !feed.notices.is_empty() {
        let ids = feed
            .notices
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>();
        let states = states(client, token, &ids).await?;
        for notice in &mut feed.notices {
            let observed = states
                .iter()
                .find(|s| s.id == notice.id)
                .ok_or("Missing notification state")?
                .read_at
                .clone();
            if notice.read_at.is_none() || notice.notice_type == "support.reply" {
                notice.read_at = observed;
            }
        }
    }
    feed.summary = summary(client, token).await.ok();
    // News is independently owned. A news outage never hides service receipts.
    let news = client
        .request::<NewsPage>(Method::GET, "/v1/news?limit=5", None, None, Some(token))
        .await;
    match news.and_then(validate_news) {
        Ok((items, more, stale)) => {
            feed.news = items;
            feed.more_news = more;
            feed.news_stale = stale;
        }
        Err(_) => {
            feed.news_stale = true;
        }
    }
    feed.observed_at = Utc::now().to_rfc3339();
    feed.stale = false;
    Ok(feed)
}
fn validate_news(page: NewsPage) -> Result<(Vec<HostedNews>, bool, bool), String> {
    if page.visibility_rule != "all_published_current_v1" || page.items.len() > 5 {
        return Err("Invalid news visibility or size".into());
    }
    if let Some(cursor) = &page.next_cursor {
        uuid::Uuid::parse_str(cursor).map_err(|_| "Invalid news cursor")?;
    }
    let mut ids = std::collections::HashSet::new();
    let mut items = vec![];
    for item in page.items {
        if !item.current
            || item.format != "plain_text"
            || item.title.len() > 1024
            || item.text.len() > 16000
            || uuid::Uuid::parse_str(&item.id).is_err()
            || !ids.insert(item.id.clone())
        {
            return Err("Invalid news projection".into());
        }
        timestamp(&item.published_at)?;
        read_at(&item.read_at)?;
        // Keep the shared IPC snapshot bounded and explicitly mark excerpts.
        let text = if item.text.chars().count() > 800 {
            format!(
                "{}… [excerpt]",
                item.text.chars().take(800).collect::<String>()
            )
        } else {
            item.text
        };
        items.push(HostedNews {
            id: item.id,
            title: item.title,
            text,
            published_at: item.published_at,
            read_at: item.read_at,
        });
    }
    Ok((items, page.next_cursor.is_some(), page.source.stale))
}

use crate::hosted::OperationReceipt;
use bridge_core::feed::*;
use serde_json::json;
#[derive(Deserialize)]
struct States {
    items: Vec<FeedReadState>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    items: Vec<CoreNoticeDetail>,
    next_cursor: Option<String>,
    last_sequence: String,
}
#[derive(Deserialize)]
struct CoreNoticeDetail {
    #[serde(flatten)]
    notice: FeedNotice,
    payload: Option<serde_json::Value>,
}
impl CoreNoticeDetail {
    fn project(self) -> FeedNotice {
        let mut notice = self.notice;
        notice.credit = credit_projection(&notice.notice_type, self.payload.as_ref());
        notice
    }
}

#[cfg(test)]
#[test]
fn credit_notice_projects_only_confirmed_amount_and_source() {
    let original = json!({
        "id": "c55a4b2a-6b2e-40b9-bfff-7b8d56e373d0",
        "sequence": "42",
        "type": "credit.applied",
        "version": 1,
        "sourceOutcome": "credit.applied:receipt",
        "createdAt": "2026-11-23T12:27:53Z",
        "readAt": null,
        "target": {"screen":"credits", "creditId":null},
        "payload": {"amountUsd":"20.40","source":"paid_topup","sourceId":"private-order"}
    });
    let wire: CoreNoticeDetail = serde_json::from_value(original.clone()).unwrap();
    let projected = wire.project();
    validate_notice(&projected).unwrap();
    let safe = serde_json::to_value(projected).unwrap();
    assert_eq!(safe["credit"], json!({"amountUsd":"20.40","topup":true}));
    assert!(safe.get("payload").is_none());
    assert!(credit_projection("credit.pending_reconciliation", original.get("payload")).is_none());
    assert!(credit_projection("credit.applied", Some(&json!({"amountUsd":"1e9"}))).is_none());
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewsDetails {
    items: Vec<FeedNews>,
    next_cursor: Option<String>,
    visibility_rule: String,
    source: NewsSource,
}
fn id(value: &str) -> Result<(), String> {
    uuid::Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| "Invalid feed item identity".into())
}
fn ids(values: &[String]) -> Result<(), String> {
    if values.is_empty() || values.len() > 100 {
        return Err("Choose between 1 and 100 feed items".into());
    }
    let mut seen = std::collections::HashSet::new();
    for value in values {
        id(value)?;
        if !seen.insert(value) {
            return Err("Duplicate feed item".into());
        }
    }
    Ok(())
}
fn validate_notice(value: &FeedNotice) -> Result<(), String> {
    id(&value.id)?;
    sequence(&value.sequence)?;
    timestamp(&value.created_at)?;
    read_at(&value.read_at)?;
    if value.notice_type.is_empty()
        || value.notice_type.len() > 128
        || value.source_outcome.len() > 128
        || value
            .notice_type
            .chars()
            .chain(value.source_outcome.chars())
            .any(char::is_control)
    {
        return Err("Invalid notification projection".into());
    }
    match &value.target {
        FeedTarget::Support { ticket_id } => id(ticket_id)?,
        FeedTarget::Access { access_id } => id(access_id)?,
        FeedTarget::Credits {
            credit_id: Some(value),
        } => id(value)?,
        _ => {}
    }
    Ok(())
}
fn validate_news_detail(value: &FeedNews) -> Result<(), String> {
    id(&value.id)?;
    if let Some(value) = &value.current_item_id {
        id(value)?;
    }
    if value.current && value.current_item_id.as_ref() != Some(&value.id)
        || value.format != "plain_text"
        || value.title.len() > 1024
        || value.text.len() > 16000
        || !["default", "ongoing", "success", "warning", "error"].contains(&value.category.as_str())
    {
        return Err("Invalid news detail".into());
    }
    timestamp(&value.published_at)?;
    read_at(&value.read_at)?;
    if let Some(link) = &value.link {
        let url = url::Url::parse(link).map_err(|_| "Invalid news link")?;
        if !["https", "http"].contains(&url.scheme())
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || link.len() > 8192
        {
            return Err("Untrusted news link".into());
        }
    }
    Ok(())
}
async fn states(
    client: &CoreClient,
    token: &str,
    values: &[String],
) -> Result<Vec<FeedReadState>, String> {
    ids(values)?;
    let result: States = client
        .request(
            Method::POST,
            "/v1/notifications/state",
            None,
            Some(&json!({"ids":values})),
            Some(token),
        )
        .await?;
    let returned = result
        .items
        .iter()
        .map(|item| item.id.clone())
        .collect::<Vec<_>>();
    ids(&returned)?;
    if returned.len() != values.len() || returned.iter().any(|v| !values.contains(v)) {
        return Err("Notification state belongs to different items".into());
    }
    for item in &result.items {
        read_at(&item.read_at)?;
    }
    Ok(result.items)
}
async fn summary(client: &CoreClient, token: &str) -> Result<FeedSummary, String> {
    let result: FeedSummary = client
        .request(
            Method::GET,
            "/v1/notifications/summary",
            None,
            None,
            Some(token),
        )
        .await?;
    sequence(&result.service_unread)?;
    if let Some(value) = &result.news_unread {
        sequence(value)?;
    }
    Ok(result)
}
pub async fn command(
    client: &CoreClient,
    token: &str,
    request_id: &str,
    action: &FeedAction,
) -> Result<FeedResult, String> {
    match action {
        FeedAction::Session => Err("Feed scope must be read from the authenticated helper".into()),
        FeedAction::Summary => Ok(FeedResult::Summary {
            value: summary(client, token).await?,
        }),
        FeedAction::NoticeStates { ids } => Ok(FeedResult::NoticeStates {
            items: states(client, token, ids).await?,
        }),
        FeedAction::Notice { id: value } => {
            id(value)?;
            let item: CoreNoticeDetail = client
                .request(
                    Method::GET,
                    &format!("/v1/notifications/{value}"),
                    None,
                    None,
                    Some(token),
                )
                .await?;
            let item = item.project();
            validate_notice(&item)?;
            if item.id != *value {
                return Err("Notification identity mismatch".into());
            }
            Ok(FeedResult::Notice { value: item })
        }
        FeedAction::NewsItem { id: value } => {
            id(value)?;
            let item: FeedNews = client
                .request(
                    Method::GET,
                    &format!("/v1/news/{value}"),
                    None,
                    None,
                    Some(token),
                )
                .await?;
            validate_news_detail(&item)?;
            if item.id != *value {
                return Err("News identity mismatch".into());
            }
            Ok(FeedResult::NewsItem { value: item })
        }
        FeedAction::Notices { after } => {
            let before = after.as_deref().map(sequence).transpose()?.unwrap_or(0);
            let path = format!(
                "/v1/notifications?limit=50{}",
                after
                    .as_ref()
                    .map_or(String::new(), |v| format!("&after={v}"))
            );
            let page: Details = client
                .request(Method::GET, &path, None, None, Some(token))
                .await?;
            if page.items.len() > 50 {
                return Err("Oversized notification page".into());
            }
            let mut last = before;
            let mut seen = std::collections::HashSet::new();
            let items = page
                .items
                .into_iter()
                .map(CoreNoticeDetail::project)
                .collect::<Vec<_>>();
            for item in &items {
                validate_notice(item)?;
                let next = sequence(&item.sequence)?;
                if next <= last || !seen.insert(&item.id) {
                    return Err("Invalid notification page order".into());
                }
                last = next;
            }
            if sequence(&page.last_sequence)? != last
                || page
                    .next_cursor
                    .as_deref()
                    .map(sequence)
                    .transpose()?
                    .is_some_and(|v| v != last || v == before)
            {
                return Err("Invalid notification page cursor".into());
            }
            Ok(FeedResult::Notices {
                items,
                next_cursor: page.next_cursor,
                last_sequence: page.last_sequence,
            })
        }
        FeedAction::News { after } => {
            if let Some(value) = after {
                id(value)?;
            }
            let path = format!(
                "/v1/news?limit=20{}",
                after
                    .as_ref()
                    .map_or(String::new(), |v| format!("&after={v}"))
            );
            let page: NewsDetails = client
                .request(Method::GET, &path, None, None, Some(token))
                .await?;
            if page.items.len() > 20 || page.visibility_rule != "all_published_current_v1" {
                return Err("Invalid news page".into());
            }
            let mut seen = std::collections::HashSet::new();
            for item in &page.items {
                validate_news_detail(item)?;
                if !item.current || Some(&item.id) == after.as_ref() || !seen.insert(&item.id) {
                    return Err("Invalid news page identities".into());
                }
            }
            if let Some(cursor) = &page.next_cursor {
                id(cursor)?;
                if page.items.last().map(|v| &v.id) != Some(cursor) {
                    return Err("Invalid news page cursor".into());
                }
            }
            Ok(FeedResult::News {
                items: page.items,
                next_cursor: page.next_cursor,
                stale: page.source.stale,
            })
        }
        FeedAction::Read {
            resource,
            ids: values,
        } => {
            ids(values)?;
            if !["notifications", "news"].contains(&resource.as_str()) {
                return Err("Invalid read acknowledgement resource".into());
            }
            let accepted: OperationReceipt = client
                .request(
                    Method::POST,
                    &format!("/v1/{resource}/read"),
                    Some(request_id),
                    Some(&json!({"ids":values})),
                    Some(token),
                )
                .await?;
            id(&accepted.operation_id)?;
            if accepted.state != "succeeded"
                || accepted.location != format!("/v1/operations/{}", accepted.operation_id)
            {
                return Err("Core has not confirmed this read acknowledgement".into());
            }
            Ok(FeedResult::Acknowledged {
                operation_id: accepted.operation_id,
                resource: resource.clone(),
                ids: values.clone(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        extract::{Query, State},
        http::{HeaderMap, StatusCode},
        routing::{get, post},
    };
    use serde_json::json;
    use std::{
        collections::HashMap,
        sync::{
            Arc,
            atomic::{AtomicU8, Ordering},
        },
    };
    const OWNER: &str = "22f51529-9152-43d7-8fdd-8eed5a13a29c";
    const ITEM: &str = "32f51529-9152-43d7-8fdd-8eed5a13a29c";
    async fn notices(
        State(mode): State<Arc<AtomicU8>>,
        headers: HeaderMap,
        Query(query): Query<HashMap<String, String>>,
    ) -> Json<serde_json::Value> {
        assert_eq!(headers["authorization"], "Bearer scoped-session");
        assert_eq!(query["limit"], "50");
        if query.contains_key("after") {
            assert_eq!(query["after"], "1");
            Json(json!({"items":[],"lastSequence":"1","nextCursor":null}))
        } else {
            let seq = if mode.load(Ordering::SeqCst) == 2 {
                "0"
            } else {
                "1"
            };
            Json(
                json!({"items":[{"id":ITEM,"sequence":seq,"type":"credit.completed","sourceOutcome":"credited",
                "createdAt":"2026-10-23T10:00:00Z","readAt":null,"payload":{"privateExtra":"never forwarded"}}],
                "lastSequence":seq,"nextCursor":null}),
            )
        }
    }
    async fn news(
        State(mode): State<Arc<AtomicU8>>,
        headers: HeaderMap,
    ) -> Result<Json<serde_json::Value>, StatusCode> {
        assert_eq!(headers["authorization"], "Bearer scoped-session");
        if mode.load(Ordering::SeqCst) == 1 {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        Ok(Json(
            json!({"items":[{"id":ITEM,"current":true,"title":"Current product news","text":"<script>plain text only</script>",
            "format":"plain_text","publishedAt":"2026-10-23T10:00:00Z","readAt":null}],
            "nextCursor":null,"visibilityRule":"all_published_current_v1","source":{"stale":false}}),
        ))
    }
    #[tokio::test]
    async fn explicit_acknowledgements_validate_original_receipt_and_owned_states() {
        let mode = Arc::new(AtomicU8::new(0));
        let app = Router::new()
          .route("/v1/notifications/read", post(|State(mode): State<Arc<AtomicU8>>, headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
            assert_eq!(headers["authorization"], "Bearer token");
            assert_eq!(headers["idempotency-key"], "feed-ack-original-request-identity");
            assert_eq!(body, json!({"ids":[ITEM]}));
            Json(json!({"operationId":OWNER,"state":if mode.load(Ordering::SeqCst)==1 {"pending"} else {"succeeded"},"location":format!("/v1/operations/{OWNER}")}))
          }))
          .route("/v1/notifications/state", post(|State(mode): State<Arc<AtomicU8>>, headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
            assert_eq!(headers["authorization"], "Bearer token");
            assert_eq!(body,json!({"ids":[ITEM]}));
            Json(json!({"items":[{"id":if mode.load(Ordering::SeqCst)==2 {OWNER} else {ITEM},"readAt":"2026-10-23T11:00:00Z"}]}))
          })).with_state(mode.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let request = FeedAction::Read {
            resource: "notifications".into(),
            ids: vec![ITEM.into()],
        };
        for _ in 0..2 {
            assert!(
                matches!(command(&client,"token","feed-ack-original-request-identity",&request).await.unwrap(),FeedResult::Acknowledged {resource,ids,..} if resource=="notifications" && ids==vec![ITEM])
            );
        }
        mode.store(1, Ordering::SeqCst);
        assert!(
            command(
                &client,
                "token",
                "feed-ack-original-request-identity",
                &request
            )
            .await
            .is_err()
        );
        assert!(
            command(
                &client,
                "token",
                "read",
                &FeedAction::NoticeStates {
                    ids: vec![ITEM.into()]
                }
            )
            .await
            .is_ok()
        );
        mode.store(2, Ordering::SeqCst);
        assert!(
            command(
                &client,
                "token",
                "read",
                &FeedAction::NoticeStates {
                    ids: vec![ITEM.into()]
                }
            )
            .await
            .is_err()
        );
        assert!(
            command(
                &client,
                "token",
                "read",
                &FeedAction::Read {
                    resource: "support".into(),
                    ids: vec![ITEM.into()]
                }
            )
            .await
            .is_err()
        );
        assert!(
            command(
                &client,
                "token",
                "read",
                &FeedAction::NoticeStates {
                    ids: vec![ITEM.into(), ITEM.into()]
                }
            )
            .await
            .is_err()
        );
        server.abort();
    }
    #[test]
    fn full_news_and_navigation_reject_untrusted_protocols_and_invalid_targets() {
        let mut value = FeedNews {
            id: ITEM.into(),
            current: true,
            current_item_id: Some(ITEM.into()),
            title: "Product update".into(),
            text: "plain text ".repeat(200),
            format: "plain_text".into(),
            category: "default".into(),
            link: Some("https://shtabium.com/news".into()),
            published_at: "2026-10-23T00:00:00Z".into(),
            read_at: None,
        };
        assert!(validate_news_detail(&value).is_ok());
        assert!(value.text.len() > 800);
        for link in [
            "javascript:alert(1)",
            "file:///private",
            "https://user:secret@example.com",
        ] {
            value.link = Some(link.into());
            assert!(validate_news_detail(&value).is_err());
        }
        let notice = FeedNotice {
            id: ITEM.into(),
            sequence: "9007199254740993".into(),
            notice_type: "support.reply".into(),
            source_outcome: "received".into(),
            created_at: "2026-10-23T00:00:00Z".into(),
            read_at: None,
            credit: None,
            target: FeedTarget::Support {
                ticket_id: "../other".into(),
            },
        };
        assert!(validate_notice(&notice).is_err());
    }
    #[tokio::test]
    async fn authenticated_feed_keeps_cursor_owner_and_news_outages_independent() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let mode = Arc::new(AtomicU8::new(0));
        let app = Router::new()
            .route("/v1/notifications", get(notices))
            .route("/v1/notifications/state", post(|State(mode): State<Arc<AtomicU8>>, headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
                assert_eq!(headers["authorization"], "Bearer scoped-session");
                assert_eq!(body, json!({"ids":[ITEM]}));
                Json(json!({"items":[{"id":ITEM,"readAt":if mode.load(Ordering::SeqCst) == 1 {Some("2026-10-23T11:00:00Z")} else {None}}]}))
            }))
            .route("/v1/notifications/summary", get(|| async { Json(json!({"serviceUnread":"9007199254740993","newsUnread":null,"newsSourceStale":true})) }))
            .route("/v1/news", get(news))
            .with_state(mode.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let first = fetch(&client, "scoped-session", OWNER, None).await.unwrap();
        assert_eq!(first.customer_id, OWNER);
        assert_eq!(first.last_sequence, "1");
        assert_eq!(first.notices.len(), 1);
        assert_eq!(first.news[0].text, "<script>plain text only</script>");
        assert!(
            !serde_json::to_string(&first)
                .unwrap()
                .contains("privateExtra")
        );
        mode.store(1, Ordering::SeqCst);
        let second = fetch(&client, "scoped-session", OWNER, Some(&first))
            .await
            .unwrap();
        assert_eq!(second.notices.len(), 1);
        assert_eq!(
            second.notices[0].read_at.as_deref(),
            Some("2026-10-23T11:00:00Z")
        );
        assert_eq!(
            second.summary.as_ref().unwrap().service_unread,
            "9007199254740993"
        );
        assert_eq!(second.news, first.news);
        assert!(second.news_stale);
        assert!(!second.stale);
        let mut foreign = first;
        foreign.customer_id = "different-owner".into();
        foreign.last_sequence = "999".into();
        foreign.notices[0].notice_type = "foreign-private-data".into();
        let fresh = fetch(&client, "scoped-session", OWNER, Some(&foreign))
            .await
            .unwrap();
        assert_eq!(fresh.notices.len(), 1);
        assert_eq!(fresh.notices[0].notice_type, "credit.completed");
        mode.store(2, Ordering::SeqCst);
        assert!(fetch(&client, "scoped-session", OWNER, None).await.is_err());
        server.abort();
    }
}

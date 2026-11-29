//! Coalesced read-only observations. Network waits never hold Desktop state.
use crate::{account, control::Control};
use bridge_core::seams::RequestMetadataRepository;
use bridge_services::{hosted::BackendMode, observations::Observations};
use bridge_storage::MetadataRecord;
use std::sync::{Arc, Mutex, atomic::Ordering};

fn apply(control: &mut Control, result: Result<Observations, String>) {
    match result {
        Ok(observed) => {
            control.snapshot.account =
                if observed.catalog.usable && observed.catalog.restriction.is_none() {
                    bridge_core::AccountState::Ready
                } else {
                    bridge_core::AccountState::AccessPending
                };
            let _ = control
                .scoped_resolver
                .refresh_managed(Some(&observed.catalog));
            if observed.balance.stale {
                control.snapshot.balance.stale = true;
            } else {
                control.snapshot.balance = observed.balance;
            }
            control.snapshot.hosted_catalog = Some(observed.catalog);
            if !control.hosted_restored
                && let Some((address, _)) = &control.gateway
            {
                let port = address.port();
                if control
                    .restore_saved_providers(port)
                    .is_ok_and(|restored| restored)
                {
                    control.hosted_restored = true;
                }
            }
        }
        Err(_) => {
            control.snapshot.balance.stale = true;
            // A failed refresh is not proof that the last admitted catalog is
            // invalid. Retain the last owned observation so a
            // transient Core/NewAPI transport error does not turn every
            // provider, route and model picker into "Unavailable". NewAPI
            // independently checks current permissions at request admission.
        }
    }
    control.usage_dirty.fetch_add(1, Ordering::SeqCst);
}
fn apply_receipt(
    control: &mut Control,
    request_id: &str,
    observed: bridge_services::receipts::CostObservation,
) -> Result<(), String> {
    let raw = control
        .store
        .metadata("managed_request", request_id)
        .map_err(|_| "Receipt cache unavailable")?
        .ok_or("Request cache unavailable")?;
    let record: MetadataRecord =
        serde_json::from_value(raw).map_err(|_| "Invalid cached request")?;
    let MetadataRecord::ManagedRequest {
        request,
        context,
        access_id,
        customer_id,
        server_request_id,
        mut usage,
        receipt_revision,
        terminal,
    } = record
    else {
        return Err("Invalid cached request kind".into());
    };
    if terminal || observed.revision < receipt_revision {
        return Ok(());
    }
    // A pending receipt cannot erase a completed local display estimate.
    // Only the final owned receipt establishes a charge (including zero/refund).
    if observed.terminal || usage.cost.is_none() {
        usage.state = observed.state;
        usage.cost = observed.cost;
        usage.authority = bridge_core::Authority::ServerAuthoritative;
    }
    control
        .store
        .record(&request, &context, &usage)
        .map_err(|_| "Usage cache unavailable")?;
    control
        .store
        .put_record(
            request_id,
            &MetadataRecord::ManagedRequest {
                request,
                context: context.clone(),
                access_id,
                customer_id,
                server_request_id,
                usage,
                receipt_revision: observed.revision,
                terminal: observed.terminal,
            },
        )
        .map_err(|_| "Receipt cache unavailable")?;
    if control.routes.visible_thread == context.thread_id {
        let (usage, metrics) = control
            .store
            .usage_totals(&context)
            .map_err(|_| "Usage totals unavailable")?;
        control.snapshot.usage = usage;
        control.snapshot.metrics = metrics;
    }
    control.usage_dirty.fetch_add(1, Ordering::SeqCst);
    Ok(())
}
/// One account stream per helper. A wakeup contains no support content and
/// never refreshes the wallet/catalog or acknowledges a message by itself.
fn start_events(control: &Arc<Mutex<Control>>) -> Result<(), String> {
    let runtime =
        tokio::runtime::Runtime::new().map_err(|_| "Account event runtime unavailable")?;
    let control = Arc::downgrade(control);
    std::thread::spawn(move || {
        let mut last_owner = None;
        let mut cursor: Option<String> = None;
        let mut retry = 5u64;
        loop {
            let Some(owner) = control.upgrade() else {
                break;
            };
            let (base, epoch, visible, stopped) = match owner.lock() {
                Ok(locked) => (
                    locked.base.clone(),
                    locked.ui_epoch,
                    !locked.attached_targets().is_empty(),
                    locked.shutdown,
                ),
                Err(_) => break,
            };
            if stopped {
                break;
            }
            if !visible {
                drop(owner);
                std::thread::sleep(std::time::Duration::from_secs(1));
                continue;
            }
            let identity = match account::identity_key() {
                Ok(identity) => identity,
                Err(_) => {
                    drop(owner);
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    continue;
                }
            };
            if last_owner.as_ref() != Some(&identity) {
                cursor = None;
                last_owner = Some(identity.clone());
            }
            let mut received = false;
            if let Ok(session) =
                runtime.block_on(account::ObservationSession::capture(&base, &identity))
            {
                let after = cursor.clone();
                let active = || {
                    owner.lock().is_ok_and(|locked| {
                        !locked.shutdown
                            && locked.ui_epoch == epoch
                            && !locked.attached_targets().is_empty()
                    }) && account::identity_key().as_ref() == Ok(&identity)
                };
                let _ = runtime.block_on(session.events(
                    after.as_deref(),
                    |value| {
                        if let Ok(locked) = owner.lock()
                            && !locked.shutdown
                            && locked.ui_epoch == epoch
                            && !locked.attached_targets().is_empty()
                            && account::identity_key().as_ref() == Ok(&identity)
                        {
                            received = true;
                            cursor = Some(value);
                            locked.feed_refresh.store(true, Ordering::SeqCst);
                            locked.account_dirty.fetch_add(1, Ordering::SeqCst);
                        }
                    },
                    active,
                ));
            }
            retry = if received { 5 } else { (retry * 2).min(60) };
            // Small cancellable waits, never another simultaneous stream.
            for _ in 0..retry {
                if owner
                    .lock()
                    .is_ok_and(|locked| locked.shutdown || locked.ui_epoch != epoch)
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    });
    Ok(())
}
pub fn start(control: &Arc<Mutex<Control>>) -> Result<(), String> {
    if control
        .lock()
        .map_err(|_| "Helper state unavailable")?
        .backend_mode
        != BackendMode::Hosted
    {
        return Ok(());
    }
    start_events(control)?;
    let runtime =
        tokio::runtime::Runtime::new().map_err(|_| "Hosted observation runtime unavailable")?;
    let control = Arc::downgrade(control);
    std::thread::spawn(move || {
        let mut next_refresh = std::time::Instant::now();
        let mut next_catalog_refresh = std::time::Instant::now();
        let mut catalog_retry_secs = 30;
        let mut receipt_cursor: Option<(String, String)> = None;
        loop {
            let Some(owner) = control.upgrade() else {
                break;
            };
            let (base, epoch, stopped, visible, requested) = match owner.lock() {
                Ok(locked) => (
                    locked.base.clone(),
                    locked.ui_epoch,
                    locked.shutdown,
                    !locked.attached_targets().is_empty(),
                    locked.hosted_refresh.swap(false, Ordering::SeqCst),
                ),
                Err(_) => break,
            };
            if stopped {
                break;
            }
            let feed_requested = owner
                .lock()
                .is_ok_and(|locked| locked.feed_refresh.swap(false, Ordering::SeqCst));
            if feed_requested
                && visible
                && let Ok(identity) = account::identity_key()
                && let Ok(session) =
                    runtime.block_on(account::ObservationSession::capture(&base, &identity))
            {
                let previous = owner
                    .lock()
                    .ok()
                    .and_then(|locked| locked.snapshot.hosted_feed.clone());
                let feed = runtime.block_on(session.feed(previous.as_ref()));
                if let Ok(mut locked) = owner.lock()
                    && locked.ui_epoch == epoch
                    && !locked.shutdown
                    && account::identity_key().as_ref() == Ok(&identity)
                {
                    apply_feed(&mut locked, &identity.1, feed);
                }
            }
            // Poll only while the product is visible; the first successful
            // post-login observation also runs before the Desktop attaches.
            let initial = owner
                .lock()
                .is_ok_and(|locked| locked.snapshot.balance.observed_at.is_none());
            if requested || std::time::Instant::now() >= next_refresh && (visible || initial) {
                next_refresh = std::time::Instant::now() + std::time::Duration::from_secs(30);
                let Ok(identity) = account::identity_key() else {
                    if let Ok(mut locked) = owner.lock() {
                        // A vault/read failure is not a positive sign-out or
                        // owner change. Those explicit paths invalidate access
                        // themselves; discovery must not blank the UI here.
                        locked.snapshot.balance.stale = true;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    continue;
                };
                if let Ok(mut locked) = owner.lock()
                    && locked.ui_epoch == epoch
                    && !locked.shutdown
                    && account::identity_key().as_ref() == Ok(&identity)
                {
                    if locked.snapshot.hosted_customer_id.as_deref() != Some(&identity.1) {
                        locked.snapshot.hosted_catalog = None;
                        locked.snapshot.hosted_feed = None;
                        locked.snapshot.hosted_referral = None;
                    }
                    locked.snapshot.hosted_customer_id = Some(identity.1.clone());
                }
                // Capture credentials once before independent network readers. Their
                // exclusive nonblocking vault locks would otherwise reject each other,
                // deferring cold catalog discovery through normal failure backoff.
                let session = match runtime
                    .block_on(account::ObservationSession::capture(&base, &identity))
                {
                    Ok(session) => session,
                    Err(_) => {
                        // A short vault conflict must not defer the first catalog
                        // observation through the ordinary network backoff.
                        next_refresh =
                            std::time::Instant::now() + std::time::Duration::from_secs(1);
                        if let Ok(mut locked) = owner.lock()
                            && locked.ui_epoch == epoch
                            && !locked.shutdown
                            && account::identity_key().as_ref() == Ok(&identity)
                        {
                            locked.snapshot.balance.stale = true;
                        }
                        continue;
                    }
                };
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        let previous = owner
                            .lock()
                            .ok()
                            .and_then(|locked| locked.snapshot.hosted_feed.clone());
                        let feed = runtime.block_on(session.feed(previous.as_ref()));
                        if let Ok(mut locked) = owner.lock()
                            && locked.ui_epoch == epoch
                            && !locked.shutdown
                            && account::identity_key().as_ref() == Ok(&identity)
                        {
                            apply_feed(&mut locked, &identity.1, feed);
                        }
                    });
                    scope.spawn(|| {
                        let referral = runtime.block_on(session.referral());
                        if let Ok(mut locked) = owner.lock()
                            && locked.ui_epoch == epoch
                            && !locked.shutdown
                            && account::identity_key().as_ref() == Ok(&identity)
                        {
                            match referral {
                                Ok(value) => locked.snapshot.hosted_referral = Some(value),
                                Err(_) => {
                                    if let Some(value) = locked.snapshot.hosted_referral.as_mut() {
                                        value.stale = true;
                                    }
                                }
                            }
                            locked.usage_dirty.fetch_add(1, Ordering::SeqCst);
                        }
                    });
                    if requested || std::time::Instant::now() >= next_catalog_refresh {
                        let result = runtime.block_on(session.observe());
                        let delay = if result.is_ok() {
                            catalog_retry_secs = 30;
                            300
                        } else {
                            let delay = catalog_retry_secs;
                            catalog_retry_secs = (catalog_retry_secs * 2).min(300);
                            delay
                        };
                        next_catalog_refresh =
                            std::time::Instant::now() + std::time::Duration::from_secs(delay);
                        if let Ok(mut locked) = owner.lock()
                            && locked.ui_epoch == epoch
                            && !locked.shutdown
                            && account::identity_key().as_ref() == Ok(&identity)
                        {
                            apply(&mut locked, result);
                        }
                    } else {
                        let balance = runtime.block_on(session.balance());
                        if let Ok(mut locked) = owner.lock()
                            && locked.ui_epoch == epoch
                            && !locked.shutdown
                            && account::identity_key().as_ref() == Ok(&identity)
                        {
                            match balance {
                                Ok(balance) => locked.snapshot.balance = balance,
                                Err(_) => locked.snapshot.balance.stale = true,
                            }
                            locked.usage_dirty.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                });
                let pending = owner
                    .lock()
                    .ok()
                    .and_then(|locked| {
                        locked
                            .store
                            .pending_managed_requests_after(
                                &identity.1,
                                receipt_cursor
                                    .as_ref()
                                    .filter(|(customer, _)| customer == &identity.1)
                                    .map(|(_, id)| id.as_str()),
                            )
                            .ok()
                    })
                    .unwrap_or_default();
                for record in pending {
                    let MetadataRecord::ManagedRequest {
                        request,
                        customer_id,
                        access_id,
                        server_request_id: Some(server),
                        ..
                    } = record
                    else {
                        continue;
                    };
                    receipt_cursor = Some((identity.1.clone(), request.0.clone()));
                    let receipt = runtime.block_on(account::receipt(
                        &base,
                        &customer_id,
                        &access_id,
                        &server,
                    ));
                    if let Ok(observed) = receipt
                        && let Ok(mut locked) = owner.lock()
                        && locked.ui_epoch == epoch
                        && !locked.shutdown
                        && account::identity_key().as_ref() == Ok(&identity)
                    {
                        let _ = apply_receipt(&mut locked, &request.0, observed);
                    }
                }
                next_refresh = std::time::Instant::now() + std::time::Duration::from_secs(30);
            }
            drop(owner);
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
    Ok(())
}
fn apply_feed(
    control: &mut Control,
    customer: &str,
    result: Result<bridge_core::hosted::HostedFeed, String>,
) {
    match result {
        Ok(mut feed) if feed.customer_id == customer => {
            if let Some(old) = control
                .snapshot
                .hosted_feed
                .as_ref()
                .filter(|old| old.customer_id == customer)
            {
                for item in &mut feed.notices {
                    if item.read_at.is_none() && item.notice_type != "support.reply" {
                        item.read_at = old
                            .notices
                            .iter()
                            .find(|old| old.id == item.id)
                            .and_then(|old| old.read_at.clone());
                    }
                }
                for item in &mut feed.news {
                    if item.read_at.is_none() {
                        item.read_at = old
                            .news
                            .iter()
                            .find(|old| old.id == item.id)
                            .and_then(|old| old.read_at.clone());
                    }
                }
            }
            control.snapshot.hosted_feed = Some(feed);
        }
        _ => {
            if let Some(feed) = control.snapshot.hosted_feed.as_mut() {
                if feed.customer_id == customer {
                    feed.stale = true;
                    feed.news_stale = true;
                } else {
                    control.snapshot.hosted_feed = None;
                }
            }
        }
    }
    control.usage_dirty.fetch_add(1, Ordering::SeqCst);
}

/// Apply only server-observed fields; an operation receipt never fabricates timestamps.
pub(crate) fn apply_feed_reply(
    feed: &mut bridge_core::hosted::HostedFeed,
    result: &bridge_core::feed::FeedResult,
) {
    use bridge_core::feed::FeedResult;
    match result {
        FeedResult::Summary { value } => feed.summary = Some(value.clone()),
        FeedResult::NoticeStates { items } => {
            for item in items {
                if let Some(notice) = feed
                    .notices
                    .iter_mut()
                    .find(|notice| notice.id == item.id && notice.read_at.is_none())
                {
                    notice.read_at = item.read_at.clone();
                }
            }
        }
        FeedResult::Notice { value } => {
            if let Some(notice) = feed
                .notices
                .iter_mut()
                .find(|notice| notice.id == value.id && notice.read_at.is_none())
            {
                notice.read_at = value.read_at.clone();
            }
        }
        FeedResult::NewsItem { value } => {
            if let Some(news) = feed
                .news
                .iter_mut()
                .find(|news| news.id == value.id && news.read_at.is_none())
            {
                news.read_at = value.read_at.clone();
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bridge_core::{Authority, Money, Rounding};
    #[test]
    fn pending_receipts_rotate_without_starving_newer_unknown_results() {
        use bridge_core::*;
        let root = tempfile::tempdir().unwrap();
        let mut control =
            Control::open_mode(root.path().into(), false, BackendMode::Hosted).unwrap();
        for n in 0..12 {
            let id = format!("request-{n:02}");
            control
                .store
                .put_record(
                    &id,
                    &MetadataRecord::ManagedRequest {
                        request: RequestId(id.clone()),
                        context: control.snapshot.context.clone(),
                        access_id: "access".into(),
                        customer_id: "owner".into(),
                        server_request_id: Some(id.clone()),
                        usage: Usage {
                            byok_details: None,
                            input_tokens: None,
                            cached_input_tokens: None,
                            output_tokens: None,
                            reasoning_tokens: None,
                            cost: None,
                            state: CostState::Pending,
                            authority: Authority::ServerAuthoritative,
                        },
                        receipt_revision: 0,
                        terminal: false,
                    },
                )
                .unwrap();
        }
        let ids = |rows: Vec<MetadataRecord>| {
            rows.into_iter()
                .map(|row| {
                    let MetadataRecord::ManagedRequest { request, .. } = row else {
                        panic!("Wrong record");
                    };
                    request.0
                })
                .collect::<Vec<_>>()
        };
        let first = ids(control.store.pending_managed_requests("owner").unwrap());
        assert_eq!(first.len(), 8);
        let next = ids(control
            .store
            .pending_managed_requests_after("owner", first.last().map(String::as_str))
            .unwrap());
        assert_eq!(next.len(), 8);
        assert_eq!(
            first
                .into_iter()
                .chain(next)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            12
        );
        assert!(
            control
                .store
                .pending_managed_requests("foreign")
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn feed_reply_never_crosses_accounts_and_failure_marks_cached_data_stale() {
        let root = tempfile::tempdir().unwrap();
        let mut control =
            Control::open_mode(root.path().into(), false, BackendMode::Hosted).unwrap();
        let feed = bridge_core::hosted::HostedFeed {
            summary: None,
            customer_id: "owner".into(),
            notices: vec![],
            news: vec![],
            last_sequence: "0".into(),
            more_notices: false,
            more_news: false,
            observed_at: "2026-10-23T00:00:00Z".into(),
            stale: false,
            news_stale: false,
        };
        apply_feed(&mut control, "owner", Ok(feed.clone()));
        assert!(!control.snapshot.hosted_feed.as_ref().unwrap().stale);
        apply_feed(&mut control, "owner", Err("offline".into()));
        assert!(control.snapshot.hosted_feed.as_ref().unwrap().stale);
        apply_feed(&mut control, "another-account", Ok(feed));
        assert!(control.snapshot.hosted_feed.is_none());
    }
    #[test]
    fn read_acknowledgement_preserves_only_non_support_read_times_across_feed_refreshes() {
        use bridge_core::{feed::*, hosted::*};
        let root = tempfile::tempdir().unwrap();
        let mut control =
            Control::open_mode(root.path().into(), false, BackendMode::Hosted).unwrap();
        let mut feed = HostedFeed {
            summary: None,
            customer_id: "owner".into(),
            notices: vec![HostedNotice {
                id: "item".into(),
                sequence: "1".into(),
                notice_type: "credit.completed".into(),
                source_outcome: "received".into(),
                created_at: "2026-10-23T00:00:00Z".into(),
                read_at: None,
                credit: None,
            }],
            news: vec![],
            last_sequence: "1".into(),
            more_notices: false,
            more_news: false,
            observed_at: "2026-10-23T00:00:00Z".into(),
            stale: false,
            news_stale: false,
        };
        apply_feed_reply(
            &mut feed,
            &FeedResult::Acknowledged {
                operation_id: "operation".into(),
                resource: "notifications".into(),
                ids: vec!["item".into()],
            },
        );
        assert!(feed.notices[0].read_at.is_none());
        let mut unread = feed.clone();
        let read_at = "2026-10-23T01:00:00Z";
        apply_feed_reply(
            &mut feed,
            &FeedResult::NoticeStates {
                items: vec![FeedReadState {
                    id: "item".into(),
                    read_at: Some(read_at.into()),
                }],
            },
        );
        apply_feed_reply(
            &mut feed,
            &FeedResult::NoticeStates {
                items: vec![FeedReadState {
                    id: "item".into(),
                    read_at: None,
                }],
            },
        );
        assert_eq!(feed.notices[0].read_at.as_deref(), Some(read_at));
        apply_feed(&mut control, "owner", Ok(feed.clone()));
        apply_feed(&mut control, "owner", Ok(unread.clone()));
        assert_eq!(
            control.snapshot.hosted_feed.as_ref().unwrap().notices[0]
                .read_at
                .as_deref(),
            Some(read_at)
        );

        // Support replies follow the read state projected from the conversation cursor.
        feed.notices[0].notice_type = "support.reply".into();
        unread.notices[0].notice_type = "support.reply".into();
        apply_feed(&mut control, "owner", Ok(feed));
        apply_feed(&mut control, "owner", Ok(unread));
        assert!(
            control.snapshot.hosted_feed.unwrap().notices[0]
                .read_at
                .is_none()
        );
    }
    #[test]
    fn final_owner_receipt_updates_one_cached_request_without_debiting_a_local_wallet() {
        use bridge_core::*;
        use bridge_services::receipts::CostObservation;
        let root = tempfile::tempdir().unwrap();
        let mut control =
            Control::open_mode(root.path().into(), false, BackendMode::Hosted).unwrap();
        let mut context = control.snapshot.context.clone();
        context.thread_id = Some(ThreadId("owned-chat".into()));
        control.routes.visible_thread = context.thread_id.clone();
        let usage = Usage {
            byok_details: None,
            input_tokens: Some(10),
            output_tokens: Some(5),
            cached_input_tokens: None,
            reasoning_tokens: None,
            cost: Some(Money {
                decimal: "0.000001".into(),
                currency: "USD".into(),
                scale: 6,
                rounding: Rounding::HalfEven,
            }),
            state: CostState::Estimated,
            authority: Authority::DirectEstimate,
        };
        control
            .store
            .put_record(
                "request",
                &MetadataRecord::ManagedRequest {
                    request: RequestId("request".into()),
                    context: context.clone(),
                    access_id: "access".into(),
                    customer_id: "customer".into(),
                    server_request_id: Some("server_receipt".into()),
                    usage,
                    receipt_revision: 0,
                    terminal: false,
                },
            )
            .unwrap();
        apply_receipt(
            &mut control,
            "request",
            CostObservation {
                state: CostState::Pending,
                cost: None,
                revision: 1,
                terminal: false,
            },
        )
        .unwrap();
        assert_eq!(control.snapshot.usage.state, CostState::Estimated);
        assert_eq!(control.snapshot.usage.authority, Authority::DirectEstimate);
        assert_eq!(
            control.snapshot.usage.cost.as_ref().unwrap().decimal,
            "0.000001"
        );
        let observe = || CostObservation {
            state: CostState::Settled,
            cost: Some(Money {
                decimal: "0.000000123456789012".into(),
                currency: "USD".into(),
                scale: 18,
                rounding: Rounding::HalfEven,
            }),
            revision: 2,
            terminal: true,
        };
        apply_receipt(&mut control, "request", observe()).unwrap();
        apply_receipt(&mut control, "request", observe()).unwrap();
        assert_eq!(
            control.snapshot.usage.authority,
            Authority::ServerAuthoritative
        );
        assert_eq!(
            control.snapshot.usage.cost.as_ref().unwrap().decimal,
            "0.000000123456789012"
        );
        assert_eq!(
            control
                .snapshot
                .metrics
                .chat_known_cost
                .as_ref()
                .unwrap()
                .scale,
            18
        );
        assert!(
            control
                .store
                .pending_managed_requests("customer")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            control
                .store
                .developer_balance()
                .unwrap()
                .amount
                .unwrap()
                .decimal,
            "5.00"
        );
        apply_receipt(
            &mut control,
            "request",
            CostObservation {
                state: CostState::Pending,
                cost: None,
                revision: 1,
                terminal: false,
            },
        )
        .unwrap();
        assert_eq!(control.snapshot.usage.state, CostState::Settled);
    }
    #[test]
    fn hosted_status_never_restores_the_demo_wallet_and_errors_mark_observations_stale() {
        let root = tempfile::tempdir().unwrap();
        let mut control =
            Control::open_mode(root.path().into(), false, BackendMode::Hosted).unwrap();
        assert!(control.snapshot.catalog.is_empty());
        assert!(control.snapshot.balance.amount.is_none());
        control.snapshot.balance.amount = Some(Money {
            decimal: "0.123456789".into(),
            currency: "USD".into(),
            scale: 9,
            rounding: Rounding::HalfEven,
        });
        control.snapshot.balance.stale = false;
        control.snapshot.hosted_catalog = Some(bridge_core::hosted::HostedCatalog {
            access_id: "access".into(),
            customer_id: "customer".into(),
            revision: 1,
            usable: true,
            restriction: None,
            access_revision: "a".repeat(64),
            catalog_revision: "b".repeat(64),
            observed_at: "2026-11-03T00:00:00Z".into(),
            valid_until: "2026-11-03T00:30:00Z".into(),
            routes: vec![],
            limitations: vec![],
        });
        let status = control.handle(crate::LocalAction::Status).unwrap();
        assert_eq!(
            status["snapshot"]["balance"]["amount"]["decimal"],
            "0.123456789"
        );
        assert_eq!(
            control.snapshot.balance.authority,
            Authority::ServerAuthoritative
        );
        apply(&mut control, Err("offline".into()));
        assert!(control.snapshot.balance.stale);
        assert!(control.snapshot.hosted_catalog.is_some());
        assert_eq!(
            control.snapshot.balance.amount.as_ref().unwrap().decimal,
            "0.123456789"
        );
        drop(control);
        let demo = Control::open_mode(root.path().into(), true, BackendMode::Demo).unwrap();
        assert!(!demo.snapshot.catalog.is_empty());
        assert_eq!(demo.snapshot.balance.amount.unwrap().decimal, "5.00");
    }
}

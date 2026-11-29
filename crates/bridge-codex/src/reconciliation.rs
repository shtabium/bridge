//! Recover a created child from durable native metadata after its renderer reply
//! disappeared. Discovery never issues thread/start or chooses a recent chat by
//! timing alone. A unique operation marker and effective policies are required.
use crate::engine::{
    ManualAction, ManualProbePermit, NativeDesktopProbe, ProbeOutcome, SessionSettings,
    creation_marker,
};
#[cfg(test)]
use bridge_core::OperationId;
use bridge_core::{ErrorCode, Recovery, SafeError, ThreadId};
use serde_json::{Value, json};
use std::collections::HashSet;

fn uncertain(message: &str) -> SafeError {
    SafeError {
        code: ErrorCode::OperationIndeterminate,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::ReconcileOperation],
    }
}
fn check_deadline(deadline: std::time::Instant) -> Result<(), SafeError> {
    if std::time::Instant::now() >= deadline {
        return Err(uncertain(
            "Creation discovery deadline reached; no mutation was repeated",
        ));
    }
    Ok(())
}
fn match_page(
    value: &Value,
    marker: &str,
    baseline: &SessionSettings,
    provider: &str,
    model: &str,
    found: &mut Option<ThreadId>,
    fork: bool,
) -> Result<Option<String>, SafeError> {
    let rows = value["data"]
        .as_array()
        .filter(|rows| rows.len() <= 100)
        .ok_or_else(|| uncertain("Native creation index is malformed"))?;
    for row in rows {
        if row["threadSource"].as_str() != Some(marker) {
            continue;
        }
        let id = row["id"]
            .as_str()
            .filter(|id| {
                !id.is_empty()
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
            .ok_or_else(|| uncertain("Created chat identity is invalid"))?;
        if id == baseline.thread_id.0
            || ((!fork || !baseline.native_fork || !baseline.cwd.is_empty())
                && row["cwd"].as_str() != Some(&baseline.cwd))
            || row["modelProvider"].as_str() != Some(provider)
            || row["model"].as_str() != Some(model)
            || !row["parentThreadId"].is_null()
            || if fork {
                row["forkedFromId"].as_str() != Some(&baseline.thread_id.0)
            } else {
                !row["forkedFromId"].is_null()
            }
            || row["ephemeral"].as_bool() != Some(false)
        {
            return Err(uncertain(
                "Created chat metadata changed; source and child retained",
            ));
        }
        if found.as_ref().is_some_and(|found| found.0 != id) {
            return Err(uncertain(
                "More than one chat has this operation marker; review required",
            ));
        }
        *found = Some(ThreadId(id.into()));
    }
    match &value["nextCursor"] {
        Value::Null => Ok(None),
        Value::String(cursor) if !cursor.is_empty() && cursor.len() <= 4096 => {
            Ok(Some(cursor.clone()))
        }
        _ => Err(uncertain("Native creation index cursor is invalid")),
    }
}
impl NativeDesktopProbe<'_> {
    /// A missing match remains uncertain: it never permits another creation.
    pub fn find_created_chat(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        provider: &str,
        model: &str,
    ) -> Result<Option<SessionSettings>, SafeError> {
        self.find_created(permit, baseline, provider, model, ManualAction::NewChat)
    }
    pub fn find_created_fork(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        provider: &str,
        model: &str,
    ) -> Result<Option<SessionSettings>, SafeError> {
        let id = serde_json::to_string(&self.permitted_operation(permit).0).unwrap();
        let reply=self.session.evaluate_native(&format!("(()=>{{const r=globalThis.__shtabiumDesktopProbeOperations?.get({id});return !!r&&!r.reply;}})()"),false)
            .map_err(|_|uncertain("Native fork is settling"))?;
        if reply["result"]["value"] == true {
            return Err(uncertain(
                "Codex is creating your fork; this operation will continue automatically.",
            ));
        }
        self.find_created(permit, baseline, provider, model, ManualAction::Fork)
    }
    fn find_created(
        &mut self,
        permit: &ManualProbePermit,
        baseline: &SessionSettings,
        provider: &str,
        model: &str,
        action: ManualAction,
    ) -> Result<Option<SessionSettings>, SafeError> {
        self.check_permit(permit, action)?;
        let fork = action == ManualAction::Fork;
        if self.context().thread_id.as_ref() != Some(&baseline.thread_id) {
            return Err(uncertain("Creation source changed"));
        }
        let operation = self.permitted_operation(permit).clone();
        let marker = creation_marker(&operation);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut found = None;
        // Include archived children; the owner may have moved one while the
        // renderer was unavailable. Bound both pagination and cursor cycles.
        for archived in [false, true] {
            let mut cursor: Option<String> = None;
            let mut cursors = HashSet::new();
            for page in 0..10 {
                check_deadline(deadline)?;
                let outcome = self.rpc(
                    "thread/list",
                    json!({"cwd":(!baseline.cwd.is_empty()).then_some(&baseline.cwd),"modelProviders":[provider],"archived":archived,"limit":100,"cursor":cursor,"useStateDbOnly":true}),
                    &format!("find-{}-{archived}-{page}", &marker[18..]),
                    false,
                )?;
                let ProbeOutcome::Completed(value) = outcome else {
                    return Err(uncertain("Created-chat index is temporarily unavailable"));
                };
                cursor = match_page(&value, &marker, baseline, provider, model, &mut found, fork)?;
                match &cursor {
                    None => break,
                    Some(cursor) if page < 9 && cursors.insert(cursor.clone()) => (),
                    _ => {
                        return Err(uncertain(
                            "Created-chat index scan is incomplete; no creation was repeated",
                        ));
                    }
                }
            }
        }
        let mut cursor: Option<String> = None;
        let mut cursors = HashSet::new();
        let mut seen = HashSet::new();
        for page in 0..5 {
            let ProbeOutcome::Completed(value) = self.rpc(
                "thread/loaded/list",
                json!({"limit":100,"cursor":cursor}),
                &format!("loaded-{}-{page}", &marker[18..]),
                false,
            )?
            else {
                return Err(uncertain("Loaded-chat index unavailable"));
            };
            let ids = value["data"]
                .as_array()
                .filter(|ids| ids.len() <= 100)
                .ok_or_else(|| uncertain("Loaded-chat index malformed"))?;
            for id in ids {
                check_deadline(deadline)?;
                let id = id
                    .as_str()
                    .filter(|id| {
                        !id.is_empty()
                            && id.len() <= 128
                            && id
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                    })
                    .ok_or_else(|| uncertain("Loaded-chat identity malformed"))?;
                if !seen.insert(id.to_owned()) {
                    continue;
                }
                let ProbeOutcome::Completed(metadata) = self.rpc(
                    "thread/read",
                    json!({"threadId":id,"includeTurns":false}),
                    &format!("loaded-read-{}-{}", &marker[18..], seen.len()),
                    false,
                )?
                else {
                    return Err(uncertain("Loaded-chat metadata unavailable"));
                };
                if metadata["thread"]["id"].as_str() != Some(id) {
                    return Err(uncertain("Loaded-chat metadata identity mismatch"));
                }
                match_page(
                    &json!({"data":[metadata["thread"].clone()]}),
                    &marker,
                    baseline,
                    provider,
                    model,
                    &mut found,
                    fork,
                )?;
            }
            cursor = match &value["nextCursor"] {
                Value::Null => None,
                Value::String(cursor) if !cursor.is_empty() && cursor.len() <= 4096 => {
                    Some(cursor.clone())
                }
                _ => return Err(uncertain("Loaded-chat cursor malformed")),
            };
            match &cursor {
                None => break,
                Some(cursor) if page < 4 && cursors.insert(cursor.clone()) => (),
                _ => {
                    return Err(uncertain(
                        "Loaded-chat scan incomplete; no creation was repeated",
                    ));
                }
            }
        }
        let Some(child) = found else {
            return Ok(None);
        };
        if !fork {
            self.recovered_child_preflight(&child, &operation.0, true)?;
        }
        let outcome = self.rpc(
            "thread/resume",
            json!({"threadId":child.0}),
            &format!("verify-{}", &marker[18..]),
            false,
        )?;
        let ProbeOutcome::Completed(reply) = outcome else {
            return Err(uncertain("Created-chat effective settings are unavailable"));
        };
        if reply["thread"]["threadSource"].as_str() != Some(&marker) {
            return Err(uncertain("Created-chat operation marker changed"));
        }
        let settings = SessionSettings::from_reply(&reply)?;
        if !(if fork {
            settings.preserves_fork_context(baseline)
        } else {
            settings.preserves_policies(baseline)
        }) || settings.thread_id != child
            || settings.provider != provider
            || settings.model != model
        {
            return Err(uncertain(
                "Created-chat effective identity or policies changed",
            ));
        }
        Ok(Some(settings))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn baseline() -> SessionSettings {
        SessionSettings {
            thread_id: ThreadId("source".into()),
            cwd: "C:\\work".into(),
            model: "native".into(),
            provider: "openai".into(),
            approval_policy: json!("on-request"),
            sandbox: json!({"type":"readOnly"}),
            native_fork: false,
        }
    }
    fn row(marker: &str) -> Value {
        json!({"id":"created","cwd":"C:\\work","modelProvider":"openai","model":"native","threadSource":marker,"parentThreadId":null,"forkedFromId":null,"ephemeral":false})
    }
    #[test]
    fn marker_selects_exact_operation_and_rejects_ambiguity_or_changed_identity() {
        let marker = creation_marker(&OperationId("original-operation".into()));
        let baseline = baseline();
        let mut found = None;
        let page = json!({"data":[row("unrelated"),row(&marker)],"nextCursor":"next"});
        assert_eq!(
            match_page(
                &page, &marker, &baseline, "openai", "native", &mut found, false
            )
            .unwrap(),
            Some("next".into())
        );
        assert_eq!(found.unwrap().0, "created");
        let mut found = None;
        let mut second = row(&marker);
        second["id"] = json!("other-child");
        assert!(
            match_page(
                &json!({"data":[row(&marker),second]}),
                &marker,
                &baseline,
                "openai",
                "native",
                &mut found,
                false
            )
            .is_err()
        );
        for field in [
            "cwd",
            "modelProvider",
            "model",
            "parentThreadId",
            "forkedFromId",
            "id",
        ] {
            let mut changed = row(&marker);
            changed[field] = json!("wrong");
            if field == "id" {
                changed[field] = json!("source");
            }
            assert!(
                match_page(
                    &json!({"data":[changed]}),
                    &marker,
                    &baseline,
                    "openai",
                    "native",
                    &mut None,
                    false
                )
                .is_err(),
                "{field}"
            );
        }
        assert!(
            match_page(
                &json!({"data":[row("unrelated")]}),
                &marker,
                &baseline,
                "openai",
                "native",
                &mut None,
                false
            )
            .unwrap()
            .is_none()
        );
    }
    #[test]
    fn fork_requires_exact_parent_and_same_id_in_both_indexes_is_not_ambiguous() {
        let marker = creation_marker(&OperationId("fork-operation".into()));
        let baseline = baseline();
        let mut fork = row(&marker);
        fork["forkedFromId"] = json!("source");
        let mut found = None;
        let page = json!({"data":[fork]});
        for _ in 0..2 {
            match_page(
                &page, &marker, &baseline, "openai", "native", &mut found, true,
            )
            .unwrap();
        }
        assert_eq!(found.unwrap().0, "created");
        assert!(
            match_page(
                &page, &marker, &baseline, "openai", "native", &mut None, false
            )
            .is_err()
        );
        assert!(
            match_page(
                &json!({"data":[row(&marker)]}),
                &marker,
                &baseline,
                "openai",
                "native",
                &mut None,
                true
            )
            .is_err()
        );
    }
}

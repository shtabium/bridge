//! Exact-source scoped history parsing and protected temporary summaries; no native database access.
use bridge_core::{
    Context, ErrorCode, SafeError, SummaryId,
    summary::{Excerpt, PreparedSummary, ScopedHistory, SummaryContentStore},
};
use bridge_storage::securefs;
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
fn err(code: ErrorCode, message: &str) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery: vec![],
    }
}
fn bounded(value: &str, limit: usize) -> String {
    let mut end = value.len().min(limit);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].into()
}
pub fn parse_thread(reply: &Value, context: &Context) -> Result<ScopedHistory, SafeError> {
    if serde_json::to_vec(reply)
        .map_err(|_| err(ErrorCode::InvalidRequest, "Invalid history"))?
        .len()
        > 1024 * 1024
    {
        return Err(err(
            ErrorCode::PayloadTooLarge,
            "Scoped history exceeds extraction limit",
        ));
    }
    let source = context
        .thread_id
        .as_ref()
        .ok_or_else(|| err(ErrorCode::InvalidRequest, "No selected source thread"))?;
    let thread = &reply["thread"];
    if thread["id"].as_str() != Some(source.0.as_str()) {
        return Err(err(ErrorCode::ContextChanged, "History identity mismatch"));
    }
    let turns = thread["turns"]
        .as_array()
        .ok_or_else(|| err(ErrorCode::HistoryIncompatible, "Thread turns unavailable"))?;
    let mut history = ScopedHistory {
        source: context.clone(),
        cwd: thread["cwd"].as_str().map(|s| bounded(s, 4096)),
        branch: thread["gitInfo"]["branch"]
            .as_str()
            .map(|s| bounded(s, 256)),
        excerpts: vec![],
        gaps: vec![],
    };
    if thread["historyMode"].as_str() == Some("paginated") {
        history.gaps.push(
            "Paginated history may be incomplete; scoped pagination has not been verified".into(),
        );
    }
    if turns.len() > 128 {
        history
            .gaps
            .push("Only the most recent 128 turns were extracted".into());
    }
    for turn in turns.iter().skip(turns.len().saturating_sub(128)) {
        let turn_id = turn["id"]
            .as_str()
            .ok_or_else(|| err(ErrorCode::HistoryIncompatible, "Turn identity unavailable"))?;
        if turn["status"] == "interrupted" || turn["status"] == "failed" {
            history.gaps.push(format!(
                "Turn {} ended {}; completed tool effects may remain",
                bounded(turn_id, 128),
                turn["status"]
            ));
        }
        if turn["itemsView"]
            .as_str()
            .is_some_and(|mode| mode != "full")
        {
            history.gaps.push(format!(
                "Turn {} has partially loaded items",
                bounded(turn_id, 128)
            ));
        }
        let Some(items) = turn["items"].as_array() else {
            history.gaps.push("Turn items missing".into());
            continue;
        };
        for item in items {
            if history.excerpts.len() >= 256 {
                if !history
                    .gaps
                    .iter()
                    .any(|gap| gap == "Additional items omitted by extraction limit")
                {
                    history
                        .gaps
                        .push("Additional items omitted by extraction limit".into());
                }
                break;
            }
            let kind = item["type"].as_str().unwrap_or("unknown");
            let id = item["id"].as_str().unwrap_or("unknown");
            let text = match kind {
                "userMessage" => item["content"]
                    .as_array()
                    .map(|content| {
                        content
                            .iter()
                            .filter(|input| input["type"] == "text")
                            .filter_map(|input| input["text"].as_str())
                            .map(|text| bounded(text, 8192))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default(),
                "agentMessage" | "plan" => bounded(item["text"].as_str().unwrap_or(""), 8192),
                "commandExecution" => format!(
                    "Recorded command: {}\nStatus: {}\nExit code: {}\nRecorded output excerpt: {}",
                    bounded(item["command"].as_str().unwrap_or("unavailable"), 2048),
                    item["status"],
                    item["exitCode"],
                    bounded(
                        item["aggregatedOutput"].as_str().unwrap_or("unavailable"),
                        2048
                    )
                ),
                "fileChange" => {
                    let paths = item["changes"]
                        .as_array()
                        .map(|changes| {
                            changes
                                .iter()
                                .take(32)
                                .map(|change| {
                                    format!(
                                        "{} ({})",
                                        bounded(change["path"].as_str().unwrap_or("unknown"), 1024),
                                        change["kind"]
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default();
                    format!("Recorded file changes, status {}:\n{paths}", item["status"])
                }
                "mcpToolCall" | "dynamicToolCall" => format!(
                    "Recorded tool {}, status {}; arguments/results omitted",
                    bounded(item["tool"].as_str().unwrap_or("unknown"), 128),
                    item["status"]
                ),
                "contextCompaction" | "reasoning" => {
                    history.gaps.push(format!("{kind} item {} omitted; hidden/provider-specific content was not decrypted",bounded(id,128)));
                    continue;
                }
                _ => {
                    history.gaps.push(format!(
                        "Unsupported {kind} item {} omitted",
                        bounded(id, 128)
                    ));
                    continue;
                }
            };
            history.excerpts.push(Excerpt {
                turn_id: bounded(turn_id, 128),
                item_id: bounded(id, 128),
                kind: bounded(kind, 64),
                text,
            });
        }
    }
    history.gaps.truncate(64);
    Ok(history)
}
pub struct ProtectedSummaryStore {
    root: PathBuf,
}
impl ProtectedSummaryStore {
    pub fn open(root: &Path) -> Result<Self, SafeError> {
        if root.exists()
            && fs::symlink_metadata(root)
                .map_err(|_| err(ErrorCode::ConfigConflict, "Cannot inspect summary storage"))?
                .file_type()
                .is_symlink()
        {
            return Err(err(
                ErrorCode::ConfigConflict,
                "Summary storage cannot be a symlink",
            ));
        }
        securefs::protected_dir(root).map_err(|_| {
            err(
                ErrorCode::ConfigConflict,
                "Protected summary storage unavailable",
            )
        })?;
        Ok(Self { root: root.into() })
    }
    fn path(&self, id: &SummaryId) -> Result<PathBuf, SafeError> {
        if id.0.is_empty()
            || id.0.len() > 128
            || !id
                .0
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(err(ErrorCode::InvalidRequest, "Invalid summary handle"));
        }
        Ok(self.root.join(format!("{}.summary", id.0)))
    }
    pub fn expire(&mut self, now: u64) -> Result<usize, SafeError> {
        let mut count = 0;
        for entry in fs::read_dir(&self.root)
            .map_err(|_| err(ErrorCode::ConfigConflict, "Summary storage unavailable"))?
            .take(4096)
        {
            let entry = entry
                .map_err(|_| err(ErrorCode::ConfigConflict, "Summary directory read failed"))?;
            if entry.path().extension().is_some_and(|e| e == "summary") {
                let Some(id) = entry
                    .path()
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| SummaryId(s.into()))
                else {
                    continue;
                };
                let raw = self.read(&id)?;
                let summary: PreparedSummary = serde_json::from_slice(&raw)
                    .map_err(|_| err(ErrorCode::ConfigConflict, "Invalid protected summary"))?;
                if now >= summary.expires_at {
                    self.remove(&id)?;
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}
impl SummaryContentStore for ProtectedSummaryStore {
    fn write(&mut self, id: &SummaryId, content: &[u8]) -> Result<(), SafeError> {
        if content.len() > 65536 {
            return Err(err(
                ErrorCode::PayloadTooLarge,
                "Summary storage limit exceeded",
            ));
        }
        let path = self.path(id)?;
        if path.exists()
            && fs::symlink_metadata(&path)
                .map_err(|_| err(ErrorCode::ConfigConflict, "Summary inspection failed"))?
                .file_type()
                .is_symlink()
        {
            return Err(err(ErrorCode::ConfigConflict, "Summary file is a symlink"));
        }
        let temporary = path.with_extension("pending");
        securefs::create_protected(&temporary, content)
            .map_err(|_| err(ErrorCode::ConfigConflict, "Protected summary write failed"))?;
        if securefs::replace(&temporary, &path).is_err() {
            let _ = fs::remove_file(&temporary);
            return Err(err(
                ErrorCode::OperationIndeterminate,
                "Summary replacement needs reconciliation",
            ));
        }
        Ok(())
    }
    fn read(&self, id: &SummaryId) -> Result<Vec<u8>, SafeError> {
        let path = self.path(id)?;
        let metadata = fs::symlink_metadata(&path)
            .map_err(|_| err(ErrorCode::InvalidRequest, "Prepared summary not found"))?;
        if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > 65536 {
            return Err(err(ErrorCode::ConfigConflict, "Unsafe summary file"));
        }
        let file = fs::File::open(path)
            .map_err(|_| err(ErrorCode::ConfigConflict, "Summary open failed"))?;
        let mut bytes = Vec::new();
        file.take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| err(ErrorCode::ConfigConflict, "Summary read failed"))?;
        if bytes.len() > 65536 {
            return Err(err(ErrorCode::PayloadTooLarge, "Summary grew during read"));
        }
        Ok(bytes)
    }
    fn remove(&mut self, id: &SummaryId) -> Result<(), SafeError> {
        let path = self.path(id)?;
        fs::remove_file(path).map_err(|_| err(ErrorCode::ConfigConflict, "Summary removal failed"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use bridge_core::{HostId, InstallationId, ThreadId};
    #[test]
    fn exact_history_excludes_hidden_content_and_marks_effects() {
        let context = Context {
            installation_id: InstallationId("install".into()),
            host_id: HostId("local".into()),
            thread_id: Some(ThreadId("source".into())),
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        };
        let reply = serde_json::json!({"thread":{"id":"source","cwd":"/project","turns":[{"id":"turn","status":"interrupted","items":[{"id":"user","type":"userMessage","content":[{"type":"text","text":"Continue task"}]},{"id":"reasoning","type":"reasoning","content":["hidden-fixture"]},{"id":"tool","type":"commandExecution","command":"cargo test","status":"completed","exitCode":0,"aggregatedOutput":"passed"}]}]}});
        let history = parse_thread(&reply, &context).unwrap();
        assert_eq!(history.excerpts.len(), 2);
        assert!(history.gaps.iter().any(|gap| gap.contains("interrupted")));
        let summary = bridge_core::summary::build_summary(&history);
        assert!(!summary.contains("hidden-fixture"));
        assert!(summary.contains("cargo test"));
        let mut wrong = context;
        wrong.thread_id = Some(ThreadId("other".into()));
        assert!(parse_thread(&reply, &wrong).is_err());
    }
}

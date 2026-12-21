//! Scoped summary content stays protected outside SQLite operation and diagnostic metadata.
use bridge_codex::{adapter::DesktopUiSession, engine::NativeDesktopProbe};
use bridge_core::{summary::*, *};
use bridge_storage::securefs;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub struct ProtectedSummaryFiles {
    base: PathBuf,
}
impl ProtectedSummaryFiles {
    pub fn new(base: &Path) -> Result<Self, String> {
        let base = base.join("prepared-summaries");
        securefs::protected_dir(&base).map_err(|_| "Protected summaries unavailable")?;
        Ok(Self { base })
    }
    fn path(&self, id: &SummaryId) -> Result<PathBuf, SafeError> {
        if id.0.is_empty()
            || id.0.len() > 128
            || !id
                .0
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(error());
        }
        Ok(self.base.join(format!("{}.summary", id.0)))
    }
}
fn error() -> SafeError {
    SafeError {
        code: ErrorCode::InvalidRequest,
        message: "Protected summary operation failed".into(),
        retryable: false,
        recovery: vec![],
    }
}
impl SummaryContentStore for ProtectedSummaryFiles {
    fn write(&mut self, id: &SummaryId, bytes: &[u8]) -> Result<(), SafeError> {
        if bytes.len() > 65536 {
            return Err(error());
        }
        let path = self.path(id)?;
        let temp = path.with_extension("pending");
        if temp.exists() {
            fs::remove_file(&temp).map_err(|_| error())?;
        }
        securefs::create_protected(&temp, bytes)
            .and_then(|()| securefs::replace(&temp, &path))
            .map_err(|_| error())
    }
    fn read(&self, id: &SummaryId) -> Result<Vec<u8>, SafeError> {
        use std::io::Read;
        let path = self.path(id)?;
        if fs::symlink_metadata(&path)
            .map_err(|_| error())?
            .file_type()
            .is_symlink()
        {
            return Err(error());
        }
        let mut raw = Vec::new();
        fs::File::open(path)
            .map_err(|_| error())?
            .take(65537)
            .read_to_end(&mut raw)
            .map_err(|_| error())?;
        if raw.len() > 65536 {
            return Err(error());
        }
        Ok(raw)
    }
    fn remove(&mut self, id: &SummaryId) -> Result<(), SafeError> {
        fs::remove_file(self.path(id)?).map_err(|_| error())
    }
}
pub fn source_context(context: &Context, thread: &str) -> Result<Context, String> {
    if thread.is_empty()
        || thread.len() > 128
        || !thread
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err("Invalid selected source thread ID".into());
    }
    let mut source = context.clone();
    source.thread_id = Some(ThreadId(thread.into()));
    source.session_id = None;
    Ok(source)
}
pub fn now() -> Result<u64, String> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| "Clock unavailable".into())
}
pub fn session(context: &Context, port: u16) -> Result<DesktopUiSession, String> {
    if port == 0 {
        return Err("Invalid loopback port".into());
    }
    let installations = bridge_platform::discover()?;
    if installations.len() != 1 {
        return Err("Expected one official Codex installation".into());
    }
    let installation = installations[0].clone();
    let authority = bridge_platform::verify_listener(&installation, port)?;
    DesktopUiSession::attach(installation, authority, context.clone())
}
pub fn read(context: &Context, port: u16, thread: &str) -> Result<Value, String> {
    let source = source_context(context, thread)?;
    let mut session = session(context, port)?;
    let mut probe = NativeDesktopProbe::new(&mut session, source)
        .map_err(|_| "Source-pinned Desktop probe unavailable")?;
    let value = probe
        .read_thread(false, &OperationId(format!("read-{}", now()?)))
        .map_err(|_| "Scoped Desktop read failed")?;
    Ok(
        json!({"thread_id":value["thread"]["id"],"status":value["thread"]["status"],"cwd":value["thread"]["cwd"],"model":value["thread"]["model"],"model_provider":value["thread"]["modelProvider"],"content_included":false,"desktop_certified":false}),
    )
}
pub fn prepare(
    base: &Path,
    context: &Context,
    port: u16,
    thread: &str,
    id: &str,
) -> Result<Value, String> {
    let source = source_context(context, thread)?;
    let files = ProtectedSummaryFiles::new(base)?;
    if files
        .path(&SummaryId(id.into()))
        .map_err(|_| "Invalid summary handle")?
        .exists()
    {
        let mut vault = SummaryVault::new(files);
        let summary = vault.get(&SummaryId(id.into()), &source, now()?).map_err(
            |_| "Existing summary belongs to another context or expired; choose a new handle",
        )?;
        return Ok(
            json!({"summary_id":summary.id,"version":summary.version,"expires_at":summary.expires_at,"existing_operation":true,"content_included":false}),
        );
    }
    let mut session = session(context, port)?;
    let native_target = session.target().id.clone();
    let mut probe = NativeDesktopProbe::new(&mut session, source)
        .map_err(|_| "Source-pinned Desktop probe unavailable")?;
    let source_read = probe
        .read_thread(
            false,
            &OperationId(format!("summary-checkpoint-{}", now()?)),
        )
        .map_err(|_| "Source checkpoint unavailable")?;
    let history = probe
        .history(&OperationId(format!("summary-read-{}", now()?)))
        .map_err(|_| "Selected history read failed")?;
    let mut vault = SummaryVault::new(ProtectedSummaryFiles::new(base)?);
    let summary = vault
        .prepare(SummaryId(id.into()), &history, now()?)
        .map_err(|_| "Protected summary preparation failed")?;
    let witness = serde_json::json!({"source":summary.source,"native_target":native_target,"checkpoint_hash":crate::manual::checkpoint_digest(&source_read)});
    let witness_path = base
        .join("prepared-summaries")
        .join(format!("{}.witness", summary.id.0));
    securefs::create_protected(&witness_path, witness.to_string().as_bytes())
        .map_err(|_| "Protected source witness failed")?;
    Ok(
        json!({"summary_id":summary.id,"source":summary.source,"version":summary.version,"expires_at":summary.expires_at,"gaps":summary.gaps,"content_included":false,"coding_turn_sent":false}),
    )
}
pub fn get(base: &Path, context: &Context, thread: &str, id: &str) -> Result<Value, String> {
    let source = source_context(context, thread)?;
    let mut vault = SummaryVault::new(ProtectedSummaryFiles::new(base)?);
    let summary = vault
        .get(&SummaryId(id.into()), &source, now()?)
        .map_err(|_| "Prepared summary unavailable, expired or context changed")?;
    serde_json::to_value(summary).map_err(|_| "Protected summary serialization failed".into())
}
pub fn edit(
    base: &Path,
    context: &Context,
    thread: &str,
    id: &str,
    version: u32,
    text: &str,
) -> Result<Value, String> {
    let source = source_context(context, thread)?;
    let mut vault = SummaryVault::new(ProtectedSummaryFiles::new(base)?);
    let summary = vault
        .edit(&SummaryId(id.into()), &source, version, text, now()?)
        .map_err(|_| "Prepared summary edit failed; context/version must match")?;
    Ok(json!({"summary_id":summary.id,"version":summary.version,"expires_at":summary.expires_at}))
}
pub fn discard(base: &Path, context: &Context, thread: &str, id: &str) -> Result<Value, String> {
    let source = source_context(context, thread)?;
    let mut vault = SummaryVault::new(ProtectedSummaryFiles::new(base)?);
    vault
        .discard(&SummaryId(id.into()), &source, now()?)
        .map_err(|_| "Prepared summary discard failed")?;
    Ok(json!({"discarded":true}))
}

// Keep reviewed content outside route metadata. Each rebind has a new session ID.
pub(crate) fn transfer_id(context: &Context) -> Option<SummaryId> {
    let scope = (
        &context.installation_id,
        &context.host_id,
        context.thread_id.as_ref()?,
        context.session_id.as_ref()?,
    );
    Some(SummaryId(format!(
        "transfer-{}",
        securefs::hash(&serde_json::to_vec(&scope).ok()?)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_summary_edits_versions_and_expiry_are_not_metadata_logs() {
        let root = tempfile::tempdir().unwrap();
        let source = Context {
            installation_id: InstallationId("fixture".into()),
            host_id: HostId("local".into()),
            thread_id: Some(ThreadId("selected".into())),
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        };
        let history = ScopedHistory {
            source: source.clone(),
            cwd: None,
            branch: None,
            excerpts: vec![Excerpt {
                turn_id: "turn".into(),
                item_id: "item".into(),
                kind: "userMessage".into(),
                text: "Synthetic private context".into(),
            }],
            gaps: vec!["Missing test results".into()],
        };
        let mut vault = SummaryVault::new(ProtectedSummaryFiles::new(root.path()).unwrap());
        let id = SummaryId("prepared".into());
        let original = vault.prepare(id.clone(), &history, 0).unwrap();
        assert!(original.text.contains("Synthetic private context"));
        let edited = vault.edit(&id, &source, 1, "Reviewed context", 1).unwrap();
        assert_eq!(edited.version, 2);
        assert!(vault.edit(&id, &source, 1, "Stale edit", 2).is_err());
        let mut foreign = source.clone();
        foreign.thread_id = Some(ThreadId("other".into()));
        assert!(vault.get(&id, &foreign, 3).is_err());
        assert!(vault.get(&id, &source, SUMMARY_TTL_SECONDS).is_err());
        assert!(
            !root
                .path()
                .join("prepared-summaries/prepared.summary")
                .exists()
        );
        assert!(!root.path().join("bridge.db").exists());
    }
}

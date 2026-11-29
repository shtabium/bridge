//! CLI-only reviewed no-turn probes; absent from generated injected renderer commands.
use crate::summaries::{self, ProtectedSummaryFiles};
use bridge_codex::{
    adapter::DesktopUiSession,
    engine::{ManualAction, NativeDesktopProbe, ProbeOutcome},
};
use bridge_core::{summary::*, *};
use bridge_storage::securefs;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub struct PreparedManual {
    session: DesktopUiSession,
    source: Context,
    summary_id: SummaryId,
    operation: OperationId,
    provider: String,
    model: ModelId,
    preview_hash: String,
    checkpoint_hash: String,
    journal: PathBuf,
    result: Option<Value>,
}
fn checkpoint(value: &Value) -> Value {
    json!({"id":value["thread"]["id"],"cwd":value["thread"]["cwd"],"model":value["thread"]["model"],"provider":value["thread"]["modelProvider"],"status":value["thread"]["status"],"updated_at":value["thread"]["updatedAt"]})
}
pub fn checkpoint_digest(value: &Value) -> String {
    digest(&checkpoint(value))
}
fn digest(value: &Value) -> String {
    securefs::hash(value.to_string().as_bytes())
}
fn safe(error: SafeError) -> String {
    format!("{:?}: {}", error.code, error.message)
}
fn journal(path: &Path, value: &Value) -> Result<(), String> {
    let pending = path.with_extension("pending");
    if pending.exists() {
        fs::remove_file(&pending).map_err(|_| "Journal cleanup failed")?;
    }
    securefs::create_protected(&pending, value.to_string().as_bytes())
        .and_then(|()| securefs::replace(&pending, path))
        .map_err(|_| "Protected manual operation journal failed".into())
}
fn summary(base: &Path, source: &Context, id: &SummaryId) -> Result<PreparedSummary, String> {
    SummaryVault::new(ProtectedSummaryFiles::new(base)?)
        .get(id, source, summaries::now()?)
        .map_err(safe)
}
#[allow(
    clippy::too_many_arguments,
    reason = "The explicit developer-only preparation entrypoint keeps each independently validated context and operation input visible"
)]
pub fn prepare(
    base: &Path,
    context: &Context,
    port: u16,
    thread: &str,
    id: &str,
    operation: &str,
    provider: &str,
    model: ModelId,
) -> Result<(PreparedManual, Value), String> {
    if operation.is_empty()
        || operation.len() > 80
        || !operation
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        || !matches!(provider, "shtabium_bridge" | "openai")
    {
        return Err("Invalid scoped developer probe operation/provider".into());
    }
    let source = summaries::source_context(context, thread)?;
    let mut session = summaries::session(context, port)?;
    let target = session.target().id.clone();
    let mut probe = NativeDesktopProbe::new(&mut session, source.clone()).map_err(safe)?;
    let read = probe
        .read_thread(false, &OperationId(format!("{operation}-preview-read")))
        .map_err(safe)?;
    let metadata = checkpoint(&read);
    let checkpoint_hash = digest(&metadata);
    let package = summary(base, &source, &SummaryId(id.into()))?;
    let witness: Value = serde_json::from_slice(
        &fs::read(
            base.join("prepared-summaries")
                .join(format!("{id}.witness")),
        )
        .map_err(|_| "Prepared summary source witness unavailable")?,
    )
    .map_err(|_| "Invalid source witness")?;
    if witness["source"] != json!(source)
        || witness["native_target"] != target
        || witness["checkpoint_hash"] != checkpoint_hash
    {
        return Err("Native source changed since summary preparation. Prepare a new scoped summary before the probe.".into());
    }
    let details = json!({"operation_id":operation,"source":source,"native_target":target,"source_checkpoint":metadata,"summary_id":id,"summary_version":package.version,"summary_hash":securefs::hash(package.text.as_bytes()),"provider":provider,"model":model,"creates_new_thread":true,"inserts_editable_draft":true,"coding_turn_sent":false,"requires_gateway_drain":true,"policies":"Captured and checked at commit; unsupported rich policies abort."});
    let preview_hash = digest(&details);
    let journal_dir = base.join("manual-probes");
    securefs::protected_dir(&journal_dir).map_err(|_| "Manual journal directory unavailable")?;
    let path = journal_dir.join(format!("{operation}.json"));
    if path.exists() {
        return Err(
            "Manual operation already exists. Reconcile it; do not create another child.".into(),
        );
    }
    journal(
        &path,
        &json!({"state":"prepared","preview":details,"preview_hash":preview_hash}),
    )?;
    let prepared = PreparedManual {
        session,
        source,
        summary_id: SummaryId(id.into()),
        operation: OperationId(operation.into()),
        provider: provider.into(),
        model,
        preview_hash: preview_hash.clone(),
        checkpoint_hash,
        journal: path,
        result: None,
    };
    Ok((
        prepared,
        json!({"preview":details,"preview_hash":preview_hash,"development_probe":true,"desktop_certified":false}),
    ))
}
impl PreparedManual {
    pub fn operation(&self) -> &str {
        &self.operation.0
    }
    pub fn commit(
        &mut self,
        base: &Path,
        expected: &str,
        gateway_drained: bool,
    ) -> Result<Value, String> {
        if expected != self.preview_hash {
            return Err("Manual preview changed".into());
        }
        if let Some(result) = &self.result {
            return Ok(result.clone());
        }
        if !gateway_drained {
            return Err("External gateway is not authoritatively drained".into());
        }
        let record: Value = serde_json::from_slice(
            &fs::read(&self.journal).map_err(|_| "Manual journal unavailable")?,
        )
        .map_err(|_| "Manual journal invalid")?;
        if record["state"] != "prepared" {
            return Err(
                "Manual operation may have executed; reconcile rather than commit again".into(),
            );
        }
        let package = summary(base, &self.source, &self.summary_id)?;
        let preview = &record["preview"];
        if preview["summary_version"] != package.version
            || preview["summary_hash"] != securefs::hash(package.text.as_bytes())
        {
            return Err(
                "Prepared context changed. Review a new operation before creating a child.".into(),
            );
        }
        let mut probe =
            NativeDesktopProbe::new(&mut self.session, self.source.clone()).map_err(safe)?;
        probe.confirm_gateway_drained_for_local_probe();
        let read = probe
            .read_thread(
                false,
                &OperationId(format!("{}-commit-read", self.operation.0)),
            )
            .map_err(safe)?;
        if digest(&checkpoint(&read)) != self.checkpoint_hash {
            return Err("Source conversation checkpoint changed. Review again.".into());
        }
        journal(
            &self.journal,
            &json!({"state":"applying","preview":preview,"preview_hash":self.preview_hash,"source_preserved":true}),
        )?;
        let baseline_permit = probe
            .authorize_local_manual_invocation(
                ManualAction::Resume,
                OperationId(format!("{}-baseline", self.operation.0)),
            )
            .map_err(safe)?;
        let baseline = probe.baseline_resume(&baseline_permit).map_err(safe)?;
        let permit = probe
            .authorize_local_manual_invocation(ManualAction::NewChat, self.operation.clone())
            .map_err(safe)?;
        let outcome = probe
            .new_chat(&permit, &baseline, &self.provider, self.model.clone())
            .map_err(safe)?;
        let child = match probe.verify_created_chat(
            &permit,
            &outcome,
            &baseline,
            &self.provider,
            &self.model,
        ) {
            Ok(child) => child,
            Err(error) => {
                let result = json!({"state":"indeterminate","operation_id":self.operation,"source_preserved":true,"coding_turn_sent":false,"error":safe(error)});
                journal(&self.journal, &result)?;
                return Ok(result);
            }
        };
        let draft = probe
            .authorize_local_manual_invocation(
                ManualAction::Draft,
                OperationId(format!("{}-draft", self.operation.0)),
            )
            .map_err(safe)?;
        let inserted = probe
            .insert_initial_draft(&draft, &child, &package, summaries::now()?)
            .map_err(safe)?;
        let reply = match outcome {
            ProbeOutcome::Completed(value) => value,
            _ => Value::Null,
        };
        let result = json!({"state":"completed_probe","operation_id":self.operation,"child_thread_id":reply["thread"]["id"],"draft_outcome":format!("{inserted:?}"),"source_preserved":true,"coding_turn_sent":false,"desktop_certified":false});
        journal(&self.journal, &result)?;
        self.result = Some(result.clone());
        Ok(result)
    }
    pub fn reconcile(&mut self) -> Result<Value, String> {
        if let Some(result) = &self.result {
            return Ok(result.clone());
        }
        let mut probe =
            NativeDesktopProbe::new(&mut self.session, self.source.clone()).map_err(safe)?;
        let permit = probe
            .authorize_local_manual_invocation(ManualAction::NewChat, self.operation.clone())
            .map_err(safe)?;
        let result = probe.reconcile(&permit).map_err(safe)?;
        let value = match result {
            ProbeOutcome::Completed(value) => {
                json!({"state":"child_creation_observed","operation_id":self.operation,"child_thread_id":value["thread"]["id"],"draft_not_replayed":true})
            }
            ProbeOutcome::NotSent => json!({"state":"not_sent","operation_id":self.operation}),
            ProbeOutcome::Rejected => json!({"state":"rejected","operation_id":self.operation}),
            ProbeOutcome::Unknown => {
                json!({"state":"indeterminate","operation_id":self.operation,"retry_creates_no_child":true})
            }
        };
        journal(&self.journal, &value)?;
        Ok(value)
    }
}

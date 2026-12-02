//! Native initial editable draft candidate. Never presses Enter, dispatches submit, or starts a turn.
use crate::engine::{
    ManualAction, ManualProbePermit, NativeDesktopProbe, ProbeOutcome, SessionSettings,
};
use bridge_core::{Context, ErrorCode, ModelId, SafeError, ThreadId, summary::PreparedSummary};
#[cfg(test)]
use serde_json::Value;
use sha2::{Digest, Sha256};
fn err(code: ErrorCode, message: &str) -> SafeError {
    SafeError {
        code,
        message: message.into(),
        retryable: false,
        recovery: vec![],
    }
}
pub struct CreatedThreadWitness {
    source: Context,
    settings: SessionSettings,
}
impl CreatedThreadWitness {
    pub fn settings(&self) -> &SessionSettings {
        &self.settings
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftOutcome {
    Inserted,
    ExistingDraftPreserved,
    NotReady,
    Indeterminate,
}
impl NativeDesktopProbe<'_> {
    pub fn verify_created_chat(
        &self,
        permit: &ManualProbePermit,
        outcome: &ProbeOutcome,
        baseline: &SessionSettings,
        provider: &str,
        model: &ModelId,
    ) -> Result<CreatedThreadWitness, SafeError> {
        self.verify_created_chat_model(
            permit,
            outcome,
            baseline,
            provider,
            serde_json::to_value(model).unwrap().as_str().unwrap(),
        )
    }
    pub fn verify_created_chat_model(
        &self,
        permit: &ManualProbePermit,
        outcome: &ProbeOutcome,
        baseline: &SessionSettings,
        provider: &str,
        model: &str,
    ) -> Result<CreatedThreadWitness, SafeError> {
        self.check_permit(permit, ManualAction::NewChat)?;
        let ProbeOutcome::Completed(reply) = outcome else {
            return Err(err(
                ErrorCode::OperationIndeterminate,
                "New-chat creation has no confirmed result",
            ));
        };
        let settings = SessionSettings::from_reply(reply)?;
        if !settings.preserves_policies(baseline)
            || settings.thread_id == baseline.thread_id
            || settings.provider != provider
            || settings.model != model
        {
            return Err(err(
                ErrorCode::OperationIndeterminate,
                "New-chat identity or effective policies were not preserved",
            ));
        }
        Ok(CreatedThreadWitness {
            source: self.context().clone(),
            settings,
        })
    }
    /// Setup uses the acknowledged child's identity; the DOM witness scopes editor insertion only, never inference routing.
    pub fn insert_initial_draft(
        &mut self,
        permit: &ManualProbePermit,
        child: &CreatedThreadWitness,
        summary: &PreparedSummary,
        now: u64,
    ) -> Result<DraftOutcome, SafeError> {
        self.check_permit(permit, ManualAction::Draft)?;
        if child.source != *self.context()
            || summary.source != *self.context()
            || summary.text.is_empty()
            || summary.text.len() > bridge_core::summary::MAX_SUMMARY_BYTES
            || now >= summary.expires_at
        {
            return Err(err(
                ErrorCode::ContextChanged,
                "Summary or child witness no longer matches source context",
            ));
        }
        let operation = self.draft_operation_id(permit)?;
        self.child_idle_preflight(&child.settings.thread_id, &operation)?;
        let id = serde_json::to_string(&operation).unwrap();
        let thread = serde_json::to_string(&child.settings.thread_id.0).unwrap();
        let digest = format!("{:x}", Sha256::digest(summary.text.as_bytes()));
        let hash = serde_json::to_string(&digest).unwrap();
        self.session
            .navigate_local_thread(&child.settings.thread_id)
            .map_err(|_| {
                err(
                    ErrorCode::OperationIndeterminate,
                    "New-chat navigation needs reconciliation",
                )
            })?;
        // Renderer intent is metadata only. Navigation uses the discovered native route boundary.
        let navigation = format!(
            "(()=>{{const operations=globalThis.__shtabiumDesktopDraftOperations??=new Map();const old=operations.get({id});if(old){{if(old.thread!=={thread}||old.digest!=={hash})throw Error('Draft operation conflict');if(old.state!=='preparing')return {{status:'reconcile'}};}}if(!old&&operations.size>=128)throw Error('Draft operation limit');if(!old)operations.set({id},{{thread:{thread},digest:{hash},state:'preparing'}});return {{status:'navigating'}};}})()"
        );
        let response = self
            .session
            .evaluate_native(&navigation, false)
            .map_err(|_| {
                err(
                    ErrorCode::OperationIndeterminate,
                    "New-chat navigation outcome unknown",
                )
            })?;
        if response.get("exceptionDetails").is_some() {
            return Err(err(
                ErrorCode::UnsupportedBuild,
                "Native route setup rejected",
            ));
        }
        if response["result"]["value"]["status"] == "reconcile" {
            return self.reconcile_initial_draft(permit, child, summary);
        }
        let focus = self
            .session
            .evaluate_native(
                &editor_script(&child.settings.thread_id, Some((&operation, &digest)), true),
                true,
            )
            .map_err(|_| {
                err(
                    ErrorCode::OperationIndeterminate,
                    "Draft editor setup outcome unknown",
                )
            })?;
        let status = focus["result"]["value"]["status"]
            .as_str()
            .unwrap_or("unknown");
        match status {
            "existing" => return Ok(DraftOutcome::ExistingDraftPreserved),
            "not_ready" => return Ok(DraftOutcome::NotReady),
            "empty" => (),
            _ => return Ok(DraftOutcome::Indeterminate),
        }
        // Persist the browser-side metadata intent before the only input side effect.
        let marking = format!(
            "(async()=>{{const route=await globalThis.__shtabiumNativeRoute?.metadata();if(route?.thread_id!=={thread})return false;const op=globalThis.__shtabiumDesktopDraftOperations.get({id});if(op.state!=='preparing'||op.thread!=={thread}||op.digest!=={hash})throw Error('Draft intent changed');const editor=op.editor;if(!editor?.isConnected||document.activeElement!==editor||(editor.innerText??editor.textContent??'').trim().length!==0)return false;op.state='applying';delete op.editor;return true;}})()"
        );
        let result = self.session.evaluate_native(&marking, true).map_err(|_| {
            err(
                ErrorCode::OperationIndeterminate,
                "Draft intent acknowledgment lost",
            )
        })?;
        if result.get("exceptionDetails").is_some() {
            return Ok(DraftOutcome::Indeterminate);
        }
        if result["result"]["value"] != true {
            return Ok(DraftOutcome::ExistingDraftPreserved);
        }
        if self.session.native_input_text(&summary.text).is_err() {
            return Ok(DraftOutcome::Indeterminate);
        }
        self.reconcile_initial_draft(permit, child, summary)
    }
    pub fn reconcile_initial_draft(
        &mut self,
        permit: &ManualProbePermit,
        child: &CreatedThreadWitness,
        summary: &PreparedSummary,
    ) -> Result<DraftOutcome, SafeError> {
        self.check_permit(permit, ManualAction::Draft)?;
        if child.source != *self.context() || summary.source != *self.context() {
            return Err(err(
                ErrorCode::ContextChanged,
                "Draft reconciliation scope changed",
            ));
        }
        let operation = self.draft_operation_id(permit)?;
        self.child_idle_preflight(&child.settings.thread_id, &operation)?;
        let response = self
            .session
            .evaluate_native(&editor_script(&child.settings.thread_id, None, false), true)
            .map_err(|_| {
                err(
                    ErrorCode::OperationIndeterminate,
                    "Draft reconciliation unavailable",
                )
            })?;
        let value = &response["result"]["value"];
        if value["status"] == "not_ready" {
            return Ok(DraftOutcome::Indeterminate);
        }
        let text = value["text"]
            .as_str()
            .ok_or_else(|| err(ErrorCode::OperationIndeterminate, "Draft text unavailable"))?;
        let normalized = |text: &str| {
            text.replace("\r\n", "\n")
                .trim_end_matches('\n')
                .to_string()
        };
        if normalized(text) == normalized(&summary.text) {
            Ok(DraftOutcome::Inserted)
        } else if !text.is_empty() {
            Ok(DraftOutcome::ExistingDraftPreserved)
        } else {
            Ok(DraftOutcome::Indeterminate)
        }
    }
}
fn editor_script(thread: &ThreadId, intent: Option<(&str, &str)>, focus: bool) -> String {
    let thread = serde_json::to_string(&thread.0).unwrap();
    let capture = intent.map(|(id, digest)| format!(
        "const op=globalThis.__shtabiumDesktopDraftOperations?.get({});if(!op||op.state!=='preparing'||op.thread!==thread||op.digest!=={})return {{status:'not_ready'}};op.editor=editor;",
        serde_json::to_string(id).unwrap(), serde_json::to_string(digest).unwrap()
    )).unwrap_or_default();
    format!(
        r#"(async()=>{{
 const thread={thread};const locate=async()=>{{const route=await globalThis.__shtabiumNativeRoute?.metadata();if(route?.thread_id!==thread)return null;const editors=[...document.querySelectorAll('[data-codex-composer][contenteditable="true"]')].filter(editor=>editor.isConnected&&editor.getAttribute('aria-disabled')!=='true'&&editor.getClientRects().length>0);return editors.length===1?editors[0]:null;}};
 let editor=await locate();if({focus}){{for(let attempts=0;!editor&&attempts<20;attempts++){{await new Promise(resolve=>setTimeout(resolve,100));editor=await locate();}}}}
 if(!editor)return {{status:'not_ready'}};const blocks=[...(editor.children??[])];const text=blocks.length&&blocks.every(block=>block.tagName==='P')?blocks.map(block=>block.textContent===''?'':block.innerText??block.textContent??'').join('\n'):editor.innerText??editor.textContent??'';
 if({focus}){{if(text.trim().length!==0)return {{status:'existing'}};editor.focus();if(document.activeElement!==editor)return {{status:'not_ready'}};{capture}return {{status:'empty'}};}}
 return {{status:'read',text}};
 }})()"#
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_editor_script_preserves_draft_and_requires_matching_child() {
        use std::process::Command;
        for (marker, text, expected, focused) in [
            ("selected-child", "", "empty", true),
            ("selected-child", "User draft", "existing", false),
            ("different-child", "", "not_ready", false),
        ] {
            let script = editor_script(&ThreadId("selected-child".into()), None, true);
            let fixture = serde_json::json!({"marker":marker,"text":text});
            let program = format!(
                r#"
const fixture={fixture};let focused=false;const editor={{innerText:fixture.text,isConnected:true,getAttribute:()=>null,getClientRects:()=>[1],focus(){{focused=true;document.activeElement=this;}}}};
global.__shtabiumNativeRoute={{metadata:async()=>({{thread_id:fixture.marker}})}};
global.document={{querySelectorAll:()=>[editor],activeElement:null}};global.setTimeout=fn=>{{queueMicrotask(fn);return 1;}};
(async()=>{{const result=await {script};process.stdout.write(JSON.stringify({{...result,focused,text:editor.innerText}}));}})().catch(()=>process.exit(1));
"#
            );
            let output = Command::new("node")
                .args(["-e", &program])
                .output()
                .expect("Node required for Desktop draft script fixture");
            assert!(output.status.success());
            let result: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(result["status"], expected);
            assert_eq!(result["focused"], focused);
            assert_eq!(result["text"], text);
        }
    }
    #[test]
    fn paragraph_spacing_is_not_mistaken_for_a_failed_insertion() {
        let script = editor_script(&ThreadId("child".into()), None, false);
        let program = format!(
            r#"
const editor={{isConnected:true,innerText:'First paragraph\n\nSecond paragraph',children:[{{tagName:'P',innerText:'First paragraph',textContent:'First paragraph'}},{{tagName:'P',innerText:'Second paragraph',textContent:'Second paragraph'}}],getAttribute:()=>null,getClientRects:()=>[1]}};
global.__shtabiumNativeRoute={{metadata:async()=>({{thread_id:'child'}})}};global.document={{querySelectorAll:()=>[editor]}};
(async()=>{{const result=await {script};if(result.text!=='First paragraph\nSecond paragraph')throw Error('Paragraph boundaries read as visual whitespace');}})().catch(e=>{{console.error(e);process.exitCode=1;}});
"#
        );
        let output = std::process::Command::new("node")
            .args(["-e", &program])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

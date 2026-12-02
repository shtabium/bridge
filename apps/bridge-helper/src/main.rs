use bridge_helper::{LocalAction, control::Control, data_directory, ipc};
use std::sync::{Arc, Mutex};
fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--bridge-local-token") {
        return bridge_helper::print_local_gateway_token(
            args.get(1).ok_or("Missing local credential reference")?,
        );
    }
    let mut base = data_directory()?;
    if args.iter().any(|a| a == "--development-commerce") {
        base = base.join("development-preview");
    }
    if args.first().is_some_and(|a| a == "recover-preview") {
        println!(
            "{}",
            bridge_helper::recovery::preview(&base, args.get(1).ok_or("Missing journal ID")?)?
        );
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "recover") {
        println!(
            "{}",
            bridge_helper::recovery::restore(
                &base,
                args.get(1).ok_or("Missing journal ID")?,
                args.get(2).ok_or("Missing reviewed hash")?,
                args.iter().any(|a| a == "--codex-closed")
            )?
        );
        return Ok(());
    }
    let action=match args.first().map(String::as_str){Some("serve")=>{let control=Control::open(base.clone(),args.iter().any(|a|a=="--development-commerce"))?;let control=Arc::new(Mutex::new(control));bridge_helper::gateway::start(&control)?;return ipc::serve(&base,control);},Some("manual-continuation-preview")=>LocalAction::ManualContinuationPreview{port:args.get(1).ok_or("Missing port")?.parse().map_err(|_|"Invalid port")?,thread_id:args.get(2).ok_or("Missing source thread")?.clone(),summary_id:args.get(3).ok_or("Missing summary ID")?.clone(),operation_id:args.get(4).ok_or("Missing stable operation ID")?.clone(),provider:args.get(5).ok_or("Missing provider")?.clone(),model:match args.get(6).map(String::as_str){Some("gpt-6-astra")=>bridge_core::ModelId::Astra,Some("gpt-6.1-sol")=>bridge_core::ModelId::Sol,_=>return Err("Initial model ID required".into())}},Some("manual-continuation-commit")=>{if !args.iter().any(|a|a=="--authorize-desktop-mutation"){return Err("Explicit --authorize-desktop-mutation required after reviewing preview".into());}LocalAction::ManualContinuationCommit{operation_id:args.get(1).ok_or("Missing stable operation ID")?.clone(),expected_preview_hash:args.get(2).ok_or("Missing reviewed preview hash")?.clone()}},Some("manual-continuation-reconcile")=>LocalAction::ManualContinuationReconcile{operation_id:args.get(1).ok_or("Missing operation ID")?.clone()},Some("probe-read")=>LocalAction::ProbeRead{port:args.get(1).ok_or("Missing port")?.parse().map_err(|_|"Invalid port")?,thread_id:args.get(2).ok_or("Missing selected thread")?.clone()},Some("summary-prepare")=>LocalAction::SummaryPrepare{port:args.get(1).ok_or("Missing port")?.parse().map_err(|_|"Invalid port")?,thread_id:args.get(2).ok_or("Missing thread")?.clone(),summary_id:args.get(3).ok_or("Missing summary ID")?.clone()},Some("summary-get")=>LocalAction::SummaryGet{thread_id:args.get(1).ok_or("Missing thread")?.clone(),summary_id:args.get(2).ok_or("Missing summary ID")?.clone()},Some("summary-discard")=>LocalAction::SummaryDiscard{thread_id:args.get(1).ok_or("Missing thread")?.clone(),summary_id:args.get(2).ok_or("Missing summary ID")?.clone()},Some("status")=>LocalAction::Status,Some("discover")=>LocalAction::Discover,Some("launch")=>LocalAction::Launch{port:args.get(1).ok_or("Missing port")?.parse().map_err(|_|"Invalid port")?},Some("attach")=>LocalAction::Attach{port:args.get(1).ok_or("Missing port")?.parse().map_err(|_|"Invalid port")?},Some("detach")=>LocalAction::Detach,Some("restore-preview")=>LocalAction::RestorePreview{journal_id:args.get(1).ok_or("Missing journal ID")?.clone()},Some("restore")=>LocalAction::RestoreCommit{journal_id:args.get(1).ok_or("Missing journal ID")?.clone(),expected_preview_hash:args.get(2).ok_or("Missing reviewed preview hash")?.clone()},Some("diagnostics")|Some("--diagnostics")=>LocalAction::DiagnosticsPreview,_=>return Err("Usage: bridge-helper serve [--development-commerce] | status | discover | launch PORT | attach PORT | detach | restore-preview JOURNAL | restore JOURNAL PREVIEW_HASH | diagnostics".into())};
    let response = ipc::call(&base, action)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&response).map_err(|_| "Response serialization failed")?
    );
    if response.ok {
        Ok(())
    } else {
        Err("Local operation failed; see safe response".into())
    }
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

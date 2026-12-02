//! Local manager/helper protocol. This is never exposed by the inference HTTP gateway.
pub mod account;
pub mod appearance;
mod byok;
mod checkout_recovery;
pub mod control;
pub mod gateway;
mod gateway_listener;
mod hosted_routes;
mod hosted_session;
pub mod ipc;
pub mod language;
pub mod launcher;
mod live_fork;
mod live_summary;
pub mod manual;
pub mod payment_return;
pub mod preview_account;
mod providers;
pub mod recovery;
pub mod routes;
pub mod startup;
pub mod summaries;
mod support_outbox;
mod thread_switch;
pub use bridge_services::hosted;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[allow(
    clippy::large_enum_variant,
    reason = "Short-lived control envelopes retain the flat shared protocol API without an extra per-invocation allocation"
)]
pub enum LocalAction {
    /// Authenticated readiness, independent of the control lock and snapshots.
    RuntimeReady,
    /// Small content-free liveness projection for launcher watchdogs.
    Health,
    Status,
    StartDesktop,
    ConnectDesktop {
        #[serde(default)]
        options: launcher::ConnectOptions,
    },
    Quit,
    ReconnectDesktop {
        #[serde(default)]
        profile: Option<String>,
    },
    PreviewSessionSync,
    PreviewLogout,
    Shutdown,
    Discover,
    Launch {
        port: u16,
    },
    Attach {
        port: u16,
    },
    Detach,
    Invoke {
        envelope: bridge_core::MutationEnvelope,
    },
    Snapshot {
        context: bridge_core::Context,
    },
    StoreDeveloperCredential {
        secret: String,
        #[serde(default)]
        provider: Option<String>,
    },
    SelectDeveloperProvider {
        provider: String,
    },
    StoreByokCredential {
        provider_id: String,
        secret: String,
    },
    RemoveByokCredential {
        provider_id: String,
    },
    WriteByokConfig {
        contents: String,
    },
    RemoveDeveloperCredential,
    RestorePreview {
        journal_id: String,
    },
    RestoreCommit {
        journal_id: String,
        expected_preview_hash: String,
    },
    DiagnosticsPreview,
    ManualContinuationPreview {
        port: u16,
        thread_id: String,
        summary_id: String,
        operation_id: String,
        provider: String,
        model: bridge_core::ModelId,
    },
    ManualContinuationCommit {
        operation_id: String,
        expected_preview_hash: String,
    },
    ManualContinuationReconcile {
        operation_id: String,
    },
    ProbeRead {
        port: u16,
        thread_id: String,
    },
    SummaryPrepare {
        port: u16,
        thread_id: String,
        summary_id: String,
    },
    SummaryGet {
        thread_id: String,
        summary_id: String,
    },
    SummaryEdit {
        thread_id: String,
        summary_id: String,
        expected_version: u32,
        text: String,
    },
    SummaryDiscard {
        thread_id: String,
        summary_id: String,
    },
    DiagnosticsExport {
        expected_preview_hash: String,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalRequest {
    pub api_version: u8,
    pub token: String,
    pub request_id: String,
    pub action: LocalAction,
}
#[derive(Serialize, Deserialize)]
pub struct LocalResponse {
    pub request_id: String,
    pub ok: bool,
    pub data: serde_json::Value,
    pub error: Option<String>,
}
pub fn data_directory() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("LOCALAPPDATA unavailable")?;
    #[cfg(target_os = "macos")]
    let root = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"))
        .ok_or("User data directory unavailable")?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let root = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or("User data directory unavailable")?;
    Ok(root.join("ShtabiumBridge"))
}
pub fn injection_bundle() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|_| "Launcher location unavailable")?;
    injection_bundle_for(&executable)
}
pub(crate) fn injection_bundle_for(executable: &std::path::Path) -> Result<PathBuf, String> {
    let directory = executable
        .parent()
        .ok_or("Launcher directory unavailable")?;
    #[cfg(target_os = "macos")]
    if directory.file_name().is_some_and(|name| name == "MacOS")
        && directory
            .parent()
            .is_some_and(|parent| parent.file_name().is_some_and(|name| name == "Contents"))
    {
        return Ok(directory
            .parent()
            .ok_or("Bundle directory unavailable")?
            .join("Resources/resources/bridge-inject.js"));
    }
    Ok(directory.join("bridge-inject.js"))
}
pub fn codex_config() -> Result<PathBuf, String> {
    if let Some(home) = std::env::var_os("CODEX_HOME") {
        return config_from_override(PathBuf::from(home));
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .ok_or("Home unavailable")?;
    Ok(PathBuf::from(home).join(".codex/config.toml"))
}
pub fn byok_configured(base: &std::path::Path) -> bool {
    std::fs::read_to_string(base.join("byok-config.jsonc"))
        .ok()
        .is_some_and(|value| {
            value.contains("\"profile\": \"byok\"") || value.contains("\"profile\":\"byok\"")
        })
}
fn config_from_override(home: PathBuf) -> Result<PathBuf, String> {
    if !home.is_absolute() {
        return Err("CODEX_HOME must be an absolute path; no config mutation attempted".into());
    }
    Ok(home.join("config.toml"))
}
/// Private command-backed engine auth. The credential prefix excludes managed inference
/// and native credentials. Never call from renderer/control diagnostics.
pub fn print_local_gateway_token(reference: &str) -> Result<(), String> {
    use bridge_platform::vault::{CredentialVault, PlatformVault};
    let prefix = "bridge-local-shtabium_bridge_thread_";
    let digest = reference
        .strip_prefix(prefix)
        .ok_or("Invalid local credential reference")?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid local credential reference".into());
    }
    let token = PlatformVault::default()
        .get(reference)
        .map_err(|_| "Local route credential unavailable; return Native or reconnect Bridge")?;
    let value =
        std::str::from_utf8(token.expose()).map_err(|_| "Invalid local route credential")?;
    if !value.starts_with("bridge-thread-") {
        return Err("Invalid local route credential".into());
    }
    println!("{value}");
    Ok(())
}

#[cfg(test)]
mod config_tests {
    use super::*;
    #[test]
    fn config_override_preserves_selected_home_and_rejects_relative_paths() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            config_from_override(root.path().to_owned()).unwrap(),
            root.path().join("config.toml")
        );
        assert!(config_from_override(PathBuf::from("relative-home")).is_err());
    }
}

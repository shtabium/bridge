//! Durable provider definitions and restoration of already-authorized saved routes.
//! No native database writes, conversation replay, or global provider selection.
use crate::{codex_config, control::Control};
use bridge_codex::{
    config::{ConfigEditor, ConfigError},
    engine::{
        ThreadProviderCandidate, is_thread_provider_id, restored_command_thread_provider_candidate,
    },
};
use bridge_core::*;
use bridge_services::responses::{MANAGED_CREDENTIAL, endpoint_for};
use bridge_storage::MetadataRecord;
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn failure(message: &str) -> SafeError {
    SafeError {
        code: ErrorCode::ConfigConflict,
        message: message.into(),
        retryable: false,
        recovery: vec![Recovery::ReturnNative],
    }
}
impl Control {
    pub(crate) fn ensure_thread_provider(
        &self,
        candidate: &ThreadProviderCandidate,
    ) -> Result<(), SafeError> {
        let config = codex_config().map_err(|_| failure("Codex configuration path unavailable"))?;
        ConfigEditor::new(config, self.base.join("recovery"), true)
            .map_err(provider_error)?
            .ensure_thread_provider(candidate)
            .map_err(provider_error)
    }
    pub(crate) fn restore_saved_providers(&mut self, port: u16) -> Result<bool, String> {
        if self.snapshot.development_mode {
            return Ok(true);
        }
        let records = match self.store.saved_routes() {
            Ok(records) => records,
            Err(_) => {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                return Ok(false);
            }
        };
        if !records.iter().any(|r| matches!(r,MetadataRecord::RouteBinding{destination,..} if matches!(destination.route,Route::Development|Route::Shtabium|Route::Byok))) {return Ok(true);}
        let installations = match bridge_platform::discover() {
            Ok(installations) => installations,
            Err(_) => {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                return Ok(false);
            }
        };
        if installations.len() != 1 {
            let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
            return Ok(false);
        }
        let config = match codex_config() {
            Ok(config) => config,
            Err(_) => {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                return Ok(false);
            }
        };
        let Some(home) = config.parent() else {
            let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
            return Ok(false);
        };
        let executable = match std::env::current_exe() {
            Ok(executable) => executable,
            Err(_) => {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                return Ok(false);
            }
        };
        let mut complete = true;
        for record in records {
            let MetadataRecord::RouteBinding {
                mut context,
                mut destination,
                native_model,
                provider_id,
                developer_credential_ref,
            } = record
            else {
                continue;
            };
            if !matches!(
                destination.route,
                Route::Development | Route::Shtabium | Route::Byok
            ) || context.installation_id != self.snapshot.context.installation_id
                || context.host_id != self.snapshot.context.host_id
            {
                continue;
            }
            let credential_ref = developer_credential_ref
                .unwrap_or_else(|| CredentialRef(MANAGED_CREDENTIAL.into()));
            if endpoint_for(&credential_ref).is_none() {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                complete = false;
                continue;
            }
            let Some(thread) = context.thread_id.as_ref() else {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                complete = false;
                continue;
            };
            if destination.route == Route::Shtabium {
                let Some(catalog) = self.snapshot.hosted_catalog.as_ref() else {
                    return Ok(false);
                };
                let Ok(refreshed) =
                    bridge_services::managed::refresh_selection(catalog, &destination)
                else {
                    return Ok(false);
                };
                destination = refreshed;
            }
            let provider = match provider_id {
                Some(id) => id,
                None => match legacy_provider(home, thread) {
                    Err(_) => {
                        let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                        complete = false;
                        continue;
                    }
                    Ok(Some(id)) => id,
                    Ok(None) => continue, // Deleted or moved legacy rollouts are not guessed.
                },
            };
            let (candidate, reference) =
                match restored_command_thread_provider_candidate(&provider, port, &executable) {
                    Ok(value) => value,
                    Err(_) => {
                        let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                        complete = false;
                        continue;
                    }
                };
            if self.ensure_thread_provider(&candidate).is_err() {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                complete = false;
                continue;
            }
            context.process_generation = self.snapshot.context.process_generation;
            if self
                .issue_route(
                    context.clone(),
                    &destination,
                    &reference,
                    credential_ref.clone(),
                )
                .is_err()
            {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                complete = false;
                continue;
            }
            if self
                .persist_route(
                    &context,
                    &destination,
                    native_model,
                    Some(provider),
                    Some(credential_ref),
                )
                .is_err()
            {
                let _ = self.store.diagnostic("gateway", "UNAVAILABLE", now());
                complete = false;
            }
        }
        Ok(complete)
    }
}
fn provider_error(error: ConfigError) -> SafeError {
    let (code, message) = match error {
        ConfigError::ConcurrentEdit => (
            ErrorCode::ConfigConflict,
            "Codex configuration changed during the save. Current settings were preserved; try switching again.",
        ),
        ConfigError::Io => (
            ErrorCode::UpstreamUnavailable,
            "Bridge could not write the saved provider configuration or its protected recovery journal. Check local file access and try again.",
        ),
        ConfigError::Interrupted => (
            ErrorCode::OperationIndeterminate,
            "A previous provider save was interrupted. Reconcile the operation before retrying.",
        ),
        ConfigError::UnsupportedBuild => (
            ErrorCode::UnsupportedBuild,
            "Saved provider configuration is unavailable for this Desktop runtime.",
        ),
        ConfigError::InvalidPath => (
            ErrorCode::InvalidRequest,
            "The Codex configuration or provider journal path is invalid.",
        ),
        ConfigError::Conflict => (
            ErrorCode::UpstreamUnavailable,
            "The provider configuration is busy or its saved definition could not be reconciled. Your current settings were preserved.",
        ),
    };
    SafeError {
        code,
        ..failure(message)
    }
}
/// Migration reads just the bounded session metadata header of an exact saved
/// Bridge thread. File contents/history never enter the renderer or a cache.
fn legacy_provider(home: &Path, thread: &ThreadId) -> Result<Option<String>, ()> {
    if thread.0.is_empty()
        || thread.0.len() > 128
        || !thread
            .0
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err(());
    }
    let suffix = format!("-{}.jsonl", thread.0);
    let mut stack: Vec<(PathBuf, usize)> = vec![
        (home.join("sessions"), 0),
        (home.join("archived_sessions"), 0),
    ];
    let mut remaining = 50_000usize;
    let mut found = None;
    while let Some((dir, depth)) = stack.pop() {
        if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(());
        }
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(()),
        };
        for entry in entries {
            remaining = remaining.checked_sub(1).ok_or(())?;
            let entry = entry.map_err(|_| ())?;
            let kind = entry.file_type().map_err(|_| ())?;
            if kind.is_dir() && depth < 3 {
                stack.push((entry.path(), depth + 1));
            }
            if !kind.is_file() || !entry.file_name().to_string_lossy().ends_with(&suffix) {
                continue;
            }
            let file = fs::File::open(entry.path()).map_err(|_| ())?;
            let mut reader = BufReader::new(file.take(65_537));
            let mut line = String::new();
            reader.read_line(&mut line).map_err(|_| ())?;
            if line.len() > 65_536 || !line.ends_with('\n') {
                return Err(());
            }
            let meta: serde_json::Value = serde_json::from_str(&line).map_err(|_| ())?;
            if meta["type"] != "session_meta"
                || meta["payload"]["id"].as_str() != Some(thread.0.as_str())
            {
                return Err(());
            }
            let provider = meta["payload"]["model_provider"].as_str().ok_or(())?;
            if !is_thread_provider_id(provider) {
                return Err(());
            }
            if found.as_ref().is_some_and(|id| id != provider) {
                return Err(());
            }
            found = Some(provider.to_owned());
        }
    }
    Ok(found)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_io_and_journal_errors_do_not_claim_an_external_edit() {
        for error in [
            ConfigError::Io,
            ConfigError::Conflict,
            ConfigError::Interrupted,
            ConfigError::InvalidPath,
        ] {
            let error = provider_error(error);
            assert_ne!(error.code, ErrorCode::ConfigConflict);
            assert!(!error.message.contains("external edit"));
        }
        assert_eq!(
            provider_error(ConfigError::ConcurrentEdit).code,
            ErrorCode::ConfigConflict
        );
    }
    #[test]
    fn migration_reads_exact_header_only_and_rejects_identity_mismatch() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sessions/2026/10/12");
        fs::create_dir_all(&dir).unwrap();
        let thread = ThreadId("saved-child".into());
        let path = dir.join("rollout-date-saved-child.jsonl");
        let provider = format!("shtabium_bridge_thread_{}", "a".repeat(64));
        let header=serde_json::json!({"type":"session_meta","payload":{"id":thread.0,"model_provider":provider}}).to_string();
        fs::write(
            &path,
            format!("{header}\nnot even JSON: conversation content is never parsed\n"),
        )
        .unwrap();
        assert_eq!(
            legacy_provider(root.path(), &thread).unwrap(),
            Some(provider)
        );
        assert_eq!(
            legacy_provider(root.path(), &ThreadId("other".into())).unwrap(),
            None
        );
        fs::write(path, header.replace("saved-child", "foreign") + "\n").unwrap();
        assert!(legacy_provider(root.path(), &thread).is_err());
    }
}

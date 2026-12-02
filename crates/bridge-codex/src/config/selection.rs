//! One ownership journal for the engine's current provider, shared by all windows.
use super::*;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderSelectionRequest {
    pub operation_id: String,
    pub expected_revision: Option<String>,
    /// None restores the user's original selection (including an absent field).
    pub provider: Option<String>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub invalidate_previous_revision: bool,
}
#[derive(Debug, Serialize)]
pub struct ProviderSelectionReply {
    pub revision: String,
    pub provider: String,
    pub native_provider: String,
}
#[derive(Serialize, Deserialize)]
struct SelectionJournal {
    config: PathBuf,
    original: Option<String>,
    previous: Option<String>,
    selected: Option<String>,
    operation: String,
    #[serde(default)]
    active: bool,
    committed: bool,
    #[serde(default)]
    revision_fence: Option<String>,
}
fn provider(document: &DocumentMut) -> Result<Option<String>, ConfigError> {
    document
        .get("model_provider")
        .map(|v| v.as_str().map(str::to_owned).ok_or(ConfigError::Conflict))
        .transpose()
}
fn selection_revision(config_revision: &str, fence: Option<&str>) -> String {
    fence.map_or_else(
        || config_revision.to_owned(),
        |fence| securefs::hash(format!("{config_revision}:{fence}").as_bytes()),
    )
}
impl ConfigEditor {
    pub fn provider_selection(
        &self,
        request: &ProviderSelectionRequest,
    ) -> Result<ProviderSelectionReply, ConfigError> {
        if !self.verified_build && !request.read_only {
            return Err(ConfigError::UnsupportedBuild);
        }
        self.journal_path(&request.operation_id)?;
        if request.invalidate_previous_revision && !request.read_only {
            return Err(ConfigError::Conflict);
        }
        let _lock = self.lock()?;
        let before = self.read()?;
        let config_revision = securefs::hash(before.as_bytes());
        let mut document = before
            .parse::<DocumentMut>()
            .map_err(|_| ConfigError::Conflict)?;
        let current = provider(&document)?;
        let path = self.recovery.join("provider-selection.json");
        let mut journal: SelectionJournal = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| ConfigError::Conflict)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let external = current
                    .as_deref()
                    .is_some_and(crate::engine::is_thread_provider_id);
                SelectionJournal {
                    config: self.config.clone(),
                    original: (!external).then(|| current.clone()).flatten(),
                    previous: (!external).then(|| current.clone()).flatten(),
                    selected: current.clone(),
                    operation: String::new(),
                    active: external,
                    committed: true,
                    revision_fence: None,
                }
            }
            Err(_) => return Err(ConfigError::Io),
        };
        if journal.config != self.config {
            return Err(ConfigError::Conflict);
        }
        // A pre-journal Bridge build could mistake an already-selected
        // thread provider for the user's native baseline. Recover the native
        // default before validating a subsequent selection request.
        if !journal.active
            && journal
                .original
                .as_deref()
                .is_some_and(crate::engine::is_thread_provider_id)
        {
            journal.original = None;
            journal.previous = None;
            journal.selected = current.clone();
            journal.active = current
                .as_deref()
                .is_some_and(crate::engine::is_thread_provider_id);
            journal.operation.clear();
            journal.committed = true;
        }
        if !journal.committed {
            if current == journal.selected {
                journal.committed = true;
            } else if current == journal.previous {
                journal.selected = current.clone();
                journal.active = current != journal.original;
                journal.operation.clear();
                journal.committed = true;
            } else {
                return Err(ConfigError::ConcurrentEdit);
            }
        }
        if !journal.active {
            journal.original = current.clone();
            journal.previous = current.clone();
            journal.selected = current.clone();
        } else if current != journal.selected && current != journal.previous {
            return Err(ConfigError::ConcurrentEdit);
        }
        if request.invalidate_previous_revision {
            // Rotate the write precondition under the same lock as replacement.
            // A delayed request holding the previous revision can no longer
            // change an otherwise byte-identical config.
            journal.revision_fence = Some(request.operation_id.clone());
            self.write_selection_journal(&path, &journal)?;
        }
        let revision = selection_revision(&config_revision, journal.revision_fence.as_deref());
        let native_provider = journal.original.clone().unwrap_or_else(|| "openai".into());
        let reply = |revision, selected: &Option<String>| ProviderSelectionReply {
            revision,
            provider: selected.clone().unwrap_or_else(|| "openai".into()),
            native_provider: native_provider.clone(),
        };
        if request.read_only {
            return Ok(reply(revision, &current));
        }
        let target = if request.provider.as_deref()
            == Some(journal.original.as_deref().unwrap_or("openai"))
        {
            journal.original.clone()
        } else {
            request
                .provider
                .clone()
                .or_else(|| journal.original.clone())
        };
        if target != journal.original {
            let id = target.as_deref().ok_or(ConfigError::Conflict)?;
            if !crate::engine::is_thread_provider_id(id) {
                return Err(ConfigError::Conflict);
            }
            let definition = document
                .get("model_providers")
                .and_then(|v| v.get(id))
                .ok_or(ConfigError::Conflict)?;
            // Select only an installed Bridge-owned local definition. Never retarget openai.
            let base = definition
                .get("base_url")
                .and_then(Item::as_str)
                .ok_or(ConfigError::Conflict)?;
            let url = url::Url::parse(base).map_err(|_| ConfigError::Conflict)?;
            let auth = definition.get("auth").ok_or(ConfigError::Conflict)?;
            let owned = self.load_journal(&format!(
                "thread-{}",
                &id["shtabium_bridge_thread_".len()..]
            ))?;
            if owned.provider != id
                || owned.state != "written"
                || !owned.installed.iter().all(|(key, expected)| {
                    definition
                        .get(key)
                        .is_some_and(|item| item_matches(item, expected))
                })
            {
                return Err(ConfigError::Conflict);
            }
            let args = auth
                .get("args")
                .and_then(Item::as_array)
                .ok_or(ConfigError::Conflict)?;
            if url.scheme() != "http"
                || url.host_str() != Some("127.0.0.1")
                || url.port().is_none()
                || url.path() != "/v1"
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || args.get(0).and_then(|v| v.as_str()) != Some("--bridge-local-token")
                || args.get(1).and_then(|v| v.as_str())
                    != Some(format!("bridge-local-{id}").as_str())
            {
                return Err(ConfigError::Conflict);
            }
        }
        if current == target && journal.operation == request.operation_id {
            return Ok(reply(revision, &current));
        }
        if request.expected_revision.as_deref() != Some(revision.as_str()) {
            return Err(ConfigError::ConcurrentEdit);
        }
        if current == target {
            if journal.active && target == journal.original {
                journal.active = false;
                journal.previous = current.clone();
                journal.selected = current.clone();
                journal.operation = request.operation_id.clone();
                self.write_selection_journal(&path, &journal)?;
            }
            return Ok(reply(revision, &current));
        }
        let backup = self.recovery.join("provider-selection.before.toml");
        if !journal.active {
            let pending_backup = self.recovery.join("provider-selection.backup.pending");
            if pending_backup.exists() {
                fs::remove_file(&pending_backup).map_err(|_| ConfigError::Io)?;
            }
            securefs::create_protected(&pending_backup, before.as_bytes())
                .map_err(|_| ConfigError::Io)?;
            securefs::replace(&pending_backup, &backup).map_err(|_| ConfigError::Io)?;
        }
        match &target {
            Some(id) => document["model_provider"] = value(id),
            None => {
                document.remove("model_provider");
            }
        }
        if target == journal.original {
            let original = fs::read_to_string(&backup)
                .map_err(|_| ConfigError::Io)?
                .parse::<DocumentMut>()
                .map_err(|_| ConfigError::Conflict)?;
            if let Some(item) = original.get("model_provider") {
                document["model_provider"] = item.clone();
            }
        }
        journal.previous = current;
        journal.selected = target.clone();
        journal.operation = request.operation_id.clone();
        journal.active = target != journal.original;
        journal.committed = false;
        self.write_selection_journal(&path, &journal)?;
        let after = document.to_string();
        self.replace_config(after.as_bytes(), &config_revision)?;
        journal.committed = true;
        self.write_selection_journal(&path, &journal)?;
        Ok(ProviderSelectionReply {
            revision: selection_revision(
                &securefs::hash(after.as_bytes()),
                journal.revision_fence.as_deref(),
            ),
            provider: target.unwrap_or_else(|| "openai".into()),
            native_provider: journal.original.unwrap_or_else(|| "openai".into()),
        })
    }
    fn write_selection_journal(
        &self,
        path: &Path,
        journal: &SelectionJournal,
    ) -> Result<(), ConfigError> {
        let pending = self.recovery.join("provider-selection.pending");
        if pending.exists() {
            fs::remove_file(&pending).map_err(|_| ConfigError::Io)?;
        }
        securefs::create_protected(
            &pending,
            &serde_json::to_vec(journal).map_err(|_| ConfigError::Io)?,
        )
        .map_err(|_| ConfigError::Io)?;
        securefs::replace(&pending, path).map_err(|_| ConfigError::Io)
    }
    pub fn recover_provider_selection(&self) -> Result<(), ConfigError> {
        if !self.recovery.join("provider-selection.json").exists() {
            return Ok(());
        }
        let state = self.provider_selection(&ProviderSelectionRequest {
            operation_id: "selection-recovery-read".into(),
            expected_revision: None,
            provider: None,
            read_only: true,
            invalidate_previous_revision: false,
        })?;
        self.provider_selection(&ProviderSelectionRequest {
            operation_id: "selection-recovery".into(),
            expected_revision: Some(state.revision),
            provider: None,
            read_only: false,
            invalidate_previous_revision: false,
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_is_owned_reconciled_and_restores_only_its_field() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        fs::write(&config, "# owner\nmodel = 'original'\n").unwrap();
        let editor = ConfigEditor::new(config.clone(), root.path().join("recovery"), true).unwrap();
        let context = bridge_core::Context {
            installation_id: bridge_core::InstallationId("i".into()),
            host_id: bridge_core::HostId("local".into()),
            thread_id: Some(bridge_core::ThreadId("t".into())),
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        };
        let executable = std::env::current_exe().unwrap();
        let (candidate, _) =
            crate::engine::command_thread_provider_candidate(&context, 32000, &executable).unwrap();
        editor.ensure_thread_provider(&candidate).unwrap();
        let inspect = || ProviderSelectionRequest {
            operation_id: "inspect".into(),
            expected_revision: None,
            provider: None,
            read_only: true,
            invalidate_previous_revision: false,
        };
        let state = editor.provider_selection(&inspect()).unwrap();
        let late = ProviderSelectionRequest {
            operation_id: "late-select".into(),
            expected_revision: Some(state.revision.clone()),
            provider: Some(candidate.provider_id().into()),
            read_only: false,
            invalidate_previous_revision: false,
        };
        let original_config = fs::read(&config).unwrap();
        let recovered = editor
            .provider_selection(&ProviderSelectionRequest {
                operation_id: "selection-write-barrier".into(),
                invalidate_previous_revision: true,
                ..inspect()
            })
            .unwrap();
        assert_ne!(recovered.revision, state.revision);
        assert_eq!(fs::read(&config).unwrap(), original_config);
        let reopened =
            ConfigEditor::new(config.clone(), root.path().join("recovery"), true).unwrap();
        assert_eq!(
            reopened.provider_selection(&inspect()).unwrap().revision,
            recovered.revision
        );
        assert!(matches!(
            reopened.provider_selection(&late),
            Err(ConfigError::ConcurrentEdit)
        ));
        assert_eq!(fs::read(&config).unwrap(), original_config);
        let select = ProviderSelectionRequest {
            operation_id: "select".into(),
            expected_revision: Some(recovered.revision),
            ..late
        };
        assert_eq!(
            editor.provider_selection(&select).unwrap().provider,
            candidate.provider_id()
        );
        assert_eq!(
            editor.provider_selection(&select).unwrap().provider,
            candidate.provider_id(),
            "lost replies reconcile without a second mutation"
        );
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str("\n[unrelated]\nkeep = true\n");
        fs::write(&config, text).unwrap();
        let state = editor.provider_selection(&inspect()).unwrap();
        editor
            .provider_selection(&ProviderSelectionRequest {
                operation_id: "restore".into(),
                expected_revision: Some(state.revision),
                provider: None,
                read_only: false,
                invalidate_previous_revision: false,
            })
            .unwrap();
        let text = fs::read_to_string(&config).unwrap();
        assert!(!text.contains("model_provider ="));
        assert!(text.contains("keep = true"));
        assert!(text.contains("# owner"));
        let state = editor.provider_selection(&inspect()).unwrap();
        assert!(matches!(
            editor.provider_selection(&ProviderSelectionRequest {
                operation_id: "stale".into(),
                expected_revision: Some("stale".into()),
                provider: Some(candidate.provider_id().into()),
                read_only: false,
                invalidate_previous_revision: false,
            }),
            Err(ConfigError::ConcurrentEdit)
        ));
        editor
            .provider_selection(&ProviderSelectionRequest {
                operation_id: "select-again".into(),
                expected_revision: Some(state.revision),
                provider: Some(candidate.provider_id().into()),
                read_only: false,
                invalidate_previous_revision: false,
            })
            .unwrap();
        // A crash after the restore journal, before the file replacement, must
        // not adopt the still-installed Bridge provider as the native baseline.
        let journal_path = root.path().join("recovery/provider-selection.json");
        let mut journal: SelectionJournal =
            serde_json::from_slice(&fs::read(&journal_path).unwrap()).unwrap();
        journal.previous = Some(candidate.provider_id().into());
        journal.selected = None;
        journal.active = false;
        journal.committed = false;
        journal.operation = "crashed-restore".into();
        fs::write(&journal_path, serde_json::to_vec(&journal).unwrap()).unwrap();
        editor.recover_provider_selection().unwrap();
        assert!(
            !fs::read_to_string(&config)
                .unwrap()
                .contains("model_provider =")
        );
        editor.recover_provider_selection().unwrap();
        let state = editor.provider_selection(&inspect()).unwrap();
        assert_eq!(state.native_provider, "openai");
        editor
            .provider_selection(&ProviderSelectionRequest {
                operation_id: "select-after-recovery".into(),
                expected_revision: Some(state.revision),
                provider: Some(candidate.provider_id().into()),
                read_only: false,
                invalidate_previous_revision: false,
            })
            .unwrap();
        let text = fs::read_to_string(&config)
            .unwrap()
            .replace(candidate.provider_id(), "owner-edited-provider");
        fs::write(&config, text).unwrap();
        assert!(
            matches!(
                editor.provider_selection(&inspect()),
                Err(ConfigError::ConcurrentEdit)
            ),
            "never overwrite a foreign provider selection"
        );
    }
}

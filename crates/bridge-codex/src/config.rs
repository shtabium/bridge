//! Ownership-aware provider definitions and journaled selection. Never touches auth.json.
use bridge_storage::securefs;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Item, Table, value};
mod selection;
pub use selection::{ProviderSelectionReply, ProviderSelectionRequest};
fn json_item(v: &serde_json::Value) -> Result<Item, ConfigError> {
    Ok(match v {
        serde_json::Value::String(s) => value(s),
        serde_json::Value::Bool(b) => value(*b),
        serde_json::Value::Number(n) => value(n.as_i64().ok_or(ConfigError::Conflict)?),
        serde_json::Value::Array(a) => {
            let mut array = toml_edit::Array::new();
            for v in a {
                array.push(v.as_str().ok_or(ConfigError::Conflict)?);
            }
            Item::Value(toml_edit::Value::Array(array))
        }
        serde_json::Value::Object(o) => {
            let mut t = Table::new();
            for (k, v) in o {
                t[k] = json_item(v)?;
            }
            Item::Table(t)
        }
        _ => return Err(ConfigError::Conflict),
    })
}
fn item_matches(i: &Item, v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::String(s) => i.as_str() == Some(s),
        serde_json::Value::Bool(b) => i.as_bool() == Some(*b),
        serde_json::Value::Number(n) => i.as_integer() == n.as_i64(),
        serde_json::Value::Array(a) => i.as_array().is_some_and(|t| {
            t.len() == a.len() && t.iter().zip(a).all(|(x, y)| x.as_str() == y.as_str())
        }),
        serde_json::Value::Object(o) => i.as_table_like().is_some_and(|t| {
            t.len() == o.len()
                && o.iter()
                    .all(|(k, v)| t.get(k).is_some_and(|i| item_matches(i, v)))
        }),
        _ => false,
    }
}
const PROVIDER: &str = "shtabium_bridge";
fn default_provider() -> String {
    PROVIDER.into()
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    UnsupportedBuild,
    Conflict,
    InvalidPath,
    Io,
    Interrupted,
    ConcurrentEdit,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPoint {
    None,
    AfterJournal,
    AfterReplacement,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Journal {
    operation_id: String,
    #[serde(default = "default_provider")]
    provider: String,
    config_path: PathBuf,
    before_hash: String,
    installed: Vec<(String, serde_json::Value)>,
    state: String,
    #[serde(default)]
    previous_installed: Vec<(String, serde_json::Value)>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestorePreview {
    pub owned_fields: Vec<String>,
    pub conflicts: Vec<String>,
    pub completed: bool,
}
pub struct ConfigEditor {
    config: PathBuf,
    recovery: PathBuf,
    verified_build: bool,
}
struct Lock {
    _file: fs::File,
}
impl Drop for Lock {
    fn drop(&mut self) {
        // Release explicitly: a concurrent subprocess can briefly inherit the
        // open file description before exec closes its descriptors on Unix.
        let _ = FileExt::unlock(&self._file);
    }
}
impl ConfigEditor {
    pub fn new(
        config: PathBuf,
        recovery: PathBuf,
        verified_build: bool,
    ) -> Result<Self, ConfigError> {
        if config.file_name().is_none_or(|v| v != "config.toml")
            || fs::symlink_metadata(&config).is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(ConfigError::InvalidPath);
        }
        securefs::protected_dir(&recovery).map_err(|_| ConfigError::Io)?;
        Ok(Self {
            config,
            recovery,
            verified_build,
        })
    }
    fn lock(&self) -> Result<Lock, ConfigError> {
        let path = self.config.with_extension("bridge-lock");
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|_| ConfigError::Io)?;
        securefs::protect(&path).map_err(|_| ConfigError::Io)?;
        file.try_lock_exclusive()
            .map_err(|_| ConfigError::Conflict)?;
        Ok(Lock { _file: file })
    }
    fn journal_path(&self, id: &str) -> Result<PathBuf, ConfigError> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(ConfigError::InvalidPath);
        }
        Ok(self.recovery.join(format!("{id}.journal.json")))
    }
    fn read(&self) -> Result<String, ConfigError> {
        match fs::read_to_string(&self.config) {
            Ok(v) => Ok(v),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(_) => Err(ConfigError::Io),
        }
    }
    fn write_journal(&self, path: &Path, journal: &Journal) -> Result<(), ConfigError> {
        let temp = path.with_extension("pending");
        if temp.exists() {
            fs::remove_file(&temp).map_err(|_| ConfigError::Io)?;
        }
        securefs::create_protected(
            &temp,
            &serde_json::to_vec(journal).map_err(|_| ConfigError::Io)?,
        )
        .map_err(|_| ConfigError::Io)?;
        securefs::replace(&temp, path).map_err(|_| ConfigError::Io)
    }
    pub fn add_provider(
        &self,
        id: &str,
        port: u16,
        expected_hash: &str,
        crash: CrashPoint,
    ) -> Result<(), ConfigError> {
        if !self.verified_build {
            return Err(ConfigError::UnsupportedBuild);
        }
        if port == 0 {
            return Err(ConfigError::Conflict);
        }
        let _lock = self.lock()?;
        let journal_path = self.journal_path(id)?;
        if journal_path.exists() {
            // Existing intent must reconcile, never blindly repeat.
            let journal: Journal =
                serde_json::from_slice(&fs::read(journal_path).map_err(|_| ConfigError::Io)?)
                    .map_err(|_| ConfigError::Io)?;
            if journal.config_path != self.config
                || journal.before_hash != expected_hash
                || !journal.installed.iter().any(|(key, value)| {
                    key == "base_url"
                        && value.as_str() == Some(format!("http://127.0.0.1:{port}/v1").as_str())
                })
            {
                return Err(ConfigError::Conflict);
            }
            return if journal.state == "written"
                && self.restore_preview(id)?.owned_fields.len() == journal.installed.len()
            {
                Ok(())
            } else {
                Err(ConfigError::Interrupted)
            };
        }
        let before = self.read()?;
        if securefs::hash(before.as_bytes()) != expected_hash {
            return Err(ConfigError::Conflict);
        }
        let mut document = before
            .parse::<DocumentMut>()
            .map_err(|_| ConfigError::Conflict)?;
        if document
            .get("model_providers")
            .and_then(|v| v.get(PROVIDER))
            .is_some()
        {
            return Err(ConfigError::Conflict);
        }
        let installed: Vec<(String, serde_json::Value)> = vec![
            ("name".into(), serde_json::json!("Shtabium Bridge")),
            (
                "base_url".into(),
                serde_json::json!(format!("http://127.0.0.1:{port}/v1")),
            ),
            ("wire_api".into(), serde_json::json!("responses")),
        ];
        if document.get("model_providers").is_none() {
            document["model_providers"] = Item::Table(Table::new());
        }
        if !document["model_providers"].is_table() {
            return Err(ConfigError::Conflict);
        }
        let mut provider = Table::new();
        for (key, val) in &installed {
            provider[key] = json_item(val)?;
        }
        document["model_providers"][PROVIDER] = Item::Table(provider);
        securefs::create_protected(
            &self.recovery.join(format!("{id}.backup")),
            before.as_bytes(),
        )
        .map_err(|_| ConfigError::Io)?;
        let mut journal = Journal {
            operation_id: id.into(),
            provider: PROVIDER.into(),
            config_path: self.config.clone(),
            before_hash: expected_hash.into(),
            installed,
            state: "prepared".into(),
            previous_installed: vec![],
        };
        self.write_journal(&journal_path, &journal)?;
        if crash == CrashPoint::AfterJournal {
            return Err(ConfigError::Interrupted);
        }
        // A late external edit is surfaced instead of overwriting it.
        if securefs::hash(self.read()?.as_bytes()) != expected_hash {
            return Err(ConfigError::Conflict);
        }
        self.replace_config(document.to_string().as_bytes(), expected_hash)?;
        if crash == CrashPoint::AfterReplacement {
            return Err(ConfigError::Interrupted);
        }
        journal.state = "written".into();
        self.write_journal(&journal_path, &journal)
    }
    /// Persist only this sealed thread provider. Reopening a saved chat does not
    /// carry thread/start's transient config overrides into the engine.
    pub fn ensure_thread_provider(
        &self,
        candidate: &crate::engine::ThreadProviderCandidate,
    ) -> Result<(), ConfigError> {
        if !self.verified_build {
            return Err(ConfigError::UnsupportedBuild);
        }
        let provider = candidate.provider_id();
        if !crate::engine::is_thread_provider_id(provider) {
            return Err(ConfigError::Conflict);
        }
        let definition = candidate.config()["model_providers"][provider]
            .as_object()
            .ok_or(ConfigError::Conflict)?;
        let installed: Vec<_> = definition
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let id = format!("thread-{}", &provider["shtabium_bridge_thread_".len()..]);
        let _lock = self.lock()?;
        let path = self.journal_path(&id)?;
        let before = self.read()?;
        let before_hash = securefs::hash(before.as_bytes());
        let mut document = before
            .parse::<DocumentMut>()
            .map_err(|_| ConfigError::Conflict)?;
        let current = document
            .get("model_providers")
            .and_then(|p| p.get(provider));
        let mut journal = if path.exists() {
            let journal = self.load_journal(&id)?;
            if journal.provider != provider {
                return Err(ConfigError::Conflict);
            }
            if let Some(current) = current {
                let matches = |fields: &[(String, serde_json::Value)]| {
                    fields
                        .iter()
                        .all(|(k, v)| current.get(k).is_some_and(|i| item_matches(i, v)))
                };
                // Bridge owns this provider namespace. A stale endpoint or
                // command is reconciled from the current candidate rather
                // than making startup fail after a restart or upgrade.
                if journal.installed == installed && matches(&installed) {
                    let mut journal = journal;
                    journal.state = "written".into();
                    return self.write_journal(&path, &journal);
                }
            }
            journal
        } else {
            // Thread provider IDs are Bridge-owned namespace entries. Adopt a
            // pre-existing entry without requiring an old journal, then
            // reconcile the fields below. This handles upgrades and journals
            // removed by cleanup while preserving unrelated config fields.
            Journal {
                operation_id: id.clone(),
                provider: provider.into(),
                config_path: self.config.clone(),
                before_hash: before_hash.clone(),
                installed: installed.clone(),
                state: "prepared".into(),
                previous_installed: vec![],
            }
        };
        // Every update has its own protected preimage; never replace an old backup.
        let backup = self.recovery.join(format!("{id}-{before_hash}.backup"));
        if !backup.exists() {
            securefs::create_protected(&backup, before.as_bytes()).map_err(|_| ConfigError::Io)?;
        }
        journal.before_hash = before_hash.clone();
        journal.previous_installed = journal.installed.clone();
        journal.installed = installed;
        journal.state = "prepared".into();
        self.write_journal(&path, &journal)?;
        if document.get("model_providers").is_none() {
            document["model_providers"] = Item::Table(Table::new());
        }
        if !document["model_providers"].is_table() {
            return Err(ConfigError::Conflict);
        }
        // Replace owned fields only; preserve user-added sibling fields/comments.
        if document["model_providers"].get(provider).is_none() {
            document["model_providers"][provider] = Item::Table(Table::new());
        }
        for (key, val) in &journal.installed {
            document["model_providers"][provider][key] = json_item(val)?;
        }
        self.replace_config(document.to_string().as_bytes(), &before_hash)?;
        journal.state = "written".into();
        journal.previous_installed.clear();
        self.write_journal(&path, &journal)
    }
    fn replace_config(&self, bytes: &[u8], expected_hash: &str) -> Result<(), ConfigError> {
        // A crashed/failed ACL setup used to leave config.bridge-pending and
        // poison every subsequent save. Each attempt owns a unique staging
        // file, never consumes a stale payload, and cleans up on every error.
        let mut nonce = [0u8; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce)
            .map_err(|_| ConfigError::Io)?;
        let temporary = self
            .config
            .with_extension(format!("bridge-{}.pending", securefs::hash(&nonce)));
        let result = (|| {
            securefs::create_protected(&temporary, bytes).map_err(|_| ConfigError::Io)?;
            if securefs::hash(self.read()?.as_bytes()) != expected_hash {
                return Err(ConfigError::ConcurrentEdit);
            }
            securefs::replace(&temporary, &self.config).map_err(|_| ConfigError::Io)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
    fn load_journal(&self, id: &str) -> Result<Journal, ConfigError> {
        let journal: Journal =
            serde_json::from_slice(&fs::read(self.journal_path(id)?).map_err(|_| ConfigError::Io)?)
                .map_err(|_| ConfigError::Io)?;
        if journal.config_path != self.config {
            return Err(ConfigError::Conflict);
        }
        Ok(journal)
    }
    pub fn restore_preview(&self, id: &str) -> Result<RestorePreview, ConfigError> {
        let journal = self.load_journal(id)?;
        let document = self
            .read()?
            .parse::<DocumentMut>()
            .map_err(|_| ConfigError::Conflict)?;
        let mut owned_fields = Vec::new();
        let mut conflicts = Vec::new();
        for (key, installed) in &journal.installed {
            match document
                .get("model_providers")
                .and_then(|p| p.get(&journal.provider))
                .and_then(|p| p.get(key))
            {
                Some(current) if item_matches(current, installed) => owned_fields.push(key.clone()),
                Some(_) => conflicts.push(key.clone()),
                None => (),
            }
        }
        Ok(RestorePreview {
            owned_fields,
            conflicts,
            completed: journal.state == "restored",
        })
    }
    /// Local recovery deliberately remains available on an unknown/upgraded build.
    pub fn restore(&self, id: &str, crash: CrashPoint) -> Result<RestorePreview, ConfigError> {
        let _lock = self.lock()?;
        let mut journal = self.load_journal(id)?;
        let preview = self.restore_preview(id)?;
        if !preview.conflicts.is_empty() {
            return Err(ConfigError::Conflict);
        }
        let before = self.read()?;
        let hash = securefs::hash(before.as_bytes());
        let mut document = before
            .parse::<DocumentMut>()
            .map_err(|_| ConfigError::Conflict)?;
        if let Some(table) = document
            .get_mut("model_providers")
            .and_then(|p| p.get_mut(&journal.provider))
            .and_then(|p| p.as_table_mut())
        {
            for key in &preview.owned_fields {
                table.remove(key);
            }
            if table.is_empty() {
                document["model_providers"]
                    .as_table_mut()
                    .unwrap()
                    .remove(&journal.provider);
            }
        }
        journal.state = "restoring".into();
        self.write_journal(&self.journal_path(id)?, &journal)?;
        if crash == CrashPoint::AfterJournal {
            return Err(ConfigError::Interrupted);
        }
        if !preview.owned_fields.is_empty() {
            self.replace_config(document.to_string().as_bytes(), &hash)?;
        }
        if crash == CrashPoint::AfterReplacement {
            return Err(ConfigError::Interrupted);
        }
        if !self.restore_preview(id)?.owned_fields.is_empty() {
            return Err(ConfigError::Conflict);
        }
        journal.state = "restored".into();
        self.write_journal(&self.journal_path(id)?, &journal)?;
        self.restore_preview(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (tempfile::TempDir, ConfigEditor, String) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        let original="# preserved comment\nmodel = \"native-model\"\n[model_providers.existing]\nname = \"Untouched\"\n".to_string();
        fs::write(&path, &original).unwrap();
        fs::write(root.path().join("auth.json"), "fresh-oauth-fixture").unwrap();
        let editor = ConfigEditor::new(path, root.path().join("recovery"), true).unwrap();
        (root, editor, original)
    }
    #[test]
    fn saved_thread_provider_survives_reopen_updates_owned_fields_and_restores() {
        let (root, editor, original) = setup();
        let provider = format!("shtabium_bridge_thread_{}", "a".repeat(64));
        let exe = root.path().join("Bridge.exe");
        let (candidate, _) =
            crate::engine::restored_command_thread_provider_candidate(&provider, 32123, &exe)
                .unwrap();
        editor.ensure_thread_provider(&candidate).unwrap();
        let first = editor.read().unwrap();
        let parsed = first.parse::<DocumentMut>().unwrap();
        assert_eq!(
            parsed["model_providers"][&provider]["wire_api"].as_str(),
            Some("responses")
        );
        assert_eq!(
            parsed["model_providers"][&provider]["auth"]["command"].as_str(),
            exe.to_str()
        );
        assert!(!first.contains("bridge-thread-"));
        let changed = first.replace("native-model", "native-updated");
        fs::write(&editor.config, &changed).unwrap();
        let (candidate, _) =
            crate::engine::restored_command_thread_provider_candidate(&provider, 32124, &exe)
                .unwrap();
        editor.ensure_thread_provider(&candidate).unwrap();
        let updated = editor.read().unwrap();
        assert!(updated.contains("native-updated"));
        assert!(updated.contains("32124/v1"));
        editor.ensure_thread_provider(&candidate).unwrap();
        assert_eq!(editor.read().unwrap(), updated);
        let id = format!("thread-{}", "a".repeat(64));
        editor.restore(&id, CrashPoint::None).unwrap();
        assert_eq!(
            editor.read().unwrap(),
            original.replace("native-model", "native-updated")
        );
        assert_eq!(
            fs::read_to_string(root.path().join("auth.json")).unwrap(),
            "fresh-oauth-fixture"
        );
        // Restore is not a permanent ban: a new explicit route can reinstall
        // the same owned provider and create a fresh protected preimage.
        editor.ensure_thread_provider(&candidate).unwrap();
        assert!(editor.read().unwrap().contains("32124/v1"));
    }
    #[test]
    fn saved_provider_reconciles_stale_owned_fields_and_adopts_existing_table() {
        let (root, editor, _) = setup();
        let exe = root.path().join("Bridge.exe");
        let provider = format!("shtabium_bridge_thread_{}", "b".repeat(64));
        let (candidate, _) =
            crate::engine::restored_command_thread_provider_candidate(&provider, 32123, &exe)
                .unwrap();
        editor.ensure_thread_provider(&candidate).unwrap();
        let changed = editor.read().unwrap().replace("32123/v1", "32199/v1");
        fs::write(&editor.config, &changed).unwrap();
        editor.ensure_thread_provider(&candidate).unwrap();
        assert!(editor.read().unwrap().contains("32123/v1"));
        fs::remove_file(
            editor
                .recovery
                .join(format!("thread-{}.journal.json", "b".repeat(64))),
        )
        .unwrap();
        editor.ensure_thread_provider(&candidate).unwrap();
    }
    #[test]
    fn stale_staging_files_do_not_poison_saves_or_override_current_config() {
        let (root, editor, original) = setup();
        let stale = editor.config.with_extension("bridge-pending");
        for payload in ["", "model = \"stale-must-not-be-installed\"\n"] {
            fs::write(&stale, payload).unwrap();
            let provider = format!("shtabium_bridge_thread_{}", "c".repeat(64));
            let (candidate, _) = crate::engine::restored_command_thread_provider_candidate(
                &provider,
                32123,
                &root.path().join("Bridge.exe"),
            )
            .unwrap();
            editor.ensure_thread_provider(&candidate).unwrap();
            assert!(editor.read().unwrap().contains("native-model"));
            assert!(
                !editor
                    .read()
                    .unwrap()
                    .contains("stale-must-not-be-installed")
            );
            assert_eq!(fs::read_to_string(&stale).unwrap(), payload);
        }
        let before = editor.read().unwrap();
        assert_eq!(
            editor.replace_config(b"model = 'wrong'", &securefs::hash(original.as_bytes())),
            Err(ConfigError::ConcurrentEdit)
        );
        assert_eq!(editor.read().unwrap(), before);
        assert_eq!(
            fs::read_dir(root.path())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().ends_with(".pending"))
                .count(),
            0
        );
    }
    #[test]
    #[cfg(unix)]
    fn lock_release_is_explicit_even_if_a_descriptor_was_inherited() {
        let (_root, editor, _) = setup();
        let owner = editor.lock().unwrap();
        let inherited = owner._file.try_clone().unwrap();
        assert!(matches!(editor.lock(), Err(ConfigError::Conflict)));
        drop(owner);
        let next = editor
            .lock()
            .expect("release cannot wait for inherited descriptor");
        drop(next);
        drop(inherited);
    }
    #[test]
    fn preserves_comments_other_providers_and_current_oauth() {
        let (root, editor, original) = setup();
        editor
            .add_provider(
                "op",
                32123,
                &securefs::hash(original.as_bytes()),
                CrashPoint::None,
            )
            .unwrap();
        let added = editor.read().unwrap();
        assert!(added.contains("# preserved comment"));
        assert!(added.contains("native-model"));
        assert!(added.contains("Untouched"));
        fs::write(root.path().join("auth.json"), "refreshed-oauth-fixture").unwrap();
        editor.restore("op", CrashPoint::None).unwrap();
        assert_eq!(editor.read().unwrap(), original);
        assert_eq!(
            fs::read_to_string(root.path().join("auth.json")).unwrap(),
            "refreshed-oauth-fixture"
        );
    }
    #[test]
    fn external_edits_conflict_and_are_never_overwritten() {
        let (_root, editor, original) = setup();
        editor
            .add_provider(
                "op",
                32123,
                &securefs::hash(original.as_bytes()),
                CrashPoint::None,
            )
            .unwrap();
        let changed = editor
            .read()
            .unwrap()
            .replace("http://127.0.0.1:32123/v1", "http://external-edit.invalid");
        fs::write(&editor.config, &changed).unwrap();
        assert_eq!(
            editor.restore("op", CrashPoint::None),
            Err(ConfigError::Conflict)
        );
        assert_eq!(editor.read().unwrap(), changed);
    }
    #[test]
    fn stale_hash_rejects_before_any_config_mutation() {
        let (_root, editor, original) = setup();
        fs::write(&editor.config, format!("{original}\n# concurrent edit\n")).unwrap();
        assert_eq!(
            editor.add_provider(
                "op",
                32123,
                &securefs::hash(original.as_bytes()),
                CrashPoint::None
            ),
            Err(ConfigError::Conflict)
        );
        assert!(!editor.read().unwrap().contains(PROVIDER));
    }
    #[test]
    fn crashes_after_replacement_reconcile_without_replay() {
        let (_root, editor, original) = setup();
        assert_eq!(
            editor.add_provider(
                "op",
                32123,
                &securefs::hash(original.as_bytes()),
                CrashPoint::AfterReplacement
            ),
            Err(ConfigError::Interrupted)
        );
        assert_eq!(editor.restore_preview("op").unwrap().owned_fields.len(), 3);
        assert_eq!(
            editor.restore("op", CrashPoint::AfterReplacement),
            Err(ConfigError::Interrupted)
        );
        assert!(
            editor
                .restore_preview("op")
                .unwrap()
                .owned_fields
                .is_empty()
        );
        assert!(editor.restore("op", CrashPoint::None).unwrap().completed);
        assert_eq!(editor.read().unwrap(), original);
    }
    #[test]
    fn unknown_build_and_auth_file_fail_closed() {
        let (root, editor, original) = setup();
        let unknown =
            ConfigEditor::new(editor.config.clone(), root.path().join("unknown"), false).unwrap();
        assert_eq!(
            unknown.add_provider(
                "op",
                32123,
                &securefs::hash(original.as_bytes()),
                CrashPoint::None
            ),
            Err(ConfigError::UnsupportedBuild)
        );
        assert!(matches!(
            ConfigEditor::new(
                root.path().join("auth.json"),
                root.path().join("recovery"),
                true
            ),
            Err(ConfigError::InvalidPath)
        ));
    }
    #[test]
    fn repeated_operation_with_changed_port_conflicts() {
        let (_root, editor, original) = setup();
        let hash = securefs::hash(original.as_bytes());
        editor
            .add_provider("op", 32123, &hash, CrashPoint::None)
            .unwrap();
        assert_eq!(
            editor.add_provider("op", 32124, &hash, CrashPoint::None),
            Err(ConfigError::Conflict)
        );
        assert!(
            editor
                .add_provider("op", 32123, &hash, CrashPoint::None)
                .is_ok()
        );
    }
    #[test]
    fn restore_preserves_external_unrelated_edits() {
        let (_root, editor, original) = setup();
        editor
            .add_provider(
                "op",
                32123,
                &securefs::hash(original.as_bytes()),
                CrashPoint::None,
            )
            .unwrap();
        let changed = editor
            .read()
            .unwrap()
            .replace("native-model", "native-updated")
            + "\ncustom = \"user-added\"\n";
        fs::write(&editor.config, &changed).unwrap();
        editor.restore("op", CrashPoint::None).unwrap();
        let restored = editor.read().unwrap();
        assert!(restored.contains("native-updated"));
        assert!(restored.contains("user-added"));
        assert!(!restored.contains("http://127.0.0.1"));
    }
}

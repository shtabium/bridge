//! Offline ownership-journal recovery never opens SQLite or auth.json.
use bridge_codex::config::{ConfigEditor, CrashPoint};
use bridge_storage::securefs;
use fs2::FileExt;
use serde_json::{Value, json};
use std::{fs, path::Path};
pub fn preview(base: &Path, id: &str) -> Result<Value, String> {
    perform(base, &crate::codex_config()?, id, None)
}
pub fn restore(
    base: &Path,
    id: &str,
    expected: &str,
    explicit_closed: bool,
) -> Result<Value, String> {
    if !explicit_closed {
        return Err("Quit the helper and official Codex, then pass --codex-closed. No process is terminated by recovery.".into());
    }
    verify_desktop_closed()?;
    perform(base, &crate::codex_config()?, id, Some(expected))
}
fn perform(base: &Path, config: &Path, id: &str, expected: Option<&str>) -> Result<Value, String> {
    securefs::protected_dir(base).map_err(|_| "Protected recovery directory unavailable")?;
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(base.join("bridge.writer-lock"))
        .map_err(|_| "Recovery lock unavailable")?;
    securefs::protect(&base.join("bridge.writer-lock"))
        .map_err(|_| "Recovery lock protection failed")?;
    writer
        .try_lock_exclusive()
        .map_err(|_| "Helper is still running. Quit it before offline recovery.")?;
    let editor = ConfigEditor::new(config.to_path_buf(), base.join("recovery"), false)
        .map_err(|_| "Recovery journal unavailable")?;
    let preview = editor
        .restore_preview(id)
        .map_err(|_| "Ownership journal does not match this config")?;
    let config_hash = securefs::hash(&fs::read(config).map_err(|_| "Config unavailable")?);
    let details = json!({"journal_id":id,"owned_fields":preview.owned_fields,"conflicts":preview.conflicts,"completed":preview.completed,"current_config_hash":config_hash,"native_login_preserved":true});
    let hash = securefs::hash(details.to_string().as_bytes());
    if let Some(expected) = expected {
        if expected != hash {
            return Err("Config or ownership preview changed. Review again.".into());
        }
        let result = editor.restore(id, CrashPoint::None).map_err(
            |_| "Restore conflict or interruption; current OAuth and unrelated settings preserved",
        )?;
        return Ok(
            json!({"completed":result.completed,"conflicts":result.conflicts,"native_destination_verified":false,"native_network_verified":false,"sqlite_opened":false}),
        );
    }
    Ok(
        json!({"preview_hash":hash,"preview":details,"sqlite_opened":false,"require_before_commit":"Quit helper and official Codex; recovery verifies that Desktop is stopped."}),
    )
}
#[cfg(target_os = "macos")]
pub(crate) fn verify_desktop_closed() -> Result<(), String> {
    let installations = bridge_platform::discover()?;
    if installations.len() != 1 {
        return Err("Stopped-state check requires one official installed Codex".into());
    }
    if !bridge_platform::running_pids(&installations[0])?.is_empty() {
        return Err("Codex is still running; no recovery mutation attempted".into());
    }
    Ok(())
}
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn verify_desktop_closed() -> Result<(), String> {
    Err("Stopped Desktop verification requires Windows. No recovery mutation attempted.".into())
}
#[cfg(windows)]
pub(crate) fn verify_desktop_closed() -> Result<(), String> {
    use std::{
        io::Read,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let installations = bridge_platform::discover()?;
    if installations.len() != 1 {
        return Err("Stopped-state check requires one official installed Codex".into());
    }
    let executable = installations[0].executable()?;
    let script = r#"[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new(); $ErrorActionPreference='Stop'; $p=@(Get-CimInstance Win32_Process -Filter "Name='ChatGPT.exe'" | ForEach-Object { [pscustomobject]@{executable=$_.ExecutablePath} }); ConvertTo-Json -InputObject $p -Compress"#;
    use std::os::windows::process::CommandExt;
    let mut child = Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Stopped-state check unavailable")?;
    let output = child
        .stdout
        .take()
        .ok_or("Stopped-state output unavailable")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        output.take(65537).read_to_end(&mut bytes).map(|_| bytes)
    });
    let end = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Stopped-state check timed out; no native process terminated".into());
            }
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| "Stopped-state reader failed")?
        .map_err(|_| "Stopped-state read failed")?;
    if !status.success() || bytes.len() > 65536 {
        return Err("Stopped-state verification failed".into());
    }
    let processes: Vec<Value> =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid process evidence")?;
    for process in processes {
        let path = process["executable"]
            .as_str()
            .ok_or("An unidentifiable ChatGPT process is running")?;
        if std::path::Path::new(path) == executable {
            return Err("Official Codex is still running. Quit it before offline recovery.".into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_recovery_rejects_live_writer_and_stale_preview() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("bridge");
        let config = root.path().join("config.toml");
        fs::write(&config, "theme = 'dark'\n").unwrap();
        let editor = ConfigEditor::new(config.clone(), base.join("recovery"), true).unwrap();
        editor
            .add_provider(
                "installed",
                3000,
                &securefs::hash(&fs::read(&config).unwrap()),
                CrashPoint::None,
            )
            .unwrap();
        let preview = perform(&base, &config, "installed", None).unwrap();
        let writer = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(base.join("bridge.writer-lock"))
            .unwrap();
        writer.try_lock_exclusive().unwrap();
        assert!(perform(&base, &config, "installed", None).is_err());
        FileExt::unlock(&writer).unwrap();
        let original = fs::read_to_string(&config).unwrap();
        fs::write(&config, format!("# concurrent user edit\n{original}")).unwrap();
        assert!(
            perform(
                &base,
                &config,
                "installed",
                Some(preview["preview_hash"].as_str().unwrap())
            )
            .is_err()
        );
        assert!(
            fs::read_to_string(&config)
                .unwrap()
                .contains("shtabium_bridge")
        );
        assert!(
            fs::read_to_string(&config)
                .unwrap()
                .starts_with("# concurrent user edit")
        );
    }
    #[test]
    fn corrupt_sqlite_does_not_prevent_owned_restore_or_overwrite_current_oauth() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("bridge");
        let home = root.path().join("codex");
        fs::create_dir_all(&home).unwrap();
        let config = home.join("config.toml");
        fs::write(&config, "theme = 'dark'\n").unwrap();
        let editor = ConfigEditor::new(config.clone(), base.join("recovery"), true).unwrap();
        let hash = securefs::hash(&fs::read(&config).unwrap());
        editor
            .add_provider("installed", 3000, &hash, CrashPoint::None)
            .unwrap();
        fs::write(home.join("auth.json"), "current-oauth-sentinel").unwrap();
        fs::write(base.join("bridge.db"), "corrupt sqlite sentinel").unwrap();
        let raw = fs::read_to_string(&config).unwrap();
        fs::write(&config, format!("{raw}\nunrelated = 'preserved'\n")).unwrap();
        let preview = perform(&base, &config, "installed", None).unwrap();
        let result = perform(
            &base,
            &config,
            "installed",
            Some(preview["preview_hash"].as_str().unwrap()),
        )
        .unwrap();
        assert_eq!(result["sqlite_opened"], false);
        assert_eq!(
            fs::read_to_string(home.join("auth.json")).unwrap(),
            "current-oauth-sentinel"
        );
        assert!(fs::read_to_string(&config).unwrap().contains("preserved"));
        assert_eq!(
            fs::read_to_string(base.join("bridge.db")).unwrap(),
            "corrupt sqlite sentinel"
        );
    }
}

//! Manager-owned helper startup with bounded readiness and protected error output.
use crate::{LocalAction, ipc};
use bridge_storage::securefs;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Keep the latest launcher failure in protected, bounded local diagnostics.
pub fn record_launcher_error(base: &Path, detail: &str) -> std::io::Result<()> {
    securefs::protected_dir(base)?;
    let mut end = detail.len().min(8192);
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce)
        .map_err(|_| std::io::Error::other("Cannot create diagnostic filename"))?;
    let pending = base.join(format!(
        "launcher-startup-error-{}.pending",
        securefs::hash(&nonce)
    ));
    securefs::create_protected(&pending, &detail.as_bytes()[..end])?;
    let result = securefs::replace(&pending, &base.join("launcher-startup-error.txt"));
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

/// A protocol match does not prove that the helper owns this candidate's code
/// and injection bundle. Keep update identity content-based across ZIP paths.
pub(crate) fn runtime_identity(executable: &Path) -> Result<String, String> {
    let bundle = crate::injection_bundle_for(executable)?;
    let executable = fs::read(executable).map_err(|_| "Runtime binary identity unavailable")?;
    let bundle = bridge_codex::bundle::read(&bundle)?;
    Ok(securefs::hash(
        format!(
            "{}:{}",
            securefs::hash(&executable),
            securefs::hash(bundle.as_bytes())
        )
        .as_bytes(),
    ))
}
pub fn current_runtime_identity() -> Option<String> {
    static IDENTITY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    IDENTITY
        .get_or_init(|| runtime_identity(&std::env::current_exe().ok()?).ok())
        .clone()
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LauncherInstance {
    pid: u32,
    created: u64,
    identity: String,
}
pub fn record_launcher_instance(
    base: &Path,
    pid: u32,
    created: u64,
    identity: &str,
) -> Result<(), String> {
    securefs::protected_dir(base).map_err(|_| "Cannot protect launcher ownership")?;
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| "Cannot create launcher ownership receipt")?;
    let pending = base.join(format!("launcher-owner-{}.pending", securefs::hash(&nonce)));
    let data = serde_json::to_vec(&LauncherInstance {
        pid,
        created,
        identity: identity.into(),
    })
    .map_err(|_| "Cannot encode launcher ownership")?;
    securefs::create_protected(&pending, &data)
        .map_err(|_| "Cannot protect launcher ownership receipt")?;
    securefs::replace(&pending, &base.join("launcher-owner.json"))
        .map_err(|_| "Cannot save launcher ownership".into())
}
pub fn same_launcher_instance(
    base: &Path,
    identity: &str,
    live: impl FnOnce(u32, u64) -> bool,
) -> bool {
    use std::io::Read;
    let Ok(file) = fs::File::open(base.join("launcher-owner.json")) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(4097).read_to_end(&mut bytes).is_err() || bytes.len() > 4096 {
        return false;
    }
    let Ok(owner) = serde_json::from_slice::<LauncherInstance>(&bytes) else {
        return false;
    };
    owner.pid != 0
        && owner.created != 0
        && owner.identity == identity
        && live(owner.pid, owner.created)
}

pub fn ensure_running(base: &Path, helper: &Path, development: bool) -> Result<u32, String> {
    ensure_running_entry(base, helper, development, "serve")
}

/// Retry helper bootstrap, then reconcile listeners only. Never replay a
/// Desktop launch/restart whose previous outcome may be uncertain.
pub fn reconcile_desktop(
    base: &Path,
    helper: &Path,
    entry: &str,
    profile: &str,
) -> Result<crate::LocalResponse, String> {
    if !matches!(profile, "byok" | "shtabium") {
        return Err("Unknown connection profile".into());
    }
    ensure_running_entry(base, helper, false, entry)?;
    // A failure recorded before Desktop activation is unambiguous: Retry may
    // resume the authorized cold launch. Later phases remain reconciliation
    // only, so an uncertain activation reply can never duplicate Desktop.
    let pre_activation = matches!(
        crate::launcher::progress(base).as_str(),
        "runtime"
            | "helper_update"
            | "helper_store"
            | "helper_gateway"
            | "helper_ipc"
            | "account_sync"
            | "detecting"
            | "detected"
    );
    if pre_activation {
        ipc::call(
            base,
            LocalAction::ConnectDesktop {
                options: crate::launcher::ConnectOptions {
                    profile: Some(profile.into()),
                    ..Default::default()
                },
            },
        )
    } else {
        ipc::call(
            base,
            LocalAction::ReconnectDesktop {
                profile: Some(profile.into()),
            },
        )
    }
}

/// The packaged launcher hosts the same runtime through its private service mode.
pub fn ensure_running_entry(
    base: &Path,
    helper: &Path,
    development: bool,
    entry: &str,
) -> Result<u32, String> {
    let expected_runtime = if std::env::current_exe().ok().as_deref() == Some(helper) {
        current_runtime_identity()
    } else {
        runtime_identity(helper).ok()
    };
    let ready_probe = || {
        ipc::call_with_timeout(base, LocalAction::RuntimeReady, Duration::from_millis(500))
            .ok()
            .filter(|response| response.ok)
    };
    let ready_matches = |response: &crate::LocalResponse| {
        response.data["ipc_protocol_revision"] == 5
            && expected_runtime
                .as_ref()
                .is_none_or(|expected| response.data["runtime_identity"].as_str() == Some(expected))
    };
    let runtime_pid = |response: &crate::LocalResponse| {
        response.data["helper_pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
    };
    if let Some(response) = ready_probe()
        && ready_matches(&response)
        && let Some(pid) = runtime_pid(&response)
    {
        return Ok(pid);
    }
    // The legacy transport did not have a readiness action. Read the old
    // snapshot only when an existing store writer might require migration.
    let writer_active = || {
        use fs2::FileExt;
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(base.join("bridge.writer-lock"))
            .is_ok_and(|file| FileExt::try_lock_exclusive(&file).is_err())
    };
    let initial_status = if writer_active() {
        ipc::call_with_timeout(base, LocalAction::Status, Duration::from_secs(2))
            .ok()
            .filter(|status| status.ok)
    } else {
        None
    };
    let mut reuse_initial = initial_status.is_some();
    #[cfg(windows)]
    if entry == "--bridge-service" {
        // Migrate the previous split-binary candidate through its authenticated IPC.
        if let Some(status) = initial_status.as_ref()
            && status.data["ipc_protocol_revision"] == 2
        {
            crate::launcher::record_progress(base, "helper_update");
            let pid = status.data["helper_pid"]
                .as_u64()
                .and_then(|p| u32::try_from(p).ok())
                .ok_or("Legacy runtime PID unavailable")?;
            let detached = ipc::call(base, LocalAction::Detach)?;
            if !detached.ok {
                return Err("Legacy UI cleanup failed; runtime preserved".into());
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let status = ipc::call(base, LocalAction::Status)?;
                if status.ok
                    && status.data["attached"] == false
                    && status.data["detach_pending"] == false
                {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err("Legacy UI cleanup is pending. Leave Codex running; close the old Bridge helper after detaching its UI. No Desktop restart was performed.".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            bridge_platform::stop_legacy_runtime(pid)?;
            reuse_initial = false;
        }
    }
    if entry == "--bridge-service"
        && let Some(status) = initial_status.as_ref()
        && (status.data["ipc_protocol_revision"] == 3
            || (matches!(status.data["ipc_protocol_revision"].as_u64(), Some(4 | 5))
                && expected_runtime.as_ref().is_some_and(|expected| {
                    status.data["runtime_identity"].as_str() != Some(expected)
                })))
    {
        crate::launcher::record_progress(base, "helper_update");
        if status.data["gateway"]["in_flight"]
            .as_u64()
            .is_some_and(|n| n > 0)
        {
            return Err("Finish the active Shtabium response before updating Bridge".into());
        }
        reuse_initial = false;
        let detached = ipc::call(base, LocalAction::Detach)?;
        if !detached.ok {
            return Err("Previous Bridge UI cleanup failed".into());
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let status = ipc::call_with_timeout(base, LocalAction::Status, Duration::from_secs(2))?;
            if status.ok
                && status.data["attached"] == false
                && status.data["detach_pending"] == false
            {
                break;
            }
            if Instant::now() >= deadline {
                return Err("Previous Bridge UI is still closing; Codex has been preserved".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let shutdown = ipc::call(base, LocalAction::Shutdown)?;
        if !shutdown.ok {
            return Err("Previous runtime has not stopped; no replacement started".into());
        }
    }
    if reuse_initial && let Some(response) = initial_status.as_ref() {
        return if ready_matches(response) {
            runtime_pid(response).ok_or_else(|| "Helper identity unavailable".into())
        } else {
            Err("A different Bridge runtime owns the local store. Detach its UI and close Bridge before starting this build.".into())
        };
    }
    let replacing = initial_status.is_some();
    let deadline = Instant::now() + Duration::from_secs(if replacing { 10 } else { 60 });
    while writer_active() {
        if !replacing
            && let Some(response) = ready_probe()
            && ready_matches(&response)
            && let Some(pid) = runtime_pid(&response)
        {
            return Ok(pid);
        }
        if Instant::now() >= deadline {
            return Err("The previous Bridge process still holds the local store. Check the connection again after it finishes.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !helper.is_file() {
        return Err("Packaged helper missing beside manager".into());
    }
    securefs::protected_dir(base).map_err(|_| "Cannot protect helper startup diagnostics")?;
    let path = base.join("helper-startup-error.txt");
    // Create/protect before opening it as the child's stderr. Keep errors local;
    // never capture inference, conversation content or credential inputs.
    if !path.exists() {
        securefs::create_protected(&path, b"")
            .map_err(|_| "Cannot create protected startup diagnostics")?;
    }
    securefs::protect(&path).map_err(|_| "Cannot protect helper startup diagnostics")?;
    let stderr = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&path)
        .map_err(|_| "Cannot open helper startup diagnostics")?;
    let mut command = Command::new(helper);
    command
        .arg(entry)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    if development {
        command.arg("--development-commerce");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    // Use the exact manager-selected directory even in isolated lifecycle tests.
    let application_base = if development {
        base.parent().ok_or("Invalid preview data directory")?
    } else {
        base
    };
    let root = application_base.parent().ok_or("Invalid data directory")?;
    #[cfg(windows)]
    command.env("LOCALAPPDATA", root);
    #[cfg(unix)]
    command.env("XDG_DATA_HOME", root);
    let mut child = command.spawn().map_err(|error| {
        format!(
            "Helper could not start (OS error {:?})",
            error.raw_os_error()
        )
    })?;
    // Cold Windows starts can spend longer opening the protected store and
    // initializing the gateway before the named-pipe server becomes ready.
    // Keep observing this exact child instead of surfacing a retry that would
    // require the user to reconcile manually (or risk starting another one).
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(response) = ready_probe()
            && ready_matches(&response)
            && runtime_pid(&response) == Some(child.id())
        {
            return Ok(child.id());
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|_| "Cannot inspect helper startup")?
        {
            // The helper emits only its bounded, content-free startup errors.
            let error = fs::read_to_string(&path).unwrap_or_default();
            let error: String = error
                .chars()
                .filter(|c| !c.is_control() || *c == ' ')
                .take(512)
                .collect();
            return Err(format!(
                "Bridge helper exited during {} ({status}): {error}. Protected details: {}",
                crate::launcher::progress(base),
                path.display()
            ));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "Bridge helper {} did not become ready during {}. Check the existing startup again. Protected details: {}",
                child.id(),
                crate::launcher::progress(base),
                path.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    #[test]
    fn launcher_wakeup_requires_same_candidate_and_exact_live_process_lifetime() {
        let root = tempfile::tempdir().unwrap();
        assert!(!same_launcher_instance(root.path(), "new", |_, _| true));
        record_launcher_instance(root.path(), 12, 100, "new").unwrap();
        assert!(same_launcher_instance(
            root.path(),
            "new",
            |pid, created| pid == 12 && created == 100
        ));
        assert!(!same_launcher_instance(root.path(), "old", |_, _| true));
        assert!(!same_launcher_instance(root.path(), "new", |_, _| false));
        assert!(!same_launcher_instance(
            root.path(),
            "new",
            |pid, created| pid == 12 && created == 200
        ));
        fs::write(root.path().join("launcher-owner.json"), b"corrupt").unwrap();
        assert!(!same_launcher_instance(root.path(), "new", |_, _| true));
    }
    #[test]
    fn candidate_identity_tracks_binary_and_injection_across_paths() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        for root in [first.path(), second.path()] {
            fs::write(root.join("bridge.exe"), b"candidate binary").unwrap();
            fs::write(root.join("bridge-inject.js"), b"candidate UI").unwrap();
        }
        let expected = runtime_identity(&first.path().join("bridge.exe")).unwrap();
        assert_eq!(
            runtime_identity(&second.path().join("bridge.exe")).unwrap(),
            expected
        );
        fs::write(second.path().join("bridge-inject.js"), b"updated UI").unwrap();
        assert_ne!(
            runtime_identity(&second.path().join("bridge.exe")).unwrap(),
            expected
        );
        fs::write(second.path().join("bridge-inject.js"), b"candidate UI").unwrap();
        fs::write(second.path().join("bridge.exe"), b"updated binary").unwrap();
        assert_ne!(
            runtime_identity(&second.path().join("bridge.exe")).unwrap(),
            expected
        );
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn packaged_macos_identity_reads_tauri_resource() {
        let root = tempfile::tempdir().unwrap();
        let contents = root.path().join("Shtabium Bridge.app/Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::create_dir_all(contents.join("Resources/resources")).unwrap();
        let executable = contents.join("MacOS/bridge-manager");
        fs::write(&executable, b"candidate binary").unwrap();
        let bundle = contents.join("Resources/resources/bridge-inject.js");
        fs::write(&bundle, b"candidate UI").unwrap();
        let identity = runtime_identity(&executable).unwrap();
        fs::write(&bundle, b"updated UI").unwrap();
        assert_ne!(runtime_identity(&executable).unwrap(), identity);
    }
}

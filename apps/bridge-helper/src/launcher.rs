//! One authorized launch/restart followed by read-only readiness polling and one injection.
use crate::control::{ConnectionGuard, Control};
use bridge_codex::adapter::DesktopUiSession;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Content-free phase file, readable without waiting for the long startup IPC reply.
pub fn begin_progress(base: &std::path::Path) -> Result<(), String> {
    // Run before helper bootstrap/IPC, not only after ConnectDesktop reaches
    // the helper. Otherwise a cold start exposes the preceding run's phase.
    std::fs::write(base.join("launch-phase"), "runtime")
        .map_err(|_| "Cannot initialize launch progress".into())
}
pub fn record_progress(base: &std::path::Path, value: &str) {
    let _ = std::fs::write(base.join("launch-phase"), value);
}
pub fn progress(base: &std::path::Path) -> String {
    let phase = std::fs::read_to_string(base.join("launch-phase")).unwrap_or_default();
    match phase.as_str() {
        "helper_update" | "helper_store" | "helper_gateway" | "helper_ipc" | "account_sync"
        | "detecting" | "detected" | "debug_ready" | "restarting" | "relaunching" | "launching"
        | "waiting" | "injecting" | "ready" | "failed" => phase,
        _ => "runtime".into(),
    }
}
fn phase(control: &Arc<Mutex<Control>>, value: &str) {
    if let Ok(locked) = control.lock() {
        // Phases contain no user data or credentials. The parent is already protected.
        record_progress(&locked.base, value);
    }
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectOptions {
    /// Explicit launcher preference authorizing required non-debug restarts without a dialog.
    #[serde(default)]
    pub auto_restart: bool,
    pub restart_inventory: Option<String>,
    pub port: Option<u16>,
    pub target_id: Option<String>,
    /// Installation profile selected in the launcher. BYOK does not require
    /// the Shtabium account marker; provider setup happens in injected UI.
    #[serde(default)]
    pub profile: Option<String>,
}
pub fn connect_desktop(control: &Arc<Mutex<Control>>, allow_launch: bool) -> Result<Value, String> {
    connect_with_options(control, allow_launch, ConnectOptions::default())
}
/// Confirmation binds both process lifetimes and the exact observed window scope.
#[cfg(any(not(target_os = "macos"), test))]
#[derive(Debug, serde::Serialize)]
struct RestartPlan {
    processes: String,
    windows: std::collections::BTreeMap<u32, usize>,
    debug_pids: Vec<u32>,
}
#[cfg(any(not(target_os = "macos"), test))]
impl RestartPlan {
    fn selected(&self) -> String {
        self.processes
            .split(',')
            .filter(|entry| !entry.is_empty())
            .filter(|entry| {
                entry
                    .split(':')
                    .next()
                    .and_then(|value| value.parse::<u32>().ok())
                    .is_some_and(|pid| !self.debug_pids.contains(&pid))
            })
            .collect::<Vec<_>>()
            .join(",")
    }
    fn close_windows(&self) -> usize {
        self.windows
            .iter()
            .filter(|(pid, _)| !self.debug_pids.contains(pid))
            .map(|(_, count)| count)
            .sum()
    }
    fn keep_windows(&self) -> usize {
        self.windows
            .iter()
            .filter(|(pid, _)| self.debug_pids.contains(pid))
            .map(|(_, count)| count)
            .sum()
    }
    fn open_windows(&self) -> usize {
        usize::from(self.debug_pids.is_empty())
    }
    fn confirmation(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|_| "Restart scope unavailable".into())
    }
    fn needs_confirmation(
        &self,
        allow_launch: bool,
        options: &ConnectOptions,
    ) -> Result<bool, String> {
        Ok(!self.selected().is_empty()
            && (!allow_launch
                || (!options.auto_restart
                    && options.restart_inventory.as_deref()
                        != Some(self.confirmation()?.as_str()))))
    }
    fn decision(&self) -> Result<Value, String> {
        Ok(
            json!({"decision":"restart_required", "restart_inventory":self.confirmation()?,
            "total_windows":self.windows.values().sum::<usize>(), "close_windows":self.close_windows(),
            "keep_windows":self.keep_windows(), "open_windows":self.open_windows(),
            "close_instances":self.selected().split(',').filter(|entry| !entry.is_empty()).count()}),
        )
    }
}
pub fn connect_with_options(
    control: &Arc<Mutex<Control>>,
    allow_launch: bool,
    options: ConnectOptions,
) -> Result<Value, String> {
    // One bounded budget spans listener startup, document loading and workspace
    // setup. Do not spend a separate 12-second limit before React has mounted.
    let connection_deadline = Instant::now() + Duration::from_secs(90);
    let _connection = ConnectionGuard::claim(control)?;
    let mut epoch = {
        let mut locked = control.lock().map_err(|_| "Runtime state unavailable")?;
        locked.select_launch_profile(options.profile.as_deref())?;
        if locked.snapshot.development_mode {
            return Err("Managed launch cannot use synthetic commerce state".into());
        }
        locked.ui_epoch
    };
    // Validate the exact owned asset before discovery, close authorization or activation.
    let bundle = crate::injection_bundle()?;
    bridge_codex::bundle::read(&bundle)?;
    phase(control, "detecting");
    let installations = bridge_platform::discover()?;
    if installations.len() != 1 {
        return Err("Expected one official Codex installation".into());
    }
    let installation = installations[0].clone();
    control
        .lock()
        .map_err(|_| "Runtime state unavailable")?
        .desktop_installation = Some(installation.clone());
    phase(control, "detected");
    let (listeners, _) = debug_windows(&installation)?;
    let mut debug_pids: Vec<_> = listeners
        .iter()
        .map(|authority| authority.owner_pid)
        .collect();
    debug_pids.sort_unstable();
    debug_pids.dedup();
    let windows = window_counts(&installation)?;
    // Existing all-debug windows need no process-command-line inventory or close
    // preparation. Only the destructive branch asks for that slower evidence.
    if !listeners.is_empty() && windows.keys().all(|pid| debug_pids.contains(pid)) {
        phase(control, "debug_ready");
        return attach_windows(
            control,
            &installation,
            epoch,
            false,
            connection_deadline.saturating_duration_since(Instant::now()),
        );
    }
    #[cfg(target_os = "macos")]
    {
        // macOS never closes Codex for a managed restart. A non-debug instance
        // must be quit by the user before Bridge can launch one with CDP.
        bridge_platform::stop_for_managed_restart(&installation)?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let plan = RestartPlan {
            processes: bridge_platform::restart_inventory(&installation)?,
            windows,
            debug_pids,
        };
        let selected = plan.selected();
        if !selected.is_empty() {
            if plan.needs_confirmation(allow_launch, &options)? {
                return plan.decision();
            }
            check_intent(control, epoch)?;
            // Only the freshly classified non-debug main-process lifetimes may stop.
            // Debug processes and their renderer sessions remain untouched.
            phase(control, "restarting");
            bridge_platform::stop_reviewed_processes(&installation, &plan.processes, &selected)?;
            check_intent(control, epoch)?;
        }
    }
    if !listeners.is_empty() {
        // A composer failure never turns a valid debug process into a restart.
        phase(control, "debug_ready");
        return attach_windows(
            control,
            &installation,
            epoch,
            false,
            connection_deadline.saturating_duration_since(Instant::now()),
        );
    }
    if !allow_launch {
        return Err(
            "No trusted debug session found; this check did not launch or close Codex".into(),
        );
    }
    let reservation =
        bridge_platform::reserve_loopback_port().map_err(|_| "No debugging port available")?;
    let port = reservation
        .local_addr()
        .map_err(|_| "Debugging port unavailable")?
        .port();
    {
        let mut locked = control.lock().map_err(|_| "Runtime state unavailable")?;
        locked.validate_desktop_intent(epoch, false)?;
        // No debug process was retained. Release only old, stopped UI ownership.
        locked.release_stopped_desktop_ui();
        epoch = locked.ui_epoch;
    }
    check_intent(control, epoch)?;
    drop(reservation);
    phase(control, "launching");
    let activation = bridge_platform::launch(&installation, port);
    // Codex can open between the initial inventory and the launch request.
    #[cfg(target_os = "macos")]
    if activation.as_ref().err().map(String::as_str)
        == Some(bridge_platform::CODEX_RESTART_REQUIRED)
    {
        return Err(bridge_platform::CODEX_RESTART_REQUIRED.into());
    }
    let deadline = connection_deadline;
    phase(control, "waiting");
    // Activation is sent once. Native listener verification does not spawn a shell.
    loop {
        check_intent(control, epoch)?;
        if bridge_platform::verify_listener(&installation, port).is_ok() {
            return attach_windows(
                control,
                &installation,
                epoch,
                false,
                connection_deadline.saturating_duration_since(Instant::now()),
            );
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "Codex debug listener was not confirmed. Activation reply: {}. No launch was repeated.",
                activation.err().unwrap_or_else(|| "received".into())
            ));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}
fn check_intent(control: &Arc<Mutex<Control>>, epoch: u64) -> Result<(), String> {
    control
        .lock()
        .map_err(|_| "Runtime state unavailable")?
        .validate_desktop_intent(epoch, false)
}
type WindowTarget = (u16, String);
type DebugWindow = (
    bridge_platform::EndpointAuthority,
    bridge_codex::cdp::Target,
);
/// Each listener is qualified once per sweep, independently of composer readiness.
fn debug_windows(
    installation: &bridge_platform::DesktopInstallation,
) -> Result<(Vec<bridge_platform::EndpointAuthority>, Vec<DebugWindow>), String> {
    let mut listeners = Vec::new();
    let mut windows = Vec::new();
    for authority in bridge_platform::existing_listeners(installation)? {
        authority.validate(installation)?;
        let Ok(targets) = bridge_codex::cdp::list_targets(&authority) else {
            continue;
        };
        for target in targets {
            if bridge_codex::cdp::scoped_main_target(
                std::slice::from_ref(&target),
                &authority,
                Some(&target.id),
            )
            .is_ok()
            {
                windows.push((authority.clone(), target));
            }
        }
        listeners.push(authority);
    }
    windows.sort_by(|(a, t), (b, u)| (a.address.port(), &t.id).cmp(&(b.address.port(), &u.id)));
    Ok((listeners, windows))
}
/// Failures are local to a window, never to the remainder of the fleet.
fn attach_targets(
    targets: &[WindowTarget],
    mut attach: impl FnMut(u16, &str) -> Result<(), String>,
) -> Vec<(WindowTarget, String)> {
    targets
        .iter()
        .filter_map(|(port, target)| {
            attach(*port, target)
                .err()
                .map(|error| ((*port, target.clone()), error))
        })
        .collect()
}
fn attach_windows(
    control: &Arc<Mutex<Control>>,
    installation: &bridge_platform::DesktopInstallation,
    epoch: u64,
    automatic: bool,
    timeout: Duration,
) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    let mut sessions = std::collections::HashMap::<WindowTarget, DesktopUiSession>::new();
    let mut last_error = "Waiting for a supported Desktop main window".to_string();
    loop {
        {
            let locked = control.lock().map_err(|_| "Runtime state unavailable")?;
            locked.validate_desktop_intent(epoch, automatic)?;
        }
        let (_, windows) = debug_windows(installation)?;
        let observed: Vec<_> = windows
            .iter()
            .map(|(authority, target)| (authority.address.port(), target.id.clone()))
            .collect();
        sessions.retain(|key, _| observed.contains(key));
        let attached = control
            .lock()
            .map_err(|_| "Runtime state unavailable")?
            .attached_targets();
        let targets: Vec<_> = observed
            .iter()
            .filter(|key| !attached.contains(key))
            .cloned()
            .collect();
        let pending = attach_targets(&targets, |port, target| {
            check_intent(control, epoch)?;
            if control
                .lock()
                .map_err(|_| "Runtime state unavailable")?
                .owns_target(port, target)
            {
                return Err("Waiting for the previous UI to finish cleanup".into());
            }
            let key = (port, target.to_owned());
            if let std::collections::hash_map::Entry::Vacant(entry) = sessions.entry(key.clone()) {
                let authority = &windows
                    .iter()
                    .find(|(authority, candidate)| {
                        authority.address.port() == port && candidate.id == target
                    })
                    .ok_or("Window closed")?
                    .0;
                let mut context = control
                    .lock()
                    .map_err(|_| "Runtime state unavailable")?
                    .attachment_context();
                context.target_id = Some(target.to_owned());
                entry.insert(DesktopUiSession::attach(
                    installation.clone(),
                    authority.clone(),
                    context,
                )?);
            }
            let session = sessions.get_mut(&key).ok_or("Window session unavailable")?;
            if !session.ui_ready()? {
                return Err("Waiting for the Desktop document".into());
            }
            if !automatic {
                phase(control, "injecting");
            }
            let session = sessions.remove(&key).ok_or("Window session unavailable")?;
            let pid = windows
                .iter()
                .find(|(authority, candidate)| {
                    authority.address.port() == port && candidate.id == target
                })
                .ok_or("Window closed")?
                .0
                .owner_pid;
            crate::control::attach_prepared(control, session, pid, port, epoch, automatic, true)?;
            Ok(())
        });
        check_intent(control, epoch)?;
        // A stalled or unsupported secondary target must not hold a usable
        // primary window behind one global startup barrier. Return the
        // attached target's readiness independently; the monitor will retry
        // the remaining targets on its next sweep.
        let attached_count = control
            .lock()
            .map_err(|_| "Runtime state unavailable")?
            .attached_targets()
            .len();
        if attached_count > 0 && !pending.is_empty() {
            if !automatic {
                phase(control, "ready");
            }
            return Ok(json!({
                "coding_turn_sent": false,
                "attached_windows": attached_count,
                "pending_windows": pending.len(),
                "primary_pid": windows.first().map(|(authority, _)| authority.owner_pid),
                "reused_existing_debug": true,
            }));
        }
        if pending.is_empty() && !observed.is_empty() {
            if !automatic {
                phase(control, "ready");
            }
            return Ok(
                json!({"coding_turn_sent":false,"attached_windows":observed.len(),"primary_pid":windows.first().map(|(authority, _)| authority.owner_pid),"reused_existing_debug":true}),
            );
        }
        if let Some((_, error)) = pending.first() {
            last_error.clone_from(error);
            if error.starts_with("A non-Codex composer is already open.") {
                return Err(error.clone());
            }
        }
        if Instant::now() >= deadline {
            let attached = control
                .lock()
                .map_err(|_| "Runtime state unavailable")?
                .attached_targets()
                .len();
            return Err(format!(
                "Connected {attached} Codex window(s). {last_error}. Desktop was left open; no restart or coding turn was sent."
            ));
        }
        if !automatic {
            phase(control, "waiting");
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}
/// Scan targets on every owned listener without repeating package discovery on
/// the stable path. A native TCP snapshot replaces PowerShell socket polling.
pub fn monitor(control: Arc<Mutex<Control>>) {
    std::thread::spawn(move || {
        let mut last_discovery = Instant::now();
        let mut retry_delay = Duration::from_millis(500);
        loop {
            std::thread::sleep(retry_delay);
            let (mut installation, epoch) = {
                let Ok(locked) = control.lock() else {
                    break;
                };
                if locked.shutdown {
                    break;
                }
                if !locked.auto_attach {
                    continue;
                }
                (locked.desktop_installation.clone(), locked.ui_epoch)
            };
            let Ok(_connection) = ConnectionGuard::claim(&control) else {
                continue;
            };
            if installation
                .as_ref()
                .is_none_or(|item| !item.install_location.exists())
                && last_discovery.elapsed() >= Duration::from_secs(10)
            {
                last_discovery = Instant::now();
                if let Ok(items) = bridge_platform::discover()
                    && items.len() == 1
                {
                    installation = items.into_iter().next();
                    if let Ok(mut locked) = control.lock() {
                        locked.desktop_installation = installation.clone();
                    }
                }
            }
            let Some(installation) = installation else {
                continue;
            };
            let result = attach_windows(
                &control,
                &installation,
                epoch,
                true,
                Duration::from_millis(800),
            );
            if result.is_ok() {
                retry_delay = Duration::from_secs(if cfg!(target_os = "macos") { 2 } else { 1 });
            } else {
                retry_delay = (retry_delay + retry_delay).min(Duration::from_secs(8));
            }
            // MSIX can retain the old installation directory after an update.
            // Failed recovery must eventually rediscover the current package,
            // even when that old path still exists. Stable scans stay shell-free.
            if result.is_err() && last_discovery.elapsed() >= Duration::from_secs(10) {
                last_discovery = Instant::now();
                if let Ok(items) = bridge_platform::discover()
                    && items.len() == 1
                    && let Ok(mut locked) = control.lock()
                {
                    locked.desktop_installation = items.into_iter().next();
                }
            }
        }
    });
}
#[cfg(windows)]
fn window_counts(
    installation: &bridge_platform::DesktopInstallation,
) -> Result<std::collections::BTreeMap<u32, usize>, String> {
    bridge_platform::activation::desktop_window_counts(installation)
}
#[cfg(not(windows))]
fn window_counts(
    _: &bridge_platform::DesktopInstallation,
) -> Result<std::collections::BTreeMap<u32, usize>, String> {
    Ok(Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restart_scope_counts_windows_preserves_debug_and_opens_only_when_none_remain() {
        for (debug, closed, kept, opened, selected) in [
            (vec![], 5, 0, 1, "10:100,20:200"),
            (vec![10], 3, 2, 0, "20:200"),
            (vec![20], 2, 3, 0, "10:100"),
            (vec![10, 20], 0, 5, 0, ""),
        ] {
            let plan = RestartPlan {
                processes: "10:100,20:200".into(),
                windows: [(10, 2), (20, 3)].into(),
                debug_pids: debug,
            };
            assert_eq!(plan.selected(), selected);
            assert_eq!(plan.close_windows(), closed);
            assert_eq!(plan.keep_windows(), kept);
            assert_eq!(plan.open_windows(), opened);
            let decision = plan.decision().unwrap();
            assert_eq!(decision["total_windows"], 5);
            assert_eq!(decision["close_windows"], closed);
            assert_eq!(decision["keep_windows"], kept);
            assert_eq!(decision["open_windows"], opened);
        }
        let mut plan = RestartPlan {
            processes: "10:100,20:200".into(),
            windows: [(10, 2), (20, 1)].into(),
            debug_pids: vec![10],
        };
        let reviewed = plan.confirmation().unwrap();
        plan.windows.insert(20, 2);
        assert_ne!(plan.confirmation().unwrap(), reviewed);
        plan.windows.insert(20, 1);
        plan.debug_pids.push(20);
        assert_ne!(plan.confirmation().unwrap(), reviewed);
        plan.debug_pids.pop();
        plan.processes = "10:101,20:200".into();
        assert_ne!(plan.confirmation().unwrap(), reviewed);
        let cold = RestartPlan {
            processes: "".into(),
            windows: Default::default(),
            debug_pids: vec![],
        };
        assert_eq!(cold.selected(), "");
        assert_eq!(cold.open_windows(), 1);
        assert_eq!(cold.close_windows(), 0);
    }
    #[test]
    fn auto_restart_authorizes_only_launch_enabled_scoped_restarts() {
        let mut plan = RestartPlan {
            processes: "10:100,20:200".into(),
            windows: [(10, 2), (20, 1)].into(),
            debug_pids: vec![10],
        };
        let mut options = ConnectOptions {
            auto_restart: false,
            ..Default::default()
        };
        assert!(plan.needs_confirmation(true, &options).unwrap());
        options.restart_inventory = Some(plan.confirmation().unwrap());
        assert!(!plan.needs_confirmation(true, &options).unwrap());
        assert!(plan.needs_confirmation(false, &options).unwrap());
        plan.windows.insert(20, 2);
        assert!(plan.needs_confirmation(true, &options).unwrap());
        options.auto_restart = true;
        assert!(!plan.needs_confirmation(true, &options).unwrap());
        assert!(plan.needs_confirmation(false, &options).unwrap());
    }
    #[test]
    fn multiwindow_sweeps_visit_every_listener_despite_a_loading_or_closed_window() {
        let targets = vec![(4000, "A".into()), (4000, "B".into()), (5000, "C".into())];
        let mut visited = Vec::new();
        let pending = attach_targets(&targets, |port, target| {
            visited.push((port, target.to_owned()));
            if target == "A" {
                Err("loading".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(visited, targets);
        assert_eq!(pending, vec![((4000, "A".into()), "loading".into())]);
        let pending = attach_targets(&targets, |_, target| {
            if target == "B" {
                Err("closed".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].0.1, "B");
    }
    #[test]
    fn pending_launch_is_cancelled_by_hide_logout_shutdown_and_new_generation() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open(root.path().into(), false).unwrap(),
        ));
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        let epoch = control.lock().unwrap().ui_epoch;
        assert!(check_intent(&control, epoch).is_ok());
        control
            .lock()
            .unwrap()
            .respond("hide".into(), crate::LocalAction::Detach);
        assert!(check_intent(&control, epoch).is_err());
        let epoch = control.lock().unwrap().ui_epoch;
        crate::preview_account::logout(root.path()).unwrap();
        assert!(check_intent(&control, epoch).is_err());
        crate::preview_account::login(root.path(), "login", "password").unwrap();
        control.lock().unwrap().shutdown = true;
        assert!(check_intent(&control, epoch).is_err());
    }
    #[test]
    fn byok_launch_intent_does_not_require_hosted_login_or_saved_providers() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open(root.path().into(), false).unwrap(),
        ));
        control
            .lock()
            .unwrap()
            .select_launch_profile(Some("byok"))
            .unwrap();
        let epoch = control.lock().unwrap().ui_epoch;
        assert!(!crate::account::signed_in(root.path()));
        assert!(!crate::byok_configured(root.path()));
        assert!(check_intent(&control, epoch).is_ok());
        control
            .lock()
            .unwrap()
            .handle(crate::LocalAction::Detach)
            .unwrap();
        assert!(check_intent(&control, epoch).is_err());
        let epoch = control.lock().unwrap().ui_epoch;
        assert!(check_intent(&control, epoch).is_ok());
        control
            .lock()
            .unwrap()
            .handle(crate::LocalAction::PreviewLogout)
            .unwrap();
        assert!(check_intent(&control, epoch).is_err());
        let epoch = control.lock().unwrap().ui_epoch;
        let error = check_intent(&control, epoch);
        assert!(error.unwrap_err().contains("Choose BYOK"));
    }
    #[test]
    fn logged_out_start_is_rejected_before_discovery_or_restart() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open(root.path().into(), false).unwrap(),
        ));
        assert!(
            connect_desktop(&control, true)
                .unwrap_err()
                .contains("Sign in")
        );
        assert!(!root.path().join("launch-phase").exists());
    }
    #[test]
    fn progress_is_allowlisted_and_content_free() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("launch-phase"), "conversation text").unwrap();
        assert_eq!(progress(root.path()), "runtime");
        std::fs::write(root.path().join("launch-phase"), "relaunching").unwrap();
        assert_eq!(progress(root.path()), "relaunching");
        for stale in ["ready", "injecting", "failed", "waiting"] {
            std::fs::write(root.path().join("launch-phase"), stale).unwrap();
            begin_progress(root.path()).unwrap();
            assert_eq!(progress(root.path()), "runtime");
            std::fs::write(root.path().join("launch-phase"), "detecting").unwrap();
            assert_eq!(progress(root.path()), "detecting");
        }
    }
}

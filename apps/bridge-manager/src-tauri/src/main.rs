#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(any(windows, target_os = "macos"))]
mod deep_link;
#[cfg(any(windows, target_os = "macos"))]
mod manager {
    use super::deep_link::Navigation;
    #[cfg(windows)]
    use super::deep_link::relay;
    use bridge_helper::payment_return::Link;
    use bridge_helper::{LocalAction, data_directory, ipc};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use tauri::Manager;
    use tauri_plugin_updater::UpdaterExt;
    #[cfg(target_os = "macos")]
    fn dock_policy(main_visible: bool) -> tauri::ActivationPolicy {
        if main_visible {
            tauri::ActivationPolicy::Regular
        } else {
            tauri::ActivationPolicy::Accessory
        }
    }
    #[cfg(target_os = "macos")]
    fn sync_dock(app: &tauri::AppHandle) {
        let visible = app
            .get_webview_window("main")
            .is_some_and(|window| window.is_visible().unwrap_or(false));
        let _ = app.set_activation_policy(dock_policy(visible));
    }
    #[cfg(all(test, target_os = "macos"))]
    #[test]
    fn dock_presence_follows_main_window_only() {
        assert!(matches!(
            dock_policy(true),
            tauri::ActivationPolicy::Regular
        ));
        assert!(matches!(
            dock_policy(false),
            tauri::ActivationPolicy::Accessory
        ));
    }
    #[cfg(windows)]
    fn sync_dock(_app: &tauri::AppHandle) {}
    #[cfg(target_os = "macos")]
    static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
    struct TrayStatus(std::sync::Mutex<String>);
    #[derive(Default)]
    struct TrayLayout {
        height: Option<f64>,
        pending_open: Option<tauri::PhysicalPosition<f64>>,
    }
    #[derive(Default)]
    struct TrayWindow(std::sync::Mutex<TrayLayout>);
    struct LaunchState {
        busy: AtomicBool,
        progress_ready: AtomicBool,
        sign_out_revision: AtomicU32,
        outcome: std::sync::Mutex<Option<Result<serde_json::Value, String>>>,
        selected_profile: std::sync::Mutex<String>,
    }
    fn remembered_profile(base: &std::path::Path) -> String {
        std::fs::read_to_string(base.join("launcher-selected-profile"))
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| matches!(value.as_str(), "shtabium" | "byok"))
            .unwrap_or_else(|| "shtabium".into())
    }
    fn remember_profile(base: &std::path::Path, profile: &str) {
        if matches!(profile, "shtabium" | "byok") {
            let _ = std::fs::write(base.join("launcher-selected-profile"), profile);
        }
    }
    struct BusyGuard<'a>(&'a LaunchState);
    impl Drop for BusyGuard<'_> {
        fn drop(&mut self) {
            self.0.progress_ready.store(false, Ordering::SeqCst);
            self.0.busy.store(false, Ordering::SeqCst);
        }
    }
    fn claim(state: &LaunchState) -> Result<BusyGuard<'_>, String> {
        state
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "A Bridge operation is running; wait for its result")?;
        let guard = BusyGuard(state);
        bridge_helper::launcher::begin_progress(&base(false)?)?;
        state.progress_ready.store(true, Ordering::SeqCst);
        Ok(guard)
    }
    fn localized_status(text: &str) -> String {
        let key = match text.strip_prefix("Shtabium Bridge · ").unwrap_or(text) {
            "Starting…" => "native.starting",
            "Signed out" => "native.signedOut",
            "Connecting to Codex…" => "native.connecting",
            "Choose how to connect" => "native.chooseConnection",
            "Shown in Codex" => "native.shown",
            "Hidden in Codex" => "native.hidden",
            "Startup needs attention" => "native.startupAttention",
            "Codex is closed" => "native.codexClosed",
            "UI cleanup pending" => "native.cleanupPending",
            "Reconnecting UI…" => "native.reconnecting",
            "UI detached · Native Codex available" => "native.detached",
            "Connection needs attention" => "native.connectionAttention",
            value if value.starts_with("Quit blocked:") => "native.quitBlocked",
            _ => return text.to_owned(),
        };
        base(false)
            .map(|base| {
                format!(
                    "Shtabium Bridge · {}",
                    bridge_helper::language::native_text(&base, key)
                )
            })
            .unwrap_or_else(|_| text.to_owned())
    }
    fn refresh_native_language(app: &tauri::AppHandle) {
        if let Some(status) = app.try_state::<TrayStatus>() {
            if let Ok(value) = status.0.lock() {
                if let Some(tray) = app.tray_by_id("bridge") {
                    let _ = tray.set_tooltip(Some(localized_status(&value)));
                }
            }
        }
        #[cfg(target_os = "macos")]
        if let (Some(menu), Ok(base)) = (app.menu(), base(false)) {
            if let Some(tauri::menu::MenuItemKind::MenuItem(quit)) =
                menu.get("bridge_graceful_quit")
            {
                let _ = quit.set_text(bridge_helper::language::native_text(&base, "native.quit"));
            }
        }
    }
    fn set_status(app: &tauri::AppHandle, text: &str) {
        if let Some(status) = app.try_state::<TrayStatus>() {
            if let Ok(mut value) = status.0.lock() {
                *value = text.to_owned();
            }
        }
        refresh_native_language(app);
    }
    fn detach_and_wait(base: &std::path::Path, shutdown: bool) -> Result<(), String> {
        let response = ipc::call(base, LocalAction::Detach)?;
        if !response.ok {
            return Err(response.error.unwrap_or("Hide failed".into()));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let response = ipc::call(base, LocalAction::Status)?;
            if response.ok
                && response.data["attached"] == false
                && response.data["detach_pending"] == false
            {
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err("UI cleanup pending; check status before retrying".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if shutdown {
            let response = ipc::call(base, LocalAction::Shutdown)?;
            if !response.ok {
                return Err(response.error.unwrap_or("Runtime shutdown failed".into()));
            }
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    fn request_graceful_quit(handle: tauri::AppHandle) {
        if QUIT_REQUESTED.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::spawn(move || {
            let result = base(false).and_then(|base| detach_and_wait(&base, true));
            if let Err(error) = result {
                set_status(&handle, &format!("Shtabium Bridge · Quit blocked: {error}"));
                if let Some(main) = handle.get_webview_window("main") {
                    let _ = main.show();
                    sync_dock(&handle);
                    let _ = main.set_focus();
                }
                QUIT_REQUESTED.store(false, Ordering::SeqCst);
            } else {
                handle.exit(0);
            }
        });
    }
    pub fn service() -> Result<(), String> {
        let development = std::env::args().any(|a| a == "--development-commerce");
        let base = base(development)?;
        bridge_helper::launcher::record_progress(&base, "helper_store");
        let control = std::sync::Arc::new(std::sync::Mutex::new(
            bridge_helper::control::Control::open(base.clone(), development)?,
        ));
        // User exit must remain possible if another worker is blocked in CDP
        // while holding Control. This protected, identity-scoped signal stops
        // only this Bridge runtime; Codex remains open.
        let _ = std::fs::remove_file(base.join("quit-runtime"));
        let quit_base = base.clone();
        let quit_control = control.clone();
        let identity = bridge_helper::startup::current_runtime_identity();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if identity.as_deref().is_some_and(|expected| {
                    std::fs::read_to_string(quit_base.join("quit-runtime"))
                        .is_ok_and(|value| value == expected)
                }) {
                    std::thread::spawn(move || {
                        if let Ok(mut locked) = quit_control.lock() {
                            let _ = locked.handle(LocalAction::Detach);
                            locked.shutdown = true;
                        }
                    });
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    std::process::exit(0);
                }
            }
        });
        bridge_helper::launcher::record_progress(&base, "helper_gateway");
        bridge_helper::gateway::start(&control)?;
        {
            let locked = control.lock().map_err(|_| "Runtime state unavailable")?;
            if !bridge_helper::account::signed_in(&base) {
                if let Some((_, gateway)) = &locked.gateway {
                    gateway.stop_admission();
                }
            }
        }
        bridge_helper::launcher::monitor(control.clone());
        bridge_helper::launcher::record_progress(&base, "helper_ipc");
        ipc::serve(&base, control)
    }
    #[tauri::command]
    fn fit_window(
        window: tauri::WebviewWindow,
        height: f64,
        reveal: Option<bool>,
    ) -> Result<(), String> {
        let tray = window.label() == "tray";
        match window.label() {
            "main" => guard(&window)?,
            "tray" => guard_tray(&window)?,
            _ => return Err("Unknown window".into()),
        }
        if !height.is_finite() || !(160.0..=1600.0).contains(&height) {
            return Err("Invalid content height".into());
        }
        let visible = window.is_visible().unwrap_or(false);
        if tray {
            let state = window.state::<TrayWindow>();
            let pending_open = {
                let mut layout = state.0.lock().map_err(|_| "Tray layout unavailable")?;
                layout.height = Some(height);
                layout.pending_open.take()
            };
            if !visible {
                if let Some(point) = pending_open {
                    reveal_tray(&window, point, height);
                }
                return Ok(());
            }
        }
        // Ignore delayed launcher fitting after handoff.
        let first_show = !visible && window.label() == "main" && reveal == Some(true);
        if !visible && !first_show {
            return Err("Window is hidden; fit on its next visible focus".into());
        }
        let monitor = window
            .current_monitor()
            .map_err(|_| "Monitor unavailable")?;
        let scale = window
            .scale_factor()
            .map_err(|_| "Window scale unavailable")?;
        let old_size = window.outer_size().map_err(|_| "Window size unavailable")?;
        let inner = window.inner_size().map_err(|_| "Window size unavailable")?;
        let maximum = monitor
            .as_ref()
            .map(|m| m.size().height as f64 / scale - 96.0)
            .unwrap_or(900.0)
            .max(180.0);
        let fitted = height
            .ceil()
            .clamp(if tray { 180.0 } else { 260.0 }, maximum.max(360.0));
        if (inner.height as f64 - fitted * scale).abs() >= 1.0 {
            window
                .set_size(tauri::LogicalSize::new(inner.width as f64 / scale, fitted))
                .map_err(|_| "Cannot fit window")?;
        }
        if !tray {
            if first_show {
                let _ = window.center();
                window.show().map_err(|_| "Cannot open launcher")?;
                sync_dock(window.app_handle());
                let _ = window.set_focus();
            }
            return Ok(());
        }
        if let (Some(monitor), Ok(point), Ok(size)) =
            (monitor, window.outer_position(), window.outer_size())
        {
            let top = monitor.position().y + 8;
            let bottom =
                (monitor.position().y + monitor.size().height as i32 - size.height as i32 - 48)
                    .max(top);
            let y = point.y + old_size.height as i32 - size.height as i32;
            let _ =
                window.set_position(tauri::PhysicalPosition::new(point.x, y.clamp(top, bottom)));
        }
        Ok(())
    }
    #[tauri::command]
    fn dismiss_launcher(window: tauri::WebviewWindow) -> Result<(), String> {
        guard(&window)?;
        window
            .hide()
            .map_err(|_| "Cannot hide launcher".to_owned())?;
        sync_dock(window.app_handle());
        Ok(())
    }
    #[tauri::command]
    fn start_dragging(window: tauri::WebviewWindow) -> Result<(), String> {
        guard(&window)?;
        #[cfg(windows)]
        {
            // Native dragging enters a modal move loop. Reject delayed WebView
            // invocations after release or after focus left this launcher.
            if unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) } >= 0
                || !window.is_visible().unwrap_or(false)
                || unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                    != window.hwnd().map_err(|_| "Launcher handle unavailable")?.0 as _
            {
                return Ok(());
            }
        }
        #[cfg(target_os = "macos")]
        if !window.is_visible().unwrap_or(false) {
            return Ok(());
        }
        window
            .start_dragging()
            .map_err(|_| "Cannot drag launcher".into())
    }
    #[tauri::command]
    async fn go_to_shtabium(
        options: Option<serde_json::Value>,
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<serde_json::Value, serde_json::Value> {
        go_to_shtabium_inner(options, window, app, state)
            .await
            .map_err(|message| {
                record_startup_diagnostic(&message);
                launch_failure(message)
            })
    }
    async fn go_to_shtabium_inner(
        options: Option<serde_json::Value>,
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<serde_json::Value, String> {
        guard(&window)?;
        let _busy = claim(&state)?;
        let mut raw_options = options.unwrap_or_else(|| serde_json::json!({}));
        let activate_only = raw_options
            .as_object_mut()
            .and_then(|value| value.remove("activate_only"))
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        let options =
            serde_json::from_value(raw_options).map_err(|_| "Invalid connection options")?;
        let data = tauri::async_runtime::spawn_blocking(move || {
            let installations = bridge_platform::discover()?;
            if installations.len() != 1 {
                return Err("Expected one official Codex installation".to_string());
            }
            let installation = &installations[0];
            let response = if activate_only {
                serde_json::json!({})
            } else {
                connect_desktop(options)?
            };
            if response["decision"].is_string() {
                return Ok(response);
            }
            bridge_platform::activation::go_to_desktop_for_process(
                installation,
                response["primary_pid"].as_u64().map(|pid| pid as u32),
            )?;
            Ok::<_, String>(response)
        })
        .await
        .map_err(|_| "Codex activation task failed")??;
        if data["decision"].is_string() {
            return Ok(data);
        }
        // Hide all Bridge-owned foreground surfaces only after the native
        // handoff has been observed. No retry restarts Desktop on focus error.
        if let Some(tray) = app.get_webview_window("tray") {
            let _ = tray.hide();
        }
        window
            .hide()
            .map_err(|_| "Cannot hide launcher".to_owned())?;
        sync_dock(&app);
        Ok(data)
    }
    #[tauri::command]
    fn launcher_navigation(
        window: tauri::WebviewWindow,
        navigation: tauri::State<'_, Navigation>,
    ) -> Result<Option<serde_json::Value>, String> {
        guard(&window)?;
        Ok(navigation.take().map(|opened| {
            serde_json::json!({
                "kind": opened.kind,
                "revision": opened.revision
            })
        }))
    }

    #[tauri::command]
    fn launcher_navigation_close(
        window: tauri::WebviewWindow,
        navigation: tauri::State<'_, Navigation>,
        revision: u32,
    ) -> Result<(), String> {
        guard(&window)?;
        navigation.close(revision);
        Ok(())
    }

    #[tauri::command]
    async fn launcher_payment_return(
        window: tauri::WebviewWindow,
        navigation: tauri::State<'_, Navigation>,
        revision: u32,
    ) -> Result<String, String> {
        guard(&window)?;
        navigation.payment_state(&base(false)?, revision).await
    }

    #[tauri::command]
    async fn launcher_navigation_login(window: tauri::WebviewWindow) -> Result<(), String> {
        guard(&window)?;
        let base = base(false)?;
        if !bridge_helper::account::signed_in(&base) {
            bridge_helper::account::browser_login(&base).await?;
        }
        let returning = window.clone();
        let _ = window.run_on_main_thread(move || foreground(returning.app_handle()));
        Ok(())
    }

    fn foreground(app: &tauri::AppHandle) {
        if let Some(main) = app.get_webview_window("main") {
            hide_tray(app);
            let _ = main.unminimize();
            let _ = main.show();
            sync_dock(app);
            let _ = main.set_focus();
        }
    }

    fn queue_navigation(app: &tauri::AppHandle, base: &std::path::Path, link: Link) {
        if app.state::<Navigation>().queue(base, link) {
            foreground(app);
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.eval("window.dispatchEvent(new Event('bridge-navigation'))");
            }
        }
    }

    #[tauri::command]
    async fn launcher_support_session(window: tauri::WebviewWindow) -> Result<String, String> {
        guard(&window)?;
        bridge_helper::account::launcher_support_session(&base(false)?).await
    }
    #[tauri::command]
    async fn launcher_support(
        window: tauri::WebviewWindow,
        request: bridge_helper::account::SupportRequest,
    ) -> Result<bridge_helper::account::SupportReply, String> {
        guard(&window)?;
        bridge_helper::account::launcher_support(&base(false)?, &request).await
    }
    #[tauri::command]
    fn backend_mode(window: tauri::WebviewWindow) -> Result<String, String> {
        guard(&window)?;
        Ok(match bridge_helper::hosted::BackendMode::configured()? {
            bridge_helper::hosted::BackendMode::Hosted => "hosted",
            bridge_helper::hosted::BackendMode::Demo => "demo",
        }
        .into())
    }
    #[tauri::command]
    fn launch_profile(
        window: tauri::WebviewWindow,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<String, String> {
        guard(&window)?;
        state
            .selected_profile
            .lock()
            .map(|value| value.clone())
            .map_err(|_| "Profile state unavailable".into())
    }
    #[tauri::command]
    async fn session_browser_login(
        window: tauri::WebviewWindow,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<(), String> {
        guard(&window)?;
        let _busy = claim(&state)?;
        bridge_helper::account::browser_login(&base(false)?).await?;
        *state
            .selected_profile
            .lock()
            .map_err(|_| "Profile state unavailable")? = "shtabium".into();
        remember_profile(&base(false)?, "shtabium");
        *state
            .outcome
            .lock()
            .map_err(|_| "Startup state unavailable")? = None;
        // Return only this explicitly initiated browser sign-in to its owning
        // launcher, after verified session storage. Background account refreshes
        // and reauthentication do not acquire foreground authority here.
        let returning = window.clone();
        let _ = window.run_on_main_thread(move || {
            let _ = returning.unminimize();
            if returning.show().is_ok() {
                sync_dock(returning.app_handle());
                let _ = returning.set_focus();
            }
        });
        Ok(())
    }
    #[tauri::command]
    async fn session_access(window: tauri::WebviewWindow) -> Result<serde_json::Value, String> {
        guard(&window)?;
        let view = bridge_helper::account::provision(&base(false)?).await?;
        serde_json::to_value(view).map_err(|_| "Access status unavailable".into())
    }
    #[tauri::command]
    fn session_status(window: tauri::WebviewWindow) -> Result<bool, String> {
        guard(&window)?;
        Ok(bridge_helper::account::signed_in(&base(false)?))
    }
    #[tauri::command]
    async fn session_login(
        window: tauri::WebviewWindow,
        login: String,
        password: String,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<(), String> {
        guard(&window)?;
        let _busy = claim(&state)?;
        *state
            .selected_profile
            .lock()
            .map_err(|_| "Profile state unavailable")? = "shtabium".into();
        remember_profile(&base(false)?, "shtabium");
        if bridge_helper::hosted::BackendMode::configured()?
            != bridge_helper::hosted::BackendMode::Demo
        {
            return Err("Use browser sign-in for your Shtabium account".into());
        }
        let already = bridge_helper::account::signed_in(&base(false)?);
        tauri::async_runtime::spawn_blocking(move || {
            bridge_helper::preview_account::login(&base(false)?, &login, &password)
        })
        .await
        .map_err(|_| "Account task failed")??;
        if !already {
            *state
                .outcome
                .lock()
                .map_err(|_| "Startup state unavailable")? = None;
        }
        Ok(())
    }
    fn wait_for_ui_cleanup(base: &std::path::Path) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            let status = ipc::call_with_timeout(
                base,
                LocalAction::Health,
                std::time::Duration::from_secs(2),
            )?;
            if !status.ok {
                return Err(status
                    .error
                    .unwrap_or("UI cleanup status unavailable".into()));
            }
            if status.data["detach_pending"] != true {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(
                    "UI cleanup is still pending; keep Codex open and check the connection".into(),
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    #[tauri::command]
    fn session_manage_sessions(window: tauri::WebviewWindow) -> Result<(), String> {
        guard(&window)?;
        bridge_helper::account::manage_sessions(&base(false)?)
    }
    #[tauri::command]
    async fn session_logout(
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<(), String> {
        guard(&window)?;
        if !bridge_helper::account::signed_in(&base(false)?) {
            return Err("No Shtabium session is active".into());
        }
        let _busy = claim(&state)?;
        tauri::async_runtime::spawn_blocking(move || {
            let base = base(false)?;
            // A running runtime must acknowledge sign-out; do not leave an attached UI behind.
            if base.join("control-token").exists() {
                // The marker can outlive a crashed helper. Reconcile/bootstrap
                // the owned runtime before sending lifecycle IPC; a stale
                // marker must never turn logout into a permanent pipe error.
                let executable =
                    std::env::current_exe().map_err(|_| "Bridge executable unavailable")?;
                bridge_helper::startup::ensure_running_entry(
                    &base,
                    &executable,
                    false,
                    "--bridge-service",
                )?;
                let response = ipc::call_with_timeout(
                    &base,
                    LocalAction::PreviewLogout,
                    std::time::Duration::from_secs(5),
                )?;
                wait_for_ui_cleanup(&base)?;
                if !response.ok {
                    return Err(response.error.unwrap_or("Sign out failed".into()));
                }
            } else {
                bridge_helper::account::logout(&base)?;
            }
            Ok::<(), String>(())
        })
        .await
        .map_err(|_| "Logout task failed")??;
        *state
            .outcome
            .lock()
            .map_err(|_| "Startup state unavailable")? = None;
        *state
            .selected_profile
            .lock()
            .map_err(|_| "Profile state unavailable")? = "shtabium".into();
        set_status(&app, "Shtabium Bridge · Signed out");
        Ok(())
    }
    #[tauri::command]
    async fn launch_snapshot(window: tauri::WebviewWindow) -> Result<serde_json::Value, String> {
        guard(&window)?;
        let app = window.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || {
            let state = app.state::<LaunchState>();
            let base = base(false)?;
            let selected_byok = state
                .selected_profile
                .lock()
                .map(|profile| profile.as_str() == "byok")
                .unwrap_or(false);
            let shtabium_signed_in = bridge_helper::account::signed_in(&base);
            let signed_in = selected_byok || shtabium_signed_in;
            let busy = state.busy.load(Ordering::SeqCst);
            let health = if !busy && base.join("control-token").exists() {
                bridge_helper::ipc::call_with_timeout(
                    &base,
                    bridge_helper::LocalAction::Health,
                    std::time::Duration::from_millis(300),
                )
                .ok()
                .filter(|reply| reply.ok)
                .map(|reply| reply.data)
            } else {
                None
            };
            let outcome = state
                .outcome
                .lock()
                .map_err(|_| "Startup state unavailable")?
                .clone();
            let phase: String = if busy && !state.progress_ready.load(Ordering::SeqCst) {
                "runtime".into()
            } else if busy {
                // The phase file survives helper restarts and can still contain
                // `ready` from the previous command. While the managed task is
                // running, readiness is not authoritative until its result is
                // committed into LaunchState.outcome.
                match bridge_helper::launcher::progress(&base).as_str() {
                    "ready" => "injecting".into(),
                    current => current.into(),
                }
            } else {
                match &outcome {
                    Some(Ok(data)) if data["decision"].is_string() => "decision".into(),
                    Some(Ok(_))
                        if health
                            .as_ref()
                            .and_then(|value| value["attached"].as_bool())
                            == Some(true) =>
                    {
                        "ready".into()
                    }
                    Some(Ok(_)) => "runtime".into(),
                    Some(Err(_)) => "failed".into(),
                    None => "runtime".into(),
                }
            };
            let data = outcome.as_ref().and_then(|value| value.as_ref().ok());
            let decision = data.filter(|data| data["decision"].is_string());
            let launch_id = data.and_then(|data| data["launch_id"].as_str());
            let appearance = bridge_helper::appearance::read(&base);
            let profile = state
                .selected_profile
                .lock()
                .map(|value| value.clone())
                .unwrap_or_else(|_| "shtabium".into());
            Ok(serde_json::json!({
                "signed_in": signed_in,
                "shtabium_signed_in": shtabium_signed_in,
                "sign_out_revision": state.sign_out_revision.load(Ordering::SeqCst),
                "profile": profile,
                "phase": phase,
                "error": outcome.as_ref().and_then(|value| value.as_ref().err()).map(|message| launch_failure(message.clone())),
                "busy": busy,
                "decision": decision,
                "appearance": appearance,
                "health": health,
                "launch_id": launch_id,
            }))
        })
        .await
        .map_err(|_| "Launcher status task failed")?
    }

    // Keep diagnostic details in the original language and give the UI a stable
    // identifier. The presentation layer translates on each locale change.
    fn launch_failure(message: String) -> serde_json::Value {
        #[cfg(target_os = "macos")]
        if message == bridge_platform::CODEX_RESTART_REQUIRED {
            return serde_json::json!({"code": "CODEX_RESTART_REQUIRED", "message": message});
        }
        let code = if message == "Expected one official Codex installation" {
            "CODEX_NOT_INSTALLED"
        } else if message.starts_with("Codex debug listener was not confirmed")
            || message.starts_with("No trusted debug session found")
        {
            "CODEX_LISTENER_UNCONFIRMED"
        } else if message == "Sign in before launching Shtabium"
            || message == "Choose BYOK or sign in to Shtabium first"
        {
            "AUTH_REQUIRED"
        } else if message.starts_with("A non-Codex composer is already open.") {
            "CODEX_COMPOSER_UNSUPPORTED"
        } else if message.starts_with("Connected ") && message.contains("Desktop was left open") {
            "CODEX_ATTACH_INCOMPLETE"
        } else if message == "Finish the active Shtabium response before updating Bridge" {
            "BRIDGE_UPDATE_TURN_BUSY"
        } else if message.starts_with("A different Bridge runtime owns the local store") {
            "BRIDGE_RUNTIME_CONFLICT"
        } else if message.starts_with("The previous Bridge process still holds the local store")
            || message.starts_with("Previous runtime has not stopped")
        {
            "BRIDGE_RUNTIME_PENDING"
        } else if message.contains("UI cleanup")
            || message.starts_with("Previous Bridge UI is still closing")
        {
            "BRIDGE_CLEANUP_PENDING"
        } else if message
            .starts_with("Codex is connected, but Windows did not allow foreground focus")
        {
            "CODEX_FOCUS_DENIED"
        } else if message.starts_with("Codex is opening.") {
            "CODEX_WINDOW_PENDING"
        } else if message.starts_with("Codex is waiting for a dialog") {
            "CODEX_DIALOG_PENDING"
        } else if message == "Packaged helper missing beside manager" {
            "BRIDGE_PACKAGE_INCOMPLETE"
        } else if message == "A Bridge operation is running; wait for its result" {
            "BRIDGE_OPERATION_BUSY"
        } else if message == "Invalid connection options" {
            "INVALID_REQUEST"
        } else {
            "BRIDGE_STARTUP_FAILED"
        };
        serde_json::json!({"code": code, "message": message})
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn launcher_preserves_mac_restart_guidance() {
        let message = bridge_platform::CODEX_RESTART_REQUIRED;
        let failure = launch_failure(message.into());
        assert_eq!(failure["code"], "CODEX_RESTART_REQUIRED");
        assert_eq!(failure["message"], message);
        assert_eq!(
            launch_failure("Invalid debugging port".into())["code"],
            "BRIDGE_STARTUP_FAILED"
        );
    }

    #[test]
    fn launcher_window_pending_preserves_recovery_code() {
        let message =
            "Codex is opening. Keep this launcher open and try again when its window is ready.";
        let failure = launch_failure(message.into());
        assert_eq!(failure["code"], "CODEX_WINDOW_PENDING");
        assert_eq!(failure["message"], message);
    }

    #[tauri::command]
    async fn reconcile_startup(
        window: tauri::WebviewWindow,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<serde_json::Value, serde_json::Value> {
        reconcile_startup_inner(window, state)
            .await
            .map_err(|message| {
                record_startup_diagnostic(&message);
                launch_failure(message)
            })
    }

    async fn reconcile_startup_inner(
        window: tauri::WebviewWindow,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<serde_json::Value, String> {
        guard(&window)?;
        let _busy = claim(&state)?;
        let selected_byok = state
            .selected_profile
            .lock()
            .map_err(|_| "Profile state unavailable")?
            .as_str()
            == "byok";
        if !selected_byok && !bridge_helper::account::signed_in(&base(false)?) {
            return Err("Choose BYOK or sign in to Shtabium first".into());
        }
        let result = tauri::async_runtime::spawn_blocking(move || {
            let base = base(false)?;
            let executable =
                std::env::current_exe().map_err(|_| "Launcher location unavailable")?;
            let response = bridge_helper::startup::reconcile_desktop(
                &base,
                &executable,
                "--bridge-service",
                if selected_byok { "byok" } else { "shtabium" },
            )?;
            if response.ok {
                Ok(response.data)
            } else {
                Err(response.error.unwrap_or("Connection unconfirmed".into()))
            }
        })
        .await
        .map_err(|_| "Connection task failed")?;
        *state
            .outcome
            .lock()
            .map_err(|_| "Startup state unavailable")? = Some(result.clone());
        result
    }
    fn connect_desktop(
        options: bridge_helper::launcher::ConnectOptions,
    ) -> Result<serde_json::Value, String> {
        let base = base(false)?;
        if !bridge_helper::account::signed_in(&base)
            && options.profile.as_deref() != Some("byok")
            && !bridge_helper::byok_configured(&base)
        {
            return Err("Sign in before launching Shtabium".into());
        }
        let executable = std::env::current_exe().map_err(|_| "Launcher location unavailable")?;
        bridge_helper::startup::ensure_running_entry(
            &base,
            &executable,
            false,
            "--bridge-service",
        )?;
        bridge_helper::launcher::record_progress(&base, "helper_update");
        // The user-facing manager keeps foreground authority until its final
        // native handoff; the background helper only selects the CDP target.
        wait_for_ui_cleanup(&base)?;
        if options.profile.as_deref() != Some("byok") {
            bridge_helper::launcher::record_progress(&base, "account_sync");
            let sync = ipc::call(&base, LocalAction::PreviewSessionSync)?;
            if !sync.ok {
                return Err(sync.error.unwrap_or("Account connection failed".into()));
            }
        }
        let response = ipc::call(&base, LocalAction::ConnectDesktop { options })?;
        if response.ok {
            Ok(response.data)
        } else {
            Err(response
                .error
                .unwrap_or("Codex connection unconfirmed".into()))
        }
    }
    fn desktop_open() -> Option<bool> {
        static CACHE: std::sync::OnceLock<
            std::sync::Mutex<Option<(std::time::Instant, bridge_platform::DesktopInstallation)>>,
        > = std::sync::OnceLock::new();
        let mut cache = CACHE
            .get_or_init(|| std::sync::Mutex::new(None))
            .lock()
            .ok()?;
        if cache
            .as_ref()
            .is_none_or(|(time, _)| time.elapsed() > std::time::Duration::from_secs(10))
        {
            let installations = bridge_platform::discover().ok()?;
            if installations.len() != 1 {
                return None;
            }
            *cache = Some((std::time::Instant::now(), installations[0].clone()));
        }
        bridge_platform::activation::desktop_window_open(&cache.as_ref()?.1).ok()
    }
    #[tauri::command]
    async fn managed_startup(
        options: Option<serde_json::Value>,
        launch_id: Option<String>,
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<serde_json::Value, serde_json::Value> {
        managed_startup_inner(options, launch_id, window, app, state)
            .await
            .map_err(|message| {
                record_startup_diagnostic(&message);
                launch_failure(message)
            })
    }

    async fn managed_startup_inner(
        options: Option<serde_json::Value>,
        launch_id: Option<String>,
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<serde_json::Value, String> {
        guard(&window)?;
        let _busy = claim(&state)?;
        let startup_base = base(false)?;
        let options = serde_json::from_value::<bridge_helper::launcher::ConnectOptions>(
            options.unwrap_or_else(|| serde_json::json!({})),
        )
        .map_err(|_| "Invalid connection options")?;
        *state
            .selected_profile
            .lock()
            .map_err(|_| "Profile state unavailable")? =
            if options.profile.as_deref() == Some("byok") {
                "byok".into()
            } else {
                "shtabium".into()
            };
        remember_profile(
            &startup_base,
            if options.profile.as_deref() == Some("byok") {
                "byok"
            } else {
                "shtabium"
            },
        );
        if !bridge_helper::account::signed_in(&startup_base)
            && !bridge_helper::byok_configured(&startup_base)
            && options.profile.as_deref() != Some("byok")
        {
            return Err("Sign in before launching Shtabium".into());
        }
        set_status(&app, "Shtabium Bridge · Connecting to Codex…");
        let result = tauri::async_runtime::spawn_blocking(move || {
            let mut data = connect_desktop(options)?;
            if let (Some(launch_id), Some(object)) = (launch_id, data.as_object_mut()) {
                object.insert("launch_id".into(), launch_id.into());
            }
            Ok::<_, String>(data)
        })
        .await
        .map_err(|_| "Launcher task failed")?;
        *state
            .outcome
            .lock()
            .map_err(|_| "Startup state unavailable")? = Some(result.clone());
        match &result {
            Ok(data) => {
                set_status(
                    &app,
                    if data["decision"].is_string() {
                        "Shtabium Bridge · Choose how to connect"
                    } else {
                        "Shtabium Bridge · Shown in Codex"
                    },
                );
            }
            Err(_) => {
                set_status(&app, "Shtabium Bridge · Startup needs attention");
                let _ = window.show();
                sync_dock(&app);
            }
        }
        result
    }
    #[tauri::command]
    fn language_get(
        window: tauri::WebviewWindow,
    ) -> Result<bridge_helper::language::UiLanguage, String> {
        if window.label() == "tray" {
            guard_tray(&window)?;
        } else {
            guard(&window)?;
        }
        Ok(bridge_helper::language::read(&base(false)?))
    }
    #[tauri::command]
    fn language_set(
        window: tauri::WebviewWindow,
        preference: String,
        expected_revision: u32,
    ) -> Result<bridge_helper::language::UiLanguage, String> {
        guard(&window)?;
        bridge_helper::language::write(&base(false)?, &preference, expected_revision)
    }
    #[tauri::command]
    fn appearance_get(
        window: tauri::WebviewWindow,
    ) -> Result<Option<bridge_helper::appearance::Appearance>, String> {
        if window.label() == "main" {
            guard(&window)?;
        } else {
            guard_tray(&window)?;
        }
        Ok(bridge_helper::appearance::read(&base(false)?))
    }
    #[tauri::command]
    async fn tray_snapshot(
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
    ) -> Result<serde_json::Value, String> {
        guard_tray(&window)?;
        let busy = app.state::<LaunchState>().busy.load(Ordering::SeqCst);
        let selected_byok = app
            .state::<LaunchState>()
            .selected_profile
            .lock()
            .map_err(|_| "Profile state unavailable")?
            .as_str()
            == "byok";
        tauri::async_runtime::spawn_blocking(move || {
            let response = ipc::call_with_timeout(&base(false)?, LocalAction::Status, std::time::Duration::from_secs(2)).ok().filter(|response| response.ok);
            let available = response.is_some();
            let data = response.map(|response| response.data).unwrap_or(serde_json::Value::Null);
            let open=desktop_open();
            Ok(serde_json::json!({
                "desktop_open":open,
                "runtime_available":available,
                "busy": busy, "attached": open!=Some(false) && data["attached"]==true,
                "detach_pending": open!=Some(false) && data["detach_pending"]==true,
                "profile": if selected_byok { "byok" } else { "shtabium" },
                "byok_total_spent": data["snapshot"]["metrics"]["byok_total_spent"],
                "balance": data["snapshot"]["balance"],
                "lifetime_tokens": data["snapshot"]["metrics"]["lifetime_tokens"],
                "lifetime_known_tokens": data["snapshot"]["metrics"]["lifetime_known_tokens"],
                "lifetime_unknown_requests": data["snapshot"]["metrics"]["lifetime_unknown_requests"],
                // Show may reconnect, cold-launch, or open the explicit restart/window decision.
                "can_show": true,
                "needs_sign_in": !selected_byok && !bridge_helper::account::signed_in(&base(false)?)
            }))
        }).await.map_err(|_| "Tray status task failed")?
    }
    #[tauri::command]
    async fn tray_command(
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        action: String,
        options: Option<serde_json::Value>,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<String, serde_json::Value> {
        tray_command_inner(window, app, action, options, state)
            .await
            .map_err(|message| {
                record_startup_diagnostic(&message);
                launch_failure(message)
            })
    }
    async fn tray_command_inner(
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        action: String,
        options: Option<serde_json::Value>,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<String, String> {
        guard_tray(&window)?;
        if action == "close" {
            hide_tray(&app);
            return Ok("closed".into());
        }
        if !matches!(action.as_str(), "show" | "hide" | "quit") {
            return Err("Unknown tray action".into());
        }
        // Exit is independent of launch/attach locks and IPC health. Cleanup has
        // a strict bound; an unresponsive helper never traps the tray process.
        if action == "quit" {
            let _ = tauri::async_runtime::spawn_blocking(move || {
                if let Ok(base) = base(false) {
                    let _ = std::fs::write(
                        base.join("quit-runtime"),
                        bridge_helper::startup::current_runtime_identity().unwrap_or_default(),
                    );
                    let _ = ipc::call_with_timeout(
                        &base,
                        LocalAction::Quit,
                        std::time::Duration::from_secs(4),
                    );
                }
            })
            .await;
            app.exit(0);
            return Ok("quit".into());
        }
        let _busy = claim(&state)?;
        let mut options: bridge_helper::launcher::ConnectOptions =
            serde_json::from_value(options.unwrap_or_else(|| serde_json::json!({})))
                .map_err(|_| "Invalid connection options")?;
        if options.profile.is_none() {
            options.profile = Some(
                state
                    .selected_profile
                    .lock()
                    .map_err(|_| "Profile state unavailable")?
                    .clone(),
            );
        }
        let show = action == "show";
        if show
            && options.profile.as_deref() != Some("byok")
            && !bridge_helper::account::signed_in(&base(false)?)
        {
            let _ = window.hide();
            if let Some(main) = app.get_webview_window("main") {
                main.show().map_err(|_| "Cannot open sign-in window")?;
                sync_dock(&app);
                let _ = main.set_focus();
            }
            return Ok("launcher".into());
        }
        let result = tauri::async_runtime::spawn_blocking(move || {
            if show {
                let data = connect_desktop(options)?;
                if data["decision"].is_string() {
                    return Ok(Some(data));
                }
                let installations = bridge_platform::discover()?;
                if installations.len() != 1 {
                    return Err("Expected one official Codex installation".into());
                }
                bridge_platform::activation::go_to_desktop_for_process(
                    &installations[0],
                    data["primary_pid"].as_u64().map(|pid| pid as u32),
                )?;
                Ok(Some(data))
            } else {
                let base = base(false)?;
                let response = ipc::call_with_timeout(
                    &base,
                    LocalAction::Detach,
                    std::time::Duration::from_secs(2),
                )?;
                if !response.ok {
                    return Err(response.error.unwrap_or("Hide failed".into()));
                }
                wait_for_ui_cleanup(&base)?;
                Ok::<_, String>(None)
            }
        })
        .await
        .map_err(|_| "Tray action task failed")?;
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                *state
                    .outcome
                    .lock()
                    .map_err(|_| "Startup state unavailable")? = Some(Err(error.clone()));
                let _ = window.hide();
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.show();
                    sync_dock(&app);
                    let _ = main.set_focus();
                }
                return Err(error);
            }
        };
        let needs_decision = result
            .as_ref()
            .is_some_and(|data| data["decision"].is_string());
        *state
            .outcome
            .lock()
            .map_err(|_| "Startup state unavailable")? =
            Some(Ok(result.unwrap_or_else(|| serde_json::json!({}))));
        if needs_decision {
            let _ = window.hide();
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.show();
                sync_dock(&app);
                let _ = main.set_focus();
            }
            return Ok("launcher".into());
        }
        set_status(
            &app,
            if show {
                "Shtabium Bridge · Shown in Codex"
            } else {
                "Shtabium Bridge · Hidden in Codex"
            },
        );
        Ok(if show { "shown" } else { "hidden" }.into())
    }
    fn guard_tray(window: &tauri::WebviewWindow) -> Result<(), String> {
        if window.label() != "tray" {
            return Err("Unknown tray window".into());
        }
        guard_origin(window)?;
        if window.url().map_err(|_| "Unknown tray origin")?.path() != "/tray.html" {
            return Err("Unknown tray page".into());
        }
        Ok(())
    }
    fn show_tray(app: &tauri::AppHandle, point: tauri::PhysicalPosition<f64>) {
        let Some(window) = app.get_webview_window("tray") else {
            return;
        };
        if window.is_visible().unwrap_or(false) {
            hide_tray(app);
            return;
        }
        let state = app.state::<TrayWindow>();
        let Ok(mut layout) = state.0.lock() else {
            return;
        };
        if let Some(height) = layout.height {
            drop(layout);
            reveal_tray(&window, point, height);
        } else if layout.pending_open.take().is_none() {
            // The hidden WebView reports its first measured, rendered content.
            layout.pending_open = Some(point);
        }
    }
    fn hide_tray(app: &tauri::AppHandle) {
        if let Ok(mut layout) = app.state::<TrayWindow>().0.lock() {
            layout.pending_open = None;
        }
        if let Some(window) = app.get_webview_window("tray") {
            let _ = window.hide();
        }
    }
    fn reveal_tray(
        window: &tauri::WebviewWindow,
        point: tauri::PhysicalPosition<f64>,
        height: f64,
    ) {
        let mut positioned = false;
        if let Ok(monitors) = window.available_monitors() {
            if let Some(monitor) = monitors.iter().find(|m| {
                let p = m.position();
                let s = m.size();
                point.x >= p.x as f64
                    && point.x < p.x as f64 + s.width as f64
                    && point.y >= p.y as f64
                    && point.y < p.y as f64 + s.height as f64
            }) {
                let factor = monitor.scale_factor();
                let width = 320.0 * factor;
                let maximum = (monitor.size().height as f64 / factor - 96.0).max(360.0);
                let height = height.ceil().clamp(180.0, maximum) * factor;
                let _ = window.set_size(tauri::PhysicalSize::new(
                    width.round() as u32,
                    height.round() as u32,
                ));
                let left = monitor.position().x as f64 + 8.0;
                let top = monitor.position().y as f64 + 8.0;
                let x = (point.x - width).clamp(
                    left,
                    (left + monitor.size().width as f64 - width - 16.0).max(left),
                );
                #[cfg(windows)]
                let proposed_y = point.y - height - 12.0 * factor;
                #[cfg(target_os = "macos")]
                let proposed_y = point.y + 8.0 * factor;
                let y = proposed_y.clamp(
                    top,
                    (top + monitor.size().height as f64 - height - 16.0).max(top),
                );
                let _ = window.set_position(tauri::PhysicalPosition::new(x as i32, y as i32));
                positioned = true;
            }
        }
        if !positioned {
            let _ = window.set_size(tauri::LogicalSize::new(
                320.0,
                height.ceil().clamp(180.0, 900.0),
            ));
        }
        let _ = window.show();
        let _ = window.set_focus();
    }
    fn base(development: bool) -> Result<std::path::PathBuf, String> {
        let base = data_directory()?;
        Ok(if development {
            base.join("development-preview")
        } else {
            base
        })
    }
    fn guard(window: &tauri::WebviewWindow) -> Result<(), String> {
        if window.label() != "main" {
            return Err("Unknown manager window".into());
        }
        guard_origin(window)
    }
    fn guard_origin(window: &tauri::WebviewWindow) -> Result<(), String> {
        let url = window.url().map_err(|_| "Unknown manager origin")?;
        let local_origin = (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
            || (url.scheme() == "http" && url.host_str() == Some("tauri.localhost"));
        if !local_origin
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("Remote manager origin rejected".into());
        }
        Ok(())
    }
    fn configured_updater(app: &tauri::AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
        let endpoint = option_env!("BRIDGE_UPDATE_ENDPOINT")
            .ok_or("Automatic updates are not configured for this build")?;
        let public_key = option_env!("BRIDGE_UPDATE_PUBLIC_KEY")
            .ok_or("Automatic update verification is not configured for this build")?;
        if endpoint.is_empty() || public_key.is_empty() {
            return Err("Automatic updates are not configured for this build".into());
        }
        let endpoint =
            url::Url::parse(endpoint).map_err(|_| "Automatic update endpoint is invalid")?;
        if endpoint.scheme() != "https" {
            return Err("Automatic update endpoint must use HTTPS".into());
        }
        app.updater_builder()
            .pubkey(public_key)
            .endpoints(vec![endpoint])
            .map_err(|_| "Automatic update endpoint is invalid")?
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|_| "Automatic update service is unavailable".to_owned())
    }
    fn ensure_update_safe(state: &LaunchState) -> Result<(), String> {
        if state.busy.load(Ordering::SeqCst) {
            return Err("Finish the current Bridge operation before updating".into());
        }
        let base = base(false)?;
        let response = ipc::call_with_timeout(
            &base,
            LocalAction::Status,
            std::time::Duration::from_secs(2),
        )?;
        if !response.ok {
            return Err(response
                .error
                .unwrap_or("Bridge status is unavailable".into()));
        }
        let boundary = &response.data["snapshot"]["boundary"];
        if boundary["active_turn"] == true
            || boundary["unresolved_approval"] == true
            || boundary["executing_tool"] == true
            || boundary["inflight_request"] == true
        {
            return Err("Finish the current conversation operation before updating".into());
        }
        if response.data["pending_operations"]
            .as_u64()
            .unwrap_or_default()
            > 0
        {
            return Err("Wait for Bridge recovery to finish before updating".into());
        }
        Ok(())
    }
    #[tauri::command]
    async fn update_check(
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
    ) -> Result<serde_json::Value, String> {
        guard(&window)?;
        let updater = configured_updater(&app)?;
        let update = updater
            .check()
            .await
            .map_err(|_| "Automatic update check failed")?;
        Ok(update.map_or_else(
            || serde_json::json!({"available": false}),
            |update| {
                serde_json::json!({
                    "available": true,
                    "version": update.version,
                    "date": update.date.map(|date| date.to_string()),
                    "notes": update.body,
                })
            },
        ))
    }
    #[tauri::command]
    async fn update_install(
        window: tauri::WebviewWindow,
        app: tauri::AppHandle,
        state: tauri::State<'_, LaunchState>,
        expected_version: String,
    ) -> Result<serde_json::Value, String> {
        guard(&window)?;
        if expected_version.is_empty() || expected_version.len() > 64 {
            return Err("Invalid update version".into());
        }
        ensure_update_safe(&state)?;
        let updater = configured_updater(&app)?;
        let update = updater
            .check()
            .await
            .map_err(|_| "Automatic update check failed")?
            .ok_or("The selected update is no longer available")?;
        if update.version != expected_version {
            return Err("The selected update changed; check again before installing".into());
        }
        update
            .download_and_install(|_, _| {}, || {})
            .await
            .map_err(|_| "Automatic update installation failed")?;
        Ok(serde_json::json!({"installed": true, "restart_required": true}))
    }
    fn replace_update_state(base: &std::path::Path, value: Option<serde_json::Value>) {
        let path = base.join("update-state.json");
        let Some(value) = value else {
            let _ = std::fs::remove_file(path);
            return;
        };
        let temporary = base.join("update-state.json.pending");
        let _ = std::fs::remove_file(&temporary);
        let Ok(bytes) = serde_json::to_vec(&value) else {
            return;
        };
        if bridge_storage::securefs::create_protected(&temporary, &bytes).is_ok() {
            let _ = bridge_storage::securefs::replace(&temporary, &path);
        }
    }
    async fn poll_update(app: tauri::AppHandle) {
        let Ok(updater) = configured_updater(&app) else {
            return;
        };
        let update = updater.check().await.ok().flatten();
        let Ok(base) = base(false) else {
            return;
        };
        replace_update_state(
            &base,
            update.map(|update| {
                serde_json::json!({
                    "version": update.version,
                    "notes": update.body,
                    "pubDate": update.date.map(|date| date.to_string()),
                    "channel": "stable",
                })
            }),
        );
    }
    async fn apply_requested_update(app: tauri::AppHandle) {
        let Ok(base) = base(false) else {
            return;
        };
        let Ok(raw) = std::fs::read_to_string(base.join("update-request.json")) else {
            return;
        };
        if raw.len() > 4096 {
            let _ = std::fs::remove_file(base.join("update-request.json"));
            return;
        }
        let Ok(request) = serde_json::from_str::<serde_json::Value>(&raw) else {
            let _ = std::fs::remove_file(base.join("update-request.json"));
            return;
        };
        let Some(version) = request["version"].as_str() else {
            let _ = std::fs::remove_file(base.join("update-request.json"));
            return;
        };
        let Some(runtime) = request["runtime"].as_str() else {
            let _ = std::fs::remove_file(base.join("update-request.json"));
            return;
        };
        if bridge_helper::startup::current_runtime_identity().as_deref() != Some(runtime) {
            let _ = std::fs::remove_file(base.join("update-request.json"));
            return;
        }
        let state = app.state::<LaunchState>();
        if ensure_update_safe(&state).is_err() {
            return;
        }
        let Ok(updater) = configured_updater(&app) else {
            return;
        };
        let Ok(Some(update)) = updater.check().await else {
            return;
        };
        if update.version != version {
            let _ = std::fs::remove_file(base.join("update-request.json"));
            return;
        }
        let _ = std::fs::remove_file(base.join("update-request.json"));
        let _ = update.download_and_install(|_, _| {}, || {}).await;
    }
    #[tauri::command]
    async fn control(
        window: tauri::WebviewWindow,
        action: LocalAction,
        development: bool,
        state: tauri::State<'_, LaunchState>,
    ) -> Result<serde_json::Value, String> {
        let _busy = claim(&state)?;
        guard(&window)?;
        if matches!(
            action,
            LocalAction::StoreDeveloperCredential { .. }
                | LocalAction::StoreByokCredential { .. }
                | LocalAction::RemoveByokCredential { .. }
                | LocalAction::ManualContinuationPreview { .. }
                | LocalAction::ManualContinuationCommit { .. }
                | LocalAction::ManualContinuationReconcile { .. }
        ) {
            return Err("Use the dedicated secure manager credential operation".into());
        }
        let base = base(development)?;
        tauri::async_runtime::spawn_blocking(move || {
            ipc::call(&base, action).and_then(|response| {
                serde_json::to_value(response)
                    .map_err(|_| "Safe response serialization failed".into())
            })
        })
        .await
        .map_err(|_| "Local control task failed")?
    }
    #[tauri::command]
    pub async fn store_developer_credential(
        window: tauri::WebviewWindow,
        secret: String,
        provider: String,
    ) -> Result<(), String> {
        guard(&window)?;
        if secret.is_empty() || secret.len() > 4096 {
            return Err("Invalid credential length".into());
        }
        if provider != "managed" {
            return Err("Unknown developer provider".into());
        }
        let base = base(false)?;
        tauri::async_runtime::spawn_blocking(move || {
            let response = ipc::call(
                &base,
                LocalAction::StoreDeveloperCredential {
                    secret,
                    provider: Some(provider),
                },
            )?;
            if response.ok {
                Ok(())
            } else {
                Err("OS secure storage unavailable; no plaintext fallback".into())
            }
        })
        .await
        .map_err(|_| "Credential task failed")?
    }
    #[tauri::command]
    pub async fn store_byok_credential(
        window: tauri::WebviewWindow,
        provider_id: String,
        secret: String,
    ) -> Result<(), String> {
        guard(&window)?;
        if provider_id.is_empty()
            || provider_id.len() > 128
            || secret.is_empty()
            || secret.len() > 4096
        {
            return Err("Invalid provider or credential length".into());
        }
        let base = base(false)?;
        tauri::async_runtime::spawn_blocking(move || {
            let response = ipc::call(
                &base,
                LocalAction::StoreByokCredential {
                    provider_id,
                    secret,
                },
            )?;
            if response.ok {
                Ok(())
            } else {
                Err(response
                    .error
                    .unwrap_or("Windows secure storage unavailable; no plaintext fallback".into()))
            }
        })
        .await
        .map_err(|_| "Credential task failed")?
    }
    #[tauri::command]
    pub async fn write_byok_config(
        window: tauri::WebviewWindow,
        contents: String,
    ) -> Result<serde_json::Value, String> {
        guard(&window)?;
        let base = base(false)?;
        tauri::async_runtime::spawn_blocking(move || {
            let response = ipc::call(&base, LocalAction::WriteByokConfig { contents })?;
            if response.ok {
                Ok(response.data)
            } else {
                Err(response
                    .error
                    .unwrap_or("BYOK configuration write failed".into()))
            }
        })
        .await
        .map_err(|_| "Configuration task failed")?
    }
    #[tauri::command]
    pub async fn start_helper(
        window: tauri::WebviewWindow,
        development: bool,
    ) -> Result<(), String> {
        guard(&window)?;
        let base = base(development)?;
        tauri::async_runtime::spawn_blocking(move || {
            let helper = std::env::current_exe().map_err(|_| "Manager location unavailable")?;
            bridge_helper::startup::ensure_running_entry(
                &base,
                &helper,
                development,
                "--bridge-service",
            )
            .map(|_| ())
        })
        .await
        .map_err(|_| "Helper startup task failed")?
    }
    fn record_startup_diagnostic(detail: &str) {
        eprintln!("Bridge startup: {detail}");
        if let Ok(directory) = base(false) {
            let _ = bridge_helper::startup::record_launcher_error(&directory, detail);
        }
    }
    #[cfg(windows)]
    pub(super) fn startup_error(key: &str, detail: &str) {
        // The privilege recovery path must not write into a potentially
        // different administrator’s per-user storage.
        if key == "native.startupElevation" {
            eprintln!("{detail}");
        } else {
            record_startup_diagnostic(detail);
        }
        let directory = base(false).ok();
        let text = |key| match directory.as_deref() {
            Some(path) => bridge_helper::language::native_text(path, key),
            None => bridge_helper::language::native_system_text(key),
        };
        let message: Vec<u16> = text(key).encode_utf16().chain(Some(0)).collect();
        let title: Vec<u16> = text("native.startupTitle")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                    | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
            );
        }
    }
    #[cfg(target_os = "macos")]
    pub(super) fn startup_error(_key: &str, detail: &str) {
        record_startup_diagnostic(detail);
    }
    #[cfg(windows)]
    fn process_created(pid: u32) -> Option<u64> {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, FILETIME, WAIT_TIMEOUT},
            System::Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, WaitForSingleObject,
            },
        };
        let process = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if process.is_null() {
            return None;
        }
        let [mut created, mut exited, mut kernel, mut user]: [FILETIME; 4] =
            unsafe { std::mem::zeroed() };
        let ok = unsafe {
            WaitForSingleObject(process, 0) == WAIT_TIMEOUT
                && GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) != 0
        };
        unsafe {
            CloseHandle(process);
        }
        ok.then_some(((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64)
    }
    pub fn run(initial_link: Option<Link>) {
        // Per-session singleton; the private runtime does not acquire this mutex.
        #[cfg(windows)]
        use windows_sys::Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
            System::Threading::CreateMutexW,
        };
        #[cfg(windows)]
        let name: Vec<u16> = "Local\\ShtabiumBridgeLauncher"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        #[cfg(windows)]
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        #[cfg(windows)]
        if mutex.is_null() {
            startup_error(
                "native.startupFailed",
                &format!(
                    "Cannot acquire launcher singleton: {}",
                    std::io::Error::last_os_error()
                ),
            );
            return;
        }
        #[cfg(windows)]
        let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        #[cfg(target_os = "macos")]
        let _singleton = {
            use fs2::FileExt;
            let Ok(base) = base(false) else { return };
            if bridge_storage::securefs::protected_dir(&base).is_err() {
                return;
            }
            let path = base.join("manager.lock");
            let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .open(&path)
            else {
                return;
            };
            if bridge_storage::securefs::protect(&path).is_err()
                || file.try_lock_exclusive().is_err()
            {
                return;
            }
            file
        };
        let Some(identity) = bridge_helper::startup::current_runtime_identity() else {
            startup_error(
                "native.startupInvalidBundle",
                "The executable or injection bundle could not be validated. Extract the complete ZIP into a new folder. No Codex windows were changed.",
            );
            return;
        };
        let Ok(launcher_base) = base(false) else {
            startup_error(
                "native.startupDataUnavailable",
                "Launcher data directory is unavailable. This copy was not started.",
            );
            return;
        };
        if let Some(Link::Payment(link)) = &initial_link
            && link.receipt(&launcher_base).is_none()
        {
            return;
        }
        #[cfg(windows)]
        if existing {
            let mut owner = None;
            let attempts = if initial_link.is_some() { 20 } else { 1 };
            for attempt in 0..attempts {
                if bridge_helper::startup::same_launcher_instance(
                    &launcher_base,
                    &identity,
                    |pid, created| {
                        if process_created(pid) == Some(created) {
                            owner = Some((pid, created));
                            true
                        } else {
                            false
                        }
                    },
                ) {
                    break;
                }
                if attempt + 1 < attempts {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            if let Some((pid, created)) = owner {
                // Ordinary duplicate launches stay quiet. Only the explicit
                // protocol entry point can send a navigation request.
                if let Some(link) = initial_link
                    && let Err(error) = relay::forward(&launcher_base, pid, created, &link)
                {
                    startup_error("native.startupFailed", &error);
                }
            } else {
                startup_error(
                    "native.startupDuplicate",
                    "Another Bridge launcher is running, but this copy cannot verify that it is the same build. This copy was NOT started. Use Quit in the old Bridge tray menu, close this message, then launch this copy again. Codex can stay open.",
                );
            }
            // A secondary launcher must never continue into Tauri startup:
            // doing so would overwrite the owner receipt and create a second
            // GUI despite the message above.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(mutex);
            }
            return;
        }
        #[cfg(windows)]
        let Some(created) = process_created(std::process::id()) else {
            startup_error(
                "native.startupLifetime",
                "Cannot verify this launcher's process lifetime.",
            );
            return;
        };
        #[cfg(target_os = "macos")]
        let created = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        if let Err(error) = bridge_helper::startup::record_launcher_instance(
            &launcher_base,
            std::process::id(),
            created,
            &identity,
        ) {
            startup_error("native.startupFailed", &error);
            return;
        }
        let navigation = Navigation::default();
        let opened_from_link =
            initial_link.is_some_and(|link| navigation.queue(&launcher_base, link));
        let app = tauri::Builder::default()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .manage(navigation)
            .manage(LaunchState {
                busy: AtomicBool::new(false),
                progress_ready: AtomicBool::new(false),
                sign_out_revision: AtomicU32::new(0),
                outcome: std::sync::Mutex::new(None),
                selected_profile: std::sync::Mutex::new(remembered_profile(&launcher_base)),
            })
            .manage(TrayStatus(std::sync::Mutex::new(
                "Shtabium Bridge · Starting…".into(),
            )))
            .manage(TrayWindow::default())
            .setup(move |app| {
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
                #[cfg(target_os = "macos")]
                {
                    use tauri::menu::{Menu, MenuItem, MenuItemKind};
                    let menu = Menu::default(app.handle())?;
                    let items = menu.items()?;
                    let Some(MenuItemKind::Submenu(app_menu)) = items.first() else {
                        return Err(
                            std::io::Error::other("macOS application menu unavailable").into()
                        );
                    };
                    let app_items = app_menu.items()?;
                    if !matches!(app_items.last(), Some(MenuItemKind::Predefined(_))) {
                        return Err(std::io::Error::other("macOS Quit item unavailable").into());
                    }
                    app_menu.remove_at(app_items.len() - 1)?;
                    let quit = MenuItem::with_id(
                        app,
                        "bridge_graceful_quit",
                        bridge_helper::language::native_text(&base(false)?, "native.quit"),
                        true,
                        Some("CmdOrCtrl+Q"),
                    )?;
                    app_menu.append(&quit)?;
                    app.set_menu(menu)?;
                    app.on_menu_event(|handle, event| {
                        if event.id() == "bridge_graceful_quit" {
                            request_graceful_quit(handle.clone());
                        }
                    });
                }
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.set_always_on_top(false);
                }
                tauri::WebviewWindowBuilder::new(
                    app,
                    "tray",
                    tauri::WebviewUrl::App("tray.html".into()),
                )
                .title("Shtabium quick actions")
                .inner_size(320.0, 338.0)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .skip_taskbar(true)
                .always_on_top(true)
                .visible(false)
                .focused(false)
                .build()?;
                // Tauri's transparent, undecorated window owns the client
                // surface. DWM non-client mutations here race WebView
                // creation and can restore a stale rounded backdrop or hurt
                // hit testing, so leave the native frame untouched.
                #[cfg(windows)]
                let tray_icon = app
                    .default_window_icon()
                    .ok_or("Application icon missing")?
                    .clone();
                #[cfg(target_os = "macos")]
                let tray_icon = tauri::image::Image::from_bytes(include_bytes!(
                    "../icons/tray/macos-template-44.png"
                ))?;
                let tray_builder = TrayIconBuilder::with_id("bridge")
                    .icon(tray_icon)
                    .tooltip(localized_status("Shtabium Bridge · Starting…"))
                    .show_menu_on_left_click(false);
                #[cfg(target_os = "macos")]
                let tray_builder = tray_builder.icon_as_template(true);
                tray_builder
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button,
                            button_state: MouseButtonState::Up,
                            position,
                            ..
                        } = event
                        {
                            match button {
                                #[cfg(windows)]
                                MouseButton::Right => show_tray(tray.app_handle(), position),
                                #[cfg(target_os = "macos")]
                                MouseButton::Left => show_tray(tray.app_handle(), position),
                                #[cfg(target_os = "macos")]
                                MouseButton::Right => {
                                    if let Some(main) = tray.app_handle().get_webview_window("main")
                                    {
                                        let _ = main.show();
                                        sync_dock(tray.app_handle());
                                        let _ = main.set_focus();
                                    }
                                }
                                #[cfg(windows)]
                                MouseButton::Left => {
                                    hide_tray(tray.app_handle());
                                    if let Some(main) = tray.app_handle().get_webview_window("main")
                                    {
                                        let _ = main.show();
                                        let _ = main.set_focus();
                                    }
                                }
                                _ => (),
                            }
                        }
                    })
                    .build(app)?;
                if opened_from_link {
                    foreground(app.handle());
                } else {
                    sync_dock(app.handle());
                }
                // Discard only a stale quit receipt before accepting commands
                // for this launcher lifetime. Helper receipts bind binary+UI.
                if let Ok(base) = base(false) {
                    let _ = std::fs::remove_file(base.join("launcher-quit"));
                    // A wake marker is one-shot and short-lived. A stale
                    // marker from a crashed callback/secondary launch must
                    // never reopen a minimized launcher later.
                    let _ = std::fs::remove_file(base.join("launcher-wake"));
                }
                let update_handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(10));
                    let mut last_check = std::time::Instant::now()
                        .checked_sub(std::time::Duration::from_secs(86_400))
                        .unwrap_or_else(std::time::Instant::now);
                    loop {
                        if last_check.elapsed() >= std::time::Duration::from_secs(21_600) {
                            tauri::async_runtime::block_on(poll_update(update_handle.clone()));
                            last_check = std::time::Instant::now();
                        }
                        tauri::async_runtime::block_on(apply_requested_update(update_handle.clone()));
                        std::thread::sleep(std::time::Duration::from_secs(2));
                    }
                });
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let mut ticks = 0u32;
                    let mut was_signed_in =
                        base(false).is_ok_and(|b| bridge_helper::account::signed_in(&b));
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        if let Ok(base) = base(false) {
                            #[cfg(windows)]
                            if let Some(link) = relay::take(&base, std::process::id(), created) {
                                let receiver = handle.clone();
                                let link_base = base.clone();
                                let _ = handle.run_on_main_thread(move || queue_navigation(&receiver, &link_base, link));
                            }
                            if bridge_helper::startup::current_runtime_identity()
                                .as_deref()
                                .is_some_and(|identity| {
                                    std::fs::read_to_string(base.join("launcher-quit"))
                                        .is_ok_and(|receipt| receipt == identity)
                                })
                            {
                                let _ = std::fs::remove_file(base.join("launcher-quit"));
                                handle.exit(0);
                                break;
                            }
                            if let Some(identity) = bridge_helper::startup::current_runtime_identity() {
                                let sign_in_path = base.join("launcher-sign-in");
                                let sign_in_fresh = std::fs::metadata(&sign_in_path)
                                    .and_then(|metadata| metadata.modified())
                                    .ok()
                                    .and_then(|modified| modified.elapsed().ok())
                                    .is_some_and(|age| age <= std::time::Duration::from_secs(600));
                                let sign_in = sign_in_fresh
                                    && std::fs::read_to_string(&sign_in_path)
                                        .is_ok_and(|value| value == identity);
                                if sign_in && std::fs::remove_file(&sign_in_path).is_ok() {
                                    if let Some(main) = handle.get_webview_window("main") {
                                        let _ = main.eval("window.dispatchEvent(new Event('bridge-request-sign-in'))");
                                    }
                                } else if !sign_in_fresh {
                                    let _ = std::fs::remove_file(sign_in_path);
                                }
                                if let Ok(raw) = std::fs::read_to_string(base.join("launcher-profile")) {
                                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                                        if value["runtime"] == identity && let Some(profile) = value["profile"].as_str().filter(|p| matches!(*p, "shtabium" | "byok")) {
                                            if let Ok(mut selected) = handle.state::<LaunchState>().selected_profile.lock() { *selected = profile.into(); }
                                            remember_profile(&base, profile);
                                        }
                                    }
                                    let _ = std::fs::remove_file(base.join("launcher-profile"));
                                }
                            }
                                // Background login and secondary-launch events
                                // update state only. They never foreground the
                                // launcher; consume any marker left by an older
                                // helper so it cannot be acted on later.
                                let _ = std::fs::remove_file(base.join("launcher-wake"));
                        }
                        let signed_in =
                            base(false).is_ok_and(|b| bridge_helper::account::signed_in(&b));
                        let explicit_sign_out = base(false).is_ok_and(|base| {
                            let valid = bridge_helper::startup::current_runtime_identity()
                                .as_deref()
                                .is_some_and(|identity| {
                                    std::fs::read_to_string(base.join("launcher-sign-out"))
                                        .is_ok_and(|receipt| receipt == identity)
                                });
                            valid && std::fs::remove_file(base.join("launcher-sign-out")).is_ok()
                        });
                        let state = handle.state::<LaunchState>();
                        let reset_launch = (explicit_sign_out || (was_signed_in && !signed_in))
                            && state.selected_profile.lock().is_ok_and(|mut profile| {
                                // Hosted credentials can expire while BYOK is connecting or ready.
                                if !explicit_sign_out && profile.as_str() == "byok" {
                                    return false;
                                }
                                *profile = "shtabium".into();
                                if let Ok(profile_base) = base(false) {
                                    remember_profile(&profile_base, "shtabium");
                                }
                                true
                            });
                        if reset_launch {
                            if explicit_sign_out {
                                state.sign_out_revision.fetch_add(1, Ordering::SeqCst);
                            }
                            if let Ok(mut outcome) = state.outcome.lock() {
                                *outcome = None;
                            }
                            set_status(&handle, "Shtabium Bridge · Signed out");
                        }
                        was_signed_in = signed_in;
                        refresh_native_language(&handle);
                        ticks += 1;
                        let selected_byok = state
                            .selected_profile
                            .lock()
                            .is_ok_and(|profile| profile.as_str() == "byok");
                        if (!signed_in && !selected_byok) || ticks % 4 != 0 {
                            continue;
                        }
                        if desktop_open() == Some(false) {
                            set_status(&handle, "Shtabium Bridge · Codex is closed");
                            continue;
                        }
                        if state.busy.load(Ordering::SeqCst) {
                            continue;
                        }
                        let successful = state
                            .outcome
                            .lock()
                            .is_ok_and(|result| matches!(&*result, Some(Ok(_))));
                        if !successful {
                            continue;
                        }
                        if let Ok(base) = base(false) {
                            let text = match ipc::call_with_timeout(
                                &base,
                                LocalAction::Status,
                                std::time::Duration::from_secs(2),
                            ) {
                                Ok(status)
                                    if status.ok && status.data["detach_pending"] == true =>
                                {
                                    "Shtabium Bridge · UI cleanup pending"
                                }
                                Ok(status) if status.ok && status.data["attached"] == true => {
                                    "Shtabium Bridge · Shown in Codex"
                                }
                                Ok(status) if status.ok && status.data["auto_attach"] == true => {
                                    "Shtabium Bridge · Reconnecting UI…"
                                }
                                Ok(_) => "Shtabium Bridge · UI detached · Native Codex available",
                                Err(_) => "Shtabium Bridge · Connection needs attention",
                            };
                            set_status(&handle, text);
                        }
                    }
                });
                Ok(())
            })
            .on_window_event(|window, event| {
                if window.label() == "tray" && matches!(event, tauri::WindowEvent::Focused(false)) {
                    let _ = window.hide();
                }
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                    if window.label() == "main" { sync_dock(window.app_handle()); }
                }
            })
            .invoke_handler(tauri::generate_handler![
                managed_startup,
                fit_window,
                reconcile_startup,
                session_status,
                session_access,
                launcher_navigation,
                launcher_navigation_close,
                launcher_payment_return,
                launcher_navigation_login,
                launcher_support_session,
                launcher_support,
                dismiss_launcher,
                start_dragging,
                go_to_shtabium,
                session_login,
                session_browser_login,
                backend_mode,
                launch_profile,
                session_logout,
                session_manage_sessions,
                launch_snapshot,
                control,
                store_developer_credential,
                store_byok_credential,
                write_byok_config,
                start_helper,
                appearance_get,
                language_get,
                language_set,
                tray_snapshot,
                tray_command,
                update_check,
                update_install
            ])
            .build(tauri::generate_context!())
            .unwrap_or_else(|error| {
                startup_error("native.startupFailed", &format!("Manager startup failed: {error}"));
                std::process::exit(101);
            });
        #[cfg(target_os = "macos")]
        app.run(|handle, event| {
            if let tauri::RunEvent::Opened { ref urls, .. } = event
                && let Ok(base) = base(false)
            {
                for link in urls.iter().filter_map(|url| Link::parse(url.as_str())) {
                    queue_navigation(handle, &base, link);
                }
            }
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
                request_graceful_quit(handle.clone());
            }
        });
        #[cfg(windows)]
        app.run(|_, _| {});
    }
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .first()
        .is_some_and(|arg| arg == "--bridge-local-token")
    {
        let result = args
            .get(1)
            .ok_or("Missing local credential reference".to_string())
            .and_then(|reference| bridge_helper::print_local_gateway_token(reference));
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(windows)]
    match bridge_platform::relaunch_without_elevation() {
        Ok(true) => return,
        Ok(false) => {}
        Err(error) => {
            manager::startup_error("native.startupElevation", &error);
            std::process::exit(1);
        }
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        if args.first().is_some_and(|arg| arg == "--shtabium-link") {
            if args.len() == 2
                && let Some(link) = bridge_helper::payment_return::Link::parse(&args[1])
            {
                manager::run(Some(link));
            }
        } else if args.iter().any(|arg| arg == "--bridge-service") {
            if let Err(error) = manager::service() {
                eprintln!("{error}");
                std::process::exit(1);
            }
        } else {
            manager::run(None);
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        eprintln!(
            "The Tauri manager currently targets Windows 11 x64 only. Use helper source checks on this host."
        );
        std::process::exit(1);
    }
}

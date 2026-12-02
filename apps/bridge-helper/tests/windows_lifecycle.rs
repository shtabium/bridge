#![cfg(windows)]
use bridge_helper::{LocalAction, ipc, startup};
use std::{path::Path, process::Command, time::Duration};
struct OwnedHelper(u32);
impl Drop for OwnedHelper {
    fn drop(&mut self) {
        use std::os::windows::process::CommandExt;
        // Only terminate this test's helper in its isolated temporary data root.
        let _ = Command::new("taskkill.exe")
            .creation_flags(0x08000000)
            .args(["/PID", &self.0.to_string(), "/F"])
            .output();
    }
}
#[test]
fn manager_startup_and_repeated_named_pipe_replies() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().join("ShtabiumBridge");
    let executable = Path::new(env!("CARGO_BIN_EXE_bridge-helper"));
    let owned = OwnedHelper(
        startup::ensure_running(&base, executable, false)
            .expect("manager startup must confirm IPC readiness"),
    );
    let status =
        ipc::call_with_timeout(&base, LocalAction::Status, Duration::from_secs(2)).unwrap();
    assert_eq!(status.data["helper_pid"], owned.0);
    assert!(!status.data["attached"].as_bool().unwrap());
    assert_eq!(status.data["gateway"]["correlation_issuance"], "disabled");
    for _ in 0..30 {
        let reply =
            ipc::call_with_timeout(&base, LocalAction::Status, Duration::from_secs(2)).unwrap();
        assert!(reply.ok);
        assert_eq!(reply.data["helper_pid"], owned.0);
    }
    // Brief readiness clients may abandon their reply; the pipe must recover.
    for _ in 0..10 {
        let _ = ipc::call_with_timeout(&base, LocalAction::Status, Duration::from_nanos(1));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        ipc::call_with_timeout(&base, LocalAction::Status, Duration::from_secs(2))
            .unwrap()
            .ok
    );
    startup::ensure_running(&base, executable, false).unwrap();
    assert_eq!(
        ipc::call(&base, LocalAction::Status).unwrap().data["helper_pid"],
        owned.0
    );
    // Authentication failure must not poison the server or elicit any content.
    let token_path = base.join("control-token");
    let token = std::fs::read_to_string(&token_path).unwrap();
    std::fs::write(&token_path, "0".repeat(64)).unwrap();
    assert!(
        ipc::call_with_timeout(&base, LocalAction::Status, Duration::from_millis(300)).is_err()
    );
    std::fs::write(&token_path, token).unwrap();
    assert!(ipc::call(&base, LocalAction::Status).unwrap().ok);
    assert!(ipc::call(&base, LocalAction::Shutdown).unwrap().ok);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if ipc::call_with_timeout(&base, LocalAction::Status, Duration::from_millis(100)).is_err() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "runtime must exit after shutdown"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(owned);
}

#[test]
fn startup_reports_child_exit_and_keeps_protected_details() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().join("ShtabiumBridge");
    // A real held writer lock forces a genuine startup failure, not a mock.
    let _store = bridge_storage::Store::open(&base.join("bridge.db")).unwrap();
    let result =
        startup::ensure_running(&base, Path::new(env!("CARGO_BIN_EXE_bridge-helper")), false);
    let error = result.unwrap_err();
    assert!(error.contains("Helper exited during startup"), "{error}");
    assert!(error.contains("Helper already running or metadata unavailable"));
    let saved = std::fs::read_to_string(base.join("helper-startup-error.txt")).unwrap();
    assert!(saved.contains("Helper already running or metadata unavailable"));

    // Try again must bootstrap the exited helper before contacting its pipe.
    // No Desktop launch is authorized by this reconciliation operation.
    drop(_store);
    let isolated = root.path().join("bridge-helper.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_bridge-helper"), &isolated).unwrap();
    // An intentionally absent bundle stops before any real Desktop discovery.
    let response = startup::reconcile_desktop(&base, &isolated, "serve", "byok")
        .expect("retry must reach a live helper instead of a missing pipe");
    let status = ipc::call(&base, LocalAction::Status).unwrap();
    let _owned = OwnedHelper(status.data["helper_pid"].as_u64().unwrap() as u32);
    assert!(status.ok);
    assert_eq!(status.data["snapshot"]["byok"]["profile"], "byok");
    assert!(!response.ok, "the isolated test has no packaged UI bundle");
    assert!(
        !response.error.unwrap().contains("Sign in"),
        "retry must retain BYOK selection"
    );
    assert!(ipc::call(&base, LocalAction::Shutdown).unwrap().ok);
}

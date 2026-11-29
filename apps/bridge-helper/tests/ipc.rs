#![cfg(unix)]
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    time::Duration,
};
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn operational_helper_single_writer_authenticated_ipc_and_denied_gateway() {
    // macOS's default temp directory can exceed the Unix socket path limit
    // once Library/Application Support is appended.
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let data_env = if cfg!(target_os = "macos") {
        "HOME"
    } else {
        "XDG_DATA_HOME"
    };
    let base = if cfg!(target_os = "macos") {
        root.path()
            .join("Library/Application Support/ShtabiumBridge")
    } else {
        root.path().join("ShtabiumBridge")
    };
    let executable = env!("CARGO_BIN_EXE_bridge-helper");
    let mut server = Process(
        Command::new(executable)
            .arg("serve")
            .env(data_env, root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut status = None;
    for _ in 0..100 {
        let output = Command::new(executable)
            .arg("status")
            .env(data_env, root.path())
            .output()
            .unwrap();
        if output.status.success() {
            status = Some(serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap());
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = status.expect("helper should serve operational IPC");
    assert_eq!(status["data"]["desktop_verified"], false);
    assert_eq!(
        status["data"]["gateway"]["correlation_issuance"],
        "disabled"
    );
    let second = Command::new(executable)
        .arg("serve")
        .env(data_env, root.path())
        .output()
        .unwrap();
    assert!(!second.status.success());
    let socket = base.join("control.sock");
    let mut client = std::os::unix::net::UnixStream::connect(socket).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let unauthorized=serde_json::json!({"api_version":1,"request_id":"bad","token":"0".repeat(64),"action":{"action":"status"}}).to_string();
    client
        .write_all(&(unauthorized.len() as u32).to_le_bytes())
        .unwrap();
    client.write_all(unauthorized.as_bytes()).unwrap();
    let mut response = [0u8; 4];
    assert_eq!(client.read(&mut response).unwrap(), 0);
    let address = status["data"]["gateway"]["address"].as_str().unwrap();
    let mut http = std::net::TcpStream::connect(address).unwrap();
    http.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    write!(http,"POST /v1/responses HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer invalid\r\nx-bridge-request-id: invalid\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
    let mut raw = String::new();
    http.read_to_string(&mut raw).unwrap();
    assert!(!raw.starts_with("HTTP/1.1 200"));
    assert!(raw.contains("UNIDENTIFIED_REQUEST"));
    let diagnostics = Command::new(executable)
        .arg("diagnostics")
        .env(data_env, root.path())
        .output()
        .unwrap();
    assert!(diagnostics.status.success());
    assert!(!String::from_utf8_lossy(&diagnostics.stdout).contains("control-token"));
    let reply = bridge_helper::ipc::call(&base, bridge_helper::LocalAction::Shutdown).unwrap();
    assert!(reply.ok);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "authenticated shutdown must release the runtime"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

//! User-scoped OS IPC; no management HTTP routes.
use crate::{
    LocalAction, LocalRequest, LocalResponse,
    control::{Control, attach},
};
use bridge_storage::securefs;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::{Arc, Mutex},
};
const MAX: usize = 65536;
const MAX_RESPONSE: usize = bridge_core::MANAGEMENT_RESPONSE_MAX_BYTES;
fn token_path(base: &Path) -> std::path::PathBuf {
    base.join("control-token")
}
fn authenticated(expected: &str, actual: &str) -> bool {
    expected.len() == 64
        && actual.len() == 64
        && expected
            .bytes()
            .zip(actual.bytes())
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}
pub fn new_token(base: &Path) -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Secure random unavailable")?;
    let token = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let path = token_path(base);
    let temp = base.join("control-token.pending");
    if temp.exists() {
        fs::remove_file(&temp).map_err(|_| "Stale token cleanup failed")?;
    }
    securefs::create_protected(&temp, token.as_bytes())
        .map_err(|_| "Protected authentication token failed")?;
    securefs::replace(&temp, &path).map_err(|_| "Authentication token installation failed")?;
    Ok(token)
}
fn read_frame(stream: &mut impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length).map_err(|error| {
        format!(
            "IPC header read failed ({:?}, OS {:?})",
            error.kind(),
            error.raw_os_error()
        )
    })?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > limit {
        return Err("IPC payload exceeds bound".into());
    }
    let mut bytes = vec![0u8; length];
    stream.read_exact(&mut bytes).map_err(|error| {
        format!(
            "IPC payload read failed ({:?}, OS {:?})",
            error.kind(),
            error.raw_os_error()
        )
    })?;
    Ok(bytes)
}
fn write_frame(stream: &mut impl Write, bytes: &[u8], limit: usize) -> Result<(), String> {
    if bytes.len() > limit {
        return Err("IPC response exceeds bound".into());
    }
    stream
        .write_all(&(bytes.len() as u32).to_le_bytes())
        .and_then(|()| stream.write_all(bytes))
        .map_err(|_| "IPC write failed or timed out".into())
}
fn dispatch(control: &Arc<Mutex<Control>>, token: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let request: LocalRequest =
        serde_json::from_slice(bytes).map_err(|_| "Invalid control request")?;
    if request.api_version != 1
        || request.request_id.is_empty()
        || request.request_id.len() > 128
        || !request
            .request_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        || !authenticated(token, &request.token)
    {
        return Err("Control authentication rejected".into());
    }
    let response = match request.action {
        LocalAction::RuntimeReady => LocalResponse {
            request_id: request.request_id,
            ok: true,
            data: serde_json::json!({
                "helper_pid": std::process::id(),
                "ipc_protocol_revision": 5,
                "runtime_identity": crate::startup::current_runtime_identity(),
            }),
            error: None,
        },
        action @ (LocalAction::StartDesktop
        | LocalAction::ReconnectDesktop { .. }
        | LocalAction::ConnectDesktop { .. }
        | LocalAction::Quit) => {
            let result = match action {
                LocalAction::ConnectDesktop { options } => {
                    crate::launcher::connect_with_options(control, true, options)
                }
                LocalAction::Quit => quit(control),
                LocalAction::StartDesktop => crate::launcher::connect_desktop(control, true),
                LocalAction::ReconnectDesktop { profile } => crate::launcher::connect_with_options(
                    control,
                    false,
                    crate::launcher::ConnectOptions {
                        profile,
                        ..Default::default()
                    },
                ),
                _ => unreachable!(),
            };
            if result.is_err()
                && let Ok(locked) = control.lock()
            {
                let _ = std::fs::write(locked.base.join("launch-phase"), "failed");
            }
            LocalResponse {
                request_id: request.request_id,
                ok: result.is_ok(),
                data: result.as_ref().cloned().unwrap_or(serde_json::Value::Null),
                error: result.err(),
            }
        }
        LocalAction::Attach { port } => match attach(control, port) {
            Ok(data) => LocalResponse {
                request_id: request.request_id,
                ok: true,
                data,
                error: None,
            },
            Err(error) => LocalResponse {
                request_id: request.request_id,
                ok: false,
                data: serde_json::Value::Null,
                error: Some(error),
            },
        },
        action => {
            let (mut response, logout) = {
                let mut locked = control.lock().map_err(|_| "Helper state unavailable")?;
                let response = locked.respond(request.request_id, action);
                (response, locked.take_pending_logout())
            };
            if let Some(logout) = logout
                && let Err(error) = logout.finish()
            {
                response.ok = false;
                response.error = Some(error);
            }
            response
        }
    };
    serde_json::to_vec(&response).map_err(|_| "IPC serialization failed".into())
}
#[cfg(windows)]
fn pipe_should_shutdown(control: &Mutex<Control>) -> Result<bool, String> {
    match control.try_lock() {
        Ok(mut locked) => Ok(locked.should_shutdown()),
        Err(std::sync::TryLockError::WouldBlock) => Ok(false),
        Err(std::sync::TryLockError::Poisoned(_)) => Err("Runtime state unavailable".into()),
    }
}
fn quit(control: &Arc<Mutex<Control>>) -> Result<serde_json::Value, String> {
    {
        let mut locked = control.lock().map_err(|_| "Runtime state unavailable")?;
        locked.handle(LocalAction::Detach)?;
        if let Some((_, gateway)) = &locked.gateway {
            gateway.stop_admission();
        }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let mut locked = control.lock().map_err(|_| "Runtime state unavailable")?;
        let status = locked.handle(LocalAction::Status)?;
        if status["detach_pending"] == false || std::time::Instant::now() >= deadline {
            locked.shutdown = true;
            return Ok(
                serde_json::json!({"shutdown":true,"ui_cleanup_confirmed":status["detach_pending"]==false}),
            );
        }
        drop(locked);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}
pub fn call(base: &Path, action: LocalAction) -> Result<LocalResponse, String> {
    let timeout = std::time::Duration::from_secs(
        if matches!(
            action,
            LocalAction::StartDesktop
                | LocalAction::ConnectDesktop { .. }
                | LocalAction::ReconnectDesktop { .. }
                | LocalAction::Attach { .. }
                | LocalAction::Discover
                | LocalAction::Launch { .. }
                | LocalAction::Status
                | LocalAction::Detach
        ) {
            120
        } else {
            5
        },
    );
    call_with_timeout(base, action, timeout)
}
/// Startup probes need a short bound; an unavailable old instance must not
/// multiply the normal operation deadline by the number of readiness polls.
pub fn call_with_timeout(
    base: &Path,
    action: LocalAction,
    timeout: std::time::Duration,
) -> Result<LocalResponse, String> {
    let token = fs::read_to_string(token_path(base))
        .map_err(|_| "Helper not running or user-scoped token unavailable")?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Secure random unavailable")?;
    let id = random
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let request = LocalRequest {
        api_version: 1,
        token,
        request_id: id.clone(),
        action,
    };
    let bytes = serde_json::to_vec(&request).map_err(|_| "IPC encoding failed")?;
    let result = exchange(base, &bytes, timeout)?;
    let response: LocalResponse =
        serde_json::from_slice(&result).map_err(|_| "Invalid helper response")?;
    if response.request_id != id {
        return Err("Mismatched IPC response".into());
    }
    Ok(response)
}
#[cfg(unix)]
struct DeadlineReader {
    stream: std::os::unix::net::UnixStream,
    deadline: std::time::Instant,
}
#[cfg(unix)]
impl Read for DeadlineReader {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let remaining = self
            .deadline
            .saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(remaining))?;
        self.stream.read(bytes)
    }
}
#[cfg(unix)]
impl Write for DeadlineReader {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let remaining = self
            .deadline
            .saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_write_timeout(Some(remaining))?;
        self.stream.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}
#[cfg(unix)]
pub fn serve(base: &Path, control: Arc<Mutex<Control>>) -> Result<(), String> {
    use std::os::unix::net::UnixListener;
    let path = base.join("control.sock");
    if path.exists() {
        fs::remove_file(&path).map_err(|_| "Stale IPC cleanup failed")?;
    }
    let listener = UnixListener::bind(&path).map_err(|_| "User IPC bind failed")?;
    securefs::protect(&path).map_err(|_| "IPC protection failed")?;
    let token = new_token(base)?;
    listener
        .set_nonblocking(true)
        .map_err(|_| "IPC listener setup failed")?;
    let (sender, receiver) = std::sync::mpsc::sync_channel::<DeadlineReader>(8);
    let receiver = Arc::new(Mutex::new(receiver));
    let token = Arc::new(token);
    let mut workers = Vec::new();
    for _ in 0..8 {
        let receiver = receiver.clone();
        let control = control.clone();
        let token = token.clone();
        workers.push(std::thread::spawn(move || {
            loop {
                let Ok(mut reader) = receiver
                    .lock()
                    .map_err(|_| ())
                    .and_then(|queue| queue.recv().map_err(|_| ()))
                else {
                    break;
                };
                let _ = reader.stream.set_nonblocking(false);
                if let Ok(bytes) = read_frame(&mut reader, MAX)
                    && let Ok(result) = dispatch(&control, &token, &bytes)
                {
                    reader.deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    let _ = write_frame(&mut reader, &result, MAX_RESPONSE);
                }
            }
        }));
    }
    loop {
        if control
            .try_lock()
            .is_ok_and(|mut state| state.should_shutdown())
        {
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = sender.try_send(DeadlineReader {
                    stream,
                    deadline: std::time::Instant::now() + std::time::Duration::from_secs(5),
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(_) => return Err("IPC listener failed".into()),
        }
    }
    drop(sender);
    for worker in workers {
        let _ = worker.join();
    }
    Ok(())
}
#[cfg(unix)]
fn exchange(base: &Path, bytes: &[u8], timeout: std::time::Duration) -> Result<Vec<u8>, String> {
    let mut stream = std::os::unix::net::UnixStream::connect(base.join("control.sock"))
        .map_err(|_| "Helper OS IPC unavailable")?;
    let timeout = Some(timeout);
    stream
        .set_read_timeout(timeout)
        .map_err(|_| "IPC deadline unavailable")?;
    stream
        .set_write_timeout(timeout)
        .map_err(|_| "IPC deadline unavailable")?;
    write_frame(&mut stream, bytes, MAX)?;
    read_frame(&mut stream, MAX_RESPONSE)
}
#[cfg(windows)]
#[path = "windows_pipe.rs"]
mod windows;
#[cfg(windows)]
use windows::exchange;
#[cfg(windows)]
pub use windows::serve;
#[cfg(not(any(unix, windows)))]
pub fn serve(_: &Path, _: Arc<Mutex<Control>>) -> Result<(), String> {
    Err("Unsupported OS IPC".into())
}
#[cfg(not(any(unix, windows)))]
fn exchange(_: &Path, _: &[u8], _: std::time::Duration) -> Result<Vec<u8>, String> {
    Err("Unsupported OS IPC".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byok_status_and_snapshot_replies_fit_the_catalog_budget() {
        let root = tempfile::tempdir().unwrap();
        let mut owner = Control::open(root.path().into(), false).unwrap();
        owner.select_launch_profile(Some("byok")).unwrap();
        let context = owner.snapshot.context.clone();
        let revision = owner.snapshot.revision;
        let control = Arc::new(Mutex::new(owner));
        let token = "a".repeat(64);
        let snapshot_request = LocalAction::Invoke {
            envelope: bridge_core::MutationEnvelope {
                api_version: 1,
                operation_id: bridge_core::OperationId("byok-snapshot".into()),
                context,
                expected_visible_thread: None,
                expected_visible_composer: None,
                expected_revision: revision,
                command: bridge_core::Command::ContextGet,
            },
        };
        for action in [LocalAction::Status, snapshot_request] {
            let request = LocalRequest {
                api_version: 1,
                request_id: "full-catalog-read".into(),
                token: token.clone(),
                action,
            };
            let bytes = serde_json::to_vec(&request).unwrap();
            assert!(bytes.len() < MAX);
            let response = dispatch(&control, &token, &bytes).unwrap();
            assert!(
                response.len() > MAX,
                "full bundled catalog reproduces the old failure"
            );
            let typed: LocalResponse = serde_json::from_slice(&response).unwrap();
            assert!(typed.ok);
            assert_eq!(typed.data["snapshot"]["byok"]["profile"], "byok");
            let mut frame = Vec::new();
            write_frame(&mut frame, &response, MAX_RESPONSE).unwrap();
            assert_eq!(
                read_frame(&mut std::io::Cursor::new(frame), MAX_RESPONSE).unwrap(),
                response
            );
        }
        let mut too_large = std::io::Cursor::new(((MAX_RESPONSE + 1) as u32).to_le_bytes());
        assert!(read_frame(&mut too_large, MAX_RESPONSE).is_err());
    }
    #[test]
    fn quit_cancels_a_claimed_connection_without_waiting_for_its_guard() {
        let root = tempfile::tempdir().unwrap();
        let control = Arc::new(Mutex::new(
            Control::open(root.path().into(), false).unwrap(),
        ));
        let _connection = crate::control::ConnectionGuard::claim(&control).unwrap();
        let epoch = control.lock().unwrap().ui_epoch;
        let result = quit(&control).unwrap();
        assert_eq!(result["shutdown"], true);
        assert_eq!(result["ui_cleanup_confirmed"], true);
        let locked = control.lock().unwrap();
        assert!(locked.shutdown);
        assert_ne!(locked.ui_epoch, epoch);
        assert!(!locked.auto_attach);
    }
    #[cfg(unix)]
    #[test]
    fn frame_deadline_is_absolute_even_with_partial_reads() {
        use std::{
            os::unix::net::UnixStream,
            time::{Duration, Instant},
        };
        let (stream, mut client) = UnixStream::pair().unwrap();
        client.write_all(&[1, 0]).unwrap();
        let start = Instant::now();
        let mut reader = DeadlineReader {
            stream,
            deadline: start + Duration::from_millis(80),
        };
        assert!(read_frame(&mut reader, MAX).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    #[cfg(unix)]
    #[test]
    fn slow_local_client_does_not_block_an_authenticated_client() {
        use std::{
            os::unix::net::UnixStream,
            time::{Duration, Instant},
        };
        let root = tempfile::Builder::new()
            .prefix("bridge-ipc-")
            .tempdir_in("/tmp")
            .unwrap();
        let control = Arc::new(Mutex::new(
            Control::open(root.path().into(), false).unwrap(),
        ));
        let path = root.path().to_owned();
        let server_control = control.clone();
        let worker = std::thread::spawn(move || serve(&path, server_control));
        let deadline = Instant::now() + Duration::from_secs(3);
        while !token_path(root.path()).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = (|| -> Result<(), String> {
            let mut slow =
                UnixStream::connect(root.path().join("control.sock")).map_err(|e| e.to_string())?;
            slow.write_all(&[1, 0]).map_err(|e| e.to_string())?;
            let token = fs::read_to_string(token_path(root.path())).map_err(|e| e.to_string())?;
            let request = LocalRequest {
                api_version: 1,
                request_id: "ready".into(),
                token,
                action: LocalAction::RuntimeReady,
            };
            let bytes = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
            let reply = exchange(root.path(), &bytes, Duration::from_secs(1))?;
            let reply: LocalResponse = serde_json::from_slice(&reply).map_err(|e| e.to_string())?;
            if !reply.ok {
                return Err("Authenticated IPC failed".into());
            }
            Ok(())
        })();
        control.lock().unwrap().shutdown = true;
        worker.join().unwrap().unwrap();
        result.unwrap();
    }
    #[test]
    fn frame_and_auth_bounds() {
        assert!(!authenticated(&"a".repeat(64), &"b".repeat(64)));
        assert!(authenticated(&"a".repeat(64), &"a".repeat(64)));
        assert!(!authenticated("", ""));
        let mut frame = std::io::Cursor::new((MAX as u32 + 1).to_le_bytes());
        assert!(read_frame(&mut frame, MAX).is_err());
    }
    #[test]
    fn protected_token_is_fixed_length() {
        let root = tempfile::tempdir().unwrap();
        securefs::protected_dir(root.path()).unwrap();
        let token = new_token(root.path()).unwrap();
        assert_eq!(token.len(), 64);
        assert_eq!(fs::read_to_string(token_path(root.path())).unwrap(), token);
    }
}

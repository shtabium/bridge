use super::*;
use std::{
    io,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, SECURITY_ATTRIBUTES},
    Storage::FileSystem::*,
    System::Pipes::*,
};
struct Pipe {
    handle: HANDLE,
    deadline: Instant,
}
// Each accepted pipe moves to exactly one worker; Windows handles are not
// thread-affine. No read/write operation shares this handle across workers.
unsafe impl Send for Pipe {}
impl Drop for Pipe {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}
impl Read for Pipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut count = 0;
            if unsafe {
                ReadFile(
                    self.handle,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut count,
                    std::ptr::null_mut(),
                )
            } != 0
            {
                // PIPE_NOWAIT reports a successful zero-byte read when the
                // connected peer has not written yet. It is not EOF.
                if count > 0 || buffer.is_empty() {
                    return Ok(count as usize);
                }
                if Instant::now() >= self.deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "IPC reply deadline exceeded",
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            let error = unsafe { GetLastError() };
            if error != ERROR_NO_DATA || Instant::now() > self.deadline {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Write for Pipe {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        loop {
            let mut count = 0;
            let written = unsafe {
                WriteFile(
                    self.handle,
                    buffer.as_ptr(),
                    // A NOWAIT writer cannot rely on a blocking peer to
                    // consume a frame larger than the pipe's 64 KiB buffer.
                    // Transfer bounded chunks so both peers keep making progress.
                    buffer.len().min(16 * 1024) as u32,
                    &mut count,
                    std::ptr::null_mut(),
                )
            };
            if written != 0 {
                if count > 0 || buffer.is_empty() {
                    return Ok(count as usize);
                }
            } else {
                let error = unsafe { GetLastError() };
                if error != ERROR_NO_DATA && error != ERROR_PIPE_BUSY {
                    return Err(io::Error::from_raw_os_error(error as i32));
                }
            }
            if Instant::now() > self.deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC timeout"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn name(base: &Path) -> Vec<u16> {
    format!(
        r"\\.\pipe\ShtabiumBridge-{}",
        securefs::hash(base.as_os_str().to_string_lossy().as_bytes())
    )
    .encode_utf16()
    .chain(Some(0))
    .collect()
}
fn sid() -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let result = std::process::Command::new("whoami.exe")
        .creation_flags(0x08000000)
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .map_err(|_| "Windows identity unavailable")?;
    if !result.status.success() {
        return Err("Windows identity unavailable".into());
    }
    let output = String::from_utf8_lossy(&result.stdout);
    let sid = output
        .trim()
        .split(',')
        .next_back()
        .unwrap_or("")
        .trim_matches('"');
    if !sid.starts_with("S-1-5-")
        || !sid
            .bytes()
            .all(|b| b.is_ascii_digit() || b"S-".contains(&b))
    {
        return Err("Invalid user identity".into());
    }
    Ok(sid.into())
}
pub fn serve(base: &Path, control: Arc<Mutex<Control>>) -> Result<(), String> {
    let token = new_token(base)?;
    let sddl = format!("D:P(A;;GA;;;{})(A;;GA;;;SY)", sid()?);
    let wide: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let mut descriptor = std::ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err("Current-user pipe ACL unavailable".into());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let mut first = true;
    let workers = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    loop {
        if pipe_should_shutdown(&control)? {
            let deadline = Instant::now() + Duration::from_secs(3);
            while workers.load(std::sync::atomic::Ordering::SeqCst) > 0 && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            unsafe {
                LocalFree(descriptor);
            }
            return Ok(());
        }
        if workers.load(std::sync::atomic::Ordering::SeqCst) >= 8 {
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }
        let handle = unsafe {
            CreateNamedPipeW(
                name(base).as_ptr(),
                PIPE_ACCESS_DUPLEX
                    | if first {
                        FILE_FLAG_FIRST_PIPE_INSTANCE
                    } else {
                        0
                    },
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                9,
                MAX as u32,
                MAX as u32,
                5000,
                &attributes,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            unsafe {
                LocalFree(descriptor);
            }
            return Err("User-scoped named pipe unavailable".into());
        }
        first = false;
        let mut pipe = Pipe {
            handle,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        if !loop {
            if pipe_should_shutdown(&control)? {
                let deadline = Instant::now() + Duration::from_secs(3);
                while workers.load(std::sync::atomic::Ordering::SeqCst) > 0
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                unsafe {
                    LocalFree(descriptor);
                }
                return Ok(());
            }
            let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) };
            let error = unsafe { GetLastError() };
            // In PIPE_NOWAIT, the first successful call means the instance is
            // listening, not that a client connected. Only the subsequent
            // ERROR_PIPE_CONNECTED result establishes a connected peer.
            if connected == 0 && error == ERROR_PIPE_CONNECTED {
                pipe.deadline = Instant::now() + Duration::from_secs(5);
                break true;
            }
            // A readiness client may disconnect before the server observes it.
            // ERROR_NO_DATA is a dead peer, not a listening state; recreate this
            // pipe instead of leaving all later clients stuck on ERROR_PIPE_BUSY.
            if connected == 0 && error != ERROR_PIPE_LISTENING {
                break false;
            }
            std::thread::sleep(Duration::from_millis(10));
        } {
            continue;
        }
        // Keep accepting while readiness/CDP waits, allowing Status/Hide/Quit
        // to invalidate the connection intent. Request and worker counts are bounded.
        let control = control.clone();
        let token = token.clone();
        let workers = workers.clone();
        workers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move || {
            if let Ok(bytes) = read_frame(&mut pipe, MAX)
                && let Ok(result) = dispatch(&control, &token, &bytes)
            {
                pipe.deadline = Instant::now() + Duration::from_secs(2);
                if write_frame(&mut pipe, &result, MAX_RESPONSE).is_ok() {
                    let mut ack = [0u8; 1];
                    let _ = pipe.read_exact(&mut ack);
                }
            }
            unsafe {
                DisconnectNamedPipe(pipe.handle);
            }
            workers.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        });
    }
}

pub fn exchange(base: &Path, bytes: &[u8], timeout: Duration) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + timeout;
    // Retry availability only before sending any request bytes. Each accepted
    // request owns its pipe; mutations retain their own locks/intent epochs.
    let connect_deadline = Instant::now() + timeout.min(Duration::from_secs(10));
    let handle = loop {
        let handle = unsafe {
            CreateFileW(
                name(base).as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            break handle;
        }
        let error = unsafe { GetLastError() };
        if !matches!(error, ERROR_PIPE_BUSY | ERROR_FILE_NOT_FOUND)
            || Instant::now() >= connect_deadline
        {
            return Err(format!(
                "User-scoped helper pipe unavailable (Windows error {error})"
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mode = PIPE_READMODE_BYTE | PIPE_NOWAIT;
    if unsafe { SetNamedPipeHandleState(handle, &mode, std::ptr::null(), std::ptr::null()) } == 0 {
        unsafe {
            CloseHandle(handle);
        }
        return Err("IPC deadline mode unavailable".into());
    }
    let mut pipe = Pipe { handle, deadline };
    write_frame(&mut pipe, bytes, MAX)?;
    let response = read_frame(&mut pipe, MAX_RESPONSE)?;
    // The response is already fully received; an ACK cleanup failure must not
    // turn it into an unknown operation outcome or trigger a replay.
    let _ = pipe.write_all(&[0xA5]);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_reply_survives_nonblocking_pipe_capacity() {
        let root = tempfile::tempdir().unwrap();
        let mut control = Control::open(root.path().into(), false).unwrap();
        control.select_launch_profile(Some("byok")).unwrap();
        let control = Arc::new(Mutex::new(control));
        let server_control = control.clone();
        let server_base = root.path().to_path_buf();
        let server = std::thread::spawn(move || serve(&server_base, server_control));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !token_path(root.path()).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let ready_while_control_is_busy = {
            let _busy = control.lock().unwrap();
            call_with_timeout(
                root.path(),
                LocalAction::RuntimeReady,
                Duration::from_secs(2),
            )
        };
        let response = call_with_timeout(root.path(), LocalAction::Status, Duration::from_secs(5));
        // Quit is small even on the broken transport, so a failed regression
        // still shuts down its isolated server before reporting the assertion.
        let quit = call_with_timeout(root.path(), LocalAction::Quit, Duration::from_secs(5));
        if quit.is_err() {
            control.lock().unwrap().shutdown = true;
        }
        server.join().unwrap().unwrap();
        let ready = ready_while_control_is_busy.unwrap();
        assert!(ready.ok);
        assert_eq!(ready.data["helper_pid"], std::process::id());
        assert!(ready.data.get("snapshot").is_none());
        let response = response.unwrap();
        assert!(response.ok);
        assert!(serde_json::to_vec(&response).unwrap().len() > MAX);
        assert_eq!(response.data["snapshot"]["byok"]["profile"], "byok");
        assert!(quit.unwrap().ok);
    }
}

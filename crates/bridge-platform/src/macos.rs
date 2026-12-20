use super::{DesktopInstallation, EndpointAuthority};
use std::{
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::Command,
};

const BUNDLE_ID: &str = "com.openai.codex";
const TEAM_ID: &str = "2DC432GLL2";

fn output_limited(program: &str, args: &[&str], max_bytes: usize) -> Result<String, String> {
    let result = Command::new(program)
        .args(args)
        .output()
        .map_err(|_| format!("{program} unavailable"))?;
    if !result.status.success() || result.stdout.len() > max_bytes {
        return Err(format!("{program} identity check failed"));
    }
    String::from_utf8(result.stdout).map_err(|_| "Invalid macOS identity output".into())
}

fn output(program: &str, args: &[&str]) -> Result<String, String> {
    output_limited(program, args, 65_536)
}

fn plist(bundle: &Path, key: &str) -> Result<String, String> {
    let file = bundle.join("Contents/Info.plist");
    output(
        "/usr/libexec/PlistBuddy",
        &[
            "-c",
            &format!("Print :{key}"),
            file.to_str().ok_or("Invalid app path")?,
        ],
    )
    .map(|s| s.trim().to_owned())
}

fn signed_identity(bundle: &Path) -> Result<(), String> {
    let result = Command::new("/usr/bin/codesign")
        .args(["-dv", "--verbose=4"])
        .arg(bundle)
        .output()
        .map_err(|_| "Code signature inspection unavailable")?;
    if !result.status.success() {
        return Err("Codex signature unavailable".into());
    }
    let details = String::from_utf8(result.stderr).map_err(|_| "Invalid signature output")?;
    if !details
        .lines()
        .any(|line| line == format!("Identifier={BUNDLE_ID}"))
        || !details
            .lines()
            .any(|line| line == format!("TeamIdentifier={TEAM_ID}"))
    {
        return Err("Unexpected Codex signing identity".into());
    }
    let verified = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(bundle)
        .status()
        .map_err(|_| "Codex signature verification unavailable")?;
    if !verified.success() {
        return Err("Codex signature verification failed".into());
    }
    Ok(())
}

pub fn discover() -> Result<Vec<DesktopInstallation>, String> {
    let mut candidates = vec![PathBuf::from("/Applications/ChatGPT.app")];
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join("Applications/ChatGPT.app"));
    }
    let mut result = Vec::new();
    for path in candidates {
        if !path.is_dir() {
            continue;
        }
        let path = path
            .canonicalize()
            .map_err(|_| "Codex app path unavailable")?;
        if plist(&path, "CFBundleIdentifier")? != BUNDLE_ID {
            continue;
        }
        if plist(&path, "CFBundleExecutable")? != "ChatGPT" {
            return Err("Unexpected Codex executable".into());
        }
        signed_identity(&path)?;
        let installation = DesktopInstallation {
            package_name: BUNDLE_ID.into(),
            package_version: plist(&path, "CFBundleShortVersionString")?,
            package_family: TEAM_ID.into(),
            install_location: path,
            application_id: "ChatGPT".into(),
            executable_relative_path: "Contents/MacOS/ChatGPT".into(),
        };
        if !installation.executable()?.is_file() {
            return Err("Codex executable missing".into());
        }
        result.push(installation);
    }
    result.dedup_by(|a, b| a.install_location == b.install_location);
    Ok(result)
}

fn own_uid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

pub fn running_pids(installation: &DesktopInstallation) -> Result<Vec<u32>, String> {
    let executable = installation.executable()?;
    let expected = executable.to_str().ok_or("Invalid Codex executable path")?;
    // A busy desktop can have hundreds of processes. Keep this snapshot
    // bounded without applying the smaller single-process identity limit.
    let raw = output_limited("/bin/ps", &["-axo", "pid=,uid=,comm="], 1_048_576)?;
    let mut pids = Vec::new();
    for line in raw.lines() {
        let mut fields = line.split_whitespace();
        let (Some(pid), Some(uid), Some(command)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if command == expected && uid.parse::<u32>().ok() == Some(own_uid()) {
            pids.push(pid.parse().map_err(|_| "Invalid Codex PID")?);
        }
    }
    Ok(pids)
}

pub struct MacProcessLifetime {
    pid: u32,
    identity: (u64, u64, u32),
}
impl MacProcessLifetime {
    pub fn track(pid: u32) -> Result<Self, String> {
        // Attest the executable once. Frequent lifetime probes use the kernel's
        // start timestamp and UID, including protection against PID reuse.
        let identity = process_identity(pid).ok_or("Desktop process lifetime unavailable")?;
        let raw = output("/bin/ps", &["-p", &pid.to_string(), "-o", "uid=,comm="])?;
        if !raw.contains("/Contents/MacOS/ChatGPT") {
            return Err("Desktop process identity changed".into());
        }
        if process_identity(pid) != Some(identity) || identity.2 != own_uid() {
            return Err("Desktop process owner changed".into());
        }
        Ok(Self { pid, identity })
    }
    pub fn stopped(&self) -> bool {
        match process_identity(self.pid) {
            Some(identity) => identity != self.identity,
            None => {
                let result = unsafe { libc::kill(self.pid as libc::pid_t, 0) };
                result != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
            }
        }
    }
}
fn process_identity(pid: u32) -> Option<(u64, u64, u32)> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(
            pid.try_into().ok()?,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if read != size {
        return None;
    }
    let info = unsafe { info.assume_init() };
    Some((info.pbi_start_tvsec, info.pbi_start_tvusec, info.pbi_uid))
}

fn listener_ports(pid: u32) -> Result<Vec<u16>, String> {
    let result = Command::new("/usr/sbin/lsof")
        .args([
            "-nP",
            "-a",
            "-p",
            &pid.to_string(),
            "-iTCP",
            "-sTCP:LISTEN",
            "-Fn",
        ])
        .output()
        .map_err(|_| "Listener ownership inspection unavailable")?;
    if !result.status.success() {
        if result.status.code() == Some(1) && result.stderr.is_empty() {
            return Ok(Vec::new());
        }
        return Err("Listener ownership inspection failed".into());
    }
    if result.stdout.len() > 65536 {
        return Err("Listener ownership output oversized".into());
    }
    let raw = String::from_utf8(result.stdout).map_err(|_| "Invalid listener ownership output")?;
    let mut ports = Vec::new();
    for line in raw.lines() {
        if let Some(port) = line.strip_prefix("n127.0.0.1:")
            && let Ok(port) = port.parse::<u16>()
        {
            ports.push(port);
        }
    }
    ports.sort_unstable();
    ports.dedup();
    Ok(ports)
}

pub fn find_existing_listener(
    installation: &DesktopInstallation,
) -> Result<Option<EndpointAuthority>, String> {
    let mut found = Vec::new();
    for pid in running_pids(installation)? {
        for port in listener_ports(pid)? {
            found.push(EndpointAuthority {
                address: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                owner_pid: pid,
                executable: installation.executable()?,
                package_version: installation.package_version.clone(),
            });
        }
    }
    if found.len() > 1 {
        return Err("Multiple Codex listeners found; no attachment attempted".into());
    }
    Ok(found.pop())
}

pub fn verify_listener(
    installation: &DesktopInstallation,
    port: u16,
) -> Result<EndpointAuthority, String> {
    let listener =
        find_existing_listener(installation)?.ok_or("No trusted Codex debugging listener")?;
    if listener.address.port() != port {
        return Err("Codex listener port changed".into());
    }
    listener.validate(installation)?;
    Ok(listener)
}

pub const CODEX_RESTART_REQUIRED: &str = "Quit Codex after saving your work, then retry Bridge. Bridge will not stop it automatically on macOS";

pub fn stop_for_managed_restart(installation: &DesktopInstallation) -> Result<bool, String> {
    if !running_pids(installation)?.is_empty() {
        return Err(CODEX_RESTART_REQUIRED.into());
    }
    Ok(false)
}

pub fn launch(installation: &DesktopInstallation, port: u16) -> Result<u32, String> {
    installation.validate()?;
    if port == 0 {
        return Err("Invalid debugging port".into());
    }
    if !running_pids(installation)?.is_empty() {
        return Err(CODEX_RESTART_REQUIRED.into());
    }
    let status = Command::new("/usr/bin/open")
        .args(["-n", "-a"])
        .arg(&installation.install_location)
        .args([
            "--args",
            &format!("--remote-debugging-port={port}"),
            "--remote-debugging-address=127.0.0.1",
            &format!("--remote-allow-origins=http://127.0.0.1:{port}"),
        ])
        .status()
        .map_err(|_| "Codex LaunchServices activation unavailable")?;
    if !status.success() {
        return Err(
            "Codex launch outcome unconfirmed; inspect the listener before retrying".into(),
        );
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let pids = running_pids(installation)?;
        if pids.len() == 1 {
            return Ok(pids[0]);
        }
        if pids.len() > 1 || std::time::Instant::now() >= deadline {
            return Err(
                "Codex launch PID unconfirmed; inspect the listener before retrying".into(),
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the official Codex Desktop installed on macOS"]
    fn installed_official_codex_is_discoverable_without_launching() {
        let installations = discover().unwrap();
        assert_eq!(installations.len(), 1);
        assert_eq!(installations[0].package_name, BUNDLE_ID);
        assert_eq!(installations[0].package_family, TEAM_ID);
        for pid in running_pids(&installations[0]).unwrap() {
            assert!(!MacProcessLifetime::track(pid).unwrap().stopped());
        }
        if let Some(listener) = find_existing_listener(&installations[0]).unwrap() {
            listener.validate(&installations[0]).unwrap();
        }
    }
}

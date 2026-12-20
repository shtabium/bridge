//! Official Desktop discovery and listener authority. No native settings are written.
#[cfg(windows)]
mod windows_launch;
#[cfg(windows)]
mod windows_listeners;
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    path::PathBuf,
};
#[cfg(windows)]
pub use windows_launch::relaunch_without_elevation;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopInstallation {
    pub package_name: String,
    pub package_version: String,
    pub package_family: String,
    pub install_location: PathBuf,
    pub application_id: String,
    pub executable_relative_path: PathBuf,
}
impl DesktopInstallation {
    #[cfg(windows)]
    fn validate_official(&self) -> Result<(), String> {
        if self.package_name != "OpenAI.Codex"
            || self.package_family != "OpenAI.Codex_2p2nqsd0c76g0"
            || self.application_id != "App"
            || self.executable_relative_path != PathBuf::from("app/ChatGPT.exe")
            || !self.install_location.is_absolute()
        {
            return Err("Unrecognized official Windows Desktop identity".into());
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    fn validate_official(&self) -> Result<(), String> {
        if self.package_name != "com.openai.codex"
            || self.package_family != "2DC432GLL2"
            || self.application_id != "ChatGPT"
            || self.executable_relative_path != PathBuf::from("Contents/MacOS/ChatGPT")
            || !self.install_location.is_absolute()
        {
            return Err("Unrecognized official macOS Desktop identity".into());
        }
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    fn validate_official(&self) -> Result<(), String> {
        // Linux/WSL fixtures retain the validated Windows identity so source
        // checks can exercise the adapter without pretending to qualify a
        // native Desktop runtime on this platform.
        if self.package_name != "OpenAI.Codex"
            || self.package_family != "OpenAI.Codex_2p2nqsd0c76g0"
            || self.application_id != "App"
            || self.executable_relative_path != PathBuf::from("app/ChatGPT.exe")
            || !self.install_location.is_absolute()
        {
            return Err("Unrecognized Desktop fixture identity".into());
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), String> {
        self.validate_official()
    }
    pub fn executable(&self) -> Result<PathBuf, String> {
        self.validate()?;
        Ok(self.install_location.join(&self.executable_relative_path))
    }
    pub fn aumid(&self) -> Result<String, String> {
        self.validate()?;
        #[cfg(target_os = "macos")]
        return Ok(self.package_family.clone());
        #[cfg(not(target_os = "macos"))]
        Ok(format!("{}!{}", self.package_family, self.application_id))
    }
}
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{
    CODEX_RESTART_REQUIRED, MacProcessLifetime, discover, find_existing_listener, launch,
    running_pids, stop_for_managed_restart, verify_listener,
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointAuthority {
    pub address: SocketAddr,
    pub owner_pid: u32,
    pub executable: PathBuf,
    pub package_version: String,
}
impl EndpointAuthority {
    pub fn validate(&self, installation: &DesktopInstallation) -> Result<(), String> {
        if self.address.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST)
            || self.address.port() == 0
            || self.owner_pid == 0
            || self.executable != installation.executable()?
            || self.package_version != installation.package_version
        {
            return Err("CDP listener identity mismatch".into());
        }
        Ok(())
    }
}
pub fn reserve_loopback_port() -> std::io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
}

#[cfg(windows)]
fn powershell(script: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    // Static scripts only; no shell interpolation of user values.
    use std::{
        io::Read,
        time::{Duration, Instant},
    };
    let encoded_script =
        format!("[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new(); {script}");
    let mut child = Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", &encoded_script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "PowerShell unavailable")?;
    let stdout = child.stdout.take().ok_or("Missing discovery output")?;
    let stderr = child.stderr.take().ok_or("Missing discovery diagnostics")?;
    let diagnostics = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.take(8193).read_to_end(&mut bytes).map(|_| bytes)
    });
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(65537).read_to_end(&mut bytes).map(|_| bytes)
    });
    let end = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Windows discovery deadline exceeded".into());
            }
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| "Discovery reader failed")?
        .map_err(|_| "Discovery read failed")?;
    let details = diagnostics
        .join()
        .map_err(|_| "Discovery diagnostics failed")?
        .map_err(|_| "Discovery diagnostics read failed")?;
    if !status.success() || bytes.len() > 65536 || details.len() > 8192 {
        return Err(format!(
            "Bounded Windows discovery failed ({status}): {}",
            String::from_utf8_lossy(&details[..details.len().min(8192)]).trim()
        ));
    }
    String::from_utf8(bytes).map_err(|_| "Invalid Windows discovery encoding".into())
}
#[cfg(windows)]
pub fn discover() -> Result<Vec<DesktopInstallation>, String> {
    let raw = powershell(
        r#"$ErrorActionPreference='Stop'; $items=@(Get-AppxPackage -Name OpenAI.Codex | ForEach-Object { $manifest=Get-AppxPackageManifest $_; $app=@($manifest.Package.Applications.Application | Where-Object Id -eq 'App')[0]; [pscustomobject]@{ package_name=$_.Name; package_version=$_.Version.ToString(); package_family=$_.PackageFamilyName; install_location=$_.InstallLocation; application_id=$app.Id; executable_relative_path=$app.Executable.Replace('\','/') } }); ConvertTo-Json -InputObject $items -Compress"#,
    )?;
    let items: Vec<DesktopInstallation> =
        serde_json::from_str(&raw).map_err(|_| "Invalid package discovery result")?;
    for item in &items {
        item.validate()?;
    }
    Ok(items)
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn discover() -> Result<Vec<DesktopInstallation>, String> {
    Err("Windows Desktop discovery requires Windows; standalone CLI is not a target".into())
}

/// Explicit launch never kills/restarts any process. Caller must disclose launch and verify new listener ownership.
#[cfg(windows)]
pub fn launch(installation: &DesktopInstallation, port: u16) -> Result<u32, String> {
    if port == 0 {
        return Err("Invalid debugging port".into());
    }
    let aumid = installation.aumid()?;
    // COM activation keeps package identity and runs in the invoking user's session.
    // Only validated official AUMID and numeric port enter this fixed script.
    let template = r#"$ErrorActionPreference='Stop'; $identity=[Security.Principal.WindowsIdentity]::GetCurrent(); $principal=[Security.Principal.WindowsPrincipal]::new($identity); if($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){throw 'Run Bridge without elevation'}; Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
[ComImport, Guid("2e941141-7f97-4756-ba1d-9decde894a3d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IBridgeActivationManager {
 [PreserveSig] int ActivateApplication([MarshalAs(UnmanagedType.LPWStr)] string id,[MarshalAs(UnmanagedType.LPWStr)] string arguments,uint options,out uint pid);
}
[ComImport, Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C")]
class BridgeActivationManager {}
public static class BridgePackageLaunch {
 public static uint Launch(string id,string arguments) {
  var manager=(IBridgeActivationManager)new BridgeActivationManager();uint pid;
  int result=manager.ActivateApplication(id,arguments,0,out pid);
  Marshal.ThrowExceptionForHR(result);return pid;
 }
}
'@; [BridgePackageLaunch]::Launch('__AUMID__','--remote-debugging-port=__PORT__ --remote-debugging-address=127.0.0.1 --remote-allow-origins=http://127.0.0.1:__PORT__')"#;
    let script = template
        .replace("__AUMID__", &aumid)
        .replace("__PORT__", &port.to_string());
    powershell(&script)?.trim().parse().map_err(|_| {
        "Packaged Desktop activation outcome is unknown; verify listener before retry".into()
    })
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn launch(_: &DesktopInstallation, _: u16) -> Result<u32, String> {
    Err("Desktop launch requires Windows".into())
}

/// Replace an authenticated legacy runtime only after its UI has been detached.
#[cfg(windows)]
pub fn stop_legacy_runtime(pid: u32) -> Result<(), String> {
    if pid == 0 {
        return Err("Invalid runtime PID".into());
    }
    let script = format!(
        r#"$ErrorActionPreference='Stop'; $p=Get-CimInstance Win32_Process -Filter 'ProcessId = {pid}'; if(-not $p -or [IO.Path]::GetFileName($p.ExecutablePath) -ine 'bridge-helper.exe'){{throw 'Unexpected legacy runtime'}}; $owner=Invoke-CimMethod -InputObject $p -MethodName GetOwnerSid; if($owner.Sid -ne [Security.Principal.WindowsIdentity]::GetCurrent().User.Value){{throw 'Foreign runtime'}}; $current=Get-Process -Id {pid}; if($current.Path -ine $p.ExecutablePath){{throw 'Runtime identity changed'}}; Stop-Process -InputObject $current -Force; if(-not $current.WaitForExit(2000)){{throw 'Runtime did not stop'}}; 'stopped'"#
    );
    if powershell(&script)?.trim() != "stopped" {
        return Err("Legacy runtime shutdown unconfirmed".into());
    }
    Ok(())
}

/// Content-free identity of the exact official main process lifetimes. Renderer
/// churn must not invalidate a user's restart choice; a new main process must.
#[cfg(windows)]
fn restart_inventory_script(installation: &DesktopInstallation) -> Result<String, String> {
    let path = installation
        .executable()?
        .to_string_lossy()
        .replace('/', "\\")
        .replace('\'', "''");
    Ok(format!(
        r#"$ErrorActionPreference='Stop'; $identity=[Security.Principal.WindowsIdentity]::GetCurrent(); $principal=[Security.Principal.WindowsPrincipal]::new($identity); if($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){{throw 'Run Bridge without elevation'}}; $expected='{path}'; $items=@(Get-CimInstance Win32_Process -Filter "Name = 'ChatGPT.exe'" | Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath -ieq $expected -and $_.CommandLine -notmatch '(?i)--type=' }} | Sort-Object ProcessId); foreach($p in $items){{ $owner=Invoke-CimMethod -InputObject $p -MethodName GetOwnerSid; if($owner.Sid -ne $identity.User.Value){{throw 'Foreign Desktop owner'}}; $live=Get-Process -Id $p.ProcessId; if($live.Path -ine $expected){{throw 'Desktop identity changed'}}; $p | Add-Member -NotePropertyName StartTicks -NotePropertyValue $live.StartTime.ToUniversalTime().Ticks }}; $stamp=(@($items | ForEach-Object {{ [string]$_.ProcessId+':'+$_.StartTicks }}) -join ','); "#
    ))
}
#[cfg(windows)]
pub fn restart_inventory(installation: &DesktopInstallation) -> Result<String, String> {
    powershell(&(restart_inventory_script(installation)? + "[Console]::Write($stamp)"))
        .map(|v| v.trim().to_string())
}
#[cfg(not(windows))]
pub fn restart_inventory(_: &DesktopInstallation) -> Result<String, String> {
    Err("Managed restart inventory requires Windows".into())
}
/// Revalidate the exact reviewed process lifetimes in the same invocation that
/// stops them. Never stop an unreviewed new instance or an Electron renderer by name.
#[cfg(windows)]
pub fn stop_for_confirmed_restart(
    installation: &DesktopInstallation,
    reviewed: &str,
) -> Result<bool, String> {
    stop_reviewed_processes(installation, reviewed, reviewed)
}
#[cfg(windows)]
pub fn stop_reviewed_processes(
    installation: &DesktopInstallation,
    reviewed: &str,
    selected: &str,
) -> Result<bool, String> {
    if [reviewed, selected].iter().any(|value| {
        value.len() > 4096
            || !value
                .bytes()
                .all(|c| c.is_ascii_digit() || b":,".contains(&c))
    }) {
        return Err("Invalid restart confirmation".into());
    }
    let script = restart_inventory_script(installation)?
        + &format!(
            r#"if($stamp -cne '{reviewed}'){{throw 'Codex instances changed. Review the restart again.'}}; $selectedStamps=@('{selected}'.Split(',') | Where-Object {{ $_ }}); $chosen=@($items | Where-Object {{ ([string]$_.ProcessId+':'+$_.StartTicks) -cin $selectedStamps }}); if($chosen.Count -ne $selectedStamps.Count){{throw 'Invalid reviewed process subset'}}; $handles=@(); try {{ foreach($p in $chosen){{ $current=Get-Process -Id $p.ProcessId; $null=$current.Handle; if($current.Path -ine $expected -or $current.StartTime.ToUniversalTime().Ticks -ne $p.StartTicks){{throw 'Desktop lifetime changed'}}; $handles+= $current }}; foreach($current in $handles){{ $null=$current.CloseMainWindow() }}; $grace=Get-Date; do {{ Start-Sleep -Milliseconds 100; $alive=@($handles | Where-Object {{ -not $_.HasExited }}) }} while($alive.Count -gt 0 -and ((Get-Date)-$grace).TotalMilliseconds -lt 1500); foreach($current in $handles){{ if(-not $current.HasExited){{ $current.Kill() }}; if(-not $current.WaitForExit(5000)){{throw 'Desktop did not stop'}} }} }} finally {{ foreach($current in $handles){{ $current.Dispose() }} }}; if($chosen.Count -gt 0){{'restarting'}}else{{'not-running'}}"#
        );
    match powershell(&script)?.trim() {
        "restarting" => Ok(true),
        "not-running" => Ok(false),
        _ => Err("Desktop restart unconfirmed; no launch repeated".into()),
    }
}
#[cfg(not(windows))]
pub fn stop_for_confirmed_restart(_: &DesktopInstallation, _: &str) -> Result<bool, String> {
    Err("Confirmed managed restart requires Windows".into())
}
#[cfg(not(windows))]
pub fn stop_reviewed_processes(_: &DesktopInstallation, _: &str, _: &str) -> Result<bool, String> {
    Err("Confirmed process close requires Windows".into())
}
#[cfg(all(not(windows), not(target_os = "macos")))]
pub fn stop_for_managed_restart(_: &DesktopInstallation) -> Result<bool, String> {
    Err("Managed Desktop restart requires Windows".into())
}

#[cfg(windows)]
pub fn verify_listener(
    installation: &DesktopInstallation,
    port: u16,
) -> Result<EndpointAuthority, String> {
    let mut matches = windows_listeners::listeners(installation)?
        .into_iter()
        .filter(|authority| authority.address.port() == port);
    let authority = matches
        .next()
        .ok_or("Owned loopback listener unavailable")?;
    if matches.next().is_some() {
        return Err("Ambiguous listener".into());
    }
    Ok(authority)
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn verify_listener(_: &DesktopInstallation, _: u16) -> Result<EndpointAuthority, String> {
    Err("Listener authority requires Windows process evidence".into())
}

/// Find an already-running official Desktop instance with a loopback CDP
/// listener. This is read-only and refuses ambiguous matches.
#[cfg(windows)]
pub fn existing_listeners(
    installation: &DesktopInstallation,
) -> Result<Vec<EndpointAuthority>, String> {
    windows_listeners::listeners(installation)
}
#[cfg(windows)]
pub fn find_existing_listener(
    installation: &DesktopInstallation,
) -> Result<Option<EndpointAuthority>, String> {
    let mut listeners = existing_listeners(installation)?;
    if listeners.len() > 1 {
        return Err(
            "Multiple official debug sessions found. Choose a window in the launcher.".into(),
        );
    }
    Ok(listeners.pop())
}
#[cfg(not(windows))]
pub fn existing_listeners(
    installation: &DesktopInstallation,
) -> Result<Vec<EndpointAuthority>, String> {
    Ok(find_existing_listener(installation)?.into_iter().collect())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn find_existing_listener(
    _: &DesktopInstallation,
) -> Result<Option<EndpointAuthority>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn port_reservation_prevents_double_bind() {
        let a = reserve_loopback_port().unwrap();
        assert!(TcpListener::bind(a.local_addr().unwrap()).is_err());
    }
    #[test]
    #[cfg(not(target_os = "macos"))]
    fn rejects_unowned_listener() {
        let install_location = if cfg!(windows) {
            PathBuf::from(r"C:\WindowsApps\Codex")
        } else {
            PathBuf::from("/official")
        };
        let i = DesktopInstallation {
            package_name: "OpenAI.Codex".into(),
            package_version: "v".into(),
            package_family: "OpenAI.Codex_2p2nqsd0c76g0".into(),
            install_location,
            application_id: "App".into(),
            executable_relative_path: PathBuf::from("app/ChatGPT.exe"),
        };
        let a = EndpointAuthority {
            address: "127.0.0.1:9000".parse().unwrap(),
            owner_pid: 1,
            executable: PathBuf::from("/other"),
            package_version: "v".into(),
        };
        let owned = EndpointAuthority {
            executable: i.executable().unwrap(),
            ..a.clone()
        };
        assert!(owned.validate(&i).is_ok());
        assert_eq!(
            a.validate(&i).unwrap_err(),
            "CDP listener identity mismatch"
        );
        assert_eq!(i.aumid().unwrap(), "OpenAI.Codex_2p2nqsd0c76g0!App");
    }
    #[test]
    #[cfg(target_os = "macos")]
    fn rejects_unowned_macos_listener() {
        let installation = DesktopInstallation {
            package_name: "com.openai.codex".into(),
            package_version: "26.1013.31256".into(),
            package_family: "2DC432GLL2".into(),
            install_location: PathBuf::from("/Applications/ChatGPT.app"),
            application_id: "ChatGPT".into(),
            executable_relative_path: PathBuf::from("Contents/MacOS/ChatGPT"),
        };
        assert!(installation.validate().is_ok());
        let authority = EndpointAuthority {
            address: "127.0.0.1:9000".parse().unwrap(),
            owner_pid: 1,
            executable: PathBuf::from("/other"),
            package_version: installation.package_version.clone(),
        };
        assert!(authority.validate(&installation).is_err());
    }
}

pub mod vault;

pub mod activation;

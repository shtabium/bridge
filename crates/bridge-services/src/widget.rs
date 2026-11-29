use crate::hosted::CoreClient;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{process::Command, sync::OnceLock};

pub fn diagnostics() -> &'static Value {
    static DIAGNOSTICS: OnceLock<Value> = OnceLock::new();
    DIAGNOSTICS.get_or_init(|| {
        #[cfg(not(windows))]
        fn command(program: &str, args: &[&str]) -> Option<String> {
            #[cfg(windows)]
            use std::os::windows::process::CommandExt;
            let mut command = Command::new(program);
            #[cfg(windows)]
            command.creation_flags(0x08000000);
            let result = command.args(args).output().ok()?;
            if !result.status.success() {
                return None;
            }
            let value = String::from_utf8(result.stdout).ok()?;
            let value = value.trim();
            if value.is_empty()
                || value.chars().count() > 120
                || !value
                    .chars()
                    .all(|c| c.is_alphanumeric() || " ._+(),/:-".contains(c))
            {
                return None;
            }
            Some(value.to_owned())
        }
        #[cfg(target_os = "macos")]
        let (device, os_version) = (
            command("/usr/sbin/sysctl", &["-n", "hw.model"]),
            command("/usr/bin/sw_vers", &["-productVersion"]),
        );
        #[cfg(windows)]
        let (device, os_version) = {
            // Query named values only. No hostname, serial number or other identifiers.
            let registry_value = |key: &str, name: &str| {
                let windows = std::env::var("SystemRoot").ok()?;
                use std::os::windows::process::CommandExt;
                let result = Command::new(std::path::Path::new(&windows).join("System32\\reg.exe"))
                    .args(["query", key, "/v", name])
                    .creation_flags(0x08000000)
                    .output()
                    .ok()?;
                let stdout = String::from_utf8_lossy(&result.stdout);
                stdout.lines().find_map(|line| {
                    let mut fields = line.trim().splitn(2, "REG_SZ");
                    if fields.next()?.trim() != name {
                        return None;
                    }
                    let value = fields.next()?.trim();
                    (!value.is_empty()
                        && value.chars().count() <= 120
                        && value
                            .chars()
                            .all(|c| c.is_alphanumeric() || " ._+(),/:-".contains(c)))
                    .then(|| value.to_owned())
                })
            };
            let version_key = "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
            let release = registry_value(version_key, "DisplayVersion");
            let build = registry_value(version_key, "CurrentBuildNumber");
            let os_version = match (release, build) {
                (Some(release), Some(build)) => Some(format!("{release} (build {build})")),
                (release, build) => release.or(build),
            };
            (
                registry_value(
                    "HKLM\\HARDWARE\\DESCRIPTION\\System\\BIOS",
                    "SystemProductName",
                ),
                os_version,
            )
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let (device, os_version): (Option<String>, Option<String>) =
            (None, command("/usr/bin/uname", &["-r"]));
        let mut values = serde_json::Map::new();
        for (key, value) in [
            ("version", Some(env!("CARGO_PKG_VERSION").to_owned())),
            ("build", option_env!("BRIDGE_BUILD_ID").map(str::to_owned)),
            ("device", device),
            ("architecture", Some(std::env::consts::ARCH.to_owned())),
            ("os", Some(std::env::consts::OS.to_owned())),
            ("osVersion", os_version),
        ] {
            if let Some(value) = value {
                values.insert(key.to_owned(), json!(value));
            }
        }
        Value::Object(values)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WidgetReceipt {
    pub state: String,
    pub operation_id: Option<String>,
    pub ticket_id: Option<String>,
    pub message_id: Option<String>,
    pub sequence: Option<String>,
    pub notice: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct GuestSession {
    pub id: String,
    pub token: String,
}

impl CoreClient {
    pub async fn create_support_guest(&self) -> Result<GuestSession, String> {
        let session: GuestSession = self
            .request(Method::POST, "/v1/support/widget/session", None, None, None)
            .await?;
        if uuid::Uuid::parse_str(&session.id).is_err()
            || session.token.len() != 43
            || !session
                .token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        {
            return Err("Invalid support guest session".into());
        }
        Ok(session)
    }
}

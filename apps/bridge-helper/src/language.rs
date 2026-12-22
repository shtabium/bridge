//! Local UI preference shared by every Bridge surface; never touches Codex config.
pub use bridge_core::UiLanguage;
use bridge_storage::securefs;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    preference: String,
    revision: u32,
}
fn valid(value: &str) -> bool {
    matches!(
        value,
        "system" | "en" | "zh-Hans" | "uk" | "ru" | "de" | "fr" | "it"
    )
}
fn stored(base: &Path) -> Option<Stored> {
    let mut bytes = Vec::new();
    std::fs::File::open(base.join("language.json"))
        .ok()?
        .take(1025)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 1024 {
        return None;
    }
    let value: Stored = serde_json::from_slice(&bytes).ok()?;
    valid(&value.preference).then_some(value)
}
pub fn read(base: &Path) -> UiLanguage {
    let value = stored(base).unwrap_or(Stored {
        preference: "system".into(),
        revision: 0,
    });
    UiLanguage {
        preference: value.preference,
        revision: value.revision,
        system_languages: system_languages(),
    }
}
pub fn history_recovery_message(language: Option<&UiLanguage>) -> String {
    let choices = language
        .map(|language| {
            if language.preference == "system" {
                language.system_languages.clone()
            } else {
                vec![language.preference.clone()]
            }
        })
        .unwrap_or_default();
    let locale = choices
        .iter()
        .find_map(|value| {
            let normalized = value.replace('_', "-").to_ascii_lowercase();
            let base = normalized.split('-').next()?;
            match base {
                "en" | "ru" | "uk" | "de" | "fr" | "it" => Some(base.to_owned()),
                "zh" if normalized.starts_with("zh-hans")
                    || normalized == "zh-cn"
                    || normalized == "zh-sg" =>
                {
                    Some("zh-Hans".into())
                }
                _ => None,
            }
        })
        .unwrap_or_else(|| "en".into());
    let source = match locale.as_str() {
        "ru" => include_str!("../../../packages/bridge-i18n/src/locales/ru.json"),
        "uk" => include_str!("../../../packages/bridge-i18n/src/locales/uk.json"),
        "de" => include_str!("../../../packages/bridge-i18n/src/locales/de.json"),
        "fr" => include_str!("../../../packages/bridge-i18n/src/locales/fr.json"),
        "it" => include_str!("../../../packages/bridge-i18n/src/locales/it.json"),
        "zh-Hans" => include_str!("../../../packages/bridge-i18n/src/locales/zh-Hans.json"),
        _ => include_str!("../../../packages/bridge-i18n/src/locales/en.json"),
    };
    serde_json::from_str::<serde_json::Value>(source).ok().and_then(|messages| messages["history.recoveryRequired"].as_str().map(str::to_owned)).unwrap_or_else(|| "This chat needs context preparation. Open Bridge and choose Review context, then send your message again.".into())
}
pub fn write(base: &Path, preference: &str, expected_revision: u32) -> Result<UiLanguage, String> {
    if !valid(preference) {
        return Err("Invalid language preference".into());
    }
    securefs::protected_dir(base).map_err(|_| "Language storage unavailable")?;
    let lock_path = base.join("language.lock");
    if !lock_path.exists() {
        // Another process may win creation; never truncate an existing lock.
        if let Err(error) = securefs::create_protected(&lock_path, b"")
            && !lock_path.exists()
        {
            return Err(format!("Language storage unavailable: {error:?}"));
        }
    }
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path)
        .map_err(|_| "Language storage unavailable")?;
    lock.lock_exclusive()
        .map_err(|_| "Language storage unavailable")?;
    let current = read(base);
    if current.revision != expected_revision {
        return Err("Language preference changed in another window. Try again.".into());
    }
    if current.preference == preference {
        return Ok(current);
    }
    let revision = current
        .revision
        .checked_add(1)
        .ok_or("Language revision exhausted")?;
    let value = Stored {
        preference: preference.into(),
        revision,
    };
    let bytes = serde_json::to_vec(&value).map_err(|_| "Invalid language encoding")?;
    let pending = base.join("language.pending");
    if pending.exists() {
        std::fs::remove_file(&pending).map_err(|_| "Language storage unavailable")?;
    }
    securefs::create_protected(&pending, &bytes).map_err(|_| "Language storage unavailable")?;
    securefs::replace(&pending, &base.join("language.json"))
        .map_err(|_| "Language persistence failed")?;
    Ok(UiLanguage {
        preference: value.preference,
        revision,
        system_languages: current.system_languages,
    })
}
// OS preference queries are shared across frequent snapshots and tray refreshes.
// macOS uses a subprocess; refresh at most once every 30 seconds.
fn system_languages() -> Vec<String> {
    use std::{
        sync::{Mutex, OnceLock},
        time::{Duration, Instant},
    };
    type LanguageCache = Mutex<Option<(Instant, Vec<String>)>>;
    static CACHE: OnceLock<LanguageCache> = OnceLock::new();
    let Ok(mut cache) = CACHE.get_or_init(|| Mutex::new(None)).lock() else {
        return query_system_languages();
    };
    if let Some((at, languages)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(30)
    {
        return languages.clone();
    }
    let languages = query_system_languages();
    *cache = Some((Instant::now(), languages.clone()));
    languages
}
#[cfg(windows)]
fn query_system_languages() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(
            flags: u32,
            count: *mut u32,
            buffer: *mut u16,
            size: *mut u32,
        ) -> i32;
    }
    let (mut count, mut size) = (0, 0);
    unsafe {
        if GetUserPreferredUILanguages(8, &mut count, std::ptr::null_mut(), &mut size) == 0
            || size > 65536
        {
            return vec![];
        }
        let mut buffer = vec![0u16; size as usize];
        if GetUserPreferredUILanguages(8, &mut count, buffer.as_mut_ptr(), &mut size) == 0 {
            return vec![];
        }
        buffer
            .split(|v| *v == 0)
            .filter(|v| !v.is_empty())
            .filter_map(|v| String::from_utf16(v).ok())
            .collect()
    }
}
#[cfg(target_os = "macos")]
fn query_system_languages() -> Vec<String> {
    // Foundation's ordered user language preference, independent of Codex locale.
    std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()
        .filter(|v| v.status.success() && v.stdout.len() < 16384)
        .map(|v| {
            String::from_utf8_lossy(&v.stdout)
                .lines()
                .map(|s| {
                    s.trim()
                        .trim_matches(|c: char| c == '"' || c == ',' || c.is_whitespace())
                        .to_string()
                })
                .filter(|s| !s.is_empty() && s != "(" && s != ")")
                .collect()
        })
        .unwrap_or_default()
}
#[cfg(not(any(windows, target_os = "macos")))]
fn query_system_languages() -> Vec<String> {
    let value = std::env::var("LANGUAGE")
        .or_else(|_| std::env::var("LC_ALL"))
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_default();
    value
        .split(':')
        .map(|s| s.split('.').next().unwrap_or("").replace('_', "-"))
        .filter(|s| !s.is_empty())
        .collect()
}
/// The same generated, content-free catalog is embedded in the native manager.
/// Never pass conversation text or remote errors through this lookup.
pub fn native_text(base: &Path, key: &str) -> &'static str {
    native_text_for_state(read(base), key)
}
/// Native startup can fail before the data directory is available.
pub fn native_system_text(key: &str) -> &'static str {
    native_text_for_state(
        UiLanguage {
            preference: "system".into(),
            revision: 0,
            system_languages: system_languages(),
        },
        key,
    )
}
fn native_text_for_state(state: UiLanguage, key: &str) -> &'static str {
    use std::sync::OnceLock;
    static CATALOG: OnceLock<serde_json::Value> = OnceLock::new();
    let catalog = CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../packages/bridge-i18n/src/native.json"
        ))
        .expect("generated native language catalog")
    });
    let locale = if state.preference != "system" {
        state.preference.as_str()
    } else {
        state
            .system_languages
            .iter()
            .find_map(|tag| {
                let tag = tag.to_ascii_lowercase();
                let parts: Vec<_> = tag.split('-').collect();
                match parts.first().copied() {
                    Some("zh")
                        if !parts
                            .iter()
                            .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo")) =>
                    {
                        Some("zh-Hans")
                    }
                    Some("en") => Some("en"),
                    Some("uk") => Some("uk"),
                    Some("ru") => Some("ru"),
                    Some("de") => Some("de"),
                    Some("fr") => Some("fr"),
                    Some("it") => Some("it"),
                    _ => None,
                }
            })
            .unwrap_or("en")
    };
    catalog[locale][key]
        .as_str()
        .or_else(|| catalog["en"][key].as_str())
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_startup_errors_use_saved_language() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "ru", 0).unwrap();
        assert_eq!(
            native_text(dir.path(), "native.startupTitle"),
            "Shtabium Bridge — запуск заблокирован"
        );
        assert!(
            native_text(dir.path(), "native.startupElevation").contains("обычными правами Windows")
        );
    }
    #[test]
    fn shared_preference_is_atomic_revision_checked_and_content_free() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()).preference, "system");
        let value = write(dir.path(), "uk", 0).unwrap();
        assert_eq!(value.revision, 1);
        assert_eq!(read(dir.path()).preference, "uk");
        assert!(write(dir.path(), "ru", 0).is_err());
        assert!(write(dir.path(), "ar", 1).is_err());
        assert_eq!(write(dir.path(), "uk", 1).unwrap().revision, 1);
        assert_eq!(write(dir.path(), "system", 1).unwrap().revision, 2);
        std::fs::write(
            dir.path().join("language.json"),
            br#"{"preference":"bad","revision":99}"#,
        )
        .unwrap();
        assert_eq!(read(dir.path()).preference, "system");
    }
}

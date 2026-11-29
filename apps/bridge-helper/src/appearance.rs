//! Content-free appearance handoff between the injected renderer and manager.
use bridge_storage::securefs;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    pub preference: String,
    pub resolved: String,
}

impl Appearance {
    pub fn valid(&self) -> bool {
        matches!(self.preference.as_str(), "auto" | "dark" | "light")
            && matches!(self.resolved.as_str(), "dark" | "light")
            && (self.preference == "auto" || self.preference == self.resolved)
    }
}

pub fn read(base: &Path) -> Option<Appearance> {
    let bytes = std::fs::read(base.join("appearance.json")).ok()?;
    if bytes.len() > 256 {
        return None;
    }
    let value: Appearance = serde_json::from_slice(&bytes).ok()?;
    value.valid().then_some(value)
}

pub fn write(base: &Path, value: &Appearance) -> Result<(), String> {
    if !value.valid() {
        return Err("Invalid appearance preference".into());
    }
    if read(base).as_ref() == Some(value) {
        return Ok(());
    }
    securefs::protected_dir(base).map_err(|_| "Appearance storage unavailable")?;
    let pending = base.join("appearance.pending");
    let bytes = serde_json::to_vec(value).map_err(|_| "Invalid appearance encoding")?;
    // The helper serializes writes under its control mutex. Readers only see a
    // complete record after the protected atomic replacement.
    if pending.exists() {
        std::fs::remove_file(&pending).map_err(|_| "Appearance storage unavailable")?;
    }
    securefs::create_protected(&pending, &bytes).map_err(|_| "Appearance storage unavailable")?;
    securefs::replace(&pending, &base.join("appearance.json"))
        .map_err(|_| "Appearance persistence failed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cross_process_handoff_preserves_match_codex_and_rejects_invalid_values() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        for (preference, resolved) in [("light", "light"), ("auto", "dark"), ("auto", "light")] {
            let value = Appearance {
                preference: preference.into(),
                resolved: resolved.into(),
            };
            write(dir.path(), &value).unwrap();
            assert_eq!(read(dir.path()), Some(value));
        }
        let invalid = Appearance {
            preference: "light".into(),
            resolved: "dark".into(),
        };
        assert!(write(dir.path(), &invalid).is_err());
        assert_eq!(read(dir.path()).unwrap().resolved, "light");
    }
}

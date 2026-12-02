//! Local frontend-development identity only. Never credentials, credit or hosted entitlement.
use bridge_storage::securefs;
use std::{fs, path::Path};
const MARKER: &[u8] = b"shtabium-local-frontend-account-v1:login";
fn path(base: &Path) -> std::path::PathBuf {
    base.join("frontend-account.preview")
}
pub fn signed_in(base: &Path) -> bool {
    fs::read(path(base)).is_ok_and(|bytes| bytes == MARKER)
}
pub fn login(base: &Path, login: &str, password: &str) -> Result<(), String> {
    if login != "login" || password != "password" {
        return Err("Use login / password for the local development account".into());
    }
    securefs::protected_dir(base).map_err(|_| "Account storage unavailable")?;
    if signed_in(base) {
        return Ok(());
    }
    let pending = base.join("frontend-account.pending");
    if pending.exists() {
        fs::remove_file(&pending).map_err(|_| "Account storage unavailable")?;
    }
    securefs::create_protected(&pending, MARKER).map_err(|_| "Account storage unavailable")?;
    securefs::replace(&pending, &path(base)).map_err(|_| "Account persistence failed".into())
}
pub fn logout(base: &Path) -> Result<(), String> {
    match fs::remove_file(path(base)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Account logout could not be saved".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixture_validates_persists_and_clears_without_password() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        assert!(!signed_in(base));
        assert!(login(base, "login", "wrong").is_err());
        assert!(!path(base).exists());
        login(base, "login", "password").unwrap();
        assert!(signed_in(base));
        assert!(
            !String::from_utf8(fs::read(path(base)).unwrap())
                .unwrap()
                .contains("password")
        );
        login(base, "login", "password").unwrap();
        logout(base).unwrap();
        assert!(!signed_in(base));
        logout(base).unwrap();
        fs::write(path(base), b"ready").unwrap();
        assert!(!signed_in(base));
    }
}

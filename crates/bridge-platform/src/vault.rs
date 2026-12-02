//! Current-user credential storage; macOS uses protected encrypted files.
use std::collections::HashMap;
use zeroize::Zeroize;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    UnsupportedPlatform,
    InvalidReference,
    Unavailable,
    Missing,
}
pub struct Secret(Vec<u8>);
impl Secret {
    pub fn new(bytes: Vec<u8>) -> Result<Self, VaultError> {
        if bytes.is_empty() || bytes.len() > 4096 {
            return Err(VaultError::InvalidReference);
        }
        Ok(Self(bytes))
    }
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
fn target(reference: &str) -> Result<String, VaultError> {
    // BYOK references use dotted namespaces, e.g. `byok.openai`.
    if reference.is_empty()
        || reference.len() > 128
        || !reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    {
        return Err(VaultError::InvalidReference);
    }
    Ok(format!("ShtabiumBridge/{reference}"))
}
pub trait CredentialVault {
    fn put(&mut self, reference: &str, secret: Secret) -> Result<(), VaultError>;
    fn get(&self, reference: &str) -> Result<Secret, VaultError>;
    fn remove(&mut self, reference: &str) -> Result<(), VaultError>;
}
#[derive(Default)]
pub struct WindowsVault;
#[cfg(target_os = "macos")]
mod mac_file;
#[cfg(target_os = "macos")]
pub use mac_file::MacFileVault;
#[cfg(windows)]
pub type PlatformVault = WindowsVault;
#[cfg(target_os = "macos")]
pub type PlatformVault = MacFileVault;
#[cfg(not(any(windows, target_os = "macos")))]
pub type PlatformVault = WindowsVault;

#[cfg(windows)]
impl CredentialVault for WindowsVault {
    fn put(&mut self, reference: &str, secret: Secret) -> Result<(), VaultError> {
        use windows_sys::Win32::Security::Credentials::*;
        let mut name: Vec<u16> = target(reference)?.encode_utf16().chain(Some(0)).collect();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            CredentialBlobSize: secret.expose().len() as u32,
            CredentialBlob: secret.expose().as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..unsafe { std::mem::zeroed() }
        };
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            return Err(VaultError::Unavailable);
        }
        Ok(())
    }
    fn get(&self, reference: &str) -> Result<Secret, VaultError> {
        use windows_sys::Win32::Security::Credentials::*;
        let name: Vec<u16> = target(reference)?.encode_utf16().chain(Some(0)).collect();
        let mut credential = std::ptr::null_mut();
        if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
            return Err(VaultError::Missing);
        }
        if credential.is_null() {
            return Err(VaultError::Unavailable);
        }
        let value = unsafe { &*credential };
        let result = if value.CredentialBlobSize == 0
            || value.CredentialBlobSize > 4096
            || value.CredentialBlob.is_null()
        {
            Err(VaultError::Unavailable)
        } else {
            Secret::new(
                unsafe {
                    std::slice::from_raw_parts(
                        value.CredentialBlob,
                        value.CredentialBlobSize as usize,
                    )
                }
                .to_vec(),
            )
        };
        unsafe { CredFree(credential.cast()) };
        result
    }
    fn remove(&mut self, reference: &str) -> Result<(), VaultError> {
        use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
        use windows_sys::Win32::Security::Credentials::*;
        let name: Vec<u16> = target(reference)?.encode_utf16().chain(Some(0)).collect();
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
            && unsafe { GetLastError() } != ERROR_NOT_FOUND
        {
            return Err(VaultError::Unavailable);
        }
        Ok(())
    }
}
#[cfg(not(windows))]
impl CredentialVault for WindowsVault {
    fn put(&mut self, reference: &str, _secret: Secret) -> Result<(), VaultError> {
        target(reference)?;
        Err(VaultError::UnsupportedPlatform)
    }
    fn get(&self, reference: &str) -> Result<Secret, VaultError> {
        target(reference)?;
        Err(VaultError::UnsupportedPlatform)
    }
    fn remove(&mut self, reference: &str) -> Result<(), VaultError> {
        target(reference)?;
        Err(VaultError::UnsupportedPlatform)
    }
}
/// Explicit developer choice; never created in response to an OS vault error.
#[derive(Default)]
pub struct InMemoryDeveloperVault {
    entries: HashMap<String, Secret>,
}
impl CredentialVault for InMemoryDeveloperVault {
    fn put(&mut self, reference: &str, secret: Secret) -> Result<(), VaultError> {
        self.entries.insert(target(reference)?, secret);
        Ok(())
    }
    fn get(&self, reference: &str) -> Result<Secret, VaultError> {
        let secret = self
            .entries
            .get(&target(reference)?)
            .ok_or(VaultError::Missing)?;
        Secret::new(secret.expose().to_vec())
    }
    fn remove(&mut self, reference: &str) -> Result<(), VaultError> {
        self.entries.remove(&target(reference)?);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credential_references_accept_byok_namespaces_without_changing_targets() {
        for reference in [
            "byok.openai",
            "byok.custom.provider_1",
            "managed-development",
        ] {
            assert_eq!(
                target(reference).unwrap(),
                format!("ShtabiumBridge/{reference}")
            );
        }
        for reference in [
            "",
            "../escape",
            "byok/provider",
            "byok\\provider",
            "byok.\0key",
            "byok. key",
            "byok.ключ",
        ] {
            assert_eq!(target(reference), Err(VaultError::InvalidReference));
        }
        assert!(target(&"a".repeat(128)).is_ok());
        assert_eq!(target(&"a".repeat(129)), Err(VaultError::InvalidReference));
    }

    fn credential_lifecycle(vault: &mut impl CredentialVault, reference: &str) {
        vault
            .put(reference, Secret::new(b"synthetic-key".to_vec()).unwrap())
            .unwrap();
        assert_eq!(vault.get(reference).unwrap().expose(), b"synthetic-key");
        vault
            .put(
                reference,
                Secret::new(b"synthetic-replacement".to_vec()).unwrap(),
            )
            .unwrap();
        assert_eq!(
            vault.get(reference).unwrap().expose(),
            b"synthetic-replacement"
        );
        vault.remove(reference).unwrap();
        assert!(matches!(vault.get(reference), Err(VaultError::Missing)));
        vault.remove(reference).unwrap();
    }

    #[test]
    fn byok_credential_can_be_saved_replaced_read_and_removed() {
        credential_lifecycle(&mut InMemoryDeveloperVault::default(), "byok.openai");
    }

    #[cfg(windows)]
    #[test]
    fn windows_byok_credential_lifecycle() {
        // Use a unique synthetic entry; never read or overwrite a customer's key.
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = WindowsVault.remove(&self.0);
            }
        }
        let reference = Cleanup(format!(
            "byok.vault-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        credential_lifecycle(&mut WindowsVault, &reference.0);
    }

    #[test]
    fn explicit_session_vault_never_creates_a_file() {
        let mut vault = InMemoryDeveloperVault::default();
        vault
            .put("dev-key", Secret::new(b"synthetic-key".to_vec()).unwrap())
            .unwrap();
        assert_eq!(vault.get("dev-key").unwrap().expose(), b"synthetic-key");
        vault.remove("dev-key").unwrap();
        assert!(matches!(vault.get("dev-key"), Err(VaultError::Missing)));
        assert_eq!(target("../escape"), Err(VaultError::InvalidReference));
    }
    #[cfg(not(windows))]
    #[test]
    fn unsupported_vault_fails_without_fallback() {
        let mut vault = WindowsVault;
        assert_eq!(
            vault.put("key", Secret::new(b"synthetic-key".to_vec()).unwrap()),
            Err(VaultError::UnsupportedPlatform)
        );
    }
}

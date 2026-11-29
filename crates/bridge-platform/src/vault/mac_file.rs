use super::{CredentialVault, Secret, VaultError, target};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use zeroize::Zeroize;

const MAGIC: &[u8; 4] = b"SBV1";
const KEY_FILE: &str = "vault.key";

/// User-owned, encrypted file storage. The key is also user-owned on disk;
/// this avoids Keychain prompts but does not protect against the same login.
pub struct MacFileVault {
    directory: Option<PathBuf>,
}

impl Default for MacFileVault {
    fn default() -> Self {
        Self {
            directory: std::env::var_os("HOME").map(|home| {
                PathBuf::from(home).join("Library/Application Support/ShtabiumBridge/vault-v1")
            }),
        }
    }
}

impl MacFileVault {
    #[cfg(test)]
    fn at(directory: PathBuf) -> Self {
        Self {
            directory: Some(directory),
        }
    }

    fn directory(&self) -> Result<&Path, VaultError> {
        self.directory.as_deref().ok_or(VaultError::Unavailable)
    }

    fn checked_directory(&self, create: bool) -> Result<&Path, VaultError> {
        let directory = self.directory()?;
        if create {
            let parent = directory.parent().ok_or(VaultError::Unavailable)?;
            // The application directory already exists in normal operation.
            // Creating it with mode 0700 also covers a first sign-in.
            if !parent.exists() {
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder
                    .create(parent)
                    .map_err(|_| VaultError::Unavailable)?;
            }
            private_directory(parent)?;
            if !directory.exists() {
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder
                    .create(directory)
                    .map_err(|_| VaultError::Unavailable)?;
            }
        }
        private_directory(directory)?;
        Ok(directory)
    }

    fn key(&self, create: bool) -> Result<[u8; 32], VaultError> {
        let directory = self.checked_directory(create)?;
        let path = directory.join(KEY_FILE);
        if create && !path.exists() {
            if fs::read_dir(directory)
                .map_err(|_| VaultError::Unavailable)?
                .any(|entry| {
                    entry.is_ok_and(|item| item.file_name().to_string_lossy().starts_with("ref-"))
                })
            {
                return Err(VaultError::Unavailable);
            }
            let mut key = [0u8; 32];
            getrandom::fill(&mut key).map_err(|_| VaultError::Unavailable)?;
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(mut file) => {
                    let result = file.write_all(&key).and_then(|_| file.sync_all());
                    key.zeroize();
                    result.map_err(|_| VaultError::Unavailable)?;
                    File::open(directory)
                        .and_then(|file| file.sync_all())
                        .map_err(|_| VaultError::Unavailable)?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => key.zeroize(),
                Err(_) => return Err(VaultError::Unavailable),
            }
        }
        let mut file = open_private_file(&path)?;
        let mut key = [0u8; 32];
        file.read_exact(&mut key)
            .map_err(|_| VaultError::Unavailable)?;
        let mut extra = [0u8; 1];
        if file.read(&mut extra).map_err(|_| VaultError::Unavailable)? != 0 {
            key.zeroize();
            return Err(VaultError::Unavailable);
        }
        Ok(key)
    }

    fn entry(&self, reference: &str) -> Result<PathBuf, VaultError> {
        target(reference)?;
        Ok(self.directory()?.join(format!("ref-{reference}")))
    }
}

fn private_directory(path: &Path) -> Result<(), VaultError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            VaultError::Missing
        } else {
            VaultError::Unavailable
        }
    })?;
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err(VaultError::Unavailable);
    }
    Ok(())
}

fn open_private_file(path: &Path) -> Result<File, VaultError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                VaultError::Missing
            } else {
                VaultError::Unavailable
            }
        })?;
    let metadata = file.metadata().map_err(|_| VaultError::Unavailable)?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
        || metadata.nlink() != 1
    {
        return Err(VaultError::Unavailable);
    }
    Ok(file)
}

fn cipher(mut raw_key: [u8; 32]) -> Result<LessSafeKey, VaultError> {
    let key = UnboundKey::new(&AES_256_GCM, &raw_key).map_err(|_| VaultError::Unavailable)?;
    raw_key.zeroize();
    Ok(LessSafeKey::new(key))
}

impl CredentialVault for MacFileVault {
    fn put(&mut self, reference: &str, secret: Secret) -> Result<(), VaultError> {
        let path = self.entry(reference)?;
        let directory = self.checked_directory(true)?;
        let key = cipher(self.key(true)?)?;
        let mut nonce = [0u8; 12];
        getrandom::fill(&mut nonce).map_err(|_| VaultError::Unavailable)?;
        let mut ciphertext = secret.expose().to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(target(reference)?.as_bytes()),
            &mut ciphertext,
        )
        .map_err(|_| VaultError::Unavailable)?;
        let mut record = Vec::with_capacity(16 + ciphertext.len());
        record.extend_from_slice(MAGIC);
        record.extend_from_slice(&nonce);
        record.extend_from_slice(&ciphertext);
        ciphertext.zeroize();
        let mut suffix = [0u8; 8];
        getrandom::fill(&mut suffix).map_err(|_| VaultError::Unavailable)?;
        let temporary = directory.join(format!(".vault-{:016x}.tmp", u64::from_be_bytes(suffix)));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(|_| VaultError::Unavailable)?;
        let result = file.write_all(&record).and_then(|_| file.sync_all());
        record.zeroize();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
            return Err(VaultError::Unavailable);
        }
        if path.exists() {
            open_private_file(&path)?;
        }
        fs::rename(&temporary, &path).map_err(|_| VaultError::Unavailable)?;
        File::open(directory)
            .and_then(|file| file.sync_all())
            .map_err(|_| VaultError::Unavailable)
    }

    fn get(&self, reference: &str) -> Result<Secret, VaultError> {
        let path = self.entry(reference)?;
        self.checked_directory(false)?;
        let file = open_private_file(&path)?;
        let mut record = Vec::new();
        file.take(8193)
            .read_to_end(&mut record)
            .map_err(|_| VaultError::Unavailable)?;
        if record.len() < 33 || record.len() > 8192 || &record[..4] != MAGIC {
            return Err(VaultError::Unavailable);
        }
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&record[4..16]);
        let key = cipher(self.key(false)?)?;
        let plaintext = key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(target(reference)?.as_bytes()),
                &mut record[16..],
            )
            .map_err(|_| VaultError::Unavailable)?;
        let secret = Secret::new(plaintext.to_vec())?;
        record.zeroize();
        Ok(secret)
    }

    fn remove(&mut self, reference: &str) -> Result<(), VaultError> {
        let path = self.entry(reference)?;
        match self.checked_directory(false) {
            Err(VaultError::Missing) => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        match open_private_file(&path) {
            Err(VaultError::Missing) => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        fs::remove_file(&path).map_err(|_| VaultError::Unavailable)?;
        File::open(self.directory()?)
            .and_then(|file| file.sync_all())
            .map_err(|_| VaultError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn encrypted_roundtrip_and_tamper_rejection() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let directory = root.path().join("vault");
        let mut vault = MacFileVault::at(directory.clone());
        assert!(matches!(vault.get("session"), Err(VaultError::Missing)));
        vault
            .put("session", Secret::new(b"session-secret".to_vec()).unwrap())
            .unwrap();
        let raw = fs::read(directory.join("ref-session")).unwrap();
        assert!(!raw.windows(14).any(|window| window == b"session-secret"));
        assert_eq!(
            MacFileVault::at(directory.clone())
                .get("session")
                .unwrap()
                .expose(),
            b"session-secret"
        );
        fs::write(directory.join("ref-session"), b"corrupted").unwrap();
        assert!(matches!(vault.get("session"), Err(VaultError::Unavailable)));
        vault.remove("session").unwrap();
        assert!(matches!(vault.get("session"), Err(VaultError::Missing)));
    }

    #[test]
    fn refuses_loose_permissions_symlinks_and_missing_key() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let directory = root.path().join("vault");
        let mut vault = MacFileVault::at(directory.clone());
        vault
            .put("session", Secret::new(b"first".to_vec()).unwrap())
            .unwrap();
        let first = fs::read(directory.join("ref-session")).unwrap();
        vault
            .put("session", Secret::new(b"second".to_vec()).unwrap())
            .unwrap();
        assert_ne!(first, fs::read(directory.join("ref-session")).unwrap());
        assert_eq!(vault.get("session").unwrap().expose(), b"second");
        fs::remove_file(directory.join(KEY_FILE)).unwrap();
        assert!(matches!(vault.get("session"), Err(VaultError::Missing)));
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(vault.get("session"), Err(VaultError::Unavailable)));
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&directory, &link).unwrap();
        assert!(matches!(
            MacFileVault::at(link).get("session"),
            Err(VaultError::Unavailable)
        ));
    }
}

//! Protected outgoing support drafts, separate from snapshots and operation journals.
use bridge_core::support::{SupportAction, SupportRequest};
use bridge_storage::securefs;
use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 131072;
pub(crate) struct Outbox {
    directory: PathBuf,
}
pub(crate) fn retire_legacy(base: &Path) -> Result<(), String> {
    match fs::remove_dir_all(base.join("support-outbox")) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Legacy support drafts could not be removed".into()),
    }
}

impl Outbox {
    pub(crate) fn open(
        base: &Path,
        service: &str,
        request: &SupportRequest,
    ) -> Result<Self, String> {
        let scope = serde_json::to_vec(&(
            service,
            &request.customer_id,
            &request.context.installation_id,
            &request.context.host_id,
        ))
        .map_err(|_| "Support outbox unavailable")?;
        let directory = base
            .join("support-widget-outbox")
            .join(securefs::hash(&scope));
        securefs::protected_dir(&directory).map_err(|_| "Support outbox unavailable")?;
        Ok(Self { directory })
    }
    fn path(&self, key: &str) -> Result<PathBuf, String> {
        if !(22..=128).contains(&key.len())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err("Invalid support outbox identity".into());
        }
        Ok(self
            .directory
            .join(format!("{}.json", securefs::hash(key.as_bytes()))))
    }
    pub(crate) fn load(&self, key: &str) -> Result<Option<SupportRequest>, String> {
        let path = self.path(key)?;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("Support draft unavailable".into()),
        };
        if !metadata.file_type().is_file() || metadata.len() > MAX_BYTES {
            return Err("Invalid support draft".into());
        }
        securefs::protect(&path).map_err(|_| "Support draft unavailable")?;
        let request: SupportRequest =
            serde_json::from_slice(&fs::read(path).map_err(|_| "Support draft unavailable")?)
                .map_err(|_| "Invalid support draft")?;
        bridge_core::support::validate_request(&request, &request.context)?;
        if request.request_id != key || !matches!(request.action, SupportAction::Send { .. }) {
            return Err("Support draft identity changed".into());
        }
        Ok(Some(request))
    }
    pub(crate) fn save(&self, request: &SupportRequest) -> Result<(), String> {
        if let Some(previous) = self.load(&request.request_id)? {
            if previous.customer_id != request.customer_id
                || serde_json::to_value(previous.action).ok()
                    != serde_json::to_value(&request.action).ok()
            {
                return Err("Support draft identity changed".into());
            }
            return Ok(());
        }
        if fs::read_dir(&self.directory)
            .map_err(|_| "Support outbox unavailable")?
            .count()
            >= 128
        {
            return Err("Support outbox is full".into());
        }
        let bytes = serde_json::to_vec(request).map_err(|_| "Support draft unavailable")?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("Support draft is too large".into());
        }
        let target = self.path(&request.request_id)?;
        let temporary = self.directory.join(format!(
            "{}.pending",
            securefs::hash(
                &getrandom::u64()
                    .map_err(|_| "Support outbox unavailable")?
                    .to_le_bytes()
            )
        ));
        securefs::create_protected(&temporary, &bytes).map_err(|_| "Support draft unavailable")?;
        // Immutable operation identity: another concurrent writer cannot replace it.
        match fs::hard_link(&temporary, &target) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                fs::remove_file(&temporary).map_err(|_| "Support draft unavailable")?;
                return self.save(request);
            }
            Err(_) => {
                let _ = fs::remove_file(&temporary);
                return Err("Support draft unavailable".into());
            }
        }
        fs::remove_file(temporary).map_err(|_| "Support draft unavailable")?;
        Ok(())
    }
    pub(crate) fn remove(&self, key: &str) -> Result<(), String> {
        match fs::remove_file(self.path(key)?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("Support draft removal unavailable".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_content_survives_restart_with_identity_and_account_isolation() {
        let root = tempfile::tempdir().unwrap();
        let request = SupportRequest {
            api_version: 1,
            context: crate::control::Control::open(root.path().join("control"), false)
                .unwrap()
                .snapshot
                .context,
            customer_id: "customer-a".into(),
            request_id: "support-send-11111111-1111-4111-8111-111111111111".into(),
            action: SupportAction::Send {
                ticket_id: None,
                text: "private outgoing body".into(),
                attachment_ids: vec![],
            },
        };
        let outbox = Outbox::open(root.path(), "service-a", &request).unwrap();
        outbox.save(&request).unwrap();
        outbox.save(&request).unwrap();
        drop(outbox);
        let outbox = Outbox::open(root.path(), "service-a", &request).unwrap();
        assert!(outbox.load(&request.request_id).unwrap().is_some());
        let mut changed = request.clone();
        changed.action = SupportAction::Send {
            ticket_id: None,
            text: "different".into(),
            attachment_ids: vec![],
        };
        assert!(outbox.save(&changed).is_err());
        assert!(
            Outbox::open(root.path(), "service-b", &request)
                .unwrap()
                .load(&request.request_id)
                .unwrap()
                .is_none()
        );
        changed.customer_id = "customer-b".into();
        assert!(
            Outbox::open(root.path(), "service-a", &changed)
                .unwrap()
                .load(&request.request_id)
                .unwrap()
                .is_none()
        );
        outbox.remove(&request.request_id).unwrap();
        assert!(outbox.load(&request.request_id).unwrap().is_none());
    }
}

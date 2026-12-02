//! Retain saved endpoints; recover collisions only before a fresh Desktop session.
use bridge_storage::securefs;
use std::{io, net::TcpListener, path::Path};

pub(crate) fn bind(base: &Path) -> Result<TcpListener, String> {
    bind_with_relocation(base, || {
        let installations = bridge_platform::discover()?;
        if installations.len() != 1 {
            return Err("Desktop identity could not be confirmed".into());
        }
        Ok(bridge_platform::existing_listeners(&installations[0])?.is_empty())
    })
}

fn bind_with_relocation(
    base: &Path,
    relocation_safe: impl FnOnce() -> Result<bool, String>,
) -> Result<TcpListener, String> {
    let path = base.join("gateway-port");
    let port = match std::fs::read_to_string(&path) {
        Ok(value) => Some(
            value
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|p| *p >= 1024)
                .ok_or("Saved gateway port is invalid")?,
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return Err("Saved gateway port unavailable".into()),
    };
    if let Some(port) = port {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => return Ok(listener),
            Err(error) => {
                let detail = format!(
                    "Bridge local port {port} is unavailable (OS {:?}, {:?})",
                    error.raw_os_error(),
                    error.kind()
                );
                if !matches!(
                    error.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
                ) {
                    return Err(detail);
                }
                if relocation_safe() != Ok(true) {
                    return Err(format!(
                        "{detail}. Save your work and close Codex before trying again so Bridge can safely choose a new port. No Desktop process was closed."
                    ));
                }
            }
        }
    }
    // Avoid Windows' default ephemeral client range (49152..65535), which
    // allowed an unrelated outbound connection to take the old saved port.
    for _ in 0..32 {
        let mut bytes = [0; 2];
        getrandom::fill(&mut bytes).map_err(|_| "Gateway port selection unavailable")?;
        let candidate = 18000 + u16::from_le_bytes(bytes) % 28000;
        let listener = match TcpListener::bind(("127.0.0.1", candidate)) {
            Ok(listener) => listener,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
                ) =>
            {
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "Bridge local gateway could not bind (OS {:?}, {:?})",
                    error.raw_os_error(),
                    error.kind()
                ));
            }
        };
        let pending = base.join("gateway-port.pending");
        if pending.exists() {
            std::fs::remove_file(&pending).map_err(|_| "Gateway port recovery unavailable")?;
        }
        securefs::create_protected(&pending, candidate.to_string().as_bytes())
            .and_then(|()| securefs::replace(&pending, &path))
            .map_err(|_| "Gateway port persistence failed")?;
        return Ok(listener);
    }
    Err("No available Bridge local gateway port found; try again after checking local network restrictions".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupied_saved_port_recovers_and_reopens_the_persisted_endpoint() {
        let root = tempfile::tempdir().unwrap();
        let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let old = occupied.local_addr().unwrap().port();
        std::fs::write(root.path().join("gateway-port"), old.to_string()).unwrap();
        let listener = bind_with_relocation(root.path(), || Ok(true)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_ne!(port, old);
        assert!((18000..46000).contains(&port));
        assert_eq!(
            std::fs::read_to_string(root.path().join("gateway-port")).unwrap(),
            port.to_string()
        );
        drop(listener);
        let reopened = bind_with_relocation(root.path(), || {
            panic!("a free saved port needs no relocation")
        })
        .unwrap();
        assert_eq!(reopened.local_addr().unwrap().port(), port);
    }

    #[test]
    fn active_or_unverified_desktop_preserves_the_busy_endpoint() {
        let root = tempfile::tempdir().unwrap();
        let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = occupied.local_addr().unwrap().port().to_string();
        let path = root.path().join("gateway-port");
        std::fs::write(&path, &port).unwrap();
        for safe in [Ok(false), Err("unknown".into())] {
            let error = bind_with_relocation(root.path(), || safe).unwrap_err();
            assert!(error.contains(&port));
            assert!(error.contains("close Codex"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), port);
        }
    }

    #[test]
    fn fresh_port_avoids_ephemeral_range_and_invalid_state_is_preserved() {
        let root = tempfile::tempdir().unwrap();
        let listener = bind_with_relocation(root.path(), || panic!("no saved endpoint")).unwrap();
        assert!((18000..46000).contains(&listener.local_addr().unwrap().port()));
        std::fs::write(root.path().join("gateway-port"), "invalid").unwrap();
        assert_eq!(
            bind_with_relocation(root.path(), || Ok(true)).unwrap_err(),
            "Saved gateway port is invalid"
        );
        assert_eq!(
            std::fs::read_to_string(root.path().join("gateway-port")).unwrap(),
            "invalid"
        );
    }
}

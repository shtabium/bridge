use bridge_helper::payment_return::{Link, PaymentLink, Receipt};
use std::{path::Path, sync::Mutex};

#[derive(Default)]
pub struct Navigation(Mutex<State>);

#[derive(Default)]
struct State {
    pending: Option<Link>,
    active: Option<(PaymentLink, Option<Receipt>)>,
    revision: u32,
}

pub struct Opened {
    pub kind: &'static str,
    pub revision: u32,
}

impl Navigation {
    pub fn queue(&self, base: &Path, link: Link) -> bool {
        if let Ok(mut state) = self.0.lock() {
            if let Link::Payment(payment) = &link
                && (state
                    .active
                    .as_ref()
                    .is_some_and(|(active, _)| active == payment)
                    || payment.receipt(base).is_none())
            {
                return false;
            }
            state.pending = Some(link);
            return true;
        }
        false
    }

    pub fn take(&self) -> Option<Opened> {
        let mut state = self.0.lock().ok()?;
        let kind = match state.pending.take()? {
            Link::Account => {
                state.active = None;
                "account"
            }
            Link::Payment(link) => {
                state.active = Some((link, None));
                "payment"
            }
        };
        state.revision = state.revision.wrapping_add(1);
        Some(Opened {
            kind,
            revision: state.revision,
        })
    }

    pub fn close(&self, revision: u32) {
        if let Ok(mut state) = self.0.lock()
            && state.revision == revision
        {
            state.active = None;
        }
    }

    pub async fn payment_state(&self, base: &Path, revision: u32) -> Result<String, String> {
        let (link, confirmed) = self
            .0
            .lock()
            .ok()
            .filter(|state| state.revision == revision)
            .and_then(|state| state.active.clone())
            .ok_or("No active payment return")?;
        let receipt = confirmed
            .or_else(|| link.receipt(base))
            .ok_or("Payment return expired")?;
        let status = bridge_helper::account::payment_return_state(base, &receipt).await?;
        let mut state = self.0.lock().map_err(|_| "Payment return unavailable")?;
        if state.revision != revision {
            return Err("Payment return changed".into());
        }
        let (active, current) = state.active.as_mut().ok_or("Payment return closed")?;
        if current.is_none() {
            active.consume(base)?;
            *current = Some(receipt);
        }
        Ok(status)
    }
}

#[cfg(windows)]
pub mod relay {
    use super::*;
    use bridge_storage::securefs;
    use std::{
        fs,
        io::Read,
        path::PathBuf,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    fn slot(base: &Path, pid: u32, created: u64) -> PathBuf {
        base.join(format!("launcher-link-{pid}-{created}"))
    }

    /// The caller first verifies the actual live owner and its build identity.
    pub fn forward(base: &Path, pid: u32, created: u64, link: &Link) -> Result<(), String> {
        securefs::protected_dir(base).map_err(|_| "Launcher storage unavailable")?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "Launcher clock unavailable")?
            .as_nanos();
        let temp = base.join(format!(
            "launcher-link-{}-{stamp}.pending",
            std::process::id()
        ));
        securefs::create_protected(&temp, link.encode().as_bytes())
            .map_err(|_| "Cannot prepare launcher link")?;
        securefs::replace(&temp, &slot(base, pid, created)).map_err(|_| {
            let _ = fs::remove_file(temp);
            "Cannot deliver launcher link".into()
        })
    }

    pub fn take(base: &Path, pid: u32, created: u64) -> Option<Link> {
        let slot = slot(base, pid, created);
        let read = slot.with_extension("read");
        fs::rename(slot, &read).ok()?;
        let result = (|| {
            let file = fs::File::open(&read).ok()?;
            if file.metadata().ok()?.modified().ok()?.elapsed().ok()? > Duration::from_secs(30) {
                return None;
            }
            let mut text = String::new();
            file.take(192).read_to_string(&mut text).ok()?;
            Link::parse(&text)
        })();
        let _ = fs::remove_file(read);
        result
    }
}

//! Navigation receipt for a browser checkout started on this installation.
use bridge_services::support::{open_checkout_browser, with_pay_return};
use bridge_storage::securefs;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const ACCOUNT: &str = "shtabium://open/account";
const PAYMENT: &str = "shtabium://payment/return/";

#[derive(Clone, PartialEq, Eq)]
pub enum Link {
    Account,
    Payment(PaymentLink),
}

#[derive(Clone, PartialEq, Eq)]
pub struct PaymentLink {
    order: String,
    state: String,
}

fn lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                lower_hex(byte)
            }
        })
}

impl Link {
    pub fn parse(raw: &str) -> Option<Self> {
        if raw == ACCOUNT {
            return Some(Self::Account);
        }
        let (order, state) = raw.strip_prefix(PAYMENT)?.split_once('/')?;
        (uuid(order) && state.len() == 32 && state.bytes().all(lower_hex)).then(|| {
            Self::Payment(PaymentLink {
                order: order.into(),
                state: state.into(),
            })
        })
    }

    pub fn encode(&self) -> String {
        match self {
            Self::Account => ACCOUNT.into(),
            Self::Payment(link) => format!("{PAYMENT}{}/{}", link.order, link.state),
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Receipt {
    order: String,
    attempt: String,
    scope: String,
    customer: String,
    issued: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn fresh(issued: u64, now: u64) -> bool {
    now.checked_sub(issued)
        .is_some_and(|age| age <= TTL.as_secs())
}

impl Receipt {
    pub fn owns(&self, identity: &(String, String)) -> bool {
        self.scope == identity.0 && self.customer == identity.1 && fresh(self.issued, now())
    }

    pub fn order(&self) -> &str {
        &self.order
    }
    pub fn attempt(&self) -> &str {
        &self.attempt
    }
}

impl PaymentLink {
    fn file(&self, base: &Path) -> PathBuf {
        base.join("payment-returns")
            .join(securefs::hash(self.state.as_bytes()))
    }

    pub fn receipt(&self, base: &Path) -> Option<Receipt> {
        let path = self.file(base);
        if fs::metadata(&path).ok()?.len() > 4096 {
            return None;
        }
        let receipt: Receipt = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        (receipt.order == self.order && uuid(&receipt.attempt) && fresh(receipt.issued, now()))
            .then_some(receipt)
    }

    /// Remove only after an authenticated read succeeds. A failed read can be retried.
    pub fn consume(&self, base: &Path) -> Result<(), String> {
        fs::remove_file(self.file(base)).map_err(|_| "Payment return was already used".into())
    }
}

pub(crate) fn open(
    base: &Path,
    scope: &str,
    customer: &str,
    order: &str,
    attempt: &str,
    url: &str,
) -> Result<(), String> {
    if !uuid(order) || !uuid(attempt) || with_pay_return(url, "").is_none() {
        return open_checkout_browser(url);
    }

    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| "Checkout return identity unavailable")?;
    let state = nonce.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let link = PaymentLink {
        order: order.into(),
        state,
    };
    let url = with_pay_return(
        url,
        &format!("shtabium-return=desktop.{attempt}.{order}.{}", link.state),
    )
    .ok_or("Invalid Pay URL")?;
    let path = link.file(base);
    let directory = path.parent().ok_or("Checkout return storage unavailable")?;
    securefs::protected_dir(directory).map_err(|_| "Checkout return storage unavailable")?;
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            if entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age > TTL)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    let receipt = Receipt {
        order: order.into(),
        attempt: attempt.into(),
        scope: scope.into(),
        customer: customer.into(),
        issued: now(),
    };
    let bytes = serde_json::to_vec(&receipt).map_err(|_| "Checkout return unavailable")?;
    securefs::create_protected(&path, &bytes).map_err(|_| "Checkout return storage unavailable")?;
    open_checkout_browser(&url).inspect_err(|_| {
        let _ = fs::remove_file(path);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER: &str = "123e4567-e89b-12d3-a456-426614174000";
    const ATTEMPT: &str = "123e4567-e89b-12d3-a456-426614174001";
    const STATE: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn admits_only_exact_navigation_routes() {
        let payment = format!("{PAYMENT}{ORDER}/{STATE}");
        for link in [ACCOUNT, &payment] {
            assert_eq!(Link::parse(link).unwrap().encode(), link);
        }
        for suffix in ["?token=no", "#extra", "/", "%20", " ", "\\"] {
            assert!(Link::parse(&format!("{payment}{suffix}")).is_none());
        }
        assert!(Link::parse("shtabium://open:80/account").is_none());
        assert!(Link::parse("shtabium://userinfo@open/account").is_none());
    }

    #[test]
    fn receipt_is_scoped_and_one_shot() {
        let base = tempfile::tempdir().unwrap();
        let Some(Link::Payment(link)) = Link::parse(&format!("{PAYMENT}{ORDER}/{STATE}")) else {
            panic!("expected a payment return")
        };
        assert!(link.receipt(base.path()).is_none());
        let path = link.file(base.path());
        securefs::protected_dir(path.parent().unwrap()).unwrap();
        let mut receipt = Receipt {
            order: ORDER.into(),
            attempt: ATTEMPT.into(),
            scope: "scope".into(),
            customer: "owner".into(),
            issued: now().saturating_sub(TTL.as_secs() + 1),
        };
        securefs::create_protected(&path, &serde_json::to_vec(&receipt).unwrap()).unwrap();
        assert!(link.receipt(base.path()).is_none());
        fs::remove_file(&path).unwrap();
        receipt.issued = now();
        securefs::create_protected(&path, &serde_json::to_vec(&receipt).unwrap()).unwrap();
        assert!(
            link.receipt(base.path())
                .unwrap()
                .owns(&("scope".into(), "owner".into()))
        );
        assert!(!receipt.owns(&("scope".into(), "other".into())));
        assert!(!receipt.owns(&("other".into(), "owner".into())));
        let other = PaymentLink {
            order: ATTEMPT.into(),
            state: STATE.into(),
        };
        assert!(other.receipt(base.path()).is_none());
        assert!(link.consume(base.path()).is_ok());
        assert!(link.receipt(base.path()).is_none());
        assert!(link.consume(base.path()).is_err());
    }
}

//! Explicitly isolated commerce demonstrations. No endpoint assumptions, payments or entitlements.
use bridge_core::*;
use std::collections::HashMap;
#[derive(Default)]
pub struct CommercePreview {
    enabled: bool,
    account: Option<AccountState>,
    orders: HashMap<String, PaymentState>,
}
impl CommercePreview {
    pub fn isolated_development() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn account(&self) -> AccountState {
        self.account.clone().unwrap_or(AccountState::SignedOut)
    }
    pub fn balance(&self) -> Balance {
        Balance {
            amount: None,
            observed_at: None,
            stale: true,
            authority: if self.enabled {
                Authority::DevelopmentMock
            } else {
                Authority::DirectEstimate
            },
        }
    }
    pub fn auth_begin(&mut self) -> Result<AccountState, SafeError> {
        self.require_preview()?;
        self.account = Some(AccountState::Provisioning);
        Ok(self.account())
    }
    pub fn sign_out(&mut self) -> Result<(), SafeError> {
        self.require_preview()?;
        self.account = Some(AccountState::SignedOut);
        Ok(())
    }
    pub fn checkout(
        &mut self,
        operation: &OperationId,
        amount: &Money,
    ) -> Result<CheckoutId, SafeError> {
        self.require_preview()?;
        validate_money(amount).map_err(|_| unavailable())?;
        let id = format!("preview-{}", operation.0);
        self.orders
            .entry(id.clone())
            .or_insert(PaymentState::ReceivedCreditPending);
        Ok(CheckoutId(id))
    }
    pub fn order(&self, id: &CheckoutId) -> Result<PaymentState, SafeError> {
        self.require_preview()?;
        self.orders.get(&id.0).cloned().ok_or_else(unavailable)
    }
    fn require_preview(&self) -> Result<(), SafeError> {
        if self.enabled {
            Ok(())
        } else {
            Err(unavailable())
        }
    }
}
fn unavailable() -> SafeError {
    SafeError{code:ErrorCode::UpstreamUnavailable,message:"Hosted commerce is not configured. Development demonstrations cannot grant real access or credit.".into(),retryable:false,recovery:vec![Recovery::ReturnNative]}
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_pending_is_idempotent_and_never_credits() {
        let mut c = CommercePreview::isolated_development();
        let id = OperationId("one".into());
        let amount = Money {
            decimal: "100.00".into(),
            currency: "RUB".into(),
            scale: 2,
            rounding: Rounding::HalfEven,
        };
        let first = c.checkout(&id, &amount).unwrap();
        assert_eq!(first, c.checkout(&id, &amount).unwrap());
        assert_eq!(
            c.order(&first).unwrap(),
            PaymentState::ReceivedCreditPending
        );
        assert!(c.balance().amount.is_none());
        assert_eq!(c.account(), AccountState::SignedOut);
        assert!(CommercePreview::default().checkout(&id, &amount).is_err());
    }
}

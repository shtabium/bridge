//! Guarded official Desktop UI transport. Engine mutations require separate verification.
pub mod adapter;
pub mod capability;
pub mod cdp;
pub mod config;
pub mod draft;
pub mod engine;
pub mod history;
pub mod reconciliation;

pub mod bundle;

mod support_dispatch;

use bridge_core::Capabilities;
use ring::signature::{self, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Names the route operations independently of a Desktop build or bundle
/// symbol. The graph is generation scoped and disposable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    ReadRoute,
    ReadNativeModel,
    ReadThreadMetadata,
    FindVisibleComposer,
    PrepareFreshComposer,
    ArmFreshComposer,
    InterceptNativeCreation,
    DisarmFreshComposer,
    ForkSavedConversation,
    NavigateSavedConversation,
    RestoreNativeControls,
    ReconcileCreation,
    ProtocolThreadOperations,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum CapabilityState {
    Unavailable { reason: String },
    Discovered,
    Verified,
}

/// Declarative compatibility data. The production verifier is supplied by
/// the signed Bridge update channel; this type deliberately carries no code
/// or renderer script and cannot select behavior by a Desktop version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityPlan {
    pub schema: u8,
    pub plan_id: String,
    pub runtime_fingerprint: String,
    pub required: Vec<Capability>,
    pub invalidation_events: Vec<String>,
    pub payload_digest: String,
    pub signature: String,
}

impl CapabilityPlan {
    /// Serialize exactly the declarative fields covered by the signature.
    /// `serde_json` preserves this struct field order, so the signed bytes do
    /// not depend on a renderer or a Desktop build.
    pub fn signing_bytes(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(&serde_json::json!({
            "schema": self.schema,
            "plan_id": self.plan_id,
            "runtime_fingerprint": self.runtime_fingerprint,
            "required": self.required,
            "invalidation_events": self.invalidation_events,
            "payload_digest": self.payload_digest,
        }))
        .map_err(|_| "Capability plan encoding failed".to_string())
    }

    pub fn payload_digest_for_signing(&self) -> Result<String, String> {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema": self.schema,
            "plan_id": self.plan_id,
            "runtime_fingerprint": self.runtime_fingerprint,
            "required": self.required,
            "invalidation_events": self.invalidation_events,
        }))
        .map_err(|_| "Capability plan encoding failed".to_string())?;
        Ok(hex(&Sha256::digest(bytes)))
    }
}

/// Verifies authenticated, declarative capability plans. The verifier accepts
/// a public key from the signed Bridge update channel; it never loads code or
/// chooses a route from a Desktop version string.
#[derive(Debug, Clone)]
pub struct Ed25519CapabilityPlanVerifier {
    public_key: [u8; 32],
}

impl Ed25519CapabilityPlanVerifier {
    pub fn from_hex(public_key: &str) -> Result<Self, String> {
        let bytes = decode_hex(public_key, 32, "public key")?;
        let mut key = [0; 32];
        key.copy_from_slice(&bytes);
        Ok(Self { public_key: key })
    }

    pub fn from_bytes(public_key: [u8; 32]) -> Self {
        Self { public_key }
    }
}

impl CapabilityPlanVerifier for Ed25519CapabilityPlanVerifier {
    fn verify(&self, plan: &CapabilityPlan) -> Result<(), String> {
        if plan.schema != 1 || plan.plan_id.is_empty() || plan.plan_id.len() > 128 {
            return Err("Unsupported capability plan schema or identifier".into());
        }
        if plan.runtime_fingerprint.is_empty() || plan.runtime_fingerprint.len() > 512 {
            return Err("Invalid capability plan runtime fingerprint".into());
        }
        if plan.required.len() > 32 || plan.invalidation_events.len() > 32 {
            return Err("Capability plan exceeds bounded limits".into());
        }
        let expected_digest = plan.payload_digest_for_signing()?;
        if !constant_time_equal(expected_digest.as_bytes(), plan.payload_digest.as_bytes()) {
            return Err("Capability plan payload digest mismatch".into());
        }
        let signature = decode_hex(&plan.signature, 64, "signature")?;
        UnparsedPublicKey::new(&signature::ED25519, self.public_key)
            .verify(&plan.signing_bytes()?, &signature)
            .map_err(|_| "Capability plan signature verification failed".into())
    }
}

fn decode_hex(value: &str, expected_bytes: usize, label: &str) -> Result<Vec<u8>, String> {
    if value.len() != expected_bytes * 2 {
        return Err(format!("Invalid {label} length"));
    }
    let bytes = value.as_bytes();
    (0..expected_bytes)
        .map(|index| {
            let high = hex_nibble(bytes[index * 2])?;
            let low = hex_nibble(bytes[index * 2 + 1])?;
            Ok((high << 4) | low)
        })
        .collect()
}

fn hex_nibble(value: u8) -> Result<u8, String> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        b'A'..=b'F' => Ok(value - b'A' + 10),
        _ => Err("Capability plan contains non-hex data".into()),
    }
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0xf) as usize] as char);
    }
    output
}

fn constant_time_equal(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CapabilityGraph {
    pub schema: u8,
    pub renderer_generation: Option<String>,
    pub capabilities: Vec<(Capability, CapabilityState)>,
    pub route_state: String,
}

impl CapabilityGraph {
    pub fn from_diagnostic(value: &Value) -> Self {
        let schema = value["schema"].as_u64().unwrap_or(0);
        let route_state = value["route"]["state"]
            .as_str()
            .unwrap_or("unavailable")
            .to_owned();
        let mut graph = Self {
            schema: u8::try_from(schema).unwrap_or(0),
            renderer_generation: value["renderer_generation"].as_str().map(ToOwned::to_owned),
            route_state: route_state.clone(),
            ..Self::default()
        };
        let names = [
            ("read_route", Capability::ReadRoute),
            ("read_native_model", Capability::ReadNativeModel),
            ("read_thread_metadata", Capability::ReadThreadMetadata),
            ("find_visible_composer", Capability::FindVisibleComposer),
            ("prepare_fresh_composer", Capability::PrepareFreshComposer),
            ("arm_fresh_composer", Capability::ArmFreshComposer),
            (
                "intercept_native_creation",
                Capability::InterceptNativeCreation,
            ),
            ("fork_saved_conversation", Capability::ForkSavedConversation),
            (
                "navigate_saved_conversation",
                Capability::NavigateSavedConversation,
            ),
            ("restore_native_controls", Capability::RestoreNativeControls),
            ("disarm_fresh_composer", Capability::DisarmFreshComposer),
            ("reconcile_creation", Capability::ReconcileCreation),
            (
                "protocol_thread_operations",
                Capability::ProtocolThreadOperations,
            ),
        ];
        for (name, capability) in names {
            let raw = &value["capabilities"][name];
            let state = match raw.as_str() {
                Some("verified") => CapabilityState::Verified,
                Some("discovered") => CapabilityState::Discovered,
                _ if raw.as_bool() == Some(true) => CapabilityState::Discovered,
                _ => CapabilityState::Unavailable {
                    reason: value["capability_reasons"][name]
                        .as_str()
                        .or_else(|| value["route"]["reason"].as_str())
                        .unwrap_or("not discovered")
                        .to_owned(),
                },
            };
            graph.capabilities.push((capability, state));
        }
        graph
    }

    pub fn is_available(&self, capability: Capability) -> bool {
        self.capabilities.iter().any(|(candidate, state)| {
            *candidate == capability && !matches!(state, CapabilityState::Unavailable { .. })
        })
    }

    /// Checks runtime compatibility after a `CapabilityPlanVerifier` has
    /// authenticated the signed payload.
    pub fn accepts_plan(&self, plan: &CapabilityPlan, runtime_fingerprint: &str) -> bool {
        self.schema == 1
            && self.route_state != "unavailable"
            && plan.schema == 1
            && !plan.plan_id.is_empty()
            && !plan.signature.is_empty()
            && plan.runtime_fingerprint == runtime_fingerprint
            && plan
                .required
                .iter()
                .all(|capability| self.is_available(*capability))
    }
}

pub trait CapabilityPlanVerifier {
    fn verify(&self, plan: &CapabilityPlan) -> Result<(), String>;
}

/// Stable control-plane boundary. Implementations may use a protocol or a
/// scoped behavioral host boundary, but callers never select one by Desktop
/// version or private export name.
pub trait RouteCapabilityProvider {
    fn capability_graph(&self) -> &CapabilityGraph;
    fn route_capabilities(&self) -> Capabilities;
    fn probe_route_capabilities(&mut self) -> Result<Capabilities, String>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn plan() -> CapabilityPlan {
        let mut plan = CapabilityPlan {
            schema: 1,
            plan_id: "plan-test".into(),
            runtime_fingerprint: "runtime-test".into(),
            required: vec![Capability::FindVisibleComposer],
            invalidation_events: vec!["navigation".into()],
            payload_digest: String::new(),
            signature: String::new(),
        };
        plan.payload_digest = plan.payload_digest_for_signing().unwrap();
        plan
    }

    #[test]
    fn signed_plan_verifier_checks_digest_and_signature() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let key_pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let mut plan = plan();
        plan.signature = hex(key_pair.sign(&plan.signing_bytes().unwrap()).as_ref());
        let verifier = Ed25519CapabilityPlanVerifier::from_bytes(
            key_pair.public_key().as_ref().try_into().unwrap(),
        );
        verifier.verify(&plan).unwrap();

        plan.plan_id.push('x');
        assert!(verifier.verify(&plan).is_err());
    }

    #[test]
    fn malformed_key_and_signature_are_rejected() {
        assert!(Ed25519CapabilityPlanVerifier::from_hex("00").is_err());
        let verifier = Ed25519CapabilityPlanVerifier::from_bytes([0; 32]);
        let mut plan = plan();
        plan.signature = "00".repeat(64);
        assert!(verifier.verify(&plan).is_err());
    }

    #[test]
    fn diagnostic_states_keep_discovery_distinct_from_verification_and_require_schema() {
        let graph = CapabilityGraph::from_diagnostic(&serde_json::json!({
            "schema": 1,
            "renderer_generation": "renderer-7",
            "route": {"state": "discovered"},
            "capabilities": {
                "find_visible_composer": "verified",
                "arm_fresh_composer": "discovered",
                "fork_saved_conversation": false
            },
            "capability_reasons": {"fork_saved_conversation": "host RPC unavailable"}
        }));
        assert_eq!(graph.renderer_generation.as_deref(), Some("renderer-7"));
        assert_eq!(graph.route_state, "discovered");
        assert!(matches!(
            graph
                .capabilities
                .iter()
                .find(|(capability, _)| *capability == Capability::FindVisibleComposer)
                .unwrap()
                .1,
            CapabilityState::Verified
        ));
        assert!(matches!(
            graph
                .capabilities
                .iter()
                .find(|(capability, _)| *capability == Capability::ArmFreshComposer)
                .unwrap()
                .1,
            CapabilityState::Discovered
        ));
        assert!(matches!(
            &graph
                .capabilities
                .iter()
                .find(|(capability, _)| *capability == Capability::ForkSavedConversation)
                .unwrap()
                .1,
            CapabilityState::Unavailable { reason } if reason == "host RPC unavailable"
        ));
        assert!(!graph.accepts_plan(&plan(), "runtime-test"));

        let malformed = CapabilityGraph::from_diagnostic(&serde_json::json!({
            "route": {"state": "discovered"},
            "capabilities": {"find_visible_composer": true}
        }));
        assert_eq!(malformed.schema, 0);
        assert!(!malformed.accepts_plan(&plan(), "runtime-test"));
    }
}

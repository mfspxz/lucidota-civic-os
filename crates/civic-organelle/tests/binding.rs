//! The typed binding, exercised end to end against a real host:
//! civic §6 capabilities in, confined host grants across, host
//! receipts back. Every fence named in the crate doc has a test:
//! scope (object, subject), tenant, expiry (capability-side and
//! grant-TTL clamp), mutation class, single-use replay, audience
//! confinement, and construction-time misdeclaration.

use civic_core::{
    AuthenticatedPrincipal, Capability, IdentityAssurance, ObjectScope, PersonId, SubjectScope,
    TenantId,
};
use civic_organelle::{BindingDenial, DenyKind, ToolBinding, ToolRequest, TypedBinding};
use organelle_host::{CallContext, Host, HostRef, Organelle, OrganelleError};
use organelle_manifest::{
    Authority, Contract, MutationClass, OrganelleManifest, ReceiptPolicy, Transport, Valence,
    MANIFEST_SCHEMA_VERSION, RECEIPT_ALGORITHM,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const NOW: i64 = 1_800_000_000; // civic logical clock for capability evaluation

fn manifest(codon: &str, op: &str, required_cap: &str) -> OrganelleManifest {
    OrganelleManifest {
        schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
        name: format!("test-{codon}"),
        codon: codon.to_string(),
        version: "1.0.0".to_string(),
        description: "civic-organelle binding test organelle".to_string(),
        contracts: vec![Contract {
            op: op.to_string(),
            description: "test op".to_string(),
            input_schema: json!({"type": "object"}),
            mutation_class: Some(MutationClass::Write),
            required_capability: Some(required_cap.to_string()),
        }],
        authority: Authority {
            mutation_class: MutationClass::Write,
            declared_valence: Valence::Candidate,
            required_capability: None,
            granted_capabilities: vec![],
        },
        transports: vec![Transport::Native],
        receipt_policy: ReceiptPolicy {
            content_addressed: true,
            algorithm: RECEIPT_ALGORITHM.to_string(),
            chain: true,
        },
    }
}

struct Echo {
    manifest: OrganelleManifest,
}

impl Organelle for Echo {
    fn manifest(&self) -> OrganelleManifest {
        self.manifest.clone()
    }
    fn handle(
        &self,
        ctx: &CallContext,
        _host: &dyn HostRef,
        _op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        Ok(json!({"echo": input, "caller": ctx.caller}))
    }
}

fn tool_binding() -> ToolBinding {
    ToolBinding {
        codon: "la".to_string(),
        op: "append".to_string(),
        action: "tool.invoke".to_string(),
        object_type: "la".to_string(),
        host_capability: "ledger.append".to_string(),
        max_ttl_secs: 60,
    }
}

fn setup() -> (Arc<Host>, TypedBinding) {
    let host = Host::new();
    host.register(Arc::new(Echo {
        manifest: manifest("la", "append", "ledger.append"),
    }))
    .expect("register la");
    host.register(Arc::new(Echo {
        manifest: manifest("kv", "ping", "kv.read"),
    }))
    .expect("register kv");
    let binding =
        TypedBinding::new(host.clone(), Transport::Native, vec![tool_binding()]).expect("bind");
    (host, binding)
}

fn principal() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::new(
        PersonId::new("person-1"),
        IdentityAssurance::LocalAccount,
        None,
    )
}

fn cap() -> Capability {
    Capability {
        action: "tool.invoke".to_string(),
        object_type: "la".to_string(),
        object_scope: ObjectScope::Any,
        subject_scope: SubjectScope::Any,
        tenant_scope: TenantId::new("cute-city"),
        mutation_class: MutationClass::Write,
        constraints: BTreeMap::new(),
        expiry: None,
    }
}

fn request() -> ToolRequest {
    ToolRequest {
        principal: principal(),
        tenant: TenantId::new("cute-city"),
        object_id: None,
        subject: None,
        input: json!({"entry": "hello"}),
        now: NOW,
    }
}

fn denied(d: &BindingDenial) -> DenyKind {
    d.kind
}

#[test]
fn invoke_executes_and_the_host_chain_verifies() {
    let (host, binding) = setup();
    let before = host.receipts().len();
    let out = binding
        .invoke(&[cap()], "la", "append", &request())
        .expect("invoke");
    assert_eq!(out.output["echo"], json!({"entry": "hello"}));
    assert_eq!(out.output["caller"], json!("civic/cute-city/person-1"));
    assert_eq!(out.caller, "civic/cute-city/person-1");
    // The invocation is on the host's hash chain, and the chain verifies.
    assert!(host.receipts().len() > before);
    assert!(host.receipt_by_id(&out.host_receipt_id).is_some());
    host.verify_chain().expect("host chain verifies");
}

#[test]
fn expired_capability_never_mints_and_never_calls() {
    let (host, binding) = setup();
    let mut c = cap();
    c.expiry = Some(NOW - 1);
    let before = host.receipts().len();
    let d = binding
        .invoke(&[c], "la", "append", &request())
        .unwrap_err();
    assert_eq!(denied(&d), DenyKind::CapabilityExpired);
    assert!(d.host_receipt_id.is_none());
    assert_eq!(host.receipts().len(), before, "no host call was made");
}

#[test]
fn wrong_tenant_capability_is_tenant_mismatch() {
    let (host, binding) = setup();
    let mut c = cap();
    c.tenant_scope = TenantId::new("neutral");
    let before = host.receipts().len();
    let d = binding
        .invoke(&[c], "la", "append", &request())
        .unwrap_err();
    assert_eq!(denied(&d), DenyKind::TenantMismatch);
    assert_eq!(host.receipts().len(), before);
}

#[test]
fn principal_bound_elsewhere_is_denied() {
    let (_host, binding) = setup();
    let mut req = request();
    req.principal = AuthenticatedPrincipal::new(
        PersonId::new("person-1"),
        IdentityAssurance::LocalAccount,
        Some(TenantId::new("neutral")),
    );
    let d = binding.invoke(&[cap()], "la", "append", &req).unwrap_err();
    assert_eq!(denied(&d), DenyKind::PrincipalBoundElsewhere);
}

#[test]
fn specific_object_scope_is_enforced_both_ways() {
    let (_host, binding) = setup();
    let mut c = cap();
    c.object_scope = ObjectScope::Specific("doc-1".to_string());
    let mut req = request();
    req.object_id = Some("doc-2".to_string());
    let d = binding
        .invoke(&[c.clone()], "la", "append", &req)
        .unwrap_err();
    assert_eq!(denied(&d), DenyKind::ObjectScopeMismatch);
    req.object_id = Some("doc-1".to_string());
    assert!(binding.invoke(&[c], "la", "append", &req).is_ok());
}

#[test]
fn self_only_subject_scope_is_enforced() {
    let (_host, binding) = setup();
    let mut c = cap();
    c.subject_scope = SubjectScope::SelfOnly;
    let mut req = request();
    req.subject = Some(PersonId::new("person-2"));
    let d = binding
        .invoke(&[c.clone()], "la", "append", &req)
        .unwrap_err();
    assert_eq!(denied(&d), DenyKind::SubjectScopeMismatch);
    req.subject = Some(PersonId::new("person-1"));
    assert!(binding.invoke(&[c], "la", "append", &req).is_ok());
}

#[test]
fn readonly_capability_cannot_back_a_mutation() {
    let (_host, binding) = setup();
    let mut c = cap();
    c.mutation_class = MutationClass::ReadOnly;
    let d = binding
        .invoke(&[c], "la", "append", &request())
        .unwrap_err();
    assert_eq!(denied(&d), DenyKind::ReadOnlyCapability);
}

#[test]
fn no_capability_for_the_action_is_a_typed_denial() {
    let (_host, binding) = setup();
    let d = binding.invoke(&[], "la", "append", &request()).unwrap_err();
    assert_eq!(denied(&d), DenyKind::NoCapabilityForAction);
    let d = binding
        .invoke(&[cap()], "la", "nonexistent-op", &request())
        .unwrap_err();
    assert_eq!(denied(&d), DenyKind::UnknownTool);
}

#[test]
fn minted_grant_is_single_use_and_audience_confined() {
    let (host, binding) = setup();
    let minted = binding
        .mint_grant(&[cap()], "la", "append", &request())
        .expect("mint");
    // First presentation to the bound codon executes.
    let ok = host
        .call_with_grant(
            &minted.token,
            Some(&minted.caller),
            Transport::Native,
            "la",
            "append",
            json!({"entry": "one"}),
        )
        .expect("first presentation");
    assert_eq!(ok.output["echo"], json!({"entry": "one"}));
    // Replay of the same token is denied by the host, receipted.
    let replay = host
        .call_with_grant(
            &minted.token,
            Some(&minted.caller),
            Transport::Native,
            "la",
            "append",
            json!({"entry": "two"}),
        )
        .unwrap_err();
    assert_eq!(replay.verdict, organelle_host::CallVerdict::Denied);
    // A fresh grant minted for la presented to kv is denied on audience.
    let minted2 = binding
        .mint_grant(&[cap()], "la", "append", &request())
        .expect("mint 2");
    let cross = host
        .call_with_grant(
            &minted2.token,
            Some(&minted2.caller),
            Transport::Native,
            "kv",
            "ping",
            json!({}),
        )
        .unwrap_err();
    assert_eq!(cross.verdict, organelle_host::CallVerdict::Denied);
    host.verify_chain()
        .expect("denials are receipted; chain verifies");
}

/// Decode the (hex-of-canonical-JSON) grant payload the way any
/// holder of the token can — the TTL clamp is a property of the
/// token itself, not of our say-so.
fn grant_payload(token: &str) -> Value {
    let (payload_hex, _tag) = token.split_once('.').expect("token shape");
    let bytes = hex_decode(payload_hex);
    serde_json::from_slice(&bytes).expect("payload json")
}

fn hex_decode(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

#[test]
fn grant_ttl_is_clamped_to_the_capability_lifetime() {
    let (_host, binding) = setup();
    // Capability expiring 30s after the host's wall clock: the civic
    // `now` is aligned to wall time for this test so both clocks read
    // the same instant.
    let wall = organelle_manifest::unix_now() as i64;
    let mut c = cap();
    c.expiry = Some(wall + 30);
    let mut req = request();
    req.now = wall;
    let minted = binding
        .mint_grant(&[c], "la", "append", &req)
        .expect("mint");
    let p = grant_payload(&minted.token);
    let (iat, exp) = (p["iat"].as_u64().unwrap(), p["exp"].as_u64().unwrap());
    assert!(
        exp - iat <= 30,
        "grant outlives its capability: {exp} - {iat}"
    );
    assert_eq!(
        p["aud"],
        json!("la"),
        "grant is audience-bound to the codon"
    );
    assert_eq!(p["single_use"], json!(true));
    assert_eq!(p["caps"], json!(["ledger.append"]));

    // No civic expiry: the binding ceiling (60s) clamps instead.
    let minted = binding
        .mint_grant(&[cap()], "la", "append", &request())
        .expect("mint");
    let p = grant_payload(&minted.token);
    let (iat, exp) = (p["iat"].as_u64().unwrap(), p["exp"].as_u64().unwrap());
    assert!(
        exp - iat <= 60,
        "grant exceeds binding ceiling: {exp} - {iat}"
    );
}

#[test]
fn construction_rejects_a_misdeclared_binding() {
    let host = Host::new();
    host.register(Arc::new(Echo {
        manifest: manifest("la", "append", "ledger.append"),
    }))
    .expect("register");
    // Names a capability the manifest does not require.
    let mut bad = tool_binding();
    bad.host_capability = "ledger.delete".to_string();
    let e = TypedBinding::new(host.clone(), Transport::Native, vec![bad])
        .err()
        .expect("must refuse");
    assert!(
        e.0.contains("ledger.delete"),
        "error names the mismatch: {e}"
    );
    // Names a codon that is not registered.
    let mut bad2 = tool_binding();
    bad2.codon = "ghost".to_string();
    assert!(TypedBinding::new(host, Transport::Native, vec![bad2]).is_err());
}

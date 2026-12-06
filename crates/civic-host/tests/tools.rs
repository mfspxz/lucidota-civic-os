//! Follow-up 4 — the host ↔ organelle binding, wired.
//!
//! The binding crate (civic-organelle) proved the typed mint
//! against a caller-supplied capability set; these tests close
//! the composition point it named: a hosted HTTP request comes
//! in, the host gathers the caller's effective capabilities
//! from the kernel (`Kernel::effective_capabilities`, the
//! pipeline's own computation exposed as a read), and the
//! invocation mints through `TypedBinding` — receipted end to
//! end, with the organelle host's receipt id in the response.
//!
//! The cast is provisioned the way deployments provision: the
//! operator's `tenant.create` and the tool users'
//! `tool.invoke` capabilities are bootstrap grants (the same
//! standing as every fixture's operator grant), differing only
//! in their fences — alice's permits, dave's is expired,
//! erin's is scoped to one object.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    Command, DenyReason, ExecutionOutcome, IdentityAssurance, IdentityBinding, PersonId, Revision,
    RoleDefinition, TenantConfiguration, TenantId,
};
use civic_host::http::HttpRequest;
use civic_host::{Credential, Host, HostConfig, HostError};
use civic_organelle::ToolBinding;
use civic_store::MemoryStore;
use organelle_host::{CallContext, Host as OrganelleHost, HostRef, Organelle, OrganelleError};
use organelle_manifest::{
    Authority, Contract, MutationClass, OrganelleManifest, ReceiptPolicy, Transport, Valence,
    MANIFEST_SCHEMA_VERSION, RECEIPT_ALGORITHM,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const NOW: i64 = 1_800_000_000;
const TENANT: &str = "cute-city";
const OPERATOR: &str = "operator";
const ALICE: &str = "alice";
const DAVE: &str = "dave";
const ERIN: &str = "erin";

// ----------------------------------------------------------------
// The organelle: the binding tests' echo shape, registered on a
// real organelle host the deployment links at startup.
// ----------------------------------------------------------------

fn manifest(codon: &str, op: &str, required_cap: &str) -> OrganelleManifest {
    OrganelleManifest {
        schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
        name: format!("test-{codon}"),
        codon: codon.to_string(),
        version: "1.0.0".to_string(),
        description: "hosted tool wiring test organelle".to_string(),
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

fn organelles() -> Arc<OrganelleHost> {
    let host = OrganelleHost::new();
    host.register(Arc::new(Echo {
        manifest: manifest("la", "append", "ledger.append"),
    }))
    .expect("register la");
    host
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

// ----------------------------------------------------------------
// The deployment: one tenant, four principals, bootstrap grants
// carrying the three fences under test.
// ----------------------------------------------------------------

fn tool_cap(expiry: Option<i64>, object_scope: ObjectScope) -> Capability {
    Capability {
        action: "tool.invoke".to_string(),
        object_type: "la".to_string(),
        object_scope,
        subject_scope: SubjectScope::Any,
        tenant_scope: TenantId::new(TENANT),
        mutation_class: MutationClass::Write,
        constraints: BTreeMap::new(),
        expiry,
    }
}

fn grant(person: &str, capability: Capability) -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new(TENANT),
        person: PersonId::new(person),
        capability,
        granted_by: "deployment-bootstrap".to_string(),
    }
}

fn config() -> HostConfig {
    let mut credentials = Vec::new();
    let mut bindings = Vec::new();
    for person in [OPERATOR, ALICE, DAVE, ERIN] {
        bindings.push(IdentityBinding {
            id: format!("bind-{person}"),
            tenant: TenantId::new(TENANT),
            revision: Revision(1),
            person: PersonId::new(person),
            provider: "local".to_string(),
            external_subject: person.to_string(),
        });
        credentials.push(Credential {
            token: format!("tok-{person}"),
            tenant: TenantId::new(TENANT),
            binding: format!("bind-{person}"),
            provider: "local".to_string(),
            assurance: IdentityAssurance::LocalAccount,
        });
    }
    let operator_cap = Capability {
        action: "tenant.create".to_string(),
        object_type: "Tenant".to_string(),
        ..tool_cap(None, ObjectScope::Any)
    };
    HostConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        credentials,
        bindings,
        host_routes: BTreeMap::new(),
        bootstrap_grants: vec![
            grant(OPERATOR, operator_cap),
            // Permitting: no expiry, any object.
            grant(ALICE, tool_cap(None, ObjectScope::Any)),
            // Expired before the request clock.
            grant(DAVE, tool_cap(Some(NOW - 1), ObjectScope::Any)),
            // Live, but scoped to exactly one object.
            grant(
                ERIN,
                tool_cap(None, ObjectScope::Specific("doc-1".to_string())),
            ),
        ],
        stream_kinds: BTreeMap::new(),
        mesh_sync: None,
    }
}

fn tenant_config() -> TenantConfiguration {
    let mut vocabulary = BTreeMap::new();
    vocabulary.insert("organization".to_string(), "Committee".to_string());
    TenantConfiguration {
        display_name: "Cute City".to_string(),
        vocabulary,
        role_definitions: vec![RoleDefinition {
            name: "CityAdministrator".to_string(),
            capability_actions: vec!["person.create".to_string()],
            any_subject: true,
        }],
        admin_role: "CityAdministrator".to_string(),
        policy: Default::default(),
        settings: BTreeMap::new(),
    }
}

/// A started deployment with the tenant created through the
/// real command path, plus the test's own handle on the
/// organelle host (the deployment links the same `Arc`).
fn deployment() -> (Host<MemoryStore>, Arc<OrganelleHost>) {
    let organelles = organelles();
    let host = Host::start_with_organelles(
        MemoryStore::new(),
        config(),
        Arc::clone(&organelles),
        vec![tool_binding()],
    )
    .expect("deployment starts");
    let resp = post(
        &host,
        &format!("/t/{TENANT}/commands"),
        Some(OPERATOR),
        serde_json::to_vec(&Command::CreateTenant {
            tenant: TenantId::new(TENANT),
            configuration: Box::new(tenant_config()),
            founder: PersonId::new(ALICE),
        })
        .expect("command serializes"),
    );
    assert_eq!(resp.0, 200, "tenant creation executes: {}", resp.1);
    (host, organelles)
}

fn post(host: &Host<MemoryStore>, path: &str, who: Option<&str>, body: Vec<u8>) -> (u16, Value) {
    let mut headers = vec![("host".to_string(), "localhost".to_string())];
    if let Some(p) = who {
        headers.push(("authorization".to_string(), format!("Bearer tok-{p}")));
    }
    let req = HttpRequest {
        method: "POST".to_string(),
        path: path.to_string(),
        headers,
        body,
    };
    let resp = host.handle(&req, NOW);
    let value: Value = serde_json::from_slice(&resp.body).unwrap_or(Value::Null);
    (resp.status, value)
}

fn call_tool(
    host: &Host<MemoryStore>,
    who: Option<&str>,
    codon: &str,
    op: &str,
    body: Value,
) -> (u16, Value) {
    post(
        host,
        &format!("/t/{TENANT}/tools/{codon}/{op}"),
        who,
        serde_json::to_vec(&body).expect("body serializes"),
    )
}

// ----------------------------------------------------------------
// The claims.
// ----------------------------------------------------------------

#[test]
fn hosted_tool_call_executes_and_is_receipted_end_to_end() {
    let (host, organelles) = deployment();
    let before = organelles.receipts().len();
    let (status, body) = call_tool(
        &host,
        Some(ALICE),
        "la",
        "append",
        json!({"input": {"entry": "hello"}}),
    );
    assert_eq!(status, 200, "permitting call executes: {body}");
    // The organelle saw the input and the confined caller
    // identity the binding composed from the typed ids.
    assert_eq!(body["output"]["echo"], json!({"entry": "hello"}));
    assert_eq!(body["output"]["caller"], json!("civic/cute-city/alice"));
    assert_eq!(body["caller"], json!("civic/cute-city/alice"));
    // Receipted end to end: the response carries the organelle
    // host's receipt id for exactly this call, the receipt is
    // on the host's chain, and the chain verifies.
    let receipt_id = body["host_receipt_id"]
        .as_str()
        .expect("response carries the host receipt id");
    assert!(organelles.receipts().len() > before);
    assert!(
        organelles.receipt_by_id(receipt_id).is_some(),
        "receipt {receipt_id} is on the organelle chain"
    );
    organelles.verify_chain().expect("organelle chain verifies");
}

#[test]
fn expired_capability_is_a_typed_denial_and_never_calls() {
    let (host, organelles) = deployment();
    let before = organelles.receipts().len();
    let (status, body) = call_tool(
        &host,
        Some(DAVE),
        "la",
        "append",
        json!({"input": {"entry": "hello"}}),
    );
    assert_eq!(status, 403, "expired capability denied: {body}");
    assert_eq!(body["kind"], json!("CapabilityExpired"));
    assert_eq!(body["host_receipt_id"], Value::Null);
    assert_eq!(
        organelles.receipts().len(),
        before,
        "a minting-stage refusal makes no organelle call"
    );
}

#[test]
fn mismatched_object_scope_is_a_typed_denial_and_matching_scope_executes() {
    let (host, organelles) = deployment();
    let before = organelles.receipts().len();
    let (status, body) = call_tool(
        &host,
        Some(ERIN),
        "la",
        "append",
        json!({"input": {"entry": "hello"}, "object_id": "doc-2"}),
    );
    assert_eq!(status, 403, "out-of-scope object denied: {body}");
    assert_eq!(body["kind"], json!("ObjectScopeMismatch"));
    assert_eq!(body["host_receipt_id"], Value::Null);
    assert_eq!(organelles.receipts().len(), before, "no organelle call");

    // The same capability, the object it actually names:
    // executes — the fence is the scope, not the person.
    let (status, body) = call_tool(
        &host,
        Some(ERIN),
        "la",
        "append",
        json!({"input": {"entry": "hello"}, "object_id": "doc-1"}),
    );
    assert_eq!(status, 200, "in-scope object executes: {body}");
    assert_eq!(body["output"]["caller"], json!("civic/cute-city/erin"));
}

#[test]
fn unauthenticated_tool_call_is_denied_by_the_kernel_verdict() {
    let (host, organelles) = deployment();
    let before = organelles.receipts().len();
    let (status, body) = call_tool(&host, None, "la", "append", json!({"input": {}}));
    assert_eq!(status, 403);
    let outcome: ExecutionOutcome =
        serde_json::from_value(body).expect("body is an ExecutionOutcome projection");
    assert!(
        matches!(
            outcome,
            ExecutionOutcome::Denied(DenyReason::Unauthenticated)
        ),
        "unauthenticated renders the kernel's verdict, got {outcome:?}"
    );
    assert_eq!(organelles.receipts().len(), before);
}

#[test]
fn unknown_tool_is_a_typed_404() {
    let (host, _organelles) = deployment();
    let (status, body) = call_tool(
        &host,
        Some(ALICE),
        "la",
        "nonexistent",
        json!({"input": {}}),
    );
    assert_eq!(status, 404, "unknown tool: {body}");
    assert_eq!(body["kind"], json!("UnknownTool"));
}

#[test]
fn deployment_without_bindings_has_no_tools_surface() {
    // The plain constructor: same configuration, no organelle
    // host linked, no bindings declared. The route is absent
    // in the same way any undeclared route is absent.
    let host = Host::start(MemoryStore::new(), config()).expect("plain deployment starts");
    let resp = post(
        &host,
        &format!("/t/{TENANT}/tools/la/append"),
        Some(ALICE),
        serde_json::to_vec(&json!({"input": {}})).expect("body serializes"),
    );
    assert_eq!(resp.0, 404, "no tools surface: {}", resp.1);
}

#[test]
fn misdeclared_binding_refuses_startup() {
    let mut bad = tool_binding();
    bad.host_capability = "ledger.delete".to_string();
    let err = Host::start_with_organelles(MemoryStore::new(), config(), organelles(), vec![bad])
        .err()
        .expect("a misdeclared binding must refuse startup");
    assert!(
        matches!(err, HostError::ToolBinding(_)),
        "typed startup refusal, got {err:?}"
    );
}

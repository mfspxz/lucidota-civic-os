//! Follow-up 19 — the combined opening: organelles + mesh.
//!
//! Follow-up 4 wired the tools surface (`start_with_
//! organelles`), follow-up 14 the mesh surface
//! (`start_with_mesh`), and fu14's journal named the
//! composition unbuilt. It was never a composition problem:
//! `start_impl` takes the identity and the bindings as
//! independent options. What was missing is a public
//! opening that passes both — `start_with_organelles_and_
//! mesh` — and these tests are its proof, at the same
//! in-process HTTP surface `civic serve` serves:
//!
//! - one deployment answers a tool call with a live grant
//!   AND imports a signed operation `Applied`, in either
//!   order, with chain accounting exact on both nodes;
//! - neither surface's gates widen for the other's
//!   presence: an expired capability still refuses at
//!   minting on a mesh node, and an operation from an
//!   undeclared peer is still `RejectedRemote` on a
//!   deployment with a tools surface;
//! - the single-surface openings keep their shapes: a
//!   mesh-only deployment has no tools surface, a
//!   tools-only deployment has no mesh surface, an empty
//!   binding set on the combined opening declares no
//!   tools, and a misdeclared binding refuses the
//!   combined startup exactly as it refuses the
//!   tools-only one.
//!
//! The cast and the tool fixture are follow-up 4's
//! (tools.rs), unchanged. The mesh fixture is Phase 10's
//! shape at host scale: two nodes, deterministic seed
//! identities, each node's store carrying the other's
//! peer declaration on record before the host starts —
//! the record the pairing path writes at bind, which the
//! host's contract takes as the peer state (serve
//! provisions none).

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::store::PeerStore;
use civic_core::{
    Command, IdentityAssurance, IdentityBinding, NodeId, NodeIdentity, PeerDeclaration, PersonId,
    Revision, RoleDefinition, TenantConfiguration, TenantId,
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
// The organelle: follow-up 4's echo shape, registered on a
// real organelle host the deployment links at startup.
// ----------------------------------------------------------------

fn manifest(codon: &str, op: &str, required_cap: &str) -> OrganelleManifest {
    OrganelleManifest {
        schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
        name: format!("test-{codon}"),
        codon: codon.to_string(),
        version: "1.0.0".to_string(),
        description: "combined opening test organelle".to_string(),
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
// The deployment configuration: follow-up 4's, unchanged —
// one tenant, four principals, the operator's tenant.create
// and the tool users' fenced tool.invoke grants.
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

// ----------------------------------------------------------------
// The mesh fixture: deterministic identities (the Phase 10
// fixture's shape), and a store carrying one peer's
// declaration on record — the record pairing writes at
// bind and the host takes as the peer state.
// ----------------------------------------------------------------

fn identity(name: &str, seed: u8) -> NodeIdentity {
    NodeIdentity::from_seed_bytes(NodeId::new(name), &[seed; 32])
}

fn store_declaring(peer: &NodeIdentity) -> MemoryStore {
    let mut store = MemoryStore::new();
    store
        .record_peer(PeerDeclaration {
            node: peer.node.clone(),
            tenant: TenantId::new(TENANT),
            public_key: peer.public_key_hex(),
        })
        .expect("peer declaration records");
    store
}

/// One combined node, started and provisioned: the tenant
/// created through the real command path, founder alice —
/// identically on every node, as deployments provision
/// (the tenant's *state* is what replicates, never its
/// provisioning).
fn combined_node(
    store: MemoryStore,
    node: NodeIdentity,
) -> (Host<MemoryStore>, Arc<OrganelleHost>) {
    let organelles = organelles();
    let host = Host::start_with_organelles_and_mesh(
        store,
        config(),
        Arc::clone(&organelles),
        vec![tool_binding()],
        node,
    )
    .expect("combined deployment starts");
    create_tenant(&host);
    (host, organelles)
}

fn create_tenant(host: &Host<MemoryStore>) {
    let resp = post(
        host,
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
}

/// One started combined node and the organelle host it
/// links (the test's own handle on the receipt chain).
type Node = (Host<MemoryStore>, Arc<OrganelleHost>);

/// Two combined nodes, paired by record: A's store
/// declares B, B's store declares A.
fn node_pair() -> (Node, Node) {
    let a_id = identity("node-a", 0xA1);
    let b_id = identity("node-b", 0xB2);
    let a_store = store_declaring(&b_id);
    let b_store = store_declaring(&a_id);
    let a = combined_node(a_store, a_id);
    let b = combined_node(b_store, b_id);
    (a, b)
}

// ----------------------------------------------------------------
// HTTP helpers (in-process, the surface `civic serve`
// serves) and the acts under test.
// ----------------------------------------------------------------

fn request(
    host: &Host<MemoryStore>,
    method: &str,
    path: &str,
    who: Option<&str>,
    body: Vec<u8>,
) -> (u16, Value) {
    let mut headers = vec![("host".to_string(), "localhost".to_string())];
    if let Some(p) = who {
        headers.push(("authorization".to_string(), format!("Bearer tok-{p}")));
    }
    let req = HttpRequest {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body,
    };
    let resp = host.handle(&req, NOW);
    let value: Value = serde_json::from_slice(&resp.body).unwrap_or(Value::Null);
    (resp.status, value)
}

fn post(host: &Host<MemoryStore>, path: &str, who: Option<&str>, body: Vec<u8>) -> (u16, Value) {
    request(host, "POST", path, who, body)
}

fn get(host: &Host<MemoryStore>, path: &str, who: Option<&str>) -> (u16, Value) {
    request(host, "GET", path, who, Vec::new())
}

fn call_tool(host: &Host<MemoryStore>, who: Option<&str>, body: Value) -> (u16, Value) {
    post(
        host,
        &format!("/t/{TENANT}/tools/la/append"),
        who,
        serde_json::to_vec(&body).expect("body serializes"),
    )
}

/// The tenant's receipt chain, read over the receipts
/// surface: (count, raw text) — the count is the chain
/// accounting, the text carries the origins.
fn chain(host: &Host<MemoryStore>) -> (usize, String) {
    let (status, body) = get(host, &format!("/t/{TENANT}/receipts"), Some(ALICE));
    assert_eq!(status, 200, "receipts export answers: {body}");
    let text = body.to_string();
    (body.as_array().expect("chain is a list").len(), text)
}

fn create_person(host: &Host<MemoryStore>, person: &str) -> (u16, Value) {
    post(
        host,
        &format!("/t/{TENANT}/commands"),
        Some(ALICE),
        serde_json::to_vec(&Command::CreatePerson {
            tenant: TenantId::new(TENANT),
            person: PersonId::new(person),
            display_name: format!("{person} of the block"),
        })
        .expect("command serializes"),
    )
}

/// Export `from`'s signed operations and present them to
/// `to`'s import route, verbatim, as alice (bound to the
/// tenant on both nodes — the same deployment
/// configuration). Returns the import response.
fn exchange(from: &Host<MemoryStore>, to: &Host<MemoryStore>) -> (u16, Value) {
    let (status, ops) = get(from, &format!("/t/{TENANT}/mesh/export"), Some(ALICE));
    assert_eq!(status, 200, "export answers: {ops}");
    let ops = ops.as_array().expect("export is an op list").clone();
    assert_eq!(ops.len(), 1, "exactly the one authored op crosses: {ops:?}");
    post(
        to,
        &format!("/t/{TENANT}/mesh/import"),
        Some(ALICE),
        serde_json::to_vec(&ops).expect("ops re-serialise"),
    )
}

// ----------------------------------------------------------------
// The claims.
// ----------------------------------------------------------------

#[test]
fn tool_call_then_mesh_import_on_one_deployment() {
    let ((a, a_organelles), (b, _b_organelles)) = node_pair();
    let (a_chain0, _) = chain(&a);
    let (b_chain0, _) = chain(&b);

    // The tool call, with a live grant: executes, receipted
    // on the organelle host's chain — and appends nothing
    // to the civic chain (follow-up 4's boundary, intact on
    // a mesh node).
    let org0 = a_organelles.receipts().len();
    let (status, body) = call_tool(&a, Some(ALICE), json!({"input": {"entry": "hello"}}));
    assert_eq!(status, 200, "tool call executes: {body}");
    assert_eq!(body["output"]["caller"], json!("civic/cute-city/alice"));
    assert_eq!(
        a_organelles.receipts().len(),
        org0 + 1,
        "one organelle receipt"
    );
    a_organelles
        .verify_chain()
        .expect("organelle chain verifies");
    assert_eq!(chain(&a).0, a_chain0, "tool calls append no civic receipts");

    // The mesh act: alice authors a person on A; the op
    // crosses and applies at B through re-execution.
    let (status, body) = create_person(&a, "bob");
    assert_eq!(status, 200, "authoring executes: {body}");
    assert_eq!(
        chain(&a).0,
        a_chain0 + 1,
        "one receipt for the authored act"
    );
    let (status, imported) = exchange(&a, &b);
    assert_eq!(status, 200, "import answers: {imported}");
    assert_eq!(imported["outcomes"][0]["verdict"], "Applied", "{imported}");

    // Chain accounting, exact: the export was a read (A
    // unchanged), the import appended exactly the
    // re-executed act's receipt at B, naming its origin.
    assert_eq!(chain(&a).0, a_chain0 + 1, "export appends nothing");
    let (b_chain1, b_text) = chain(&b);
    assert_eq!(b_chain1, b_chain0 + 1, "one receipt for the imported act");
    assert!(
        b_text.contains("mesh_origin=node-a"),
        "B's chain names the origin: {b_text}"
    );
}

#[test]
fn mesh_import_then_tool_call_and_neither_gate_widens() {
    let ((a, _a_organelles), (b, b_organelles)) = node_pair();

    // Mesh first this time: the exchange applies at B
    // before B has served any tool call.
    let (status, body) = create_person(&a, "bob");
    assert_eq!(status, 200, "authoring executes: {body}");
    let (b_chain0, _) = chain(&b);
    let (status, imported) = exchange(&a, &b);
    assert_eq!(status, 200, "import answers: {imported}");
    assert_eq!(imported["outcomes"][0]["verdict"], "Applied", "{imported}");
    assert_eq!(
        chain(&b).0,
        b_chain0 + 1,
        "one receipt for the imported act"
    );

    // Then the tool call, on the node that just imported:
    // executes with a live grant, receipted end to end.
    let org0 = b_organelles.receipts().len();
    let (status, body) = call_tool(&b, Some(ALICE), json!({"input": {"entry": "after"}}));
    assert_eq!(status, 200, "tool call executes after mesh traffic: {body}");
    assert_eq!(body["output"]["caller"], json!("civic/cute-city/alice"));
    assert_eq!(
        b_organelles.receipts().len(),
        org0 + 1,
        "one organelle receipt"
    );

    // The tools gate does not widen for the mesh surface's
    // presence: dave's expired capability still refuses at
    // minting, typed, and makes no organelle call.
    let (status, body) = call_tool(&b, Some(DAVE), json!({"input": {"entry": "late"}}));
    assert_eq!(status, 403, "expired capability denied: {body}");
    assert_eq!(body["kind"], json!("CapabilityExpired"));
    assert_eq!(body["host_receipt_id"], Value::Null);
    assert_eq!(
        b_organelles.receipts().len(),
        org0 + 1,
        "a minting-stage refusal makes no organelle call"
    );

    // The mesh gate does not widen for the tools surface's
    // presence: an operation from a node B never declared
    // is RejectedRemote — its signature is genuine, its
    // origin is simply not a peer — and bob's chain at B
    // gains no executed act from it.
    let c_id = identity("node-c", 0xC3);
    let (c, _c_organelles) = combined_node(store_declaring(&identity("node-a", 0xA1)), c_id);
    let (status, body) = create_person(&c, "carol");
    assert_eq!(status, 200, "authoring executes at C: {body}");
    let (b_chain1, _) = chain(&b);
    let (status, ops) = get(&c, &format!("/t/{TENANT}/mesh/export"), Some(ALICE));
    assert_eq!(status, 200, "C exports: {ops}");
    let (status, imported) = post(
        &b,
        &format!("/t/{TENANT}/mesh/import"),
        Some(ALICE),
        serde_json::to_vec(&ops).expect("ops serialise"),
    );
    assert_eq!(status, 200, "import answers verdicts as data: {imported}");
    let verdict = imported["outcomes"][0]["verdict"]
        .as_str()
        .expect("verdict string");
    assert!(
        verdict.starts_with("RejectedRemote"),
        "undeclared peer is rejected remote, got {verdict}"
    );
    // The rejection itself is recorded — receipted, per
    // Phase 10's design (a verdict about a remote operation
    // is evidence, kept) — exactly one receipt, and it is a
    // denial, not the act: the decisive proof is functional.
    // Carol does not exist at B, so authoring her locally
    // executes; had the import applied, the same command
    // would deny AlreadyExists.
    let (b_chain2, _) = chain(&b);
    assert_eq!(
        b_chain2,
        b_chain1 + 1,
        "the recorded rejection is exactly one receipt"
    );
    let (status, body) = create_person(&b, "carol");
    assert_eq!(
        status, 200,
        "carol was never created at B — the rejected op did not apply: {body}"
    );
    assert_eq!(chain(&b).0, b_chain2 + 1, "the local authoring receipts");
}

#[test]
fn the_single_surface_openings_keep_their_shapes() {
    // A mesh-only deployment (follow-up 14's opening) has
    // no tools surface.
    let mesh_only = {
        let host = Host::start_with_mesh(
            store_declaring(&identity("node-b", 0xB2)),
            config(),
            identity("node-a", 0xA1),
        )
        .expect("mesh-only deployment starts");
        create_tenant(&host);
        host
    };
    let (status, body) = call_tool(&mesh_only, Some(ALICE), json!({"input": {}}));
    assert_eq!(status, 404, "no tools surface on a mesh-only node: {body}");

    // A tools-only deployment (follow-up 4's opening) has
    // no mesh surface — fu14's exact refusal.
    let tools_only = {
        let organelles = organelles();
        let host = Host::start_with_organelles(
            MemoryStore::new(),
            config(),
            organelles,
            vec![tool_binding()],
        )
        .expect("tools-only deployment starts");
        create_tenant(&host);
        host
    };
    let (status, body) = get(
        &tools_only,
        &format!("/t/{TENANT}/mesh/export"),
        Some(ALICE),
    );
    assert_eq!(status, 404, "no mesh surface on a tools-only node: {body}");
    assert_eq!(body["error"], json!("no mesh surface in this deployment"));

    // The combined opening with an empty binding set
    // declares no tools surface (start_with_organelles'
    // semantics, preserved in composition) — while its
    // mesh surface answers.
    let combined_empty = {
        let host = Host::start_with_organelles_and_mesh(
            store_declaring(&identity("node-b", 0xB2)),
            config(),
            organelles(),
            vec![],
            identity("node-a", 0xA1),
        )
        .expect("combined deployment with no bindings starts");
        create_tenant(&host);
        host
    };
    let (status, body) = call_tool(&combined_empty, Some(ALICE), json!({"input": {}}));
    assert_eq!(status, 404, "empty bindings declare no tools: {body}");
    let (status, ops) = get(
        &combined_empty,
        &format!("/t/{TENANT}/mesh/export"),
        Some(ALICE),
    );
    assert_eq!(status, 200, "mesh surface answers: {ops}");
    assert_eq!(
        ops.as_array().expect("op list").len(),
        0,
        "nothing authored yet"
    );
}

#[test]
fn misdeclared_binding_refuses_the_combined_startup() {
    // The tools half of the combined opening fails closed
    // exactly as it does alone: a binding that misdescribes
    // the linked organelle host refuses the deployment's
    // existence, identity or no identity.
    let mut bad = tool_binding();
    bad.host_capability = "ledger.delete".to_string();
    let err = Host::start_with_organelles_and_mesh(
        store_declaring(&identity("node-b", 0xB2)),
        config(),
        organelles(),
        vec![bad],
        identity("node-a", 0xA1),
    )
    .err()
    .expect("a misdeclared binding must refuse the combined startup");
    assert!(
        matches!(err, HostError::ToolBinding(_)),
        "typed startup refusal, got {err:?}"
    );
}

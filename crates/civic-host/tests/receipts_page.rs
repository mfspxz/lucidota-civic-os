//! Follow-up 18: the receipts export's paginated form, over
//! the hosted surface.
//!
//! The bare route (`GET /t/{tenant}/receipts`) is the whole
//! export stream as one JSON array — the form every existing
//! reader speaks, unchanged byte for byte by this follow-up.
//! Any query string selects the paginated form:
//! `?after=<seq>&limit=<n>` answers one bounded page as
//! `{ receipts, next_after, head }`, where `head` is the
//! stream's head as of the page's snapshot — the HR-2a
//! expectation a reassembled walk is checked against.
//!
//! Proven here, over `Host::handle`:
//!   - a cursor walk reassembles exactly the bare export and
//!     verifies against the head every page carried;
//!   - the limit is clamped (`MAX_PAGE_LIMIT`), never an
//!     error, and a cursor at the head is an empty 200 page;
//!   - the query parser is strict — an unknown, repeated, or
//!     unparseable parameter is a SchemaInvalid denial, never
//!     a silently different export — and it is answered
//!     before credentials, in the mesh export's order;
//!   - the transport gate is unchanged: no credential, or a
//!     credential bound to another tenant, is refused with a
//!     well-formed page request exactly as with the bare one.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    verify_chain_against_head, Command, ExecutionOutcome, ExportHead, IdentityAssurance,
    IdentityBinding, PersonId, Receipt, Revision, RoleDefinition, TenantConfiguration, TenantId,
};
use civic_host::http::{HttpRequest, HttpResponse};
use civic_host::{Credential, Host, HostConfig};
use civic_store::MemoryStore;
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;

const NOW: i64 = 1_800_000_000;
const OPERATOR: &str = "operator";
const FOUNDER: &str = "alice";

// ----------------------------------------------------------------
// Fixtures: the hosted.rs reference shape, slimmed to what this
// surface needs — credentials and bindings for two tenants (so
// a foreign credential exists), one tenant actually created.
// ----------------------------------------------------------------

struct Spec {
    tenant_id: &'static str,
    display_name: &'static str,
    org_noun: &'static str,
    admin_role: &'static str,
    worker_role: &'static str,
    verifier_role: &'static str,
    host: &'static str,
}

fn cute_city() -> Spec {
    Spec {
        tenant_id: "cute-city",
        display_name: "Cute City",
        org_noun: "City Hall Department",
        admin_role: "CityAdministrator",
        worker_role: "Resident",
        verifier_role: "RecordsClerk",
        host: "cute-city.example",
    }
}

fn neutral() -> Spec {
    Spec {
        tenant_id: "neutral-community",
        display_name: "Neutral Community",
        org_noun: "Committee",
        admin_role: "Owner",
        worker_role: "Member",
        verifier_role: "Reviewer",
        host: "neutral.example",
    }
}

const ADMIN_ACTIONS: &[&str] = &[
    "person.create",
    "organization.create",
    "membership.grant",
    "role.assign",
    "project.create",
    "workorder.create",
    "workorder.assign",
    "workorder.verify",
    "dependency.create",
    "dependency.remove",
    "milestone.create",
    "milestone.achieve",
    "content.create",
    "content.revise",
    "content.publish",
    "content.withdraw",
];

fn tenant_config(spec: &Spec) -> TenantConfiguration {
    let mut vocabulary = BTreeMap::new();
    vocabulary.insert("organization".to_string(), spec.org_noun.to_string());
    TenantConfiguration {
        display_name: spec.display_name.to_string(),
        vocabulary,
        role_definitions: vec![
            RoleDefinition {
                name: spec.admin_role.to_string(),
                capability_actions: ADMIN_ACTIONS.iter().map(|s| s.to_string()).collect(),
                any_subject: true,
            },
            RoleDefinition {
                name: spec.worker_role.to_string(),
                capability_actions: vec![
                    "assignment.accept".to_string(),
                    "assignment.decline".to_string(),
                    "workorder.complete".to_string(),
                ],
                any_subject: false,
            },
            RoleDefinition {
                name: spec.verifier_role.to_string(),
                capability_actions: vec![
                    "workorder.verify".to_string(),
                    "assignment.reject".to_string(),
                ],
                any_subject: true,
            },
        ],
        admin_role: spec.admin_role.to_string(),
        policy: Default::default(),
        settings: BTreeMap::new(),
    }
}

fn operator_grant(spec: &Spec) -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new(spec.tenant_id),
        person: PersonId::new(OPERATOR),
        capability: Capability {
            action: "tenant.create".to_string(),
            object_type: "Tenant".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new(spec.tenant_id),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

fn token(spec: &Spec, person: &str) -> String {
    format!("tok-{}-{}", spec.tenant_id, person)
}

fn binding_id(person: &str) -> String {
    format!("bind-{person}")
}

fn reference_config() -> HostConfig {
    let specs = [cute_city(), neutral()];
    let mut credentials = Vec::new();
    let mut bindings = Vec::new();
    let mut bootstrap_grants = Vec::new();
    let mut host_routes = BTreeMap::new();
    for spec in &specs {
        bootstrap_grants.push(operator_grant(spec));
        host_routes.insert(spec.host.to_string(), TenantId::new(spec.tenant_id));
        for person in [OPERATOR, FOUNDER] {
            bindings.push(IdentityBinding {
                id: binding_id(person),
                tenant: TenantId::new(spec.tenant_id),
                revision: Revision(1),
                person: PersonId::new(person),
                provider: "local".to_string(),
                external_subject: person.to_string(),
            });
            credentials.push(Credential {
                token: token(spec, person),
                tenant: TenantId::new(spec.tenant_id),
                binding: binding_id(person),
                provider: "local".to_string(),
                assurance: IdentityAssurance::LocalAccount,
            });
        }
    }
    HostConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        credentials,
        bindings,
        host_routes,
        bootstrap_grants,
        stream_kinds: BTreeMap::new(),
        mesh_sync: None,
    }
}

// ----------------------------------------------------------------
// HTTP helpers (handler-level, the hosted.rs idiom).
// ----------------------------------------------------------------

fn request(method: &str, path: &str, token: Option<&str>, body: Vec<u8>) -> HttpRequest {
    let mut headers = vec![("host".to_string(), "localhost".to_string())];
    if let Some(t) = token {
        headers.push(("authorization".to_string(), format!("Bearer {t}")));
    }
    HttpRequest {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body,
    }
}

fn post_command(
    host: &Host<MemoryStore>,
    spec: &Spec,
    who: &str,
    command: &Command,
) -> ExecutionOutcome {
    let path = format!("/t/{}/commands", spec.tenant_id);
    let tok = token(spec, who);
    let resp = host.handle(
        &request(
            "POST",
            &path,
            Some(&tok),
            serde_json::to_vec(command).expect("command serializes"),
        ),
        NOW,
    );
    serde_json::from_slice(&resp.body).expect("response is an ExecutionOutcome projection")
}

fn get(host: &Host<MemoryStore>, path: &str, token: Option<&str>) -> HttpResponse {
    host.handle(&request("GET", path, token, Vec::new()), NOW)
}

/// A host whose cute-city tenant holds six receipts: the
/// tenant creation and five person creations.
fn six_receipt_host() -> (Host<MemoryStore>, Spec) {
    let spec = cute_city();
    let host = Host::start(MemoryStore::new(), reference_config()).expect("host starts");
    let tid = TenantId::new(spec.tenant_id);
    let outcome = post_command(
        &host,
        &spec,
        OPERATOR,
        &Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(tenant_config(&spec)),
            founder: PersonId::new(FOUNDER),
        },
    );
    assert!(
        matches!(outcome, ExecutionOutcome::Executed(_)),
        "create tenant: {outcome:?}"
    );
    for person in [FOUNDER, "w-1", "w-2", "w-3", "w-4"] {
        let outcome = post_command(
            &host,
            &spec,
            FOUNDER,
            &Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
        );
        assert!(
            matches!(outcome, ExecutionOutcome::Executed(_)),
            "create person {person}: {outcome:?}"
        );
    }
    (host, spec)
}

fn bare_export(host: &Host<MemoryStore>, spec: &Spec) -> (HttpResponse, Vec<Receipt>) {
    let path = format!("/t/{}/receipts", spec.tenant_id);
    let tok = token(spec, FOUNDER);
    let resp = get(host, &path, Some(&tok));
    assert_eq!(resp.status, 200);
    let receipts: Vec<Receipt> =
        serde_json::from_slice(&resp.body).expect("the bare export is a JSON array of receipts");
    (resp, receipts)
}

fn page(host: &Host<MemoryStore>, spec: &Spec, query: &str) -> (HttpResponse, serde_json::Value) {
    let path = format!("/t/{}/receipts?{query}", spec.tenant_id);
    let tok = token(spec, FOUNDER);
    let resp = get(host, &path, Some(&tok));
    let body: serde_json::Value =
        serde_json::from_slice(&resp.body).expect("the page body is JSON");
    (resp, body)
}

// ----------------------------------------------------------------
// The walk: pages reassemble the bare export and verify
// against the head every page carried.
// ----------------------------------------------------------------

#[test]
fn paginated_export_walks_the_stream_and_matches_the_bare_export() {
    let (host, spec) = six_receipt_host();
    let (bare_resp, bare) = bare_export(&host, &spec);
    assert_eq!(bare.len(), 6);
    assert!(
        bare_resp.body.starts_with(b"["),
        "the bare form is a bare JSON array, not an envelope"
    );
    // The bare route is byte-stable across reads.
    let (bare_resp2, _) = bare_export(&host, &spec);
    assert_eq!(
        bare_resp.body, bare_resp2.body,
        "the bare export is unchanged"
    );

    // Walk at limit 2: three pages, each carrying the same
    // head, each cursor naming its last receipt.
    let mut walked: Vec<Receipt> = Vec::new();
    let mut after: Option<u64> = None;
    let mut head: Option<ExportHead> = None;
    for _ in 0..3 {
        let query = match after {
            None => "limit=2".to_string(),
            Some(a) => format!("after={a}&limit=2"),
        };
        let (resp, body) = page(&host, &spec, &query);
        assert_eq!(resp.status, 200, "{query}: {body}");
        let receipts: Vec<Receipt> =
            serde_json::from_value(body["receipts"].clone()).expect("page receipts");
        assert_eq!(receipts.len(), 2, "{query}");
        let page_head: ExportHead =
            serde_json::from_value(body["head"].clone()).expect("page head");
        assert_eq!(page_head.count, 6);
        match &head {
            None => head = Some(page_head),
            Some(h) => assert_eq!(*h, page_head, "the head moved inside one walk"),
        }
        let next_after = body["next_after"]
            .as_u64()
            .expect("next_after is a position");
        assert_eq!(next_after, receipts.last().expect("page non-empty").seq);
        walked.extend(receipts);
        after = Some(next_after);
    }
    assert_eq!(walked, bare, "the walk reassembles the bare export");
    let head = head.expect("head carried");
    assert_eq!(head.seq, bare.last().map(|r| r.seq));
    assert_eq!(head.head, bare.last().map(|r| r.id.clone()));
    assert_eq!(
        verify_chain_against_head(&walked, &head.chain_head()),
        Ok(6),
        "the reassembled walk verifies against the head it carried"
    );

    // A cursor at the head: an empty page, still 200, still
    // carrying the current head — a walker learns it is done
    // from the head, not from an error.
    let last_seq = bare.last().expect("stream non-empty").seq;
    let (resp, body) = page(&host, &spec, &format!("after={last_seq}&limit=2"));
    assert_eq!(resp.status, 200);
    assert_eq!(body["receipts"].as_array().map(|a| a.len()), Some(0));
    assert_eq!(body["next_after"].as_u64(), Some(last_seq));
    let end_head: ExportHead = serde_json::from_value(body["head"].clone()).expect("end head");
    assert_eq!(end_head, head);
}

#[test]
fn paginated_export_clamps_the_limit_and_defaults_the_cursor() {
    let (host, spec) = six_receipt_host();
    let (_, bare) = bare_export(&host, &spec);

    // A limit far past the documented maximum is clamped,
    // not refused: the whole (short) stream answers.
    let (resp, body) = page(&host, &spec, "limit=99999");
    assert_eq!(resp.status, 200);
    assert_eq!(body["receipts"].as_array().map(|a| a.len()), Some(6));

    // limit=0 clamps up to a one-receipt page.
    let (resp, body) = page(&host, &spec, "limit=0");
    assert_eq!(resp.status, 200);
    assert_eq!(body["receipts"].as_array().map(|a| a.len()), Some(1));

    // `after` alone: the default page size applies, the page
    // starts strictly after the cursor.
    let (resp, body) = page(&host, &spec, &format!("after={}", bare[1].seq));
    assert_eq!(resp.status, 200);
    let receipts: Vec<Receipt> =
        serde_json::from_value(body["receipts"].clone()).expect("page receipts");
    assert_eq!(receipts.len(), 4);
    assert_eq!(receipts[0], bare[2]);
}

#[test]
fn paginated_export_is_strict_and_keeps_the_exports_gates() {
    let (host, spec) = six_receipt_host();
    let base = format!("/t/{}/receipts", spec.tenant_id);
    let founder_tok = token(&spec, FOUNDER);

    // Strict parsing: unknown, repeated, and unparseable
    // parameters are denials, never a guessed export. The
    // host's standing mapping renders SchemaInvalid as 400.
    for query in [
        "after=abc",
        "limit=-1",
        "limit=two",
        "bogus=1",
        "after=1&after=2",
        "limit=1&limit=2",
        "after=",
        "after=1&bogus=2",
    ] {
        let resp = get(&host, &format!("{base}?{query}"), Some(&founder_tok));
        assert_eq!(resp.status, 400, "?{query} must be refused");
        let text = String::from_utf8_lossy(&resp.body);
        assert!(
            text.contains("SchemaInvalid"),
            "?{query}: expected a SchemaInvalid denial, got {text}"
        );
    }

    // The parse is answered before credentials (the mesh
    // export's order): a malformed cursor is SchemaInvalid
    // even with no credential at all.
    let resp = get(&host, &format!("{base}?after=abc"), None);
    assert_eq!(resp.status, 400);
    assert!(String::from_utf8_lossy(&resp.body).contains("SchemaInvalid"));

    // With a well-formed page request, the export's own gates
    // answer exactly as they do for the bare route.
    let resp = get(&host, &format!("{base}?limit=2"), None);
    assert_eq!(resp.status, 403, "no credential is refused");
    assert!(String::from_utf8_lossy(&resp.body).contains("Unauthenticated"));

    let foreign = token(&neutral(), FOUNDER);
    let resp = get(&host, &format!("{base}?limit=2"), Some(&foreign));
    assert_eq!(resp.status, 403, "a foreign credential is refused");
    assert!(String::from_utf8_lossy(&resp.body).contains("PrincipalBoundElsewhere"));

    // The route is read-only in both forms.
    let resp = host.handle(
        &request(
            "POST",
            &format!("{base}?limit=2"),
            Some(&founder_tok),
            Vec::new(),
        ),
        NOW,
    );
    assert_eq!(resp.status, 405);
}

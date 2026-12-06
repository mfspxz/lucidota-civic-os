//! Phase 8 hosted-deployment tests.
//!
//! The §31 reference deployments A (Cute City) and B (Neutral)
//! stood up as fixtures: ONE host process, ONE kernel, ONE
//! store, both tenants configured — never forked. The §33
//! proving slice runs through the HTTP surface against both
//! and must produce the Phase 1 receipt chains, unchanged,
//! over the wire.
//!
//! The hostile tests are the phase's structural kills at the
//! deployment boundary: F-01 (unknown/missing/ambiguous
//! tenant selectors) and F-02 (missing auth material), plus
//! §28's cross-tenant forgery and ID substitution.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    verify_chain, verify_tenant_export, AssignmentId, Command, ContentDocumentId, ContentSection,
    DenyReason, ExecutionOutcome, IdentityAssurance, IdentityBinding, MembershipId, OrganizationId,
    PersonId, ProjectId, ReadOutcome, Receipt, ReceiptEvent, Revision, RoleDefinition,
    TenantConfiguration, TenantId, WorkOrderId,
};
use civic_host::http::{HttpRequest, HttpResponse};
use civic_host::{Credential, Host, HostConfig, HostError};
use civic_store::MemoryStore;
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const NOW: i64 = 1_800_000_000;
const OPERATOR: &str = "operator";
const FOUNDER: &str = "alice";
const WORKER: &str = "bob";
const VERIFIER: &str = "carol";

// ----------------------------------------------------------------
// Fixtures: the two §31 deployments as configuration.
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

/// One hosted deployment serving both reference tenants:
/// credentials + bindings for the operator and the slice cast
/// in each tenant, bootstrap grants for both, host routes for
/// both. Nothing else differs between the tenants.
fn reference_config() -> HostConfig {
    let specs = [cute_city(), neutral()];
    let mut credentials = Vec::new();
    let mut bindings = Vec::new();
    let mut bootstrap_grants = Vec::new();
    let mut host_routes = BTreeMap::new();
    for spec in &specs {
        bootstrap_grants.push(operator_grant(spec));
        host_routes.insert(spec.host.to_string(), TenantId::new(spec.tenant_id));
        for person in [OPERATOR, FOUNDER, WORKER, VERIFIER] {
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

fn reference_host() -> Host<MemoryStore> {
    Host::start(MemoryStore::new(), reference_config()).expect("reference host starts")
}

// ----------------------------------------------------------------
// HTTP helpers (handler-level; one socket test below the line).
// ----------------------------------------------------------------

fn request(
    method: &str,
    path: &str,
    token: Option<&str>,
    host: Option<&str>,
    body: Vec<u8>,
) -> HttpRequest {
    let mut headers = vec![("host".to_string(), host.unwrap_or("localhost").to_string())];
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
    who: Option<&str>,
    command: &Command,
) -> (u16, ExecutionOutcome) {
    let path = format!("/t/{}/commands", spec.tenant_id);
    let tok = who.map(|p| token(spec, p));
    let resp = host.handle(
        &request(
            "POST",
            &path,
            tok.as_deref(),
            None,
            serde_json::to_vec(command).expect("command serializes"),
        ),
        NOW,
    );
    let outcome: ExecutionOutcome =
        serde_json::from_slice(&resp.body).expect("response is an ExecutionOutcome projection");
    (resp.status, outcome)
}

fn expect_executed(outcome: &ExecutionOutcome, what: &str) -> Receipt {
    match outcome {
        ExecutionOutcome::Executed(r) => r.clone(),
        other => panic!("{what}: expected Executed, got {other:?}"),
    }
}

fn get_receipts(host: &Host<MemoryStore>, spec: &Spec, who: &str) -> (u16, Vec<Receipt>) {
    let path = format!("/t/{}/receipts", spec.tenant_id);
    let tok = token(spec, who);
    let resp = host.handle(&request("GET", &path, Some(&tok), None, Vec::new()), NOW);
    let receipts: Vec<Receipt> = serde_json::from_slice(&resp.body).unwrap_or_default();
    (resp.status, receipts)
}

/// The §33 workflow as an HTTP command stream — the same
/// commands, ids, and order as the in-process slice
/// (civic-store/tests/common), sent as serde projections.
fn run_slice_http(host: &Host<MemoryStore>, spec: &Spec) -> Vec<ReceiptEvent> {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let mut events = Vec::new();
    let mut step = |who: Option<&str>, cmd: Command, what: &str| {
        let (_, outcome) = post_command(host, spec, who, &cmd);
        events.push(expect_executed(&outcome, what).event);
    };

    step(
        Some(OPERATOR),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(tenant_config(spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    for person in [FOUNDER, WORKER, VERIFIER] {
        step(
            Some(FOUNDER),
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
            "create person",
        );
    }
    step(
        Some(FOUNDER),
        Command::CreateOrganization {
            tenant: tid.clone(),
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
        "create organization",
    );
    for (membership, person) in [
        ("m-alice", FOUNDER),
        ("m-bob", WORKER),
        ("m-carol", VERIFIER),
    ] {
        step(
            Some(FOUNDER),
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                person: PersonId::new(person),
                organization: OrganizationId::new("org-1"),
            },
            "grant membership",
        );
    }
    for (membership, role) in [("m-bob", spec.worker_role), ("m-carol", spec.verifier_role)] {
        step(
            Some(FOUNDER),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                role: role.to_string(),
                expected_revision: Revision(1),
            },
            "assign role",
        );
    }
    step(
        Some(FOUNDER),
        Command::CreateProject {
            tenant: tid.clone(),
            project: ProjectId::new("p-1"),
            organization: OrganizationId::new("org-1"),
            name: "Project One".to_string(),
        },
        "create project",
    );
    step(
        Some(FOUNDER),
        Command::CreateWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            project: ProjectId::new("p-1"),
            title: "Do the thing".to_string(),
        },
        "create work order",
    );
    step(
        Some(FOUNDER),
        Command::AssignWorkOrder {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            work_order: WorkOrderId::new("wo-1"),
            assignee: PersonId::new(WORKER),
        },
        "assign work order",
    );
    step(
        Some(WORKER),
        Command::AcceptAssignment {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(1),
        },
        "accept assignment",
    );
    step(
        Some(WORKER),
        Command::CompleteWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(2),
        },
        "complete work order",
    );
    step(
        Some(VERIFIER),
        Command::VerifyWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            expected_revision: Revision(3),
        },
        "verify work order",
    );
    events
}

fn expected_chain() -> Vec<ReceiptEvent> {
    use ReceiptEvent::*;
    vec![
        TenantCreated,
        PersonCreated,
        PersonCreated,
        PersonCreated,
        OrganizationCreated,
        MembershipGranted,
        MembershipGranted,
        MembershipGranted,
        RoleGranted,
        RoleGranted,
        ProjectCreated,
        WorkOrderCreated,
        AssignmentCreated,
        AssignmentAccepted,
        WorkOrderCompleted,
        WorkOrderVerified,
    ]
}

/// Create just the tenant (operator step of the slice).
fn create_tenant(host: &Host<MemoryStore>, spec: &Spec) {
    let (_, outcome) = post_command(
        host,
        spec,
        Some(OPERATOR),
        &Command::CreateTenant {
            tenant: TenantId::new(spec.tenant_id),
            configuration: Box::new(tenant_config(spec)),
            founder: PersonId::new(FOUNDER),
        },
    );
    expect_executed(&outcome, "create tenant");
}

// ----------------------------------------------------------------
// The §33 slice, over the wire, both reference deployments.
// ----------------------------------------------------------------

#[test]
fn slice_over_http_two_tenants_identical_chains() {
    let host = reference_host();
    let cc = cute_city();
    let nt = neutral();

    let events_cc = run_slice_http(&host, &cc);
    let events_nt = run_slice_http(&host, &nt);
    assert_eq!(events_cc, expected_chain(), "cute city chain over HTTP");
    assert_eq!(events_nt, expected_chain(), "neutral chain over HTTP");
    assert_eq!(events_cc, events_nt, "the two deployments diverged");

    // Each tenant's export, fetched over HTTP by its own
    // founder, carries exactly its slice — and verifies
    // against the full chain.
    let full = host.kernel_receipts();
    assert_eq!(verify_chain(&full), Ok(32), "full chain over both tenants");
    for spec in [&cc, &nt] {
        let (status, export) = get_receipts(&host, spec, FOUNDER);
        assert_eq!(status, 200, "receipt export for {}", spec.tenant_id);
        assert_eq!(export.len(), 16);
        assert_eq!(
            verify_tenant_export(&full, &export, &TenantId::new(spec.tenant_id)),
            Ok(16),
            "tenant export verifies for {}",
            spec.tenant_id
        );
    }
}

// ----------------------------------------------------------------
// F-01 at the deployment boundary.
// ----------------------------------------------------------------

#[test]
fn unknown_tenant_selector_is_kernel_denied_and_store_unchanged() {
    let host = reference_host();
    let digest_before = host.store_digest();
    // A perfectly good credential (cute city's operator) and a
    // well-formed command — for a tenant that does not exist.
    // The host builds the request; the KERNEL denies stage 1.
    let resp = host.handle(
        &request(
            "POST",
            "/t/ghost-town/commands",
            Some(&token(&cute_city(), OPERATOR)),
            None,
            serde_json::to_vec(&Command::CreatePerson {
                tenant: TenantId::new("ghost-town"),
                person: PersonId::new("mallory"),
                display_name: "Mallory".to_string(),
            })
            .expect("command serializes"),
        ),
        NOW,
    );
    assert_eq!(resp.status, 403);
    let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::UnknownTenant),
        "unknown tenant must be the kernel's own stage-1 denial"
    );
    assert_eq!(
        host.store_digest(),
        digest_before,
        "ST-01 at the boundary: the store, receipts included, is byte-identical"
    );
    assert!(host.kernel_receipts().is_empty());
}

#[test]
fn missing_and_ambiguous_selectors_never_construct_a_command() {
    let host = reference_host();
    let cc = cute_city();
    create_tenant(&host, &cc);
    let digest_before = host.store_digest();
    let receipts_before = host.kernel_receipts().len();
    let cmd = serde_json::to_vec(&Command::CreatePerson {
        tenant: TenantId::new(cc.tenant_id),
        person: PersonId::new("mallory"),
        display_name: "Mallory".to_string(),
    })
    .expect("command serializes");
    let tok = token(&cc, FOUNDER);

    // Missing: no path prefix, Host not in the route table.
    let resp = host.handle(
        &request(
            "POST",
            "/commands",
            Some(&tok),
            Some("unmapped.example"),
            cmd.clone(),
        ),
        NOW,
    );
    assert_eq!(resp.status, 403);
    let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::MissingTenant),
        "no selector anywhere => MissingTenant, rendered before any Request exists"
    );

    // Ambiguous: path says cute-city, Host route says neutral.
    let resp = host.handle(
        &request(
            "POST",
            "/t/cute-city/commands",
            Some(&tok),
            Some(neutral().host),
            cmd.clone(),
        ),
        NOW,
    );
    assert_eq!(resp.status, 403);
    let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::AmbiguousTenant),
        "two selectors that disagree => AmbiguousTenant"
    );

    // Neither attempt receipted or mutated anything: both died
    // at the transport, before a Request could be constructed.
    assert_eq!(host.store_digest(), digest_before);
    assert_eq!(host.kernel_receipts().len(), receipts_before);

    // Agreeing selectors pass selection — and then the kernel
    // still decides: no token on this request, so stage 2
    // denies Unauthenticated (receipted, on the tenant chain).
    let resp = host.handle(
        &request("POST", "/t/cute-city/commands", None, Some(cc.host), cmd),
        NOW,
    );
    let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::Unauthenticated),
        "agreeing selectors reach the kernel; the kernel still denies"
    );
}

#[test]
fn host_header_alone_selects_the_tenant() {
    let host = reference_host();
    let cc = cute_city();
    // No /t/ prefix at all: the Host route table is the only
    // selector, exactly the source's shape — except the table
    // has no fallback row.
    let cmd = serde_json::to_vec(&Command::CreateTenant {
        tenant: TenantId::new(cc.tenant_id),
        configuration: Box::new(tenant_config(&cc)),
        founder: PersonId::new(FOUNDER),
    })
    .expect("command serializes");
    let resp = host.handle(
        &request(
            "POST",
            "/commands",
            Some(&token(&cc, OPERATOR)),
            Some(cc.host),
            cmd,
        ),
        NOW,
    );
    assert_eq!(resp.status, 200, "host-selected tenant creation executes");
    let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
    expect_executed(&outcome, "create tenant via host route");
}

// ----------------------------------------------------------------
// F-02 at the deployment boundary: config absence narrows to zero.
// ----------------------------------------------------------------

#[test]
fn host_without_auth_material_refuses_to_start() {
    // Zero credentials: no degraded mode exists to start in.
    let mut config = reference_config();
    config.credentials.clear();
    assert_eq!(
        Host::start(MemoryStore::new(), config).err(),
        Some(HostError::NoAuthMaterial),
        "a host with no auth material refuses to start"
    );

    // A credential naming a binding the deployment does not
    // provision: dangling auth material, refused at startup —
    // not discovered later as a mysterious permission.
    let mut config = reference_config();
    config.credentials.push(Credential {
        token: "tok-dangling".to_string(),
        tenant: TenantId::new("cute-city"),
        binding: "bind-ghost".to_string(),
        provider: "local".to_string(),
        assurance: IdentityAssurance::LocalAccount,
    });
    assert!(matches!(
        Host::start(MemoryStore::new(), config).err(),
        Some(HostError::DanglingCredential { .. })
    ));

    // Duplicate tokens are a configuration error, not a
    // first-match-wins race.
    let mut config = reference_config();
    let dup = config.credentials[0].clone();
    config.credentials.push(dup);
    assert_eq!(
        Host::start(MemoryStore::new(), config).err(),
        Some(HostError::DuplicateCredential)
    );

    // The credentials field itself is not optional in the
    // config format: a config file without it does not parse,
    // so the binary exits before binding a socket.
    let parsed: Result<HostConfig, _> = serde_json::from_str(r#"{"bind_addr":"127.0.0.1:0"}"#);
    assert!(parsed.is_err(), "config without credentials must not parse");
}

#[test]
fn unauthenticated_requests_accept_zero_mutations() {
    let host = reference_host();
    let cc = cute_city();
    create_tenant(&host, &cc);

    let cmd = Command::CreatePerson {
        tenant: TenantId::new(cc.tenant_id),
        person: PersonId::new(FOUNDER),
        display_name: "Alice".to_string(),
    };
    // No header at all, and a garbage token: both reach the
    // kernel as NO principal, and the kernel's answer is the
    // receipted Unauthenticated denial.
    for who in [None, Some("tok-forged-nonsense")] {
        let path = format!("/t/{}/commands", cc.tenant_id);
        let resp = host.handle(
            &request(
                "POST",
                &path,
                who,
                None,
                serde_json::to_vec(&cmd).expect("command serializes"),
            ),
            NOW,
        );
        assert_eq!(resp.status, 403);
        let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
        assert_eq!(
            outcome,
            ExecutionOutcome::Denied(DenyReason::Unauthenticated)
        );
    }

    // The chain shows exactly what happened: the tenant's
    // creation and two denials. No PersonCreated snuck in.
    let events: Vec<ReceiptEvent> = host.kernel_receipts().iter().map(|r| r.event).collect();
    assert_eq!(
        events,
        vec![
            ReceiptEvent::TenantCreated,
            ReceiptEvent::AuthorizationDenied,
            ReceiptEvent::AuthorizationDenied,
        ]
    );

    // And the legitimate founder command still executes —
    // the denials corrupted nothing.
    let (_, outcome) = post_command(&host, &cc, Some(FOUNDER), &cmd);
    expect_executed(&outcome, "founder creates herself after the denials");
}

// ----------------------------------------------------------------
// §28 isolation over HTTP: forgery, ID substitution, read gates.
// ----------------------------------------------------------------

#[test]
fn cross_tenant_forgery_and_id_substitution_denied_over_http() {
    let host = reference_host();
    let cc = cute_city();
    let nt = neutral();
    // Cute City runs its full slice (so wo-1 exists there);
    // Neutral is booted only as far as a project.
    run_slice_http(&host, &cc);
    create_tenant(&host, &nt);
    for person in [FOUNDER, WORKER, VERIFIER] {
        let (_, o) = post_command(
            &host,
            &nt,
            Some(FOUNDER),
            &Command::CreatePerson {
                tenant: TenantId::new(nt.tenant_id),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
        );
        expect_executed(&o, "neutral create person");
    }
    let (_, o) = post_command(
        &host,
        &nt,
        Some(FOUNDER),
        &Command::CreateOrganization {
            tenant: TenantId::new(nt.tenant_id),
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
    );
    expect_executed(&o, "neutral create organization");
    let (_, o) = post_command(
        &host,
        &nt,
        Some(FOUNDER),
        &Command::CreateProject {
            tenant: TenantId::new(nt.tenant_id),
            project: ProjectId::new("p-1"),
            organization: OrganizationId::new("org-1"),
            name: "Project One".to_string(),
        },
    );
    expect_executed(&o, "neutral create project");

    // FORGERY: cute city's founder credential, neutral's
    // selector. The principal resolves — bound to cute city —
    // and the kernel denies at stage 2. Neutral's chain gains
    // a receipted denial and nothing else.
    let neutral_before = get_receipts(&host, &nt, FOUNDER).1.len();
    let path = format!("/t/{}/commands", nt.tenant_id);
    let resp = host.handle(
        &request(
            "POST",
            &path,
            Some(&token(&cc, FOUNDER)),
            None,
            serde_json::to_vec(&Command::CreatePerson {
                tenant: TenantId::new(nt.tenant_id),
                person: PersonId::new("mallory"),
                display_name: "Mallory".to_string(),
            })
            .expect("command serializes"),
        ),
        NOW,
    );
    assert_eq!(resp.status, 403);
    let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::PrincipalBoundElsewhere),
        "tenant A credentials + tenant B selector => stage-2 denial"
    );
    let neutral_after = get_receipts(&host, &nt, FOUNDER).1;
    assert_eq!(neutral_after.len(), neutral_before + 1);
    assert_eq!(
        neutral_after.last().map(|r| r.event),
        Some(ReceiptEvent::AuthorizationDenied)
    );

    // RECEIPT GATE: cute city's founder may not export
    // neutral's chain — the host gate denies before the kernel
    // method runs.
    let path = format!("/t/{}/receipts", nt.tenant_id);
    let resp = host.handle(
        &request("GET", &path, Some(&token(&cc, FOUNDER)), None, Vec::new()),
        NOW,
    );
    assert_eq!(resp.status, 403);
    let outcome: ExecutionOutcome = serde_json::from_slice(&resp.body).expect("outcome body");
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::PrincipalBoundElsewhere)
    );

    // ID SUBSTITUTION (§28's named hostile test): neutral's
    // own founder, in neutral's own tenant, naming cute city's
    // work order. Not a failed lookup — a boundary violation.
    let (_, outcome) = post_command(
        &host,
        &nt,
        Some(FOUNDER),
        &Command::AssignWorkOrder {
            tenant: TenantId::new(nt.tenant_id),
            assignment: AssignmentId::new("a-x"),
            work_order: WorkOrderId::new("wo-1"),
            assignee: PersonId::new(WORKER),
        },
    );
    match outcome {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(cc.tenant_id));
            assert_eq!(v.context_tenant, TenantId::new(nt.tenant_id));
        }
        other => panic!("expected BoundaryViolation, got {other:?}"),
    }
}

#[test]
fn published_content_reads_through_the_kernel_question_over_http() {
    let host = reference_host();
    let cc = cute_city();
    let nt = neutral();
    run_slice_http(&host, &cc);
    create_tenant(&host, &nt);

    let tid = TenantId::new(cc.tenant_id);
    let (_, o) = post_command(
        &host,
        &cc,
        Some(FOUNDER),
        &Command::CreateDocument {
            tenant: tid.clone(),
            document: ContentDocumentId::new("doc-1"),
            kind: "page".to_string(),
            title: "Welcome".to_string(),
            author: PersonId::new(FOUNDER),
            sections: vec![ContentSection {
                key: "body".to_string(),
                heading: String::new(),
                body: "hello from cute city".to_string(),
            }],
        },
    );
    expect_executed(&o, "create document");
    let (_, o) = post_command(
        &host,
        &cc,
        Some(FOUNDER),
        &Command::PublishDocument {
            tenant: tid,
            document: ContentDocumentId::new("doc-1"),
            content_revision: 1,
            expected_revision: Revision(1),
        },
    );
    expect_executed(&o, "publish document");

    let get_content = |path_tenant: &str, who: &Spec, person: &str| -> HttpResponse {
        let path = format!("/t/{path_tenant}/content/doc-1");
        host.handle(
            &request("GET", &path, Some(&token(who, person)), None, Vec::new()),
            NOW,
        )
    };

    // The publisher's own tenant reads it: Granted, with the
    // published revision's body — through published_content,
    // not through any store access in the host.
    let resp = get_content(cc.tenant_id, &cc, FOUNDER);
    assert_eq!(resp.status, 200);
    let outcome: ReadOutcome<civic_core::ContentRevision> =
        serde_json::from_slice(&resp.body).expect("read outcome body");
    match outcome {
        ReadOutcome::Granted(rev) => {
            assert_eq!(rev.sections[0].body, "hello from cute city");
        }
        other => panic!("expected Granted, got {other:?}"),
    }

    // Neutral's founder asking under CUTE CITY's selector:
    // the principal is bound elsewhere — denied by the read
    // context before any document is named.
    let resp = get_content(cc.tenant_id, &nt, FOUNDER);
    assert_eq!(resp.status, 403);
    let outcome: ReadOutcome<civic_core::ContentRevision> =
        serde_json::from_slice(&resp.body).expect("read outcome body");
    assert_eq!(
        outcome,
        ReadOutcome::Denied(DenyReason::PrincipalBoundElsewhere)
    );

    // Neutral's founder asking under NEUTRAL's selector for
    // cute city's document id: a boundary violation, not an
    // empty result.
    let resp = get_content(nt.tenant_id, &nt, FOUNDER);
    assert_eq!(resp.status, 403);
    let outcome: ReadOutcome<civic_core::ContentRevision> =
        serde_json::from_slice(&resp.body).expect("read outcome body");
    match outcome {
        ReadOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(cc.tenant_id));
        }
        other => panic!("expected BoundaryViolation, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// Over a real socket.
// ----------------------------------------------------------------

#[test]
fn host_serves_the_slice_entry_over_a_real_socket() {
    let host = Arc::new(reference_host());
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let serving = Arc::clone(&host);
    std::thread::spawn(move || {
        let _ = serving.serve(listener);
    });

    fn roundtrip(addr: std::net::SocketAddr, raw: &str) -> String {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream.write_all(raw.as_bytes()).expect("write request");
        let mut out = String::new();
        stream.read_to_string(&mut out).expect("read response");
        out
    }

    let health = roundtrip(addr, "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(
        health.starts_with("HTTP/1.1 200"),
        "health over socket: {health}"
    );

    let cc = cute_city();
    let body = serde_json::to_string(&Command::CreateTenant {
        tenant: TenantId::new(cc.tenant_id),
        configuration: Box::new(tenant_config(&cc)),
        founder: PersonId::new(FOUNDER),
    })
    .expect("command serializes");
    let raw = format!(
        "POST /t/{}/commands HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        cc.tenant_id,
        token(&cc, OPERATOR),
        body.len(),
        body
    );
    let resp = roundtrip(addr, &raw);
    assert!(
        resp.starts_with("HTTP/1.1 200"),
        "create tenant over socket: {resp}"
    );
    assert!(
        resp.contains("TenantCreated"),
        "receipt over socket: {resp}"
    );

    // F-01 over the wire: a tenant that does not exist.
    let body = serde_json::to_string(&Command::CreatePerson {
        tenant: TenantId::new("ghost-town"),
        person: PersonId::new("mallory"),
        display_name: "Mallory".to_string(),
    })
    .expect("command serializes");
    let raw = format!(
        "POST /t/ghost-town/commands HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        token(&cc, OPERATOR),
        body.len(),
        body
    );
    let resp = roundtrip(addr, &raw);
    assert!(
        resp.starts_with("HTTP/1.1 403"),
        "ghost tenant over socket: {resp}"
    );
    assert!(
        resp.contains("UnknownTenant"),
        "kernel denial over socket: {resp}"
    );
}

// ----------------------------------------------------------------
// Follow-up 12: the lock-time reduction, raced. The receipts
// handler snapshots the chain under the lock and serialises
// after releasing it; principal resolution is startup state
// and never takes the lock. What must not change, proven here
// under concurrency: every export is a coherent snapshot — a
// prefix of the tenant's final chain — every command executes
// exactly once, and the bad-credential denial keeps its typed
// verdict (and its receipt) while racing real work.
// ----------------------------------------------------------------

#[test]
fn receipts_export_races_commands_and_stays_a_coherent_snapshot() {
    let host = Arc::new(reference_host());
    let cc = cute_city();
    create_tenant(&host, &cc);

    const WRITERS: usize = 4;
    const PER_WRITER: usize = 20;
    const EXPORTERS: usize = 2;
    const PER_EXPORTER: usize = 20;
    const DENIALS: usize = 20;

    let mut handles = Vec::new();

    // Writers: distinct persons, founder-created, all must
    // execute exactly once.
    for w in 0..WRITERS {
        let host = Arc::clone(&host);
        handles.push(std::thread::spawn(move || {
            for i in 0..PER_WRITER {
                let (_, outcome) = post_command(
                    &host,
                    &cute_city(),
                    Some(FOUNDER),
                    &Command::CreatePerson {
                        tenant: TenantId::new("cute-city"),
                        person: PersonId::new(format!("racer-{w}-{i}")),
                        display_name: format!("Racer {w} {i}"),
                    },
                );
                expect_executed(&outcome, "raced create person");
            }
        }));
    }

    // Exporters: every snapshot taken mid-race must be a
    // tenant-pure, seq-ordered prefix of the final chain.
    let snapshots = Arc::new(std::sync::Mutex::new(Vec::new()));
    for _ in 0..EXPORTERS {
        let host = Arc::clone(&host);
        let snapshots = Arc::clone(&snapshots);
        handles.push(std::thread::spawn(move || {
            for _ in 0..PER_EXPORTER {
                let (status, export) = get_receipts(&host, &cute_city(), FOUNDER);
                assert_eq!(status, 200, "raced export status");
                assert!(
                    export
                        .iter()
                        .all(|r| r.tenant == TenantId::new("cute-city")),
                    "export is tenant-pure"
                );
                assert!(
                    export.windows(2).all(|p| p[0].seq < p[1].seq),
                    "export is in chain order"
                );
                snapshots.lock().expect("snapshot lock").push(export);
            }
        }));
    }

    // The denial path, racing: a bogus credential is denied
    // Unauthenticated, receipted, every time — resolution
    // being lock-free changed the queueing, not the verdict.
    {
        let host = Arc::clone(&host);
        handles.push(std::thread::spawn(move || {
            for i in 0..DENIALS {
                let path = "/t/cute-city/commands".to_string();
                let cmd = Command::CreatePerson {
                    tenant: TenantId::new("cute-city"),
                    person: PersonId::new(format!("mallory-{i}")),
                    display_name: "Mallory".to_string(),
                };
                let resp = host.handle(
                    &request(
                        "POST",
                        &path,
                        Some("tok-bogus"),
                        None,
                        serde_json::to_vec(&cmd).expect("command serializes"),
                    ),
                    NOW,
                );
                assert_eq!(resp.status, 403, "raced denial status");
                let outcome: ExecutionOutcome =
                    serde_json::from_slice(&resp.body).expect("denial projection");
                assert!(
                    matches!(
                        outcome,
                        ExecutionOutcome::Denied(DenyReason::Unauthenticated)
                    ),
                    "raced denial verdict: {outcome:?}"
                );
            }
        }));
    }

    for h in handles {
        h.join().expect("racer thread");
    }

    // Chain accounting closes exactly: tenant + writers'
    // persons + receipted denials, nothing lost or doubled.
    let expected = 1 + WRITERS * PER_WRITER + DENIALS;
    let full = host.kernel_receipts();
    assert_eq!(verify_chain(&full), Ok(expected as u64), "final chain");
    let (status, final_export) = get_receipts(&host, &cc, FOUNDER);
    assert_eq!(status, 200);
    assert_eq!(final_export.len(), expected, "final export length");
    assert_eq!(
        verify_tenant_export(&full, &final_export, &TenantId::new("cute-city")),
        Ok(expected as u64),
        "final export verifies"
    );
    // Every mid-race snapshot is a prefix of the final chain:
    // the snapshot semantics survived the serialisation moving
    // outside the lock.
    let snapshots = snapshots.lock().expect("snapshot lock");
    assert_eq!(snapshots.len(), EXPORTERS * PER_EXPORTER);
    for snap in snapshots.iter() {
        assert!(
            final_export.starts_with(snap),
            "snapshot of {} receipts is a prefix of the final {}",
            snap.len(),
            final_export.len()
        );
    }
}

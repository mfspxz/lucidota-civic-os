//! Phase 9 — the Local Pals reference deployment (§31-C)
//! over the hosted surface: ONE tenant, ONE machine, the
//! append-log store as the durable source of truth.
//!
//! Phase 8's journal named this exact combination —
//! host-over-append-log — as untested and owed here. The
//! proofs:
//!
//! - the §33 slice runs over HTTP against the local tenant,
//!   the host process state is dropped entirely, the log
//!   replays to a digest-identical store, a restarted host
//!   serves the same receipt chain, and the chain continues;
//! - the deployment contains no second tenant and can name
//!   none: any other tenant is the kernel's stage-1
//!   `UnknownTenant`, leaving the store byte-identical —
//!   offline means the rest of the world is not merely
//!   unreachable, it is not addressable;
//! - a torn log refuses to become a deployment at all: the
//!   open fails with the typed error naming the line, before
//!   any host exists (the binary path exits non-zero on the
//!   same error — main.rs).

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::store::StoreError;
use civic_core::{
    verify_chain, AssignmentId, Command, ContentDocumentId, ContentSection, DenyReason,
    ExecutionOutcome, IdentityAssurance, IdentityBinding, MembershipId, OrganizationId, PersonId,
    ProjectId, Receipt, ReceiptEvent, Revision, RoleDefinition, TenantConfiguration, TenantId,
    WorkOrderId,
};
use civic_host::http::HttpRequest;
use civic_host::{Credential, Host, HostConfig};
use civic_store::AppendLogStore;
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
const TENANT: &str = "local-pals";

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
    "place.create",
    "event.create",
    "content.create",
    "content.revise",
    "content.publish",
    "content.withdraw",
];

fn tenant_config() -> TenantConfiguration {
    let mut vocabulary = BTreeMap::new();
    vocabulary.insert("organization".to_string(), "Crew".to_string());
    TenantConfiguration {
        display_name: "Local Pals".to_string(),
        vocabulary,
        role_definitions: vec![
            RoleDefinition {
                name: "Owner".to_string(),
                capability_actions: ADMIN_ACTIONS.iter().map(|s| s.to_string()).collect(),
                any_subject: true,
            },
            RoleDefinition {
                name: "Member".to_string(),
                capability_actions: vec![
                    "assignment.accept".to_string(),
                    "assignment.decline".to_string(),
                    "workorder.complete".to_string(),
                ],
                any_subject: false,
            },
            RoleDefinition {
                name: "Reviewer".to_string(),
                capability_actions: vec![
                    "workorder.verify".to_string(),
                    "assignment.reject".to_string(),
                ],
                any_subject: true,
            },
        ],
        admin_role: "Owner".to_string(),
        policy: Default::default(),
        settings: BTreeMap::new(),
    }
}

fn operator_grant() -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new(TENANT),
        person: PersonId::new(OPERATOR),
        capability: Capability {
            action: "tenant.create".to_string(),
            object_type: "Tenant".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new(TENANT),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

fn token(person: &str) -> String {
    format!("tok-{TENANT}-{person}")
}

fn binding_id(person: &str) -> String {
    format!("bind-{person}")
}

/// The Local Pals deployment as configuration: credentials
/// and bindings for the operator and the three pals, ALL in
/// the one tenant; no host routes (a local deployment is
/// addressed by path on loopback, not by hostname); bind
/// address is loopback.
fn local_config() -> HostConfig {
    let mut credentials = Vec::new();
    let mut bindings = Vec::new();
    for person in [OPERATOR, FOUNDER, WORKER, VERIFIER] {
        bindings.push(IdentityBinding {
            id: binding_id(person),
            tenant: TenantId::new(TENANT),
            revision: Revision(1),
            person: PersonId::new(person),
            provider: "local".to_string(),
            external_subject: person.to_string(),
        });
        credentials.push(Credential {
            token: token(person),
            tenant: TenantId::new(TENANT),
            binding: binding_id(person),
            provider: "local".to_string(),
            assurance: IdentityAssurance::LocalAccount,
        });
    }
    HostConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        credentials,
        bindings,
        host_routes: BTreeMap::new(),
        bootstrap_grants: vec![operator_grant()],
        stream_kinds: BTreeMap::new(),
        mesh_sync: None,
    }
}

fn log_path(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn local_host(path: &std::path::Path) -> Host<AppendLogStore> {
    let store = AppendLogStore::open(path.to_path_buf()).expect("log opens");
    Host::start(store, local_config()).expect("local host starts")
}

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
    host: &Host<AppendLogStore>,
    tenant: &str,
    who: Option<&str>,
    command: &Command,
) -> (u16, ExecutionOutcome) {
    let path = format!("/t/{tenant}/commands");
    let tok = who.map(token);
    let resp = host.handle(
        &request(
            "POST",
            &path,
            tok.as_deref(),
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

/// The §33 workflow over HTTP against the local tenant — the
/// same commands, ids, and order as the in-process slice.
fn run_slice_http(host: &Host<AppendLogStore>) -> Vec<ReceiptEvent> {
    let tid = TenantId::new(TENANT);
    let mut events = Vec::new();
    let mut step = |who: Option<&str>, cmd: Command, what: &str| {
        let (_, outcome) = post_command(host, TENANT, who, &cmd);
        events.push(expect_executed(&outcome, what).event);
    };
    step(
        Some(OPERATOR),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(tenant_config()),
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
    for (membership, role) in [("m-bob", "Member"), ("m-carol", "Reviewer")] {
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

#[test]
fn local_pals_over_append_log_survives_restart() {
    let path = log_path("local-host-restart");
    let host = local_host(&path);
    let events = run_slice_http(&host);
    assert_eq!(events.len(), 16, "the slice ran over HTTP");
    // One Phase 7 command on top, so the log carries more
    // than the slice's entity families.
    let (_, outcome) = post_command(
        &host,
        TENANT,
        Some(FOUNDER),
        &Command::CreateDocument {
            tenant: TenantId::new(TENANT),
            document: ContentDocumentId::new("doc-1"),
            kind: "page".to_string(),
            title: "Welcome".to_string(),
            author: PersonId::new(FOUNDER),
            sections: vec![ContentSection {
                key: "intro".to_string(),
                heading: String::new(),
                body: "Local only, and proud of it.".to_string(),
            }],
        },
    );
    expect_executed(&outcome, "create document");
    let receipts_before = host.kernel_receipts();
    assert_eq!(verify_chain(&receipts_before), Ok(17));
    let digest_before = host.store_digest();
    drop(host);

    // The log alone reproduces the state: replay digest-equal
    // BEFORE any rebind (bootstrap grants are additive at
    // bind — comparing after a restart would measure the
    // grants twice, the Phase 3 lesson).
    let replayed = AppendLogStore::open(path.clone()).expect("log replays");
    assert_eq!(replayed.digest(), digest_before, "replay diverged");
    drop(replayed);

    // Restart the deployment over the same file.
    let host = local_host(&path);
    let receipts_after = host.kernel_receipts();
    assert_eq!(
        receipts_after, receipts_before,
        "chain changed across restart"
    );
    assert_eq!(verify_chain(&receipts_after), Ok(17));
    // The tenant-gated HTTP export agrees.
    let resp = host.handle(
        &request(
            "GET",
            &format!("/t/{TENANT}/receipts"),
            Some(&token(FOUNDER)),
            Vec::new(),
        ),
        NOW,
    );
    assert_eq!(resp.status, 200);
    let exported: Vec<Receipt> = serde_json::from_slice(&resp.body).expect("export parses");
    assert_eq!(exported, receipts_before);

    // The restarted deployment is live: a new command
    // executes and the chain continues.
    let (_, outcome) = post_command(
        &host,
        TENANT,
        Some(FOUNDER),
        &Command::CreatePlace {
            tenant: TenantId::new(TENANT),
            place: civic_core::PlaceId::new("place-1"),
            name: "The Hall".to_string(),
        },
    );
    expect_executed(&outcome, "post-restart place");
    assert_eq!(verify_chain(&host.kernel_receipts()), Ok(18));

    // And it serves on a real loopback socket.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let serving = Arc::new(host);
    let thread_host = Arc::clone(&serving);
    std::thread::spawn(move || {
        let _ = thread_host.serve(listener);
    });
    let mut stream = TcpStream::connect(addr).expect("connect loopback");
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .expect("write request");
    let mut buf = String::new();
    stream.read_to_string(&mut buf).expect("read response");
    assert!(buf.contains("ok"), "health over the socket: {buf}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn local_deployment_has_no_second_tenant() {
    // By construction: every credential and binding in the
    // deployment configuration names the one tenant.
    let config = local_config();
    assert!(config
        .credentials
        .iter()
        .all(|c| c.tenant == TenantId::new(TENANT)));
    assert!(config
        .bindings
        .iter()
        .all(|b| b.tenant == TenantId::new(TENANT)));
    assert!(config.host_routes.is_empty());

    let path = log_path("local-one-tenant");
    let host = local_host(&path);
    let (_, outcome) = post_command(
        &host,
        TENANT,
        Some(OPERATOR),
        &Command::CreateTenant {
            tenant: TenantId::new(TENANT),
            configuration: Box::new(tenant_config()),
            founder: PersonId::new(FOUNDER),
        },
    );
    expect_executed(&outcome, "create the one tenant");
    let digest = host.store_digest();

    // A command addressed to any other tenant — even with a
    // valid local credential — is the kernel's stage-1
    // UnknownTenant, and the store stays byte-identical
    // (stage-1 denials receipt nothing).
    let (_, outcome) = post_command(
        &host,
        "cute-city",
        Some(FOUNDER),
        &Command::CreatePerson {
            tenant: TenantId::new("cute-city"),
            person: PersonId::new("mallory"),
            display_name: "Mallory".to_string(),
        },
    );
    assert_eq!(outcome, ExecutionOutcome::Denied(DenyReason::UnknownTenant));
    assert_eq!(
        host.store_digest(),
        digest,
        "a ghost tenant changed the store"
    );

    // The receipts of any other tenant are equally
    // unaddressable: the host gate refuses before the kernel
    // method runs.
    let resp = host.handle(
        &request(
            "GET",
            "/t/neutral-community/receipts",
            Some(&token(FOUNDER)),
            Vec::new(),
        ),
        NOW,
    );
    assert_eq!(resp.status, 403);
    let outcome: ExecutionOutcome =
        serde_json::from_slice(&resp.body).expect("denial renders as an outcome");
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::PrincipalBoundElsewhere)
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn local_host_cannot_start_over_a_torn_log() {
    let path = log_path("local-torn");
    let host = local_host(&path);
    let (_, outcome) = post_command(
        &host,
        TENANT,
        Some(OPERATOR),
        &Command::CreateTenant {
            tenant: TenantId::new(TENANT),
            configuration: Box::new(tenant_config()),
            founder: PersonId::new(FOUNDER),
        },
    );
    expect_executed(&outcome, "create tenant");
    drop(host);

    // The crash: a torn append after the last whole line.
    let text = std::fs::read_to_string(&path).expect("log readable");
    let lines = text.lines().count();
    let mut bytes = text.into_bytes();
    bytes.extend_from_slice(b"{\"op\":\"put_person\",\"entity\":{\"id\":\"x");
    std::fs::write(&path, bytes).expect("write torn log");

    // The open is the gate: no store, no host, no partial
    // state — and the error names the torn line.
    let err = match AppendLogStore::open(path.clone()) {
        Ok(_) => panic!("a torn log must not open"),
        Err(e) => e,
    };
    match &err {
        StoreError::CorruptLog { line, .. } => {
            assert_eq!(*line, lines + 1, "the torn line is named")
        }
        other => panic!("expected CorruptLog, got {other:?}"),
    }
    let _ = std::fs::remove_file(&path);
}

//! Follow-up 11: the rendered skin — mission §38's open
//! product item ("there is no rendered diorama skin;
//! nobody can *look* at Cute City yet").
//!
//! The proofs, in order:
//! - the §33-style slice, played on the Cute City tenant
//!   from its World Pack, projects and renders: the page
//!   carries the slice's people, organizations under the
//!   pack's own noun, projects, the verified work order,
//!   places, the scheduled event, the published page's
//!   body, and the radio stream — by name;
//! - rendering is a pure read: the store digest and the
//!   receipt count are byte-identical across a render,
//!   and two renders of the same snapshot are the same
//!   page;
//! - the page has no mutation surface: no form, no
//!   script, no external reference, no link that is not
//!   an in-page fragment, and none of the kernel's
//!   command vocabulary anywhere in it;
//! - snapshot text is escaped: tenant data that looks
//!   like markup renders as text, never as markup;
//! - the no-authority claim is mechanical, not prose:
//!   the crate's dependency section names exactly one
//!   crate — the projection crate — and the crate's
//!   sources name no kernel, store, or command path.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    AssignmentId, AuthenticatedPrincipal, Command, ContentDocumentId, ContentSection, EventId,
    ExecutionOutcome, IdentityAssurance, Kernel, MembershipId, OrganizationId, PersonId, PlaceId,
    ProjectId, Receipt, Repository, Request, Revision, ScheduleId, TenantId, WorkOrderId,
};
use civic_project::view::{ChainView, CommunityView, EventView, PersonView};
use civic_project::{RadioStream, ReadView, WorldPack};
use civic_skin::render_page;
use civic_store::MemoryStore;
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;

const NOW: i64 = 1_800_000_000;
const OPERATOR: &str = "operator";
const FOUNDER: &str = "alice";
const WORKER: &str = "bob";
const VERIFIER: &str = "carol";

const CUTE_CITY_PACK: &str = include_str!("../../civic-project/packs/cute-city.json");

fn principal(person: &str, tenant: Option<&str>) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::new(
        PersonId::new(person),
        IdentityAssurance::LocalAccount,
        tenant.map(TenantId::new),
    )
}

fn request(tenant: &str, who: Option<AuthenticatedPrincipal>, command: Command) -> Request {
    Request {
        tenant: Some(TenantId::new(tenant)),
        principal: who,
        command,
    }
}

fn exec_ok<S: Repository>(
    kernel: &mut Kernel<S>,
    tenant: &str,
    who: Option<AuthenticatedPrincipal>,
    cmd: Command,
    what: &str,
) -> Receipt {
    match kernel.execute(&request(tenant, who, cmd), NOW) {
        ExecutionOutcome::Executed(r) => r,
        other => panic!("{what}: expected Executed, got {other:?}"),
    }
}

fn operator_grant(tenant: &str) -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new(tenant),
        person: PersonId::new(OPERATOR),
        capability: Capability {
            action: "tenant.create".to_string(),
            object_type: "Tenant".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new(tenant),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

fn sections(body: &str) -> Vec<ContentSection> {
    vec![ContentSection {
        key: "main".to_string(),
        heading: String::new(),
        body: body.to_string(),
    }]
}

/// The §33-style slice over the Cute City pack, to its
/// end state — the same fixture shape as Phase 11's
/// projection suite, extended with the scheduled event
/// and the two announcements the radio test there uses:
/// cast, memberships, roles, a work order carried to
/// Verified, one published page, one event with a
/// schedule, two published announcements.
fn build_slice(pack: &WorldPack) -> Kernel<MemoryStore> {
    let t = pack.tenant_id.as_str();
    let tid = pack.tenant_id();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(t)]).expect("store binds");
    let alice = Some(principal(FOUNDER, Some(t)));

    exec_ok(
        &mut kernel,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(pack.configuration.clone()),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    for person in [FOUNDER, WORKER, VERIFIER] {
        exec_ok(
            &mut kernel,
            t,
            alice.clone(),
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
            "create person",
        );
    }
    for cmd in pack.seed_commands() {
        exec_ok(&mut kernel, t, alice.clone(), cmd, "pack seed command");
    }

    let org = &pack.organizations[0].id;
    for (membership, person) in [
        ("m-alice", FOUNDER),
        ("m-bob", WORKER),
        ("m-carol", VERIFIER),
    ] {
        exec_ok(
            &mut kernel,
            t,
            alice.clone(),
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                person: PersonId::new(person),
                organization: OrganizationId::new(org),
            },
            "grant membership",
        );
    }
    let role_with = |action: &str| {
        pack.configuration
            .role_definitions
            .iter()
            .find(|d| d.capability_actions.iter().any(|a| a == action))
            .map(|d| d.name.clone())
            .unwrap_or_else(|| panic!("pack defines a role carrying {action}"))
    };
    for (membership, role) in [
        ("m-bob", role_with("assignment.accept")),
        ("m-carol", role_with("assignment.reject")),
    ] {
        exec_ok(
            &mut kernel,
            t,
            alice.clone(),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                role,
                expected_revision: Revision(1),
            },
            "assign role",
        );
    }

    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::CreateProject {
            tenant: tid.clone(),
            project: ProjectId::new("p-slice"),
            organization: OrganizationId::new(org),
            name: "Slice Project".to_string(),
        },
        "create slice project",
    );
    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::CreateWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            project: ProjectId::new("p-slice"),
            title: "Do the thing".to_string(),
        },
        "create work order",
    );
    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::AssignWorkOrder {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            work_order: WorkOrderId::new("wo-1"),
            assignee: PersonId::new(WORKER),
        },
        "assign work order",
    );
    exec_ok(
        &mut kernel,
        t,
        Some(principal(WORKER, Some(t))),
        Command::AcceptAssignment {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(1),
        },
        "accept assignment",
    );
    exec_ok(
        &mut kernel,
        t,
        Some(principal(WORKER, Some(t))),
        Command::CompleteWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(2),
        },
        "complete work order",
    );
    exec_ok(
        &mut kernel,
        t,
        Some(principal(VERIFIER, Some(t))),
        Command::VerifyWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            expected_revision: Revision(3),
        },
        "verify work order",
    );

    let page_kind = pack.document_kinds[0].clone();
    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::CreateDocument {
            tenant: tid.clone(),
            document: ContentDocumentId::new("doc-welcome"),
            kind: page_kind,
            title: "Welcome".to_string(),
            author: PersonId::new(FOUNDER),
            sections: sections("Welcome to the community."),
        },
        "create welcome page",
    );
    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::PublishDocument {
            tenant: tid.clone(),
            document: ContentDocumentId::new("doc-welcome"),
            content_revision: 1,
            expected_revision: Revision(1),
        },
        "publish welcome page",
    );

    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::CreateEvent {
            tenant: tid.clone(),
            event: EventId::new("ev-1"),
            title: "Market Day".to_string(),
            place: Some(PlaceId::new("market-square")),
        },
        "create event",
    );
    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::DefineSchedule {
            tenant: tid.clone(),
            schedule: ScheduleId::new("sch-1"),
            event: EventId::new("ev-1"),
            first_start: NOW + 3600,
            interval_days: 7,
            occurrence_count: 4,
            duration_seconds: 3600,
            capacity: Some(10),
        },
        "define schedule",
    );
    for (id, body) in [
        ("ann-1", "First announcement."),
        ("ann-2", "Second announcement."),
    ] {
        exec_ok(
            &mut kernel,
            t,
            alice.clone(),
            Command::CreateDocument {
                tenant: tid.clone(),
                document: ContentDocumentId::new(id),
                kind: "announcement".to_string(),
                title: format!("Announcement {id}"),
                author: PersonId::new(FOUNDER),
                sections: sections(body),
            },
            "create announcement",
        );
        exec_ok(
            &mut kernel,
            t,
            alice.clone(),
            Command::PublishDocument {
                tenant: tid.clone(),
                document: ContentDocumentId::new(id),
                content_revision: 1,
                expected_revision: Revision(1),
            },
            "publish announcement",
        );
    }
    kernel
}

fn cute_city_pack() -> WorldPack {
    WorldPack::from_json(CUTE_CITY_PACK).expect("cute city pack parses")
}

/// Project the slice's end state and render it.
fn render_slice() -> (Kernel<MemoryStore>, WorldPack, String) {
    let pack = cute_city_pack();
    let kernel = build_slice(&pack);
    let reader = principal(FOUNDER, Some(&pack.tenant_id));
    let view = ReadView::new(&kernel);
    let community = view
        .community_view(&pack.tenant_id(), Some(&reader))
        .expect("view projects");
    let stream = view
        .radio_stream(&pack.tenant_id(), Some(&reader), &pack.stream_kinds)
        .expect("stream projects");
    let page = render_page(&community, &stream);
    (kernel, pack, page)
}

#[test]
fn slice_end_state_renders_with_its_people_assignments_and_events_by_name() {
    let (_kernel, _pack, page) = render_slice();

    // The tenant, under its own display name and nouns.
    assert!(page.contains("<h1>Cute City</h1>"), "page:\n{page}");
    assert!(page.contains("City Hall Department"));
    // The slice's people, by name.
    for name in ["alice", "bob", "carol"] {
        assert!(page.contains(name), "missing person {name}:\n{page}");
    }
    // The pack's world and the slice's additions.
    for name in [
        "City Hall",
        "Parks Crew",
        "Winter Shelter Drive",
        "Harbour Cleanup",
        "Slice Project",
        "Harbour Green",
        "Market Square",
        "City Hall Steps",
    ] {
        assert!(page.contains(name), "missing {name}:\n{page}");
    }
    // The assignment, carried to its end state: the work
    // order by title, in the Verified state, on its
    // project.
    assert!(page.contains("Do the thing"));
    assert!(page.contains("Verified"));
    // The event, at its named place, at a readable time:
    // NOW + 3600 = 2027-01-15 09:00 UTC.
    assert!(page.contains("Market Day"));
    assert!(page.contains("2027-01-15 09:00 UTC"));
    // The published page, body and all; both
    // announcements; the radio stream's now/recent and
    // up-next.
    assert!(page.contains("Welcome to the community."));
    assert!(page.contains("First announcement."));
    assert!(page.contains("Second announcement."));
    assert!(page.contains("Now:"));
    assert!(page.contains("Up next:"));
    // The chain summary is honest and the conflicts
    // section stands with its answer.
    assert!(page.contains("receipt chain verifies"));
    assert!(page.contains("No preserved conflicts."));
}

#[test]
fn rendering_is_a_pure_read_and_deterministic() {
    let pack = cute_city_pack();
    let kernel = build_slice(&pack);
    let digest_before = kernel.store().digest();
    let receipts_before = kernel.receipts().expect("receipts").len();

    let reader = principal(FOUNDER, Some(&pack.tenant_id));
    let view = ReadView::new(&kernel);
    let community = view
        .community_view(&pack.tenant_id(), Some(&reader))
        .expect("view projects");
    let stream = view
        .radio_stream(&pack.tenant_id(), Some(&reader), &pack.stream_kinds)
        .expect("stream projects");
    let first = render_page(&community, &stream);
    let second = render_page(&community, &stream);

    assert_eq!(first, second);
    assert_eq!(kernel.store().digest(), digest_before);
    assert_eq!(kernel.receipts().expect("receipts").len(), receipts_before);
}

/// The kernel's command vocabulary: variant names and
/// action strings. None of it may appear in a rendered
/// page — a page that names the command model is a page
/// that gestures at a mutation surface.
const COMMAND_VOCABULARY: &[&str] = &[
    "CreateTenant",
    "CreatePerson",
    "CreateOrganization",
    "CreateProject",
    "CreateWorkOrder",
    "AssignWorkOrder",
    "AcceptAssignment",
    "DeclineAssignment",
    "RejectAssignment",
    "CompleteWorkOrder",
    "VerifyWorkOrder",
    "GrantMembership",
    "AssignRole",
    "CreateDocument",
    "ReviseDocument",
    "PublishDocument",
    "WithdrawDocument",
    "CreateEvent",
    "DefineSchedule",
    "CreatePlace",
    "ResolveConflict",
    "tenant.create",
    "person.create",
    "content.publish",
    "workorder.assign",
];

#[test]
fn rendered_page_has_no_mutation_surface_and_no_command_vocabulary() {
    let (_kernel, _pack, page) = render_slice();

    for forbidden in ["<form", "<script", "http://", "https://", "Bearer"] {
        assert!(
            !page.contains(forbidden),
            "page contains {forbidden}:\n{page}"
        );
    }
    // Every link is an in-page fragment anchor.
    let mut rest = page.as_str();
    while let Some(pos) = rest.find("href=\"") {
        let after = &rest[pos + 6..];
        assert!(after.starts_with('#'), "non-fragment link in page:\n{page}");
        rest = after;
    }
    for word in COMMAND_VOCABULARY {
        assert!(
            !page.contains(word),
            "page contains command vocabulary {word}:\n{page}"
        );
    }
}

#[test]
fn snapshot_text_is_escaped_never_markup() {
    let mut nouns = BTreeMap::new();
    nouns.insert("person".to_string(), "Resident".to_string());
    let view = CommunityView {
        tenant: "cute-city".to_string(),
        display_name: "Cute City".to_string(),
        nouns,
        people: vec![PersonView {
            id: "mallory".to_string(),
            display_name: "<script>alert(1)</script>".to_string(),
            revision: 1,
        }],
        organizations: vec![],
        projects: vec![],
        work_orders: vec![],
        places: vec![],
        events: vec![EventView {
            id: "ev-x".to_string(),
            title: "A & B <Night>".to_string(),
            place: None,
            schedule_first_starts: vec![NOW + 3600],
            revision: 1,
            sync_state: "LocalOnly".to_string(),
        }],
        published_documents: vec![],
        conflicts: vec![],
        chain: ChainView {
            tenant_receipts: 1,
            chain_verified: true,
            head: Some("abc".to_string()),
        },
        digest: "d".repeat(64),
    };
    let stream = RadioStream {
        tenant: "cute-city".to_string(),
        kinds: vec!["announcement".to_string()],
        now: None,
        recent: vec![],
        up_next: vec![],
        digest: "e".repeat(64),
    };

    let page = render_page(&view, &stream);
    assert!(!page.contains("<script>alert(1)</script>"));
    assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(page.contains("A &amp; B &lt;Night&gt;"));
    // The one <script-free page still formats the event's
    // start as a readable time.
    assert!(page.contains("2027-01-15 09:00 UTC"));
    // Silence on the radio renders as silence.
    assert!(page.contains("silence"));
}

#[test]
fn the_crates_only_dependency_is_the_projection_crate() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let manifest = std::fs::read_to_string(format!("{manifest_dir}/Cargo.toml"))
        .expect("crate manifest reads");

    // The [dependencies] section — and only it — names
    // the crates the library target may use.
    let mut in_dependencies = false;
    let mut dependencies: Vec<String> = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_dependencies = line == "[dependencies]";
            continue;
        }
        if in_dependencies && !line.is_empty() && !line.starts_with('#') {
            let name = line.split('=').next().expect("key").trim().to_string();
            dependencies.push(name);
        }
    }
    assert_eq!(
        dependencies,
        vec!["civic-project".to_string()],
        "the skin's library may depend on the projection crate alone"
    );

    // And the sources name no path back to authority: no
    // core or store crate, no kernel type, no execution,
    // no command construction.
    let src =
        std::fs::read_to_string(format!("{manifest_dir}/src/lib.rs")).expect("crate source reads");
    for forbidden in [
        "civic_core",
        "civic_store",
        "civic_host",
        "Kernel",
        ".execute",
        "Command::",
        "&mut",
    ] {
        assert!(
            !src.contains(forbidden),
            "skin source names a forbidden path: {forbidden}"
        );
    }
}

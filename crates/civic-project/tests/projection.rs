//! Phase 11: projections — mission §§25, 26, 31-A, 32
//! (Phase 11), and autopsy row 38 (Radio) in its deferred
//! form.
//!
//! The proofs, in order:
//! - a World Pack loads through the same commands any
//!   tenant uses (no pack-shaped door) and the community
//!   view projects the resulting §33-style state — people,
//!   organizations under the pack's own noun, projects,
//!   a verified work order, published content, a verifying
//!   receipt chain — into one deterministic document;
//! - a projection NEVER mutates: the store digest is
//!   byte-identical across a view run and a stream run,
//!   and two runs of the view are byte-identical values;
//! - the SAME projection code over the neutral pack
//!   renders the neutral world — different tenant, nouns,
//!   roles and kinds, zero code change;
//! - the curated stream is a projection: `now` is the
//!   latest published stream document by chain position,
//!   drafts and non-stream kinds do not appear, and
//!   `up_next` is the scheduled events in start order;
//! - over a mesh fixture after a partition conflict, the
//!   view SURFACES the conflict — open record, entity
//!   posture `Conflicted`, both revisions named — instead
//!   of rendering the tenant as if nothing diverged.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    AssignmentId, AuthenticatedPrincipal, Command, ContentDocumentId, ContentSection, EventId,
    ExecutionOutcome, IdentityAssurance, ImportOutcome, Kernel, MembershipId, NodeId, NodeIdentity,
    OrganizationId, PeerDeclaration, PersonId, PlaceId, ProjectId, Receipt, Repository, Request,
    Revision, RoleDefinition, ScheduleId, TenantConfiguration, TenantId, WorkOrderId,
};
use civic_project::{ReadView, StreamEntry, WorldPack};
use civic_store::MemoryStore;
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;

const NOW: i64 = 1_800_000_000;
const OPERATOR: &str = "operator";
const FOUNDER: &str = "alice";
const WORKER: &str = "bob";
const VERIFIER: &str = "carol";

const CUTE_CITY_PACK: &str = include_str!("../packs/cute-city.json");
const NEUTRAL_PACK: &str = include_str!("../packs/neutral.json");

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

/// Stand one tenant up from its World Pack: provision with
/// the pack's configuration (a deployment act), run the
/// pack's seed commands as the founder, then the §33-style
/// stream — cast, memberships, roles, a project, a work
/// order carried to Verified, and one published page.
/// Every step is an ordinary command through the pipeline;
/// that is the pack-loading claim, exercised rather than
/// asserted.
fn build_from_pack(pack: &WorldPack) -> Kernel<MemoryStore> {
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
    // Role names come from the pack's own definitions —
    // the worker is whichever role carries assignment
    // acceptance, the verifier whichever carries rejection.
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
    kernel
}

fn cute_city_pack() -> WorldPack {
    WorldPack::from_json(CUTE_CITY_PACK).expect("cute city pack parses")
}

fn neutral_pack() -> WorldPack {
    WorldPack::from_json(NEUTRAL_PACK).expect("neutral pack parses")
}

#[test]
fn pack_loads_through_ordinary_commands_and_projects() {
    let pack = cute_city_pack();
    let kernel = build_from_pack(&pack);
    let reader = principal(FOUNDER, Some(&pack.tenant_id));
    let view = ReadView::new(&kernel)
        .community_view(&pack.tenant_id(), Some(&reader))
        .expect("view projects");

    assert_eq!(view.tenant, "cute-city");
    assert_eq!(view.display_name, "Cute City");
    assert_eq!(view.people.len(), 3);
    // The pack's world is in the view, as ordinary entities.
    assert!(view.places.iter().any(|p| p.id == "harbour-green"));
    assert!(view.organizations.iter().any(|o| o.id == "city-hall"));
    assert!(view.projects.iter().any(|p| p.id == "winter-shelter-drive"));
    // Presentation is the pack's data: the noun is resolved
    // from the tenant's vocabulary, not from code.
    assert!(view
        .organizations
        .iter()
        .all(|o| o.noun == "City Hall Department"));
    // The §33-style stream reached its end state.
    let wo = view
        .work_orders
        .iter()
        .find(|w| w.id == "wo-1")
        .expect("slice work order in view");
    assert_eq!(wo.state, "Verified");
    // Published content arrives through the published
    // question, body and all.
    let page = view
        .published_documents
        .iter()
        .find(|d| d.id == "doc-welcome")
        .expect("welcome page published in view");
    assert_eq!(page.kind, "page");
    assert_eq!(page.sections[0].body, "Welcome to the community.");
    // The chain summary is honest: it verifies.
    assert!(view.chain.chain_verified);
    assert!(view.chain.tenant_receipts > 0);
    assert!(view.conflicts.is_empty());
    assert_eq!(view.digest.len(), 64);
}

#[test]
fn projection_never_mutates_and_is_digest_stable() {
    let pack = cute_city_pack();
    let kernel = build_from_pack(&pack);
    let reader = principal(FOUNDER, Some(&pack.tenant_id));
    let digest_before = kernel.store().digest();
    let receipts_before = kernel.receipts().expect("receipts").len();

    let view = ReadView::new(&kernel);
    let first = view
        .community_view(&pack.tenant_id(), Some(&reader))
        .expect("first view");
    let _stream = view
        .radio_stream(&pack.tenant_id(), Some(&reader), &pack.stream_kinds)
        .expect("stream");
    let second = view
        .community_view(&pack.tenant_id(), Some(&reader))
        .expect("second view");

    // Two runs over the same committed state are the same
    // document, byte for byte — digest included.
    assert_eq!(first, second);
    assert_eq!(
        serde_json::to_string(&first).expect("serialise"),
        serde_json::to_string(&second).expect("serialise")
    );
    // And the projection left no trace: no store change,
    // no receipt appended. A read that writes is a
    // mutation wearing a projection's clothes.
    assert_eq!(kernel.store().digest(), digest_before);
    assert_eq!(kernel.receipts().expect("receipts").len(), receipts_before);
}

#[test]
fn same_projection_renders_the_neutral_pack() {
    let pack = neutral_pack();
    let kernel = build_from_pack(&pack);
    let reader = principal(FOUNDER, Some(&pack.tenant_id));
    let view = ReadView::new(&kernel)
        .community_view(&pack.tenant_id(), Some(&reader))
        .expect("view projects");

    assert_eq!(view.display_name, "Neutral Community");
    assert!(view.organizations.iter().all(|o| o.noun == "Committee"));
    assert!(view.projects.iter().any(|p| p.id == "spring-cleanup"));
    assert!(view.places.iter().any(|p| p.id == "community-hall"));
    let wo = view
        .work_orders
        .iter()
        .find(|w| w.id == "wo-1")
        .expect("slice work order in view");
    assert_eq!(wo.state, "Verified");
    assert!(view.chain.chain_verified);
}

#[test]
fn radio_stream_is_a_projection_over_published_documents_and_events() {
    let pack = cute_city_pack();
    let mut kernel = build_from_pack(&pack);
    let t = pack.tenant_id.as_str();
    let tid = pack.tenant_id();
    let alice = Some(principal(FOUNDER, Some(t)));

    // An event at a pack place, with a schedule.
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

    // Two announcements, published in order; one draft.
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
    exec_ok(
        &mut kernel,
        t,
        alice.clone(),
        Command::CreateDocument {
            tenant: tid.clone(),
            document: ContentDocumentId::new("ann-draft"),
            kind: "announcement".to_string(),
            title: "Unpublished".to_string(),
            author: PersonId::new(FOUNDER),
            sections: sections("Not yet."),
        },
        "create draft announcement",
    );

    let reader = principal(FOUNDER, Some(t));
    let stream = ReadView::new(&kernel)
        .radio_stream(&pack.tenant_id(), Some(&reader), &pack.stream_kinds)
        .expect("stream projects");

    // Now = the latest published stream document, by chain
    // position. Recent = the earlier one. The draft is
    // nowhere; the published page (not a stream kind) is
    // nowhere either.
    match &stream.now {
        Some(StreamEntry::Document { id, kind, .. }) => {
            assert_eq!(id, "ann-2");
            assert_eq!(kind, "announcement");
        }
        other => panic!("expected ann-2 on now, got {other:?}"),
    }
    assert_eq!(stream.recent.len(), 1);
    match &stream.recent[0] {
        StreamEntry::Document { id, .. } => assert_eq!(id, "ann-1"),
        other => panic!("expected ann-1 in recent, got {other:?}"),
    }
    let rendered = format!("{:?}", stream);
    assert!(!rendered.contains("ann-draft"));
    assert!(!rendered.contains("doc-welcome"));
    // Up next = the scheduled event, at its first start.
    assert_eq!(stream.up_next.len(), 1);
    match &stream.up_next[0] {
        StreamEntry::Event { id, next_start, .. } => {
            assert_eq!(id, "ev-1");
            assert_eq!(*next_start, NOW + 3600);
        }
        other => panic!("expected ev-1 up next, got {other:?}"),
    }
    assert_eq!(stream.digest.len(), 64);
}

// ---- The mesh fixture: the view after a conflict --------

const MESH_TENANT: &str = "mesh-pals";

fn mesh_config() -> TenantConfiguration {
    let mut vocabulary = BTreeMap::new();
    vocabulary.insert("organization".to_string(), "Crew".to_string());
    TenantConfiguration {
        display_name: "Mesh Pals".to_string(),
        vocabulary,
        role_definitions: vec![
            RoleDefinition {
                name: "Owner".to_string(),
                capability_actions: [
                    "person.create",
                    "organization.create",
                    "membership.grant",
                    "role.assign",
                    "project.create",
                    "workorder.create",
                    "workorder.assign",
                    "workorder.verify",
                    "content.create",
                    "content.revise",
                    "content.publish",
                    "sync.resolve",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect(),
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

fn identity(name: &str, seed: u8) -> NodeIdentity {
    NodeIdentity::from_seed_bytes(NodeId::new(name), &[seed; 32])
}

fn peer_decl(name: &str, seed: u8) -> PeerDeclaration {
    PeerDeclaration {
        node: NodeId::new(name),
        tenant: TenantId::new(MESH_TENANT),
        public_key: identity(name, seed).public_key_hex(),
    }
}

fn mesh_node(name: &str, seed: u8, peer: PeerDeclaration) -> Kernel<MemoryStore> {
    let mut kernel = Kernel::bind_mesh(
        MemoryStore::new(),
        vec![operator_grant(MESH_TENANT)],
        Some(identity(name, seed)),
        vec![peer],
    )
    .expect("mesh node binds");
    exec_ok(
        &mut kernel,
        MESH_TENANT,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: TenantId::new(MESH_TENANT),
            configuration: Box::new(mesh_config()),
            founder: PersonId::new(FOUNDER),
        },
        "provision tenant",
    );
    exec_ok(
        &mut kernel,
        MESH_TENANT,
        Some(principal(FOUNDER, Some(MESH_TENANT))),
        Command::CreatePerson {
            tenant: TenantId::new(MESH_TENANT),
            person: PersonId::new(FOUNDER),
            display_name: FOUNDER.to_string(),
        },
        "provision founder person",
    );
    kernel
}

fn cursor<S: Repository>(kernel: &Kernel<S>) -> u64 {
    kernel.receipts().expect("receipts").len() as u64 - 1
}

fn transmit(
    from: &Kernel<MemoryStore>,
    to: &mut Kernel<MemoryStore>,
    after_seq: u64,
) -> Vec<ImportOutcome> {
    let ops = from
        .export_ops(&TenantId::new(MESH_TENANT), after_seq)
        .expect("export ops");
    ops.iter().map(|op| to.import_op(op, NOW)).collect()
}

fn doc_command(id: &str, body: &str) -> Command {
    Command::CreateDocument {
        tenant: TenantId::new(MESH_TENANT),
        document: ContentDocumentId::new(id),
        kind: "page".to_string(),
        title: format!("Doc {id}"),
        author: PersonId::new(FOUNDER),
        sections: sections(body),
    }
}

fn revise_command(id: &str, body: &str, expected: u64) -> Command {
    Command::ReviseDocument {
        tenant: TenantId::new(MESH_TENANT),
        document: ContentDocumentId::new(id),
        sections: sections(body),
        expected_revision: Revision(expected),
    }
}

#[test]
fn mesh_conflict_surfaces_in_the_view() {
    let mut a = mesh_node("node-a", 0xA1, peer_decl("node-b", 0xB2));
    let mut b = mesh_node("node-b", 0xB2, peer_decl("node-a", 0xA1));
    let alice_a = Some(principal(FOUNDER, Some(MESH_TENANT)));

    // A creates the document; it replicates to B cleanly.
    let base_a = cursor(&a);
    exec_ok(
        &mut a,
        MESH_TENANT,
        alice_a.clone(),
        doc_command("doc-1", "Base text"),
        "create doc",
    );
    let applied = transmit(&a, &mut b, base_a);
    assert!(applied.iter().all(|o| o.is_applied()));
    let sync_b = cursor(&b);

    // PARTITION: both nodes revise from the same base.
    exec_ok(
        &mut a,
        MESH_TENANT,
        alice_a.clone(),
        revise_command("doc-1", "A version", 1),
        "A revises",
    );
    exec_ok(
        &mut b,
        MESH_TENANT,
        Some(principal(FOUNDER, Some(MESH_TENANT))),
        revise_command("doc-1", "B version", 1),
        "B revises",
    );

    // HEAL, B -> A: the divergence is preserved at A.
    let outcomes = transmit(&b, &mut a, sync_b);
    assert!(
        matches!(outcomes[0], ImportOutcome::Conflicted { .. }),
        "expected a preserved conflict, got {:?}",
        outcomes[0]
    );

    // THE VIEW AT A: the conflict is IN the document the
    // projection returns — open, naming the entity, its
    // Conflicted posture, and both sides' revisions. A
    // projection that rendered this tenant as untroubled
    // would be lying by omission.
    let reader = principal(FOUNDER, Some(MESH_TENANT));
    let view = ReadView::new(&a)
        .community_view(&TenantId::new(MESH_TENANT), Some(&reader))
        .expect("view projects");
    assert_eq!(view.conflicts.len(), 1);
    let conflict = &view.conflicts[0];
    assert_eq!(conflict.entity_kind, "ContentDocument");
    assert_eq!(conflict.entity_id, "doc-1");
    assert_eq!(conflict.state, "open");
    assert_eq!(conflict.entity_sync_state, "Conflicted");
    assert_eq!(conflict.origin, "node-b");
    assert_eq!(conflict.local_revision, 2);
    assert_eq!(conflict.remote_expected_revision, Some(1));
    assert!(view.chain.chain_verified);

    // Digest-stable here too: conflicted state projects
    // deterministically, it does not wobble.
    let again = ReadView::new(&a)
        .community_view(&TenantId::new(MESH_TENANT), Some(&reader))
        .expect("view projects again");
    assert_eq!(view, again);
}

//! Phase 10: mesh replication — mission §31 Deployment D
//! (Mesh Pals) as a running fixture.
//!
//! Two (then three) independent nodes, each a kernel over its
//! own append-log store, each sovereign over its own log,
//! provisioned identically from the same tenant configuration
//! (deployment provisions the tenant; the tenant's *state* is
//! what replicates). Nodes exchange SIGNED OPERATIONS
//! (Ed25519, the estate primitive) and validate independently:
//! the receiver re-executes every command through the ONE
//! pipeline against its own state.
//!
//! The proofs, in order:
//! - clean replication applies, receipts name the origin,
//!   posture advances to Synced, replays are idempotent;
//! - a forged signature and an undeclared peer are rejected
//!   and recorded (RejectedRemote earns its §12 definition);
//! - a tampered envelope fails its signature; an equivocated
//!   op id (same chain position, different content, validly
//!   signed) is rejected and the first record stands;
//! - an op the receiver's kernel would deny is rejected, not
//!   applied — authority is re-checked against receiver state;
//! - partition → divergent edits → heal → BOTH versions
//!   survive as an explicit conflict; resolution is an
//!   explicit, receipted command, in both directions;
//! - partition → both nodes claim a capacity-1 seat → heal
//!   surfaces the over-claim as a conflict, never honours
//!   both silently; resolution composes ordinary commands
//!   (cancel, then resolve) and the remote claim lands;
//! - three nodes converge on one command stream;
//! - mesh state (conflicts, registry, posture) survives a
//!   restart over the append log;
//! - bind rules: export requires a node identity; a peer
//!   re-key at bind refuses.

mod common;

use civic_core::store::{
    AssignmentStore, ConflictStore, OccurrenceStore, OpLogStore, PlaceStore, ReVerdictStore,
    ReservationStore, WorkOrderStore,
};
use civic_core::{
    verify_chain, verify_chain_against_head, AssignmentId, BindError, Command, ConflictId,
    ConflictState, ConflictWinner, ContentDocumentId, ContentSection, DenyReason, EffectiveVerdict,
    EventId, ExecutionOutcome, ImportOutcome, Kernel, MembershipId, NodeId, NodeIdentity,
    OccurrenceId, OrganizationId, PeerDeclaration, PersonId, PlaceId, ProjectId, ReVerdict,
    ReVerdictError, ReadOutcome, ReceiptEvent, RecordedVerdict, RejectionReason, Repository,
    ReservationId, Revision, RoleDefinition, ScheduleId, SignedOp, SyncEntityKind, SyncState,
    TenantConfiguration, TenantId, WorkOrderId,
};
use civic_store::AppendLogStore;
use common::{
    config_for, exec_ok, principal, request, TenantSpec, FOUNDER, NOW, OPERATOR, VERIFIER, WORKER,
};

const TENANT: &str = "mesh-pals";
const ATTENDEE: &str = "Attendee";

fn mesh_spec() -> TenantSpec {
    TenantSpec {
        tenant_id: TENANT,
        display_name: "Mesh Pals",
        org_noun: "Crew",
        admin_role: "Owner",
        worker_role: "Member",
        verifier_role: "Reviewer",
    }
}

/// The Mesh Pals configuration: the common fixture config plus
/// the events/content/sync actions. Configuration differs per
/// deployment; the kernel does not.
fn mesh_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    for def in cfg.role_definitions.iter_mut() {
        if def.name == spec.admin_role {
            def.capability_actions.extend(
                [
                    "place.create",
                    "event.create",
                    "schedule.define",
                    "reservation.create",
                    "reservation.cancel",
                    "content.create",
                    "content.revise",
                    "content.publish",
                    "sync.queue",
                    "sync.withdraw",
                    "sync.resolve",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
    }
    cfg.role_definitions.push(RoleDefinition {
        name: ATTENDEE.to_string(),
        capability_actions: vec![
            "reservation.create".to_string(),
            "reservation.cancel".to_string(),
        ],
        any_subject: false,
    });
    cfg
}

fn identity(name: &str, seed: u8) -> NodeIdentity {
    NodeIdentity::from_seed_bytes(NodeId::new(name), &[seed; 32])
}

fn peer_decl(name: &str, seed: u8) -> PeerDeclaration {
    PeerDeclaration {
        node: NodeId::new(name),
        tenant: TenantId::new(TENANT),
        public_key: identity(name, seed).public_key_hex(),
    }
}

fn log_path(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// One mesh node: a kernel over its own append-log store,
/// bound with its signing identity and its peer declarations.
struct Node {
    kernel: Kernel<AppendLogStore>,
    identity: NodeIdentity,
}

fn make_node(
    test: &str,
    name: &str,
    seed: u8,
    peers: Vec<PeerDeclaration>,
) -> (Node, std::path::PathBuf) {
    let spec = mesh_spec();
    let path = log_path(&format!("mesh-{test}-{name}"));
    let store = AppendLogStore::open(path.clone()).expect("open node log");
    let id = identity(name, seed);
    let kernel = Kernel::bind_mesh(
        store,
        vec![common::operator_grant(&spec)],
        Some(identity(name, seed)),
        peers,
    )
    .expect("node binds");
    (
        Node {
            kernel,
            identity: id,
        },
        path,
    )
}

/// The identical provisioning stream every Mesh Pals node runs
/// locally (tenant, cast, organization, memberships, roles,
/// project). Deployment provisions; replication starts after.
fn provision(node: &mut Node) {
    let spec = mesh_spec();
    let t = TENANT;
    let tid = TenantId::new(t);
    let k = &mut node.kernel;
    exec_ok(
        k,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(mesh_config(&spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    let alice = Some(principal(FOUNDER, Some(t)));
    for person in [FOUNDER, WORKER, VERIFIER] {
        exec_ok(
            k,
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
    exec_ok(
        k,
        t,
        alice.clone(),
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
        exec_ok(
            k,
            t,
            alice.clone(),
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                person: PersonId::new(person),
                organization: OrganizationId::new("org-1"),
            },
            "grant membership",
        );
    }
    // Carol is deliberately NOT an Attendee in provisioning:
    // the denied-op test grants her the role at one node only,
    // after provisioning, to manufacture an authority
    // divergence. The capacity test grants it through
    // replication instead.
    for (membership, role, expected) in [
        ("m-bob", "Member", 1),
        ("m-carol", "Reviewer", 1),
        ("m-bob", ATTENDEE, 2),
    ] {
        exec_ok(
            k,
            t,
            alice.clone(),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                role: role.to_string(),
                expected_revision: Revision(expected),
            },
            "assign role",
        );
    }
    exec_ok(
        k,
        t,
        alice,
        Command::CreateProject {
            tenant: tid.clone(),
            project: ProjectId::new("p-1"),
            organization: OrganizationId::new("org-1"),
            name: "Project One".to_string(),
        },
        "create project",
    );
}

/// The sync cursor: the chain position after which operations
/// are offered. Provisioning is local; the cursor starts where
/// shared history begins.
fn cursor<S: Repository>(kernel: &Kernel<S>) -> u64 {
    kernel.receipts().expect("receipts").len() as u64 - 1
}

/// Transmit every operation `from` has recorded after
/// `after_seq` to `to`, returning the import outcomes.
fn transmit(from: &Node, to: &mut Node, after_seq: u64) -> Vec<ImportOutcome> {
    let ops = from
        .kernel
        .export_ops(&TenantId::new(TENANT), after_seq)
        .expect("export ops");
    ops.iter().map(|op| to.kernel.import_op(op, NOW)).collect()
}

fn sections(body: &str) -> Vec<ContentSection> {
    vec![ContentSection {
        key: "main".to_string(),
        heading: String::new(),
        body: body.to_string(),
    }]
}

fn create_doc(node: &mut Node, id: &str, body: &str) {
    let t = TENANT;
    exec_ok(
        &mut node.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreateDocument {
            tenant: TenantId::new(t),
            document: ContentDocumentId::new(id),
            kind: "page".to_string(),
            title: format!("Doc {id}"),
            author: PersonId::new(FOUNDER),
            sections: sections(body),
        },
        "create document",
    );
}

fn revise_doc(node: &mut Node, id: &str, body: &str, expected: u64) {
    let t = TENANT;
    exec_ok(
        &mut node.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::ReviseDocument {
            tenant: TenantId::new(t),
            document: ContentDocumentId::new(id),
            sections: sections(body),
            expected_revision: Revision(expected),
        },
        "revise document",
    );
}

fn doc_body<S: Repository>(kernel: &Kernel<S>, id: &str) -> (String, u64) {
    let store = kernel.store();
    let doc = store
        .get_document(&TenantId::new(TENANT), &ContentDocumentId::new(id))
        .expect("read doc")
        .expect("doc exists");
    let rev = store
        .get_content_revision(
            &TenantId::new(TENANT),
            &civic_core::content_revision_id(&ContentDocumentId::new(id), doc.current_revision),
        )
        .expect("read revision")
        .expect("revision exists");
    (rev.sections[0].body.clone(), doc.revision.0)
}

fn posture<S: Repository>(kernel: &Kernel<S>, kind: SyncEntityKind, id: &str) -> SyncState {
    match kernel.sync_state(
        &TenantId::new(TENANT),
        kind,
        id,
        Some(&principal(FOUNDER, Some(TENANT))),
    ) {
        ReadOutcome::Granted(state) => state,
        other => panic!("posture question: {other:?}"),
    }
}

fn two_nodes(test: &str) -> (Node, Node) {
    let (mut a, _) = make_node(test, "node-a", 0xA1, vec![peer_decl("node-b", 0xB2)]);
    let (mut b, _) = make_node(test, "node-b", 0xB2, vec![peer_decl("node-a", 0xA1)]);
    provision(&mut a);
    provision(&mut b);
    (a, b)
}

#[test]
fn replication_applies_signed_ops_and_replays_idempotently() {
    let (mut a, mut b) = two_nodes("replication");
    let base_a = cursor(&a.kernel);
    let base_b = cursor(&b.kernel);

    // Node A authors shared state after provisioning.
    let t = TENANT;
    let tid = TenantId::new(t);
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePlace {
            tenant: tid.clone(),
            place: PlaceId::new("plaza"),
            name: "The Plaza".to_string(),
        },
        "create place",
    );
    create_doc(&mut a, "doc-1", "Welcome to Mesh Pals");
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::QueueForSync {
            tenant: tid.clone(),
            entity_kind: SyncEntityKind::ContentDocument,
            entity_id: "doc-1".to_string(),
        },
        "queue doc for sync",
    );

    let ops = a.kernel.export_ops(&tid, base_a).expect("export from A");
    assert_eq!(ops.len(), 2, "place + document ops (queue is local)");

    let outcomes: Vec<ImportOutcome> = ops.iter().map(|op| b.kernel.import_op(op, NOW)).collect();
    assert!(
        outcomes.iter().all(|o| o.is_applied()),
        "all ops apply at B: {outcomes:?}"
    );

    // B holds the state, its chain verifies, and the import
    // receipts name the origin.
    let (body, _) = doc_body(&b.kernel, "doc-1");
    assert_eq!(body, "Welcome to Mesh Pals");
    let b_receipts = b.kernel.receipts().expect("B receipts");
    verify_chain(&b_receipts).expect("B chain verifies");
    let imported = b_receipts
        .iter()
        .find(|r| r.event == ReceiptEvent::DocumentCreated)
        .expect("B has a DocumentCreated receipt");
    assert!(
        imported.detail.contains("mesh_origin=node-a"),
        "import receipt names the origin: {}",
        imported.detail
    );
    assert_eq!(
        posture(&b.kernel, SyncEntityKind::ContentDocument, "doc-1"),
        SyncState::Synced,
        "a validated import is what Synced means"
    );
    // A's own posture is the declaration it made: PendingSync.
    assert_eq!(
        posture(&a.kernel, SyncEntityKind::ContentDocument, "doc-1"),
        SyncState::PendingSync
    );
    let _ = base_b;

    // Replay: every op returns its recorded verdict, nothing
    // is re-decided, nothing is appended.
    let chain_len = b.kernel.receipts().expect("receipts").len();
    let replays: Vec<ImportOutcome> = ops.iter().map(|op| b.kernel.import_op(op, NOW)).collect();
    assert!(
        replays
            .iter()
            .all(|o| matches!(o, ImportOutcome::AlreadyRecorded(RecordedVerdict::Applied))),
        "replays are idempotent: {replays:?}"
    );
    assert_eq!(
        b.kernel.receipts().expect("receipts").len(),
        chain_len,
        "a replay appends nothing"
    );
}

#[test]
fn forged_signature_is_rejected_and_recorded() {
    let (mut a, mut b) = two_nodes("forged");
    let base_a = cursor(&a.kernel);
    let t = TENANT;
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePlace {
            tenant: TenantId::new(t),
            place: PlaceId::new("plaza"),
            name: "The Plaza".to_string(),
        },
        "create place",
    );
    let ops = a
        .kernel
        .export_ops(&TenantId::new(t), base_a)
        .expect("export");
    // Forge: the genuine envelope, signed by a key that is not
    // the declared peer's.
    let rogue = identity("node-a", 0xEE);
    let forged = SignedOp::sign(&rogue, ops[0].envelope.clone());

    let chain_before = b.kernel.receipts().expect("receipts").len();
    let outcome = b.kernel.import_op(&forged, NOW);
    match &outcome {
        ImportOutcome::RejectedRemote {
            reason: RejectionReason::BadSignature,
            receipt: Some(_),
        } => {}
        other => panic!("expected BadSignature rejection, got {other:?}"),
    }
    // Nothing applied; the rejection is on B's chain and in
    // its registry; a replay returns the recorded verdict.
    assert!(b
        .kernel
        .store()
        .get_place(&TenantId::new(t), &PlaceId::new("plaza"))
        .expect("read")
        .is_none());
    assert_eq!(
        b.kernel.receipts().expect("receipts").len(),
        chain_before + 1,
        "exactly the rejection receipt was appended"
    );
    let recorded = b
        .kernel
        .store()
        .get_applied(&forged.op_id())
        .expect("registry read")
        .expect("verdict recorded");
    assert!(matches!(
        recorded.verdict,
        RecordedVerdict::RejectedRemote(ref s) if s.contains("BadSignature")
    ));
    let replay = b.kernel.import_op(&forged, NOW);
    assert!(matches!(
        replay,
        ImportOutcome::AlreadyRecorded(RecordedVerdict::RejectedRemote(_))
    ));
}

#[test]
fn undeclared_peer_is_rejected_and_recorded() {
    let (_a, mut b) = two_nodes("undeclared");
    // Node C runs the same tenant but was never declared to B.
    let (mut c, _) = make_node("undeclared", "node-c", 0xC3, vec![]);
    provision(&mut c);
    let base_c = cursor(&c.kernel);
    let t = TENANT;
    exec_ok(
        &mut c.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePlace {
            tenant: TenantId::new(t),
            place: PlaceId::new("rogue-plaza"),
            name: "Rogue Plaza".to_string(),
        },
        "rogue creates place",
    );
    let ops = c
        .kernel
        .export_ops(&TenantId::new(t), base_c)
        .expect("export from C");
    let outcome = b.kernel.import_op(&ops[0], NOW);
    assert!(
        matches!(
            outcome,
            ImportOutcome::RejectedRemote {
                reason: RejectionReason::UndeclaredPeer,
                receipt: Some(_)
            }
        ),
        "undeclared peer rejected: {outcome:?}"
    );
    assert!(b
        .kernel
        .store()
        .get_place(&TenantId::new(t), &PlaceId::new("rogue-plaza"))
        .expect("read")
        .is_none());
}

#[test]
fn tampered_envelope_fails_its_signature() {
    let (mut a, mut b) = two_nodes("tampered");
    let base_a = cursor(&a.kernel);
    let t = TENANT;
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePlace {
            tenant: TenantId::new(t),
            place: PlaceId::new("plaza"),
            name: "The Plaza".to_string(),
        },
        "create place",
    );
    let ops = a
        .kernel
        .export_ops(&TenantId::new(t), base_a)
        .expect("export");
    // Tamper: rewrite the command inside the envelope, keep
    // the genuine signature. The signature no longer covers
    // the bytes — the §37 hostile question "unsigned mesh
    // events apply" answered in the negative.
    let mut tampered = ops[0].clone();
    tampered.envelope.command = Command::CreatePlace {
        tenant: TenantId::new(t),
        place: PlaceId::new("plaza"),
        name: "Defaced Plaza".to_string(),
    };
    let outcome = b.kernel.import_op(&tampered, NOW);
    assert!(
        matches!(
            outcome,
            ImportOutcome::RejectedRemote {
                reason: RejectionReason::BadSignature,
                ..
            }
        ),
        "tampered op rejected: {outcome:?}"
    );
    assert!(b
        .kernel
        .store()
        .get_place(&TenantId::new(t), &PlaceId::new("plaza"))
        .expect("read")
        .is_none());
}

#[test]
fn op_id_collision_is_rejected_and_the_first_record_stands() {
    let (mut a, mut b) = two_nodes("collision");
    let base_a = cursor(&a.kernel);
    let t = TENANT;
    let tid = TenantId::new(t);
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePlace {
            tenant: tid.clone(),
            place: PlaceId::new("plaza"),
            name: "The Plaza".to_string(),
        },
        "create place",
    );
    let ops = a.kernel.export_ops(&tid, base_a).expect("export");
    let first = b.kernel.import_op(&ops[0], NOW);
    assert!(first.is_applied(), "genuine op applies: {first:?}");

    // Equivocation: the SAME chain position and receipt, a
    // DIFFERENT command, signed with the origin's real key.
    // The op id collides; the digest does not.
    let mut env2 = ops[0].envelope.clone();
    env2.command = Command::CreatePlace {
        tenant: tid.clone(),
        place: PlaceId::new("plaza-2"),
        name: "Second Plaza".to_string(),
    };
    let equivocated = SignedOp::sign(&a.identity, env2);
    assert_eq!(equivocated.op_id(), ops[0].op_id());
    assert_ne!(equivocated.digest(), ops[0].digest());

    let outcome = b.kernel.import_op(&equivocated, NOW);
    assert!(
        matches!(
            outcome,
            ImportOutcome::RejectedRemote {
                reason: RejectionReason::OpIdCollision,
                ..
            }
        ),
        "equivocation rejected: {outcome:?}"
    );
    assert!(b
        .kernel
        .store()
        .get_place(&tid, &PlaceId::new("plaza-2"))
        .expect("read")
        .is_none());
    let recorded = b
        .kernel
        .store()
        .get_applied(&ops[0].op_id())
        .expect("registry read")
        .expect("first verdict stands");
    assert!(matches!(recorded.verdict, RecordedVerdict::Applied));
}

#[test]
fn op_the_receiver_would_deny_is_rejected_remote() {
    let (mut a, mut b) = two_nodes("denied");
    let base_a = cursor(&a.kernel);
    let t = TENANT;
    let tid = TenantId::new(t);

    // Shared scenery, replicated cleanly.
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePlace {
            tenant: tid.clone(),
            place: PlaceId::new("hall"),
            name: "Hall".to_string(),
        },
        "create place",
    );
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreateEvent {
            tenant: tid.clone(),
            event: EventId::new("ev-1"),
            title: "Social".to_string(),
            place: Some(PlaceId::new("hall")),
        },
        "create event",
    );
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::DefineSchedule {
            tenant: tid.clone(),
            schedule: ScheduleId::new("sched-1"),
            event: EventId::new("ev-1"),
            first_start: NOW,
            interval_days: 7,
            occurrence_count: 1,
            duration_seconds: 3600,
            capacity: Some(2),
        },
        "define schedule",
    );
    let scenery = transmit(&a, &mut b, base_a);
    assert!(
        scenery.iter().all(|o| o.is_applied()),
        "scenery applies: {scenery:?}"
    );
    let sync_a = cursor(&a.kernel);

    // At A only: carol is made an Attendee, then carol
    // reserves. B never receives the role op.
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::AssignRole {
            tenant: tid.clone(),
            membership: MembershipId::new("m-carol"),
            role: ATTENDEE.to_string(),
            expected_revision: Revision(2),
        },
        "carol becomes attendee at A",
    );
    let occ = a
        .kernel
        .store()
        .occurrences_for_schedule(&tid, &ScheduleId::new("sched-1"))
        .expect("occurrences")
        .remove(0);
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(VERIFIER, Some(t))),
        Command::ReserveOccurrence {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-carol"),
            occurrence: occ.id.clone(),
            person: PersonId::new(VERIFIER),
        },
        "carol reserves at A",
    );

    let ops = a.kernel.export_ops(&tid, sync_a).expect("export");
    assert_eq!(ops.len(), 2, "role op + reservation op");
    // Deliver ONLY the reservation: at B, carol holds no
    // reservation capability — B's kernel denies what A's
    // kernel allowed, and the valid signature changes nothing.
    let outcome = b.kernel.import_op(&ops[1], NOW);
    match &outcome {
        ImportOutcome::RejectedRemote {
            reason: RejectionReason::AuthorizationDenied(DenyReason::MissingCapability { action }),
            ..
        } => assert_eq!(action, "reservation.create"),
        other => panic!("expected MissingCapability rejection, got {other:?}"),
    }
    let occ_b = b
        .kernel
        .store()
        .occurrences_for_schedule(&tid, &ScheduleId::new("sched-1"))
        .expect("occurrences at B")
        .remove(0);
    assert_eq!(occ_b.seats_taken, 0, "no seat was taken at B");
    assert!(b
        .kernel
        .store()
        .get_reservation(&tid, &ReservationId::new("res-carol"))
        .expect("read")
        .is_none());

    // The role op itself applies cleanly when it arrives —
    // and the reservation's recorded verdict stands anyway:
    // verdicts are terminal, delivery is in chain order, and
    // an out-of-order authorization-dependent op is burned.
    // (The semantics are deliberate; phase-10-mesh.md names
    // them.)
    let role_outcome = b.kernel.import_op(&ops[0], NOW);
    assert!(
        role_outcome.is_applied(),
        "role op applies: {role_outcome:?}"
    );
    let redelivered = b.kernel.import_op(&ops[1], NOW);
    assert!(
        matches!(
            redelivered,
            ImportOutcome::AlreadyRecorded(RecordedVerdict::RejectedRemote(_))
        ),
        "the recorded rejection stands: {redelivered:?}"
    );
}

#[test]
fn partition_divergent_edits_conflict_and_resolve() {
    let (mut a, mut b) = two_nodes("divergent");
    let base_a = cursor(&a.kernel);

    create_doc(&mut a, "doc-1", "Base text");
    let applied = transmit(&a, &mut b, base_a);
    assert!(applied.iter().all(|o| o.is_applied()));
    let sync_a = cursor(&a.kernel);
    let sync_b = cursor(&b.kernel);

    // PARTITION: both nodes revise the same document from the
    // same base revision, independently.
    revise_doc(&mut a, "doc-1", "A version", 1);
    revise_doc(&mut b, "doc-1", "B version", 1);

    // HEAL, B -> A: A's kernel re-executes B's revision,
    // meets its own rev 2, and preserves the divergence.
    let outcomes = transmit(&b, &mut a, sync_b);
    assert_eq!(outcomes.len(), 1);
    let conflict_a = match &outcomes[0] {
        ImportOutcome::Conflicted { conflict, .. } => conflict.clone(),
        other => panic!("expected Conflicted, got {other:?}"),
    };
    // A's version stands; B's version survives whole in the
    // conflict record — command, origin receipt, base.
    let (body_a, rev_a) = doc_body(&a.kernel, "doc-1");
    assert_eq!((body_a.as_str(), rev_a), ("A version", 2));
    let record = a
        .kernel
        .store()
        .get_conflict(&TenantId::new(TENANT), &conflict_a)
        .expect("read conflict")
        .expect("conflict recorded at A");
    assert_eq!(record.state, ConflictState::Open);
    assert_eq!(record.origin.as_str(), "node-b");
    assert_eq!(record.local_revision, 2);
    assert_eq!(record.remote_expected_revision, Some(Revision(1)));
    assert!(matches!(record.command, Command::ReviseDocument { .. }));
    assert_eq!(record.origin_receipt.event, ReceiptEvent::DocumentRevised);
    assert_eq!(
        posture(&a.kernel, SyncEntityKind::ContentDocument, "doc-1"),
        SyncState::Conflicted
    );
    verify_chain(&a.kernel.receipts().expect("receipts")).expect("A chain verifies");

    // HEAL, A -> B: symmetric.
    let outcomes_b = transmit(&a, &mut b, sync_a);
    let conflict_b = match &outcomes_b[0] {
        ImportOutcome::Conflicted { conflict, .. } => conflict.clone(),
        other => panic!("expected Conflicted at B, got {other:?}"),
    };
    let (body_b, rev_b) = doc_body(&b.kernel, "doc-1");
    assert_eq!((body_b.as_str(), rev_b), ("B version", 2));
    assert_eq!(
        posture(&b.kernel, SyncEntityKind::ContentDocument, "doc-1"),
        SyncState::Conflicted
    );

    // RESOLUTION at A: bob holds no sync.resolve — the
    // attempt is a typed denial, the conflict stays open.
    let denied = a.kernel.execute(
        &request(
            TENANT,
            Some(principal(WORKER, Some(TENANT))),
            Command::ResolveConflict {
                tenant: TenantId::new(TENANT),
                conflict: conflict_a.clone(),
                winner: ConflictWinner::Remote,
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            denied,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
        ),
        "resolver needs the capability: {denied:?}"
    );

    // Alice resolves for the REMOTE version at A: B's command
    // re-executes with its expected revision translated
    // (1 -> 2) and wins. A's doc becomes B's text at rev 3.
    let resolved = a.kernel.execute(
        &request(
            TENANT,
            Some(principal(FOUNDER, Some(TENANT))),
            Command::ResolveConflict {
                tenant: TenantId::new(TENANT),
                conflict: conflict_a.clone(),
                winner: ConflictWinner::Remote,
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(resolved.is_executed(), "resolution executes: {resolved:?}");
    let (body_a2, rev_a2) = doc_body(&a.kernel, "doc-1");
    assert_eq!((body_a2.as_str(), rev_a2), ("B version", 3));
    let record = a
        .kernel
        .store()
        .get_conflict(&TenantId::new(TENANT), &conflict_a)
        .expect("read conflict")
        .expect("conflict record retained");
    assert_eq!(
        record.state,
        ConflictState::Resolved {
            winner: ConflictWinner::Remote,
            resolved_by: PersonId::new(FOUNDER),
            resolved_at: NOW,
        },
        "resolved, and the record — with B's operation — is retained"
    );
    assert_eq!(
        posture(&a.kernel, SyncEntityKind::ContentDocument, "doc-1"),
        SyncState::PendingSync,
        "the resolution is offered back to the mesh"
    );

    // RESOLUTION at B: alice keeps the LOCAL version. B's
    // text stands; A's operation is superseded, on record.
    let resolved_b = b.kernel.execute(
        &request(
            TENANT,
            Some(principal(FOUNDER, Some(TENANT))),
            Command::ResolveConflict {
                tenant: TenantId::new(TENANT),
                conflict: conflict_b.clone(),
                winner: ConflictWinner::Local,
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(resolved_b.is_executed(), "local resolution: {resolved_b:?}");
    let (body_b2, _) = doc_body(&b.kernel, "doc-1");
    assert_eq!(body_b2, "B version");
    // Both nodes converged on the same content by opposite
    // resolutions — the conflict machinery preserved both
    // versions long enough for humans to decide, which is
    // the whole design.
    assert_eq!(body_a2, body_b2);
    verify_chain(&b.kernel.receipts().expect("receipts")).expect("B chain verifies");
}

#[test]
fn partition_capacity_overclaim_surfaces_as_conflict() {
    let (mut a, mut b) = two_nodes("capacity");
    let base_a = cursor(&a.kernel);
    let t = TENANT;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));

    // Carol becomes an Attendee at A; the grant replicates
    // with the scenery, so both nodes agree on her authority
    // before the partition — the ONLY divergence in this test
    // is the seat claim itself.
    exec_ok(
        &mut a.kernel,
        t,
        alice.clone(),
        Command::AssignRole {
            tenant: tid.clone(),
            membership: MembershipId::new("m-carol"),
            role: ATTENDEE.to_string(),
            expected_revision: Revision(2),
        },
        "carol becomes attendee (replicates)",
    );
    exec_ok(
        &mut a.kernel,
        t,
        alice.clone(),
        Command::CreatePlace {
            tenant: tid.clone(),
            place: PlaceId::new("hall"),
            name: "Hall".to_string(),
        },
        "create place",
    );
    exec_ok(
        &mut a.kernel,
        t,
        alice.clone(),
        Command::CreateEvent {
            tenant: tid.clone(),
            event: EventId::new("ev-1"),
            title: "One Seat Social".to_string(),
            place: Some(PlaceId::new("hall")),
        },
        "create event",
    );
    exec_ok(
        &mut a.kernel,
        t,
        alice,
        Command::DefineSchedule {
            tenant: tid.clone(),
            schedule: ScheduleId::new("sched-1"),
            event: EventId::new("ev-1"),
            first_start: NOW,
            interval_days: 7,
            occurrence_count: 1,
            duration_seconds: 3600,
            capacity: Some(1),
        },
        "define schedule (capacity 1)",
    );
    let scenery = transmit(&a, &mut b, base_a);
    assert!(scenery.iter().all(|o| o.is_applied()));
    let sync_a = cursor(&a.kernel);
    let sync_b = cursor(&b.kernel);
    let occ_id = a
        .kernel
        .store()
        .occurrences_for_schedule(&tid, &ScheduleId::new("sched-1"))
        .expect("occurrences")
        .remove(0)
        .id;

    // PARTITION: bob claims the seat at A; carol claims it
    // at B. Each node is internally correct (ST-03 holds on
    // both). The mesh cannot make both true.
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(WORKER, Some(t))),
        Command::ReserveOccurrence {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-bob"),
            occurrence: occ_id.clone(),
            person: PersonId::new(WORKER),
        },
        "bob claims at A",
    );
    exec_ok(
        &mut b.kernel,
        t,
        Some(principal(VERIFIER, Some(t))),
        Command::ReserveOccurrence {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-carol"),
            occurrence: occ_id.clone(),
            person: PersonId::new(VERIFIER),
        },
        "carol claims at B",
    );

    // HEAL, B -> A: the over-claim surfaces as a conflict
    // naming the occurrence. A's seat count does not move;
    // carol's reservation is NOT created at A; bob's stands.
    let outcomes = transmit(&b, &mut a, sync_b);
    let conflict_a = match &outcomes[0] {
        ImportOutcome::Conflicted { conflict, .. } => conflict.clone(),
        other => panic!("expected Conflicted, got {other:?}"),
    };
    let occ_a = a
        .kernel
        .store()
        .get_occurrence(&tid, &occ_id)
        .expect("read occurrence")
        .expect("occurrence exists");
    assert_eq!(occ_a.seats_taken, 1, "the seat was not oversold at A");
    let holders = a
        .kernel
        .store()
        .reservations_for_occurrence(&tid, &occ_id)
        .expect("reservations");
    assert_eq!(holders.len(), 1);
    assert_eq!(holders[0].id.as_str(), "res-bob");
    let record = a
        .kernel
        .store()
        .get_conflict(&tid, &conflict_a)
        .expect("read conflict")
        .expect("conflict recorded");
    assert_eq!(record.entity_kind, SyncEntityKind::Occurrence);
    assert_eq!(record.entity_id, occ_id.as_str());
    assert!(matches!(record.command, Command::ReserveOccurrence { .. }));

    // HEAL, A -> B: symmetric conflict at B.
    let outcomes_b = transmit(&a, &mut b, sync_a);
    assert!(
        matches!(outcomes_b[0], ImportOutcome::Conflicted { .. }),
        "symmetric conflict at B: {:?}",
        outcomes_b[0]
    );

    // RESOLUTION at A, composed from ordinary machinery:
    // alice cancels bob's local hold (freeing the seat), then
    // resolves for the remote claim — carol's preserved
    // command re-executes and lands.
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CancelReservation {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-bob"),
            expected_revision: Revision(1),
        },
        "alice frees the seat",
    );
    let resolved = a.kernel.execute(
        &request(
            t,
            Some(principal(FOUNDER, Some(t))),
            Command::ResolveConflict {
                tenant: tid.clone(),
                conflict: conflict_a.clone(),
                winner: ConflictWinner::Remote,
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(resolved.is_executed(), "resolution executes: {resolved:?}");
    let occ_a2 = a
        .kernel
        .store()
        .get_occurrence(&tid, &occ_id)
        .expect("read occurrence")
        .expect("occurrence exists");
    assert_eq!(occ_a2.seats_taken, 1, "exactly one seat, held once");
    let carol_hold = a
        .kernel
        .store()
        .get_reservation(&tid, &ReservationId::new("res-carol"))
        .expect("read reservation")
        .expect("carol's claim landed at A");
    assert_eq!(carol_hold.person.as_str(), VERIFIER);
    let record = a
        .kernel
        .store()
        .get_conflict(&tid, &conflict_a)
        .expect("read conflict")
        .expect("conflict retained");
    assert!(matches!(
        record.state,
        ConflictState::Resolved {
            winner: ConflictWinner::Remote,
            ..
        }
    ));
}

/// The capacity scenario driven to the healed state: two
/// nodes, one capacity-1 occurrence, one honourable claim on
/// each side of a partition, both over-claims preserved as
/// conflicts on heal. Shared by the re-verdict tests.
struct CapacityPartition {
    a: Node,
    b: Node,
    path_a: std::path::PathBuf,
    occ: OccurrenceId,
    conflict_a: ConflictId,
    conflict_b: ConflictId,
    bob_op: String,
    carol_op: String,
    sync_a: u64,
}

fn capacity_partition(test: &str) -> CapacityPartition {
    let (mut a, path_a) = make_node(test, "node-a", 0xA1, vec![peer_decl("node-b", 0xB2)]);
    let (mut b, _path_b) = make_node(test, "node-b", 0xB2, vec![peer_decl("node-a", 0xA1)]);
    provision(&mut a);
    provision(&mut b);
    let base_a = cursor(&a.kernel);
    let t = TENANT;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));
    exec_ok(
        &mut a.kernel,
        t,
        alice.clone(),
        Command::AssignRole {
            tenant: tid.clone(),
            membership: MembershipId::new("m-carol"),
            role: ATTENDEE.to_string(),
            expected_revision: Revision(2),
        },
        "carol becomes attendee (replicates)",
    );
    exec_ok(
        &mut a.kernel,
        t,
        alice.clone(),
        Command::CreatePlace {
            tenant: tid.clone(),
            place: PlaceId::new("hall"),
            name: "Hall".to_string(),
        },
        "create place",
    );
    exec_ok(
        &mut a.kernel,
        t,
        alice.clone(),
        Command::CreateEvent {
            tenant: tid.clone(),
            event: EventId::new("ev-1"),
            title: "One Seat Social".to_string(),
            place: Some(PlaceId::new("hall")),
        },
        "create event",
    );
    exec_ok(
        &mut a.kernel,
        t,
        alice,
        Command::DefineSchedule {
            tenant: tid.clone(),
            schedule: ScheduleId::new("sched-1"),
            event: EventId::new("ev-1"),
            first_start: NOW,
            interval_days: 7,
            occurrence_count: 1,
            duration_seconds: 3600,
            capacity: Some(1),
        },
        "define schedule (capacity 1)",
    );
    let scenery = transmit(&a, &mut b, base_a);
    assert!(scenery.iter().all(|o| o.is_applied()));
    let sync_a = cursor(&a.kernel);
    let sync_b = cursor(&b.kernel);
    let occ = a
        .kernel
        .store()
        .occurrences_for_schedule(&tid, &ScheduleId::new("sched-1"))
        .expect("occurrences")
        .remove(0)
        .id;
    // PARTITION: one honourable claim per side.
    exec_ok(
        &mut a.kernel,
        t,
        Some(principal(WORKER, Some(t))),
        Command::ReserveOccurrence {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-bob"),
            occurrence: occ.clone(),
            person: PersonId::new(WORKER),
        },
        "bob claims at A",
    );
    exec_ok(
        &mut b.kernel,
        t,
        Some(principal(VERIFIER, Some(t))),
        Command::ReserveOccurrence {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-carol"),
            occurrence: occ.clone(),
            person: PersonId::new(VERIFIER),
        },
        "carol claims at B",
    );
    let bob_op = a
        .kernel
        .export_ops(&tid, sync_a)
        .expect("export A")
        .into_iter()
        .find(|op| matches!(op.envelope.command, Command::ReserveOccurrence { .. }))
        .expect("bob's op is in A's op log")
        .op_id();
    let carol_op = b
        .kernel
        .export_ops(&tid, sync_b)
        .expect("export B")
        .into_iter()
        .find(|op| matches!(op.envelope.command, Command::ReserveOccurrence { .. }))
        .expect("carol's op is in B's op log")
        .op_id();
    // HEAL both ways: each over-claim surfaces as a conflict.
    let outcomes = transmit(&b, &mut a, sync_b);
    let conflict_a = match &outcomes[0] {
        ImportOutcome::Conflicted { conflict, .. } => conflict.clone(),
        other => panic!("expected Conflicted at A, got {other:?}"),
    };
    let outcomes_b = transmit(&a, &mut b, sync_a);
    let conflict_b = match &outcomes_b[0] {
        ImportOutcome::Conflicted { conflict, .. } => conflict.clone(),
        other => panic!("expected Conflicted at B, got {other:?}"),
    };
    CapacityPartition {
        a,
        b,
        path_a,
        occ,
        conflict_a,
        conflict_b,
        bob_op,
        carol_op,
        sync_a,
    }
}

/// Settlement at A, composed from ordinary machinery (the
/// Phase 10 shape): alice cancels bob's local hold, then
/// resolves A's conflict for the remote claim. Returns the
/// compensating command and its op id.
fn resolve_at_a(p: &mut CapacityPartition) -> (String, Command) {
    let t = TENANT;
    let tid = TenantId::new(t);
    exec_ok(
        &mut p.a.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CancelReservation {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-bob"),
            expected_revision: Revision(1),
        },
        "alice frees the seat",
    );
    let resolved = p.a.kernel.execute(
        &request(
            t,
            Some(principal(FOUNDER, Some(t))),
            Command::ResolveConflict {
                tenant: tid.clone(),
                conflict: p.conflict_a.clone(),
                winner: ConflictWinner::Remote,
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(
        resolved.is_executed(),
        "resolution at A executes: {resolved:?}"
    );
    let cancel =
        p.a.kernel
            .export_ops(&tid, p.sync_a)
            .expect("export A")
            .into_iter()
            .find(|op| matches!(op.envelope.command, Command::CancelReservation { .. }))
            .expect("the cancel is in A's op log");
    (cancel.op_id(), cancel.envelope.command)
}

#[test]
fn merge_reverdicts_settle_the_capacity_overclaim() {
    let mut p = capacity_partition("reverdict");
    let t = TENANT;
    let tid = TenantId::new(t);
    let bob_op = p.bob_op.clone();
    let carol_op = p.carol_op.clone();

    // The healed chains, captured before any settlement: the
    // expected heads the merge must never rewrite.
    let head_a = p.a.kernel.chain_head().expect("head A");
    let healed_a = p.a.kernel.receipts().expect("chain A");
    let head_b = p.b.kernel.chain_head().expect("head B");
    let healed_b = p.b.kernel.receipts().expect("chain B");
    verify_chain_against_head(&healed_a, &head_a).expect("healed A verifies at capture");
    verify_chain_against_head(&healed_b, &head_b).expect("healed B verifies at capture");

    // No re-verdict against an open conflict: there is no
    // settled disposition to record yet.
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &p.conflict_a,
            &carol_op,
            ReVerdict::Stands,
            PersonId::new(FOUNDER),
            NOW
        ),
        Err(ReVerdictError::ConflictStillOpen)
    );

    // SETTLE: at A the remote claim wins by composition
    // (cancel, then resolve); at B the local claim stands.
    let (cancel_op, cancel_cmd) = resolve_at_a(&mut p);
    let resolved_b = p.b.kernel.execute(
        &request(
            t,
            Some(principal(FOUNDER, Some(t))),
            Command::ResolveConflict {
                tenant: tid.clone(),
                conflict: p.conflict_b.clone(),
                winner: ConflictWinner::Local,
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(
        resolved_b.is_executed(),
        "resolution at B executes: {resolved_b:?}"
    );

    // RECORD THE RE-VERDICTS — one per conflicted command,
    // at each node: carol's claim stands; bob's claim is
    // compensated by alice's cancel at A, superseded at B.
    let stands_a =
        p.a.kernel
            .record_reverdict(
                &tid,
                &p.conflict_a,
                &carol_op,
                ReVerdict::Stands,
                PersonId::new(FOUNDER),
                NOW,
            )
            .expect("carol's claim stands at A");
    assert_eq!(stands_a.verdict, ReVerdict::Stands);
    assert_eq!(stands_a.subject_op_id, carol_op);
    let comp_a =
        p.a.kernel
            .record_reverdict(
                &tid,
                &p.conflict_a,
                &bob_op,
                ReVerdict::CompensatedBy {
                    command: cancel_cmd.clone(),
                    by_op_id: cancel_op.clone(),
                },
                PersonId::new(FOUNDER),
                NOW,
            )
            .expect("bob's claim is compensated at A");
    assert_eq!(comp_a.subject_op_id, bob_op);
    p.b.kernel
        .record_reverdict(
            &tid,
            &p.conflict_b,
            &carol_op,
            ReVerdict::Stands,
            PersonId::new(FOUNDER),
            NOW,
        )
        .expect("carol's claim stands at B");
    p.b.kernel
        .record_reverdict(
            &tid,
            &p.conflict_b,
            &bob_op,
            ReVerdict::Superseded,
            PersonId::new(FOUNDER),
            NOW,
        )
        .expect("bob's claim is superseded at B");

    // Exactly one standing claim in the merged accounting —
    // and both nodes name the same winner.
    assert_eq!(
        p.a.kernel.effective_verdict(&carol_op).expect("effective"),
        Some(EffectiveVerdict::Stands)
    );
    assert_eq!(
        p.b.kernel.effective_verdict(&carol_op).expect("effective"),
        Some(EffectiveVerdict::Stands)
    );
    assert_eq!(
        p.a.kernel.effective_verdict(&bob_op).expect("effective"),
        Some(EffectiveVerdict::CompensatedBy {
            command: cancel_cmd.clone(),
            by_op_id: cancel_op.clone(),
        })
    );
    assert_eq!(
        p.b.kernel.effective_verdict(&bob_op).expect("effective"),
        Some(EffectiveVerdict::Superseded)
    );
    let standing = [&carol_op, &bob_op]
        .iter()
        .filter(|op| {
            matches!(
                p.a.kernel.effective_verdict(op).expect("effective"),
                Some(EffectiveVerdict::Stands)
            )
        })
        .count();
    assert_eq!(
        standing, 1,
        "exactly one claim stands in the merged accounting"
    );

    // The registry's first verdicts are untouched history:
    // both still say Conflicted — the re-verdicts are later
    // words about the same operations, not edits.
    assert!(matches!(
        p.a.kernel
            .store()
            .get_applied(&carol_op)
            .expect("registry read")
            .expect("carol's op recorded")
            .verdict,
        RecordedVerdict::Conflicted(_)
    ));
    assert!(matches!(
        p.b.kernel
            .store()
            .get_applied(&bob_op)
            .expect("registry read")
            .expect("bob's op recorded")
            .verdict,
        RecordedVerdict::Conflicted(_)
    ));

    // The seat itself: exactly one holder at both nodes, and
    // it is carol.
    for node in [&p.a, &p.b] {
        let occ = node
            .kernel
            .store()
            .get_occurrence(&tid, &p.occ)
            .expect("read occurrence")
            .expect("occurrence exists");
        assert_eq!(occ.seats_taken, 1, "exactly one seat, held once");
        let holders = node
            .kernel
            .store()
            .reservations_for_occurrence(&tid, &p.occ)
            .expect("reservations");
        let held: Vec<_> = holders
            .iter()
            .filter(|r| r.state == civic_core::ReservationState::Held)
            .collect();
        assert_eq!(held.len(), 1, "exactly one live hold");
        assert_eq!(held[0].id.as_str(), "res-carol");
        // Bob's claim survives as a record at A — cancelled,
        // not erased (the compensation the re-verdict names).
        for r in &holders {
            if r.id.as_str() == "res-bob" {
                assert_eq!(r.state, civic_core::ReservationState::Cancelled);
            }
        }
    }

    // Chains: settlement and re-verdicts were APPENDED. Each
    // healed chain is still a prefix of its grown chain and
    // still verifies against the expected head captured at
    // heal; each grown chain verifies whole.
    for (kernel, healed, head) in [
        (&p.a.kernel, &healed_a, &head_a),
        (&p.b.kernel, &healed_b, &head_b),
    ] {
        let grown = kernel.receipts().expect("grown chain");
        assert!(grown.len() > healed.len(), "the chain grew by appends only");
        assert_eq!(
            &grown[..healed.len()],
            &healed[..],
            "history is a prefix of the grown chain — nothing was rewritten"
        );
        verify_chain_against_head(&grown[..head.count as usize], head)
            .expect("the healed prefix still verifies against its expected head");
        verify_chain(&grown).expect("the grown chain verifies");
    }
    // The re-verdicts are on A's chain as receipts.
    assert!(p
        .a
        .kernel
        .receipts()
        .expect("chain A")
        .iter()
        .any(|r| r.event == ReceiptEvent::ReVerdictRecorded && r.detail.contains(&bob_op)));

    // Re-verdicts survive a restart over the append log,
    // digest-identical (the Phase 10 restart discipline).
    let digest_before = p.a.kernel.store().digest();
    let path_a = p.path_a.clone();
    drop(p);
    let reopened = AppendLogStore::open(path_a.clone()).expect("reopen A log");
    assert_eq!(
        reopened.digest(),
        digest_before,
        "re-verdicts replay digest-identical"
    );
    let rv = reopened
        .get_reverdict(&bob_op)
        .expect("read re-verdict")
        .expect("bob's re-verdict survived the restart");
    assert!(matches!(rv.verdict, ReVerdict::CompensatedBy { .. }));
    let _ = std::fs::remove_file(&path_a);
}

#[test]
fn reverdict_validation_refuses_unsettled_and_phantom_settlements() {
    let mut p = capacity_partition("reverdict-validation");
    let t = TENANT;
    let tid = TenantId::new(t);
    let founder = PersonId::new(FOUNDER);

    // An unknown conflict settles nothing.
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &ConflictId::new("no-such-conflict"),
            &p.carol_op,
            ReVerdict::Stands,
            founder.clone(),
            NOW
        ),
        Err(ReVerdictError::UnknownConflict)
    );
    // An open conflict has no settled disposition.
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &p.conflict_a,
            &p.carol_op,
            ReVerdict::Stands,
            founder.clone(),
            NOW
        ),
        Err(ReVerdictError::ConflictStillOpen)
    );

    let (cancel_op, cancel_cmd) = resolve_at_a(&mut p);

    // A subject that is not a party: the scenery CreatePlace
    // op disputes a Place, not the conflict's occurrence.
    let place_op =
        p.a.kernel
            .export_ops(&tid, 0)
            .expect("export A")
            .into_iter()
            .find(|op| matches!(op.envelope.command, Command::CreatePlace { .. }))
            .expect("the place op is in A's op log")
            .op_id();
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &p.conflict_a,
            &place_op,
            ReVerdict::Stands,
            founder.clone(),
            NOW
        ),
        Err(ReVerdictError::SubjectNotParty)
    );
    // Superseded is the remote party's disposition, not the
    // local claim's.
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &p.conflict_a,
            &p.bob_op,
            ReVerdict::Superseded,
            founder.clone(),
            NOW
        ),
        Err(ReVerdictError::SubjectNotParty)
    );
    // CompensatedBy is not the remote party's disposition:
    // carol's claim never executed at A before resolution,
    // so there is no local execution of hers to compensate.
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &p.conflict_a,
            &p.carol_op,
            ReVerdict::CompensatedBy {
                command: cancel_cmd.clone(),
                by_op_id: cancel_op.clone(),
            },
            founder.clone(),
            NOW
        ),
        Err(ReVerdictError::SubjectNotParty)
    );
    // A phantom compensator: an op id this node never
    // recorded an operation at.
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &p.conflict_a,
            &p.bob_op,
            ReVerdict::CompensatedBy {
                command: cancel_cmd.clone(),
                by_op_id: "node-a#999999".to_string(),
            },
            founder.clone(),
            NOW
        ),
        Err(ReVerdictError::UnknownCompensatingOp)
    );
    // A real op id naming the wrong command: bob's own
    // reserve op executed a ReserveOccurrence, not the
    // cancel the re-verdict names.
    assert_eq!(
        p.a.kernel.record_reverdict(
            &tid,
            &p.conflict_a,
            &p.bob_op,
            ReVerdict::CompensatedBy {
                command: cancel_cmd.clone(),
                by_op_id: p.bob_op.clone(),
            },
            founder.clone(),
            NOW
        ),
        Err(ReVerdictError::CompensatorMismatch)
    );

    // The honest record lands — and a later settlement may
    // revise it (the record is revisioned; the effective
    // verdict follows the latest revision).
    let first =
        p.a.kernel
            .record_reverdict(
                &tid,
                &p.conflict_a,
                &p.bob_op,
                ReVerdict::CompensatedBy {
                    command: cancel_cmd.clone(),
                    by_op_id: cancel_op.clone(),
                },
                founder.clone(),
                NOW,
            )
            .expect("the honest re-verdict records");
    assert_eq!(first.revision, Revision(1));
    let revised =
        p.a.kernel
            .record_reverdict(
                &tid,
                &p.conflict_a,
                &p.bob_op,
                ReVerdict::CompensatedBy {
                    command: cancel_cmd.clone(),
                    by_op_id: cancel_op.clone(),
                },
                founder,
                NOW,
            )
            .expect("a re-verdict may be revised by a later settlement");
    assert_eq!(revised.revision, Revision(2));
    assert_eq!(
        p.a.kernel
            .reverdict_for(&p.bob_op)
            .expect("read re-verdict")
            .expect("recorded")
            .revision,
        Revision(2)
    );
    // Nothing was ever decided about an unknown operation.
    assert_eq!(
        p.a.kernel
            .effective_verdict("node-b#424242")
            .expect("effective"),
        None
    );
}

#[test]
fn three_node_mesh_converges() {
    let (mut a, _) = make_node(
        "trio",
        "node-a",
        0xA1,
        vec![peer_decl("node-b", 0xB2), peer_decl("node-c", 0xC3)],
    );
    let (mut b, _) = make_node(
        "trio",
        "node-b",
        0xB2,
        vec![peer_decl("node-a", 0xA1), peer_decl("node-c", 0xC3)],
    );
    let (mut c, _) = make_node(
        "trio",
        "node-c",
        0xC3,
        vec![peer_decl("node-a", 0xA1), peer_decl("node-b", 0xB2)],
    );
    provision(&mut a);
    provision(&mut b);
    provision(&mut c);
    let base_a = cursor(&a.kernel);
    let t = TENANT;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));

    // A authors: a work order, its assignment, a document.
    exec_ok(
        &mut a.kernel,
        t,
        alice.clone(),
        Command::CreateWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            project: ProjectId::new("p-1"),
            title: "Mesh the thing".to_string(),
        },
        "create work order",
    );
    exec_ok(
        &mut a.kernel,
        t,
        alice,
        Command::AssignWorkOrder {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            work_order: WorkOrderId::new("wo-1"),
            assignee: PersonId::new(WORKER),
        },
        "assign work order",
    );
    create_doc(&mut a, "doc-1", "Trio doc");

    let to_b = transmit(&a, &mut b, base_a);
    let to_c = transmit(&a, &mut c, base_a);
    assert!(to_b.iter().all(|o| o.is_applied()), "A->B: {to_b:?}");
    assert!(to_c.iter().all(|o| o.is_applied()), "A->C: {to_c:?}");
    for node in [&b, &c] {
        let wo = node
            .kernel
            .store()
            .get_work_order(&tid, &WorkOrderId::new("wo-1"))
            .expect("read work order")
            .expect("work order replicated");
        assert_eq!(wo.title, "Mesh the thing");
        let (body, _) = doc_body(&node.kernel, "doc-1");
        assert_eq!(body, "Trio doc");
        verify_chain(&node.kernel.receipts().expect("receipts")).expect("chain verifies");
    }

    // B authors the acceptance; it converges at A and C.
    let base_b = cursor(&b.kernel);
    exec_ok(
        &mut b.kernel,
        t,
        Some(principal(WORKER, Some(t))),
        Command::AcceptAssignment {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(1),
        },
        "bob accepts at B",
    );
    let b_to_a = transmit(&b, &mut a, base_b);
    let b_to_c = transmit(&b, &mut c, base_b);
    assert!(b_to_a.iter().all(|o| o.is_applied()), "B->A: {b_to_a:?}");
    assert!(b_to_c.iter().all(|o| o.is_applied()), "B->C: {b_to_c:?}");
    for node in [&a, &c] {
        let assignment = node
            .kernel
            .store()
            .get_assignment(&tid, &AssignmentId::new("a-1"))
            .expect("read assignment")
            .expect("assignment replicated");
        assert_eq!(
            assignment.state,
            civic_core::AssignmentState::Accepted,
            "all three nodes agree on the assignment"
        );
    }
}

#[test]
fn mesh_state_survives_restart() {
    let (mut a, path_a) = make_node("restart", "node-a", 0xA1, vec![peer_decl("node-b", 0xB2)]);
    let (mut b, _path_b) = make_node("restart", "node-b", 0xB2, vec![peer_decl("node-a", 0xA1)]);
    provision(&mut a);
    provision(&mut b);
    let base_a = cursor(&a.kernel);
    create_doc(&mut a, "doc-1", "Base text");
    let applied = transmit(&a, &mut b, base_a);
    assert!(applied.iter().all(|o| o.is_applied()));
    let sync_a = cursor(&a.kernel);
    let sync_b = cursor(&b.kernel);
    revise_doc(&mut a, "doc-1", "A version", 1);
    revise_doc(&mut b, "doc-1", "B version", 1);
    let outcomes = transmit(&b, &mut a, sync_b);
    let conflict_id = match &outcomes[0] {
        ImportOutcome::Conflicted { conflict, .. } => conflict.clone(),
        other => panic!("expected Conflicted, got {other:?}"),
    };
    let digest_before = a.kernel.store().digest();
    let b_ops = b
        .kernel
        .export_ops(&TenantId::new(TENANT), sync_b)
        .expect("export B ops");
    let _ = sync_a;
    drop(a);
    drop(b);

    // Reopen A's log and compare the replayed store BEFORE
    // rebind (the Phase 3/6/9 lesson: bootstrap grants are
    // additive at bind; peers here agree, so nothing is added
    // — but the comparison discipline is the replayed store).
    let reopened = AppendLogStore::open(path_a.clone()).expect("reopen A log");
    assert_eq!(
        reopened.digest(),
        digest_before,
        "the whole mesh state — conflict, registry, posture — replays"
    );
    let spec = mesh_spec();
    let mut a2 = Kernel::bind_mesh(
        reopened,
        vec![common::operator_grant(&spec)],
        Some(identity("node-a", 0xA1)),
        vec![peer_decl("node-b", 0xB2)],
    )
    .expect("rebind A");
    let record = a2
        .store()
        .get_conflict(&TenantId::new(TENANT), &conflict_id)
        .expect("read conflict")
        .expect("conflict survived the restart");
    assert_eq!(record.state, ConflictState::Open);
    assert_eq!(
        posture(&a2, SyncEntityKind::ContentDocument, "doc-1"),
        SyncState::Conflicted
    );
    // The registry survived: B's op is still decided.
    let replay = a2.import_op(&b_ops[0], NOW);
    assert!(
        matches!(
            replay,
            ImportOutcome::AlreadyRecorded(RecordedVerdict::Conflicted(_))
        ),
        "verdict survived the restart: {replay:?}"
    );
    verify_chain(&a2.receipts().expect("receipts")).expect("chain verifies after restart");
    let _ = std::fs::remove_file(&path_a);
}

#[test]
fn mesh_bind_rules() {
    // Export without a node identity is refused: a node that
    // cannot sign cannot originate operations.
    let spec = mesh_spec();
    let plain = Kernel::bind(
        AppendLogStore::open(log_path("mesh-bindrules-plain")).expect("open"),
        vec![common::operator_grant(&spec)],
    )
    .expect("plain bind");
    assert_eq!(
        plain.export_ops(&TenantId::new(TENANT), 0),
        Err(civic_core::MeshError::NoNodeIdentity)
    );

    // A peer re-key at bind refuses: same (tenant, node),
    // different public key than the record holds.
    let path = log_path("mesh-bindrules-rekey");
    let store = AppendLogStore::open(path.clone()).expect("open");
    let _first = Kernel::bind_mesh(
        store,
        vec![common::operator_grant(&spec)],
        Some(identity("node-a", 0xA1)),
        vec![peer_decl("node-b", 0xB2)],
    )
    .expect("first bind records the peer");
    let store2 = AppendLogStore::open(path.clone()).expect("reopen");
    let mut wrong_key = peer_decl("node-b", 0xB2);
    wrong_key.public_key = identity("node-b", 0x99).public_key_hex();
    let refused = Kernel::bind_mesh(
        store2,
        vec![common::operator_grant(&spec)],
        Some(identity("node-a", 0xA1)),
        vec![wrong_key],
    );
    assert!(
        matches!(refused, Err(BindError::PeerDisagreement(_))),
        "re-keying a peer at bind refuses"
    );
    let _ = std::fs::remove_file(&path);
}

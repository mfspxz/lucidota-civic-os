//! Follow-up 17: the peer revocation ceremony.
//!
//! Phase 10 named the gap ("revocation and key rotation
//! have no ceremony — rotating a peer's key is currently
//! impossible without a new store") and follow-up 9 refused
//! to build `civic mesh unpair` because the concept did not
//! exist. This is the concept: a revocation is a deployment
//! record (a `PeerRevocation` in the store, written through
//! `Kernel::revoke_peer`) naming the exact declaration it
//! retires. The declaration stays in the log's history; the
//! revocation is a later record that ends its force.
//!
//! The proofs, in order:
//! - after revocation, imports from the peer refuse with
//!   the typed `PeerRevoked` reason (not `UndeclaredPeer` —
//!   the registry records that trust was withdrawn), the
//!   refusal is itself recorded, and the op does not apply;
//! - verdicts recorded BEFORE the revocation stand exactly:
//!   re-importing an already-decided op answers the recorded
//!   verdict (idempotence is import's step 1, before the
//!   peer check), and the receiver's chain still verifies;
//! - the refusals are typed: revoking a never-declared node
//!   is `PeerNotDeclared`, a second revocation of the same
//!   declaration is `PeerAlreadyRevoked`, and the store
//!   backstop refuses a revocation naming a key that is not
//!   the declaration in force;
//! - key rotation is revoke + re-pair: after B revokes A's
//!   old key and records A's rotated declaration, ops
//!   signed with the new key apply, and an op signed with
//!   the OLD key — captured before the rotation — dies at
//!   the signature check against the new declaration;
//! - the ceremony survives a restart: the revocation is an
//!   append-log record, replayed like every other, and the
//!   reopened store's digest equals the closed store's.

mod common;

use civic_core::store::{PeerStore, PlaceStore, StoreError};
use civic_core::{
    verify_chain, Command, ImportOutcome, Kernel, MeshError, NodeId, NodeIdentity, PeerDeclaration,
    PeerRevocation, PersonId, PlaceId, RecordedVerdict, RejectionReason, SignedOp,
    TenantConfiguration, TenantId,
};
use civic_store::AppendLogStore;
use common::{config_for, exec_ok, principal, TenantSpec, FOUNDER, NOW, OPERATOR};

const TENANT: &str = "mesh-pals";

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

fn mesh_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    for def in cfg.role_definitions.iter_mut() {
        if def.name == spec.admin_role {
            def.capability_actions
                .extend(["place.create"].iter().map(|s| s.to_string()));
        }
    }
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

struct Node {
    kernel: Kernel<AppendLogStore>,
    path: std::path::PathBuf,
}

fn bind_node(path: std::path::PathBuf, name: &str, seed: u8, peers: Vec<PeerDeclaration>) -> Node {
    let spec = mesh_spec();
    let store = AppendLogStore::open(path.clone()).expect("open node log");
    let kernel = Kernel::bind_mesh(
        store,
        vec![common::operator_grant(&spec)],
        Some(identity(name, seed)),
        peers,
    )
    .expect("node binds");
    Node { kernel, path }
}

fn make_node(test: &str, name: &str, seed: u8, peers: Vec<PeerDeclaration>) -> Node {
    bind_node(
        log_path(&format!("revoke-{test}-{name}")),
        name,
        seed,
        peers,
    )
}

/// The identical provisioning every node runs locally:
/// tenant + founder. Deployment provisions; replication
/// starts after.
fn provision(node: &mut Node) {
    let spec = mesh_spec();
    let t = TENANT;
    let tid = TenantId::new(t);
    exec_ok(
        &mut node.kernel,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(mesh_config(&spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    exec_ok(
        &mut node.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new(FOUNDER),
            display_name: FOUNDER.to_string(),
        },
        "create person",
    );
}

fn two_nodes(test: &str) -> (Node, Node) {
    let mut a = make_node(test, "node-a", 0xA1, vec![peer_decl("node-b", 0xB2)]);
    let mut b = make_node(test, "node-b", 0xB2, vec![peer_decl("node-a", 0xA1)]);
    provision(&mut a);
    provision(&mut b);
    (a, b)
}

fn cursor(node: &Node) -> u64 {
    node.kernel.receipts().expect("receipts").len() as u64 - 1
}

fn create_place(node: &mut Node, id: &str) {
    let t = TENANT;
    exec_ok(
        &mut node.kernel,
        t,
        Some(principal(FOUNDER, Some(t))),
        Command::CreatePlace {
            tenant: TenantId::new(t),
            place: PlaceId::new(id),
            name: format!("Place {id}"),
        },
        "create place",
    );
}

fn export_from(node: &Node, after_seq: u64) -> Vec<SignedOp> {
    node.kernel
        .export_ops(&TenantId::new(TENANT), after_seq)
        .expect("export ops")
}

fn has_place(node: &Node, id: &str) -> bool {
    node.kernel
        .store()
        .get_place(&TenantId::new(TENANT), &PlaceId::new(id))
        .expect("read place")
        .is_some()
}

#[test]
fn revocation_refuses_imports_and_recorded_verdicts_stand() {
    let (mut a, mut b) = two_nodes("refuses");
    let base_a = cursor(&a);
    let tid = TenantId::new(TENANT);

    // Before revocation: an op from A applies at B.
    create_place(&mut a, "plaza");
    let ops = export_from(&a, base_a);
    assert_eq!(ops.len(), 1);
    let outcome = b.kernel.import_op(&ops[0], NOW);
    assert!(
        matches!(outcome, ImportOutcome::Applied(_)),
        "first import applies: {outcome:?}"
    );
    assert!(has_place(&b, "plaza"));

    // The ceremony: B revokes node-a. The returned record
    // names the exact declaration retired.
    let revocation = b
        .kernel
        .revoke_peer(&tid, &NodeId::new("node-a"))
        .expect("revocation records");
    assert_eq!(
        revocation,
        PeerRevocation {
            node: NodeId::new("node-a"),
            tenant: tid.clone(),
            public_key: peer_decl("node-a", 0xA1).public_key,
        }
    );
    // Provable from the store alone: no declaration in
    // force, the revocation on record, the tenant's peer
    // list empty of node-a.
    let store = b.kernel.store();
    assert_eq!(
        store.get_peer(&tid, &NodeId::new("node-a")).expect("read"),
        None
    );
    assert_eq!(
        store
            .get_peer_revocation(&tid, &NodeId::new("node-a"))
            .expect("read"),
        Some(revocation.clone())
    );
    assert!(store.peers_in_tenant(&tid).expect("read").is_empty());
    assert_eq!(
        store.peer_revocations_in_tenant(&tid).expect("read"),
        vec![revocation]
    );

    // The already-decided op still answers its recorded
    // verdict: idempotence precedes the peer check, so the
    // revocation does not reach back and rewrite history.
    let outcome = b.kernel.import_op(&ops[0], NOW);
    assert!(
        matches!(
            outcome,
            ImportOutcome::AlreadyRecorded(RecordedVerdict::Applied)
        ),
        "recorded verdict stands: {outcome:?}"
    );

    // A new op from the revoked peer refuses, typed
    // PeerRevoked — and does not apply.
    create_place(&mut a, "depot");
    let ops2 = export_from(&a, base_a);
    let new_op = ops2
        .iter()
        .find(|op| op.envelope.origin_seq != ops[0].envelope.origin_seq)
        .expect("the new op is in the export");
    let outcome = b.kernel.import_op(new_op, NOW);
    match &outcome {
        ImportOutcome::RejectedRemote { reason, receipt } => {
            assert_eq!(*reason, RejectionReason::PeerRevoked);
            assert!(receipt.is_some(), "the rejection is receipted");
        }
        other => panic!("revoked peer's op refuses: {other:?}"),
    }
    assert!(!has_place(&b, "depot"));

    // The refusal itself is recorded: re-importing the same
    // op answers the recorded verdict, not a fresh refusal.
    let outcome = b.kernel.import_op(new_op, NOW);
    assert!(
        matches!(
            outcome,
            ImportOutcome::AlreadyRecorded(RecordedVerdict::RejectedRemote(ref s)) if s.as_str() == "PeerRevoked"
        ),
        "refusal recorded as PeerRevoked: {outcome:?}"
    );

    // B's chain — applications, the rejection receipt, all
    // of it — verifies end to end.
    let receipts = b.kernel.receipts().expect("receipts");
    verify_chain(&receipts).expect("receiver chain verifies");
}

#[test]
fn revocation_refusals_are_typed() {
    let (mut a, mut b) = two_nodes("refusals");
    let tid = TenantId::new(TENANT);
    let _ = &mut a;

    // Never declared: PeerNotDeclared — distinct from
    // already-revoked, so an operator can tell "we never
    // paired" from "we already unpaired".
    let err = b
        .kernel
        .revoke_peer(&tid, &NodeId::new("node-never"))
        .expect_err("unknown peer refuses");
    assert!(
        matches!(err, MeshError::PeerNotDeclared { .. }),
        "typed refusal: {err:?}"
    );

    // Declared: the ceremony succeeds once…
    b.kernel
        .revoke_peer(&tid, &NodeId::new("node-a"))
        .expect("first revocation records");
    // …and only once.
    let err = b
        .kernel
        .revoke_peer(&tid, &NodeId::new("node-a"))
        .expect_err("double revocation refuses");
    assert!(
        matches!(err, MeshError::PeerAlreadyRevoked { .. }),
        "typed refusal: {err:?}"
    );

    // The store backstop: a revocation naming a key that is
    // not the declaration in force records nothing.
    let mut store = AppendLogStore::open(b.path.clone()).expect("reopen log");
    let bogus = PeerRevocation {
        node: NodeId::new("node-a"),
        tenant: tid.clone(),
        public_key: peer_decl("node-b", 0xB2).public_key,
    };
    let err = store
        .record_peer_revocation(bogus)
        .expect_err("store refuses a revocation of nothing in force");
    assert!(
        matches!(err, StoreError::AlreadyExists { .. }),
        "store backstop: {err:?}"
    );
    assert_eq!(
        store.peer_revocations_in_tenant(&tid).expect("read").len(),
        1,
        "only the real revocation is on record"
    );
}

#[test]
fn rotation_revoke_repair_and_the_old_key_dies() {
    let (mut a, mut b) = two_nodes("rotation");
    let base_a = cursor(&a);
    let tid = TenantId::new(TENANT);

    // Capture an op signed with A's ORIGINAL key, but do
    // not deliver it yet.
    create_place(&mut a, "old-market");
    let captured = export_from(&a, base_a);
    assert_eq!(captured.len(), 1);

    // B revokes A's original declaration.
    b.kernel
        .revoke_peer(&tid, &NodeId::new("node-a"))
        .expect("revocation records");

    // A rotates: a new seed for the same node name. B
    // re-pairs: the rotated declaration is provisioned at
    // bind over B's existing log — the ordinary declaration
    // path, no special rotation verb anywhere.
    let b_path = b.path.clone();
    drop(b);
    let mut b = bind_node(b_path, "node-b", 0xB2, vec![peer_decl("node-a", 0xA9)]);
    assert_eq!(
        b.kernel
            .store()
            .get_peer(&tid, &NodeId::new("node-a"))
            .expect("read"),
        Some(peer_decl("node-a", 0xA9)),
        "the rotated declaration stands"
    );
    // The revocation is still on record — superseded by the
    // later declaration, never edited away.
    assert_eq!(
        b.kernel
            .store()
            .peer_revocations_in_tenant(&tid)
            .expect("read")
            .len(),
        1
    );

    // The captured op, signed with the OLD key, now dies at
    // the signature check against the rotated declaration.
    let outcome = b.kernel.import_op(&captured[0], NOW);
    assert!(
        matches!(
            outcome,
            ImportOutcome::RejectedRemote {
                reason: RejectionReason::BadSignature,
                ..
            }
        ),
        "old key dies: {outcome:?}"
    );
    assert!(!has_place(&b, "old-market"));

    // A rebinds with its rotated identity over its own log
    // and authors fresh state; the new key's ops apply.
    let a_path = a.path.clone();
    drop(a);
    let mut a = bind_node(a_path, "node-a", 0xA9, vec![peer_decl("node-b", 0xB2)]);
    let base_a = cursor(&a);
    create_place(&mut a, "new-market");
    let ops = export_from(&a, base_a);
    assert_eq!(ops.len(), 1);
    let outcome = b.kernel.import_op(&ops[0], NOW);
    assert!(
        matches!(outcome, ImportOutcome::Applied(_)),
        "rotated key applies: {outcome:?}"
    );
    assert!(has_place(&b, "new-market"));
}

#[test]
fn revocation_survives_restart() {
    let (mut a, mut b) = two_nodes("restart");
    let tid = TenantId::new(TENANT);
    b.kernel
        .revoke_peer(&tid, &NodeId::new("node-a"))
        .expect("revocation records");
    let digest_before = b.kernel.store().digest();
    let b_path = b.path.clone();
    drop(b);

    // Replay alone reproduces the state byte-for-byte —
    // the digest is compared on the replayed store BEFORE
    // any rebind, per the Phase 10 restart lesson (a rebind
    // re-records its bootstrap grant in the log; that is a
    // new act, not replay drift).
    let replayed = AppendLogStore::open(b_path.clone()).expect("replay log");
    assert_eq!(replayed.digest(), digest_before);
    drop(replayed);

    // Rebind with NO peers passed: the revocation stands
    // from the log alone, and the peer stays revoked.
    let mut b = bind_node(b_path, "node-b", 0xB2, Vec::new());
    assert_eq!(
        b.kernel
            .store()
            .get_peer(&tid, &NodeId::new("node-a"))
            .expect("read"),
        None
    );
    assert!(b
        .kernel
        .store()
        .get_peer_revocation(&tid, &NodeId::new("node-a"))
        .expect("read")
        .is_some());

    // And it still bites: a fresh op from A refuses.
    let base_a = cursor(&a);
    create_place(&mut a, "plaza");
    let ops = export_from(&a, base_a);
    let outcome = b.kernel.import_op(&ops[0], NOW);
    assert!(
        matches!(
            outcome,
            ImportOutcome::RejectedRemote {
                reason: RejectionReason::PeerRevoked,
                ..
            }
        ),
        "revocation survives restart and refuses: {outcome:?}"
    );
}

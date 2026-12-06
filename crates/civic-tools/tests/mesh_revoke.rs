//! Follow-up 17: the peer revocation ceremony, proven
//! end-to-end against the real `civic` binary and two real
//! `civic init` deployments.
//!
//! Phase 10 named the gap (no revocation, no key rotation
//! short of a new store) and follow-up 9 refused `mesh
//! unpair` because the mesh had no peer-removal concept.
//! The concept now exists — a `PeerRevocation` deployment
//! record written through `Kernel::revoke_peer` — and this
//! is its surface proof:
//!
//! - pair both ways, exchange an op (Applied);
//! - `mesh unpair` retires the declaration: provable from
//!   B's log alone (no declaration in force, the revocation
//!   on record naming the retired key, `mesh peers` shows
//!   the REVOKED line);
//! - a fresh op from the revoked peer refuses
//!   `RejectedRemote(PeerRevoked)` at import, while the
//!   already-recorded Applied verdict for the earlier op
//!   still answers `AlreadyRecorded` — revocation does not
//!   reach back;
//! - unpairing again refuses `AlreadyRevoked`; unpairing a
//!   node never paired refuses `UnknownPeer`; both change
//!   nothing;
//! - key rotation is unpair + re-pair: A re-enables with a
//!   fresh seed (the deliberate operator act follow-up 9
//!   described — remove `mesh.json`, enable again), B pairs
//!   with the rotated artifact, and A's next op applies.
//!   Even then, the op B rejected while A was revoked
//!   keeps its recorded verdict: re-export re-signs it with
//!   the new key, but the envelope — and so the op identity
//!   and digest — is unchanged, and the registry answers
//!   the first verdict.

use civic_core::store::PeerStore;
use civic_core::{verify_chain, NodeId, PeerDeclaration, PeerRevocation, TenantId};
use civic_store::AppendLogStore;
use std::path::{Path, PathBuf};
use std::process::Output;

const TENANT: &str = "pals";

fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!("cli-revoke-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn civic(dir: &Path, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_civic"))
        .args(args)
        .arg("--dir")
        .arg(dir)
        .output()
        .expect("civic binary runs")
}

fn civic_ok(dir: &Path, args: &[&str]) -> String {
    let out = civic(dir, args);
    assert!(
        out.status.success(),
        "civic {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn civic_refuses(dir: &Path, args: &[&str], refusal: &str) {
    let out = civic(dir, args);
    assert!(
        !out.status.success(),
        "civic {args:?} unexpectedly succeeded: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(refusal),
        "civic {args:?} should refuse with {refusal}, stderr: {stderr}"
    );
}

fn init(dir: &Path, tenant: &str) {
    let out = civic(dir, &["init", "--tenant", tenant, "--name", "Alice"]);
    assert!(
        out.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn enable(dir: &Path, node: &str) {
    let stdout = civic_ok(dir, &["mesh", "enable", "--node", node]);
    assert!(stdout.contains(&format!("node:       {node}")), "{stdout}");
}

fn offer(dir: &Path, out_path: &Path) -> serde_json::Value {
    let stdout = civic_ok(
        dir,
        &["mesh", "offer", "--out", out_path.to_str().expect("path")],
    );
    assert!(stdout.contains("pairing artifact written"), "{stdout}");
    let text = std::fs::read_to_string(out_path).expect("artifact readable");
    serde_json::from_str(&text).expect("artifact parses")
}

fn log_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("civic-log.jsonl")).expect("log readable")
}

fn peer_on_record(dir: &Path, node: &str) -> Option<PeerDeclaration> {
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    store
        .get_peer(&TenantId::new(TENANT), &NodeId::new(node))
        .expect("peer read")
}

fn revocation_on_record(dir: &Path, node: &str) -> Option<PeerRevocation> {
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    store
        .get_peer_revocation(&TenantId::new(TENANT), &NodeId::new(node))
        .expect("revocation read")
}

fn receipts(dir: &Path) -> Vec<civic_core::Receipt> {
    use civic_core::store::ReceiptStore;
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    ReceiptStore::receipts(&store).expect("receipts read")
}

#[test]
fn unpair_revokes_and_rotation_repairs() {
    let scratch = test_dir("ceremony");
    let a = scratch.join("a");
    let b = scratch.join("b");
    init(&a, TENANT);
    init(&b, TENANT);
    enable(&a, "node-a");
    enable(&b, "node-b");

    let offer_a_path = scratch.join("offer-a.json");
    let offer_b_path = scratch.join("offer-b.json");
    let offer_a = offer(&a, &offer_a_path);
    let _offer_b = offer(&b, &offer_b_path);
    let a_key_v1 = offer_a["public_key"].as_str().expect("key").to_string();

    civic_ok(
        &a,
        &["mesh", "pair", "--with", offer_b_path.to_str().unwrap()],
    );
    civic_ok(
        &b,
        &["mesh", "pair", "--with", offer_a_path.to_str().unwrap()],
    );
    assert_eq!(
        peer_on_record(&b, "node-a")
            .expect("A declared at B")
            .public_key,
        a_key_v1
    );

    // Exchange one op while trust stands: it applies.
    civic_ok(&a, &["invite", "Bob"]);
    let ops_a = scratch.join("ops-a.json");
    civic_ok(&a, &["mesh", "export", "--out", ops_a.to_str().unwrap()]);
    let stdout = civic_ok(&b, &["mesh", "import", "--from", ops_a.to_str().unwrap()]);
    assert!(stdout.contains("Applied"), "{stdout}");

    // The ceremony: B unpairs node-a.
    let stdout = civic_ok(&b, &["mesh", "unpair", "--node", "node-a"]);
    assert!(stdout.contains("unpaired node-a"), "{stdout}");
    assert!(stdout.contains(&a_key_v1), "{stdout}");

    // Provable from B's log alone: no declaration in force,
    // the revocation on record naming the retired key.
    assert_eq!(peer_on_record(&b, "node-a"), None);
    let revocation = revocation_on_record(&b, "node-a").expect("revocation on record");
    assert_eq!(revocation.public_key, a_key_v1);
    let stdout = civic_ok(&b, &["mesh", "peers"]);
    assert!(stdout.contains("0 peer(s) declared"), "{stdout}");
    assert!(stdout.contains("REVOKED"), "{stdout}");

    // A authors another op. Import at B: the first op's
    // recorded verdict stands (AlreadyRecorded), the new
    // one refuses as PeerRevoked.
    civic_ok(&a, &["invite", "Carol"]);
    civic_ok(&a, &["mesh", "export", "--out", ops_a.to_str().unwrap()]);
    let stdout = civic_ok(&b, &["mesh", "import", "--from", ops_a.to_str().unwrap()]);
    assert!(stdout.contains("AlreadyRecorded(Applied)"), "{stdout}");
    assert!(stdout.contains("RejectedRemote(PeerRevoked)"), "{stdout}");

    // The refusals: a second unpair, and unpairing a node
    // never paired. Both typed, both change nothing.
    let before = log_bytes(&b);
    civic_refuses(
        &b,
        &["mesh", "unpair", "--node", "node-a"],
        "AlreadyRevoked",
    );
    civic_refuses(
        &b,
        &["mesh", "unpair", "--node", "node-never"],
        "UnknownPeer",
    );
    assert_eq!(log_bytes(&b), before, "refused unpairs changed the log");

    // Key rotation: A retires its identity file (the
    // deliberate operator act) and enables afresh — a new
    // key under the same node name.
    std::fs::remove_file(a.join("mesh.json")).expect("identity file removed");
    enable(&a, "node-a");
    let offer_a2_path = scratch.join("offer-a2.json");
    let offer_a2 = offer(&a, &offer_a2_path);
    let a_key_v2 = offer_a2["public_key"].as_str().expect("key").to_string();
    assert_ne!(a_key_v1, a_key_v2, "rotation mints a new key");

    // B pairs with the rotated artifact: the revocation
    // left no declaration in force, so pairing is the
    // ordinary fresh declaration.
    let stdout = civic_ok(
        &b,
        &["mesh", "pair", "--with", offer_a2_path.to_str().unwrap()],
    );
    assert!(stdout.contains("paired with node-a"), "{stdout}");
    assert_eq!(
        peer_on_record(&b, "node-a")
            .expect("A re-declared at B")
            .public_key,
        a_key_v2
    );
    // The revocation record still stands in B's log —
    // superseded by the later declaration, never erased.
    assert_eq!(
        revocation_on_record(&b, "node-a").expect("revocation still on record"),
        revocation
    );
    let stdout = civic_ok(&b, &["mesh", "peers"]);
    assert!(stdout.contains("1 peer(s) declared"), "{stdout}");
    assert!(!stdout.contains("REVOKED"), "{stdout}");

    // A's next op applies under the rotated key. The full
    // export also re-offers Bob's and Carol's ops: both
    // answer their recorded verdicts (the registry is keyed
    // by op identity, and the envelopes never changed).
    civic_ok(&a, &["invite", "Dave"]);
    civic_ok(&a, &["mesh", "export", "--out", ops_a.to_str().unwrap()]);
    let stdout = civic_ok(&b, &["mesh", "import", "--from", ops_a.to_str().unwrap()]);
    assert!(stdout.contains("AlreadyRecorded(Applied)"), "{stdout}");
    assert!(
        stdout.contains("AlreadyRecorded(RejectedRemote(\"PeerRevoked\"))"),
        "{stdout}"
    );
    assert!(stdout.contains("1 applied"), "{stdout}");

    verify_chain(&receipts(&b)).expect("B chain verifies");
    verify_chain(&receipts(&a)).expect("A chain verifies");
}

//! The §27 `civic mesh` surface, proven end-to-end against
//! the real `civic` binary and two real `civic init`
//! deployments (follow-up 9; the CLI journal for follow-up 2
//! named `civic mesh pair …` NOT built):
//!
//! - `mesh_pairing_and_op_exchange_end_to_end` — two
//!   deployments enable mesh, exchange signed pairing
//!   artifacts, pair both ways (the declarations land on
//!   record in each side's own log), then exchange a signed
//!   operation each way: A's `civic invite` of Bob imports
//!   at B as an Applied re-execution receipted
//!   `mesh_origin=node-a`, and a place B's founder authors
//!   imports at A the same way. Re-import is idempotent.
//! - `mesh_pair_refusals_are_typed_and_change_nothing` —
//!   pairing with self, a tampered artifact (bad
//!   signature), re-pairing the same peer, re-pairing the
//!   same node name under a different key, and a
//!   tenant-mismatched artifact each refuse with their
//!   typed name and leave the deployment log byte-identical.
//! - `mesh_verbs_require_enable` — the mesh verbs refuse
//!   on a deployment that never enabled mesh; enabling
//!   twice refuses; and `mesh unpair` of a node that was
//!   never paired refuses `UnknownPeer` (the verb exists
//!   since follow-up 17 built the revocation ceremony it
//!   projects; the full ceremony is proven in
//!   mesh_revoke.rs).

use civic_core::store::{PeerStore, ReceiptStore};
use civic_core::{verify_chain, Command, ExecutionOutcome, PlaceId, ReceiptEvent, TenantId};
use civic_core::{NodeId, PeerDeclaration};
use civic_host::http::HttpRequest;
use civic_host::{Host, HostConfig};
use civic_store::AppendLogStore;
use std::path::{Path, PathBuf};
use std::process::Output;

const NOW: i64 = 1_800_000_000;
const TENANT: &str = "pals";

fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!("cli-mesh-{name}-{}", std::process::id()));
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

fn receipts(dir: &Path) -> Vec<civic_core::Receipt> {
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    ReceiptStore::receipts(&store).expect("receipts read")
}

fn peer_on_record(dir: &Path, tenant: &str, node: &str) -> Option<PeerDeclaration> {
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    store
        .get_peer(&TenantId::new(tenant), &NodeId::new(node))
        .expect("peer read")
}

fn read_config(dir: &Path) -> HostConfig {
    let text = std::fs::read_to_string(dir.join("config.json")).expect("config readable");
    serde_json::from_str(&text).expect("config parses as HostConfig")
}

fn founder_token(dir: &Path) -> String {
    read_config(dir)
        .credentials
        .iter()
        .find(|c| c.binding == "bind-alice")
        .map(|c| c.token.clone())
        .expect("founder credential exists")
}

fn post_as_founder(dir: &Path, tenant: &str, command: &Command) -> ExecutionOutcome {
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    let host = Host::start(store, read_config(dir)).expect("deployment starts");
    let req = HttpRequest {
        method: "POST".to_string(),
        path: format!("/t/{tenant}/commands"),
        headers: vec![
            ("host".to_string(), "localhost".to_string()),
            (
                "authorization".to_string(),
                format!("Bearer {}", founder_token(dir)),
            ),
        ],
        body: serde_json::to_vec(command).expect("command serializes"),
    };
    let resp = host.handle(&req, NOW);
    serde_json::from_slice(&resp.body).expect("response is an ExecutionOutcome projection")
}

#[test]
fn mesh_pairing_and_op_exchange_end_to_end() {
    let scratch = test_dir("e2e");
    let a = scratch.join("a");
    let b = scratch.join("b");
    init(&a, TENANT);
    init(&b, TENANT);
    enable(&a, "node-a");
    enable(&b, "node-b");

    let offer_a_path = scratch.join("offer-a.json");
    let offer_b_path = scratch.join("offer-b.json");
    let offer_a = offer(&a, &offer_a_path);
    let offer_b = offer(&b, &offer_b_path);
    assert_eq!(offer_a["kind"], "civic-pairing/1");
    assert_eq!(offer_a["node"], "node-a");
    assert_eq!(offer_b["tenant"], TENANT);

    // Pair both ways; each side records the other's
    // declaration in its own log.
    let stdout = civic_ok(
        &a,
        &["mesh", "pair", "--with", offer_b_path.to_str().unwrap()],
    );
    assert!(stdout.contains("paired with node-b"), "{stdout}");
    let stdout = civic_ok(
        &b,
        &["mesh", "pair", "--with", offer_a_path.to_str().unwrap()],
    );
    assert!(stdout.contains("paired with node-a"), "{stdout}");

    let decl_at_a = peer_on_record(&a, TENANT, "node-b").expect("B declared at A");
    assert_eq!(
        decl_at_a.public_key,
        offer_b["public_key"].as_str().expect("key in artifact"),
        "the declaration on record is the artifact's key"
    );
    let decl_at_b = peer_on_record(&b, TENANT, "node-a").expect("A declared at B");
    assert_eq!(
        decl_at_b.public_key,
        offer_a["public_key"].as_str().expect("key in artifact")
    );
    let stdout = civic_ok(&a, &["mesh", "peers"]);
    assert!(stdout.contains("node-b"), "{stdout}");

    // A authors an operation the ordinary pal way: an
    // invitation. It lands in A's op log at execution.
    civic_ok(&a, &["invite", "Bob"]);

    // Export A -> import B: the invitation re-executes at B
    // through the one pipeline and applies.
    let ops_a = scratch.join("ops-a.json");
    let stdout = civic_ok(&a, &["mesh", "export", "--out", ops_a.to_str().unwrap()]);
    assert!(
        stdout.contains("exported 1 signed operation(s)"),
        "{stdout}"
    );
    let stdout = civic_ok(&b, &["mesh", "import", "--from", ops_a.to_str().unwrap()]);
    assert!(stdout.contains("node-a#"), "{stdout}");
    assert!(stdout.contains("Applied"), "{stdout}");

    let b_receipts = receipts(&b);
    verify_chain(&b_receipts).expect("B chain verifies");
    let imported = b_receipts
        .iter()
        .find(|r| r.event == ReceiptEvent::PersonCreated)
        .expect("B holds the imported PersonCreated");
    assert!(
        imported.detail.contains("mesh_origin=node-a"),
        "import receipt names the origin: {}",
        imported.detail
    );

    // Re-import is idempotent: the recorded verdict stands
    // and B's chain does not grow.
    let chain_len = b_receipts.len();
    let stdout = civic_ok(&b, &["mesh", "import", "--from", ops_a.to_str().unwrap()]);
    assert!(stdout.contains("AlreadyRecorded"), "{stdout}");
    assert_eq!(receipts(&b).len(), chain_len, "re-import appends nothing");

    // B authors an operation of its own (its founder creates
    // a place over B's served surface) and exports it.
    let outcome = post_as_founder(
        &b,
        TENANT,
        &Command::CreatePlace {
            tenant: TenantId::new(TENANT),
            place: PlaceId::new("plaza-b"),
            name: "Plaza B".to_string(),
        },
    );
    match &outcome {
        ExecutionOutcome::Executed(r) => assert_eq!(r.event, ReceiptEvent::PlaceCreated),
        other => panic!("B's CreatePlace should execute, got {other:?}"),
    }
    let ops_b = scratch.join("ops-b.json");
    let stdout = civic_ok(&b, &["mesh", "export", "--out", ops_b.to_str().unwrap()]);
    assert!(
        stdout.contains("exported 1 signed operation(s)"),
        "{stdout}"
    );

    // Export B -> import A: applies the other way.
    let stdout = civic_ok(&a, &["mesh", "import", "--from", ops_b.to_str().unwrap()]);
    assert!(stdout.contains("node-b#"), "{stdout}");
    assert!(stdout.contains("Applied"), "{stdout}");
    let a_receipts = receipts(&a);
    verify_chain(&a_receipts).expect("A chain verifies");
    let imported = a_receipts
        .iter()
        .find(|r| r.event == ReceiptEvent::PlaceCreated)
        .expect("A holds the imported PlaceCreated");
    assert!(
        imported.detail.contains("mesh_origin=node-b"),
        "import receipt names the origin: {}",
        imported.detail
    );
}

#[test]
fn mesh_pair_refusals_are_typed_and_change_nothing() {
    let scratch = test_dir("refusals");
    let a = scratch.join("a");
    let b = scratch.join("b");
    let c = scratch.join("c");
    let d = scratch.join("d");
    init(&a, TENANT);
    init(&b, TENANT);
    init(&c, TENANT);
    init(&d, "other");
    enable(&a, "node-a");
    enable(&b, "node-b");
    enable(&c, "node-b"); // same node name as B, different seed/key
    enable(&d, "node-d");

    let offer_a = offer(&a, &scratch.join("offer-a.json"));
    let offer_b_path = scratch.join("offer-b.json");
    let offer_b = offer(&b, &offer_b_path);
    let offer_c_path = scratch.join("offer-c.json");
    let _offer_c = offer(&c, &offer_c_path);
    assert_ne!(
        offer_b["public_key"], _offer_c["public_key"],
        "B and C hold different keys under one node name"
    );
    let _ = offer_a;

    // Pairing with self.
    let before = log_bytes(&a);
    civic_refuses(
        &a,
        &[
            "mesh",
            "pair",
            "--with",
            scratch.join("offer-a.json").to_str().unwrap(),
        ],
        "PairingWithSelf",
    );
    assert_eq!(log_bytes(&a), before, "self-pairing changed the log");

    // A tampered artifact: the address edited after
    // issuance, so the signature no longer verifies.
    let mut tampered = offer_b.clone();
    tampered["address"] = serde_json::json!("127.0.0.1:9999");
    let tampered_path = scratch.join("offer-b-tampered.json");
    std::fs::write(
        &tampered_path,
        serde_json::to_string_pretty(&tampered).expect("serializes"),
    )
    .expect("write tampered artifact");
    let before = log_bytes(&a);
    civic_refuses(
        &a,
        &["mesh", "pair", "--with", tampered_path.to_str().unwrap()],
        "PairingSignatureInvalid",
    );
    assert_eq!(
        log_bytes(&a),
        before,
        "bad-signature pairing changed the log"
    );

    // The honest pairing succeeds...
    civic_ok(
        &a,
        &["mesh", "pair", "--with", offer_b_path.to_str().unwrap()],
    );
    assert!(peer_on_record(&a, TENANT, "node-b").is_some());

    // ...and re-pairing the same peer refuses, changing
    // nothing (the CLI's refusal convention, as with
    // re-init and re-invite).
    let before = log_bytes(&a);
    civic_refuses(
        &a,
        &["mesh", "pair", "--with", offer_b_path.to_str().unwrap()],
        "AlreadyPaired",
    );
    assert_eq!(log_bytes(&a), before, "re-pairing changed the log");

    // The same node name under a different key is a
    // disagreement, not a pairing.
    let before = log_bytes(&a);
    civic_refuses(
        &a,
        &["mesh", "pair", "--with", offer_c_path.to_str().unwrap()],
        "PeerDisagreement",
    );
    assert_eq!(log_bytes(&a), before, "re-keying changed the log");

    // An artifact for a tenant this deployment does not
    // host refuses at D (whose tenant is "other").
    let before = log_bytes(&d);
    civic_refuses(
        &d,
        &["mesh", "pair", "--with", offer_b_path.to_str().unwrap()],
        "PairingTenantMismatch",
    );
    assert_eq!(
        log_bytes(&d),
        before,
        "tenant-mismatched pairing changed the log"
    );
}

#[test]
fn mesh_verbs_require_enable() {
    let scratch = test_dir("gates");
    let e = scratch.join("e");
    init(&e, TENANT);

    // Nothing mesh-shaped works before enable.
    civic_refuses(&e, &["mesh", "export"], "MeshNotEnabled");
    civic_refuses(&e, &["mesh", "peers"], "MeshNotEnabled");
    civic_refuses(&e, &["mesh", "offer"], "MeshNotEnabled");

    // Enabling twice refuses and the identity file is
    // byte-identical afterwards.
    enable(&e, "node-e");
    let mesh_bytes = std::fs::read(e.join("mesh.json")).expect("mesh.json readable");
    civic_refuses(
        &e,
        &["mesh", "enable", "--node", "node-e2"],
        "AlreadyEnabled",
    );
    assert_eq!(
        std::fs::read(e.join("mesh.json")).expect("mesh.json readable"),
        mesh_bytes,
        "refused re-enable rewrote the identity"
    );

    // Unpair exists (follow-up 17's revocation ceremony),
    // but this deployment never paired anyone: the refusal
    // is the typed UnknownPeer, and it changes nothing.
    // (The ceremony itself — revoke, refuse, rotate — is
    // proven end-to-end in mesh_revoke.rs.)
    let before = log_bytes(&e);
    civic_refuses(
        &e,
        &["mesh", "unpair", "--node", "node-nobody"],
        "UnknownPeer",
    );
    assert_eq!(log_bytes(&e), before, "refused unpair changed the log");
}

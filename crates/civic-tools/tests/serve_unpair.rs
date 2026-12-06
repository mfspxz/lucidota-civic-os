//! Follow-up 22 — the hosted unpair verb: follow-up 17's
//! peer revocation ceremony projected onto follow-up 14's
//! served mesh surface, proven end-to-end with two REAL
//! served deployments (the compiled `civic` binary, real
//! TCP).
//!
//! - `hosted_unpair_revokes_and_rotation_repairs` — A and
//!   B pair (the CLI verbs) and serve; an op crosses over
//!   HTTP and applies; B revokes A over HTTP
//!   (`POST /t/{tenant}/mesh/unpair`) and the answer IS the
//!   revocation record — the same record B's deployment
//!   log holds, read back from the log alone while serve
//!   still runs (`mesh peers` shows the REVOKED line).
//!   Every refusal that follows — a second unpair, a node
//!   never paired, the deployment's own node, missing and
//!   foreign credentials, malformed bodies, the wrong
//!   method — leaves B's log byte-identical. A fresh op
//!   from A then refuses `RejectedRemote(PeerRevoked)` at
//!   import while the first op's recorded verdict stands
//!   (`AlreadyRecorded(Applied)`). Rotation is the CLI
//!   ceremony (A re-keys, B re-pairs, serves restart) and
//!   exchange resumes under the new key — with the verdict
//!   recorded during the revocation still standing.
//! - `hosted_unpair_gates_and_refusals_change_nothing` —
//!   a deployment that never enabled mesh has no unpair
//!   route (404, the mesh surface's own answer); a mesh
//!   deployment with no peers answers the typed
//!   `PeerNotDeclared`; unauthenticated and malformed
//!   calls refuse typed; none of them appends a byte.

use civic_core::store::PeerStore;
use civic_core::{Command, NodeId, PeerDeclaration, PeerRevocation, PlaceId, TenantId};
use civic_store::AppendLogStore;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Output, Stdio};
use std::time::Duration;

const TENANT: &str = "pals";

fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!("cli-serve-unpair-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn civic(dir: &Path, args: &[&str]) -> Output {
    Proc::new(env!("CARGO_BIN_EXE_civic"))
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

fn free_addr() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral bind");
    format!("127.0.0.1:{}", listener.local_addr().expect("addr").port())
}

fn init(dir: &Path, addr: &str) {
    let out = civic(
        dir,
        &[
            "init", "--tenant", TENANT, "--name", "Alice", "--bind", addr,
        ],
    );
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

fn founder_token(dir: &Path) -> String {
    let text = std::fs::read_to_string(dir.join("config.json")).expect("config readable");
    let config: serde_json::Value = serde_json::from_str(&text).expect("config parses");
    config["credentials"]
        .as_array()
        .expect("credentials list")
        .iter()
        .find(|c| c["binding"] == "bind-alice")
        .map(|c| c["token"].as_str().expect("token").to_string())
        .expect("founder credential exists")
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

/// A served deployment under guard: killed when the guard
/// drops, pass or fail — the rotation phase drops both
/// guards deliberately, mid-test.
struct ServeChild(Child);

impl Drop for ServeChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path, addr: &str) -> ServeChild {
    let child = Proc::new(env!("CARGO_BIN_EXE_civic"))
        .arg("serve")
        .arg("--dir")
        .arg(dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("civic serve spawns");
    let child = ServeChild(child);
    for _ in 0..200 {
        if let Some((status, _)) = http_try(addr, "GET", "/health", None, b"") {
            if status == 200 {
                return child;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("civic serve at {addr} never became healthy");
}

/// One raw HTTP/1.1 request, one connection — the only
/// conversation the host offers (the civic-load shape).
/// `None` when the connection itself fails (server not up
/// yet, in the health poll).
fn http_try(
    addr: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &[u8],
) -> Option<(u16, Vec<u8>)> {
    let mut stream = TcpStream::connect(addr).ok()?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(token) = token {
        head += &format!("Authorization: Bearer {token}\r\n");
    }
    head += "\r\n";
    stream.write_all(head.as_bytes()).ok()?;
    stream.write_all(body).ok()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;
    let status: u16 = String::from_utf8_lossy(&raw)
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    Some((status, raw[split..].to_vec()))
}

fn http(addr: &str, method: &str, path: &str, token: Option<&str>, body: &[u8]) -> (u16, Vec<u8>) {
    http_try(addr, method, path, token, body).expect("http request completes")
}

fn http_json(
    addr: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &[u8],
) -> (u16, serde_json::Value) {
    let (status, bytes) = http(addr, method, path, token, body);
    let value = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        panic!(
            "response from {method} {path} is not JSON: {}",
            String::from_utf8_lossy(&bytes)
        )
    });
    (status, value)
}

fn unpair_body(node: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "node": node })).expect("body serialises")
}

fn pair_up(a: &Path, b: &Path, scratch: &Path) -> String {
    enable(a, "node-a");
    enable(b, "node-b");
    let offer_a_path = scratch.join("offer-a.json");
    let offer_b_path = scratch.join("offer-b.json");
    let offer_a = offer(a, &offer_a_path);
    offer(b, &offer_b_path);
    civic_ok(
        a,
        &["mesh", "pair", "--with", offer_b_path.to_str().unwrap()],
    );
    civic_ok(
        b,
        &["mesh", "pair", "--with", offer_a_path.to_str().unwrap()],
    );
    offer_a["public_key"].as_str().expect("A's key").to_string()
}

#[test]
fn hosted_unpair_revokes_and_rotation_repairs() {
    let scratch = test_dir("ceremony");
    let a = scratch.join("a");
    let b = scratch.join("b");
    let addr_a = free_addr();
    let addr_b = free_addr();
    init(&a, &addr_a);
    init(&b, &addr_b);
    let a_key_v1 = pair_up(&a, &b, &scratch);

    // A authors an operation the ordinary pal way, before
    // either deployment serves: an invitation.
    civic_ok(&a, &["invite", "Bob"]);

    let serve_a = serve(&a, &addr_a);
    let serve_b = serve(&b, &addr_b);
    let token_a = founder_token(&a);
    let token_b = founder_token(&b);

    // The exchange while trust stands: A's invite crosses
    // over HTTP and applies at B.
    let (status, ops_a) = http_json(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_a),
        b"",
    );
    assert_eq!(status, 200, "export answers: {ops_a}");
    let ops_a = ops_a.as_array().expect("export is an op list").clone();
    assert_eq!(ops_a.len(), 1, "one replicable op at A: {ops_a:?}");
    let (status, imported) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &serde_json::to_vec(&ops_a).expect("ops serialise"),
    );
    assert_eq!(status, 200, "import answers: {imported}");
    assert_eq!(imported["outcomes"][0]["verdict"], "Applied", "{imported}");

    // The hosted ceremony: B unpairs node-a over HTTP. The
    // answer is the revocation record itself — node,
    // tenant, and the exact key it retires.
    let (status, revocation) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/unpair"),
        Some(&token_b),
        &unpair_body("node-a"),
    );
    assert_eq!(status, 200, "unpair answers: {revocation}");
    assert_eq!(revocation["node"], "node-a", "{revocation}");
    assert_eq!(revocation["tenant"], TENANT, "{revocation}");
    assert_eq!(revocation["public_key"], a_key_v1, "{revocation}");

    // Provable from B's deployment record alone, while B
    // still serves: no declaration in force, the
    // revocation on record naming the retired key, and
    // the CLI's own listing shows the REVOKED line.
    assert_eq!(peer_on_record(&b, "node-a"), None);
    let on_record = revocation_on_record(&b, "node-a").expect("revocation on record");
    assert_eq!(on_record.public_key, a_key_v1);
    assert_eq!(on_record.node, NodeId::new("node-a"));
    let stdout = civic_ok(&b, &["mesh", "peers"]);
    assert!(stdout.contains("0 peer(s) declared"), "{stdout}");
    assert!(stdout.contains("REVOKED"), "{stdout}");

    // Every refusal that follows changes nothing — B's log
    // is byte-identical across all of them.
    let before = log_bytes(&b);
    // A second unpair of the same peer: the ceremony is
    // not idempotent, and the refusal keeps the kernel's
    // name.
    let (status, body) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/unpair"),
        Some(&token_b),
        &unpair_body("node-a"),
    );
    assert_eq!(status, 409, "second unpair refuses: {body}");
    assert!(body.to_string().contains("PeerAlreadyRevoked"), "{body}");
    // A node never paired, and the deployment's own node:
    // neither has a peer record to revoke.
    for node in ["node-never", "node-b"] {
        let (status, body) = http_json(
            &addr_b,
            "POST",
            &format!("/t/{TENANT}/mesh/unpair"),
            Some(&token_b),
            &unpair_body(node),
        );
        assert_eq!(status, 404, "unpair {node} refuses: {body}");
        assert!(body.to_string().contains("PeerNotDeclared"), "{body}");
    }
    // No credential, a nonsense credential, and the PEER
    // deployment's (perfectly real, elsewhere) credential
    // all yield no principal — the gate does not bend for
    // the revocation verb.
    for token in [None, Some("nonsense"), Some(token_a.as_str())] {
        let (status, body) = http_json(
            &addr_b,
            "POST",
            &format!("/t/{TENANT}/mesh/unpair"),
            token,
            &unpair_body("node-a"),
        );
        assert_eq!(status, 403, "unpair refuses {token:?}: {body}");
        assert!(body.to_string().contains("Unauthenticated"), "{body}");
    }
    // Malformed bodies are schema refusals, before the
    // kernel.
    for bad in [&b"not a revocation request"[..], &b"{}"[..]] {
        let (status, body) = http_json(
            &addr_b,
            "POST",
            &format!("/t/{TENANT}/mesh/unpair"),
            Some(&token_b),
            bad,
        );
        assert_eq!(status, 400, "malformed unpair body refuses: {body}");
        assert!(body.to_string().contains("SchemaInvalid"), "{body}");
    }
    // The verb is POST-only.
    let (status, _) = http(
        &addr_b,
        "GET",
        &format!("/t/{TENANT}/mesh/unpair"),
        Some(&token_b),
        b"",
    );
    assert_eq!(status, 405);
    assert_eq!(log_bytes(&b), before, "refused unpairs changed B's log");

    // A authors a fresh operation over its served surface.
    // Imported at B, the first op's recorded verdict
    // stands — revocation does not reach back — and the
    // fresh one refuses as PeerRevoked.
    let create_place = Command::CreatePlace {
        tenant: TenantId::new(TENANT),
        place: PlaceId::new("plaza-a"),
        name: "Plaza A".to_string(),
    };
    let (status, outcome) = http_json(
        &addr_a,
        "POST",
        &format!("/t/{TENANT}/commands"),
        Some(&token_a),
        &serde_json::to_vec(&create_place).expect("command serialises"),
    );
    assert_eq!(status, 200, "A's command executes: {outcome}");
    let (status, ops_a) = http_json(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_a),
        b"",
    );
    assert_eq!(status, 200);
    let ops_a = ops_a.as_array().expect("export is an op list").clone();
    assert_eq!(ops_a.len(), 2, "two replicable ops at A: {ops_a:?}");
    let (status, imported) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &serde_json::to_vec(&ops_a).expect("ops serialise"),
    );
    assert_eq!(status, 200, "import answers: {imported}");
    let outcomes = imported["outcomes"].as_array().expect("outcomes list");
    assert_eq!(outcomes.len(), 2);
    assert_eq!(
        outcomes[0]["verdict"], "AlreadyRecorded(Applied)",
        "{imported}"
    );
    assert_eq!(
        outcomes[1]["verdict"], "RejectedRemote(PeerRevoked)",
        "{imported}"
    );

    // Rotation is the operator ceremony of follow-up 17 —
    // revoke already happened (above, over HTTP); now A
    // re-keys and B re-pairs, both with the serves down,
    // because serve binds the identity and the peer state
    // on record at start.
    drop(serve_a);
    drop(serve_b);
    std::fs::remove_file(a.join("mesh.json")).expect("identity file removed");
    enable(&a, "node-a");
    let offer_a2_path = scratch.join("offer-a2.json");
    let offer_a2 = offer(&a, &offer_a2_path);
    let a_key_v2 = offer_a2["public_key"].as_str().expect("key").to_string();
    assert_ne!(a_key_v1, a_key_v2, "rotation mints a new key");
    civic_ok(
        &b,
        &["mesh", "pair", "--with", offer_a2_path.to_str().unwrap()],
    );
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
        on_record
    );

    // A authors once more, the serves restart, and the
    // exchange resumes under the rotated key. The full
    // export re-offers all three ops: the first answers
    // its Applied verdict, the second keeps the verdict
    // recorded while A stood revoked, the third applies.
    civic_ok(&a, &["invite", "Dave"]);
    let _serve_a = serve(&a, &addr_a);
    let _serve_b = serve(&b, &addr_b);
    let (status, ops_a) = http_json(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_a),
        b"",
    );
    assert_eq!(status, 200);
    let ops_a = ops_a.as_array().expect("export is an op list").clone();
    assert_eq!(ops_a.len(), 3, "three replicable ops at A: {ops_a:?}");
    let (status, imported) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &serde_json::to_vec(&ops_a).expect("ops serialise"),
    );
    assert_eq!(status, 200, "import answers: {imported}");
    let outcomes = imported["outcomes"].as_array().expect("outcomes list");
    assert_eq!(outcomes.len(), 3);
    assert_eq!(
        outcomes[0]["verdict"], "AlreadyRecorded(Applied)",
        "{imported}"
    );
    let second = outcomes[1]["verdict"].as_str().expect("verdict string");
    assert!(
        second.starts_with("AlreadyRecorded(") && second.contains("PeerRevoked"),
        "the verdict recorded during revocation stands: {second}"
    );
    assert_eq!(outcomes[2]["verdict"], "Applied", "{imported}");

    // B's chain carries the rotated import, receipted with
    // its origin — read back over B's receipts surface.
    let (status, receipts_body) = http(
        &addr_b,
        "GET",
        &format!("/t/{TENANT}/receipts"),
        Some(&token_b),
        b"",
    );
    assert_eq!(status, 200);
    assert!(
        String::from_utf8_lossy(&receipts_body).contains("mesh_origin=node-a"),
        "B's chain names the origin"
    );
}

#[test]
fn hosted_unpair_gates_and_refusals_change_nothing() {
    let scratch = test_dir("gates");
    let c = scratch.join("c");
    let d = scratch.join("d");
    let addr_c = free_addr();
    let addr_d = free_addr();
    init(&c, &addr_c);
    init(&d, &addr_d);
    enable(&d, "node-d");

    // A deployment that never enabled mesh has no mesh
    // surface at all — the unpair route answers like any
    // undeclared surface.
    let _serve_c = serve(&c, &addr_c);
    let token_c = founder_token(&c);
    let (status, body) = http_json(
        &addr_c,
        "POST",
        &format!("/t/{TENANT}/mesh/unpair"),
        Some(&token_c),
        &unpair_body("node-a"),
    );
    assert_eq!(status, 404, "no mesh surface: {body}");
    assert!(body.to_string().contains("no mesh surface"), "{body}");

    // A mesh deployment with no peers: the typed refusal,
    // and nothing appended by any of it.
    let _serve_d = serve(&d, &addr_d);
    let token_d = founder_token(&d);
    let before = log_bytes(&d);
    let (status, body) = http_json(
        &addr_d,
        "POST",
        &format!("/t/{TENANT}/mesh/unpair"),
        Some(&token_d),
        &unpair_body("node-a"),
    );
    assert_eq!(status, 404, "unpair with no peers refuses: {body}");
    assert!(body.to_string().contains("PeerNotDeclared"), "{body}");
    let (status, body) = http_json(
        &addr_d,
        "POST",
        &format!("/t/{TENANT}/mesh/unpair"),
        None,
        &unpair_body("node-a"),
    );
    assert_eq!(status, 403, "unauthenticated unpair refuses: {body}");
    assert!(body.to_string().contains("Unauthenticated"), "{body}");
    let (status, body) = http_json(
        &addr_d,
        "POST",
        &format!("/t/{TENANT}/mesh/unpair"),
        Some(&token_d),
        b"not a revocation request",
    );
    assert_eq!(status, 400, "malformed unpair body refuses: {body}");
    assert!(body.to_string().contains("SchemaInvalid"), "{body}");
    assert_eq!(log_bytes(&d), before, "refused unpairs changed D's log");
}

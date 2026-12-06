//! Follow-up 23 — the serve mesh sync loop: two REAL
//! served deployments (the compiled `civic` binary, real
//! TCP), each configured with `mesh_sync` naming the
//! other, exchange signed operations with NO presenter —
//! the loop pulls the peer's export into its own kernel's
//! `import_op` and pushes its own export to the peer's
//! import route, on a one-second interval, until the
//! chains prove both directions landed with exact
//! accounting. Then follow-up 22's hosted unpair ends it:
//! B revokes node-a over HTTP, and a fresh op authored at
//! A never APPLIES at B across many cycles — the one-shot
//! import's standing design receipts its refusal, so B's
//! chain gains exactly one entry, the rejection record
//! naming `PeerRevoked`, and no second mesh-origin
//! receipt — while BOTH serve processes print the typed
//! stop: B's loop ends on its own peer-state read
//! (`PeerRevoked`), A's on the peer's verdict
//! (`RejectedRemote(PeerRevoked)`).
//!
//! - `sync_loop_exchanges_both_ways_and_unpair_stops_it_typed`
//!   — the whole arc.
//! - `sync_absent_is_followup14_and_misconfiguration_refuses`
//!   — no `mesh_sync`: the deployment serves follow-up
//!   14's surface and prints no loop lines. Sync without
//!   a node identity, a zero interval, and a non-HTTP
//!   endpoint each refuse the start, typed, before any
//!   socket opens.

use civic_core::{Command, PlaceId, TenantId};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Output, Stdio};
use std::time::{Duration, Instant};

const TENANT: &str = "pals";

fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!("cli-serve-sync-{name}-{}", std::process::id()));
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
    civic_ok(dir, &["mesh", "enable", "--node", node]);
}

fn offer(dir: &Path, out_path: &Path) {
    civic_ok(
        dir,
        &["mesh", "offer", "--out", out_path.to_str().expect("path")],
    );
}

fn pair_up(a: &Path, b: &Path, scratch: &Path) {
    enable(a, "node-a");
    enable(b, "node-b");
    let offer_a = scratch.join("offer-a.json");
    let offer_b = scratch.join("offer-b.json");
    offer(a, &offer_a);
    offer(b, &offer_b);
    civic_ok(a, &["mesh", "pair", "--with", offer_b.to_str().unwrap()]);
    civic_ok(b, &["mesh", "pair", "--with", offer_a.to_str().unwrap()]);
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

/// Write the deployment's `mesh_sync` configuration into
/// its `config.json`: one peer, the given interval. This
/// is the operator's act the whole follow-up hangs on —
/// deployment configuration, edited as data, read by
/// serve at start.
fn write_sync_config(dir: &Path, interval_secs: u64, peer: serde_json::Value) {
    let path = dir.join("config.json");
    let text = std::fs::read_to_string(&path).expect("config readable");
    let mut config: serde_json::Value = serde_json::from_str(&text).expect("config parses");
    config["mesh_sync"] = serde_json::json!({
        "interval_secs": interval_secs,
        "peers": [peer],
    });
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&config).expect("config serialises"),
    )
    .expect("config written");
}

fn sync_peer(node: &str, url: &str, token: &str) -> serde_json::Value {
    serde_json::json!({
        "node": node,
        "tenant": TENANT,
        "url": url,
        "token": token,
    })
}

/// A served deployment under guard: killed when the test
/// ends, pass or fail. Stdout is captured to a file —
/// the loop's printed record is part of the proof.
struct ServeChild(Child);

impl Drop for ServeChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve_capturing(dir: &Path, stdout_path: &Path) -> ServeChild {
    let stdout = std::fs::File::create(stdout_path).expect("stdout capture file");
    let child = Proc::new(env!("CARGO_BIN_EXE_civic"))
        .arg("serve")
        .arg("--dir")
        .arg(dir)
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::null())
        .spawn()
        .expect("civic serve spawns");
    ServeChild(child)
}

fn serve_output(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// One raw HTTP/1.1 request, one connection — the only
/// conversation the host offers (the serve_mesh shape).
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

fn wait_healthy(addr: &str) {
    for _ in 0..200 {
        if let Some((status, _)) = http_try(addr, "GET", "/health", None, b"") {
            if status == 200 {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("civic serve at {addr} never became healthy");
}

/// The deployment's receipt chain over its own receipts
/// surface: the bare export, as an array.
fn receipts(addr: &str, token: &str) -> Vec<serde_json::Value> {
    let (status, body) = http_json(
        addr,
        "GET",
        &format!("/t/{TENANT}/receipts"),
        Some(token),
        b"",
    );
    assert_eq!(status, 200, "receipts export answers");
    body.as_array()
        .expect("receipts export is an array")
        .clone()
}

fn receipts_text(addr: &str, token: &str) -> String {
    let (status, bytes) = http(
        addr,
        "GET",
        &format!("/t/{TENANT}/receipts"),
        Some(token),
        b"",
    );
    assert_eq!(status, 200, "receipts export answers");
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Poll both chains until their lengths are unchanged
/// across four consecutive reads — the loops have drained
/// whatever the deployments brought to the start (init's
/// own history included), so the counts taken afterwards
/// are the test's to reason about exactly.
fn wait_quiet(addr_a: &str, token_a: &str, addr_b: &str, token_b: &str) -> (usize, usize) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut last = (usize::MAX, usize::MAX);
    let mut stable = 0;
    loop {
        let now = (
            receipts(addr_a, token_a).len(),
            receipts(addr_b, token_b).len(),
        );
        if now == last {
            stable += 1;
            if stable >= 4 {
                return now;
            }
        } else {
            stable = 0;
            last = now;
        }
        assert!(
            Instant::now() < deadline,
            "chains never went quiet: last {last:?}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Poll until `cond` holds over a deployment's chain
/// length, or the deadline passes (and the test fails
/// with the last count it saw).
fn wait_chain_len(addr: &str, token: &str, want: usize, what: &str) -> Vec<serde_json::Value> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let chain = receipts(addr, token);
        if chain.len() == want {
            return chain;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: chain stuck at {} waiting for {want}",
            chain.len()
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Author one replicable operation over the served
/// surface: the founder creates a place (follow-up 22's
/// authoring shape).
fn author_place(addr: &str, token: &str, place: &str, name: &str) {
    let command = Command::CreatePlace {
        tenant: TenantId::new(TENANT),
        place: PlaceId::new(place),
        name: name.to_string(),
    };
    let (status, outcome) = http_json(
        addr,
        "POST",
        &format!("/t/{TENANT}/commands"),
        Some(token),
        &serde_json::to_vec(&command).expect("command serialises"),
    );
    assert_eq!(status, 200, "authored command executes: {outcome}");
}

#[test]
fn sync_loop_exchanges_both_ways_and_unpair_stops_it_typed() {
    let scratch = test_dir("e2e");
    let a = scratch.join("a");
    let b = scratch.join("b");
    let addr_a = free_addr();
    let addr_b = free_addr();
    init(&a, &addr_a);
    init(&b, &addr_b);
    pair_up(&a, &b, &scratch);
    let token_a = founder_token(&a);
    let token_b = founder_token(&b);
    // The operator configures the loop on both deployments:
    // each names the other as its sync peer, with the
    // credential the PEER deployment binds to the tenant.
    write_sync_config(
        &a,
        1,
        sync_peer("node-b", &format!("http://{addr_b}"), &token_b),
    );
    write_sync_config(
        &b,
        1,
        sync_peer("node-a", &format!("http://{addr_a}"), &token_a),
    );
    let out_a_path = scratch.join("serve-a.out");
    let out_b_path = scratch.join("serve-b.out");
    let _serve_a = serve_capturing(&a, &out_a_path);
    wait_healthy(&addr_a);
    let _serve_b = serve_capturing(&b, &out_b_path);
    wait_healthy(&addr_b);
    assert!(
        serve_output(&out_a_path).contains("mesh sync: loop started"),
        "A's serve announces its loop: {}",
        serve_output(&out_a_path)
    );

    // Baselines, taken only once both loops have drained
    // whatever the starts carried.
    let (base_a, base_b) = wait_quiet(&addr_a, &token_a, &addr_b, &token_b);

    // A authors; NO ONE presents anything. The loop moves
    // it: B's chain grows by exactly one, and the new
    // receipt names its mesh origin.
    author_place(&addr_a, &token_a, "plaza-a", "Plaza A");
    wait_chain_len(&addr_b, &token_b, base_b + 1, "A's op syncs to B");
    assert!(
        receipts_text(&addr_b, &token_b).contains("mesh_origin=node-a"),
        "B's chain names the origin of the synced op"
    );
    assert_eq!(
        receipts(&addr_a, &token_a).len(),
        base_a + 1,
        "A's chain grew only by its own authored op"
    );

    // And back: B authors, A's chain grows by exactly one
    // more, naming node-b.
    author_place(&addr_b, &token_b, "plaza-b", "Plaza B");
    wait_chain_len(&addr_a, &token_a, base_a + 2, "B's op syncs to A");
    assert!(
        receipts_text(&addr_a, &token_a).contains("mesh_origin=node-b"),
        "A's chain names the origin of the synced op"
    );
    assert_eq!(
        receipts(&addr_b, &token_b).len(),
        base_b + 2,
        "B's chain is its import plus its own authored op"
    );

    // The ceremony, hosted (follow-up 22): B revokes
    // node-a over HTTP.
    let origins_at_b = receipts_text(&addr_b, &token_b)
        .matches("mesh_origin=node-a")
        .count();
    let (status, record) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/unpair"),
        Some(&token_b),
        &serde_json::to_vec(&serde_json::json!({ "node": "node-a" })).expect("body serialises"),
    );
    assert_eq!(status, 200, "hosted unpair answers: {record}");
    assert_eq!(record["node"], "node-a", "the revocation record: {record}");

    // A authors again. Across many cycles the op never
    // APPLIES at B — but its refusal is not nothing: the
    // one-shot import receipts a rejection
    // (`RemoteOperationRejected`, Phase 10's standing
    // design), and the loop inherits exactly that. So
    // B's chain grows by precisely ONE entry, the
    // rejection record naming PeerRevoked; no second
    // mesh-origin receipt for node-a ever appears, and
    // A's chain grows only by the authored op itself.
    author_place(&addr_a, &token_a, "plaza-a2", "Plaza A2");
    std::thread::sleep(Duration::from_secs(6));
    let chain_b = receipts(&addr_b, &token_b);
    assert_eq!(
        chain_b.len(),
        base_b + 3,
        "exactly one new entry at B: the rejection receipt"
    );
    let last = chain_b.last().expect("chain non-empty").to_string();
    assert!(
        last.contains("RemoteOperationRejected") && last.contains("PeerRevoked"),
        "B's one new receipt is the typed rejection: {last}"
    );
    assert_eq!(
        receipts_text(&addr_b, &token_b)
            .matches("mesh_origin=node-a")
            .count(),
        origins_at_b,
        "no operation from node-a applied after revocation"
    );
    assert_eq!(
        receipts(&addr_a, &token_a).len(),
        base_a + 3,
        "A's chain grew only by its own authored op"
    );

    // And neither loop went silent about it: B's ended on
    // its own peer-state read, A's on the peer's verdict —
    // both print the kernel's word for it.
    let out_b = serve_output(&out_b_path);
    assert!(
        out_b.contains("exchange stopped") && out_b.contains("PeerRevoked"),
        "B's loop reports its typed stop: {out_b}"
    );
    let out_a = serve_output(&out_a_path);
    assert!(
        out_a.contains("exchange stopped") && out_a.contains("PeerRevoked"),
        "A's loop reports its typed stop: {out_a}"
    );
}

#[test]
fn sync_absent_is_followup14_and_misconfiguration_refuses() {
    let scratch = test_dir("absent");
    let a = scratch.join("a");
    let b = scratch.join("b");
    let addr_a = free_addr();
    let addr_b = free_addr();
    init(&a, &addr_a);
    init(&b, &addr_b);
    pair_up(&a, &b, &scratch);
    let token_a = founder_token(&a);
    // No mesh_sync anywhere: serve is follow-up 14's —
    // the mesh surface answers, and no loop thread exists
    // to print or to move anything on its own.
    let out_a_path = scratch.join("serve-a.out");
    let _serve_a = serve_capturing(&a, &out_a_path);
    wait_healthy(&addr_a);
    let (status, ops) = http_json(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_a),
        b"",
    );
    assert_eq!(status, 200, "the mesh surface answers: {ops}");
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        !serve_output(&out_a_path).contains("mesh sync"),
        "no loop, no loop lines: {}",
        serve_output(&out_a_path)
    );
    drop(_serve_a);

    // Sync configured on a deployment with no node
    // identity: the start refuses, typed — the deployment
    // must not silently serve as a lesser thing.
    let c = scratch.join("c");
    let addr_c = free_addr();
    init(&c, &addr_c);
    write_sync_config(
        &c,
        1,
        sync_peer("node-a", &format!("http://{addr_a}"), &token_a),
    );
    let refusal = serve_expect_refusal(&c);
    assert!(
        refusal.contains("MeshSyncWithoutIdentity"),
        "sync without identity refuses typed: {refusal}"
    );

    // A zero interval and a non-HTTP endpoint refuse the
    // same way, on a deployment that IS a node.
    let d = scratch.join("d");
    let addr_d = free_addr();
    init(&d, &addr_d);
    enable(&d, "node-d");
    write_sync_config(
        &d,
        0,
        sync_peer("node-a", &format!("http://{addr_a}"), &token_a),
    );
    let refusal = serve_expect_refusal(&d);
    assert!(
        refusal.contains("MeshSyncInvalid") && refusal.contains("interval_secs"),
        "zero interval refuses typed: {refusal}"
    );
    write_sync_config(
        &d,
        1,
        sync_peer("node-a", &format!("https://{addr_a}"), &token_a),
    );
    let refusal = serve_expect_refusal(&d);
    assert!(
        refusal.contains("MeshSyncInvalid") && refusal.contains("http://"),
        "non-HTTP endpoint refuses typed: {refusal}"
    );
}

/// Run `civic serve` expecting it to refuse: the process
/// must exit, non-zero, within seconds — a serve that
/// started would run forever, which is itself the
/// failure this helper reports.
fn serve_expect_refusal(dir: &Path) -> String {
    let mut child = Proc::new(env!("CARGO_BIN_EXE_civic"))
        .arg("serve")
        .arg("--dir")
        .arg(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("civic serve spawns");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(_) => {
                let out = child.wait_with_output().expect("output");
                assert!(
                    !out.status.success(),
                    "serve refused with a failure status: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
                return format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            None => {
                assert!(
                    Instant::now() < deadline,
                    "serve did not refuse — it is still running"
                );
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

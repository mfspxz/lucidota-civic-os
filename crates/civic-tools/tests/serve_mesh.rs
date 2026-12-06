//! Follow-up 14 — `civic serve` is mesh-aware: two REAL
//! served deployments (the compiled `civic` binary, real
//! TCP) exchange signed operations over the host's mesh
//! surface, with the file exchange's discipline intact —
//! `Kernel::import_op` re-execution decides every verdict,
//! the host adds gates, never trust.
//!
//! - `served_deployments_exchange_ops_over_http` — A and B
//!   init, enable, pair (the CLI verbs); both serve. A's
//!   invite of Bob crosses to B as an HTTP export → HTTP
//!   import, Applied, receipted `mesh_origin=node-a` on B's
//!   chain (read back over B's own receipts surface);
//!   re-import is `AlreadyRecorded` and appends nothing; B
//!   exports nothing of A's (imports are never re-exported);
//!   a place B's founder authors over B's served surface
//!   crosses back and applies at A, receipted
//!   `mesh_origin=node-b`.
//! - `mesh_surface_gates_narrow_and_never_widen` — a
//!   deployment that never enabled mesh has no mesh surface
//!   (404); no token, a nonsense token, and the PEER's token
//!   all answer 403 Unauthenticated; a body carrying another
//!   tenant's operations is refused whole (400) with the
//!   target's log byte-identical; a malformed body is 400
//!   SchemaInvalid; and after all of it, the genuine import
//!   still applies.

use civic_core::{Command, PlaceId, TenantId};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Output, Stdio};
use std::time::Duration;

const TENANT: &str = "pals";

fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!("cli-serve-mesh-{name}-{}", std::process::id()));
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

/// A served deployment under guard: killed when the test
/// ends, pass or fail.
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

#[test]
fn served_deployments_exchange_ops_over_http() {
    let scratch = test_dir("e2e");
    let a = scratch.join("a");
    let b = scratch.join("b");
    let addr_a = free_addr();
    let addr_b = free_addr();
    init(&a, &addr_a);
    init(&b, &addr_b);
    pair_up(&a, &b, &scratch);

    // A authors an operation the ordinary pal way: an
    // invitation. It lands in A's op log at execution.
    civic_ok(&a, &["invite", "Bob"]);

    let _serve_a = serve(&a, &addr_a);
    let _serve_b = serve(&b, &addr_b);
    let token_a = founder_token(&a);
    let token_b = founder_token(&b);

    // A's export over HTTP: exactly the invite operation,
    // in the file exchange's projection.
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
    let export_body = serde_json::to_vec(&ops_a).expect("ops re-serialise");

    // The cursor: after everything is nothing, and a cursor
    // that is not a chain position is a typed refusal, not
    // a silent everything.
    let (status, rest) = http_json(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/mesh/export?after=999"),
        Some(&token_a),
        b"",
    );
    assert_eq!(status, 200);
    assert_eq!(rest.as_array().expect("op list").len(), 0);
    let (status, refusal) = http_json(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/mesh/export?after=abc"),
        Some(&token_a),
        b"",
    );
    assert_eq!(status, 400, "bad cursor refuses: {refusal}");
    assert!(refusal.to_string().contains("SchemaInvalid"), "{refusal}");

    // The export body crosses verbatim: HTTP import at B.
    let (status, imported) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &export_body,
    );
    assert_eq!(status, 200, "import answers: {imported}");
    let outcomes = imported["outcomes"].as_array().expect("outcomes list");
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0]["verdict"], "Applied", "{imported}");

    // B's own chain carries the import, receipted with its
    // origin — read back over B's receipts surface.
    let (status, receipts_body) = http(
        &addr_b,
        "GET",
        &format!("/t/{TENANT}/receipts"),
        Some(&token_b),
        b"",
    );
    assert_eq!(status, 200);
    let receipts_text = String::from_utf8_lossy(&receipts_body);
    assert!(
        receipts_text.contains("mesh_origin=node-a"),
        "B's chain names the origin: {receipts_text}"
    );

    // Re-import over HTTP is idempotent: the recorded
    // verdict stands.
    let (status, reimported) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &export_body,
    );
    assert_eq!(status, 200);
    let verdict = reimported["outcomes"][0]["verdict"]
        .as_str()
        .expect("verdict string");
    assert!(
        verdict.starts_with("AlreadyRecorded("),
        "re-import verdict: {verdict}"
    );

    // B exports nothing of A's: an imported operation is
    // the origin's, and is never re-exported under a
    // second origin.
    let (status, ops_b) = http_json(
        &addr_b,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_b),
        b"",
    );
    assert_eq!(status, 200);
    assert_eq!(
        ops_b.as_array().expect("op list").len(),
        0,
        "B re-exports nothing: {ops_b}"
    );

    // B's founder authors a place over B's served surface;
    // it crosses back and applies at A.
    let create_place = Command::CreatePlace {
        tenant: TenantId::new(TENANT),
        place: PlaceId::new("plaza-b"),
        name: "Plaza B".to_string(),
    };
    let (status, outcome) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/commands"),
        Some(&token_b),
        &serde_json::to_vec(&create_place).expect("command serialises"),
    );
    assert_eq!(status, 200, "B's command executes: {outcome}");
    let (status, ops_b) = http_json(
        &addr_b,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_b),
        b"",
    );
    assert_eq!(status, 200);
    assert_eq!(ops_b.as_array().expect("op list").len(), 1);
    let (status, imported) = http_json(
        &addr_a,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_a),
        &serde_json::to_vec(&ops_b).expect("ops serialise"),
    );
    assert_eq!(status, 200, "import at A answers: {imported}");
    assert_eq!(imported["outcomes"][0]["verdict"], "Applied");
    let (status, receipts_body) = http(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/receipts"),
        Some(&token_a),
        b"",
    );
    assert_eq!(status, 200);
    assert!(
        String::from_utf8_lossy(&receipts_body).contains("mesh_origin=node-b"),
        "A's chain names the origin"
    );
}

#[test]
fn mesh_surface_gates_narrow_and_never_widen() {
    let scratch = test_dir("gates");
    let c = scratch.join("c");
    let a = scratch.join("a");
    let b = scratch.join("b");
    let addr_c = free_addr();
    let addr_a = free_addr();
    let addr_b = free_addr();
    init(&c, &addr_c);
    init(&a, &addr_a);
    init(&b, &addr_b);
    pair_up(&a, &b, &scratch);
    civic_ok(&a, &["invite", "Bob"]);

    // A deployment that never enabled mesh has no mesh
    // surface at all — the routes answer like any
    // undeclared surface.
    let _serve_c = serve(&c, &addr_c);
    let token_c = founder_token(&c);
    let (status, body) = http_json(
        &addr_c,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_c),
        b"",
    );
    assert_eq!(status, 404, "no mesh surface: {body}");
    assert!(body.to_string().contains("no mesh surface"), "{body}");
    let (status, _) = http(
        &addr_c,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_c),
        b"[]",
    );
    assert_eq!(status, 404);

    let _serve_a = serve(&a, &addr_a);
    let _serve_b = serve(&b, &addr_b);
    let token_a = founder_token(&a);
    let token_b = founder_token(&b);
    let (_, ops_a) = http_json(
        &addr_a,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_a),
        b"",
    );
    let export_body = serde_json::to_vec(&ops_a).expect("ops serialise");

    // Authentication is the host's existing adapter and it
    // does not bend for the mesh surface: no token, a
    // nonsense token, and the peer deployment's (perfectly
    // real, elsewhere) token all yield NO principal.
    for token in [None, Some("nonsense"), Some(token_a.as_str())] {
        let (status, body) = http_json(
            &addr_b,
            "GET",
            &format!("/t/{TENANT}/mesh/export"),
            token,
            b"",
        );
        assert_eq!(status, 403, "export refuses {token:?}: {body}");
        assert!(body.to_string().contains("Unauthenticated"), "{body}");
    }

    // An unauthenticated import changes nothing at B.
    let before = log_bytes(&b);
    let (status, _) = http(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        None,
        &export_body,
    );
    assert_eq!(status, 403);
    assert_eq!(log_bytes(&b), before, "refused import appends nothing");

    // A body carrying another tenant's operations is
    // refused whole at the transport gate, before the
    // kernel is touched — B's log is byte-identical.
    let mut foreign = ops_a.clone();
    foreign[0]["envelope"]["tenant"] = serde_json::json!("other-tenant");
    let (status, body) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &serde_json::to_vec(&foreign).expect("ops serialise"),
    );
    assert_eq!(status, 400, "foreign-tenant body refuses: {body}");
    assert!(
        body.to_string().contains("other-tenant"),
        "the refusal names the tenant: {body}"
    );
    assert_eq!(log_bytes(&b), before, "gated import appends nothing");

    // A malformed body is a schema refusal, also before
    // the kernel.
    let (status, body) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        b"not an operation list",
    );
    assert_eq!(status, 400, "malformed body refuses: {body}");
    assert!(body.to_string().contains("SchemaInvalid"), "{body}");
    assert_eq!(log_bytes(&b), before, "malformed import appends nothing");

    // And after every refusal, the genuine exchange still
    // applies — the gates refused presentations, not the
    // mesh.
    let (status, imported) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &export_body,
    );
    assert_eq!(status, 200);
    assert_eq!(imported["outcomes"][0]["verdict"], "Applied");
}

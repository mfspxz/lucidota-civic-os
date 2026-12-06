//! Follow-up 21 — `civic serve` has an organelle
//! configuration source: `organelles.json`.
//!
//! Follow-up 19 built the combined host opening and named
//! its missing consumer: the CLI had no bindings
//! configuration source, so no served deployment could
//! link organelles. These tests are the consumer's proof,
//! end-to-end against the compiled binary — real `civic
//! serve` processes, real TCP, raw HTTP, in follow-up 14's
//! harness shape:
//!
//! - `served_deployment_with_organelles_answers_tool_
//!   calls_and_imports_mesh_ops` — one deployment (mesh
//!   node AND organelle link, both declared as files)
//!   answers tool calls with live grants — `la.append`
//!   lands its line in the deployment's ledger file,
//!   `kv.put` executes — the civic chain does not move for
//!   either call (chain accounting exact: the tools
//!   surface receipts on the organelle host's chain, not
//!   the tenant's), and the SAME deployment imports a
//!   signed operation from its peer `Applied`, its chain
//!   growing by exactly one receipt naming the origin.
//!   The peer deployment, identically configured, answers
//!   a tool call too.
//! - `organelles_surface_absent_without_file_and_
//!   refusals_are_typed` — no `organelles.json`: no tools
//!   surface (404), exactly follow-up 14's shape; an
//!   `organelles.json` with no bindings links the host
//!   and still declares no tools (404, follow-up 19's
//!   semantics); a torn file, an unshipped codon, a
//!   misdeclared binding capability, and an unusable
//!   write root each refuse the start, typed, before the
//!   deployment exists.
//!
//! The founder's tool authority is provisioned the way
//! deployments provision (follow-up 4): a bootstrap grant
//! in `config.json` — the deployment's own configuration,
//! edited here exactly as an operator would, cloning the
//! operator grant's shape and naming the founder.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Output, Stdio};
use std::time::Duration;

const TENANT: &str = "pals";

fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!(
            "cli-serve-organelles-{name}-{}",
            std::process::id()
        ));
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

/// The two bindings the configured deployments declare:
/// the shipped organelles' write ops, in the binding
/// layer's own data shape.
fn la_binding() -> serde_json::Value {
    serde_json::json!({
        "codon": "la",
        "op": "append",
        "action": "tool.invoke",
        "object_type": "la",
        "host_capability": "ledger.write",
        "max_ttl_secs": 60,
    })
}

fn kv_binding() -> serde_json::Value {
    serde_json::json!({
        "codon": "kv",
        "op": "put",
        "action": "tool.invoke",
        "object_type": "kv",
        "host_capability": "kv.write",
        "max_ttl_secs": 60,
    })
}

fn write_organelles(dir: &Path, file: serde_json::Value) {
    std::fs::write(
        dir.join("organelles.json"),
        serde_json::to_string_pretty(&file).expect("organelles serialise"),
    )
    .expect("organelles.json written");
}

/// Provision the founder's `tool.invoke` authority over
/// one object type as a bootstrap grant in the
/// deployment's own configuration — the operator grant's
/// shape, cloned, with the founder named.
fn grant_tool(dir: &Path, object_type: &str) {
    let path = dir.join("config.json");
    let text = std::fs::read_to_string(&path).expect("config readable");
    let mut config: serde_json::Value = serde_json::from_str(&text).expect("config parses");
    let grants = config["bootstrap_grants"]
        .as_array_mut()
        .expect("bootstrap grants list");
    let mut grant = grants[0].clone();
    grant["person"] = serde_json::json!("alice");
    grant["capability"]["action"] = serde_json::json!("tool.invoke");
    grant["capability"]["object_type"] = serde_json::json!(object_type);
    grants.push(grant);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&config).expect("config serialises"),
    )
    .expect("config written");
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

/// A serve that must refuse: the process exits on its own,
/// non-zero, with the refusal named on stderr.
fn serve_refuses(dir: &Path, needle: &str) {
    let mut child = Proc::new(env!("CARGO_BIN_EXE_civic"))
        .arg("serve")
        .arg("--dir")
        .arg(dir)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("civic serve spawns");
    for _ in 0..300 {
        if let Some(status) = child.try_wait().expect("try_wait") {
            assert!(!status.success(), "serve must refuse to start");
            let mut err = String::new();
            child
                .stderr
                .take()
                .expect("stderr piped")
                .read_to_string(&mut err)
                .expect("stderr readable");
            assert!(err.contains(needle), "refusal names {needle:?}: {err}");
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    panic!("civic serve at {} never refused", dir.display());
}

/// One raw HTTP/1.1 request, one connection — the only
/// conversation the host offers (follow-up 14's shape).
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

/// The tenant's receipt chain over its own export surface.
fn receipts(addr: &str, token: &str) -> Vec<serde_json::Value> {
    let (status, body) = http_json(
        addr,
        "GET",
        &format!("/t/{TENANT}/receipts"),
        Some(token),
        b"",
    );
    assert_eq!(status, 200, "receipts export answers: {body}");
    body.as_array().expect("receipts export is a list").clone()
}

fn tool_call(
    addr: &str,
    token: &str,
    codon: &str,
    op: &str,
    input: serde_json::Value,
) -> (u16, serde_json::Value) {
    let body = serde_json::to_vec(&serde_json::json!({ "input": input })).expect("call serialises");
    http_json(
        addr,
        "POST",
        &format!("/t/{TENANT}/tools/{codon}/{op}"),
        Some(token),
        &body,
    )
}

#[test]
fn served_deployment_with_organelles_answers_tool_calls_and_imports_mesh_ops() {
    let scratch = test_dir("e2e");
    let a = scratch.join("a");
    let b = scratch.join("b");
    let addr_a = free_addr();
    let addr_b = free_addr();
    init(&a, &addr_a);
    init(&b, &addr_b);
    pair_up(&a, &b, &scratch);

    // Both deployments declare the same organelle link and
    // the founder's tool authority — configuration only,
    // written before either serves.
    for dir in [&a, &b] {
        write_organelles(
            dir,
            serde_json::json!({
                "version": 1,
                "bindings": [la_binding(), kv_binding()],
                "write_roots": ["."],
            }),
        );
        grant_tool(dir, "la");
        grant_tool(dir, "kv");
    }

    // A authors the mesh operation the ordinary pal way.
    civic_ok(&a, &["invite", "Bob"]);

    let _serve_a = serve(&a, &addr_a);
    let _serve_b = serve(&b, &addr_b);
    let token_a = founder_token(&a);
    let token_b = founder_token(&b);

    // A's civic chain before any tool call: the baseline
    // the tools surface must not move.
    let chain_a_before = receipts(&addr_a, &token_a);
    assert!(!chain_a_before.is_empty(), "A has a chain");

    // The tool call with a live grant: la.append executes
    // under the confined grant and lands its line in the
    // ledger file inside A's declared write root. The
    // path is canonicalised first: the scratch path is
    // manifest-relative (it carries `..`), and the host's
    // write policy denies any path containing `..` —
    // default-deny, receipted at the host (this test's
    // first run hit exactly that denial and the fixture,
    // not the policy, was wrong).
    let ledger_path = std::fs::canonicalize(&a)
        .expect("deployment dir canonicalises")
        .join("shared-notes.jsonl");
    let (status, outcome) = tool_call(
        &addr_a,
        &token_a,
        "la",
        "append",
        serde_json::json!({
            "entry": { "note": "first entry" },
            "ledger_path": ledger_path.to_str().expect("path"),
        }),
    );
    assert_eq!(status, 200, "la.append executes: {outcome}");
    assert_eq!(outcome["caller"], "civic/pals/alice", "{outcome}");
    assert_eq!(outcome["output"]["ok"], true, "{outcome}");
    let host_receipt = outcome["host_receipt_id"]
        .as_str()
        .expect("the outcome names its organelle-host receipt");
    assert!(!host_receipt.is_empty(), "host receipt id present");
    let landed = std::fs::read_to_string(&ledger_path).expect("ledger file written");
    let lines: Vec<&str> = landed.lines().collect();
    assert_eq!(lines.len(), 1, "exactly one line landed: {landed}");
    assert!(
        lines[0].contains("\"first entry\""),
        "the entry crossed verbatim: {landed}"
    );

    // The second shipped organelle answers on the same
    // deployment: kv.put executes under its own binding.
    let (status, outcome) = tool_call(
        &addr_a,
        &token_a,
        "kv",
        "put",
        serde_json::json!({ "key": "greeting", "value": "hi" }),
    );
    assert_eq!(status, 200, "kv.put executes: {outcome}");
    assert_eq!(outcome["output"]["ok"], true, "{outcome}");
    assert_eq!(outcome["output"]["key"], "greeting", "{outcome}");

    // Chain accounting, civic side: two executed tool
    // calls appended NOTHING to A's tenant chain — the
    // tools surface receipts on the organelle host's
    // chain, and the tenant's evidence is byte-identical.
    let chain_a_after = receipts(&addr_a, &token_a);
    assert_eq!(
        chain_a_after, chain_a_before,
        "tool calls do not move the civic chain"
    );

    // The same deployment is a mesh node: A's invite
    // exports over HTTP and imports at B Applied.
    let chain_b_before = receipts(&addr_b, &token_b);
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
    let (status, imported) = http_json(
        &addr_b,
        "POST",
        &format!("/t/{TENANT}/mesh/import"),
        Some(&token_b),
        &export_body,
    );
    assert_eq!(status, 200, "import answers: {imported}");
    assert_eq!(imported["outcomes"][0]["verdict"], "Applied", "{imported}");

    // Chain accounting, mesh side: B's chain grew by
    // exactly one receipt, and it names the origin.
    let chain_b_after = receipts(&addr_b, &token_b);
    assert_eq!(
        chain_b_after.len(),
        chain_b_before.len() + 1,
        "the import appends exactly one receipt at B"
    );
    let after_text = serde_json::to_string(&chain_b_after).expect("chain serialises");
    assert!(
        after_text.contains("mesh_origin=node-a"),
        "B's new receipt names the origin: {after_text}"
    );

    // B is identically configured: it answers a tool call
    // on its own deployment too — the combined opening is
    // a configuration, not a composition one side got.
    let (status, outcome) = tool_call(
        &addr_b,
        &token_b,
        "kv",
        "put",
        serde_json::json!({ "key": "from-b", "value": 2 }),
    );
    assert_eq!(status, 200, "B's kv.put executes: {outcome}");
    assert_eq!(outcome["caller"], "civic/pals/alice", "{outcome}");
}

#[test]
fn organelles_surface_absent_without_file_and_refusals_are_typed() {
    let scratch = test_dir("shapes");

    // No organelles.json: no tools surface, and no mesh
    // surface either — follow-up 14's deployment, byte for
    // byte the old behaviour.
    let plain = scratch.join("plain");
    let addr_plain = free_addr();
    init(&plain, &addr_plain);
    let _serve_plain = serve(&plain, &addr_plain);
    let token_plain = founder_token(&plain);
    let (status, _) = tool_call(
        &addr_plain,
        &token_plain,
        "la",
        "append",
        serde_json::json!({ "entry": {}, "ledger_path": "x.jsonl" }),
    );
    assert_eq!(status, 404, "no organelles.json, no tools surface");
    let (status, _) = http(
        &addr_plain,
        "GET",
        &format!("/t/{TENANT}/mesh/export"),
        Some(&token_plain),
        b"",
    );
    assert_eq!(status, 404, "no mesh.json, no mesh surface");

    // An organelles.json with no bindings links the host
    // and declares no tools surface (follow-up 19's
    // semantics at the binary): serve starts, the route
    // answers 404.
    let empty = scratch.join("empty");
    let addr_empty = free_addr();
    init(&empty, &addr_empty);
    write_organelles(&empty, serde_json::json!({ "version": 1, "bindings": [] }));
    let _serve_empty = serve(&empty, &addr_empty);
    let token_empty = founder_token(&empty);
    let (status, _) = tool_call(
        &addr_empty,
        &token_empty,
        "la",
        "append",
        serde_json::json!({ "entry": {}, "ledger_path": "x.jsonl" }),
    );
    assert_eq!(status, 404, "empty bindings declare no tools");

    // A torn organelles.json refuses the start, named.
    let torn = scratch.join("torn");
    init(&torn, &free_addr());
    std::fs::write(torn.join("organelles.json"), "{ not json").expect("torn file written");
    serve_refuses(&torn, "invalid");
    let torn_err = std::fs::read_to_string(torn.join("organelles.json")).expect("file stands");
    assert_eq!(torn_err, "{ not json", "the refusal changed nothing");

    // A binding naming a codon the binary does not ship
    // refuses the start: a deployment cannot declare its
    // way to an organelle that is not there.
    let unshipped = scratch.join("unshipped");
    init(&unshipped, &free_addr());
    write_organelles(
        &unshipped,
        serde_json::json!({
            "version": 1,
            "bindings": [{
                "codon": "zz",
                "op": "zap",
                "action": "tool.invoke",
                "object_type": "zz",
                "host_capability": "zz.zap",
                "max_ttl_secs": 60,
            }],
        }),
    );
    serve_refuses(&unshipped, "OrganelleNotShipped");

    // A binding misdeclaring the capability the manifest
    // requires (ledger.append is follow-up 4's fixture
    // name; the shipped manifest requires ledger.write)
    // refuses through the host's existing TypedBinding
    // path, as HostError::ToolBinding.
    let misdeclared = scratch.join("misdeclared");
    init(&misdeclared, &free_addr());
    let mut bad = la_binding();
    bad["host_capability"] = serde_json::json!("ledger.append");
    write_organelles(
        &misdeclared,
        serde_json::json!({ "version": 1, "bindings": [bad] }),
    );
    serve_refuses(&misdeclared, "ToolBinding");

    // A write root that cannot be canonicalised refuses
    // the start rather than silently approving nothing.
    let badroot = scratch.join("badroot");
    init(&badroot, &free_addr());
    write_organelles(
        &badroot,
        serde_json::json!({
            "version": 1,
            "bindings": [la_binding()],
            "write_roots": ["no-such-dir"],
        }),
    );
    serve_refuses(&badroot, "cannot approve write roots");
}

//! Follow-up 15 — the rendered skin, served: a REAL served
//! deployment (the compiled `civic` binary, real TCP) answers
//! `GET /t/{tenant}/skin` with follow-up 11's page, rendered
//! from the caller's own projection.
//!
//! - `served_skin_renders_the_tenants_page` — the founder
//!   authors an organization, a place, and a published
//!   announcement over the served surface; the skin route
//!   then renders all of it by name, under the tenant's own
//!   vocabulary noun, with the announcement on the stream
//!   the deployment's configuration curates — as HTML, over
//!   HTTP. The receipts surface counts the tenant's chain
//!   before and after: rendering appended nothing, and a
//!   second render is the same page byte for byte.
//! - `skin_surface_gates_narrow_and_never_widen` — no token
//!   and a nonsense token answer the host's typed
//!   `Unauthenticated`; a credential bound to another
//!   tenant answers `PrincipalBoundElsewhere` at the route
//!   for this tenant, and `UnknownTenant` at its own
//!   tenant's route (the kernel holds no such tenant; the
//!   host does not pre-judge existence); a POST answers
//!   405. After all of it the tenant's chain is exactly as
//!   long as before: a denied — or granted — skin request
//!   is a read, and appends nothing.

use civic_core::{
    Command, ContentDocumentId, ContentSection, OrganizationId, PersonId, PlaceId, Revision,
    TenantId,
};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Output, Stdio};
use std::time::Duration;

const TENANT: &str = "pals";

fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!("cli-serve-skin-{name}-{}", std::process::id()));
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

fn read_config_json(dir: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(dir.join("config.json")).expect("config readable");
    serde_json::from_str(&text).expect("config parses")
}

fn write_config_json(dir: &Path, config: &serde_json::Value) {
    std::fs::write(
        dir.join("config.json"),
        serde_json::to_string_pretty(config).expect("config serialises"),
    )
    .expect("config writable");
}

fn founder_token(dir: &Path) -> String {
    let config = read_config_json(dir);
    config["credentials"]
        .as_array()
        .expect("credentials list")
        .iter()
        .find(|c| c["binding"] == "bind-alice")
        .map(|c| c["token"].as_str().expect("token").to_string())
        .expect("founder credential exists")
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
        if let Some((status, _, _)) = http_try(addr, "GET", "/health", None, b"") {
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
/// Returns status, the response head, and the body. `None`
/// when the connection itself fails (server not up yet, in
/// the health poll).
fn http_try(
    addr: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &[u8],
) -> Option<(u16, String, Vec<u8>)> {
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
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let head_text = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status: u16 = head_text.split_whitespace().nth(1)?.parse().ok()?;
    Some((status, head_text, raw[split..].to_vec()))
}

fn http(addr: &str, method: &str, path: &str, token: Option<&str>, body: &[u8]) -> (u16, Vec<u8>) {
    let (status, _, bytes) =
        http_try(addr, method, path, token, body).expect("http request completes");
    (status, bytes)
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

fn post_command(addr: &str, token: &str, command: &Command) {
    let (status, outcome) = http_json(
        addr,
        "POST",
        &format!("/t/{TENANT}/commands"),
        Some(token),
        &serde_json::to_vec(command).expect("command serialises"),
    );
    assert_eq!(status, 200, "command executes: {outcome}");
}

fn receipt_count(addr: &str, token: &str) -> usize {
    let (status, receipts) = http_json(
        addr,
        "GET",
        &format!("/t/{TENANT}/receipts"),
        Some(token),
        b"",
    );
    assert_eq!(status, 200, "receipts export answers: {receipts}");
    receipts.as_array().expect("receipt list").len()
}

#[test]
fn served_skin_renders_the_tenants_page() {
    let scratch = test_dir("renders");
    let dir = scratch.join("dep");
    let addr = free_addr();
    init(&dir, &addr);

    // The deployment's stream curation is configuration:
    // this tenant's stream carries announcements.
    let mut config = read_config_json(&dir);
    config["stream_kinds"] = serde_json::json!({ TENANT: ["announcement"] });
    write_config_json(&dir, &config);

    let _serve = serve(&dir, &addr);
    let token = founder_token(&dir);
    let tenant = TenantId::new(TENANT);

    // The founder authors the community the page will
    // picture, over the served surface itself. (The
    // founder's person record is the first act: a binding
    // makes a principal, but a person exists when the
    // pipeline creates one — the document below needs its
    // author to be somebody.)
    post_command(
        &addr,
        &token,
        &Command::CreatePerson {
            tenant: tenant.clone(),
            person: PersonId::new("alice"),
            display_name: "Alice".to_string(),
        },
    );
    post_command(
        &addr,
        &token,
        &Command::CreateOrganization {
            tenant: tenant.clone(),
            organization: OrganizationId::new("city-hall"),
            name: "City Hall".to_string(),
        },
    );
    post_command(
        &addr,
        &token,
        &Command::CreatePlace {
            tenant: tenant.clone(),
            place: PlaceId::new("market-square"),
            name: "Market Square".to_string(),
        },
    );
    post_command(
        &addr,
        &token,
        &Command::CreateDocument {
            tenant: tenant.clone(),
            document: ContentDocumentId::new("welcome"),
            kind: "announcement".to_string(),
            title: "Welcome to Pals".to_string(),
            author: PersonId::new("alice"),
            sections: vec![ContentSection {
                key: "body".to_string(),
                heading: "Hello".to_string(),
                body: "The market opens Saturday.".to_string(),
            }],
        },
    );
    post_command(
        &addr,
        &token,
        &Command::PublishDocument {
            tenant: tenant.clone(),
            document: ContentDocumentId::new("welcome"),
            content_revision: 1,
            expected_revision: Revision(1),
        },
    );

    let before = receipt_count(&addr, &token);

    // The page, over the wire.
    let (status, head, body) = http_try(
        &addr,
        "GET",
        &format!("/t/{TENANT}/skin"),
        Some(&token),
        b"",
    )
    .expect("skin request completes");
    assert_eq!(
        status,
        200,
        "skin answers: {}",
        String::from_utf8_lossy(&body)
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: text/html"),
        "the skin is served as HTML: {head}"
    );
    let page = String::from_utf8(body).expect("page is utf-8");
    // The tenant's own name and nouns — data from its
    // configuration, not the renderer's vocabulary.
    assert!(page.contains("<h1>pals</h1>"), "display name: {page}");
    assert!(page.contains("Alice"), "person by name: {page}");
    assert!(
        page.contains("Group (1)"),
        "the pack noun heads organizations: {page}"
    );
    assert!(page.contains("City Hall"), "organization by name: {page}");
    assert!(page.contains("Market Square"), "place by name: {page}");
    // The published page body, and the stream the
    // deployment configured: the announcement is on it.
    assert!(
        page.contains("Welcome to Pals"),
        "document by title: {page}"
    );
    assert!(
        page.contains("The market opens Saturday."),
        "published body on the page: {page}"
    );
    assert!(page.contains("Now:"), "the stream renders: {page}");
    assert!(
        page.contains("No preserved conflicts."),
        "the conflicts section stands: {page}"
    );
    // The page is a picture, not a door: no credential
    // crosses into it, and it carries no form to answer.
    assert!(!page.contains(&token), "no credential on the page");
    assert!(!page.contains("<form"), "no form on the page: {page}");
    assert!(!page.contains("<script"), "no script on the page: {page}");

    // Rendering appended nothing, and renders the same
    // page again — a pure read of committed state.
    let (status, _, again) = http_try(
        &addr,
        "GET",
        &format!("/t/{TENANT}/skin"),
        Some(&token),
        b"",
    )
    .expect("second skin request completes");
    assert_eq!(status, 200);
    assert_eq!(
        again,
        page.as_bytes(),
        "the same state renders the same page"
    );
    assert_eq!(
        receipt_count(&addr, &token),
        before,
        "rendering appended no receipt"
    );

    // The route is a read: any other method is refused
    // before anything is touched.
    let (status, _) = http(
        &addr,
        "POST",
        &format!("/t/{TENANT}/skin"),
        Some(&token),
        b"",
    );
    assert_eq!(status, 405, "the skin route is GET-only");
    assert_eq!(receipt_count(&addr, &token), before);
}

#[test]
fn skin_surface_gates_narrow_and_never_widen() {
    let scratch = test_dir("gates");
    let dir = scratch.join("dep");
    let addr = free_addr();
    init(&dir, &addr);

    // A second credential, bound to a tenant this
    // deployment's kernel does not hold — deployment
    // configuration in exactly the founder's shape, under
    // another tenant's name. Startup provisions its
    // binding; the principal it resolves to is bound
    // elsewhere, and that is all the skin route may learn
    // from it.
    let mut config = read_config_json(&dir);
    let foreign_token = "skin-gates-foreign-token";
    {
        let bindings = config["bindings"].as_array_mut().expect("bindings list");
        let mut foreign_binding = bindings
            .iter()
            .find(|b| b["id"] == "bind-alice")
            .expect("founder binding")
            .clone();
        foreign_binding["tenant"] = serde_json::json!("others");
        foreign_binding["id"] = serde_json::json!("bind-mallory");
        foreign_binding["person"] = serde_json::json!("mallory");
        foreign_binding["external_subject"] = serde_json::json!("mallory");
        bindings.push(foreign_binding);
        let credentials = config["credentials"]
            .as_array_mut()
            .expect("credentials list");
        let mut foreign_credential = credentials
            .iter()
            .find(|c| c["binding"] == "bind-alice")
            .expect("founder credential")
            .clone();
        foreign_credential["tenant"] = serde_json::json!("others");
        foreign_credential["binding"] = serde_json::json!("bind-mallory");
        foreign_credential["token"] = serde_json::json!(foreign_token);
        credentials.push(foreign_credential);
    }
    write_config_json(&dir, &config);

    let _serve = serve(&dir, &addr);
    let token = founder_token(&dir);
    let before = receipt_count(&addr, &token);

    // No credential at all: the host's typed refusal,
    // rendered before any Request exists.
    let (status, refusal) = http_json(&addr, "GET", &format!("/t/{TENANT}/skin"), None, b"");
    assert_eq!(status, 403, "unauthenticated refuses: {refusal}");
    assert!(refusal.to_string().contains("Unauthenticated"), "{refusal}");

    // A nonsense credential resolves to no principal —
    // the same refusal, never a wider one (F-02's shape).
    let (status, refusal) = http_json(
        &addr,
        "GET",
        &format!("/t/{TENANT}/skin"),
        Some("not-a-real-token"),
        b"",
    );
    assert_eq!(status, 403, "unknown token refuses: {refusal}");
    assert!(refusal.to_string().contains("Unauthenticated"), "{refusal}");

    // A real credential bound to another tenant: the
    // transport gate refuses it for this tenant's page —
    // a tenant's picture is drawn only for its own.
    let (status, refusal) = http_json(
        &addr,
        "GET",
        &format!("/t/{TENANT}/skin"),
        Some(foreign_token),
        b"",
    );
    assert_eq!(status, 403, "cross-tenant refuses: {refusal}");
    assert!(
        refusal.to_string().contains("PrincipalBoundElsewhere"),
        "{refusal}"
    );

    // At its own tenant's route the same credential passes
    // the gate — and meets the kernel's truth: this
    // deployment holds no such tenant. The host renders
    // the verdict; it does not pre-judge existence.
    let (status, refusal) = http_json(&addr, "GET", "/t/others/skin", Some(foreign_token), b"");
    assert_eq!(status, 403, "unknown tenant refuses: {refusal}");
    assert!(refusal.to_string().contains("UnknownTenant"), "{refusal}");

    // Every refusal above was rendered without the kernel
    // appending anything, and the founder's chain is
    // exactly as long as it was.
    assert_eq!(
        receipt_count(&addr, &token),
        before,
        "the gates appended nothing"
    );
}

//! `civic-load` — hosted concurrent-load measurement
//! (Phase 12 follow-up: open item 6, "hosted concurrency").
//!
//! Phase 12 measured the pipeline in-process and said
//! plainly that throughput under concurrency was UNKNOWN:
//! the host serialises through one kernel behind one lock,
//! serves one request per connection on a thread per
//! connection, and appends every executed command to a
//! flushed append-log. This tool measures THAT system — the
//! shipped path, not a test double:
//!
//! - the server is a real `civic serve` child process,
//!   running a deployment provisioned by the real
//!   `civic init` / `civic invite` (follow-up 2's CLI);
//! - the clients are raw HTTP/1.1 over TCP, one connection
//!   per request, because that is the only conversation the
//!   host offers (`Connection: close`, Content-Length
//!   bodies);
//! - the mix is weighted commands a small community
//!   actually issues: project and work-order creation
//!   (executed mutations, receipt + log flush each), the
//!   tenant receipt export (a read whose cost grows with
//!   the chain), `/health` (no kernel lock — the control
//!   that separates transport cost from kernel cost), and
//!   a bad-credential command (the denial path, which
//!   still takes the lock).
//!
//! Every level runs against a FRESH deployment, so each
//! level starts from the same short chain: per-command
//! cost grows with chain length (Phase 12's structural
//! observation), and comparing levels on one ever-growing
//! chain would confound concurrency with chain length.
//! Levels run twice; both runs are printed, not averaged
//! away. Numbers are this machine, this build, this
//! method — the header says which, and nothing here is
//! extrapolated to other machines or workloads.
//!
//! The client side builds its command bodies with
//! civic-core's typed `Command` serialisation — the same
//! wire projection the CLI's own tests use. That is
//! client-side convenience only; the system under test is
//! the `civic` binary across a socket.
//!
//! Follow-up 20 adds one mode, selected by `--walk-limit
//! <n>`: the mix's receipts slots walk the export in
//! follow-up 18's paginated form (`?after=<seq>&limit=<n>`,
//! following `next_after` until the walk holds the latest
//! page's `head.count` receipts) instead of taking the
//! whole chain in one bare response. Every page is a
//! recorded `receipts_page` request; every walk is
//! summarised on a `LOAD_WALK` line with its page count,
//! its reassembled size, its end-to-end latency, and
//! whether it reassembled exactly the stream its final
//! page's head named (count, strictly increasing seqs,
//! last seq = `head.seq` — the harness's structural
//! check; hash-level verification of a reassembled walk
//! is follow-up 18's test suites' proof, not a load
//! client's). Without the flag the harness is follow-up
//! 8's, unchanged.

use civic_core::{
    Command, MembershipId, OrganizationId, PersonId, ProjectId, Revision, TenantId, WorkOrderId,
};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TENANT: &str = "loadpal";
const ORG: &str = "org-1";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// What one client asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    CreateProject,
    CreateWorkOrder,
    Receipts,
    ReceiptsPage,
    Health,
    BadCredential,
}

impl Op {
    fn name(self) -> &'static str {
        match self {
            Op::CreateProject => "create_project",
            Op::CreateWorkOrder => "create_work_order",
            Op::Receipts => "receipts_export",
            Op::ReceiptsPage => "receipts_page",
            Op::Health => "health",
            Op::BadCredential => "bad_credential",
        }
    }
    /// The deterministic 20-slot mix: 50% project creates,
    /// 20% work-order creates, 15% receipt exports, 10%
    /// health, 5% bad credential.
    fn from_slot(slot: u64) -> Op {
        match slot % 20 {
            0..=9 => Op::CreateProject,
            10..=13 => Op::CreateWorkOrder,
            14..=16 => Op::Receipts,
            17..=18 => Op::Health,
            _ => Op::BadCredential,
        }
    }
}

/// How one request ended, from the client's side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    /// 200 and the kernel's verdict was Executed.
    Executed,
    /// 200 on a read route (receipts export / health).
    ReadOk,
    /// The kernel's verdict was a denial (or the status was
    /// any other well-formed HTTP error).
    Denied(u16),
    ConnectError,
    Timeout,
    IoError,
    Malformed,
}

impl Outcome {
    fn name(self) -> String {
        match self {
            Outcome::Executed => "executed".to_string(),
            Outcome::ReadOk => "read_ok".to_string(),
            Outcome::Denied(s) => format!("denied_http_{s}"),
            Outcome::ConnectError => "connect_error".to_string(),
            Outcome::Timeout => "timeout".to_string(),
            Outcome::IoError => "io_error".to_string(),
            Outcome::Malformed => "malformed_response".to_string(),
        }
    }
    fn is_error(self) -> bool {
        matches!(
            self,
            Outcome::ConnectError | Outcome::Timeout | Outcome::IoError | Outcome::Malformed
        )
    }
}

#[derive(Clone, Copy)]
struct Record {
    op: Op,
    outcome: Outcome,
    latency_us: u64,
    response_bytes: usize,
}

/// One paginated walk of the receipt stream, as a unit:
/// how many page requests it took, how many receipts it
/// reassembled, how long it took end to end, and whether
/// it closed exactly on the head its final page carried.
/// A walk that ended on a failed or unparseable page is
/// `errored`; one that ended short of the head without an
/// error is neither complete nor errored — incomplete.
#[derive(Clone, Copy)]
struct WalkRecord {
    pages: usize,
    receipts: usize,
    latency_us: u64,
    complete: bool,
    errored: bool,
}

struct Client {
    addr: SocketAddr,
    token: String,
    tenant: TenantId,
    /// Distinct per client; namespaces every id this client
    /// creates, so clients never contend on an entity.
    id_salt: String,
    /// Follow-up 20: when set, the mix's receipts slots
    /// walk the export in pages of this size instead of
    /// taking the bare whole-chain response.
    walk_limit: Option<usize>,
}

fn http_request(
    addr: &SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &[u8],
) -> (Outcome, usize) {
    let (outcome, raw) = http_request_body(addr, method, path, token, body);
    (outcome, raw.len())
}

/// The request, keeping the raw response (headers + body)
/// for callers that read the body — the paginated walk
/// parses each page. `http_request` is this, projected to
/// the byte count follow-up 8's records carry.
fn http_request_body(
    addr: &SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &[u8],
) -> (Outcome, Vec<u8>) {
    let mut stream = match TcpStream::connect_timeout(addr, CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(_) => return (Outcome::ConnectError, Vec::new()),
    };
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        addr,
        body.len()
    );
    if let Some(t) = token {
        req.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    req.push_str("\r\n");
    let write = stream
        .write_all(req.as_bytes())
        .and_then(|_| stream.write_all(body));
    if let Err(e) = write {
        return (classify_io(&e), Vec::new());
    }
    let mut raw = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) => return (classify_io(&e), raw),
        }
    }
    let status = parse_status(&raw);
    match status {
        Some(200) => {
            if raw.windows(10).any(|w| w == b"\"Executed\"") {
                (Outcome::Executed, raw)
            } else {
                (Outcome::ReadOk, raw)
            }
        }
        Some(s) => (Outcome::Denied(s), raw),
        None => (Outcome::Malformed, raw),
    }
}

fn classify_io(e: &std::io::Error) -> Outcome {
    match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => Outcome::Timeout,
        _ => Outcome::IoError,
    }
}

fn parse_status(raw: &[u8]) -> Option<u16> {
    let head = std::str::from_utf8(&raw[..raw.len().min(64)]).ok()?;
    let mut parts = head.split_whitespace();
    let _version = parts.next()?;
    parts.next()?.parse().ok()
}

fn post_command(
    addr: &SocketAddr,
    tenant: &TenantId,
    token: &str,
    command: &Command,
) -> (Outcome, usize) {
    let body = serde_json::to_vec(command).expect("command serializes");
    http_request(
        addr,
        "POST",
        &format!("/t/{tenant}/commands"),
        Some(token),
        &body,
    )
}

/// One page body, read as JSON values (the harness's
/// dumb-client discipline — no typed receipts on the load
/// side): the receipts' seqs in order, the `next_after`
/// cursor, and the stream head the page carried
/// (`count`, and `seq` — `None` iff the stream is empty).
struct PageShape {
    seqs: Vec<u64>,
    next_after: Option<u64>,
    head_count: u64,
    head_seq: Option<u64>,
}

fn parse_page(raw: &[u8]) -> Option<PageShape> {
    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let v: serde_json::Value = serde_json::from_slice(&raw[head_end..]).ok()?;
    let receipts = v.get("receipts")?.as_array()?;
    let mut seqs = Vec::with_capacity(receipts.len());
    for r in receipts {
        seqs.push(r.get("seq")?.as_u64()?);
    }
    let next_after = v.get("next_after").and_then(|n| n.as_u64());
    let head = v.get("head")?;
    let head_count = head.get("count")?.as_u64()?;
    let head_seq = head.get("seq").and_then(|s| s.as_u64());
    Some(PageShape {
        seqs,
        next_after,
        head_count,
        head_seq,
    })
}

/// One paginated walk of the tenant's receipt stream
/// (follow-up 20): page `GET /t/{tenant}/receipts` with
/// `?limit=N`, then follow `next_after` with
/// `?after=<seq>&limit=N`, until the walk holds the latest
/// page's `head.count` receipts — the completeness shape
/// follow-up 18's suites prove, walked here as a workload.
/// Every page is recorded as a `receipts_page` request;
/// the walk itself comes back as a `WalkRecord`.
///
/// The check is structural, in fu8's dumb-client spirit:
/// the walk is complete iff it reassembles exactly
/// `head.count` receipts, their seqs strictly increase,
/// and the last seq is the final page's `head.seq`.
/// Hash-level verification of the reassembled chain is
/// follow-up 18's test suites' job, not a load client's.
fn receipts_walk(client: &Client, limit: usize) -> (Vec<Record>, WalkRecord) {
    let walk_start = Instant::now();
    let mut records = Vec::new();
    let mut after: Option<u64> = None;
    let mut held: usize = 0;
    let mut last_seq: Option<u64> = None;
    let mut monotonic = true;
    let mut head_count: Option<u64> = None;
    let mut head_seq: Option<u64> = None;
    let mut errored = false;
    loop {
        let path = match after {
            None => format!("/t/{}/receipts?limit={limit}", client.tenant),
            Some(a) => format!("/t/{}/receipts?after={a}&limit={limit}", client.tenant),
        };
        let start = Instant::now();
        let (outcome, raw) =
            http_request_body(&client.addr, "GET", &path, Some(&client.token), &[]);
        records.push(Record {
            op: Op::ReceiptsPage,
            outcome,
            latency_us: start.elapsed().as_micros() as u64,
            response_bytes: raw.len(),
        });
        if outcome != Outcome::ReadOk {
            errored = true;
            break;
        }
        let Some(page) = parse_page(&raw) else {
            errored = true;
            break;
        };
        for s in &page.seqs {
            if matches!(last_seq, Some(prev) if *s <= prev) {
                monotonic = false;
            }
            last_seq = Some(*s);
        }
        held += page.seqs.len();
        head_count = Some(page.head_count);
        head_seq = page.head_seq;
        if held as u64 >= page.head_count {
            // The walk holds the stream as of this page's
            // snapshot.
            break;
        }
        if page.seqs.is_empty() {
            // A cursor at the head with receipts still
            // missing: the walk ends incomplete, not in
            // error — the head it carries says so.
            break;
        }
        match page.next_after {
            Some(n) => after = Some(n),
            None => {
                errored = true;
                break;
            }
        }
        if records.len() >= 4096 {
            // Runaway guard; unreachable at any chain
            // length this harness has ever grown.
            errored = true;
            break;
        }
    }
    let pages = records.len();
    let complete = !errored && monotonic && head_count == Some(held as u64) && head_seq == last_seq;
    (
        records,
        WalkRecord {
            pages,
            receipts: held,
            latency_us: walk_start.elapsed().as_micros() as u64,
            complete,
            errored,
        },
    )
}

/// One load client: loops the mix until the shared deadline
/// passes. Each client mutates only its own projects, so
/// clients never contend on an entity — the contention
/// being measured is the host's, not the domain's.
fn run_client(
    client: Client,
    deadline: Instant,
    stop: Arc<AtomicBool>,
) -> (Vec<Record>, Vec<WalkRecord>) {
    let mut records = Vec::new();
    let mut walks = Vec::new();
    let mut seq: u64 = 0;
    let mut slot: u64 = 0;
    let mut last_project: Option<String> = None;
    let me = client.id_salt.as_str();
    while Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
        let op = Op::from_slot(slot);
        slot += 1;
        if op == Op::Receipts {
            if let Some(limit) = client.walk_limit {
                let (mut pages, walk) = receipts_walk(&client, limit);
                records.append(&mut pages);
                walks.push(walk);
                continue;
            }
        }
        let start = Instant::now();
        let (outcome, bytes) = match op {
            Op::CreateProject => {
                seq += 1;
                let id = format!("p{me}-{seq}");
                let cmd = Command::CreateProject {
                    tenant: client.tenant.clone(),
                    project: ProjectId::new(id.clone()),
                    organization: OrganizationId::new(ORG),
                    name: format!("Load project {id}"),
                };
                let r = post_command(&client.addr, &client.tenant, &client.token, &cmd);
                if r.0 == Outcome::Executed {
                    last_project = Some(id);
                }
                r
            }
            Op::CreateWorkOrder => match &last_project {
                Some(p) => {
                    seq += 1;
                    let cmd = Command::CreateWorkOrder {
                        tenant: client.tenant.clone(),
                        work_order: WorkOrderId::new(format!("wo{me}-{seq}")),
                        project: ProjectId::new(p.clone()),
                        title: "Load work order".to_string(),
                    };
                    post_command(&client.addr, &client.tenant, &client.token, &cmd)
                }
                None => {
                    // Nothing to hang a work order on yet:
                    // this slot becomes a project create.
                    seq += 1;
                    let id = format!("p{me}-{seq}");
                    let cmd = Command::CreateProject {
                        tenant: client.tenant.clone(),
                        project: ProjectId::new(id.clone()),
                        organization: OrganizationId::new(ORG),
                        name: format!("Load project {id}"),
                    };
                    let r = post_command(&client.addr, &client.tenant, &client.token, &cmd);
                    if r.0 == Outcome::Executed {
                        last_project = Some(id);
                    }
                    r
                }
            },
            Op::Receipts => http_request(
                &client.addr,
                "GET",
                &format!("/t/{}/receipts", client.tenant),
                Some(&client.token),
                &[],
            ),
            // `from_slot` never yields ReceiptsPage — page
            // requests are produced and recorded only
            // inside `receipts_walk`.
            Op::ReceiptsPage => {
                unreachable!("pages are recorded by receipts_walk")
            }
            Op::Health => http_request(&client.addr, "GET", "/health", None, &[]),
            Op::BadCredential => {
                let cmd = Command::CreateProject {
                    tenant: client.tenant.clone(),
                    project: ProjectId::new(format!("p{me}-bogus")),
                    organization: OrganizationId::new(ORG),
                    name: "must never exist".to_string(),
                };
                let body = serde_json::to_vec(&cmd).expect("command serializes");
                http_request(
                    &client.addr,
                    "POST",
                    &format!("/t/{}/commands", client.tenant),
                    Some("0000000000000000000000000000000000000000000000000000000000000000"),
                    &body,
                )
            }
        };
        records.push(Record {
            op,
            outcome,
            latency_us: start.elapsed().as_micros() as u64,
            response_bytes: bytes,
        });
    }
    (records, walks)
}

fn percentile(sorted_us: &[u64], p: f64) -> u64 {
    if sorted_us.is_empty() {
        return 0;
    }
    let idx = ((sorted_us.len() as f64 * p) as usize).min(sorted_us.len() - 1);
    sorted_us[idx]
}

struct LevelResult {
    level: usize,
    run: usize,
    wall_s: f64,
    records: Vec<Record>,
    walks: Vec<WalkRecord>,
    chain_receipts: Option<usize>,
    log_bytes: Option<u64>,
    setup_notes: Vec<String>,
}

fn summarise(r: &LevelResult) -> String {
    let total = r.records.len();
    let errors = r.records.iter().filter(|x| x.outcome.is_error()).count();
    let executed = r
        .records
        .iter()
        .filter(|x| x.outcome == Outcome::Executed)
        .count();
    let mut lat: Vec<u64> = r.records.iter().map(|x| x.latency_us).collect();
    lat.sort_unstable();
    let mean = if total > 0 {
        lat.iter().sum::<u64>() as f64 / total as f64 / 1e3
    } else {
        0.0
    };
    let mut mut_lat: Vec<u64> = r
        .records
        .iter()
        .filter(|x| x.outcome == Outcome::Executed)
        .map(|x| x.latency_us)
        .collect();
    mut_lat.sort_unstable();
    let mut out = format!(
        "LOAD level={} run={} wall_s={:.1} requests={} throughput_per_sec={:.1} executed={} errors={} \
         latency_ms mean={:.2} p50={:.2} p95={:.2} p99={:.2} max={:.2} \
         executed_latency_ms p50={:.2} p95={:.2} max={:.2} chain_receipts={} log_bytes={}",
        r.level,
        r.run,
        r.wall_s,
        total,
        total as f64 / r.wall_s,
        executed,
        errors,
        mean,
        percentile(&lat, 0.50) as f64 / 1e3,
        percentile(&lat, 0.95) as f64 / 1e3,
        percentile(&lat, 0.99) as f64 / 1e3,
        percentile(&lat, 1.00) as f64 / 1e3,
        percentile(&mut_lat, 0.50) as f64 / 1e3,
        percentile(&mut_lat, 0.95) as f64 / 1e3,
        percentile(&mut_lat, 1.00) as f64 / 1e3,
        r.chain_receipts
            .map(|n| n.to_string())
            .unwrap_or_else(|| "unknown".into()),
        r.log_bytes
            .map(|n| n.to_string())
            .unwrap_or_else(|| "unknown".into()),
    );
    // Per-op breakdown.
    for op in [
        Op::CreateProject,
        Op::CreateWorkOrder,
        Op::Receipts,
        Op::ReceiptsPage,
        Op::Health,
        Op::BadCredential,
    ] {
        let rs: Vec<&Record> = r.records.iter().filter(|x| x.op == op).collect();
        if rs.is_empty() {
            continue;
        }
        let mut l: Vec<u64> = rs.iter().map(|x| x.latency_us).collect();
        l.sort_unstable();
        let avg_bytes = rs.iter().map(|x| x.response_bytes).sum::<usize>() / rs.len();
        out.push_str(&format!(
            "\nLOAD_OP level={} run={} op={} n={} p50_ms={:.2} p95_ms={:.2} max_ms={:.2} avg_response_bytes={}",
            r.level,
            r.run,
            op.name(),
            rs.len(),
            percentile(&l, 0.50) as f64 / 1e3,
            percentile(&l, 0.95) as f64 / 1e3,
            percentile(&l, 1.00) as f64 / 1e3,
            avg_bytes,
        ));
        // Outcome classes within the op.
        let mut classes: Vec<(String, usize)> = Vec::new();
        for rec in &rs {
            let name = rec.outcome.name();
            match classes.iter_mut().find(|(n, _)| *n == name) {
                Some((_, c)) => *c += 1,
                None => classes.push((name, 1)),
            }
        }
        for (name, count) in classes {
            out.push_str(&format!(
                "\nLOAD_OUTCOME level={} run={} op={} outcome={} n={}",
                r.level,
                r.run,
                op.name(),
                name,
                count
            ));
        }
    }
    // The walks as units (follow-up 20): a walk is several
    // page requests, and its price is the sum a reader
    // actually pays for the whole stream in bounded
    // responses — the number the bare export's per-request
    // line cannot state.
    if !r.walks.is_empty() {
        let n = r.walks.len();
        let complete = r.walks.iter().filter(|w| w.complete).count();
        let errored = r.walks.iter().filter(|w| w.errored).count();
        let incomplete = n - complete - errored;
        let pages_mean = r.walks.iter().map(|w| w.pages).sum::<usize>() as f64 / n as f64;
        let pages_max = r.walks.iter().map(|w| w.pages).max().unwrap_or(0);
        let receipts_mean = r.walks.iter().map(|w| w.receipts).sum::<usize>() as f64 / n as f64;
        let mut wl: Vec<u64> = r.walks.iter().map(|w| w.latency_us).collect();
        wl.sort_unstable();
        out.push_str(&format!(
            "\nLOAD_WALK level={} run={} walks={} complete={} incomplete={} errored={} \
             pages_mean={:.2} pages_max={} receipts_mean={:.1} \
             walk_latency_ms p50={:.2} p95={:.2} max={:.2}",
            r.level,
            r.run,
            n,
            complete,
            incomplete,
            errored,
            pages_mean,
            pages_max,
            receipts_mean,
            percentile(&wl, 0.50) as f64 / 1e3,
            percentile(&wl, 0.95) as f64 / 1e3,
            percentile(&wl, 1.00) as f64 / 1e3,
        ));
    }
    for note in &r.setup_notes {
        out.push_str(&format!(
            "\nLOAD_NOTE level={} run={} note={}",
            r.level, r.run, note
        ));
    }
    out
}

// ------------------------------------------------------------ deployment

fn run_proc(bin: &Path, args: &[&str], dir: &Path) -> Result<String, String> {
    let out = Proc::new(bin)
        .args(args)
        .arg("--dir")
        .arg(dir)
        .output()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!(
            "{} {:?} failed: {}",
            bin.display(),
            args,
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

fn read_tokens(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(dir.join("config.json"))
        .map_err(|e| format!("read config.json: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("parse config.json: {e}"))?;
    let creds = v
        .get("credentials")
        .and_then(|c| c.as_array())
        .ok_or("config.json has no credentials array")?;
    let mut out = Vec::new();
    for c in creds {
        let binding = c
            .get("binding")
            .and_then(|b| b.as_str())
            .ok_or("credential without binding")?;
        let token = c
            .get("token")
            .and_then(|t| t.as_str())
            .ok_or("credential without token")?;
        out.push((binding.to_string(), token.to_string()));
    }
    Ok(out)
}

struct Server {
    child: Child,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_health(addr: &SocketAddr, tries: u32) -> bool {
    for _ in 0..tries {
        let (outcome, _) = http_request(addr, "GET", "/health", None, &[]);
        if outcome == Outcome::ReadOk {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Provision a fresh deployment, start its server, run the
/// setup commands, and hand back everything the load phase
/// needs. Setup failures are notes, not fatal — except a
/// server that never answers health, which ends the level.
fn provision_level(
    civic_bin: &Path,
    dir: &Path,
    port: u16,
    clients: usize,
) -> Result<(Server, SocketAddr, Vec<String>, Vec<String>), String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    run_proc(
        civic_bin,
        &[
            "init",
            "--tenant",
            TENANT,
            "--name",
            "Founder",
            "--bind",
            &format!("127.0.0.1:{port}"),
        ],
        dir,
    )?;
    for i in 0..clients {
        run_proc(civic_bin, &["invite", &format!("Pal {i}")], dir)?;
    }
    let tokens = read_tokens(dir)?;
    let token_of = |binding: &str| -> Result<String, String> {
        tokens
            .iter()
            .find(|(b, _)| b == binding)
            .map(|(_, t)| t.clone())
            .ok_or_else(|| format!("no credential for {binding}"))
    };
    let founder_token = token_of("bind-founder")?;

    let log_out = std::fs::File::create(dir.join("serve-stdout.log"))
        .map_err(|e| format!("serve log: {e}"))?;
    let log_err = std::fs::File::create(dir.join("serve-stderr.log"))
        .map_err(|e| format!("serve log: {e}"))?;
    let child = Proc::new(civic_bin)
        .args(["serve", "--dir"])
        .arg(dir)
        .stdout(Stdio::from(log_out))
        .stderr(Stdio::from(log_err))
        .spawn()
        .map_err(|e| format!("spawn serve: {e}"))?;
    let server = Server { child };
    let addr: SocketAddr = format!("127.0.0.1:{port}")
        .parse()
        .expect("loopback addr parses");
    if !wait_health(&addr, 100) {
        return Err("server never answered /health".to_string());
    }

    // Setup, through the served HTTP surface, as the
    // founder: one organization, one membership + Owner
    // role per pal (the §33 slice's own shape).
    let tenant = TenantId::new(TENANT);
    let mut notes = Vec::new();
    let (o, _) = post_command(
        &addr,
        &tenant,
        &founder_token,
        &Command::CreateOrganization {
            tenant: tenant.clone(),
            organization: OrganizationId::new(ORG),
            name: "Load Org".to_string(),
        },
    );
    if o != Outcome::Executed {
        notes.push(format!("setup CreateOrganization -> {}", o.name()));
    }
    let mut client_tokens = Vec::new();
    for i in 0..clients {
        let person = format!("pal-{i}");
        let membership = format!("m-pal-{i}");
        let (o1, _) = post_command(
            &addr,
            &tenant,
            &founder_token,
            &Command::GrantMembership {
                tenant: tenant.clone(),
                membership: MembershipId::new(membership.clone()),
                person: PersonId::new(person.clone()),
                organization: OrganizationId::new(ORG),
            },
        );
        let (o2, _) = post_command(
            &addr,
            &tenant,
            &founder_token,
            &Command::AssignRole {
                tenant: tenant.clone(),
                membership: MembershipId::new(membership),
                role: "Owner".to_string(),
                expected_revision: Revision(1),
            },
        );
        if o1 != Outcome::Executed || o2 != Outcome::Executed {
            notes.push(format!(
                "setup membership/role for {person} -> {}/{}",
                o1.name(),
                o2.name()
            ));
        }
        client_tokens.push(token_of(&format!("bind-{person}"))?);
    }
    // Probe: can a pal execute a project create with its own
    // credential? If not, clients fall back to the founder
    // token and the journal says so — the contention being
    // measured is the host's lock either way, but which
    // principal the load ran as is a fact of the method.
    if let Some(tok) = client_tokens.first() {
        let (o, _) = post_command(
            &addr,
            &tenant,
            tok,
            &Command::CreateProject {
                tenant: tenant.clone(),
                project: ProjectId::new("p-probe"),
                organization: OrganizationId::new(ORG),
                name: "Probe".to_string(),
            },
        );
        if o != Outcome::Executed {
            notes.push(format!(
                "pal probe create -> {}; clients use the founder credential",
                o.name()
            ));
            client_tokens = vec![founder_token; clients];
        }
    }
    Ok((server, addr, client_tokens, notes))
}

fn run_level(
    civic_bin: &Path,
    workdir: &Path,
    level: usize,
    run: usize,
    seconds: u64,
    port: u16,
    walk_limit: Option<usize>,
) -> Result<LevelResult, String> {
    let dir = workdir.join(format!("deploy-l{level}-r{run}"));
    let (server, addr, tokens, mut notes) = provision_level(civic_bin, &dir, port, level)?;
    let tenant = TenantId::new(TENANT);
    let stop = Arc::new(AtomicBool::new(false));
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let start = Instant::now();
    let mut handles = Vec::new();
    for (i, tok) in tokens.into_iter().enumerate() {
        let client = Client {
            addr,
            token: tok,
            tenant: tenant.clone(),
            id_salt: format!("c{i}"),
            walk_limit,
        };
        let stop = Arc::clone(&stop);
        handles.push(std::thread::spawn(move || {
            run_client(client, deadline, stop)
        }));
    }
    let mut records = Vec::new();
    let mut walks = Vec::new();
    for h in handles {
        match h.join() {
            Ok((mut rs, mut ws)) => {
                records.append(&mut rs);
                walks.append(&mut ws);
            }
            Err(_) => notes.push("a client thread panicked".to_string()),
        }
    }
    let wall_s = start.elapsed().as_secs_f64();
    // Final chain size, read back through the export route
    // with the founder credential (not counted in the load).
    let founder = read_tokens(&dir)
        .ok()
        .and_then(|ts| {
            ts.iter()
                .find(|(b, _)| b == "bind-founder")
                .map(|(_, t)| t.clone())
        })
        .unwrap_or_default();
    let chain_receipts = receipts_count(&addr, &tenant, &founder);
    let log_bytes = std::fs::metadata(dir.join("civic-log.jsonl"))
        .map(|m| m.len())
        .ok();
    drop(server);
    Ok(LevelResult {
        level,
        run,
        wall_s,
        records,
        walks,
        chain_receipts,
        log_bytes,
        setup_notes: notes,
    })
}

fn receipts_count(addr: &SocketAddr, tenant: &TenantId, token: &str) -> Option<usize> {
    let mut stream = TcpStream::connect_timeout(addr, CONNECT_TIMEOUT).ok()?;
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let req = format!(
        "GET /t/{tenant}/receipts HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;
    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let v: serde_json::Value = serde_json::from_slice(&raw[head_end..]).ok()?;
    v.as_array().map(|a| a.len())
}

// ------------------------------------------------------------ main

fn flag(args: &[String], name: &str) -> Option<String> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().cloned();
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let civic_bin =
        PathBuf::from(flag(&args, "--civic-bin").unwrap_or_else(|| "civic".to_string()));
    let workdir =
        PathBuf::from(flag(&args, "--workdir").unwrap_or_else(|| "civic-load-work".to_string()));
    let levels: Vec<usize> = flag(&args, "--levels")
        .unwrap_or_else(|| "1,2,4,8,16".to_string())
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let seconds: u64 = flag(&args, "--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let runs: usize = flag(&args, "--runs")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let port_base: u16 = flag(&args, "--port-base")
        .and_then(|s| s.parse().ok())
        .unwrap_or(8891);
    let walk_limit: Option<usize> = flag(&args, "--walk-limit").and_then(|s| s.parse().ok());

    println!("civic-load — hosted concurrent-load measurement");
    println!(
        "method: real `civic serve` child per (level, run), fresh `civic init` deployment, \
         raw HTTP/1.1 one connection per request, mix = 50% CreateProject / 20% CreateWorkOrder \
         / 15% GET receipts / 10% GET health / 5% bad-credential POST"
    );
    match walk_limit {
        Some(limit) => println!(
            "export_mode=paginated_walk limit={limit} (follow-up 20: the mix's receipts slots \
             walk GET /t/{{tenant}}/receipts?after=<seq>&limit={limit} to the head the pages \
             carry; pages are recorded as receipts_page requests, walks as LOAD_WALK lines)"
        ),
        None => println!(
            "export_mode=bare (the receipts slots take the whole-chain response, follow-up 8's form)"
        ),
    }
    println!(
        "machine: os={} arch={} available_parallelism={} civic_bin={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(0),
        civic_bin.display(),
    );
    println!(
        "levels={levels:?} seconds_per_level={seconds} runs={runs} timeouts: connect={CONNECT_TIMEOUT:?} write={WRITE_TIMEOUT:?} read={READ_TIMEOUT:?}"
    );

    let mut failures = 0;
    for (li, &level) in levels.iter().enumerate() {
        for run in 1..=runs {
            let port = port_base + (li as u16) * 20 + (run as u16);
            match run_level(&civic_bin, &workdir, level, run, seconds, port, walk_limit) {
                Ok(result) => println!("{}", summarise(&result)),
                Err(e) => {
                    failures += 1;
                    println!("LOAD level={level} run={run} FAILED: {e}");
                }
            }
        }
    }
    if failures > 0 {
        std::process::exit(1);
    }
}

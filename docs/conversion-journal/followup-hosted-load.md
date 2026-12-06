# Follow-up — Hosted Concurrent Load (2026-11-24)

Lane: post-Phase-12 follow-up 8 (hosted concurrency —
open item 6 in phase-12-review.md's closing list, the
last of the seven that is a measurement rather than a
mechanism).
Spec: `../../MISSION.md` §32 (benchmarks), Phase 12's
benchmark section (which left this UNKNOWN in writing:
"the host serialises through one kernel — throughput
under concurrency is UNKNOWN, and BLOG_FACTS says so").
Read first: phase-12-review.md (benchmarks + open
items), phase-8-hosted.md (the boundary), followup-cli.md
(the deployment surface this lane measures through).
Code: `crates/civic-tools/src/bin/civic-load.rs` (new bin
in the existing tools crate — the layout Phase 12
established). Commit: `9535db1`. Conversion receipts:
`f8-001`…`f8-003` in `../../conversion-ledger.jsonl`.
Raw output: `scratch/load-2026-11-24.txt` (the harness's
own stdout, unedited).

## What was built

`civic-load` — a load harness that measures the SHIPPED
path, not a test double:

- The server under test is a real `civic serve` child
  process, running a deployment provisioned by the real
  `civic init` + `civic invite` (follow-up 2's CLI).
  Nothing is started in-process; the harness speaks to
  the binary across a socket or not at all.
- Clients are raw HTTP/1.1 over TCP, one connection per
  request, because that is the only conversation the
  host offers (`Connection: close`, Content-Length
  bodies, one request per connection — civic-host's
  http.rs). Client threads = the concurrency level; each
  client authenticates as a distinct invited pal (the
  setup grants each pal membership + the Owner role,
  §33-slice shape, through the served HTTP surface; a
  probe create proves the pal credential executes before
  the load starts — it did, at every level, so no client
  fell back to the founder credential).
- The mix, a deterministic 20-slot cycle per client:
  50% `CreateProject`, 20% `CreateWorkOrder` (on the
  client's own latest project — clients never contend
  on an entity; the contention measured is the host's),
  15% `GET /t/{tenant}/receipts` (the chain export),
  10% `GET /health` (no kernel lock — the control),
  5% a command POST with a bogus credential (the denial
  path). Timeouts: connect 5 s, write 5 s, read 30 s;
  a timeout is recorded as an outcome, never retried.
- Every level runs against a FRESH deployment, so each
  level starts from the same short chain. Per-command
  cost grows with chain length (Phase 12's structural
  observation about `append_receipt`); comparing levels
  on one ever-growing chain would confound concurrency
  with chain length. Levels 1, 2, 4, 8, 16 clients;
  10 s per (level, run); two runs per level, both
  reported, not averaged away.
- Per request the harness records op, outcome class,
  latency (connect → full response read), and response
  bytes; per (level, run) it reports throughput,
  latency mean/p50/p95/p99/max overall and for executed
  mutations, per-op percentiles and outcome classes,
  the final chain length (read back through the export
  route), and the append-log size.

The client side serialises its command bodies with
civic-core's typed `Command` projection — the same wire
shape the CLI's own tests use. That is client-side
convenience only; the system under test is the `civic`
binary.

## The numbers — measured, this machine, labelled as such

Machine: AMD EPYC 9D25 (VM, 4 vCPUs visible, shared
host), the same box as Phase 12's benchmarks. Build:
release (`cargo build --release -p civic-tools`).
Caveat, stated once and applying to every number below:
this session ran inside a sandbox capped at 1.5 CPUs /
6 GB, and sibling follow-up lanes were compiling on the
same box during the measurement. These are therefore
lower-bound, high-variance numbers for the host on this
machine — the SHAPE (where the plateau is, what grows,
what doesn't) is the finding; the absolute ceiling
wants a rerun on a quiet box (see Unknowns).

| Level | Run | Requests | Req/s | Executed | Errors | p50 ms | p95 ms | p99 ms | Max ms | Chain | Log KB |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 1 | 957 | 95.6 | 672 | 0 | 3.01 | 61.24 | 81.56 | 141.21 | 725 | 585 |
| 1 | 2 | 837 | 83.5 | 588 | 0 | 3.73 | 64.48 | 91.84 | 126.86 | 635 | 514 |
| 2 | 1 | 1,157 | 115.6 | 815 | 0 | 4.78 | 75.99 | 103.49 | 197.92 | 881 | 709 |
| 2 | 2 | 1,288 | 127.8 | 907 | 0 | 3.48 | 73.10 | 135.30 | 265.29 | 979 | 787 |
| 4 | 1 | 1,448 | 143.8 | 1,026 | 0 | 7.34 | 102.92 | 199.92 | 308.37 | 1,111 | 892 |
| 4 | 2 | 1,417 | 141.6 | 1,002 | 0 | 7.98 | 107.41 | 193.26 | 358.59 | 1,085 | 871 |
| 8 | 1 | 1,474 | 142.8 | 1,054 | 0 | 17.11 | 194.84 | 382.36 | 619.67 | 1,150 | 925 |
| 8 | 2 | 1,313 | 128.6 | 940 | 0 | 12.99 | 251.53 | 390.40 | 604.86 | 1,028 | 828 |
| 16 | 1 | 1,290 | 124.3 | 944 | 0 | 64.68 | 487.23 | 807.07 | 1,132.17 | 1,052 | 858 |
| 16 | 2 | 1,378 | 129.9 | 1,004 | 0 | 63.52 | 480.60 | 776.97 | 1,363.98 | 1,115 | 908 |

Totals: 12,559 requests, 9,008 executed mutations,
**0 errors of any class** — no connect failures, no
timeouts (the 30 s read timeout was never approached;
the slowest single request in 12,559 was 1.36 s), no
malformed responses. Every bad-credential request
(591 of them) received its typed 403 denial.

Per-op facts the table doesn't show (full per-op lines
in the raw output):

- `/health` p50 is 1.66–3.69 ms at EVERY level and its
  worst response in the whole run is 89 ms. The
  thread-per-connection transport is not the bottleneck.
- Receipts export is the most expensive class and grows
  with the chain: average response 103–201 KB over
  chains of 635–1,150 receipts; p50 latency 9.5 ms at
  level 1 rising to 101–126 ms at level 16.
- The bad-credential denial is cheap at level 1
  (p50 2.8–3.7 ms) and expensive at level 16
  (p50 106–162 ms): principal resolution happens under
  the kernel lock (civic-host lib.rs, `handle_commands`),
  so unauthenticated traffic queues behind real work
  exactly like authenticated traffic.

## What the numbers say

1. **Throughput plateaus at ~143 req/s (≈100 executed
   mutations/s) at 4 clients, and more clients do not
   raise it.** Levels 8 and 16 sit at or below the
   level-4 figure (124–143 req/s). This is the host's
   documented shape made quantitative: one kernel behind
   one `Mutex`, serialised execution; concurrency adds
   queue, not capacity. Nothing here contradicts the
   design — Phase 8 said "hosted concurrency in this
   phase is serialisation at the boundary" — but the
   boundary's price is now a number, not an adjective.
2. **The host degrades by queueing, not by failing.**
   Past the plateau, latency grows roughly linearly
   with offered concurrency (overall p50: 3.0 → 64.7 ms
   from level 1 to 16; p95: 61 → 487 ms) while the
   error count stays at exactly zero. There is no
   cliff, no connection refusal, no wedged thread in
   12,559 requests. For a community-scale deployment
   this is the honest trade the architecture makes:
   bounded correctness, unbounded patience required.
3. **The receipts export is the lock's longest tenant.**
   It serialises the entire tenant chain while holding
   the kernel lock (civic-host `handle_receipts`), so at
   a ~1,000-receipt chain each export is ~180 KB and
   tens-to-hundreds of ms during which every mutation
   waits. In this mix exports were 15% of requests and
   a disproportionate share of lock time. Named as a
   measurement, not fixed in this lane (per brief): any
   future pagination/streaming of the export is a
   design decision for a later lane, and it is the
   first place that lane should look.
4. **Chain accounting closes exactly.** At all ten
   (level, run) pairs: final chain length = setup
   receipts (3C + 3 for C clients: tenant + invites +
   org + membership/role pairs + probe) + executed
   mutations + receipted denials. E.g. level 16 run 1:
   51 + 944 + 57 = 1,052, the exported count. No request
   was lost, duplicated, or answered without a receipt
   — under load, the §34 evidence discipline holds.
5. **Against Phase 12's in-process figures** (951–1,184
   cmd/s, memory store, one kernel, no transport): the
   hosted plateau of ~100 executed mutations/s is about
   a tenth of that. The difference is the whole hosted
   stack — a TCP connection per request, HTTP parsing,
   JSON both ways, the append-log write + flush per
   commit, chain growth to ~1,100 receipts inside the
   measurement window, and a sandbox CPU cap with
   sibling builds competing. The two numbers measure
   different systems and are stated side by side only
   to size the boundary's cost, not as a regression:
   Phase 12's number is the kernel alone, this lane's
   is the kernel as a pal actually reaches it.

## §18 questions

- **What did we encounter?** A measurement gap, exactly
  as Phase 12 left it: the one performance question the
  conversion had explicitly refused to guess at. The
  machinery to close it was two follow-ups downstream —
  it needed the CLI's deployment (follow-up 2) to exist
  before "the shipped path" named anything real.
- **What assumption did the source make?** That a hosted
  backend scales by someone else's infrastructure —
  the source's answer to concurrency was a managed
  platform's. Civic OS's answer is a single kernel and
  a lock; this lane's job was to price that answer.
- **Why is it domain-specific?** It isn't. The harness
  knows one tenant shape (the CLI's local-pals layout)
  because that is the deployment that exists; the mix's
  commands are §33-slice commands because those are the
  commands a community issues. Nothing in the harness
  is Cute City- or Glåüm-shaped.
- **What is the generic primitive?** None new — a
  measurement tool. It composes the CLI (provisioning),
  the host (the system under test), and std TCP.
- **Did an organelle already exist?** For every part of
  the path being measured, yes — that was the point of
  measuring through the CLI instead of a fixture.
- **What code was actually necessary?** 1 new bin
  (~790 lines incl. docs) in civic-tools. Zero lines
  changed in civic-core, civic-store, civic-host,
  civic-project, civic-organelle.
- **What failed?** Two of this lane's own defects, both
  caught before the measurement ran. (1) The first
  build of the harness raced three sibling lanes'
  in-flight edits (non-exhaustive `Command` matches in
  civic-core, a serde_json recursion limit in
  civic-store): the tree did not compile until those
  lanes converged — recorded here because the gates
  below are gates on the CONVERGED tree, and the
  chronology is part of the evidence. (2) The first
  draft derived per-client project ids from credential
  token prefixes; replaced with an explicit client salt
  before any run — ids are names, and names are not
  derived from secrets, even in a load tool.
- **What did the tests prove?** This lane adds no unit
  tests; its evidence is the measurement itself
  (12,559 requests, raw output preserved) plus the
  chain-accounting identity, which is checked
  arithmetically against the harness's own counts at
  all ten (level, run) pairs and closes exactly.
  Workspace gates run by this lane on the converged
  tree (HEAD `9535db1` + siblings' in-flight follow-ups
  4–7, all present in the working tree at gate time):
  `cargo fmt --check` clean, `cargo clippy --workspace
  --all-targets -- -D warnings` clean,
  `cargo test --workspace` **162/162** (129 at
  follow-up 2's close; the +33 are the sibling
  follow-ups' tests — relationships, tenant lifecycle,
  mesh pairing, invite repair, host/organelle wiring —
  all passing in the same run; none are this lane's).
- **What remains Unknown / unbuilt?** (a) The absolute
  ceiling on a quiet, uncapped box — this run's sandbox
  share (1.5 CPUs) and sibling build load bound every
  figure from above; the plateau's existence is proven,
  its exact height on the bare machine is UNKNOWN.
  (b) Behaviour beyond 16 clients — untested by design
  (modest levels on a shared VM); the queueing shape
  predicts more latency at the same throughput, but a
  prediction is not a measurement. (c) Long-chain load:
  chains here topped out at ~1,150 receipts; the
  10,000+-receipt chain under load is UNKNOWN, and the
  export's lock time will grow with it. (d) Multi-tenant
  load — one deployment served one tenant here; §31's
  many-tenants-one-process shape under concurrency is
  unmeasured. (e) Nothing was optimised: no lock
  sharding, no export pagination, no keep-alive — the
  host offers none of these, and this lane reports
  rather than repairs (per its brief).

## §16 row — follow-up 8

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §32 | Hosted concurrency benchmark (no source analogue — the source's scaling was its platform's problem) | (source: hosted platform; no local load surface exists) | Concurrency is a property of managed infrastructure, not of the application | A load harness over the shipped deployment: real `civic serve` child processes, deployments provisioned by the real CLI, raw HTTP/1.1 clients, a §33-shaped command mix with a no-lock control (`/health`), fresh chain per level, per-request latency/outcome accounting | host, kernel, append-log store, CLI — all pre-existing; the harness composes them | no new adapter — the harness is a client of the shipped surfaces only | no — zero core lines | ~790 (bin) | none (measurement lane; evidence = 12,559 recorded requests + the chain-accounting identity, checked at all 10 level/run pairs) | none of F-01…F-10; one measurement fact with security weight: the denial path takes the kernel lock, so unauthenticated traffic queues with — and can delay — authenticated work (a bounded, observable DoS surface, priced in the per-op table) | measured (open item 6 discharged: plateau ~143 req/s at 4 clients on this box under this session's caps; 0 errors in 12,559 requests; latency grows by queueing, not failure) | f8-001 |

reuse_percentage: UNKNOWN (not honestly computable; the
phase-level fact is that the measurement cost zero new
mechanism — the system measured is entirely other lanes'
work).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: `9535db1` (code), this journal's commit.

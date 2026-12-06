# Follow-up — Paginated-Export Hosted Cost (2026-11-24)

Lane: post-Phase-12 follow-up 20 (the paged walk's
hosted cost — the remainder follow-up 18 named in
writing: "nobody has priced a 500-limit walk of a long
chain under concurrency. The lock bound is structural
(at most `limit` clones per page read), the number is
UNKNOWN").
Spec: `../../MISSION.md` §32 (benchmarks);
`followup-hosted-load.md` (follow-up 8's method and
bare-export prices), `followup-lock-time.md`
(follow-up 12's re-measurement), `followup-export-
pagination.md` (follow-up 18's mechanism and the
remainder this discharges).
Code: `crates/civic-tools/src/bin/civic-load.rs` (the
existing harness gains a walk mode; zero lines in any
other crate). Commit: `b7ad2f9`. Conversion receipts:
`f20-001`…`f20-003` in `../../conversion-ledger.jsonl`.
Raw output: `scratch/load-f20-2026-11-24.txt` (the
harness's own stdout, unedited; sha256
`df8cc66a12555ba3…`). Gate evidence:
`~/workspace/civic-f20-export` (clean export, left in
place) and `~/workspace/civic-f20-scratch/` (gate logs
+ the superseded first run's output, see the process
note).

## What was built

One mode on follow-up 8's harness, selected by
`--walk-limit <n>`. Without the flag the harness is
follow-up 8's, byte for byte in behaviour and output
(one added header line names the mode). With it, the
mix's receipts slots (slots 14–16 of the deterministic
20-slot cycle, unchanged) stop taking the bare
whole-chain export and instead **walk** follow-up 18's
paginated form:

- first page `GET /t/{tenant}/receipts?limit=<n>`,
  then `?after=<next_after>&limit=<n>`, following the
  cursor each page carries, until the walk holds the
  latest page's `head.count` receipts — the walk
  semantics follow-up 18's suites prove, driven here
  as a workload;
- every page request is recorded as a `receipts_page`
  record (it is a real HTTP request; it counts in the
  request totals like any other);
- every walk is summarised on a `LOAD_WALK` line:
  page count (mean/max), receipts reassembled (mean),
  end-to-end walk latency (p50/p95/max), and the
  completeness split — complete / incomplete / errored.

The completeness check is the harness's own, in
follow-up 8's dumb-client discipline (page bodies are
parsed as JSON values, never typed receipts): a walk
is **complete** iff it reassembles exactly the final
page's `head.count` receipts, their `seq`s strictly
increase, and the last `seq` equals that head's
`seq`. Hash-level verification of the reassembled
chain (`verify_chain_against_head`) is follow-up 18's
test suites' proof and was deliberately not re-run
per walk on a CPU-capped box shared with the server.

Everything else is follow-up 8's method untouched:
a real `civic serve` child per (level, run),
deployments provisioned by the real `civic init` /
`civic invite`, clients as distinct invited pals over
raw HTTP/1.1 (one connection per request), the same
20-slot mix (50% CreateProject, 20% CreateWorkOrder,
10% `/health` control, 5% bad-credential POST), a
FRESH deployment per (level, run), levels 1, 2, 4, 8,
16 clients, 10 s per (level, run), two runs per
level, both reported. The final chain length is read
back through the bare export route, exactly as
follow-ups 8/12 read it, so the chain-accounting
identity is stated in the same terms.

The page size is **500** — `MAX_PAGE_LIMIT`, the size
follow-up 18's remainder named. At this run's chain
lengths (523–1,530 receipts) a walk is 1–4 pages.

## The numbers — measured, this machine, labelled as such

Machine and caveat, follow-up 8's verbatim in force:
AMD EPYC 9D25 (VM, 4 vCPUs visible, shared host);
this session ran inside a sandbox capped at 1.5 CPUs
/ 6 GB, and sibling follow-up lanes (17, 19, the
lockfile and consolidation lanes) were building and
committing on the same box during the measurement.
Lower-bound, high-variance figures; the SHAPE is the
finding. Build: release, from a clean export of HEAD
`9c9b41c` + this lane's harness patch (see Proof).

| Level | Run | Requests | Req/s | Executed | Exec/s | Errors | p50 ms | p95 ms | Page p50 ms | Page p95 ms | Walk p50 ms | Walk p95 ms | Walks (complete) | Pages/walk mean·max | Chain |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 1 | 1,370 | 136.6 | 896 | 89.6 | 0 | 2.44 | 45.87 | 4.37 | 59.03 | 11.16 | 68.71 | 192 (192) | 1.48·2 | 965 |
| 1 | 2 | 690 | 68.7 | 483 | 48.3 | 0 | 3.78 | 63.71 | 9.27 | 102.61 | 10.95 | 111.67 | 102 (102) | 1.03·2 | 523 |
| 2 | 1 | 1,377 | 136.7 | 904 | 89.5 | 0 | 4.38 | 63.49 | 11.14 | 79.73 | 28.22 | 150.92 | 190 (190) | 1.49·2 | 976 |
| 2 | 2 | 1,492 | 148.0 | 966 | 95.6 | 0 | 4.02 | 65.11 | 9.42 | 77.84 | 23.55 | 124.05 | 205 (205) | 1.59·3 | 1,042 |
| 4 | 1 | 2,000 | 195.8 | 1,243 | 121.9 | 0 | 6.22 | 76.69 | 17.10 | 97.18 | 64.62 | 232.76 | 261 (261) | 1.91·3 | 1,344 |
| 4 | 2 | 1,667 | 164.6 | 1,062 | 105.1 | 0 | 7.42 | 84.19 | 20.50 | 97.89 | 78.93 | 195.81 | 225 (225) | 1.72·3 | 1,150 |
| 8 | 1 | 1,914 | 189.7 | 1,197 | 118.5 | 0 | 15.84 | 128.58 | 61.74 | 168.34 | 106.86 | 377.19 | 250 (250) | 1.92·3 | 1,303 |
| 8 | 2 | 1,979 | 196.0 | 1,244 | 123.2 | 0 | 14.85 | 119.82 | 66.39 | 180.24 | 109.79 | 331.57 | 251 (251) | 1.94·3 | 1,354 |
| 16 | 1 | 2,256 | 222.6 | 1,391 | 137.8 | 0 | 42.17 | 212.15 | 87.64 | 239.78 | 201.60 | 590.88 | 275 (275) | 2.19·4 | 1,530 |
| 16 | 2 | 1,974 | 193.2 | 1,253 | 122.9 | 0 | 41.13 | 218.44 | 86.89 | 283.38 | 194.00 | 695.78 | 243 (243) | 2.04·3 | 1,379 |

Totals: **16,719 requests, 10,639 executed mutations,
3,947 page requests, 2,194 walks — every walk
complete, 0 incomplete, 0 errored — and 0 errors of
any class** (no connect failures, no timeouts; the
30 s read timeout was never approached — the slowest
single request in 16,719 was 1.81 s). Every
bad-credential request (711) received its typed 403
denial. Per-op facts the table doesn't show (full
lines in the raw output):

- `/health` p50 is 1.47–5.10 ms at EVERY level — the
  transport is still not the bottleneck, as in
  follow-ups 8 and 12.
- A full 500-receipt page is ~115–122 KB at these
  chain lengths (page average 81.6–122.0 KB across
  levels; the average includes each level's early
  short pages). No single response in the run
  exceeded one page — the bound follow-up 18 built
  is the bound the wire shows.
- Bad-credential p50 at 16 clients: 80.20 / 50.05 ms
  (follow-up 12's bare run: 61.45 / 100.85) — the
  denial path's price is unchanged in shape, as
  expected: follow-up 20 changed the read slots, not
  the denial path.
- **Chain accounting closes exactly at all ten
  (level, run) pairs**: final chain = setup receipts
  (3C + 3 for C clients) + executed + receipted
  denials. E.g. level 16 run 1: 51 + 1,391 + 88 =
  1,530, the exported count.

## The comparison — and its caveats, stated before the numbers

Three things differ between this run and follow-ups
8/12, and they bound what may be claimed:

1. **Request throughput is not like-for-like.** A
   walk is 1–4 requests where the bare form is 1,
   and page bodies are smaller than the whole-chain
   body. This run's req/s column (up to 222.6 at 16
   clients) counts cheaper units than follow-up 8's
   ~143 req/s plateau or follow-up 12's ~155–175.
   The like-for-like comparators are **executed
   mutations per second** (the mix's real work, one
   unit in every run) and **the cost of one whole-
   stream read** (walk latency vs bare-export
   latency).
2. **Chain lengths differ somewhat**: 523–1,530 here,
   635–1,150 (follow-up 8), up to 1,363 (follow-up
   12). The walk's page count grows with the chain;
   the bare export's body does too. Neither run is
   chain-matched to another.
3. **The tree moved**: this run's server is HEAD
   `9c9b41c` — follow-up 12's fix and follow-up 18's
   pagination both in, plus follow-ups 13–17 and 19
   (none of which touch the command/receipt paths'
   costs as follow-up 12 priced them). Follow-up 8's
   numbers predate the fix; follow-up 12's are the
   honest baseline for the bare form on this code.

| Comparator | FU8 (bare, pre-fix) | FU12 (bare, post-fix) | FU20 (walk, limit 500) |
|---|---|---|---|
| Plateau req/s (requests as each run counts them) | ~143 at 4 clients | ~155–175 at 8–16 | 193–223 at 16 — different unit, see caveat 1 |
| Executed mutations/s at 8–16 clients | ≈100 (plateau) | not tabulated per level (9,848 over all levels) | 118–138 |
| Overall p50 at 16 clients | 64.68 / 63.52 ms | 34.60 / 46.63 ms | 42.17 / 41.13 ms |
| One whole-stream read, p50 at 1 client | 9.52 / 10.91 ms (one export) | 11.54 / 10.25 ms (one export) | 11.16 / 10.95 ms (a 1–2-page walk) |
| One whole-stream read, p50 at 16 clients | 101.11 / 126.00 ms (one export) | 98.88 / 155.89 ms (one export) | 201.60 / 194.00 ms (a 2–4-page walk) |
| Largest single read response | the whole chain (103–201 KB) | the whole chain (longer chains) | one page, ≤500 receipts (~122 KB) |
| Errors | 0 / 12,559 | 0 / 13,857 | 0 / 16,719 |

## What the numbers say

1. **The walk completes under load — all of it, every
   time.** 2,194 walks across ten (level, run) pairs,
   every one reassembling exactly the stream its
   final page's head named, while up to 16 clients
   mutated the same chain concurrently. Zero walks
   ended incomplete (a head that moved mid-walk is
   handled by the walk's own rule: hold the latest
   page's count) and zero errored. Follow-up 18
   proved the walk against a static host in tests;
   this is the same shape holding against a moving
   chain at load.
2. **The mutations get more of the lock.** At 8–16
   clients the mix sustains 118–138 executed
   mutations/s, against follow-up 8's ≈100 plateau
   on the same capped box — the direction follow-up
   18's structure predicts (a page read clones at
   most 500 receipts under the lock; the bare export
   cloned the whole chain, follow-up 8's longest
   lock tenant). Claimed as a direction, not a
   precise delta: run-to-run variance on this box is
   large (this run's own two 1-client runs differ
   2× in req/s), sibling lanes shared the machine,
   and follow-up 12 did not tabulate executed/s per
   level, so no exact post-fix bare baseline for
   this comparator exists.
3. **The reader pays in round trips what the system
   saves in lock time.** One whole-stream read at 16
   clients costs p50 ~194–202 ms as a walk against
   follow-up 12's ~99–156 ms as a single bare
   export: the walk is 2–4 sequential queue waits
   where the export is one longer one. What the
   walk buys for that price is the bound — no
   response over one page, no lock hold over 500
   clones, and a completeness head carried by the
   read itself. At 1 client the two forms cost the
   same (p50 ~11 ms both): with no queue, the extra
   round trips are free and the page's smaller
   serialisation roughly cancels them.
4. **Pagination bounds the hold; it does not
   parallelise anything.** Page p50 still rises
   4–9 ms (1 client) → 87–88 ms (16 clients): every
   page still queues behind the same single kernel
   `Mutex` as every mutation. The plateau's cause
   is untouched — the shape is follow-up 8's finding
   1 with smaller units: concurrency adds queue,
   not capacity; the host still degrades by
   queueing, not failing (0 errors, slowest request
   1.81 s).

## Proof

Gates ran on a **clean export of HEAD** (`9c9b41c`,
`git archive` into `~/workspace/civic-f20-export`,
left in place as gate evidence) containing only
committed content plus this lane's harness patch —
the shared worktree's in-flight sibling work is
outside the verdict. Cargo sequential; the RAM gate
(≥800 MB available) held at every invocation.

- `cargo fmt --check` — clean.
- `cargo clippy --workspace --all-targets -- -D
  warnings` — clean, exit 0. Log sha256
  `c81913564efb44eb…`. The first clippy run convicted
  one finding in this lane's new code
  (`clippy::type_complexity` on the page parser's
  tuple return); the parser now returns a named
  `PageShape` struct — a type-only change, no
  behaviour difference. See the process note for
  what that did to the measurement's chronology.
- `cargo test --workspace` — **186 passed / 0
  failed, 49 suites**, exit 0. Log sha256
  `d8e261229b483e2c…`. (Follow-up 18's export read
  182/48; the +4 tests / +1 suite are follow-up 19's
  `combined.rs`, in HEAD since. This lane adds no
  unit tests — a measurement lane, as follow-up 8
  was; its evidence is the measurement plus the
  chain-accounting identity, checked arithmetically
  at all ten pairs.)
- The measured binaries were built release from the
  same export (`cargo build --release -p
  civic-tools`, exit 0) after the clippy fix, so the
  measured harness is byte-identical to the
  committed one (sha256 `e2309eda25d1c23c…`, the
  wsign attestation over `b7ad2f9`'s blob).

## §18 questions

- **What did we encounter?** A named UNKNOWN with a
  structural bound already argued: follow-up 18
  bounded the per-read lock hold by construction
  and refused to guess the hosted price. The gap
  was purely empirical — the harness measured the
  whole export or nothing.
- **What assumption did the source make?** The
  platform's, again: that reading a long chain is
  one response because the hosted backend made
  responses cheap. Priced here in the local shape:
  the bounded form costs the reader round trips
  and pays the deployment lock time.
- **Why is it domain-specific?** It isn't. The walk
  mode knows one route and one cursor because those
  are the export's; the mix, the pals, and the
  chain are the harness's standing fixtures, and
  nothing in the mode names a tenant concept.
- **What is the generic primitive?** None new — a
  measurement mode. It composes follow-up 8's
  harness, follow-up 2's CLI provisioning, and
  follow-up 18's cursor.
- **Did an organelle already exist?** For every
  part of the path being measured, yes — that was
  the point of measuring through the shipped
  surfaces. The one new mechanism is the harness's
  walk driver (≈90 lines).
- **What code was actually necessary?** One file:
  ~265 inserted lines in `civic-load.rs` (the walk
  driver + page parser, the `ReceiptsPage` record
  kind, `LOAD_WALK` summarisation, `--walk-limit`,
  and a body-keeping refactor of the request helper
  that the bare path now shares). Zero lines in
  civic-core, civic-store, civic-host,
  civic-project, civic-organelle. No product defect
  was found; had one appeared, this lane's brief
  was to stop and journal it, not fix it.
- **What failed?** (1) The first release build:
  non-exhaustive match — the new `ReceiptsPage`
  record kind is produced only inside the walk
  driver, and the mix's match needed its explicit
  (unreachable) arm. (2) The first clippy run: the
  `type_complexity` finding above, fixed with a
  named struct. (3) Nothing in the measurement
  itself: both full runs completed all ten pairs
  with 0 errors.
- **What did the tests prove?** This lane adds no
  unit tests. Its evidence is the measurement:
  16,719 recorded requests, 2,194 completed walks
  (the completeness predicate evaluated per walk,
  under concurrent mutation), and the
  chain-accounting identity closing exactly at all
  ten (level, run) pairs — plus the workspace
  gates above on the export the binaries were
  built from.
- **What remains Unknown / unbuilt?** (a) Other
  page sizes: only the 500 maximum is priced; a
  50-limit walk multiplies round trips ~10× and
  its price is UNKNOWN. (b) Long chains: this run
  topped out at 1,530 receipts (2–4 pages per
  walk); a 10,000+-receipt chain (20+ pages) under
  load is still UNKNOWN, as it was for the bare
  form. (c) The absolute ceiling on a quiet,
  uncapped box — follow-up 8's unknown, inherited
  unchanged; every figure here is a lower bound
  from a capped, shared machine. (d) Behaviour
  beyond 16 clients and multi-tenant load —
  follow-up 8's remaining unknowns, untouched.
  (e) A `BLOG_FACTS` claim for the paginated
  export's hosted cost is owed to the next §35
  refresh (the follow-up 13/19 pattern), not added
  here.

## §16 row — follow-up 20

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §32 | Hosted cost of the paginated receipts export (no source analogue — the source's extracts were single responses on managed infrastructure; follow-up 18 built the bounded form and left its hosted price UNKNOWN in writing) | (source: hosted platform extracts; the local facts are civic-load's mix + follow-up 18's paginated route) | A chain read is one response, so its cost is one number (the response's latency) | A walk workload on the existing harness: the mix's read slots page the export at the documented maximum (500) to the head the pages carry; per-page requests and per-walk aggregates (pages, reassembled size, end-to-end latency, completeness against the carried head) recorded separately, so the bounded form's price is stated in both units — what one request costs, and what the whole stream costs | host, kernel, append-log store, CLI, the paginated export — all pre-existing; the harness composes them | no new adapter — the harness gains a mode; the system under test is unchanged | no — zero core lines | ~265 (bin) | none (measurement lane; evidence = 16,719 recorded requests, 2,194/2,194 walks complete, the chain-accounting identity at all 10 level/run pairs) | none of F-01…F-10; one measurement fact with security weight: the export's lock hold is now observably bounded per request (≤500 clones, ≤~122 KB per response at these lengths), so a single read request can no longer hold the deployment's lock for a whole-chain clone + render — follow-up 8's priced lock-tenant surface, bounded in the form a reader can choose; the bare form remains available and unbounded by design | measured (follow-up 18's UNKNOWN discharged at limit 500: walks complete 2,194/2,194 under load with 0 errors in 16,719 requests; executed throughput at 8–16 clients 118–138/s vs follow-up 8's ≈100 bare plateau; the whole-stream read costs the reader p50 ~194–202 ms at 16 clients vs the bare export's ~99–156 — round trips are the price of the bound) | f20-001 |

reuse_percentage: UNKNOWN (not honestly computable;
the lane's fact is that the measurement cost one
mode on an existing harness and zero new mechanism —
the system measured is entirely other lanes' work).
time_started / time_completed: 2026-11-24, this
lane's session (see ledger receipt timestamps).
commit_sha: `b7ad2f9` (code), this journal's commit.

## Process note — the re-run, and the tree

The measurement ran twice. The first full run
(15,451 requests, 2,052 walks — all complete, 0
errors, accounting closed at all ten pairs) was
measured with a harness binary built before the
gates: clippy then convicted the `type_complexity`
finding in the new parser. The fix is type-only (a
tuple became a named struct; no behaviour
difference), but this lane does not ask the reader
to take that on faith: the release binaries were
rebuilt from the fixed source and the measurement
was re-run in full; the table above is the second
run, and the first run's output is preserved at
`~/workspace/civic-f20-scratch/load-run1-presclippyfix.txt`
for comparison (its shape agrees: plateau direction,
walk completeness, zero errors). The throwaway
deployments both runs provisioned were deleted
afterwards; the outputs are the evidence, the
fixtures are reproducible.

Chronology of the tree, disclosed: the gates and
the measurement ran on a clean export of HEAD
`9c9b41c`. While this lane worked, HEAD advanced
under sibling lanes (follow-up 19's journals, the
consolidation, the lockfile commit `3826e7d`); the
code commit `b7ad2f9` sits on `3826e7d`, whose delta
from `9c9b41c` touches none of the measured paths
(Cargo.lock, the ledger sidecar, a journal
addendum). Both commits went through temporary
indexes holding only this lane's paths; the shared
index — which carries sibling lanes' staged residue
tonight, including the staged deletions follow-up
18's journal records — was never staged by this
lane, and the staged set of each commit was
verified path-by-path before it landed.

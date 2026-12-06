# Follow-up — Receipts Export Pagination (2026-11-24)

Lane: follow-up 18 (completion lane — the first
follow-up 18 lane ended without a report; this lane
audited its work, proved it, and wrote the record).
Spec: `../../MISSION.md` §§3, 5, 35, 38;
`followup-hosted-load.md` (follow-up 8's pricing of the
whole export), `followup-lock-time.md` (follow-up 12's
remainder: "pagination is still the named next lever"),
`phase-2-receipts.md` + the HR-2a fix (the completeness
shape every page carries). Code: the receipts export
path — `crates/civic-host/src/lib.rs` (route, parser,
clamp), `crates/civic-core/src/{kernel,receipt,store}.rs`
(`Kernel::export_receipts_page`, `ExportHead` /
`ReceiptPage`, `ReceiptStore::receipts_page`),
`crates/civic-store/src/lib.rs` (both adapters),
`crates/civic-core/src/lib.rs` (re-exports). Tests:
`crates/civic-store/tests/receipts_page.rs` (5, new),
`crates/civic-host/tests/receipts_page.rs` (3, new).
Commit: `707411e`. Conversion receipts: `f18-001`…
`f18-003` in `../../conversion-ledger.jsonl`.

## The remainder this discharges

Follow-up 8 priced the receipts export as the kernel
lock's longest tenant: a whole-chain export serialised
the chain under the lock (p50 9.5 ms at one client →
101–126 ms at sixteen, over chains of 635–1,150).
Follow-up 12 moved the serialisation off the lock and
the principal resolution out of it, and said plainly
what it did not fix: the export's *own* latency — the
snapshot clone under the lock and the whole-chain body
are the exporter's own cost, and "pagination is still
the named next lever". This follow-up is that lever.

## What the first lane left, and the audit

The first follow-up 18 lane ended with status
*completed* and no report — the follow-up 10 shape
exactly: no journal, no ledger receipts, no tests, no
commit; the implementation uncommitted in the shared
worktree, spread over six files that also carry
follow-up 17's and follow-up 19's in-flight work. This
lane identified the pagination code by content (the
`?after=`/`limit=` cursor on the receipts export), not
by file mtime, and audited it line by line:

- **Host** (`handle_receipts`): any query string
  selects the paginated form; the bare route's code
  path is untouched. The page request is parsed
  *before* the principal is resolved, in the mesh
  export's order — a malformed cursor is a
  `SchemaInvalid` denial whatever credential the
  request carries. The transport gate is the bare
  export's own (principal bound to the named tenant),
  answered from follow-up 12's startup resolution
  state before any lock. The page snapshot is taken
  under the lock; the body renders after the guard
  drops.
- **Parser** (`parse_page_query` + `MAX_PAGE_LIMIT`):
  strict — an unknown key, a repeated key, or an
  unparseable value is an error, never a guess,
  because this surface is evidence. `limit` clamps to
  `[1, MAX_PAGE_LIMIT]` with `MAX_PAGE_LIMIT = 500`
  documented at the constant; `after` is the global
  chain position to page after (`None` pages from the
  stream's start).
- **Kernel / store**: `export_receipts_page` delegates
  to `ReceiptStore::receipts_page`, one store call
  producing page and head together — they describe one
  moment even while commands append. The
  `MemoryStore` scan walks chain positions and tenant
  ids and clones only receipts that land in the page
  (at most `limit`); the head (count, last position,
  last content id of the tenant's whole subsequence)
  is counted in the same pass. `AppendLogStore`
  delegates to its in-memory image, a read that
  appends nothing, like `receipts()`.
- **Types**: `ExportHead` carries the HR-2a
  discipline in stream dress — it convicts a shortened
  walk only if the caller keeps it independently of
  the walk — and `ExportHead::chain_head` gives the
  `ChainHead` the whole-chain verifier expects when
  the stream is a whole chain (a single-tenant store).

The audit kept the implementation. This lane changed
exactly two lines of it, both convicted by the gates,
neither semantic:

1. **rustfmt**: one return in the host handler was
   not rustfmt-shaped (the first lane's code was never
   gated). Reformatted to rustfmt's own output.
2. **clippy**: `after_seq.map_or(true, |a| r.seq > a)`
   in `MemoryStore::receipts_page` trips
   `clippy::unnecessary_map_or` under `-D warnings` on
   this toolchain. Now `after_seq.is_none_or(…)` —
   the same predicate, the same truth table.

Everything else in this lane is the missing proof and
the missing record.

## The design, as built

`GET /t/{tenant}/receipts?after=<seq>&limit=<n>`
(either parameter, or both) answers one JSON object —
`{ receipts, next_after, head }`. `receipts` is the
tenant's subsequence in chain order, at most `limit`
long; `next_after` is the cursor the next request
carries (the page's last receipt's position, or the
incoming cursor when the page is empty); `head` is
the export stream's head as of the page's snapshot.
A cursor at or past the head is an empty page
carrying the current head, not an error: a walker
learns it is done from the head. The bare route is
unchanged, byte for byte — the paginated form is
selected by the presence of a query string and the
unpaginated code path is the follow-up 12 code,
unmodified.

The completeness shape is the walk itself: a client
that records a page's `head` and reassembles pages
until it holds `head.count` receipts ending at
`head.head` holds the whole stream as of its last
page's snapshot, checkable with
`verify_chain_against_head` (single-tenant) or
`verify_tenant_export` against the chain
(multi-tenant). A walk that stops short, drops a
receipt, or is handed pages out of order fails that
check — proven, below, not asserted.

## Proof

Gates ran on a **clean export of HEAD** (`9344588`,
detached worktree at `~/workspace/civic-f18-export`,
left in place as gate evidence) containing only
committed content plus this follow-up's patch —
extracted hunk-by-hunk from the shared worktree so no
sibling lane's in-flight code is inside the verdict.
Cargo sequential; the RAM gate held throughout.

- `cargo fmt --check` — clean (after change 1 above).
- `cargo clippy --workspace --all-targets -- -D
  warnings` — clean, exit 0 (after change 2 above;
  the first clippy run is the finding that convicted
  it). Log sha256 `fb72ec043c4683ec6…`.
- `cargo test --workspace` — **182 passed / 0 failed,
  48 suites**, exit 0. Log sha256
  `e15ddae415022987…`. The two new suites:
  - `civic-store/tests/receipts_page.rs` — **5/5**:
    a page walk reassembles the §33 slice's stream at
    limits 1, 2, 3, 5, 16, 100 and verifies against
    the carried head, which equals the kernel's own
    `chain_head()`; tail truncation (12 of 16) passes
    `verify_chain` and **fails**
    `verify_chain_against_head`, as do a dropped and
    a swapped receipt; cursors at/past the head answer
    empty pages with the full head, and an unknown
    tenant answers the empty head; a two-tenant chain
    (34 receipts, streams ending at seq 32/33) pages
    each subsequence exactly, verified with
    `verify_tenant_export`; the append-log adapter
    pages identically. The walk helper asserts every
    page's length against its limit — the observable
    contract of the bounded read.
  - `civic-host/tests/receipts_page.rs` — **3/3**:
    over `Host::handle`, a limit-2 walk reassembles
    the bare export byte-value for byte-value and
    verifies against the head; the bare body is a
    bare JSON array and byte-identical across reads;
    `limit` clamps (99999 answers the stream, 0
    answers one receipt); eight malformed queries are
    `SchemaInvalid` (HTTP 400, the host's standing
    mapping), answered before credentials; a
    well-formed page request with no credential is
    `Unauthenticated` and with a foreign tenant's
    credential is `PrincipalBoundElsewhere`, exactly
    the bare export's gates; POST is 405 in paginated
    form too.

One correction en route, this lane's own: the host
suite's first draft expected HTTP 403 for malformed
queries. The host's standing status mapping renders
`SchemaInvalid` as 400 — the implementation was
right, the test's assumption was wrong; the test now
asserts the mapping as it stands.

One process fact, stated plainly: a runtime restart
killed the first combined gates run after clippy had
written its verdict (the `map_or` finding) and before
the workspace test produced any output. Nothing from
that run is claimed; clippy and the full test suite
were re-run from the top, and the numbers above are
the re-run's.

## §18 questions

- **What did we encounter?** A finished-looking
  implementation with no proof and no record — the
  estate's recurring lane-death shape (follow-up 10's
  original lane died the same way, at the same step).
  The code was right in every way the audit could
  reach; what was missing was everything that makes
  code a follow-up: tests, gates, journal, receipts.
- **What assumption did the source make?** That an
  export is a whole thing or nothing — the source's
  hosted database answered extracts as single
  responses, and its chain was short enough that the
  shape never hurt there. At 1,300+ receipts and
  growing, the whole-response shape is the cost
  follow-up 8 measured.
- **Why is it domain-specific?** It isn't. A cursor,
  a page bound, and a snapshot head name no tenant
  concept; the Cute City chain and any other tenant's
  page identically.
- **What is the generic primitive?** The bounded page
  carrying its own completeness expectation: cursor
  pagination where the cursor is a chain position and
  every page carries the head of the snapshot it was
  cut from, so the HR-2a check travels with the walk
  instead of needing a second channel.
- **Did an organelle already exist?** The pieces did:
  `ChainHead` and `verify_chain_against_head` (the
  HR-2a fix), `verify_tenant_export`, the mesh
  export's `after` cursor and its parse-before-auth
  order (follow-up 14), follow-up 12's
  snapshot-under-lock discipline. The follow-up is
  their composition onto the receipts export; the
  only new mechanism is the bounded store read.
- **What code was actually necessary?** ≈320
  inserted lines across six source files (types,
  trait method, two adapter reads, the kernel
  question, the host's page branch + parser + clamp)
  — all the first lane's, kept. This lane's source
  changes are two lines (one rustfmt reformat, one
  clippy-convicted predicate). The proof is ≈720
  lines in two new suites.
- **What failed?** (1) The first lane's reporting
  step — the failure this lane exists to close.
  (2) Clippy's first run: `unnecessary_map_or` in the
  store read, above. (3) This lane's first host test
  draft: the 403 assumption, above. (4) The first
  combined gates run, killed by a runtime restart
  mid-suite — re-run in full, nothing salvaged or
  claimed from it.
- **What did the tests prove?** That a bounded walk
  is the whole export — same receipts, same order —
  and that its completeness is checkable from what
  the walk itself carries: truncation, drops, and
  reordering all fail the head check while plain
  consistency still passes the truncated case (the
  HR-2a split, reproduced at page scale). That the
  gates did not move: the bare route byte-identical,
  the denials in their standing shapes, the page
  bound honoured at every limit tried. And that both
  store adapters answer the same pages.
- **What remains Unknown / unbuilt?** (a) The paged
  walk's hosted cost — follow-up 8's harness measures
  the whole export; nobody has priced a 500-limit
  walk of a long chain under concurrency. The lock
  bound is structural (at most `limit` clones per
  page read), the number is UNKNOWN. (b) Page sizes
  above 500 are clamped by design; a reader who
  wants bigger pages wants a different bound argued,
  not a bigger constant smuggled. (c) A `BLOG_FACTS`
  claim for this capability is owed to the next §35
  refresh (the follow-up 13 pattern), not added
  here.

## §16 row — follow-up 18

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §3/§5 | Receipts export as one whole-chain response (the source's hosted extracts answer as single responses; follow-up 8 priced the shape locally: the lock's longest tenant, then follow-up 12's named remainder) | (source: hosted platform extracts; the local facts are civic-host's export route + the kernel's export question) | A reader of a chain wants the whole chain in one response, however long it grows | Bounded page + snapshot head: a cursor over global chain positions, at most `limit` receipts cloned per read, every page carrying the stream's head as of its snapshot so the reassembled walk is checkable for completeness (the HR-2a shape, carried by the walk) | `ChainHead` / `verify_chain_against_head` (HR-2a), `verify_tenant_export`, the mesh export's cursor + parse-before-auth order, follow-up 12's snapshot-under-lock discipline — all pre-existing | no new adapter — the §5 adapter's export route gains a query-selected form; the bare route is the same code path, unmodified | yes — one trait read (`ReceiptStore::receipts_page`), its two adapter implementations, one kernel question, two types (`ExportHead`, `ReceiptPage`) | ≈320 (core + store + host) | 8 (store 5: reassembly at six limits + head equality with `chain_head()`, truncation/drop/swap failing the head check, cursor-past-head + empty-stream heads, two-tenant subsequence over a shared chain, append-log parity; host 3: HTTP walk = bare export + head verification, clamp/defaults, strictness + gates + 405) | none of F-01…F-10; one measured surface reduced: a reader no longer needs the deployment to clone and render a whole chain for one response — the per-request lock hold and body are bounded by the page, not by the chain's length (follow-up 8's priced surface, bounded; the whole export remains available, deliberately) | built + proven (clean export of HEAD + this patch: fmt clean, clippy clean, 182/182 workspace incl. the 8 new tests; the bare export byte-identical) | f18-001 |

reuse_percentage: UNKNOWN (not honestly computable;
the lane's fact is that the design cost one bounded
store read — every other piece, the head, the
verifiers, the cursor idiom, the lock discipline,
already existed and was composed, not rebuilt).
time_started / time_completed: 2026-11-24, this
lane's session (see ledger receipt timestamps).
commit_sha: `707411e` (code, this lane's own commit
— see the process note), this journal's commit.

## Process note — a completion lane, and the index

The first follow-up 18 lane is the fourth documented
instance of the pattern follow-up 10 named: the work
lands (there, swept into a sibling's commit; here,
left uncommitted in the shared worktree) and the lane
dies before the record exists. This lane ran the
follow-up 10 completion shape against it: identify
by content, audit against the named remainder that
specified the work (follow-up 12's), keep what is
correct, convict what the gates convict (two lines),
write the missing proof, run the gates where sibling
lanes' in-flight states cannot enter the verdict (a
clean export of HEAD + this lane's patch only), and
write the record in the follow-up's own voice.

Commits: the code commit `707411e` and this docs
commit were both made through **temporary indexes**
holding only this lane's paths — the code as the
export-verified patch applied onto HEAD, so the
shared worktree's copies of the six source files
keep follow-up 17's and follow-up 19's hunks exactly
as they stand, uncommitted and untouched, and the
shared index was never staged by this lane. The
append-only shared files in this docs commit
(conversion ledger, notebook) are staged whole, as
every lane before this one has done; any sibling
lines inside them are theirs, byte-identical.
Gate evidence: the export worktree
(`~/workspace/civic-f18-export`) and this lane's
scratch (`~/workspace/civic-f18-scratch/`, patch +
gate logs) are left in place.

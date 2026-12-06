# Follow-up — Lock-Time Reduction (2026-11-24)

Lane: post-Phase-12 follow-up 12 (the two priced defects
in follow-up 8's hosted-load measurement:
followup-hosted-load.md, findings 3 and its §16 row).
Spec: `../../MISSION.md` §3/§5 (the pipeline and the
adapter), Phase 8's boundary (phase-8-hosted.md).
Read first: followup-hosted-load.md (the prices),
followup-host-organelle-wiring.md (the handler whose
lock discipline this lane generalises).
Code: `crates/civic-host/src/lib.rs` (the only source
file), one test added in
`crates/civic-host/tests/hosted.rs`. Carrying commit:
`9793e5f` — see the process note at the end; follow-up
14's mesh commit swept this lane's then-uncommitted
host work into HEAD byte-identical, disclosed in that
commit's message and in receipt f14-001.
Conversion receipts: `f12-001`…`f12-003` in
`../../conversion-ledger.jsonl`. Raw output:
`scratch/load-f12-2026-11-24.txt` (the harness's own
stdout, unedited; the throwaway deployments it
provisioned were deleted after the run — the output is
the evidence, the fixtures are reproducible).

## The two defects, as priced by follow-up 8

1. **The receipts export was the lock's longest
   tenant.** `handle_receipts` held the kernel `Mutex`
   while `serde_json` rendered the tenant's whole chain
   (103–201 KB over chains of 635–1,150 receipts): one
   reader's response body blocked every mutation in the
   deployment.
2. **The denial path resolved principals under the
   lock.** `handle_commands` took the kernel `Mutex`
   and *then* resolved the bearer credential — a store
   read (`get_binding`) inside the critical section, on
   every request. Follow-up 8's price: a bad-credential
   request's p50 rose from 2.8 ms at 1 client to
   106–162 ms at 16, queueing behind (and adding to)
   real work exactly like authenticated traffic.

## The fix — smallest structural change, verdicts untouched

Both halves are the same move: **the lock protects a
snapshot; everything else happens outside it.**

**Export: snapshot under the lock, serialise outside
it.** `handle_receipts` now resolves the principal and
applies the transport gate (Unauthenticated /
PrincipalBoundElsewhere — the same typed verdicts, in
the same order) *before* any lock is taken, then holds
the lock only for `Kernel::export_receipts` — the
owned `Vec<Receipt>` snapshot, in chain order — drops
the guard, and only then renders the body. What a
reader receives is byte-for-byte the verdict and body
the old code produced; what changed is who waits for
the rendering: nobody.

**Resolution: startup state, not a per-request store
read.** `Host::start` already proved every credential
resolves against the store before the deployment
exists (DanglingCredential / ProviderMismatch refuse
startup — F-02's shape). It now *keeps* the principal
each credential resolves to (`principals[i]` for
`credentials[i]`), and `resolve_principal` is a pure
lookup over the deployment's own configuration: token
in (constant-time comparison, as before), principal
out, no store, no lock. The soundness fact, verified
against the tree before the change was made:
`commit_binding` — the store's only binding write —
is called from exactly one place in the workspace,
this crate's startup provisioning; no kernel command
creates, modifies, or deletes a binding, and no
binding-removal operation exists in the `Repository`
trait. Bindings are deployment configuration; they
change through deployment change (a restart), visibly
— which is what this crate's startup comment already
said. A per-request re-read could therefore only ever
return what startup proved, and its only effect was
the lock time follow-up 8 priced.

The same restructure was applied where the old shape
recurred, at no extra mechanism: `handle_commands`
resolves before locking and holds the lock for exactly
the `execute` (the receipted denial an unauthenticated
request earns is still the kernel's, still chained —
only the adapter's half of the path left the critical
section); `handle_content` resolves before locking;
`handle_tool` resolves before its (already brief,
already released-before-minting) capability read.

**What was deliberately not changed.** The kernel is
untouched — no new command, no new read question, no
verdict, ordering, or chain-semantics change anywhere.
The export is still whole-chain (no pagination: that
is a design decision follow-up 8 named for a later
lane, and it remains one). The snapshot itself — the
store's clone of the tenant's receipts — still happens
under the lock; it is the irreducible part of "the
chain as of one moment", and §"What the numbers say"
prices what remains of it.

## Proof

**The contract held.** The existing suites are the
contract (hostile tests, §33 slice over HTTP, tools,
local deployments): all green, unchanged. One test
added, `receipts_export_races_commands_and_stays_a_
coherent_snapshot` (hosted.rs): 4 writer threads × 20
founder-created persons, 2 exporter threads × 20
exports, 1 thread × 20 bogus-credential commands, all
racing one host. It proves the three things the
restructure could have broken and didn't: every
mid-race export is tenant-pure, seq-ordered, and an
exact **prefix** of the final chain (snapshot coherence
survived serialisation leaving the lock); every
command executes exactly once and every denial keeps
its typed `Unauthenticated` verdict *and* its receipt
— final chain accounting closes exactly
(1 tenant + 80 persons + 20 denials = 101, chain
verifies, tenant export verifies against it).

**Gates, run by this lane** on the tree the code was
written against (HEAD `459d3ec` plus the sibling
follow-ups then in the worktree; baseline before the
change: fmt clean, 167/167): `cargo fmt --check`
clean · `cargo clippy --workspace --all-targets --
-D warnings` clean · `cargo test --workspace`
**168/168** (167 baseline + the one test above).
Chronology disclosed: an earlier combined clippy+test
invocation reported a spurious civic-host compile
failure while sibling lanes were mid-edit in the
shared tree; both gates re-run standalone, sequentially,
are clean, and package-scoped `cargo test -p civic-host`
was 20/20 throughout (10 hosted incl. the new race
test, 3 local, 7 tools).

## The re-measurement — follow-up 8's harness, follow-up 8's parameters

`civic-load --levels 1,2,4,8,16 --seconds 10
--runs 2`, release build of the shipped path (real
`civic init`/`invite`/`serve`), same machine and the
same caveat as follow-up 8's run, verbatim in force:
AMD EPYC 9D25 VM, sandbox cap 1.5 CPUs / 6 GB, sibling
lanes compiling and editing on the same box during
the run — lower-bound, high-variance figures; the
shape is the finding. One confound the reader should
hold: this run's higher throughput grew longer chains
inside the same 10 s windows (up to 1,363 receipts vs
follow-up 8's 1,150), so the export rows below carry
*more* chain, not matched chain.

Totals: **13,857 requests, 9,848 executed, 0 errors
of any class** (follow-up 8: 12,559 / 9,008 / 0).
Chain accounting closes exactly at all ten
(level, run) pairs — final chain = setup receipts
(3C + 3) + executed + receipted denials, e.g. level 8
run 2: 27 + 1,252 + 84 = 1,363, the exported count.

| Level | Req/s (FU8 → F12) | Overall p50 ms (FU8 → F12) | Export p50 ms (FU8 → F12) | Bad-cred p50 ms (FU8 → F12) |
|---|---|---|---|---|
| 1 | 95.6/83.5 → 86.0/91.9 | 3.01/3.73 → 4.22/3.54 | 9.52/10.91 → 11.54/10.25 | 2.84/3.69 → 4.46/3.37 |
| 2 | 115.6/127.8 → 133.8/121.1 | 4.78/3.48 → 4.62/4.90 | 17.43/16.63 → 17.65/23.01 | 4.06/3.74 → 4.50/3.01 |
| 4 | 143.8/141.6 → 145.8/146.9 | 7.34/7.98 → 8.39/7.65 | 23.95/31.90 → 72.55/59.12 | 10.19/13.78 → 8.86/8.75 |
| 8 | 142.8/128.6 → 157.4/174.7 | 17.11/12.99 → 16.73/14.60 | 71.09/79.55 → 91.34/86.26 | 62.75/54.67 → 27.61/22.75 |
| 16 | 124.3/129.9 → 155.0/152.6 | 64.68/63.52 → 34.60/46.63 | 101.11/126.00 → 98.88/155.89 | 161.95/105.61 → 61.45/100.85 |

(Runs shown as run1/run2 pairs. FU8 figures from
followup-hosted-load.md and its preserved raw output.)

## What the numbers say — including what did not improve

1. **At saturation, the system got faster where the
   lock was the queue.** Throughput at 8 clients rose
   ~10%/~36% (runs 1/2), at 16 clients ~25%/~17% — the
   plateau moved from ~143 to ~155–175 req/s on this
   capped box. Overall p50 at 16 clients fell from
   64.68/63.52 ms to 34.60/46.63 ms. At 1–4 clients
   nothing moved outside run-to-run noise: there was
   no queue to shorten.
2. **The denial path's queueing price fell where a
   queue existed.** Bad-credential p50 at 8 clients:
   62.75/54.67 → 27.61/22.75 ms (÷2.3). At 16 clients
   run 1: 161.95 → 61.45 ms; run 2 is unchanged
   (105.61 → 100.85). The denial still executes — and
   is still receipted — under the lock; what left the
   critical section is the resolution, and what shrank
   is everyone else's hold time ahead of it. It queues
   less because the queue is shorter, not because it
   stopped queueing.
3. **The export's own p50 did not improve, and at
   4 clients it measured worse (23.95/31.90 →
   72.55/59.12 ms). Stated plainly, with the reasons
   this lane can support:** the fix never promised the
   exporter a faster answer — the export still pays
   the full serialisation on its own response path,
   and still snapshots (clones) the tenant's receipts
   under the lock. What the fix removed is the
   *deployment-wide* cost: mutations no longer wait
   behind that rendering, which is exactly the
   signature in rows 1–2 (throughput and others'
   latency improve; the exporter's own number does
   not). Three confounds keep this lane from claiming
   more precision: the run's chains ran longer (above);
   on a 1.5-CPU cap the exporter's serialisation now
   *competes* for CPU with the mutations it used to
   block, where before it rendered with the kernel
   path to itself; and variance at these levels is
   large (follow-up 8's own two 16-client export runs
   differ by 25 ms, this run's by 57 ms). Whether the
   export's own latency is better, worse, or unchanged
   at matched chain length on a quiet box is UNKNOWN;
   the next lever for the export itself is the one
   follow-up 8 already named — paginate or stream it —
   plus the remaining snapshot clone, and both are
   design decisions, not this lane's repair.
4. **Nothing about correctness moved.** 0 errors in
   13,857 requests; the slowest single request was
   1.26 s; the chain-accounting identity closed at
   all ten pairs; the workspace suites — including
   the hostile tests that are this boundary's
   contract — pass unchanged. The host still degrades
   by queueing, not failing; it now queues behind
   less.

## §18 questions

- **What did we encounter?** Two critical sections
  longer than the state they protected: a response
  body being rendered, and an identity being re-proved
  from configuration, both inside the one lock the
  whole deployment serialises behind. Follow-up 8 had
  already priced both; this lane collected.
- **What assumption did the source make?** The
  platform's: that rendering and re-authentication are
  somebody else's concurrency problem. Behind one
  kernel and one lock, they are the deployment's.
- **Why is it domain-specific?** It isn't. Nothing in
  the change knows a tenant name, a community concept,
  or a credential provider; it is lock-scope hygiene
  over the kernel's existing read questions and the
  adapter's existing startup proof.
- **What is the generic primitive?** None new. A
  snapshot discipline (hold the lock for the snapshot,
  never for the rendering) and a resolution discipline
  (prove configuration once, at startup, where this
  codebase already refuses to start over it).
- **Did an organelle already exist?** Yes — the
  pattern itself: follow-up 4's tool handler already
  gathered its read under the lock and minted outside
  it. This lane generalised the host's own best
  existing shape to the host's other handlers; the
  kernel needed nothing.
- **What code was actually necessary?** One source
  file (`crates/civic-host/src/lib.rs`, ~120 lines
  touched: a `principals` field, startup resolution,
  four handlers re-scoped) and one test. Zero lines in
  civic-core, civic-store, civic-project,
  civic-organelle, civic-tools.
- **What failed?** Two process failures, both
  disclosed rather than smoothed. (1) The combined
  clippy+test invocation described under Proof — a
  shared-tree artifact, resolved by sequential
  standalone gates. (2) The shared-index race took its
  documented cut (see the process note): this lane's
  commit became follow-up 14's, and the release binary
  for the re-measurement was built from the shared
  worktree in the same window (11:05–11:08) that held
  follow-up 14's then-uncommitted mesh handlers and
  follow-up 11's skin wiring alongside this lane's
  changes. The measured routes' handlers are this
  lane's code in the shape `9793e5f` committed; the
  sibling surfaces add routes without touching the
  command/receipt paths measured, but the binary was
  not built from a clean checkout and the journal
  says so rather than implying otherwise.
- **What did the tests prove?** That the verdicts,
  ordering, and chain semantics survived the lock
  getting shorter: 168/168 workspace tests, the
  hostile suites unchanged and green, the new race
  test's prefix-coherence and exact accounting, and
  the harness's chain-accounting identity at all ten
  (level, run) pairs under 13,857 real requests.
- **What remains Unknown / unbuilt?** (a) The
  export's own latency at matched chain length on a
  quiet, uncapped box — UNKNOWN (see finding 3).
  (b) Export pagination/streaming — still a design
  decision, still unbuilt, now the export's only
  remaining lever besides the snapshot clone.
  (c) Follow-up 8's other unknowns stand untouched:
  >16 clients, 10,000+-receipt chains under load,
  multi-tenant load. (d) A binding revoked by
  *redeploying without it* takes effect at restart,
  as all deployment configuration does; there is no
  in-process revocation surface and none was added —
  a deployment that needs one needs it designed, not
  implied by a cache.

## §16 row — follow-up 12

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §3/§5 | Host lock scope: receipts-export serialisation and per-request principal resolution inside the kernel Mutex (no source analogue — the source's platform owned its concurrency) | (source: hosted platform; the local facts are civic-host's handlers) | Rendering a response and re-proving identity from configuration are free because infrastructure absorbs them | Snapshot-under-lock / serialise-outside; resolve-configuration-once-at-startup (sound where the configuration's only writer is the adapter's own provisioning) | kernel read questions (`export_receipts`), host startup validation (F-02 refusal shape), follow-up 4's gather-under-lock/mint-outside pattern — all pre-existing | no new adapter — the §5 adapter's resolution step moved from per-request store read to startup state inside the same adapter | no — zero core lines | ~120 (host) | 1 (race test: prefix-coherent exports, exact chain accounting, denial verdicts under concurrency) | none of F-01…F-10 removed; one measured surface reduced: unauthenticated traffic no longer adds a store read to, and queues behind less of, the deployment's critical section (follow-up 8's priced DoS surface, shrunk, not eliminated — the receipted denial still executes under the lock, by design) | fixed + re-measured (plateau ~143 → ~155–175 req/s at 8–16 clients on this capped box; overall p50 at 16 clients 64 → 35–47 ms; bad-credential p50 at 8 clients ÷2.3; export's own p50 NOT improved — serialisation moved off everyone's path but the exporter's, stated with confounds) | f12-001 |

reuse_percentage: UNKNOWN (not honestly computable;
the lane's fact is that the fix cost zero new mechanism
— it re-scoped the host's own lock around the kernel's
existing reads and the adapter's existing startup
proof).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: `9793e5f` (carrying commit — follow-up
14's, with this lane's code byte-identical inside it;
see the process note), this journal's commit.

## Process note — the sweep, third documented cut

This lane's code was committed by follow-up 14.
Their commit `9793e5f` ("civic serve is mesh-aware")
carries, in its own message's words, a "DISCLOSED
SWEEP (f9-004/f5-001 pattern)": follow-up 12's
then-uncommitted lock-time work in
`crates/civic-host/src/lib.rs` and
`tests/hosted.rs`, byte-identical, because follow-up
14's handlers call `resolve_principal` in its new
shape and cannot compile against the prior HEAD
without it; attribution corrected in
followup-serve-mesh.md and receipt f14-001. This lane
verified the sweep independently before writing this
journal: HEAD's lib.rs contains the startup-resolution
and snapshot changes in the form this lane wrote them
(grep-verified), and HEAD's hosted.rs contains the
race test. No history was rewritten by anyone.

Two consequences, handled rather than hidden. First,
this lane makes no code commit of its own — f12-001
names `9793e5f` as the carrying commit. Second, the
tracked sidecar `crates/civic-host/src/lib.rs.sig`:
this lane signed the *worktree* lib.rs (which by then
also carried follow-up 11's uncommitted skin wiring),
so the refreshed sidecar would have attested bytes no
commit holds; it was restored to HEAD rather than
committed, and the wsign manifest entry stands as the
record of the signature over the worktree bytes at
sign time. The race test's sidecar
(`tests/hosted.rs.sig`, untracked, the local.rs.sig
precedent) attested the test as committed in
`9793e5f`; the worktree file has since advanced under
sibling lanes, and the sidecar was left on disk
uncommitted, as found practice allows.

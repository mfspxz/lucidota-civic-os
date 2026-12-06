# HR-2a Fix — Expected-Head Receipt Verification (2026-11-24)

Lane: CIVIC OS follow-up 1 of 3 (post-Phase 12).
Spec: `phase-12-review.md` (finding HR-2a, the experiment's
top open item); `SECURITY_TRANSFORMATION.md` header (HR-2a
named as the register's open surface). Code:
`crates/civic-core/src/receipt.rs` (`ChainHead`,
`verify_chain_against_head`,
`verify_chain_jsonl_against_head`),
`crates/civic-core/src/kernel.rs` (`Kernel::chain_head`),
`crates/civic-core/src/lib.rs` (exports),
`crates/civic-store/tests/hostile_review.rs` (the witness,
updated). Commit: `d796c6a`. Conversion receipts:
`fix-001`, `fix-002` in `../../conversion-ledger.jsonl`.
Change size: 4 files, 205 insertions, 26 deletions.

## What did we encounter?

Phase 12's hostile review left exactly one BROKEN
invariant, medium severity, deliberately unfixed at the
time: a tail-truncated receipt export passes
`verify_chain`, because that verifier checks internal
consistency from GENESIS — sequence, prev links, content
ids — and a shortened chain is internally consistent.
An auditor holding only the export could be shown a
history with its last receipts silently cut, and the
verifier would return Ok with a smaller count. The
finding named its own fix: an expected-head/count
parameter on the verifier, with callers supplying the
independent value. This lane is that design pass.

## What was built, and why it fits

The design follows the finding's shape exactly, and the
machinery already had the pieces:

1. **`ChainHead` — the expectation as a typed value.**
   `{ count: u64, head: Option<String> }`: how many
   receipts the chain must hold, and the content id of
   its last receipt. `head` is `None` iff `count == 0`
   (the empty chain's head is the GENESIS link, which
   has no content id). Constructed by `ChainHead::of`
   from a chain known in full, or `ChainHead::empty`.
   It serialises, so it can be written into a journal,
   a receipt detail, or a peer's records — the places an
   independent value has to live to be independent.
2. **The comparison is a verifier, not a flag on the old
   one.** `verify_chain` is unchanged: internal
   consistency is a real property and its callers (the
   projection's chain summary, the tenant-export check)
   ask exactly that question. Completeness is a second
   question and gets its own functions —
   `verify_chain_against_head` (slice form) and
   `verify_chain_jsonl_against_head` (the auditor's
   form, over an exported file). Each runs the internal
   verification first, then requires the length to equal
   `expected.count` and the last content id to equal
   `expected.head`. A truncated chain fails on count; a
   same-length chain with a swapped tail fails on head;
   an extended chain fails on count; an incoherent
   expectation (a head id with count 0, or a count with
   no head id) is itself an error, never a pass.
3. **The independent source is a kernel read.**
   `Kernel::chain_head()` returns the store chain's
   current `ChainHead`. It appends nothing and mutates
   nothing. Its doc-comment carries the discipline the
   type cannot enforce: the value is only as independent
   as where the caller keeps it — recorded in a journal
   or a peer's memory it convicts a shortened export;
   recomputed from the export itself it proves nothing.
   That is not a caveat invented for this fix; it is the
   finding's own statement ("detection requires comparing
   count/head against an independent source") made into
   an API contract.

No existing verifier changed signature, no caller was
rewritten, and the tenant-export path is untouched:
`verify_tenant_export` already binds an export against
the full chain supplied alongside it, which is the
comparison HR-2a found missing only for the standalone
case.

## The witness, updated

`receipt_chain_attacks_fail_verification_except_tail_truncation`
is renamed
`receipt_chain_attacks_fail_verification_including_tail_truncation`,
and its HR-2a block now asserts both halves of the truth:

- the first half stays: `verify_chain(truncated)` still
  returns Ok — consistency is not completeness, and the
  fix does not pretend the old verifier sees the cut;
- the fixed half: against `kernel.chain_head()`, the
  truncated chain fails, the truncated JSONL export
  fails, an empty export fails, a foreign head at the
  right count fails, and an incoherent expectation
  fails; the honest chain and export pass, and an empty
  chain passes against `ChainHead::empty`.

The BLOG_FACTS HR-2a claim keeps its text verbatim (the
finding was real when recorded); its test anchor now
names the successor test, and a new claim records the
resolution. Both edits are disclosed here, per §20's
no-backdating rule.

## Gates

Run by this lane on the committed tree (`d796c6a`):
`cargo fmt --check` clean; `cargo clippy --workspace
--all-targets -- -D warnings` clean; the four
pre-existing packages — civic-core, civic-store,
civic-host, civic-project — **114/114 tests pass**
(the Phase 12 baseline count, unchanged: the fix
renamed and expanded one test rather than adding one).
One workspace-level caveat, stated plainly: a sibling
lane's uncommitted `civic` CLI work (follow-up 2) is in
the tree (`crates/civic-tools/src/bin/civic.rs`,
`crates/civic-tools/tests/cli.rs`, both untracked), and
its `init_produces_a_deployment_that_serves_the_slice`
currently fails in that lane's own mid-build state
("credential exists", cli.rs:84). It reproduces with
only `-p civic-tools --test cli` selected, touches no
file of this fix, and is that lane's to close; a
`cargo test --workspace` run therefore shows 127 passed
/ 1 failed, the 1 being the sibling's. One earlier
subset run also flaked once under the two lanes'
concurrent cargo activity in the shared target dir and
passed on re-run; recorded here rather than smoothed.

## What remains Unknown?

The verifier now answers the completeness question for
any caller who holds an independent head. What no
verifier can supply is the head's provenance: which
heads a deployment records, where, and how a mesh peer's
head is itself trusted are deployment and Phase 10
follow-up questions (the mesh re-verdict model remains
open item 2 in `phase-12-review.md`). The §38 notebook
verdict gains a postscript entry: the hostile-review
item's sole named exception is discharged — the item's
strict-form NOT PROVEN was conditioned on HR-2a being
open by decision, and that condition no longer holds.
No other §38 item changes.

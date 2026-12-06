# Follow-up — §35 Report Refresh + Notebook Reconciliation (2026-11-24)

Lane: post-Phase-12 follow-up 13 (§35 generator refresh —
the generated status was last regenerated at follow-up
1's close, HEAD `5ba28dc`, 174 receipts, 15 proven-
resolved / 0 unresolved / 5 unknown / 2 disproven).
Spec: `../../MISSION.md` §35 (the generator is the
measurement, the journal is the interpretation), §38
(article facts resolve to evidence).
Read first: phase-12-review.md (§35 + §38), hr2a-fix.md
(the anchor-repair pattern this lane follows),
followup-cli.md, followup-organelle-binding.md,
followup-host-organelle-wiring.md, followup-tenant-
lifecycle.md, followup-relationships.md,
followup-hosted-load.md, followup-mesh-pair.md,
followup-skin.md.
Code: `crates/civic-tools/src/bin/conversion-report.rs`
(one-line crate-walk extension, below). Facts:
`docs/conversion-journal/BLOG_FACTS.jsonl`. Generated:
`CONVERSION_STATUS.md` + `CONVERSION_METRICS.json` in
this directory. Conversion receipts: `f13-001`…`f13-004`
in `../../conversion-ledger.jsonl`.
§16 row: §35 | generator refreshed on the follow-up
estate | 24 proven-resolved / 0 unresolved / 5 unknown /
2 disproven | receipts f13-001…f13-004.

## What the refresh found, claim by claim

BLOG_FACTS went 22 → 31 claims. Every change:

**Added — PROVEN (this lane, for follow-ups whose own
journals added no claim):**

1. **§27 civic CLI** (follow-up 2). Anchors:
   `init_produces_a_deployment_that_serves_the_slice`,
   `invite_creates_exactly_one_binding_and_receipts_it`,
   `reinit_refuses_and_changes_nothing` (crates/
   civic-tools/tests/cli.rs), receipt `f2-001`,
   commit `ef3bf2c`.
2. **Organelle typed binding** (follow-up 3). Anchors:
   `invoke_executes_and_the_host_chain_verifies`,
   `expired_capability_never_mints_and_never_calls`,
   `minted_grant_is_single_use_and_audience_confined`
   (crates/civic-organelle/tests/binding.rs), receipt
   `fu3-001`, commit `5ba28dc`.
3. **Host ↔ binding wiring** (follow-up 4). Anchors:
   `hosted_tool_call_executes_and_is_receipted_end_to_end`,
   `expired_capability_is_a_typed_denial_and_never_calls`,
   `misdeclared_binding_refuses_startup` (crates/
   civic-host/tests/tools.rs), receipt `fu4-001`,
   commit `0a019a8`. This also discharges the notebook's
   follow-up-3 remainder ("the composition point is not
   wired") — follow-up 4 wired it; the notebook entry
   below records the closure against that text.
4. **Hosted-load measurement** (follow-up 8). Anchors:
   commit `9535db1`, receipt `f8-001`,
   file `followup-hosted-load.md`. The claim carries
   the measured plateau (~143 req/s at 4 clients, zero
   errors in 12,559 requests) and names the lock as
   the ceiling — a measurement claim, not an adequacy
   claim (see the revision below).
5. **§27 mesh pair surface** (follow-up 9). Anchors:
   the three `mesh_pair.rs` tests, receipt `f9-001`,
   commit `459d3ec`.
6. **Tenant lifecycle / archival** (follow-up 5).
   Anchors: `archive_is_a_receipted_transition_that_
   seals_the_tenant_chain`, `there_is_no_deletion_path`,
   `archiving_one_tenant_leaves_the_other_untouched`,
   `archive_requires_the_lifecycle_capability`
   (crates/civic-store/tests/tenant_lifecycle.rs),
   receipt `f5-001`, commit `d005158`.

**Removed — this lane's own duplicates (the owner's
voice stands):**

7. My cross-tenant **relationships** claim — follow-up
   6's journals commit (`b7a1e0c`) added its own two
   claims for the same capability, more precise than
   mine (the peer_address surface, the directory-scope
   intersection, the not-an-oracle property) and
   anchored on `fu6-001`. Mine is deleted; theirs are
   the record.
8. My **Cute City skin** claim — follow-up 11's
   journals commit (`0503cde`) added its own claim,
   anchored on `fu11-001` plus the dependency and
   escaping tests mine lacked. Mine is deleted.

**Revised text — state unchanged (disclosed, never
backdated):**

9. The hosted-throughput **UNKNOWN** claim read:
   "Hosted throughput under concurrent load is adequate
   for a real community deployment; the host serialises
   requests through one kernel and load was never
   measured." Follow-up 8 falsified the last clause.
   It now reads: "…adequate for a real community
   deployment; load has since been measured through
   the shipped path (plateau ~143 requests/s at 4
   clients, zero errors in 12,559 requests), and
   whether that is adequate for a real community
   remains a judgement the measurement does not make."
   State stays UNKNOWN — adequacy was never the
   measurement's to give. This is the one claim-text
   edit in the pass; the HR-2a pattern (verbatim text
   + successor claim) governs where the text remains
   true, and here it did not.

**Generator change (one line, disclosed):**

10. `conversion-report.rs`'s crate walk named the five
    Phase-12 crates. `civic-organelle` (committed
    `5ba28dc`) and `civic-skin` (committed `bb040aa`)
    were silently uncounted. The walk now lists seven
    crates; metrics moved accordingly (21,384 src LOC
    / 18,961 test LOC / 171 test functions, static
    count). No other generator logic touched.

**Not reconciled — named, with the trigger:**

- The **re-verdict UNKNOWN** and the **terminal-
  rejection DISPROVEN** claim: follow-up 7's code sits
  staged-but-uncommitted in the shared index as this
  journal is written (civic-core/store.rs, civic-store
  lib + mesh tests). Its claims reconcile in the next
  refresh, after its commits land. The DISPROVEN claim
  stands verbatim regardless: follow-up 7 adds a
  mechanism beside Phase 10's verdict; it does not
  rewrite it.
- **Follow-up 10** (invite crash-window repair) and
  **follow-up 12** (lock-time reduction): in flight,
  no claims, nothing pre-written for them.
- The §38 verdict's remaining UNKNOWNs are unchanged:
  10,000-tenant scale, the cron-secret question, the
  conversion ratio, throughput adequacy (revised
  above), the re-verdict model (pending above).

**Attribution disclosure (the standing pattern, again):**
this lane's BLOG_FACTS edits and receipts `f13-001`/
`f13-002` were committed by sibling lanes' docs commits
— the facts and receipts rode follow-up 11's journals
commit `0503cde` and follow-up 6's `b7a1e0c` via
whole-file staging, the same sweep `f9-004` recorded.
Content verified byte-identical against what this lane
wrote. This lane's remaining files are committed by
pathspec below, so nothing of the siblings' staged
work (follow-up 7's index entries) rides with them.

## Verification (run by this lane)

Tree state, stated plainly: the committed tree at HEAD
does **not** compile standalone — `b1ca199` swept
follow-up 6's staged files without its `lib.rs` module
wiring and kernel handlers (E0432 `crate::relationships`,
E0004 non-exhaustive matches, reproduced in a clean
worktree at `bb040aa`). A clean-export gate run was
therefore impossible; gates ran on the shared tree,
where the siblings' on-disk files complete the picture
— the FU4/FU8 disclosure shape. At generation time:
HEAD `313ef39`, plus uncommitted sibling work (FU7
staged; FU10/FU12 unstaged) whose test files the
generator's static walk counts, as the tool is written
to count them.

- `cargo fmt --check`: diffs only in a sibling's
  in-flight `crates/civic-tools/tests/serve_mesh.rs`;
  this lane's edited file is rustfmt-clean.
- `cargo clippy --workspace --all-targets -- -D
  warnings`: clean.
- `cargo test --workspace`: **170/170**, two runs,
  zero failures (the count includes sibling suites on
  disk; FU9's close was 161, FU11's skin added 3, the
  rest is FU5/7/10/12 work present in the tree).
- Generator: **24 proven-resolved / 0 unresolved /
  5 unknown / 2 disproven**; 198 ledger receipts;
  no PROVEN claim carries an unresolved anchor. The
  generated status counts 198 of the ledger's lines;
  receipts `f13-003`/`f13-004` postdate the run by
  construction and are the two it cannot count.

## Remainders

- Next refresh triggers: follow-up 7's commits
  (re-verdict claims), follow-ups 10 and 12 landing,
  and any lane that adds a crate (the walk is a list;
  a new crate is invisible until it is added — this
  pass is the proof).
- The committed-tree compile break (FU6's split
  landing) is the siblings' to close when FU6's
  remaining files commit; it is recorded here because
  it decided this lane's verification shape.

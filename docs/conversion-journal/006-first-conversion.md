# 006 — First Conversion: the §33 Slice, Completed (Phase 2, 2026-11-24)

Lane: Phase 2 (Project / WorkOrder / Assignment / Receipts).
Spec: `../../MISSION.md` §§13, 14, 16, 32 (Phase 2), 33, 34.
Code: `crates/civic-core/src/{domain,command,kernel,receipt,store}.rs`,
`crates/civic-store/src/lib.rs`. Phase 1 built the slice's spine
(journals 004, 007, 008); this phase completes the model the
slice runs on and hardens its receipts.

## The first full conversion story: a shift becomes a work order

The §33 workflow is the experiment's first end-to-end conversion,
so it is told whole here, concept by concept.

**Source concept.** In ManyHands, the unit of organised work is
the *shift*: a role or crew owes hours of a shift kind (autopsy
row 17), a member signs up and the signup is a capacity hold
(row 21), a lead is an offer made at signup time (row 22), and
claiming a role is itself reviewed (row 11). Statuses live on
rows — the member row carries `pending / approved / rejected /
cancelled` (row 7) — and pausing a member releases every
commitment they hold (row 8).

**Semantic decomposition.** None of that is festival semantics.
Stripped down it is: an obligation to do work (WorkOrder), one
person holding that obligation under reviewable terms
(Assignment), a container that outlives any single gathering
(Project inside a Tenant), and a second pair of eyes at the end
(verification). The camp, the shift kinds, the lead flag: tenant
vocabulary and configuration, not kernel concepts.

**Existing organelle.** Worker contracts (005: FITS) own the
shape of the obligation lifecycle; kernel authorization (FITS)
owns the pipeline it runs through; the receipt chain's shape is
the fabric host's (005 §11). No new framework was built for any
of the three.

**Adapter required?** No. **New generic primitive required?**
For the slice itself, no — §13 had already named Project,
WorkOrder, Assignment. Phase 2's Dependency and Milestone are
the exceptions, recorded below as genuinely new primitives.

**Implementation (Phase 1).** Eleven typed commands, one
pipeline, expected-revision commits, a hash-chained receipt per
step. **Tests.** The workflow runs *unchanged* under three
tenant configurations and produces §34's chain event-for-event,
cryptographically verified (`proving_slice_*`, 5 tests).

**Result.** The conversion claim this slice supports is narrow
and proven: the source's shift machinery is Civic's work model
with the domain nouns removed, and nothing in the pipeline
knows which tenant — or which noun — it is serving.

## What Phase 2 added, and why

Phase 1's slice was deliberately the happy path. Phase 2
completes the model around it:

**The full assignment lifecycle.** Offered → Accepted →
Completed → Verified, with the two exits the source's status
rows knew about: **Declined** (the assignee's own act, reason
required) and **Rejected** (the verifier's act on completed
work, reason required). Design decisions, recorded:

- *Verification is one act.* §34's chain has exactly one
  verification event, `WorkOrderVerified`. So verifying a work
  order transitions its completing assignment to Verified in
  the same transaction, under the same receipt. There is no
  separate assignment-verification command and no second
  receipt: the chain, written before the code, decided the
  lifecycle's shape.
- *Decline and rejection reopen the work.* A declined offer or
  a rejected completion returns the work order to Open; the
  declined/rejected assignment is terminal and can never
  complete retroactively. This is the source's own release
  semantics (row 8: pausing releases commitments) applied to
  the assignment instead of the member.
- *Reasons are schema, not comments.* A decline or reject
  command with an empty reason fails validation. "No" alone is
  not evidence in an inspectable chain.

**Dependency.** A typed edge between work orders in one
tenant. The creator declares `Blocks` or `BlockedBy`; the
kernel normalises both spellings to one stored `(blocker,
blocked)` pair (the declared spelling is kept as provenance),
so a duplicate declared the other way around is still a
duplicate. Three structural rules: no self-dependency, no
duplicate edges, and **no cycles** — a cycle is a set of work
orders none of which can ever complete, so the kernel refuses
to construct one (reachability walk at insert; the graph is
acyclic by construction). Semantics: a work order cannot
*complete* while any blocker is neither Completed nor
Verified. The gate sits on completion, not on assignment or
acceptance — a deliberate choice: in the source's world a
signup is a hold, work may be organised ahead of its
prerequisites, but the claim "this is done" is what an
incomplete blocker falsifies. Whether tenants should be able
to demand start-gating is an open policy question, named in
the notebook, not decided by fiat here.

**Milestone.** A named marker on a Project with one transition
(Open → Achieved) by command. Two non-decisions, also
deliberate: achieving a milestone is *not* derived from
work-order states (nothing in the core silently promotes a
marker), and milestones are not yet linked to work orders —
§13 names Milestone as a Project primitive; the linkage is a
later phase's design question, not an omission smuggled past.

**Receipt hardening.** Three additions, no new cryptography —
the chain was already self-describing; what was missing was
interface:

- `verify_chain_jsonl` — standalone verification over
  serialised receipts (one JSON per line). No store, no kernel:
  the verifier an auditor runs against an exported file.
- Tamper detection, proven by test: flipping one byte of a
  stored receipt's content — in memory, in raw exported text,
  and in receipts extracted from a real append-log file —
  fails verification with a content-id mismatch; a broken prev
  link fails distinctly.
- `Kernel::export_receipts(tenant)` + `verify_tenant_export` —
  a tenant's receipts are the subsequence of the one global
  chain with that tenant; an export verifies against the full
  chain (which is verified first), in order, receipt-for-
  receipt identical at its sequence positions.

**Concurrency proof.** ST-06 was proven in Phase 1 against
sequential stale writes. Phase 2 attacks its remaining
surface: two principals on two threads, barrier-released,
racing the *same* expected revision through the full pipeline
(`racing_writers_exactly_one_wins`). Exactly one executes; the
loser receives `Conflict{expected: 2, actual: 3}` — the
winner's revision, named. The membership advances exactly
once and the chain verifies. A second race
(`racing_assignments_create_exactly_one`) shows the creation
form: two offers of one open work order produce exactly one
assignment; the loser is denied by the state the winner
created. Honest boundary: the kernel is single-writer by
construction (`execute` takes `&mut self`), so the race is
"two principals, one kernel," serialised at the transaction
boundary — that serialisation *is* the §9 store contract. A
multi-kernel race is Phase 10's mesh problem and is not
claimed here.

## §16 mapping rows — features touched in Phase 2

`source_LOC` remains UNKNOWN for every row (the source tree is
unreachable; the autopsy forbids estimating). Phase 2 totals:
**1,003 new production lines** (civic-core +802, civic-store
+201 over Phase 1's counts) and **1,446 new test lines**;
12 new tests (25 total, all passing). `reuse_percentage` stays
UNKNOWN where no honest measurement exists.

| source_feature (002 row) | source_domain_assumption | generic_semantic_primitive | existing_organelle (005 verdict) | adapter_required | new_core_code_required | security_faults_removed | result | receipt |
|---|---|---|---|---|---|---|---|---|
| Shift signup + participation lead (21, 22), status gate (7), suspension release (8) | a hold is a row; statuses live on the person row; pausing releases commitments | Assignment full lifecycle: Offered/Accepted/Declined/Completed/Verified/Rejected, reasons as schema | worker contracts (FITS) | no | yes — domain.rs states, kernel decline/reject arms | — (ST-06 surface extended, see below) | converted, test-proven | p2-001, p2-002 |
| Role claim + per-role approval (11) | claiming a role is itself reviewed | Verification/rejection as a separate capability over completed work (ReviewDecision shape, on Assignment) | worker contracts (FITS) + kernel authorization (FITS) | no | shared with row above | — | converted, test-proven | p2-001, p2-002 |
| Shift obligation ordering (17, 20) — *no direct source counterpart for explicit dependencies* | work kinds imply an order (Setup before Teardown) but no edge is ever stored | Dependency (typed, normalised, acyclic; gates completion) | — (no owner; new domain primitive) | no | yes — domain.rs, kernel arms, both stores | — | new generic primitive, test-proven | p2-001, p2-002 |
| *(none in 002)* — §13 names Milestone; the source has no milestone concept | — | Milestone on Project (Open → Achieved, by command only) | — (no owner; new domain primitive) | no | yes — shared | — | new generic primitive, test-proven | p2-001, p2-002 |
| The receipt chain (§34) | — (Civic-side from Phase 1) | Standalone chain verification, tamper detection, per-tenant export verification | ledger / receipts (FITS — chain shape is the fabric host's, 005 §11) | no | yes — receipt.rs verifiers, kernel export | — | hardened, test-proven | p2-003 |
| Shared-state writes under concurrency (ST-06's remaining surface) | whole-blob upsert; last write wins | Expected-revision commits raced by two principals: exactly one winner, typed Conflict for the loser | kernel authorization + storage transaction contract (FITS) | no | no new production code — proof only | ST-06 evidence extended from sequential to concurrent writers (state stays PROVEN) | proven by named tests | p2-004 |

## §18 questions, answered for this entry

- **What did we encounter?** A receipt chain (§34) written
  before the lifecycle it receipts — and the chain turned out
  to be a design constraint, not a reporting format: it has
  one verification event, so the model has one verification
  act.
- **What assumption did the source make?** That statuses are
  properties of rows and review is an admin flag. Here every
  status is a state reached by a typed command under a scoped
  capability, and decline/reject carry their reasons as schema.
- **Why is it domain-specific?** The source's version is,
  because "shift," "lead," and "camp" are baked into its rows.
  The lifecycle is not: nothing in Declined or Rejected knows
  what a shift is.
- **What is the generic primitive?** Per row, above.
- **Did an organelle already exist?** For the lifecycle and the
  receipts, yes (worker contracts, the host receipt shape).
  For Dependency and Milestone, no — the phase's two genuinely
  new primitives, and the experiment should count them as such.
- **What code was actually necessary?** 1,003 production lines,
  1,446 test lines, 12 new tests.
- **What failed?** Nothing in the gate runs — the full suite
  passed on its first complete run. One near-miss while writing
  the tests: the redo-after-rejection flow initially reused
  fresh-order revision numbers, caught by hand-counting the
  work order's revisions before the test ever ran. The count
  was checkable at all only because every transition carries
  its expected revision explicitly.
- **What did the tests prove?** The lifecycle's exits release
  and reopen work correctly; dependencies gate, refuse cycles,
  and respect tenant boundaries; milestones are one-way;
  receipts verify standalone and detect a flipped byte;
  concurrent writers produce exactly one winner.
- **What remains Unknown?** source LOC (all rows); reuse
  percentage; whether dependency gating belongs on acceptance
  as well as completion (policy question, open); milestone ↔
  work-order linkage (undesigned); multi-kernel concurrency
  (Phase 10).

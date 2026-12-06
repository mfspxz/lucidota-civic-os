# Phase 4 — Resources / Offers / Needs / Inventory (2026-11-24)

Lane: Phase 4 (Resources, Offers, Needs, Inventory).
Spec: `../../MISSION.md` §§13, 14, 32 (Phase 4), §16's worked
example (autopsy rows 31–34 + R2 in `002-domain-autopsy.md`).
Code: `crates/civic-core/src/{resources,id,command,kernel,receipt,store,verdict}.rs`,
`crates/civic-store/src/lib.rs`, tests in
`crates/civic-store/tests/resources.rs`.
Commits: `46ca325` (core types), `7f080b6` (commands + store
traits), `410be71` (kernel), `958f140` (stores), `a51b8a1`
(fmt pass), `6d9aec6` (tests), `542c0a2` (test tightening).
Conversion receipts: `p4-001`…`p4-005` in
`../../conversion-ledger.jsonl`.

## What was built

Five types — `Resource`, `ResourceNeed`, `ResourceOffer`,
`ResourceCommitment`, `InventoryObservation`, tenant +
revision on every one — and seven typed commands through the
SAME pipeline as Phases 1–3: `RegisterResource`, `PostNeed`,
`PostOffer`, `AcceptOffer`, `FulfilCommitment`,
`CancelCommitment`, `RecordObservation`. No second mutation
path; no new framework. Both store adapters gained the five
entity kinds (memory + append-log `put_*` ops with replay),
and the receipt chain gained seven events
(`ResourceRegistered`, `NeedPosted`, `OfferPosted`,
`OfferAccepted`, `CommitmentFulfilled`,
`CommitmentCancelled`, `ObservationRecorded`).

The semantics that matter:

- A **need** is a quantity wanted for a resource, posted by a
  person. It has **no stored lifecycle state**: whether it is
  covered is derived at read time by the pure helpers
  `committed_quantity` / `fulfilled_quantity` over the
  commitment record (the Phase 2 Milestone rule — the core
  never stores a derived fact).
- An **offer** is a quantity a person will provide, open or
  targeted at one need. Its `claimed` field is the
  atomic-claim counter — `seats_taken`'s shape, a second time:
  writable only inside the accept and cancel transactions,
  never a board total and never settable by a client.
- `AcceptOffer` **creates the commitment and claims the
  quantity in one transaction**. The command carries no
  expected revision and no capacity observation — observation
  and act are the same command (Phase 3 discipline). The
  claim commits *before* the commitment record: a mid-claim
  failure leaks claimed quantity, never over-commits.
  Over-claim is refused whole by the dedicated typed denial
  `DenyReason::QuantityExhausted { entity, remaining }` — a
  fact about committed state, never a partial claim.
- The commitment binds the **offerer** (`offered_by`): the
  accepter is the counterparty whose act creates it, and
  fulfil/cancel subject-check against the bound person.
  A targeted offer cannot be redirected at acceptance; an
  offer and its need must name the same resource, checked at
  posting and again at acceptance.
- `CancelCommitment` records the cancellation *before*
  freeing the claim (a failure leaks quantity, never
  double-frees); double-cancel is a state denial, so quantity
  can never be released twice. Fulfilment consumes the claim;
  it does not release it.
- An **observation** is immutable evidence (revision stays 1,
  ids single-use): a count of what was actually seen, taken by
  a person at the command's time. Zero is a valid count.
  Recording one mutates no need, offer, or commitment —
  counts are records, not totals.

## The structural kill: F-06 / ST-06

The source's kitchen board was ONE JSON value in a single
`page_content` row (`catering_kitchen_state`); every save
overwrote the whole board, and its totals were whatever the
last writer left (autopsy F-06; ST-06). ST-06 was already
PROVEN in the abstract — Phase 1 sequentially, Phase 2
concurrently, on membership roles. Phase 4 proves it in
F-06's own subject matter, because a resources system is
where the board would have lived:

- There is no board. No type in the core holds the resource
  board; no command writes one. Needs, offers, commitments,
  and observations are separate revisioned entities; totals
  are derived from the commitment record at read time.
- `concurrent_editors_cannot_overwrite`: two editors race
  opposite transitions (fulfil vs cancel) on the same
  commitment from the same revision, barrier-released through
  the full pipeline. Exactly one lands; the loser receives
  `DenyReason::InvalidState` naming the state the winner
  left; the final (commitment state, offer `claimed`) pair is
  one of the two consistent outcomes — Fulfilled with the
  claim intact, or Cancelled with the claim released exactly
  once. A stale writer arriving afterwards is refused and the
  winner's state survives byte-for-byte.
- `double_claim_never_overcommits` (this phase's named
  double-claim proof): two stewards race to accept all 5 of
  one offer — exactly one commitment is created, `claimed`
  ends at exactly 5, the loser receives
  `QuantityExhausted { remaining: 0 }`, and the chain shows
  exactly one `OfferAccepted`. Sequentially, partial claims
  behave the same way: 3 of 5 lands, the next 3 is refused
  with the true remainder (2) and no partial claim applied,
  the final 2 lands exactly.

`SECURITY_TRANSFORMATION.md` gains a PHASE 4 EVIDENCE block
under ST-06; **the state stays PROVEN** — Phase 4 extends the
evidence into the resource domain, it does not promote a
state that was not already earned.

## §18 questions

- **What did we encounter?** The source's resource machinery
  (autopsy rows 31–34): gear lists for the camp, a
  `quantity_needed` target on each item, offers as the same
  row with the target removed, and claims whose totals were
  "always derived, never stored" — plus the retired kitchen
  board (R2), whose whole state was one overwritten JSON row.
- **What assumption did the source make?** That a need, an
  offer, and a claim are one row in three moods, and that
  shared state is a document a client saves. The row's mood
  was a NULL; the board's concurrency semantics were
  last-write-wins because a whole-value upsert can have no
  other.
- **Why is it domain-specific?** The nouns are (gear, kitchen,
  camp); the mechanics are not. "We need 10 tents", "I can
  bring 6", "6 are now spoken for", "I counted 9 in the shed"
  are four different acts with four different authorities,
  and collapsing them into one row is what made the totals
  somebody's opinion.
- **What is the generic primitive?** Resource + ResourceNeed +
  ResourceOffer + ResourceCommitment + InventoryObservation
  (§13 already named the shape; journal 002 rows 31–34 had
  the decomposition). No new primitive was required.
- **Did an organelle already exist?** Yes — the Phase 1
  kernel pipeline, receipt chain, and both store adapters
  absorbed the whole phase, exactly as in Phase 3. The only
  genuinely new machinery is the in-transaction quantity
  claim, which is Phase 3's seat claim with a quantity in
  place of a seat. Organelle leverage is recorded
  qualitatively, not as an invented percentage.
- **What code was actually necessary?** 1,480 new src lines
  (git insertions, Phase 3 HEAD → Phase 4 src commits; core
  1,066, store adapters 414) + 1,053 test lines. Per file:
  `resources.rs` 214, `kernel.rs` +490, `civic-store/lib.rs`
  +414, `command.rs` +189, `store.rs` +132, `receipt.rs` +20,
  `lib.rs` +9, `verdict.rs` +7, `id.rs` +5.
- **What failed?** One defect, mine, recorded plainly: the
  first version of `double_claim_never_overcommits` spawned
  the first racer and joined it before spawning the second —
  the first racer waits at the two-party barrier forever, so
  the test deadlocked and the run had to be killed. The
  kernel was never implicated; the fix binds both handles
  before joining (Phase 3's shape), and the test then passed
  in milliseconds. The same session also tightened
  `concurrent_editors_cannot_overwrite` to assert the exact
  refusal the serialized pipeline deterministically produces
  (`InvalidState` naming the winner's state), rather than
  accepting either typed refusal.
- **What did the tests prove?** 8 new tests, 43/43 workspace
  green (35 baseline + 8), `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings`
  clean, all run by this lane: the end-to-end workflow
  (register → need 10 → targeted offer 6 → accept → open
  offer 8 → accept 4 against the need → derived coverage
  reaches 10 → fulfil both → observations; receipt sequence +
  chain verified at every stage); the double-claim race and
  its sequential partial-claim form; the concurrent-editor
  overwrite proof (ST-06, resource domain); cancel releasing
  the claim exactly once (double-cancel denied, cancel after
  fulfil denied, another person's commitment not yours to
  cancel); targeting discipline (redirected accept refused,
  cross-resource accept refused, mismatched target refused at
  posting, zero quantities SchemaInvalid); cross-tenant
  accept/post-need as BoundaryViolation and capability-less /
  forged-subject posting as MissingCapability; observations
  as records (zero counts, nothing else moves, ids
  single-use); append-log replay reproducing the store digest
  with claim and fulfilment intact.
- **What remains Unknown?** (a) Need and offer *closure* is
  undesigned: there is no WithdrawNeed / WithdrawOffer /
  ExpireOffer command, deliberately — a need whose event has
  passed, or an offer its maker retracts before acceptance,
  are lifecycle semantics no tenant has yet forced, and
  inventing them now would be policy wearing a type's
  clothes. Named, not decided. (b) Partial fulfilment: a
  commitment is fulfilled whole or not at all this phase;
  delivering 4 of 6 has no representation except cancel +
  re-accept, which loses the history. Named, not decided.
  (c) Multi-kernel races on shared storage remain Phase 10's
  question, as in Phases 2–3 — every race proof here
  serialises through one kernel. (d) Whether observations
  should be correctable by a superseding observation (an
  evidence chain) rather than single immutable records —
  the current shape is the conservative one; a tenant burned
  by a miscount would force the question.

## §16 mapping rows — Phase 4 features

source_LOC is UNKNOWN for every row (the source repo is dark;
Phase 0 census). target_reused_LOC is not honestly separable
per row — the rows share the Phase 1–3 pipeline, receipt
chain, and store plumbing, which the phase reused wholesale;
target_new_LOC per row counts that row's primary artifacts
(types + command + kernel arm, approximate, marked ~), with
the shared store-trait / adapter lines (546) counted once in
the phase total (1,480 src lines), not per row.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 31 | Resource lists | `resource_lists` (051, 052, 070); `lib/resources.ts` | A named board of gear for the camp; stewardship by group/role is display-only | Resource (collection membership is Entity grouping; stewardship stays a Relationship/capability fact, enforced by the pipeline, not display) | kernel pipeline + receipt chain (Phases 1–3) | no | yes (type + command) | ~120 | resources_workflow_end_to_end, resources_respect_boundary_and_capability | — | converted | p4-001 |
| 32 | Resource need | `resources.quantity_needed` (051) | A need is an item with a target quantity | ResourceNeed; coverage derived, never stored | kernel pipeline | no | yes | ~170 | resources_workflow_end_to_end, accept_offer_validates_need_targeting | — | converted | p4-001 |
| 33 | Open resource offer | `resources.offered_by`, NULL target (053) | A member listing unlisted gear is the same row with the target removed | ResourceOffer (open or targeted; target validated against the resource at posting and at acceptance) | kernel pipeline | no | yes | ~200 | resources_workflow_end_to_end, accept_offer_validates_need_targeting | — | converted | p4-002 |
| 34 | Resource claim | `resource_claims` (051) | "I'll bring N" — the claim *is* the confirmation; totals always derived, never stored | ResourceCommitment (atomic claim inside the accept transaction) + InventoryObservation (counts as evidence records; totals derived from commitments) | kernel authorization + storage transaction contract (§9); Phase 3's in-transaction claim shape | no | yes (claim, fulfil, cancel, observation) | ~330 | double_claim_never_overcommits, concurrent_editors_cannot_overwrite, cancel_releases_the_claim_exactly_once, observations_are_records_not_totals, resources_survive_append_log_replay | F-06 (ST-06 evidence extended into the resource domain; state already PROVEN) | converted | p4-003 |
| R2 | Kitchen board | `page_content` keys `catering_kitchen_state*` — retired 2026-08-26, rows deleted | Already extracted by the source into the sibling "All Hands" repo; not present in this source to convert | Its generic content is rows 31–34; the board-as-document shape is what F-06 names and this phase structurally removes | kernel pipeline | no | no (shared with rows 31–34) | 0 (shared) | concurrent_editors_cannot_overwrite (the board's replacement under concurrency) | F-06 (ST-06) | converted (as rows 31–34; not double-counted) | p4-004 |

reuse_percentage: UNKNOWN per row (not honestly computable;
the phase-level fact is that all seven commands run on the
unmodified Phase 1 pipeline and both pre-existing store
adapters). time_started / time_completed: 2026-11-24, this
lane's session (see ledger receipt timestamps). commit_sha:
`46ca325`, `7f080b6`, `410be71`, `958f140`, `a51b8a1`,
`6d9aec6`, `542c0a2`.

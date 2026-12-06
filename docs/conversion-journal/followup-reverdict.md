# Follow-up 7 — the mesh re-verdict model (2026-11-24)

Lane: CIVIC OS follow-up 7 of the post-Phase 12 open
items. Spec: `phase-12-review.md` open item (2) ("mesh
re-verdict model for terminal rejections (Phase 10's named
cost)"); `phase-10-mesh.md` ("What remains Unknown?" (a));
`hr2a-fix.md` (the expected-head machinery this lane's
test uses). Code: `crates/civic-core/src/mesh.rs`
(`ReVerdict`, `ReVerdictRecord`, `ReVerdictId`,
`EffectiveVerdict`, `ReVerdictError`),
`crates/civic-core/src/receipt.rs`
(`ReceiptEvent::ReVerdictRecorded`),
`crates/civic-core/src/store.rs` (`ReVerdictStore`, added
to `Repository`), `crates/civic-core/src/kernel.rs`
(`Kernel::record_reverdict`, `Kernel::reverdict_for`,
`Kernel::effective_verdict`), `crates/civic-store/src/lib.rs`
(both adapters + the `put_reverdict` log op + digest
coverage). Tests: `crates/civic-store/tests/mesh.rs`
(+2). Conversion receipts: `f7-001`…`f7-003` in
`../../conversion-ledger.jsonl` (appended by the
completion lane — see the addendum at the end).

## What was encountered

Phase 10 made two design choices that meet here. First,
the applied-op registry records the *first* verdict on a
remote operation and never revises it — `record_applied`
refuses a second entry, because a registry that can be
rewritten cannot answer replays honestly. Second, a
divergent operation is preserved as a conflict and settled
by an explicit `ResolveConflict` command. What neither
choice provides is a record of the *settlement's outcome
for the operations themselves*: after a conflict resolves,
the registry still says `Conflicted` about an operation
that has since landed (Remote) or been superseded
(Local) — and the local claim a resolution displaced has
no verdict record anywhere. Its compensation (an ordinary
`CancelReservation`, in the capacity case) is on the
chain, but nothing names it *as* the compensation for
that claim. A reader of the merged history could not
answer the merge's own question — which executed commands
stand, and which were compensated, by what — without
reconstructing it from three records and an inference.

## The model

A **re-verdict** is an append-only, revisioned record
(`ReVerdictRecord`) stating the post-merge disposition of
one executed command, identified by its op id, on the
basis of one resolved conflict:

- **`Stands`** — the command's effect is part of this
  node's merged state.
- **`CompensatedBy { command, by_op_id }`** — the
  command's effect was deliberately undone by the named
  compensating command: an ordinary command, carried
  verbatim, identified by its op id in this node's op
  log.
- **`Superseded`** — §12's existing name: the remote
  operation lost to the local version at resolution. It
  never executed here, so there is nothing to compensate.

The rules are the honesty analysis the notebook asked
for, kept small:

1. **The registry is never rewritten.** The first verdict
   stands as history. The *effective* verdict
   (`Kernel::effective_verdict`) is a fold — the latest
   re-verdict where one exists, the registry verdict
   where none does — so "the registry answers replays"
   stays a simple sentence: replays still return the
   recorded first verdict from `import_op`; the re-verdict
   is a separate record a reader folds in, not a revision
   of the answer.
2. **A re-verdict records a settlement that happened.**
   `record_reverdict` validates before any write: the
   basis conflict exists in the tenant and is *Resolved*
   (an open conflict has no settled disposition); the
   subject is a *party* to it — the conflict's preserved
   remote operation, or a local operation whose command
   disputes the conflict's entity; `Superseded` is only
   the remote party's disposition and `CompensatedBy`
   only the local party's (compensation undoes an
   execution at this node); and a `CompensatedBy` must
   name a compensating command that actually executed
   here — its op id must resolve in this node's op log
   to the very command named (`UnknownCompensatingOp` /
   `CompensatorMismatch` otherwise). The model has no way
   to record a compensation that did not occur.
3. **Appended, never an edit.** Recording a re-verdict
   commits the record (revision-checked, like conflicts)
   and appends a `ReVerdictRecorded` receipt. Nothing
   already on either chain is touched — the end-to-end
   test captures both chains' expected heads at heal and
   proves the healed chains remain prefixes of the grown
   chains, still verifying against those heads via the
   HR-2a verifier, after settlement and re-verdicts land.
4. **Node-local, like resolution itself.** A re-verdict
   is not a replicable command and does not cross the
   mesh; each node records the dispositions of the claims
   as settled at that node. In the capacity scenario the
   two nodes' records agree on who stands because both
   settle the same pair of claims — agreement is a fact
   about the settlement, not a property the record type
   enforces across nodes.

## What the tests prove

`merge_reverdicts_settle_the_capacity_overclaim` — the
Phase 10 scenario end to end, continued past where Phase
10 stopped: partition, one honourable claim per side,
heal (both over-claims preserved as conflicts), expected
heads captured; settlement composed from ordinary
machinery (at A: cancel + resolve Remote; at B: resolve
Local); one re-verdict per conflicted command per node.
Assertions: exactly one claim Stands in the merged
accounting and both nodes name the same winner (carol);
bob's claim is `CompensatedBy` alice's `CancelReservation`
at A (command verbatim + its op id) and `Superseded` at
B; the registry's first verdicts still read `Conflicted`
at both nodes; the seat has exactly one live hold at both
nodes (carol's), with bob's reservation retained as a
*Cancelled* record at A; both healed chains verify
against their captured expected heads as prefixes of the
grown chains, and the grown chains verify whole;
re-verdicts replay digest-identical over the append log
after a restart.

`reverdict_validation_refuses_unsettled_and_phantom_settlements`
— the refusal surface: unknown conflict, open conflict,
a non-party subject (a scenery op disputing a different
entity), `Superseded` claimed for the local party,
`CompensatedBy` claimed for the remote party, a phantom
compensating op id, a real op id naming the wrong
command — each refused with its typed error and no write.
The honest record then lands, and a later settlement
revises it (revision 1 → 2; the effective verdict follows
the latest).

## §18 questions

- **What did we encounter?** A gap shaped exactly like
  the one HR-2a closed: an internal-consistency property
  (the registry's verdicts) being asked a completeness
  question (what is this operation's standing *now*?).
  The answer has the same shape in both cases — a new
  record that states the later fact, checked against
  independent evidence, with the original record left
  standing.
- **What assumption did the source make?** The source has
  one database and no copies, so it has no verdicts to
  re-verdict; its nearest relative remains F-06's
  last-write-wins blob, where the later word silently
  *replaced* the earlier one. The model's whole content
  is the refusal of that shape at merge scale.
- **Why is it domain-specific?** It isn't. Op ids,
  conflicts, compensating commands and dispositions name
  no tenant concept; the Mesh Pals capacity fixture is
  the proof vehicle, not the shape.
- **What is the generic primitive?** The re-verdict
  record itself: (subject op, basis conflict, disposition,
  decider) — plus the fold that defines an effective
  verdict without revising a first one.
- **Did an organelle already exist?** The pieces were all
  in the core already: the conflict record supplied the
  basis, the op log supplied both parties' and the
  compensator's identities, the receipt chain supplied
  the append surface, and HR-2a's expected-head verifier
  supplied the test's proof that merging appends rather
  than edits. New machinery is one record type, one store
  trait, one kernel method pair and one receipt event.
- **What code was actually necessary?** Measured on the
  current tree by item spans (the code landed split
  across sibling sweep commits `d005158` and `d2526c6`,
  so no single diff counts it): mesh.rs re-verdict types
  (`ReVerdictId`, `ReVerdict`, `ReVerdictRecord`,
  `EffectiveVerdict`, `ReVerdictError`) 143 lines;
  kernel.rs `record_reverdict` + `local_op` +
  `reverdict_for` + `effective_verdict` 160; store.rs
  `ReVerdictStore` trait 19; receipt.rs
  `ReVerdictRecorded` variant ~3; civic-store/src/lib.rs
  both adapters + the `put_reverdict` log op + digest/
  state coverage ~53 — ≈378 lines of core + adapter
  code, and 407 lines of tests
  (crates/civic-store/tests/mesh.rs, the two tests
  above). Completion gates, run by the completion lane
  on a clean export (`git archive`) of HEAD `fee7db2`:
  `cargo fmt --check` clean; `cargo clippy --workspace
  --all-targets -- -D warnings` clean; `cargo test
  --workspace` 197 passed / 0 failed (54 result lines),
  both of this lane's tests green by name.
- **What failed?** One test assertion of this lane's, not
  a code defect: the first draft asserted one reservation
  record per occurrence after settlement; a cancelled
  reservation is a retained record (that retention is
  what the compensation names), so the count is two
  records, one live hold. The assertion now counts live
  holds and separately asserts bob's record stands
  Cancelled. Cross-lane: this lane built against a tree
  where three sibling follow-ups (4: host wiring; 5:
  tenant lifecycle; 6: cross-tenant relationships) were
  in flight in shared files; at one point `cargo check`
  showed two sibling mid-flight errors (an uncovered
  `Command` match in the relationships lane, a missing
  `Tenant` field from the lifecycle lane's new `status`)
  and the workspace test build still shows the lifecycle
  lane's `tenant_lifecycle.rs` referencing its not-yet-
  landed `ArchiveTenant` command. All are named here
  rather than smoothed; none touches a file region of
  this lane's, and the gates below are scoped to prove
  exactly that.
- **What remains Unknown?** The other half of Phase 12's
  item (2), stated plainly: **re-deciding a terminal
  `RejectedRemote`** — a reservation delivered before its
  role grant is still rejected forever, even after the
  grant lands. This lane does *not* build that: a
  re-verdict here settles a conflicted command, and a
  rejected operation has no conflict to settle against.
  The re-verdict record is the vehicle such a model
  would ride on (a receipted later word that leaves the
  first verdict standing), but the re-execution itself —
  and its honesty analysis, since the registry would no
  longer be the only word on replays of that op — remains
  undesigned, and the BLOG_FACTS claim about terminal
  rejections stays UNKNOWN. Also open, as before:
  re-verdicts do not propagate (a node's settlement
  accounting is its own; a third node learns dispositions
  only by settling its own conflicts), and there is still
  no mesh transport to carry any of this (§25's unbuilt
  projection).

## §16 row — follow-up 7

| # | source_feature | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|
| F7 | (mesh settlement accounting — the source has no second node, hence no merges to account for) | Copies cannot diverge because there is one copy; where copies exist in the wider world, the later word replaces the earlier silently | ReVerdictRecord (subject op + basis conflict + disposition: Stands / CompensatedBy{command, op id} / Superseded) + effective-verdict fold over an unrevised first-verdict registry + ReVerdictRecorded receipt | receipt chain + op log + conflict record + HR-2a expected-head verifier (all pre-existing) | no — ReVerdictStore on both existing adapters, one log op | yes — mesh.rs types, kernel record/read methods, one receipt event | ≈378 (span-measured; §18) | merge_reverdicts_settle_the_capacity_overclaim, reverdict_validation_refuses_unsettled_and_phantom_settlements | none of F-01…F-10; the dishonesty closed is a stale-verdict read: a resolved conflict's operations no longer present their first `Conflicted` verdict as their standing, and a displaced claim's compensation is named rather than inferable | converted (Phase 12 open item (2)'s conflict half; the terminal-rejection half remains UNKNOWN, named above) | f7-001 |

source_LOC is UNKNOWN (the source repo is dark; Phase 0
census). time_started / time_completed: 2026-11-24, this
lane's session (see ledger receipt timestamps). commit_sha:
the code landed split across sibling sweep commits
`d005158` (follow-up 5's commit) and `d2526c6` (follow-up
6 completion), found by `git log -S ReVerdict`; this
journal, its receipts and the §35 reconciliation were
committed by the completion lane (addendum below).

## Completion addendum (2026-11-24, completion lane)

This journal was written by follow-up 7's lane but left
worktree-only: the lane ended before its receipts were
appended, its gate numbers filled in, or its files
committed, while its code — already landed via the
sweeps named above — was built on by follow-ups 9, 14,
17 and 23. Follow-up 13's refresh named the trigger for
this lane's §35 pair: "after its commits land."

The completion began from a damaged tree: a later dead
lane left the shared index holding a partial tree — 110
tracked paths diverged in the index alone, while every
worktree file matched HEAD byte-for-byte except two
re-signed sidecars. Recovery audited all 138 divergent
paths (table preserved outside the repo), restored the
index per path with `git restore --staged`, and kept
the two re-signatures as their own commit (`fee7db2`):
the sidecars committed at `c8d72c3` for
SECURITY_TRANSFORMATION.md and phase-12-review.md do
not verify against their files' committed content
(proven in place — HEAD sig invalid, worktree sig OK,
for both), so restoring them away would have destroyed
the only valid signatures. The gates in §18 above ran
on the verified-clean tree's export.

**§35 reconciliation, as the evidence supports it.**
The terminal-rejection DISPROVEN claim (BLOG_FACTS
line 16) stands verbatim: follow-up 7 adds a mechanism
beside Phase 10's verdict; it does not rewrite it — a
mesh op rejected for arriving before its authority
still cannot be re-decided once the missing ops land.
The re-verdict UNKNOWN claim (line 21) also stands:
it claims a re-verdict model *for terminal mesh
rejections*, and what landed settles *conflicted*
operations; the rejection half remains undesigned, as
"What remains Unknown?" above states. One PROVEN claim
is added (line 36) for the mechanism that did land —
the conflict-settlement re-verdict record and the
effective-verdict fold — anchored on this lane's two
tests and receipt `f7-002`. CONVERSION_STATUS.md is
not regenerated here; the next §35 refresh re-runs the
generator (follow-up 23's pattern: lanes add claims,
refreshes regenerate).

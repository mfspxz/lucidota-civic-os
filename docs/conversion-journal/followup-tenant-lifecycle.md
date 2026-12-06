# Follow-up 5 — Tenant Deletion / Archival Semantics (2026-11-24)

Lane: CIVIC OS follow-up 5 (post-Phase 12).
Spec: `phase-12-review.md` open item (7) — "tenant
deletion/archival semantics", undesigned since `008-tenancy.md`
named it ("tenant deletion/archival semantics are unaddressed;
both are later-phase questions, named here so they are not
discovered by accident"). This lane is the design pass and the
build. Code: `crates/civic-core/src/tenant.rs` (`TenantStatus`),
`crates/civic-core/src/command.rs` (`ArchiveTenant` /
`UnarchiveTenant`, the `tenant.archive` action),
`crates/civic-core/src/kernel.rs` (stage-1.5 gate, the two
lifecycle arms, mesh denial classification),
`crates/civic-core/src/verdict.rs` (`DenyReason::TenantArchived`),
`crates/civic-core/src/receipt.rs` (`TenantArchived` /
`TenantUnarchived`), `crates/civic-core/src/mesh.rs`
(non-replicable; revision translation), `crates/civic-core/src/lib.rs`
(export). Tests: `crates/civic-store/tests/tenant_lifecycle.rs`
(7 tests). Commit: `d005158`. Conversion receipts:
`f5-001`, `f5-002` in `../../conversion-ledger.jsonl`.

## What did we encounter?

A tenant could be created, configured, populated, receipted —
and never retired. Every other entity in the kernel has a
lifecycle (assignments decline, documents withdraw, conflicts
resolve, posture moves); the tenant itself, the boundary
everything else lives inside, had exactly one state. The two
candidate retirements are not symmetric, and the difference is
the receipt model:

- **Deletion** would remove the tenant's records and its
  receipts. But a tenant's receipts are its history's only
  evidence, and the completeness machinery built across the
  phases presupposes they exist: `verify_tenant_export` binds
  an export against the full chain, and HR-2a's expected head
  convicts a shortened export *because an independent head
  survives to compare against*. Delete the tenant and there is
  no export left to check and nothing for a head to name. It
  is HR-2a's tail truncation at tenant scale, except worse:
  truncation at least leaves a chain whose shortness can be
  detected.
- The usual answer — a tombstone receipt in a surviving chain —
  has nowhere to stand in this kernel. There is no
  deployment-global chain: the store's chain is one sequence,
  but receipts are per-tenant and `CreateTenant`'s own receipt
  stands in the *new tenant's* chain. A tombstone written into
  another tenant's chain would make one tenant's records carry
  another tenant's fate — and merely naming the deleted tenant
  there leaks its existence across the boundary §3 guards (the
  boundary-violation existence leak is already exactly one bit,
  and it is the owning tenant's id, disclosed to a caller who
  named that tenant's own entity). A tombstone in a new global
  chain is a phase-scale design — its own authorization
  question (who may write to it is not any tenant's capability
  question) — not a follow-up lane's smallest change.

**Negative result, recorded as a result:** hard deletion is
not supported, and the reason is structural, not a missing
feature. Erasure cannot be represented in this kernel without
breaking the evidence model it exists to keep. A deployment
that must erase must destroy the whole store — a fact about
the store, not a command in it. The test
`there_is_no_deletion_path` pins the decision: no
`tenant.delete` action exists in the kernel's table, under any
name, so a future lane cannot add one without revisiting this
journal.

## What was built, and why it fits

Archival — the strongest retirement the evidence model admits.
The archive receipt *is* the tombstone: it stands in the
tenant's own chain, names the actor and the transition, and
seals what follows.

1. **State on the tenant record.** `TenantStatus { Active,
   Archived }`, defaulting to `Active`, carried on `Tenant`
   with `#[serde(default)]`: append logs written before this
   field existed deserialise as the active tenants they were.
   A tenant is created `Active` (the create path sets it
   explicitly).
2. **Two commands, one authority, through the one pipeline.**
   `ArchiveTenant` / `UnarchiveTenant` both require the
   `tenant.archive` capability (object type `Tenant`, one row
   in `KNOWN_ACTIONS`) and carry an `expected_revision`,
   checked like every other state transition (ST-06): a stale
   archive conflicts, it does not land. Both execute in
   `execute_authorized` as ordinary arms — load the tenant
   record, judge the transition against committed state,
   commit against the expected revision, receipt
   (`TenantArchived` / `TenantUnarchived`). No back door: the
   CLI, the host, and the mesh all reach archival only as a
   command an authorized principal executes.
3. **The gate is at stage 1.5, and its denials are
   unreceipted.** Immediately after tenant resolution loads
   the tenant, an archived tenant denies every command with
   `DenyReason::TenantArchived` — content mutations, role
   changes, and sync bookkeeping alike (a frozen tenant's
   posture is part of its state) — except `UnarchiveTenant`,
   which proceeds through the full pipeline and is judged
   there. The denial is returned *unreceipted*, the one place
   besides stage 1 where a denial leaves no receipt, and the
   reason is the seal: a receipted denial appends to the
   chain, so every rejected mutation attempt would move the
   head the archive receipt just fixed, and an auditor holding
   the archive-moment head could never again verify the
   tenant's export. Unreceipted, the invariant is exact: from
   the archive receipt until an unarchival, the tenant's
   export and its head do not move, whatever is attempted
   against it. The attempts are not hidden — the caller gets
   the typed denial synchronously; what is refused is letting
   refused acts rewrite the sealed record.
4. **Reads and exports are untouched.** Reads never pass
   through the command pipeline (`read_context` resolves
   existence, not lifecycle), and `export_receipts` is a plain
   read. An archived tenant serves its full history, its
   exports verify against the full chain, and its head — held
   from the archive receipt — verifies its export at any later
   time. Archival freezes mutation, not evidence.
5. **Mesh posture.** Lifecycle administration is
   non-replicable, for the reason provisioning is: it is a
   local deployment act, and peers retire their own copy by
   their own decision. A remote op that nevertheless arrives
   against a locally archived tenant meets the gate, and
   `TenantArchived` is classified in
   `denial_is_state_divergence` alongside `InvalidState` — a
   lifecycle-state divergence, preserved as a conflict rather
   than rejected, because the op was legitimate at its origin
   and unarchiving makes it executable. The lifecycle commands
   carry their expected revision into
   `command_expected_revision` (they are revisioned commands
   like any other); `translate_expected_revision` deliberately
   does not rewrite them, matching the relationships lane's
   treatment of its non-replicable revisioned command.

## What failed

- **My first two-tenant test assertion** reached for
  `verify_chain_against_head` on one tenant's export inside a
  two-tenant store and failed — correctly. A tenant export in
  a multi-tenant store is a *subsequence*: its receipts carry
  global seqs and prev links into the shared chain, so the
  whole-chain verifier's "seq out of order" is the truth about
  the question, not a defect. The completeness expectation for
  a subsequence is the `ChainHead` count/head pair itself,
  with consistency supplied by `verify_tenant_export` against
  the full chain. The test now asserts exactly that pair, and
  the single-tenant tests keep the full
  `verify_chain_against_head` form, where the export *is* the
  chain. Recorded here because the distinction is a real
  property of the export model, not a test quirk.
- **A baseline anomaly, observed once, not reproduced.** The
  lane's opening `cargo test --workspace` failed compiling
  civic-store's lib test target: serde_json `json!` recursion
  limit in `MemoryStore::digest` (`crates/civic-store/src/lib.rs`),
  a file this lane never touched, last changed in Phase 12 —
  during the window when the follow-up 6 lane was mid-edit on
  that same file. Every subsequent build, including both full
  workspace gate runs below, compiled it cleanly. Recorded as
  observed; cause unattributed (in-flight sibling state and
  incremental-compilation sensitivity are both consistent with
  the evidence; neither is proven).
- **Tree contention, disclosed — including this lane's own
  sweep.** This lane ran concurrently with follow-ups 4, 6, 7,
  8, 9 and 11 in one tree. Three interactions touch this
  lane's files. (1) The follow-up 6 lane completed my
  `Tenant.status` field in the `CreateTenant` literal (their
  comment in `kernel.rs` says so: "Completion of the sibling
  lane's struct change so the tree builds; the lifecycle arms
  are that lane's") — that hunk is part of this lane's change,
  with its provenance in their comment. (2) Follow-up 9's docs
  commit swept follow-up 6's *staged* code (their disclosure,
  commit `0ca9cda`, receipt `f9-004`); I verified directly
  that it carried none of this lane — HEAD contained zero
  lifecycle lines in every touched file at that point.
  (3) **My own commit then made the mirror-image mistake.**
  To keep sibling hunks out of `d005158` I staged my changes
  hunk-exactly into the index (HEAD-based reconstructions,
  verified line-by-line against the worktree: every lifecycle
  line present, zero sibling lines staged) — and then
  committed with a pathspec, not knowing that a pathspec
  commit records the *worktree* content of the named paths,
  not the index. `d005158` therefore also carried the
  follow-up 6 lane's uncommitted `kernel.rs` relationships
  remainder (≈461 lines over my 148) and the follow-up 7
  lane's uncommitted re-verdict work in `mesh.rs` (≈178 over
  my 20), `receipt.rs` (≈22 over my 15) and `lib.rs` (≈17
  over my 4). The content is byte-identical to the worktree
  state that passed the workspace gates below — nothing is
  lost, altered, or mis-tested; only the attribution of those
  hunks to this commit is wrong, and it is corrected here and
  in receipt `f5-001`, following the `f9-004` precedent. No
  history is rewritten. The sibling lanes' remaining files
  (their staged `store.rs` / civic-store work) were not in
  the pathspec and remain theirs to commit.

## What did the tests prove?

`crates/civic-store/tests/tenant_lifecycle.rs`, 7 tests:

- `archive_is_a_receipted_transition_that_seals_the_tenant_chain`
  — archive lands as a receipted transition (event, action,
  revision 1 → 2, status); afterwards a content mutation, a
  role mutation, sync bookkeeping, and a second archival are
  each `Denied(TenantArchived)`; the store digest and chain
  length are byte-identical across all four attempts; the
  export verifies against the full chain and against the head
  captured at archival; and the export with its tail cut —
  the archive receipt itself — fails against that head.
- `archive_requires_the_lifecycle_capability` — a principal
  without `tenant.archive` is denied `MissingCapability`
  naming the action; an unknown tenant is still stage 1's
  `UnknownTenant`.
- `archive_with_a_stale_revision_conflicts_and_changes_nothing`
  — `Conflict{expected 99, actual 1}`, digest unchanged.
- `unarchive_is_the_one_way_back_and_is_itself_gated` — the
  capability is required to leave the state too; a stale
  revision conflicts; the real unarchival receipts
  (`TenantUnarchived`, revision 3) and mutation flows again;
  unarchiving an active tenant is `Denied(InvalidState)`
  naming the tenant.
- `archiving_one_tenant_leaves_the_other_untouched` — two
  tenants on one kernel: archiving A freezes A while B keeps
  executing; A's export is unchanged and still verifies
  against the grown shared chain, head equal to the
  archive-moment head.
- `archival_survives_append_log_replay` — over
  `AppendLogStore`: archive, drop, replay — digest equal,
  status still `Archived`, mutation still denied, export
  still verifies against the pre-drop head.
- `there_is_no_deletion_path` — the negative result, pinned.

Gates run by this lane on the combined tree (this lane plus
the in-flight sibling follow-ups, which is the tree that will
be committed from): `cargo fmt --check` clean on every file
this lane touched; `cargo clippy --workspace --all-targets --
-D warnings` clean (run as two package groups under box
contention); `cargo test --workspace` green in the same two
groups — civic-core + civic-store 125 passed / 0 failed,
civic-host + civic-project + civic-organelle + civic-tools 48
passed / 0 failed, 173 total, including the 7 above and the
sibling lanes' in-flight suites in those packages. RAM gate
held throughout (≥800 MB free), cargo sequential (`--jobs 1`).

## What remains Unknown?

- **Hosted archival is unmeasured, not unbuilt.** The host
  drives the same pipeline, so an archived tenant's hosted
  commands receive the same typed denial — but no HTTP-level
  test of an archived tenant was run by this lane; the proof
  boundary is the kernel and store level.
- **Mesh import into an archived tenant is classified, not
  exercised end-to-end.** `denial_is_state_divergence` now
  preserves such ops as conflicts; a full two-node scenario
  (archive on one node, import the peer's op, resolve after
  unarchival) belongs to the mesh lanes' test corpus, not
  this lane's.
- **Deletion stays impossible by design.** This is the
  negative result above, not a gap awaiting a lane: closing
  it would require a deployment-global chain design (its own
  authorization model) or a different evidence model, either
  of which is a mission-level decision, not a follow-up.
- The §38 verdict's hostile-review item is unaffected: the
  seal strengthens the chain story for archived tenants
  (their heads become fixed points), and HR-2a's fix is what
  makes the seal verifiable.

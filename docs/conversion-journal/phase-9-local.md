# Phase 9 — Local / Offline-First Deployment (2026-11-24)

Lane: Phase 9 (local/offline deployment).
Spec: `../../MISSION.md` §§9, 11, 12, 23, 27, 31 (Deployment
C), 32 (Phase 9). Read first: 008-tenancy.md,
phase-8-hosted.md (its named boundary: host-over-append-log
is this phase's proof), REPORTERS_NOTEBOOK.md.
Code: `crates/civic-core/src/sync.rs` (new),
`crates/civic-core/src/{command,kernel,receipt,store}.rs`,
`crates/civic-store/src/lib.rs`, `crates/civic-host/src/
{lib,main}.rs`. Tests: `crates/civic-store/tests/local.rs`,
`crates/civic-store/tests/append_log_crash.rs`,
`crates/civic-host/tests/local.rs`.
Commits: `1538b7f` (core), `830571d` (stores), `e123b1f`
(host), `22e6fce` (fmt pass), `55b7741` (store tests),
`078dad3` (host tests). Conversion receipts: `p9-001`…
`p9-004` in `../../conversion-ledger.jsonl`.

## What was built

**Deployment C — Local Pals, as a running form.** One
tenant (`local-pals`, Owner/Member/Reviewer, Crew) on one
machine, kernel over the append-log store as the durable
source of truth, served by `civic-host` on loopback. The
binary takes an optional log path: with one, the append-log
adapter is the store and the file is the deployment's
memory; without one, Phase 8's in-memory hosted form. The
§33 slice plus a mixed command stream (Phases 3/4/6/7
machinery: place, event, schedule, reservation, resource,
offer, commitment, message, published document, and one
posture declaration) runs against it; the process state is
dropped; the log replays to a **digest-identical** store
with an identical, verifying receipt chain; a restarted
host serves the same chain over HTTP and the chain
continues (17 receipts before the drop, 18 after the
post-restart command). The comparison discipline is the
Phase 3 lesson, applied on purpose: digests are compared
against the *replayed store before rebind*, because
bootstrap grants are additive at `Kernel::bind` and a
post-bind comparison would measure the grants twice.

**Host-over-append-log: the combination Phase 8 left
untested.** `Host` was already generic over the repository;
the phase adds the `Host<AppendLogStore>` digest witness
and proves the pairing end-to-end (slice over HTTP,
restart, export equality, post-restart execution, a raw
loopback socket round-trip). Zero changes to `Host::start`'s
logic were needed — provisioning idempotence (a binding
already on record must agree byte-for-byte) is exactly
what a restart exercises, and it held.

**Offline, proven as addressability, not as a cable.**
Nothing in the command path reaches a network — the kernel
has no network surface at all — and the local deployment
contains exactly one tenant: its configuration names
`local-pals` in every credential and binding, and a command
addressed to any other tenant (valid local credential,
well-formed command) is the kernel's stage-1
`UnknownTenant` with the store byte-identical. The rest of
the world is not merely unreachable from a local node; it
is not *nameable* — which is §3's rule doing offline's work.

**The sync vocabulary (§12), without the mesh.** A new
core module, `sync.rs`:

- `SyncState` — `LocalOnly` / `PendingSync` / `Synced` /
  `Conflicted`, mapping §12's `LocalOnly` /
  `PendingReplication` / `Replicated` / `Conflict`. §12's
  remaining two names (`RejectedRemote`, `Superseded`) are
  verdicts about a remote operation, not postures of a
  local entity; they arrive with the operations they judge
  in Phase 10 and are deliberately not variants here.
- `SyncRecord` — a revisioned record *about* an entity
  (tenant, kind, id, state), never a field on it: an
  entity's own revision means its domain state, and
  queueing it for sync must not masquerade as mutating it.
  Absence of a record IS `LocalOnly`, so a node that never
  meshes carries no sync overhead.
- `SyncEntityKind` — the 25 tenant-scoped entity families,
  with the exclusions named in the type's documentation
  (Tenant, Role, IdentityBinding, CapabilityGrant, and the
  immutable derived-id children, whose posture is their
  parent's).
- One transition table, `SyncState::can_transition_to`:
  eight legal edges, no self-transitions. Phase 10's
  validation will check signed remote operations against
  this same table rather than inventing a second one.
- Two commands through the ONE pipeline — `QueueForSync`
  (`sync.queue`, LocalOnly -> PendingSync) and
  `WithdrawFromSync` (`sync.withdraw`, -> LocalOnly) — plus
  the `sync_state` read question. The target entity must
  exist under the tenant's boundary: elsewhere is a
  `BoundaryViolation`, nowhere is a typed `NotFound`, and
  the transition is computed by the kernel from committed
  posture — the commands carry no target state and no
  observed posture (the count-then-act shape, refused a
  fourth time).
- **The honesty rule is structural.** There is no command
  that targets `Synced` or `Conflicted`, and the table has
  no `LocalOnly -> Synced` edge at all: a local node cannot
  declare its own state globally confirmed or globally
  contested (§12: "Do not lie"). Both states are reachable
  only out of `PendingSync`, and only Phase 10's validated
  remote operations will drive those edges.

**Crash honesty.** Before this phase, a torn final line —
a crash mid-append — failed `AppendLogStore::open` as an
untyped `Unavailable("log parse: …")`: no line number, and
indistinguishable from an I/O failure. Now any line that
cannot be replayed (parse failure, entity failure, unknown
op) fails the open with the typed `StoreError::CorruptLog
{ line, detail }`, 1-based, blank lines counted so the
number is the one in the operator's editor. Nothing is
truncated, skipped, or repaired: a failed open leaves the
file byte-for-byte as found — by construction, since the
append handle is only opened *after* replay completes, a
failed open cannot have written anything. The `civic-host`
binary exits non-zero on the same error rather than serve
a partially-known state. SECURITY_TRANSFORMATION gains no
entry: its register is source-fault-driven (§30), and the
source had no local log to tear — this invariant is
target-side, recorded here and in receipt p9-002.

## §18 questions

- **What did we encounter?** A deployment form that was
  already built, twice over, by earlier phases and never
  assembled: 008 recorded in Phase 1 that the append-log
  adapter "is the local/offline shape" and that
  synchronisation would be Phase 10's problem; Phase 8
  built the host generic over the repository and named
  host-over-append-log as the one untested pairing. Phase
  9's persistence work was therefore assembly and proof,
  not construction — the genuinely new code is the posture
  vocabulary and the crash-honesty typing.
- **What assumption did the source make?** That state
  lives in the hosted backend: the source's only store is
  Supabase Postgres, so "offline" is not a mode it has —
  a client without the backend has no community at all.
  Here offline is the normal operating state (§12) and
  the hosted form is the special case: the same kernel,
  the same commands, a different adapter.
- **Why is it domain-specific?** It isn't. Local
  deployment, replay, posture, and torn-write honesty are
  deployment mechanics; the Local Pals fixture differs
  from Cute City only in configuration values, exactly as
  §31 requires of all four deployments.
- **What is the generic primitive?** Two: (1) the
  append-log store as a complete durable deployment
  backend — no new primitive, the Phase 1 adapter promoted
  by proof; (2) the sync posture model — `SyncState` +
  transition table + `SyncRecord` — the vocabulary §11/§12
  require, defined before the mesh that will use it so
  Phase 10 validates against something that already
  exists.
- **Did an organelle already exist?** Yes, for everything
  except the vocabulary: the append-log adapter (005 §10's
  ref-ledger-append pattern), the receipt chain (replay
  reproduces it exactly — it was already the log's
  hardest content), the host, the §5 adapter, and
  `Kernel::bind`'s checks. The posture model has no estate
  counterpart; it is new core code, 192 lines in sync.rs.
- **What code was actually necessary?** 729 new src lines
  + 1,284 test lines. By crate: civic-core 541 changed
  lines (sync.rs 192; the two command arms, the
  `entity_presence` helper, the `sync_state` question, and
  the `CorruptLog` variant with its kernel mapping),
  civic-store (SyncStore for both adapters, the
  `put_sync_record` log op, digest coverage, the
  line-naming open), civic-host (the append-log digest
  witness; the binary's log-path form). The
  `entity_presence` helper is the one piece of bulk: 25
  kinds × (fenced read, locate) — mechanical, and the
  price of refusing posture for phantoms.
- **What failed?** Nothing in the final runs; two
  near-misses worth the record. (1) My first crash test
  used `expect_err` on `AppendLogStore::open`, which does
  not compile — the store is not `Debug` — caught by the
  compiler before any run; the tests now match on the
  result explicitly. (2) The restart digest comparison is
  the Phase 3/Phase 6 trap (bootstrap grants additive at
  bind); it was avoided by design this time because two
  earlier phases wrote it down — the notebook working as
  intended, noted in the notebook.
- **What did the tests prove?** 12 new tests, workspace
  **87/87** (75 baseline + 12), `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings`
  clean, all run by this lane; cargo test output sha256
  `68a35c3531e44dcab68a38a8e868c17cd0b9f2fcf0ce6c14d10608903ee9ddb8`.
  Named: `local_pals_restart_replays_mixed_stream_digest_equal`
  (slice + 11-command mixed stream, digest-equal replay,
  chain identical and verifying, posture survives,
  post-restart execution), `sync_posture_moves_only_by_
  command_through_the_table` (default LocalOnly, both
  edges, both non-edges as receipted InvalidState denials,
  phantom NotFound, capability gate, read-question auth),
  `sync_posture_respects_the_tenant_boundary` (command and
  question, both BoundaryViolation), `sync_transition_
  table_is_total_and_honest` (all 16 pairs; no LocalOnly
  edge to Synced/Conflicted), `torn_final_line_fails_
  closed_naming_the_line`, `corrupt_middle_line_fails_
  closed_naming_the_line`, `unknown_op_line_fails_closed_
  naming_the_line`, `failed_open_never_modifies_the_log`,
  `intact_log_still_opens_and_replays`,
  `local_pals_over_append_log_survives_restart`,
  `local_deployment_has_no_second_tenant`,
  `local_host_cannot_start_over_a_torn_log`.
- **What remains Unknown?** (a) §27's `civic` CLI surface
  (`civic init`, `civic invite …`) is NOT built: the local
  deployment exists as the host binary + configuration +
  log path. The friendly installer is a client projection
  (§25) over machinery that now exists; named, not
  smuggled in as done. (b) One log, one process: two
  processes opening the same log file concurrently are
  not guarded (no file lock, no writer election). The
  local deployment is a single process by §31-C's shape;
  a second writer is a Phase 10 topology question.
  (c) The posture question's authority rule is wider than
  the Phase 5–7 questions' — any authenticated,
  tenant-bound principal may read any entity's posture,
  because posture is operational metadata, not content.
  Stated in the code as a deliberate rule; Phase 10 may
  tighten it when posture crosses the wire. (d)
  `Synced`/`Conflicted` are representable and their
  transitions are defined and table-tested, but no
  Phase 9 command reaches them — by design (§12), and
  Phase 10 owns the proof that validated remote
  operations drive exactly those edges. (e) Log growth is
  unbounded and uncompacted: replay is O(log), fine at
  this scale, and snapshotting is undesigned.

## §16 rows — Phase 9

This phase converts the deployment FORM (§31-C) and the
offline model (§12); source_LOC is UNKNOWN (the source
repo is dark; Phase 0 census). target_new_LOC is the
phase total (729 src lines) shared by both rows.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| D-C | Local/offline operation (a community running with no hosted backend) | (the source has no local form: its only store is hosted Supabase Postgres) | State lives in the hosted backend; a client without it has no community — offline is not a mode, it is an outage | The SAME core over the append-log store as durable source of truth, served on loopback; restart = replay, digest-identical (§31 Deployment C fixture: Local Pals) | append-log adapter + receipt chain + host + §5 adapter (all pre-existing) | no new adapter — the Phase 1 adapter, promoted by proof; the host gained a digest witness and the binary a log-path form | no (posture aside — row S-1) | ~729 (shared with S-1) | local_pals_restart_replays_mixed_stream_digest_equal, local_pals_over_append_log_survives_restart, local_deployment_has_no_second_tenant, torn_final_line_fails_closed_naming_the_line, corrupt_middle_line_fails_closed_naming_the_line, unknown_op_line_fails_closed_naming_the_line, failed_open_never_modifies_the_log, intact_log_still_opens_and_replays, local_host_cannot_start_over_a_torn_log | none of F-01…F-10 (they are hosted-form faults); one target-side invariant added — a torn append-log line fails the open with a typed error naming the line, never silently truncated (no ST entry: the register is source-fault-driven and the source had no local log) | converted (§31 Deployment C stood up; §33 slice + mixed stream replay digest-identical; one tenant, no second tenant addressable) | p9-002 |
| S-1 | Replication posture / sync state (the source has no model: hosted Postgres is the only state, "sync" is the client's problem, unmodelled) | (none in the source) | A single hosted database is the truth, so no state needs a posture | SyncState (LocalOnly/PendingSync/Synced/Conflicted) + one transition table + SyncRecord (posture as a revisioned record about an entity, absence = LocalOnly); transitions by kernel command only | none — new core vocabulary, defined before the mesh so Phase 10 validates against it | no | yes — sync.rs (192 lines) + two commands + one read question | (shared with D-C) | sync_posture_moves_only_by_command_through_the_table, sync_posture_respects_the_tenant_boundary, sync_transition_table_is_total_and_honest | none removed; one dishonesty made unrepresentable — no local command or table edge can mint Synced/Conflicted from LocalOnly (§12's "do not lie" as a type-level fact) | converted (vocabulary + operator transitions live; peer transitions defined, table-tested, and deliberately unreached until Phase 10) | p9-001 |

reuse_percentage: UNKNOWN per row (not honestly
computable; the phase-level fact is that durability and
serving cost zero new mechanism — the new code is the
posture vocabulary, the crash-honesty typing, and the
proofs). time_started / time_completed: 2026-11-24, this
lane's session (see ledger receipt timestamps).
commit_sha: `1538b7f`, `830571d`, `e123b1f`, `22e6fce`,
`55b7741`, `078dad3`.

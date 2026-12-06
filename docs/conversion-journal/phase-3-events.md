# Phase 3 — Events / Schedule / Reservations (2026-11-24)

Lane: Phase 3 (Events, Schedule, Reservations).
Spec: `../../MISSION.md` §§13, 14, 23, 32 (Phase 3).
Code: `crates/civic-core/src/{events,id,command,kernel,receipt,store,verdict}.rs`,
`crates/civic-store/src/lib.rs`, tests in
`crates/civic-store/tests/events.rs`.
Commits: `0970201` (core types), `d7b08f5` (commands + store
traits), `0948a9e` (kernel), `3fbd286` (stores), `ac31e79`
(tests; see "What failed" for the commit-hygiene incident),
`65fa504` (corrective untrack).
Conversion receipts: `p3-001`…`p3-006` in
`../../conversion-ledger.jsonl`.

## What was built

Five types — `Place` (minimal by brief: id, tenant, revision,
name), `Event`, `Schedule`, `ScheduleOccurrence`, `Reservation`
— and five typed commands through the SAME pipeline as Phases
1–2: `CreatePlace`, `CreateEvent`, `DefineSchedule`,
`ReserveOccurrence`, `CancelReservation`. No second mutation
path; no new framework. Both store adapters gained the five
entity kinds (memory + append-log `put_*` ops with replay), and
the receipt chain gained five events (`PlaceCreated`,
`EventCreated`, `ScheduleDefined`, `OccurrenceReserved`,
`ReservationCancelled`).

A `Schedule` is a rule (`first_start`, `interval_days`,
`occurrence_count`, `duration_seconds`, `capacity`), not a set
of rows. `expand()` in `events.rs` is a pure function from a
Schedule value to its occurrences — occurrence ids derived
deterministically as `{schedule}#occ-{index}` — and
`DefineSchedule` materialises the expansion inside its own
transaction, receipting the count. Same input, same occurrences,
byte for byte; a test proves both the pure function and the
materialised set against each other.

## The structural kill: F-03 / ST-03

The source's shift signup counted occupants and then inserted;
two concurrent signups could both take the last slot (autopsy
F-03; the source's own 2026-08-27 fix was an advisory-locked
RPC, `claim_shift_signup()`). Phase 3 removes the shape that
made the race possible:

- Capacity is `seats_taken`, a field of the occurrence entity —
  not a count computed from the reservation set at claim time.
- `ReserveOccurrence` carries **no expected revision and no
  capacity observation**. The kernel loads the occurrence
  inside the claim's own transaction (`execute` is the §9
  transaction boundary), checks `seats_taken >= capacity`
  against that in-transaction read, and commits the increment
  against the revision just read.
- The store trait surface has **no remaining-capacity read**
  and no write path for `seats_taken` outside the reserve and
  cancel transactions. A client cannot observe capacity and
  then act on the observation, because observation and act are
  the same command.
- Commit order is fail-closed in both directions: reserve
  claims the seat *before* recording the holder (a mid-claim
  failure leaks a seat, never oversells); cancel records the
  cancellation *before* freeing the seat (a failure leaks a
  seat, never double-frees).
- A full occurrence answers with a dedicated typed denial,
  `DenyReason::CapacityExhausted { entity, capacity }` — a fact
  about committed state, not about a stale read.

**Proof.** `last_slot_claimed_exactly_once` (the test ST-03
named in advance): 8 principals on a barrier race for a
capacity-1 seat — exactly 1 executes, 7 get the typed denial,
`seats_taken` ends at 1, one live hold exists, the chain shows
exactly one `OccurrenceReserved` and verifies. A second race
(capacity 3, 10 racers) lands exactly 3. **ST-03 is therefore
PROVEN** and `SECURITY_TRANSFORMATION.md` is updated with the
evidence block. The source's fix needed `service_role` to call
its locked RPC (autopsy F-03's seam, F-02's territory); the
Civic claim is an ordinary capability command — an Attendee
with a self-only `reservation.create` capability makes it.

## §18 questions

- **What did we encounter?** The source's program machinery
  (autopsy rows 18–19, 21, 24–26): one camp's schedule with
  per-night recurrence, RSVPs, lead-up gatherings kept in a
  separate table "to escape camp machinery," and a capacity
  hold that was a race until the source locked it.
- **What assumption did the source make?** That a schedule is
  the program of *one* event (`communities.event_name`:
  "Interim until Event is a first-class object"), and that
  capacity is something a route observes before it writes.
- **Why is it domain-specific?** The nouns are (camp, shift,
  night); the mechanics are not. An RSVP, a lead-up hold, and
  a shift claim are one act: a person holds a seat on a
  concrete occurrence.
- **What is the generic primitive?** Event + Schedule +
  ScheduleOccurrence + Reservation (§13 already named all
  four; Place in its minimal form). No new primitive was
  required this phase.
- **Did an organelle already exist?** Yes — the Phase 1 kernel
  pipeline, receipt chain, and both store adapters absorbed
  the whole phase. The only genuinely new machinery is the
  expansion function and the in-transaction claim, ~150 lines
  of kernel + types. Organelle leverage for the phase is
  therefore high, and it is recorded qualitatively rather than
  as an invented percentage.
- **What code was actually necessary?** 1,071 new src lines
  (core 748, store adapters 323) + 760 test lines. Per-file:
  `events.rs` 175, `kernel.rs` +330, `command.rs` +135,
  `store.rs` +85, `civic-store/lib.rs` +323, small additions
  to `id.rs` / `receipt.rs` / `verdict.rs` / `lib.rs`.
- **What failed?** Two things, both recorded. (1) The first
  replay test compared store digests across a kernel rebind;
  bootstrap grants are additive at bind (Phase 1 semantics),
  so the comparison double-counted the operator grant. The
  test now compares the raw replayed store — the honest
  comparison — and passes. (2) Commit hygiene: the tests
  commit (`ac31e79`) was made with `git add -A`, which swept
  pre-existing untracked files from earlier lanes (a
  `scratch/glaum-main/` checkout, gate outputs, two journal
  files) into the commit. History is append-only here, so
  the fix is a corrective commit (`65fa504`) untracking
  exactly those paths; the files remain on disk, untracked
  as before, and HEAD's tree is clean. The bloat remains in
  `ac31e79`'s tree in history — named here rather than
  rewritten away.
- **What did the tests prove?** 10 new tests, 35/35 workspace
  green, `cargo fmt --check` and `cargo clippy --workspace
  --all-targets -- -D warnings` clean, all run by this lane:
  the end-to-end workflow (place → event → schedule → claim
  to capacity → typed denial → cancel → claim again);
  expansion determinism (pure function + materialised set);
  ST-03's two races; cancel semantics (seat released exactly
  once, double-cancel denied, holder may return); duplicate
  holds and reservation-id reuse denied; uncapped occurrences;
  cross-tenant reservation as BoundaryViolation and
  capability-less reservation as MissingCapability; schedule
  schema guards (count 0 / interval 0 / duration 0 /
  capacity Some(0) all SchemaInvalid, nothing materialised);
  append-log replay reproducing the store digest with the
  claim intact.
- **What remains Unknown?** (a) Multi-kernel races on shared
  storage — the proof serialises through one kernel, as
  Phase 2's did; that is Phase 10's problem, stated rather
  than implied away. (b) Occurrence cancellation and schedule
  amendment (re-expansion) are undesigned: schedules are
  immutable once defined this phase, because amending a rule
  with live reservations is a semantics question, not an
  oversight. (c) Whether capacity belongs on the schedule
  (inherited by all occurrences, as here and in the source)
  or per-occurrence as an override — the source put it on
  the schedule event; a tenant needing one capped night in
  an uncapped series would force the question. Named, not
  decided.

## §16 mapping rows — Phase 3 features

source_LOC is UNKNOWN for every row (the source repo is dark;
Phase 0 census). target_reused_LOC is not honestly separable
per row — the rows share the Phase 1–2 pipeline, receipt
chain, and store plumbing, which the phase reused wholesale;
target_new_LOC per row counts that row's primary artifacts
(types + command + kernel arm), with the shared store-trait /
adapter lines (408) counted once in the phase total
(1,071 src lines), not per row.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 18 | Schedule events | `schedule_events`; `lib/schedule-days.ts` | The program of one camp; day labels derived from one event range | Event + Schedule | kernel pipeline + receipt chain (Phases 1–2) | no | yes (types + commands) | ~210 | events_workflow_end_to_end, define_schedule_schema_guards | — | converted | p3-002 |
| 19 | Recurrence (per-night occurrences) | `schedule_events.recurrence_days` (057); `lib/shift-occurrences.ts` | A recurring shift is an authoring convenience; each night is a real shift | ScheduleOccurrence + deterministic `expand()` | none (new pure function) | no | yes | ~90 | schedule_expansion_is_deterministic | — | converted | p3-002 |
| 21 | Shift signup (capacity hold) | `member_shift_signups`; `claim_shift_signup()` (073); `/api/shift-signups` | A hold is a row; capacity enforced by an advisory-locked RPC after a race was found | Reservation (atomic capacity claim) | kernel authorization + storage transaction contract (§9) | no | yes (claim inside the transaction) | ~180 | last_slot_claimed_exactly_once, capacity_never_oversells_under_race, cancel_releases_the_seat_and_the_holder_may_return, duplicate_hold_is_denied | F-03 (ST-03 → PROVEN) | converted | p3-003 |
| 24 | Lead-up gatherings | `lead_up_events`, `lead_up_event_rsvps` (039–041) | Pre-camp sessions are deliberately *not* camp machinery — a separate table to escape it | Event + Reservation (RSVP); the separation is presentational, not semantic | kernel pipeline | no | no (same primitives as rows 18/21) | 0 (shared) | events_workflow_end_to_end (shape) | — | converted | p3-002 |
| 25 | Event RSVPs | `event_rsvps` (028) | "I'll be there" is a headcount row | Reservation | kernel pipeline | no | no (shared with row 21) | 0 (shared) | uncapped_occurrence_admits_everyone, duplicate_hold_is_denied | — | converted | p3-002 |
| 26 | Event date range | `page_content.config_event_start_date/end`; `lib/camp-event.ts` | One start and one end date define the world | Schedule bounds on an Event (`first_start` + expansion) | kernel pipeline | no | no (shared with row 18) | 0 (shared) | schedule_expansion_is_deterministic | — | converted | p3-002 |

reuse_percentage: UNKNOWN per row (not honestly computable;
the phase-level fact is that all five commands run on the
unmodified Phase 1 pipeline and both pre-existing store
adapters). time_started / time_completed: 2026-11-24, this
lane's session (see ledger receipt timestamps). commit_sha:
`0970201`, `d7b08f5`, `0948a9e`, `3fbd286`, `ac31e79`,
`65fa504`.

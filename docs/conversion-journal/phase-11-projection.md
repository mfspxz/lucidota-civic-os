# Phase 11 — The Cute City Projection (2026-11-24)

Lane: Phase 11 (Cute City projection).
Spec: `../../MISSION.md` §§4, 25, 26, 31-A, 32 (Phase 11);
the founding rule — a tenant + World Pack receives no
privileged semantics. Read first: phase-7-content.md
(Radio, row 38, rejected as a primitive and deferred to
here), phase-8-hosted.md, phase-10-mesh.md,
REPORTERS_NOTEBOOK.md.
Code: `crates/civic-project/` (new crate: `src/lib.rs`,
`src/view.rs`, `src/radio.rs`, `src/pack.rs`,
`packs/cute-city.json`, `packs/neutral.json`),
`tests/projection.rs`. Workspace `Cargo.toml` gained one
member line. **Zero lines changed in civic-core,
civic-store, or civic-host.**
Commits: `ebf7186` (crate + view), `91e411f` (stream +
packs), `d8752ba` (tests). Conversion receipts:
`p11-001`…`p11-005` in `../../conversion-ledger.jsonl`.

## What was built

**A projection crate, `civic-project`, whose only handle
is a read handle.** `ReadView` wraps `&Kernel<S>` — an
immutable borrow — and that type is the whole of a
projection's access to the world. The no-authority
property is by construction, in three layers:

1. *The borrow.* Every mutation path in the system —
   `Kernel::execute`, `Kernel::import_op`, every store
   `commit_*` — takes `&mut`. A projection holds `&`, and
   no code in the crate can obtain `&mut` from it. There
   is no unsafe, no interior mutability, no second handle
   type.
2. *The surface.* What the projections read is what the
   kernel offers a reader: the tenant-filtered receipt
   export (`export_receipts`), the read questions
   (`published_content` for bodies, `sync_state` for
   posture), and the store's `&self` getters reached
   through the kernel's shared store reference — including
   `conflicts_in_tenant`, whose trait documentation has
   said "a read for projections and tests" since Phase 10.
   A projection cannot widen any of these: published
   bodies still come only from the publish pointer,
   posture still fences by tenant.
3. *The proof.* `projection_never_mutates_and_is_digest_
   stable` records the `MemoryStore` digest and the
   receipt count, runs a community view and a stream,
   and asserts both are byte-identical afterwards — and
   that two view runs are byte-identical values. A read
   that writes would fail this test in either place.

**The community view.** One tenant's committed state as a
single deterministic document: people, organizations
(each carrying the tenant's own presentation noun,
resolved from its configuration vocabulary), projects,
work orders with lifecycle states, places, events with
their schedule first-starts, published documents (bodies
via the published question), preserved conflicts, and a
chain summary (tenant receipt count, whether the full
chain verifies, its head). Enumeration runs over the
receipt export — the chain is the index of what exists —
and every list is sorted, so the same committed state
projects to the same bytes on every run; the document
carries a sha256 digest over its own canonical
serialisation as the receipt of that claim.

**The World Pack is a data file.** `WorldPack` is a serde
format: the tenant configuration verbatim (display name,
vocabulary, role definitions, admin role, policy,
settings), the document kinds the tenant's presentation
uses, the kinds its stream curates, and the world's named
places, organizations and projects as ordinary entity
data. Loading a pack is two ordinary acts: provision the
tenant with the pack's configuration (the deployment act
every phase uses), then execute `seed_commands()` —
`CreatePlace` / `CreateOrganization` / `CreateProject`
in pack order — through the one pipeline as the founder.
There is no pack-shaped door into the kernel. Two packs
ship in the crate (`packs/cute-city.json`,
`packs/neutral.json`); they differ in every value and in
no code.

**The grep evidence.** `grep -rn "Cute City|cute-city|
City Hall" crates/civic-project/src crates/civic-core/
src` returns: in `civic-project/src`, **zero hits** — the
projection logic names no tenant at all. In
`civic-core/src`, three hits, all Phase 1 *doc comments*
(`tenant.rs`'s "e.g." examples for display name and
vocabulary, `domain.rs`'s module note) — examples in
prose, no identifiers, no string literals in code, no
behaviour. The tenant's names exist in exactly two
places: the pack data file, and the test fixtures that
load it — the same position any client of any tenant
occupies.

**Radio (row 38) lands as its honest form.** Phase 7
rejected the curated stream as a core primitive because
nothing in a feed mutates; it deferred the stream to the
projection it belongs to. `ReadView::radio_stream` is
that projection: `now` is the most recently published
stream document, where "most recently" is the chain
position of its latest `DocumentPublished` receipt;
`recent` is the rest, newest first; `up_next` is the
tenant's scheduled events by earliest schedule start. The
curation — which document kinds feed the stream — is
tenant data named by the pack (`stream_kinds`), echoed
into the stream document so a rendered stream names its
own curation rule. Drafts do not appear; non-stream kinds
do not appear; an event with no schedule is not placed in
a schedule order it does not have. The journal names it
what it is: **Radio is a projection**, and this phase is
where the mission's §25 sentence — clients are
projections — stops being a rule about other people's
code.

**The conflicted view.** The fifth test rebuilds Phase
10's partition on two mesh nodes (in-memory stores; the
mesh machinery is store-generic), diverges a document,
heals B → A, and projects A. The view's conflict section
carries the open record whole: entity kind and id, the
entity's posture as the kernel's question answers it —
`Conflicted` — the origin node, the local revision (2),
and the remote operation's expected revision (1). The
projection does not resolve, hide, summarise away, or
even soften it: a client rendering this tenant shows a
community with an unresolved divergence in it, because
that is the state. (§12's honesty rule, fourth
application: a view that rendered only the untroubled
parts would be calling conflicted state clean.)

## §18 questions

- **What did we encounter?** The read side the earlier
  phases had quietly built for their own purposes: a
  receipt export that doubles as an existence index, two
  kernel read questions with exactly the right fences,
  and store trait methods whose own documentation calls
  them "a read for projections and tests" (Phase 10's
  `conflicts_in_tenant`, Phase 3's `occurrences_for_
  schedule`, Phase 7's `documents_of_kind`). Phase 11
  needed no new read machinery in the core — the
  projection layer the mission scheduled last turned out
  to have been provisioned by every phase before it,
  the same shape as Phase 8's identity-binding seam.
- **What assumption did the source make?** That a
  community's public face is the application: the same
  codebase that mutates also renders, the feed is a table
  (`radio_events`), "current" content is whatever the
  last save left, and the tenant's vocabulary is the
  code's vocabulary. Rendering and authority were one
  surface, so every presentation question was also an
  authorization question waiting to be gotten wrong.
- **Why is it domain-specific?** The *content* of the
  view is entirely the tenant's — its nouns, its named
  places, its kinds. The mechanics are any tenant's:
  enumerate what the chain says exists, read it through
  the reader's doors, render state including its
  conflicts. The phase's work was keeping those two
  apart, in types: pack (data) versus view (code).
- **What is the generic primitive?** No new core
  primitive — the phase's claim is precisely that none
  was needed. The new components live where §25 puts
  them, outside the kernel: the `ReadView` handle, the
  `CommunityView` / `RadioStream` projections, and the
  `WorldPack` data format. One deliberate non-primitive:
  `seed_commands` *produces* commands without executing
  them — producing a command stream is a pure function
  of the pack; who runs it, and under what authority, is
  the caller's ordinary business through the pipeline.
- **Did an organelle already exist?** Yes — everything:
  the receipt chain and its export (Phases 1–2), the
  published and posture read questions (Phases 7, 9),
  the conflict record (Phase 10), tenant configuration
  as the vocabulary carrier (Phase 1). The organelle map
  (005) graded the client/presentation class as
  projection-shaped from the start; this phase is the
  first client built to that grade, and it consumed the
  core without extending it. CodonRegistry remains
  MISSING (005) and was not needed.
- **What code was actually necessary?** 828 new src
  lines + 729 test lines, all in the new crate: `view.rs`
  485, `radio.rs` 182, `pack.rs` 116, `lib.rs` 45; pack
  data files 2 (JSON, not counted as code). civic-core /
  civic-store / civic-host: 0 lines. Workspace
  `Cargo.toml` gained one member line; `Cargo.lock` the
  new crate.
- **What failed?** Two gate findings, both before any
  commit. (1) Clippy refused my first import list: the
  per-entity store traits I had imported by name in
  `view.rs` / `radio.rs` were unused — the `Repository`
  supertrait surface already brings their methods into
  scope. The correction strengthened the design note:
  the crate names no store trait at all, which is now
  recorded in `view.rs` where the import used to be.
  (2) One `unnecessary_sort_by` lint in the stream's
  ordering, fixed with `sort_by_key(Reverse)`. All 5
  tests passed on their first full run; stated plainly.
- **What did the tests prove?** 5 new tests, workspace
  **103/103** (98 baseline + 5), `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings`
  clean, all run by this lane; cargo test output sha256
  `35614ace4cc6fcce81ecfea945ee8fcc4e5bad4f94ec4ad999165b86251cc211`.
  Named: `pack_loads_through_ordinary_commands_and_
  projects` (the pack's places/orgs/projects stand as
  ordinary entities; the §33-style stream reaches
  Verified; the welcome page's body arrives through the
  published question; the chain verifies),
  `projection_never_mutates_and_is_digest_stable` (store
  digest + receipt count byte-identical across view and
  stream runs; two views byte-identical),
  `same_projection_renders_the_neutral_pack` (the same
  functions over the neutral tenant: Committee nouns,
  its own places and projects, Verified slice),
  `radio_stream_is_a_projection_over_published_
  documents_and_events` (now = ann-2 by chain position,
  recent = ann-1, the draft and the non-stream page
  absent, up_next = the scheduled event at its first
  start), `mesh_conflict_surfaces_in_the_view` (open
  conflict rendered with `Conflicted` posture and both
  revisions; digest-stable in conflicted state too).
- **What remains Unknown?** (a) **Rendering.** The view
  is a document, not a page: no HTML, no theme, no
  diorama. §31-A's "living diorama / City Hall" is a
  presentation skin over this document and remains
  unbuilt — the projection is the contract such a skin
  would consume, and skins are client work beyond this
  phase's kernel-adjacent scope. (b) **Collections and
  relationships** (§26) are still unmodelled: the view
  groups entities by kind because the chain does; a
  page naming other pages, or a pack-declared collection,
  has no data form yet — the pack format is where it
  would arrive, as data, when it does. (c) **The draft
  side of the view.** The community view lists published
  documents only; an author's or reviewer's view (drafts
  through the `document_content` question, per-principal)
  is a second projection shape — the question exists
  (Phase 7), the projection does not. (d) **Posture for
  the reader with no principal.** The view takes a reader
  principal for the kernel questions; an unauthenticated
  reader gets the questions' denials rendered as typed
  names in the posture fields rather than a public view —
  what a *public* projection may show is a deployment's
  policy question, undesigned here. (e) **Pack
  validation.** A pack naming a project organization the
  pack does not define fails at command execution like
  any client's bad command — typed, receipted — but
  there is no pack-level pre-flight; named, not built.

## §16 rows — Phase 11

This phase converts the presentation layer (§§25–26) and
stands up §31 Deployment A's *projection*; source_LOC is
UNKNOWN (the source repo is dark; Phase 0 census).
target_new_LOC is the phase total (828 src lines) shared
by the rows.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 38 | Radio (curated feed) | `radio_events` (061); `lib/radio.ts`; `config_radio` | An editorial feed is a table of its own, maintained beside the content it curates; Now/Up-next derived at read from feed rows | A curated stream is a **projection** over published documents + scheduled events: now/recent ordered by DocumentPublished chain position, up-next by schedule start; curation (which kinds) is tenant data | receipt chain (the ordering evidence) + published question + store schedule reads — all pre-existing | no — this crate IS the client layer §25 describes | no (0 core lines) | ~182 (radio.rs; shared) | radio_stream_is_a_projection_over_published_documents_and_events | none of F-01…F-10; one dishonesty made unrepresentable — a stream entry cannot exist without a published document or a schedule beneath it, because the stream is computed from them; the source's feed rows could (and did) name moments with no published substrate | converted — as a projection, its honest form (Phase 7's rejection discharged: the substrate is rows 37/44's documents and Phase 3's schedules; the stream itself is client machinery, named as such) | p11-002 |
| P-1 | The tenant's public face (the reference tenant rendered as itself: its vocabulary, named places, organizations, projects) | (the source's whole rendering surface — pages over `page_content`, community vocabulary compiled into the app) | Rendering and mutation are one codebase; the tenant's nouns are the code's nouns; a second tenant's face would be a second app | `CommunityView`: one deterministic, digest-stamped document projected from committed state + receipt chain through a read-only handle; vocabulary resolved from tenant configuration at projection time (§4, §25) | kernel read questions + receipt export + tenant configuration (all pre-existing) | no | no (0 core lines) | ~485 (view.rs; shared) | pack_loads_through_ordinary_commands_and_projects, projection_never_mutates_and_is_digest_stable, same_projection_renders_the_neutral_pack, mesh_conflict_surfaces_in_the_view | none removed; one §37 hostile question answered by construction — "Cute City received privileged semantics": the projection crate's API takes a read handle and a tenant id, the tenant's names exist only in pack data, and the identical functions render the neutral tenant (grep evidence in the journal body) | converted (§31-A's projection stands: the reference tenant and the neutral tenant render through one code path; the diorama skin over the document is client work, named in the Unknowns) | p11-001 |
| P-2 | World Pack / tenant content bundle (the world's named places, organizations, projects and vocabulary as loadable content) | (the source's seed/config surface: community row, settings JSONB, hard-coded place and department names) | The world is set up by the application's own code and data migrations; its names are schema and source, not content | `WorldPack`: a data file (configuration + kinds + named entities) whose seed is a stream of ordinary commands executed through the one pipeline by the tenant's founder | tenant configuration (Phase 1) + the command pipeline (Phase 1) | no | no (0 core lines) | ~116 (pack.rs) + 2 data files | (the loading claim is exercised by every fixture in projection.rs: build_from_pack provisions and seeds three tenants — two packs and a mesh config — through commands only) | F-09's shape refused at the data layer: pack settings are TenantConfiguration settings — flipping any value mints no principal and no capability (ST-09, Phase 1's construction, inherited by the format) | converted (packs are interchangeable data; swapping the file stands up a different world on the same build) | p11-003 |

reuse_percentage: UNKNOWN per row (not honestly
computable; the phase-level fact is that the projection
layer cost a new crate of client code and zero core
lines — the read questions, the export, the conflict
record and the configuration carrier were all already
there, built by phases that were solving their own
problems). time_started / time_completed: 2026-11-24,
this lane's session (see ledger receipt timestamps).
commit_sha: `ebf7186`, `91e411f`, `d8752ba`.

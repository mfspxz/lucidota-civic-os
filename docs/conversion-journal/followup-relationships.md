# Follow-up — cross-tenant relationships (§28 exception) (2026-11-24)

Post-Phase-12 follow-up 6 (the Phase 12 open-items list:
"cross-tenant relationships (§28 exception) — undesigned").
Journal entry in the §18 shape: what was designed, what was
built, what the tests prove, what remains open.

## The question

§28 states the hosted-tenancy rule and its exception in one
breath: Tenant A can never enumerate, read, modify, search,
attach, message or authorize Tenant B's protected entities
*without an explicitly modeled cross-tenant
relationship/capability*. Phases 1–12 built the rule (tenant
fencing everywhere, boundary violations as a distinct
outcome, the one-bit existence leak) and never built the
exception. The Phase 12 journal carried it as undesigned.
This follow-up designs and builds the minimal form.

## The design

**A relationship is a pair of matching declarations, never a
record one tenant writes about another.**

- Each side's declaration is an ordinary tenant-scoped
  entity (`RelationshipDeclaration` in
  `crates/civic-core/src/relationships.rs`), owned by the
  declaring tenant, created and revoked by ordinary typed
  commands (`DeclareRelationship` / `RevokeRelationship`)
  through the ONE pipeline, under the declaring tenant's own
  `relationship.declare` / `relationship.revoke` capabilities,
  receipted on the declaring tenant's own chain
  (`RelationshipDeclared` / `RelationshipRevoked`). The
  peer's chain records nothing about the other side's act.
- A declaration names the peer tenant, the scope the
  *declarer* offers (`RelationshipScope { addressing,
  directory }`), and optionally one of the declarer's **own**
  persons as contact (kernel-checked to exist in the
  declaring tenant; naming the peer's person is a boundary
  violation, naming a phantom is a not-found).
- **Status is derived, never stored.** `derive_view` computes
  the pair's status (`None` / one-sided `Declared` /
  `Established`) and its effective scope — the componentwise
  intersection of the two live declarations' scopes — from
  both sides' live records at every read. There is no cached
  "established" flag, which is what makes revocation what
  the brief required: unilateral (your own declaration, your
  own capability, no peer consent), receipted, and effective
  for new operations the moment it commits — the next read
  derives from records that no longer match.
- **A matched pair confers no capability.** No `Capability`
  is minted, widened, or implied on either side, and there
  are no cross-tenant commands: an act in a tenant still
  arrives as a command in that tenant under a principal of
  that tenant through the one pipeline. What the pair
  enables is exactly one surface — the kernel read question
  `Kernel::peer_address` — answering *addressing*
  information: the peer's display name, and (only under a
  matched `directory` scope) the contact person the peer
  itself named. Addressability is the whole grant.
- **Disclosure discipline.** `peer_address` checks the
  caller's read-shaped `relationship.address` capability
  *before* reading any relationship state (a documented
  deviation from the load-first shape of the entity
  questions: the "entity" here is another tenant's posture,
  and a capability-less principal is owed no answer shaped
  by its truth). An unestablished pair — one-sided, revoked,
  or the peer not existing at all — denies with the same
  `NotFound` naming only the caller-supplied peer id: the
  question is not a tenant-existence oracle, and a one-sided
  declaration discloses exactly as much as none. Declaring
  toward a nonexistent tenant executes (for the same
  reason) and simply never matches.
- **One live declaration per pair.** Re-declaring over a
  live declaration is `AlreadyExists`; changing scope is
  revoke + declare — two receipted acts, never an edit.
  Self-relationship is schema-invalid.
- **Node-local.** Declarations are non-replicable mesh
  commands (`replicable_command` returns false, `command_entity`
  returns None): a declaration's meaning depends on the other
  tenant's records on this node, so exporting one side alone
  would ship a half-fact a peer could mistake for a
  relationship.

### What was considered and not built

- **Cross-tenant commands / messaging under a relationship.**
  Rejected: any write landing in tenant B must be authorized
  by B's pipeline under a B principal. A relationship that
  let A's acts execute in B would be a capability in
  everything but name — the exact smuggling §28's wording
  ("relationship/capability", explicitly modeled) permits
  only when it is honest about being one. If cross-tenant
  work is ever wanted, the sound shape is the one this
  design leaves open: B mints ordinary §6 capabilities,
  scoped and expiring, through B's own pipeline — the
  relationship then serves as the human-level record of why.
  Nothing here blocks that; nothing here pre-builds it.
- **A stored relationship entity spanning both tenants.**
  Rejected: it would need a two-tenant owner, breaking the
  invariant that every entity has exactly one boundary, and
  a cached status for revocation to chase. Two one-tenant
  records + a pure derivation keep both properties.
- **Checking peer existence at declare time.** Rejected:
  it makes `DeclareRelationship` a tenant-existence oracle
  for any principal holding the capability, against §28's
  anti-enumeration rule. An unmatched declaration is inert
  data in the declarer's own records.

## What was built

- `crates/civic-core/src/relationships.rs` (new, ~340 lines
  incl. docs + 3 unit tests): `RelationshipScope`,
  `DeclarationState`, `RelationshipDeclaration`,
  `RelationshipStatus`, `RelationshipView`, `live_declaration`,
  `derive_view`, `PeerAddress`, `PeerContact`.
- `crates/civic-core/src/id.rs`: `RelationshipId`.
- `crates/civic-core/src/command.rs`: two commands, three
  `KNOWN_ACTIONS` entries (`relationship.declare`,
  `relationship.revoke`, and the read-side-only
  `relationship.address`, on the Phase 6 precedent), schema
  validation.
- `crates/civic-core/src/kernel.rs`: the two pipeline arms
  (contact existence/boundary via the standard `load!`
  shape, one-live-per-pair, revision-checked revocation) and
  the `peer_address` read question; `command_object_id` arms.
- `crates/civic-core/src/receipt.rs`: `RelationshipDeclared`,
  `RelationshipRevoked` events.
- `crates/civic-core/src/store.rs`: `RelationshipStore`
  trait, added to the `Repository` surface.
- `crates/civic-core/src/mesh.rs`: non-replicable
  classification; `command_expected_revision` carries the
  revoke's revision.
- `crates/civic-store/src/lib.rs`: both adapters implement
  `RelationshipStore` (append log: `put_relationship`,
  replayed like every other family; the declaration set
  joins the `MemoryStore::digest` snapshot).
- `crates/civic-store/tests/relationships.rs` (new): 6
  integration tests, named below.

Cross-lane completions, disclosed: two one-line mechanical
fixes landed in this lane's working tree because the shared
tree could not build without them. (1) `status:
TenantStatus::Active` in `execute_create_tenant`'s `Tenant`
construction — follow-up 5's struct field, its own doc
naming the created state; left unstaged by this lane for
follow-up 5's commit. (2) `#![recursion_limit = "256"]` in
civic-store — the digest `json!` snapshot crossed the macro
limit when the re-verdict and relationship families joined
it; a compiler knob, landed with this lane's store changes
and recorded here so no reader attributes it to the wrong
lane.

Commit attribution, disclosed (the shared-index race, again):
this lane staged its code selectively, hunk by hunk, but the
index is shared and two sibling docs commits landed while
the staging stood. Follow-up 9's journals commit `b1ca199`
carried this lane's already-staged command.rs / id.rs /
relationships.rs / store.rs / tests/relationships.rs hunks —
content byte-identical, attribution recorded by follow-up 9
itself in its correction commit `0ca9cda` (receipt f9-004),
no history rewritten. The remaining hunks (kernel.rs,
mesh.rs, lib.rs, receipt.rs, civic-store) stood in the index
as the re-verdict lane's commit assembled; receipt fu6-002
names the carrying commits as they stood when this journal
was finalised. The code is this lane's wherever it landed;
the commit subjects are the carriers'.

## §18 questions

- **What did we encounter?** A §28 exception that had to be
  designed from the rule's own text: the mission names the
  exception ("explicitly modeled cross-tenant
  relationship/capability") and nowhere says what it does.
  The estate's existing disciplines decided every open
  point: pairing (each side's act on its own chain, like
  mesh verdicts), derivation over storage (sync posture's
  absence-is-a-state), the read-question shape (Phases 5–7),
  and the anti-enumeration denial (§28 itself).
- **What assumption did the source make?** The source
  application is single-community at the trust boundary —
  its "communities" share one hosted backend and one
  identity provider, so cross-community access is a query
  filter, not a modeled act. §28 exists because that
  assumption is the F-class failure this conversion keeps
  deleting; the exception had to be an act, not a filter.
- **Why is it domain-specific?** It isn't. Declarations know
  nothing about any tenant's business; the scope vocabulary
  (addressing, directory) is about disclosure posture, not
  about camps, cities, or crews.
- **What is the generic primitive?** The paired declaration
  + derived status. It is the same shape as the mesh's
  agree-or-refuse peer records, one level up: two sovereign
  records, a pure function over both, no third record
  pretending to be the agreement.
- **Did an organelle already exist?** For every mechanism,
  yes — the pipeline, the read-question pattern, the store
  trait shape, the append-log delegate. The new code is the
  entity, two arms, one question, and the derivation.
- **What code was actually necessary?** ~340 lines of new
  core module, ~230 lines of kernel arms + question, ~60
  lines of command/receipt/store surface, ~110 lines of
  store adapters, ~560 lines of tests. No new crate, no new
  dependency.
- **What failed?** Two of this lane's own defects, both
  caught before commit. (1) The first `cargo check` failed
  on a non-exhaustive `tenant()` match — one of the five
  exhaustive `Command` matches had been edited in a
  duplicate-looking arm group and the edit silently landed
  on the wrong one; found by the compiler, fixed, and the
  fix verified by grep rather than by the edit's success
  report. (2) The digest recursion-limit failure above:
  this lane's `relationships` entry (with the re-verdict
  lane's) pushed `MemoryStore::digest`'s `json!` snapshot
  past the macro limit — a compiler knob, not a design
  fault, fixed at the crate root. Separately, the tree
  itself was unbuildable for a stretch on *sibling* lanes'
  in-flight hunks (follow-up 5's `Tenant::status` field
  before its construction site landed; its test file before
  its commands) — each proven exclusively theirs by
  package-scoped runs at the time, and all resolved when
  their hunks landed: the final workspace gates below ran
  on the assembled tree.

## Tests (crates/civic-store/tests/relationships.rs)

- `unilateral_declaration_establishes_nothing_and_discloses_nothing`
  — one-sided pair view carries no scope; `peer_address`
  denies in both directions; the declaration minted no
  capability (the declarer, unbound in the peer's context,
  is still denied `person.create` there).
- `matched_pair_enables_exactly_the_addressing_surface` —
  intersection proven against live data: beta's named
  contact is withheld while alpha's half declares
  `directory: false`, disclosed after alpha widens its own
  half by revoke + re-declare; reverse direction discloses
  no contact (alpha named none); a capability-less member
  of an established tenant is still denied the question.
- `revocation_closes_the_surface_immediately` — the read
  after the revocation receipt denies; the other side's
  declaration survives as one-sided; double revoke is
  `InvalidState`, stale-revision revoke is a typed
  `Conflict`, and re-declaration re-opens the pair
  (revocation is a state, not a ban).
- `relationship_surface_leaks_nothing` — unrelated tenant
  and nonexistent tenant deny with identical shape naming
  only the caller-supplied id; revoking the *other*
  tenant's declaration id under your own context is a
  `BoundaryViolation`; a contact naming the peer's person
  is a `BoundaryViolation`, a phantom contact a `NotFound`.
- `declaration_rules_and_receipts` — one live declaration
  per pair, id reuse refused, self-relationship
  schema-denied, declaration toward a nonexistent tenant
  executes and never matches, non-replicable classification
  asserted, and the receipts stand on the declarer's chain
  only (beta's export holds no relationship receipt for
  alpha's acts; the full chain verifies).
- `declarations_survive_append_log_reopen` — the matched
  pair, including the disclosed contact, answers identically
  after the append log is closed and reopened.

Plus 3 unit tests in `relationships.rs` (intersection,
one-sided scope, revoked-not-live).

## Gates

Run by this lane on the assembled working tree (all sibling
follow-ups landed): `cargo fmt --check` clean ·
`cargo clippy --workspace --all-targets -- -D warnings`
clean · `cargo test --workspace` **167 passed / 0 failed**
across 43 suites (Phase 12 baseline 114; this lane adds 9:
6 integration in tests/relationships.rs, 3 unit in
relationships.rs). Package-scoped runs during the build
(civic-core lib, civic-store --test relationships) were
green at every point where the shared tree's red was
provably a sibling lane's in-flight hunk, as recorded in
§18's "What failed?".

## §16 row — follow-up 6

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §28 | Cross-tenant relationship (the source's shared-backend multi-community access is the nearest analogue) | (source: hosted multi-tenant backend; no local cross-tenant model exists) | Communities on one backend can see each other by query filter; isolation is a default, not an act | Paired receipted declarations, one per tenant through its own pipeline; pair status + scope derived from live records at every read; the pair enables exactly one capability-free surface (the addressing question) and mints no capability | kernel pipeline, read-question pattern (Phases 5–7), store traits, append-log store, mesh classification — all pre-existing | no new adapter — both existing stores implement one new narrow trait | yes — one entity module, two commands, one read question (~630 lines core) | ~630 core + ~110 adapters + ~560 tests | unilateral_declaration_establishes_nothing_and_discloses_nothing, matched_pair_enables_exactly_the_addressing_surface, revocation_closes_the_surface_immediately, relationship_surface_leaks_nothing, declaration_rules_and_receipts, declarations_survive_append_log_reopen (+3 unit) | none of F-01…F-10 (source-form faults); the §28 exception gap itself — cross-tenant access previously had NO modeled form, so any future need would have been built as an unmodeled hole | converted (§28 exception stands: paired declarations, derived status, addressing-only surface, no capability conferred) | fu6-001 |

## Honest remainders

- The addressing surface is the whole grant, by design.
  Cross-tenant *work* (a command in B caused by A) remains
  unbuilt and, per the design section, should be built — if
  ever — as ordinary scoped capabilities minted by the
  receiving tenant, with the relationship as their record of
  why. That is a future design pass, not a gap in this one.
- `peer_address` is a kernel question; no HTTP route exposes
  it yet. The host's command surface carries the two new
  commands automatically (typed `Command` over the existing
  route); exposing the read question over HTTP is host work
  for a later lane, like the earlier read questions'.
- Declarations between tenants on *different nodes* are out
  of scope by construction (non-replicable): a hosted
  multi-tenant node is the §28 setting. Mesh pairing (§27)
  remains the node-to-node relationship, unchanged.

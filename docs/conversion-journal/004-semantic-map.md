# 004 — Semantic Map (Phase 1, 2026-11-24)

Lane: Phase 1 (tenancy/identity core + §33 proving slice).
Joins: 002's mapping table (source → primitive) with 005's
organelle verdicts (primitive → owner) and records what Phase 1
actually built. Spec: `../../MISSION.md` §§3, 5, 6, 7, 13, 14,
16, 23, 24, 33, 34.

## The semantic core, as built

One sentence per primitive; the code is `crates/civic-core`.

- **Tenant** — a boundary, a revision, and a configuration. Not a
  row other things point at optionally: the context every query
  requires.
- **TenantBoundary** — the boundary as a value. An entity belongs
  to exactly one; naming another boundary for it is a violation,
  not a miss.
- **TenantConfiguration** — vocabulary (presentation nouns, §4),
  role definitions, policy, settings. Business policy and
  presentation only; it cannot mint authority (§29).
- **Person** — a tenant-scoped registry entry for a human.
- **IdentityBinding** — (provider, external subject) → Person.
  Provider-neutral, rebindable; carries no secrets. The source's
  Clerk binding and its dev→prod remap (autopsy rows 2–3) are
  instances of this type.
- **AuthenticatedPrincipal** — the canonical output of any
  authentication adapter: `person_id`, `identity_assurance`,
  `bound_tenant`. Defined by Phase 1; it existed nowhere in the
  estate (005 §3a, ORGANELLE_MISSING orgmap-missing-01).
- **Organization** — the generic container the source calls
  groups / committees / departments / crews (§4: presentation
  chooses the noun).
- **Membership** — Person ∈ Organization, with lifecycle state
  (Active / Suspended) and role names. Suspension is a state of
  the membership, not the person (autopsy rows 7–8).
- **Role** — a named bundle of capabilities, materialised from
  tenant configuration at tenant creation (mission §6: RBAC is
  convenience, capabilities are authority).
- **Capability** — the §6 struct, verbatim fields: action,
  object_type, object_scope, subject_scope, tenant_scope,
  mutation_class, constraints, expiry. `mutation_class` is the
  fabric's `organelle_manifest::MutationClass` via a real path
  dependency (005 §5) — reused, not re-declared.
- **CapabilityGrant** — a direct grant outside any role. Enters
  the store only via deployment bootstrap (kernel bind) or the
  recorded founder grant at `CreateTenant`.
- **Project / WorkOrder / Assignment** — the §33 slice entities.
  WorkOrder states: Open → Assigned → Completed → Verified.
  Assignment states: Offered → Accepted → Completed. Acceptance
  and completion are the assignee's own acts (subject-scoped
  capabilities); verification is a separate capability.

## §16 mapping rows — features converted in Phase 1

`source_LOC` is UNKNOWN for every row (002's evidence base: the
source tree is unreachable; the autopsy forbids estimating).
`target_new_LOC` is the phase total, not per-row fiction:
civic-core 2,493 lines + civic-store 812 lines = **3,305 new
lines**, of which the kernel pipeline is the largest single piece.
Tests added in phase: 13 (1,137 lines). `reuse_percentage` is
recorded as UNKNOWN where no honest measurement exists — the
experiment does not invent its headline metric.

| source_feature (002 row) | source_domain_assumption | generic_semantic_primitive | existing_organelle (005 verdict) | adapter_required | new_core_code_required | security_faults_removed | result | receipt |
|---|---|---|---|---|---|---|---|---|
| Community / tenant row (1) | host ⇒ tenant; unknown host defaults to Glåüm | Tenant + TenantBoundary + TenantConfiguration | identity/tenant context (ADAPTER) + kernel authorization (FITS) | yes — tenant context type is new Civic code | yes — tenant.rs + kernel resolution stage | ST-01 (default tenant) | converted, test-proven | p1-001, p1-010 |
| Person identity (2) | identity = Clerk account | Person + IdentityBinding | identity (ADAPTER: ref-keystore + AdhKey model keys, not people) | yes — Person/binding types are new; key machinery untouched | yes — identity.rs | — | converted | p1-001 |
| Clerk binding + dev→prod remap (3) | identity provider is Clerk, forever | IdentityBinding (provider-neutral, rebindable) | identity (ADAPTER) | yes | shared with row 2 | — | converted (type-level; no migration tooling this phase) | p1-001 |
| Membership status gate (7) | status lives on the person row | Membership lifecycle state | — (no owner; domain primitive) | no | yes — capability.rs | — | converted | p1-001 |
| Suspension (8) | pausing attendance releases commitments | MembershipState::Suspended; suspended memberships contribute no capabilities | — | no | shared | — | converted (state + authority pause; commitment release lands with Assignments in later phases) | p1-001 |
| Roles registry (10) | a role is a claimable camp job | Role (named capability bundle, §6) | kernel authorization (FITS) + auth (ADAPTER) | yes — materialisation from config is new | yes — capability.rs + kernel | ST-09 (authority as flags/config) in part | converted | p1-001, p1-014 |
| Admin / poll-manager flags (13) | authority = two booleans on the person row | CapabilityGrant (scoped capabilities, not flags) | auth (ADAPTER) + kernel (FITS) | yes | shared | ST-09 in part | converted | p1-001, p1-014 |
| Groups (14) | crews are admin-assigned buckets | Organization + Membership | — | no | yes — domain.rs | — | converted | p1-001 |
| Shift obligation on role/group (17) + shift types (20) | holding a role means owing hours of a shift kind | WorkOrder (obligation as work, tenant vocabulary stays in configuration) | worker contracts (FITS) | no | yes — domain.rs | — | converted (slice scope: create/assign/accept/complete/verify) | p1-004 |
| Shift signup (21) + participation lead (22) | a hold is a row; capacity by advisory-locked RPC | Assignment (accept/complete lifecycle) | worker contracts (FITS) | no | shared | ST-03 mechanism (expected-revision transaction) built; the capacity test itself is Phase 3/4 scope — ST-03 stays UNKNOWN | converted (lifecycle; capacity claims not in this phase) | p1-004 |
| The one gathering (headline finding / R5) | one community = one camp | Project inside a Tenant (the community outlives any gathering) | — | no | shared | — | converted (slice scope) | p1-004 |

## §18 questions, answered for this entry

- **What did we encounter?** A semantic core that §13 had already
  sized correctly: every Phase 1 primitive mapped without forcing.
  The two genuine gaps 002 flagged (payments, distinction rule
  engine) are outside this phase and remain gaps.
- **What assumption did the source make?** That identity,
  authority, and tenancy could be properties of rows (a Clerk id,
  two booleans, a slug default). Each became a type here.
- **Why is it domain-specific?** It isn't, once named properly —
  which is the experiment's first positive data point.
- **What is the generic primitive?** Per row, above.
- **Did an organelle already exist?** For MutationClass, yes —
  literally reused. For the principal type, no (005 §3a). For the
  pipeline, the *shape* existed in organelle-host but its grant
  model could not carry §6 capabilities; see 007 and the
  Reporter's Notebook for the honest version.
- **What code was actually necessary?** 3,305 lines of core +
  store, 1,137 lines of tests.
- **What failed?** Nothing in the slice. Two composition hopes
  (host pipeline, policy-gate) deferred as adapters — recorded as
  findings, not smoothed.
- **What did the tests prove?** The §33 workflow runs unchanged
  under three configurations with an identical, verifiable §34
  receipt chain; five ST invariants are now PROVEN (see
  SECURITY_TRANSFORMATION.md).
- **What remains Unknown?** source LOC (all rows); reuse
  percentage; whether host capability strings can carry §6's
  Capability (005's open question — Phase 1 routed around it, it
  did not answer it); ST-03/04/05/08.

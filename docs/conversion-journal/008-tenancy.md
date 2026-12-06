# 008 — Tenancy (Phase 1, 2026-11-24)

Spec: MISSION.md §3 (tenancy is first-class), §4 (Cute City is a
tenant + world pack), §29 (hard kernel invariants). Code:
`crates/civic-core/src/tenant.rs`, `kernel.rs` stage 1,
`store.rs`. Security register: ST-01 (PROVEN this phase).

## The model

Tenancy is not a column. It is the shape of the whole system:

- Every tenant-scoped entity carries its `TenantId` in its type
  (Person, Organization, Membership, Role, Project, WorkOrder,
  Assignment, IdentityBinding — all of them).
- Every repository query takes tenant context. There is **no
  tenant-less read in the trait surface** — an implementer cannot
  write one without changing the traits, which is the point:
  §3's rule is enforced by there being no constructor for the
  mistake (the same structural move ST-06 makes against
  last-write-wins).
- Every command carries its tenant; every request additionally
  carries transport tenant context, and the two must agree.

## Missing / unknown / ambiguous — three typed denials

The source's failure (ST-01) was representing absence as a
fallback string (`DEFAULT_COMMUNITY_SLUG`, default `glaum`).
Here absence has no representation that reaches state:

| condition | verdict | pipeline point |
|---|---|---|
| no tenant context in the request | `Deny(MissingTenant)` | stage 1, before any read |
| context and command disagree | `Deny(AmbiguousTenant)` | stage 1, before any read |
| agreed tenant does not exist | `Deny(UnknownTenant)` | stage 1, one registry read |
| principal bound to another tenant | `Deny(PrincipalBoundElsewhere)` | stage 2 |

There is no default tenant value anywhere in civic-core — not a
constant, not a configuration field, not a fallback branch.
`TenantConfiguration` has no "default" concept at all.

A consequence worth recording: pre-resolution denials **cannot
be receipted**. The receipt chain is tenant-carried evidence;
a request with no resolved tenant has no chain to join. So
stage-1 denials append nothing — which is exactly what ST-01's
test requires (the store, receipts included, stays
byte-identical, proven by digest in
`missing_tenant_never_mutates`). Denials *after* resolution
(unauthenticated, missing capability, policy) are receipted as
`AuthorizationDenied` on the tenant's chain, following the
fabric host's doctrine that denials are receipted too (005 §11).

## Boundary violation is not a failed lookup

§3: cross-tenant access "is not an ordinary failed lookup. It is
a boundary violation." The repository traits therefore carry
`locate_*` methods that answer exactly one question — *which
tenant, if any, holds this id* — and return no entity data. The
kernel's load path is:

```text
get(tenant, id) = Some(entity)   → proceed
get(tenant, id) = None, locate(id) = Some(other tenant)
                                 → BoundaryViolation { entity_tenant: other }
get(tenant, id) = None, locate(id) = None
                                 → Deny(NotFound)
```

Tenant B's founder — fully authorised *in B* — building on
tenant A's project or assigning A's work order receives a
`BoundaryViolation` naming A's boundary, while B's fenced read
of the same work order returns nothing at all
(`cross_tenant_access_is_boundary_violation`). Existence leaks
exactly one bit (the owning tenant's id, to a caller who already
knew the entity id); content never crosses.

## Cute City is a tenant + configuration (§4)

The proving slice runs the identical command stream under three
configurations; the *only* differences are configuration values:

| | Cute City | Neutral | Local |
|---|---|---|---|
| tenant id | `cute-city` | `neutral-community` | `local-pals` |
| organization noun | City Hall Department | Committee | Crew |
| admin role | CityAdministrator | Owner | Owner |
| worker role | Resident | Member | Member |
| verifier role | RecordsClerk | Reviewer | Reviewer |

The kernel never sees the nouns. `TenantConfiguration.vocabulary`
is presentation data; the engine sees `Organization` in all
three. Same core build, same code path, identical §34 receipt
chain (asserted event-for-event across the three runs).

## Deployment is not domain (§2)

Nothing in Phase 1 knows whether it is running hosted, local, or
on a Pi: the kernel binds a store and bootstrap grants, and the
two adapters (memory, append-log) differ only in durability.
Topology will vary; `Person`, `Organization`, `WorkOrder` do
not. The append-log adapter is the local/offline shape (§12's
normal operating state starts here: mutations are local,
receipted, and replayable — synchronisation is Phase 10's
problem, and the log is the artefact it will reconcile).

## §18 questions, answered for this entry

- **What did we encounter?** Tenancy as the source's *last*
  migration (074–076, bolted on, with a transitional default the
  source itself later removed) — and as this system's first
  type.
- **What assumption did the source make?** That a request
  without a tenant is a request for the default community. Here
  it is a type error at the pipeline's first stage.
- **What is the generic primitive?** Tenant + TenantBoundary +
  tenant-required repository traits.
- **Did an organelle already exist?** The tenant-context organelle
  was an ADAPTER verdict in 005 (substrate yes, Civic binding
  no). The binding is this phase's tenant.rs + stage 1.
- **What code was actually necessary?** tenant.rs (135 lines),
  the `locate_*` trait methods, kernel stage 1.
- **What failed?** Nothing in the tenancy tests. One design
  tension surfaced and is recorded above: stage-1 denials are
  unreceiptable by construction.
- **What did the tests prove?** ST-01 (no default tenant, store
  byte-identical), boundary violations distinct from not-found,
  and configuration-only variation across three tenants.
- **What remains Unknown?** Cross-tenant *relationships* (the
  explicitly modelled exception §28 will need) are undesigned;
  tenant deletion/archival semantics are unaddressed; both are
  later-phase questions, named here so they are not discovered
  by accident.

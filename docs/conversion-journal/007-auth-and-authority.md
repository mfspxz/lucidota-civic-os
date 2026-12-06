# 007 — Auth and Authority (Phase 1, 2026-11-24)

Spec: MISSION.md §§5, 6, 7, 23, 24. Code:
`crates/civic-core/src/{identity,capability,policy,verdict,kernel}.rs`.

## Authentication (§5): one canonical result

Every identity source — local account, device key, passkey,
OIDC, Clerk, GitHub, magic link, LAN, mesh, SSO — is an adapter
whose only job is to produce an `AuthenticatedPrincipal`:

```text
person_id            who this is
identity_assurance   how strongly the adapter proved it
bound_tenant         the tenant this session is bound to, if any
```

After that point, provider semantics end. No domain code asks
`is_clerk_user()`; the kernel asks for the person, the assurance,
and the bound tenant. `IdentityAssurance::strength()` is the only
provider-derived value exposed (1 link/token, 2 account
credential, 3 device-bound proof) so policy can reason about
strength without branching on providers.

This type was the estate's one true gap (005 §3a): three
generations of key machinery (ref-keystore, AdhKey, host grants)
all model *keys*; none models a *person*. Phase 1 defines the
type (~40 lines). The key machinery remains the binding
substrate: an `IdentityBinding` names a provider subject; it
never carries key material.

## Authority (§6): capabilities, not roles, not flags

The source had two booleans (`members.role`,
`members.can_manage_polls`, autopsy row 13). Civic OS has one
authority type:

```text
Capability { action, object_type, object_scope, subject_scope,
             tenant_scope, mutation_class, constraints, expiry }
```

- **Scope is in the capability, never in a string parsed at the
  point of use.** Tenant scope is a `TenantId`; object scope is
  `Any | Specific(id)`; subject scope is `Any | SelfOnly |
  SpecificPerson`. ST-07's failure mode (unknown scope string
  falls through to live) cannot be constructed: there is no
  string to fall through.
- **A ReadOnly capability never authorises a mutation** — the
  fabric manifest rule (005 §1), enforced inside
  `Capability::permits`.
- **Expiry is checked against caller-supplied time.** The core
  never reads a clock (the temporal graph store's doctrine,
  005 §14).
- **Roles are named bundles** of capabilities, defined by tenant
  configuration and materialised as entities at tenant creation.
  RBAC is how humans organise capabilities; it is not the
  authority itself.

A principal's *effective* capabilities in a tenant = direct
grants ∪ role capabilities over their **active** memberships in
that tenant. A suspended membership contributes nothing —
suspension as authority pause fell out of this definition for
free (autopsy row 8).

## The pipeline (§24): one path, no bypasses

```text
tenant resolution → authentication → schema validation →
capability lookup → tenant policy → kernel authorization
(state / boundary / subject) → transaction → receipt
```

Humans enter below the LLM proposal layer; nothing enters below
schema. Verdicts are typed (§7): `Allow / Deny(reason) /
Unknown(reason)`, and Unknown never mutates — a policy
requirement naming an unresolvable action, or a store that
cannot be read, produces Unknown and no state change (proven in
`tenant_policy_fails_closed`).

Subject scope is checked twice by construction: once at
capability lookup with the subject the command carries on its
face (e.g. GrantMembership's person), and once at kernel
authorization with the subject loaded from state (an
assignment's assignee). Accepting or completing someone else's
work fails the second check even if the caller holds the action.

## The bootstrap problem (a design discovery)

Who may create the first tenant, and who may act inside it
before any role exists? The source solved this the dangerous
way (a default community, then admins by boolean). Phase 1's
answer, deliberately narrow:

1. **Deployment bootstrap grants.** `Kernel::bind` accepts
   grants issued by the deployment (e.g. a platform operator's
   `tenant.create`, keyed by the new tenant's id). Deployment is
   a fact about installation, not tenant configuration.
2. **The founder grant.** `CreateTenant` names a founder; the
   kernel records direct grants of the configuration's
   `admin_role` capabilities to the founder, `granted_by:
   "tenant-bootstrap"`, inside the same transaction as the
   tenant and its materialised roles.
3. **Nothing else mints grants.** Tenant configuration cannot
   (ST-09, proven: the source's demo flags sit in `settings` and
   change nothing). There is no grant command in the Phase 1
   subset; role assignment is the in-tenant grant path.

Both grant sources are inspectable data in the store, audited by
test (`no_config_value_mints_a_principal` asserts the complete
issuer set).

## Composition note — honest version (005 §8)

005 designated organelle-host + ref-policy-gate as the pipeline's
owners, with Civic's verdict a thin composition over them. Phase
1 implements the pipeline natively in civic-core instead, for
one recorded reason: the host's invocation binding carries
capabilities as **strings** (`CallContext { caller: String,
capabilities: Vec<String> }`), and whether those strings can
carry §6's full Capability (scopes, constraints, expiry) is
005's own stated UNKNOWN. Rather than invent a string encoding
for scoped capabilities — the exact stringly-typed move §14
forbids — Phase 1 builds the pipeline against the typed
Capability and leaves **host binding as an open adapter task**:
the stage-for-stage correspondence is exact (profile → tenant
resolution, codon/op → command, capability check → capability
lookup, schema → schema, handle → transaction, receipt →
receipt), so the adapter, when the host's grant payload grows
typed capabilities, is a binding layer and not a rewrite. The
same applies to ref-policy-gate: its ordered-gates-over-inputs
evaluation does not directly express §7's capability
requirements, so `TenantPolicy` is a small native type and the
policy-gate composition is likewise an owed adapter. Both
deferrals are findings of the experiment, recorded in the
Reporter's Notebook — they are the first places the thesis
"mapping beats rewriting" took real friction.

## §18 questions, answered for this entry

- **What did we encounter?** A missing canonical type (principal)
  and a string-shaped grant model (host) — the two seams between
  the estate's machinery and §5/§6.
- **What assumption did the source make?** Authority is a
  property of the person row. Here it is a property of scoped,
  expiring, tenant-bound capabilities a person *holds*.
- **What is the generic primitive?** Capability + Grant + Role,
  over an AuthenticatedPrincipal.
- **Did an organelle already exist?** MutationClass: yes,
  reused literally. Principal: no. Pipeline: in shape, yes; in
  typed-capability substance, not yet.
- **What code was actually necessary?** identity.rs,
  capability.rs, policy.rs, verdict.rs, kernel.rs — the bulk of
  civic-core's 2,493 lines.
- **What failed?** The first clippy gate: two functions carried
  9–10 arguments. Fixed by introducing `ReceiptDraft` (a real
  type the domain wanted anyway), not by an allow attribute.
- **What did the tests prove?** Unauthenticated mutation always
  denies; config cannot mint principals; scope confusion cannot
  authorise; policy denies and unknowns fail closed.
- **What remains Unknown?** Whether the host's grant payload can
  grow typed capabilities without a manifest v2; assurance-based
  policy (strength thresholds) is untested — no Phase 1 policy
  uses it.

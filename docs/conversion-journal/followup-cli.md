# Follow-up — the `civic` CLI: init / invite / serve (2026-11-24)

Lane: post-Phase-12 follow-up 2 of 3 (the §27 installer).
Spec: `../../MISSION.md` §27 (+ §§3, 5, 23, 25, 29, 31-C).
Read first: phase-9-local.md (which named this surface NOT
built: "the local deployment exists as the host binary +
configuration + log path"), phase-8-hosted.md (bindings as
adapter provisioning), 008-tenancy.md (bootstrap grants).
Code: `crates/civic-tools/src/bin/civic.rs` (new bin in the
existing tools crate — the layout Phase 12 established).
Tests: `crates/civic-tools/tests/cli.rs`, end-to-end against
the compiled binary. Commit: `ef3bf2c`. Conversion receipts:
`f2-001`…`f2-003` in `../../conversion-ledger.jsonl`.

## What was built

**`civic init [--dir] [--tenant] [--name] [--bind]`** —
provisions a deployment directory and creates its tenant:

- The directory holds three artefacts: `config.json` (a
  `HostConfig` in the host's own format: credentials,
  bindings, the operator bootstrap grant), `deployment.json`
  (CLI bookkeeping the kernel never reads: tenant, founder,
  log file name), and `civic-log.jsonl` (the append log).
  Configuration files are written mode 0600 — they carry the
  deployment's credential tokens, which are deployment
  secrets in Phase 8's model.
- Credentials are 32 random bytes (hex) from the OS RNG —
  the estate's `rand_core::OsRng`, the same source the mesh
  keys use. No token is derived from a name or a clock.
- Tenant creation is NOT a CLI write: init starts the host
  over the fresh log and executes `CreateTenant` through the
  one kernel pipeline as the deployment operator (whose only
  authority is the bind-time bootstrap grant for
  `tenant.create`, the §31-C fixture's exact shape). The
  founder grant is minted by the kernel at `CreateTenant`
  from the tenant configuration's admin role and receipted
  `TenantCreated` (`founder=<id> name=<display>`). The CLI
  contains no path that writes domain state except
  `Host::handle` with a typed `Command` — no back door
  exists to audit around.
- The tenant configuration is the §31-C role shape
  (Owner/Member/Reviewer) as data: configuration decides
  business policy only (§29); nothing in it can mint a
  principal (ST-09) — the two principals init creates
  (operator, founder) exist as bindings + credentials, and
  the founder's authority arrives only via the kernel's
  grant at tenant creation.
- **Re-init refuses.** If `config.json`, `deployment.json`,
  or a non-empty log already exists in the directory, init
  exits non-zero and writes nothing — an existing deployment
  is someone's community and its log is its memory;
  overwriting is the operator's explicit act (remove the
  directory), never the installer's default.

**`civic invite <name>`** — adds one pal, in two halves
whose separation is the design:

- The receipted half: `CreatePerson` executed as the
  founder through the pipeline. The invitation is in the
  tenant's receipt chain (`PersonCreated`, actor = founder)
  — an invitation that happened is provable from the log.
- The provisioning half: ONE `IdentityBinding` + ONE
  credential are appended to `config.json` and provisioned
  into the store by a fresh `Host::start` (adapter
  provisioning, agree-or-refuse, Phase 8's standing). The
  command then verifies from the log alone: the binding on
  record equals the binding written, and the chain grew by
  exactly one receipt. The invitee's token is printed once
  for the inviter to hand over.
- **Re-invite refuses.** A binding or credential already
  present for the person ends the command before anything
  executes or is written; configuration and log stay
  byte-identical (proven by test). Exactly one binding per
  person is enforced by refusal, not by deduplication after
  the fact.
- Membership and roles are deliberately NOT part of invite:
  being a person with an identity is the invitation;
  belonging to a group is an ordinary `GrantMembership`
  command the founder runs afterwards. Invite mints no
  authority beyond existence.

**`civic serve`** — the deployment, running: open the log,
`Host::start`, bind the configured loopback address, serve.
The `civic-host` binary's shape pointed at a directory.

## §18 questions

- **What did we encounter?** A surface that was pure
  assembly, again — Phase 9's journal said the friendly
  installer is "a client projection (§25) over machinery
  that now exists", and it was exactly that. Every mechanism
  init composes (bootstrap grants, binding provisioning,
  agree-or-refuse restart, the receipted founder grant) was
  built and proven by Phases 1, 8 and 9; the new code is
  argument parsing, file layout, token generation, and the
  discipline of refusing.
- **What assumption did the source make?** That joining a
  community is a hosted sign-up flow (Clerk) against a
  backend someone else runs. §27's shape is the opposite:
  the installer IS the deployment — no external SaaS, no
  account system above the tenant's own bindings.
- **Why is it domain-specific?** It isn't. init/invite/serve
  know nothing about any tenant's business; the one
  tenant-flavoured input (the role definitions and
  vocabulary in the initial `TenantConfiguration`) is
  configuration data chosen at install time.
- **What is the generic primitive?** None new. The CLI is a
  projection over the host + kernel; its only inventions are
  the deployment-directory layout and `deployment.json` as
  CLI bookkeeping (explicitly not kernel configuration).
- **Did an organelle already exist?** For every mechanism,
  yes (see above). The RNG is the workspace's `rand_core`.
- **What code was actually necessary?** 1 new bin (~640
  lines incl. docs) + 4 integration tests (~360 lines) +
  3 dependency lines in civic-tools' manifest. Zero lines
  changed in civic-core, civic-store, civic-host,
  civic-project.
- **What failed?** Two of this lane's own defects, both
  caught by its tests before commit. (1) The first slice
  test composed the §33 workflow as if invitees held
  credentials by existing — they don't: in the CLI's world
  a pal's credential arrives WITH the invitation, so the
  test now brings Bob and Carol in through `civic invite`
  itself (the pal flow the surface exists for) and runs the
  slice on the credentials the invites issued. The kernel
  was never implicated; the test's fixture assumption was
  a Phase 8 shape (all credentials pre-provisioned) that
  the CLI deliberately replaces. (2) A `clone()` on a
  `Copy` event type — clippy caught it; fixed.
- **What did the tests prove?** 4 new tests, workspace
  **129/129** on the final tree (114 at Phase 12 close;
  +11 from the two sibling follow-ups, +4 here),
  `cargo fmt --check` and `cargo clippy --workspace
  --all-targets -- -D warnings` clean, all run by this
  lane. Named: `init_produces_a_deployment_that_serves_
  the_slice` (init + two invites, then the §33 remainder
  over the HTTP surface; the full 16-event chain in order,
  `verify_chain` Ok(16)), `invite_creates_exactly_one_
  binding_and_receipts_it` (one binding in config AND on
  record in the store read from the log alone; chain =
  TenantCreated + exactly one PersonCreated by the
  founder; re-invite refuses with bytes unchanged),
  `reinit_refuses_and_changes_nothing` (config, meta and
  log byte-identical after a refused re-init),
  `invite_without_a_deployment_refuses` (no state created).
- **What remains Unknown / unbuilt?** (a) §27's
  `civic mesh pair …` is NOT built — pairing is Phase 10
  machinery behind a CLI verb; named here, not smuggled.
  (b) Invite delivery is a printed token: no magic-link or
  out-of-band channel exists at this layer, by §27's shape
  (local pals hand things to each other). (c) A failed
  CreateTenant during init (e.g. a hand-edited config)
  leaves the directory for inspection and init says so;
  recovery is remove-and-retry, deliberately manual.
  (d) If the process dies between invite's CreatePerson and
  its config write, the person exists without a binding;
  re-running invite then surfaces the kernel's
  AlreadyExists denial and writes no binding — the state
  is visible and named, the repair (provision the binding
  by hand) is undesigned. (e) Token rotation is a config
  edit + restart, as it was in Phase 8; the CLI adds no
  ceremony.

## §16 row — follow-up 2

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §27 | Local install + invite (the source's hosted Clerk sign-up is the nearest analogue) | (source: hosted auth flow; no local installer exists) | Joining requires a hosted identity provider and a backend someone else operates | A CLI projection over the existing host + kernel: init provisions a deployment directory and creates the tenant through the ONE pipeline (bootstrap operator + kernel-minted founder grant); invite = receipted CreatePerson + exactly one provisioned binding; serve = the host over the directory | host (provisioning, §5 adapter), kernel bootstrap grants, append-log store, rand_core — all pre-existing | no new adapter — the CLI composes the host in-process | no — zero core lines | ~640 (bin) + ~360 (tests) | init_produces_a_deployment_that_serves_the_slice, invite_creates_exactly_one_binding_and_receipts_it, reinit_refuses_and_changes_nothing, invite_without_a_deployment_refuses | none of F-01…F-10 (hosted-form faults); two target-side refusals added — re-init never overwrites a deployment, re-invite never mints a second binding | converted (§27 surface stands: init/invite/serve; mesh pair named unbuilt) | f2-001 |

reuse_percentage: UNKNOWN (not honestly computable; the
phase-level fact is that installation cost zero new
mechanism — every moving part predates this lane).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: `ef3bf2c` (code), this journal's commit.

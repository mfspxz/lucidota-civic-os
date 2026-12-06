# Follow-up — Invite Crash-Window Repair (2026-11-24)

Lane: follow-up 10, completed by a completion lane after
the original lane errored at its reporting step (see the
process note). Spec: follow-up 2's journal
(followup-cli.md), §18 unknowns item (d) — the state it
named and left undesigned. Code: `civic repair-invite`
in `crates/civic-tools/src/bin/civic.rs` (in HEAD inside
follow-up 9's commit `459d3ec` — the sweep, process note
below). Tests: `crates/civic-tools/tests/repair_invite.rs`
(commit `399e6ee`). Conversion receipts: `f10-001`…
`f10-003` in `../../conversion-ledger.jsonl`.

## The tear

`civic invite` is two halves in two durable places. The
receipted half executes `CreatePerson` as the founder
through the ONE pipeline; the `PersonCreated` receipt
lands in the tenant's chain. The provisioning half then
writes ONE `IdentityBinding` + its credential into
`config.json` and re-opens the deployment so
`Host::start` provisions the binding into the store.
A process that dies between the halves leaves a person
who exists — on the chain, receipted — with no binding
and no credential: they cannot authenticate, and the
deployment cannot fix itself. Re-running `invite` is
refused before it executes anything (one binding per
person is checked against the configuration, but the
configuration is exactly what is missing), and forcing
the command path instead surfaces the kernel's
`AlreadyExists` denial and writes no binding. Follow-up
2's journal recorded the state verbatim: "the person
exists without a binding … the repair (provision the
binding by hand) is undesigned."

## The repair

`civic repair-invite <name>` completes the torn
invitation, and nothing else. It reads only the
deployment's own records:

1. **Bound already → refuse.** A binding or credential
   for the person in the configuration ends it, with
   nothing changed. This is also the idempotence
   answer: a repaired invitation is a bound person, so
   a second repair is the same refusal as a repair on
   a healthy deployment — byte-identical configuration
   and log across it, proven by test.
2. **Never created → refuse.** Detection scans the
   tenant's receipt chain for the `PersonCreated`
   receipt naming this person. Absent, there is no
   torn invitation to complete: repair completes
   invitations that happened; it cannot create a
   person, and says so, naming `civic invite` as the
   verb for a new pal.
3. **On-record disagreement → refuse.** A binding for
   the person may already stand in the store (a
   configuration reverted by hand, a record written
   outside the CLI). `make_binding` is a pure function
   of (tenant, person) — id `bind-<person>`, revision
   1, provider `local`, the person as external subject
   — so agreement is decidable by equality. An equal
   record is the mirror tear (the store kept what the
   configuration lost) and completing the configuration
   is still exactly one binding; a differing record is
   a disagreement the operator resolves — repair never
   overwrites it.
4. **Otherwise, complete exactly the missing half.**
   One binding + one credential join the configuration;
   `Host::start` provisions the binding agree-or-refuse;
   the verb then verifies from the log alone, invite's
   own standard: the binding on record equals the
   binding written, and the chain did not grow. No
   command executes — the person already exists, and
   the chain must not grow, because the invitation's
   receipt is already there. A binding is a deployment
   record, not a receipt; repair writes none.

The verb is name-scoped, following `invite`'s own
convention, so the multi-orphan ambiguity is
structural rather than handled: each repair names the
one person it completes, a person carries exactly one
`PersonCreated` receipt (the kernel's `AlreadyExists`
sees to that), and several torn invitations are
repaired one name at a time, each independently
verified. There is no scan-and-guess mode and none was
added.

## The audit (this completion lane)

The original lane's implementation reached HEAD before
the lane died (process note), so this lane's first work
was an audit of the committed code against the spec,
not a rewrite. Findings: the implementation in
`459d3ec` is the design above, complete — detection,
the three refusals, the mirror-tear agreement case,
log-alone verification, usage + dispatch. It was kept
unchanged; not one line of it is this lane's. The
lane's test file survived untracked in the worktree
and was audited the same way: it constructs the crash
state directly (invite's receipted half executed
through the host, then the process "dies" — no binding,
no credential, asserted in configuration AND store),
shows plain invite refusing there, and drives the
repaired pal's credential through the §33-style slice
(accept + complete + verify, 17 chain events in order,
`verify_chain` closing). What was missing was
everything after the code: the test uncommitted, no
journal, no receipts. This lane supplied exactly those.

One identification note: the uncommitted `civic.rs`
diff in the shared worktree is follow-up 17's `mesh
unpair` work, not follow-up 10's — established by
content (`git diff` + `git log -S`), since the brief
warned the tree carries many lanes' changes and mtime
proves nothing.

## Proof

Gates run by this lane on a **clean export of HEAD**
(detached worktree at `d82066b`, containing only
committed content plus this lane's one test file —
the shared tree carries sibling lanes' in-flight
edits, including a staged civic-organelle state no
gate should be asked to judge):

- `cargo fmt --check` — clean
- `cargo clippy --workspace --all-targets -- -D warnings`
  — clean (exit 0; log sha256 `fd19cf38568fd20f…`)
- `cargo test --workspace` — **172 passed / 0 failed**,
  45 suites (log sha256 `5a476653db139aa1…`). HEAD's
  own baseline was 163/163 at `c769f85` (headcheck);
  the delta is follow-up 16's committed tests plus
  this lane's five.
- `cargo test -p civic-tools --test repair_invite` —
  **5 passed / 0 failed**: the crashed invite completed
  and the pal works; the bound refused byte-identical;
  repair-twice repairs once; the never-created refused;
  the on-record disagreement refused with the foreign
  binding standing; no deployment, no creation.

## §18 questions

- **What did we encounter?** A two-phase act whose
  phases live in two different durable media (the
  receipt chain and the deployment configuration) —
  any crash between them tears, and neither half's
  owner can see the tear alone. Invite saw the chain;
  the configuration saw nothing; the person fell
  between them.
- **What assumption did the source make?** That
  sign-up is one hosted transaction: the identity
  provider and the account row commit together or
  not at all, because someone else's database makes
  them atomic. A local deployment owns both halves,
  so it owns the tear between them too.
- **Why is it domain-specific?** It isn't. Torn
  two-media acts are the general shape; the answer —
  detect from both records, complete exactly the
  missing half, refuse every state that isn't the
  tear — names no tenant concept.
- **What is the generic primitive?** None new: a
  repair verb as the second half of an existing act,
  re-run under detection, with the act's own
  verification (from the log alone) as its proof.
  The kernel gained no recovery command, because the
  missing half was never kernel state.
- **Did an organelle already exist?** Yes — every
  piece: `Host::start`'s agree-or-refuse provisioning
  (Phase 8's standing for bindings), the store's
  binding read, the receipt chain as the detection
  record, and invite itself, whose second half the
  repair re-executes unchanged.
- **What code was actually necessary?** The verb:
  ~145 lines in `crates/civic-tools/src/bin/civic.rs`
  (header + `cmd_repair_invite` + usage + dispatch),
  zero lines in civic-core / civic-store / civic-host.
  Tests: 612 lines, 5 tests, in
  `crates/civic-tools/tests/repair_invite.rs`.
- **What failed?** The original lane's reporting
  step: a runtime checkpoint failure killed it after
  the code had been swept into HEAD and the test
  written, before journal, receipts, or its own
  commit existed — the follow-up stood implemented
  and unproven, its only test an untracked file any
  cleanup could have deleted. The completion lane is
  the recovery; this journal is its record.
- **What did the tests prove?** That the torn state
  is completable and the completion is exact: one
  binding, one credential, chain untouched, and the
  repaired credential is a working identity (the pal
  accepts and completes real work under it). And
  that every non-tear state refuses without moving
  a byte: bound, twice-repaired, never-created,
  disagreed-on-record, and no deployment at all.
- **What remains Unknown / unbuilt?** (a) A crash
  *inside* the provisioning half — configuration
  written, `Host::start` not yet run — is the same
  tear one step later and is covered: the binding
  sits unprovisioned in the configuration, so repair
  refuses as "bound," and the next ordinary
  `civic serve` provisions it at start. Named here
  because the refusal's wording ("already has a
  binding") describes the configuration, not the
  store; the behaviour is correct, the words are
  the configuration's truth. (b) A torn `init`
  (tenant created, directory incomplete) is follow-up
  2's item (c), still manual by design, untouched.
  (c) Repair is per-person by name; a deployment-wide
  tear census (list every orphan) is unbuilt and
  would be a read-only report if ever wanted — the
  chain and configuration already hold everything it
  would print.

## §16 row — follow-up 10

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §27 | Invite crash-window repair (the source's hosted sign-up is atomic inside the provider; no torn state exists to repair) | (source: hosted auth flow; the local facts are follow-up 2's CLI) | A sign-up's identity record and community record commit atomically because the platform's database makes them | A repair verb completing exactly the missing half of a two-media act: detection from both durable records (chain + configuration), completion through the act's own provisioning path, verification from the log alone; typed refusals for bound / never-created / on-record-disagreement; no chain growth (a binding is a deployment record, not a receipt) | host binding provisioning (agree-or-refuse, Phase 8 standing), store binding read, receipt chain — all pre-existing | no — the CLI composes the host in-process, as invite does | no — zero core lines | ~145 (bin) + 612 (tests) | repair_completes_a_crashed_invite_and_the_pal_can_work, repair_refuses_the_bound_and_changes_nothing, repair_refuses_a_person_who_was_never_created, repair_refuses_when_the_on_record_binding_disagrees, repair_without_a_deployment_refuses | none of F-01…F-10; one dishonest state removed — a person receipted into existence with no way to authenticate and no sanctioned completion path (the by-hand provisioning follow-up 2 left undesigned would have been an unverified edit of deployment records; the repair is that act, verified) | converted (follow-up 2 unknowns item (d) discharged: the torn invitation is completable by a typed, idempotent, verified verb) | f10-001 |

reuse_percentage: UNKNOWN (not honestly computable;
the lane's fact is that the repair is invite's own
second half re-run under detection — no new mechanism
was designed, because the missing half was never
kernel state).
time_started / time_completed: 2026-11-24, the
original lane's session and this completion lane's
session (see ledger receipt timestamps).
commit_sha: `459d3ec` (implementation — follow-up 9's
commit, swept byte-identical; see the process note),
`399e6ee` (tests, this lane), this journal's commit.

## Process note — the sweep, fourth documented cut, and a lane that died

Two process facts, both recorded rather than smoothed.
(1) **The implementation was committed by follow-up
9.** `git log -S cmd_repair_invite` lands on `459d3ec`
("civic mesh verbs"), the same shared-index pattern as
f9-004 / f5-001 / f12's note: the original lane's
staged civic.rs work rode a sibling's commit into
HEAD, byte-identical, before the lane itself
reported. (2) **The original lane then errored at its
reporting step** — a runtime checkpoint failure, no
journal, no receipts, its test file left untracked.
The follow-up was therefore simultaneously done (code
in HEAD) and not done (nothing proved, nothing
recorded, the proof itself one cleanup away from
deletion). This completion lane audited the committed
implementation line by line against follow-up 2's
named state, kept it unchanged, ran the gates on a
clean export of HEAD + the test file (172/172), and
wrote the record. Attribution stands as the commits
have it: the design and code are the original lane's;
the audit, gates, and record are this lane's.

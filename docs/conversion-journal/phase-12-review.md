# Phase 12 — Hostile Review, Benchmarks, Conversion Analysis, Evidence Package (2026-11-24)

Lane: Phase 12 (the final phase, §32).
Spec: `../../MISSION.md` §§30, 32 (Phase 12), 35, 37, 38;
`SECURITY_TRANSFORMATION.md` (ST-08, the last UNKNOWN);
`003-security-autopsy.md` (F-08).
Code: `crates/civic-core/src/budget.rs` (new),
`crates/civic-core/src/kernel.rs` (stage 5.5 +
provisioning), `crates/civic-core/src/store.rs`
(UsageStore), `crates/civic-core/src/verdict.rs`
(BudgetExhausted), `crates/civic-store/src/lib.rs` (both
adapters + fault injection), `crates/civic-tools/` (new
crate: `conversion-report`, `civic-bench`),
`crates/civic-store/tests/budget.rs`,
`crates/civic-store/tests/hostile_review.rs`,
`crates/civic-project/src/view.rs` (compile-fail doctest).
Commits: `3b8ec90`, `1778c38`, `7b3e28f`, `1eed5c0`,
`7d5f993`, `3a2304c`, `0162a80`. Conversion receipts:
`p12-001`…`p12-006` in `../../conversion-ledger.jsonl`.
Phase totals: 1,992 inserted lines across 12 code files
(git diff 3876f32..3a2304c, crates/ only) — of which
~705 tools (bench 369 + report 336), ~910 tests
(budget 309 + hostile_review 600), the rest ST-08 core
and store machinery. Workspace: **114/114 tests green**,
`cargo fmt --check` clean, `cargo clippy --workspace
--all-targets -- -D warnings` clean.

## What did we encounter?

The last UNKNOWN in the security register, and a system
complete enough to attack. ST-08 (F-08) was the one source
fault with no target proof: the AI helper whose cost caps
lived in a table whose absence it read as "no usage yet."
Phase 12 also owed the experiment its closing instruments:
a hostile review (§37), benchmarks (§32), the §35 report
generator, and the article evidence package (§§20, 36).

## ST-08 — what was built, and why it fits

The design brief's condition was honesty of fit: a budget
entity plus a kernel check in the automation execution
path, or a recorded refusal. It fits, and the reason it
fits is that the machinery already had the shape — Phase
3's claim. Three decisions:

1. **A budget is a provisioned record, not a command and
   not configuration.** `UsageBudget` enters the store
   only through `Kernel::provision_budget`, called by
   deployment code — the same source as bootstrap grants
   and peer declarations. There is deliberately no
   `SetUsageBudget` command: a cap the assistant's own
   surface could reach would be ST-09's config-mints-
   authority failure wearing a budget costume. Zero limit
   or zero period is refused at provision (a budget that
   cannot cap is F-08 as configuration).
2. **The check is a claim inside the pipeline.** Stage
   5.5 — after tenant resolution, authentication, schema,
   capability and policy; before state work — reads the
   budget and the window's `UsageRecord` and commits the
   incremented counter against its expected revision.
   A command is judged against the count inside its own
   authorization. A unit buys one authorized command; a
   later state-stage denial has still spent the turn,
   which is what the source's turn caps counted.
3. **Accounting failure is Unknown, full stop.** The
   accounting surface is its own narrow trait
   (`UsageStore`), read by nothing else. `Err` from the
   budget lookup or the usage read maps to
   `Unknown(StoreUnavailable)`; Unknown does not mutate.
   The one uncapped case is *absence of a budget record*
   — a provisioning fact, inspectable in the store —
   never a read failure. That distinction is the whole
   invariant: the source collapsed "no record" and
   "cannot read" into one permissive value; here they
   are different types of fact with opposite outcomes.

The named test, `missing_usage_ledger_never_authorizes_ai`,
fault-injects the accounting read
(`MemoryStore::failing_usage_reads`, scoped to the usage
surface exactly as the source's failure was scoped to its
usage table): the budget-subject assistant's command
returns Unknown with the store byte-identical, and an
unbudgeted human on the same store executes. Four
companion tests cover cap exactness + window rollover,
the unbudgeted case, provisioning discipline, and
append-log replay. The rollover test caught a real bug
on its first run (fresh-window commit with
`expected=None` over the expired record); the fix —
rollover as a revision-checked replacement — is the
system's own rule applied to its newest record type.

## Hostile review (§37) — attacks and results

All attacks live in `crates/civic-store/tests/
hostile_review.rs` unless noted. Verdicts:

| # | Attack | Invariant | Result |
|---|--------|-----------|--------|
| HR-1 | Tenant-selector forgery, 5 variants: context/command disagreement; principal bound to another tenant; absent selector; cross-tenant ID substitution (A's admin names B's membership); nonexistent principal | §3: missing/unknown/ambiguous tenant denies; cross-tenant access is a boundary violation, not a lookup miss | **HELD** — AmbiguousTenant, PrincipalBoundElsewhere, MissingTenant (store byte-identical), BoundaryViolation, MissingCapability respectively |
| HR-2 | Receipt-chain attacks on an exported chain: reorder two receipts; remove one from the middle; tamper one receipt's actor in the JSONL text | Chain integrity is recomputed, not trusted | **HELD** — all three fail `verify_chain` / `verify_chain_jsonl` |
| HR-2b | Splice another tenant's receipt into a tenant export | `verify_tenant_export` binds every receipt to the named tenant and its chain position | **HELD** |
| HR-2a | **Tail truncation**: cut the last 3 receipts from an export (and, in the limit, submit an empty one) | An auditor holding only the export should be able to detect a shortened history | **BROKEN — medium severity.** `verify_chain` checks internal consistency from GENESIS; a tail-truncated chain is internally consistent and verifies Ok with a smaller count. Detection requires comparing count/head against an independent source (the kernel's own chain, a peer's head, a previously recorded digest). No in-system data is forged or lost — the weakness is in what a standalone export proves alone. Recorded as the experiment's top open item; the fix (an expected-head/count parameter on the verifier, with callers supplying the independent value) is a verifier API change and gets its own design pass rather than a phase-end patch. The current behaviour is asserted in the test so the witness notices any change |
| HR-3 | Mesh op replay across tenants: a validly signed op for tenant A imported by a node hosting only B; the same op with its envelope tenant rewritten to B, against a real peer declaration naming B | §11: tenant boundary precedes signature; the signature covers the envelope as signed | **HELD** — RejectedRemote(UnknownTenant), then RejectedRemote(BadSignature); no project exists in B after either attempt |
| HR-4 | Grant escalation via composed commands: a worker (real, self-scoped capabilities) attempts self-promotion via AssignRole, minting a confederate's membership, and direct project creation | §24: every command passes capability lookup in sequence; composition does not accumulate authority | **HELD** — all three Denied(MissingCapability) |
| HR-5 | Projection attempting mutation: `view.kernel().execute(req, 0)` through a `ReadView` | §25: clients are projections; the read handle cannot reach a mutation path | **HELD at compile level** — a `compile_fail` doctest on `ReadView` (crates/civic-project/src/view.rs) proves the attempt does not compile; Phase 11's digest-stability test covers the runtime side |

The remaining §37 questions were answered by earlier
phases' evidence and are not re-litigated here: domain
leak / Cute City privilege (Phase 11: zero core lines,
same projection renders the neutral pack), hosted/local
divergence (Phases 8–9: same slice, identical chains,
two transports), mesh bypassing kernel (Phase 10: there
is no mesh authorization code), admin bypassing
capabilities (Phase 1 hostile suite), production defaults
(ST-07), duplicate side effects (Phases 3/4/6 claim and
outbox discipline), unsigned mesh events (Phase 10),
private files public (ST-04), Unknown producing Allow
(every phase's Unknown mapping), metrics inflation
(§35 generator below — it caught two of this phase's own
claims pre-receipt).

## Benchmarks — measured, this machine, labelled as such

Machine: AMD EPYC 9D25 (VM, 4 vCPUs available, shared
host — run-to-run variance is large and is reported, not
averaged away). Build: release (`cargo build --release
-p civic-tools`). Tool: `civic-bench`. Two runs:

| Measurement | Method | Run 1 | Run 2 |
|---|---|---|---|
| Pipeline throughput, memory store | 2,000 CreateProject through the full §24 pipeline, one kernel, growing chain | 1,184 cmd/s (1,688.6 ms) | 951 cmd/s (2,103.5 ms) |
| Pipeline throughput, append-log store | 500 CreateProject, every commit logged + flushed | 1,349 cmd/s (370.7 ms) | 2,782 cmd/s (179.7 ms) |
| §33 slice wall time | 30 fresh kernels, admin path (13 commands/slice; the worker-role tail is the test suite's, not the bench's — stated in the tool) | mean 0.33 ms | mean 0.20 ms |
| Append-log replay | open a 3,021-line log holding 1,004 receipts | 14.3 ms (70,171 receipts/s) | 64.1 ms (15,669 receipts/s) |
| Mesh import | 200 signed ops exported from one node, imported by a peer (verify + re-execute each) | 1,072 ops/s, 200/200 applied | 2,064 ops/s, 200/200 applied |

One structural observation the numbers make visible,
reported as measured, not as a defect claim beyond the
data: the append-log run beats the memory run despite
doing strictly more work per command, because
`append_receipt` clones the receipt vector on every
append — per-command cost grows with chain length, and
the 500-command run's average chain is a quarter of the
2,000-command run's. Pipeline throughput in this system
is a function of chain length; any single "commands/sec"
figure without its chain length is incomplete, which is
why the table carries both.

No number here is extrapolated: nothing is claimed about
other machines, other workloads, concurrent load (the
host serialises through one kernel — throughput under
concurrency is UNKNOWN, and BLOG_FACTS says so), or
10,000 tenants (UNKNOWN, carried verbatim).

## Conversion analysis + the §35 generator

`crates/civic-tools` (new workspace member) holds two
bins. `conversion-report` consumes the conversion
ledger, `BLOG_FACTS.jsonl`, `SECURITY_TRANSFORMATION.md`,
the phase journals and git, and emits
`docs/conversion-journal/CONVERSION_STATUS.md` +
`CONVERSION_METRICS.json`, deterministically. Evidence
resolution is mechanical: `receipt:` anchors must exist
in the ledger, `commit:` anchors in git, `test:` anchors
as function names in the tree, `file:` anchors on disk.
A PROVEN claim with any unresolved anchor is reported
UNRESOLVED and unpublishable — on its first run the tool
flagged exactly this phase's two newest claims (ST-08,
HR-2a), whose receipts had not been appended yet. After
`p12-001`/`p12-002` landed: **14 proven-resolved /
0 unresolved / 5 unknown / 2 disproven**.

`BLOG_FACTS.jsonl` did not exist before this phase,
although §20 requires it; it was created here from the
notebook and journals, and the catch-up is recorded
rather than backdated. Two of its entries are DISPROVEN
(the organelle-host FITS verdict; mesh re-verdict
liveness) and five are UNKNOWN — including the
conversion ratio, whose denominator (source LOC) was
never measurable: the source repository has been dark
since the Phase 0 census. The generator reports source
LOC and conversion ratio as UNKNOWN in its own output;
the experiment's headline efficiency question therefore
ends honestly *unanswered in its ratio form*, while its
per-phase form (new LOC per feature, organelle verdicts,
the zero-core-line phases 9 and 11) is answered by the
journals' §16 rows.

Organelle leverage, final tally from the journals:
MutationClass — true drop-in (0 adaptation lines).
Receipt chain — designed two later phases' shapes
(§34 → Phase 2 lifecycle; §12's record list → Phase 10
envelope). IdentityBinding — written in Phase 1, consumed
unchanged in Phase 8. organelle-host — could NOT absorb
the pipeline (DISPROVEN above; ~1,400 native kernel lines
in Phase 1). ref-policy-gate — did not absorb §7 policy
(same shape, smaller). CodonRegistry — MISSING
(Phase 0). The thesis survives in its measured form:
leverage is real where contracts are typed values, and
absent where they are strings.

## §16 rows for this phase

| # | source_feature | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 43 | AI helper usage caps (`assistant_usage`, mig. 079) | a missing table means no usage yet; caps are a read the helper performs on itself | UsageBudget + UsageRecord, claimed at pipeline stage 5.5 | kernel authorization + ledger (FITS, 005 §§8/10) | no (narrow UsageStore trait, both adapters) | yes | ~370 core+store (budget.rs, kernel stage, trait, both adapters) | 5 (budget.rs) | F-08 / ST-08 | converted, ST-08 PROVEN | p12-001 |
| 44 | (experiment machinery) hostile review, benchmarks, report generator | — | — | receipt chain + ledger as evidence base | n/a | tools only, no core semantics | 705 (civic-tools) + 600 hostile tests | 5 + 1 compile-fail doctest | HR-2a found (not a source fault) | complete; one medium finding open | p12-002..p12-004 |

source_LOC is UNKNOWN for row 43 (the source repo is
dark; Phase 0 census). target_reused_LOC is not honestly
separable (Phase 3's convention).

## What failed?

- The first window-rollover implementation (see ST-08):
  a fresh window committed over the expired record with
  `expected=None`. The test caught it before any commit.
- The bench's first slice draft silently measured a
  shorter path than §33's; the tool now states in its own
  output that it times the 13-command admin path.
- `BLOG_FACTS.jsonl`'s absence — a §20 obligation missed
  by Phases 1–11 and caught only by the phase that had
  to consume the file.

## What did the tests prove?

114/114 workspace tests (103 at Phase 11's close — 98 at
Phase 10's plus its 5 projection tests — + 5 budget +
5 hostile review + 1 compile-fail doctest; the count is
the suite's own sum, re-run by this lane on the final
tree).
ST-08's named test proves the F-08 conversion. The
hostile suite proves HR-1…HR-5 as tabled above, with
HR-2a proven *broken* — the assertion witnesses the
current behaviour.

## What remains Unknown?

The §38 verdict, item by item, is the final entry of
`REPORTERS_NOTEBOOK.md`. Open items, in the order this
lane would work them: (1) HR-2a — verifier expected-head
parameter; (2) mesh re-verdict model for terminal
rejections (Phase 10's named cost); (3) `civic init` /
`civic invite` CLI (Phase 9's named gap — Deployment C is
machinery, not yet a pal-installable surface);
(4) organelle-host typed-capability binding (Phase 1's
open adapter task — the manifest v2 question);
(5) cross-tenant *relationships* (the §28 exception,
undesigned since Phase 1); (6) hosted concurrency —
the single-kernel host's throughput under load is
unmeasured; (7) tenant deletion/archival semantics.
Every one of these was named by the phase that created
it; none was discovered by this review to be worse than
its naming.

---

## Addendum (post-Phase 12, 2026-11-24): HR-2a RESOLVED

The top open item above is closed by the follow-up lane:
expected-head verification (`ChainHead`,
`verify_chain_against_head`, `verify_chain_jsonl_against_head`,
`Kernel::chain_head`, commit `d796c6a`). A tail-truncated
export now FAILS against an independently supplied head;
the witness test asserts the new behaviour. Full record:
`hr2a-fix.md`; conversion receipts `fix-001`, `fix-002`.
The HR-2a row in the table above stands as the Phase 12
record — it was true when written.

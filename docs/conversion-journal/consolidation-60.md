# Consolidation 60 — CIVIC OS verification pass (2026-11-24)

Lane: consolidation verification, completion lane (the first
consolidation lane ended without writing anything; this lane
re-ran the whole pass from the tree as found). Read-only:
no code fixed, no lock committed, nothing but this journal
and its signature sidecar committed. HEAD verified:
`f589265` (follow-up 16 gate-completion addendum).

Method: detached `git worktree` export of HEAD into
`~/workspace/civic-consol60-scratch/` (committed content
only), cargo sequential throughout, RAM gate held
(available memory never below ~3.3 GB against the ≥800 MB
floor). Gate logs preserved at `~/workspace/civic-consol60-
{locked,fmt,clippy,test}.log`. Scratch worktree removed
clean at lane end.

## 1. HEAD gates — all green

| Gate | Result |
|---|---|
| `cargo fmt --check` | exit 0, no diffs |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0, clean (2m10s) |
| `cargo test --workspace` | exit 0 — **46 suites, 174 passed, 0 failed, 0 ignored** |

For scale: headcheck-2026-11-24 verified `c769f85` at
163/163 in 43 suites. The +11 tests / +3 suites are the
follow-ups that landed since (fu15's serve_skin suite,
fu10's repair_invite, fu16's two_clocks at HEAD scope).

## 2. The lock question — RESOLVED, PASS

The lockfile-repair lane stopped at its gate because the
worktree candidate lock carried two edges
(`civic-project`, `civic-skin`) that no committed manifest
then declared, and named the landing obligation: commit
the candidate with follow-up 15's `civic-host/Cargo.toml`
change. That precondition has now landed, and this lane
proves the rest:

- fu15's commit `9344588` **did** include
  `crates/civic-host/Cargo.toml` (+2 lines). HEAD's
  committed manifest now declares all of civic-core,
  civic-organelle, civic-project, civic-skin, civic-store,
  organelle-host, organelle-manifest.
- The worktree candidate is byte-identical to the file
  the lockfile lane measured: sha256 `da7591ef4d64…`.
- Candidate vs HEAD's committed lock: exactly **+4
  lines**, all in civic-host's dependency list —
  `"civic-organelle"`, `"civic-project"`, `"civic-skin"`,
  `"organelle-host"` — every one declared in HEAD's
  committed manifests.
- Dropped into the clean export of HEAD:
  **`cargo check --locked --workspace` → exit 0**
  (1m40s, full workspace).

Verdict: the candidate **is** exactly the regeneration
of HEAD's now-current manifests and is **ready to commit
as-is**. Per this lane's brief it was NOT committed here;
that is a separate one-file lane. Until it lands, HEAD
as committed still carries the stale lock (`884d7e35…`)
and a bare `--locked` run at HEAD without the candidate
still fails — the entire remaining lockfile debt is one
commit of a file that already exists in the worktree.

## 3. Conversion ledger — 217 receipts, chain sound, signature stale

- `conversion-ledger.jsonl`: **217 rows**. The worktree
  file is byte-identical to HEAD's committed ledger
  (diff empty), sha256 `0e3f27813add…`.
- All 217 `event_id`s unique. The `parent_event` chain
  resolves inside the ledger for every follow-up-era
  receipt; the only unresolvable parents are the 19
  phase-0/1 roots (orgmap/autopsy/secaut/census/p1),
  whose parents are dispatch records that live outside
  the ledger — the ledger's founding convention, not
  corruption.
- Last receipt id per follow-up: fu1 `fix-002` · fu2
  `f2-003` · fu3 `fu3-002` · fu4 `fu4-002` · fu5 `f5-003`
  · fu6 `fu6-003` · fu8 `f8-003` · fu9 `f9-004` · fu10
  `f10-003` · fu11 `fu11-004` · fu12 `f12-003` · fu13
  `f13-004` · fu14 `f14-003` · fu16 `fu16-004`. Side
  records: headcheck `hc-002`, lockfile repair `lr-002`.
  **No receipts exist for fu7, fu15, fu17, fu18, fu19.**
- **Signature debt, stated plainly:** the ledger's wsign
  sidecar is stale. The last manifest signature
  (2026-11-24T12:32:45Z) covers the ledger at sha256
  `56f8f0ea…` (through f10-003); the current file
  (`0e3f2781…`, including fu16-004) is not covered, and
  `pl wsign op=verify` reports INVALID against both the
  worktree pair and HEAD's committed pair. Content
  integrity is independently established above (byte
  equality HEAD↔worktree, unique ids, chain check, every
  append attributable to a committed lane journal) — the
  debt is a re-sign owed since fu16's append, not a
  content defect. This lane did not re-sign it: appending
  or re-signing the ledger is outside this lane's file
  set.

## 4. Follow-up inventory, 1–19

| FU | Journal at HEAD | Last receipt | State |
|---|---|---|---|
| 1 HR-2a fix | hr2a-fix.md ✓ | fix-002 | CLOSED |
| 2 `civic` CLI | followup-cli.md ✓ | f2-003 | CLOSED |
| 3 organelle binding | followup-organelle-binding.md ✓ | fu3-002 | CLOSED |
| 4 host↔organelle wiring | followup-host-organelle-wiring.md ✓ | fu4-002 | CLOSED |
| 5 tenant lifecycle | followup-tenant-lifecycle.md ✓ | f5-003 | CLOSED |
| 6 cross-tenant relationships | followup-relationships.md ✓ | fu6-003 | CLOSED |
| 7 mesh re-verdict | worktree only, uncommitted, unsigned | — | **IN FLIGHT** — handoff + §35 reconciliation owed |
| 8 hosted load | followup-hosted-load.md ✓ | f8-003 | CLOSED |
| 9 mesh pair | followup-mesh-pair.md ✓ | f9-004 | CLOSED |
| 10 invite repair | followup-invite-repair.md ✓ | f10-003 | CLOSED |
| 11 Cute City skin | followup-skin.md ✓ | fu11-004 | CLOSED |
| 12 lock-time reduction | followup-lock-time.md ✓ | f12-003 | CLOSED |
| 13 §35 refresh | followup-report-refresh.md ✓ | f13-004 | CLOSED |
| 14 serve mesh | followup-serve-mesh.md ✓ | f14-003 | CLOSED |
| 15 hosted skin route | **none anywhere** | — | **CODE COMMITTED** (`9344588`, incl. the Cargo.toml change §2 rests on) — **journal + receipts owed**, handoff outstanding |
| 16 two-clocks pin | followup-two-clocks.md ✓ | fu16-004 | CLOSED |
| 17 peer revocation | worktree only, uncommitted, unsigned | — | **IN FLIGHT** — followup-peer-revocation.md + tests peer_revocation.rs / mesh_revoke.rs stand in the worktree |
| 18 export pagination | none | — | **IN FLIGHT** — tests receipts_page.rs (civic-host + civic-store) stand untracked in the worktree |
| 19 combined host start | none | — | **IN FLIGHT** — test combined.rs untracked; the lane's gate logs stand in the worktree |

## 5. §35 claim state

`docs/conversion-journal/BLOG_FACTS.jsonl` at HEAD (last
regenerated by fu13, commit `d9b7069`; CONVERSION_STATUS
regenerated with it): **31 claims — 24 PROVEN
(proven-resolved), 0 unresolved, 5 UNKNOWN, 2 DISPROVEN;
26 publishable.** Unchanged since fu13's refresh: no
follow-up since has landed a refresh, and fu7's
unreconciled pair (re-verdict UNKNOWN + terminal-rejection
DISPROVEN) is still NOT in BLOG_FACTS — that reconciliation
rides fu7's owed handoff, exactly as fu13 recorded.

## Disclosures

- **The shared tree's real git index does not reflect
  HEAD.** Committed files (e.g. followup-invite-repair.md,
  followup-two-clocks.md, lockfile-repair-2026-11-24.md)
  simultaneously show as staged-deleted and untracked —
  the stale-index hazard fu16 flagged, observed directly
  by this lane. `git status` in the main worktree is not
  trustworthy until a lane repairs the index. This
  journal was committed through a temporary index built
  from HEAD; the real index was never touched, and no
  in-flight lane's files were touched.
- Verification boundary: **TEST-VERIFIED at HEAD
  `f589265`** in a clean export. CIVIC OS has no deploy
  surface in this programme; nothing here claims
  operational verification.
- This lane's only commits: this journal + its `.sig`.

## §16 row

Consolidation 60 | HEAD `f589265` + the open lockfile
question + ledger + follow-up inventory | fmt clean,
clippy clean, **174/174 tests (46 suites)** on a clean
export; lock question RESOLVED PASS — candidate
`da7591ef…` is exactly HEAD's regeneration post-fu15
(`--locked` exit 0), ready to commit as-is, not committed
here; ledger 217 receipts, chain sound, wsign sidecar
stale since fu16-004 (re-sign owed); fu1–6, fu8–14, fu16
closed; fu15 code committed, record owed; fu7/fu17/
fu18/fu19 in flight; §35 at 24 proven / 0 unresolved /
5 unknown / 2 disproven | this journal (verification
lane — no ledger receipts appended, per brief).

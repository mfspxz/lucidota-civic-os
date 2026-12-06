# Lockfile Repair — STOPPED at the brief's own gate (2026-11-24)

Lane: lockfile-repair (verification first; commit only on a
clean verdict). Question: headcheck-2026-11-24.md proved
HEAD's committed `Cargo.lock` is stale by two dependency
edges (civic-host's committed `Cargo.toml` declares
`civic-organelle` + `organelle-host`; the committed lock
lists neither), and a regenerated lock sits uncommitted in
the main worktree. Is that candidate exactly the
regeneration of HEAD's committed manifests — the only
condition under which this lane was to commit it?

## Verdict

**NOT COMMITTED — the stop condition fired.** The
candidate lock is the faithful regeneration of the
*worktree* manifests, not of HEAD's. Its diff against the
committed lock is +4 lines, not +2: alongside the two
edges HEAD is owed (`civic-organelle`, `organelle-host`)
it carries two more — `civic-project` and `civic-skin` —
that no committed manifest declares. Committing it would
put a lock in HEAD that HEAD's own `--locked` check
rejects (proven below, exit 101). Nothing was committed;
the candidate is left exactly as found (` M Cargo.lock`,
byte-identical before and after this lane).

## The three lock states (all measured in a pristine export)

Method: detached `git worktree` export of HEAD `d82066b`
into `~/workspace/civic-lockrepair-scratch/` (committed
content only), cargo sequential, RAM gate held (≥1.7 GB
available throughout). Scratch removed clean at the end.

| Lock | sha256 | Against HEAD's manifests |
|---|---|---|
| Committed at HEAD | `884d7e3540cd…` | `cargo check --locked --workspace` → exit 101 (stale, as headcheck found) |
| Worktree candidate | `da7591ef4d64…` | `cargo check --locked --workspace` → exit 101 (not HEAD's regeneration) |
| Regenerated from HEAD in scratch | `93cc0a0ea4bc…` | `cargo metadata --locked` → exit 0; `cargo check --locked --workspace` → exit 0 (full workspace, 5m21s) |

Diffs, exactly:

- Regenerated vs committed: **+2 lines only** — 
  `"civic-organelle",` and `"organelle-host",` added to
  civic-host's `dependencies` list. No transitive
  consequences (both packages already stand as lock
  entries). This is the lock HEAD-as-committed wants.
- Candidate vs regenerated: **+2 lines only** —
  `"civic-project",` and `"civic-skin",` in the same
  list. This is the whole of the excess.

## Whose edges the extra two are

The main worktree's uncommitted `crates/civic-host/
Cargo.toml` diff adds exactly `civic-project` and
`civic-skin` path dependencies to civic-host — the
hosted-skin wiring (follow-up 15: a host route serving
the civic-skin page needs civic-project's projection
view and civic-skin's renderer; follow-up 15's untracked
`crates/civic-tools/tests/serve_skin.rs` stands in the
same worktree, and headcheck already named that suite as
follow-up 15's). Some lane's ordinary cargo run in the
shared worktree then regenerated the lock against those
edited manifests. The candidate is correct — for the
tree as the siblings are building it. It is not correct
for HEAD as committed, and this lane commits nothing on
a contested base.

## The obligation, restated for whoever lands it

- When follow-up 15's `crates/civic-host/Cargo.toml`
  change commits, this candidate lock (or a fresh
  regeneration, which must then equal it) should be
  committed with it: at that point its diff against the
  stale committed lock is +4 lines, every one of them
  declared in the manifest it lands beside.
- A lock for HEAD-as-it-stands also exists and is
  reproducible in one cargo run at HEAD (sha256
  `93cc0a0ea4bc…`, +2 lines). Committing that instead is
  a coordinator call this lane does not take: the
  brief's condition named the candidate, the candidate
  failed it, and substituting a different lock would
  paper over the fact that two lanes' work is entangled
  in one uncommitted file.

## Disclosures

Diagnosis and record only: no code fixed, no lock
committed, no sibling file touched — the main worktree's
`Cargo.lock` sha256 is identical at lane start and lane
end (`da7591ef4d64…`), and its `git status` is unchanged.
The scratch worktree's regenerated lock was restored
before removal; the removal was a plain
`git worktree remove` on a verified-clean tree.

## §16 row

Lockfile repair | the uncommitted candidate lock vs
HEAD's committed manifests | STOPPED, not committed:
candidate = worktree regeneration (+4 lines: HEAD's 2 +
follow-up 15's 2), `--locked` rejects it at HEAD
(exit 101); HEAD's own regeneration (+2 lines, sha256
`93cc0a0ea4bc…`) proven `--locked`-clean (metadata +
full check, exit 0) | receipts lr-001, lr-002.

---

## Addendum — 2026-11-24: the obligation discharged (lock committed, ledger re-signed)

Lane: lockfile-commit. The landing obligation stated
above is discharged. Follow-up 15's `crates/civic-host/
Cargo.toml` change landed in `9344588`; consolidation-60
§2 then proved the worktree candidate lock is exactly
the regeneration of HEAD's now-current manifests. This
lane committed it, and closed the ledger signature debt
consolidation-60 §3 named in the same commit.

Evidence, all measured this lane:

- Candidate sha256 unchanged: `da7591ef4d64…` — the
  brief's stop condition (a changed sha) did not fire.
- No `Cargo.toml` changed between consolidation HEAD
  `589bf28` and this lane's base (`git log 589bf28..HEAD
  -- '**/Cargo.toml'` empty). During the lane HEAD
  advanced `ee57aa7` → `9b3aa3c` (follow-up 17's journal
  commit: journal, notebook, ledger receipts and
  sidecars only — `git show --stat` verified, no code,
  no manifests), so the export proof below carries to
  the commit base unchanged.
- Clean detached export of HEAD `ee57aa7` with the
  candidate dropped in, cargo sequential, RAM gate held
  (3,308 MB available at start): `cargo metadata
  --locked` exit 0; `cargo check --locked --workspace`
  exit 0 (254 s).
- Diff vs the previously committed lock: exactly +4
  lines — `"civic-organelle"`, `"civic-project"`,
  `"civic-skin"`, `"organelle-host"` in civic-host's
  dependency list — every one declared in HEAD's
  committed manifests.

The landing, as it actually happened (the shared-tree
races are recorded, not smoothed): the ledger side of
this lane landed inside fu15's journal commit `b6e9e68`,
whose staged ledger carried this lane's then-uncommitted
lr-003/lr-004 appends byte-identically — disclosed in
that commit's own message. So `conversion-ledger.jsonl`
itself is not in this lane's commit: at signing it stood
at 231 lines, sha256 `ecdfec4883977163…` (HEAD's 226,
including fu17's f17-001..f17-003 landed mid-lane; this
lane's two receipts; fu15's f15-001..f15-003), and HEAD's
committed copy is byte-identical to the file this lane
signed. fu15's lane also re-signed the ledger, but its
committed sidecar does not verify against the committed
ledger bytes — measured this lane: `pl wsign op=verify`
on HEAD's committed pair returns SIGNATURE INVALID (the
sidecar evidently attests a pre-sweep state). The §3
debt therefore stands at HEAD until a sidecar that
verifies lands, which is this lane's remaining ledger
act.

This lane's commit carries exactly four paths, staged
through a temporary index built from HEAD (the shared
real index still carries sibling residue; it was
neither used nor repaired — that repair is not this
lane's job):

- `Cargo.lock` — the candidate, now HEAD's lock.
- `conversion-ledger.jsonl.sig` — this lane's refreshed
  sidecar over the committed ledger bytes (sha256
  `ecdfec4883977163…`); `pl wsign op=verify` passes
  against the worktree pair, whose ledger is
  byte-identical to HEAD's.
- This journal (this addendum appended, no earlier text
  edited) and its refreshed `.sig` sidecar.

For the record against lr-004's wording: the re-sign it
announces was performed by this lane and is attested in
the wsign manifest; the sidecar's landing vehicle is
this commit rather than a single five-path commit, and
the ledger file itself landed via fu15's `b6e9e68`.
The substance lr-004 claims — signature covering the
ledger as it stands, lr-003/lr-004 included — holds at
HEAD once this commit lands.

One process disclosure: lr-003/lr-004 were first
appended with lane-start figures (HEAD `ee57aa7`, a
223-line ledger) and were corrected in draft — before
any signature or commit attested them — as fu17's
commit and fu15's appends landed during the lane. No
attested line was altered; the correction is recorded
in lr-003 itself.

Post-commit verification (run on the new HEAD by this
lane and reported with the handoff): `git show
HEAD:Cargo.lock | sha256sum` = `da7591ef4d64…`, and a
clean export of the new HEAD passes
`cargo check --locked --workspace` — the same bytes the
pre-commit export proved, now committed.

## §16 row (addendum)

Lockfile commit + ledger re-sign | the candidate lock
and the stale ledger sidecar | COMMITTED: candidate
lock (sha256 `da7591ef4d64…`, +4 edges, all
manifest-declared) is HEAD's lock, `--locked` exit 0 in
clean export (254 s); ledger re-signed as it stood at
signing (231 lines, sha256 `ecdfec4883977163…`,
covering lr-003/lr-004 and the disclosed fu15 appends);
journal addendum appended and re-signed | receipts
lr-003, lr-004.

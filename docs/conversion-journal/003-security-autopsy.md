# 003 — Security Autopsy (Phase 0, lane 3)

Date: 2026-11-23 (America/Vancouver) · Actor: phase0-lane3-security-autopsy
Spec: `../../MISSION.md` §§23, 30 · Companion: `SECURITY_TRANSFORMATION.md`

## What the source is, and how it was found

The reference application is **ManyHands** (GitHub: `chanteblais/ManyHands`),
a Next.js + Supabase (Postgres) + Clerk community-organizing app. **Glåüm is
its first and seed community** — `communities` is the tenant table and Glåüm
is seeded as `slug = 'glaum'` (docs/database.md, `communities` section).
The estate contains no copy of it: a prior estate-wide hunt (main, ledger
seq 17863 in `~/ledger/ledger-0001.jsonl`) grepped ~1.2M workspace files,
the ledger, and memory with zero hits, and a Drive name + fullText search
run for this autopsy also found nothing. The app was located on the public
web instead. That prior "no referent" verdict was about the *name* —
the app itself was never in the estate under any name we searched.

## Evidence basis — read this before citing anything below

As of this autopsy the GitHub REST API returns 404 for the repo and raw
file fetches 404 (repo made private, renamed, or moved since the crawl —
state UNKNOWN). The evidence below is the repo's **own documentation at
commit `a18a7f0f6c8791956404ae4eecc4765966fc2184`** (search-index crawl of
2026-10-22), principally `docs/database.md` — the app's schema + migration
register, read in full (1,623 lines). Line citations are to that document.

This matters for claim strength: the register is unusually candid — it
describes its own races, fail-open paths, and public buckets in plain
words, and records the 2026-08-27 security review that fixed two of them.
But it is still the source describing itself. **No fault below was
dynamically reproduced by this lane** (no live deployment access, no local
checkout), so every conversion-ledger receipt for this lane is
`SOURCE_INSPECTED` with the fault noted — none is
`SECURITY_FAULT_REPRODUCED`. Code-level (`lib/*.ts`) line citations were
not obtainable; where a finding rests on the register's description of
code behaviour, it says so.

## Findings

### F-01 — Unknown tenant falls back to Glåüm (tenant fallback string)

§23 class: *Missing/invalid environment or tenant: DENY.* Mission §3 names
the exact anti-pattern: "missing tenant => Cute City."

`lib/community.ts` `getCommunity()` resolves the request host against the
`communities.hosts` array. On no match: **"Unknown host →
`DEFAULT_COMMUNITY_SLUG` env (default `glaum`)"** (docs/database.md:48–49).
An unrecognized host is silently served another tenant's community —
data, theme, membership — instead of being denied. The same shape existed
one layer down during the tenancy migration: migration `074`'s register
note records that "`lib/community.ts` falls back to a synthetic default
community and warns until the table exists" (docs/database.md:1399) —
a missing tenant *table* also produced a tenant, with a warning.

Why possible: tenant resolution returns a community on every path; there
is no code path that returns "no tenant." The default is a string
fallback, not a typed absence.

### F-02 — Service-role authority is the fallback for the scoped data path

§23 classes: *Never give ordinary handlers raw service-role authority*;
*Never convert infrastructure failure into authorization.*

Since migration `076`, scoped tables carry RLS policy `tenant_isolation`
keyed on a `community_id` JWT claim. But the scoped client sends that
per-community JWT only "**when `SUPABASE_JWT_SECRET` is set**
(`lib/tenant-token.ts`); the service-role key (which bypasses RLS) is used
only by `lib/community.ts`, storage, scripts, **and as the fallback when
the secret is unset**" (docs/database.md:27–29). The migration `076`
register note repeats it: "without the secret the app keeps the service
key" (docs/database.md:1380).

So one missing environment variable silently converts every scoped query
from RLS-fenced to RLS-bypassing. Nothing fails; authority *increases*
when configuration is absent. `lib/community.ts` also holds the service
key on the ordinary request path (tenant resolution), by design.

### F-03 — Check-then-mutate race on shift capacity (source-fixed 2026-08-27)

§23 class: *Never check capacity then mutate separately. Use atomic
transactions.*

The source's own register, migration `073_claim_shift_signup.sql`:
"**Security review 2026-08-27.** `claim_shift_signup()` function —
capacity count + signup insert in one advisory-locked transaction,
**replacing the route's racy read-then-insert (two concurrent signups
could both take the last slot)**" (docs/database.md:1402–1405).

Before 2026-08-27, `POST /api/shift-signups` counted occupants and then
inserted as separate steps; the last slot of a capped shift
(`schedule_events.capacity`, docs/database.md:539) could be taken twice.
This is the canonical §23 race, documented by the source itself, and the
source's fix is exactly the Civic OS shape: one atomic claim operation.
Note the fix's own seam: the RPC's execute grant is `service_role` only
(docs/database.md:1403–1404), so the route must hold service-role
authority to call it — see F-02.

### F-04 — Private uploads in a public bucket (source-fixed 2026-08-27)

§23 class: *Never put private uploads in public storage.*

Migration `029_application_files_bucket.sql` created the
`application-files` bucket **public, with a public read policy**, for
attachments to application "File upload" fields (docs/database.md:
1183–1184). Migration `072_application_files_private.sql`, again from
the 2026-08-27 security review: "Makes the `application-files` bucket
**private** + drops the public-read policy — **applicant attachments
were readable by anyone holding the object URL**" (docs/database.md:
1357–1360). The bucket table confirms the window: "Private since
migration `072` (created public by `029`)" (docs/database.md:1101–1102).

Application attachments are personal documents submitted by applicants.
For the life of migrations 029→072 they were world-readable by URL.
Reads now go through `GET /api/apply/file?path=` (owner-or-admin → 60s
signed URL).

### F-05 — Opt-out lookup failure modelled as opt-in (fail-open preferences)

§23 class: *Never model communication opt-out lookup failure as opt-in.
Fail closed for optional communication.*

Twice, verbatim, in the migration register — for migration `056`
(attunement nudge emails): "`getNotificationPreferences` selects the new
column, and **an errored select fails open to all-defaults-ON**"
(docs/database.md:1276–1278); and again for migration `066` (event
reminder emails): "an errored select fails open to all-defaults-ON"
(docs/database.md:1330–1331).

The preference columns default ON (`email_attunement_nudges` default
TRUE, `email_event_reminders` default TRUE), and a *failed lookup* of a
member's preferences is indistinguishable from "member opted in to
everything." A member who opted out, whose preference row errors, gets
emailed. The failure mode is documented as behaviour, not flagged as a
bug — which is precisely why it belongs in this autopsy.

### F-06 — Last-write-wins shared document: the kitchen board (and the config-blob pattern)

§23 classes: *Never use last-write-wins shared documents. Require
revisions.*

The catering kitchen board — the mission §16 example feature — kept its
**entire state as one JSON value in a single `page_content` row**:
keys `catering_kitchen_state` / `catering_kitchen_state_test`,
"Retired 2026-08-26, rows deleted 2026-08-27 (kitchen board extracted
to the All Hands repo…)" (docs/database.md:804–806). Mission §19 records
the same fact from the other side: "Original kitchen collaboration used
a single JSON document." Every collaborator's save overwrote the whole
board; concurrent edits silently destroyed each other; no revision, no
conflict, no history.

The pattern survives the board's departure: the app's configuration
surface is whole-blob JSON in `page_content` rows (`config_member_form`,
`config_attunement_tasks`, `dashboard_layout`, `config_profile_fields`,
…; docs/database.md:787–859), and migration `075`'s note names
"page_content admin save" as one of the upserts switched to the
composite key (docs/database.md:1391–1392) — an upsert of the whole
blob. Last writer wins, structurally, for every admin-edited
configuration document.

### F-07 — Kitchen scope: unknown scope selected the live board

§23 class: *Never default to production.*

The kitchen board kept two state keys — live (`catering_kitchen_state`)
and test (`catering_kitchen_state_test`) — selected by a scope string.
Mission §30 records the failure in the form this project inherited it:
"Unknown kitchen scope selected live… production represented as
fallback string behavior."

Evidence discipline: the two keys and their 2026-08-26/27 retirement are
proven by the source register (docs/database.md:804–806). The fallback
*direction* (unknown → live) is recorded in the mission's example, which
Zack drew from the source's history; the selecting code (`/api/kitchen-list`,
`camp /kitchen.html`) left this repo with the board and was verified 404
at cutover, so this lane could not re-verify the fallback in code.
Finding stands as: mechanism proven, direction mission-recorded,
code-level confirmation **UNKNOWN**.

### F-08 — Infrastructure failure converts to uncapped AI authority

§23 classes: *Never convert infrastructure failure into authorization*;
*Never make AI authority. AI proposes. Kernel authorizes.*

The AI helper's cost ledger is `assistant_usage` (migration `079`).
The register, twice: "If the table is missing the helper warns once and
**runs uncapped**" (docs/database.md:865–867); "without it the helper
logs a warning and **runs uncapped** — but apply before any customer hub
gets the helper" (docs/database.md:1385–1386).

A missing table — a deployment error — silently removes the helper's
daily/monthly turn caps. The failure is a warning log; the behaviour is
unbounded spend against a platform or per-community Anthropic key
(community `settings.assistant.api_key`, docs/database.md:71–73).
Whether the helper also holds mutation tools is beyond this lane's
evidence (docs/ai-helper.md not read); the uncapped-spend conversion is
proven on its own.

### F-09 — Demo mode: guest organizer entry without an account

§23 class: *Never allow unauthenticated mutation.*

Community `settings.demo` (default false): "`true` = open demo
community — **guest organizer entry**, no outgoing email/push, nightly
reset; `lib/demo.ts`. Set by the demo seed, no migration"
(docs/database.md:65–66). A guest —
no account — receives *organizer* entry on any tenant whose settings
JSONB carries the flag.

This is intentional product behaviour (a public demo, seeded as
"Lantern Hollow", reset nightly, mail/push suppressed), and the blast
radius is one flag on one tenant row. It is recorded because Civic OS
must make this shape *impossible to reach by configuration accident*:
in the source, the only thing between a production tenant and
unauthenticated organizer mutation is a boolean inside a JSONB settings
blob that other admin endpoints write. Code-level review of
`lib/demo.ts` was not possible (see evidence basis); severity and exact
capabilities of the guest principal remain **UNKNOWN**.

### F-10 — Context note: tenant isolation is recent, and person-level tables are cross-tenant by policy

Not a fault; the autopsy would mislead without it. RLS was enabled on
every table only at migration `076` (2026-10-16, docs/database.md:
1377–1381) — for most of the app's life, isolation rested on
application code and the service-role client (F-02). Under `076`,
person-level tables (`push_tokens`, `notification_preferences`) carry
policy `app_access` — "`authenticated`, unconditional" (docs/database.md:
25–27): any authenticated principal can reach them across communities
by policy design. Civic OS §3/§28 treats cross-tenant reach as a
boundary violation to be proven impossible, not a policy choice; the
conversion must re-decide this deliberately, not inherit it.

## What was hunted and NOT established

- **Cron route authentication.** `/api/cron/attunement-nudges` and the
  reminder crons exist (docs/database.md:1411–1413); whether they check
  a cron secret could not be established from the crawled docs.
  State: UNKNOWN — a code-level pass is owed if the source is obtained.
- **General unauthenticated mutation outside demo mode.** Member write
  routes are described as gated (`getShiftParticipant`,
  `requireAdmin()`, Clerk `auth()` checks — docs/database.md:573–574,
  185–187; mobile-companion.md "Auth standing rules" reference). No
  ungated protected route was evidenced. Equally, no route code was
  read. State: UNKNOWN, no positive finding.
- **Duplicate side effects / outbox.** One positive pattern worth
  carrying: the reminder and nudge send ledgers make cron sends
  idempotent under double fires via unique keys (docs/database.md:
  1329–1330, 1411–1413) — the source already discovered outbox/ledger
  semantics for email. Not a fault; recorded so the conversion reuses
  the lesson.

## Answers, briefly (§18)

- **What did we encounter?** A well-kept app whose own register documents
  the §23 fault classes in its history — two already fixed by its
  2026-08-27 security review (F-03, F-04), the rest still live at the
  crawled commit (F-01, F-02, F-05, F-06, F-08, F-09).
- **What assumption did the source make?** That a fallback is a kindness:
  unknown host → a tenant, missing secret → a bigger key, failed lookup
  → defaults ON, missing table → uncapped. Every fault above is a
  fallback pointed the wrong way.
- **Why is it domain-specific?** It isn't — that's the point. None of
  these faults mention festivals. They are what a capability kernel
  exists to make unrepresentable.
- **What is the generic primitive?** Per finding, in
  `SECURITY_TRANSFORMATION.md`: typed tenant context (absence = Deny),
  capability-bound storage clients, atomic claim operations, private-by-
  default object storage, fail-closed preference reads, revisioned
  entities instead of shared documents, explicit scope enums.
- **Did an organelle already exist?** Lane 4's map (005) says the
  classes exist: kernel authorization FITS, storage / object storage /
  messaging ADAPTER, identity ADAPTER (canonical principal missing).
  The transformation entries name the enforcing class per finding.
- **What code was actually necessary?** None in this lane (Phase 0,
  read-only autopsy).
- **What failed?** Source acquisition: the repo is not in the estate and
  its API is 404 today; the autopsy ran on the repo's own register via
  the crawl cache. Code-level verification of `lib/community.ts`,
  `lib/tenant-db.ts`, `lib/tenant-token.ts`, `lib/demo.ts` remains owed.
- **What did the tests prove?** Nothing yet — no Civic OS code exists.
  Every `SECURITY_TRANSFORMATION.md` entry is STATE: UNKNOWN until its
  named test exists and passes.
- **What remains Unknown?** F-07's fallback direction at code level,
  F-09's guest-principal capabilities, cron authentication, and every
  target invariant's enforcement.

## Receipts

Conversion-ledger events `secaut-001`…`secaut-011` appended to
`../../conversion-ledger.jsonl` (all `SOURCE_INSPECTED`; no
`SECURITY_FAULT_REPRODUCED` was emitted — nothing was reproduced).
Source hash of record: repo commit
`a18a7f0f6c8791956404ae4eecc4765966fc2184`.

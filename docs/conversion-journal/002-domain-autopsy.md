# 002 — Domain Autopsy (2026-11-23)

Lane: Phase 0, lane 2 of 4 (domain autopsy). Spec: `../../MISSION.md`
§§13–16. Sibling lanes: 001 source census, 003 security autopsy,
005 organelle map (landed 2026-11-24T02:58Z).

## What the source actually is

The mission names the reference app "Glåüm". Glåüm is not the
software. **Glåüm is tenant 1.** The software is **ManyHands**, a
community-organizing web app by Chanté Blais:

- Repo: `github.com/chanteblais/ManyHands`, pinned commit
  `a18a7f0f6c8791956404ae4eecc4765966fc2184` (the commit both
  crawler-indexed docs carry).
- Stack: Next.js (App Router, API routes + `lib/` server logic),
  Supabase (Postgres + Storage), Clerk authentication, Resend email,
  FCM push, Vercel Cron. Migrations `001`–`079`.
- Glåüm is seeded as `communities.slug = 'glaum'`; its gathering is
  "What If 2026", an annual camp/festival (America/Vancouver).
  "The Many Hands of Glåüm" is the community's own name for itself
  (glaum.ca); "Many Hands" is also Glåüm's in-app term for the
  member directory.

### Evidence base and coverage (stated, per claim discipline §36)

- **Read in full:** `docs/database.md` (1,623 lines, crawler copy of
  2026-10-22) — every table, every `page_content` config key, every
  migration `001`–`079` — and `docs/mobile-companion.md` (338 lines,
  crawler copy of 2026-10-19). These two docs are unusually complete:
  the schema doc names the `lib/` module, API route, or component
  behind nearly every concept, which is what the source-files column
  below is built from.
- **Not read:** the source tree itself. The repo answers 404 today
  (it was public at crawl time; it is private or renamed now), the
  estate holds no copy (estate-wide filename/content hunt 2026-11-23:
  no Glåüm/ManyHands referent; this lane re-ran the Drive inventory
  name search — 96,825 rows, exact `glaum` = 0 hits, fuzzy hits all
  false positives), and the `gh` PAT is dead. **source_LOC is
  therefore UNKNOWN for every row** and is recorded as such, not
  estimated. If the census lane (001) recovers a source copy, this
  autopsy needs a delta pass for code-only concepts the docs never
  mention; the table below is complete for everything the schema and
  the mobile direction doc evidence.
- Not searched: the repo's other docs (`features.md`,
  `architecture.md`, `shared-resources.md`, `radio.md`,
  `tenancy-design.md`, `generalizability-log.md`, …) — referenced by
  the two read docs, not crawler-indexed, unreachable while the repo
  is 404. Named here so the gap is explicit.

## The headline finding

The source's core domain assumption is not "festival". It is:

> **One community = one annual camp.**

The camp is baked into table names (`camp_signups`), config keys
(`config_event_start_date/end`), vocabulary (camp dues, "find at
camp", `membership_type` = "Camping on site / staying nearby /
visiting socially"), and a singular `communities.event_name` field
whose own comment reads "Interim until Event is a first-class
object". Nearly every organizing mechanic in the app — shifts,
attunement, dues, resources, lead-ups — is scoped to that one
recurring gathering. Civic OS decomposition consequence: the camp
becomes an Event series / Project inside a Tenant; the community
outlives any single gathering. Most rows below are this one
assumption wearing different clothes.

Second finding: **the source has already done much of this
autopsy's work on itself.** Migration `025` renamed five
Glåüm-specific columns to generic ones (`glaum_acceptance` →
`community_acceptance`, `draws_to_glaum` → `draws_to_community`, …).
Migrations `077`/`078` folded `departments` into `roles`. Migrations
`074`–`076` bolted tenancy on at the end — the exact sequence
mission §3 forbids, done by the source itself in Sep–Oct 2026,
including a transitional `platform_default_community_id()` default
("missing tenant ⇒ Glåüm") that `075` later removed. One default
survives: unknown request host still falls back to
`DEFAULT_COMMUNITY_SLUG` (default `glaum`). Handed to 003.

Third finding: **the mission's own §16 example feature is gone.**
The kitchen shared shopping board (`catering_kitchen_state`) was
extracted out of this app into a sibling repo ("All Hands") on
2026-08-26/27; its rows were deleted and `/kitchen.html` +
`/api/kitchen-list` verified 404. The source performed one manual
domain extraction before we arrived. Its generic shape survives
here as the resources system (rows 31–34 below), which is the
§16 decomposition (ResourceNeed / ResourceOffer /
ResourceCommitment / derived totals) already implemented by the
source in everything but name.

## Mapping table (§16 columns)

Columns owned by later lanes are marked `—` rather than invented:
`existing_organelle` / `reuse_percentage` belong to 005 and the
conversion phases; `target_*_LOC`, `tests_added`,
`security_faults_removed` do not exist yet in Phase 0.
`source_LOC` is UNKNOWN throughout (see evidence base). Receipt ids
are the `autopsy-*` events in `../../conversion-ledger.jsonl`.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | verdict |
|---|---|---|---|---|---|
| 1 | Community (tenant row) | `communities` (mig 074); `lib/community.ts`, `lib/tenant-db.ts`, `lib/tenant-token.ts` | Host header ⇒ tenant; unknown host defaults to Glåüm | Tenant + TenantBoundary + TenantConfiguration | IDENTIFIED (autopsy-002) |
| 2 | Person identity (`members`) | `members` (037); `lib/members.ts` | One row per person; identity = Clerk account | Person + IdentityBinding | IDENTIFIED (autopsy-003) |
| 3 | Clerk binding + dev→prod ID remap | mig 059; `scripts/migrate-clerk-to-prod.mjs` | Identity provider is Clerk, forever | IdentityBinding (provider-neutral, rebindable) | IDENTIFIED (autopsy-004) |
| 4 | Camp application | `applications`; `config_member_form`; `lib/form-config.ts`; `POST /api/apply` | Joining = applying to one camp, on paper-form fields (vehicle, structures, space requirements) | FormDefinition + FormRevision + Submission + ReviewDecision | IDENTIFIED (autopsy-005) |
| 5 | Application review flow | `applications.status`, `reviewed_by/at`, `admin_notes` | An admin approves people into the camp | ReviewDecision on Submission; approval mints Membership | IDENTIFIED (autopsy-006) |
| 6 | Volunteer signup | `volunteers`; `config_volunteer_form` | Non-member helpers are a second-class person table, duplicating identity columns | Person + Membership (volunteer class); no second person table | IDENTIFIED (autopsy-007) |
| 7 | Membership status gate | `members.status` (`pending/approved/rejected/cancelled`) | Status lives on the person row, mirroring the application | Membership lifecycle state | IDENTIFIED (autopsy-008) |
| 8 | Suspension | `members.suspended_*` (063); `lib/suspension.ts` | Pausing attendance releases every commitment but keeps read access | Membership suspension state + release of Assignment / ResourceCommitment | IDENTIFIED (autopsy-009) |
| 9 | Join access (open / invite + token) | `communities.settings.join_*`; `lib/joining.ts`; `POST /api/join` | A secret URL token is the invite | TenantPolicy + CapabilityGrant (scoped, expiring invite) | IDENTIFIED (autopsy-010) |
| 10 | Roles registry | `roles`; `camp_signups.role_id` | A role is a claimable camp job with capacity | Role (named capability bundle, §6) | IDENTIFIED (autopsy-011) |
| 11 | Role claim + per-role approval | `camp_signups.role_approval_status` (009) | Claiming a role is itself reviewed | Assignment + ReviewDecision | IDENTIFIED (autopsy-012) |
| 12 | Role suggestions | `role_suggestions` (017); `/api/role-suggestions` | Members propose new jobs; admin approves into the registry | Submission + ReviewDecision producing a Role | IDENTIFIED (autopsy-013) |
| 13 | Admin / poll-manager flags | `members.role`, `members.can_manage_polls` (074); `lib/admin-auth.ts`, `lib/poll-auth.ts` | Authority = two booleans on the person row | CapabilityGrant (scoped capabilities, not flags) | IDENTIFIED (autopsy-014) |
| 14 | Groups | `groups`, `group_members` (030, 033); `lib/groups.ts` | Crews are admin-assigned contribution buckets | Organization + Membership | IDENTIFIED (autopsy-015) |
| 15 | Group collections | `group_collections` (042–044); `lib/group-collections.ts` | The container above groups is organizer-named ("Contributions", "Guilds", "Committees") with single/multi selection semantics | Organization grouping via Relationship; selection rule = TenantPolicy | IDENTIFIED (autopsy-016) |
| 16 | Group governance (join_policy, visibility, self_join) | `groups.join_policy/visibility` (033); `group_collections.self_join` (044) | Three separate flags grew at three layers for one idea: who may join / see | VisibilityPolicy + TenantPolicy on Organization | IDENTIFIED (autopsy-017) |
| 17 | Shift obligation on role/group | `roles/groups.required_shift_type_id + required_shift_hours` (046) | Holding a role or crew seat means owing hours of a shift kind | WorkOrder obligation bound to Role / Membership | IDENTIFIED (autopsy-018) |
| 18 | Schedule events | `schedule_events`; `lib/schedule-days.ts` | The program of one camp: day labels derived from one event range | Event + Schedule | IDENTIFIED (autopsy-019) |
| 19 | Recurrence (per-night occurrences) | `schedule_events.recurrence_days` (057); `member_shift_signups.occurrence_date` (064); `lib/shift-occurrences.ts` | A recurring shift is an authoring convenience; each night is a real shift | ScheduleOccurrence | IDENTIFIED (autopsy-020) |
| 20 | Shift types registry | `shift_types` (046); `lib/shift-colors.ts` | Kinds of work (Setup, Teardown, Service) are a tenant vocabulary, deliberately requirement-free | TenantConfiguration vocabulary over WorkOrder / ScheduleOccurrence | IDENTIFIED (autopsy-021) |
| 21 | Shift signup (capacity hold) | `member_shift_signups`; `claim_shift_signup()` (073); `/api/shift-signups` | A hold is a row; capacity enforced by an advisory-locked RPC after a race was found | Assignment + Reservation (atomic capacity claim) | IDENTIFIED (autopsy-022) |
| 22 | Participation lead | `member_shift_signups.role` (048); `schedule_events.needs_lead` (049) | Leading is an offer made at signup time, dies with the signup | Assignment with lead Role | IDENTIFIED (autopsy-023) |
| 23 | Mandatory event + acknowledgement | `schedule_events.participation_type='mandatory'`, `requires_ack` (045) | Some program items are for everyone, and attendance is acknowledged | Event + Assignment-acceptance (ack) | IDENTIFIED (autopsy-024) |
| 24 | Lead-up gatherings | `lead_up_events`, `lead_up_event_rsvps` (039–041) | Pre-camp planning sessions are deliberately *not* camp machinery — a separate table to escape it | Event + Reservation (RSVP); the separation is presentational, not semantic | IDENTIFIED (autopsy-025) |
| 25 | Event RSVPs | `event_rsvps` (028) | "I'll be there" is a headcount row | Reservation | IDENTIFIED (autopsy-026) |
| 26 | Event date range | `page_content.config_event_start_date/end`; `lib/camp-event.ts` | One start and one end date define the world | Schedule bounds on an Event series (TenantConfiguration until Event is first-class) | IDENTIFIED (autopsy-027) |
| 27 | Attunement checklist | `config_attunement_tasks`; `lib/attunement.ts`, `lib/shift-attunement.ts` | Readiness = a derived checklist (role held, hours owed, photo, dues) over member facts; nothing stored | Derived projection over Membership + Assignment obligations + Profile; task defs = TenantConfiguration | IDENTIFIED (autopsy-028) |
| 28 | Member facts | `lib/member-facts.ts` (`buildMemberFacts`) | Every derived display/eligibility value computed from rows, in one place | Profile (derived values) | IDENTIFIED (autopsy-029) |
| 29 | Attunement nudges | `attunement_nudges` (056); `/api/cron/attunement-nudges` | A cron emails members with outstanding items, on an admin cadence, opt-out on preferences | Automation (AutomationPrincipal + schedule + run receipt) + NotificationPreference | IDENTIFIED (autopsy-030) |
| 30 | Event reminders + confirmations | `event_reminders_sent` (066) | Day-before / morning-of emails, deduped by a ledger table whose UNIQUE is the lock | Automation + NotificationPreference; send ledger = AutomationRun receipts | IDENTIFIED (autopsy-031) |
| 31 | Resource lists | `resource_lists` (051, 052, 070); `lib/resources.ts` | A named board of gear for the camp; stewardship by group/role is display-only | Resource collection (Entity grouping); steward = Relationship | IDENTIFIED (autopsy-032) |
| 32 | Resource need | `resources.quantity_needed` (051) | A need is an item with a target quantity | ResourceNeed | IDENTIFIED (autopsy-033) |
| 33 | Open resource offer | `resources.offered_by`, NULL target (053) | A member listing unlisted gear is the same row with the target removed | ResourceOffer | IDENTIFIED (autopsy-034) |
| 34 | Resource claim | `resource_claims` (051) | "I'll bring N" — the claim *is* the confirmation; totals always derived, never stored | ResourceCommitment; totals = InventoryObservation (derived) | IDENTIFIED (autopsy-035) |
| 35 | Conversations + messages | `conversations`, `conversation_participants`, `messages` (022, 033); `lib/conversations.ts` | A thread is direct (pair key) or group-bound; group access is derived from group membership, never stored separately | Conversation + Message; group thread = Conversation bound to Organization | IDENTIFIED (autopsy-036) |
| 36 | System / welcome notes | `messages.visible_to`, sender `'system'` (071) | A private note only one member sees, authored by "the system" | Message + VisibilityPolicy (single-recipient) + AutomationPrincipal as author | IDENTIFIED (autopsy-037) |
| 37 | Announcements | `announcements` (020) | Admin posts updates to all approved members, with pin + expiry | Announcement | IDENTIFIED (autopsy-038) |
| 38 | Radio (curated feed) | `radio_events` (061); `lib/radio.ts`; `config_radio` | An editorial feed of moments ("would the average member care?") — explicitly *not* an audit log; Now/Up-next derived at read | Announcement stream (curated) + derived projection; source toggles = TenantPolicy | IDENTIFIED (autopsy-039) |
| 39 | Shoutouts | `shoutouts` (031); `app/ShoutoutWidget.tsx` | Members post 1–250-char public notes to the dashboard | Announcement (member-authored) | IDENTIFIED (autopsy-040) |
| 40 | Bell notifications | `user_notifications` (017), `admin_notifications` | One concept split into two tables by audience | Message to a system inbox; audience = recipient scope | IDENTIFIED (autopsy-041) |
| 41 | Notification preferences | `notification_preferences` (026, 056, 066) | Per-person channel opt-outs; person-level, deliberately not tenant-scoped | NotificationPreference | IDENTIFIED (autopsy-042) |
| 42 | Push tokens | `push_tokens` (062); `lib/push.ts`; `POST /api/push/register` | A device token is a delivery endpoint owned by a person | IdentityBinding (device) + notification channel endpoint | IDENTIFIED (autopsy-043) |
| 43 | Polls + votes | `polls`, `poll_votes` (024); `members.can_manage_polls` | Dashboard polls; changing your answer deletes and re-inserts votes | FormDefinition (single question) + Submission with replace semantics | IDENTIFIED (autopsy-044) |
| 44 | Page content + config store | `page_content` (018); `lib/site-config.ts`, `lib/theme.ts` | Copy and all platform configuration live in one key-value table | Page (copy) + TenantConfiguration (the `config_*` keys) | IDENTIFIED (autopsy-045) |
| 45 | Profile field registry | `config_profile_fields`; `member_profiles` (037); `lib/profile-fields.ts` | Profile shape is admin-defined; `public` flag decides directory visibility | ProfileFieldDefinition + Profile + VisibilityPolicy | IDENTIFIED (autopsy-046) |
| 46 | Public profile curation | `applications.public_bio/public_skills` (036) | What the directory shows is curated separately from what admins were told | Profile + VisibilityPolicy (member-curated projection) | IDENTIFIED (autopsy-047) |
| 47 | Distinctions (Cabinet of Distinctions) | `config_distinctions`; `member_distinctions` (038); `lib/distinctions.ts`, `lib/distinction-awards.ts` | Medals are *derived, never stored* — rules over member facts — except manual grants, which are stored | Facts → Profile; manual grant → Entity award record. **Residue:** the rule-evaluation engine has no §13 home — flagged for 004 | IDENTIFIED-WITH-RESIDUE (autopsy-048) |
| 48 | AI assistant (hub helper) | `communities.settings.assistant`; `assistant_usage` (079); `lib/assistant/*` | An organizer-facing AI with per-tenant key, turn caps, and a usage ledger; "if the table is missing the helper runs uncapped" | AutomationPrincipal with CapabilityGrant constraints; usage ledger = metering receipts (§24: AI proposes, kernel authorizes) | IDENTIFIED (autopsy-049) |
| 49 | Modules (hub feature toggles) | `communities.settings.modules`; `lib/modules.ts` | Features switch off per community | TenantConfiguration | IDENTIFIED (autopsy-050) |
| 50 | Demo community mode | `communities.settings.demo`; `lib/demo.ts` | A seeded fake community: guest entry, no outgoing mail, nightly reset | TenantConfiguration + Automation (reset run) | IDENTIFIED (autopsy-051) |
| 51 | Theme / brand / badge | `communities.theme`; `lib/theme.ts`; `/api/badge` | Look, tagline, hero, badge art are per-community data | TenantConfiguration (presentation only; §4 — presentation chooses the noun) | IDENTIFIED (autopsy-052) |
| 52 | File uploads (avatars, application files, icons) | Storage buckets `avatars`, `application-files`, `group-badges`, `schedule-icons`, `lead-up-images`; `lib/tenant-db.ts` `objectPath()`, `lib/application-files.ts` | Objects namespaced `<community_id>/…`; one bucket private, the rest public | Object storage under TenantBoundary; private files stay private (§23) | IDENTIFIED (autopsy-053) |

## Rejected as domain-only (DOMAIN_CONCEPT_REJECTED)

| # | concept | where it lives | reason |
|---|---|---|---|
| R1 | Camp dues | `config_dues`; `members.dues_*` (067–069); `lib/dues.ts`; `/dues`, `/api/dues/report` | Money owed to the org has **no §13 primitive** — §13 models resources, not payments. The *pattern* (self-report → admin confirm) is generic ReviewDecision and is captured in row 5's machinery; the money semantics (fixed/sliding amounts as free text, e-transfer) are festival finance. DOMAIN-ONLY until a payments primitive is deliberately proposed to 004 — not smuggled in as a Resource. (autopsy-054) |
| R2 | Kitchen board | `page_content` keys `catering_kitchen_state*` — **retired 2026-08-26, rows deleted** | Already extracted by the source into the sibling "All Hands" repo; not present in this source to convert. Its generic content is rows 31–34. Recorded so the §16 example is not double-counted as a conversion win. (autopsy-055) |
| R3 | `shrimp_relationship` and the camp-paper fields (vehicle, structures, space_requirements, rideshare, `find_at_camp`) | `applications` columns | Tenant *content*, not concepts: they ride the generic form machinery (row 4) as field instances. The shrimp question is a Glåüm in-joke; it belongs in Glåüm's FormDefinition, not in a kernel. (autopsy-056) |
| R4 | "Attunement" as a word; "Many Hands" directory naming; hands-pillar vocabulary | `lib/attunement.ts` naming; nav labels; `generalizability-log.md` (referenced) | Terminology, per §4: presentation chooses the noun. The mechanism is row 27; the name is Glåüm's spirituality (glaum.ca: "the state of perfect attunement between self and all") and stays with the tenant. (autopsy-057) |
| R5 | What If 2026 itself; the camp date range as a world definition | `communities.event_name`; `config_event_*` | Tenant content: one Event/Project instance and its Schedule. The *assumption* that it defines the world is the headline finding above; the instance itself is data. (autopsy-058) |
| R6 | Departments (historical) | `departments` table (005), dropped by 077/078 | Already rejected by the source itself: an Organization layer that collapsed into Role with no loss (29 roles, 49 signups intact). Evidence that source-side flattening works; nothing to convert. (autopsy-059) |

## §18 questions, answered for this entry

- **What did we encounter?** A mature, well-documented community app
  whose author was already generalizing it (tenant retrofit, column
  renames, a `generalizability-log.md` we could not read). 52 mapped
  concepts, 6 rejections.
- **What assumption did the source make?** One community = one camp
  (headline); identity = Clerk; authority = two booleans; the
  database is the integration point (join-in-JS everywhere, no FKs
  across the person boundary).
- **Why is it domain-specific?** The mechanics are generic
  organizing; the coupling is in names, in the singular event, and
  in form fields that encode one festival's paper application.
- **What is the generic primitive?** Per row, §13. §13 covered
  everything except money (R1) and the distinction rule engine
  (row 47 residue).
- **Did an organelle already exist?** Not this lane's question —
  005's map is landed and the semantic map (004) joins the two.
- **What code was actually necessary?** None. Phase 0 is reading.
- **What failed?** Source-tree access (repo 404; no estate/Drive
  copy). LOC columns are UNKNOWN as a direct consequence — the
  §21/§22 metrics cannot start until a source copy exists.
- **What did the tests prove?** No tests in this lane; nothing to
  claim.
- **What remains Unknown?** source LOC per feature; concepts that
  live only in code (crons beyond the two documented, the assistant's
  tool surface, Radio's copy builders); whether `features.md` /
  `architecture.md` name concepts the schema doc omits (four tables
  — `event_rsvps`, `event_reminders_sent`, `notification_preferences`,
  `group_choices` — have no schema section and are evidenced only by
  migrations and prose).

## Hand-offs

- **To 001 (census):** the source is `chanteblais/ManyHands`
  @ `a18a7f0f`; if a full source copy surfaces, this autopsy takes a
  delta pass and the UNKNOWN LOC columns get filled.
- **To 003 (security):** unknown-host ⇒ Glåüm fallback
  (`DEFAULT_COMMUNITY_SLUG`); preference selects that "fail open to
  all-defaults-ON" (migrations 056/066 prose) against §23's
  fail-closed rule; service-role key as fallback when
  `SUPABASE_JWT_SECRET` is unset; assistant "runs uncapped" when
  its usage table is missing. All observed in the schema doc; the
  autopsy is theirs.
- **To 004 (semantic map):** two genuine gaps in §13 — payments
  (R1) and a derived-award rule engine (row 47). Everything else
  mapped onto §13 as written.

Receipts: `autopsy-001` (SOURCE_INSPECTED) + `autopsy-002..059` in
`../../conversion-ledger.jsonl`.

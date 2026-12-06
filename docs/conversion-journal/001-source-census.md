# 001 — Source Census (2026-11-24)

Lane: Phase 0 lane 1 (source census). Mission §§16–18.
Actor: phase0-lane1-source-census. Receipts: census-001…census-005
in `../../conversion-ledger.jsonl`.

## Verdict — the reference application, identified

The reference community application is **ManyHands**, the member
platform of the **Glåüm** community, built by Chanté Blais
(GitHub `chanteblais`).

- Repo: `github.com/chanteblais/ManyHands`
- Pinned commit (last publicly indexed state):
  `a18a7f0f6c8791956404ae4eecc4765966fc2184`
- The community's own words for the relationship: *"Glåüm is
  tenant 1"*; *"Many Hands is Glåüm terminology — hands-pillar
  naming for the directory"*; the tenant table seeds
  *"Glåüm … as `slug = 'glaum'`"* (ManyHands `docs/database.md`,
  `docs/mobile-companion.md` at the pinned commit).
- Glåüm itself: a real intentional community — tenets, policies,
  "The Many Hands of Glåüm" — public face at `glaum.ca`
  (repo `chanteblais/glaum`, censused byte-for-byte in Tier A).

### Access state — read this before citing any number below

The ManyHands repo **no longer resolves**: GitHub API
`GET /repos/chanteblais/ManyHands` → 404, codeload tarball → 404,
git clone → auth failure against a nonexistent repo (all verified
2026-11-24T03:0xZ). It was public when the search index crawled it
(docs crawled 32–35 days before this census). It is not in
Software Heritage (both case variants checked), not in the
Wayback Machine (availability API: no snapshots; CDX service
offline at check time), and **no copy exists in the estate or in
Drive** (coverage statement below).

Consequence, stated plainly: **a byte-level census of ManyHands
itself is currently impossible.** This entry therefore has two
tiers and never mixes them:

- **Tier A** — full byte census (bytes + sha256 + LOC) of the one
  Glåüm source artifact that is retrievable: `chanteblais/glaum`
  (the glaum.ca site), tarball of `main` fetched 2026-11-24,
  extracted at `~/workspace/civic-os/scratch/glaum-main/`.
- **Tier B** — an evidence inventory of ManyHands built only from
  its own documentation at the pinned commit
  (`docs/database.md`, `docs/mobile-companion.md`, as preserved in
  the search index) plus the sibling lanes' line-cited readings of
  the same documents (002, 003). Every Tier B claim names its
  document. ManyHands total LOC / file count: **UNKNOWN** —
  unmeasurable while the repo is dark, and not estimated here.

## How it was found (and why the earlier hunt missed it)

A prior estate hunt (2026-11-23, ledger seq 17863 in the main
ledger) concluded "GLAUM has no referent in the estate": ~1.2M
workspace files content-grepped, filenames, ledger, memory — all
for the ASCII string `glaum`. That verdict was correct *about the
estate* and is confirmed by this census (below). What it could
not find is that the referent lives outside the estate: the name
is spelled **Glåüm** (diacritics defeat the ASCII pattern), the
code lives under the product name **ManyHands**, and the owner is
a third party (`chanteblais`), not Zack's account
(`user:mfspxz` + `glaum` on GitHub = 0 repos).

Identification chain, in order:

1. Estate filename sweep (all depths): only
   `~/workspace/goals/glaum-on-cutecity-cc/` (the goal shell,
   empty briefs) and one false positive — a compiler object under
   `restored/shambhala/target/` whose hash fragment contains
   "glaum".
2. Drive name search (96,825-row inventory, exact + token +
   fuzzy, spellings glaum/glåüm/gläum/glaeum): zero real hits;
   fuzzy returns only distance-2 noise (album, CLAIM, xml…).
3. Drive fullText: `Glåüm`/`gläum` → 0 files; `glaum` → 1 JPEG
   (OCR noise); `ManyHands` → only ordinary-words hits in PDFs.
4. Web search: the ManyHands docs identify themselves —
   *"('Many Hands' is Glåüm terminology…)"*,
   *"Glåüm is seeded as slug = 'glaum'"*. Case closed.

## Tier A — `chanteblais/glaum` (glaum.ca site), byte census

Retrieved: codeload tarball of `main`, 2026-11-24. Repo created
2021-12-20, last push 2025-10-17 (GitHub search API). CNAME:
`glaum.ca`. Stack: static site — Jekyll (`_config.yml`) + hand
HTML, Tailwind (`tailwind.config.js`, `docs/css/output.css`),
Bootstrap + jQuery (vendored), Font Awesome (vendored).

Totals: **73 files, 39,735,594 bytes, 12,276 LOC** (text files;
binary LOC = n/a). First-party subset (site HTML/CSS/JS + config,
excluding vendored libraries and images): **17 files, 142,775
bytes, 2,494 LOC**. The bulk of the bytes is photography
(`docs/img/`, ~35 MB).

| path | bytes | sha256 | LOC |
| --- | ---: | --- | ---: |
| .gitignore | 28 | b1fc5fadd2995f6ce717aab869f96a6d21c1fcc4a0809afea5fada8e506eb731 | 3 |
| .prettierignore | 528 | 50f1a5fbbca8bed9fd2877612132283505bf7e14a04d835177fe274cd66b3aa5 | 50 |
| .prettierrc | 222 | be9acc95f326c071f9d1f30a088a134ceddbcb412aef9699c7f6f4da8a18be09 | 11 |
| CNAME | 8 | 790d900ebb92ae9b671a2546cb3daa3e387c4afa0b4efb0c38e3bbbebba4a445 | 1 |
| README.md | 0 | e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 | 0 |
| _config.yml | 27 | 1ce90d0011b941991eeacc1cd0fcf695e290b2405e59be56a7f2c1b256966b46 | 1 |
| package.json | 451 | 6ee1d1f75ae15c459ec3b838c4397a126723e917693f0109a89f7ed42729061e | 19 |
| tailwind.config.js | 113 | 9c7127911a43347b6186e4a47ee539843cd37978e6603bb8114bf767ef8bff7c | 9 |
| yarn.lock | 19381 | 6a1816520226b75510f29fe0fbfaf6ce2a8094ad48726d61c1ff8aed7ced555a | 425 |
| docs/PERFORMANCE.md | 2347 | c5d3812d902fdd955680a739e9e87fc1a3ed026f61a9f9ee5ed9f0a6e80cf3f4 | 64 |
| docs/about.html | 8249 | 6912bb8863dd5e2e02ae88e9d7629df43af884b0396f93e059bcda99f1a3059a | 128 |
| docs/codex.html | 8407 | 63c01127f6935710a641539e948550c1e642a78672c208b91d204311c14e69ea | 137 |
| docs/contact.html | 5810 | ac5b4dd3aab072683a8066a74c7cf8994d558304747f137a041b20fd7a1a4075 | 114 |
| docs/index.html | 66647 | 9c26de944cbdb9d601fc2e60d7c57a19dfad1643d3ded3ebfe5235be8cb3d07a | 305 |
| docs/participate.html | 7542 | 518299abafe093a0025334ead009ad10be21370258ff96aeb66a838aa44ed681 | 146 |
| docs/services.html | 6481 | 463d4865d24b72626d0a962025b08d23e7c6f2c54252999d4aaa2e604266d812 | 123 |
| docs/structure.html | 10302 | f5abde5990ba65059c685c57ea545f3a6dd6a407f7fd44b234d1cf98cb3a3c01 | 190 |
| docs/css/bootstrap.min.css | 159522 | 6718d4a32cdef0a74967c9f0b0e85b7872b4cb40459f210c9f901c7de2804428 | 7 |
| docs/css/glaum.css | 11544 | e4cf8d3d3d6004682f55407307fe4ab2c52255b3d41ad2ccde4019976b409446 | 565 |
| docs/css/output.css | 10504 | ccba24c741929ea80b592ce181730c181c5aa1897cd2654879849190161f3dbd | 559 |
| docs/css/templatemo-diagoona.css | 6869 | 54f6d38281ecd1c79a9c63ef66fd3ca2ea5de0286d4ccd262cc75bc959f20dc0 | 340 |
| docs/css/fonts/tokyodreams_1-webfont.woff | 21900 | 7dc916e1954f74a582b4e09c89113ce6571d9c0b25f922f747da9a4347beb0f9 | n/a |
| docs/css/fonts/tokyodreams_1-webfont.woff2 | 17244 | 01948504b6e2db41e0c5698fefe2b7b958a02035acabf15201ec9bfa484245d5 | n/a |
| docs/css/fonts/TokyoDreams/TokyoDreams.otf | 51464 | e603bf09023720753b1bb5667ffd7560b12449921ebe9b58780eb0e2a516c6eb | n/a |
| docs/img/Glaum-Logo-Purple-Accent.png | 212997 | 972c420e081405ef035dbda3104256429bc32ed8a22f028ca3615561609c960d | n/a |
| docs/img/about.png | 2018864 | fbd17a2c9c03c4a75933ebe683204bea87900e81c61d621782697122b92a5b5a | n/a |
| docs/img/about2.png | 3165163 | 096022815256468cebf49a19fa15e690c665510cc653e20b4fa9bc1823a65d6a | n/a |
| docs/img/codex.png | 1473675 | 0145a6c98fb62db1b38669f5baa5893d1768b8511575df2a961ffb91b52dcd87 | n/a |
| docs/img/cover.png | 3030228 | 3b241bb36bf49968e16d67502d7da969edb9428548fc7f4afc4aeef05662d112 | n/a |
| docs/img/cover2.png | 3030291 | 560615481363d7c27e7d14141300a81748055a63fa0738d3f98f04593a37d297 | n/a |
| docs/img/family.jpg | 953425 | 6dc1e6b95a6a5f4688dc2ac09937438d65e314801028fb3b9bf7925eada19f13 | n/a |
| docs/img/family.png | 3376880 | d49113469d22278ee418e2845abab76869b668c362496e132bd4bf7b16f2a448 | n/a |
| docs/img/favicon.ico | 15086 | 1b4213528a08db07a6cd3d2c8cfbef9cf0ad15601658ec0eaf852d5b4487f993 | n/a |
| docs/img/glaumville.png | 3548934 | bdb4b80788f66fb24674222e943a2faf612154c0a81d2f1808870848b144e5f9 | n/a |
| docs/img/homepage.png | 1819660 | ce61670d00b91ef8529cd33544e885aeef46f30f838cb6dc4c50965603d60e5c | n/a |
| docs/img/participate.png | 2470957 | 114ac0fe155baadba632faaf00806dcc3203e9333c73b80754f2c8198b86ff14 | n/a |
| docs/img/purple.jpg | 36093 | ad5ff48fd6fb146d384ecc747b586d07db8f52afe18bca6ec3682518a6096cf8 | n/a |
| docs/img/purple2.jpg | 6745 | 69160021660c2dae22b469eb64ca565a9a345ff26febf78ca23233300eba8b32 | n/a |
| docs/img/purple3.jpg | 6457 | 251284ee4faf13a90bb0127b73a193df992754f0cd23111ef62ced496bf532c6 | n/a |
| docs/img/services-1.jpg | 3656 | 43cb0b0a1260fb271d5a66a5b025e8ae9837f8db9892d3e91fc81f487a2f5634 | n/a |
| docs/img/services-2.jpg | 4974 | 7dcf5ac7cefa0318baa4830416a9df16ba26708f879335a25e2f7bd8eed49631 | n/a |
| docs/img/services-3.jpg | 4468 | c0d85c137267b61b054d749d3f00dba077084128bfc5214b8298a4df28604036 | n/a |
| docs/img/space.png | 2511789 | b411e5cc3f7d35279bebc3e864655dd8bd7a0b5a53724810a3d139746170eb7a | n/a |
| docs/img/structure.png | 2689665 | b0a2d8215abff657b028d49ba738c719f006960c79de2628c2c95c26112b064b | n/a |
| docs/img/testimonials.jpg | 191147 | bdda6c819b6a81764d7e10c1fb836a5cc61349b837f0bbd5dfcc996c389c4908 | n/a |
| docs/img/testimonials.png | 849003 | 93c397a2afe2ad0972d105a5722028ea82bef12bf86c010c06922206716daea5 | n/a |
| docs/img/text_box.png | 2429710 | 1d79ad8eea0f70bef73e174b51a094688ad721f1b35ef43ac3da1753f1b6a290 | n/a |
| docs/img/optimized/about-mobile.jpg | 1151402 | 3f0790afb640dbbb1ae898248a71b12bf029786ded38be31727fb0e73338b6dc | n/a |
| docs/img/optimized/about.jpg | 241745 | 5d858c20ab889bdcd1077fb99752e156dbfd4af6f32a34dfa078f42d4f3e1e63 | n/a |
| docs/img/optimized/cover-mobile.jpg | 792982 | 8637174b1df7672be680f63d30f6a88ce56a8c8546aa83aac0b51bdf248995ff | n/a |
| docs/img/optimized/cover.jpg | 303990 | d08b5dfd38ac7dfc3f733afff76b7ce20c6fa6623995704ef073f4b5ed19f653 | n/a |
| docs/js/bootstrap.min.js | 60010 | 5aa53525abc5c5200c70b3f6588388f86076cd699284c23cda64e92c372a1548 | 7 |
| docs/js/jquery-3.4.1.min.js | 88144 | 4c24dfd28784ad2befb3dafaac6bf1ed4e7cd58cce713d9a0b228d426e812baf | 2 |
| docs/js/jquery.backstretch.min.js | 17622 | 39964cc1cde8eedc51def15fba797433dca4dd26b21a9e38e1e65d2fd4038b56 | 1 |
| docs/js/performance.js | 2478 | 3b0d08f7f1902e75393be6e6acef140807566bd9ca07554211e54c5611a8cb9a | 74 |
| docs/js/templatemo-script.js | 1643 | 3ce358fa2041d818b5c9c9d624f28ead55dacb4956684db6e54914e45ed9083c | 55 |
| fontawesome/LICENSE.txt | 1548 | e779748dfe75e84f974df3c7bc07f842011a100159158b0f1f49b2f2a5a515cb | 34 |
| fontawesome/css/all.min.css | 56517 | ce67cd6665e835604c7a650ea355d41857dcd2284618b61d82d252dca0abfe5d | 5 |
| fontawesome/webfonts/fa-brands-400.eot | 129590 | 70b6ab0e27ad6c110cbc891cca3aa7c20d66b5a18f7855dd4e72031879686291 | n/a |
| fontawesome/webfonts/fa-brands-400.svg | 691037 | a378e23a19c47cff3ecea63fad3a9e5ecf8339013478c28f8695cbecb19b3554 | 3449 |
| fontawesome/webfonts/fa-brands-400.ttf | 129284 | 7fc88295dbb8337fcf84c0d4fec815e08f68a22f19346b93a0455ce44796b307 | n/a |
| fontawesome/webfonts/fa-brands-400.woff | 87520 | 4ad88e6a32db51a41cff1741970ca95b3e433fbfb8be269c72f881a42f2b88c6 | n/a |
| fontawesome/webfonts/fa-brands-400.woff2 | 74524 | 975714c6cb70ba105bfa87d2415df2fddde4a46c1d3ab9d0cf45465e56cba97d | n/a |
| fontawesome/webfonts/fa-regular-400.eot | 34394 | 504bc04d9f489944f5813fef44a9f36e8c15a7fb211b32544046eaefdf93bf7b | n/a |
| fontawesome/webfonts/fa-regular-400.svg | 144452 | b15b34668936beb68b64dbe0e81add9b0dba6ca3ed4cc156eea87245720 | 803 |
| fontawesome/webfonts/fa-regular-400.ttf | 34096 | 06d6366971f9115743335d4f6eff39d94243bf071d44aa996c45ae58388be376 | n/a |
| fontawesome/webfonts/fa-regular-400.woff | 16804 | a678c242b35b014c6eb26a824a5a1602c030d86d871f96f593f318ac3848d52c | n/a |
| fontawesome/webfonts/fa-regular-400.woff2 | 13584 | 4c061a302d3aad80e5d04a7608f20a26cb6ca995f3e36bfb65500e17552debeb | n/a |
| fontawesome/webfonts/fa-solid-900.eot | 192122 | 5f23b72fd1daa4192dcc9bf743ee9b30fb972fe67979044ddf216cb6f601990a | n/a |
| fontawesome/webfonts/fa-solid-900.svg | 839389 | ca293291cae02e8c2fe7811cbce397e555822c37d90a5db73caf58b9e8c740be | 4649 |
| fontawesome/webfonts/fa-solid-900.ttf | 191836 | b6db775363c9cd745cb789d67c3bb3e472f55eee7ab46df6f4798e6c9cbf49f4 | n/a |
| fontawesome/webfonts/fa-solid-900.woff | 98016 | 00bca6a9271b5e1cbb3965a74f48c1ce0b72bcbf08790aa2cab95f8dc5362153 | n/a |
| fontawesome/webfonts/fa-solid-900.woff2 | 75408 | 80fe90cb559538158bc235f4e539d9bcae203e19fab7c6970aad37b0154348ff | n/a |

Related, located but not retrieved: `chanteblais/glaum_matrix`
(HTML, created 2021-12-29) — archived in Software Heritage,
snapshot `47eb7a7e223b9fae3cca0bbc320165f03ee30f07`, last visit
2024-08-22. An earlier Glåüm web artifact; not censused (not the
reference application; retrieval left for a later lane if wanted).

## Tier B — ManyHands, evidence inventory (pinned commit a18a7f0)

### Stack / language

- TypeScript, **Next.js** (App Router: `app/` + API routes +
  `lib/`; "Backend APIs (Next.js API routes + lib/)"), React web
  client; native mobile client planned, not built (direction
  2026-07-03; PWA shell removed 2026-09-12).
- **Supabase** (Postgres) for data + storage buckets; base schema
  `supabase-schema.sql`, migrations `supabase-migrations/`
  **001–078** recorded as of 2026-10-16, applied state tracked in
  the `schema_migrations` table via `scripts/apply-migration.mjs`.
- **Clerk** for identity (`clerk_user_id` is the person key in
  scoped tables; migration `059` is the generated Clerk remap,
  applied at cutover).
- Files named in the docs (existence PROVEN, sizes UNKNOWN):
  `supabase-schema.sql`, `lib/tenant-db.ts`, `lib/tenant-token.ts`,
  `lib/community.ts`, `lib/demo.ts` (cited by lane 3),
  `app/ServiceWorkerCleanup.tsx`, `scripts/apply-migration.mjs`,
  `docs/database.md`, `docs/mobile-companion.md`,
  `docs/multi-community.md`, `docs/business.md`,
  `docs/tenancy-design.md`, `docs/generalizability-log.md`.

### Feature inventory — what the app DOES

Each feature is stated once, with its evidence. Migration numbers
are from `docs/database.md`'s applied-history; surfaces are from
`docs/mobile-companion.md`'s shared information architecture.

1. **Communities (tenancy)** — `communities` table; one row per
   community, `slug` immutable; Glåüm seeded as tenant 1
   (`slug = 'glaum'`). Per-community configuration drives
   branding, terminology, navigation, enabled features.
   [database.md; mobile-companion.md]
2. **Member registry ("Many Hands")** — `members` table, unique
   per (community, person); the `/members` directory surface:
   "see the many hands you're building with". [database.md;
   mobile-companion.md]
3. **Profiles** — configurable profile-field definitions; public
   profile fields; avatars; per-collection profile visibility.
   [migrations 036–038, 042–044; mobile-companion.md API
   assessment]
4. **Distinctions** — member distinctions (community-defined
   marks/roles), administered on web with role and profile-field
   configuration. [migrations 036–038; mobile-companion.md]
5. **Groups & collections** — groups with icon images
   (`group-badges` storage bucket; `badge_image` → `icon_image`),
   group welcome notes, collections of groups, per-collection
   self-join, join/leave via API. [migrations 034/035, 042–044,
   071; mobile-companion.md]
6. **Messaging** — direct conversations (unique per community +
   `direct_key`) and group messaging; send/read/unread states.
   [migration 033; database.md; mobile-companion.md]
7. **Events & schedule** — events with RSVPs; lead-up gatherings
   (added 039–041, gathering halves dropped by 050);
   participation leads and per-event lead opt-in (048/049); the
   Schedule surface. [database.md; mobile-companion.md]
8. **Shifts (volunteer scheduling)** — shift types and shift
   times; shifts redesigned (045–047); legacy shift tables
   dropped (065); shift signups via API. [database.md;
   mobile-companion.md]
9. **Camp signups** — `camp_signups`, unique per (community,
   person). [database.md migration 075 notes]
10. **Resources — shared lists, items, claims** — resource lists
    with authored items and member claims ("resource claims +
    list/item authoring" in the write-API assessment); resource
    management is a web-admin function. This is the generic
    mechanic behind the mission §16 worked example (a kitchen
    shared shopping board is one such list, as community data).
    [mobile-companion.md]
11. **Applications & review** — membership/participation
    applications, unique per (community, person); file uploads
    in the `application-files` storage bucket (029); review is
    web-admin only. [database.md; mobile-companion.md]
12. **Polls** — poll votes via the write API.
    [mobile-companion.md]
13. **Shoutouts** — member shoutouts via the write API.
    [mobile-companion.md]
14. **Radio** — a broadcast surface in the shared navigation;
    radio posts via the write API. [mobile-companion.md]
15. **Attunement nudges** — `attunement_nudges`, PK (community,
    person). [database.md]
16. **Notifications** — `notification_preferences` and
    `push_tokens` (the two tables exempt from `community_id`);
    `event_reminders_sent` tracks reminder dispatch per
    (community, person, target date, phase). [database.md]
17. **CMS pages** — `page_content`, PK (community, key):
    per-community keyed content pages. [database.md]
18. **AI assistant (capped)** — an `assistant_usage` table
    exists; lane 3 records the helper "warns once and runs
    uncapped" when the table is missing (database.md:865-867,
    1385-1386, via 003). Census notes existence only; the fault
    analysis is lane 3's. [003-security-autopsy.md]
19. **Demo mode** — `settings.demo = true` opens a demo community
    with guest organizer entry (lib/demo.ts; database.md:65-66,
    via 003). [003-security-autopsy.md]
20. **Tenant isolation layer** — scoped reads/writes go through
    `tenantDb(community.id)` (`lib/tenant-db.ts`); a per-community
    JWT carries the `community_id` claim (`lib/tenant-token.ts`);
    RLS policy `tenant_isolation` on scoped tables, `app_access`
    on person-level tables, `communities` select-only, `anon`
    nothing (migration 076, applied 2026-10-16). The service-role
    key is confined to `lib/community.ts`, storage, and scripts,
    and is the fallback when `SUPABASE_JWT_SECRET` is unset.
    [database.md]
21. **Multi-community direction (not built)** — one published
    app, many communities, config-driven rendering; direction
    logged 2026-09-04, "work not started". [mobile-companion.md]

### What the source assumes (census-level, for lanes 2/3 to use)

- One community was the whole world until migration 074
  (2026-10): tenancy is a late retrofit onto a single-community
  app — the exact conversion Civic OS now performs in reverse.
- Identity is outsourced (Clerk); the person key inside the data
  model is the vendor's user id.
- The vendor database's row-level security is the isolation
  boundary; application code reaches it through a hand-rolled
  tenant-scoping layer.

## Coverage statement

Searched, in mission order (estate → Drive → web/archives):

| surface | method | result |
| --- | --- | --- |
| Estate filenames, all depths | `find -iname` for glaum/glåüm/manyhands variants | goal shell + 1 compiler-hash false positive; no ManyHands |
| Estate contents | prior hunt 2026-11-23: ~1.2M files, ASCII `glaum` (ledger seq 17863, main ledger) | 0 hits |
| Estate contents, diacritic forms | grep `glåüm/gläum/glaüm` over text file types, whole workspace | COMPLETED (session proc_8ea27f59f582, 43 min): hits only inside this project (MISSION.md, this journal, sibling lanes 002/003) and the Tier A scratch copy — zero in the pre-existing estate. Closed as receipt census-006 |
| Estate targeted dirs (city, cutecity-rebuild, cancan-broads, restored, full-send/projects, longtail) | content grep `kitchen` (mission §16 fingerprint) | only chat-corpus/vendor noise; no festival-kitchen app |
| Ledger + memory | grep `glaum/glåüm` | only Zack's 2026-11-23 order and its hunt records |
| Drive inventory (96,825 rows) | name-field exact/token/fuzzy × 4 spellings (local-drive-search skill) | 0 real hits |
| Drive contents | fullText `glaum`, `Glåüm`, `gläum`, `ManyHands` | 0 real hits (1 OCR-noise JPEG; ordinary-words PDF hits) |
| GitHub (Zack's account) | `search_repositories user:mfspxz glaum` | 0 |
| GitHub (global) | repo + code search `glaum` | owner found: `chanteblais/glaum`, `chanteblais/glaum_matrix`, `chanteblais/ManyHands` (indexed, now 404) |
| GitHub API, live | `GET /repos/chanteblais/ManyHands`, codeload, git clone | 404 / 404 / auth-fail — repo dark |
| GitHub API, live | `chanteblais/glaum` tarball of `main` | retrieved; Tier A census |
| Software Heritage | origin lookups, both cases, + owner search | ManyHands absent; `glaum_matrix` snapshot `47eb7a7e…` (2024-08-22) |
| Wayback Machine | availability API × 3 URLs; CDX | no snapshots; CDX offline at check time |
| Web index | the app's own docs at pinned commit a18a7f0 | Tier B inventory |

Not searched: GitLab (no evidence points there; the one GitLab
project in Zack's orbit is the unrelated doggystyle ontology
kernel), Chanté Blais's other accounts/machines, and the live
ManyHands production deployment (inspecting a running third-party
service is outside this lane's read-only brief).

## What remains Unknown

- ManyHands: total files, total LOC, per-file anything — UNKNOWN
  until a copy of the repo surfaces. Not estimated.
- When and why the repo went dark (private vs renamed vs
  deleted) — UNKNOWN.
- Whether Zack holds a copy under another account or in the
  Gemini/ChatGPT excavation corpus (main chat's dig) — UNKNOWN;
  the estate and Drive legs above are exhausted, those corpora
  are the only named remainder.
- The kitchen board as a named dataset: the mechanic is PROVEN
  (feature 10); a specifically-kitchen list is community data
  inside the dark repo — UNKNOWN.

## Answers to the §18 questions, briefly

- *What did we encounter?* A real, named, third-party community
  platform whose own docs describe the exact conversion Civic OS
  is attempting — including its own late tenancy retrofit.
- *What assumption did the source make?* One community, one
  vendor database, one identity vendor (see above).
- *Why is it domain-specific?* Glåüm's vocabulary (hands,
  attunement, radio, distinctions) is baked into surfaces and
  table history — lane 2's autopsy has the decomposition.
- *What is the generic primitive?* Lane 2 (§13 mapping, 002).
- *Did an organelle already exist?* Lane 4 (005).
- *What code was actually necessary?* None in this lane —
  census only.
- *What failed?* Retrieval of the primary source: the repo went
  dark between the index crawl and this census. Recorded, not
  papered over (receipt census-002).
- *What did the tests prove?* No tests in a census lane; the
  sha256 table in Tier A is the verifiable artifact.
- *What remains Unknown?* Listed above, verbatim.

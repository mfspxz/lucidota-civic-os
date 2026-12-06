# CIVIC OS — Master Mission (Zack, 2026-11-23, verbatim)

One Pure-Rust Community Operating System, Many Tenants, Many Deployments, One Logic

MASTER MISSION

Extract the useful people-organizing mechanics demonstrated by the reference community application and rebuild them as a domain-neutral, pure-Rust, capability-governed community operating system.

This is NOT:

- a Cute City-specific backend;
- a festival application;
- a reskinned Glåüm application;
- a special local version beside a cloud version;
- a special mesh implementation beside a website implementation;
- a second authorization system for friends;
- a SaaS rewrite;
- several products sharing libraries.

It is one software system.

The exact same core must support:

Cute City website
someone else's website
single-user localhost
family / household box
community LAN server
festival deployment
small business deployment
association / collective
offline laptop
Raspberry-Pi-class local host
mesh of trusted peers
internet-hosted tenant
hybrid local + cloud mirror

What varies is configuration and authority.

What does NOT vary is the underlying semantic and mutation logic.

---

0. THIS BUILD IS ALSO A DOCUMENTED EXPERIMENT

This conversion is itself a first-class project artifact.

We are explicitly testing the proposition:

«A sufficiently generic organelle architecture can convert a strongly domain-coupled application into a reusable system primarily by mapping domain behavior onto existing typed capabilities instead of repeatedly rewriting infrastructure.»

Therefore:

every meaningful step of the conversion must be ledgered.

And:

every meaningful design discovery must be journaled for publication.

Do not wait until the end and write a retrospective from memory.

Capture the transformation while it happens.

We want evidence showing:

original domain concept
→ semantic decomposition
→ existing organelle found
→ adapter required or not required
→ new generic primitive required or not required
→ implementation
→ tests
→ LOC
→ result

This project should eventually give us enough evidence for a technical article tentatively framed as:

«We Tore the Domain Out of a Community App: Measuring Conversion Efficiency With an Organelle Architecture»

Do not embellish results.

We are documenting an engineering experiment, not producing marketing mythology.

---

1. FUNDAMENTAL ARCHITECTURAL LAW

There is ONE canonical domain engine.

Never build:

Cute City Civic OS
Local Civic OS
Mesh Civic OS
Hosted Civic OS
Festival Civic OS

Build:

                  ┌── Cute City Web
                  ├── Other Web Tenant
                  ├── Local Browser
                  ├── Desktop Shell
                  ├── CLI
                  ├── MCP
                  ├── Mesh Peer
                  └── Automation
                         │
                         ▼
                 CIVIC COMMAND PLANE
                         │
                identity + capability
                         │
                    policy/kernel
                         │
                    typed command
                         │
                     domain core
                         │
              transaction + receipt
                         │
              projection / side effects

Every interface reaches the same mutation path.

---

2. DEPLOYMENT IS NOT DOMAIN

Define deployment separately.

Conceptually:

enum DeploymentTopology {
    LocalSingleNode,
    LocalMultiUser,
    Hosted,
    Mesh,
    Hybrid,
}

That type affects infrastructure behavior.

It must NOT alter what a:

Person
Organization
Membership
Project
WorkOrder
Event
Resource
Submission
Page

means.

Likewise:

TenantPolicy

may alter whether an operation is permitted.

It must not alter the semantic meaning of the operation.

---

3. TENANCY IS FIRST-CLASS

Do not bolt "tenant_id" onto twenty tables at the end.

Model:

TenantId
Tenant
TenantBoundary
TenantMembership
TenantConfiguration

Every tenant-scoped entity has an explicit owner/boundary.

Example:

struct Organization {
    id: OrganizationId,
    tenant: TenantId,
    revision: Revision,
    ...
}

Cross-tenant access is not an ordinary failed lookup.

It is a boundary violation.

Every repository query must require tenant context.

There is no ambient:

currentTenantMaybe

that silently defaults to the first tenant.

Missing tenant:

DENY

Unknown tenant:

DENY

Ambiguous tenant:

DENY

Never:

missing tenant => Cute City

---

4. CUTE CITY IS A TENANT + WORLD PACK

Cute City does not receive unique backend semantics.

Cute City contributes:

tenant configuration
theme
content
ontology bindings
roles
policies
World Packs
districts
places
characters
projects
pages
navigation
terminology

The current Cute City direction already calls for an authoring engine for editable entities, districts, rumours, quests, pages and World Packs without touching source.

Civic OS supplies the generic machinery beneath that.

Cute City can call an object:

«City Hall Department»

Another tenant might call the same semantic object:

«Committee»

Another:

«Crew»

Another:

«Department»

The engine sees:

Organization

Presentation chooses the noun.

---

5. SAME SOFTWARE, DIFFERENT AUTHENTICATION

Authentication is an adapter.

Support interchangeable identity sources:

local account
device-bound key
passkey/WebAuthn
OIDC
Clerk adapter
GitHub identity
magic link
LAN identity
mesh identity
external SSO

These produce one canonical result:

AuthenticatedPrincipal

After authentication, external provider semantics end.

No domain logic asks:

is_clerk_user()

It asks:

principal.person_id()
principal.identity_assurance()
principal.bound_tenant()

A local laptop installation must not require a cloud authentication vendor.

A hosted tenant may choose one.

Same engine.

---

6. SAME SOFTWARE, DIFFERENT RBAC

RBAC is configuration over capabilities.

Tenant A might define:

Owner
Editor
Member
Guest

Cute City might define:

Resident
Contributor
Steward
RecordsClerk
Publisher
ProjectManager
CityAdministrator

A festival might define:

Producer
CrewLead
Crew
Vendor
Attendee

These are not hardcoded application roles.

They are named bundles of capabilities.

Canonical authority remains something like:

Capability {
    action,
    object_type,
    object_scope,
    subject_scope,
    tenant_scope,
    mutation_class,
    constraints,
    expiry,
}

Thus:

RBAC = convenience
capabilities = authority

---

7. SAME SOFTWARE, DIFFERENT RULES

Policy must also be configurable.

Tenant A can permit:

members create events

Tenant B can require:

event creation requires Scheduler

Tenant C can permit drafts but require publisher approval.

Do not fork handlers.

The handler asks the policy engine.

Conceptually:

Command
+
Principal
+
Capabilities
+
TenantPolicy
+
CurrentState
+
Evidence
=
AuthorizationVerdict

Verdicts should remain typed.

Prefer:

Allow
Deny(reason)
Unknown(reason)

where uncertainty genuinely exists.

Unknown does not mutate.

---

8. SAME SOFTWARE, DIFFERENT AUTOMATIONS

Automations are principals too.

Do not create magic cron authority.

Define:

AutomationId
AutomationPrincipal
AutomationCapability
AutomationSchedule
AutomationTrigger
AutomationRun

A tenant can install different automations.

Examples:

daily event reminder
weekly project digest
inventory threshold warning
stale work-order reminder
publish approved newsletter
backup snapshot
mesh reconciliation

An automation receives only its declared capabilities.

A scheduler does not gain database authority merely because it runs unattended.

Every automation run gets a receipt.

---

9. SAME SOFTWARE, DIFFERENT STORAGE

Core domain APIs must not care whether storage is:

SQLite
embedded SurrealDB
Postgres
remote service
local append log
mesh materialized projection

Create narrow repository interfaces.

Example:

trait WorkOrderStore {
    fn get(...);
    fn commit(expected_revision, command_result, ...);
}

Do not expose a universal arbitrary SQL interface to every organelle.

Storage adapters must preserve canonical invariants.

A deployment backend that cannot provide an invariant cannot advertise support for the relevant capability.

---

10. SAME SOFTWARE, DIFFERENT NETWORK

Network topology must never become authority.

A request being:

localhost
LAN
VPN
mesh
Cloudflare
internet

does not itself authorize mutation.

Network position may contribute evidence.

It cannot replace identity and capability.

---

11. MESH DEPLOYMENT

Mesh support should use the SAME entities and commands.

Do not build mesh-specific CRUD.

Each node has:

NodeId
NodeIdentity
NodeCapabilities
KnownPeers
ReplicationPolicy
TrustState

Mutation occurs locally through the ordinary kernel.

Then replication transmits:

signed operation / event
receipt
entity revision information
provenance

Receiving nodes independently validate.

A remote node does not become authoritative simply because it sent a signed packet.

Validation includes:

signature
tenant boundary
origin authority
capability
revision ancestry
policy
schema
state transition

Conflict is preserved explicitly.

Never blindly last-write-wins.

---

12. OFFLINE-FIRST

Offline must be a normal operating state.

A local node may accept mutations for which it possesses sufficient local authority.

It records:

operation
local receipt
causal parent
sync state

When connectivity returns:

local events
→ reconciliation
→ authorization/provenance verification
→ merge or typed conflict

Possible sync states:

LocalOnly
PendingReplication
Replicated
Conflict
RejectedRemote
Superseded

Do not lie by calling local-only state globally confirmed.

---

13. THE GENERIC SOCIAL/ORGANIZING MODEL

Canonical primitives:

Tenant
Person
IdentityBinding

Organization
Membership
Role
CapabilityGrant

Project
WorkOrder
Assignment
Dependency
Milestone

Place
Event
Schedule
ScheduleOccurrence
Reservation

Resource
ResourceNeed
ResourceOffer
ResourceCommitment
InventoryObservation

FormDefinition
FormRevision
Submission
ReviewDecision

Profile
ProfileFieldDefinition
VisibilityPolicy

Conversation
Message
Announcement
NotificationPreference

Page
Entity
Relationship
WorldPack
Quest
Rumour
Classified

No festival semantics in the kernel.

No Cute City semantics in the kernel.

No SaaS semantics in the kernel.

---

14. ONE COMMAND MODEL

Every state change becomes a typed command.

Examples:

CreatePerson
UpdateProfile
CreateOrganization
GrantMembership
AssignRole
CreateProject
CreateWorkOrder
AssignWorkOrder
AcceptAssignment
CompleteWorkOrder
VerifyWorkOrder

CreateEvent
ReserveOccurrence

OfferResource
AcceptResourceOffer

CreateForm
SubmitForm
ReviewSubmission

CreateDraftPage
PublishPage

Commands should be normal Rust enums/structs.

Avoid stringly typed:

{
  "action":"do_thing",
  "stuff":{}
}

for internal execution.

Serde representations are transport projections of typed Rust contracts.

---

15. ORGANELLE MAPPING COMES BEFORE NEW CODE

For every required behavior:

FIRST ask:

«Which existing organelle already owns this class of responsibility?»

Inspect existing equivalents of:

ToolOrganelle
CodonRegistry
identity
auth
MutationClass
Valence
GO-50
kernel authorization
worker contracts
ledger
receipts
attestation
storage
temporal graph
synchronization
messaging
object storage
service health

The existing architecture explicitly says not to create parallel frameworks when an existing canonical registry, authorization gate, model abstraction, trait or receipt system can be extended.

That rule is CENTRAL to this experiment.

---

16. THE CONVERSION-EFFICIENCY EXPERIMENT

For every extracted feature, record a mapping row.

Required schema:

source_feature
source_files
source_domain_assumption
generic_semantic_primitive

existing_organelle
reuse_percentage
adapter_required
new_core_code_required

source_LOC
target_new_LOC
target_reused_LOC

tests_added
security_faults_removed

time_started
time_completed

result
receipt_id
commit_sha

Example:

SOURCE:
Kitchen shared shopping board

DOMAIN:
festival catering

DECOMPOSITION:
ResourceNeed
ResourceInventory
ResourceCommitment
QuantityObservation

ORGANELLES:
resource state
identity
capability kernel
ledger
sync

SOURCE LOC:
X

NEW DOMAIN LOC:
Y

REUSED INFRASTRUCTURE:
Z

SECURITY DIFFERENCE:
anonymous mutation removed
revision control added
receipt coverage added

The point is to measure whether composable organs actually reduce conversion cost.

---

17. LEDGER THE ENTIRE CONVERSION

Every significant development event emits a conversion receipt.

Examples:

SOURCE_INSPECTED
DOMAIN_CONCEPT_IDENTIFIED
DOMAIN_CONCEPT_REJECTED
PRIMITIVE_EXTRACTED
ORGANELLE_MATCHED
ORGANELLE_MISSING
ADAPTER_CREATED
COMMAND_DEFINED
POLICY_DEFINED
TEST_WRITTEN
TEST_FAILED
TEST_PASSED
SECURITY_FAULT_REPRODUCED
SECURITY_FAULT_ELIMINATED
MIGRATION_CREATED
BENCHMARK_RUN
HOSTILE_REVIEW_FINDING
FINDING_FIXED
COMMIT_CREATED

A receipt must include, where applicable:

event_id
parent_event
timestamp
actor
source reference
source hash
target files
target hashes
organelle
decision
reason
tests
test output hash
commit
result

No secret material.

No private chain-of-thought.

---

18. JOURNAL THE CONVERSION

Maintain:

docs/conversion-journal/

At minimum:

000-intent.md
001-source-census.md
002-domain-autopsy.md
003-security-autopsy.md
004-semantic-map.md
005-organelle-map.md
006-first-conversion.md
007-auth-and-authority.md
008-tenancy.md
009-local-mode.md
010-hosted-mode.md
011-mesh-mode.md
012-concurrency.md
013-files-and-privacy.md
014-ai-boundary.md
015-conversion-metrics.md
016-hostile-review.md
017-results.md

Entries are chronological evidence, not polished retrospective essays.

Each entry should answer:

What did we encounter?
What assumption did the source make?
Why is it domain-specific?
What is the generic primitive?
Did an organelle already exist?
What code was actually necessary?
What failed?
What did the tests prove?
What remains Unknown?

---

19. KEEP A REPORTER'S NOTEBOOK

Additionally maintain:

docs/conversion-journal/REPORTERS_NOTEBOOK.md

Capture short observations while coding.

Examples:

Interesting:
The original application had 3 identities for one human.
Civic needed zero new identity machinery because Person + Membership already covered them.

Interesting:
Original kitchen collaboration used a single JSON document.
Mapping it to resources turned several hundred lines of sync behavior into revisioned entity mutations.

Bad result:
Expected X organelle to absorb this function.
It could not because Y.
Required 183 LOC new generic code.

Security:
This source bug disappeared structurally rather than through a check.

That last category matters enormously.

We specifically want examples where:

«the architecture makes a former bug impossible»

rather than:

«we remembered to write another "if".»

---

20. BLOG EVIDENCE

Keep an automatically generated:

docs/conversion-journal/BLOG_FACTS.jsonl

Each line:

{
  "claim": "The first six features reused existing authority machinery without adding a new authorization subsystem.",
  "state": "PROVEN",
  "evidence": ["receipt:...", "commit:...", "test:..."],
  "publishable": true
}

Possible states:

PROVEN
UNKNOWN
DISPROVEN

Never publish an UNKNOWN metric as a fact.

---

21. METRICS

Track continuously:

Code

original LOC inspected
domain LOC discarded
new generic LOC
adapter LOC
reused existing LOC
tests added

Architecture

features mapped
features requiring existing organelle only
features requiring adapter
features requiring new organelle
organelles reused
new organelles created

Security

source vulnerabilities identified
eliminated structurally
eliminated by policy
remaining
new regressions

Delivery

commits
conversion steps
tests
failed tests
hostile-review findings

Reusability

Test at least:

Cute City tenant
neutral demo tenant
local single-node tenant
two-node mesh tenant

using the SAME core build.

---

22. A CRITICAL METRIC: ORGANELLE LEVERAGE

Calculate:

Organelle Leverage =
functionality delivered through existing organelles
/
total generic functionality delivered

Also:

Conversion Ratio =
new generic LOC
/
domain LOC retired

And:

Security Elimination Ratio =
source vulnerability classes structurally impossible afterward
/
source vulnerability classes identified

These are experiments.

Do not optimize code dishonestly to make the numbers prettier.

---

23. SECURITY REBUILD

All previous security corrections remain mandatory.

Specifically:

Never default to production.

Missing/invalid environment or tenant:

DENY

Never allow unauthenticated mutation.

Never put private uploads in public storage.

Never give ordinary handlers raw service-role authority.

Never check capacity then mutate separately.

Use atomic transactions.

Never send external side effects before owning an idempotent claim.

Use outbox/lease semantics.

Never use last-write-wins shared documents.

Require revisions.

Never make AI authority.

AI proposes.

Kernel authorizes.

Never convert infrastructure failure into authorization.

Unknown → no mutation.

Never model communication opt-out lookup failure as opt-in.

Fail closed for optional communication.

---

24. AUTHORITY PIPELINE

The existing LUCIDOTA direction requires tool execution to remain approximately:

proposal
→ protocol parse
→ registered capability lookup
→ schema validation
→ operator/state authorization
→ kernel authorization
→ worker/mutation gate
→ execution
→ receipt

and specifically says grammatically valid but unauthorized calls must fail.

Civic OS adopts this as its universal mutation architecture.

For humans, UI commands can bypass the LLM proposal layer.

They may NOT bypass:

schema
capability
policy
kernel
transaction
receipt

---

25. CLIENTS ARE PROJECTIONS

Implement clients as presentations of capability.

Cute City

Living diorama / City Hall.

Generic hosted site

Neutral configurable admin/community portal.

Local box

Same web UI delivered from localhost.

Mesh

Same UI pointed at local node.

CLI

Same commands.

MCP

Same capabilities.

No client contains canonical business rules.

---

26. CMS IS ALSO UNIVERSAL

The CMS cannot be the "Cute City CMS."

It is:

Civic Content Engine

Tenant defines its content types/presentation.

Canonical primitives:

Page
Entity
Relationship
Collection
Place
Media
WorldPack
Quest
Rumour
Classified

Cute City renders those as a weird little city.

Someone else's website may render them as a completely conventional organization website.

Same objects.

Same API.

Same receipts.

---

27. LOCAL PALS

A group of friends should be able to install:

civic

initialize:

civic init

and receive:

local tenant
local identity
embedded datastore
object store
web server
ledger

Then:

civic invite alice
civic invite bob

No external SaaS required.

If mesh is enabled:

civic mesh pair ...

adds a peer relationship.

Mesh is optional infrastructure.

Community functionality remains identical.

---

28. HOSTED TENANTS

Hosted mode may run many tenants.

Isolation must be proven with negative tests.

Tenant A can never:

enumerate
read
modify
search
attach
message
authorize

Tenant B's protected entities without an explicitly modeled cross-tenant relationship/capability.

Add hostile tests specifically for ID substitution.

---

29. AVOID CONFIGURATION HELL

Not everything becomes arbitrary policy.

Hard kernel invariants remain invariant.

Tenants may NOT configure away:

identity requirement for protected mutation
receipt requirement
tenant isolation
revision checking
capability verification
private file protection
signature verification
schema validation
kernel authorization

Configuration decides business policy.

It does not decide whether the security kernel exists.

---

30. JOURNAL SOURCE BUG → TARGET INVARIANT

Maintain:

docs/conversion-journal/SECURITY_TRANSFORMATION.md

For each source problem:

SOURCE FAILURE
why possible

TARGET INVARIANT
why impossible / constrained

ORGANELLE
which component enforces it

TEST
what proves enforcement

RECEIPT
where evidence lives

Example:

SOURCE:
Unknown kitchen scope selected live.

CAUSE:
production represented as fallback string behavior.

TARGET:
ProductionScope is capability-bound explicit enum.

RESULT:
Missing scope cannot construct authorized mutation.

TEST:
unknown_scope_never_mutates()

STATE:
PROVEN

That is excellent blog material because it demonstrates an architectural improvement rather than a cosmetic rewrite.

---

31. FIRST FOUR REFERENCE DEPLOYMENTS

Before declaring Civic OS reusable, run the exact same build in four forms.

Deployment A — Cute City

rich theme
City Hall vocabulary
existing projects
map/entities
staff CMS

Deployment B — Neutral Community

plain theme
Organization / Member terminology
different roles
different policy

Deployment C — Local Pals

localhost
embedded datastore
no cloud identity
3 users
shared projects/resources/events

Deployment D — Mesh Pals

2+ nodes
temporary network separation
independent local mutation
reconnection
replication
explicit conflict test

No forks.

No tenant-specific backend patches.

---

32. CONVERSION ORDER

Execute in this order:

PHASE 0
source census
domain autopsy
security autopsy
organelle inventory

PHASE 1
Tenant
Person
Identity
Capability
Organization
Membership

PHASE 2
Project
WorkOrder
Assignment
Receipts

PHASE 3
Events
Schedule
Reservations

PHASE 4
Resources
Offers
Needs
Inventory

PHASE 5
Forms
Submissions
Private files

PHASE 6
Messaging
Notifications
Outbox

PHASE 7
CMS/content entities

PHASE 8
Hosted multi-tenant deployment

PHASE 9
local/offline deployment

PHASE 10
mesh replication

PHASE 11
Cute City projection

PHASE 12
hostile review
benchmarks
conversion analysis
article evidence package

Every phase produces ledger events and journal entries.

---

33. FIRST PROVING SLICE

Implement:

Tenant
Person
Organization
Membership
Project
WorkOrder
Assignment

Demonstrate this workflow:

create tenant
→ create person
→ create organization
→ add person
→ grant role
→ create project
→ create work order
→ assign work
→ user accepts
→ user completes
→ verifier verifies

Run it unchanged through:

Cute City tenant
Neutral tenant
Local tenant

Only configuration may differ.

If implementation requires three domain handlers, architecture has failed.

---

34. RECEIPT EACH STEP

A successful demonstration should have an inspectable receipt chain:

TenantCreated
PersonCreated
OrganizationCreated
MembershipGranted
RoleGranted
ProjectCreated
WorkOrderCreated
AssignmentCreated
AssignmentAccepted
WorkOrderCompleted
WorkOrderVerified

Then prove integrity.

---

35. CONVERSION REPORT GENERATOR

Build a small deterministic tool that consumes ledger + Git metadata and generates:

CONVERSION_STATUS.md
CONVERSION_METRICS.json
SECURITY_TRANSFORMATION.md
ORGANELLE_REUSE.md
BLOG_FACTS.jsonl

Do not manually maintain duplicated numbers.

Human journal:

interpretation

Machine report:

measurements

Keep those separate.

---

36. CLAIM DISCIPLINE

Every eventual blog claim must carry a provenance state.

Examples:

PROVEN:
17 of 22 converted behaviors reused an existing organelle.

UNKNOWN:
We believe this architecture would scale to 10,000 tenants.

DISPROVEN:
We expected messaging to require no new generic primitives, but mesh delivery required a new abstraction.

Disproven hypotheses are valuable.

Keep them.

---

37. HOSTILE REVIEW QUESTIONS

Reviewer attempts to prove:

- domain leaked into core;
- Cute City received privileged semantics;
- hosted and local paths behave differently;
- mesh bypasses kernel;
- automation bypasses kernel;
- admin bypasses capabilities;
- tenant isolation can be crossed;
- missing tenant defaults somewhere;
- production defaults somewhere;
- stale writes succeed;
- duplicate side effects occur;
- unsigned mesh events apply;
- AI can mutate without capability;
- private files are publicly reachable;
- Unknown produces Allow;
- source bugs were merely hidden rather than eliminated;
- conversion metrics are inflated;
- claimed organelle reuse actually duplicated logic.

Every confirmed high-severity finding is fixed before claiming completion.

---

38. DEFINITION OF DONE

Civic OS is done for this conversion milestone only when:

one core
one command model
one authorization pipeline
one receipt model
one tenant model
one content model

supports:

Cute City web
neutral hosted tenant
local pals
mesh pals

without divergent domain logic.

And:

cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

pass.

Plus:

- concurrency tests pass;
- isolation tests pass;
- offline tests pass;
- mesh conflict tests pass;
- private storage tests pass;
- capability tests pass;
- hostile review passes;
- conversion ledger verifies;
- article facts resolve to evidence;
- all UNKNOWN claims remain labeled UNKNOWN.

---

FINAL RULE

Do not measure success by:

«“We rewrote the website in Rust.”»

Measure it by:

«“We removed the original domain, mapped its reusable behaviors into generic primitives, reused the existing organelles wherever their contracts actually fit, eliminated known vulnerability classes at the architectural boundary, and then ran the same software as Cute City, a neutral website, a local community box and a mesh—with receipts proving every step of the conversion.”»

The software is the product.

The conversion history is also a product.

We are not merely building Civic OS.

We are creating a reproducible case study showing whether the organelle architecture actually makes software conversion faster, smaller, safer and more composable.

Take notes accordingly.

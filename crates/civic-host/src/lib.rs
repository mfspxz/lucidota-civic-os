//! Civic OS Phase 8 — the hosted deployment boundary.
//!
//! This crate binds the EXISTING kernel (civic-core) behind a
//! real HTTP surface. It contains no domain logic, no second
//! authorization system, and no mutation path of its own
//! (mission §1, §25): every request is translated into the
//! kernel's one command pipeline or one of its read questions,
//! and the kernel's typed verdict is rendered back verbatim.
//!
//! Two source failures are this boundary's reason to exist
//! (003-security-autopsy.md):
//!
//! - F-01: the source resolved tenants by Host header with a
//!   fallback string — an unknown host silently became Glåüm.
//!   Here the tenant selector is explicit (path prefix, or a
//!   Host value present in the deployment's route table).
//!   Absent selector => `Deny(MissingTenant)`; two selectors
//!   that disagree => `Deny(AmbiguousTenant)`; both are
//!   rendered by the host BEFORE any `Request` exists, because
//!   no well-formed request can be constructed without a
//!   tenant. A selector naming a tenant the kernel does not
//!   hold is NOT pre-judged by the host: the request is built
//!   and the kernel itself denies `UnknownTenant` at stage 1.
//!   There is no default tenant constant anywhere in this
//!   crate — no fallback row in the route table, no "first
//!   tenant", nothing.
//!
//! - F-02: in the source, one missing env var silently widened
//!   the data path to a service-role key. Here missing or
//!   invalid deployment configuration refuses to start
//!   (`Host::start` errors), and a credential whose identity
//!   binding cannot be resolved yields NO principal — never a
//!   stronger one. Configuration absence narrows authority to
//!   zero; it never widens it.
//!
//! Authentication is the §5 adapter, and this crate is that
//! adapter for hosted deployments: a bearer credential names
//! an `IdentityBinding` provisioned in the store, and startup
//! resolves every credential through its binding into the
//! canonical `AuthenticatedPrincipal`, bound to the binding's
//! home tenant. Resolution is startup state, not a per-request
//! store read (follow-up 12): bindings are deployment
//! configuration — the only writer of a binding in a running
//! deployment is this adapter's own startup provisioning, and
//! no kernel command creates, modifies, or deletes one — so
//! a per-request re-read could only ever return what startup
//! already proved, at the price of a store read inside the
//! kernel lock on every request (follow-up 8 priced that lock
//! time: unauthenticated traffic queued behind real work
//! exactly like authenticated traffic). Bindings change
//! through deployment change — a restart — visibly. After
//! resolution provider semantics end: the kernel sees only
//! the principal. Domain reads go through the kernel's read
//! questions (`published_content`); the receipt export is
//! gated by the host to the principal's own tenant, a
//! transport rule that is stricter than the kernel method it
//! wraps, never wider — and the export itself snapshots the
//! chain under the lock and serialises outside it, so the
//! lock's longest tenant no longer holds every mutation
//! waiting while a whole chain renders to JSON. The export
//! also has a paginated form (follow-up 18): any query
//! string (`?after=<seq>&limit=<n>`) answers one bounded
//! page — at most `MAX_PAGE_LIMIT` receipts, cloned under
//! the lock by a store read that copies nothing more —
//! together with the export stream's head as of that
//! page's snapshot, so a reader can walk a chain of any
//! length in bounded responses and check the reassembled
//! stream against the head (the HR-2a completeness shape,
//! carried by the walk itself). The bare route is
//! unchanged, byte for byte.
//!
//! Organelle tools (follow-up 4) are the same shape, one
//! boundary further out. A deployment started with
//! `Host::start_with_organelles` links an organelle host and a
//! set of declared tool bindings; a `POST /t/{tenant}/tools/
//! {codon}/{op}` request is then served by gathering the
//! caller's effective capabilities from the kernel (the
//! pipeline's own computation, exposed as a read) and minting
//! through civic-organelle's `TypedBinding` — the capability
//! values are evaluated on this side, and only the confined,
//! single-use, audience-bound grant crosses. The organelle
//! host's receipt id returns in the response body: the civic
//! request and the host-side execution are receipted end to
//! end, and a minting-stage refusal renders as the binding's
//! typed denial with no organelle call made. A deployment
//! with no declared bindings has no tools surface (the route
//! answers 404), and a binding that misdescribes the linked
//! organelle host refuses startup — F-02's shape, again:
//! configuration absence or error narrows the surface to
//! zero, never wider.
//!
//! Mesh exchange (follow-up 14) is the same shape at the
//! replication boundary. A deployment started with
//! `Host::start_with_mesh` binds the kernel with the node's
//! signing identity (`Kernel::bind_mesh`); the peer
//! declarations already on record in the store stand — serve
//! provisions none, exactly as the CLI's mesh verbs open the
//! kernel. The surface is three routes: `GET /t/{tenant}/
//! mesh/export` and `POST /t/{tenant}/mesh/import`, carrying
//! the very bytes the CLI's file exchange carries — export renders
//! `Kernel::export_ops`' signed operations, import feeds a
//! signed-operation list to `Kernel::import_op`, whose
//! re-execution is the only validation — the host adds no
//! trust of its own (§10: network position is not authority;
//! §11: no mesh-specific CRUD — these are the replication
//! verbs projected, §25, not entity operations). The
//! transport gates only narrow, in the receipts export's
//! idiom: the caller must be a principal bound to the route's
//! tenant, and an import body naming another tenant's
//! operations is refused whole before the kernel is touched.
//! A deployment bound without an identity has no mesh
//! surface (the routes answer 404). As built here there was
//! no sync loop, no peer dialing, no discovery: a peer's
//! operations arrived because someone presented them, and
//! left the same way — the transport moved; the exchange
//! discipline did not. (The sync loop is follow-up 23,
//! below; dialing beyond configured endpoints and discovery
//! remain unbuilt.)
//!
//! The two openings compose (follow-up 19).
//! `Host::start_with_organelles_and_mesh` starts a
//! deployment that is a mesh node AND links an organelle
//! host. There was never a composition problem to solve —
//! `start_impl` takes the identity and the bindings as
//! independent options, and each surface's gates are its
//! own — only a public opening that passed both was
//! missing. The surfaces share the one kernel, the one
//! pipeline and the one lock; neither lends the other
//! authority: a tool call still mints from the caller's
//! own effective capabilities, and an imported operation
//! still faces re-execution, whichever surface was used
//! first.
//!
//! The revocation ceremony has a hosted verb too
//! (follow-up 22). `POST /t/{tenant}/mesh/unpair` performs
//! `Kernel::revoke_peer` for the route's tenant — follow-up
//! 17's deployment-record act, projected the way follow-up
//! 14 projected the exchange verbs. The body names only the
//! peer's node; the tenant is the route's, so the route
//! cannot be spent on another tenant's peer state. The
//! gate is the mesh surface's own (a principal bound to
//! the route's tenant), the kernel's typed refusals keep
//! their names on the wire (`PeerNotDeclared`,
//! `PeerAlreadyRevoked`), and a refused call writes
//! nothing — the kernel reads before it records, and the
//! already-open host kernel has no rebind trace to fear.
//! Success answers the revocation record itself, the same
//! record the deployment log holds. §11 holds throughout:
//! a deployment act beside the pipeline, not a command in
//! it, and no tenant-chain receipt is written.
//!
//! The sync loop (follow-up 23) is the presentation act,
//! automated: a deployment configured with
//! `HostConfig::mesh_sync` runs a loop thread beside the
//! accept loop that, on the configured interval, exchanges
//! with each configured peer — it pulls the peer's export
//! over follow-up 14's route and feeds every operation to
//! this kernel's `import_op`, and pushes this deployment's
//! export to the peer's import route — so the verdicts are
//! the one-shot exchange's verdicts by construction, and
//! §11's discipline is untouched: the loop is a presenter
//! with a timer, and a presenter confers nothing. The
//! configuration is deployment configuration like
//! `stream_kinds` (an interval and, per peer, the node, the
//! tenant, the endpoint to call and the bearer credential
//! to present there — a token the peer's deployment binds
//! to the tenant, held here the way `config.json` holds
//! this deployment's own tokens); absent, no thread exists
//! and presentation remains an act someone performs.
//! A cycle that fails — peer unreachable, a torn or refused
//! response — changes nothing the next cycle cannot safely
//! redo: a response body is parsed whole before any
//! operation in it is applied, and the per-peer cursors
//! (the presenter's bookkeeping, follow-up 9's note (d),
//! kept in memory — a restart re-offers history and import
//! idempotence makes the re-offer safe) advance only over
//! operations with decided verdicts. Revocation stops the
//! loop typed, never silently: before every cycle the loop
//! reads the peer state on record, and a peer this
//! deployment has revoked (`PeerRevoked`) or never declared
//! (`PeerNotDeclared`) ends its exchange with the reason
//! printed; a peer whose import answers our operations
//! `RejectedRemote(PeerRevoked)` has revoked us, and that
//! ends the exchange the same way. Sync configured for a
//! deployment that starts without a node identity refuses
//! the start — a deployment that believes it exchanges
//! must not silently serve as a lesser thing (F-02's shape
//! at this boundary, again).
//!
//! The rendered skin (follow-up 15) is the read surface one
//! layer further out still: `GET /t/{tenant}/skin` serves
//! follow-up 11's page — civic-skin's rendering of the
//! tenant's projection — as this deployment's answer to
//! "show me the community". The gates are the receipts
//! export's, for the same reason: the page is a picture of
//! the tenant's committed state drawn for a reader, so the
//! caller must be a principal bound to the tenant it names,
//! and the projection is computed as that reader (the
//! published-content question inside it answers through the
//! reader's own door, as it does for every reader). The
//! handler takes the two snapshots — `CommunityView` and
//! `RadioStream` — under the kernel lock through
//! civic-project's `ReadView`, releases the lock, and only
//! then renders: the lock's tenants are mutations and
//! imports, not string building (follow-up 12's shape). The
//! renderer receives the snapshots and nothing else — no
//! read handle, no store, no kernel — so the skin's
//! no-authority fence (its one dependency is the projection
//! crate; the page carries no credential, accepts no input,
//! and changes nothing) survives being served: a skin
//! request appends no receipt and mutates no state, and is
//! proven not to by test. The stream's curation — which
//! document kinds the tenant's stream carries — is
//! deployment configuration (`HostConfig::stream_kinds`),
//! because the kinds are presentation data the kernel
//! carries but never interprets; a tenant the configuration
//! does not name curates nothing, which the projection
//! itself calls a legitimate configuration, not an error.

pub mod http;

use civic_core::capability::CapabilityGrant;
use civic_core::identity::IdentityAssurance;
use civic_core::{
    AuthenticatedPrincipal, BindError, Command, ContentDocumentId, DenyReason, ExecutionOutcome,
    IdentityBinding, ImportOutcome, Kernel, MeshError, NodeId, NodeIdentity, PersonId, ReadOutcome,
    Receipt, Repository, Request, SignedOp, TenantId,
};
use civic_organelle::{BindingDenial, DenyKind, ToolBinding, ToolRequest, TypedBinding};
use civic_project::{ProjectionError, ReadView};
use civic_store::{AppendLogStore, MemoryStore};
use http::{HttpRequest, HttpResponse};
use organelle_host::Host as OrganelleHost;
use organelle_manifest::Transport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// A bearer credential, as deployment configuration. The token
/// is the proof; the record names WHERE the authority comes
/// from — an `IdentityBinding` in the store, under its home
/// tenant. The binding on record is the authority for who the
/// principal is; the credential only names it. (A binding never
/// carries a secret — identity.rs — so the secret lives here,
/// in deployment configuration, and nowhere in domain state.)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    pub token: String,
    /// The tenant under which `binding` is provisioned.
    pub tenant: TenantId,
    /// The `IdentityBinding` id this credential resolves.
    pub binding: String,
    /// Must agree with the binding's provider on record.
    pub provider: String,
    /// The assurance this credential's presentation confers
    /// (§5: assurance is a property of the authentication
    /// event, not of the binding).
    pub assurance: IdentityAssurance,
}

/// Deployment configuration for one hosted process. One
/// process serves every tenant named by its credentials,
/// bindings, and routes — tenants differ by configuration
/// only, in one build, with no tenant-specific code (§31).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostConfig {
    pub bind_addr: String,
    pub credentials: Vec<Credential>,
    /// Identity bindings this deployment provisions into the
    /// store at startup (adapter provisioning, the same
    /// standing as bootstrap grants at `Kernel::bind`).
    #[serde(default)]
    pub bindings: Vec<IdentityBinding>,
    /// Host-header tenant routes: exact host (lowercase, no
    /// port) => tenant. There is deliberately no wildcard and
    /// no fallback entry.
    #[serde(default)]
    pub host_routes: BTreeMap<String, TenantId>,
    /// Deployment bootstrap grants (e.g. a platform operator's
    /// `tenant.create`), recorded by `Kernel::bind`.
    #[serde(default)]
    pub bootstrap_grants: Vec<CapabilityGrant>,
    /// Per-tenant stream curation for the rendered skin:
    /// tenant => the document kinds its curated stream
    /// (civic-project's radio projection) carries. The kinds
    /// are tenant presentation data — the World Pack names
    /// them for a fixture; a deployment names them here, in
    /// configuration, the same standing as `host_routes`.
    /// A tenant absent from this map curates nothing.
    #[serde(default)]
    pub stream_kinds: BTreeMap<TenantId, Vec<String>>,
    /// Mesh sync (follow-up 23): the standing exchange
    /// loop's configuration — an interval and the peer
    /// endpoints this deployment calls. Absent: no loop
    /// thread exists, and the mesh surface is follow-up
    /// 14's exactly (presentation is an act someone
    /// performs). Present on a start that carries no node
    /// identity: startup refuses (`HostError::
    /// MeshSyncWithoutIdentity`).
    #[serde(default)]
    pub mesh_sync: Option<MeshSyncConfig>,
}

/// Mesh sync configuration (follow-up 23): the deployment's
/// standing instruction to keep its configured peers
/// exchanged without an operator carrying operations
/// between serve processes. Deployment configuration in
/// `HostConfig`, the `stream_kinds` standing: it names
/// behaviour for THIS deployment and provisions nothing
/// into any tenant's domain state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshSyncConfig {
    /// Seconds between sync cycles. Required, and zero
    /// refuses startup: a loop with no interval is a
    /// configuration error, not a default waiting to be
    /// invented.
    pub interval_secs: u64,
    /// The peers this deployment exchanges with. Each is
    /// checked against the peer declarations on record
    /// before every cycle; a peer the record does not
    /// support ends its exchange, typed (see
    /// `MeshSyncStop`).
    #[serde(default)]
    pub peers: Vec<MeshSyncPeer>,
}

/// One configured sync peer (follow-up 23). The endpoint
/// and the credential are the operator's declaration, of
/// the same standing as the pairing artifact's `address`
/// (follow-up 9: declared reachability data — pairing
/// never verified it, and the loop learns only by calling
/// it). The token is a bearer credential the PEER
/// deployment has bound to the tenant; the peer's mesh
/// gate decides what presenting it allows, which is
/// presentation only (§10) — every operation is still
/// validated by the receiving kernel against its own
/// state, so a token in the wrong hands buys the chance
/// to offer operations that then face `import_op`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshSyncPeer {
    /// The peer's node name: the declaration this
    /// deployment holds under this name, for `tenant`,
    /// is the one the loop checks before every cycle.
    pub node: NodeId,
    /// The tenant exchanged with this peer. Peer
    /// declarations are per-tenant and the mesh routes
    /// are the tenant's, so the pairing of node and
    /// tenant is the configuration's atom.
    pub tenant: TenantId,
    /// The peer's serve base: `http://host[:port]`, no
    /// path — the loop builds the tenant's mesh routes
    /// under it. Plain HTTP is the only transport this
    /// host speaks; anything else refuses startup.
    pub url: String,
    /// The bearer credential to present to the peer,
    /// bound to `tenant` in the peer's deployment.
    pub token: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// No credentials configured: a host without auth material
    /// refuses to start rather than run in some wider mode
    /// (F-02 at the deployment boundary).
    NoAuthMaterial,
    /// Two credentials carry the same token.
    DuplicateCredential,
    /// A credential names a binding that is not in the store
    /// after provisioning: the deployment's auth material is
    /// incomplete, so the deployment does not exist.
    DanglingCredential { tenant: TenantId, binding: String },
    /// A provisioned binding disagrees with the binding
    /// already on record under the same (tenant, id).
    BindingConflict { tenant: TenantId, binding: String },
    /// A credential and its binding disagree on provider.
    ProviderMismatch { tenant: TenantId, binding: String },
    /// The kernel refused the store (ST-02 bind checks).
    KernelBind(BindError),
    /// A declared tool binding misdescribes the organelle
    /// host it binds to (unregistered codon, missing op, a
    /// capability name the manifest does not require): the
    /// deployment refuses to start rather than serve a tools
    /// surface wider or other than the contracts support.
    ToolBinding(String),
    /// A store operation failed during startup.
    Store(String),
    /// Mesh sync is configured but the start carries no
    /// node identity (follow-up 23): the loop could sign
    /// no export and no peer could know this node, so the
    /// deployment refuses to start rather than silently
    /// serve without the exchange it was configured for
    /// (F-02's shape at this boundary, again).
    MeshSyncWithoutIdentity,
    /// The mesh sync configuration is malformed
    /// (follow-up 23): a zero interval, a peer endpoint
    /// that is not a plain `http://host[:port]` base, an
    /// empty peer token, or the same (tenant, node)
    /// named twice. The string names the exact defect.
    MeshSyncInvalid(String),
}

pub struct Host<S: Repository + Send + 'static> {
    kernel: Mutex<Kernel<S>>,
    credentials: Vec<Credential>,
    /// Each credential's principal, resolved once at startup
    /// against the binding on record (see the crate docs):
    /// `principals[i]` is who `credentials[i]`'s bearer token
    /// authenticates as. The §5 adapter answers "who is
    /// calling" from this startup state — it never touches
    /// the store, or the kernel lock, to resolve a request.
    principals: Vec<AuthenticatedPrincipal>,
    host_routes: BTreeMap<String, TenantId>,
    /// The declared organelle tool bindings, validated against
    /// the linked organelle host at startup. `None` is a
    /// deployment with no tools surface at all.
    tools: Option<Arc<TypedBinding>>,
    /// Whether the kernel was bound with a node identity
    /// (`Host::start_with_mesh`). The identity itself lives
    /// in the kernel; this flag is the host's knowledge that
    /// the mesh exchange surface exists in this deployment —
    /// `false` and the mesh routes answer 404, in exactly the
    /// way an undeclared tools surface does.
    mesh: bool,
    /// The deployment's per-tenant stream curation, from
    /// configuration: the document kinds the skin route
    /// hands the radio projection for each tenant.
    stream_kinds: BTreeMap<TenantId, Vec<String>>,
    /// The mesh sync configuration this deployment started
    /// with (follow-up 23), if any. `serve` reads it to
    /// spawn the loop thread; the cycle method reads the
    /// peer entries it is handed.
    sync: Option<MeshSyncConfig>,
    /// Per-peer sync cursors (follow-up 23), keyed by
    /// (tenant, node): the highest origin chain position
    /// pulled from that peer and the highest pushed to it.
    /// The presenter's bookkeeping (follow-up 9's note
    /// (d)), kept in memory on purpose: the cursors are an
    /// optimisation, never a correctness input — a restart
    /// zeroes them, history is re-offered, and import
    /// idempotence answers the re-offer `AlreadyRecorded`.
    sync_cursors: Mutex<BTreeMap<(TenantId, NodeId), MeshSyncCursors>>,
}

/// One peer's sync cursors (follow-up 23): origin chain
/// positions in the PEER's chain for `pulled` (its ops, as
/// offered by its export) and in THIS deployment's chain
/// for `pushed` (our ops, as offered to its import) — each
/// cursor is a position in the chain whose export it
/// windows, which is the chain `export_ops` reads.
#[derive(Clone, Copy, Default)]
struct MeshSyncCursors {
    pulled: u64,
    pushed: u64,
}

/// The outcome of one mesh sync cycle against one peer
/// (follow-up 23). Verdicts are the one-shot exchange's own
/// strings (the host's `import_verdict` projection): for a
/// pulled op, this kernel's verdict; for a pushed op, the
/// peer's, carried back in its import response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshSyncOutcome {
    /// The cycle completed both halves (a half with no
    /// operations to move completes empty).
    Exchanged {
        pushed: Vec<(String, String)>,
        pulled: Vec<(String, String)>,
    },
    /// The cycle failed at a named stage — peer
    /// unreachable, a torn or refused response, a store
    /// failure — and changed nothing the next cycle cannot
    /// safely redo: a response body is parsed whole before
    /// any operation in it is applied, and cursors advanced
    /// only over operations with decided verdicts. The
    /// loop retries next cycle.
    Failed { stage: &'static str, error: String },
    /// Exchange with this peer has ended, for the typed
    /// reason. The operations exchanged before the stop
    /// are carried so the loop's report is complete. The
    /// loop does not retry a stopped peer: re-pairing is
    /// an operator ceremony whose shape includes
    /// restarting serve (follow-up 22's rotation), and the
    /// restarted loop re-reads the peer state on record.
    Stopped {
        reason: MeshSyncStop,
        pushed: Vec<(String, String)>,
        pulled: Vec<(String, String)>,
    },
}

/// Why a sync peer's exchange ended (follow-up 23). The
/// names are the kernel's own, so the loop's printed
/// report and the verdict registry cannot drift apart in
/// meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshSyncStop {
    /// This deployment revoked the peer: follow-up 17's
    /// revocation record stands, `get_peer` answers
    /// nothing, and imports from the peer would refuse
    /// `PeerRevoked` — the loop stops offering ours and
    /// asking for theirs.
    PeerRevoked,
    /// No declaration for this (tenant, node) stands and
    /// none was revoked: the configuration names a node
    /// this deployment never paired with.
    PeerNotDeclared,
    /// The peer's import answered our operation
    /// `RejectedRemote(PeerRevoked)`: the peer revoked
    /// THIS node. Our declaration of them is untouched —
    /// revocation is one-directional — but exchange is
    /// two-directional or it is nothing, so the loop ends
    /// it and says why.
    RevokedByPeer,
}

impl MeshSyncStop {
    /// The name the loop's report carries — the kernel's
    /// vocabulary, verbatim.
    fn name(self) -> &'static str {
        match self {
            MeshSyncStop::PeerRevoked => "PeerRevoked",
            MeshSyncStop::PeerNotDeclared => "PeerNotDeclared",
            MeshSyncStop::RevokedByPeer => "RejectedRemote(PeerRevoked)",
        }
    }
}

impl<S: Repository + Send + 'static> Host<S> {
    /// Start a hosted deployment over `store`.
    ///
    /// Order matters and is fail-closed throughout: validate
    /// the configuration's shape, provision its identity
    /// bindings, prove every credential resolves against the
    /// store as it now stands, and only then bind the kernel
    /// (which runs its own ST-02 capability checks). Any
    /// failure aborts startup; there is no degraded mode.
    pub fn start(store: S, config: HostConfig) -> Result<Self, HostError> {
        Self::start_impl(store, config, None, None)
    }

    /// Start a hosted deployment as a mesh node (follow-up
    /// 14): the kernel binds through `Kernel::bind_mesh` with
    /// the deployment's node identity, so the deployment can
    /// sign its exports and its op log becomes exchangeable
    /// over the mesh surface. Peer declarations are NOT
    /// provisioned here — the declarations on record in the
    /// store (recorded by the pairing path at bind) stand as
    /// they are, the same opening the CLI's mesh verbs use.
    /// The identity is deployment secret material supplied by
    /// the operator surface (the CLI derives it from
    /// `mesh.json`); it is never read from `HostConfig`,
    /// because configuration is not where this deployment
    /// keeps its secrets.
    pub fn start_with_mesh(
        store: S,
        config: HostConfig,
        node: NodeIdentity,
    ) -> Result<Self, HostError> {
        Self::start_impl(store, config, None, Some(node))
    }

    /// Start a hosted deployment with an organelle host linked
    /// (follow-up 4): the deployment's declared tool bindings
    /// are validated against the organelle host's live
    /// manifests before the deployment exists — a binding that
    /// misdescribes them refuses startup with
    /// `HostError::ToolBinding`. An empty binding set links
    /// the organelle host but declares no tools surface.
    pub fn start_with_organelles(
        store: S,
        config: HostConfig,
        organelles: Arc<OrganelleHost>,
        tool_bindings: Vec<ToolBinding>,
    ) -> Result<Self, HostError> {
        Self::start_impl(store, config, Some((organelles, tool_bindings)), None)
    }

    /// Start a hosted deployment with an organelle host
    /// linked AND as a mesh node (follow-up 19): the
    /// composition of `start_with_organelles` and
    /// `start_with_mesh`, and nothing more. `start_impl`
    /// has always taken the two openings as independent
    /// options — the kernel binds through `bind_mesh` when
    /// an identity is supplied, the tools surface binds
    /// against the organelle host's live manifests when
    /// bindings are declared — so this constructor passes
    /// both through, in the same order, under the same
    /// fail-closed startup: a misdeclared binding refuses
    /// startup exactly as it does without an identity, an
    /// expired capability still refuses at minting, and an
    /// imported operation still faces `import_op`'s
    /// re-execution. The surfaces share one kernel and one
    /// pipeline, never each other's authority.
    pub fn start_with_organelles_and_mesh(
        store: S,
        config: HostConfig,
        organelles: Arc<OrganelleHost>,
        tool_bindings: Vec<ToolBinding>,
        node: NodeIdentity,
    ) -> Result<Self, HostError> {
        Self::start_impl(store, config, Some((organelles, tool_bindings)), Some(node))
    }

    fn start_impl(
        mut store: S,
        config: HostConfig,
        organelles: Option<(Arc<OrganelleHost>, Vec<ToolBinding>)>,
        mesh: Option<NodeIdentity>,
    ) -> Result<Self, HostError> {
        if config.credentials.is_empty() {
            return Err(HostError::NoAuthMaterial);
        }
        for (i, a) in config.credentials.iter().enumerate() {
            if a.token.is_empty() {
                return Err(HostError::DanglingCredential {
                    tenant: a.tenant.clone(),
                    binding: a.binding.clone(),
                });
            }
            if config.credentials[i + 1..]
                .iter()
                .any(|b| token_eq(&a.token, &b.token))
            {
                return Err(HostError::DuplicateCredential);
            }
        }

        // Mesh sync configuration is deployment configuration
        // and is validated as shape here, with the rest of
        // the configuration's shape (follow-up 23): a loop
        // that cannot run as configured refuses the start,
        // never a degraded serve. Whether the start carries
        // the identity the loop needs is decided at the
        // kernel bind, where the identity is in hand.
        if let Some(sync) = &config.mesh_sync {
            validate_mesh_sync(sync)?;
        }

        // Adapter provisioning: this deployment's identity
        // bindings enter the store before the kernel binds,
        // exactly as bootstrap grants enter at bind. A binding
        // already on record must agree byte-for-byte; a
        // disagreement is a configuration error, not an update
        // (bindings change through deployment change, visibly).
        for binding in &config.bindings {
            match store.get_binding(&binding.tenant, &binding.id) {
                Ok(Some(existing)) if existing == *binding => {}
                Ok(Some(_)) => {
                    return Err(HostError::BindingConflict {
                        tenant: binding.tenant.clone(),
                        binding: binding.id.clone(),
                    })
                }
                Ok(None) => store
                    .commit_binding(None, binding.clone())
                    .map_err(|e| HostError::Store(format!("{e:?}")))?,
                Err(e) => return Err(HostError::Store(format!("{e:?}"))),
            }
        }

        // Every credential must resolve NOW. A deployment whose
        // auth material is partly missing does not start partly
        // permissive — it does not start (F-02). The principal
        // each credential resolves to is kept: it is the §5
        // adapter's answer for the deployment's whole life,
        // because the binding it was resolved from is
        // deployment configuration that nothing in the kernel
        // can change under a running host (see the crate docs).
        let mut principals = Vec::with_capacity(config.credentials.len());
        for cred in &config.credentials {
            let binding = store
                .get_binding(&cred.tenant, &cred.binding)
                .map_err(|e| HostError::Store(format!("{e:?}")))?
                .ok_or_else(|| HostError::DanglingCredential {
                    tenant: cred.tenant.clone(),
                    binding: cred.binding.clone(),
                })?;
            if binding.provider != cred.provider {
                return Err(HostError::ProviderMismatch {
                    tenant: cred.tenant.clone(),
                    binding: cred.binding.clone(),
                });
            }
            principals.push(AuthenticatedPrincipal::new(
                binding.person,
                cred.assurance,
                Some(binding.tenant),
            ));
        }

        // The kernel binds last-but-one, through the mesh
        // bind when this deployment is a node: `bind_mesh`
        // with no declarations to provision — the store's
        // records are the peer state, and re-provisioning
        // them from a second source at serve time would give
        // pairing two writers. Without an identity this is
        // the ordinary `Kernel::bind`, byte for byte.
        let mesh_enabled = mesh.is_some();
        if config.mesh_sync.is_some() && !mesh_enabled {
            return Err(HostError::MeshSyncWithoutIdentity);
        }
        let kernel = match mesh {
            Some(node) => Kernel::bind_mesh(store, config.bootstrap_grants, Some(node), Vec::new()),
            None => Kernel::bind(store, config.bootstrap_grants),
        }
        .map_err(HostError::KernelBind)?;

        // The tools surface binds last and fails the same way
        // everything else here fails: at startup, by refusal.
        // `TypedBinding::new` checks every declared binding
        // against the organelle host's live manifests (codon
        // registered, op exists, the manifest's required
        // capability equals the declared name) — a deployment
        // whose tools surface misdescribes its contracts does
        // not exist.
        let tools = match organelles {
            Some((organelle_host, bindings)) if !bindings.is_empty() => Some(Arc::new(
                TypedBinding::new(organelle_host, Transport::Native, bindings)
                    .map_err(|e| HostError::ToolBinding(e.0))?,
            )),
            _ => None,
        };
        Ok(Self {
            kernel: Mutex::new(kernel),
            credentials: config.credentials,
            principals,
            host_routes: config.host_routes,
            tools,
            mesh: mesh_enabled,
            stream_kinds: config.stream_kinds,
            sync: config.mesh_sync,
            sync_cursors: Mutex::new(BTreeMap::new()),
        })
    }

    /// The §5 adapter: resolve the request's bearer credential
    /// into the canonical principal startup produced for it,
    /// bound to its binding's home tenant. Any failure — no
    /// header, unknown token — yields NO principal. The kernel
    /// then decides what an unauthenticated request may do
    /// (for mutations: nothing, receipted). Resolution reads
    /// no store and takes no lock (follow-up 12): the binding
    /// was read once, at startup, when its absence or
    /// disagreement refused the deployment's existence — a
    /// per-request re-read under the kernel lock bought no
    /// verdict this lookup does not already give, because no
    /// code path in a running deployment writes bindings.
    fn resolve_principal(&self, req: &HttpRequest) -> Option<AuthenticatedPrincipal> {
        let token = req
            .header("authorization")?
            .strip_prefix("Bearer ")
            .or_else(|| req.header("authorization")?.strip_prefix("bearer "))?;
        let idx = self
            .credentials
            .iter()
            .position(|c| token_eq(&c.token, token))?;
        self.principals.get(idx).cloned()
    }

    /// Tenant selection (§3 at the boundary). Two selector
    /// sources exist — the `/t/{tenant}` path prefix and the
    /// Host route table — and the three absence shapes map to
    /// the kernel's own typed denials:
    ///
    /// - both present, different -> Ambiguous (Err)
    /// - neither present -> Missing (Err)
    /// - exactly one -> that tenant (Ok)
    ///
    /// An Ok tenant is not asserted to exist; existence is the
    /// kernel's stage-1 question, not the host's.
    fn select_tenant(
        &self,
        path_tenant: Option<&str>,
        req: &HttpRequest,
    ) -> Result<TenantId, DenyReason> {
        let host_tenant = req
            .header("host")
            .map(|h| h.to_ascii_lowercase())
            .and_then(|h| {
                self.host_routes
                    .get(h.split(':').next().unwrap_or(""))
                    .cloned()
            });
        match (path_tenant, host_tenant) {
            (Some(p), Some(h)) if TenantId::new(p) != h => Err(DenyReason::AmbiguousTenant),
            (Some(p), _) => Ok(TenantId::new(p)),
            (None, Some(h)) => Ok(h),
            (None, None) => Err(DenyReason::MissingTenant),
        }
    }

    /// Handle one request. `now` is caller-supplied (the
    /// server passes wall-clock seconds; the core never reads
    /// a clock, and neither does this handler).
    pub fn handle(&self, req: &HttpRequest, now: i64) -> HttpResponse {
        // The request target may carry a query string (the
        // mesh export's `after` cursor is the first consumer);
        // routing sees the path alone, handlers see both.
        let (path_only, query) = match req.path.split_once('?') {
            Some((p, q)) => (p, q),
            None => (req.path.as_str(), ""),
        };
        let segments: Vec<&str> = path_only.split('/').filter(|s| !s.is_empty()).collect();
        if segments.as_slice() == ["health"] {
            return HttpResponse::text(200, "ok");
        }
        let (path_tenant, route): (Option<&str>, &[&str]) =
            if segments.first() == Some(&"t") && segments.len() >= 2 {
                (Some(segments[1]), &segments[2..])
            } else {
                (None, &segments[..])
            };

        match route {
            ["commands"] => self.handle_commands(path_tenant, req, now),
            ["receipts"] => self.handle_receipts(path_tenant, req, query),
            ["skin"] => self.handle_skin(path_tenant, req),
            ["content", document] => self.handle_content(path_tenant, document, req),
            ["tools", codon, op] => self.handle_tool(path_tenant, codon, op, req, now),
            ["mesh", "export"] => self.handle_mesh_export(path_tenant, req, query),
            ["mesh", "import"] => self.handle_mesh_import(path_tenant, req, now),
            ["mesh", "unpair"] => self.handle_mesh_unpair(path_tenant, req),
            _ => HttpResponse::json(404, &serde_json::json!({ "error": "no such route" })),
        }
    }

    fn handle_commands(
        &self,
        path_tenant: Option<&str>,
        req: &HttpRequest,
        now: i64,
    ) -> HttpResponse {
        if req.method != "POST" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            // No well-formed Request exists without a tenant:
            // the host renders the kernel's own verdict type
            // and constructs nothing.
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        let command: Command = match serde_json::from_slice(&req.body) {
            Ok(c) => c,
            Err(e) => {
                return outcome_response(ExecutionOutcome::Denied(DenyReason::SchemaInvalid(
                    format!("command body is not a typed command projection: {e}"),
                )))
            }
        };
        // Resolution is startup state (follow-up 12): it is
        // answered before the lock is taken, so the adapter's
        // half of the denial path — "who is calling" — never
        // queues behind, or adds to, the kernel's serial work.
        // The lock is then held for exactly the execution,
        // whose receipted verdict (a denial for an
        // unauthenticated request included) is the kernel's.
        let principal = self.resolve_principal(req);
        let request = Request {
            tenant: Some(tenant),
            principal,
            command,
        };
        let outcome = {
            let mut kernel = self.kernel.lock().expect("kernel lock");
            kernel.execute(&request, now)
        };
        outcome_response(outcome)
    }

    /// The receipts export: `GET /t/{tenant}/receipts`, in
    /// two forms. The bare route is the whole export stream
    /// (the tenant's subsequence of the chain) as one JSON
    /// array — the form every existing reader speaks, byte
    /// for byte what it has always been. Any query string
    /// selects the paginated form (follow-up 18):
    /// `?after=<seq>&limit=<n>` (either parameter, or both)
    /// answers one bounded page as a JSON object —
    /// `{ receipts, next_after, head }` — where `head` is
    /// the export stream's head (count, last chain position,
    /// last content id) as of the page's snapshot, the
    /// HR-2a expectation a reassembled walk is checked
    /// against, and `next_after` is the cursor the next
    /// page request carries. The page is one bounded store
    /// read under the lock (at most `limit` receipts are
    /// cloned, however long the chain grows) and the body
    /// renders after the guard drops, as the whole export's
    /// does (follow-up 12). A cursor at or past the head is
    /// an empty page carrying the current head, not an
    /// error: a walker learns it is done from the head.
    fn handle_receipts(
        &self,
        path_tenant: Option<&str>,
        req: &HttpRequest,
        query: &str,
    ) -> HttpResponse {
        if req.method != "GET" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        // The page request is parsed before the principal is
        // resolved, in the mesh export's order: a malformed
        // cursor is a SchemaInvalid whatever credential the
        // request carries. Parsing is strict — an unknown
        // key, a repeated key, or an unparseable value is an
        // error, never a guess — because this surface is
        // evidence: a reader who mistyped a parameter must
        // not be silently handed a different export than the
        // one they asked for.
        let page_request = if query.is_empty() {
            None
        } else {
            match parse_page_query(query) {
                Ok(p) => Some(p),
                Err(e) => {
                    return outcome_response(ExecutionOutcome::Denied(DenyReason::SchemaInvalid(
                        format!("receipts export query is not a valid page request: {e}"),
                    )))
                }
            }
        };
        // Transport gate, stricter than the kernel method it
        // wraps: a tenant's receipt chain is that tenant's
        // evidence, so the export answers only a principal
        // bound to the tenant it names. `export_receipts`
        // itself is tenant-filtered; this gate decides WHO may
        // ask. It can only narrow, never widen. The gate is
        // answered from startup resolution state, before any
        // lock is taken (follow-up 12).
        let principal = match self.resolve_principal(req) {
            None => return outcome_response(ExecutionOutcome::Denied(DenyReason::Unauthenticated)),
            Some(p) => p,
        };
        if principal.bound_tenant.as_ref() != Some(&tenant) {
            return outcome_response(ExecutionOutcome::Denied(
                DenyReason::PrincipalBoundElsewhere,
            ));
        }
        if let Some((after, limit)) = page_request {
            // One bounded snapshot under the lock: the
            // kernel's page read clones at most `limit`
            // receipts and counts the stream's head in the
            // same pass, so the lock is held for a page's
            // worth of copying however long the chain
            // grows — the whole export's remaining cost
            // (follow-up 12's finding) is the one this form
            // removes. The body renders after the guard
            // drops, as the whole export's does.
            let page = {
                let kernel = self.kernel.lock().expect("kernel lock");
                match kernel.export_receipts_page(&tenant, after, limit) {
                    Ok(p) => p,
                    Err(e) => {
                        return HttpResponse::json(
                            503,
                            &serde_json::json!({
                                "error": format!("receipt export unavailable: {e:?}")
                            }),
                        )
                    }
                }
            };
            let next_after = page.receipts.last().map(|r| r.seq).or(after);
            return HttpResponse::json(
                200,
                &serde_json::json!({
                    "receipts": page.receipts,
                    "next_after": next_after,
                    "head": page.head,
                }),
            );
        }
        // Snapshot under the lock, serialise outside it
        // (follow-up 12). The export was the lock's longest
        // tenant (follow-up 8): rendering a whole chain to
        // JSON while holding the lock made every mutation in
        // the deployment wait for one reader's response body.
        // What the lock must protect is the snapshot — the
        // tenant's receipts as of one moment, in chain order —
        // and that is all it is held for now; the verdict and
        // the body bytes are exactly what they were.
        let receipts = {
            let kernel = self.kernel.lock().expect("kernel lock");
            match kernel.export_receipts(&tenant) {
                Ok(r) => r,
                Err(e) => {
                    return HttpResponse::json(
                        503,
                        &serde_json::json!({
                            "error": format!("receipt export unavailable: {e:?}")
                        }),
                    )
                }
            }
        };
        HttpResponse::json(
            200,
            &serde_json::to_value(&receipts).unwrap_or(serde_json::Value::Null),
        )
    }

    /// The rendered skin (follow-up 15):
    /// `GET /t/{tenant}/skin`.
    ///
    /// Follow-up 11's page, served. The gates are the
    /// receipts export's, in its idiom (transport rules
    /// stricter than the read they wrap, never wider): the
    /// caller must be a principal bound to the tenant the
    /// route names, answered from startup resolution state
    /// before any lock is taken (follow-up 12). The
    /// projection is then computed as that principal — the
    /// reader whose door the published-content question
    /// answers through — by civic-project's `ReadView`, an
    /// immutable borrow of the kernel: the two snapshots
    /// are taken under the lock and the lock is released
    /// before civic-skin renders them, so rendering holds
    /// no kernel time (the export's lesson, follow-up 12).
    /// What crosses to the renderer is the snapshots and
    /// nothing else — the skin's fence is a property of its
    /// inputs, and serving does not widen them. A tenant
    /// the kernel does not hold answers the kernel's own
    /// `UnknownTenant` verdict, rendered by the host as it
    /// renders every stage-1 denial: the host does not
    /// pre-judge existence (Phase 8's rule), the projection
    /// merely reports it first.
    fn handle_skin(&self, path_tenant: Option<&str>, req: &HttpRequest) -> HttpResponse {
        if req.method != "GET" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        let principal = match self.resolve_principal(req) {
            None => return outcome_response(ExecutionOutcome::Denied(DenyReason::Unauthenticated)),
            Some(p) => p,
        };
        if principal.bound_tenant.as_ref() != Some(&tenant) {
            return outcome_response(ExecutionOutcome::Denied(
                DenyReason::PrincipalBoundElsewhere,
            ));
        }
        let kinds: &[String] = self
            .stream_kinds
            .get(&tenant)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        // Snapshots under the lock, rendering outside it.
        // The view is a value the caller owns; nothing the
        // renderer does can reach back through it.
        let snapshots = {
            let kernel = self.kernel.lock().expect("kernel lock");
            let view = ReadView::new(&kernel);
            match view.community_view(&tenant, Some(&principal)) {
                Ok(community) => match view.radio_stream(&tenant, Some(&principal), kinds) {
                    Ok(stream) => Ok((community, stream)),
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            }
        };
        match snapshots {
            Ok((community, stream)) => {
                HttpResponse::html(200, &civic_skin::render_page(&community, &stream))
            }
            Err(ProjectionError::UnknownTenant(_)) => {
                outcome_response(ExecutionOutcome::Denied(DenyReason::UnknownTenant))
            }
            Err(ProjectionError::Store(e)) => HttpResponse::json(
                503,
                &serde_json::json!({ "error": format!("skin projection unavailable: {e}") }),
            ),
        }
    }

    /// One mesh export (follow-up 14):
    /// `GET /t/{tenant}/mesh/export[?after=<seq>]`.
    ///
    /// The response body is `Kernel::export_ops`' signed
    /// operations in their ordinary serde projection — the
    /// same bytes, in the same shape, that the CLI's
    /// `mesh export` writes to the file an operator carries.
    /// The gates are the receipts export's, for the same
    /// reason: what leaves this route is the tenant's signed
    /// history, so the caller must be a principal bound to
    /// the tenant it names. The operations are snapshotted
    /// under the lock and serialised outside it (follow-up
    /// 12's shape): the lock's tenants are mutations and
    /// imports, not rendering.
    fn handle_mesh_export(
        &self,
        path_tenant: Option<&str>,
        req: &HttpRequest,
        query: &str,
    ) -> HttpResponse {
        if req.method != "GET" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        if !self.mesh {
            return HttpResponse::json(
                404,
                &serde_json::json!({ "error": "no mesh surface in this deployment" }),
            );
        }
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        let after = match query_after(query) {
            Ok(a) => a,
            Err(e) => {
                return outcome_response(ExecutionOutcome::Denied(DenyReason::SchemaInvalid(
                    format!("mesh export query is not a valid export request: {e}"),
                )))
            }
        };
        let principal = match self.resolve_principal(req) {
            None => return outcome_response(ExecutionOutcome::Denied(DenyReason::Unauthenticated)),
            Some(p) => p,
        };
        if principal.bound_tenant.as_ref() != Some(&tenant) {
            return outcome_response(ExecutionOutcome::Denied(
                DenyReason::PrincipalBoundElsewhere,
            ));
        }
        let exported = {
            let kernel = self.kernel.lock().expect("kernel lock");
            kernel.export_ops(&tenant, after)
        };
        match exported {
            Ok(ops) => HttpResponse::json(
                200,
                &serde_json::to_value(&ops).unwrap_or(serde_json::Value::Null),
            ),
            Err(e) => HttpResponse::json(
                503,
                &serde_json::json!({ "error": format!("mesh export unavailable: {e:?}") }),
            ),
        }
    }

    /// One mesh import (follow-up 14):
    /// `POST /t/{tenant}/mesh/import`, body a signed-operation
    /// list in the CLI file exchange's projection.
    ///
    /// Every operation is fed to `Kernel::import_op` — Phase
    /// 10's independent validation verbatim (idempotence,
    /// tenant boundary, declared peer, signature, envelope
    /// coherence, re-execution) — and the response carries
    /// each op's verdict in the CLI's own verdict strings.
    /// Verdicts are data and the status is 200; an `Unknown`
    /// outcome (infrastructure failure — nothing was decided)
    /// renders 503, the CLI's non-zero exit in transport
    /// shape, with the re-import remedy safe by idempotence.
    ///
    /// Two transport gates narrow before the kernel is
    /// touched, in the receipts idiom (stricter than the
    /// kernel method, never wider): the caller must be a
    /// principal bound to the route's tenant, and every
    /// operation in the body must name that tenant — a body
    /// carrying another tenant's operations is refused whole,
    /// so a presenter cannot spend this route on a tenant
    /// their credential does not belong to. The kernel would
    /// answer a foreign op on its own terms; the route simply
    /// does not carry it, exactly as the receipts route does
    /// not carry another tenant's chain.
    fn handle_mesh_import(
        &self,
        path_tenant: Option<&str>,
        req: &HttpRequest,
        now: i64,
    ) -> HttpResponse {
        if req.method != "POST" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        if !self.mesh {
            return HttpResponse::json(
                404,
                &serde_json::json!({ "error": "no mesh surface in this deployment" }),
            );
        }
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        let ops: Vec<SignedOp> = match serde_json::from_slice(&req.body) {
            Ok(o) => o,
            Err(e) => {
                return outcome_response(ExecutionOutcome::Denied(DenyReason::SchemaInvalid(
                    format!("import body is not a signed-operation list projection: {e}"),
                )))
            }
        };
        if let Some(foreign) = ops.iter().find(|op| op.envelope.tenant != tenant) {
            return outcome_response(ExecutionOutcome::Denied(DenyReason::SchemaInvalid(
                format!(
                    "operation {} names tenant {}, this route serves tenant {tenant}",
                    foreign.op_id(),
                    foreign.envelope.tenant
                ),
            )));
        }
        let principal = match self.resolve_principal(req) {
            None => return outcome_response(ExecutionOutcome::Denied(DenyReason::Unauthenticated)),
            Some(p) => p,
        };
        if principal.bound_tenant.as_ref() != Some(&tenant) {
            return outcome_response(ExecutionOutcome::Denied(
                DenyReason::PrincipalBoundElsewhere,
            ));
        }
        let mut kernel = self.kernel.lock().expect("kernel lock");
        let mut outcomes = Vec::with_capacity(ops.len());
        let mut any_unknown = false;
        for op in &ops {
            let outcome = kernel.import_op(op, now);
            if matches!(outcome, ImportOutcome::Unknown(_)) {
                any_unknown = true;
            }
            outcomes.push(serde_json::json!({
                "op_id": op.op_id(),
                "verdict": import_verdict(&outcome),
            }));
        }
        HttpResponse::json(
            if any_unknown { 503 } else { 200 },
            &serde_json::json!({ "outcomes": outcomes }),
        )
    }

    /// One hosted peer revocation (follow-up 22):
    /// `POST /t/{tenant}/mesh/unpair`, body the peer's node
    /// name in a small projection — `{"node": "<name>"}` —
    /// the CLI's `mesh unpair --node` in transport shape.
    ///
    /// The act is `Kernel::revoke_peer` for the route's
    /// tenant, verbatim. The kernel reads the peer state
    /// first and either records the revocation or refuses
    /// typed, writing nothing; the host's kernel is already
    /// open, so the CLI's read-before-write discipline
    /// (refuse before opening, lest the rebind's grant trace
    /// land in the log) has no analogue here — a refused
    /// call appends nothing, which the surface test proves
    /// byte for byte against the deployment log. The
    /// ceremony is a deployment act (§11, the mapping
    /// follow-up 9 established for pairing itself): it
    /// writes a deployment record, never a tenant-chain
    /// receipt, and it never enters the command pipeline.
    ///
    /// The transport gate is the mesh surface's own, in the
    /// receipts idiom: the caller must be a principal bound
    /// to the route's tenant. The credential gates only who
    /// may *ask* this node to revoke; the revocation's
    /// force is the node's own record, not the network
    /// (§10). The body names only a node — the tenant is
    /// the route's — so the route cannot be spent on
    /// another tenant's peer state. Success answers 200
    /// with the revocation record itself, the same record
    /// the deployment log holds: the act is provable from
    /// the response and from the record alone. The typed
    /// refusals keep the kernel's names, under the host's
    /// standing status summaries: `PeerNotDeclared` renders
    /// 404 (no such peer stands for this tenant — the
    /// NotFound summary), `PeerAlreadyRevoked` 409 (the
    /// act conflicts with the revocation that already
    /// stands — the Conflict summary); an infrastructure
    /// failure renders 503 in the mesh export's idiom.
    fn handle_mesh_unpair(&self, path_tenant: Option<&str>, req: &HttpRequest) -> HttpResponse {
        if req.method != "POST" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        if !self.mesh {
            return HttpResponse::json(
                404,
                &serde_json::json!({ "error": "no mesh surface in this deployment" }),
            );
        }
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        let body: UnpairRequest = match serde_json::from_slice(&req.body) {
            Ok(b) => b,
            Err(e) => {
                return outcome_response(ExecutionOutcome::Denied(DenyReason::SchemaInvalid(
                    format!("unpair body is not a peer revocation request projection: {e}"),
                )))
            }
        };
        let principal = match self.resolve_principal(req) {
            None => return outcome_response(ExecutionOutcome::Denied(DenyReason::Unauthenticated)),
            Some(p) => p,
        };
        if principal.bound_tenant.as_ref() != Some(&tenant) {
            return outcome_response(ExecutionOutcome::Denied(
                DenyReason::PrincipalBoundElsewhere,
            ));
        }
        let mut kernel = self.kernel.lock().expect("kernel lock");
        match kernel.revoke_peer(&tenant, &NodeId::new(body.node)) {
            Ok(revocation) => HttpResponse::json(
                200,
                &serde_json::to_value(&revocation).unwrap_or(serde_json::Value::Null),
            ),
            Err(MeshError::PeerNotDeclared { node, tenant }) => HttpResponse::json(
                404,
                &serde_json::json!({
                    "error": "PeerNotDeclared",
                    "node": node.to_string(),
                    "tenant": tenant.to_string(),
                }),
            ),
            Err(MeshError::PeerAlreadyRevoked { node, tenant }) => HttpResponse::json(
                409,
                &serde_json::json!({
                    "error": "PeerAlreadyRevoked",
                    "node": node.to_string(),
                    "tenant": tenant.to_string(),
                }),
            ),
            Err(e) => HttpResponse::json(
                503,
                &serde_json::json!({ "error": format!("mesh unpair unavailable: {e:?}") }),
            ),
        }
    }

    /// One mesh sync cycle against one configured peer
    /// (follow-up 23): the one-shot exchange of follow-ups
    /// 9 and 14, performed by the loop instead of a person.
    ///
    /// The order of the cycle is the order of its proofs.
    /// First, the peer state on record — read under the
    /// kernel lock, before any network act: no declaration
    /// in force ends the exchange typed (`PeerRevoked`
    /// when follow-up 17's record stands, `PeerNotDeclared`
    /// when none ever did), because a loop that kept
    /// offering operations to a revoked peer would be
    /// presenting what its own kernel already refuses.
    /// Then the pull: the peer's export is fetched whole
    /// and parsed whole before any operation in it is
    /// applied — a torn body applies nothing — and each
    /// operation is fed to `Kernel::import_op`, whose
    /// verdicts (follow-up 7's re-verdict semantics
    /// included) are therefore this cycle's verdicts by
    /// construction. Then the push: this deployment's
    /// export is offered to the peer's import route, and
    /// the peer's verdicts come back as data; one of them
    /// naming `RejectedRemote(PeerRevoked)` means the peer
    /// revoked THIS node, and the exchange ends typed.
    ///
    /// The cursors advance only over operations with
    /// decided verdicts: an `Unknown` import outcome stops
    /// the pull's advance at that operation (the decided
    /// ones before it stand, as they do in the one-shot
    /// import; the next cycle re-offers from the cursor
    /// and idempotence answers the re-offer), and a push
    /// whose response is not a complete outcomes list
    /// advances nothing. No network act happens under the
    /// kernel lock (follow-up 12's shape): the lock's
    /// tenants are the peer-state read, the imports, and
    /// the export snapshot — never a socket.
    pub fn mesh_sync_cycle(&self, peer: &MeshSyncPeer, now: i64) -> MeshSyncOutcome {
        let authority = match parse_peer_base(&peer.url) {
            Ok(a) => a,
            Err(e) => {
                return MeshSyncOutcome::Failed {
                    stage: "peer endpoint",
                    error: e,
                }
            }
        };
        // 1. The peer state on record decides whether
        //    exchange stands at all.
        {
            let kernel = self.kernel.lock().expect("kernel lock");
            match kernel.store().get_peer(&peer.tenant, &peer.node) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    return match kernel.store().get_peer_revocation(&peer.tenant, &peer.node) {
                        Ok(Some(_)) => MeshSyncOutcome::Stopped {
                            reason: MeshSyncStop::PeerRevoked,
                            pushed: Vec::new(),
                            pulled: Vec::new(),
                        },
                        Ok(None) => MeshSyncOutcome::Stopped {
                            reason: MeshSyncStop::PeerNotDeclared,
                            pushed: Vec::new(),
                            pulled: Vec::new(),
                        },
                        Err(e) => MeshSyncOutcome::Failed {
                            stage: "peer state",
                            error: format!("{e:?}"),
                        },
                    };
                }
                Err(e) => {
                    return MeshSyncOutcome::Failed {
                        stage: "peer state",
                        error: format!("{e:?}"),
                    }
                }
            }
        }
        let (mut pulled_cursor, mut pushed_cursor) = {
            let cursors = self.sync_cursors.lock().expect("sync cursors lock");
            let c = cursors
                .get(&(peer.tenant.clone(), peer.node.clone()))
                .copied()
                .unwrap_or_default();
            (c.pulled, c.pushed)
        };

        // 2. Pull: fetch the peer's export whole, parse it
        //    whole, then import operation by operation.
        let mut pulled: Vec<(String, String)> = Vec::new();
        let pull_req = HttpRequest {
            method: "GET".to_string(),
            path: format!("/t/{}/mesh/export?after={pulled_cursor}", peer.tenant),
            headers: vec![(
                "Authorization".to_string(),
                format!("Bearer {}", peer.token),
            )],
            body: Vec::new(),
        };
        let pull_resp = match http::exchange(&authority, &pull_req) {
            Ok(r) => r,
            Err(e) => {
                return MeshSyncOutcome::Failed {
                    stage: "pull",
                    error: e.to_string(),
                }
            }
        };
        if pull_resp.status != 200 {
            return MeshSyncOutcome::Failed {
                stage: "pull",
                error: format!(
                    "peer answered {}: {}",
                    pull_resp.status,
                    String::from_utf8_lossy(&pull_resp.body)
                ),
            };
        }
        let ops: Vec<SignedOp> = match serde_json::from_slice(&pull_resp.body) {
            Ok(o) => o,
            Err(e) => {
                return MeshSyncOutcome::Failed {
                    stage: "pull",
                    error: format!("export body is not a signed-operation list: {e}"),
                }
            }
        };
        {
            let mut kernel = self.kernel.lock().expect("kernel lock");
            for op in &ops {
                let outcome = kernel.import_op(op, now);
                let verdict = import_verdict(&outcome);
                if matches!(outcome, ImportOutcome::Unknown(_)) {
                    self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                    return MeshSyncOutcome::Failed {
                        stage: "pull import",
                        error: format!("import of {} decided nothing: {verdict}", op.op_id()),
                    };
                }
                pulled.push((op.op_id(), verdict));
                if op.envelope.origin == peer.node && op.envelope.origin_seq > pulled_cursor {
                    pulled_cursor = op.envelope.origin_seq;
                }
            }
        }

        // 3. Push: offer this deployment's export to the
        //    peer's import route; its verdicts are data.
        let mut pushed: Vec<(String, String)> = Vec::new();
        let own_ops = {
            let kernel = self.kernel.lock().expect("kernel lock");
            match kernel.export_ops(&peer.tenant, pushed_cursor) {
                Ok(o) => o,
                Err(e) => {
                    self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                    return MeshSyncOutcome::Failed {
                        stage: "push export",
                        error: format!("{e:?}"),
                    };
                }
            }
        };
        if !own_ops.is_empty() {
            let body = match serde_json::to_vec(&own_ops) {
                Ok(b) => b,
                Err(e) => {
                    self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                    return MeshSyncOutcome::Failed {
                        stage: "push",
                        error: format!("export does not serialise: {e}"),
                    };
                }
            };
            let push_req = HttpRequest {
                method: "POST".to_string(),
                path: format!("/t/{}/mesh/import", peer.tenant),
                headers: vec![(
                    "Authorization".to_string(),
                    format!("Bearer {}", peer.token),
                )],
                body,
            };
            let push_resp = match http::exchange(&authority, &push_req) {
                Ok(r) => r,
                Err(e) => {
                    self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                    return MeshSyncOutcome::Failed {
                        stage: "push",
                        error: e.to_string(),
                    };
                }
            };
            if push_resp.status != 200 {
                self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                return MeshSyncOutcome::Failed {
                    stage: "push",
                    error: format!(
                        "peer answered {}: {}",
                        push_resp.status,
                        String::from_utf8_lossy(&push_resp.body)
                    ),
                };
            }
            let parsed: ImportOutcomes = match serde_json::from_slice(&push_resp.body) {
                Ok(p) => p,
                Err(e) => {
                    self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                    return MeshSyncOutcome::Failed {
                        stage: "push",
                        error: format!("import response is not an outcomes list: {e}"),
                    };
                }
            };
            if parsed.outcomes.len() != own_ops.len() {
                self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                return MeshSyncOutcome::Failed {
                    stage: "push",
                    error: format!(
                        "import response carries {} outcomes for {} operations (torn response)",
                        parsed.outcomes.len(),
                        own_ops.len()
                    ),
                };
            }
            let mut revoked_by_peer = false;
            for (op, outcome) in own_ops.iter().zip(parsed.outcomes.iter()) {
                if outcome.op_id != op.op_id() {
                    self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
                    return MeshSyncOutcome::Failed {
                        stage: "push",
                        error: format!(
                            "import response names {} where {} was offered (torn response)",
                            outcome.op_id,
                            op.op_id()
                        ),
                    };
                }
                // The peer revoked this node. The verdict
                // names it in either of its forms — a fresh
                // `RejectedRemote(PeerRevoked)`, or
                // `AlreadyRecorded(...)` wrapping that same
                // recorded verdict when the peer's own loop
                // pulled the operation first and its refusal
                // is already the record. No other verdict
                // string carries the word.
                if outcome.verdict.contains("PeerRevoked") {
                    revoked_by_peer = true;
                }
                pushed.push((outcome.op_id.clone(), outcome.verdict.clone()));
                if op.envelope.origin_seq > pushed_cursor {
                    pushed_cursor = op.envelope.origin_seq;
                }
            }
            self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
            if revoked_by_peer {
                return MeshSyncOutcome::Stopped {
                    reason: MeshSyncStop::RevokedByPeer,
                    pushed,
                    pulled,
                };
            }
        } else {
            self.store_sync_cursors(peer, pulled_cursor, pushed_cursor);
        }
        MeshSyncOutcome::Exchanged { pushed, pulled }
    }

    /// Record one peer's cursors after a cycle (or the
    /// decided prefix of a failed one).
    fn store_sync_cursors(&self, peer: &MeshSyncPeer, pulled: u64, pushed: u64) {
        let mut cursors = self.sync_cursors.lock().expect("sync cursors lock");
        cursors.insert(
            (peer.tenant.clone(), peer.node.clone()),
            MeshSyncCursors { pulled, pushed },
        );
    }

    /// The sync loop thread's body (follow-up 23): cycle
    /// every configured peer on the configured interval,
    /// print what the loop did — a moved operation, a
    /// failed cycle, an ended exchange are all operator
    /// facts, and an ended exchange is never silent — and
    /// drop stopped peers until none remain. The accept
    /// loop is untouched by the loop's whole life: a dead
    /// loop thread leaves a serving deployment whose mesh
    /// surface is follow-up 14's, and the printed record
    /// says the loop is gone.
    fn run_mesh_sync(self: Arc<Self>, sync: MeshSyncConfig) {
        let mut active = sync.peers.clone();
        loop {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let mut still_active = Vec::new();
            for peer in &active {
                match self.mesh_sync_cycle(peer, now) {
                    MeshSyncOutcome::Exchanged { pushed, pulled } => {
                        if !pushed.is_empty() || !pulled.is_empty() {
                            println!(
                                "mesh sync: peer {} (tenant {}): pushed {} op(s), pulled {} op(s)",
                                peer.node,
                                peer.tenant,
                                pushed.len(),
                                pulled.len()
                            );
                        }
                        still_active.push(peer.clone());
                    }
                    MeshSyncOutcome::Failed { stage, error } => {
                        println!(
                            "mesh sync: peer {} (tenant {}): cycle failed at {stage}: {error} \
                             — will retry next cycle",
                            peer.node, peer.tenant
                        );
                        still_active.push(peer.clone());
                    }
                    MeshSyncOutcome::Stopped {
                        reason,
                        pushed,
                        pulled,
                    } => {
                        println!(
                            "mesh sync: peer {} (tenant {}): exchange stopped — {} \
                             ({} op(s) pushed, {} op(s) pulled before the stop)",
                            peer.node,
                            peer.tenant,
                            reason.name(),
                            pushed.len(),
                            pulled.len()
                        );
                    }
                }
            }
            active = still_active;
            if active.is_empty() {
                println!("mesh sync: no configured peers remain; the loop has ended");
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(sync.interval_secs));
        }
    }

    fn handle_content(
        &self,
        path_tenant: Option<&str>,
        document: &str,
        req: &HttpRequest,
    ) -> HttpResponse {
        if req.method != "GET" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        let principal = self.resolve_principal(req);
        let kernel = self.kernel.lock().expect("kernel lock");
        // The read goes through the kernel's read question —
        // the host never touches the store for domain data.
        let outcome = kernel.published_content(
            &tenant,
            &ContentDocumentId::new(document),
            principal.as_ref(),
        );
        let status = match &outcome {
            ReadOutcome::Granted(_) => 200,
            ReadOutcome::Denied(DenyReason::NotFound { .. }) => 404,
            ReadOutcome::Denied(_) => 403,
            ReadOutcome::BoundaryViolation(_) => 403,
            ReadOutcome::Unknown(_) => 503,
        };
        HttpResponse::json(
            status,
            &serde_json::to_value(&outcome).unwrap_or(serde_json::Value::Null),
        )
    }

    /// One organelle tool invocation (follow-up 4):
    /// `POST /t/{tenant}/tools/{codon}/{op}`.
    ///
    /// The composition point the binding crate named: this
    /// handler gathers the caller's effective capabilities
    /// from the kernel — the pipeline's own computation, read
    /// under the same lock the command pipeline serialises
    /// behind — then releases the kernel and mints through
    /// the `TypedBinding`. Capability evaluation happens in
    /// the binding, against the concrete invocation; organelle
    /// execution never holds the kernel lock, and no capability
    /// value crosses into the organelle host — only the
    /// confined grant does. The response body is the binding's
    /// own verdict type, verbatim: a `ToolOutcome` carrying
    /// the organelle host's receipt id, or a `BindingDenial`
    /// naming the fence that refused.
    fn handle_tool(
        &self,
        path_tenant: Option<&str>,
        codon: &str,
        op: &str,
        req: &HttpRequest,
        now: i64,
    ) -> HttpResponse {
        if req.method != "POST" {
            return HttpResponse::json(405, &serde_json::json!({ "error": "method not allowed" }));
        }
        let tools = match &self.tools {
            Some(t) => Arc::clone(t),
            // No bindings were declared at startup: this
            // deployment has no tools surface, in exactly the
            // way it has no other undeclared route.
            None => {
                return HttpResponse::json(
                    404,
                    &serde_json::json!({ "error": "no tools surface in this deployment" }),
                )
            }
        };
        let tenant = match self.select_tenant(path_tenant, req) {
            Ok(t) => t,
            Err(reason) => return outcome_response(ExecutionOutcome::Denied(reason)),
        };
        let call: ToolCallBody = match serde_json::from_slice(&req.body) {
            Ok(c) => c,
            Err(e) => {
                return outcome_response(ExecutionOutcome::Denied(DenyReason::SchemaInvalid(
                    format!("tool call body is not a typed tool-call projection: {e}"),
                )))
            }
        };
        // A tool invocation is a mutation-side act: no
        // principal, no call — the kernel's own verdict type
        // renders the refusal, as everywhere here. Resolution
        // is startup state (follow-up 12), answered before the
        // lock; the lock is taken only for the capability read
        // and released before the mint, as it always was.
        let principal = match self.resolve_principal(req) {
            None => return outcome_response(ExecutionOutcome::Denied(DenyReason::Unauthenticated)),
            Some(p) => p,
        };
        let effective = {
            let kernel = self.kernel.lock().expect("kernel lock");
            match kernel.effective_capabilities(&tenant, &principal.person_id) {
                Ok(caps) => caps,
                Err(e) => {
                    return HttpResponse::json(
                        503,
                        &serde_json::json!({
                            "error": format!("effective capability read unavailable: {e:?}")
                        }),
                    )
                }
            }
        };
        let tool_req = ToolRequest {
            principal,
            tenant,
            object_id: call.object_id,
            subject: call.subject,
            input: call.input,
            now,
        };
        match tools.invoke(&effective, codon, op, &tool_req) {
            Ok(outcome) => HttpResponse::json(
                200,
                &serde_json::to_value(&outcome).unwrap_or(serde_json::Value::Null),
            ),
            Err(denial) => tool_denial_response(denial),
        }
    }

    /// All receipts in the store, in chain order. An operator
    /// surface for tests and verification — not routed over
    /// HTTP (the routed export above is tenant-gated).
    pub fn kernel_receipts(&self) -> Vec<Receipt> {
        let kernel = self.kernel.lock().expect("kernel lock");
        kernel.receipts().unwrap_or_default()
    }

    /// Serve HTTP on `listener` until the process ends: one
    /// thread per connection, one request per connection, the
    /// kernel serialised behind its lock. Hosted concurrency
    /// in this phase is serialisation at the boundary —
    /// multi-kernel service is Phase 10's question, stated
    /// here rather than implied otherwise.
    pub fn serve(self: Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        // Mesh sync (follow-up 23): a configured loop runs
        // beside the accept loop, on its own thread, for
        // the process's life or until every configured
        // peer's exchange has ended typed. The accept loop
        // neither knows nor cares which: a deployment whose
        // loop has ended serves exactly what it served
        // before the loop existed, and the loop's printed
        // record says it ended.
        if let Some(sync) = self.sync.clone() {
            if !sync.peers.is_empty() {
                println!(
                    "mesh sync: loop started (interval {}s, {} peer(s))",
                    sync.interval_secs,
                    sync.peers.len()
                );
                let host = Arc::clone(&self);
                std::thread::spawn(move || host.run_mesh_sync(sync));
            }
        }
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            let host = Arc::clone(&self);
            std::thread::spawn(move || {
                let mut read_half = &stream;
                match http::read_request(&mut read_half) {
                    Ok(Some(req)) => {
                        let now = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);
                        let response = host.handle(&req, now);
                        let mut write_half = &stream;
                        let _ = write_half.write_all(&response.render());
                    }
                    Ok(None) => {}
                    Err(_) => {
                        let response = HttpResponse::json(
                            400,
                            &serde_json::json!({ "error": "malformed request" }),
                        );
                        let mut write_half = &stream;
                        let _ = write_half.write_all(&response.render());
                    }
                }
            });
        }
        Ok(())
    }
}

impl Host<MemoryStore> {
    /// Byte digest of the underlying store — the ST-01 style
    /// "nothing changed" witness for tests.
    pub fn store_digest(&self) -> String {
        let kernel = self.kernel.lock().expect("kernel lock");
        kernel.store().digest()
    }
}

impl Host<AppendLogStore> {
    /// Byte digest of the underlying store, for the local
    /// deployment (Phase 9): the restart tests compare the
    /// live digest against a fresh replay of the log file —
    /// the digest is the witness that replay reproduced the
    /// state exactly.
    pub fn store_digest(&self) -> String {
        let kernel = self.kernel.lock().expect("kernel lock");
        kernel.store().digest()
    }
}

/// The wire shape of one hosted peer revocation
/// (follow-up 22): the peer's node name — the CLI's
/// `mesh unpair --node` in transport shape. The tenant is
/// the route's, never the body's: a revocation is recorded
/// for the tenant the caller's credential belongs to, and
/// a body that could name another tenant would be a way
/// to spend this route on someone else's peer state.
#[derive(Deserialize)]
struct UnpairRequest {
    node: String,
}

/// The wire shape of the mesh import route's answer
/// (follow-up 14), read by the sync loop (follow-up 23):
/// one outcome per offered operation, in offer order —
/// the loop checks the correspondence strictly, because
/// a response that names different operations than the
/// ones offered is a torn response, and a torn response
/// advances no cursor.
#[derive(Deserialize)]
struct ImportOutcomes {
    outcomes: Vec<ImportOutcomeEntry>,
}

#[derive(Deserialize)]
struct ImportOutcomeEntry {
    op_id: String,
    verdict: String,
}

/// The wire shape of one tool invocation: the organelle's
/// input, plus the two scope witnesses the binding evaluates
/// a capability against — the object the invocation acts on
/// and the person it acts on, when it acts on either.
#[derive(Deserialize)]
struct ToolCallBody {
    #[serde(default)]
    input: serde_json::Value,
    #[serde(default)]
    object_id: Option<String>,
    #[serde(default)]
    subject: Option<PersonId>,
}

/// Render a binding verdict as the HTTP response, under the
/// same convention as `outcome_response`: the verdict IS the
/// body (the `BindingDenial` projection, naming the fence and
/// carrying the host receipt id when the refusal happened at
/// the organelle host), and the status is a transport summary
/// of it.
fn tool_denial_response(denial: BindingDenial) -> HttpResponse {
    let status = match denial.kind {
        DenyKind::UnknownTool => 404,
        DenyKind::HostFailed => 502,
        _ => 403,
    };
    HttpResponse::json(
        status,
        &serde_json::to_value(&denial).unwrap_or(serde_json::Value::Null),
    )
}

/// Render a kernel verdict as the HTTP response: the verdict
/// IS the body (its serde projection), the status is a
/// transport summary of it. The body never summarises the
/// verdict away — a client reads the same typed outcome the
/// kernel produced in-process.
fn outcome_response(outcome: ExecutionOutcome) -> HttpResponse {
    let status = match &outcome {
        ExecutionOutcome::Executed(_) => 200,
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_)) => 400,
        ExecutionOutcome::Denied(DenyReason::NotFound { .. }) => 404,
        ExecutionOutcome::Denied(_) => 403,
        ExecutionOutcome::BoundaryViolation(_) => 403,
        ExecutionOutcome::Conflict(_) => 409,
        ExecutionOutcome::Unknown(_) => 503,
    };
    HttpResponse::json(
        status,
        &serde_json::to_value(&outcome).unwrap_or(serde_json::Value::Null),
    )
}

/// The largest page the receipts export serves in one
/// response (follow-up 18): the documented clamp every
/// `limit` is held to. A page is bounded evidence — at the
/// receipt sizes follow-up 8 measured, 500 receipts render
/// well under the whole exports it priced — and a reader
/// who wants the whole stream walks cursors, so the bound
/// costs nobody a receipt: it costs them requests, which
/// are cheap, instead of lock time, which follow-up 8
/// showed is not.
pub const MAX_PAGE_LIMIT: usize = 500;

/// Parse the receipts export's page query: `after=<seq>`
/// and `limit=<n>`, either or both, each at most once.
/// Strict, and stricter than the mesh export's cursor
/// parsing beside it: an unknown key, a repeated key, or a
/// value that does not parse is an error the handler
/// renders as SchemaInvalid — an evidence surface does not
/// guess what a reader meant, and a mistyped parameter
/// must not silently widen or narrow the export. The
/// limit is clamped to `[1, MAX_PAGE_LIMIT]` here, so the
/// handler and the kernel only ever see the bounded
/// value; `after` is returned as the cursor (`None` pages
/// from the stream's first receipt).
fn parse_page_query(query: &str) -> Result<(Option<u64>, usize), String> {
    let mut after: Option<u64> = None;
    let mut limit: Option<usize> = None;
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("after=") {
            if after.is_some() {
                return Err("after is given twice".to_string());
            }
            after = Some(
                value
                    .parse::<u64>()
                    .map_err(|_| format!("after={value} is not a chain position"))?,
            );
        } else if let Some(value) = pair.strip_prefix("limit=") {
            if limit.is_some() {
                return Err("limit is given twice".to_string());
            }
            limit = Some(
                value
                    .parse::<usize>()
                    .map_err(|_| format!("limit={value} is not a page size"))?,
            );
        } else {
            return Err(format!("unknown parameter {pair:?}"));
        }
    }
    Ok((
        after,
        limit.unwrap_or(MAX_PAGE_LIMIT).clamp(1, MAX_PAGE_LIMIT),
    ))
}

/// The mesh export's `after` cursor from a query string:
/// the origin chain position to export after, 0 (everything)
/// when the parameter is absent. A present-but-unparseable
/// value is an error, never a silent 0 — a cursor the
/// presenter did not mean must not widen the export.
fn query_after(query: &str) -> Result<u64, String> {
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("after=") {
            return value
                .parse::<u64>()
                .map_err(|_| format!("after={value} is not a chain position"));
        }
    }
    Ok(0)
}

/// One import verdict rendered for the wire, in the CLI's
/// own verdict strings (`civic mesh import` prints exactly
/// these): the two projections of `Kernel::import_op` agree
/// textually, so an operator reading either surface reads
/// the same verdict. `ImportOutcome` has no serde
/// projection of its own; this is the transport's, and it
/// summarises nothing away — each variant's payload rides
/// in the string the same way it rides in the CLI's output.
/// Validate mesh sync configuration as shape
/// (follow-up 23), in `start_impl`'s configuration-shape
/// position: every defect refuses the start typed, before
/// any provisioning — a loop that cannot run as configured
/// is a configuration error, not a runtime surprise.
fn validate_mesh_sync(sync: &MeshSyncConfig) -> Result<(), HostError> {
    if sync.interval_secs == 0 {
        return Err(HostError::MeshSyncInvalid(
            "interval_secs must be non-zero".to_string(),
        ));
    }
    for (i, peer) in sync.peers.iter().enumerate() {
        if peer.token.is_empty() {
            return Err(HostError::MeshSyncInvalid(format!(
                "peer {} (tenant {}) carries an empty token",
                peer.node, peer.tenant
            )));
        }
        parse_peer_base(&peer.url).map_err(HostError::MeshSyncInvalid)?;
        if sync.peers[..i]
            .iter()
            .any(|p| p.tenant == peer.tenant && p.node == peer.node)
        {
            return Err(HostError::MeshSyncInvalid(format!(
                "peer {} (tenant {}) is configured twice",
                peer.node, peer.tenant
            )));
        }
    }
    Ok(())
}

/// A sync peer's endpoint as a `host:port` authority:
/// a plain `http://host[:port]` base, an optional single
/// trailing slash, no path — the loop builds the tenant's
/// mesh routes under the base, so a base that already
/// carries a path would put the routes somewhere the
/// peer does not serve them. Anything else is refused
/// with the defect named.
fn parse_peer_base(url: &str) -> Result<String, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("peer url {url:?} is not an http:// base"))?;
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    if authority.is_empty() || authority.contains('/') || authority.chars().any(char::is_whitespace)
    {
        return Err(format!("peer url {url:?} does not name a host[:port] base"));
    }
    if let Some((_, port)) = authority.rsplit_once(':') {
        port.parse::<u16>()
            .map_err(|_| format!("peer url {url:?} carries an invalid port"))?;
    }
    Ok(authority.to_string())
}

fn import_verdict(outcome: &ImportOutcome) -> String {
    match outcome {
        ImportOutcome::Applied(_) => "Applied".to_string(),
        ImportOutcome::AlreadyRecorded(v) => format!("AlreadyRecorded({v:?})"),
        ImportOutcome::RejectedRemote { reason, .. } => format!("RejectedRemote({reason:?})"),
        ImportOutcome::Conflicted { conflict, .. } => format!("Conflicted({conflict})"),
        ImportOutcome::Unknown(why) => format!("Unknown({why:?})"),
    }
}

/// Token comparison that does not short-circuit on the first
/// differing byte (lengths still leak, as with any bearer
/// comparison at this layer; the tokens are deployment
/// secrets, compared whole).
fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

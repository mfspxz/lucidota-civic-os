//! civic-organelle — the typed binding between civic-core's §6
//! `Capability` values and the estate organelle-host.
//!
//! Phase 1's bad result (REPORTERS_NOTEBOOK, Phase 1): the host could
//! not absorb the §24 pipeline because its grants were capability
//! *strings*, and §6 capabilities are scoped, expiring,
//! constraint-carrying values; encoding them as strings would repeat
//! the stringly-typed move §14 forbids. The pipeline stayed native.
//!
//! This crate answers the notebook's open question — "whether the
//! host's grant payload can grow typed capabilities without a
//! manifest v2" — with the evidence of the host's own contract
//! (organelle-host/src/authority.rs): the grant payload is an
//! HMAC-SHA256-signed structured record `{sub, caps, iat, exp, jti,
//! single_use, aud}`. The `caps` field carries capability *names* —
//! the same names organelle manifests declare as `required_capability`
//! — and names are identifiers, not encodings. Everything in a §6
//! capability that is not a name (object scope, subject scope, tenant
//! scope, expiry, mutation class, constraints) is therefore never
//! serialised into the grant at all. It is *evaluated here*, by the
//! kernel's own predicate (`Capability::permits`), against the
//! concrete invocation, and the residual authority is confined by
//! the grant's own native fences:
//!
//! - **tenant-bound**: the grant's subject is the caller identity
//!   `civic/{tenant}/{person}`, composed here from the typed ids;
//!   a capability whose `tenant_scope` differs never permits, so it
//!   never mints (ST-07: scope is capability-bound).
//! - **scoped**: the grant is audience-bound to the one codon
//!   (`issue_single_use_scoped_grant`); the host denies its
//!   presentation to any other organelle, receipted.
//! - **expiring**: the grant TTL is clamped to the civic
//!   capability's remaining lifetime (and to the binding's
//!   `max_ttl_secs`), so host authority never outlives the civic
//!   capability that justified it. Two clocks touch a grant and
//!   their division of labour is pinned (follow-up 16): civic
//!   logical time governs *whether* a grant may be minted and
//!   the TTL *duration* it is minted with; the host's wall clock
//!   alone governs the grant's death — it stamps `exp` at issue
//!   and is the only clock verification reads. The expiry this
//!   binding reports is the token's own signed `exp`, read back
//!   from the issued token, never recomputed from a second
//!   clock read.
//! - **single-use**: one minting, one invocation; a replayed token
//!   is denied by the host's replay cache, receipted.
//! - **receipted**: every host call — execution, denial, rejection —
//!   lands on the host's hash-chained receipt log (org-010); the
//!   binding returns the receipt id bound to the invocation.
//!
//! What this binding deliberately does NOT do: it does not move the
//! §24 pipeline into the host (the Phase 1 verdict stands — the
//! pipeline is native), and it does not fetch effective capabilities
//! itself: the caller passes the principal's effective set in, and
//! this crate stays a pure evaluation layer over that input. The
//! composition point this crate originally named — who gathers the
//! set — is closed by follow-up 4: the kernel exposes
//! `Kernel::effective_capabilities` as a read (the pipeline's own
//! computation, conferring no authority), and civic-host gathers
//! the caller's set per request and mints through this binding.

use civic_core::{
    AuthenticatedPrincipal, Capability, CapabilityRequest, ObjectScope, PersonId, SubjectScope,
    TenantId,
};
use organelle_host::{CallVerdict, Host};
use organelle_manifest::{MutationClass, Transport};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

/// One declared binding between a civic capability shape and a host
/// tool operation. Deployment configuration, declared as data — the
/// same species as a World Pack: the binding names a capability the
/// organelle's manifest already requires; it invents no authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolBinding {
    /// Host organelle codon.
    pub codon: String,
    /// Host operation on that codon.
    pub op: String,
    /// The civic action a capability must carry (e.g. "tool.invoke").
    pub action: String,
    /// The civic object type a capability must carry. By convention
    /// the codon: a capability reaches the objects of one organelle.
    pub object_type: String,
    /// The capability *name* the manifest requires for this op
    /// (`authority_for(op)`), carried verbatim into the grant.
    pub host_capability: String,
    /// Ceiling on any minted grant's TTL, seconds.
    pub max_ttl_secs: u64,
}

/// One concrete tool invocation, evaluated against the effective set.
#[derive(Clone, Debug)]
pub struct ToolRequest {
    pub principal: AuthenticatedPrincipal,
    pub tenant: TenantId,
    /// The object the invocation acts on, when it acts on one
    /// (checked against `ObjectScope::Specific`).
    pub object_id: Option<String>,
    /// The person the invocation acts *on*, when it does
    /// (checked against `SubjectScope`).
    pub subject: Option<PersonId>,
    pub input: Value,
    /// Civic logical time, unix seconds (the core never reads a
    /// clock; the caller supplies `now`, as everywhere in civic).
    pub now: i64,
}

/// Why a binding refused, before or at the host. Every variant is a
/// typed fact; a refusal at the minting stage produces no host call
/// and therefore no host receipt — the denial is the caller's to
/// receipt on the civic chain, exactly as stage-1 kernel denials are
/// handled by the tenant chain that owns the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DenyKind {
    /// No ToolBinding declares this (codon, op).
    UnknownTool,
    /// The principal's session is bound to a different tenant.
    PrincipalBoundElsewhere,
    /// No effective capability carries the binding's action/object type.
    NoCapabilityForAction,
    /// Every matching capability is scoped to another tenant.
    TenantMismatch,
    /// The furthest a matching capability got was its expiry.
    CapabilityExpired,
    /// A ReadOnly capability was offered for a mutation request.
    ReadOnlyCapability,
    /// The capability's object scope does not cover this object.
    ObjectScopeMismatch,
    /// The capability's subject scope does not cover this subject.
    SubjectScopeMismatch,
    /// The host denied the invocation (grant or capability fence).
    HostDenied,
    /// The host rejected the invocation (malformed against contract).
    HostRejected,
    /// The organelle itself failed.
    HostFailed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BindingDenial {
    pub kind: DenyKind,
    pub detail: String,
    /// The host receipt id, when the refusal happened at the host
    /// (the host receipts its own denials). `None` for minting-stage
    /// refusals, where no host call was made.
    pub host_receipt_id: Option<String>,
}

impl BindingDenial {
    fn local(kind: DenyKind, detail: impl Into<String>) -> Self {
        BindingDenial {
            kind,
            detail: detail.into(),
            host_receipt_id: None,
        }
    }
}

/// A minted host grant: the whole residual authority of one
/// invocation, as the host will see it. Exposed so callers (and
/// tests) can inspect exactly what crossed the boundary.
#[derive(Clone, Debug)]
pub struct MintedGrant {
    pub token: String,
    /// The grant subject: `civic/{tenant}/{person}`.
    pub caller: String,
    /// Host wall-clock expiry of the grant, unix seconds: the
    /// issued token's own signed `exp`, read back from the token
    /// (follow-up 16's pin — the host wall clock governs the
    /// grant's life, and the token is its only authoritative
    /// statement). `0` if the token's payload could not be read,
    /// which reports the grant as already expired rather than
    /// inventing an instant it does not have.
    pub expires_at: u64,
    /// The civic action whose capability justified the minting.
    pub capability_action: String,
}

/// A completed invocation: the organelle's output plus the receipt
/// that proves it on the host's chain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolOutcome {
    pub output: Value,
    pub host_receipt_id: String,
    pub caller: String,
    pub grant_expires_at: u64,
}

/// Construction-time refusal: a binding that misdescribes the host
/// it binds to does not exist (the ST-02 shape — refuse to bind in a
/// wider mode than the contracts support).
#[derive(Clone, Debug)]
pub struct BindingError(pub String);

impl std::fmt::Display for BindingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "binding error: {}", self.0)
    }
}
impl std::error::Error for BindingError {}

/// The binding layer. Holds the host and the declared tool bindings;
/// mints per-invocation grants and dispatches through the host's
/// grant-verified entry point only.
pub struct TypedBinding {
    host: Arc<Host>,
    transport: Transport,
    bindings: Vec<ToolBinding>,
}

impl TypedBinding {
    /// Bind against a live host. Every declared binding is checked
    /// against the host's registered manifests: the codon must be
    /// registered, the op must exist on it, and the manifest's
    /// required capability for the op must equal the binding's
    /// `host_capability` — a binding that would mint authority the
    /// manifest never asked for, or fail to mint what it does ask
    /// for, is refused here, not discovered at invocation time.
    pub fn new(
        host: Arc<Host>,
        transport: Transport,
        bindings: Vec<ToolBinding>,
    ) -> Result<Self, BindingError> {
        let manifests = host.list_manifests();
        for b in &bindings {
            let m = manifests
                .iter()
                .find(|m| m.codon == b.codon)
                .ok_or_else(|| {
                    BindingError(format!(
                        "codon \"{}\" is not registered on the host",
                        b.codon
                    ))
                })?;
            if !m.contracts.iter().any(|c| c.op == b.op) {
                return Err(BindingError(format!(
                    "op \"{}\" does not exist on codon \"{}\"",
                    b.op, b.codon
                )));
            }
            let (_, required) = m.authority_for(&b.op);
            if required != Some(b.host_capability.as_str()) {
                return Err(BindingError(format!(
                    "manifest for {}.{} requires capability {:?}, binding declares \"{}\"",
                    b.codon, b.op, required, b.host_capability
                )));
            }
            if b.max_ttl_secs == 0 {
                return Err(BindingError(format!(
                    "binding {}.{} has max_ttl_secs 0 — a grant that is born expired is a misdeclaration, not a fence",
                    b.codon, b.op
                )));
            }
        }
        Ok(TypedBinding {
            host,
            transport,
            bindings,
        })
    }

    fn binding_for(&self, codon: &str, op: &str) -> Option<&ToolBinding> {
        self.bindings
            .iter()
            .find(|b| b.codon == codon && b.op == op)
    }

    /// Evaluate the effective set against one invocation and, if a
    /// capability permits it, mint the confined host grant. This is
    /// the only path by which civic authority crosses into the host.
    pub fn mint_grant(
        &self,
        effective: &[Capability],
        codon: &str,
        op: &str,
        req: &ToolRequest,
    ) -> Result<MintedGrant, BindingDenial> {
        let binding = self.binding_for(codon, op).ok_or_else(|| {
            BindingDenial::local(
                DenyKind::UnknownTool,
                format!("no binding declares {codon}.{op}"),
            )
        })?;
        if let Some(bound) = &req.principal.bound_tenant {
            if bound != &req.tenant {
                return Err(BindingDenial::local(
                    DenyKind::PrincipalBoundElsewhere,
                    format!(
                        "principal is bound to tenant \"{bound}\", request names \"{}\"",
                        req.tenant
                    ),
                ));
            }
        }
        let creq = CapabilityRequest {
            action: &binding.action,
            object_type: &binding.object_type,
            object_id: req.object_id.as_deref(),
            subject: req.subject.as_ref(),
            tenant: &req.tenant,
            principal: &req.principal.person_id,
            now: req.now,
        };
        let matching: Vec<&Capability> = effective
            .iter()
            .filter(|c| c.action == binding.action && c.object_type == binding.object_type)
            .collect();
        if matching.is_empty() {
            return Err(BindingDenial::local(
                DenyKind::NoCapabilityForAction,
                format!(
                    "no effective capability carries action \"{}\" on \"{}\"",
                    binding.action, binding.object_type
                ),
            ));
        }
        // The kernel's own predicate decides. For the refusal, report
        // the diagnosis of the candidate that passed the most checks
        // (ties: the first such candidate) — the least-wrong refusal,
        // computed deterministically.
        let mut permitting: Option<&Capability> = None;
        let mut best: Option<(DenyKind, usize, String)> = None;
        for cap in &matching {
            if cap.permits(&creq) {
                permitting = Some(cap);
                break;
            }
            let (kind, passed, detail) = diagnose(cap, &creq);
            if best.as_ref().map(|(_, p, _)| passed > *p).unwrap_or(true) {
                best = Some((kind, passed, detail));
            }
        }
        let cap = match permitting {
            Some(c) => c,
            None => {
                let (kind, _, detail) = best.expect("matching is non-empty");
                return Err(BindingDenial::local(kind, detail));
            }
        };
        // TTL: the grant never outlives the capability that justified
        // it (in civic time), and never outlives the binding ceiling.
        // The TTL is a *duration* computed in civic time; the death
        // *instant* it names is fixed by the host's wall clock when
        // the host stamps the token, and that clock alone governs
        // the grant from there (follow-up 16). A constant offset
        // between the clocks cancels in the duration; the binding
        // ceiling bounds the TTL in every frame.
        let ttl = match cap.expiry {
            Some(expiry) => {
                let remaining = expiry - req.now;
                if remaining <= 0 {
                    return Err(BindingDenial::local(
                        DenyKind::CapabilityExpired,
                        format!("capability expired at {expiry}, now {}", req.now),
                    ));
                }
                (remaining as u64).min(binding.max_ttl_secs)
            }
            None => binding.max_ttl_secs,
        };
        let caller = format!("civic/{}/{}", req.tenant, req.principal.person_id);
        let token = self.host.issue_single_use_scoped_grant(
            &caller,
            &binding.codon,
            vec![binding.host_capability.clone()],
            ttl,
        );
        // The token's own signed `exp` — the host stamped it from
        // its wall clock at issue, and that stamp is the grant's
        // expiry. This used to be recomputed here as
        // `unix_now() + ttl`: a second read of the wall clock,
        // taken after the host's own, which names the true `exp`
        // only when no second boundary falls between the two
        // reads. Read the token, not the clock again (follow-up
        // 16). An unreadable payload reports 0 — already expired —
        // rather than a fabricated instant.
        let expires_at = grant_exp(&token).unwrap_or(0);
        Ok(MintedGrant {
            token,
            caller,
            expires_at,
            capability_action: binding.action.clone(),
        })
    }

    /// Mint + dispatch: the invocation crosses into the host under
    /// the confined grant, and the outcome carries the host receipt
    /// id bound to exactly this call.
    pub fn invoke(
        &self,
        effective: &[Capability],
        codon: &str,
        op: &str,
        req: &ToolRequest,
    ) -> Result<ToolOutcome, BindingDenial> {
        let minted = self.mint_grant(effective, codon, op, req)?;
        match self.host.call_with_grant(
            &minted.token,
            Some(&minted.caller),
            self.transport,
            codon,
            op,
            req.input.clone(),
        ) {
            Ok(ok) => Ok(ToolOutcome {
                output: ok.output,
                host_receipt_id: ok.receipt_id,
                caller: minted.caller,
                grant_expires_at: minted.expires_at,
            }),
            Err(e) => Err(BindingDenial {
                kind: match e.verdict {
                    CallVerdict::Denied => DenyKind::HostDenied,
                    CallVerdict::Rejected => DenyKind::HostRejected,
                    CallVerdict::Failed => DenyKind::HostFailed,
                    CallVerdict::Ok => DenyKind::HostFailed,
                },
                detail: e.reason,
                host_receipt_id: Some(e.receipt_id),
            }),
        }
    }
}

/// The grant's expiry, read from the issued token's signed payload
/// (`exp`). The token is the only authoritative statement of when
/// the grant dies: the host stamps `exp` from its wall clock at
/// issue (`iat + ttl`) and verification reads the same clock. Any
/// holder of the token can decode the payload — it is hex of
/// canonical JSON, and the HMAC tag is what makes it trustworthy,
/// not secrecy — so the binding reports exactly what the token
/// says instead of estimating it from a clock of its own.
fn grant_exp(token: &str) -> Option<u64> {
    let (payload_hex, _tag) = token.split_once('.')?;
    let bytes = hex_decode(payload_hex)?;
    let payload: Value = serde_json::from_slice(&bytes).ok()?;
    payload.get("exp")?.as_u64()
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Walk `Capability::permits`' checks in its own order and name the
/// first failure, with how many checks passed before it. Mirrors the
/// predicate check for check — if the predicate's order changes,
/// this diagnosis must change with it (the tests pin both).
fn diagnose(cap: &Capability, req: &CapabilityRequest<'_>) -> (DenyKind, usize, String) {
    let mut passed = 0;
    if cap.mutation_class == MutationClass::ReadOnly {
        return (
            DenyKind::ReadOnlyCapability,
            passed,
            "capability is ReadOnly; a ReadOnly capability never authorises a mutation".into(),
        );
    }
    passed += 1;
    if cap.tenant_scope != *req.tenant {
        return (
            DenyKind::TenantMismatch,
            passed,
            format!(
                "capability is scoped to tenant \"{}\", request names \"{}\"",
                cap.tenant_scope, req.tenant
            ),
        );
    }
    passed += 1;
    if let Some(expiry) = cap.expiry {
        if req.now >= expiry {
            return (
                DenyKind::CapabilityExpired,
                passed,
                format!("capability expired at {expiry}, now {}", req.now),
            );
        }
    }
    passed += 1;
    match &cap.object_scope {
        ObjectScope::Any => {}
        ObjectScope::Specific(id) => {
            if req.object_id != Some(id.as_str()) {
                return (
                    DenyKind::ObjectScopeMismatch,
                    passed,
                    format!(
                        "capability reaches only object \"{id}\", request names {:?}",
                        req.object_id
                    ),
                );
            }
        }
    }
    passed += 1;
    match &cap.subject_scope {
        SubjectScope::Any => {}
        SubjectScope::SelfOnly => {
            if !(req.subject.is_none() || req.subject == Some(req.principal)) {
                return (
                    DenyKind::SubjectScopeMismatch,
                    passed,
                    "capability is self-only; the request acts on another subject".into(),
                );
            }
        }
        SubjectScope::SpecificPerson(p) => {
            if req.principal != p {
                return (
                    DenyKind::SubjectScopeMismatch,
                    passed,
                    "capability is bound to a specific person who is not the principal".into(),
                );
            }
        }
    }
    passed += 1;
    (
        DenyKind::NoCapabilityForAction,
        passed,
        "capability does not permit this request".into(),
    )
}

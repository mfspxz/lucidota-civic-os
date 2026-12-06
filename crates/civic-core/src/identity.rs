//! Person, IdentityBinding, AuthenticatedPrincipal (mission §5).
//!
//! Authentication is an adapter: any identity source (local
//! account, device key, passkey/WebAuthn, OIDC, Clerk, GitHub,
//! magic link, LAN, mesh, SSO) produces one canonical
//! `AuthenticatedPrincipal`. After that point, provider semantics
//! end; no domain logic asks which provider authenticated.
//!
//! Per organelle map 005 §3a, this canonical principal type was
//! MISSING from the estate (key machinery exists — ref-keystore,
//! AdhKey — but it models keys, not people). It is defined here as
//! an adapter *output type*, not a new framework.

use crate::id::{PersonId, Revision, TenantId};
use serde::{Deserialize, Serialize};

/// A person inside one tenant's registry. (Cross-tenant identity
/// linkage, when it is modelled at all, happens through
/// IdentityBinding — a Person record belongs to exactly one
/// tenant.)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: PersonId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub display_name: String,
}

/// Binds an external identity (provider + subject) to a Person.
/// Provider-neutral and rebindable: the source's Clerk binding and
/// its dev->prod ID remap (autopsy row 3) are this type, not a
/// special case. Key material itself stays in the key machinery
/// (ref-keystore / AdhKey); a binding names the provider subject,
/// it never carries a secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityBinding {
    pub id: String,
    pub tenant: TenantId,
    pub revision: Revision,
    pub person: PersonId,
    /// Provider name, e.g. "local", "clerk", "github", "device-key".
    pub provider: String,
    /// The provider's subject identifier for this person.
    pub external_subject: String,
}

/// How the identity was authenticated. Domain logic may read the
/// *strength* of the assurance; it may not branch on the provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdentityAssurance {
    LocalAccount,
    MagicLink,
    LanIdentity,
    DeviceKey,
    Passkey,
    Oidc,
    MeshIdentity,
    ExternalSso,
}

impl IdentityAssurance {
    /// Coarse strength rank for policy use (higher = stronger).
    /// Deliberately the only provider-derived value the kernel
    /// exposes: 1 = possession of a link/token, 2 = an account
    /// credential, 3 = a hardware/device-bound proof.
    pub fn strength(self) -> u8 {
        match self {
            IdentityAssurance::MagicLink | IdentityAssurance::LanIdentity => 1,
            IdentityAssurance::LocalAccount
            | IdentityAssurance::Oidc
            | IdentityAssurance::MeshIdentity
            | IdentityAssurance::ExternalSso => 2,
            IdentityAssurance::DeviceKey | IdentityAssurance::Passkey => 3,
        }
    }
}

/// The canonical result of authentication (§5). Every mutation
/// requires one of these; there is no configuration value that
/// mints one (ST-09).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthenticatedPrincipal {
    pub person_id: PersonId,
    pub identity_assurance: IdentityAssurance,
    /// The tenant this session is bound to, when the identity
    /// adapter binds sessions to a tenant. A command naming a
    /// different tenant is denied; `None` means the adapter did
    /// not bind, and the command's own tenant context governs.
    pub bound_tenant: Option<TenantId>,
}

impl AuthenticatedPrincipal {
    pub fn new(
        person_id: PersonId,
        identity_assurance: IdentityAssurance,
        bound_tenant: Option<TenantId>,
    ) -> Self {
        Self {
            person_id,
            identity_assurance,
            bound_tenant,
        }
    }
}

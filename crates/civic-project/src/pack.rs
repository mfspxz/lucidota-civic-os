//! World Packs as data (mission §4).
//!
//! A World Pack is everything a tenant contributes that is
//! *not* semantics: its configuration (display name,
//! vocabulary, role definitions, policy, settings), the
//! document kinds its presentation uses, the kinds its
//! curated stream draws from, and the world's named places,
//! organizations and projects — expressed as ordinary
//! entities, created by ordinary commands.
//!
//! The pack is a data file. Loading it means: provision
//! the tenant with the pack's configuration (a deployment
//! act, as in every phase), then execute
//! [`WorldPack::seed_commands`] through the one pipeline,
//! as the tenant's founder, exactly as any client would.
//! There is no pack-shaped door into the kernel, and no
//! identifier from any pack appears in this crate's logic
//! or in `civic-core`'s: swap the file and the same code
//! stands up a different world.

use civic_core::{Command, OrganizationId, PlaceId, ProjectId, TenantConfiguration, TenantId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackPlace {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackOrganization {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackProject {
    pub id: String,
    /// The pack id of the organization this project
    /// belongs to (an entry in `organizations`).
    pub organization: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldPack {
    /// The pack's own name (provenance, not authority).
    pub name: String,
    /// The tenant this pack describes.
    pub tenant_id: String,
    /// The tenant configuration, verbatim: display name,
    /// vocabulary, role definitions, admin role, policy,
    /// settings. Configuration decides business policy; it
    /// cannot mint a principal or waive the kernel (§29).
    pub configuration: TenantConfiguration,
    /// Document kinds the tenant's presentation uses.
    /// Tenant vocabulary, carried as data; the engine
    /// never interprets a kind (Phase 7).
    pub document_kinds: Vec<String>,
    /// The document kinds the curated stream (row 38)
    /// draws from — curation as data, consumed by the
    /// read-side stream projection.
    pub stream_kinds: Vec<String>,
    pub places: Vec<PackPlace>,
    pub organizations: Vec<PackOrganization>,
    pub projects: Vec<PackProject>,
}

impl WorldPack {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("pack serialises")
    }

    pub fn tenant_id(&self) -> TenantId {
        TenantId::new(&self.tenant_id)
    }

    /// The pack's named world, as the ordinary commands
    /// any tenant's client would issue: places, then
    /// organizations, then the projects that belong to
    /// them. Producing commands is not executing them —
    /// this function touches no kernel and no store; who
    /// runs the stream, and under what authority, is the
    /// caller's ordinary business.
    pub fn seed_commands(&self) -> Vec<Command> {
        let tenant = self.tenant_id();
        let mut commands = Vec::new();
        for place in &self.places {
            commands.push(Command::CreatePlace {
                tenant: tenant.clone(),
                place: PlaceId::new(&place.id),
                name: place.name.clone(),
            });
        }
        for org in &self.organizations {
            commands.push(Command::CreateOrganization {
                tenant: tenant.clone(),
                organization: OrganizationId::new(&org.id),
                name: org.name.clone(),
            });
        }
        for project in &self.projects {
            commands.push(Command::CreateProject {
                tenant: tenant.clone(),
                project: ProjectId::new(&project.id),
                organization: OrganizationId::new(&project.organization),
                name: project.name.clone(),
            });
        }
        commands
    }
}

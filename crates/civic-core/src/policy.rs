//! Tenant policy (mission §7): configuration over capabilities.
//!
//! The handler never forks on policy; it asks. Policy can deny an
//! action outright and can require *additional* capabilities beyond
//! the command's own. Policy cannot create capabilities, mint
//! principals, or waive kernel invariants (§29).
//!
//! A policy requirement naming an action the kernel cannot resolve
//! (not a command action, not carried by any role in this tenant)
//! yields `Unknown`, and Unknown never mutates (§7): a
//! misconfigured policy fails closed, it does not silently pass.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenantPolicy {
    /// Command actions denied outright in this tenant.
    pub denied_actions: BTreeSet<String>,
    /// Command action -> additional capability actions the
    /// principal must also hold.
    pub additional_requirements: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyOutcome {
    /// Policy raises no objection.
    Pass,
    /// Policy denies this action.
    Deny(String),
    /// A requirement names an action the kernel cannot resolve.
    Unknown(String),
}

impl TenantPolicy {
    /// Evaluate policy for a command action.
    ///
    /// `resolvable` is the set of capability actions the kernel can
    /// resolve in this tenant (command actions plus every action
    /// carried by the tenant's role definitions). A requirement
    /// outside that set is `Unknown`, not a pass.
    pub fn evaluate(&self, action: &str, resolvable: &BTreeSet<String>) -> PolicyOutcome {
        if self.denied_actions.contains(action) {
            return PolicyOutcome::Deny(format!("tenant policy denies action {action}"));
        }
        if let Some(reqs) = self.additional_requirements.get(action) {
            for req in reqs {
                if !resolvable.contains(req) {
                    return PolicyOutcome::Unknown(format!(
                        "policy requirement {req} for action {action} is not resolvable in this tenant"
                    ));
                }
            }
        }
        PolicyOutcome::Pass
    }

    /// The additional capability actions required for `action`
    /// (empty when none). Callers must have evaluated first.
    pub fn additional_requirements_for(&self, action: &str) -> &[String] {
        self.additional_requirements
            .get(action)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

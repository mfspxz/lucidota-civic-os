//! `civic` — the §27 Local Pals command line.
//!
//! Phase 9 built the local deployment form (one tenant, one
//! machine, the append-log store as durable truth, served by
//! the host on loopback) and named this surface as the piece
//! NOT built: the deployment existed as "the host binary +
//! configuration + log path", assembled by hand. This binary
//! is the friendly installer over that machinery — a client
//! projection (§25), not a second system:
//!
//! - `civic init` writes a deployment directory (host
//!   configuration, credentials, identity bindings, the
//!   append log) and creates the tenant by executing
//!   `CreateTenant` through the ONE kernel pipeline, as the
//!   deployment's bootstrap operator, exactly as the §31-C
//!   reference fixture does by hand. The founder grant is the
//!   kernel's own receipted grant at `CreateTenant`; the CLI
//!   mints no authority of its own and has no back door —
//!   there is no code path here that writes domain state
//!   except `Host::handle` with a typed `Command`.
//! - `civic invite <name>` adds one pal: `CreatePerson`
//!   executed as the founder through the same pipeline (the
//!   invitation is receipted in the tenant chain), plus ONE
//!   `IdentityBinding` and its credential added to the
//!   deployment configuration and provisioned into the store
//!   by `Host::start` — adapter provisioning, the standing
//!   Phase 8 gives bindings. The printed token is the
//!   invitee's local credential, handed over by the inviter.
//! - `civic repair-invite <name>` completes an invitation
//!   whose process died between its two halves: the
//!   `PersonCreated` receipt is in the chain but no binding
//!   was ever written to the configuration (re-running
//!   `invite` there surfaces the kernel's AlreadyExists
//!   denial and writes nothing). Repair detects the tear
//!   from the deployment's own records — the chain and the
//!   configuration — and provisions exactly the missing
//!   half: ONE `IdentityBinding` and its credential, through
//!   `Host::start`'s agree-or-refuse, verified from the log
//!   alone (binding on record; the chain untouched — the
//!   invitation's receipt already exists, and a binding is
//!   a deployment record, not a receipt). It refuses, and
//!   changes nothing, when the person already has a binding
//!   (a healthy deployment; repair is idempotent) or was
//!   never created (repair completes invitations, it cannot
//!   create a person).
//! - `civic serve` runs the deployment: the host binary's
//!   shape (open log, `Host::start`, serve) pointed at a
//!   deployment directory instead of loose paths. A
//!   deployment with a mesh identity serves as that node
//!   (`Host::start_with_mesh`): the identity in `mesh.json`
//!   is bound, the peer declarations on record stand, and
//!   the host's mesh surface exchanges signed operations
//!   with whoever presents them — the file exchange's
//!   discipline (`Kernel::import_op` re-execution) over
//!   HTTP instead of over carried files (follow-up 14).
//!   A deployment with an `organelles.json` serves with
//!   the organelle host linked (`Host::start_with_
//!   organelles`, or the combined opening when it is also
//!   a node): the file declares the deployment's tool
//!   bindings in the binding layer's own data shape, the
//!   CLI registers the shipped organelles those bindings
//!   name, and every binding is validated against the
//!   live manifests by the host's existing `TypedBinding`
//!   path before the deployment exists — a misdeclaration
//!   refuses the start (follow-up 21).
//! - `civic mesh …` is §27's optional infrastructure over
//!   Phase 10's mesh, in the same projection idiom:
//!   `mesh enable` provisions the deployment's node signing
//!   identity (a seed in `mesh.json`, mode 0600 — deployment
//!   secret material of the same class as `config.json`'s
//!   tokens); `mesh offer` writes a pairing artifact — the
//!   node's signed identity/address declaration — for an
//!   operator to carry to a peer; `mesh pair --with <file>`
//!   imports one: the signature is verified against the
//!   public key the artifact itself declares (the signature
//!   is what proves the artifact was issued by that key's
//!   holder), and the pairing is recorded as a
//!   `PeerDeclaration` provisioned through
//!   `Kernel::bind_mesh` — the only sanctioned path, the
//!   same agree-or-refuse deployment-record standing as
//!   bootstrap grants and identity bindings. `mesh export`
//!   / `mesh import` exchange signed operations as files,
//!   validated by `Kernel::import_op`'s independent
//!   re-execution, exactly as Phase 10 specifies; `mesh
//!   peers` lists the declarations on record. `mesh unpair
//!   --node <name>` is the revocation ceremony (follow-up
//!   17): it records a `PeerRevocation` through
//!   `Kernel::revoke_peer` — a deployment record of the
//!   same class as the declaration it retires, not a chain
//!   receipt — after which the peer's operations refuse as
//!   `PeerRevoked` and the declaration leaves every
//!   exchange list, while the declaration itself and every
//!   verdict already recorded stay in the log untouched.
//!   Pairing again after an unpair is a fresh declaration:
//!   unpair, then pair with the new key, is key rotation.
//!
//! Fail-closed throughout, in the deployment boundary's own
//! idiom: init over an existing deployment refuses rather
//! than overwriting; invite of an already-invited name
//! refuses rather than minting a second binding; a missing
//! or torn deployment fails with a named error, never a
//! partial one.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::store::{IdentityBindingStore, PeerStore};
use civic_core::{
    Command, ExecutionOutcome, IdentityAssurance, IdentityBinding, ImportOutcome, Kernel, NodeId,
    NodeIdentity, PeerDeclaration, PersonId, ReceiptEvent, Revision, RoleDefinition, SignedOp,
    TenantConfiguration, TenantId,
};
use civic_host::http::HttpRequest;
use civic_host::{Credential, Host, HostConfig};
use civic_organelle::ToolBinding;
use civic_store::AppendLogStore;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use organelle_host::Host as OrganelleHost;
use organelle_manifest::MutationClass;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const CONFIG_FILE: &str = "config.json";
const META_FILE: &str = "deployment.json";
const LOG_FILE: &str = "civic-log.jsonl";
const OPERATOR: &str = "operator";
const PROVIDER: &str = "local";

/// The §31-C reference role shape, as configuration. Roles
/// are tenant configuration data (§4/§29): the CLI chooses
/// the values a fresh local deployment starts with, the
/// kernel materialises them at `CreateTenant`.
const ADMIN_ACTIONS: &[&str] = &[
    "person.create",
    "organization.create",
    "membership.grant",
    "role.assign",
    "project.create",
    "workorder.create",
    "workorder.assign",
    "workorder.verify",
    "dependency.create",
    "dependency.remove",
    "milestone.create",
    "milestone.achieve",
    "place.create",
    "event.create",
    "content.create",
    "content.revise",
    "content.publish",
    "content.withdraw",
];

/// CLI bookkeeping for one deployment directory. The kernel
/// never reads this file: it names what the CLI needs to act
/// on the deployment later (which tenant, who founded it,
/// where the log lives). Deployment configuration proper is
/// `config.json` (a `HostConfig`, the host's own format).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct DeploymentMeta {
    version: u32,
    tenant: String,
    founder_person: String,
    founder_binding: String,
    operator_binding: String,
    log: String,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Person/binding ids are slugs: lowercase ASCII alphanumerics
/// and single dashes. "Alice Smith" -> "alice-smith".
fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true; // trims leading dashes too
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn binding_id(person: &str) -> String {
    format!("bind-{person}")
}

fn make_binding(tenant: &TenantId, person: &str) -> IdentityBinding {
    IdentityBinding {
        id: binding_id(person),
        tenant: tenant.clone(),
        revision: Revision(1),
        person: PersonId::new(person),
        provider: PROVIDER.to_string(),
        external_subject: person.to_string(),
    }
}

fn make_credential(tenant: &TenantId, person: &str) -> Credential {
    Credential {
        token: random_token(),
        tenant: tenant.clone(),
        binding: binding_id(person),
        provider: PROVIDER.to_string(),
        assurance: IdentityAssurance::LocalAccount,
    }
}

/// The deployment bootstrap grant: the operator principal may
/// create the one tenant. Deployment grants are recorded by
/// `Kernel::bind` (Phase 1's bootstrap answer); this is the
/// §31-C fixture's operator grant with the ids substituted.
fn operator_grant(tenant: &TenantId) -> CapabilityGrant {
    CapabilityGrant {
        tenant: tenant.clone(),
        person: PersonId::new(OPERATOR),
        capability: Capability {
            action: "tenant.create".to_string(),
            object_type: "Tenant".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: tenant.clone(),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

/// The tenant configuration a fresh local deployment starts
/// with: the §31-C role shape (Owner/Member/Reviewer) and a
/// neutral vocabulary. Configuration decides business policy
/// only (§29) — nothing here can mint a principal or waive
/// the kernel.
fn local_configuration(display_name: &str) -> TenantConfiguration {
    let mut vocabulary = BTreeMap::new();
    vocabulary.insert("organization".to_string(), "Group".to_string());
    TenantConfiguration {
        display_name: display_name.to_string(),
        vocabulary,
        role_definitions: vec![
            RoleDefinition {
                name: "Owner".to_string(),
                capability_actions: ADMIN_ACTIONS.iter().map(|s| s.to_string()).collect(),
                any_subject: true,
            },
            RoleDefinition {
                name: "Member".to_string(),
                capability_actions: vec![
                    "assignment.accept".to_string(),
                    "assignment.decline".to_string(),
                    "workorder.complete".to_string(),
                ],
                any_subject: false,
            },
            RoleDefinition {
                name: "Reviewer".to_string(),
                capability_actions: vec![
                    "workorder.verify".to_string(),
                    "assignment.reject".to_string(),
                ],
                any_subject: true,
            },
        ],
        admin_role: "Owner".to_string(),
        policy: Default::default(),
        settings: BTreeMap::new(),
    }
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn read_meta(dir: &Path) -> Result<DeploymentMeta, String> {
    let path = dir.join(META_FILE);
    let text = std::fs::read_to_string(&path).map_err(|_| {
        format!(
            "no deployment at {} (missing {}); run `civic init` first",
            dir.display(),
            META_FILE
        )
    })?;
    serde_json::from_str(&text).map_err(|e| format!("invalid {}: {e}", path.display()))
}

fn read_config(dir: &Path) -> Result<HostConfig, String> {
    let path = dir.join(CONFIG_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("invalid {}: {e}", path.display()))
}

/// One command through the deployment's own HTTP surface,
/// in-process: the same translation `civic-host` performs
/// per socket request, with no socket required.
fn post_command(
    host: &Host<AppendLogStore>,
    tenant: &str,
    token: &str,
    command: &Command,
) -> ExecutionOutcome {
    let req = HttpRequest {
        method: "POST".to_string(),
        path: format!("/t/{tenant}/commands"),
        headers: vec![
            ("host".to_string(), "localhost".to_string()),
            ("authorization".to_string(), format!("Bearer {token}")),
        ],
        body: serde_json::to_vec(command).expect("command serializes"),
    };
    let resp = host.handle(&req, now());
    serde_json::from_slice(&resp.body).expect("response is an ExecutionOutcome projection")
}

fn token_for(config: &HostConfig, binding: &str) -> Result<String, String> {
    config
        .credentials
        .iter()
        .find(|c| c.binding == binding)
        .map(|c| c.token.clone())
        .ok_or_else(|| format!("deployment configuration has no credential for {binding}"))
}

// ---------------------------------------------------------------- init

struct InitArgs {
    dir: PathBuf,
    tenant: String,
    founder_name: String,
    bind_addr: String,
}

fn cmd_init(args: InitArgs) -> Result<(), String> {
    let dir = &args.dir;
    // Refuse rather than overwrite: an existing deployment is
    // someone's community, and its log is its memory. Any of
    // the three artefacts already present means "exists".
    let log_path = dir.join(LOG_FILE);
    let log_nonempty = std::fs::metadata(&log_path)
        .map(|m| m.len() > 0)
        .unwrap_or(false);
    if dir.join(CONFIG_FILE).exists() || dir.join(META_FILE).exists() || log_nonempty {
        return Err(format!(
            "a deployment already exists at {}; refusing to overwrite it \
             (remove the directory yourself if you mean to start over)",
            dir.display()
        ));
    }
    let tenant = TenantId::new(args.tenant.clone());
    if args.tenant.is_empty() || slugify(&args.tenant) != args.tenant {
        return Err(format!(
            "tenant id {:?} must be a slug (lowercase letters, digits, dashes)",
            args.tenant
        ));
    }
    let founder = slugify(&args.founder_name);
    if founder.is_empty() {
        return Err("founder name produces an empty person id".to_string());
    }
    if founder == OPERATOR {
        return Err(format!(
            "{OPERATOR:?} is reserved for the deployment bootstrap"
        ));
    }

    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;

    let mut bindings = Vec::new();
    let mut credentials = Vec::new();
    for person in [OPERATOR, founder.as_str()] {
        bindings.push(make_binding(&tenant, person));
        credentials.push(make_credential(&tenant, person));
    }
    let config = HostConfig {
        bind_addr: args.bind_addr.clone(),
        credentials,
        bindings,
        host_routes: BTreeMap::new(),
        bootstrap_grants: vec![operator_grant(&tenant)],
        stream_kinds: BTreeMap::new(),
        mesh_sync: None,
    };
    let meta = DeploymentMeta {
        version: 1,
        tenant: args.tenant.clone(),
        founder_person: founder.clone(),
        founder_binding: binding_id(&founder),
        operator_binding: binding_id(OPERATOR),
        log: LOG_FILE.to_string(),
    };
    write_private(
        &dir.join(CONFIG_FILE),
        &serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?,
    )?;
    write_private(
        &dir.join(META_FILE),
        &serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?,
    )?;

    // Provision and create the tenant — through the pipeline,
    // as the operator, with the founder grant minted by the
    // kernel at CreateTenant and receipted TenantCreated.
    let store = AppendLogStore::open(log_path).map_err(|e| format!("cannot open log: {e:?}"))?;
    let host =
        Host::start(store, config.clone()).map_err(|e| format!("refusing to start: {e:?}"))?;
    let operator_token = token_for(&config, &meta.operator_binding)?;
    let display = if args.tenant == "local-pals" {
        "Local Pals".to_string()
    } else {
        args.tenant.clone()
    };
    let outcome = post_command(
        &host,
        &args.tenant,
        &operator_token,
        &Command::CreateTenant {
            tenant: tenant.clone(),
            configuration: Box::new(local_configuration(&display)),
            founder: PersonId::new(founder.clone()),
        },
    );
    match &outcome {
        ExecutionOutcome::Executed(receipt) if receipt.event == ReceiptEvent::TenantCreated => {}
        other => {
            return Err(format!(
                "tenant creation did not execute: {other:?} — the deployment directory \
                 remains for inspection; remove it before retrying"
            ))
        }
    }
    drop(host);

    let founder_token = token_for(&config, &meta.founder_binding)?;
    println!("civic deployment initialized at {}", dir.display());
    println!("  tenant:  {}", args.tenant);
    println!("  founder: {} ({})", args.founder_name, founder);
    println!("  your credential token: {founder_token}");
    println!("  keep it: it is your local identity for this deployment.");
    println!(
        "  invite pals:  civic invite <name> --dir {}",
        dir.display()
    );
    println!("  serve:        civic serve --dir {}", dir.display());
    Ok(())
}

// ---------------------------------------------------------------- invite

fn cmd_invite(dir: &Path, name: &str) -> Result<(), String> {
    let meta = read_meta(dir)?;
    let mut config = read_config(dir)?;
    let tenant = TenantId::new(meta.tenant.clone());
    let person = slugify(name);
    if person.is_empty() {
        return Err("invite name produces an empty person id".to_string());
    }
    if person == OPERATOR {
        return Err(format!(
            "{OPERATOR:?} is reserved for the deployment bootstrap"
        ));
    }
    // Exactly one binding: an existing binding (or credential)
    // for this person ends the invitation before anything is
    // written or executed.
    if config
        .bindings
        .iter()
        .any(|b| b.id == binding_id(&person) || b.person == PersonId::new(person.clone()))
        || config
            .credentials
            .iter()
            .any(|c| c.binding == binding_id(&person))
    {
        return Err(format!(
            "{person} is already invited to {} (one binding per person); nothing changed",
            meta.tenant
        ));
    }
    let log_path = dir.join(&meta.log);
    let founder_token = token_for(&config, &meta.founder_binding)?;

    // The receipted half: the person enters the tenant by
    // command, executed as the founder through the pipeline.
    let store =
        AppendLogStore::open(log_path.clone()).map_err(|e| format!("cannot open log: {e:?}"))?;
    let host =
        Host::start(store, config.clone()).map_err(|e| format!("refusing to start: {e:?}"))?;
    let receipts_before = host.kernel_receipts().len();
    let outcome = post_command(
        &host,
        &meta.tenant,
        &founder_token,
        &Command::CreatePerson {
            tenant: tenant.clone(),
            person: PersonId::new(person.clone()),
            display_name: name.trim().to_string(),
        },
    );
    match &outcome {
        ExecutionOutcome::Executed(receipt) if receipt.event == ReceiptEvent::PersonCreated => {}
        other => {
            return Err(format!(
                "invitation did not execute: {other:?} — no binding was written"
            ))
        }
    }
    drop(host);

    // The provisioning half: one binding + one credential join
    // the deployment configuration, then Host::start provisions
    // the binding into the store — agree-or-refuse, as always.
    let binding = make_binding(&tenant, &person);
    let credential = make_credential(&tenant, &person);
    let invitee_token = credential.token.clone();
    config.bindings.push(binding.clone());
    config.credentials.push(credential);
    write_private(
        &dir.join(CONFIG_FILE),
        &serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?,
    )?;
    let store = AppendLogStore::open(log_path).map_err(|e| format!("cannot reopen log: {e:?}"))?;
    let host = Host::start(store, config).map_err(|e| format!("refusing to start: {e:?}"))?;
    let receipts = host.kernel_receipts();
    drop(host);

    // Verify from the log alone: the binding is on record and
    // the chain grew by exactly the one PersonCreated receipt.
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let on_record = store
        .get_binding(&tenant, &binding.id)
        .map_err(|e| format!("binding read failed: {e:?}"))?;
    if on_record.as_ref() != Some(&binding) {
        return Err("provisioned binding is not on record in the store".to_string());
    }
    if receipts.len() != receipts_before + 1 {
        return Err(format!(
            "receipt chain grew by {} during invite, expected exactly 1",
            receipts.len() as i64 - receipts_before as i64
        ));
    }

    println!("invited {person} to {}", meta.tenant);
    println!("  their credential token: {invitee_token}");
    println!("  hand it to them once; it is their local identity for this deployment.");
    Ok(())
}

// ---------------------------------------------------------------- repair

/// Complete a torn invitation: the person is on the chain
/// (invite's receipted half executed) but no binding was
/// ever written to the configuration (its provisioning half
/// did not). Detection reads only the deployment's own
/// records — the receipt chain in the log and the bindings
/// in the configuration — and the completion is invite's
/// second half, unchanged: one binding + one credential
/// into the configuration, provisioned by `Host::start`,
/// verified from the log alone. No command executes: the
/// person already exists, a second `CreatePerson` would be
/// the kernel's AlreadyExists denial, and the chain must
/// not grow — the invitation's receipt is already there.
fn cmd_repair_invite(dir: &Path, name: &str) -> Result<(), String> {
    use civic_core::store::ReceiptStore as _;

    let meta = read_meta(dir)?;
    let mut config = read_config(dir)?;
    let tenant = TenantId::new(meta.tenant.clone());
    let person = slugify(name);
    if person.is_empty() {
        return Err("repair-invite name produces an empty person id".to_string());
    }
    // Refusal, first: a binding (or its credential) already
    // in the configuration means this person is not torn.
    // Repair never mints a second binding — running it on a
    // healthy deployment, or twice on a torn one, changes
    // nothing.
    if config
        .bindings
        .iter()
        .any(|b| b.id == binding_id(&person) || b.person == PersonId::new(person.clone()))
        || config
            .credentials
            .iter()
            .any(|c| c.binding == binding_id(&person))
    {
        return Err(format!(
            "{person} already has a binding in {} (one binding per person); \
             repair provisions nothing for a bound person — nothing changed",
            meta.tenant
        ));
    }

    // Detection: the invitation's receipted half lives in
    // the chain. No PersonCreated receipt naming this person
    // means there is no torn invitation to complete.
    let log_path = dir.join(&meta.log);
    let store =
        AppendLogStore::open(log_path.clone()).map_err(|e| format!("cannot open log: {e:?}"))?;
    let receipts = store
        .receipts()
        .map_err(|e| format!("receipt read failed: {e:?}"))?;
    let created = receipts.iter().find(|r| {
        r.tenant == tenant && r.event == ReceiptEvent::PersonCreated && r.entity == person
    });
    let Some(created) = created else {
        return Err(format!(
            "no PersonCreated receipt for {person} in {}'s chain — repair completes \
             an invitation whose receipted half already happened; it cannot create \
             the person (run `civic invite` for a new pal) — nothing changed",
            meta.tenant
        ));
    };
    let created_seq = created.seq;

    // Refusal, second: a binding for this person may already
    // be on record in the store (provisioned under a
    // configuration that was later reverted, or written by
    // hand). If it is the binding repair would provision,
    // the tear is the mirror image — the configuration lost
    // what the store holds — and completing the
    // configuration is still exactly one binding. If it
    // disagrees, the disagreement is the operator's to
    // resolve; repair will not overwrite it.
    let binding = make_binding(&tenant, &person);
    match store
        .get_binding(&tenant, &binding.id)
        .map_err(|e| format!("binding read failed: {e:?}"))?
    {
        Some(existing) if existing == binding => {}
        Some(_) => {
            return Err(format!(
                "a binding for {} is already on record in the store and disagrees \
                 with the one repair would provision — repair will not overwrite \
                 a disagreement; resolve the store record first — nothing changed",
                binding.id
            ))
        }
        None => {}
    }
    drop(store);
    let receipts_before = receipts.len();

    // The completion: exactly the provisioning half invite
    // never reached. One binding + one credential join the
    // configuration; Host::start provisions the binding into
    // the store, agree-or-refuse.
    let credential = make_credential(&tenant, &person);
    let invitee_token = credential.token.clone();
    config.bindings.push(binding.clone());
    config.credentials.push(credential);
    write_private(
        &dir.join(CONFIG_FILE),
        &serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?,
    )?;
    let store = AppendLogStore::open(log_path).map_err(|e| format!("cannot reopen log: {e:?}"))?;
    let host = Host::start(store, config).map_err(|e| format!("refusing to start: {e:?}"))?;
    let receipts_after = host.kernel_receipts().len();
    drop(host);

    // Verify from the log alone, invite's standard: the
    // binding is on record, and the chain is the invitation's
    // own history — repair added no receipt to it.
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let on_record = store
        .get_binding(&tenant, &binding.id)
        .map_err(|e| format!("binding read failed: {e:?}"))?;
    if on_record.as_ref() != Some(&binding) {
        return Err("provisioned binding is not on record in the store".to_string());
    }
    if receipts_after != receipts_before {
        return Err(format!(
            "receipt chain grew by {} during repair, expected 0 — a binding is a \
             deployment record, not a receipt",
            receipts_after as i64 - receipts_before as i64
        ));
    }

    println!("repaired the invitation for {person} to {}", meta.tenant);
    println!(
        "  the PersonCreated receipt (seq {created_seq}) was already in the chain; \
         no new receipt was written"
    );
    println!("  their credential token: {invitee_token}");
    println!("  hand it to them once; it is their local identity for this deployment.");
    Ok(())
}

// ---------------------------------------------------------------- mesh

const MESH_FILE: &str = "mesh.json";
const PAIRING_KIND: &str = "civic-pairing/1";

/// CLI bookkeeping for a mesh-enabled deployment: its node
/// name and its Ed25519 seed (hex, 32 bytes). The seed is
/// deployment secret material — `mesh.json` is written mode
/// 0600, the seed never leaves the deployment, and the only
/// thing that crosses to a peer is the public half, inside a
/// signed pairing artifact. The kernel never reads this
/// file; the CLI derives the `NodeIdentity` from it at bind
/// time, the way it derives principals from `config.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct MeshMeta {
    version: u32,
    node: String,
    seed: String,
}

/// A pairing artifact: one node's signed identity/address
/// declaration, carried between deployments by the operator
/// (a file both sides import — the mesh itself makes no
/// network assumption beyond Phase 10's signed ops). The
/// signature covers the canonical serialisation of every
/// other field, so the artifact proves it was issued by the
/// holder of the secret half of the very key it declares:
/// nobody can declare a key they do not hold, and any edit
/// after issuance invalidates it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PairingArtifact {
    kind: String,
    node: String,
    tenant: String,
    /// Ed25519 public key, hex (32 bytes).
    public_key: String,
    /// The issuing deployment's configured bind address —
    /// informational reachability data (§27's "addresses");
    /// the mesh transport in this lane is operator-carried
    /// files, and nothing dials this address.
    address: String,
    /// Ed25519 signature over `signing_bytes`, hex.
    signature: String,
}

impl PairingArtifact {
    /// The canonical bytes the signature covers: the
    /// artifact's fields in declaration order, signature
    /// excluded — the `OpEnvelope::canonical_bytes`
    /// discipline.
    fn signing_bytes(&self) -> Vec<u8> {
        let body = serde_json::json!({
            "kind": self.kind,
            "node": self.node,
            "tenant": self.tenant,
            "public_key": self.public_key,
            "address": self.address,
        });
        serde_json::to_string(&body)
            .expect("pairing body serialises")
            .into_bytes()
    }

    /// Strict verification against the artifact's own
    /// declared public key — the `SignedOp::verify`
    /// discipline at the pairing boundary.
    fn verify(&self) -> bool {
        let Ok(key_bytes) = hex::decode(&self.public_key) else {
            return false;
        };
        let Ok(key_array): Result<[u8; 32], _> = key_bytes.try_into() else {
            return false;
        };
        let Ok(verifying_key) = VerifyingKey::from_bytes(&key_array) else {
            return false;
        };
        let Ok(sig_bytes) = hex::decode(&self.signature) else {
            return false;
        };
        let Ok(sig_array): Result<[u8; 64], _> = sig_bytes.try_into() else {
            return false;
        };
        verifying_key
            .verify_strict(&self.signing_bytes(), &Signature::from_bytes(&sig_array))
            .is_ok()
    }
}

fn read_mesh(dir: &Path) -> Result<MeshMeta, String> {
    let path = dir.join(MESH_FILE);
    let text = std::fs::read_to_string(&path).map_err(|_| {
        format!(
            "MeshNotEnabled: no mesh identity at {} (missing {}); run `civic mesh enable` first",
            dir.display(),
            MESH_FILE
        )
    })?;
    serde_json::from_str(&text).map_err(|e| format!("invalid {}: {e}", path.display()))
}

fn mesh_seed(mesh: &MeshMeta) -> Result<[u8; 32], String> {
    let bytes =
        hex::decode(&mesh.seed).map_err(|e| format!("mesh seed in {MESH_FILE} is not hex: {e}"))?;
    bytes
        .try_into()
        .map_err(|_| format!("mesh seed in {MESH_FILE} is not 32 bytes"))
}

fn mesh_identity(mesh: &MeshMeta) -> Result<NodeIdentity, String> {
    Ok(NodeIdentity::from_seed_bytes(
        NodeId::new(mesh.node.clone()),
        &mesh_seed(mesh)?,
    ))
}

/// Open the deployment's kernel the mesh way: the store over
/// the deployment log, bound with the deployment's bootstrap
/// grants, its node identity, and any EXTRA peer
/// declarations to provision (recorded agree-or-refuse by
/// `Kernel::bind_mesh` — declarations already on record in
/// the store are the store's, and bind does not need them
/// repeated).
fn open_mesh_kernel(
    dir: &Path,
    extra_peers: Vec<PeerDeclaration>,
) -> Result<(Kernel<AppendLogStore>, DeploymentMeta, MeshMeta), String> {
    let meta = read_meta(dir)?;
    let config = read_config(dir)?;
    let mesh = read_mesh(dir)?;
    let identity = mesh_identity(&mesh)?;
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let kernel = Kernel::bind_mesh(
        store,
        config.bootstrap_grants.clone(),
        Some(identity),
        extra_peers,
    )
    .map_err(|e| format!("refusing to bind: {e:?}"))?;
    Ok((kernel, meta, mesh))
}

fn cmd_mesh_enable(dir: &Path, node: Option<String>) -> Result<(), String> {
    let meta = read_meta(dir)?;
    if dir.join(MESH_FILE).exists() {
        return Err(format!(
            "AlreadyEnabled: a mesh identity already exists at {}; refusing to re-key \
             the deployment (remove {} yourself if you mean to start over)",
            dir.display(),
            MESH_FILE
        ));
    }
    let node = node.unwrap_or_else(|| meta.tenant.clone());
    if node.is_empty() || slugify(&node) != node {
        return Err(format!(
            "node name {node:?} must be a slug (lowercase letters, digits, dashes)"
        ));
    }
    let mut seed = [0u8; 32];
    OsRng.fill_bytes(&mut seed);
    let mesh = MeshMeta {
        version: 1,
        node: node.clone(),
        seed: hex::encode(seed),
    };
    write_private(
        &dir.join(MESH_FILE),
        &serde_json::to_string_pretty(&mesh).map_err(|e| e.to_string())?,
    )?;
    let identity = mesh_identity(&mesh)?;
    println!("mesh enabled at {}", dir.display());
    println!("  node:       {node}");
    println!("  public key: {}", identity.public_key_hex());
    println!(
        "  the seed stays in {} (mode 0600); it never leaves this deployment.",
        MESH_FILE
    );
    println!(
        "  next: civic mesh offer --dir {} --out pairing-{node}.json, and carry the file to your peer",
        dir.display()
    );
    Ok(())
}

fn cmd_mesh_offer(dir: &Path, out: &Path) -> Result<(), String> {
    let meta = read_meta(dir)?;
    let config = read_config(dir)?;
    let mesh = read_mesh(dir)?;
    let identity = mesh_identity(&mesh)?;
    let mut artifact = PairingArtifact {
        kind: PAIRING_KIND.to_string(),
        node: mesh.node.clone(),
        tenant: meta.tenant.clone(),
        public_key: identity.public_key_hex(),
        address: config.bind_addr.clone(),
        signature: String::new(),
    };
    let signing_key = SigningKey::from_bytes(&mesh_seed(&mesh)?);
    artifact.signature = hex::encode(signing_key.sign(&artifact.signing_bytes()).to_bytes());
    std::fs::write(
        out,
        serde_json::to_string_pretty(&artifact).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    println!("pairing artifact written to {}", out.display());
    println!("  node: {}  tenant: {}", artifact.node, artifact.tenant);
    println!("  public key: {}", artifact.public_key);
    println!("  carry this file to the peer deployment; they run:");
    println!("    civic mesh pair --with {}", out.display());
    Ok(())
}

fn cmd_mesh_pair(dir: &Path, file: &Path) -> Result<(), String> {
    let meta = read_meta(dir)?;
    let mesh = read_mesh(dir)?;
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read pairing artifact {}: {e}", file.display()))?;
    let artifact: PairingArtifact = serde_json::from_str(&text)
        .map_err(|e| format!("invalid pairing artifact {}: {e}", file.display()))?;
    if artifact.kind != PAIRING_KIND {
        return Err(format!(
            "PairingKindUnknown: {} declares kind {:?}, this build reads {PAIRING_KIND:?}",
            file.display(),
            artifact.kind
        ));
    }
    // Refusals, typed, in the import discipline's order of
    // damningness for declarations: self, tenant, signature,
    // the record.
    if artifact.node == mesh.node {
        return Err(format!(
            "PairingWithSelf: the artifact names this deployment's own node ({}) — \
             a node cannot be its own peer; nothing changed",
            mesh.node
        ));
    }
    if artifact.tenant != meta.tenant {
        return Err(format!(
            "PairingTenantMismatch: the artifact declares a peer for tenant {}, \
             but this deployment hosts {}; peer declarations are per-tenant and \
             this deployment hosts exactly one — nothing changed",
            artifact.tenant, meta.tenant
        ));
    }
    if !artifact.verify() {
        return Err(
            "PairingSignatureInvalid: the artifact's signature does not verify against \
             its own declared public key — it was not issued by that key's holder, or \
             it was edited after issuance; nothing changed"
                .to_string(),
        );
    }
    let tenant = TenantId::new(meta.tenant.clone());
    let declaration = PeerDeclaration {
        node: NodeId::new(artifact.node.clone()),
        tenant: tenant.clone(),
        public_key: artifact.public_key.clone(),
    };
    // The record, read before any write: re-pairing is a
    // refusal at this surface (the CLI's standing convention
    // — re-init and re-invite refuse too), whether the key
    // agrees or not; a different key is the kernel's own
    // named disagreement.
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let existing = store
        .get_peer(&tenant, &declaration.node)
        .map_err(|e| format!("peer read failed: {e:?}"))?;
    drop(store);
    if let Some(existing) = existing {
        if existing.public_key == declaration.public_key {
            return Err(format!(
                "AlreadyPaired: {} is already this deployment's peer for {} with this \
                 key; nothing changed",
                declaration.node, meta.tenant
            ));
        }
        return Err(format!(
            "PeerDisagreement: {} is already declared for {} with a DIFFERENT key — \
             re-keying a peer is a new trust decision, not a pairing: unpair it first \
             (civic mesh unpair --node {}), then pair with the new artifact; nothing changed",
            declaration.node, meta.tenant, declaration.node
        ));
    }
    // Record the pairing: provisioned through bind_mesh, the
    // only path that writes peer declarations (deployment
    // records, agree-or-refuse at the store). No back door:
    // this surface never touches the log itself.
    let (kernel, _, _) = open_mesh_kernel(dir, vec![declaration.clone()])?;
    drop(kernel);
    // Verify from the log alone, the invite idiom: the
    // declaration is on record in the store.
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let on_record = store
        .get_peer(&tenant, &declaration.node)
        .map_err(|e| format!("peer read failed: {e:?}"))?;
    if on_record.as_ref() != Some(&declaration) {
        return Err("recorded peer declaration is not on record in the store".to_string());
    }
    println!(
        "paired with {} for tenant {}",
        declaration.node, meta.tenant
    );
    println!("  public key: {}", declaration.public_key);
    println!("  address (as declared): {}", artifact.address);
    println!("  the pairing is on record in this deployment's log; the peer must pair back before either side's operations validate at the other.");
    Ok(())
}

/// The revocation ceremony (follow-up 17): record a
/// `PeerRevocation` for one declared peer through
/// `Kernel::revoke_peer`. A deployment-record act, like the
/// pairing it retires — no chain receipt is written, and
/// nothing already recorded (declaration, verdicts,
/// conflicts) is edited or removed. Refusals are typed and
/// change nothing: the node was never paired
/// (`UnknownPeer`), or its declaration already stands
/// revoked (`AlreadyRevoked`).
fn cmd_mesh_unpair(dir: &Path, node_name: &str) -> Result<(), String> {
    let meta = read_meta(dir)?;
    let mesh = read_mesh(dir)?;
    if node_name == mesh.node {
        return Err(format!(
            "UnknownPeer: {} is this deployment's own node — a node is never its \
             own peer, so there is no pairing to revoke; nothing changed",
            mesh.node
        ));
    }
    let tenant = TenantId::new(meta.tenant.clone());
    let node = NodeId::new(node_name.to_string());
    // The record, read before any write — the pair idiom:
    // refusals happen here, before the kernel is opened, so
    // a refused unpair changes nothing at all (opening the
    // kernel would append the rebind's grant trace to the
    // log). The kernel's own typed refusals remain the
    // backstop for any state that moves between this read
    // and the act.
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let in_force = store
        .get_peer(&tenant, &node)
        .map_err(|e| format!("peer read failed: {e:?}"))?;
    if in_force.is_none() {
        let prior = store
            .get_peer_revocation(&tenant, &node)
            .map_err(|e| format!("peer read failed: {e:?}"))?;
        drop(store);
        return Err(match prior {
            Some(_) => format!(
                "AlreadyRevoked: {node_name}'s declaration for {} already stands \
                 revoked; nothing changed",
                meta.tenant
            ),
            None => format!(
                "UnknownPeer: {node_name} has no peer record for {} — it was never \
                 paired with this deployment; nothing changed",
                meta.tenant
            ),
        });
    }
    drop(store);
    let (mut kernel, _, _) = open_mesh_kernel(dir, Vec::new())?;
    let revocation = kernel
        .revoke_peer(&tenant, &node)
        .map_err(|e| format!("revocation failed: {e:?}"))?;
    drop(kernel);
    // Verify from the log alone, the invite idiom: no
    // declaration in force for the pair, and the revocation
    // on record is the one just written.
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let in_force = store
        .get_peer(&tenant, &node)
        .map_err(|e| format!("peer read failed: {e:?}"))?;
    let on_record = store
        .get_peer_revocation(&tenant, &node)
        .map_err(|e| format!("peer read failed: {e:?}"))?;
    if in_force.is_some() || on_record.as_ref() != Some(&revocation) {
        return Err("recorded peer revocation is not on record in the store".to_string());
    }
    println!("unpaired {} for tenant {}", revocation.node, meta.tenant);
    println!("  revoked key: {}", revocation.public_key);
    println!(
        "  the declaration stays in this deployment's log, retired by this \
         revocation record; operations from {} now refuse as PeerRevoked, and \
         every verdict already recorded stands.",
        revocation.node
    );
    println!(
        "  to trust {} again — under a rotated key, or this one — pair again \
         with its pairing artifact.",
        revocation.node
    );
    Ok(())
}

fn cmd_mesh_peers(dir: &Path) -> Result<(), String> {
    let meta = read_meta(dir)?;
    let mesh = read_mesh(dir)?;
    let tenant = TenantId::new(meta.tenant.clone());
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    let peers = store
        .peers_in_tenant(&tenant)
        .map_err(|e| format!("peer read failed: {e:?}"))?;
    println!(
        "node {} — {} peer(s) declared for {}:",
        mesh.node,
        peers.len(),
        meta.tenant
    );
    for peer in &peers {
        println!("  {}  key {}", peer.node, peer.public_key);
    }
    // Revocations still in force (follow-up 17): a revoked
    // peer whose node has no declaration standing. A node
    // re-paired after revocation appears above, not here —
    // the later declaration superseded the revocation.
    let revocations = store
        .peer_revocations_in_tenant(&tenant)
        .map_err(|e| format!("peer read failed: {e:?}"))?;
    for revocation in revocations {
        if !peers.iter().any(|p| p.node == revocation.node) {
            println!(
                "  {}  key {}  REVOKED",
                revocation.node, revocation.public_key
            );
        }
    }
    Ok(())
}

fn cmd_mesh_export(dir: &Path, out: &Path, after: u64) -> Result<(), String> {
    let (kernel, meta, mesh) = open_mesh_kernel(dir, Vec::new())?;
    let tenant = TenantId::new(meta.tenant.clone());
    let ops = kernel
        .export_ops(&tenant, after)
        .map_err(|e| format!("export failed: {e:?}"))?;
    std::fs::write(
        out,
        serde_json::to_string_pretty(&ops).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    println!(
        "exported {} signed operation(s) from node {} (tenant {}, after seq {}) to {}",
        ops.len(),
        mesh.node,
        meta.tenant,
        after,
        out.display()
    );
    Ok(())
}

fn cmd_mesh_import(dir: &Path, file: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read operations file {}: {e}", file.display()))?;
    let ops: Vec<SignedOp> = serde_json::from_str(&text)
        .map_err(|e| format!("invalid operations file {}: {e}", file.display()))?;
    let (mut kernel, meta, mesh) = open_mesh_kernel(dir, Vec::new())?;
    let mut applied = 0usize;
    let mut recorded = 0usize;
    let mut rejected = 0usize;
    let mut conflicted = 0usize;
    let mut unknown = 0usize;
    for op in &ops {
        let outcome = kernel.import_op(op, now());
        let verdict = match &outcome {
            ImportOutcome::Applied(_) => {
                applied += 1;
                "Applied".to_string()
            }
            ImportOutcome::AlreadyRecorded(v) => {
                recorded += 1;
                format!("AlreadyRecorded({v:?})")
            }
            ImportOutcome::RejectedRemote { reason, .. } => {
                rejected += 1;
                format!("RejectedRemote({reason:?})")
            }
            ImportOutcome::Conflicted { conflict, .. } => {
                conflicted += 1;
                format!("Conflicted({conflict})")
            }
            ImportOutcome::Unknown(why) => {
                unknown += 1;
                format!("Unknown({why:?})")
            }
        };
        println!("  {} -> {verdict}", op.op_id());
    }
    println!(
        "import at node {} (tenant {}): {} operation(s) — {applied} applied, \
         {recorded} already recorded, {rejected} rejected, {conflicted} conflicted, \
         {unknown} unknown",
        mesh.node,
        meta.tenant,
        ops.len()
    );
    if unknown > 0 {
        return Err(format!(
            "{unknown} operation(s) ended Unknown (infrastructure failure mid-validation); \
             nothing about them was decided — fix the cause and re-import"
        ));
    }
    Ok(())
}

fn cmd_mesh(rest: &[String]) -> Result<(), String> {
    let verb = rest.first().cloned().unwrap_or_default();
    let args = &rest[1.min(rest.len())..];
    let dir = || -> Result<PathBuf, String> {
        Ok(PathBuf::from(
            take_flag(args, "--dir")?.unwrap_or_else(|| "civic".to_string()),
        ))
    };
    match verb.as_str() {
        "enable" => {
            reject_unknown(args, &["--dir", "--node"])?;
            cmd_mesh_enable(&dir()?, take_flag(args, "--node")?)
        }
        "offer" => {
            reject_unknown(args, &["--dir", "--out"])?;
            let mesh = read_mesh(&dir()?)?;
            let out = take_flag(args, "--out")?
                .unwrap_or_else(|| format!("civic-pairing-{}.json", mesh.node));
            cmd_mesh_offer(&dir()?, &PathBuf::from(out))
        }
        "pair" => {
            reject_unknown(args, &["--dir", "--with"])?;
            let file = take_flag(args, "--with")?
                .ok_or_else(|| format!("mesh pair needs --with <pairing artifact>\n{}", usage()))?;
            cmd_mesh_pair(&dir()?, &PathBuf::from(file))
        }
        "unpair" => {
            reject_unknown(args, &["--dir", "--node"])?;
            let node = take_flag(args, "--node")?.ok_or_else(|| {
                format!("mesh unpair needs --node <peer node name>\n{}", usage())
            })?;
            cmd_mesh_unpair(&dir()?, &node)
        }
        "peers" => {
            reject_unknown(args, &["--dir"])?;
            cmd_mesh_peers(&dir()?)
        }
        "export" => {
            reject_unknown(args, &["--dir", "--out", "--after"])?;
            let after = take_flag(args, "--after")?
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("--after needs a chain position, got {s:?}"))
                })
                .transpose()?
                .unwrap_or(0);
            let out = take_flag(args, "--out")?.unwrap_or_else(|| "civic-ops.json".to_string());
            cmd_mesh_export(&dir()?, &PathBuf::from(out), after)
        }
        "import" => {
            reject_unknown(args, &["--dir", "--from"])?;
            let file = take_flag(args, "--from")?.ok_or_else(|| {
                format!("mesh import needs --from <operations file>\n{}", usage())
            })?;
            cmd_mesh_import(&dir()?, &PathBuf::from(file))
        }
        other => Err(format!(
            "unknown mesh verb {other:?} (enable / offer / pair / unpair / peers / export / import)\n{}",
            usage()
        )),
    }
}

// ---------------------------------------------------------------- organelles

const ORGANELLES_FILE: &str = "organelles.json";

/// CLI bookkeeping for a deployment's organelle link: the
/// tool bindings the deployment declares and the write
/// roots the organelle host approves. Deployment
/// configuration in `mesh.json`'s idiom, with one deliberate
/// difference: this file carries NO secret material — a
/// binding names a capability an organelle manifest already
/// requires; it invents no authority, and every binding is
/// validated against the linked host's live manifests by
/// the existing `TypedBinding` path before the deployment
/// exists. The kernel never reads this file; the CLI
/// resolves it at serve time, the way it derives the node
/// identity from `mesh.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct OrganellesMeta {
    version: u32,
    /// The deployment's declared tool bindings, in the
    /// binding layer's own data shape (declared-as-data by
    /// its own doc, `crates/civic-organelle`).
    #[serde(default)]
    bindings: Vec<ToolBinding>,
    /// Write roots the organelle host approves for
    /// file-writing organelles, resolved against the
    /// deployment directory when relative. Absent or empty:
    /// no roots are approved, and a file-writing organelle
    /// denies at the host — default-deny, receipted there.
    #[serde(default)]
    write_roots: Vec<String>,
}

fn read_organelles(dir: &Path) -> Result<OrganellesMeta, String> {
    let path = dir.join(ORGANELLES_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("invalid {}: {e}", path.display()))
}

/// The organelles this binary ships, by codon: reference
/// organelles from the estate, linked at build time. The
/// line drawn is deliberate — purely local, self-contained,
/// no network, no credentials: `la` (ledger-append, the
/// append-only JSONL ledger) and `kv` (kv-store, in-memory
/// key-value). A binding naming any other codon refuses
/// the start: a deployment cannot declare its way to an
/// organelle the binary does not contain.
fn shipped_organelle(codon: &str) -> Option<Arc<dyn organelle_host::Organelle>> {
    match codon {
        "la" => Some(ref_ledger_append::organelle()),
        "kv" => Some(ref_kv_store::organelle()),
        _ => None,
    }
}

const SHIPPED_CODONS: &str = "la, kv";

/// Build the deployment's organelle host from its declared
/// configuration: register exactly the codons the bindings
/// name (from the shipped set — a codon named twice
/// registers once), then approve the declared write roots.
/// Every failure refuses the start, typed, before any host
/// exists: the same fail-closed shape as a torn `mesh.json`.
/// The bindings themselves are NOT validated here — that is
/// `TypedBinding::new`'s work inside the host's startup,
/// where a misdeclaration refuses as `HostError::
/// ToolBinding`; this builder only assembles what that
/// validation will judge.
fn build_organelle_host(
    dir: &Path,
    meta: &OrganellesMeta,
) -> Result<(Arc<OrganelleHost>, Vec<ToolBinding>), String> {
    let host = OrganelleHost::new();
    let mut registered: Vec<&str> = Vec::new();
    for binding in &meta.bindings {
        if registered.contains(&binding.codon.as_str()) {
            continue;
        }
        let organelle = shipped_organelle(&binding.codon).ok_or_else(|| {
            format!(
                "OrganelleNotShipped: codon {:?} is not shipped with this binary \
                 (shipped: {SHIPPED_CODONS}); refusing to start",
                binding.codon
            )
        })?;
        host.register(organelle)
            .map_err(|e| format!("cannot register codon {:?}: {e:?}", binding.codon))?;
        registered.push(binding.codon.as_str());
    }
    if !meta.write_roots.is_empty() {
        let roots: Vec<PathBuf> = meta
            .write_roots
            .iter()
            .map(|r| {
                let p = PathBuf::from(r);
                if p.is_absolute() {
                    p
                } else {
                    dir.join(p)
                }
            })
            .collect();
        host.set_write_roots(roots)
            .map_err(|e| format!("cannot approve write roots from {ORGANELLES_FILE}: {e}"))?;
    }
    Ok((host, meta.bindings.clone()))
}

// ---------------------------------------------------------------- serve

fn cmd_serve(dir: &Path) -> Result<(), String> {
    let meta = read_meta(dir)?;
    let config = read_config(dir)?;
    let bind_addr = config.bind_addr.clone();
    let store =
        AppendLogStore::open(dir.join(&meta.log)).map_err(|e| format!("cannot open log: {e:?}"))?;
    // Mesh (follow-up 14): a deployment holding a mesh
    // identity serves AS that node — the identity is bound
    // into the kernel, the peer declarations already on
    // record in the log stand (serve provisions none), and
    // the host gains the mesh exchange surface. A `mesh.json`
    // that exists but does not read refuses the start: a
    // deployment that believes it is a node but cannot sign
    // must not silently serve as a lesser thing (F-02's
    // shape at this boundary, again).
    let mesh_node = if dir.join(MESH_FILE).exists() {
        let mesh = read_mesh(dir)?;
        let identity = mesh_identity(&mesh)?;
        Some((mesh.node.clone(), identity))
    } else {
        None
    };
    // Organelles (follow-up 21): a deployment holding an
    // `organelles.json` serves with the organelle host
    // linked — the bindings it declares are validated
    // against the shipped organelles' live manifests by the
    // host's `TypedBinding` path before the deployment
    // exists, and a misdeclaration refuses the start. An
    // `organelles.json` that exists but does not read, names
    // an unshipped codon, or declares an unusable write root
    // refuses the start the same way mesh's does: a
    // deployment that believes it has a tools surface must
    // not silently serve without one. No `organelles.json`:
    // no organelle host is built and the openings below are
    // exactly the ones follow-up 14 shipped.
    let organelles = if dir.join(ORGANELLES_FILE).exists() {
        let ometa = read_organelles(dir)?;
        Some(build_organelle_host(dir, &ometa)?)
    } else {
        None
    };
    let host = match (mesh_node, organelles) {
        (Some((node, identity)), Some((org_host, bindings))) => {
            let declared = bindings.len();
            let host =
                Host::start_with_organelles_and_mesh(store, config, org_host, bindings, identity)
                    .map_err(|e| format!("refusing to start: {e:?}"))?;
            println!(
                "civic serving tenant {} on {bind_addr} (mesh node {node}; tools: {declared} binding(s))",
                meta.tenant
            );
            host
        }
        (Some((node, identity)), None) => {
            let host = Host::start_with_mesh(store, config, identity)
                .map_err(|e| format!("refusing to start: {e:?}"))?;
            println!(
                "civic serving tenant {} on {bind_addr} (mesh node {node})",
                meta.tenant
            );
            host
        }
        (None, Some((org_host, bindings))) => {
            let declared = bindings.len();
            let host = Host::start_with_organelles(store, config, org_host, bindings)
                .map_err(|e| format!("refusing to start: {e:?}"))?;
            println!(
                "civic serving tenant {} on {bind_addr} (tools: {declared} binding(s))",
                meta.tenant
            );
            host
        }
        (None, None) => {
            let host =
                Host::start(store, config).map_err(|e| format!("refusing to start: {e:?}"))?;
            println!("civic serving tenant {} on {bind_addr}", meta.tenant);
            host
        }
    };
    let listener =
        TcpListener::bind(&bind_addr).map_err(|e| format!("cannot bind {bind_addr}: {e}"))?;
    Arc::new(host)
        .serve(listener)
        .map_err(|e| format!("serve failed: {e}"))
}

// ---------------------------------------------------------------- main

fn usage() -> String {
    "usage:\n  civic init [--dir <path>] [--tenant <id>] [--name <founder name>] [--bind <addr>]\n  civic invite <name> [--dir <path>]\n  civic repair-invite <name> [--dir <path>]\n  civic serve [--dir <path>]\n  civic mesh enable [--dir <path>] [--node <name>]\n  civic mesh offer [--dir <path>] [--out <pairing artifact>]\n  civic mesh pair --with <pairing artifact> [--dir <path>]\n  civic mesh unpair --node <peer node name> [--dir <path>]\n  civic mesh peers [--dir <path>]\n  civic mesh export [--dir <path>] [--out <operations file>] [--after <seq>]\n  civic mesh import --from <operations file> [--dir <path>]".to_string()
}

fn take_flag(args: &[String], flag: &str) -> Result<Option<String>, String> {
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a == flag {
            return iter
                .next()
                .cloned()
                .map(Some)
                .ok_or_else(|| format!("{flag} needs a value"));
        }
    }
    Ok(None)
}

fn reject_unknown(args: &[String], known: &[&str]) -> Result<(), String> {
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a.starts_with("--") {
            if !known.contains(&a.as_str()) {
                return Err(format!("unknown flag {a}\n{}", usage()));
            }
            let _ = iter.next();
        }
    }
    Ok(())
}

/// Positional arguments, skipping each known flag and the
/// value that follows it (so `invite --dir x bob` names bob,
/// not x).
fn positionals(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a.starts_with("--") {
            let _ = iter.next();
        } else {
            out.push(a.clone());
        }
    }
    out
}

fn run(argv: Vec<String>) -> Result<(), String> {
    let mut args = argv.into_iter();
    let sub = args.next().ok_or_else(usage)?;
    let rest: Vec<String> = args.collect();
    match sub.as_str() {
        "init" => {
            reject_unknown(&rest, &["--dir", "--tenant", "--name", "--bind"])?;
            cmd_init(InitArgs {
                dir: PathBuf::from(
                    take_flag(&rest, "--dir")?.unwrap_or_else(|| "civic".to_string()),
                ),
                tenant: take_flag(&rest, "--tenant")?.unwrap_or_else(|| "local-pals".to_string()),
                founder_name: take_flag(&rest, "--name")?.unwrap_or_else(|| "Founder".to_string()),
                bind_addr: take_flag(&rest, "--bind")?
                    .unwrap_or_else(|| "127.0.0.1:8791".to_string()),
            })
        }
        "invite" => {
            reject_unknown(&rest, &["--dir"])?;
            let name = positionals(&rest)
                .into_iter()
                .next()
                .ok_or_else(|| format!("invite needs a name\n{}", usage()))?;
            let dir =
                PathBuf::from(take_flag(&rest, "--dir")?.unwrap_or_else(|| "civic".to_string()));
            cmd_invite(&dir, &name)
        }
        "repair-invite" => {
            reject_unknown(&rest, &["--dir"])?;
            let name = positionals(&rest)
                .into_iter()
                .next()
                .ok_or_else(|| format!("repair-invite needs a name\n{}", usage()))?;
            let dir =
                PathBuf::from(take_flag(&rest, "--dir")?.unwrap_or_else(|| "civic".to_string()));
            cmd_repair_invite(&dir, &name)
        }
        "serve" => {
            reject_unknown(&rest, &["--dir"])?;
            let dir =
                PathBuf::from(take_flag(&rest, "--dir")?.unwrap_or_else(|| "civic".to_string()));
            cmd_serve(&dir)
        }
        "mesh" => cmd_mesh(&rest),
        other => Err(format!("unknown subcommand {other:?}\n{}", usage())),
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(argv) {
        eprintln!("civic: {e}");
        std::process::exit(2);
    }
}

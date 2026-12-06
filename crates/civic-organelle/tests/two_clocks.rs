//! Follow-up 16 — the two-clocks pin.
//!
//! Two clocks touch an organelle grant. Civic logical time
//! (caller-supplied `now`; the core never reads a clock) governs
//! *whether* a grant may be minted and the TTL *duration* it is
//! minted with. The organelle host's wall clock alone governs the
//! grant's *life*: it stamps `iat`/`exp` into the signed payload
//! at issue, and verification (`exp <= unix_now()`) reads that
//! same clock — civic time is never consulted at call time.
//!
//! These tests make the two clocks disagree on purpose and show
//! the verdict follows the pinned one:
//!
//! 1. In civic frames a million seconds behind, aligned with, and
//!    ahead of the wall clock, the token's `iat` is stamped from
//!    the wall clock (it lands inside the wall interval bracketing
//!    the mint, nowhere near the civic frame), `exp - iat` is the
//!    civic-computed TTL duration, and `MintedGrant::expires_at`
//!    is the token's own signed `exp` in every frame — read back
//!    from the token, not recomputed from a second clock read.
//! 2. A held grant dies when the *wall* clock passes its `exp`,
//!    even though the civic frame it was minted in still permits
//!    the capability: presented after the wall boundary, the host
//!    denies it; a fresh mint evaluated in that same civic frame
//!    at that same physical instant still executes. The death
//!    verdict was pronounced by the wall clock at the host, not
//!    by any civic re-evaluation.

use civic_core::{
    AuthenticatedPrincipal, Capability, IdentityAssurance, ObjectScope, PersonId, SubjectScope,
    TenantId,
};
use civic_organelle::{ToolBinding, ToolRequest, TypedBinding};
use organelle_host::{CallContext, CallVerdict, Host, HostRef, Organelle, OrganelleError};
use organelle_manifest::{
    Authority, Contract, MutationClass, OrganelleManifest, ReceiptPolicy, Transport, Valence,
    MANIFEST_SCHEMA_VERSION, RECEIPT_ALGORITHM,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn manifest() -> OrganelleManifest {
    OrganelleManifest {
        schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
        name: "test-la".to_string(),
        codon: "la".to_string(),
        version: "1.0.0".to_string(),
        description: "two-clocks test organelle".to_string(),
        contracts: vec![Contract {
            op: "append".to_string(),
            description: "test op".to_string(),
            input_schema: json!({"type": "object"}),
            mutation_class: Some(MutationClass::Write),
            required_capability: Some("ledger.append".to_string()),
        }],
        authority: Authority {
            mutation_class: MutationClass::Write,
            declared_valence: Valence::Candidate,
            required_capability: None,
            granted_capabilities: vec![],
        },
        transports: vec![Transport::Native],
        receipt_policy: ReceiptPolicy {
            content_addressed: true,
            algorithm: RECEIPT_ALGORITHM.to_string(),
            chain: true,
        },
    }
}

struct Echo {
    manifest: OrganelleManifest,
}

impl Organelle for Echo {
    fn manifest(&self) -> OrganelleManifest {
        self.manifest.clone()
    }
    fn handle(
        &self,
        ctx: &CallContext,
        _host: &dyn HostRef,
        _op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        Ok(json!({"echo": input, "caller": ctx.caller}))
    }
}

fn setup() -> (Arc<Host>, TypedBinding) {
    let host = Host::new();
    host.register(Arc::new(Echo {
        manifest: manifest(),
    }))
    .expect("register la");
    let binding = TypedBinding::new(
        host.clone(),
        Transport::Native,
        vec![ToolBinding {
            codon: "la".to_string(),
            op: "append".to_string(),
            action: "tool.invoke".to_string(),
            object_type: "la".to_string(),
            host_capability: "ledger.append".to_string(),
            max_ttl_secs: 60,
        }],
    )
    .expect("bind");
    (host, binding)
}

fn cap(expiry: Option<i64>) -> Capability {
    Capability {
        action: "tool.invoke".to_string(),
        object_type: "la".to_string(),
        object_scope: ObjectScope::Any,
        subject_scope: SubjectScope::Any,
        tenant_scope: TenantId::new("cute-city"),
        mutation_class: MutationClass::Write,
        constraints: BTreeMap::new(),
        expiry,
    }
}

fn request(now: i64) -> ToolRequest {
    ToolRequest {
        principal: AuthenticatedPrincipal::new(
            PersonId::new("person-1"),
            IdentityAssurance::LocalAccount,
            None,
        ),
        tenant: TenantId::new("cute-city"),
        object_id: None,
        subject: None,
        input: json!({"entry": "hello"}),
        now,
    }
}

/// Decode the (hex-of-canonical-JSON) grant payload the way any
/// holder of the token can.
fn grant_payload(token: &str) -> Value {
    let (payload_hex, _tag) = token.split_once('.').expect("token shape");
    let bytes: Vec<u8> = (0..payload_hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&payload_hex[i..i + 2], 16).expect("hex"))
        .collect();
    serde_json::from_slice(&bytes).expect("payload json")
}

#[test]
fn reported_expiry_is_the_tokens_signed_exp_under_clock_divergence() {
    let (_host, binding) = setup();
    // (frame label, civic now as an offset from wall, cap expiry
    // offset from civic now, expected TTL duration)
    let frames: [(&str, i64, Option<i64>, u64); 4] = [
        ("behind wall", -1_000_000, Some(30), 30),
        ("aligned", 0, Some(30), 30),
        ("ahead of wall", 1_000_000, Some(30), 30),
        ("no civic expiry: ceiling clamps", 0, None, 60),
    ];
    for (label, offset, expiry_in, want_ttl) in frames {
        let wall_before = organelle_manifest::unix_now();
        let civic_now = wall_before as i64 + offset;
        let c = cap(expiry_in.map(|d| civic_now + d));
        let minted = binding
            .mint_grant(&[c], "la", "append", &request(civic_now))
            .expect("mint");
        let wall_after = organelle_manifest::unix_now();
        let p = grant_payload(&minted.token);
        let (iat, exp) = (p["iat"].as_u64().unwrap(), p["exp"].as_u64().unwrap());
        assert!(
            (wall_before..=wall_after).contains(&iat),
            "{label}: iat {iat} was not stamped from the wall clock \
             (wall bracket {wall_before}..={wall_after}, civic now {civic_now})"
        );
        assert_eq!(
            exp - iat,
            want_ttl,
            "{label}: TTL duration is the civic-computed clamp"
        );
        assert_eq!(
            minted.expires_at, exp,
            "{label}: reported expiry is the token's own signed exp"
        );
    }
}

#[test]
fn call_time_expiry_verdict_follows_the_host_wall_clock() {
    let (host, binding) = setup();
    let wall0 = organelle_manifest::unix_now() as i64;
    // Aligned frame, one second of civic life: TTL 1, token
    // exp = wall iat + 1.
    let c = cap(Some(wall0 + 1));
    let req = request(wall0);
    let minted = binding
        .mint_grant(std::slice::from_ref(&c), "la", "append", &req)
        .expect("mint");
    let exp = grant_payload(&minted.token)["exp"].as_u64().unwrap();
    assert_eq!(minted.expires_at, exp);

    // Wait for the wall clock — the only clock the host reads —
    // to pass the grant's exp.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while organelle_manifest::unix_now() <= exp {
        assert!(
            std::time::Instant::now() < deadline,
            "wall clock did not advance past exp {exp}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // The held grant is dead at the host, receipted as a denial.
    let dead = host
        .call_with_grant(
            &minted.token,
            Some(&minted.caller),
            Transport::Native,
            "la",
            "append",
            json!({"entry": "too late"}),
        )
        .unwrap_err();
    assert_eq!(dead.verdict, CallVerdict::Denied);

    // Control: civic evaluation is frame-relative and unchanged —
    // in the frame the grant was minted in (now = wall0), the
    // capability still permits, a fresh mint still issues, and
    // its grant still executes at this same physical instant.
    // The first grant's death was pronounced by the wall clock at
    // call time, not by any civic re-evaluation.
    let out = binding
        .invoke(&[c], "la", "append", &req)
        .expect("fresh mint in the original civic frame still executes");
    assert_eq!(out.output["echo"], json!({"entry": "hello"}));
    host.verify_chain().expect("host chain verifies");
}

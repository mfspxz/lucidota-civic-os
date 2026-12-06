//! Phase 2 receipt hardening: the chain verifies standalone
//! (no store, no kernel), a single flipped byte anywhere in a
//! stored receipt fails verification, and a per-tenant export
//! verifies against the chain it was drawn from.

mod common;

use civic_core::{
    verify_chain, verify_chain_jsonl, verify_tenant_export, Command, Kernel, PersonId, Receipt,
    TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    config_for, cute_city, exec_ok, memory_kernel, neutral, operator_grant, principal, run_slice,
    FOUNDER, OPERATOR,
};

fn to_jsonl(receipts: &[Receipt]) -> String {
    receipts
        .iter()
        .map(|r| serde_json::to_string(r).expect("receipt serialises"))
        .collect::<Vec<_>>()
        .join("\n")
}

// ----------------------------------------------------------------
// Standalone verification + tamper detection on the in-memory
// chain: flip one byte of one receipt's content and the whole
// verification must fail.
// ----------------------------------------------------------------
#[test]
fn tampered_receipt_fails_verification() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    run_slice(&spec, &mut kernel);
    let receipts = kernel.receipts().expect("receipts readable");
    assert_eq!(verify_chain(&receipts), Ok(16));

    // The standalone verifier agrees, from text alone.
    let jsonl = to_jsonl(&receipts);
    assert_eq!(verify_chain_jsonl(&jsonl), Ok(16));

    // Flip a byte in one receipt's content (the detail field of
    // the middle receipt): the content id no longer recomputes.
    let mut tampered = receipts.clone();
    tampered[8].detail.push('x');
    match verify_chain(&tampered) {
        Err(e) => assert!(e.contains("content id mismatch"), "{e}"),
        Ok(n) => panic!("tampered chain verified ({n})"),
    }
    // Same through the standalone path.
    assert!(verify_chain_jsonl(&to_jsonl(&tampered)).is_err());

    // Flip a digit in the raw text (a timestamp): still detected,
    // because the id is computed over the content, not stored
    // beside it.
    let raw_tampered = jsonl.replacen("1800000000", "1800000001", 1);
    match verify_chain_jsonl(&raw_tampered) {
        Err(e) => assert!(e.contains("content id mismatch"), "{e}"),
        Ok(n) => panic!("raw-tampered chain verified ({n})"),
    }

    // Break a prev link: detected as a link failure, distinctly.
    let mut relinked = receipts.clone();
    relinked[4].prev = relinked[4].id.clone();
    match verify_chain(&relinked) {
        Err(e) => assert!(e.contains("prev link broken"), "{e}"),
        Ok(n) => panic!("relinked chain verified ({n})"),
    }

    // Non-receipt input is refused, not skipped.
    assert!(verify_chain_jsonl("{\"not\":\"a receipt\"}").is_err());
    assert!(verify_chain_jsonl("garbage").is_err());
}

// ----------------------------------------------------------------
// The persisted artifact itself: receipts extracted from an
// append-log file verify standalone, and tampering with the
// extracted text fails. This is the audit path for a log file
// found on disk.
// ----------------------------------------------------------------
#[test]
fn append_log_receipts_verify_standalone_and_tamper_fails() {
    let spec = cute_city();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("receipts-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let store = AppendLogStore::open(path.clone()).expect("open log store");
    let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
    run_slice(&spec, &mut kernel);
    drop(kernel);

    let text = std::fs::read_to_string(&path).expect("read log file");
    let _ = std::fs::remove_file(&path);
    let mut receipt_lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect("log line parses");
        if v["op"] == "append_receipt" {
            receipt_lines.push(v["entity"].to_string());
        }
    }
    assert_eq!(receipt_lines.len(), 16, "every receipt is in the log");
    let jsonl = receipt_lines.join("\n");
    assert_eq!(verify_chain_jsonl(&jsonl), Ok(16));

    // Flip one byte inside one stored receipt's actor field.
    let mut values: Vec<serde_json::Value> = receipt_lines
        .iter()
        .map(|l| serde_json::from_str(l).expect("receipt parses"))
        .collect();
    values[3]["actor"] = serde_json::json!("mallory");
    let tampered = values
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        verify_chain_jsonl(&tampered).is_err(),
        "a tampered stored receipt must fail standalone verification"
    );
}

// ----------------------------------------------------------------
// Per-tenant export: two tenants share one chain in one store;
// each export contains exactly its own receipts, in order, and
// verifies against the full chain. A tampered or misattributed
// export fails.
// ----------------------------------------------------------------
#[test]
fn receipt_export_per_tenant_verifies() {
    let spec_a = cute_city();
    let spec_b = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&spec_a), operator_grant(&spec_b)],
    )
    .expect("bind");
    let events = run_slice(&spec_a, &mut kernel);
    assert_eq!(events.len(), 16);
    // Tenant B joins the same store (and the same chain) with two
    // receipts of its own.
    exec_ok(
        &mut kernel,
        spec_b.tenant_id,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: TenantId::new(spec_b.tenant_id),
            configuration: Box::new(config_for(&spec_b)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant B",
    );
    exec_ok(
        &mut kernel,
        spec_b.tenant_id,
        Some(principal(FOUNDER, Some(spec_b.tenant_id))),
        Command::CreatePerson {
            tenant: TenantId::new(spec_b.tenant_id),
            person: PersonId::new(FOUNDER),
            display_name: "Alice of B".to_string(),
        },
        "create person in B",
    );

    let chain = kernel.receipts().expect("chain readable");
    assert_eq!(verify_chain(&chain), Ok(18));

    let tid_a = TenantId::new(spec_a.tenant_id);
    let tid_b = TenantId::new(spec_b.tenant_id);
    let export_a = kernel.export_receipts(&tid_a).expect("export A");
    let export_b = kernel.export_receipts(&tid_b).expect("export B");
    assert_eq!(export_a.len(), 16);
    assert_eq!(export_b.len(), 2);
    assert!(export_a.iter().all(|r| r.tenant == tid_a));
    assert!(export_b.iter().all(|r| r.tenant == tid_b));
    // Exports partition the chain.
    assert_eq!(export_a.len() + export_b.len(), chain.len());

    assert_eq!(verify_tenant_export(&chain, &export_a, &tid_a), Ok(16));
    assert_eq!(verify_tenant_export(&chain, &export_b, &tid_b), Ok(2));

    // An export presented under the wrong tenant fails.
    assert!(verify_tenant_export(&chain, &export_a, &tid_b).is_err());
    // A tampered export fails even under the right tenant.
    let mut forged = export_a.clone();
    forged[0].detail = "forged".to_string();
    assert!(verify_tenant_export(&chain, &forged, &tid_a).is_err());
    // An export against a tampered chain fails: the chain is
    // verified first.
    let mut bad_chain = chain.clone();
    bad_chain[17].detail.push('x');
    assert!(verify_tenant_export(&bad_chain, &export_b, &tid_b).is_err());
}

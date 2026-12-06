//! The §33 proving slice: the full create -> verify workflow run
//! UNCHANGED under three tenant configurations. Only configuration
//! differs. The receipt chain must be §34's, identical for all
//! three, and must verify cryptographically.

mod common;

use civic_core::{verify_chain, Kernel, ReceiptEvent};
use civic_store::{AppendLogStore, MemoryStore};
use common::{cute_city, expected_chain, local, memory_kernel, neutral, run_slice};

fn assert_slice(spec: &common::TenantSpec, events: &[ReceiptEvent]) {
    assert_eq!(
        events,
        &expected_chain(),
        "slice under {} produced a different receipt chain",
        spec.display_name
    );
}

#[test]
fn proving_slice_cute_city_tenant() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    let events = run_slice(&spec, &mut kernel);
    assert_slice(&spec, &events);
    let receipts = kernel.receipts().expect("receipts readable");
    assert_eq!(verify_chain(&receipts), Ok(16));
}

#[test]
fn proving_slice_neutral_tenant() {
    let spec = neutral();
    let mut kernel = memory_kernel(&spec);
    let events = run_slice(&spec, &mut kernel);
    assert_slice(&spec, &events);
    let receipts = kernel.receipts().expect("receipts readable");
    assert_eq!(verify_chain(&receipts), Ok(16));
}

#[test]
fn proving_slice_local_single_node_tenant() {
    let spec = local();
    let mut kernel = memory_kernel(&spec);
    let events = run_slice(&spec, &mut kernel);
    assert_slice(&spec, &events);
    let receipts = kernel.receipts().expect("receipts readable");
    assert_eq!(verify_chain(&receipts), Ok(16));
}

#[test]
fn proving_slice_chains_are_identical_across_configurations() {
    let mut chains = Vec::new();
    for spec in [cute_city(), neutral(), local()] {
        let mut kernel = memory_kernel(&spec);
        chains.push(run_slice(&spec, &mut kernel));
    }
    assert_eq!(chains[0], chains[1], "cute city vs neutral diverged");
    assert_eq!(chains[1], chains[2], "neutral vs local diverged");
    // The store used is generic: the same slice also runs on the
    // append-log adapter below, unchanged.
    let _ = MemoryStore::new();
}

#[test]
fn append_log_store_replays_the_slice() {
    let spec = cute_city();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("slice-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let store = AppendLogStore::open(path.clone()).expect("open log store");
    let mut kernel =
        Kernel::bind(store, vec![common::operator_grant(&spec)]).expect("log store binds");
    let events = run_slice(&spec, &mut kernel);
    assert_slice(&spec, &events);
    let digest_before = kernel.store().digest();
    let receipts_before = kernel.receipts().expect("receipts readable");
    drop(kernel);

    let reopened = AppendLogStore::open(path.clone()).expect("reopen log store");
    assert_eq!(
        reopened.digest(),
        digest_before,
        "replayed store differs from the live store"
    );
    let kernel2 = Kernel::bind(reopened, vec![]).expect("reopened store binds");
    let receipts_after = kernel2.receipts().expect("receipts readable after replay");
    assert_eq!(receipts_after, receipts_before);
    assert_eq!(verify_chain(&receipts_after), Ok(16));
    let _ = std::fs::remove_file(&path);
}

//! Follow-up 18: the receipts export's paginated form, at the
//! kernel/store seam.
//!
//! The whole export's cost was follow-up 12's remainder: one
//! response clones and renders the tenant's whole stream. The
//! paginated form answers one bounded page — the store read
//! clones at most `limit` receipts — plus the stream's head as
//! of the same snapshot, so a reader can walk a chain of any
//! length in bounded responses and hold the HR-2a completeness
//! expectation for the reassembled stream from the walk
//! itself.
//!
//! What is proven here:
//!   - a page walk reassembles exactly the whole export, at
//!     every page size, and every page honours its bound;
//!   - the reassembled stream verifies against the head the
//!     walk carried (`verify_chain_against_head`, the HR-2a
//!     shape) — and a tail-truncated walk, which still passes
//!     plain `verify_chain`, fails that check, as does a walk
//!     with a receipt dropped or two receipts swapped;
//!   - a cursor at or past the head is an empty page carrying
//!     the current head, never an error;
//!   - a tenant's stream pages correctly over a chain shared
//!     with another tenant, including receipts appended after
//!     the other tenant's;
//!   - the append-log adapter pages identically to the
//!     in-memory one (its read delegates; the parity is proven,
//!     not assumed).

mod common;

use civic_core::{
    verify_chain, verify_chain_against_head, verify_tenant_export, Command, ExportHead, Kernel,
    PersonId, Receipt, Repository, TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    cute_city, exec_ok, memory_kernel, neutral, operator_grant, principal, run_slice, FOUNDER,
};

/// Walk one tenant's export stream in pages of `limit`,
/// asserting the bound on every page and the head's stability
/// across the walk (no commands append while a walk runs, so
/// every page's snapshot head names the same stream). Returns
/// the reassembled stream and the head the walk carried.
fn walk<S: Repository>(
    kernel: &Kernel<S>,
    tenant: &TenantId,
    limit: usize,
) -> (Vec<Receipt>, ExportHead) {
    let mut out: Vec<Receipt> = Vec::new();
    let mut after: Option<u64> = None;
    let mut head: Option<ExportHead> = None;
    loop {
        let page = kernel
            .export_receipts_page(tenant, after, limit)
            .expect("page read");
        assert!(
            page.receipts.len() <= limit,
            "a page of {} receipts answers a limit of {limit}",
            page.receipts.len()
        );
        match &head {
            None => head = Some(page.head.clone()),
            Some(h) => assert_eq!(*h, page.head, "the head moved inside one walk"),
        }
        let head = head.clone().expect("head set");
        match page.receipts.last() {
            Some(last) => {
                out.extend(page.receipts.iter().cloned());
                if (out.len() as u64) >= head.count {
                    return (out, head);
                }
                after = Some(last.seq);
            }
            None => return (out, head),
        }
    }
}

#[test]
fn page_walk_reassembles_the_stream_and_verifies_against_its_head() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let mut kernel = memory_kernel(&spec);
    run_slice(&spec, &mut kernel);
    let full = kernel.export_receipts(&tid).expect("whole export");
    assert_eq!(full.len(), 16, "the §33 slice is 16 receipts");

    for limit in [1usize, 2, 3, 5, 16, 100] {
        let (walked, head) = walk(&kernel, &tid, limit);
        assert_eq!(walked, full, "limit {limit}: the walk is the export");
        assert_eq!(head.count, 16);
        assert_eq!(head.seq, full.last().map(|r| r.seq));
        assert_eq!(head.head, full.last().map(|r| r.id.clone()));
        // Single tenant: the stream IS the chain, so the
        // walk's head is the HR-2a expectation in ChainHead
        // shape — and it is the kernel's own head, recorded
        // independently of the walk.
        assert_eq!(head.chain_head(), kernel.chain_head().expect("chain head"));
        assert_eq!(verify_chain(&walked), Ok(16));
        assert_eq!(
            verify_chain_against_head(&walked, &head.chain_head()),
            Ok(16),
            "limit {limit}: the reassembled walk verifies against its head"
        );
    }
}

#[test]
fn dropped_reordered_or_truncated_walks_fail_the_head_check() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let mut kernel = memory_kernel(&spec);
    run_slice(&spec, &mut kernel);
    let (walked, head) = walk(&kernel, &tid, 4);
    let expected = head.chain_head();

    // Tail truncation — the HR-2a finding itself: the short
    // chain is internally consistent and passes verify_chain;
    // only the head comparison convicts it.
    let truncated = &walked[..12];
    assert_eq!(verify_chain(truncated), Ok(12));
    let err = verify_chain_against_head(truncated, &expected)
        .expect_err("a tail-truncated walk must fail the head check");
    assert!(err.contains("truncated or extended"), "{err}");

    // A receipt dropped mid-stream breaks the chain links AND
    // the head check.
    let mut dropped = walked.clone();
    dropped.remove(5);
    assert!(verify_chain(&dropped).is_err());
    assert!(verify_chain_against_head(&dropped, &expected).is_err());

    // Two adjacent receipts swapped: the count still matches,
    // so only the link/head comparison can catch it — and does.
    let mut swapped = walked.clone();
    swapped.swap(5, 6);
    assert!(verify_chain(&swapped).is_err());
    let err = verify_chain_against_head(&swapped, &expected)
        .expect_err("a reordered walk must fail the head check");
    assert!(!err.is_empty());
}

#[test]
fn cursor_at_or_past_the_head_is_an_empty_page_with_the_current_head() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let mut kernel = memory_kernel(&spec);
    run_slice(&spec, &mut kernel);
    let full = kernel.export_receipts(&tid).expect("whole export");
    let last_seq = full.last().expect("stream non-empty").seq;

    for after in [last_seq, last_seq + 1, last_seq + 1000] {
        let page = kernel
            .export_receipts_page(&tid, Some(after), 10)
            .expect("page read");
        assert!(
            page.receipts.is_empty(),
            "after={after}: no receipts remain"
        );
        assert_eq!(page.head.count, 16, "the head still names the whole stream");
        assert_eq!(page.head.seq, Some(last_seq));
        assert_eq!(page.head.head, full.last().map(|r| r.id.clone()));
    }

    // A cursor mid-stream starts strictly after it.
    let page = kernel
        .export_receipts_page(&tid, Some(full[0].seq), 100)
        .expect("page read");
    assert_eq!(page.receipts.len(), 15);
    assert_eq!(page.receipts[0], full[1]);

    // A tenant with no receipts at all: an empty page and the
    // empty head — count 0, no position, no content id (the
    // ChainHead coherence rule in stream dress).
    let nobody = TenantId::new("no-such-tenant");
    let page = kernel
        .export_receipts_page(&nobody, None, 10)
        .expect("page read");
    assert!(page.receipts.is_empty());
    assert_eq!(page.head, ExportHead::empty());
}

#[test]
fn stream_pages_over_a_chain_shared_with_another_tenant() {
    let cc = cute_city();
    let nt = neutral();
    let cc_tid = TenantId::new(cc.tenant_id);
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cc), operator_grant(&nt)],
    )
    .expect("two-tenant kernel binds");
    run_slice(&cc, &mut kernel);
    run_slice(&nt, &mut kernel);
    // One more receipt per tenant, appended after both slices:
    // each stream's last receipt now sits past the other
    // tenant's whole slice in the shared chain.
    exec_ok(
        &mut kernel,
        cc.tenant_id,
        Some(principal(FOUNDER, Some(cc.tenant_id))),
        Command::CreatePerson {
            tenant: cc_tid.clone(),
            person: PersonId::new("extra-a"),
            display_name: "Extra A".to_string(),
        },
        "extra person in cute-city",
    );
    exec_ok(
        &mut kernel,
        nt.tenant_id,
        Some(principal(FOUNDER, Some(nt.tenant_id))),
        Command::CreatePerson {
            tenant: TenantId::new(nt.tenant_id),
            person: PersonId::new("extra-b"),
            display_name: "Extra B".to_string(),
        },
        "extra person in neutral",
    );

    let chain = kernel.receipts().expect("whole chain");
    assert_eq!(chain.len(), 34);
    let stream = kernel.export_receipts(&cc_tid).expect("cute-city export");
    assert_eq!(stream.len(), 17);
    assert_eq!(stream.last().map(|r| r.seq), Some(32));

    let (walked, head) = walk(&kernel, &cc_tid, 5);
    assert_eq!(walked, stream, "the walk is the tenant's subsequence");
    assert_eq!(head.count, 17);
    assert_eq!(head.seq, Some(32));
    assert_eq!(head.head, stream.last().map(|r| r.id.clone()));
    // The reassembled subsequence verifies against the chain
    // it was drawn from.
    assert_eq!(verify_tenant_export(&chain, &walked, &cc_tid), Ok(17));
    // And the other tenant's stream is untouched by the walk.
    let nt_stream = kernel
        .export_receipts(&TenantId::new(nt.tenant_id))
        .expect("neutral export");
    assert_eq!(nt_stream.len(), 17);
    assert_eq!(nt_stream.last().map(|r| r.seq), Some(33));
}

#[test]
fn append_log_store_pages_identically() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("receipts-page-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let store = AppendLogStore::open(path.clone()).expect("open log store");
    let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
    run_slice(&spec, &mut kernel);
    let full = kernel.export_receipts(&tid).expect("whole export");
    let (walked, head) = walk(&kernel, &tid, 3);
    assert_eq!(walked, full);
    assert_eq!(head.chain_head(), kernel.chain_head().expect("chain head"));
    assert_eq!(
        verify_chain_against_head(&walked, &head.chain_head()),
        Ok(16)
    );
    drop(kernel);
    let _ = std::fs::remove_file(&path);
}

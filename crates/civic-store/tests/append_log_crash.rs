//! Phase 9 — crash honesty for the append log.
//!
//! The append-log store is the local deployment's durable
//! source of truth. A crash mid-append can leave a torn final
//! line: half a JSON record, written by a process that died
//! before the line completed. The dishonest responses are
//! the easy ones — skip the bad line, truncate it, repair in
//! place — because each silently rewrites what the log says
//! happened. The honest response is the one proven here:
//! opening fails closed with a typed `StoreError::CorruptLog`
//! naming the line, the file is left byte-for-byte as found,
//! and no store exists to serve a partially-known state.

mod common;

use civic_core::store::StoreError;
use civic_core::Kernel;
use civic_store::AppendLogStore;
use common::{cute_city, operator_grant, run_slice};

fn log_path(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// Write a real log: the §33 slice under the cute-city
/// configuration, through the kernel, onto disk. Returns the
/// path and the number of lines written.
fn written_log(name: &str) -> (std::path::PathBuf, usize) {
    let path = log_path(name);
    let spec = cute_city();
    let store = AppendLogStore::open(path.clone()).expect("open log store");
    let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("kernel binds");
    run_slice(&spec, &mut kernel);
    drop(kernel);
    let text = std::fs::read_to_string(&path).expect("log readable");
    let lines = text.lines().count();
    assert!(lines > 16, "the slice writes more lines than receipts");
    (path, lines)
}

#[test]
fn torn_final_line_fails_closed_naming_the_line() {
    let (path, lines) = written_log("torn-final");
    // Simulate the crash: cut the file mid-way through its
    // final line, as a died-mid-append write leaves it.
    let bytes = std::fs::read(&path).expect("log readable");
    let torn = &bytes[..bytes.len() - 12];
    assert!(!torn.ends_with(b"\n"), "the cut lands mid-line");
    std::fs::write(&path, torn).expect("write torn log");

    let err = match AppendLogStore::open(path.clone()) {
        Ok(_) => panic!("a torn log must not open"),
        Err(e) => e,
    };
    match &err {
        StoreError::CorruptLog { line, detail } => {
            assert_eq!(*line, lines, "the error names the torn (final) line");
            assert!(!detail.is_empty(), "the error carries the replay failure");
        }
        other => panic!("expected CorruptLog, got {other:?}"),
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn corrupt_middle_line_fails_closed_naming_the_line() {
    let (path, _lines) = written_log("corrupt-middle");
    let text = std::fs::read_to_string(&path).expect("log readable");
    let mut lines: Vec<&str> = text.lines().collect();
    lines[2] = "{\"op\":\"put_person\",\"entity\":{";
    std::fs::write(&path, lines.join("\n") + "\n").expect("write corrupted log");

    let err = match AppendLogStore::open(path.clone()) {
        Ok(_) => panic!("a corrupt log must not open"),
        Err(e) => e,
    };
    match &err {
        StoreError::CorruptLog { line, .. } => {
            assert_eq!(*line, 3, "the error names the corrupt line (1-based)")
        }
        other => panic!("expected CorruptLog, got {other:?}"),
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unknown_op_line_fails_closed_naming_the_line() {
    let (path, lines) = written_log("unknown-op");
    // A line that parses as JSON but names no operation the
    // replay knows: valid syntax, unaccountable content —
    // corruption all the same.
    let mut text = std::fs::read_to_string(&path).expect("log readable");
    text.push_str("{\"op\":\"erase_everything\",\"entity\":{}}\n");
    std::fs::write(&path, text).expect("write log with unknown op");

    let err = match AppendLogStore::open(path.clone()) {
        Ok(_) => panic!("an unaccountable log must not open"),
        Err(e) => e,
    };
    match &err {
        StoreError::CorruptLog { line, .. } => assert_eq!(*line, lines + 1),
        other => panic!("expected CorruptLog, got {other:?}"),
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn failed_open_never_modifies_the_log() {
    let (path, _lines) = written_log("untouched");
    let bytes = std::fs::read(&path).expect("log readable");
    let torn = &bytes[..bytes.len() - 12];
    std::fs::write(&path, torn).expect("write torn log");
    let before = std::fs::read(&path).expect("log readable");

    assert!(
        AppendLogStore::open(path.clone()).is_err(),
        "torn log must not open"
    );
    let after = std::fs::read(&path).expect("log readable after failed open");
    assert_eq!(
        before, after,
        "a failed open must leave the log byte-for-byte as found — \
         no truncation, no repair, no appended line"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn intact_log_still_opens_and_replays() {
    let (path, _lines) = written_log("intact");
    let reopened = AppendLogStore::open(path.clone()).expect("intact log opens");
    let kernel = Kernel::bind(reopened, vec![]).expect("replayed store binds");
    let receipts = kernel.receipts().expect("receipts readable");
    assert_eq!(receipts.len(), 16, "the slice's receipts replayed");
    assert_eq!(civic_core::verify_chain(&receipts), Ok(16));
    let _ = std::fs::remove_file(&path);
}

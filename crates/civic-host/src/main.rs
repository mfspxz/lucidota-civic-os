//! `civic-host` — the deployment binary.
//!
//! Usage: `civic-host <config.json> [log-path]`
//!
//! The configuration file IS the deployment: bind address,
//! credentials, identity bindings to provision, host routes,
//! bootstrap grants. An unreadable or invalid configuration
//! exits non-zero before any socket opens — a Civic OS with
//! broken auth material does not exist in a degraded form
//! (F-02).
//!
//! Without a log path the store is the in-memory adapter
//! (Phase 8's hosted form: state is a process lifetime). With
//! a log path the store is the append-log adapter and the log
//! file is the deployment's durable source of truth — the
//! local deployment (Phase 9, §27/§31-C): state survives the
//! process, replayed on open. A log that cannot be replayed
//! in full fails the open with a typed error naming the
//! corrupt line, and the binary exits non-zero rather than
//! serve a partially-known state: crash honesty at the
//! deployment boundary, the same fail-closed shape as the
//! configuration rules above.

use civic_host::{Host, HostConfig};
use civic_store::{AppendLogStore, MemoryStore};
use std::net::TcpListener;
use std::sync::Arc;

fn fail(message: String) -> ! {
    eprintln!("civic-host: {message}");
    std::process::exit(2);
}

fn serve<S: civic_core::Repository + Send + 'static>(store: S, config: HostConfig) -> ! {
    let bind_addr = config.bind_addr.clone();
    let host = match Host::start(store, config) {
        Ok(h) => h,
        Err(e) => fail(format!("refusing to start: {e:?}")),
    };
    let listener = match TcpListener::bind(&bind_addr) {
        Ok(l) => l,
        Err(e) => fail(format!("cannot bind {bind_addr}: {e}")),
    };
    println!("civic-host listening on {bind_addr}");
    if let Err(e) = Arc::new(host).serve(listener) {
        eprintln!("civic-host: serve failed: {e}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = match args.next() {
        Some(p) => p,
        None => fail("usage: civic-host <config.json> [log-path]".to_string()),
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => fail(format!("cannot read config {path}: {e}")),
    };
    let config: HostConfig = match serde_json::from_str(&text) {
        Ok(c) => c,
        Err(e) => fail(format!("invalid config {path}: {e}")),
    };
    match args.next() {
        Some(log_path) => {
            let store = match AppendLogStore::open(std::path::PathBuf::from(&log_path)) {
                Ok(s) => s,
                Err(e) => fail(format!("cannot open log {log_path}: {e:?}")),
            };
            serve(store, config);
        }
        None => serve(MemoryStore::new(), config),
    }
}

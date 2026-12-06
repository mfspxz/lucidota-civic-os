//! The §35 conversion report generator (Phase 12).
//!
//! Deterministic: same inputs → same outputs, byte for byte.
//! It reads the conversion ledger, the blog-facts file, the
//! security transformation register, the phase journals and
//! git metadata, and emits:
//!
//! * `CONVERSION_STATUS.md` — the human-readable status;
//! * `CONVERSION_METRICS.json` — the machine measurements.
//!
//! Human journal = interpretation; this tool = measurements
//! (§35). It invents nothing: a number it cannot derive from
//! its inputs is reported as not recorded, and UNKNOWN /
//! DISPROVEN blog claims are carried verbatim, never smoothed
//! into the proven column. A PROVEN claim whose evidence
//! anchors do not resolve is reported UNRESOLVED — the tool
//! refuses to launder it.

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn arg(flag: &str, default: &str) -> String {
    let args: Vec<String> = std::env::args().collect();
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .unwrap_or_else(|| default.to_string())
}

fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.to_string())
        .collect()
}

fn walk_rs(dir: &Path, acc: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk_rs(&p, acc);
            } else if p.extension().is_some_and(|x| x == "rs") {
                acc.push(p);
            }
        }
    }
}

fn git(repo: &Path, args: &[&str]) -> Option<String> {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn main() {
    let repo = PathBuf::from(arg("--repo", "."));
    let ledger_path = repo.join(arg("--ledger", "conversion-ledger.jsonl"));
    let facts_path = repo.join(arg("--facts", "docs/conversion-journal/BLOG_FACTS.jsonl"));
    let journal_dir = repo.join(arg("--journal-dir", "docs/conversion-journal"));

    // ---- ledger -------------------------------------------------
    let ledger_lines = read_lines(&ledger_path);
    let mut receipts_by_type: BTreeMap<String, u64> = BTreeMap::new();
    let mut receipts_by_actor: BTreeMap<String, u64> = BTreeMap::new();
    let mut event_ids: Vec<String> = Vec::new();
    let mut last_timestamp = String::new();
    for line in &ledger_lines {
        let v: Value = serde_json::from_str(line).expect("ledger line parses");
        *receipts_by_type
            .entry(v["type"].as_str().unwrap_or("?").to_string())
            .or_default() += 1;
        *receipts_by_actor
            .entry(v["actor"].as_str().unwrap_or("?").to_string())
            .or_default() += 1;
        if let Some(id) = v["event_id"].as_str() {
            event_ids.push(id.to_string());
        }
        if let Some(ts) = v["timestamp"].as_str() {
            if ts > last_timestamp.as_str() {
                last_timestamp = ts.to_string();
            }
        }
    }

    // ---- code + tests -------------------------------------------
    let mut crates_metrics = Map::new();
    let mut total_src_loc = 0u64;
    let mut total_test_loc = 0u64;
    let mut total_tests = 0u64;
    for krate in [
        "civic-core",
        "civic-store",
        "civic-host",
        "civic-project",
        "civic-tools",
        "civic-organelle",
        "civic-skin",
    ] {
        let base = repo.join("crates").join(krate);
        let mut files = Vec::new();
        walk_rs(&base, &mut files);
        let (mut src_loc, mut test_loc, mut tests) = (0u64, 0u64, 0u64);
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap_or_default();
            let loc = text.lines().count() as u64;
            if f.components().any(|c| c.as_os_str() == "tests") {
                test_loc += loc;
                tests += text.matches("#[test]").count() as u64;
            } else {
                src_loc += loc;
                tests += text.matches("#[test]").count() as u64;
            }
        }
        total_src_loc += src_loc;
        total_test_loc += test_loc;
        total_tests += tests;
        crates_metrics.insert(
            krate.to_string(),
            json!({"src_loc": src_loc, "test_loc": test_loc, "test_functions": tests}),
        );
    }

    // ---- security transformation states -------------------------
    let st_text =
        std::fs::read_to_string(journal_dir.join("SECURITY_TRANSFORMATION.md")).unwrap_or_default();
    let mut st_states: BTreeMap<String, String> = BTreeMap::new();
    for section in st_text.split("\n## ST-").skip(1) {
        let id = format!("ST-{}", &section[..2]);
        if let Some(pos) = section.rfind("STATE: ") {
            let state: String = section[pos + 7..]
                .chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            st_states.insert(id, state);
        }
    }

    // ---- per-phase new LOC, where the journals recorded it ------
    let mut phase_loc: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(&journal_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("phase-") && name.ends_with(".md") {
                let text = std::fs::read_to_string(e.path()).unwrap_or_default();
                let found = text
                    .lines()
                    .find(|l| l.contains("new src lines") || l.contains("new lines"))
                    .map(|l| {
                        l.trim()
                            .trim_matches(|c| c == '*' || c == '-')
                            .trim()
                            .to_string()
                    });
                phase_loc.insert(name, found.unwrap_or_else(|| "not recorded".to_string()));
            }
        }
    }

    // ---- blog facts + evidence resolution -----------------------
    let mut test_names: Vec<String> = Vec::new();
    {
        let mut files = Vec::new();
        walk_rs(&repo.join("crates"), &mut files);
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap_or_default();
            for line in text.lines() {
                let l = line.trim();
                if let Some(rest) = l.strip_prefix("fn ") {
                    if let Some(name) = rest.split('(').next() {
                        test_names.push(name.trim().to_string());
                    }
                }
            }
        }
    }
    let resolve = |anchor: &str| -> bool {
        if let Some(id) = anchor.strip_prefix("receipt:") {
            event_ids.iter().any(|e| e == id)
        } else if let Some(sha) = anchor.strip_prefix("commit:") {
            git(&repo, &["cat-file", "-e", &format!("{sha}^{{commit}}")]).is_some()
        } else if let Some(name) = anchor.strip_prefix("test:") {
            test_names.iter().any(|t| t == name)
        } else if let Some(path) = anchor.strip_prefix("file:") {
            repo.join(path).exists()
        } else {
            false
        }
    };
    #[derive(Default)]
    struct FactCheck {
        proven_resolved: Vec<String>,
        proven_unresolved: Vec<String>,
        unknown: Vec<String>,
        disproven: Vec<String>,
    }
    let mut facts = FactCheck::default();
    for line in read_lines(&facts_path) {
        let v: Value = serde_json::from_str(&line).expect("blog fact parses");
        let claim = v["claim"].as_str().unwrap_or("").to_string();
        let state = v["state"].as_str().unwrap_or("").to_string();
        let evidence: Vec<String> = v["evidence"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        match state.as_str() {
            "PROVEN" => {
                let unresolved: Vec<&String> = evidence.iter().filter(|a| !resolve(a)).collect();
                if unresolved.is_empty() && !evidence.is_empty() {
                    facts.proven_resolved.push(claim);
                } else {
                    facts.proven_unresolved.push(format!(
                        "{claim} [unresolved: {}]",
                        unresolved
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            "UNKNOWN" => facts.unknown.push(claim),
            "DISPROVEN" => facts.disproven.push(claim),
            other => facts
                .proven_unresolved
                .push(format!("{claim} [unrecognised state {other}]")),
        }
    }

    // ---- git ------------------------------------------------------
    let commit_count = git(&repo, &["rev-list", "--count", "HEAD"]).unwrap_or_default();
    let head = git(&repo, &["rev-parse", "--short", "HEAD"]).unwrap_or_default();

    // ---- metrics json ---------------------------------------------
    let metrics = json!({
        "as_of_ledger_timestamp": last_timestamp,
        "head": head,
        "git_commits": commit_count.parse::<u64>().unwrap_or(0),
        "ledger_receipts_total": ledger_lines.len(),
        "ledger_receipts_by_type": receipts_by_type,
        "ledger_receipts_by_actor": receipts_by_actor,
        "crates": crates_metrics,
        "total_src_loc": total_src_loc,
        "total_test_loc": total_test_loc,
        "total_test_functions_static_count": total_tests,
        "security_transformation_states": st_states,
        "blog_facts": {
            "proven_resolved": facts.proven_resolved.len(),
            "proven_unresolved": facts.proven_unresolved.len(),
            "unknown": facts.unknown.len(),
            "disproven": facts.disproven.len(),
        },
        "source_loc": "UNKNOWN (source repository dark since Phase 0 census; never measured, never estimated)",
        "conversion_ratio": "UNKNOWN (denominator is source LOC)",
    });
    std::fs::write(
        journal_dir.join("CONVERSION_METRICS.json"),
        serde_json::to_string_pretty(&metrics).expect("metrics serialise") + "\n",
    )
    .expect("write metrics");

    // ---- status md --------------------------------------------------
    let mut md = String::new();
    md.push_str("# Conversion Status — generated by the §35 report generator\n\n");
    md.push_str("Generated by `crates/civic-tools/src/bin/conversion-report.rs` from\n");
    md.push_str("`conversion-ledger.jsonl`, `BLOG_FACTS.jsonl`, the security register,\n");
    md.push_str("the phase journals and git. Do not hand-edit: regenerate.\n\n");
    md.push_str(&format!(
        "- Ledger receipts: {} (last timestamp {})\n- Git commits: {} (HEAD {})\n- Source LOC: UNKNOWN — the source repository has been dark since the Phase 0 census; no conversion ratio is claimed.\n",
        ledger_lines.len(),
        last_timestamp,
        commit_count,
        head
    ));
    md.push_str(&format!(
        "- Code: {} src LOC, {} test LOC, {} test functions (static count)\n\n",
        total_src_loc, total_test_loc, total_tests
    ));
    md.push_str("## Receipts by type\n\n");
    for (t, n) in &receipts_by_type {
        md.push_str(&format!("- {t}: {n}\n"));
    }
    md.push_str("\n## Receipts by actor (phase)\n\n");
    for (a, n) in &receipts_by_actor {
        md.push_str(&format!("- {a}: {n}\n"));
    }
    md.push_str("\n## Security transformation states\n\n");
    for (id, state) in &st_states {
        md.push_str(&format!("- {id}: {state}\n"));
    }
    md.push_str("\n## Per-phase new LOC, as the journals recorded it\n\n");
    for (phase, line) in &phase_loc {
        md.push_str(&format!("- {phase}: {line}\n"));
    }
    md.push_str("\n## Blog facts — PROVEN with all evidence anchors resolved\n\n");
    for c in &facts.proven_resolved {
        md.push_str(&format!("- {c}\n"));
    }
    if !facts.proven_unresolved.is_empty() {
        md.push_str(
            "\n## Blog facts — PROVEN claimed but evidence UNRESOLVED (not publishable)\n\n",
        );
        for c in &facts.proven_unresolved {
            md.push_str(&format!("- {c}\n"));
        }
    }
    md.push_str("\n## Blog facts — UNKNOWN (carried verbatim, never publishable as fact)\n\n");
    for c in &facts.unknown {
        md.push_str(&format!("- {c}\n"));
    }
    md.push_str("\n## Blog facts — DISPROVEN (carried verbatim)\n\n");
    for c in &facts.disproven {
        md.push_str(&format!("- {c}\n"));
    }
    std::fs::write(journal_dir.join("CONVERSION_STATUS.md"), md).expect("write status");
    println!(
        "conversion-report: {} receipts, {} commits, {} proven-resolved / {} unresolved / {} unknown / {} disproven facts",
        ledger_lines.len(),
        commit_count,
        facts.proven_resolved.len(),
        facts.proven_unresolved.len(),
        facts.unknown.len(),
        facts.disproven.len()
    );
}

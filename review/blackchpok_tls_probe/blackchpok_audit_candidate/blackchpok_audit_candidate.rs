//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-AUDIT-CANDIDATE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: evaluate official RustSec advisory matching without its optional network stack.
//! INVARIANT: full registry lock, all nonwithdrawn matching advisories, no severity or target filters.
//! BOUNDARY: candidate only; caller separately validates database freshness and registry records.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use rustsec::{Database, Lockfile, database::Query};
use std::{env, error::Error, path::Path, process::ExitCode};

fn blackchpok_scan(database: &Path, lock: &Path) -> Result<bool, Box<dyn Error>> {
    let db = Database::open(database)?;
    let count = db.iter().count();
    // A small or empty checkout must not silently pass. CI also validates
    // the current upstream commit and known-positive advisory fixtures.
    if count < 1000 {
        return Err("Advisory database is unexpectedly small".into());
    }
    let lock = Lockfile::load(lock)?;
    if lock.packages.is_empty() {
        return Err("Empty lockfile".into());
    }
    for package in &lock.packages {
        if let Some(source) = &package.source {
            if !source.is_default_registry() {
                return Err(format!("Unsupported dependency source: {}", package.name).into());
            }
        }
    }
    // Query::crate_scope uses RustSec's own version matching and excludes
    // withdrawn advisories. Run both categories; no advisory ID allowlist.
    let vulnerabilities = db.query_vulnerabilities(&lock, &Query::crate_scope());
    let informational = db.query_vulnerabilities(&lock, &Query::crate_scope().informational(true));
    for finding in &vulnerabilities {
        println!("vulnerability {} {} {}", finding.advisory.id,
            finding.package.name, finding.package.version);
    }
    for finding in &informational {
        println!("informational {} {} {}", finding.advisory.id,
            finding.package.name, finding.package.version);
    }
    println!("BlackChpok candidate: advisories={} packages={} vulnerabilities={} informational={}",
        count, lock.packages.len(), vulnerabilities.len(), informational.len());
    Ok(vulnerabilities.is_empty() && informational.is_empty())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 {
        eprintln!("Usage: blackchpok_audit_candidate ADVISORY_DATABASE LOCKFILE");
        return ExitCode::from(2);
    }
    match blackchpok_scan(Path::new(&args[1]), Path::new(&args[2])) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("BlackChpok candidate error: {error}");
            ExitCode::from(2)
        }
    }
}

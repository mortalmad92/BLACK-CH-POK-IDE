//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-READONLY-CLIENT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: actual IDE entrypoint refusal and role lease release across processes.
//! BOUNDARY: isolated CI host only; never acquire installed user role in tests.
//! HANDOFF: docs/blackchpok_handoff.md
#![deny(unsafe_code)]
#![cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../src/blackchpok_host_lease.rs"]
mod blackchpok_host_lease;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "../src/blackchpok_unix_host_lease.rs"]
mod blackchpok_host_lease;

fn blackchpok_invalid_query(expected: i32) {
    use std::{io::Read, process::{Command, Stdio}, time::{Duration, Instant}};
    let mut child = Command::new(env!("CARGO_BIN_EXE_blackchpok"))
        .arg("--review-query").stdin(Stdio::null()).stdout(Stdio::piped())
        .stderr(Stdio::piped()).spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(1025).read_to_end(&mut bytes).unwrap();
        bytes
    });
    let err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.take(1025).read_to_end(&mut bytes).unwrap();
        bytes
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() { break Some(status); }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = out.join().unwrap();
    let stderr = err.join().unwrap();
    assert_eq!(status.expect("IDE review refusal deadline").code(), Some(expected));
    assert!(stdout.is_empty());
    if expected == 2 {
        assert_eq!(stderr, b"BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Arguments\n");
    } else {
        assert_eq!(stderr, b"BlackChpok IDE is already running.\n");
    }
}

#[test]
#[ignore = "requires isolated provisioned host-wide IDE role; mandatory native CI runs explicitly"]
fn blackchpok_ide_process_refuses_duplicate_and_invalid_review_query() {
    use blackchpok_host_lease::{BlackChpokHostLease, BlackChpokHostRole};
    let lease = BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::Ide).unwrap();
    blackchpok_invalid_query(6);
    drop(lease);
    blackchpok_invalid_query(2);
    // The child released the lease even on invalid arguments.
    assert!(BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::Ide).is_ok());
}

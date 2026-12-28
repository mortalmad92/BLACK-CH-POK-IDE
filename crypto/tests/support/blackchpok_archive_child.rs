//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ARCHIVE-PROCESS-TEST; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: shared native child orchestration for isolated archive and TLS tests.
//! BOUNDARY: test-only, public inputs and ephemeral fixture paths.
//! HANDOFF: docs/blackchpok_handoff.md
use std::{ffi::OsString, io::Write, path::Path, process::{Command, Output, Stdio},
    time::{Duration, Instant}};
use aws_lc_rs::signature::{KeyPair, PqdsaKeyPair};
use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::{
    BlackChpokPhaseBlockIdentity, BlackChpokPhaseArchiveFloor,
};

pub(crate) fn blackchpok_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().concat()
}
pub(crate) fn blackchpok_head(identity: BlackChpokPhaseBlockIdentity) -> String {
    format!("BLACKCHPOK_REVIEW_HEAD_V1 {} {} {} {}\n", identity.head.height,
        blackchpok_hex(&identity.head.block), blackchpok_hex(&identity.head.state),
        blackchpok_hex(&identity.record_digest))
}
pub(crate) fn blackchpok_config(actor: &PqdsaKeyPair, keys: &[PqdsaKeyPair]) -> Vec<u8> {
    let public: Vec<_> = keys.iter().map(|key| key.public_key().as_ref().try_into().unwrap()).collect();
    blackchpok_config_public(actor.public_key().as_ref().try_into().unwrap(), &public)
}
pub(crate) fn blackchpok_config_public(actor: &[u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    keys: &[[u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES]]) -> Vec<u8> {
    let mut bytes = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1\0".to_vec();
    bytes.extend_from_slice(&[9; 32]);
    bytes.extend_from_slice(&1u64.to_be_bytes());
    bytes.extend_from_slice(&[7; 48]);
    bytes.push(8);
    for limit in [4u32, 8, 4] { bytes.extend_from_slice(&limit.to_be_bytes()); }
    bytes.extend_from_slice(&(keys.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&1u16.to_be_bytes());
    for (i, key) in keys.iter().enumerate() {
        bytes.extend_from_slice(&[(i + 1) as u8; 32]);
        bytes.extend_from_slice(key);
    }
    bytes.extend_from_slice(&[1; 32]);
    bytes.extend_from_slice(actor);
    bytes
}
pub(crate) fn blackchpok_child(executable: &Path, mode: &str, config: &Path, config_hash: &str,
    archive: &Path, anchor: &Path, floor: Option<BlackChpokPhaseArchiveFloor>,
    extra: &[OsString], input: Option<&[u8]>) -> Output {
    blackchpok_child_with_prefix(executable, &[], mode, config, config_hash, archive, anchor, floor, extra, input)
}

pub(crate) fn blackchpok_child_with_prefix(executable: &Path, prefix: &[&str], mode: &str,
    config: &Path, config_hash: &str, archive: &Path, anchor: &Path,
    floor: Option<BlackChpokPhaseArchiveFloor>, extra: &[OsString], input: Option<&[u8]>) -> Output {
    let mut command = Command::new(executable);
    command.args(prefix).arg(mode).arg(config).arg(config_hash).arg(archive).arg(anchor);
    if let Some(floor) = floor {
        command.arg(floor.height.to_string()).arg(blackchpok_hex(&floor.record_digest));
    }
    let mut child = command.args(extra)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // Do not block the supervisor writing to a child that has stalled.
    // Closing the owned pipe sends EOF; no validator private key crosses it.
    let writer = input.map(|bytes| {
        let bytes = bytes.to_vec();
        let mut pipe = child.stdin.take().unwrap();
        std::thread::spawn(move || pipe.write_all(&bytes))
    });
    // Drain the bounded binary response concurrently; waiting for process
    // exit before draining a proof larger than a pipe buffer would deadlock.
    use std::io::Read;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    use blackchpok_crypto::blackchpok_public_archive::{BLACKCHPOK_PUBLIC_MAX_BYTES, BLACKCHPOK_CATCHUP_MAX_BLOCKS};
    let limit = match mode {
        "export" => BLACKCHPOK_PUBLIC_MAX_BYTES,
        "export-range" | "segmented-export-range" => BLACKCHPOK_CATCHUP_MAX_BLOCKS * (4 + BLACKCHPOK_PUBLIC_MAX_BYTES),
        "segmented-history-serve-stdin" => BLACKCHPOK_CATCHUP_MAX_BLOCKS * (4 + BLACKCHPOK_PUBLIC_MAX_BYTES) + 512,
        _ => 1024,
    };
    let out_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(limit as u64 + 1).read_to_end(&mut bytes).map(|_| bytes)
    });
    let err_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.take(1025).read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if child.try_wait().unwrap().is_some() { break; }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(writer) = writer { let _ = writer.join(); }
            let _ = out_reader.join();
            let _ = err_reader.join();
            panic!("Independent archive process timed out");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let status = child.wait().unwrap();
    let output = Output { status, stdout: out_reader.join().unwrap().unwrap(),
        stderr: err_reader.join().unwrap().unwrap() };
    if let Some(writer) = writer {
        let result = writer.join().unwrap();
        if output.status.success() { result.unwrap(); }
    }
    assert!(output.stdout.len() <= limit && output.stderr.len() <= 1024);
    output
}

pub(crate) fn blackchpok_success(output: Output, expected: &str) {
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
}
pub(crate) fn blackchpok_failure(output: Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{:?}", output);
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), format!("BLACKCHPOK_REVIEW_ERROR_V1 {code}\n"));
}

#[path = "../../src/blackchpok_role_protocol.rs"]
pub(crate) mod blackchpok_role_protocol;

// Assertions belong to the fixture; lifecycle and IPC now use the
// reusable library component, also compiled outside cfg(test).
pub(crate) struct BlackChpokRoleChild {
    process:std::cell::RefCell<blackchpok_crypto::blackchpok_role_process::BlackChpokRoleProcess>,
}
impl BlackChpokRoleChild {
    pub(crate) fn blackchpok_spawn(exe:&Path,config:&Path,hash:&str,archive:&Path,anchor:&Path,
        floor:BlackChpokPhaseArchiveFloor)->Self{
        let extra=[OsString::from(floor.height.to_string()),blackchpok_hex(&floor.record_digest).into()];
        Self::blackchpok_spawn_mode(exe,"session",config,hash,archive,anchor,&extra)
    }
    pub(crate) fn blackchpok_spawn_mode(exe:&Path,mode:&str,config:&Path,hash:&str,archive:&Path,anchor:&Path,
        extra:&[OsString])->Self{
        let process=blackchpok_crypto::blackchpok_role_process::BlackChpokRoleProcess::blackchpok_spawn(
            exe,mode,config,hash,archive,anchor,extra).expect("owned role launch");
        Self{process:std::cell::RefCell::new(process)}
    }
    pub(crate) fn blackchpok_receive(&self)->Option<Vec<u8>>{
        self.process.borrow_mut().blackchpok_initial().expect("initial role response")
    }
    pub(crate) fn blackchpok_request(&self,command:u8,identity:BlackChpokPhaseBlockIdentity,payload:&[u8])->Option<Vec<u8>>{
        self.process.borrow_mut().blackchpok_request(command,identity,payload).expect("role exchange")
    }
    pub(crate) fn blackchpok_remaining(&self)->usize{self.process.borrow().blackchpok_remaining()}
    pub(crate) fn blackchpok_stop(&mut self,identity:BlackChpokPhaseBlockIdentity,payload:&[u8]){
        self.process.get_mut().blackchpok_stop(identity,payload).expect("acknowledged role stop");
    }
    pub(crate) fn blackchpok_exit(&mut self,code:i32){
        self.process.get_mut().blackchpok_exit(code).expect("role exit and diagnostics");
    }
}

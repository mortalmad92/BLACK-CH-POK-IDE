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

pub(crate) struct BlackChpokRoleChild {
    child: std::process::Child,
    requests: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    responses: std::sync::mpsc::Receiver<std::io::Result<Option<Vec<u8>>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl BlackChpokRoleChild {
    pub(crate) fn blackchpok_spawn(exe: &Path, config: &Path, hash: &str, archive: &Path, anchor: &Path,
        floor: BlackChpokPhaseArchiveFloor) -> Self {
        let extra=[OsString::from(floor.height.to_string()),blackchpok_hex(&floor.record_digest).into()];
        Self::blackchpok_spawn_mode(exe,"session",config,hash,archive,anchor,&extra)
    }
    pub(crate) fn blackchpok_spawn_mode(exe:&Path,mode:&str,config:&Path,hash:&str,archive:&Path,anchor:&Path,
        extra:&[OsString])->Self{
        use blackchpok_role_protocol::*;
        assert!(matches!(mode,"session"|"segmented-session"|"history-session"|"history-retained-session"));
        let history=mode!="session";
        let mut child = Command::new(exe).args(["review", mode])
            .arg(config).arg(hash).arg(archive).arg(anchor).args(extra)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (requests, receive) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
        let (reply, responses) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::spawn(move || {
            if reply.send(blackchpok_read_session_frame(&mut output,history)).is_err() { return; }
            while let Ok(request) = receive.recv() {
                let result = blackchpok_write_session_frame(&mut input, &request,history)
                    .and_then(|_| blackchpok_read_session_frame(&mut output,history));
                let terminal = !matches!(&result, Ok(Some(_)));
                if reply.send(result).is_err() || terminal { break; }
            }
        });
        Self { child, requests: Some(requests), responses, worker: Some(worker) }
    }
    pub(crate) fn blackchpok_receive(&self) -> Option<Vec<u8>> {
        self.responses.recv_timeout(std::time::Duration::from_secs(30))
            .expect("Role session response deadline").expect("Role pipe")
    }
    pub(crate) fn blackchpok_request(&self, command: u8,
        identity: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
        payload: &[u8]) -> Option<Vec<u8>> {
        let mut request = vec![command];
        request.extend_from_slice(&blackchpok_role_protocol::blackchpok_role_receipt(identity));
        request.extend_from_slice(payload);
        self.requests.as_ref().unwrap().send(request).unwrap();
        self.blackchpok_receive()
    }
    pub(crate) fn blackchpok_exit(&mut self, code: i32) {
        self.requests.take(); // EOF if the child is still awaiting a command.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert_eq!(status.code(), Some(code));
                break;
            }
            assert!(std::time::Instant::now() < deadline, "Role session exit deadline");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.worker.take().unwrap().join().unwrap();
    }
}
impl Drop for BlackChpokRoleChild {
    fn drop(&mut self) {
        self.requests.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Do not join a worker blocked sending to a receiver during unwind.
        self.worker.take();
    }
}


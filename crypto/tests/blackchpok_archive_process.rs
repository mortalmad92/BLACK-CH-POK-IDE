//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ARCHIVE-PROCESS-TEST; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: spawn the independent native review executable with public-only inputs.
//! BOUNDARY: ephemeral synthetic roots and keys; no live network or issuance.
//! HANDOFF: docs/blackchpok_handoff.md
#![cfg(feature = "chain-admission")]
#![forbid(unsafe_code)]

#[path = "support/blackchpok_archive_child.rs"]
mod blackchpok_archive_child;
use blackchpok_archive_child::{blackchpok_config, blackchpok_hex, blackchpok_head,
    blackchpok_success, blackchpok_failure};
use std::{ffi::OsString, path::{Path, PathBuf}, process::Output,
    sync::atomic::{AtomicUsize, Ordering}};
use aws_lc_rs::{digest::{digest, SHA384}, signature::{KeyPair, PqdsaKeyPair, ML_DSA_65_SIGNING}};
use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokLedgerLimits,
    BlackChpokOperation, BlackChpokSupplyPolicy, blackchpok_chain_admission::{
        blackchpok_review_envelope, blackchpok_review_message,
    }};
use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::{BlackChpokCommitVote, BlackChpokValidator, BlackChpokValidatorSet},
    blackchpok_consensus_phases::{BlackChpokPhaseContext, BlackChpokPhaseValue,
        BlackChpokPhaseVotes, BlackChpokVotePhase},
    blackchpok_public_archive::{BlackChpokPublicBundle, BlackChpokPublicObserver},
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokPhaseReview},
    blackchpok_storage_lease::blackchpok_phase_block_store::{
        BlackChpokPhaseArchiveFloor,
    },
};

static BLACKCHPOK_TEST_SEQ: AtomicUsize = AtomicUsize::new(0);
struct BlackChpokProcessDir(PathBuf);
impl BlackChpokProcessDir {
    fn blackchpok_new() -> Self {
        let base = std::env::temp_dir().canonicalize().unwrap();
        for _ in 0..128 {
            let n = BLACKCHPOK_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("blackchpok_archive_process_{}_{n}", std::process::id()));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Synthetic directory: {error}"),
            }
        }
        panic!("Synthetic directory exhausted")
    }
}
impl Drop for BlackChpokProcessDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn blackchpok_key() -> PqdsaKeyPair { PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap() }
fn blackchpok_public(key: &PqdsaKeyPair) -> [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] {
    key.public_key().as_ref().try_into().unwrap()
}
fn blackchpok_sign(key: &PqdsaKeyPair, message: &[u8]) -> [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] {
    let mut signature = [0; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
    assert_eq!(key.sign(message, &mut signature).unwrap(), signature.len());
    signature
}
fn blackchpok_genesis(actor: &PqdsaKeyPair, keys: &[PqdsaKeyPair]) -> BlackChpokReviewBlocks {
    let members: Vec<_> = keys.iter().enumerate().map(|(i, key)| BlackChpokValidator {
        id: [(i + 1) as u8; 32], public: blackchpok_public(key),
    }).collect();
    BlackChpokReviewBlocks::blackchpok_new([9; 32], 8,
        BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
        &[([1; 32], blackchpok_public(actor))],
        BlackChpokValidatorSet::blackchpok_new([9; 32], 1, &members).unwrap(), [7; 48]).unwrap()
}
fn blackchpok_frame(actor: &PqdsaKeyPair, nonce: u64, operation: BlackChpokOperation) -> Vec<u8> {
    let request = BlackChpokExecutionRequest { network: [9; 32], actor: [1; 32], nonce, operation };
    let signature = blackchpok_sign(actor, &blackchpok_review_message(&request).unwrap());
    blackchpok_review_envelope(&request, &signature).unwrap()
}
fn blackchpok_certificate(blocks: &BlackChpokReviewBlocks, keys: &[PqdsaKeyPair],
    phase: BlackChpokVotePhase, value: BlackChpokPhaseValue) -> Vec<u8> {
    let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap();
    let message = context.blackchpok_message(value).unwrap();
    let mut votes = BlackChpokPhaseVotes::blackchpok_new(context);
    for (i, key) in keys.iter().take(3).enumerate() {
        votes.blackchpok_submit(value, BlackChpokCommitVote {
            index: i as u16, signature: blackchpok_sign(key, &message),
        }).unwrap();
    }
    votes.blackchpok_certificate(value).unwrap()
}

fn blackchpok_child(mode: &str, config: &Path, config_hash: &str, archive: &Path, anchor: &Path,
    floor: Option<BlackChpokPhaseArchiveFloor>, extra: &[OsString]) -> Output {
    blackchpok_archive_child::blackchpok_child(Path::new(env!("CARGO_BIN_EXE_blackchpok_archive_review")),
        mode, config, config_hash, archive, anchor, floor, extra, None)
}

fn blackchpok_pipe(config: &Path, config_hash: &str, archive: &Path, anchor: &Path,
    floor: BlackChpokPhaseArchiveFloor, bytes: &[u8]) -> Output {
    blackchpok_archive_child::blackchpok_child(Path::new(env!("CARGO_BIN_EXE_blackchpok_archive_review")),
        "ingest-stdin", config, config_hash, archive, anchor, Some(floor), &[], Some(bytes))
}

#[test]
fn blackchpok_independent_archive_process_verifies_two_blocks_and_restarts() {
    let root = BlackChpokProcessDir::blackchpok_new();
    let archive = root.0.join("archive");
    let anchor = root.0.join("anchor");
    let ref_archive = root.0.join("reference_archive");
    let ref_anchor = root.0.join("reference_anchor");
    for path in [&archive, &anchor, &ref_archive, &ref_anchor] {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(path).unwrap();
    }
    let actor = blackchpok_key();
    let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
    let config = root.0.join("public_genesis.bin");
    let bytes = blackchpok_config(&actor, &keys);
    let config_hash = blackchpok_hex(digest(&SHA384, &bytes).as_ref());
    std::fs::write(&config, &bytes).unwrap();
    let mut reference = BlackChpokPublicObserver::blackchpok_initialize(&ref_archive, &ref_anchor,
        blackchpok_genesis(&actor, &keys)).unwrap();
    let mut review = BlackChpokPhaseReview::blackchpok_new(blackchpok_genesis(&actor, &keys)).unwrap();
    let initial = reference.blackchpok_identity().unwrap();
    let initial_floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
    blackchpok_failure(blackchpok_child("initialize", &config, &"00".repeat(48), &archive, &anchor, None, &[]), 3);
    let wrong_config = root.0.join("noncanonical.bin");
    let mut trailing = bytes.clone();
    trailing.push(0);
    std::fs::write(&wrong_config, &trailing).unwrap();
    blackchpok_failure(blackchpok_child("initialize", &wrong_config,
        &blackchpok_hex(digest(&SHA384, &trailing).as_ref()), &archive, &anchor, None, &[]), 3);
    blackchpok_success(blackchpok_child("initialize", &config, &config_hash, &archive, &anchor, None, &[]),
        &blackchpok_head(initial));
    let asset = BlackChpokAssetId::Issued { creator: [1; 32], nonce: 0 };
    let frames = [
        blackchpok_frame(&actor, 0, BlackChpokOperation::CreateAsset { symbol: "TEST".into(),
            decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed }),
        blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer { asset, recipient: [2; 32], amount: 30 }),
    ];
    let mut accepted = initial;
    for (index, frame) in frames.iter().enumerate() {
        let blocks = review.blackchpok_blocks();
        let proposal = blocks.blackchpok_propose(&[frame.as_slice()]).unwrap();
        let value = BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Prevote, value);
        let precommit = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Precommit, value);
        let bundle = BlackChpokPublicBundle { round: 0, proposal: &proposal, prevote: &prevote,
            precommit: &precommit }.blackchpok_encode().unwrap();
        let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
        let bad_path = root.0.join(format!("bad_{index}.bin"));
        let mut bad = bundle.clone();
        *bad.last_mut().unwrap() ^= 1;
        std::fs::write(&bad_path, bad).unwrap();
        blackchpok_failure(blackchpok_child("ingest", &config, &config_hash, &archive, &anchor,
            Some(floor), &[bad_path.into_os_string()]), 4);
        let path = root.0.join(format!("proof_{index}.bin"));
        std::fs::write(&path, &bundle).unwrap();
        accepted = reference.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal, 0, &prevote, &precommit).unwrap(), accepted.head);
        if index == 0 {
            blackchpok_success(blackchpok_child("ingest", &config, &config_hash, &archive, &anchor,
                Some(floor), &[path.clone().into_os_string()]), &blackchpok_head(accepted));
        } else {
            let mut trailing = bundle.clone();
            trailing.push(0);
            blackchpok_failure(blackchpok_pipe(&config, &config_hash, &archive, &anchor, floor, &trailing), 3);
            blackchpok_failure(blackchpok_pipe(&config, &config_hash, &archive, &anchor, floor,
                &bundle[..bundle.len() - 1]), 3);
            blackchpok_success(blackchpok_pipe(&config, &config_hash, &archive, &anchor, floor, &bundle),
                &blackchpok_head(accepted));
        }
        // Reopening with the now-current floor still rejects a replay.
        blackchpok_failure(blackchpok_child("ingest", &config, &config_hash, &archive, &anchor,
            Some(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted)),
            &[path.into_os_string()]), 4);
    }
    assert_eq!(accepted.head.height, 2);
    let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
    let selector = format!("{}:0", blackchpok_hex(&[1; 32]));
    for (account, balance) in [([1; 32], 70u128), ([2; 32], 30u128)] {
        let args = [OsString::from(&selector), OsString::from(blackchpok_hex(&account))];
        let expected = blackchpok_head(accepted) + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {balance} TEST 2 100 100 0 0\n");
        assert_eq!(reference.blackchpok_balance(asset, account).unwrap().unwrap().amount, balance);
        blackchpok_success(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
            Some(floor), &args), &expected);
        blackchpok_failure(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
            Some(initial_floor), &args), 4);
    }
    let mut wrong_floor = floor;
    wrong_floor.record_digest[0] ^= 1;
    blackchpok_failure(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
        Some(wrong_floor), &[OsString::from(&selector), OsString::from(blackchpok_hex(&[1; 32]))]), 4);
    let unknown = [OsString::from(format!("{}:99", blackchpok_hex(&[1; 32]))),
        OsString::from(blackchpok_hex(&[1; 32]))];
    blackchpok_success(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
        Some(floor), &unknown), &(blackchpok_head(accepted) + "BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n"));
}


#[path = "../src/blackchpok_review_bootstrap.rs"]
mod blackchpok_review_bootstrap;
#[path = "../src/blackchpok_validator_protocol.rs"]
mod blackchpok_validator_protocol;

struct BlackChpokValidatorChild {
    child: std::process::Child,
    requests: Option<std::sync::mpsc::Sender<Vec<u8>>>,
    responses: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    floor: Vec<u8>,
    _roots: Vec<BlackChpokProcessDir>,
}

impl BlackChpokValidatorChild {
    fn blackchpok_spawn(index: usize) -> Self {
        use std::process::{Command, Stdio};
        use blackchpok_validator_protocol::{blackchpok_read_frame, blackchpok_write_frame};
        let roots: Vec<_> = (0..6).map(|_| BlackChpokProcessDir::blackchpok_new()).collect();
        let mut child = Command::new(env!("CARGO_BIN_EXE_blackchpok_validator_review"))
            .arg(index.to_string()).args(roots.iter().map(|root| &root.0))
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (send, receive) = std::sync::mpsc::channel::<Vec<u8>>();
        let (reply, responses) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            if reply.send(blackchpok_read_frame(&mut output)).is_err() { return; }
            while let Ok(request) = receive.recv() {
                let response = blackchpok_write_frame(&mut input, &request)
                    .and_then(|_| blackchpok_read_frame(&mut output));
                let failed = response.is_err();
                if reply.send(response).is_err() || failed { break; }
            }
        });
        Self { child, requests: Some(send), responses, worker: Some(worker),
            floor: Vec::new(), _roots: roots }
    }

    fn blackchpok_receive(&self) -> Vec<u8> {
        self.responses.recv_timeout(std::time::Duration::from_secs(30))
            .expect("Validator process response deadline").expect("Validator process pipe")
    }

    fn blackchpok_request(&self, bytes: Vec<u8>) -> Vec<u8> {
        self.requests.as_ref().unwrap().send(bytes).unwrap();
        self.blackchpok_receive()
    }

    fn blackchpok_command(&self, command: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = vec![command];
        bytes.extend_from_slice(&self.floor);
        bytes.extend_from_slice(payload);
        self.blackchpok_request(bytes)
    }

    fn blackchpok_retain(&mut self, floor: Vec<u8>) {
        use blackchpok_validator_protocol::BLACKCHPOK_FLOOR_BYTES;
        assert_eq!(floor.len(), BLACKCHPOK_FLOOR_BYTES);
        if !self.floor.is_empty() {
            let previous = u64::from_be_bytes(self.floor[..8].try_into().unwrap());
            let next = u64::from_be_bytes(floor[..8].try_into().unwrap());
            assert_eq!(next, previous + 1);
        }
        self.floor = floor;
    }

    fn blackchpok_stop(&mut self) {
        use blackchpok_validator_protocol::BLACKCHPOK_STOP;
        assert_eq!(self.blackchpok_command(BLACKCHPOK_STOP, &[]), vec![BLACKCHPOK_STOP]);
        self.requests.take();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(std::time::Instant::now() < deadline, "Validator stop deadline");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.worker.take().unwrap().join().unwrap();
    }
}

impl Drop for BlackChpokValidatorChild {
    fn drop(&mut self) {
        self.requests.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

fn blackchpok_child_certificate(nodes: &[BlackChpokValidatorChild], blocks: &BlackChpokReviewBlocks,
    phase: BlackChpokVotePhase, value: BlackChpokPhaseValue) -> Vec<u8> {
    use blackchpok_validator_protocol::BLACKCHPOK_SIGN;
    let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap();
    let mut votes = BlackChpokPhaseVotes::blackchpok_new(context);
    for (index, node) in nodes.iter().enumerate() {
        let bytes = node.blackchpok_command(BLACKCHPOK_SIGN, &[]);
        assert_eq!(bytes.len(), 2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES);
        let observed = u16::from_be_bytes(bytes[..2].try_into().unwrap());
        assert_eq!(observed, index as u16);
        votes.blackchpok_submit(value, BlackChpokCommitVote {
            index: observed, signature: bytes[2..].try_into().unwrap(),
        }).unwrap();
        if index < 2 { assert!(votes.blackchpok_certificate(value).is_err()); }
    }
    votes.blackchpok_certificate(value).unwrap()
}

#[test]
fn blackchpok_independent_validator_processes_finalize_two_blocks_without_key_export() {
    use blackchpok_validator_protocol::*;
    use blackchpok_crypto::blackchpok_proposal_exchange::BlackChpokProposalFrame;
    let actor = blackchpok_key();
    let mut nodes: Vec<_> = (0..3).map(BlackChpokValidatorChild::blackchpok_spawn).collect();
    let mut public: Vec<[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]> = nodes.iter()
        .map(|node| node.blackchpok_receive().try_into().unwrap()).collect();
    // Fourth member is offline; no fourth signature is produced.
    let offline = blackchpok_key();
    public.push(blackchpok_public(&offline));
    drop(offline);
    let config = blackchpok_archive_child::blackchpok_config_public(&blackchpok_public(&actor), &public);
    let hash: [u8; 48] = digest(&SHA384, &config).as_ref().try_into().unwrap();
    let mut request = vec![BLACKCHPOK_INIT];
    request.extend_from_slice(&hash);
    request.extend_from_slice(&config);
    let mut reference = BlackChpokPhaseReview::blackchpok_new(
        blackchpok_review_bootstrap::blackchpok_genesis(&config, hash, None).unwrap()).unwrap();
    let archive = BlackChpokProcessDir::blackchpok_new();
    let anchor = BlackChpokProcessDir::blackchpok_new();
    let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&archive.0, &anchor.0,
        blackchpok_review_bootstrap::blackchpok_genesis(&config, hash, None).unwrap()).unwrap();
    for node in &mut nodes {
        let floor = node.blackchpok_request(request.clone());
        node.blackchpok_retain(floor);
    }
    let asset = BlackChpokAssetId::Issued { creator: [1; 32], nonce: 0 };
    let frames = [
        blackchpok_frame(&actor, 0, BlackChpokOperation::CreateAsset {
            symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed }),
        blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer { asset, recipient: [2; 32], amount: 30 }),
    ];
    for (height, frame) in frames.iter().enumerate() {
        let blocks = reference.blackchpok_blocks();
        let encoded = nodes[height].blackchpok_command(BLACKCHPOK_PROPOSE, frame);
        let proposal = BlackChpokProposalFrame::blackchpok_decode(&encoded).unwrap();
        let value = proposal.blackchpok_verify(blocks, 0).unwrap();
        let mut damaged = encoded.clone();
        *damaged.last_mut().unwrap() ^= 1;
        for node in &mut nodes {
            let old = node.floor.clone();
            assert_eq!(node.blackchpok_command(BLACKCHPOK_PREVOTE, &damaged), vec![BLACKCHPOK_REJECTED]);
            let floor = node.blackchpok_command(BLACKCHPOK_PREVOTE, &encoded);
            node.blackchpok_retain(floor);
            // External acknowledgment must advance before the child will sign.
            let mut stale = vec![BLACKCHPOK_SIGN];
            stale.extend_from_slice(&old);
            assert_eq!(node.blackchpok_request(stale), vec![BLACKCHPOK_REJECTED]);
        }
        let prevotes = blackchpok_child_certificate(&nodes, blocks, BlackChpokVotePhase::Prevote, value);
        for node in &mut nodes {
            let floor = node.blackchpok_command(BLACKCHPOK_PRECOMMIT, &prevotes);
            node.blackchpok_retain(floor);
        }
        let precommits = blackchpok_child_certificate(&nodes, blocks, BlackChpokVotePhase::Precommit, value);
        let bundle = BlackChpokPublicBundle { round: 0, proposal: proposal.proposal,
            prevote: &prevotes, precommit: &precommits }.blackchpok_encode().unwrap();
        let accepted = observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(reference.blackchpok_accept(proposal.proposal, 0, &prevotes, &precommits).unwrap(), accepted.head);
        let mut identity = accepted.head.height.to_be_bytes().to_vec();
        identity.extend_from_slice(&accepted.head.block);
        identity.extend_from_slice(&accepted.head.state);
        identity.extend_from_slice(&accepted.record_digest);
        for node in &mut nodes {
            let floor = node.blackchpok_command(BLACKCHPOK_ADVANCE, &bundle);
            node.blackchpok_retain(floor);
            assert_eq!(&node.floor[8..8 + identity.len()], identity.as_slice());
        }
    }
    assert_eq!(observer.blackchpok_identity().unwrap().head.height, 2);
    assert_eq!(observer.blackchpok_balance(asset, [1; 32]).unwrap().unwrap().amount, 70);
    assert_eq!(observer.blackchpok_balance(asset, [2; 32]).unwrap().unwrap().amount, 30);
    assert_eq!(reference.blackchpok_blocks().blackchpok_ledger().blackchpok_next_nonce([1; 32]), 2);
    for node in &mut nodes { node.blackchpok_stop(); }
}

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

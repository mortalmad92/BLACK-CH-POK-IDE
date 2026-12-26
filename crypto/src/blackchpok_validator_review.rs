//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-VALIDATOR-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: isolated native validator with process-local ephemeral key and durable scheduler.
//! BOUNDARY: two-block synthetic review only; no raw signing, persistent key, public
//! listener, production membership, or automatic restart after uncertain state.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

mod blackchpok_review_bootstrap;
mod blackchpok_validator_protocol;
use blackchpok_review_bootstrap::blackchpok_genesis;
use blackchpok_validator_protocol::*;
use std::{io, path::PathBuf, rc::Rc};
use aws_lc_rs::signature::{KeyPair, PqdsaKeyPair, ML_DSA_65_SIGNING};
use blackchpok_crypto::{
    BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_proposal_exchange::BlackChpokProposalFrame,
    blackchpok_public_archive::BlackChpokPublicBundle,
    blackchpok_storage_lease::{
        blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority as A,
            BlackChpokPhaseSignerAuthority as S, BlackChpokPhaseScheduler as T},
        blackchpok_phase_lock::{BlackChpokPhaseAction as L, blackchpok_phase_proposal_message},
    },
};

fn blackchpok_sign(key: &PqdsaKeyPair, message: &[u8])
    -> Result<[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()> {
    let mut signature = [0; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
    let size = key.sign(message, &mut signature).map_err(|_| ())?;
    if size != signature.len() { return Err(()); }
    Ok(signature)
}

fn blackchpok_run() -> Result<(), ()> {
    let args: Vec<_> = std::env::args_os().skip(1).take(8).collect();
    if args.len() != 7 { return Err(()); }
    let index: u16 = args[0].to_str().ok_or(())?.parse().map_err(|_| ())?;
    if index >= 3 { return Err(()); }
    let roots: Vec<_> = args[1..].iter().map(PathBuf::from).collect();
    if roots.iter().any(|path| !path.is_absolute()) { return Err(()); }
    let key = Rc::new(PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).map_err(|_| ())?);
    let public: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] = key.public_key().as_ref().try_into().map_err(|_| ())?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    blackchpok_write_frame(&mut output, &public).map_err(|_| ())?;
    let frame = blackchpok_read_frame(&mut input).map_err(|_| ())?;
    if frame.first() != Some(&BLACKCHPOK_INIT) || frame.len() <= 49 { return Err(()); }
    let hash = frame[1..49].try_into().map_err(|_| ())?;
    let blocks = blackchpok_genesis(&frame[49..], hash, Some((index, &public))).map_err(|_| ())?;
    let archive = A::blackchpok_initialize(&roots[0], &roots[1], blocks).map_err(|_| ())?;
    let vote_key = Rc::clone(&key);
    let signer = S::blackchpok_initialize(archive, index, &roots[2], &roots[3],
        move |message: &[u8]| blackchpok_sign(&vote_key, message)).map_err(|_| ())?;
    let mut scheduler = T::blackchpok_new(signer, &roots[3]).map_err(|_| ())?;
    blackchpok_write_frame(&mut output, &blackchpok_floor_bytes(scheduler.blackchpok_floor().map_err(|_| ())?))
        .map_err(|_| ())?;
    let mut proposed = false;
    // Only the trusted local supervisor can acknowledge a previously
    // returned exact floor. No key export, remote commands, or raw messages.
    loop {
        let frame = blackchpok_read_frame(&mut input).map_err(|_| ())?;
        if frame.len() < 1 + BLACKCHPOK_FLOOR_BYTES { return Err(()); }
        let floor = scheduler.blackchpok_floor().map_err(|_| ())?;
        let payload = &frame[1 + BLACKCHPOK_FLOOR_BYTES..];
        if frame[1..1 + BLACKCHPOK_FLOOR_BYTES] != blackchpok_floor_bytes(floor) {
            // Stale or mismatched external acknowledgment never signs.
            blackchpok_write_frame(&mut output, &[BLACKCHPOK_REJECTED]).map_err(|_| ())?;
            continue;
        }
        if frame[0] == BLACKCHPOK_STOP && payload.is_empty() {
            blackchpok_write_frame(&mut output, &[BLACKCHPOK_STOP]).map_err(|_| ())?;
            return Ok(());
        }
        if floor.archive.head.height >= 2 { return Err(()); }
        let response = match frame[0] {
            BLACKCHPOK_PROPOSE if !proposed => {
                let blocks = scheduler.blackchpok_blocks().map_err(|_| ())?;
                let state = scheduler.blackchpok_state().map_err(|_| ())?;
                // Only a locally validated transaction becomes a proposal.
                let proposal = blocks.blackchpok_propose(&[payload]).map_err(|_| ())?;
                let (proposer, _, message) = blackchpok_phase_proposal_message(blocks, state.round, &proposal, None)
                    .map_err(|_| ())?;
                if proposer != index || state.round != 0 { return Err(()); }
                let signature = blackchpok_sign(&key, &message)?;
                proposed = true;
                BlackChpokProposalFrame { round: state.round, valid_round: None, proposal: &proposal,
                    proof: &[], proposer_signature: &signature }.blackchpok_encode().map_err(|_| ())?
            }
            BLACKCHPOK_PREVOTE => {
                let decoded = BlackChpokProposalFrame::blackchpok_decode(payload).map_err(|_| ())?;
                let round = scheduler.blackchpok_state().map_err(|_| ())?.round;
                if decoded.blackchpok_verify(scheduler.blackchpok_blocks().map_err(|_| ())?, round).is_err() {
                    blackchpok_write_frame(&mut output, &[BLACKCHPOK_REJECTED]).map_err(|_| ())?;
                    continue;
                }
                let receipt = scheduler.blackchpok_reserve(floor, L::PrevoteBlock {
                    proposal: decoded.proposal, valid_round: decoded.valid_round,
                    proof: decoded.proof, proposer_signature: decoded.proposer_signature,
                }).map_err(|_| ())?;
                blackchpok_floor_bytes(receipt.floor)
            }
            BLACKCHPOK_PRECOMMIT => {
                let receipt = scheduler.blackchpok_reserve(floor, L::PrecommitBlock { proof: payload })
                    .map_err(|_| ())?;
                blackchpok_floor_bytes(receipt.floor)
            }
            BLACKCHPOK_SIGN if payload.is_empty() => {
                let vote = scheduler.blackchpok_sign_reserved(floor).map_err(|_| ())?;
                let mut bytes = vote.index.to_be_bytes().to_vec();
                bytes.extend_from_slice(&vote.signature);
                bytes
            }
            BLACKCHPOK_ADVANCE => {
                let bundle = BlackChpokPublicBundle::blackchpok_decode(payload).map_err(|_| ())?;
                let next_root = &roots[4 + floor.archive.head.height as usize];
                let receipt = scheduler.blackchpok_advance(floor, next_root, bundle.proposal, bundle.round,
                    bundle.prevote, bundle.precommit).map_err(|_| ())?;
                proposed = false;
                blackchpok_floor_bytes(receipt.floor)
            }
            _ => return Err(()),
        };
        blackchpok_write_frame(&mut output, &response).map_err(|_| ())?;
    }
}

fn main() -> std::process::ExitCode {
    match blackchpok_run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(()) => {
            eprintln!("BLACKCHPOK_VALIDATOR_REVIEW_ERROR_V1");
            std::process::ExitCode::from(1)
        }
    }
}

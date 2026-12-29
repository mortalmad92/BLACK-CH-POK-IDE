//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PROPOSAL-EXCHANGE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded canonical signed proposal exchange for isolated review.
//! INVARIANT: exact local round, parent, membership, proposer and prior proof.
//! BOUNDARY: verification is not permission to sign; durable scheduler still decides.
//! HANDOFF: docs/blackchpok_handoff.md

use crate::{
    BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_phases::{BlackChpokPhaseValue, BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES},
    blackchpok_consensus_rounds::BLACKCHPOK_MAX_REVIEW_ROUND,
    blackchpok_review_block::{BlackChpokReviewBlocks, BLACKCHPOK_BLOCK_MAX_BYTES},
    blackchpok_storage_lease::blackchpok_phase_lock::{
        BlackChpokPhaseLockError, blackchpok_verify_phase_proposal,
    },
};

const BLACKCHPOK_PROPOSAL_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:PROPOSAL-FRAME:v1\0";
pub const BLACKCHPOK_PROPOSAL_HEADER_BYTES: usize = BLACKCHPOK_PROPOSAL_DOMAIN.len() + 16 + 8;
pub const BLACKCHPOK_PROPOSAL_MAX_BYTES: usize = BLACKCHPOK_PROPOSAL_HEADER_BYTES
    + BLACKCHPOK_BLOCK_MAX_BYTES + BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES
    + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokProposalError {
    Framing,
    Capacity,
    Round,
    Verification(BlackChpokPhaseLockError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokProposalFrame<'a> {
    pub round: u64,
    pub valid_round: Option<u64>,
    pub proposal: &'a [u8],
    pub proof: &'a [u8],
    pub proposer_signature: &'a [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
}

fn blackchpok_proposal_lengths(header: &[u8])
    -> Result<(u64, Option<u64>, usize, usize), BlackChpokProposalError> {
    use BlackChpokProposalError as E;
    if header.len() != BLACKCHPOK_PROPOSAL_HEADER_BYTES
        || !header.starts_with(BLACKCHPOK_PROPOSAL_DOMAIN) { return Err(E::Framing); }
    let start = BLACKCHPOK_PROPOSAL_DOMAIN.len();
    let round = u64::from_be_bytes(header[start..start+8].try_into().map_err(|_| E::Framing)?);
    let prior = u64::from_be_bytes(header[start+8..start+16].try_into().map_err(|_| E::Framing)?);
    let valid_round = (prior != u64::MAX).then_some(prior);
    if round > BLACKCHPOK_MAX_REVIEW_ROUND || valid_round.is_some_and(|prior| prior >= round) {
        return Err(E::Round);
    }
    let proposal = usize::try_from(u32::from_be_bytes(header[start+16..start+20]
        .try_into().map_err(|_| E::Framing)?)).map_err(|_| E::Capacity)?;
    let proof = usize::try_from(u32::from_be_bytes(header[start+20..start+24]
        .try_into().map_err(|_| E::Framing)?)).map_err(|_| E::Capacity)?;
    if proposal == 0 || valid_round.is_some() != (proof != 0) { return Err(E::Framing); }
    if proposal > BLACKCHPOK_BLOCK_MAX_BYTES || proof > BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES {
        return Err(E::Capacity);
    }
    Ok((round, valid_round, proposal, proof))
}

/// Validate the fixed header before allocating the body. Framing is not trust.
pub fn blackchpok_proposal_frame_len(header: &[u8]) -> Result<usize, BlackChpokProposalError> {
    let (_, _, proposal, proof) = blackchpok_proposal_lengths(header)?;
    Ok(BLACKCHPOK_PROPOSAL_HEADER_BYTES + proposal + proof + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES)
}

impl<'a> BlackChpokProposalFrame<'a> {
    pub fn blackchpok_encode(&self) -> Result<Vec<u8>, BlackChpokProposalError> {
        use BlackChpokProposalError as E;
        if self.valid_round == Some(u64::MAX) { return Err(E::Round); }
        let mut bytes = BLACKCHPOK_PROPOSAL_DOMAIN.to_vec();
        bytes.extend_from_slice(&self.round.to_be_bytes());
        bytes.extend_from_slice(&self.valid_round.unwrap_or(u64::MAX).to_be_bytes());
        for part in [self.proposal, self.proof] {
            bytes.extend_from_slice(&u32::try_from(part.len()).map_err(|_| E::Capacity)?.to_be_bytes());
        }
        let total = blackchpok_proposal_frame_len(&bytes)?;
        bytes.reserve_exact(total - bytes.len());
        bytes.extend_from_slice(self.proposal);
        bytes.extend_from_slice(self.proof);
        bytes.extend_from_slice(self.proposer_signature);
        Ok(bytes)
    }

    pub fn blackchpok_decode(bytes: &'a [u8]) -> Result<Self, BlackChpokProposalError> {
        use BlackChpokProposalError as E;
        if bytes.len() > BLACKCHPOK_PROPOSAL_MAX_BYTES { return Err(E::Capacity); }
        let header = bytes.get(..BLACKCHPOK_PROPOSAL_HEADER_BYTES).ok_or(E::Framing)?;
        let (round, valid_round, proposal, proof) = blackchpok_proposal_lengths(header)?;
        let a = BLACKCHPOK_PROPOSAL_HEADER_BYTES + proposal;
        let b = a + proof;
        if bytes.len() != b + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES { return Err(E::Framing); }
        Ok(Self { round, valid_round, proposal: &bytes[BLACKCHPOK_PROPOSAL_HEADER_BYTES..a],
            proof: &bytes[a..b], proposer_signature: bytes[b..].try_into().map_err(|_| E::Framing)? })
    }

    /// Require the independently selected local round. The caller must still
    /// reserve through the durable scheduler (including lock checks).
    pub fn blackchpok_verify(&self, blocks: &BlackChpokReviewBlocks, expected_round: u64)
        -> Result<BlackChpokPhaseValue, BlackChpokProposalError> {
        use BlackChpokProposalError as E;
        if self.round != expected_round || self.round > BLACKCHPOK_MAX_REVIEW_ROUND
            || self.valid_round.is_some_and(|prior| prior >= self.round) { return Err(E::Round); }
        if self.proposal.is_empty() || self.valid_round.is_some() != !self.proof.is_empty() {
            return Err(E::Framing);
        }
        if self.proposal.len() > BLACKCHPOK_BLOCK_MAX_BYTES || self.proof.len() > BLACKCHPOK_PHASE_CERTIFICATE_MAX_BYTES {
            return Err(E::Capacity);
        }
        blackchpok_verify_phase_proposal(blocks, self.round, self.proposal, self.valid_round,
            self.proof, self.proposer_signature).map_err(E::Verification)
    }
}

/// Reassemble only an authenticated public/synthetic compact proposal
/// artifact, then use the unmodified canonical frame verifier. No cache
/// bitmap, manifest signature or peer claim substitutes for consensus checks.
pub fn blackchpok_verify_compact_proposal(assembly:crate::blackchpok_chunk_fabric::BlackChpokChunkAssembly,
    blocks:&BlackChpokReviewBlocks,expected_round:u64,now:u64)
    ->Result<BlackChpokPhaseValue,BlackChpokProposalError>{
    let bytes=assembly.blackchpok_finish(now).map_err(|_|BlackChpokProposalError::Framing)?;
    BlackChpokProposalFrame::blackchpok_decode(&bytes)?.blackchpok_verify(blocks,expected_round)
}

/// Bound the aggregate proposal reconstruction working set before creating
/// an assembly. The trusted host shares one gate across priority services.
/// This adapter accepts local verified-cache candidates only; the manifest
/// and every chunk are still rechecked. The reservation covers raw output,
/// receive scratch and a conservative second full-frame allowance; it is
/// not an OS allocator limit or a bound on canonical validator internals.
pub fn blackchpok_verify_budgeted_compact_proposal(
    gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
    manifest:crate::blackchpok_chunk_fabric::BlackChpokChunkManifest,
    expected:crate::blackchpok_chunk_fabric::BlackChpokChunkScope,
    signer:&[u8;crate::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
    chunks:&[&[u8]],blocks:&BlackChpokReviewBlocks,expected_round:u64,now:u64)
    ->Result<BlackChpokPhaseValue,BlackChpokProposalError>{
    use crate::{blackchpok_resource_gate::BlackChpokResourceLane,
        blackchpok_chunk_fabric::{BlackChpokChunkAssembly,BLACKCHPOK_CHUNK_BYTES,BLACKCHPOK_ARTIFACT_MAX},
        blackchpok_code_mesh::BlackChpokClassification};
    use BlackChpokProposalError as E;
    let bytes=manifest.bytes as usize;
    if bytes==0||bytes>BLACKCHPOK_ARTIFACT_MAX||bytes>BLACKCHPOK_PROPOSAL_MAX_BYTES
        ||chunks.len()!=manifest.chunks.len(){return Err(E::Capacity);}
    manifest.blackchpok_message().map_err(|_|E::Framing)?;
    if manifest.scope!=expected||chunks.iter().enumerate().any(|(i,chunk)|
        manifest.blackchpok_range(i).map_or(true,|range|range.len()!=chunk.len())){
        return Err(E::Framing);
    }
    let budget=bytes.checked_mul(2).and_then(|n|n.checked_add(BLACKCHPOK_CHUNK_BYTES)).ok_or(E::Capacity)?;
    let lease=gate.blackchpok_reserve(BlackChpokResourceLane::Priority,budget).map_err(|_|E::Capacity)?;
    let mut assembly=BlackChpokChunkAssembly::blackchpok_new(manifest,expected,BlackChpokClassification::Synthetic,
        now,budget,signer,signature).map_err(|_|E::Framing)?;
    for (index,chunk) in chunks.iter().enumerate(){
        lease.blackchpok_check().map_err(|_|E::Capacity)?;
        assembly.blackchpok_import_cached(index,chunk,now).map_err(|_|E::Framing)?;
    }
    let value=blackchpok_verify_compact_proposal(assembly,blocks,expected_round,now)?;
    lease.blackchpok_check().map_err(|_|E::Capacity)?;
    Ok(value)
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::{
        blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign},
        blackchpok_consensus_quorum::{BlackChpokValidator, BlackChpokValidatorSet, BlackChpokCommitVote},
        blackchpok_consensus_phases::{BlackChpokPhaseContext, BlackChpokPhaseVotes, BlackChpokVotePhase},
        blackchpok_storage_lease::blackchpok_phase_lock::blackchpok_phase_proposal_message,
    };
    use blackchpok_chain_core::BlackChpokLedgerLimits;

    #[test]
    fn blackchpok_proposal_frame_rejects_invalid_header_and_trailing_bytes() {
        use BlackChpokProposalError as E;
        let signature = [0; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
        let frame = BlackChpokProposalFrame { round: 1, valid_round: None, proposal: b"block",
            proof: &[], proposer_signature: &signature };
        let bytes = frame.blackchpok_encode().unwrap();
        assert_eq!(blackchpok_proposal_frame_len(&bytes[..BLACKCHPOK_PROPOSAL_HEADER_BYTES]), Ok(bytes.len()));
        assert_eq!(BlackChpokProposalFrame::blackchpok_decode(&bytes), Ok(frame));
        for len in 0..bytes.len() {
            assert!(BlackChpokProposalFrame::blackchpok_decode(&bytes[..len]).is_err());
        }
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(BlackChpokProposalFrame::blackchpok_decode(&trailing), Err(E::Framing));
        let mut bad = bytes.clone();
        let offset = BLACKCHPOK_PROPOSAL_DOMAIN.len() + 16;
        bad[offset..offset+4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(blackchpok_proposal_frame_len(&bad[..BLACKCHPOK_PROPOSAL_HEADER_BYTES]), Err(E::Capacity));
        bad[offset..offset+4].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(blackchpok_proposal_frame_len(&bad[..BLACKCHPOK_PROPOSAL_HEADER_BYTES]), Err(E::Framing));
        assert_eq!(BlackChpokProposalFrame { valid_round: Some(1), ..frame }.blackchpok_encode(), Err(E::Round));
        assert_eq!(BlackChpokProposalFrame { valid_round: Some(0), ..frame }.blackchpok_encode(), Err(E::Framing));
        assert_eq!(BlackChpokProposalFrame { proof: b"unexpected", ..frame }.blackchpok_encode(), Err(E::Framing));
    }

    #[test]
    fn blackchpok_proposal_frame_authenticates_proposer_and_prior_certificate() {
        use BlackChpokProposalError as E;
        let key = blackchpok_key();
        let wrong = blackchpok_key();
        let set = BlackChpokValidatorSet::blackchpok_new([9;32], 1,
            &[BlackChpokValidator { id: [1;32], public: blackchpok_public(&key) }]).unwrap();
        let blocks = BlackChpokReviewBlocks::blackchpok_new([9;32], 8,
            BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
            &[([1;32], blackchpok_public(&wrong))], set, [7;48]).unwrap();
        let proposal = blocks.blackchpok_propose(&[]).unwrap();
        let (_, value, message) = blackchpok_phase_proposal_message(&blocks, 1, &proposal, Some(0)).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(&blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let vote = BlackChpokCommitVote { index: 0, signature: blackchpok_sign(&key, &context.blackchpok_message(value).unwrap()) };
        let mut votes = BlackChpokPhaseVotes::blackchpok_new(context);
        votes.blackchpok_submit(value, vote).unwrap();
        let proof = votes.blackchpok_certificate(value).unwrap();
        let signature = blackchpok_sign(&key, &message);
        let frame = BlackChpokProposalFrame { round: 1, valid_round: Some(0), proposal: &proposal,
            proof: &proof, proposer_signature: &signature };
        let bytes = frame.blackchpok_encode().unwrap();
        let decoded = BlackChpokProposalFrame::blackchpok_decode(&bytes).unwrap();
        assert_eq!(decoded.blackchpok_verify(&blocks, 1), Ok(value));
        use crate::{blackchpok_chunk_fabric::{BlackChpokChunkManifest,BlackChpokChunkScope,
            BlackChpokChunkAssembly,BLACKCHPOK_CHUNK_BYTES},
            blackchpok_code_mesh::BlackChpokClassification};
        let scope=BlackChpokChunkScope{network:[9;48],job:[8;48],recipient:[7;48],revision:1,expires:10};
        let manifest=BlackChpokChunkManifest::blackchpok_build(scope,&bytes).unwrap();
        let manifest_sig=blackchpok_sign(&key,&manifest.blackchpok_message().unwrap());
        let mut assembly=BlackChpokChunkAssembly::blackchpok_new(manifest,scope,BlackChpokClassification::Synthetic,
            1,bytes.len()+BLACKCHPOK_CHUNK_BYTES,&blackchpok_public(&key),&manifest_sig).unwrap();
        for (index,chunk) in bytes.chunks(BLACKCHPOK_CHUNK_BYTES).enumerate(){
            assembly.blackchpok_import_cached(index,chunk,2).unwrap();
        }
        assert_eq!(blackchpok_verify_compact_proposal(assembly,&blocks,1,2),Ok(value));
        use crate::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit,BlackChpokResourceLane};
        let required=bytes.len()*2+BLACKCHPOK_CHUNK_BYTES;
        let gate=BlackChpokResourceGate::blackchpok_new(BlackChpokResourceLimit{bytes:required+64,slots:2},
            BlackChpokResourceLimit{bytes:required,slots:1}).unwrap();
        gate.blackchpok_configure_optional(true).unwrap();
        let optional=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,64).unwrap();
        let manifest=BlackChpokChunkManifest::blackchpok_build(scope,&bytes).unwrap();
        let chunks=bytes.chunks(BLACKCHPOK_CHUNK_BYTES).collect::<Vec<_>>();
        assert_eq!(blackchpok_verify_budgeted_compact_proposal(&gate,manifest.clone(),scope,
            &blackchpok_public(&key),&manifest_sig,&chunks,&blocks,1,2),Ok(value));
        assert!(optional.blackchpok_check().is_err());
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.bytes,64);
        assert_eq!(gate.blackchpok_snapshot().unwrap().priority.bytes,0);
        assert!(blackchpok_verify_budgeted_compact_proposal(&gate,manifest,scope,
            &blackchpok_public(&key),&manifest_sig,&chunks,&blocks,0,2).is_err());
        assert_eq!(decoded.blackchpok_verify(&blocks, 0), Err(E::Round));
        let wrong_signature = blackchpok_sign(&wrong, &message);
        assert_eq!(BlackChpokProposalFrame { proposer_signature: &wrong_signature, ..frame }
            .blackchpok_verify(&blocks, 1), Err(E::Verification(BlackChpokPhaseLockError::SignerRejected)));
        let mut bad = proof.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(BlackChpokProposalFrame { proof: &bad, ..frame }
            .blackchpok_verify(&blocks, 1), Err(E::Verification(_))));
        let mut wrong_block = proposal.clone();
        *wrong_block.last_mut().unwrap() ^= 1;
        assert!(BlackChpokProposalFrame { proposal: &wrong_block, ..frame }.blackchpok_verify(&blocks, 1).is_err());
        assert_eq!(blocks.blackchpok_head().height, 0);
    }
}

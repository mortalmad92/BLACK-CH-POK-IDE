//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ARCHIVE-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: shared bounded public genesis decoding for isolated native review tools.
//! HANDOFF: docs/blackchpok_handoff.md
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::{BlackChpokLedgerLimits,
    blackchpok_chain_admission::{BlackChpokApprovalPin, BlackChpokRecoveryPin, BlackChpokTreasuryPolicy, BlackChpokFeePolicy, BlackChpokFeeSchedule}};
use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
    blackchpok_consensus_quorum::{BlackChpokValidator, BlackChpokValidatorSet, BLACKCHPOK_MAX_VALIDATORS},
    blackchpok_public_archive::BlackChpokPublicError,
    blackchpok_review_block::BlackChpokReviewBlocks};

const BLACKCHPOK_BOOTSTRAP_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1\0";
const BLACKCHPOK_BOOTSTRAP_PROTECTED_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v2\0";
const BLACKCHPOK_BOOTSTRAP_RECOVERABLE_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v3\0";
const BLACKCHPOK_BOOTSTRAP_TREASURY_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v4\0";
const BLACKCHPOK_BOOTSTRAP_GOVERNED_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v5\0";
const BLACKCHPOK_BOOTSTRAP_FEE_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v6\0";
const BLACKCHPOK_BOOTSTRAP_ESCROW_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v7\0";
const BLACKCHPOK_BOOTSTRAP_SETTLEMENT_DOMAIN:&[u8]=b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v8\0";
const BLACKCHPOK_BOOTSTRAP_PINS: usize = 64;
const BLACKCHPOK_BOOTSTRAP_ENTRY: usize = 32 + BLACKCHPOK_ML_DSA_PUBLIC_BYTES;
pub(crate) const BLACKCHPOK_BOOTSTRAP_MAX: usize = BLACKCHPOK_BOOTSTRAP_DOMAIN.len() + 32 + 8 + 48 + 1 + 12 + 4
    + (BLACKCHPOK_MAX_VALIDATORS + BLACKCHPOK_BOOTSTRAP_PINS) * BLACKCHPOK_BOOTSTRAP_ENTRY
    + 8 + 120 + 2 + 48 * BLACKCHPOK_BOOTSTRAP_PINS + 160 + 32
    + 2 * BLACKCHPOK_BOOTSTRAP_PINS * BLACKCHPOK_ML_DSA_PUBLIC_BYTES;

#[derive(Debug)]
pub(crate) enum BlackChpokProcessError {
    Arguments,
    Input,
    Genesis,
    Archive,
    Output,
}

impl From<BlackChpokPublicError> for BlackChpokProcessError {
    fn from(_: BlackChpokPublicError) -> Self { Self::Archive }
}

fn blackchpok_take<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], BlackChpokProcessError> {
    let (head, tail) = rest.split_at_checked(N).ok_or(BlackChpokProcessError::Genesis)?;
    *rest = tail;
    head.try_into().map_err(|_| BlackChpokProcessError::Genesis)
}

pub(crate) fn blackchpok_genesis(bytes: &[u8], expected: [u8; 48],
    validator: Option<(u16, &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])>)
    -> Result<BlackChpokReviewBlocks, BlackChpokProcessError> {
    blackchpok_genesis_checked(bytes, expected, validator, false)
}

/// Product-named development entrypoints may only use the synthetic review scope.
pub(crate) fn blackchpok_role_genesis(bytes: &[u8], expected: [u8; 48])
    -> Result<BlackChpokReviewBlocks, BlackChpokProcessError> {
    blackchpok_genesis_checked(bytes, expected, None, true)
}

fn blackchpok_genesis_checked(bytes: &[u8], expected: [u8; 48],
    validator: Option<(u16, &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])>, synthetic: bool)
    -> Result<BlackChpokReviewBlocks, BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    if bytes.len() > BLACKCHPOK_BOOTSTRAP_MAX || digest(&SHA384, bytes).as_ref() != expected.as_slice() {
        return Err(E::Genesis);
    }
    let settlement=bytes.starts_with(BLACKCHPOK_BOOTSTRAP_SETTLEMENT_DOMAIN);
    let escrow = settlement||bytes.starts_with(BLACKCHPOK_BOOTSTRAP_ESCROW_DOMAIN);
    let fee_mode = escrow || bytes.starts_with(BLACKCHPOK_BOOTSTRAP_FEE_DOMAIN);
    let governed = fee_mode || bytes.starts_with(BLACKCHPOK_BOOTSTRAP_GOVERNED_DOMAIN);
    let treasury = governed || bytes.starts_with(BLACKCHPOK_BOOTSTRAP_TREASURY_DOMAIN);
    let recoverable = treasury || bytes.starts_with(BLACKCHPOK_BOOTSTRAP_RECOVERABLE_DOMAIN);
    let protected = recoverable || bytes.starts_with(BLACKCHPOK_BOOTSTRAP_PROTECTED_DOMAIN);
    let mut rest = bytes.strip_prefix(if settlement {BLACKCHPOK_BOOTSTRAP_SETTLEMENT_DOMAIN}else if escrow { BLACKCHPOK_BOOTSTRAP_ESCROW_DOMAIN } else if fee_mode { BLACKCHPOK_BOOTSTRAP_FEE_DOMAIN }
        else if governed { BLACKCHPOK_BOOTSTRAP_GOVERNED_DOMAIN }
        else if treasury { BLACKCHPOK_BOOTSTRAP_TREASURY_DOMAIN }
        else if recoverable { BLACKCHPOK_BOOTSTRAP_RECOVERABLE_DOMAIN }
        else if protected { BLACKCHPOK_BOOTSTRAP_PROTECTED_DOMAIN }
        else { BLACKCHPOK_BOOTSTRAP_DOMAIN }).ok_or(E::Genesis)?;
    let network = blackchpok_take::<32>(&mut rest)?;
    let epoch = u64::from_be_bytes(blackchpok_take(&mut rest)?);
    let parent = blackchpok_take::<48>(&mut rest)?;
    let [decimals] = blackchpok_take::<1>(&mut rest)?;
    let limits = BlackChpokLedgerLimits {
        assets: u32::from_be_bytes(blackchpok_take(&mut rest)?),
        balances: u32::from_be_bytes(blackchpok_take(&mut rest)?),
        actors: u32::from_be_bytes(blackchpok_take(&mut rest)?),
    };
    let members_count = u16::from_be_bytes(blackchpok_take(&mut rest)?) as usize;
    let pins_count = u16::from_be_bytes(blackchpok_take(&mut rest)?) as usize;
    let extra_keys = if recoverable { 2 } else if protected { 1 } else { 0 };
    let delay = if recoverable { u64::from_be_bytes(blackchpok_take(&mut rest)?) } else { 0 };
    let policy = if treasury { Some(BlackChpokTreasuryPolicy {
        owner: blackchpok_take(&mut rest)?,
        treasury: blackchpok_take(&mut rest)?,
        genesis_units: u128::from_be_bytes(blackchpok_take(&mut rest)?),
        lifetime_budget: u128::from_be_bytes(blackchpok_take(&mut rest)?),
        block_budget: u128::from_be_bytes(blackchpok_take(&mut rest)?),
        valid_through: u64::from_be_bytes(blackchpok_take(&mut rest)?),
    }) } else { None };
    let mut allocations = Vec::new();
    if treasury {
        let count = u16::from_be_bytes(blackchpok_take(&mut rest)?) as usize;
        if count > BLACKCHPOK_BOOTSTRAP_PINS || count > pins_count { return Err(E::Genesis); }
        allocations.reserve(count);
        let mut previous = None;
        for _ in 0..count {
            let actor: [u8;32] = blackchpok_take(&mut rest)?;
            let units = u128::from_be_bytes(blackchpok_take(&mut rest)?);
            if actor == [0;32] || units == 0 || previous.is_some_and(|old| old >= actor) {
                return Err(E::Genesis);
            }
            allocations.push((actor, units));
            previous = Some(actor);
        }
    }
    let fees = if fee_mode {
        let schedule = BlackChpokFeeSchedule {
            fee:u128::from_be_bytes(blackchpok_take(&mut rest)?),
            reward_each:u128::from_be_bytes(blackchpok_take(&mut rest)?),
        };
        let mut rewards = [[0;32];4];
        for reward in &mut rewards { *reward = blackchpok_take(&mut rest)?; }
        Some(BlackChpokFeePolicy { schedule,rewards })
    } else { None };
    let auditor=if settlement{Some(blackchpok_take::<32>(&mut rest)?)}else{None};
    if members_count == 0 || members_count > BLACKCHPOK_MAX_VALIDATORS
        || pins_count == 0 || pins_count > BLACKCHPOK_BOOTSTRAP_PINS
        || rest.len() != (members_count + pins_count) * BLACKCHPOK_BOOTSTRAP_ENTRY
            + extra_keys * pins_count * BLACKCHPOK_ML_DSA_PUBLIC_BYTES {
        return Err(E::Genesis);
    }
    let mut members = Vec::with_capacity(members_count);
    let mut previous = None;
    for _ in 0..members_count {
        let id = blackchpok_take::<32>(&mut rest)?;
        if previous.is_some_and(|old| old >= id) { return Err(E::Genesis); }
        previous = Some(id);
        members.push(BlackChpokValidator { id, public: blackchpok_take(&mut rest)? });
    }
    let mut pins = Vec::with_capacity(pins_count);
    let mut protected_pins = Vec::with_capacity(pins_count);
    let mut recovery_pins = Vec::with_capacity(if recoverable { pins_count } else { 0 });
    previous = None;
    for _ in 0..pins_count {
        let id = blackchpok_take::<32>(&mut rest)?;
        if previous.is_some_and(|old| old >= id) { return Err(E::Genesis); }
        previous = Some(id);
        let primary = blackchpok_take::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(&mut rest)?;
        if protected {
            let approval = blackchpok_take::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(&mut rest)?;
            if members.iter().any(|member| member.public == primary || member.public == approval) {
                return Err(E::Genesis);
            }
            let spend = BlackChpokApprovalPin { actor: id, epoch: 1, primary, approval };
            if recoverable {
                recovery_pins.push(BlackChpokRecoveryPin { spend, offline: blackchpok_take(&mut rest)? });
            } else { protected_pins.push(spend); }
        } else { pins.push((id, primary)); }
    }
    if !rest.is_empty() { return Err(E::Genesis); }
    if (protected || synthetic || validator.is_some()) && (network != [9; 32] || members.len() != 4 || epoch != 1) {
        return Err(E::Genesis);
    }
    if let Some((index, public)) = validator {
        // Review-only synthetic network. No production key loading.
        if members.get(index as usize).is_none_or(|member| &member.public != public) {
            return Err(E::Genesis);
        }
    }
    let set = BlackChpokValidatorSet::blackchpok_new(network, epoch, &members).map_err(|_| E::Genesis)?;
    if let Some(policy) = policy {
        if let Some(auditor)=auditor {
            BlackChpokReviewBlocks::blackchpok_new_settlement_treasury(network,decimals,limits,expected,&recovery_pins,delay,policy,&allocations,set,parent,fees.ok_or(E::Genesis)?,auditor)
        } else if escrow {
            BlackChpokReviewBlocks::blackchpok_new_escrow_treasury(network,decimals,limits,expected,&recovery_pins,delay,policy,&allocations,set,parent,fees.ok_or(E::Genesis)?)
        } else if let Some(fees) = fees {
            BlackChpokReviewBlocks::blackchpok_new_fee_treasury(network,decimals,limits,expected,
                &recovery_pins,delay,policy,&allocations,set,parent,fees)
        } else if governed {
            BlackChpokReviewBlocks::blackchpok_new_governed_treasury(network, decimals, limits, expected,
                &recovery_pins, delay, policy, &allocations, set, parent)
        } else {
            BlackChpokReviewBlocks::blackchpok_new_treasury(network, decimals, limits, expected,
                &recovery_pins, delay, policy, &allocations, set, parent)
        }.map_err(|_| E::Genesis)
    } else if recoverable {
        BlackChpokReviewBlocks::blackchpok_new_recoverable(network, decimals, limits, expected,
            &recovery_pins, delay, set, parent).map_err(|_| E::Genesis)
    } else if protected {
        BlackChpokReviewBlocks::blackchpok_new_protected(network, decimals, limits, expected, &protected_pins, set, parent)
            .map_err(|_| E::Genesis)
    } else {
        BlackChpokReviewBlocks::blackchpok_new(network, decimals, limits, &pins, set, parent)
            .map_err(|_| E::Genesis)
    }
}


//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHAIN-ADMISSION; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: isolated signed-review admission, using a caller-trusted verifier.
//! INVARIANT: no ledger mutation before exact-message verification and policy checks.
//! BOUNDARY: provider and pinned identity provisioning are trusted inputs, not wire data.
//! HANDOFF: docs/blackchpok_handoff.md

use super::{
    blackchpok_chain_codec::{blackchpok_decode_review, blackchpok_encode_review,
        BlackChpokCodecError, BLACKCHPOK_REVIEW_MAX_BYTES},
    BlackChpokAccountId, BlackChpokExecutionReceipt, BlackChpokExecutionRequest,
    BlackChpokLedger, BlackChpokLedgerError, BlackChpokLedgerLimits, BlackChpokNetworkId,
    BlackChpokAssetId, BlackChpokOperation, blackchpok_native_cap,
};
use std::collections::{BTreeMap, BTreeSet};
#[path = "blackchpok_escrow.rs"]
pub mod blackchpok_escrow;
use blackchpok_escrow::{BlackChpokEscrowBook,BLACKCHPOK_ESCROW_DOMAIN,BLACKCHPOK_ESCROW_FRAME_BYTES,BLACKCHPOK_SETTLEMENT_DOMAIN,BLACKCHPOK_SETTLEMENT_FRAME_BYTES};
use super::blackchpok_adaptive_shield::{
    BlackChpokAdaptiveShield, BlackChpokShieldError, BlackChpokShieldSession,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokGuardedAdmissionError {
    Shield(BlackChpokShieldError),
    Admission(BlackChpokAdmissionError),
}

pub const BLACKCHPOK_SIGNED_REVIEW_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:ML-DSA-65:SIGNED-REVIEW:v1\0";
pub const BLACKCHPOK_ML_DSA_PUBLIC_BYTES: usize = 1952;
pub const BLACKCHPOK_ML_DSA_SIGNATURE_BYTES: usize = 3309;
pub const BLACKCHPOK_PROTECTED_REVIEW_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:DUAL-ML-DSA-65:REVIEW:v2\0";
pub const BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES: usize =
    BLACKCHPOK_PROTECTED_REVIEW_DOMAIN.len() + 48 + 8 + 2 + BLACKCHPOK_REVIEW_MAX_BYTES
    + 2 * BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

/// Fixed synthetic genesis policy; no enrollment or rotation from transactions.
#[derive(Clone, Copy)]
pub struct BlackChpokApprovalPin {
    pub actor: BlackChpokAccountId,
    pub epoch: u64,
    pub primary: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    pub approval: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
}

/// Recoverable synthetic genesis enrolls a separate offline public key.
/// No private key, OTP or cloud identity enters consensus.
pub type BlackChpokWalletKey = [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES];
#[derive(Clone, Copy)]
pub struct BlackChpokRecoveryPin {
    pub spend: BlackChpokApprovalPin,
    pub offline: BlackChpokWalletKey,
}

pub const BLACKCHPOK_RECOVERY_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:WALLET-RECOVERY:v1\0";
const BLACKCHPOK_RECOVERY_MESSAGE_BYTES: usize =
    BLACKCHPOK_RECOVERY_DOMAIN.len() + 48 + 32 + 32 + 8 + 8 + 8 + 1 + BLACKCHPOK_ML_DSA_PUBLIC_BYTES;
pub const BLACKCHPOK_RECOVERY_FRAME_MAX: usize = BLACKCHPOK_RECOVERY_MESSAGE_BYTES
    + 3 * BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
// Synthetic evaluation resource bounds, not production policy parameters.
const BLACKCHPOK_RECOVERY_MAX_ACTORS: usize = 64;
const BLACKCHPOK_RECOVERY_MAX_RESERVED: usize = 128;
const BLACKCHPOK_RECOVERY_MAX_RETIRED_PER_ACTOR: usize = 16;
const BLACKCHPOK_RECOVERY_MAX_DELAY: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRecoveryAction { ReplacePrimary, ReplaceApproval, Cancel, ReplaceOffline }

#[derive(Clone, Copy)]
pub struct BlackChpokRecoveryIntent {
    pub scope: [u8;48],
    pub network: BlackChpokNetworkId,
    pub actor: BlackChpokAccountId,
    pub epoch: u64,
    pub nonce: u64,
    pub height: u64,
    pub action: BlackChpokRecoveryAction,
    pub replacement: BlackChpokWalletKey,
}

fn blackchpok_recovery_tag(action: BlackChpokRecoveryAction) -> u8 {
    match action {
        BlackChpokRecoveryAction::ReplacePrimary => 1,
        BlackChpokRecoveryAction::ReplaceApproval => 2,
        BlackChpokRecoveryAction::Cancel => 3,
        BlackChpokRecoveryAction::ReplaceOffline => 4,
    }
}

fn blackchpok_recovery_signature_count(action: BlackChpokRecoveryAction) -> usize {
    if action == BlackChpokRecoveryAction::Cancel { 2 } else { 3 }
}

/// Exact, height-bound operation. Spend-factor replacement signatures are
/// ordered surviving spend factor, offline factor, new factor (proof of
/// possession). Offline-factor replacement uses current primary, current
/// approval, new offline factor, even if the previous offline key is lost.
/// Cancellation signatures are ordered current primary, current approval.
/// Tag 4 extends the unactivated synthetic v3 review, not a live upgrade.
pub fn blackchpok_recovery_message(intent: &BlackChpokRecoveryIntent)
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    use BlackChpokAdmissionError as E;
    if intent.scope == [0;48] || intent.network == [0;32] || intent.actor == [0;32]
        || intent.epoch == 0 || intent.height == 0 || intent.replacement == [0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] {
        return Err(E::InvalidEnvelope);
    }
    let mut bytes = Vec::with_capacity(BLACKCHPOK_RECOVERY_MESSAGE_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_RECOVERY_DOMAIN);
    bytes.extend_from_slice(&intent.scope);
    bytes.extend_from_slice(&intent.network);
    bytes.extend_from_slice(&intent.actor);
    bytes.extend_from_slice(&intent.epoch.to_be_bytes());
    bytes.extend_from_slice(&intent.nonce.to_be_bytes());
    bytes.extend_from_slice(&intent.height.to_be_bytes());
    bytes.push(blackchpok_recovery_tag(intent.action));
    bytes.extend_from_slice(&intent.replacement);
    Ok(bytes)
}

pub fn blackchpok_recovery_envelope(intent: &BlackChpokRecoveryIntent,
    signatures: &[[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]])
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    if signatures.len() != blackchpok_recovery_signature_count(intent.action) {
        return Err(BlackChpokAdmissionError::InvalidEnvelope);
    }
    let mut bytes = blackchpok_recovery_message(intent)?;
    for signature in signatures { bytes.extend_from_slice(signature); }
    Ok(bytes)
}

fn blackchpok_recovery_take<const N: usize>(rest: &mut &[u8]) -> Result<[u8;N], BlackChpokAdmissionError> {
    let (head, tail) = rest.split_at_checked(N).ok_or(BlackChpokAdmissionError::InvalidEnvelope)?;
    *rest = tail;
    head.try_into().map_err(|_| BlackChpokAdmissionError::InvalidEnvelope)
}

fn blackchpok_parse_recovery(bytes: &[u8]) -> Result<BlackChpokRecoveryIntent, BlackChpokAdmissionError> {
    use BlackChpokAdmissionError as E;
    if bytes.len() > BLACKCHPOK_RECOVERY_FRAME_MAX { return Err(E::TooLarge); }
    let mut rest = bytes.strip_prefix(BLACKCHPOK_RECOVERY_DOMAIN).ok_or(E::InvalidEnvelope)?;
    let scope = blackchpok_recovery_take(&mut rest)?;
    let network = blackchpok_recovery_take(&mut rest)?;
    let actor = blackchpok_recovery_take(&mut rest)?;
    let epoch = u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
    let nonce = u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
    let height = u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
    let action = match blackchpok_recovery_take::<1>(&mut rest)?[0] {
        1 => BlackChpokRecoveryAction::ReplacePrimary,
        2 => BlackChpokRecoveryAction::ReplaceApproval,
        3 => BlackChpokRecoveryAction::Cancel,
        4 => BlackChpokRecoveryAction::ReplaceOffline,
        _ => return Err(E::InvalidEnvelope),
    };
    let replacement = blackchpok_recovery_take(&mut rest)?;
    if rest.len() != blackchpok_recovery_signature_count(action) * BLACKCHPOK_ML_DSA_SIGNATURE_BYTES {
        return Err(E::InvalidEnvelope);
    }
    Ok(BlackChpokRecoveryIntent { scope, network, actor, epoch, nonce, height, action, replacement })
}

#[derive(Clone, Copy)]
struct BlackChpokPendingFactor {
    action: BlackChpokRecoveryAction,
    key: BlackChpokWalletKey,
    activation: u64,
}

#[derive(Clone)]
struct BlackChpokWalletRecovery {
    height: u64,
    delay: u64,
    offline: BTreeMap<BlackChpokAccountId, BlackChpokWalletKey>,
    reserved: BTreeSet<BlackChpokWalletKey>,
    pending: BTreeMap<BlackChpokAccountId, BlackChpokPendingFactor>,
    retired: BTreeMap<BlackChpokWalletKey, BlackChpokAccountId>,
}

impl BlackChpokWalletRecovery {
    fn blackchpok_visit(&self, visit: &mut impl FnMut(&[u8])) {
        visit(&self.height.to_be_bytes());
        visit(&self.delay.to_be_bytes());
        visit(&(self.offline.len() as u32).to_be_bytes());
        for (actor, key) in &self.offline { visit(actor); visit(key); }
        visit(&(self.reserved.len() as u32).to_be_bytes());
        for key in &self.reserved { visit(key); }
        visit(&(self.pending.len() as u32).to_be_bytes());
        for (actor, change) in &self.pending {
            visit(actor);
            visit(&[blackchpok_recovery_tag(change.action)]);
            visit(&change.activation.to_be_bytes());
            visit(&change.key);
        }
        visit(&(self.retired.len() as u32).to_be_bytes());
        for (key, actor) in &self.retired { visit(key); visit(actor); }
    }
}

pub const BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES: usize =
    BLACKCHPOK_SIGNED_REVIEW_DOMAIN.len() + 2 + BLACKCHPOK_REVIEW_MAX_BYTES
    + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokVerificationError {
    InvalidSignature,
    Unavailable,
    // Opaque provider failure: reject without asserting peer misconduct.
    RejectedOrUnavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokAdmissionError {
    InvalidPins,
    TooLarge,
    InvalidEnvelope,
    Codec(BlackChpokCodecError),
    UnknownActor,
    InvalidPolicyEpoch,
    RecoveryPending,
    RecoveryHeight,
    Verification(BlackChpokVerificationError),
    Ledger(BlackChpokLedgerError),
}

/// Trusted provider contract: verify pure ML-DSA-65 with empty context over
/// the EXACT message, using the raw pinned key. Implementations must reject
/// invalid keys/signatures and report backend failure. No default provider.
/// A dishonest provider can violate this contract: provider acceptance is
/// mandatory before any external service is allowed to use this API.
pub trait BlackChpokReviewVerifier {
    fn blackchpok_verify(
        &self,
        public: &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
        message: &[u8],
        signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
    ) -> Result<(), BlackChpokVerificationError>;
}

/// Prepare the exact signed-review message, never a production preimage.
pub fn blackchpok_review_message(
    request: &BlackChpokExecutionRequest,
) -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let body = blackchpok_encode_review(request).map_err(BlackChpokAdmissionError::Codec)?;
    let length = u16::try_from(body.len()).map_err(|_| BlackChpokAdmissionError::TooLarge)?;
    let mut message = Vec::with_capacity(BLACKCHPOK_SIGNED_REVIEW_DOMAIN.len() + 2 + body.len());
    message.extend_from_slice(BLACKCHPOK_SIGNED_REVIEW_DOMAIN);
    message.extend_from_slice(&length.to_be_bytes());
    message.extend_from_slice(&body);
    Ok(message)
}

/// Attach an already-produced signature. This performs no signing or verification.
pub fn blackchpok_review_envelope(
    request: &BlackChpokExecutionRequest,
    signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
) -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let mut bytes = blackchpok_review_message(request)?;
    bytes.extend_from_slice(signature);
    Ok(bytes)
}

/// Exact operation, network, actor, nonce and policy epoch are signed by both
/// independent credentials. No fee or expiration fields exist in this review codec.
pub fn blackchpok_protected_message(
    scope: [u8;48], request: &BlackChpokExecutionRequest, epoch: u64,
) -> Result<Vec<u8>, BlackChpokAdmissionError> {
    use BlackChpokAdmissionError as E;
    if scope == [0;48] { return Err(E::InvalidPins); }
    if epoch == 0 { return Err(E::InvalidPolicyEpoch); }
    let body = blackchpok_encode_review(request).map_err(E::Codec)?;
    let length = u16::try_from(body.len()).map_err(|_| E::TooLarge)?;
    let mut message = BLACKCHPOK_PROTECTED_REVIEW_DOMAIN.to_vec();
    message.extend_from_slice(&scope);
    message.extend_from_slice(&epoch.to_be_bytes());
    message.extend_from_slice(&length.to_be_bytes());
    message.extend_from_slice(&body);
    Ok(message)
}

pub fn blackchpok_protected_envelope(
    scope: [u8;48], request: &BlackChpokExecutionRequest, epoch: u64,
    primary: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
    approval: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
) -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let mut bytes = blackchpok_protected_message(scope, request, epoch)?;
    bytes.extend_from_slice(primary);
    bytes.extend_from_slice(approval);
    Ok(bytes)
}

struct BlackChpokParsedReview<'a> {
    request: BlackChpokExecutionRequest,
    message: &'a [u8],
    signature: &'a [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
}

fn blackchpok_parse_review(bytes: &[u8]) -> Result<BlackChpokParsedReview<'_>, BlackChpokAdmissionError> {
    use BlackChpokAdmissionError as E;
    if bytes.len() > BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES {
        return Err(E::TooLarge);
    }
    let rest = bytes.strip_prefix(BLACKCHPOK_SIGNED_REVIEW_DOMAIN).ok_or(E::InvalidEnvelope)?;
    let length = u16::from_be_bytes(rest.get(..2).ok_or(E::InvalidEnvelope)?
        .try_into().map_err(|_| E::InvalidEnvelope)?) as usize;
    if length == 0 || length > BLACKCHPOK_REVIEW_MAX_BYTES {
        return Err(E::InvalidEnvelope);
    }
    let message_end = BLACKCHPOK_SIGNED_REVIEW_DOMAIN.len() + 2 + length;
    if bytes.len() != message_end + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES {
        return Err(E::InvalidEnvelope);
    }
    let (message, signature) = bytes.split_at(message_end);
    let request = blackchpok_decode_review(&message[BLACKCHPOK_SIGNED_REVIEW_DOMAIN.len() + 2..])
        .map_err(E::Codec)?;
    Ok(BlackChpokParsedReview {
        request,
        message,
        signature: signature.try_into().map_err(|_| E::InvalidEnvelope)?,
    })
}

/// Review-only executor owns the ledger and externally trusted genesis pins.
/// Only explicit v3 block records can replace a spend credential after
/// independent authorization and a canonical delay. No mutable ledger
/// escape hatch, service or production constructor.
/// Explicit synthetic genesis policy, independently pinned by validators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokTreasuryPolicy {
    pub owner: BlackChpokAccountId,
    pub treasury: BlackChpokAccountId,
    pub genesis_units: u128,
    pub lifetime_budget: u128,
    pub block_budget: u128,
    pub valid_through: u64,
}

#[derive(Clone, Copy)]
struct BlackChpokTreasuryReview {
    policy: BlackChpokTreasuryPolicy,
    block_issued: u128,
}

// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-ECONOMIC-GOVERNANCE; isolated v5 only.
// All policy proposals and cancellation records are owner dual-signed and
// become effective only in the existing phase-certified block lifecycle.
pub const BLACKCHPOK_ECONOMIC_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:ECONOMIC-POLICY:v1\0";
pub const BLACKCHPOK_GOVERNED_MINT_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:GOVERNED-MINT:v1\0";
const BLACKCHPOK_ECONOMIC_MESSAGE_BYTES: usize = BLACKCHPOK_ECONOMIC_DOMAIN.len()
    + 48 + 32 + 32 + 8 * 5 + 1 + 16 * 2 + 8;
const BLACKCHPOK_ECONOMIC_FRAME_BYTES: usize = BLACKCHPOK_ECONOMIC_MESSAGE_BYTES + 2 * BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
const BLACKCHPOK_GOVERNED_MINT_PREFIX: usize = BLACKCHPOK_GOVERNED_MINT_DOMAIN.len() + 16;
const BLACKCHPOK_ECONOMIC_DELAY: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokEconomicAction { Propose, Cancel }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokEconomicIntent {
    pub scope: [u8;48],
    pub network: BlackChpokNetworkId,
    pub actor: BlackChpokAccountId,
    pub epoch: u64,
    pub nonce: u64,
    pub revision: u64,
    pub height: u64,
    pub activation: u64,
    pub action: BlackChpokEconomicAction,
    pub lifetime_budget: u128,
    pub block_budget: u128,
    pub valid_through: u64,
}

pub fn blackchpok_economic_message(intent: &BlackChpokEconomicIntent)
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    use BlackChpokAdmissionError as E;
    if intent.scope == [0;48] || intent.network == [0;32] || intent.actor == [0;32]
        || intent.epoch == 0 || intent.revision == 0 || intent.height == 0
        || intent.activation <= intent.height || intent.valid_through < intent.activation
        || intent.lifetime_budget == 0 || intent.block_budget == 0
        || intent.block_budget > intent.lifetime_budget { return Err(E::InvalidEnvelope); }
    let mut bytes = BLACKCHPOK_ECONOMIC_DOMAIN.to_vec();
    bytes.extend_from_slice(&intent.scope);
    bytes.extend_from_slice(&intent.network);
    bytes.extend_from_slice(&intent.actor);
    for value in [intent.epoch,intent.nonce,intent.revision,intent.height,intent.activation] {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes.push(match intent.action { BlackChpokEconomicAction::Propose => 1, BlackChpokEconomicAction::Cancel => 2 });
    bytes.extend_from_slice(&intent.lifetime_budget.to_be_bytes());
    bytes.extend_from_slice(&intent.block_budget.to_be_bytes());
    bytes.extend_from_slice(&intent.valid_through.to_be_bytes());
    Ok(bytes)
}

pub fn blackchpok_economic_envelope(intent: &BlackChpokEconomicIntent,
    primary: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], approval: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let mut bytes = blackchpok_economic_message(intent)?;
    bytes.extend_from_slice(primary);
    bytes.extend_from_slice(approval);
    Ok(bytes)
}

fn blackchpok_parse_economic(bytes: &[u8]) -> Result<BlackChpokEconomicIntent, BlackChpokAdmissionError> {
    use BlackChpokAdmissionError as E;
    if bytes.len() != BLACKCHPOK_ECONOMIC_FRAME_BYTES { return Err(E::InvalidEnvelope); }
    let mut rest = bytes.strip_prefix(BLACKCHPOK_ECONOMIC_DOMAIN).ok_or(E::InvalidEnvelope)?;
    let intent = BlackChpokEconomicIntent {
        scope: blackchpok_recovery_take(&mut rest)?,
        network: blackchpok_recovery_take(&mut rest)?,
        actor: blackchpok_recovery_take(&mut rest)?,
        epoch: u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        nonce: u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        revision: u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        height: u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        activation: u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        action: match blackchpok_recovery_take::<1>(&mut rest)?[0] {
            1 => BlackChpokEconomicAction::Propose, 2 => BlackChpokEconomicAction::Cancel,
            _ => return Err(E::InvalidEnvelope),
        },
        lifetime_budget: u128::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        block_budget: u128::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
        valid_through: u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
    };
    if rest.len() != 2 * BLACKCHPOK_ML_DSA_SIGNATURE_BYTES
        || blackchpok_economic_message(&intent)?.as_slice() != &bytes[..BLACKCHPOK_ECONOMIC_MESSAGE_BYTES] {
        return Err(E::InvalidEnvelope);
    }
    Ok(intent)
}

/// Policy revision and expiry are covered by BOTH independent signatures,
/// not appended as unsigned metadata to the historical protected envelope.
pub fn blackchpok_governed_mint_message(scope: [u8;48], request: &BlackChpokExecutionRequest,
    epoch: u64, revision: u64, expires: u64) -> Result<Vec<u8>, BlackChpokAdmissionError> {
    use BlackChpokAdmissionError as E;
    if revision == 0 || expires == 0 || !matches!(&request.operation,
        BlackChpokOperation::Mint { asset: BlackChpokAssetId::Native, .. }) { return Err(E::InvalidEnvelope); }
    let mut bytes = BLACKCHPOK_GOVERNED_MINT_DOMAIN.to_vec();
    bytes.extend_from_slice(&revision.to_be_bytes());
    bytes.extend_from_slice(&expires.to_be_bytes());
    bytes.extend_from_slice(&blackchpok_protected_message(scope, request, epoch)?);
    Ok(bytes)
}

pub fn blackchpok_governed_mint_envelope(scope: [u8;48], request: &BlackChpokExecutionRequest,
    epoch: u64, revision: u64, expires: u64,
    primary: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], approval: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let mut bytes = blackchpok_governed_mint_message(scope, request, epoch, revision, expires)?;
    bytes.extend_from_slice(primary);
    bytes.extend_from_slice(approval);
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokEconomicPending {
    pub activation: u64,
    pub lifetime_budget: u128,
    pub block_budget: u128,
    pub valid_through: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokEconomicReview {
    pub revision: u64,
    pub policy: BlackChpokTreasuryPolicy,
    pub pending: Option<BlackChpokEconomicPending>,
    pub block_issued: u128,
}

#[derive(Clone, Copy)]
struct BlackChpokGovernanceReview {
    revision: u64,
    pending: Option<BlackChpokEconomicPending>,
}

// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-FEE-REWARD-REVIEW; explicit v6 only.
pub const BLACKCHPOK_FEE_POLICY_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:FEE-POLICY:v1\0";
pub const BLACKCHPOK_FEE_TRANSFER_DOMAIN: &[u8] = b"BLACKCHPOK:CHAIN:FEE-TRANSFER:v1\0";
const BLACKCHPOK_FEE_POLICY_PREFIX: usize = BLACKCHPOK_FEE_POLICY_DOMAIN.len() + 32;
const BLACKCHPOK_FEE_TRANSFER_PREFIX: usize = BLACKCHPOK_FEE_TRANSFER_DOMAIN.len() + 32;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokFeeSchedule {
    pub fee: u128,
    pub reward_each: u128,
}
impl BlackChpokFeeSchedule {
    fn blackchpok_valid(&self, cap: u128) -> bool {
        self.fee <= cap && self.reward_each.checked_mul(4).is_some_and(|reward| reward <= self.fee)
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokFeePolicy {
    pub schedule: BlackChpokFeeSchedule,
    pub rewards: [BlackChpokAccountId;4],
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokFeeReview {
    pub policy: BlackChpokFeePolicy,
    pub pending: Option<BlackChpokFeeSchedule>,
    pub block_fees: u128,
    pub block_rewards: u128,
}

pub fn blackchpok_fee_policy_message(intent: &BlackChpokEconomicIntent, schedule: BlackChpokFeeSchedule)
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let mut bytes = BLACKCHPOK_FEE_POLICY_DOMAIN.to_vec();
    bytes.extend_from_slice(&schedule.fee.to_be_bytes());
    bytes.extend_from_slice(&schedule.reward_each.to_be_bytes());
    bytes.extend_from_slice(&blackchpok_economic_message(intent)?);
    Ok(bytes)
}
pub fn blackchpok_fee_policy_envelope(intent: &BlackChpokEconomicIntent, schedule: BlackChpokFeeSchedule,
    primary: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], approval: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let mut bytes = blackchpok_fee_policy_message(intent,schedule)?;
    bytes.extend_from_slice(primary);
    bytes.extend_from_slice(approval);
    Ok(bytes)
}

pub fn blackchpok_fee_transfer_message(scope: [u8;48], request: &BlackChpokExecutionRequest,
    epoch: u64, revision: u64, expires: u64, fee: u128) -> Result<Vec<u8>, BlackChpokAdmissionError> {
    if revision == 0 || expires == 0 || !matches!(&request.operation,
        BlackChpokOperation::Transfer { asset: BlackChpokAssetId::Native, .. }) {
        return Err(BlackChpokAdmissionError::InvalidEnvelope);
    }
    let mut bytes = BLACKCHPOK_FEE_TRANSFER_DOMAIN.to_vec();
    bytes.extend_from_slice(&revision.to_be_bytes());
    bytes.extend_from_slice(&expires.to_be_bytes());
    bytes.extend_from_slice(&fee.to_be_bytes());
    bytes.extend_from_slice(&blackchpok_protected_message(scope,request,epoch)?);
    Ok(bytes)
}
pub fn blackchpok_fee_transfer_envelope(scope: [u8;48], request: &BlackChpokExecutionRequest,
    epoch: u64, revision: u64, expires: u64, fee: u128,
    primary: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], approval: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
    -> Result<Vec<u8>, BlackChpokAdmissionError> {
    let mut bytes = blackchpok_fee_transfer_message(scope,request,epoch,revision,expires,fee)?;
    bytes.extend_from_slice(primary);
    bytes.extend_from_slice(approval);
    Ok(bytes)
}

pub struct BlackChpokReviewAdmission<V: BlackChpokReviewVerifier> {
    ledger: BlackChpokLedger,
    network: BlackChpokNetworkId,
    pins: BTreeMap<BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]>,
    verifier: V,
    // None is exclusively the historical single-signature synthetic review mode.
    approvals: Option<BTreeMap<BlackChpokAccountId, (u64, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])>>,
    protected_scope: [u8;48],
    recovery: Option<BlackChpokWalletRecovery>,
    treasury: Option<BlackChpokTreasuryReview>,
    governance: Option<BlackChpokGovernanceReview>,
    fees: Option<BlackChpokFeeReview>,
    escrow: Option<BlackChpokEscrowBook>,
}

impl<V: BlackChpokReviewVerifier> BlackChpokReviewAdmission<V> {
    /// Provision pins from trusted evaluation configuration only. Never from
    /// submitted envelopes. Reject duplicate identities and shared keys.
    pub fn blackchpok_new(
        network: BlackChpokNetworkId,
        decimals: u8,
        limits: BlackChpokLedgerLimits,
        pins: &[(BlackChpokAccountId, [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
        verifier: V,
    ) -> Result<Self, BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        if pins.is_empty() || pins.len() > limits.actors as usize {
            return Err(E::InvalidPins);
        }
        let ledger = BlackChpokLedger::blackchpok_new(network, decimals, limits).map_err(E::Ledger)?;
        let mut by_actor = BTreeMap::new();
        let mut keys = BTreeSet::new();
        for (actor, key) in pins {
            if *actor == [0;32] || key.iter().all(|&byte| byte == 0)
                || !keys.insert(key) || by_actor.insert(*actor, *key).is_some() {
                return Err(E::InvalidPins);
            }
        }
        Ok(Self { ledger, network, pins: by_actor, verifier, approvals: None, protected_scope: [0;48], recovery: None, treasury: None, governance: None, fees: None, escrow: None })
    }

    /// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PROTECTED-ADMISSION; STATE=IMPLEMENTED_UNVERIFIED
    /// Independently provisioned immutable synthetic genesis; all actors use
    /// two distinct credentials, with no downgrade or packet-driven enrollment.
    pub fn blackchpok_new_protected(
        network: BlackChpokNetworkId, decimals: u8, limits: BlackChpokLedgerLimits,
        scope: [u8;48], policies: &[BlackChpokApprovalPin], verifier: V,
    ) -> Result<Self, BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        if scope == [0;48] || policies.is_empty() || policies.len() > limits.actors as usize {
            return Err(E::InvalidPins);
        }
        let mut keys = BTreeSet::new();
        let mut approvals = BTreeMap::new();
        let mut pins = Vec::with_capacity(policies.len());
        for policy in policies {
            if policy.epoch == 0 || policy.approval.iter().all(|&b| b == 0)
                || !keys.insert(&policy.primary) || !keys.insert(&policy.approval)
                || approvals.insert(policy.actor, (policy.epoch, policy.approval)).is_some() {
                return Err(E::InvalidPins);
            }
            pins.push((policy.actor, policy.primary));
        }
        let mut admission = Self::blackchpok_new(network, decimals, limits, &pins, verifier)?;
        admission.approvals = Some(approvals);
        admission.protected_scope = scope;
        Ok(admission)
    }

    /// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-WALLET-RECOVERY; STATE=IMPLEMENTED_UNVERIFIED
    /// Explicit v3 synthetic genesis; historical v1/v2 states never gain
    /// recovery authority by receiving a packet. The caller supplies the
    /// exact independently pinned config scope and reserved validator keys.
    pub fn blackchpok_new_recoverable(
        network: BlackChpokNetworkId, decimals: u8, limits: BlackChpokLedgerLimits,
        scope: [u8;48], policies: &[BlackChpokRecoveryPin], delay: u64,
        reserved: &[BlackChpokWalletKey], verifier: V,
    ) -> Result<Self, BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        if !(2..=BLACKCHPOK_RECOVERY_MAX_DELAY).contains(&delay)
            || policies.len() > BLACKCHPOK_RECOVERY_MAX_ACTORS
            || reserved.len() > BLACKCHPOK_RECOVERY_MAX_RESERVED {
            return Err(E::InvalidPins);
        }
        let mut keys = BTreeSet::new();
        for key in reserved {
            if *key == [0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] || !keys.insert(*key) { return Err(E::InvalidPins); }
        }
        let mut offline = BTreeMap::new();
        for policy in policies {
            if policy.offline == [0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]
                || !keys.insert(policy.spend.primary) || !keys.insert(policy.spend.approval)
                || !keys.insert(policy.offline) || offline.insert(policy.spend.actor, policy.offline).is_some() {
                return Err(E::InvalidPins);
            }
        }
        let spend: Vec<_> = policies.iter().map(|policy| policy.spend).collect();
        let mut admission = Self::blackchpok_new_protected(network, decimals, limits, scope, &spend, verifier)?;
        admission.recovery = Some(BlackChpokWalletRecovery { height: 0, delay, offline,
            reserved: reserved.iter().copied().collect(), pending: BTreeMap::new(), retired: BTreeMap::new() });
        Ok(admission)
    }

    /// Separate synthetic v4 scope; no v1/v2/v3 state gains native authority
    /// via a packet, wallet signature, owner declaration or mutable balance.
    pub fn blackchpok_new_treasury(
        network: BlackChpokNetworkId, decimals: u8, limits: BlackChpokLedgerLimits,
        scope: [u8;48], policies: &[BlackChpokRecoveryPin], delay: u64,
        reserved: &[BlackChpokWalletKey], policy: BlackChpokTreasuryPolicy,
        allocations: &[(BlackChpokAccountId, u128)], verifier: V,
    ) -> Result<Self, BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        let cap = blackchpok_native_cap(decimals).map_err(E::Ledger)?;
        if network != [9;32] || reserved.len() != 4 || policy.owner == policy.treasury
            || policy.lifetime_budget == 0 || policy.lifetime_budget > cap
            || policy.genesis_units > policy.lifetime_budget || policy.block_budget == 0
            || policy.block_budget > policy.lifetime_budget || policy.valid_through < 2 {
            return Err(E::InvalidPins);
        }
        let mut state = Self::blackchpok_new_recoverable(network, decimals, limits, scope,
            policies, delay, reserved, verifier)?;
        if !state.pins.contains_key(&policy.owner) || !state.pins.contains_key(&policy.treasury)
            || allocations.len() > policies.len() || allocations.iter().any(|(actor, _)| !state.pins.contains_key(actor)) {
            return Err(E::InvalidPins);
        }
        state.ledger.blackchpok_initialize_native_review(allocations, policy.genesis_units).map_err(E::Ledger)?;
        state.treasury = Some(BlackChpokTreasuryReview { policy, block_issued: 0 });
        Ok(state)
    }

    /// Separate genesis mode, never an in-place switch on a retained v4 chain.
    pub fn blackchpok_new_governed_treasury(
        network: BlackChpokNetworkId, decimals: u8, limits: BlackChpokLedgerLimits,
        scope: [u8;48], policies: &[BlackChpokRecoveryPin], delay: u64,
        reserved: &[BlackChpokWalletKey], policy: BlackChpokTreasuryPolicy,
        allocations: &[(BlackChpokAccountId,u128)], verifier: V,
    ) -> Result<Self, BlackChpokAdmissionError> {
        let mut state = Self::blackchpok_new_treasury(network,decimals,limits,scope,policies,
            delay,reserved,policy,allocations,verifier)?;
        state.governance = Some(BlackChpokGovernanceReview { revision: 1, pending: None });
        Ok(state)
    }

    pub fn blackchpok_new_fee_treasury(
        network: BlackChpokNetworkId, decimals: u8, limits: BlackChpokLedgerLimits,
        scope: [u8;48], policies: &[BlackChpokRecoveryPin], delay: u64,
        reserved: &[BlackChpokWalletKey], policy: BlackChpokTreasuryPolicy,
        allocations: &[(BlackChpokAccountId,u128)], fees: BlackChpokFeePolicy, verifier: V,
    ) -> Result<Self, BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        let cap = blackchpok_native_cap(decimals).map_err(E::Ledger)?;
        if !fees.schedule.blackchpok_valid(cap) || fees.rewards.windows(2).any(|w| w[0] >= w[1])
            || fees.rewards.iter().any(|r| *r == policy.owner || *r == policy.treasury) {
            return Err(E::InvalidPins);
        }
        let mut state = Self::blackchpok_new_governed_treasury(network,decimals,limits,scope,policies,
            delay,reserved,policy,allocations,verifier)?;
        if fees.rewards.iter().any(|r| !state.pins.contains_key(r)) { return Err(E::InvalidPins); }
        state.fees = Some(BlackChpokFeeReview { policy: fees, pending: None, block_fees: 0, block_rewards: 0 });
        Ok(state)
    }

    pub fn blackchpok_new_escrow_treasury(network:BlackChpokNetworkId,decimals:u8,limits:BlackChpokLedgerLimits,
        scope:[u8;48],policies:&[BlackChpokRecoveryPin],delay:u64,reserved:&[BlackChpokWalletKey],policy:BlackChpokTreasuryPolicy,
        allocations:&[(BlackChpokAccountId,u128)],fees:BlackChpokFeePolicy,verifier:V)->Result<Self,BlackChpokAdmissionError>{
        let mut state=Self::blackchpok_new_fee_treasury(network,decimals,limits,scope,policies,delay,reserved,policy,allocations,fees,verifier)?;
        state.escrow=Some(BlackChpokEscrowBook::default());Ok(state)
    }
    pub fn blackchpok_new_settlement_treasury(network:BlackChpokNetworkId,decimals:u8,limits:BlackChpokLedgerLimits,
        scope:[u8;48],policies:&[BlackChpokRecoveryPin],delay:u64,reserved:&[BlackChpokWalletKey],policy:BlackChpokTreasuryPolicy,
        allocations:&[(BlackChpokAccountId,u128)],fees:BlackChpokFeePolicy,auditor:BlackChpokAccountId,verifier:V)->Result<Self,BlackChpokAdmissionError>{
        let mut state=Self::blackchpok_new_escrow_treasury(network,decimals,limits,scope,policies,delay,reserved,policy,allocations,fees,verifier)?;
        if auditor==policy.owner||auditor==policy.treasury||fees.rewards.contains(&auditor)||!state.pins.contains_key(&auditor){
            return Err(BlackChpokAdmissionError::InvalidPins);
        }
        state.escrow.as_mut().ok_or(BlackChpokAdmissionError::InvalidPins)?.auditor=Some(auditor);Ok(state)
    }
    pub fn blackchpok_fee_review(&self) -> Option<BlackChpokFeeReview> { self.fees }

    pub fn blackchpok_economic_review(&self) -> Option<BlackChpokEconomicReview> {
        let governance = self.governance?;
        let treasury = self.treasury?;
        Some(BlackChpokEconomicReview { revision: governance.revision, policy: treasury.policy,
            pending: governance.pending, block_issued: treasury.block_issued })
    }

    pub fn blackchpok_is_recoverable(&self) -> bool { self.recovery.is_some() }

    pub fn blackchpok_max_frame(&self) -> usize {
        if self.fees.is_some() { BLACKCHPOK_RECOVERY_FRAME_MAX.max(if self.escrow.as_ref().is_some_and(|b|b.auditor.is_some()){BLACKCHPOK_SETTLEMENT_FRAME_BYTES}else if self.escrow.is_some(){BLACKCHPOK_ESCROW_FRAME_BYTES}else{0}).max(BLACKCHPOK_FEE_POLICY_PREFIX + BLACKCHPOK_ECONOMIC_FRAME_BYTES)
            .max(BLACKCHPOK_FEE_TRANSFER_PREFIX + BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES) }
        else if self.governance.is_some() { BLACKCHPOK_RECOVERY_FRAME_MAX.max(BLACKCHPOK_ECONOMIC_FRAME_BYTES)
            .max(BLACKCHPOK_GOVERNED_MINT_PREFIX + BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES) }
        else if self.recovery.is_some() { BLACKCHPOK_RECOVERY_FRAME_MAX.max(BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES) }
        else if self.approvals.is_some() { BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES }
        else { BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES }
    }

    /// Only the isolated block executor supplies the next canonical height.
    /// Stage activations before transactions, including in empty blocks.
    /// All fallible invariant checks precede mutation; the whole staged block
    /// is discarded unless its certificates and resulting state are accepted.
    pub fn blackchpok_begin_block(&mut self, height: u64) -> Result<(), BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        let Some(recovery) = self.recovery.as_mut() else { return Ok(()); };
        if recovery.height.checked_add(1) != Some(height) { return Err(E::RecoveryHeight); }
        // Preflight policy activation before any wallet or ledger mutation.
        let mut economic_due = None;
        if let Some(governance) = self.governance {
            let treasury = self.treasury.ok_or(E::InvalidPins)?;
            if let Some(pending) = governance.pending {
                if pending.activation < height { return Err(E::RecoveryHeight); }
                if pending.activation == height {
                    let revision = governance.revision.checked_add(1).ok_or(E::InvalidPolicyEpoch)?;
                    let issued = self.ledger.blackchpok_asset(BlackChpokAssetId::Native)
                        .ok_or(E::Ledger(BlackChpokLedgerError::Invariant))?.lifetime_issued;
                    if issued > pending.lifetime_budget || pending.valid_through < height {
                        return Err(E::Ledger(BlackChpokLedgerError::Invariant));
                    }
                    if self.fees.is_some_and(|fees| fees.pending.is_none()) { return Err(E::InvalidPins); }
                    economic_due = Some((revision, BlackChpokTreasuryPolicy {
                        lifetime_budget: pending.lifetime_budget, block_budget: pending.block_budget,
                        valid_through: pending.valid_through, ..treasury.policy
                    }));
                }
            }
        }
        let approvals = self.approvals.as_mut().ok_or(E::InvalidPins)?;
        let mut due = Vec::new();
        for (&actor, change) in &recovery.pending {
            if change.activation < height { return Err(E::RecoveryHeight); }
            if change.activation != height { continue; }
            let primary = self.pins.get(&actor).ok_or(E::InvalidPins)?;
            let (epoch, approval) = approvals.get(&actor).ok_or(E::InvalidPins)?;
            let next = epoch.checked_add(1).ok_or(E::InvalidPolicyEpoch)?;
            let offline = recovery.offline.get(&actor).ok_or(E::InvalidPins)?;
            let (new_primary, new_approval, new_offline, retired) = match change.action {
                BlackChpokRecoveryAction::ReplacePrimary => (change.key, *approval, *offline, *primary),
                BlackChpokRecoveryAction::ReplaceApproval => (*primary, change.key, *offline, *approval),
                BlackChpokRecoveryAction::ReplaceOffline => (*primary, *approval, change.key, *offline),
                BlackChpokRecoveryAction::Cancel => return Err(E::InvalidEnvelope),
            };
            if recovery.retired.contains_key(&retired) { return Err(E::InvalidPins); }
            due.push((actor, next, new_primary, new_approval, new_offline, retired));
        }
        for (actor, epoch, primary, approval, offline, retired) in due {
            self.pins.insert(actor, primary);
            approvals.insert(actor, (epoch, approval));
            recovery.offline.insert(actor, offline);
            recovery.retired.insert(retired, actor);
            recovery.pending.remove(&actor);
        }
        recovery.height = height;
        if let Some(treasury) = self.treasury.as_mut() {
            treasury.block_issued = 0;
            if let (Some((revision, policy)), Some(governance)) = (economic_due, self.governance.as_mut()) {
                treasury.policy = policy;
                governance.revision = revision;
                governance.pending = None;
                if let Some(fees) = self.fees.as_mut() {
                    if let Some(schedule) = fees.pending.take() { fees.policy.schedule = schedule; }
                }
            }
        }
        if let Some(fees) = self.fees.as_mut() {
            fees.block_fees = 0;
            fees.block_rewards = 0;
        }
        Ok(())
    }

    /// Review-only height-aware block record execution. A recoverable state
    /// cannot be fed into the historical flat submission or WAL interfaces.
    pub fn blackchpok_submit_block_frame(&mut self, bytes: &[u8]) -> Result<(), BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        if let Some(recovery) = &self.recovery {
            if recovery.height == 0 { return Err(BlackChpokAdmissionError::RecoveryHeight); }
            if bytes.starts_with(BLACKCHPOK_SETTLEMENT_DOMAIN) { return self.blackchpok_apply_settlement(bytes); }
            if bytes.starts_with(BLACKCHPOK_ESCROW_DOMAIN) { return self.blackchpok_apply_escrow(bytes); }
            if bytes.starts_with(BLACKCHPOK_RECOVERY_DOMAIN) {
                return self.blackchpok_apply_recovery(bytes);
            }
            if bytes.starts_with(BLACKCHPOK_ECONOMIC_DOMAIN) {
                if self.fees.is_some() { return Err(E::InvalidEnvelope); }
                return self.blackchpok_apply_economic(bytes,0,None);
            }
            if let Some(rest) = bytes.strip_prefix(BLACKCHPOK_FEE_POLICY_DOMAIN) {
                if self.fees.is_none() { return Err(E::InvalidEnvelope); }
                let mut rest = rest;
                let schedule = BlackChpokFeeSchedule {
                    fee:u128::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
                    reward_each:u128::from_be_bytes(blackchpok_recovery_take(&mut rest)?),
                };
                return self.blackchpok_apply_economic(bytes,BLACKCHPOK_FEE_POLICY_PREFIX,Some(schedule));
            }
            if let Some(rest) = bytes.strip_prefix(BLACKCHPOK_FEE_TRANSFER_DOMAIN) {
                let governance = self.governance.ok_or(E::InvalidEnvelope)?;
                let fees = self.fees.ok_or(E::InvalidEnvelope)?;
                let treasury = self.treasury.ok_or(E::InvalidPins)?;
                let mut rest = rest;
                let revision = u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
                let expires = u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
                let fee = u128::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
                if revision != governance.revision || expires < recovery.height || fee != fees.policy.schedule.fee {
                    return Err(E::InvalidEnvelope);
                }
                let request = self.blackchpok_verified_protected_request(bytes,BLACKCHPOK_FEE_TRANSFER_PREFIX)?;
                let BlackChpokOperation::Transfer { asset:BlackChpokAssetId::Native,recipient,.. } = &request.operation
                    else { return Err(E::InvalidEnvelope); };
                if !self.pins.contains_key(recipient) { return Err(E::UnknownActor); }
                let next_fees = fees.block_fees.checked_add(fee).ok_or(E::Ledger(BlackChpokLedgerError::Overflow))?;
                let reward = fees.policy.schedule.reward_each.checked_mul(4).ok_or(E::Ledger(BlackChpokLedgerError::Overflow))?;
                let next_rewards = fees.block_rewards.checked_add(reward).ok_or(E::Ledger(BlackChpokLedgerError::Overflow))?;
                let live = self.fees.as_mut().ok_or(E::InvalidPins)?;
                self.ledger.blackchpok_apply_fee_review(&request,fee,treasury.policy.treasury,
                    fees.policy.schedule.reward_each,&fees.policy.rewards).map_err(E::Ledger)?;
                live.block_fees = next_fees;
                live.block_rewards = next_rewards;
                return Ok(());
            }
            if let Some(rest) = bytes.strip_prefix(BLACKCHPOK_GOVERNED_MINT_DOMAIN) {
                let governance = self.governance.ok_or(E::InvalidEnvelope)?;
                let treasury = self.treasury.ok_or(E::InvalidPins)?;
                let mut rest = rest;
                let revision = u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
                let expires = u64::from_be_bytes(blackchpok_recovery_take(&mut rest)?);
                if revision != governance.revision { return Err(E::InvalidPolicyEpoch); }
                if expires < recovery.height || expires > treasury.policy.valid_through {
                    return Err(E::InvalidEnvelope);
                }
                let request = self.blackchpok_verified_protected_request(bytes, BLACKCHPOK_GOVERNED_MINT_PREFIX)?;
                if !matches!(&request.operation, BlackChpokOperation::Mint { asset: BlackChpokAssetId::Native, .. }) {
                    return Err(E::InvalidEnvelope);
                }
                return self.blackchpok_apply_treasury_review(&request);
            }
            let request = self.blackchpok_verified_request(bytes)?;
            if self.governance.is_some() && matches!(&request.operation,
                BlackChpokOperation::Mint { asset: BlackChpokAssetId::Native, .. }) {
                return Err(E::InvalidEnvelope);
            }
            if self.fees.is_some() && matches!(&request.operation,
                BlackChpokOperation::Transfer { asset: BlackChpokAssetId::Native, .. }) {
                return Err(E::InvalidEnvelope);
            }
            if self.treasury.is_some() { return self.blackchpok_apply_treasury_review(&request); }
            return self.ledger.blackchpok_apply(&request).map(|_| ()).map_err(BlackChpokAdmissionError::Ledger);
        }
        self.blackchpok_submit(bytes).map(|_| ())
    }

    fn blackchpok_apply_economic(&mut self, bytes: &[u8], prefix: usize, schedule: Option<BlackChpokFeeSchedule>)
        -> Result<(), BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        use BlackChpokLedgerError as L;
        let intent = blackchpok_parse_economic(bytes.get(prefix..).ok_or(E::InvalidEnvelope)?)?;
        if self.fees.is_some() != schedule.is_some() { return Err(E::InvalidEnvelope); }
        if let Some(schedule) = schedule {
            let cap = self.ledger.blackchpok_asset(BlackChpokAssetId::Native).ok_or(E::InvalidPins)?.maximum_issuance;
            if !schedule.blackchpok_valid(cap) { return Err(E::InvalidEnvelope); }
        }
        let treasury = self.treasury.ok_or(E::InvalidEnvelope)?;
        let governance = self.governance.as_mut().ok_or(E::InvalidEnvelope)?;
        let recovery = self.recovery.as_ref().ok_or(E::InvalidPins)?;
        if intent.scope != self.protected_scope || intent.network != self.network
            || intent.actor != treasury.policy.owner { return Err(E::InvalidEnvelope); }
        if intent.height != recovery.height || intent.height < 2 { return Err(E::RecoveryHeight); }
        if intent.revision != governance.revision { return Err(E::InvalidPolicyEpoch); }
        if recovery.pending.contains_key(&intent.actor) { return Err(E::RecoveryPending); }
        let primary = self.pins.get(&intent.actor).ok_or(E::UnknownActor)?;
        let (epoch, approval) = self.approvals.as_ref().ok_or(E::InvalidPins)?
            .get(&intent.actor).ok_or(E::UnknownActor)?;
        if intent.epoch != *epoch { return Err(E::InvalidPolicyEpoch); }
        if intent.nonce != self.ledger.blackchpok_next_nonce(intent.actor) {
            return Err(E::Ledger(L::InvalidNonce));
        }
        let next_nonce = intent.nonce.checked_add(1).ok_or(E::Ledger(L::Overflow))?;
        if !self.ledger.nonces.contains_key(&intent.actor) && self.ledger.nonces.len() >= self.ledger.limits.actors as usize {
            return Err(E::Ledger(L::Capacity));
        }
        let pending = BlackChpokEconomicPending { activation: intent.activation,
            lifetime_budget: intent.lifetime_budget, block_budget: intent.block_budget,
            valid_through: intent.valid_through };
        let next = match intent.action {
            BlackChpokEconomicAction::Propose => {
                if governance.pending.is_some() || intent.height.checked_add(BLACKCHPOK_ECONOMIC_DELAY) != Some(intent.activation) {
                    return Err(E::InvalidEnvelope);
                }
                governance.revision.checked_add(1).ok_or(E::InvalidPolicyEpoch)?;
                let native = self.ledger.blackchpok_asset(BlackChpokAssetId::Native).ok_or(E::Ledger(L::Invariant))?;
                if pending.lifetime_budget < native.lifetime_issued || pending.lifetime_budget > native.maximum_issuance {
                    return Err(E::Ledger(L::SupplyCap));
                }
                Some(pending)
            }
            BlackChpokEconomicAction::Cancel => {
                if governance.pending != Some(pending)
                    || self.fees.and_then(|f| f.pending) != schedule { return Err(E::InvalidEnvelope); }
                None
            }
        };
        let (message, signatures) = bytes.split_at(prefix + BLACKCHPOK_ECONOMIC_MESSAGE_BYTES);
        let (first, second) = signatures.split_at(BLACKCHPOK_ML_DSA_SIGNATURE_BYTES);
        self.verifier.blackchpok_verify(primary, message, first.try_into().map_err(|_| E::InvalidEnvelope)?)
            .map_err(E::Verification)?;
        self.verifier.blackchpok_verify(approval, message, second.try_into().map_err(|_| E::InvalidEnvelope)?)
            .map_err(E::Verification)?;
        governance.pending = next;
        if let Some(fees) = self.fees.as_mut() {
            fees.pending = if next.is_some() { schedule } else { None };
        }
        self.ledger.nonces.insert(intent.actor, next_nonce);
        Ok(())
    }

    fn blackchpok_apply_treasury_review(&mut self, request: &BlackChpokExecutionRequest)
        -> Result<(), BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        use BlackChpokLedgerError as L;
        use BlackChpokOperation as O;
        let state = self.treasury.as_mut().ok_or(E::InvalidPins)?;
        let height = self.recovery.as_ref().ok_or(E::InvalidPins)?.height;
        // BLACKCHPOK_AI: BOUNDARY=TREASURY-POLICY; exact genesis scope binds
        // the fixed policy, wallet epoch and nonce bind both spend signatures.
        // Height one must finalize before minting; policy is not amendable.
        match &request.operation {
            O::Mint { asset: BlackChpokAssetId::Native, recipient, amount } => {
                if request.actor != state.policy.owner || height < 2 || height > state.policy.valid_through
                    || !self.pins.contains_key(recipient) { return Err(E::Ledger(L::MintForbidden)); }
                let issued = self.ledger.blackchpok_asset(BlackChpokAssetId::Native).ok_or(E::Ledger(L::Invariant))?.lifetime_issued;
                let next = issued.checked_add(*amount).ok_or(E::Ledger(L::Overflow))?;
                let block = state.block_issued.checked_add(*amount).ok_or(E::Ledger(L::Overflow))?;
                // A scheduled reduction cannot become impossible because
                // issuance between proposal finalization and activation
                // consumes its future headroom. Ordinary grants/burns continue.
                let ceiling = self.governance.and_then(|g| g.pending)
                    .map_or(state.policy.lifetime_budget, |p| p.lifetime_budget.min(state.policy.lifetime_budget));
                if next > ceiling || block > state.policy.block_budget {
                    return Err(E::Ledger(L::SupplyCap));
                }
                self.ledger.blackchpok_apply_native_review(request).map_err(E::Ledger)?;
                state.block_issued = block;
            }
            O::Burn { asset: BlackChpokAssetId::Native, .. } => {
                self.ledger.blackchpok_apply_native_review(request).map_err(E::Ledger)?;
            }
            O::Transfer { asset: BlackChpokAssetId::Native, recipient, .. } => {
                if !self.pins.contains_key(recipient) { return Err(E::UnknownActor); }
                self.ledger.blackchpok_apply_native_review(request).map_err(E::Ledger)?;
            }
            _ => { self.ledger.blackchpok_apply(request).map_err(E::Ledger)?; }
        }
        Ok(())
    }

    fn blackchpok_apply_recovery(&mut self, bytes: &[u8]) -> Result<(), BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        use BlackChpokRecoveryAction as A;
        let intent = blackchpok_parse_recovery(bytes)?;
        let recovery = self.recovery.as_mut().ok_or(E::InvalidEnvelope)?;
        if intent.scope != self.protected_scope || intent.network != self.network {
            return Err(E::InvalidEnvelope);
        }
        if intent.height != recovery.height { return Err(E::RecoveryHeight); }
        let primary = self.pins.get(&intent.actor).ok_or(E::UnknownActor)?;
        let approvals = self.approvals.as_ref().ok_or(E::InvalidPins)?;
        let (epoch, approval) = approvals.get(&intent.actor).ok_or(E::UnknownActor)?;
        let offline = recovery.offline.get(&intent.actor).ok_or(E::UnknownActor)?;
        if intent.epoch != *epoch { return Err(E::InvalidPolicyEpoch); }
        if intent.nonce != self.ledger.blackchpok_next_nonce(intent.actor) {
            return Err(E::Ledger(BlackChpokLedgerError::InvalidNonce));
        }
        let next_nonce = intent.nonce.checked_add(1).ok_or(E::Ledger(BlackChpokLedgerError::Overflow))?;
        if !self.ledger.nonces.contains_key(&intent.actor)
            && self.ledger.nonces.len() >= self.ledger.limits.actors as usize {
            return Err(E::Ledger(BlackChpokLedgerError::Capacity));
        }
        let (message, signatures) = bytes.split_at(BLACKCHPOK_RECOVERY_MESSAGE_BYTES);
        let verify = |index: usize, key: &BlackChpokWalletKey| -> Result<(), E> {
            let offset = index * BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
            let signature = signatures[offset..offset + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]
                .try_into().map_err(|_| E::InvalidEnvelope)?;
            self.verifier.blackchpok_verify(key, message, signature).map_err(E::Verification)
        };
        if intent.action == A::Cancel {
            let pending = recovery.pending.get(&intent.actor).ok_or(E::InvalidEnvelope)?;
            if pending.key != intent.replacement || pending.activation <= recovery.height {
                return Err(E::InvalidEnvelope);
            }
            verify(0, primary)?;
            verify(1, approval)?;
            recovery.pending.remove(&intent.actor);
        } else {
            if recovery.pending.contains_key(&intent.actor) { return Err(E::RecoveryPending); }
            let key = &intent.replacement;
            if *key == [0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] || recovery.reserved.contains(key)
                || recovery.retired.contains_key(key) || self.pins.values().any(|old| old == key)
                || approvals.values().any(|(_, old)| old == key)
                || recovery.offline.values().any(|old| old == key)
                || recovery.pending.values().any(|old| &old.key == key) {
                return Err(E::InvalidPins);
            }
            if recovery.retired.values().filter(|&&actor| actor == intent.actor).count()
                >= BLACKCHPOK_RECOVERY_MAX_RETIRED_PER_ACTOR {
                return Err(E::Ledger(BlackChpokLedgerError::Capacity));
            }
            epoch.checked_add(1).ok_or(E::InvalidPolicyEpoch)?;
            let activation = recovery.height.checked_add(recovery.delay).ok_or(E::RecoveryHeight)?;
            // BLACKCHPOK_AI: BOUNDARY=RECOVERY-AUTHORITY; each action requires
            // two distinct currently enrolled factors plus new possession.
            // Neither the old offline key nor a single spend factor can
            // authorize an offline-factor reset. No owner/cloud override.
            match intent.action {
                A::ReplacePrimary => { verify(0, approval)?; verify(1, offline)?; }
                A::ReplaceApproval => { verify(0, primary)?; verify(1, offline)?; }
                A::ReplaceOffline => { verify(0, primary)?; verify(1, approval)?; }
                A::Cancel => return Err(E::InvalidEnvelope),
            }
            verify(2, key)?;
            recovery.pending.insert(intent.actor, BlackChpokPendingFactor { action: intent.action,
                key: *key, activation });
        }
        self.ledger.nonces.insert(intent.actor, next_nonce);
        Ok(())
    }

    pub fn blackchpok_ledger(&self) -> &BlackChpokLedger {
        &self.ledger
    }


    /// Isolated review fork; no storage, signing, live ledger or authority
    /// is copied. A bounded block evaluator may stage a whole block once.
    pub fn blackchpok_fork_review(&self) -> Self where V: Clone {
        Self {
            ledger: BlackChpokLedger {
                network: self.ledger.network, limits: self.ledger.limits,
                assets: self.ledger.assets.clone(), balances: self.ledger.balances.clone(),
                nonces: self.ledger.nonces.clone(), native_review: self.ledger.native_review, native_locked: self.ledger.native_locked.clone(),
            },
            network: self.network, pins: self.pins.clone(), verifier: self.verifier.clone(),
            approvals: self.approvals.clone(), protected_scope: self.protected_scope,
            recovery: self.recovery.clone(), treasury: self.treasury, governance: self.governance, fees: self.fees, escrow: self.escrow.clone(),
        }
    }

    /// Canonical, domain-separated review state stream, not a snapshot
    /// decoder or proof tree. Includes all accounting and pinned authority
    /// configuration. Fixed-width big-endian scalars and sorted maps;
    /// no usize, Debug, platform layout or locale in the byte contract.
    /// The trusted sink receives fragments in order and must concatenate
    /// them (e.g. feed an approved incremental digest). No mutation.
    pub fn blackchpok_visit_review_state(&self, mut visit: impl FnMut(&[u8]))
        -> Result<(), BlackChpokLedgerError> {
        self.ledger.blackchpok_audit()?;
        let ledger = &self.ledger;
        if let Some(escrow)=&self.escrow { if self.fees.is_none(){return Err(BlackChpokLedgerError::Invariant);} escrow.blackchpok_audit(ledger)?; }
        else if !ledger.native_locked.is_empty(){return Err(BlackChpokLedgerError::Invariant);}
        if ledger.native_review != self.treasury.is_some() {
            return Err(BlackChpokLedgerError::Invariant);
        }
        if let Some(treasury) = self.treasury {
            let native = ledger.blackchpok_asset(BlackChpokAssetId::Native).ok_or(BlackChpokLedgerError::Invariant)?;
            if native.lifetime_issued < treasury.policy.genesis_units
                || native.lifetime_issued > treasury.policy.lifetime_budget
                || treasury.block_issued > treasury.policy.block_budget
                || treasury.block_issued > native.lifetime_issued - treasury.policy.genesis_units
                || self.recovery.is_none() {
                return Err(BlackChpokLedgerError::Invariant);
            }
        }
        if let Some(governance) = self.governance {
            let treasury = self.treasury.ok_or(BlackChpokLedgerError::Invariant)?;
            let recovery = self.recovery.as_ref().ok_or(BlackChpokLedgerError::Invariant)?;
            let native = ledger.blackchpok_asset(BlackChpokAssetId::Native).ok_or(BlackChpokLedgerError::Invariant)?;
            if governance.revision == 0 || treasury.policy.lifetime_budget > native.maximum_issuance
                || treasury.policy.block_budget == 0 || treasury.policy.block_budget > treasury.policy.lifetime_budget {
                return Err(BlackChpokLedgerError::Invariant);
            }
            if let Some(pending) = governance.pending {
                if pending.activation <= recovery.height || pending.valid_through < pending.activation
                    || pending.lifetime_budget < native.lifetime_issued || pending.lifetime_budget > native.maximum_issuance
                    || pending.block_budget == 0 || pending.block_budget > pending.lifetime_budget {
                    return Err(BlackChpokLedgerError::Invariant);
                }
            }
        }
        if let Some(fees) = self.fees {
            let governance = self.governance.ok_or(BlackChpokLedgerError::Invariant)?;
            let treasury = self.treasury.ok_or(BlackChpokLedgerError::Invariant)?;
            let cap = ledger.blackchpok_asset(BlackChpokAssetId::Native).ok_or(BlackChpokLedgerError::Invariant)?.maximum_issuance;
            let schedule = fees.policy.schedule;
            let reward = schedule.reward_each.checked_mul(4).ok_or(BlackChpokLedgerError::Invariant)?;
            let exact_rewards = if schedule.fee == 0 {
                if fees.block_fees != 0 { return Err(BlackChpokLedgerError::Invariant); }
                0
            } else {
                if fees.block_fees % schedule.fee != 0 { return Err(BlackChpokLedgerError::Invariant); }
                (fees.block_fees / schedule.fee).checked_mul(reward).ok_or(BlackChpokLedgerError::Invariant)?
            };
            if !schedule.blackchpok_valid(cap) || fees.block_rewards != exact_rewards || fees.block_rewards > fees.block_fees
                || fees.pending.is_some() != governance.pending.is_some()
                || fees.pending.is_some_and(|p| !p.blackchpok_valid(cap))
                || fees.policy.rewards.windows(2).any(|w| w[0] >= w[1])
                || fees.policy.rewards.iter().any(|r| *r == treasury.policy.owner || *r == treasury.policy.treasury
                    || !self.pins.contains_key(r)) {
                return Err(BlackChpokLedgerError::Invariant);
            }
        }
        if let Some(recovery) = &self.recovery {
            if let Some(treasury) = self.treasury {
                if let Some(governance) = self.governance {
                    if let Some(fees) = self.fees {
                        if let Some(escrow)=&self.escrow {
                            if let Some(auditor)=escrow.auditor{
                                visit(b"BLACKCHPOK:CHAIN:SETTLEMENT-TREASURY-REVIEW-STATE:v8\0");visit(&auditor);
                            }else{visit(b"BLACKCHPOK:CHAIN:ESCROW-TREASURY-REVIEW-STATE:v7\0");}
                            escrow.blackchpok_visit(&mut visit);
                        } else {visit(b"BLACKCHPOK:CHAIN:FEE-TREASURY-REVIEW-STATE:v6\0");}
                        visit(&fees.policy.schedule.fee.to_be_bytes());
                        visit(&fees.policy.schedule.reward_each.to_be_bytes());
                        for reward in fees.policy.rewards { visit(&reward); }
                        if let Some(pending) = fees.pending {
                            visit(&[1]);
                            visit(&pending.fee.to_be_bytes());
                            visit(&pending.reward_each.to_be_bytes());
                        } else { visit(&[0]); }
                        visit(&fees.block_fees.to_be_bytes());
                        visit(&fees.block_rewards.to_be_bytes());
                    } else {
                        visit(b"BLACKCHPOK:CHAIN:GOVERNED-TREASURY-REVIEW-STATE:v5\0");
                    }
                    visit(&self.protected_scope);
                    visit(&governance.revision.to_be_bytes());
                    visit(&BLACKCHPOK_ECONOMIC_DELAY.to_be_bytes());
                    if let Some(pending) = governance.pending {
                        visit(&[1]);
                        visit(&pending.activation.to_be_bytes());
                        visit(&pending.lifetime_budget.to_be_bytes());
                        visit(&pending.block_budget.to_be_bytes());
                        visit(&pending.valid_through.to_be_bytes());
                    } else { visit(&[0]); }
                } else {
                    visit(b"BLACKCHPOK:CHAIN:TREASURY-REVIEW-STATE:v4\0");
                    visit(&self.protected_scope);
                }
                let policy = treasury.policy;
                visit(&policy.owner);
                visit(&policy.treasury);
                visit(&policy.genesis_units.to_be_bytes());
                visit(&policy.lifetime_budget.to_be_bytes());
                visit(&policy.block_budget.to_be_bytes());
                visit(&policy.valid_through.to_be_bytes());
                visit(&treasury.block_issued.to_be_bytes());
            } else {
                visit(b"BLACKCHPOK:CHAIN:RECOVERABLE-REVIEW-STATE:v3\0");
                visit(&self.protected_scope);
            }
            recovery.blackchpok_visit(&mut visit);
        } else if self.approvals.is_some() {
            visit(b"BLACKCHPOK:CHAIN:PROTECTED-REVIEW-STATE:v2\0");
            visit(&self.protected_scope);
        } else {
            visit(b"BLACKCHPOK:CHAIN:REVIEW-STATE:v1\0");
        }
        visit(&self.network);
        visit(&ledger.limits.assets.to_be_bytes());
        visit(&ledger.limits.balances.to_be_bytes());
        visit(&ledger.limits.actors.to_be_bytes());
        visit(&(self.pins.len() as u32).to_be_bytes());
        for (actor, key) in &self.pins {
            visit(actor);
            visit(key);
            if let Some(approvals) = &self.approvals {
                let (epoch, approval) = approvals.get(actor).ok_or(BlackChpokLedgerError::Invariant)?;
                visit(&epoch.to_be_bytes());
                visit(approval);
            }
        }
        visit(&(ledger.assets.len() as u32).to_be_bytes());
        for (asset, record) in &ledger.assets {
            blackchpok_visit_asset(*asset, &mut visit);
            visit(&[record.symbol.len() as u8]);
            visit(record.symbol.as_bytes());
            visit(&[record.decimals]);
            match record.issuer {
                None => visit(&[0]),
                Some(actor) => { visit(&[1]); visit(&actor); }
            }
            visit(&record.maximum_issuance.to_be_bytes());
            visit(&record.lifetime_issued.to_be_bytes());
            visit(&record.burned.to_be_bytes());
            visit(&[u8::from(record.mintable)]);
        }
        visit(&(ledger.balances.len() as u32).to_be_bytes());
        for ((asset, actor), balance) in &ledger.balances {
            blackchpok_visit_asset(*asset, &mut visit);
            visit(actor);
            visit(&balance.to_be_bytes());
        }
        visit(&(ledger.nonces.len() as u32).to_be_bytes());
        for (actor, nonce) in &ledger.nonces {
            visit(actor);
            visit(&nonce.to_be_bytes());
        }
        Ok(())
    }

    /// Explicit ingress adapter for the isolated review path. The caller
    /// owns one shared shield and obtains session/time from trusted transport.
    /// No network listener exists yet. Consensus validation must never
    /// depend on local quotas or cooling-down state.
    pub fn blackchpok_submit_guarded(
        &mut self, shield: &mut BlackChpokAdaptiveShield,
        session: BlackChpokShieldSession, now_ms: u64, bytes: &[u8],
    ) -> Result<BlackChpokExecutionReceipt, BlackChpokGuardedAdmissionError> {
        shield.blackchpok_check_frame(session, bytes.len(), now_ms)
            .map_err(BlackChpokGuardedAdmissionError::Shield)?;
        let result = self.blackchpok_submit(bytes);
        if matches!(&result, Err(BlackChpokAdmissionError::TooLarge
            | BlackChpokAdmissionError::InvalidEnvelope
            | BlackChpokAdmissionError::Codec(_)
            | BlackChpokAdmissionError::Verification(BlackChpokVerificationError::InvalidSignature))) {
            shield.blackchpok_record_fault(session, now_ms);
        }
        result.map_err(BlackChpokGuardedAdmissionError::Admission)
    }

    fn blackchpok_verified_protected_request(&self, bytes: &[u8], prefix: usize)
        -> Result<BlackChpokExecutionRequest, BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        let approvals = self.approvals.as_ref().ok_or(E::InvalidEnvelope)?;
        let protected = bytes.get(prefix..).ok_or(E::InvalidEnvelope)?;
        {
            if protected.len() > BLACKCHPOK_PROTECTED_REVIEW_MAX_BYTES { return Err(E::TooLarge); }
            let rest = protected.strip_prefix(BLACKCHPOK_PROTECTED_REVIEW_DOMAIN).ok_or(E::InvalidEnvelope)?;
            if rest.get(..48) != Some(self.protected_scope.as_slice()) { return Err(E::InvalidEnvelope); }
            let epoch = u64::from_be_bytes(rest.get(48..56).ok_or(E::InvalidEnvelope)?
                .try_into().map_err(|_| E::InvalidEnvelope)?);
            let length = u16::from_be_bytes(rest.get(56..58).ok_or(E::InvalidEnvelope)?
                .try_into().map_err(|_| E::InvalidEnvelope)?) as usize;
            if length == 0 || length > BLACKCHPOK_REVIEW_MAX_BYTES { return Err(E::InvalidEnvelope); }
            let message_end = prefix + BLACKCHPOK_PROTECTED_REVIEW_DOMAIN.len() + 58 + length;
            if bytes.len() != message_end + 2 * BLACKCHPOK_ML_DSA_SIGNATURE_BYTES {
                return Err(E::InvalidEnvelope);
            }
            let request = blackchpok_decode_review(&rest[58..58 + length]).map_err(E::Codec)?;
            if request.network != self.network { return Err(E::Ledger(BlackChpokLedgerError::InvalidNetwork)); }
            if self.recovery.as_ref().is_some_and(|state| state.pending.contains_key(&request.actor)) {
                return Err(E::RecoveryPending);
            }
            let primary = self.pins.get(&request.actor).ok_or(E::UnknownActor)?;
            let (expected_epoch, approval) = approvals.get(&request.actor).ok_or(E::UnknownActor)?;
            if epoch != *expected_epoch { return Err(E::InvalidPolicyEpoch); }
            if request.nonce != self.ledger.blackchpok_next_nonce(request.actor) {
                return Err(E::Ledger(BlackChpokLedgerError::InvalidNonce));
            }
            let (message, signatures) = bytes.split_at(message_end);
            let (first, second) = signatures.split_at(BLACKCHPOK_ML_DSA_SIGNATURE_BYTES);
            self.verifier.blackchpok_verify(primary, message, first.try_into().map_err(|_| E::InvalidEnvelope)?)
                .map_err(E::Verification)?;
            self.verifier.blackchpok_verify(approval, message, second.try_into().map_err(|_| E::InvalidEnvelope)?)
                .map_err(E::Verification)?;
            Ok(request)
        }
    }

    fn blackchpok_verified_request(&self, bytes: &[u8])
        -> Result<BlackChpokExecutionRequest, BlackChpokAdmissionError> {
        use BlackChpokAdmissionError as E;
        if self.approvals.is_some() {
            return self.blackchpok_verified_protected_request(bytes, 0);
        }
        let parsed = blackchpok_parse_review(bytes)?;
        let request = &parsed.request;
        if request.network != self.network {
            return Err(E::Ledger(BlackChpokLedgerError::InvalidNetwork));
        }
        let key = self.pins.get(&request.actor).ok_or(E::UnknownActor)?;
        if request.nonce != self.ledger.blackchpok_next_nonce(request.actor) {
            return Err(E::Ledger(BlackChpokLedgerError::InvalidNonce));
        }
        self.verifier.blackchpok_verify(key, parsed.message, parsed.signature)
            .map_err(E::Verification)?;
        Ok(parsed.request)
    }

    /// All validation and cryptographic verification occur before execution.
    /// No durability, consensus, expiration or production authority claim.
    pub fn blackchpok_submit(&mut self, bytes: &[u8]) -> Result<BlackChpokExecutionReceipt, BlackChpokAdmissionError> {
        if self.recovery.is_some() { return Err(BlackChpokAdmissionError::RecoveryHeight); }
        let request = self.blackchpok_verified_request(bytes)?;
        self.ledger.blackchpok_apply(&request).map_err(BlackChpokAdmissionError::Ledger)
    }

    /// Trusted local persistence hook, invoked exactly once after successful
    /// signature and accounting validation, BEFORE in-memory mutation.
    /// An ordinary hook error leaves accounting unchanged. A hook may have
    /// uncertain external effects; caller must stop and reconcile separately.
    /// No untrusted callback, remote authority or consensus claim.
    pub fn blackchpok_submit_after<E>(
        &mut self, bytes: &[u8], before_commit: impl FnOnce() -> Result<(), E>,
    ) -> Result<Result<BlackChpokExecutionReceipt, E>, BlackChpokAdmissionError> {
        if self.recovery.is_some() { return Err(BlackChpokAdmissionError::RecoveryHeight); }
        let request = self.blackchpok_verified_request(bytes)?;
        self.ledger.blackchpok_apply_after(&request, before_commit)
            .map_err(BlackChpokAdmissionError::Ledger)
    }
}


fn blackchpok_visit_asset(asset: super::BlackChpokAssetId, visit: &mut impl FnMut(&[u8])) {
    match asset {
        super::BlackChpokAssetId::Native => visit(&[0]),
        super::BlackChpokAssetId::Issued { creator, nonce } => {
            visit(&[1]);
            visit(&creator);
            visit(&nonce.to_be_bytes());
        }
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use super::super::{BlackChpokAssetId, BlackChpokOperation, BlackChpokSupplyPolicy};
    use BlackChpokAdmissionError as E;
    use BlackChpokVerificationError as V;
    const BLACKCHPOK_NET: BlackChpokNetworkId = [9;32];
    const BLACKCHPOK_A: BlackChpokAccountId = [1;32];
    const BLACKCHPOK_B: BlackChpokAccountId = [2;32];
    const BLACKCHPOK_KEY: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] = [17;BLACKCHPOK_ML_DSA_PUBLIC_BYTES];
    const BLACKCHPOK_SIG: [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] = [23;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];

    // TEST ONLY: exact fixture oracle, deliberately not cryptography.
    struct BlackChpokFixtureVerifier {
        message: Vec<u8>,
        unavailable: bool,
    }
    impl BlackChpokReviewVerifier for BlackChpokFixtureVerifier {
        fn blackchpok_verify(&self, public: &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
            message: &[u8], signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
            -> Result<(), BlackChpokVerificationError> {
            if self.unavailable { return Err(V::Unavailable); }
            if public != &BLACKCHPOK_KEY || message != self.message.as_slice() || signature != &BLACKCHPOK_SIG {
                return Err(V::InvalidSignature);
            }
            Ok(())
        }
    }
    fn blackchpok_limits() -> BlackChpokLedgerLimits {
        BlackChpokLedgerLimits { assets: 4, balances: 4, actors: 2 }
    }
    fn blackchpok_request() -> BlackChpokExecutionRequest {
        BlackChpokExecutionRequest { network: BLACKCHPOK_NET, actor: BLACKCHPOK_A, nonce: 0,
            operation: BlackChpokOperation::CreateAsset { symbol: "TEST".into(), decimals: 2,
                initial: 100, policy: BlackChpokSupplyPolicy::Fixed } }
    }
    fn blackchpok_admission(request: &BlackChpokExecutionRequest, unavailable: bool)
        -> BlackChpokReviewAdmission<BlackChpokFixtureVerifier> {
        BlackChpokReviewAdmission::blackchpok_new(BLACKCHPOK_NET, 8, blackchpok_limits(),
            &[(BLACKCHPOK_A, BLACKCHPOK_KEY)],
            BlackChpokFixtureVerifier { message: blackchpok_review_message(request).unwrap(), unavailable }).unwrap()
    }
    fn blackchpok_reject(admission: &mut BlackChpokReviewAdmission<BlackChpokFixtureVerifier>,
        bytes: &[u8], error: E) {
        let before = admission.blackchpok_ledger().clone();
        assert_eq!(admission.blackchpok_submit(bytes), Err(error));
        assert_eq!(admission.blackchpok_ledger(), &before);
    }

    #[test]
    fn blackchpok_fixture_admission_and_replay() {
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, false);
        let bytes = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        let receipt = admission.blackchpok_submit(&bytes).unwrap();
        assert_eq!(admission.blackchpok_ledger().blackchpok_balance(receipt.asset, BLACKCHPOK_A), 100);
        blackchpok_reject(&mut admission, &bytes, E::Ledger(BlackChpokLedgerError::InvalidNonce));
        admission.blackchpok_ledger().blackchpok_audit().unwrap();
    }
    #[test]
    fn blackchpok_signature_and_body_tamper() {
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, false);
        let mut changed = request.clone();
        if let BlackChpokOperation::CreateAsset { initial, .. } = &mut changed.operation {
            *initial = 101;
        }
        let bad = blackchpok_review_envelope(&changed, &BLACKCHPOK_SIG).unwrap();
        blackchpok_reject(&mut admission, &bad, E::Verification(V::InvalidSignature));
        let mut bad = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        *bad.last_mut().unwrap() ^= 1;
        blackchpok_reject(&mut admission, &bad, E::Verification(V::InvalidSignature));
    }
    #[test]
    fn blackchpok_wrong_network_and_unknown_actor() {
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, false);
        let mut foreign = request.clone();
        foreign.network = [8;32];
        let bytes = blackchpok_review_envelope(&foreign, &BLACKCHPOK_SIG).unwrap();
        blackchpok_reject(&mut admission, &bytes, E::Ledger(BlackChpokLedgerError::InvalidNetwork));
        let mut other = request;
        other.actor = BLACKCHPOK_B;
        let bytes = blackchpok_review_envelope(&other, &BLACKCHPOK_SIG).unwrap();
        blackchpok_reject(&mut admission, &bytes, E::UnknownActor);
    }
    #[test]
    fn blackchpok_unavailable_provider_fails_closed() {
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, true);
        let bytes = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        blackchpok_reject(&mut admission, &bytes, E::Verification(V::Unavailable));
    }
    #[test]
    fn blackchpok_signed_native_mint_remains_locked() {
        let mut request = blackchpok_request();
        request.operation = BlackChpokOperation::Mint { asset: BlackChpokAssetId::Native, recipient: BLACKCHPOK_A, amount: 1 };
        let mut admission = blackchpok_admission(&request, false);
        let bytes = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        blackchpok_reject(&mut admission, &bytes, E::Ledger(BlackChpokLedgerError::NativeSupplyLocked));
    }
    #[test]
    fn blackchpok_all_truncations_and_extensions_rejected() {
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, false);
        let mut bytes = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        for cut in 0..bytes.len() {
            assert!(admission.blackchpok_submit(&bytes[..cut]).is_err());
        }
        bytes.push(0);
        blackchpok_reject(&mut admission, &bytes, E::InvalidEnvelope);
        assert_eq!(admission.blackchpok_ledger().blackchpok_next_nonce(BLACKCHPOK_A), 0);
    }
    #[test]
    fn blackchpok_bad_outer_domain_and_length() {
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, false);
        let bytes = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        let mut bad = bytes.clone();
        bad[0] ^= 1;
        blackchpok_reject(&mut admission, &bad, E::InvalidEnvelope);
        let mut bad = bytes;
        bad[BLACKCHPOK_SIGNED_REVIEW_DOMAIN.len()] = 255;
        blackchpok_reject(&mut admission, &bad, E::InvalidEnvelope);
        let bad = vec![0;BLACKCHPOK_SIGNED_REVIEW_MAX_BYTES + 1];
        blackchpok_reject(&mut admission, &bad, E::TooLarge);
    }
    #[test]
    fn blackchpok_invalid_pin_provisioning() {
        let cases: Vec<Vec<(BlackChpokAccountId,[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])>> = vec![
            vec![],
            vec![([0;32], BLACKCHPOK_KEY)],
            vec![(BLACKCHPOK_A, [0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
            vec![(BLACKCHPOK_A, BLACKCHPOK_KEY), (BLACKCHPOK_B, BLACKCHPOK_KEY)],
            vec![(BLACKCHPOK_A, BLACKCHPOK_KEY), (BLACKCHPOK_A, [19;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])],
        ];
        for pins in cases {
            let result = BlackChpokReviewAdmission::blackchpok_new(BLACKCHPOK_NET, 8, blackchpok_limits(), &pins,
                BlackChpokFixtureVerifier { message: Vec::new(), unavailable: true });
            assert!(matches!(result, Err(E::InvalidPins)));
        }
    }

    #[test]
    fn blackchpok_guarded_ingress_limits_and_recovers() {
        use super::super::blackchpok_adaptive_shield::BlackChpokShieldLimits;
        use BlackChpokGuardedAdmissionError as G;
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, false);
        let mut shield = BlackChpokAdaptiveShield::blackchpok_new(
            BlackChpokShieldLimits { sessions: 1, frame_bytes: 4096,
                global_burst: 4, session_burst: 4, faults: 2,
                fault_window_ms: 1000, cooldown_ms: 2000 }, 0).unwrap();
        let session = [7;32];
        shield.blackchpok_register(session, 0).unwrap();
        let valid = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        let mut invalid = valid.clone();
        *invalid.last_mut().unwrap() ^= 1;
        let before = admission.blackchpok_ledger().clone();
        for _ in 0..2 {
            assert_eq!(admission.blackchpok_submit_guarded(&mut shield, session, 0, &invalid),
                Err(G::Admission(E::Verification(V::InvalidSignature))));
        }
        assert_eq!(admission.blackchpok_submit_guarded(&mut shield, session, 1, &valid),
            Err(G::Shield(BlackChpokShieldError::CoolingDown)));
        assert_eq!(admission.blackchpok_ledger(), &before);
        let receipt = admission.blackchpok_submit_guarded(&mut shield, session, 2000, &valid).unwrap();
        assert_eq!(admission.blackchpok_ledger().blackchpok_balance(receipt.asset, BLACKCHPOK_A), 100);
    }

    #[test]
    fn blackchpok_independent_mldsa_message_vector() {
        // Independently constructed and signed using OpenSSL 3.5.5.
        // This is a byte-compatibility test, not a signature verifier.
        let request = BlackChpokExecutionRequest {
            network: [9;32], actor: [1;32], nonce: 7,
            operation: BlackChpokOperation::Burn { asset: BlackChpokAssetId::Native, amount: 258 },
        };
        let message = blackchpok_review_message(&request).unwrap();
        let hex = message.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        assert_eq!(hex, "424c41434b4348504f4b3a434841494e3a4d4c2d4453412d36353a5349474e45442d5245564945573a763100007f424c41434b4348504f4b3a434841494e3a455845435554494f4e3a5245564945573a763100090909090909090909090909090909090909090909090909090909090909090901010101010101010101010101010101010101010101010101010101010101010000000000000007040000000000000000000000000000000102");
        assert_eq!(message.len(), 173);
    }

    #[test]
    fn blackchpok_persistence_hook_failure_preserves_ledger() {
        let request = blackchpok_request();
        let mut admission = blackchpok_admission(&request, false);
        let bytes = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        let before = admission.blackchpok_ledger().clone();
        let mut calls = 0;
        assert_eq!(admission.blackchpok_submit_after(&bytes, || {
            calls += 1;
            Err::<(), _>("sync failed")
        }), Ok(Err("sync failed")));
        assert_eq!(calls, 1);
        assert_eq!(admission.blackchpok_ledger(), &before);
        let mut bad = bytes.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(admission.blackchpok_submit_after(&bad, || {
            calls += 1;
            Ok::<(), &str>(())
        }), Err(E::Verification(V::InvalidSignature)));
        assert_eq!(calls, 1);
        let receipt = admission.blackchpok_submit_after(&bytes, || {
            calls += 1;
            Ok::<(), &str>(())
        }).unwrap().unwrap();
        assert_eq!(calls, 2);
        assert_eq!(admission.blackchpok_ledger().blackchpok_balance(receipt.asset, BLACKCHPOK_A), 100);
        assert_eq!(admission.blackchpok_submit_after(&bytes, || {
            calls += 1;
            Ok::<(), &str>(())
        }), Err(E::Ledger(BlackChpokLedgerError::InvalidNonce)));
        assert_eq!(calls, 2);
    }

    #[test]
    fn blackchpok_invalid_economics_never_calls_persistence_hook() {
        let mut request = blackchpok_request();
        request.operation = BlackChpokOperation::Mint { asset: BlackChpokAssetId::Native,
            recipient: BLACKCHPOK_A, amount: 1 };
        let mut admission = blackchpok_admission(&request, false);
        let bytes = blackchpok_review_envelope(&request, &BLACKCHPOK_SIG).unwrap();
        let before = admission.blackchpok_ledger().clone();
        assert_eq!(admission.blackchpok_submit_after(&bytes, || -> Result<(), ()> {
            panic!("invalid operation reached persistence hook")
        }), Err(E::Ledger(BlackChpokLedgerError::NativeSupplyLocked)));
        assert_eq!(admission.blackchpok_ledger(), &before);
    }
}

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RECOVERY-JOURNAL; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: create-only signed recovery confirmation history with exact external anchor.
//! INVARIANT: reject stale, conflicting or skipped metadata transitions; sync before RAM.
//! BOUNDARY: conservative review metadata, trusted independent authority and anchor;
//! not a proof of block ancestry, physical durability, hardware counter or BFT finality.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use aws_lc_rs::digest::{Context, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate, blackchpok_resync_candidate,
    BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use crate::{BLACKCHPOK_ML_DSA_SIGNATURE_BYTES, blackchpok_review_block::BlackChpokReviewBlocks};
use super::{
    BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count, blackchpok_checked_root,
    blackchpok_block_store::BlackChpokBlockStore,
    blackchpok_round_store::BlackChpokRoundStore,
    blackchpok_consensus_recovery::{
        BlackChpokRecoveryScope, BlackChpokRecoveryConfirmation, BlackChpokRecoveryIdentity,
        BlackChpokRecoveryCertificateError, BlackChpokRecoveredConsensus, BlackChpokRecoveryError,
        blackchpok_recovery_message, BLACKCHPOK_RECOVERY_CERTIFICATE_BYTES,
        blackchpok_recovery_scope, blackchpok_decode_recovery_confirmation,
        blackchpok_verify_recovery_confirmation,
    },
};

const BLACKCHPOK_JOURNAL_INITIAL_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:RECOVERY-JOURNAL-INITIAL:v1\0";
const BLACKCHPOK_JOURNAL_LINK_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:RECOVERY-JOURNAL-LINK:v1\0";
pub const BLACKCHPOK_RECOVERY_JOURNAL_MAX: u64 = 16384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokRecoveryJournalHead {
    pub revision: u64,
    pub digest: [u8;48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokRecoveryJournalReceipt {
    pub head: BlackChpokRecoveryJournalHead,
    pub sync: BlackChpokCheckpointSync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRecoveryJournalError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Certificate(BlackChpokRecoveryCertificateError),
    Scope,
    AnchorMismatch,
    Transition,
    Recovery(BlackChpokRecoveryError),
    SignerUnavailable,
    AnchorUnavailable,
    AnchorRetentionUncertain,
    RootOverlap,
    Capacity,
    Poisoned,
}

/// Read-only exact candidate keeps all three archive leases held while
/// an independent signer reviews the canonical confirmation message.
/// It grants no permission to sign votes or spend funds.
pub struct BlackChpokReviewedRecovery<'s> {
    recovered: BlackChpokRecoveredConsensus,
    message: Vec<u8>,
    _journal: &'s BlackChpokRecoveryJournalHead,
}

impl BlackChpokReviewedRecovery<'_> {
    pub fn blackchpok_message(&self) -> &[u8] { &self.message }

    pub fn blackchpok_identity(&self) -> BlackChpokRecoveryIdentity {
        self.recovered.blackchpok_identity()
    }
}

/// Returned only after the reviewed confirmation has been verified and
/// synchronized locally. It is not an independently retained anchor.
#[derive(Debug, PartialEq, Eq)]
pub struct BlackChpokSignedRecoveryReceipt {
    pub receipt: BlackChpokRecoveryJournalReceipt,
    pub certificate: Vec<u8>,
}

pub struct BlackChpokRecoveryJournal<'a> {
    lease: BlackChpokStorageLease,
    genesis: &'a BlackChpokReviewBlocks,
    scope: &'a BlackChpokRecoveryScope<'a>,
    head: BlackChpokRecoveryJournalHead,
    latest: Option<BlackChpokRecoveryConfirmation>,
    poisoned: bool,
}

fn blackchpok_journal_digest(domain: &[u8], first: &[u8], second: &[u8]) -> [u8;48] {
    let mut context = Context::new(&SHA384);
    context.update(domain);
    context.update(first);
    context.update(second);
    let mut output = [0;48];
    output.copy_from_slice(context.finish().as_ref());
    output
}

fn blackchpok_journal_link(prior: BlackChpokRecoveryJournalHead, certificate: &[u8])
    -> BlackChpokRecoveryJournalHead {
    BlackChpokRecoveryJournalHead { revision: prior.revision + 1,
        digest: blackchpok_journal_digest(BLACKCHPOK_JOURNAL_LINK_DOMAIN, &prior.digest, certificate) }
}

/// Restrict the signed review history to one semantic transition at a time.
/// The authority must independently verify the actual archive and its
/// predecessor, including byte-prefix continuity. Metadata cannot prove
/// that a new block/round/vote digest extends a previous archive.
fn blackchpok_transition(genesis: &BlackChpokReviewBlocks,
    previous: Option<BlackChpokRecoveryConfirmation>, next: BlackChpokRecoveryConfirmation)
    -> Result<(), BlackChpokRecoveryJournalError> {
    use BlackChpokRecoveryJournalError as E;
    let b = next.identity;
    let Some(previous) = previous else {
        let initial = BlackChpokRecoveryIdentity {
            block: BlackChpokBlockStore::blackchpok_initial(genesis).map_err(|_| E::Scope)?,
            round: BlackChpokRoundStore::blackchpok_initial(genesis).map_err(|_| E::Scope)?,
            vote: None,
        };
        return if next.revision == 1 && b == initial { Ok(()) } else { Err(E::Transition) };
    };
    if previous.revision.checked_add(1) != Some(next.revision) { return Err(E::Transition); }
    let a = previous.identity;
    let height = a.block.head.height;
    let pending = a.vote.is_some_and(|vote| vote.height == height + 1);

    if a.block == b.block {
        // Timeout before reserving a commit. Once reserved, no round change.
        if !pending && a.vote == b.vote
            && a.round.round.checked_add(1) == Some(b.round.round)
            && a.round.digest != b.round.digest {
            return Ok(());
        }
        // A single new reservation, tied to the current parent/round by the
        // separately validated evidence. No replacing a pending reservation.
        if !pending && a.round == b.round
            && b.vote.is_some_and(|vote| vote.height == height + 1)
            && a.vote != b.vote {
            return Ok(());
        }
    } else if pending && a.vote == b.vote
        && height.checked_add(1) == Some(b.block.head.height)
        && a.block.head.block != b.block.head.block
        && a.block.record_digest != b.block.record_digest
        && b.round.round == 0 && a.round.digest != b.round.digest {
        // Advance only through the previously reserved height; new parent
        // gets a newly scoped round zero. Full replay remains mandatory.
        return Ok(());
    }
    Err(E::Transition)
}

impl<'a> BlackChpokRecoveryJournal<'a> {
    pub fn blackchpok_initial(genesis: &BlackChpokReviewBlocks, scope: &BlackChpokRecoveryScope<'_>)
        -> Result<BlackChpokRecoveryJournalHead, BlackChpokRecoveryJournalError> {
        let scoped = blackchpok_recovery_scope(genesis, scope)
            .map_err(BlackChpokRecoveryJournalError::Certificate)?;
        Ok(BlackChpokRecoveryJournalHead { revision: 0,
            digest: blackchpok_journal_digest(BLACKCHPOK_JOURNAL_INITIAL_DOMAIN, &scoped, &[]) })
    }

    /// Require an exact independently retained journal head. Neither a
    /// valid signed old record nor the newest filename proves freshness.
    /// Unconfirmed suffixes, gaps and malformed records are never adopted.
    pub fn blackchpok_claim(root: &Path, genesis: &'a BlackChpokReviewBlocks,
        scope: &'a BlackChpokRecoveryScope<'a>, expected: BlackChpokRecoveryJournalHead)
        -> Result<Self, BlackChpokRecoveryJournalError> {
        Self::blackchpok_claim_inner(root, genesis, scope, expected, None)
            .map(|(journal, _)| journal)
    }

    /// Reconcile exactly one complete suffix after an uncertain write.
    /// Both prior and successor heads must come from the independent
    /// authority. Recheck the entire prefix, signature and transition,
    /// then sync the exact existing suffix bytes before exposing state.
    /// A missing, torn or conflicting suffix is never repaired here.
    pub fn blackchpok_claim_reconciled(root: &Path, genesis: &'a BlackChpokReviewBlocks,
        scope: &'a BlackChpokRecoveryScope<'a>, prior: BlackChpokRecoveryJournalHead,
        expected: BlackChpokRecoveryJournalHead)
        -> Result<(Self, BlackChpokCheckpointSync), BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        if prior.revision.checked_add(1) != Some(expected.revision) {
            return Err(E::AnchorMismatch);
        }
        let (journal, sync) = Self::blackchpok_claim_inner(root, genesis, scope, expected, Some(prior))?;
        Ok((journal, sync.ok_or(E::AnchorMismatch)?))
    }

    fn blackchpok_claim_inner(root: &Path, genesis: &'a BlackChpokReviewBlocks,
        scope: &'a BlackChpokRecoveryScope<'a>, expected: BlackChpokRecoveryJournalHead,
        reconcile_prior: Option<BlackChpokRecoveryJournalHead>)
        -> Result<(Self, Option<BlackChpokCheckpointSync>), BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        if expected.revision > BLACKCHPOK_RECOVERY_JOURNAL_MAX { return Err(E::Capacity); }
        let mut head = Self::blackchpok_initial(genesis, scope)?;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_RECOVERY_JOURNAL_MAX)
            .map_err(E::Directory)?;
        if count != expected.revision { return Err(E::AnchorMismatch); }
        let mut latest = None;
        let mut sync = None;
        for revision in 1..=count {
            if revision == count && reconcile_prior.is_some_and(|prior| prior != head) {
                return Err(E::AnchorMismatch);
            }
            let certificate = blackchpok_read_candidate_bounded(&lease.root, revision,
                BLACKCHPOK_RECOVERY_CERTIFICATE_BYTES).map_err(E::Storage)?;
            let next = blackchpok_decode_recovery_confirmation(genesis, scope, &certificate)
                .map_err(E::Certificate)?;
            if next.revision != revision { return Err(E::Transition); }
            blackchpok_transition(genesis, latest, next)?;
            head = blackchpok_journal_link(head, &certificate);
            if revision == count && reconcile_prior.is_some() {
                if head != expected { return Err(E::AnchorMismatch); }
                sync = Some(blackchpok_resync_candidate(&lease.root, revision, &certificate)
                    .map_err(E::Storage)?);
            }
            latest = Some(next);
        }
        if head != expected { return Err(E::AnchorMismatch); }
        Ok((Self { lease, genesis, scope, head, latest, poisoned: false }, sync))
    }

    pub fn blackchpok_latest(&self) -> Result<(BlackChpokRecoveryJournalHead,
        Option<BlackChpokRecoveryConfirmation>), BlackChpokRecoveryJournalError> {
        if self.poisoned { Err(BlackChpokRecoveryJournalError::Poisoned) }
        else { Ok((self.head, self.latest)) }
    }

    /// Independent authority-side review of an exact next candidate.
    /// The caller must protect its journal, retain the exact prior anchor,
    /// provide independently provisioned genesis and separate archive roots.
    /// No external signature is needed to review the candidate; the signer
    /// may sign only the returned message while its leases remain held.
    /// The existing publish API still requires the separately produced
    /// signature. This is not a signing service or rollback-proof storage.
    pub fn blackchpok_review_next<'s>(&'s self, confirmed: BlackChpokRecoveryJournalHead,
        next: BlackChpokRecoveryConfirmation, block_root: &Path, round_root: &Path,
        vote_root: &Path, genesis: BlackChpokReviewBlocks, pending_proposal: Option<&[u8]>)
        -> Result<BlackChpokReviewedRecovery<'s>, BlackChpokRecoveryJournalError> {
        let (recovered, message) = self.blackchpok_prepare_review(confirmed, next,
            block_root, round_root, vote_root, genesis, pending_proposal)?;
        Ok(BlackChpokReviewedRecovery { recovered, message, _journal: &self.head })
    }

    fn blackchpok_prepare_review(&self, confirmed: BlackChpokRecoveryJournalHead,
        next: BlackChpokRecoveryConfirmation, block_root: &Path, round_root: &Path,
        vote_root: &Path, genesis: BlackChpokReviewBlocks, pending_proposal: Option<&[u8]>)
        -> Result<(BlackChpokRecoveredConsensus, Vec<u8>), BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let (head, previous) = self.blackchpok_latest()?;
        if head != confirmed { return Err(E::AnchorMismatch); }
        if head.revision >= BLACKCHPOK_RECOVERY_JOURNAL_MAX { return Err(E::Capacity); }
        if head.revision.checked_add(1) != Some(next.revision) { return Err(E::Transition); }
        blackchpok_transition(self.genesis, previous, next)?;
        if blackchpok_recovery_scope(&genesis, self.scope).map_err(E::Certificate)?
            != blackchpok_recovery_scope(self.genesis, self.scope).map_err(E::Certificate)? {
            return Err(E::Scope);
        }
        let message = blackchpok_recovery_message(self.genesis, self.scope, next).map_err(E::Certificate)?;
        // An archive must not live inside the authority journal (or vice
        // versa). Check canonical roots before acquiring archive leases.
        for root in [block_root, round_root, vote_root] {
            let root = blackchpok_checked_root(root).map_err(|error| E::Io(error.kind()))?;
            if root.starts_with(&self.lease.root) || self.lease.root.starts_with(&root) {
                return Err(E::RootOverlap);
            }
        }
        let recovered = BlackChpokRecoveredConsensus::blackchpok_recover_extending(
            block_root, round_root, vote_root, genesis, self.scope.validator,
            next.identity, previous.map(|prior| prior.identity)).map_err(E::Recovery)?;
        recovered.blackchpok_check_pending(pending_proposal).map_err(E::Recovery)?;
        Ok((recovered, message))
    }

    /// Preferred trusted authority path: validate the exact archive and
    /// prior prefix, invoke a separately controlled signer only while all
    /// archive leases and the exclusive journal borrow remain held, check
    /// its pinned signature, and sync the confirmation before release.
    /// The signer must not export a signature or cause an external effect
    /// independently of this call. A trusted local caller retains the
    /// returned head independently before authorizing further work.
    /// A storage error poisons the journal through the existing publish
    /// path; no certificate is returned, no automatic retry or repair.
    pub fn blackchpok_sign_reviewed_next(&mut self, confirmed: BlackChpokRecoveryJournalHead,
        next: BlackChpokRecoveryConfirmation, block_root: &Path, round_root: &Path,
        vote_root: &Path, genesis: BlackChpokReviewBlocks, pending_proposal: Option<&[u8]>,
        signer: impl FnOnce(&[u8]) -> Result<[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()>)
        -> Result<BlackChpokSignedRecoveryReceipt, BlackChpokRecoveryJournalError> {
        self.blackchpok_sign_reviewed_retaining(confirmed, next, block_root, round_root,
            vote_root, genesis, pending_proposal, signer, |_| Ok(()))
    }

    fn blackchpok_sign_reviewed_retaining(&mut self, confirmed: BlackChpokRecoveryJournalHead,
        next: BlackChpokRecoveryConfirmation, block_root: &Path, round_root: &Path,
        vote_root: &Path, genesis: BlackChpokReviewBlocks, pending_proposal: Option<&[u8]>,
        signer: impl FnOnce(&[u8]) -> Result<[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()>,
        retain: impl FnOnce(BlackChpokRecoveryJournalReceipt) -> Result<(), BlackChpokRecoveryJournalError>)
        -> Result<BlackChpokSignedRecoveryReceipt, BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let (recovered, mut certificate) = self.blackchpok_prepare_review(confirmed, next,
            block_root, round_root, vote_root, genesis, pending_proposal)?;
        let signature = signer(&certificate).map_err(|_| E::SignerUnavailable)?;
        certificate.extend_from_slice(&signature);
        // Shared publish verifies the canonical pinned signature again
        // and updates RAM only after create-only checkpoint sync.
        let receipt = self.blackchpok_publish(confirmed, next, &certificate)?;
        if let Err(error) = retain(receipt) {
            self.poisoned = true;
            return Err(error);
        }
        drop(recovered);
        Ok(BlackChpokSignedRecoveryReceipt { receipt, certificate })
    }

    /// Produce a scoped response message for an independently controlled
    /// authority signer. The exact confirmed head must be independently
    /// retained by that authority, never supplied by the remote requester.
    /// No signature, key access or authorization to spend or vote.
    pub fn blackchpok_freshness_message(&self, confirmed: BlackChpokRecoveryJournalHead,
        request: &[u8]) -> Result<Vec<u8>, super::blackchpok_recovery_freshness::BlackChpokFreshnessError> {
        use super::blackchpok_recovery_freshness::{BlackChpokFreshnessError as E, blackchpok_response_message};
        let (head, _) = self.blackchpok_latest().map_err(E::Journal)?;
        if head != confirmed { return Err(E::AnchorMismatch); }
        let scope = blackchpok_recovery_scope(self.genesis, self.scope).map_err(E::Certificate)?;
        blackchpok_response_message(scope, head, request)
    }

    /// Read one externally confirmed exact journal extension for transport
    /// to a separately managed replica. Check both linked heads and the
    /// canonical pinned signature; do not export wallet secrets or other
    /// files. This supplies evidence, not an independent freshness proof.
    pub fn blackchpok_export_extension(&self, prior: BlackChpokRecoveryJournalHead,
        confirmed: BlackChpokRecoveryJournalHead)
        -> Result<Vec<u8>, BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let (head, latest) = self.blackchpok_latest()?;
        if confirmed != head || prior.revision.checked_add(1) != Some(head.revision) {
            return Err(E::AnchorMismatch);
        }
        let certificate = blackchpok_read_candidate_bounded(&self.lease.root, head.revision,
            BLACKCHPOK_RECOVERY_CERTIFICATE_BYTES).map_err(E::Storage)?;
        let next = blackchpok_decode_recovery_confirmation(self.genesis, self.scope, &certificate)
            .map_err(E::Certificate)?;
        if Some(next) != latest || blackchpok_journal_link(prior, &certificate) != confirmed {
            return Err(E::AnchorMismatch);
        }
        Ok(certificate)
    }

    /// Replicate exactly one confirmed extension without choosing an
    /// authority from the packet. The independent replica must retain
    /// its own prior head and obtain the successor head through its
    /// trusted authority channel, not from an unauthenticated sender.
    pub fn blackchpok_import_extension(&mut self, prior: BlackChpokRecoveryJournalHead,
        expected: BlackChpokRecoveryJournalHead, certificate: &[u8])
        -> Result<BlackChpokRecoveryJournalReceipt, BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let (head, _) = self.blackchpok_latest()?;
        if prior != head || prior.revision.checked_add(1) != Some(expected.revision)
            || expected.revision > BLACKCHPOK_RECOVERY_JOURNAL_MAX {
            return Err(E::AnchorMismatch);
        }
        let next = blackchpok_decode_recovery_confirmation(self.genesis, self.scope, certificate)
            .map_err(E::Certificate)?;
        if next.revision != expected.revision || blackchpok_journal_link(prior, certificate) != expected {
            return Err(E::AnchorMismatch);
        }
        self.blackchpok_publish(prior, next, certificate)
    }

    /// Append one exact independently signed confirmation after checking
    /// the previous external anchor. A receipt is not a new external
    /// anchor until separately retained by the authority. Do not echo it
    /// as proof of independence or use it as a signing permission.
    pub fn blackchpok_publish(&mut self, confirmed: BlackChpokRecoveryJournalHead,
        next: BlackChpokRecoveryConfirmation, certificate: &[u8])
        -> Result<BlackChpokRecoveryJournalReceipt, BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let (head, previous) = self.blackchpok_latest()?;
        if confirmed != head { return Err(E::AnchorMismatch); }
        if head.revision >= BLACKCHPOK_RECOVERY_JOURNAL_MAX { return Err(E::Capacity); }
        blackchpok_verify_recovery_confirmation(self.genesis, self.scope, next, certificate)
            .map_err(E::Certificate)?;
        if head.revision.checked_add(1) != Some(next.revision) { return Err(E::Transition); }
        blackchpok_transition(self.genesis, previous, next)?;
        let next_head = blackchpok_journal_link(head, certificate);
        let sync = match blackchpok_store_candidate(&self.lease.root, next.revision, certificate) {
            Ok(sync) => sync,
            Err(error) => { self.poisoned = true; return Err(E::Storage(error)); }
        };
        self.head = next_head;
        self.latest = Some(next);
        Ok(BlackChpokRecoveryJournalReceipt { head: next_head, sync })
    }
}

/// Trusted host adapter for a separately protected, durable, scope-bound
/// anchor. Implementations must authenticate the independent storage,
/// compare-and-set atomically, never roll back, and reject competing
/// successors. Returning success without independent durable retention
/// violates this contract. There is deliberately no default backend.
/// A local file on the same failure domain is not sufficient.
pub trait BlackChpokRecoveryAnchor {
    fn blackchpok_read_head(&mut self, scope: &[u8;48])
        -> Result<BlackChpokRecoveryJournalHead, ()>;

    fn blackchpok_retain_head(&mut self, scope: &[u8;48],
        prior: BlackChpokRecoveryJournalHead, next: BlackChpokRecoveryJournalHead)
        -> Result<(), ()>;
}

/// Host-owned authority facade. Neither the raw journal, anchor nor signer
/// escapes. Requests cannot provide an alternative signer or supply their
/// own trusted head. Existing low-level review APIs are not a remote API.
/// This is a conservative review coordinator, not a hardware anchor or
/// distributed atomic commit protocol.
pub struct BlackChpokRecoveryAuthority<'a, A, S> {
    journal: BlackChpokRecoveryJournal<'a>,
    anchor: A,
    signer: S,
    scope: [u8;48],
}

impl<'a, A, S> BlackChpokRecoveryAuthority<'a, A, S>
where
    A: BlackChpokRecoveryAnchor,
    S: FnMut(&[u8]) -> Result<[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES], ()>,
{
    /// Use only the independently authenticated head at startup.
    /// Unconfirmed local suffixes and missing history require explicit
    /// offline reconciliation; never adopt them in this constructor.
    pub fn blackchpok_claim(root: &Path, genesis: &'a BlackChpokReviewBlocks,
        scope: &'a BlackChpokRecoveryScope<'a>, mut anchor: A, signer: S)
        -> Result<Self, BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let scoped = blackchpok_recovery_scope(genesis, scope).map_err(E::Certificate)?;
        let expected = anchor.blackchpok_read_head(&scoped).map_err(|_| E::AnchorUnavailable)?;
        let journal = BlackChpokRecoveryJournal::blackchpok_claim(root, genesis, scope, expected)?;
        if anchor.blackchpok_read_head(&scoped).map_err(|_| E::AnchorUnavailable)? != expected {
            return Err(E::AnchorMismatch);
        }
        Ok(Self { journal, anchor, signer, scope: scoped })
    }

    /// Confirm local state against independent retention on every new
    /// operation. A mismatch or unavailable anchor fails closed for this
    /// session; no automatic repair, retry or fallback.
    pub fn blackchpok_latest(&mut self) -> Result<(BlackChpokRecoveryJournalHead,
        Option<BlackChpokRecoveryConfirmation>), BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let latest = self.journal.blackchpok_latest()?;
        match self.anchor.blackchpok_read_head(&self.scope) {
            Ok(head) if head == latest.0 => Ok(latest),
            result => {
                self.journal.poisoned = true;
                Err(if result.is_err() { E::AnchorUnavailable } else { E::AnchorMismatch })
            }
        }
    }

    /// Retrieve only an already independently retained exact current
    /// extension. Useful after the retention succeeded but its response
    /// was lost. Never invoke the signer or retry the compare-and-set.
    /// A poisoned session must be reopened against the independent head;
    /// an unconfirmed local suffix cannot be recovered through this API.
    pub fn blackchpok_confirmed_extension(&mut self,
        prior: BlackChpokRecoveryJournalHead, expected: BlackChpokRecoveryJournalHead)
        -> Result<Vec<u8>, BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let (head, _) = self.blackchpok_latest()?;
        if head != expected { return Err(E::AnchorMismatch); }
        let certificate = match self.journal.blackchpok_export_extension(prior, head) {
            Ok(certificate) => certificate,
            Err(error) => {
                if matches!(error, E::Storage(_) | E::Certificate(_)) {
                    self.journal.poisoned = true;
                }
                return Err(error);
            }
        };
        // Recheck the independently retained head after reading the file.
        self.blackchpok_latest()?;
        Ok(certificate)
    }

    /// Full review, pinned signing, local sync, independent compare-and-set
    /// retention, and exact readback precede certificate release. Archive
    /// leases remain held through retention. Failure after local sync
    /// poisons the instance and returns no certificate; restart uses only
    /// the independent head, so an unconfirmed suffix cannot be adopted.
    /// A trusted signer must not release signatures separately; the
    /// independent anchor must not be controlled by a request or the AI.
    pub fn blackchpok_confirm_next(&mut self, next: BlackChpokRecoveryConfirmation,
        block_root: &Path, round_root: &Path, vote_root: &Path,
        genesis: BlackChpokReviewBlocks, pending_proposal: Option<&[u8]>)
        -> Result<BlackChpokSignedRecoveryReceipt, BlackChpokRecoveryJournalError> {
        use BlackChpokRecoveryJournalError as E;
        let (prior, _) = self.blackchpok_latest()?;
        let anchor = &mut self.anchor;
        let signer = &mut self.signer;
        let scope = self.scope;
        self.journal.blackchpok_sign_reviewed_retaining(prior, next, block_root,
            round_root, vote_root, genesis, pending_proposal, signer, |receipt| {
                anchor.blackchpok_retain_head(&scope, prior, receipt.head)
                    .map_err(|_| E::AnchorRetentionUncertain)?;
                if anchor.blackchpok_read_head(&scope).map_err(|_| E::AnchorRetentionUncertain)?
                    != receipt.head {
                    return Err(E::AnchorRetentionUncertain);
                }
                Ok(())
            })
    }
}

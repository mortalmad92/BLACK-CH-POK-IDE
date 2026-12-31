//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RECOVERY-ANCHOR-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: concrete protected local persistent recovery anchor adapter.
//! INVARIANT: explicit provisioning, exact scope and predecessor, create-only CAS.
//! BOUNDARY: trusted separately administered local storage, cooperating lease;
//! no hardware counter, malicious-disk authentication or remote transport.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{io, path::Path};
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate,
    blackchpok_resync_candidate, BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use crate::blackchpok_review_block::BlackChpokReviewBlocks;
use super::{
    BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count,
    blackchpok_consensus_recovery::{BlackChpokRecoveryScope, blackchpok_recovery_scope},
    blackchpok_recovery_journal::{BlackChpokRecoveryAnchor, BlackChpokRecoveryJournal,
        BlackChpokRecoveryJournalHead, BlackChpokRecoveryJournalError,
        BLACKCHPOK_RECOVERY_JOURNAL_MAX},
};

const BLACKCHPOK_ANCHOR_STORE_DOMAIN: &[u8] = b"BLACKCHPOK:CONSENSUS:RECOVERY-ANCHOR-STORE:v1\0";
const BLACKCHPOK_ANCHOR_RECORD_BYTES: usize = BLACKCHPOK_ANCHOR_STORE_DOMAIN.len() + 48 + 2 * (8 + 48) + 48;
const BLACKCHPOK_ANCHOR_RECORD_MAX: u64 = BLACKCHPOK_RECOVERY_JOURNAL_MAX + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokAnchorStoreError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Journal(BlackChpokRecoveryJournalError),
    Scope,
    Unprovisioned,
    AlreadyProvisioned,
    FloorMismatch,
    Layout,
    Transition,
    Poisoned,
}

/// Concrete disk-backed adapter for a trusted authority host. A separate
/// physical and administrative failure domain is an operator requirement,
/// not a property established by a path or by this Rust type.
pub struct BlackChpokRecoveryAnchorStore {
    lease: BlackChpokStorageLease,
    scope: [u8;48],
    head: BlackChpokRecoveryJournalHead,
    sync: BlackChpokCheckpointSync,
    tail_digest: [u8;48],
    poisoned: bool,
}

fn blackchpok_anchor_record(scope: [u8;48], prior: BlackChpokRecoveryJournalHead,
    next: BlackChpokRecoveryJournalHead) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(BLACKCHPOK_ANCHOR_RECORD_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_ANCHOR_STORE_DOMAIN);
    bytes.extend_from_slice(&scope);
    for head in [prior, next] {
        bytes.extend_from_slice(&head.revision.to_be_bytes());
        bytes.extend_from_slice(&head.digest);
    }
    let checksum = digest(&SHA384, &bytes);
    bytes.extend_from_slice(checksum.as_ref());
    bytes
}

fn blackchpok_anchor_transition(prior: BlackChpokRecoveryJournalHead,
    next: BlackChpokRecoveryJournalHead) -> bool {
    prior.revision.checked_add(1) == Some(next.revision)
        && next.revision <= BLACKCHPOK_RECOVERY_JOURNAL_MAX
        && next.digest != [0;48] && next.digest != prior.digest
}

fn blackchpok_anchor_decode(scope: [u8;48], prior: BlackChpokRecoveryJournalHead,
    record: &[u8]) -> Result<BlackChpokRecoveryJournalHead, BlackChpokAnchorStoreError> {
    use BlackChpokAnchorStoreError as E;
    if record.len() != BLACKCHPOK_ANCHOR_RECORD_BYTES { return Err(E::Layout); }
    let offset = BLACKCHPOK_ANCHOR_STORE_DOMAIN.len() + 48 + 56;
    let next = BlackChpokRecoveryJournalHead {
        revision: u64::from_be_bytes(record[offset..offset+8].try_into().map_err(|_| E::Layout)?),
        digest: record[offset+8..offset+56].try_into().map_err(|_| E::Layout)?,
    };
    if blackchpok_anchor_record(scope, prior, next).as_slice() != record { return Err(E::Layout); }
    if !blackchpok_anchor_transition(prior, next) { return Err(E::Transition); }
    Ok(next)
}

fn blackchpok_anchor_scope(genesis: &BlackChpokReviewBlocks, scope: &BlackChpokRecoveryScope<'_>)
    -> Result<([u8;48], BlackChpokRecoveryJournalHead), BlackChpokAnchorStoreError> {
    let scoped = blackchpok_recovery_scope(genesis, scope).map_err(|_| BlackChpokAnchorStoreError::Scope)?;
    let initial = BlackChpokRecoveryJournal::blackchpok_initial(genesis, scope)
        .map_err(BlackChpokAnchorStoreError::Journal)?;
    Ok((scoped, initial))
}

impl BlackChpokRecoveryAnchorStore {
    /// Explicitly provision a new trusted empty root. Never called by
    /// ordinary recovery. Existing, malformed or nonempty roots are not reset.
    /// Provisioning requires independent operator authorization.
    pub fn blackchpok_initialize(root: &Path, genesis: &BlackChpokReviewBlocks,
        scope: &BlackChpokRecoveryScope<'_>) -> Result<Self, BlackChpokAnchorStoreError> {
        let (scope, initial) = blackchpok_anchor_scope(genesis, scope)?;
        Self::blackchpok_initialize_scoped(root, scope, initial)
    }

    // Internal reuse for separately domain-bound archive anchors.
    pub(super) fn blackchpok_initialize_scoped(root: &Path, scope: [u8;48],
        initial: BlackChpokRecoveryJournalHead) -> Result<Self, BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if scope == [0;48] || initial.revision != 0 || initial.digest == [0;48] {
            return Err(E::Scope);
        }
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_ANCHOR_RECORD_MAX).map_err(E::Directory)?;
        if count != 0 { return Err(E::AlreadyProvisioned); }
        // File 1 is the permanent scope-bound provisioning record.
        let record = blackchpok_anchor_record(scope, initial, initial);
        let sync = blackchpok_store_candidate(&lease.root, 1, &record).map_err(E::Storage)?;
        let tail_digest=digest(&SHA384,&record).as_ref().try_into().expect("SHA-384 width");
        Ok(Self { lease, scope, head: initial, sync, tail_digest, poisoned: false })
    }

    /// Recover the trusted anchor's own append-only records. At least the
    /// independently retained exact floor must appear in the chain. A
    /// complete successor is recovered only from this trusted authority
    /// store, not from the untrusted primary journal. Resync the last exact
    /// record before exposing it, including after an interrupted response.
    /// Missing provisioning, gaps, torn records and wrong scopes fail closed.
    /// A rollback of this entire root to its supplied floor is not detectable.
    pub fn blackchpok_claim(root: &Path, genesis: &BlackChpokReviewBlocks,
        scope: &BlackChpokRecoveryScope<'_>, floor: BlackChpokRecoveryJournalHead)
        -> Result<Self, BlackChpokAnchorStoreError> {
        let (scope, initial) = blackchpok_anchor_scope(genesis, scope)?;
        Self::blackchpok_claim_scoped(root, scope, initial, floor)
    }

    pub(super) fn blackchpok_claim_scoped(root: &Path, scope: [u8;48],
        initial: BlackChpokRecoveryJournalHead, floor: BlackChpokRecoveryJournalHead)
        -> Result<Self, BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if scope == [0;48] || initial.revision != 0 || initial.digest == [0;48] {
            return Err(E::Scope);
        }
        if floor.revision > BLACKCHPOK_RECOVERY_JOURNAL_MAX || floor.digest == [0;48]
            || (floor.revision == 0 && floor != initial) { return Err(E::FloorMismatch); }
        let lease = BlackChpokStorageLease::blackchpok_claim_existing(root).map_err(|e|
            if e.kind()==std::io::ErrorKind::NotFound{E::Unprovisioned}else{E::Io(e.kind())})?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_ANCHOR_RECORD_MAX).map_err(E::Directory)?;
        if count == 0 { return Err(E::Unprovisioned); }
        if count - 1 < floor.revision { return Err(E::FloorMismatch); }
        let first = blackchpok_read_candidate_bounded(&lease.root, 1, BLACKCHPOK_ANCHOR_RECORD_BYTES)
            .map_err(E::Storage)?;
        if first != blackchpok_anchor_record(scope, initial, initial) { return Err(E::Layout); }
        let mut last = first;
        let mut head = initial;
        for index in 2..=count {
            let record = blackchpok_read_candidate_bounded(&lease.root, index, BLACKCHPOK_ANCHOR_RECORD_BYTES)
                .map_err(E::Storage)?;
            head = blackchpok_anchor_decode(scope, head, &record)?;
            if head.revision != index - 1 { return Err(E::Layout); }
            if head.revision == floor.revision && head != floor { return Err(E::FloorMismatch); }
            last = record;
        }
        let sync = blackchpok_resync_candidate(&lease.root, count, &last).map_err(E::Storage)?;
        let tail_digest=digest(&SHA384,&last).as_ref().try_into().expect("SHA-384 width");
        Ok(Self { lease, scope, head, sync, tail_digest, poisoned: false })
    }

    pub(super) fn blackchpok_root(&self) -> &Path { &self.lease.root }

    /// Report actual requested OS synchronization, not physical durability.
    pub fn blackchpok_sync_level(&self) -> Result<BlackChpokCheckpointSync, BlackChpokAnchorStoreError> {
        if self.poisoned { Err(BlackChpokAnchorStoreError::Poisoned) } else { Ok(self.sync) }
    }

    pub fn blackchpok_head(&self, scope: &[u8;48]) -> Result<BlackChpokRecoveryJournalHead, BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if self.poisoned { return Err(E::Poisoned); }
        if &self.scope != scope { return Err(E::Scope); }
        Ok(self.head)
    }

    /// Bounded read-only live check of the exact retained record, not
    /// a complete history scan. Startup still validates the whole chain.
    pub fn blackchpok_verify_retained_tail(&self,scope:&[u8;48])->Result<(),BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        let head=self.blackchpok_head(scope)?;
        let revision=head.revision.checked_add(1).ok_or(E::Layout)?;
        let bytes=blackchpok_read_candidate_bounded(&self.lease.root,revision,BLACKCHPOK_ANCHOR_RECORD_BYTES).map_err(E::Storage)?;
        if digest(&SHA384,&bytes).as_ref()!=self.tail_digest.as_slice(){return Err(E::FloorMismatch);}
        let successor=self.lease.root.join(format!("blackchpok_review_{:016x}.bin",revision+1));
        match std::fs::symlink_metadata(successor){
            Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(()),
            Err(e)=>Err(E::Io(e.kind())),
            Ok(_)=>Err(E::FloorMismatch),
        }
    }

    /// Local exclusive compare-and-set. The trusted caller is responsible
    /// for verifying archive ancestry and the signed recovery confirmation.
    /// No network packet may call this storage operation directly.
    pub fn blackchpok_compare_and_set(&mut self, scope: &[u8;48],
        prior: BlackChpokRecoveryJournalHead, next: BlackChpokRecoveryJournalHead)
        -> Result<(), BlackChpokAnchorStoreError> {
        use BlackChpokAnchorStoreError as E;
        if self.blackchpok_head(scope)? != prior { return Err(E::FloorMismatch); }
        if !blackchpok_anchor_transition(prior, next) { return Err(E::Transition); }
        let record = blackchpok_anchor_record(self.scope, prior, next);
        let sync = match blackchpok_store_candidate(&self.lease.root, next.revision + 1, &record) {
            Ok(sync) => sync,
            Err(error) => { self.poisoned = true; return Err(E::Storage(error)); }
        };
        self.head = next;
        self.sync = sync;
        self.tail_digest=digest(&SHA384,&record).as_ref().try_into().expect("SHA-384 width");
        Ok(())
    }
}

impl BlackChpokRecoveryAnchor for BlackChpokRecoveryAnchorStore {
    fn blackchpok_read_head(&mut self, scope: &[u8;48]) -> Result<BlackChpokRecoveryJournalHead, ()> {
        self.blackchpok_head(scope).map_err(|_| ())
    }

    fn blackchpok_retain_head(&mut self, scope: &[u8;48],
        prior: BlackChpokRecoveryJournalHead, next: BlackChpokRecoveryJournalHead) -> Result<(), ()> {
        self.blackchpok_compare_and_set(scope, prior, next).map_err(|_| ())
    }
}


// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-HISTORY-RETENTION; STATE=IMPLEMENTED_UNVERIFIED
// Reuse the protected recovery anchor CAS. Separate intent and completion
// records fence uncertain local application across process loss.
use super::blackchpok_phase_block_store::{BlackChpokPhaseArchiveFloor,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT};

const BLACKCHPOK_HISTORY_RETENTION_DOMAIN:&[u8]=b"BLACKCHPOK:HISTORY:RETENTION:v1\0";
const BLACKCHPOK_HISTORY_PENDING_DOMAIN:&[u8]=b"BLACKCHPOK:HISTORY:INTENT:v1\0";
const BLACKCHPOK_HISTORY_RETAINED_DOMAIN:&[u8]=b"BLACKCHPOK:HISTORY:RETAINED:v1\0";

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokHistoryReceipt{
    pub revision:u64,
    pub floor:BlackChpokPhaseArchiveFloor,
}

/// Exact recovery classification obtained while all authority leases are
/// held. A failed receipt query is never interpreted as permission to
/// fetch or apply a block.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokHistoryResume{
    Fetch{native_pending:bool},
    Published,
}

/// Trusted host-owned independent commitment store, not a remote API or
/// freshness oracle. Exact receipts must still be independently pinned.
/// Separate physical/administrative failure domains are host requirements.
pub struct BlackChpokHistoryRetention{
    anchor:BlackChpokRecoveryAnchorStore,
    scope:[u8;48],
    config:[u8;48],
    retained:Option<BlackChpokHistoryReceipt>,
    pending:Option<(BlackChpokHistoryReceipt,BlackChpokPhaseArchiveFloor)>,
}

fn blackchpok_history_hash(domain:&[u8],parts:&[&[u8]])->[u8;48]{
    let mut context=aws_lc_rs::digest::Context::new(&SHA384);
    context.update(domain);
    for part in parts{context.update(part);}
    context.finish().as_ref().try_into().expect("SHA-384 width")
}
fn blackchpok_history_scope(config:[u8;48],profile:[u8;48],genesis:BlackChpokPhaseArchiveFloor)
    ->Result<[u8;48],BlackChpokAnchorStoreError>{
    if config==[0;48]||profile==[0;48]||genesis.height!=0||genesis.record_digest==[0;48]{
        return Err(BlackChpokAnchorStoreError::Scope);
    }
    Ok(blackchpok_history_hash(BLACKCHPOK_HISTORY_RETENTION_DOMAIN,&[&config,&profile,&genesis.record_digest]))
}
fn blackchpok_history_stable(receipt:BlackChpokHistoryReceipt)->BlackChpokRecoveryJournalHead{
    BlackChpokRecoveryJournalHead{revision:receipt.revision,
        digest:blackchpok_history_hash(BLACKCHPOK_HISTORY_RETAINED_DOMAIN,
            &[&receipt.revision.to_be_bytes(),&receipt.floor.height.to_be_bytes(),&receipt.floor.record_digest])}
}
fn blackchpok_history_transition(prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor)
    ->Result<(BlackChpokRecoveryJournalHead,BlackChpokHistoryReceipt),BlackChpokAnchorStoreError>{
    use BlackChpokAnchorStoreError as E;
    let count=target.height.checked_sub(prior.floor.height).ok_or(E::Transition)?;
    if !(1..=crate::blackchpok_public_archive::BLACKCHPOK_CATCHUP_MAX_BLOCKS as u64).contains(&count)
        ||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT||target.record_digest==[0;48]
        ||target.record_digest==prior.floor.record_digest{return Err(E::Transition);}
    let revision=prior.revision.checked_add(2).filter(|n|*n<=BLACKCHPOK_RECOVERY_JOURNAL_MAX)
        .ok_or(E::Transition)?;
    let pending=BlackChpokRecoveryJournalHead{revision:revision-1,
        digest:blackchpok_history_hash(BLACKCHPOK_HISTORY_PENDING_DOMAIN,
            &[&blackchpok_history_stable(prior).digest,&target.height.to_be_bytes(),&target.record_digest])};
    Ok((pending,BlackChpokHistoryReceipt{revision,floor:target}))
}
fn blackchpok_history_validate_receipt(genesis:BlackChpokPhaseArchiveFloor,receipt:BlackChpokHistoryReceipt)
    ->Result<(),BlackChpokAnchorStoreError>{
    use BlackChpokAnchorStoreError as E;
    let batches=receipt.revision/2;
    if receipt.revision%2!=0||receipt.revision>BLACKCHPOK_RECOVERY_JOURNAL_MAX
        ||receipt.floor.record_digest==[0;48]||receipt.floor.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT
        ||batches>receipt.floor.height
        ||receipt.floor.height>batches*crate::blackchpok_public_archive::BLACKCHPOK_CATCHUP_MAX_BLOCKS as u64
        ||(receipt.revision==0&&receipt.floor!=genesis){
        return Err(E::FloorMismatch);
    }
    Ok(())
}
fn blackchpok_history_roots(root:&Path,archive:&Path,anchor:&Path)
    ->Result<std::path::PathBuf,BlackChpokAnchorStoreError>{
    use BlackChpokAnchorStoreError as E;
    let checked=|path:&Path|super::blackchpok_checked_root(path).map_err(|e|E::Io(e.kind()));
    let root=checked(root)?;
    let archive=checked(archive)?;
    let anchor=checked(anchor)?;
    let overlap=|a:&Path,b:&Path|a.starts_with(b)||b.starts_with(a);
    if overlap(&root,&archive)||overlap(&root,&anchor)||overlap(&archive,&anchor){return Err(E::Scope);}
    Ok(root)
}
impl BlackChpokHistoryRetention{
    pub fn blackchpok_initialize(root:&Path,archive:&Path,anchor:&Path,config:[u8;48],profile:[u8;48],
        genesis:BlackChpokPhaseArchiveFloor,consent:bool)->Result<Self,BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        if !consent{return Err(E::Scope);}
        let root=blackchpok_history_roots(root,archive,anchor)?;
        let scope=blackchpok_history_scope(config,profile,genesis)?;
        let initial=BlackChpokHistoryReceipt{revision:0,floor:genesis};
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(&root,scope,blackchpok_history_stable(initial))?;
        Ok(Self{anchor,scope,config,retained:Some(initial),pending:None})
    }

    /// Ordinary restart accepts only the externally pinned completed
    /// receipt. An extra intent or successor is not silently adopted.
    pub fn blackchpok_claim(root:&Path,archive:&Path,anchor:&Path,config:[u8;48],profile:[u8;48],
        genesis:BlackChpokPhaseArchiveFloor,expected:BlackChpokHistoryReceipt)->Result<Self,BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        let root=blackchpok_history_roots(root,archive,anchor)?;
        std::fs::symlink_metadata(root.join(super::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Io(e.kind()))?;
        let scope=blackchpok_history_scope(config,profile,genesis)?;
        blackchpok_history_validate_receipt(genesis,expected)?;
        let initial=blackchpok_history_stable(BlackChpokHistoryReceipt{revision:0,floor:genesis});
        let exact=blackchpok_history_stable(expected);
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&root,scope,initial,exact)?;
        if anchor.blackchpok_head(&scope)?!=exact{return Err(E::FloorMismatch);}
        Ok(Self{anchor,scope,config,retained:Some(expected),pending:None})
    }

    pub(crate) fn blackchpok_check_peer_root(&self,root:&Path)->std::io::Result<()>{
        if !root.is_absolute(){return Err(std::io::ErrorKind::InvalidInput.into());}
        let root=root.canonicalize()?;
        let owned=&self.anchor.lease.root;
        if root.starts_with(owned)||owned.starts_with(&root){return Err(std::io::ErrorKind::PermissionDenied.into());}
        Ok(())
    }

    pub fn blackchpok_receipt(&self,config:[u8;48])->Result<BlackChpokHistoryReceipt,BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        if config!=self.config{return Err(E::Scope);}
        let receipt=self.retained.ok_or(E::Poisoned)?;
        if self.anchor.blackchpok_head(&self.scope)?!=blackchpok_history_stable(receipt){return Err(E::FloorMismatch);}
        Ok(receipt)
    }
    pub fn blackchpok_verify_retained_tail(&self,config:[u8;48])->Result<(),BlackChpokAnchorStoreError>{
        self.blackchpok_receipt(config)?;
        self.anchor.blackchpok_verify_retained_tail(&self.scope)
    }
    /// Check the observer's exact predecessor and the actual retained
    /// intent BEFORE any local application, including an explicit resume.
    /// A caller-supplied pending flag alone is never authority.
    pub fn blackchpok_check_apply(&self,config:[u8;48],prior:BlackChpokPhaseArchiveFloor,
        target:BlackChpokPhaseArchiveFloor,resume:bool)->Result<(),BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        if config!=self.config{return Err(E::Scope);}
        self.anchor.blackchpok_verify_retained_tail(&self.scope)?;
        if resume{
            let (receipt,pinned)=self.pending.ok_or(E::Poisoned)?;
            if self.retained.is_some()||receipt.floor!=prior||pinned!=target{return Err(E::FloorMismatch);}
            let (pending,_)=blackchpok_history_transition(receipt,target)?;
            if self.anchor.blackchpok_head(&self.scope)?!=pending{return Err(E::FloorMismatch);}
        }else{
            let receipt=self.blackchpok_receipt(config)?;
            if self.pending.is_some()||receipt.floor!=prior{return Err(E::FloorMismatch);}
            blackchpok_history_transition(receipt,target)?;
        }
        Ok(())
    }
    /// Persist intent before invoking any possibly committing local API.
    pub fn blackchpok_begin(&mut self,config:[u8;48],target:BlackChpokPhaseArchiveFloor)
        ->Result<(),BlackChpokAnchorStoreError>{
        let prior=self.blackchpok_receipt(config)?;
        let (pending,_)=blackchpok_history_transition(prior,target)?;
        self.retained=None;
        self.anchor.blackchpok_compare_and_set(&self.scope,blackchpok_history_stable(prior),pending)?;
        self.pending=Some((prior,target));
        Ok(())
    }
    /// The trusted local host must supply the exact independently
    /// verified committed floor, not a peer-supplied assertion.
    pub fn blackchpok_complete(&mut self,observed:BlackChpokPhaseArchiveFloor)
        ->Result<BlackChpokHistoryReceipt,BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        let (prior,target)=self.pending.ok_or(E::Poisoned)?;
        if observed!=target{return Err(E::FloorMismatch);}
        let (pending,next)=blackchpok_history_transition(prior,target)?;
        self.anchor.blackchpok_compare_and_set(&self.scope,pending,blackchpok_history_stable(next))?;
        self.pending=None;
        self.retained=Some(next);
        self.blackchpok_receipt(self.config)
    }

    // Reopen only the externally pinned intent or its one exact
    // completion. Keep the authority lease across subsequent verification.
    fn blackchpok_open_transition(root:&Path,archive:&Path,anchor:&Path,config:[u8;48],profile:[u8;48],
        genesis:BlackChpokPhaseArchiveFloor,prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor)
        ->Result<(Self,BlackChpokHistoryReceipt),BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        let root=blackchpok_history_roots(root,archive,anchor)?;
        for path in [root.as_path(),archive,anchor]{
            super::blackchpok_require_existing_root(path).map_err(|e|E::Io(e.kind()))?;
        }
        let scope=blackchpok_history_scope(config,profile,genesis)?;
        blackchpok_history_validate_receipt(genesis,prior)?;
        let (pending,next)=blackchpok_history_transition(prior,target)?;
        let initial=blackchpok_history_stable(BlackChpokHistoryReceipt{revision:0,floor:genesis});
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&root,scope,initial,pending)?;
        let observed=anchor.blackchpok_head(&scope)?;
        let complete=blackchpok_history_stable(next);
        let (retained,pending)=if observed==pending{(None,Some((prior,target)))}
            else if observed==complete{(Some(next),None)}
            else{return Err(E::FloorMismatch);};
        Ok((Self{anchor,scope,config,retained,pending},next))
    }

    /// Admit an exact pending native intent only if both canonical
    /// stores still independently replay at the pinned predecessor.
    /// Retain all leases; the caller may apply only this target, once.
    /// A completed intent or any partial local publication is rejected.
    pub fn blackchpok_claim_pending_prior(root:&Path,archive:&Path,anchor:&Path,
        config:[u8;48],profile:[u8;48],genesis:BlackChpokReviewBlocks,
        prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor)
        ->Result<(Self,crate::blackchpok_public_archive::BlackChpokPublicObserver),BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        use super::blackchpok_phase_block_store::BlackChpokPhaseBlockStore;
        use crate::blackchpok_public_archive::BlackChpokPublicObserver;
        if prior.floor.height.checked_add(1)!=Some(target.height){return Err(E::Scope);}
        let genesis_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
            BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Scope)?);
        let (retention,_)=Self::blackchpok_open_transition(root,archive,anchor,config,profile,genesis_floor,prior,target)?;
        if retention.pending!=Some((prior,target)){return Err(E::FloorMismatch);}
        let observer=BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,genesis,prior.floor)
            .map_err(|_|E::FloorMismatch)?;
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
            observer.blackchpok_identity().map_err(|_|E::FloorMismatch)?)!=prior.floor{return Err(E::FloorMismatch);}
        Ok((retention,observer))
    }

    /// Resume the exact independently retained supervisor intent.
    /// Under the native journal and archive leases, distinguish the
    /// unchanged predecessor, a published successor with pending native
    /// CAS, and the completed native receipt. Never retry a mutation.
    /// Only the explicit Fetch variant authorizes a read-only exchange.
    pub(crate) fn blackchpok_claim_resume_transition(root:&Path,archive:&Path,anchor:&Path,
        config:[u8;48],profile:[u8;48],genesis:BlackChpokReviewBlocks,
        prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor)
        ->Result<(Self,crate::blackchpok_public_archive::BlackChpokPublicObserver,BlackChpokHistoryResume),BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        use super::blackchpok_phase_block_store::BlackChpokPhaseBlockStore;
        use crate::blackchpok_public_archive::BlackChpokPublicObserver;
        let genesis_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
            BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Scope)?);
        let root=blackchpok_history_roots(root,archive,anchor)?;
        for path in [root.as_path(),archive,anchor]{
            super::blackchpok_require_existing_root(path).map_err(|e|E::Io(e.kind()))?;
        }
        let scope=blackchpok_history_scope(config,profile,genesis_floor)?;
        blackchpok_history_validate_receipt(genesis_floor,prior)?;
        let (intent,next)=blackchpok_history_transition(prior,target)?;
        let initial=blackchpok_history_stable(BlackChpokHistoryReceipt{revision:0,floor:genesis_floor});
        let stable=blackchpok_history_stable(prior);
        let pin=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&root,scope,initial,stable)?;
        let observed=pin.blackchpok_head(&scope)?;
        let complete=blackchpok_history_stable(next);
        if observed!=stable&&observed!=intent&&observed!=complete{return Err(E::FloorMismatch);}
        let observer=if observed==intent{
            BlackChpokPublicObserver::blackchpok_resume_public_transition(archive,anchor,genesis,prior.floor,target)
        }else{
            let expected=if observed==stable{prior.floor}else{target};
            BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,genesis,expected)
        }.map_err(|_|E::FloorMismatch)?;
        let floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
            observer.blackchpok_identity().map_err(|_|E::FloorMismatch)?);
        // Even an already completed native receipt must be bound to the
        // exact independently retained predecessor, not just the target.
        if observer.blackchpok_floor_at(prior.floor.height).map_err(|_|E::FloorMismatch)?!=prior.floor{
            return Err(E::FloorMismatch);
        }
        let mut retention=Self{anchor:pin,scope,config,
            retained:if observed==stable{Some(prior)}else if observed==complete{Some(next)}else{None},
            pending:(observed==intent).then_some((prior,target))};
        if floor==prior.floor&&observed!=complete{
            return Ok((retention,observer,BlackChpokHistoryResume::Fetch{native_pending:observed==intent}));
        }
        if floor!=target||observed==stable{return Err(E::FloorMismatch);}
        if observed==intent{retention.blackchpok_complete(target)?;}
        if retention.blackchpok_receipt(config)?!=next{return Err(E::FloorMismatch);}
        Ok((retention,observer,BlackChpokHistoryResume::Published))
    }

    /// Recover an independently pinned intent, never a disk-selected head.
    /// With no bundles, verify the completed archive and repair only the
    /// missing completion CAS. With bundles, resume only an unchanged
    /// prior archive. Partial publication remains fenced.
    /// Both local archive leases and the retention lease remain held.
    pub fn blackchpok_recover_verified(root:&Path,archive:&Path,anchor:&Path,config:[u8;48],profile:[u8;48],
        genesis:BlackChpokReviewBlocks,prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor,
        bundles:Option<&[Vec<u8>]>,consent:bool)
        ->Result<(Self,crate::blackchpok_public_archive::BlackChpokPublicObserver),BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        use super::blackchpok_phase_block_store::BlackChpokPhaseBlockStore;
        use crate::blackchpok_public_archive::BlackChpokPublicObserver;
        if !consent{return Err(E::Scope);}
        let genesis_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
            BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Scope)?);
        let (mut retention,next)=Self::blackchpok_open_transition(root,archive,anchor,config,profile,
            genesis_floor,prior,target)?;
        let pending=retention.pending.is_some();
        if !pending&&bundles.is_some(){return Err(E::FloorMismatch);}
        let mut observer=if bundles.is_some(){
            BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,genesis,prior.floor)
        }else{
            BlackChpokPublicObserver::blackchpok_recover_public_target(
                archive,anchor,genesis,prior.floor,target,pending)
        }.map_err(|_|E::FloorMismatch)?;
        if observer.blackchpok_floor_at(prior.floor.height).map_err(|_|E::FloorMismatch)?!=prior.floor{
            return Err(E::FloorMismatch);
        }
        if let Some(bundles)=bundles{
            observer.blackchpok_catch_up(target,bundles).map_err(|_|E::FloorMismatch)?;
        }
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
            observer.blackchpok_identity().map_err(|_|E::FloorMismatch)?)!=target{
            return Err(E::FloorMismatch);
        }
        if pending{retention.blackchpok_complete(target)?;}
        if retention.blackchpok_receipt(config)?!=next{return Err(E::FloorMismatch);}
        retention.anchor.blackchpok_sync_level()?;
        Ok((retention,observer))
    }

    /// Trusted supervisor recovery of a separately retained native
    /// consumer. The supervisor retains its own lease throughout the
    /// native verification callback. Never acquire the native root as
    /// the supervisor, never use a remote acknowledgement as authority.
    /// A completed supervisor permits only a native read/verification;
    /// the callback must not resume a mutation in that case.
    pub fn blackchpok_recover_supervised(root:&Path,native_root:&Path,archive:&Path,anchor:&Path,
        config:[u8;48],profile:[u8;48],genesis:BlackChpokPhaseArchiveFloor,
        prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor,consent:bool,
        verify:impl FnOnce(BlackChpokHistoryReceipt,bool)->Result<(),()>)
        ->Result<Self,BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        if !consent||prior.floor.height.checked_add(1)!=Some(target.height){return Err(E::Scope);}
        let root=blackchpok_history_roots(root,archive,anchor)?;
        let native=blackchpok_history_roots(native_root,archive,anchor)?;
        if root.starts_with(&native)||native.starts_with(&root){return Err(E::Scope);}
        super::blackchpok_require_existing_root(&native).map_err(|e|E::Io(e.kind()))?;
        let (mut retention,next)=Self::blackchpok_open_transition(&root,archive,anchor,config,profile,
            genesis,prior,target)?;
        let pending=retention.pending.is_some();
        verify(next,pending).map_err(|_|E::FloorMismatch)?;
        if pending{retention.blackchpok_complete(target)?;}
        if retention.blackchpok_receipt(config)?!=next{return Err(E::FloorMismatch);}
        retention.anchor.blackchpok_sync_level()?;
        Ok(retention)
    }
}

// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TRANSPORT-PIN-RETENTION; STATE=IMPLEMENTED_UNVERIFIED
// Reuse the existing scoped anchor store for the TLS review owner's exact
// signed pin record digest. Authority-side storage, not authentication,
// signing, a remote API or operational admission.
const BLACKCHPOK_TRANSPORT_PIN_SCOPE_DOMAIN:&[u8]=b"BLACKCHPOK:TRANSPORT:PIN-RETENTION:SCOPE:v1\0";
const BLACKCHPOK_TRANSPORT_PIN_INITIAL_DOMAIN:&[u8]=b"BLACKCHPOK:TRANSPORT:PIN-RETENTION:INITIAL:v1\0";

/// Trusted caller validates the complete signed pin record before CAS,
/// holds primary storage ownership and independently retains exact receipts.
/// Only Linux/macOS file+directory synchronization; no file-only fallback
/// or physical power-loss claim. Administrative separation is external.
pub struct BlackChpokTransportPinRetention {
    anchor:BlackChpokRecoveryAnchorStore,
    scope:[u8;48],
    initial:BlackChpokRecoveryJournalHead,
}
fn blackchpok_transport_pin_scope(network:[u8;32],policy:[u8;32],
    authority:&[u8;crate::BLACKCHPOK_ML_DSA_PUBLIC_BYTES])
    ->Result<([u8;48],BlackChpokRecoveryJournalHead),BlackChpokAnchorStoreError>{
    use BlackChpokAnchorStoreError as E;
    if network==[0;32]||policy==[0;32]||authority.iter().all(|&b|b==0){return Err(E::Scope);}
    let scope=blackchpok_history_hash(BLACKCHPOK_TRANSPORT_PIN_SCOPE_DOMAIN,&[&network,&policy,authority]);
    let initial=BlackChpokRecoveryJournalHead{revision:0,
        digest:blackchpok_history_hash(BLACKCHPOK_TRANSPORT_PIN_INITIAL_DOMAIN,&[&scope])};
    Ok((scope,initial))
}
fn blackchpok_transport_pin_root(root:&Path,primary:&Path)->Result<std::path::PathBuf,BlackChpokAnchorStoreError>{
    use BlackChpokAnchorStoreError as E;
    if !cfg!(any(target_os="linux",target_os="macos")){return Err(E::Io(io::ErrorKind::Unsupported));}
    let root=super::blackchpok_checked_root(root).map_err(|e|E::Io(e.kind()))?;
    let primary=super::blackchpok_checked_root(primary).map_err(|e|E::Io(e.kind()))?;
    if root.starts_with(&primary)||primary.starts_with(&root){return Err(E::Scope);}
    Ok(root)
}
impl BlackChpokTransportPinRetention{
    pub fn blackchpok_initialize(root:&Path,primary:&Path,network:[u8;32],policy:[u8;32],
        authority:&[u8;crate::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],consent:bool)
        ->Result<Self,BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        if !consent{return Err(E::Scope);}
        let root=blackchpok_transport_pin_root(root,primary)?;
        let (scope,initial)=blackchpok_transport_pin_scope(network,policy,authority)?;
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(&root,scope,initial)?;
        let out=Self{anchor,scope,initial};
        out.blackchpok_head()?;
        Ok(out)
    }
    /// No implicit provisioning or adoption of a newer suffix. Require
    /// the separately retained exact current receipt, including digest.
    pub fn blackchpok_claim(root:&Path,primary:&Path,network:[u8;32],policy:[u8;32],
        authority:&[u8;crate::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
        expected:Option<BlackChpokRecoveryJournalHead>)->Result<Self,BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        let root=blackchpok_transport_pin_root(root,primary)?;
        super::blackchpok_require_existing_root(&root).map_err(|e|E::Io(e.kind()))?;
        let (scope,initial)=blackchpok_transport_pin_scope(network,policy,authority)?;
        if expected.is_some_and(|head|head.revision==0){return Err(E::FloorMismatch);}
        let exact=expected.unwrap_or(initial);
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&root,scope,initial,exact)?;
        let out=Self{anchor,scope,initial};
        if out.blackchpok_head()?!=expected{return Err(E::FloorMismatch);}
        Ok(out)
    }
    pub fn blackchpok_head(&self)->Result<Option<BlackChpokRecoveryJournalHead>,BlackChpokAnchorStoreError>{
        if self.anchor.blackchpok_sync_level()?!=BlackChpokCheckpointSync::FileAndDirectorySynced{
            return Err(BlackChpokAnchorStoreError::Io(io::ErrorKind::Unsupported));
        }
        let head=self.anchor.blackchpok_head(&self.scope)?;
        Ok(if head==self.initial{None}else{Some(head)})
    }
    /// Consecutive revisions only; volatile TLS fixture policy unchanged.
    /// Failed writes poison the underlying store; never retry blindly.
    pub fn blackchpok_compare_and_set(&mut self,prior:Option<BlackChpokRecoveryJournalHead>,
        next:BlackChpokRecoveryJournalHead)->Result<(),BlackChpokAnchorStoreError>{
        use BlackChpokAnchorStoreError as E;
        if self.blackchpok_head()?!=prior{return Err(E::FloorMismatch);}
        self.anchor.blackchpok_compare_and_set(&self.scope,prior.unwrap_or(self.initial),next)?;
        if self.blackchpok_head()?!=Some(next){return Err(E::FloorMismatch);}
        Ok(())
    }
}

#[cfg(test)]
mod blackchpok_history_apply_integrity_tests{
    use super::*;
    #[test]
    fn blackchpok_history_apply_requires_actual_intent_and_exact_prior(){
        use crate::blackchpok_storage_lease::blackchpok_tests::BlackChpokTestRoot;
        let root=BlackChpokTestRoot::blackchpok_new();
        let archive=BlackChpokTestRoot::blackchpok_new();
        let authority=BlackChpokTestRoot::blackchpok_new();
        let genesis=BlackChpokPhaseArchiveFloor{height:0,record_digest:[1;48]};
        let target=BlackChpokPhaseArchiveFloor{height:1,record_digest:[2;48]};
        let wrong=BlackChpokPhaseArchiveFloor{height:0,record_digest:[9;48]};
        let config=[3;48];
        let mut retention=BlackChpokHistoryRetention::blackchpok_initialize(&root.0,&archive.0,&authority.0,
            config,[4;48],genesis,true).unwrap();
        assert!(retention.blackchpok_check_apply(config,genesis,target,true).is_err());
        assert!(retention.blackchpok_check_apply(config,wrong,target,false).is_err());
        assert!(retention.blackchpok_check_apply(config,genesis,target,false).is_ok());
        let path=root.0.join("blackchpok_review_0000000000000001.bin");
        let exact=std::fs::read(&path).unwrap();
        std::fs::write(&path,b"changed authority").unwrap();
        assert!(retention.blackchpok_verify_retained_tail(config).is_err());
        assert!(retention.blackchpok_check_apply(config,genesis,target,false).is_err());
        std::fs::write(&path,exact).unwrap();
        assert!(retention.blackchpok_verify_retained_tail(config).is_ok());
        retention.blackchpok_begin(config,target).unwrap();
        assert!(retention.blackchpok_check_apply(config,genesis,target,false).is_err());
        assert!(retention.blackchpok_check_apply(config,wrong,target,true).is_err());
        assert!(retention.blackchpok_check_apply([8;48],genesis,target,true).is_err());
        assert!(retention.blackchpok_check_apply(config,genesis,target,true).is_ok());
        retention.blackchpok_complete(target).unwrap();
        assert!(retention.blackchpok_check_apply(config,genesis,target,true).is_err());
    }
}

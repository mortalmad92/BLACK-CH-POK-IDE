//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ADAPTIVE-ARCHIVE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: immutable bounded multi-block archive segments with independently retained heads.
//! INVARIANT: exact canonical bundles, no rewriting accepted segments, no implicit latest.
//! BOUNDARY: protected local root, trusted external retention and shared resource gate;
//! auxiliary archive, not the authoritative consensus store or USB migration format.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::{io,path::Path};
use aws_lc_rs::digest::{digest,SHA384};
use blackchpok_chain_core::{
    blackchpok_chain_replay::BLACKCHPOK_REPLAY_MAX_BYTES,
    blackchpok_checkpoint_store::{blackchpok_store_candidate,blackchpok_read_candidate_bounded,
        blackchpok_resync_candidate,BlackChpokCheckpointError,BlackChpokCheckpointSync}};
use super::{BlackChpokStorageLease,BlackChpokRevisionError,blackchpok_candidate_count,blackchpok_checked_root,
    blackchpok_recovery_anchor_store::BlackChpokRecoveryAnchorStore,
    blackchpok_recovery_journal::BlackChpokRecoveryJournalHead,
    blackchpok_phase_block_store::{BlackChpokPhaseArchiveFloor,BlackChpokPhaseBlockStore,BlackChpokPhaseBlockIdentity,
        blackchpok_phase_record,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT}};
use crate::{blackchpok_public_archive::{BlackChpokPublicObserver,BlackChpokPublicBundle,
    BlackChpokPublicError,BLACKCHPOK_PUBLIC_MAX_BYTES},
    blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLane,BlackChpokResourceError,BlackChpokResourceLease},
    blackchpok_review_block::{BlackChpokReviewBlocks,BlackChpokPhaseReview},
};

const BLACKCHPOK_SEGMENT_DOMAIN:&[u8]=b"BLACKCHPOK:ADAPTIVE:SEGMENT:v1\0";
const BLACKCHPOK_SEGMENT_GENESIS:&[u8]=b"BLACKCHPOK:ADAPTIVE:GENESIS:v1\0";
const BLACKCHPOK_SEGMENT_HEADER:usize=BLACKCHPOK_SEGMENT_DOMAIN.len()+48+48+56+56+1;
pub const BLACKCHPOK_SEGMENT_MAX_BLOCKS:usize=4;
// Remain within the existing checkpoint adapter's absolute capacity.
pub const BLACKCHPOK_SEGMENT_MAX_BYTES:usize=if BLACKCHPOK_REPLAY_MAX_BYTES<8*1024*1024{
    BLACKCHPOK_REPLAY_MAX_BYTES
}else{8*1024*1024};
pub const BLACKCHPOK_SEGMENT_WORK_BYTES:usize=3*BLACKCHPOK_SEGMENT_MAX_BYTES
    +BLACKCHPOK_SEGMENT_MAX_BLOCKS*BLACKCHPOK_PUBLIC_MAX_BYTES;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokAdaptiveError{
    Scope,Layout,Budget,Conflict,Poisoned,Retention,Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),Storage(BlackChpokCheckpointError),
    Archive(BlackChpokPublicError),Resources(BlackChpokResourceError),
}
use BlackChpokAdaptiveError as E;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokAdaptiveHead{
    pub revision:u64,pub floor:BlackChpokPhaseArchiveFloor,pub digest:[u8;48],
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokAdaptiveReceipt{
    pub head:BlackChpokAdaptiveHead,pub bytes:u64,pub sync:BlackChpokCheckpointSync,
}
struct BlackChpokSegmentIndex{
    prior:BlackChpokAdaptiveHead,next:BlackChpokAdaptiveHead,
}
pub struct BlackChpokAdaptiveArchive{
    lease:BlackChpokStorageLease,genesis:BlackChpokPhaseArchiveFloor,head:BlackChpokAdaptiveHead,
    index:Vec<BlackChpokSegmentIndex>,used:u64,budget:u64,poisoned:bool,
}
fn blackchpok_segment_hash(bytes:&[u8])->[u8;48]{
    digest(&SHA384,bytes).as_ref().try_into().expect("SHA-384 width")
}
fn blackchpok_segment_initial(genesis:BlackChpokPhaseArchiveFloor)->Result<BlackChpokAdaptiveHead,E>{
    if genesis.height!=0||genesis.record_digest==[0;48]{return Err(E::Scope);}
    let mut bytes=BLACKCHPOK_SEGMENT_GENESIS.to_vec();bytes.extend_from_slice(&genesis.record_digest);
    Ok(BlackChpokAdaptiveHead{revision:0,floor:genesis,digest:blackchpok_segment_hash(&bytes)})
}
fn blackchpok_segment_put_floor(bytes:&mut Vec<u8>,floor:BlackChpokPhaseArchiveFloor){
    bytes.extend_from_slice(&floor.height.to_be_bytes());bytes.extend_from_slice(&floor.record_digest);
}
fn blackchpok_segment_take<'a>(bytes:&mut &'a [u8],n:usize)->Result<&'a [u8],E>{
    if n>bytes.len(){return Err(E::Layout);}
    let (part,rest)=bytes.split_at(n);*bytes=rest;Ok(part)
}
fn blackchpok_segment_floor(bytes:&mut &[u8])->Result<BlackChpokPhaseArchiveFloor,E>{
    Ok(BlackChpokPhaseArchiveFloor{
        height:u64::from_be_bytes(blackchpok_segment_take(bytes,8)?.try_into().map_err(|_|E::Layout)?),
        record_digest:blackchpok_segment_take(bytes,48)?.try_into().map_err(|_|E::Layout)?,
    })
}
fn blackchpok_segment_count(prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor)
    ->Result<usize,E>{
    let count=target.height.checked_sub(prior.height).ok_or(E::Scope)?;
    if count==0||count>BLACKCHPOK_SEGMENT_MAX_BLOCKS as u64
        ||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT||target.record_digest==[0;48]{return Err(E::Scope);}
    Ok(count as usize)
}
fn blackchpok_segment_encode(genesis:BlackChpokPhaseArchiveFloor,prior:BlackChpokAdaptiveHead,
    target:BlackChpokPhaseArchiveFloor,bundles:&[Vec<u8>])->Result<Vec<u8>,E>{
    let count=blackchpok_segment_count(prior.floor,target)?;
    if bundles.len()!=count{return Err(E::Layout);}
    let mut size=BLACKCHPOK_SEGMENT_HEADER;
    for bundle in bundles{
        if bundle.is_empty()||bundle.len()>BLACKCHPOK_PUBLIC_MAX_BYTES{return Err(E::Layout);}
        size=size.checked_add(4+bundle.len()).ok_or(E::Budget)?;
    }
    if size>BLACKCHPOK_SEGMENT_MAX_BYTES{return Err(E::Budget);}
    let mut bytes=Vec::new();bytes.try_reserve_exact(size).map_err(|_|E::Budget)?;
    bytes.extend_from_slice(BLACKCHPOK_SEGMENT_DOMAIN);
    bytes.extend_from_slice(&genesis.record_digest);bytes.extend_from_slice(&prior.digest);
    blackchpok_segment_put_floor(&mut bytes,prior.floor);blackchpok_segment_put_floor(&mut bytes,target);
    bytes.push(count as u8);
    for bundle in bundles{
        bytes.extend_from_slice(&(bundle.len() as u32).to_be_bytes());bytes.extend_from_slice(bundle);
    }
    Ok(bytes)
}
fn blackchpok_segment_decode<'a>(genesis:BlackChpokPhaseArchiveFloor,prior:BlackChpokAdaptiveHead,
    bytes:&'a [u8])->Result<(BlackChpokAdaptiveHead,Vec<&'a [u8]>),E>{
    if bytes.len()>BLACKCHPOK_SEGMENT_MAX_BYTES{return Err(E::Budget);}
    let mut rest=bytes;
    if blackchpok_segment_take(&mut rest,BLACKCHPOK_SEGMENT_DOMAIN.len())?!=BLACKCHPOK_SEGMENT_DOMAIN
        ||blackchpok_segment_take(&mut rest,48)?!=genesis.record_digest
        ||blackchpok_segment_take(&mut rest,48)?!=prior.digest
        ||blackchpok_segment_floor(&mut rest)?!=prior.floor{return Err(E::Scope);}
    let target=blackchpok_segment_floor(&mut rest)?;
    let count=blackchpok_segment_count(prior.floor,target)?;
    if usize::from(blackchpok_segment_take(&mut rest,1)?[0])!=count{return Err(E::Layout);}
    let mut bundles=Vec::with_capacity(count);
    for _ in 0..count{
        let size=u32::from_be_bytes(blackchpok_segment_take(&mut rest,4)?.try_into().map_err(|_|E::Layout)?) as usize;
        if size==0||size>BLACKCHPOK_PUBLIC_MAX_BYTES{return Err(E::Layout);}
        let bundle=blackchpok_segment_take(&mut rest,size)?;
        BlackChpokPublicBundle::blackchpok_decode(bundle).map_err(E::Archive)?;
        bundles.push(bundle);
    }
    if !rest.is_empty(){return Err(E::Layout);}
    let revision=prior.revision.checked_add(1).ok_or(E::Budget)?;
    Ok((BlackChpokAdaptiveHead{revision,floor:target,digest:blackchpok_segment_hash(bytes)},bundles))
}
impl BlackChpokAdaptiveArchive{
    /// Explicit provisioning. The external authority retains initial head;
    /// an empty directory is never automatically treated as a new archive.
    pub fn blackchpok_initialize(root:&Path,genesis:BlackChpokPhaseArchiveFloor,budget:u64,
        consent:bool,retain:impl FnOnce(BlackChpokAdaptiveHead)->Result<(),()>)->Result<Self,E>{
        if !consent{return Err(E::Scope);}
        if budget<BLACKCHPOK_SEGMENT_HEADER as u64{return Err(E::Budget);}
        let head=blackchpok_segment_initial(genesis)?;
        let lease=BlackChpokStorageLease::blackchpok_claim(root).map_err(|e|E::Io(e.kind()))?;
        if blackchpok_candidate_count(&lease.root,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT).map_err(E::Directory)?!=0{
            return Err(E::Conflict);
        }
        retain(head).map_err(|_|E::Retention)?;
        Ok(Self{lease,genesis,head,index:Vec::new(),used:0,budget,poisoned:false})
    }
    /// Full structural and digest-chain verification against the exact
    /// externally retained head. This is not consensus replay. Never trust
    /// the last filename, never accept an unretained suffix automatically.
    pub fn blackchpok_open(root:&Path,genesis:BlackChpokPhaseArchiveFloor,budget:u64,
        expected:BlackChpokAdaptiveHead,gate:&BlackChpokResourceGate)->Result<Self,E>{
        Self::blackchpok_open_prefix(root,genesis,budget,expected,gate,false,BlackChpokResourceLane::Optional)
    }
    fn blackchpok_open_prefix(root:&Path,genesis:BlackChpokPhaseArchiveFloor,budget:u64,
        expected:BlackChpokAdaptiveHead,gate:&BlackChpokResourceGate,recover:bool,lane:BlackChpokResourceLane)->Result<Self,E>{
        if budget<BLACKCHPOK_SEGMENT_HEADER as u64||expected.revision>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT{
            return Err(E::Budget);
        }
        let reservation=gate.blackchpok_reserve(lane,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let lease=BlackChpokStorageLease::blackchpok_claim_existing(root).map_err(|e|E::Io(e.kind()))?;
        let count=blackchpok_candidate_count(&lease.root,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT).map_err(E::Directory)?;
        let required=expected.revision.checked_add(u64::from(recover)).ok_or(E::Budget)?;
        if count!=required{return Err(E::Conflict);}
        let mut head=blackchpok_segment_initial(genesis)?;let mut used=0u64;let mut index=Vec::new();
        index.try_reserve_exact(expected.revision as usize).map_err(|_|E::Budget)?;
        for revision in 1..=expected.revision{
            reservation.blackchpok_check().map_err(E::Resources)?;
            let bytes=blackchpok_read_candidate_bounded(&lease.root,revision,BLACKCHPOK_SEGMENT_MAX_BYTES).map_err(E::Storage)?;
            used=used.checked_add(bytes.len() as u64).ok_or(E::Budget)?;
            if used>budget{return Err(E::Budget);}
            let (next,_)=blackchpok_segment_decode(genesis,head,&bytes)?;
            if next.revision!=revision{return Err(E::Layout);}
            index.push(BlackChpokSegmentIndex{prior:head,next});head=next;
        }
        if head!=expected{return Err(E::Conflict);}
        reservation.blackchpok_check().map_err(E::Resources)?;
        Ok(Self{lease,genesis,head,index,used,budget,poisoned:false})
    }
    pub fn blackchpok_head(&self)->Result<BlackChpokAdaptiveHead,E>{
        if self.poisoned{Err(E::Poisoned)}else{Ok(self.head)}
    }
    pub fn blackchpok_used_bytes(&self)->Result<u64,E>{self.blackchpok_head()?;Ok(self.used)}
    /// Append one sealed segment from the independently verified source.
    /// No preallocation, no rewriting previous bytes. Caller supplies a
    /// fresh available-byte observation; logical budget excludes FS overhead.
    pub fn blackchpok_append(&mut self,source:&BlackChpokPublicObserver,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate,available:u64,retain:impl FnOnce(BlackChpokAdaptiveHead)->Result<(),()>)
        ->Result<BlackChpokAdaptiveReceipt,E>{
        let prior=self.blackchpok_head()?;
        blackchpok_segment_count(prior.floor,target)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        if source.blackchpok_floor_at(0).map_err(E::Archive)?!=self.genesis
            ||source.blackchpok_floor_at(prior.floor.height).map_err(E::Archive)?!=prior.floor
            ||source.blackchpok_floor_at(target.height).map_err(E::Archive)?!=target{return Err(E::Scope);}
        let bundles=source.blackchpok_export_range(prior.floor,target.height).map_err(E::Archive)?;
        self.blackchpok_commit_verified(target,&bundles,&reservation,available,retain)
    }
    // Only called after exact source or canonical execution validation.
    fn blackchpok_commit_verified(&mut self,target:BlackChpokPhaseArchiveFloor,bundles:&[Vec<u8>],
        reservation:&BlackChpokResourceLease<'_>,available:u64,
        retain:impl FnOnce(BlackChpokAdaptiveHead)->Result<(),()>)->Result<BlackChpokAdaptiveReceipt,E>{
        let prior=self.blackchpok_head()?;
        if blackchpok_candidate_count(&self.lease.root,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT).map_err(E::Directory)?!=prior.revision{
            return Err(E::Conflict);
        }
        // The in-memory head is not proof that the last on-disk segment
        // is still intact. Fence a changed predecessor before publishing.
        reservation.blackchpok_check().map_err(E::Resources)?;
        self.blackchpok_validate_append_base(prior)?;
        let bytes=blackchpok_segment_encode(self.genesis,prior,target,bundles)?;
        let (next,_)=blackchpok_segment_decode(self.genesis,prior,&bytes)?;
        let size=bytes.len() as u64;let used=self.used.checked_add(size).ok_or(E::Budget)?;
        if used>self.budget||size>available{return Err(E::Budget);}
        self.index.try_reserve(1).map_err(|_|E::Budget)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        self.poisoned=true;
        blackchpok_store_candidate(&self.lease.root,next.revision,&bytes).map_err(E::Storage)?;
        let sync=blackchpok_resync_candidate(&self.lease.root,next.revision,&bytes).map_err(E::Storage)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        retain(next).map_err(|_|E::Retention)?;
        self.index.push(BlackChpokSegmentIndex{prior,next});self.head=next;self.used=used;self.poisoned=false;
        Ok(BlackChpokAdaptiveReceipt{head:next,bytes:size,sync})
    }
    fn blackchpok_validate_append_base(&self,prior:BlackChpokAdaptiveHead)->Result<(),E>{
        if self.index.len() as u64!=prior.revision{return Err(E::Conflict);}
        if prior.revision==0{
            return if prior==blackchpok_segment_initial(self.genesis)?{Ok(())}else{Err(E::Conflict)};
        }
        let entry=self.index.last().ok_or(E::Conflict)?;
        if entry.next!=prior{return Err(E::Conflict);}
        let bytes=blackchpok_read_candidate_bounded(&self.lease.root,prior.revision,BLACKCHPOK_SEGMENT_MAX_BYTES)
            .map_err(E::Storage)?;
        let (next,_)=blackchpok_segment_decode(self.genesis,entry.prior,&bytes)?;
        if next!=prior{return Err(E::Conflict);}
        Ok(())
    }
    /// Reconcile exactly one complete orphan segment against a trusted
    /// canonical source. This never rewrites a candidate, never chooses
    /// the highest filename as authority and never accepts a torn segment.
    pub fn blackchpok_recover(root:&Path,genesis:BlackChpokPhaseArchiveFloor,budget:u64,
        expected:BlackChpokAdaptiveHead,source:&BlackChpokPublicObserver,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate,retain:impl FnOnce(BlackChpokAdaptiveHead)->Result<(),()>)
        ->Result<Self,E>{
        let mut archive=Self::blackchpok_open_prefix(root,genesis,budget,expected,gate,true,BlackChpokResourceLane::Optional)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        blackchpok_segment_count(expected.floor,target)?;
        if source.blackchpok_floor_at(0).map_err(E::Archive)?!=genesis
            ||source.blackchpok_floor_at(expected.floor.height).map_err(E::Archive)?!=expected.floor
            ||source.blackchpok_floor_at(target.height).map_err(E::Archive)?!=target{return Err(E::Scope);}
        let bundles=source.blackchpok_export_range(expected.floor,target.height).map_err(E::Archive)?;
        let bytes=blackchpok_segment_encode(genesis,expected,target,&bundles)?;
        let (next,_)=blackchpok_segment_decode(genesis,expected,&bytes)?;
        let used=archive.used.checked_add(bytes.len() as u64).ok_or(E::Budget)?;
        if used>budget{return Err(E::Budget);}
        archive.index.try_reserve(1).map_err(|_|E::Budget)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        blackchpok_resync_candidate(&archive.lease.root,next.revision,&bytes).map_err(E::Storage)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        retain(next).map_err(|_|E::Retention)?;
        archive.index.push(BlackChpokSegmentIndex{prior:expected,next});
        archive.head=next;archive.used=used;
        Ok(archive)
    }
    /// Replay the exact next segment, including resuming a verified prefix
    /// after a partially completed canonical catch-up. The selected target
    /// must be a retained segment boundary. The existing consensus verifier
    /// preflights the remaining linked records and executes every block.
    pub fn blackchpok_restore_next(&self,staging:&mut BlackChpokPublicObserver,
        target:BlackChpokPhaseArchiveFloor,gate:&BlackChpokResourceGate)->Result<BlackChpokPhaseArchiveFloor,E>{
        self.blackchpok_head()?;
        let prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(staging.blackchpok_identity().map_err(E::Archive)?);
        if staging.blackchpok_floor_at(0).map_err(E::Archive)?!=self.genesis{return Err(E::Scope);}
        let position=self.index.partition_point(|entry|entry.next.floor.height<=prior.height);
        let entry=self.index.get(position).filter(|entry|entry.prior.floor.height<=prior.height
            &&prior.height<entry.next.floor.height).ok_or(E::Scope)?;
        if entry.next.floor!=target{return Err(E::Scope);}
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let bytes=blackchpok_read_candidate_bounded(&self.lease.root,entry.next.revision,BLACKCHPOK_SEGMENT_MAX_BYTES)
            .map_err(E::Storage)?;
        let (next,bundles)=blackchpok_segment_decode(self.genesis,entry.prior,&bytes)?;
        if next!=entry.next{return Err(E::Conflict);}
        let offset=usize::try_from(prior.height-entry.prior.floor.height).map_err(|_|E::Scope)?;
        if staging.blackchpok_floor_at(entry.prior.floor.height).map_err(E::Archive)?!=entry.prior.floor{
            return Err(E::Scope);
        }
        if offset!=0{
            let prefix=staging.blackchpok_export_range(entry.prior.floor,prior.height).map_err(E::Archive)?;
            if prefix.len()!=offset||prefix.iter().zip(&bundles[..offset]).any(|(a,b)|a.as_slice()!=*b){
                return Err(E::Conflict);
            }
        }
        let remaining:Vec<Vec<u8>>=bundles[offset..].iter().map(|b|b.to_vec()).collect();
        reservation.blackchpok_check().map_err(E::Resources)?;
        staging.blackchpok_catch_up(target,&remaining).map_err(E::Archive)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        Ok(target)
    }
    /// Recheck the exact indexed segment before independent consensus
    /// replay into a separately provisioned staging observer. Partial
    /// catch-up retains only the verified prefix; never supply live state.
    pub fn blackchpok_restore(&self,revision:u64,staging:&mut BlackChpokPublicObserver,
        gate:&BlackChpokResourceGate)->Result<BlackChpokPhaseArchiveFloor,E>{
        self.blackchpok_head()?;
        let index=usize::try_from(revision.checked_sub(1).ok_or(E::Scope)?).map_err(|_|E::Scope)?;
        let entry=self.index.get(index).ok_or(E::Scope)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        if staging.blackchpok_floor_at(0).map_err(E::Archive)?!=self.genesis
            ||BlackChpokPhaseArchiveFloor::blackchpok_from_identity(staging.blackchpok_identity().map_err(E::Archive)?)!=entry.prior.floor{
            return Err(E::Scope);
        }
        let bytes=blackchpok_read_candidate_bounded(&self.lease.root,revision,BLACKCHPOK_SEGMENT_MAX_BYTES).map_err(E::Storage)?;
        let (next,bundles)=blackchpok_segment_decode(self.genesis,entry.prior,&bytes)?;
        if next!=entry.next{return Err(E::Conflict);}
        let bundles:Vec<Vec<u8>>=bundles.into_iter().map(|b|b.to_vec()).collect();
        reservation.blackchpok_check().map_err(E::Resources)?;
        staging.blackchpok_catch_up(next.floor,&bundles).map_err(E::Archive)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        Ok(next.floor)
    }
}


// Separate protected anchor for the auxiliary Chain archive. The anchor
// commits the whole sealed segment, including the exact historical floor.
fn blackchpok_adaptive_retained(head:BlackChpokAdaptiveHead)->BlackChpokRecoveryJournalHead{
    BlackChpokRecoveryJournalHead{revision:head.revision,digest:head.digest}
}
fn blackchpok_adaptive_scope(genesis:BlackChpokPhaseArchiveFloor)->[u8;48]{
    let mut bytes=b"BLACKCHPOK:ADAPTIVE:ANCHOR:v1\0".to_vec();
    bytes.extend_from_slice(&genesis.record_digest);
    blackchpok_segment_hash(&bytes)
}
/// A single explicitly requested offline Chain archival step. Original
/// certified history remains authoritative and is never removed. Roots
/// must be independently provisioned; separate paths alone are not
/// independent physical failure domains.
pub struct BlackChpokChainAdaptiveArchive{
    archive:BlackChpokAdaptiveArchive,anchor:BlackChpokRecoveryAnchorStore,scope:[u8;48],
}
impl BlackChpokChainAdaptiveArchive{
    fn blackchpok_roots(root:&Path,anchor:&Path)->Result<(std::path::PathBuf,std::path::PathBuf),E>{
        let root=blackchpok_checked_root(root).map_err(|e|E::Io(e.kind()))?;
        let anchor=blackchpok_checked_root(anchor).map_err(|e|E::Io(e.kind()))?;
        if root.starts_with(&anchor)||anchor.starts_with(&root){return Err(E::Scope);}
        Ok((root,anchor))
    }
    pub fn blackchpok_initialize(root:&Path,anchor:&Path,genesis:BlackChpokPhaseArchiveFloor,
        budget:u64,consent:bool)->Result<Self,E>{
        if !consent||budget<BLACKCHPOK_SEGMENT_HEADER as u64{return Err(E::Budget);}
        let (root,anchor_root)=Self::blackchpok_roots(root,anchor)?;
        let initial=blackchpok_segment_initial(genesis)?;
        let scope=blackchpok_adaptive_scope(genesis);
        let archive=BlackChpokAdaptiveArchive::blackchpok_initialize(&root,genesis,budget,true,|_|Ok(()))?;
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(&anchor_root,scope,
            blackchpok_adaptive_retained(initial)).map_err(|_|E::Retention)?;
        Ok(Self{archive,anchor,scope})
    }
    pub fn blackchpok_open(root:&Path,anchor:&Path,genesis:BlackChpokPhaseArchiveFloor,budget:u64,
        expected:BlackChpokAdaptiveHead,gate:&BlackChpokResourceGate)->Result<Self,E>{
        Self::blackchpok_open_lane(root,anchor,genesis,budget,expected,gate,BlackChpokResourceLane::Optional)
    }
    fn blackchpok_open_lane(root:&Path,anchor:&Path,genesis:BlackChpokPhaseArchiveFloor,budget:u64,
        expected:BlackChpokAdaptiveHead,gate:&BlackChpokResourceGate,lane:BlackChpokResourceLane)->Result<Self,E>{
        let (root,anchor_root)=Self::blackchpok_roots(root,anchor)?;
        let scope=blackchpok_adaptive_scope(genesis);
        let initial=blackchpok_segment_initial(genesis)?;
        let archive=BlackChpokAdaptiveArchive::blackchpok_open_prefix(&root,genesis,budget,expected,gate,false,lane)?;
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&anchor_root,scope,
            blackchpok_adaptive_retained(initial),blackchpok_adaptive_retained(expected)).map_err(|_|E::Retention)?;
        if anchor.blackchpok_head(&scope).map_err(|_|E::Retention)?!=blackchpok_adaptive_retained(expected){
            return Err(E::Conflict);
        }
        Ok(Self{archive,anchor,scope})
    }
    pub fn blackchpok_recover(root:&Path,anchor:&Path,genesis:BlackChpokPhaseArchiveFloor,budget:u64,
        expected:BlackChpokAdaptiveHead,source:&BlackChpokPublicObserver,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate)->Result<Self,E>{
        let (root,anchor_root)=Self::blackchpok_roots(root,anchor)?;
        let scope=blackchpok_adaptive_scope(genesis);
        let initial=blackchpok_segment_initial(genesis)?;
        let mut anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&anchor_root,scope,
            blackchpok_adaptive_retained(initial),blackchpok_adaptive_retained(expected)).map_err(|_|E::Retention)?;
        let prior=blackchpok_adaptive_retained(expected);
        if anchor.blackchpok_head(&scope).map_err(|_|E::Retention)?!=prior{return Err(E::Conflict);}
        let archive=BlackChpokAdaptiveArchive::blackchpok_recover(&root,genesis,budget,expected,source,target,gate,
            |next|anchor.blackchpok_compare_and_set(&scope,prior,blackchpok_adaptive_retained(next)).map_err(|_|()))?;
        Ok(Self{archive,anchor,scope})
    }
    pub fn blackchpok_head(&self)->Result<BlackChpokAdaptiveHead,E>{
        let head=self.archive.blackchpok_head()?;
        if self.anchor.blackchpok_head(&self.scope).map_err(|_|E::Retention)?!=blackchpok_adaptive_retained(head){
            return Err(E::Conflict);
        }
        Ok(head)
    }
    pub fn blackchpok_used_bytes(&self)->Result<u64,E>{self.blackchpok_head()?;self.archive.blackchpok_used_bytes()}
    /// Restore into a separately provisioned canonical observer. The host
    /// must select the destination and independently retain its exact floor.
    pub fn blackchpok_restore_next(&self,staging:&mut BlackChpokPublicObserver,
        target:BlackChpokPhaseArchiveFloor,gate:&BlackChpokResourceGate)->Result<BlackChpokPhaseArchiveFloor,E>{
        self.blackchpok_head()?;
        self.archive.blackchpok_restore_next(staging,target,gate)
    }
    /// Disk observations are snapshots, not filesystem quota enforcement.
    /// Reserve an explicit floor for primary work, plus bounded metadata
    /// allowance. Recheck after source selection immediately before append.
    pub fn blackchpok_sync(&mut self,source:&BlackChpokPublicObserver,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate,reserve:u64)->Result<BlackChpokAdaptiveReceipt,E>{
        if reserve==0{return Err(E::Budget);}
        let prior=self.blackchpok_head()?;
        let available=crate::blackchpok_native_media::blackchpok_disk_available(&self.archive.lease.root)
            .map_err(|e|E::Io(e.kind()))?;
        let anchor_available=crate::blackchpok_native_media::blackchpok_disk_available(self.anchor.blackchpok_root())
            .map_err(|e|E::Io(e.kind()))?;
        let protected=reserve.checked_add(1024*1024).ok_or(E::Budget)?;
        let available=available.min(anchor_available).checked_sub(protected).ok_or(E::Budget)?;
        let anchor=&mut self.anchor;let scope=self.scope;
        self.archive.blackchpok_append(source,target,gate,available,|next|
            anchor.blackchpok_compare_and_set(&scope,blackchpok_adaptive_retained(prior),
                blackchpok_adaptive_retained(next)).map_err(|_|()))
    }
}


/// A volatile canonical replay used only inside an operation. The segment
/// store is the only block-data store in this explicit review mode.
pub(super) struct BlackChpokCanonicalReplay{
    review:BlackChpokPhaseReview,scope:[u8;48],history:Vec<BlackChpokPhaseBlockIdentity>,
}
impl BlackChpokCanonicalReplay{
    fn blackchpok_new(genesis:BlackChpokReviewBlocks)->Result<Self,E>{
        let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Scope)?;
        let review=BlackChpokPhaseReview::blackchpok_new(genesis).map_err(|_|E::Scope)?;
        Ok(Self{review,scope:initial.record_digest,history:vec![initial]})
    }
    pub(super) fn blackchpok_identity(&self)->BlackChpokPhaseBlockIdentity{
        *self.history.last().expect("genesis is retained")
    }
    pub(super) fn blackchpok_blocks(&self)->&BlackChpokReviewBlocks{
        self.review.blackchpok_blocks()
    }
    fn blackchpok_floor(&self)->BlackChpokPhaseArchiveFloor{
        BlackChpokPhaseArchiveFloor::blackchpok_from_identity(self.blackchpok_identity())
    }
    fn blackchpok_apply(&mut self,bytes:&[u8])->Result<(),E>{
        let prior=self.blackchpok_identity();
        let bundle=BlackChpokPublicBundle::blackchpok_decode(bytes).map_err(E::Archive)?;
        let (_,record_digest)=blackchpok_phase_record(self.scope,prior,bundle.round,bundle.proposal,
            bundle.prevote,bundle.precommit).map_err(|_|E::Conflict)?;
        self.history.try_reserve(1).map_err(|_|E::Budget)?;
        let head=self.review.blackchpok_accept(bundle.proposal,bundle.round,bundle.prevote,bundle.precommit)
            .map_err(|_|E::Conflict)?;
        if head.height!=prior.head.height+1{return Err(E::Conflict);}
        self.history.push(BlackChpokPhaseBlockIdentity{head,record_digest});
        Ok(())
    }
}
impl BlackChpokAdaptiveArchive{
    fn blackchpok_replay_canonical(&self,genesis:BlackChpokReviewBlocks,
        reservation:&BlackChpokResourceLease<'_>)->Result<BlackChpokCanonicalReplay,E>{
        let expected=self.blackchpok_head()?;
        self.blackchpok_replay_prefix(genesis,reservation,expected.floor)
    }
    // The target must be an exact retained segment boundary. This is
    // in-memory verification, never publication of a second archive.
    fn blackchpok_replay_prefix(&self,genesis:BlackChpokReviewBlocks,
        reservation:&BlackChpokResourceLease<'_>,target:BlackChpokPhaseArchiveFloor)
        ->Result<BlackChpokCanonicalReplay,E>{
        let expected=self.blackchpok_head()?;
        if target.height>expected.floor.height{return Err(E::Scope);}
        let mut replay=BlackChpokCanonicalReplay::blackchpok_new(genesis)?;
        if replay.blackchpok_floor()!=self.genesis{return Err(E::Scope);}
        for entry in &self.index{
            if replay.blackchpok_floor()==target{break;}
            if entry.next.floor.height>target.height{return Err(E::Scope);}
            reservation.blackchpok_check().map_err(E::Resources)?;
            if replay.blackchpok_floor()!=entry.prior.floor{return Err(E::Conflict);}
            let bytes=blackchpok_read_candidate_bounded(&self.lease.root,entry.next.revision,
                BLACKCHPOK_SEGMENT_MAX_BYTES).map_err(E::Storage)?;
            let (next,bundles)=blackchpok_segment_decode(self.genesis,entry.prior,&bytes)?;
            if next!=entry.next{return Err(E::Conflict);}
            for bundle in bundles{
                reservation.blackchpok_check().map_err(E::Resources)?;
                replay.blackchpok_apply(bundle)?;
            }
            if replay.blackchpok_floor()!=next.floor{return Err(E::Conflict);}
        }
        if replay.blackchpok_floor()!=target{return Err(E::Conflict);}
        reservation.blackchpok_check().map_err(E::Resources)?;
        Ok(replay)
    }
}
impl BlackChpokChainAdaptiveArchive{
    fn blackchpok_replay_canonical(&self,genesis:BlackChpokReviewBlocks,
        reservation:&BlackChpokResourceLease<'_>)->Result<BlackChpokCanonicalReplay,E>{
        self.blackchpok_head()?;
        self.archive.blackchpok_replay_canonical(genesis,reservation)
    }
    /// Reconcile exactly one complete successor of an independently
    /// retained segment head. The target is independently supplied,
    /// not taken from the orphan. Re-execute every canonical proof in
    /// the old prefix and successor before any retention transition.
    /// A lost acknowledgement may leave the protected anchor already
    /// at this exact successor; in that case do not append it again.
    pub fn blackchpok_canonical_recover(root:&Path,anchor_root:&Path,genesis:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,expected:BlackChpokAdaptiveHead,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate)->Result<Self,E>{
        Self::blackchpok_canonical_recover_lane(root,anchor_root,genesis,budget,reserve,
            expected,target,None,gate,BlackChpokResourceLane::Optional).map(|(archive,_)|archive)
    }
    fn blackchpok_canonical_recover_lane(root:&Path,anchor_root:&Path,genesis:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,expected:BlackChpokAdaptiveHead,target:BlackChpokPhaseArchiveFloor,
        exact:Option<BlackChpokAdaptiveHead>,gate:&BlackChpokResourceGate,lane:BlackChpokResourceLane)
        ->Result<(Self,BlackChpokCanonicalReplay),E>{
        if reserve==0{return Err(E::Budget);}
        blackchpok_segment_count(expected.floor,target)?;
        let (root,anchor_root)=Self::blackchpok_roots(root,anchor_root)?;
        // Recovery is not provisioning; do not create a missing lock marker.
        std::fs::symlink_metadata(anchor_root.join(super::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Io(e.kind()))?;
        let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Scope)?;
        let genesis_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
        let scope=blackchpok_adaptive_scope(genesis_floor);
        let mut archive=BlackChpokAdaptiveArchive::blackchpok_open_prefix(&root,genesis_floor,budget,expected,gate,true,lane)?;
        let reservation=gate.blackchpok_reserve(lane,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let mut replay=archive.blackchpok_replay_canonical(genesis,&reservation)?;
        let revision=expected.revision.checked_add(1).ok_or(E::Budget)?;
        let bytes=blackchpok_read_candidate_bounded(&archive.lease.root,revision,BLACKCHPOK_SEGMENT_MAX_BYTES)
            .map_err(E::Storage)?;
        let (next,bundles)=blackchpok_segment_decode(genesis_floor,expected,&bytes)?;
        if next.floor!=target||next.revision!=revision||exact.is_some_and(|head|head!=next){return Err(E::Conflict);}
        let used=archive.used.checked_add(bytes.len() as u64).ok_or(E::Budget)?;
        if used>budget{return Err(E::Budget);}
        archive.index.try_reserve(1).map_err(|_|E::Budget)?;
        for bundle in bundles{
            reservation.blackchpok_check().map_err(E::Resources)?;
            replay.blackchpok_apply(bundle)?;
        }
        if replay.blackchpok_floor()!=target{return Err(E::Conflict);}
        let mut anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&anchor_root,scope,
            blackchpok_adaptive_retained(blackchpok_segment_initial(genesis_floor)?),
            blackchpok_adaptive_retained(expected)).map_err(|_|E::Retention)?;
        let retained=anchor.blackchpok_head(&scope).map_err(|_|E::Retention)?;
        let prior=blackchpok_adaptive_retained(expected);
        let successor=blackchpok_adaptive_retained(next);
        if retained!=prior&&retained!=successor{return Err(E::Conflict);}
        let protected=reserve.checked_add(1024*1024).ok_or(E::Budget)?;
        for path in [&root,&anchor_root]{
            if crate::blackchpok_native_media::blackchpok_disk_available(path).map_err(|e|E::Io(e.kind()))?<protected{
                return Err(E::Budget);
            }
        }
        reservation.blackchpok_check().map_err(E::Resources)?;
        blackchpok_resync_candidate(&archive.lease.root,revision,&bytes).map_err(E::Storage)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        if retained==prior{
            anchor.blackchpok_compare_and_set(&scope,prior,successor).map_err(|_|E::Retention)?;
        }
        if anchor.blackchpok_head(&scope).map_err(|_|E::Retention)?!=successor{return Err(E::Retention);}
        anchor.blackchpok_sync_level().map_err(|_|E::Retention)?;
        archive.index.push(BlackChpokSegmentIndex{prior:expected,next});
        archive.head=next;archive.used=used;
        Ok((Self{archive,anchor,scope},replay))
    }
    /// Full consensus replay directly from immutable segments. No primary
    /// per-block files are recreated, no disk-selected head is trusted.
    pub fn blackchpok_canonical_identity(&self,genesis:BlackChpokReviewBlocks,
        gate:&BlackChpokResourceGate)->Result<BlackChpokPhaseBlockIdentity,E>{
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        Ok(self.blackchpok_replay_canonical(genesis,&reservation)?.blackchpok_identity())
    }
    /// New explicitly provisioned segmented review mode. Verify the full
    /// old history and all proposed blocks in a disposable executor before
    /// publishing ANY part of this batch. One segment and one scoped anchor
    /// transition, with unchanged canonical block/record digests. No live
    /// signer or finality claim; the independent target must be supplied.
    pub fn blackchpok_canonical_publish(&mut self,genesis:BlackChpokReviewBlocks,
        target:BlackChpokPhaseArchiveFloor,bundles:&[Vec<u8>],gate:&BlackChpokResourceGate,reserve:u64)
        ->Result<BlackChpokAdaptiveReceipt,E>{
        let prior=self.blackchpok_head()?;
        if reserve==0||blackchpok_segment_count(prior.floor,target)?!=bundles.len(){return Err(E::Scope);}
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        // Bound the batch before executing any untrusted proof.
        let _=blackchpok_segment_encode(self.archive.genesis,prior,target,bundles)?;
        let mut replay=self.blackchpok_replay_canonical(genesis,&reservation)?;
        for bundle in bundles{
            reservation.blackchpok_check().map_err(E::Resources)?;
            replay.blackchpok_apply(bundle)?;
        }
        if replay.blackchpok_floor()!=target{return Err(E::Conflict);}
        drop(replay);
        let protected=reserve.checked_add(1024*1024).ok_or(E::Budget)?;
        let a=crate::blackchpok_native_media::blackchpok_disk_available(&self.archive.lease.root).map_err(|e|E::Io(e.kind()))?;
        let b=crate::blackchpok_native_media::blackchpok_disk_available(self.anchor.blackchpok_root()).map_err(|e|E::Io(e.kind()))?;
        let available=a.min(b).checked_sub(protected).ok_or(E::Budget)?;
        let anchor=&mut self.anchor;let scope=self.scope;
        self.archive.blackchpok_commit_verified(target,bundles,&reservation,available,|next|
            anchor.blackchpok_compare_and_set(&scope,blackchpok_adaptive_retained(prior),
                blackchpok_adaptive_retained(next)).map_err(|_|()))
    }
    /// Verified canonical export without recreating the per-block archive.
    pub fn blackchpok_canonical_export(&self,genesis:BlackChpokReviewBlocks,
        prior:BlackChpokPhaseArchiveFloor,end:u64,gate:&BlackChpokResourceGate)->Result<Vec<Vec<u8>>,E>{
        self.blackchpok_verified_source(genesis,gate)?.blackchpok_export_range(prior,end)
    }
    /// Verify once per scoped source session, retaining only canonical
    /// identities and the storage/resource leases. Never duplicate history
    /// on disk or replay the entire chain for each copied media block.
    pub fn blackchpok_verified_source<'a>(&'a self,genesis:BlackChpokReviewBlocks,
        gate:&'a BlackChpokResourceGate)->Result<BlackChpokVerifiedSegmentSource<'a>,E>{
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let replay=self.blackchpok_replay_canonical(genesis,&reservation)?;
        Ok(BlackChpokVerifiedSegmentSource{archive:self,history:replay.history,reservation})
    }
}
/// Immutable leased view of an independently pinned, replayed segment
/// history. Every export rechecks the retained segment digest and gate.
pub struct BlackChpokVerifiedSegmentSource<'a>{
    archive:&'a BlackChpokChainAdaptiveArchive,
    history:Vec<BlackChpokPhaseBlockIdentity>,
    reservation:BlackChpokResourceLease<'a>,
}
impl BlackChpokVerifiedSegmentSource<'_>{
    pub fn blackchpok_identity(&self)->Result<BlackChpokPhaseBlockIdentity,E>{
        self.reservation.blackchpok_check().map_err(E::Resources)?;
        let identity=*self.history.last().ok_or(E::Conflict)?;
        if self.archive.blackchpok_head()?.floor!=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity){
            return Err(E::Conflict);
        }
        Ok(identity)
    }
    /// Bound idle health checks to the last sealed segment and the
    /// independent anchor. The whole prefix was verified at admission.
    pub fn blackchpok_verify_retained_tail(&self)->Result<(),E>{
        let identity=self.blackchpok_identity()?;
        let head=self.archive.blackchpok_head()?;
        self.archive.archive.blackchpok_validate_append_base(head)?;
        self.archive.anchor.blackchpok_verify_retained_tail(&self.archive.scope).map_err(|_|E::Retention)?;
        let successor=self.archive.archive.lease.root.join(format!("blackchpok_review_{:016x}.bin",head.revision+1));
        match std::fs::symlink_metadata(successor){
            Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
            Err(e)=>return Err(E::Io(e.kind())),
            Ok(_)=>return Err(E::Conflict),
        }
        if self.blackchpok_identity()?!=identity{return Err(E::Conflict);}
        Ok(())
    }
    pub fn blackchpok_identity_at(&self,height:u64)->Result<BlackChpokPhaseBlockIdentity,E>{
        self.blackchpok_identity()?;
        self.history.get(usize::try_from(height).map_err(|_|E::Scope)?).copied().ok_or(E::Scope)
    }
    pub fn blackchpok_floor_at(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,E>{
        self.blackchpok_identity_at(height).map(BlackChpokPhaseArchiveFloor::blackchpok_from_identity)
    }
    /// Keep the original optional resource reservation live throughout
    /// disclosure. This is a cheap revocation fence, not a disk replay.
    pub fn blackchpok_check_disclosure(&self)->Result<(),E>{
        self.reservation.blackchpok_check().map_err(E::Resources)
    }
    pub fn blackchpok_export_range(&self,prior:BlackChpokPhaseArchiveFloor,end:u64)->Result<Vec<Vec<u8>>,E>{
        blackchpok_segment_export_checked(self.archive,&self.history,&self.reservation,prior,end)
    }
}


fn blackchpok_segment_export_checked(archive:&BlackChpokChainAdaptiveArchive,
    history:&[BlackChpokPhaseBlockIdentity],reservation:&BlackChpokResourceLease<'_>,
    prior:BlackChpokPhaseArchiveFloor,end:u64)->Result<Vec<Vec<u8>>,E>{
    let check=||->Result<BlackChpokPhaseBlockIdentity,E>{
        reservation.blackchpok_check().map_err(E::Resources)?;
        let identity=*history.last().ok_or(E::Conflict)?;
        if archive.blackchpok_head()?.floor!=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity){
            return Err(E::Conflict);
        }
        Ok(identity)
    };
    let count=end.checked_sub(prior.height).ok_or(E::Scope)?;
    if !(1..=4).contains(&count)||end>check()?.head.height
        ||history.get(usize::try_from(prior.height).map_err(|_|E::Scope)?).copied()
            .map(BlackChpokPhaseArchiveFloor::blackchpok_from_identity)!=Some(prior){return Err(E::Scope);}
    let mut output=Vec::with_capacity(count as usize);
    let entries=&archive.archive.index;
    let start=entries.partition_point(|entry|entry.next.floor.height<=prior.height);
    for entry in &entries[start..]{
        if entry.prior.floor.height>=end{break;}
        reservation.blackchpok_check().map_err(E::Resources)?;
        let bytes=blackchpok_read_candidate_bounded(&archive.archive.lease.root,entry.next.revision,
            BLACKCHPOK_SEGMENT_MAX_BYTES).map_err(E::Storage)?;
        let (next,bundles)=blackchpok_segment_decode(archive.archive.genesis,entry.prior,&bytes)?;
        if next!=entry.next{return Err(E::Conflict);}
        for (index,bundle) in bundles.into_iter().enumerate(){
            let height=entry.prior.floor.height+index as u64+1;
            if height>prior.height&&height<=end{output.push(bundle.to_vec());}
        }
    }
    if output.len()!=count as usize{return Err(E::Conflict);}
    check()?;
    Ok(output)
}

/// A bounded verified export owns only immutable public proofs and an
/// optional reservation from the host's existing gate, not a scheduler
/// borrow or storage lease. Priority demand revokes disclosure while
/// capacity remains charged until the buffer is actually dropped.
pub struct BlackChpokPreparedHistory<'a>{
    prior:BlackChpokPhaseArchiveFloor,
    target:BlackChpokPhaseArchiveFloor,
    bundles:Vec<Vec<u8>>,
    reservation:BlackChpokResourceLease<'a>,
}
impl BlackChpokPreparedHistory<'_>{
    pub fn blackchpok_check(&self)->Result<(),E>{
        self.reservation.blackchpok_check().map_err(E::Resources)
    }
    pub fn blackchpok_floors(&self)->(BlackChpokPhaseArchiveFloor,BlackChpokPhaseArchiveFloor){
        (self.prior,self.target)
    }
    pub fn blackchpok_bundles(&self)->Result<&[Vec<u8>],E>{
        self.blackchpok_check()?;Ok(&self.bundles)
    }
}


/// The existing durable phase authority can select this backend at explicit
/// provisioning. A validator retains only segments, their independent anchor
/// and the existing signer/phase logs. There is no second per-block store.
pub(super) struct BlackChpokSegmentPhaseAuthority{
    archive:BlackChpokChainAdaptiveArchive,
    replay:BlackChpokCanonicalReplay,
    gate:std::sync::Arc<BlackChpokResourceGate>,
    reserve:u64,
}
impl From<crate::blackchpok_review_block::BlackChpokPhaseReviewError> for BlackChpokAdaptiveError{
    fn from(_:crate::blackchpok_review_block::BlackChpokPhaseReviewError)->Self{E::Conflict}
}
impl BlackChpokSegmentPhaseAuthority{
    pub(super) fn blackchpok_initialize(root:&Path,anchor:&Path,genesis:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,gate:std::sync::Arc<BlackChpokResourceGate>)->Result<Self,E>{
        if reserve==0{return Err(E::Budget);}
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Priority,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let replay=BlackChpokCanonicalReplay::blackchpok_new(genesis)?;
        let archive=BlackChpokChainAdaptiveArchive::blackchpok_initialize(root,anchor,replay.blackchpok_floor(),budget,true)?;
        drop(reservation);
        Ok(Self{archive,replay,gate,reserve})
    }
    pub(super) fn blackchpok_claim(root:&Path,anchor:&Path,genesis:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,expected:BlackChpokAdaptiveHead,gate:std::sync::Arc<BlackChpokResourceGate>)->Result<Self,E>{
        if reserve==0{return Err(E::Budget);}
        let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Scope)?;
        let archive=BlackChpokChainAdaptiveArchive::blackchpok_open_lane(root,anchor,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial),budget,expected,&gate,BlackChpokResourceLane::Priority)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Priority,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let replay=archive.blackchpok_replay_canonical(genesis,&reservation)?;
        drop(reservation);
        Ok(Self{archive,replay,gate,reserve})
    }
    /// Reconcile an already written one-block consensus segment against
    /// independently retained old and new heads. No optional admission,
    /// signing callback, new segment, or implicit authority provisioning.
    pub(super) fn blackchpok_recover(root:&Path,anchor:&Path,genesis:BlackChpokReviewBlocks,
        budget:u64,reserve:u64,prior:BlackChpokAdaptiveHead,next:BlackChpokAdaptiveHead,
        gate:std::sync::Arc<BlackChpokResourceGate>,consent:bool)->Result<Self,E>{
        if !consent||prior.revision!=prior.floor.height||next.revision!=next.floor.height
            ||prior.revision.checked_add(1)!=Some(next.revision)||next.digest==[0;48]{
            return Err(E::Scope);
        }
        let (archive,replay)=BlackChpokChainAdaptiveArchive::blackchpok_canonical_recover_lane(
            root,anchor,genesis,budget,reserve,prior,next.floor,Some(next),&gate,BlackChpokResourceLane::Priority)?;
        let result=Self{archive,replay,gate,reserve};
        if result.blackchpok_head()?!=next{return Err(E::Retention);}
        Ok(result)
    }
    pub(super) fn blackchpok_head(&self)->Result<BlackChpokAdaptiveHead,E>{
        let head=self.archive.blackchpok_head()?;
        if head.floor!=self.replay.blackchpok_floor(){return Err(E::Conflict);}
        Ok(head)
    }
    pub(super) fn blackchpok_identity(&self)->Result<BlackChpokPhaseBlockIdentity,E>{
        self.blackchpok_head()?;Ok(self.replay.blackchpok_identity())
    }
    /// Reconstruct the previous finalized parent under priority admission.
    /// The caller retains the reservation through signer-anchor reconciliation.
    pub(super) fn blackchpok_replay_prior(&self,genesis:BlackChpokReviewBlocks,prior:BlackChpokPhaseBlockIdentity)
        ->Result<(BlackChpokCanonicalReplay,BlackChpokResourceLease<'_>),E>{
        let head=self.blackchpok_head()?;
        if prior.head.height.checked_add(1)!=Some(head.floor.height)
            ||head.revision!=head.floor.height
            ||self.replay.history.get(usize::try_from(prior.head.height).map_err(|_|E::Scope)?)!=Some(&prior){
            return Err(E::Scope);
        }
        let reservation=self.gate.blackchpok_reserve(BlackChpokResourceLane::Priority,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let replay=self.archive.archive.blackchpok_replay_prefix(genesis,&reservation,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(prior))?;
        if replay.blackchpok_identity()!=prior{return Err(E::Conflict);}
        Ok((replay,reservation))
    }
    pub(super) fn blackchpok_scope(&self)->[u8;48]{self.replay.scope}
    pub(super) fn blackchpok_roots(&self)->(&Path,&Path){
        (&self.archive.archive.lease.root,self.archive.anchor.blackchpok_root())
    }
    pub(super) fn blackchpok_blocks(&self)->Result<&BlackChpokReviewBlocks,E>{
        self.blackchpok_identity()?;Ok(self.replay.review.blackchpok_blocks())
    }
    pub(super) fn blackchpok_floor_at(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,E>{
        self.blackchpok_head()?;
        self.replay.history.get(usize::try_from(height).map_err(|_|E::Scope)?).copied()
            .map(BlackChpokPhaseArchiveFloor::blackchpok_from_identity).ok_or(E::Scope)
    }
    pub(super) fn blackchpok_prepare_history<'a>(&self,gate:&'a BlackChpokResourceGate,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor)
        ->Result<BlackChpokPreparedHistory<'a>,E>{
        // The trusted host must use the very same gate as consensus.
        // A second independent quota could evade priority revocation.
        if !std::ptr::eq(gate,self.gate.as_ref()){return Err(E::Scope);}
        self.blackchpok_head()?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        if self.blackchpok_floor_at(target.height)?!=target{return Err(E::Conflict);}
        let bundles=blackchpok_segment_export_checked(&self.archive,&self.replay.history,&reservation,prior,target.height)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        Ok(BlackChpokPreparedHistory{prior,target,bundles,reservation})
    }
    pub(super) fn blackchpok_export_range(&self,prior:BlackChpokPhaseArchiveFloor,end:u64)->Result<Vec<Vec<u8>>,E>{
        self.blackchpok_head()?;
        // Public history export must yield to consensus priority demand.
        let reservation=self.gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let source=BlackChpokVerifiedSegmentSource{archive:&self.archive,history:self.replay.history.clone(),reservation};
        source.blackchpok_export_range(prior,end)
    }
    pub(super) fn blackchpok_publish(&mut self,proposal:&[u8],round:u64,prevote:&[u8],precommit:&[u8])
        ->Result<super::blackchpok_phase_block_store::BlackChpokPhaseArchiveReceipt,E>{
        use super::blackchpok_phase_block_store::{BlackChpokPhaseArchiveReceipt,BlackChpokPhaseBlockReceipt};
        let prior=self.blackchpok_head()?;
        let reservation=self.gate.blackchpok_reserve(BlackChpokResourceLane::Priority,BLACKCHPOK_SEGMENT_WORK_BYTES)
            .map_err(E::Resources)?;
        let old=self.replay.blackchpok_identity();
        let (_,record_digest)=blackchpok_phase_record(self.replay.scope,old,round,proposal,prevote,precommit)
            .map_err(|_|E::Conflict)?;
        let bundle=BlackChpokPublicBundle{round,proposal,prevote,precommit}.blackchpok_encode().map_err(E::Archive)?;
        self.replay.history.try_reserve(1).map_err(|_|E::Budget)?;
        let protected=self.reserve.checked_add(1024*1024).ok_or(E::Budget)?;
        let archive=&mut self.archive;
        let mut retained=None;
        // Both quorum checks and full ledger execution precede the only
        // durable block write. The existing callback commits logical state
        // only after segment sync and independent anchor CAS/readback.
        let head=self.replay.review.blackchpok_accept_after(proposal,round,prevote,precommit,|head|{
            let identity=BlackChpokPhaseBlockIdentity{head,record_digest};
            let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity);
            let a=crate::blackchpok_native_media::blackchpok_disk_available(&archive.archive.lease.root).map_err(|e|E::Io(e.kind()))?;
            let b=crate::blackchpok_native_media::blackchpok_disk_available(archive.anchor.blackchpok_root()).map_err(|e|E::Io(e.kind()))?;
            let available=a.min(b).checked_sub(protected).ok_or(E::Budget)?;
            let scope=archive.scope;let anchor=&mut archive.anchor;
            let receipt=archive.archive.blackchpok_commit_verified(target,&[bundle],&reservation,available,|next|
                anchor.blackchpok_compare_and_set(&scope,blackchpok_adaptive_retained(prior),
                    blackchpok_adaptive_retained(next)).map_err(|_|()))?;
            if archive.blackchpok_head()?!=receipt.head{return Err(E::Retention);}
            let anchor_sync=archive.anchor.blackchpok_sync_level().map_err(|_|E::Retention)?;
            retained=Some((receipt.sync,anchor_sync));Ok::<(),E>(())
        })?;
        let identity=BlackChpokPhaseBlockIdentity{head,record_digest};
        self.replay.history.push(identity);
        let (sync,anchor_sync)=retained.ok_or(E::Retention)?;
        self.blackchpok_head()?;
        Ok(BlackChpokPhaseArchiveReceipt{block:BlackChpokPhaseBlockReceipt{identity,sync},anchor_sync})
    }
}

#[cfg(test)]
mod blackchpok_adaptive_integrity_tests{
    use super::*;
    #[test]
    fn blackchpok_adaptive_append_refuses_changed_tail_before_retention(){
        use crate::blackchpok_resource_gate::BlackChpokResourceLimit;
        let root=crate::blackchpok_storage_lease::blackchpok_tests::BlackChpokTestRoot::blackchpok_new();
        let genesis=BlackChpokPhaseArchiveFloor{height:0,record_digest:[1;48]};
        let mut archive=BlackChpokAdaptiveArchive::blackchpok_initialize(&root.0,genesis,
            2*BLACKCHPOK_SEGMENT_MAX_BYTES as u64,true,|_|Ok(())).unwrap();
        let gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES,slots:1},
            BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES,slots:1}).unwrap();
        let lease=gate.blackchpok_reserve(BlackChpokResourceLane::Priority,BLACKCHPOK_SEGMENT_WORK_BYTES).unwrap();
        // Structural codec fixture only; the real canonical caller verifies consensus.
        let bundle=BlackChpokPublicBundle{round:0,proposal:b"p",prevote:b"v",precommit:b"c"}.blackchpok_encode().unwrap();
        let floor=BlackChpokPhaseArchiveFloor{height:1,record_digest:[2;48]};
        archive.blackchpok_commit_verified(floor,&[bundle.clone()],&lease,u64::MAX,|_|Ok(())).unwrap();
        let head=archive.blackchpok_head().unwrap();
        let path=root.0.join("blackchpok_review_0000000000000001.bin");
        let exact=std::fs::read(&path).unwrap();
        std::fs::write(&path,b"damaged tail").unwrap();
        let next=BlackChpokPhaseArchiveFloor{height:2,record_digest:[3;48]};
        assert!(archive.blackchpok_commit_verified(next,&[bundle.clone()],&lease,u64::MAX,
            |_|panic!("must not retain damaged predecessor")).is_err());
        assert_eq!(archive.blackchpok_head().unwrap(),head);
        assert!(!root.0.join("blackchpok_review_0000000000000002.bin").exists());
        std::fs::write(&path,exact).unwrap();
        assert!(archive.blackchpok_commit_verified(next,&[bundle],&lease,u64::MAX,|_|Ok(())).is_ok());
    }
}

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-MANAGER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: explicit portable public-history enrollment, incremental copy and staged replay.
//! INVARIANT: immutable exact records; no account credentials, consensus or spending authority.
//! BOUNDARY: trusted selected private root, current local policy and capacity observation;
//! no physical USB identity, mount watcher, durable grant store, OS eject or private export.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{fs,io,path::{Path,PathBuf}};
use blackchpok_chain_core::{BlackChpokAccountId,BlackChpokAssetId,
    blackchpok_checkpoint_store::{blackchpok_store_candidate,blackchpok_read_candidate_bounded,
        blackchpok_resync_candidate,BlackChpokCheckpointError,BlackChpokCheckpointSync}};
use super::{BlackChpokStorageLease,BlackChpokRevisionError,blackchpok_candidate_count,
    blackchpok_checked_root,blackchpok_regular,
    blackchpok_phase_block_store::{BlackChpokPhaseArchiveFloor,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT}};
use crate::{blackchpok_public_archive::{BlackChpokPublicObserver,BlackChpokPublicError,
        BlackChpokPublicBalance,BLACKCHPOK_PUBLIC_MAX_BYTES},
    blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLane,BlackChpokResourceError}};

const BLACKCHPOK_DEVICE_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:PUBLIC-ARCHIVE:v1\0";
const BLACKCHPOK_DEVICE_MARKER_BYTES:usize=BLACKCHPOK_DEVICE_DOMAIN.len()+96;
const BLACKCHPOK_DEVICE_WORK_BYTES:usize=3*BLACKCHPOK_PUBLIC_MAX_BYTES;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokDeviceError {
    Denied,Scope,Layout,Budget,Conflict,Poisoned,Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),Storage(BlackChpokCheckpointError),
    Archive(BlackChpokPublicError),Resources(BlackChpokResourceError),
}

/// Local trusted cabinet policy, not an identity certificate. Deliberately
/// not Clone; the caller must retain revocation policy independently of media.
/// Full public bundles require separate disclosure consent; the account
/// selector is held only in local memory and never written to the export.
pub struct BlackChpokDeviceGrant {
    root:PathBuf,id:[u8;48],genesis:[u8;48],account:BlackChpokAccountId,
    budget:u64,active:bool,
}
impl BlackChpokDeviceGrant {
    pub fn blackchpok_approve(root:&Path,id:[u8;48],genesis:BlackChpokPhaseArchiveFloor,
        account:BlackChpokAccountId,budget:u64,public_history_consent:bool)
        ->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !public_history_consent{return Err(E::Denied);}
        if id==[0;48]||genesis.height!=0||genesis.record_digest==[0;48]||account==[0;32]{
            return Err(E::Scope);
        }
        if budget<BLACKCHPOK_DEVICE_MARKER_BYTES as u64{return Err(E::Budget);}
        let root=blackchpok_checked_root(root).map_err(|e|E::Io(e.kind()))?;
        Ok(Self{root,id,genesis:genesis.record_digest,account,budget,active:true})
    }
    fn blackchpok_marker(&self)->Vec<u8>{
        let mut bytes=BLACKCHPOK_DEVICE_DOMAIN.to_vec();
        bytes.extend_from_slice(&self.id);bytes.extend_from_slice(&self.genesis);bytes
    }
    pub fn blackchpok_revoke(&mut self){self.active=false;}
}

/// Owns the cooperative storage lease until disconnect or drop. No
/// automatic write on attach, no OS unmount command or automatic regrant.
pub struct BlackChpokDeviceSession<'a>{
    grant:&'a mut BlackChpokDeviceGrant,lease:BlackChpokStorageLease,poisoned:bool,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokDeviceCopy {
    pub floor:BlackChpokPhaseArchiveFloor,pub copied_bytes:u64,pub sync:BlackChpokCheckpointSync,
}
impl<'a> BlackChpokDeviceSession<'a>{
    /// Explicit enrollment of a dedicated empty, already provisioned root.
    /// A copied marker is NOT evidence of unique physical device identity.
    pub fn blackchpok_enroll(grant:&'a mut BlackChpokDeviceGrant,available:u64)
        ->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !grant.active{return Err(E::Denied);}
        if available<BLACKCHPOK_DEVICE_MARKER_BYTES as u64{return Err(E::Budget);}
        let lease=BlackChpokStorageLease::blackchpok_claim(&grant.root).map_err(|e|E::Io(e.kind()))?;
        if blackchpok_candidate_count(&lease.root,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT+1).map_err(E::Directory)?!=0{
            return Err(E::Conflict);
        }
        let marker=grant.blackchpok_marker();
        blackchpok_store_candidate(&lease.root,1,&marker).map_err(E::Storage)?;
        blackchpok_resync_candidate(&lease.root,1,&marker).map_err(E::Storage)?;
        Ok(Self{grant,lease,poisoned:false})
    }
    pub fn blackchpok_attach(grant:&'a mut BlackChpokDeviceGrant)->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !grant.active{return Err(E::Denied);}
        let lease=BlackChpokStorageLease::blackchpok_claim(&grant.root).map_err(|e|E::Io(e.kind()))?;
        let session=Self{grant,lease,poisoned:false};
        session.blackchpok_check()?;Ok(session)
    }
    fn blackchpok_check(&self)->Result<(),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if self.poisoned{return Err(E::Poisoned);}
        if !self.grant.active{return Err(E::Denied);}
        if blackchpok_checked_root(&self.grant.root).map_err(|e|E::Io(e.kind()))?!=self.lease.root{
            return Err(E::Scope);
        }
        let marker=blackchpok_read_candidate_bounded(&self.lease.root,1,BLACKCHPOK_DEVICE_MARKER_BYTES)
            .map_err(E::Storage)?;
        if marker!=self.grant.blackchpok_marker(){return Err(E::Scope);}
        Ok(())
    }
    fn blackchpok_used(&self,count:u64)->Result<u64,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let mut used=0u64;
        for revision in 1..=count{
            let path=self.lease.root.join(format!("blackchpok_review_{revision:016x}.bin"));
            let info=fs::symlink_metadata(path).map_err(|e|E::Io(e.kind()))?;
            blackchpok_regular(&info).map_err(|e|E::Io(e.kind()))?;
            let maximum=if revision==1{BLACKCHPOK_DEVICE_MARKER_BYTES}else{BLACKCHPOK_PUBLIC_MAX_BYTES};
            if info.len()==0||info.len()>maximum as u64{return Err(E::Layout);}
            used=used.checked_add(info.len()).ok_or(E::Budget)?;
            if used>self.grant.budget{return Err(E::Budget);}
        }
        Ok(used)
    }
    fn blackchpok_scope(&self,observer:&BlackChpokPublicObserver)->Result<(),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if observer.blackchpok_floor_at(0).map_err(E::Archive)?.record_digest!=self.grant.genesis{
            return Err(E::Scope);
        }
        Ok(())
    }
    /// Append only the next canonical certified block from an independently
    /// retained source. Prior is supplied by the trusted local coordinator,
    /// not inferred from the newest filename. Recheck preceding exact bundle
    /// and new readback; this receipt is not proof of full prefix integrity.
    /// A fresh trusted free-space observation is required per call. Budget
    /// counts logical payload bytes, not filesystem allocation overhead.
    pub fn blackchpok_sync_next(&mut self,source:&BlackChpokPublicObserver,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate,available:u64)->Result<BlackChpokDeviceCopy,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_check()?;self.blackchpok_scope(source)?;
        if prior.height.checked_add(1)!=Some(target.height)||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT
            ||source.blackchpok_floor_at(prior.height).map_err(E::Archive)?!=prior
            ||source.blackchpok_floor_at(target.height).map_err(E::Archive)?!=target{return Err(E::Scope);}
        let count=blackchpok_candidate_count(&self.lease.root,BLACKCHPOK_PHASE_STORE_MAX_HEIGHT+1).map_err(E::Directory)?;
        if count!=prior.height+1{return Err(E::Conflict);}
        let used=self.blackchpok_used(count)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_DEVICE_WORK_BYTES)
            .map_err(E::Resources)?;
        if prior.height!=0 {
            let previous=source.blackchpok_floor_at(prior.height-1).map_err(E::Archive)?;
            let previous_bytes=source.blackchpok_export_range(previous,prior.height).map_err(E::Archive)?;
            let stored=blackchpok_read_candidate_bounded(&self.lease.root,count,BLACKCHPOK_PUBLIC_MAX_BYTES)
                .map_err(E::Storage)?;
            if previous_bytes.as_slice()!=[stored].as_slice(){return Err(E::Conflict);}
        }
        let mut bundles=source.blackchpok_export_range(prior,target.height).map_err(E::Archive)?;
        let bytes=bundles.pop().ok_or(E::Layout)?;
        if !bundles.is_empty(){return Err(E::Layout);}
        let size=bytes.len() as u64;
        if size>available||used.checked_add(size).ok_or(E::Budget)?>self.grant.budget{return Err(E::Budget);}
        self.blackchpok_check()?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        // A write can become uncertain even if the OS reports an error.
        // Never overwrite or automatically adopt a suffix after failure.
        self.poisoned=true;
        blackchpok_store_candidate(&self.lease.root,count+1,&bytes).map_err(E::Storage)?;
        let sync=blackchpok_resync_candidate(&self.lease.root,count+1,&bytes).map_err(E::Storage)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        self.poisoned=false;
        Ok(BlackChpokDeviceCopy{floor:target,copied_bytes:size,sync})
    }
    /// Reconstruct only into a separately provisioned read-only review
    /// observer. Caller must independently select exact target floor and
    /// retain it; do not supply live state. On partial/corrupt media, the
    /// canonical verifier rejects the next block before accepting it.
    pub fn blackchpok_restore_next(&self,staging:&mut BlackChpokPublicObserver,
        target:BlackChpokPhaseArchiveFloor,gate:&BlackChpokResourceGate)->Result<(),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_check()?;self.blackchpok_scope(staging)?;
        let prior=staging.blackchpok_identity().map_err(E::Archive)?.head.height;
        if prior.checked_add(1)!=Some(target.height)||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT{
            return Err(E::Scope);
        }
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_DEVICE_WORK_BYTES)
            .map_err(E::Resources)?;
        let bytes=blackchpok_read_candidate_bounded(&self.lease.root,target.height+1,BLACKCHPOK_PUBLIC_MAX_BYTES)
            .map_err(E::Storage)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        staging.blackchpok_catch_up(target,&[bytes]).map_err(E::Archive)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        Ok(())
    }
    /// Cabinet-facing historical account view, after separately verified
    /// replay to an independently pinned checkpoint. No spend capability.
    pub fn blackchpok_personal_balance(&self,staging:&BlackChpokPublicObserver,
        expected:BlackChpokPhaseArchiveFloor,asset:BlackChpokAssetId)
        ->Result<Option<BlackChpokPublicBalance>,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_check()?;self.blackchpok_scope(staging)?;
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(staging.blackchpok_identity().map_err(E::Archive)?)!=expected{
            return Err(E::Scope);
        }
        staging.blackchpok_balance(asset,self.grant.account).map_err(E::Archive)
    }
    /// All operations are synchronous and no file handles escape. Consuming
    /// the session releases the lease; OS safe removal is still required.
    pub fn blackchpok_disconnect(self){}
    pub fn blackchpok_revoke(self){self.grant.active=false;}
}

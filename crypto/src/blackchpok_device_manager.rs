//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-MANAGER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: explicit portable public-history enrollment, incremental copy and staged replay.
//! INVARIANT: immutable exact records; no account credentials, consensus or spending authority.
//! BOUNDARY: explicitly selected local root, trusted cabinet policy and capacity observation;
//! no physical USB identity or private export; native eject remains a separate OS request.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{fs,io,path::{Path,PathBuf}};
use aws_lc_rs::digest::{digest,SHA384};
use crate::blackchpok_native_media::{BlackChpokNativeVolume,BlackChpokNativeRemoval};
use super::blackchpok_public_media::BlackChpokPublicMedia;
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
    Adaptive(super::blackchpok_adaptive_archive::BlackChpokAdaptiveError),
}
// Check the entire observed mount, not only the chosen archive folder.
// Inputs are canonical paths from the existing protected-root/OS adapters.
// This is a path boundary, not an attestation against a hostile OS.
fn blackchpok_media_disjoint(media:&Path,protected:&Path)->Result<(),BlackChpokDeviceError>{
    #[cfg(windows)]
    let (media,protected)=(PathBuf::from(media.to_string_lossy().to_ascii_lowercase()),
        PathBuf::from(protected.to_string_lossy().to_ascii_lowercase()));
    if media.starts_with(&protected)||protected.starts_with(&media){
        return Err(BlackChpokDeviceError::Scope);
    }
    Ok(())
}
#[cfg(test)]
mod blackchpok_media_scope_tests{
    use super::*;
    #[test]
    fn blackchpok_live_registry_refuses_changed_authority_before_revoke(){
        let root=crate::blackchpok_storage_lease::blackchpok_tests::BlackChpokTestRoot::blackchpok_new();
        let binding=BlackChpokDeviceBinding{id:[1;48],salt:[2;48],
            genesis:BlackChpokPhaseArchiveFloor{height:0,record_digest:[3;48]},account:[4;32],budget:1024};
        let mut registry=BlackChpokDeviceRegistry::blackchpok_initialize(&root.0,&binding,true,|_|Ok(())).unwrap();
        assert_eq!(registry.blackchpok_head().unwrap().revision,1);
        let path=root.0.join("blackchpok_review_0000000000000001.bin");
        let mut bytes=fs::read(&path).unwrap();bytes[0]^=1;fs::write(&path,&bytes).unwrap();
        assert!(registry.blackchpok_head().is_err());
        assert!(registry.blackchpok_revoke(|_|panic!("must not publish changed authority")).is_err());
        assert!(!root.0.join("blackchpok_review_0000000000000002.bin").exists());
        assert_eq!(fs::read(path).unwrap(),bytes);
    }
    #[test]
    fn blackchpok_authority_sibling_on_selected_mount_is_denied(){
        let mount=Path::new("fixture").join("usb");
        let archive=mount.join("archive");
        let authority=mount.join("registry");
        // Disjoint folders do not imply independent storage.
        assert!(blackchpok_media_disjoint(&archive,&authority).is_ok());
        assert_eq!(blackchpok_media_disjoint(&mount,&authority),Err(BlackChpokDeviceError::Scope));
        assert_eq!(blackchpok_media_disjoint(&mount,&mount),Err(BlackChpokDeviceError::Scope));
        assert_eq!(blackchpok_media_disjoint(&mount,Path::new("fixture")),Err(BlackChpokDeviceError::Scope));
        assert!(blackchpok_media_disjoint(&mount,&Path::new("fixture").join("usb_other")).is_ok());
        #[cfg(windows)]
        assert_eq!(blackchpok_media_disjoint(&mount,&Path::new("FIXTURE").join("USB").join("registry")),Err(BlackChpokDeviceError::Scope));
    }
}
// Sealed: a caller cannot substitute an arbitrary fabricated source.
mod blackchpok_certified_source_seal{
    pub trait BlackChpokSealed{}
    impl BlackChpokSealed for super::BlackChpokPublicObserver{}
    impl BlackChpokSealed for super::super::blackchpok_adaptive_archive::BlackChpokVerifiedSegmentSource<'_>{}
}
pub trait BlackChpokCertifiedSource: blackchpok_certified_source_seal::BlackChpokSealed{
    fn blackchpok_source_height(&self)->Result<u64,BlackChpokDeviceError>;
    fn blackchpok_source_floor(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,BlackChpokDeviceError>;
    fn blackchpok_source_export(&self,prior:BlackChpokPhaseArchiveFloor,end:u64)->Result<Vec<Vec<u8>>,BlackChpokDeviceError>;
}
impl BlackChpokCertifiedSource for BlackChpokPublicObserver{
    fn blackchpok_source_height(&self)->Result<u64,BlackChpokDeviceError>{
        Ok(self.blackchpok_identity().map_err(BlackChpokDeviceError::Archive)?.head.height)
    }
    fn blackchpok_source_floor(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,BlackChpokDeviceError>{
        self.blackchpok_floor_at(height).map_err(BlackChpokDeviceError::Archive)
    }
    fn blackchpok_source_export(&self,prior:BlackChpokPhaseArchiveFloor,end:u64)->Result<Vec<Vec<u8>>,BlackChpokDeviceError>{
        self.blackchpok_export_range(prior,end).map_err(BlackChpokDeviceError::Archive)
    }
}
impl BlackChpokCertifiedSource for super::blackchpok_adaptive_archive::BlackChpokVerifiedSegmentSource<'_>{
    fn blackchpok_source_height(&self)->Result<u64,BlackChpokDeviceError>{
        Ok(self.blackchpok_identity().map_err(BlackChpokDeviceError::Adaptive)?.head.height)
    }
    fn blackchpok_source_floor(&self,height:u64)->Result<BlackChpokPhaseArchiveFloor,BlackChpokDeviceError>{
        self.blackchpok_floor_at(height).map_err(BlackChpokDeviceError::Adaptive)
    }
    fn blackchpok_source_export(&self,prior:BlackChpokPhaseArchiveFloor,end:u64)->Result<Vec<Vec<u8>>,BlackChpokDeviceError>{
        self.blackchpok_export_range(prior,end).map_err(BlackChpokDeviceError::Adaptive)
    }
}

/// Local trusted cabinet policy, not an identity certificate. Deliberately
/// not Clone; the caller must retain revocation policy independently of media.
/// Full public bundles require separate disclosure consent; the account
/// selector is held only in local memory and never written to the export.
pub struct BlackChpokDeviceGrant {
    root:PathBuf,id:[u8;48],genesis:[u8;48],account:BlackChpokAccountId,
    budget:u64,active:bool,public_media:bool,native:Option<BlackChpokNativeVolume>,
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
        Ok(Self{root,id,genesis:genesis.record_digest,account,budget,active:true,public_media:false,native:None})
    }
    fn blackchpok_available(&self,provided:u64)->Result<u64,BlackChpokDeviceError>{
        if let Some(volume)=&self.native{
            Ok(provided.min(volume.blackchpok_refresh(&self.root).map_err(|e|BlackChpokDeviceError::Io(e.kind()))?.blackchpok_available()))
        }else{Ok(provided)}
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
    grant:&'a mut BlackChpokDeviceGrant,backend:BlackChpokDeviceBackend,poisoned:bool,
}

enum BlackChpokDeviceBackend{
    Private(BlackChpokStorageLease),
    Public(BlackChpokPublicMedia),
}
impl BlackChpokDeviceBackend{
    fn blackchpok_open(grant:&BlackChpokDeviceGrant,enroll:bool)->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if grant.public_media{
            Ok(Self::Public(BlackChpokPublicMedia::blackchpok_open(&grant.root)?))
        }else{
            // Recognition must never provision a new private marker.
            if !enroll{
                fs::symlink_metadata(grant.root.join(super::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Io(e.kind()))?;
            }
            Ok(Self::Private(BlackChpokStorageLease::blackchpok_claim(&grant.root).map_err(|e|E::Io(e.kind()))?))
        }
    }
    fn blackchpok_check(&self,root:&Path)->Result<(),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        match self{
            Self::Private(lease)=>{
                if blackchpok_checked_root(root).map_err(|e|E::Io(e.kind()))?!=lease.root{return Err(E::Scope);}
                Ok(())
            }
            Self::Public(media)=>media.blackchpok_check(),
        }
    }
    fn blackchpok_count(&self)->Result<u64,BlackChpokDeviceError>{
        let maximum=BLACKCHPOK_PHASE_STORE_MAX_HEIGHT+1;
        match self{
            Self::Private(lease)=>blackchpok_candidate_count(&lease.root,maximum).map_err(BlackChpokDeviceError::Directory),
            Self::Public(media)=>media.blackchpok_count(maximum),
        }
    }
    fn blackchpok_read(&self,revision:u64,maximum:usize)->Result<Vec<u8>,BlackChpokDeviceError>{
        match self{
            Self::Private(lease)=>blackchpok_read_candidate_bounded(&lease.root,revision,maximum).map_err(BlackChpokDeviceError::Storage),
            Self::Public(media)=>media.blackchpok_read(revision,maximum),
        }
    }
    fn blackchpok_write(&self,revision:u64,bytes:&[u8])->Result<BlackChpokCheckpointSync,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        match self{
            Self::Private(lease)=>{
                blackchpok_store_candidate(&lease.root,revision,bytes).map_err(E::Storage)?;
                blackchpok_resync_candidate(&lease.root,revision,bytes).map_err(E::Storage)
            }
            Self::Public(media)=>media.blackchpok_write(revision,bytes),
        }
    }
    fn blackchpok_resync(&self,revision:u64,bytes:&[u8])->Result<BlackChpokCheckpointSync,BlackChpokDeviceError>{
        match self{
            Self::Private(lease)=>blackchpok_resync_candidate(&lease.root,revision,bytes).map_err(BlackChpokDeviceError::Storage),
            Self::Public(media)=>media.blackchpok_resync(revision,bytes),
        }
    }
    fn blackchpok_size(&self,revision:u64,maximum:usize)->Result<u64,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        match self{
            Self::Private(lease)=>{
                let info=fs::symlink_metadata(lease.root.join(format!("blackchpok_review_{revision:016x}.bin")))
                    .map_err(|e|E::Io(e.kind()))?;
                blackchpok_regular(&info).map_err(|e|E::Io(e.kind()))?;
                if info.len()==0||info.len()>maximum as u64{return Err(E::Layout);}
                Ok(info.len())
            }
            Self::Public(media)=>media.blackchpok_size(revision,maximum),
        }
    }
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
        if grant.blackchpok_available(available)?<BLACKCHPOK_DEVICE_MARKER_BYTES as u64{return Err(E::Budget);}
        let backend=BlackChpokDeviceBackend::blackchpok_open(grant,true)?;
        if backend.blackchpok_count()?!=0{return Err(E::Conflict);}
        let marker=grant.blackchpok_marker();
        backend.blackchpok_write(1,&marker)?;
        Ok(Self{grant,backend,poisoned:false})
    }
    pub fn blackchpok_attach(grant:&'a mut BlackChpokDeviceGrant)->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !grant.active{return Err(E::Denied);}
        let backend=BlackChpokDeviceBackend::blackchpok_open(grant,false)?;
        let session=Self{grant,backend,poisoned:false};
        session.blackchpok_check()?;Ok(session)
    }
    fn blackchpok_check(&self)->Result<(),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if self.poisoned{return Err(E::Poisoned);}
        if !self.grant.active{return Err(E::Denied);}
        self.grant.blackchpok_available(u64::MAX)?;
        self.backend.blackchpok_check(&self.grant.root)?;
        let marker=self.backend.blackchpok_read(1,BLACKCHPOK_DEVICE_MARKER_BYTES)?;
        if marker!=self.grant.blackchpok_marker(){return Err(E::Scope);}
        Ok(())
    }
    fn blackchpok_used(&self,count:u64)->Result<u64,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let mut used=0u64;
        for revision in 1..=count{
            let maximum=if revision==1{BLACKCHPOK_DEVICE_MARKER_BYTES}else{BLACKCHPOK_PUBLIC_MAX_BYTES};
            used=used.checked_add(self.backend.blackchpok_size(revision,maximum)?).ok_or(E::Budget)?;
            if used>self.grant.budget{return Err(E::Budget);}
        }
        Ok(used)
    }
    fn blackchpok_scope(&self,observer:&dyn BlackChpokCertifiedSource)->Result<(),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if observer.blackchpok_source_floor(0)?.record_digest!=self.grant.genesis{
            return Err(E::Scope);
        }
        Ok(())
    }
    /// Verify the complete retained media prefix against the independent
    /// canonical source before a signed service batch. The optional extra
    /// candidate is not accepted here: it still requires exact recovery.
    /// One record at a time, bounded memory, no writes.
    pub fn blackchpok_verify_prefix(&self,source:&dyn BlackChpokCertifiedSource,
        expected:BlackChpokPhaseArchiveFloor,gate:&BlackChpokResourceGate,allow_orphan:bool)
        ->Result<(),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_check()?;self.blackchpok_scope(source)?;
        if expected.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT
            ||source.blackchpok_source_floor(expected.height)?!=expected{return Err(E::Scope);}
        let count=self.backend.blackchpok_count()?;
        if count!=expected.height+1&&(!allow_orphan||count!=expected.height+2){return Err(E::Conflict);}
        self.blackchpok_used(count)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_DEVICE_WORK_BYTES)
            .map_err(E::Resources)?;
        let mut prior=source.blackchpok_source_floor(0)?;
        for height in 1..=expected.height{
            reservation.blackchpok_check().map_err(E::Resources)?;
            let exact=source.blackchpok_source_export(prior,height)?;
            let actual=self.backend.blackchpok_read(height+1,BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            if exact.as_slice()!=[actual].as_slice(){return Err(E::Conflict);}
            prior=source.blackchpok_source_floor(height)?;
        }
        self.blackchpok_check()?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        Ok(())
    }
    /// Append only the next canonical certified block from an independently
    /// retained source. Prior is supplied by the trusted local coordinator,
    /// not inferred from the newest filename. Recheck preceding exact bundle
    /// and new readback; this receipt is not proof of full prefix integrity.
    /// A fresh trusted free-space observation is required per call. Budget
    /// counts logical payload bytes, not filesystem allocation overhead.
    pub fn blackchpok_sync_next(&mut self,source:&dyn BlackChpokCertifiedSource,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate,available:u64)->Result<BlackChpokDeviceCopy,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_check()?;self.blackchpok_scope(source)?;
        if prior.height.checked_add(1)!=Some(target.height)||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT
            ||source.blackchpok_source_floor(prior.height)?!=prior
            ||source.blackchpok_source_floor(target.height)?!=target{return Err(E::Scope);}
        let count=self.backend.blackchpok_count()?;
        if count!=prior.height+1{return Err(E::Conflict);}
        let used=self.blackchpok_used(count)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_DEVICE_WORK_BYTES)
            .map_err(E::Resources)?;
        if prior.height!=0 {
            let previous=source.blackchpok_source_floor(prior.height-1)?;
            let previous_bytes=source.blackchpok_source_export(previous,prior.height)?;
            let stored=self.backend.blackchpok_read(count,BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            if previous_bytes.as_slice()!=[stored].as_slice(){return Err(E::Conflict);}
        }
        let mut bundles=source.blackchpok_source_export(prior,target.height)?;
        let bytes=bundles.pop().ok_or(E::Layout)?;
        if !bundles.is_empty(){return Err(E::Layout);}
        let size=bytes.len() as u64;
        if size>self.grant.blackchpok_available(available)?||used.checked_add(size).ok_or(E::Budget)?>self.grant.budget{return Err(E::Budget);}
        self.blackchpok_check()?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        // A write can become uncertain even if the OS reports an error.
        // Never overwrite or automatically adopt a suffix after failure.
        self.poisoned=true;
        let sync=self.backend.blackchpok_write(count+1,&bytes)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        self.poisoned=false;
        Ok(BlackChpokDeviceCopy{floor:target,copied_bytes:size,sync})
    }
    /// Explicit recovery of exactly one complete unretained suffix. The
    /// independent floor, certified source and new retention callback are
    /// mandatory; torn/extra/divergent records remain untouched.
    pub fn blackchpok_recover_next(&mut self,source:&dyn BlackChpokCertifiedSource,
        prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate,retain:impl FnOnce(BlackChpokDeviceCopy)->Result<(),()>)
        ->Result<BlackChpokDeviceCopy,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_check()?;self.blackchpok_scope(source)?;
        if prior.height.checked_add(1)!=Some(target.height)||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT
            ||source.blackchpok_source_floor(prior.height)?!=prior
            ||source.blackchpok_source_floor(target.height)?!=target{return Err(E::Scope);}
        let count=self.backend.blackchpok_count()?;
        if count!=target.height+1{return Err(E::Conflict);}
        self.blackchpok_used(count)?;
        let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_DEVICE_WORK_BYTES)
            .map_err(E::Resources)?;
        if prior.height!=0{
            let predecessor=source.blackchpok_source_floor(prior.height-1)?;
            let exact=source.blackchpok_source_export(predecessor,prior.height)?;
            let actual=self.backend.blackchpok_read(count-1,BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            if exact.as_slice()!=[actual].as_slice(){return Err(E::Conflict);}
        }
        let exact=source.blackchpok_source_export(prior,target.height)?;
        let [bytes]=exact.as_slice()else{return Err(E::Layout);};
        self.blackchpok_check()?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        self.poisoned=true;
        let sync=self.backend.blackchpok_resync(count,bytes)?;
        reservation.blackchpok_check().map_err(E::Resources)?;
        // Zero copied bytes: this only revalidates/resyncs existing data.
        let receipt=BlackChpokDeviceCopy{floor:target,copied_bytes:0,sync};
        retain(receipt).map_err(|_|E::Poisoned)?;
        self.poisoned=false;
        Ok(receipt)
    }
    /// Copy at most four successive certified records, retaining each exact
    /// receipt outside the media before exposing progress. On failure the
    /// caller resumes only from its independently retained floor; an
    /// uncertain suffix is never overwritten or automatically adopted.
    pub fn blackchpok_sync_retained(&mut self,source:&dyn BlackChpokCertifiedSource,
        mut prior:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,
        gate:&BlackChpokResourceGate,mut available:impl FnMut()->Result<u64,BlackChpokDeviceError>,
        mut retain:impl FnMut(BlackChpokDeviceCopy)->Result<(),()>)
        ->Result<BlackChpokPhaseArchiveFloor,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let count=target.height.checked_sub(prior.height).ok_or(E::Scope)?;
        if count==0||count>4||source.blackchpok_source_floor(target.height)?!=target{
            return Err(E::Scope);
        }
        while prior.height<target.height{
            let next=source.blackchpok_source_floor(prior.height+1)?;
            let receipt=self.blackchpok_sync_next(source,prior,next,gate,available()?)?;
            self.poisoned=true;
            retain(receipt).map_err(|_|E::Poisoned)?;
            self.poisoned=false;
            prior=receipt.floor;
        }
        Ok(prior)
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
        let bytes=self.backend.blackchpok_read(target.height+1,BLACKCHPOK_PUBLIC_MAX_BYTES)?;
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
    /// Readiness for requesting OS safe removal, not a claim of OS ejection.
    /// A failed or uncertain session still releases its handles on return,
    /// but must be reconciled independently and never reported verified.
    pub fn blackchpok_prepare_eject(self)->Result<(),BlackChpokDeviceError>{
        self.blackchpok_check()?;
        self.blackchpok_used(self.backend.blackchpok_count()?)?;
        Ok(())
    }
    /// Native unmount requires a current observed USB volume and explicit
    /// consent. Release all archive handles before the OS request.
    pub fn blackchpok_unmount(self,consent:bool)->Result<BlackChpokNativeRemoval,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !consent{return Err(E::Denied);}
        let volume=self.grant.native.clone().ok_or(E::Denied)?;
        self.blackchpok_prepare_eject()?;
        volume.blackchpok_unmount(true).map_err(|e|E::Io(e.kind()))
    }
    /// Session-local revocation. Registered grants additionally require
    /// durable registry revocation after this session has been released.
    pub fn blackchpok_revoke(self){self.grant.active=false;}
}


// Dedicated private local registry, independent of the removable media.
// The account association is only a salted binding commitment; the
// authenticated cabinet must independently retain the binding secret and
// exact current head. No secret or path is stored in registry records.
const BLACKCHPOK_DEVICE_REGISTRY_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:REGISTRY:v1\0";
const BLACKCHPOK_DEVICE_BINDING_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:BINDING:v1\0";
const BLACKCHPOK_DEVICE_REGISTRY_BYTES:usize=BLACKCHPOK_DEVICE_REGISTRY_DOMAIN.len()+48+1+48;

pub struct BlackChpokDeviceBinding{
    pub id:[u8;48],pub genesis:BlackChpokPhaseArchiveFloor,pub account:BlackChpokAccountId,
    pub budget:u64,pub salt:[u8;48],
}
impl BlackChpokDeviceBinding{
    fn blackchpok_digest(&self)->Result<[u8;48],BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if self.id==[0;48]||self.salt==[0;48]||self.id==self.salt||self.genesis.height!=0
            ||self.genesis.record_digest==[0;48]||self.account==[0;32]{return Err(E::Scope);}
        if self.budget<BLACKCHPOK_DEVICE_MARKER_BYTES as u64{return Err(E::Budget);}
        let mut bytes=BLACKCHPOK_DEVICE_BINDING_DOMAIN.to_vec();
        bytes.extend_from_slice(&self.salt);bytes.extend_from_slice(&self.id);
        bytes.extend_from_slice(&self.genesis.record_digest);bytes.extend_from_slice(&self.account);
        bytes.extend_from_slice(&self.budget.to_be_bytes());
        Ok(digest(&SHA384,&bytes).as_ref().try_into().expect("SHA-384 width"))
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokDeviceRegistryHead{pub revision:u64,pub digest:[u8;48]}
fn blackchpok_registry_record(binding:[u8;48],revoked:bool,prior:[u8;48])->Vec<u8>{
    let mut bytes=BLACKCHPOK_DEVICE_REGISTRY_DOMAIN.to_vec();
    bytes.extend_from_slice(&binding);bytes.push(u8::from(revoked));bytes.extend_from_slice(&prior);
    bytes
}
const BLACKCHPOK_DEVICE_SUCCESSOR_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:SUCCESSOR:v1\0";
const BLACKCHPOK_DEVICE_TERMINAL_MAX:usize=BLACKCHPOK_DEVICE_REGISTRY_BYTES+BLACKCHPOK_DEVICE_SUCCESSOR_DOMAIN.len()+48;
/// Preserve ordinary revocation bytes; a rotation terminal record adds
/// a domain-separated exact successor proof commitment.
fn blackchpok_registry_terminal(binding:[u8;48],prior:[u8;48],successor:Option<[u8;48]>)->Vec<u8>{
    let mut bytes=blackchpok_registry_record(binding,true,prior);
    if let Some(commitment)=successor{
        bytes.extend_from_slice(BLACKCHPOK_DEVICE_SUCCESSOR_DOMAIN);
        bytes.extend_from_slice(&commitment);
    }
    bytes
}
fn blackchpok_registry_terminal_valid(bytes:&[u8],binding:[u8;48],prior:[u8;48])->bool{
    let base=blackchpok_registry_terminal(binding,prior,None);
    let Some(rest)=bytes.strip_prefix(base.as_slice())else{return false;};
    if rest.is_empty(){return true;}
    rest.strip_prefix(BLACKCHPOK_DEVICE_SUCCESSOR_DOMAIN)
        .is_some_and(|commitment|commitment.len()==48&&commitment.iter().any(|&b|b!=0))
}
fn blackchpok_registry_head(revision:u64,bytes:&[u8])->BlackChpokDeviceRegistryHead{
    BlackChpokDeviceRegistryHead{revision,digest:digest(&SHA384,bytes).as_ref().try_into().expect("SHA-384 width")}
}
pub struct BlackChpokDeviceRegistry{
    lease:BlackChpokStorageLease,binding:[u8;48],head:BlackChpokDeviceRegistryHead,poisoned:bool,
}
/// The mutable registry borrow prevents concurrent grants or revocation
/// through this local authority while a device session is alive.
pub struct BlackChpokRegisteredGrant<'a>{
    _registry:&'a mut BlackChpokDeviceRegistry,grant:BlackChpokDeviceGrant,
}
impl BlackChpokRegisteredGrant<'_>{
    pub fn blackchpok_enroll(&mut self,available:u64)->Result<BlackChpokDeviceSession<'_>,BlackChpokDeviceError>{
        BlackChpokDeviceSession::blackchpok_enroll(&mut self.grant,available)
    }
    pub fn blackchpok_attach(&mut self)->Result<BlackChpokDeviceSession<'_>,BlackChpokDeviceError>{
        BlackChpokDeviceSession::blackchpok_attach(&mut self.grant)
    }
}
impl BlackChpokDeviceRegistry{
    /// Explicit enrollment by a trusted authenticated cabinet. Salt and ID
    /// must be independently generated with an approved CSPRNG by that host.
    /// Callback must independently retain the exact new head before exposure.
    pub fn blackchpok_initialize(root:&Path,binding:&BlackChpokDeviceBinding,consent:bool,
        retain:impl FnOnce(BlackChpokDeviceRegistryHead)->Result<(),()>)->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !consent{return Err(E::Denied);}
        let binding=binding.blackchpok_digest()?;
        let lease=BlackChpokStorageLease::blackchpok_claim(root).map_err(|e|E::Io(e.kind()))?;
        if blackchpok_candidate_count(&lease.root,2).map_err(E::Directory)?!=0{return Err(E::Conflict);}
        let bytes=blackchpok_registry_record(binding,false,[0;48]);
        let head=blackchpok_registry_head(1,&bytes);
        blackchpok_store_candidate(&lease.root,1,&bytes).map_err(E::Storage)?;
        blackchpok_resync_candidate(&lease.root,1,&bytes).map_err(E::Storage)?;
        retain(head).map_err(|_|E::Poisoned)?;
        Ok(Self{lease,binding,head,poisoned:false})
    }
    pub fn blackchpok_open(root:&Path,binding:&BlackChpokDeviceBinding,expected:BlackChpokDeviceRegistryHead)
        ->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let binding=binding.blackchpok_digest()?;
        if !(1..=2).contains(&expected.revision)||expected.digest==[0;48]{return Err(E::Scope);}
        fs::symlink_metadata(root.join(super::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Io(e.kind()))?;
        let lease=BlackChpokStorageLease::blackchpok_claim(root).map_err(|e|E::Io(e.kind()))?;
        if blackchpok_candidate_count(&lease.root,2).map_err(E::Directory)?!=expected.revision{return Err(E::Conflict);}
        let first=blackchpok_registry_record(binding,false,[0;48]);
        if blackchpok_read_candidate_bounded(&lease.root,1,BLACKCHPOK_DEVICE_REGISTRY_BYTES).map_err(E::Storage)?!=first{
            return Err(E::Scope);
        }
        let first_head=blackchpok_registry_head(1,&first);
        let last=if expected.revision==1{first}else{
            let bytes=blackchpok_read_candidate_bounded(&lease.root,2,BLACKCHPOK_DEVICE_TERMINAL_MAX).map_err(E::Storage)?;
            if !blackchpok_registry_terminal_valid(&bytes,binding,first_head.digest){return Err(E::Scope);}
            bytes
        };
        if blackchpok_registry_head(expected.revision,&last)!=expected{return Err(E::Scope);}
        blackchpok_resync_candidate(&lease.root,expected.revision,&last).map_err(E::Storage)?;
        Ok(Self{lease,binding,head:expected,poisoned:false})
    }
    pub fn blackchpok_head(&self)->Result<BlackChpokDeviceRegistryHead,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if self.poisoned{return Err(E::Poisoned);}
        if blackchpok_candidate_count(&self.lease.root,2).map_err(E::Directory)?!=self.head.revision{return Err(E::Conflict);}
        let first=blackchpok_registry_record(self.binding,false,[0;48]);
        if blackchpok_read_candidate_bounded(&self.lease.root,1,BLACKCHPOK_DEVICE_REGISTRY_BYTES).map_err(E::Storage)?!=first{
            return Err(E::Conflict);
        }
        let last=if self.head.revision==1{first}else{
            let bytes=blackchpok_read_candidate_bounded(&self.lease.root,2,BLACKCHPOK_DEVICE_TERMINAL_MAX).map_err(E::Storage)?;
            if !blackchpok_registry_terminal_valid(&bytes,self.binding,blackchpok_registry_head(1,&first).digest){return Err(E::Conflict);}
            bytes
        };
        if blackchpok_registry_head(self.head.revision,&last)!=self.head{return Err(E::Conflict);}
        Ok(self.head)
    }
    pub fn blackchpok_revoke(&mut self,retain:impl FnOnce(BlackChpokDeviceRegistryHead)->Result<(),()>)
        ->Result<BlackChpokDeviceRegistryHead,BlackChpokDeviceError>{
        self.blackchpok_revoke_with_successor(None,retain)
    }
    fn blackchpok_revoke_with_successor(&mut self,successor:Option<[u8;48]>,
        retain:impl FnOnce(BlackChpokDeviceRegistryHead)->Result<(),()>)
        ->Result<BlackChpokDeviceRegistryHead,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if self.blackchpok_head()?.revision!=1||successor==Some([0;48]){return Err(E::Denied);}
        let bytes=blackchpok_registry_terminal(self.binding,self.head.digest,successor);
        let next=blackchpok_registry_head(2,&bytes);
        self.poisoned=true;
        blackchpok_store_candidate(&self.lease.root,2,&bytes).map_err(E::Storage)?;
        blackchpok_resync_candidate(&self.lease.root,2,&bytes).map_err(E::Storage)?;
        retain(next).map_err(|_|E::Poisoned)?;
        self.head=next;self.poisoned=false;Ok(next)
    }
    /// New explicit selection on each connect; no remembered mount path,
    /// USB serial or cloneable marker can substitute for current consent.
    /// The host must independently check the mount is a local intended
    /// removable device, and supply fresh capacity per write.
    pub fn blackchpok_select<'a>(&'a mut self,root:&Path,binding:&BlackChpokDeviceBinding,consent:bool)
        ->Result<BlackChpokRegisteredGrant<'a>,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !consent||self.blackchpok_head()?.revision!=1{return Err(E::Denied);}
        if self.binding!=binding.blackchpok_digest()?{return Err(E::Scope);}
        let media=BlackChpokPublicMedia::blackchpok_open(root)?;
        let root=media.blackchpok_root().to_path_buf();
        blackchpok_media_disjoint(&root,&self.lease.root)?;
        let grant=BlackChpokDeviceGrant{root,id:binding.id,genesis:binding.genesis.record_digest,
            account:binding.account,budget:binding.budget,active:true,public_media:true,native:None};
        Ok(BlackChpokRegisteredGrant{_registry:self,grant})
    }
    /// Native cabinet entry: exact independently retained registry and
    /// explicit selection of a freshly observed USB volume. The lower-level
    /// public archive review API remains for synthetic fixtures.
    pub fn blackchpok_select_native<'a>(&'a mut self,root:&Path,binding:&BlackChpokDeviceBinding,
        volume:&BlackChpokNativeVolume,consent:bool)->Result<BlackChpokRegisteredGrant<'a>,BlackChpokDeviceError>{
        if !consent{return Err(BlackChpokDeviceError::Denied);}
        let observed=volume.blackchpok_refresh(root).map_err(|e|BlackChpokDeviceError::Io(e.kind()))?;
        blackchpok_media_disjoint(observed.blackchpok_mount(),&self.lease.root)?;
        let mut grant=self.blackchpok_select(root,binding,true)?;
        grant.grant.native=Some(observed);
        Ok(grant)
    }
}

#[path = "blackchpok_device_service.rs"]
pub mod blackchpok_device_service;

#[path = "blackchpok_device_profile.rs"]
pub mod blackchpok_device_profile;

//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-PERSISTENT-POLICY; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: independently retained, signed, bounded reconnect policy for public archive copies.
//! INVARIANT: exact generation, scope, certified ceiling, revocation and no automatic adoption.
//! BOUNDARY: trusted local provisioner, independent floor and scheduler; cloneable media.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use super::*;
const BLACKCHPOK_RECONNECT_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:RECONNECT:v1\0";
const BLACKCHPOK_RECONNECT_REVOKE:&[u8]=b"BLACKCHPOK:DEVICE:RECONNECT:REVOKE:v1\0";
const BLACKCHPOK_RECONNECT_MAX:usize=8192;
use BlackChpokDeviceError as E;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokReconnectHead{pub revision:u64,pub digest:[u8;48]}
pub struct BlackChpokReconnectApproval{
    message:Vec<u8>,issued:Instant,status:BlackChpokDeviceStatus,target:BlackChpokPhaseArchiveFloor,
    root:PathBuf,volume:Option<BlackChpokNativeVolume>,
}
impl BlackChpokReconnectApproval{
    pub fn blackchpok_message(&self)->&[u8]{&self.message}
}
pub struct BlackChpokReconnectPolicy{
    lease:BlackChpokStorageLease,head:BlackChpokReconnectHead,scope:[u8;48],
    status:BlackChpokDeviceStatus,target:BlackChpokPhaseArchiveFloor,
    root:PathBuf,volume:Option<BlackChpokNativeVolume>,poisoned:bool,
}
fn blackchpok_reconnect_hash(bytes:&[u8])->[u8;48]{digest(&SHA384,bytes).as_ref().try_into().expect("SHA-384")}
fn blackchpok_reconnect_message(scope:[u8;48],status:BlackChpokDeviceStatus,target:BlackChpokPhaseArchiveFloor,
    root:&Path,volume:Option<&BlackChpokNativeVolume>,nonce:[u8;48])->Result<Vec<u8>,E>{
    let path=root.as_os_str().as_encoded_bytes();
    if nonce==[0;48]||path.is_empty()||path.len()>4096||status.registry.revision!=1
        ||target.height<=status.progress.height||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT
        ||target.height>BLACKCHPOK_RECOVERY_JOURNAL_MAX||target.record_digest==[0;48]{return Err(E::Scope);}
    let mut bytes=BLACKCHPOK_RECONNECT_DOMAIN.to_vec();
    bytes.extend_from_slice(&scope);bytes.extend_from_slice(&nonce);
    bytes.extend_from_slice(&status.registry.digest);
    bytes.extend_from_slice(&status.progress.height.to_be_bytes());bytes.extend_from_slice(&status.progress.record_digest);
    bytes.extend_from_slice(&target.height.to_be_bytes());bytes.extend_from_slice(&target.record_digest);
    bytes.extend_from_slice(&(path.len()as u32).to_be_bytes());bytes.extend_from_slice(path);
    bytes.push(u8::from(volume.is_some()));
    if let Some(v)=volume{
        let (identity,device)=v.blackchpok_observation();
        let mut observed=Vec::new();
        for value in [identity,device]{
            if value.len()>4096{return Err(E::Scope);}
            observed.extend_from_slice(&(value.len()as u32).to_be_bytes());observed.extend_from_slice(value.as_bytes());
        }
        bytes.extend_from_slice(&blackchpok_reconnect_hash(&observed));
    }
    if bytes.len()+BLACKCHPOK_ML_DSA_SIGNATURE_BYTES>BLACKCHPOK_RECONNECT_MAX{return Err(E::Scope);}
    Ok(bytes)
}
impl BlackChpokDeviceService{
    fn blackchpok_reconnect_root(&self,root:&Path,volume:Option<&BlackChpokNativeVolume>)->Result<(PathBuf,Option<BlackChpokNativeVolume>),E>{
        let root=BlackChpokPublicMedia::blackchpok_open(root)?.blackchpok_root().to_path_buf();
        for p in [&self.registry.lease.root,self.policy.blackchpok_root(),self.progress.blackchpok_root()]{
            if root.starts_with(p)||p.starts_with(&root){return Err(E::Scope);}
        }
        let volume=volume.map(|v|v.blackchpok_refresh(&root).map_err(|e|E::Io(e.kind()))).transpose()?;
        Ok((root,volume))
    }
    /// Host must display exact destination and ceiling, and obtain explicit
    /// independent approval. Native observation is mandatory in real host
    /// integration; None is only a trusted review fixture.
    pub fn blackchpok_prepare_reconnect(&mut self,root:&Path,volume:Option<&BlackChpokNativeVolume>,
        source:&BlackChpokPublicObserver,target:BlackChpokPhaseArchiveFloor)->Result<BlackChpokReconnectApproval,E>{
        self.blackchpok_stop_auto_sync();
        let status=self.blackchpok_status()?;
        let (root,volume)=self.blackchpok_reconnect_root(root,volume)?;
        if source.blackchpok_floor_at(0).map_err(E::Archive)?!=self.binding.genesis
            ||source.blackchpok_floor_at(status.progress.height).map_err(E::Archive)?!=status.progress
            ||source.blackchpok_floor_at(target.height).map_err(E::Archive)?!=target{return Err(E::Scope);}
        let mut nonce=[0;48];SystemRandom::new().fill(&mut nonce).map_err(|_|E::Denied)?;
        let message=blackchpok_reconnect_message(self.policy_scope,status,target,&root,volume.as_ref(),nonce)?;
        Ok(BlackChpokReconnectApproval{message,issued:Instant::now(),status,target,root,volume})
    }
    fn blackchpok_reconnect_lease(&self,policy_root:&Path,media:&Path)->Result<BlackChpokStorageLease,E>{
        let root=blackchpok_checked_root(policy_root).map_err(|e|E::Io(e.kind()))?;
        for p in [&self.registry.lease.root,self.policy.blackchpok_root(),self.progress.blackchpok_root(),media]{
            if root.starts_with(p)||p.starts_with(&root){return Err(E::Scope);}
        }
        BlackChpokStorageLease::blackchpok_claim(&root).map_err(|e|E::Io(e.kind()))
    }
    /// One generation, independently retained before exposure. Revocation
    /// is terminal for this generation. Never overwrite/reuse its root.
    pub fn blackchpok_commit_reconnect(&mut self,policy_root:&Path,approval:BlackChpokReconnectApproval,
        signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],retain:impl FnOnce(BlackChpokReconnectHead)->Result<(),()>)
        ->Result<BlackChpokReconnectPolicy,E>{
        self.blackchpok_stop_auto_sync();
        if approval.issued.elapsed()>=BLACKCHPOK_DEVICE_CHALLENGE_LIFETIME
            ||self.blackchpok_status()?!=approval.status{return Err(E::Denied);}
        blackchpok_verify_mldsa65(&self.authority,&approval.message,signature).map_err(|_|E::Denied)?;
        let (root,volume)=self.blackchpok_reconnect_root(&approval.root,approval.volume.as_ref())?;
        let lease=self.blackchpok_reconnect_lease(policy_root,&root)?;
        if blackchpok_candidate_count(&lease.root,2).map_err(E::Directory)?!=0{return Err(E::Conflict);}
        let mut bytes=approval.message;bytes.extend_from_slice(signature);
        let head=BlackChpokReconnectHead{revision:1,digest:blackchpok_reconnect_hash(&bytes)};
        blackchpok_store_candidate(&lease.root,1,&bytes).map_err(E::Storage)?;
        blackchpok_resync_candidate(&lease.root,1,&bytes).map_err(E::Storage)?;
        retain(head).map_err(|_|E::Poisoned)?;
        Ok(BlackChpokReconnectPolicy{lease,head,scope:self.policy_scope,status:approval.status,
            target:approval.target,root,volume,poisoned:false})
    }
    /// Reopen only the exact independent generation head and original
    /// approved scope. No disk-selected "latest" and no automatic regrant.
    pub fn blackchpok_open_reconnect(&self,policy_root:&Path,root:&Path,volume:Option<&BlackChpokNativeVolume>,
        approved:BlackChpokDeviceStatus,target:BlackChpokPhaseArchiveFloor,expected:BlackChpokReconnectHead)
        ->Result<BlackChpokReconnectPolicy,E>{
        let (root,volume)=self.blackchpok_reconnect_root(root,volume)?;
        std::fs::symlink_metadata(policy_root.join(super::super::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Io(e.kind()))?;
        let lease=self.blackchpok_reconnect_lease(policy_root,&root)?;
        if expected.revision!=1||blackchpok_candidate_count(&lease.root,2).map_err(E::Directory)?!=1{
            return Err(E::Denied);
        }
        let bytes=blackchpok_read_candidate_bounded(&lease.root,1,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
        if blackchpok_reconnect_hash(&bytes)!=expected.digest{return Err(E::Conflict);}
        let n=BLACKCHPOK_RECONNECT_DOMAIN.len()+48;
        let nonce=bytes.get(n..n+48).ok_or(E::Layout)?.try_into().map_err(|_|E::Layout)?;
        let message=blackchpok_reconnect_message(self.policy_scope,approved,target,&root,volume.as_ref(),nonce)?;
        let signature=bytes.strip_prefix(message.as_slice()).ok_or(E::Scope)?.try_into().map_err(|_|E::Layout)?;
        blackchpok_verify_mldsa65(&self.authority,&message,signature).map_err(|_|E::Denied)?;
        let current=self.blackchpok_status()?;
        if current.registry!=approved.registry||current.progress.height<approved.progress.height
            ||current.progress.height>target.height{return Err(E::Denied);}
        Ok(BlackChpokReconnectPolicy{lease,head:expected,scope:self.policy_scope,status:approved,target,root,volume,poisoned:false})
    }
    /// One verified batch from an explicitly retained persistent grant.
    /// Host controls scheduling and must stop on any error. No private key
    /// is accessed. No write or new challenge when the ceiling is reached.
    pub fn blackchpok_reconnect_next(&mut self,policy:&BlackChpokReconnectPolicy,
        source:&BlackChpokPublicObserver,gate:&BlackChpokResourceGate,available:u64)
        ->Result<Option<BlackChpokDeviceOutcome>,E>{
        self.blackchpok_stop_auto_sync();
        if policy.poisoned||policy.head.revision!=1||policy.scope!=self.policy_scope{return Err(E::Denied);}
        if blackchpok_candidate_count(&policy.lease.root,2).map_err(E::Directory)?!=1{return Err(E::Conflict);}
        let bytes=blackchpok_read_candidate_bounded(&policy.lease.root,1,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
        if blackchpok_reconnect_hash(&bytes)!=policy.head.digest{return Err(E::Conflict);}
        let status=self.blackchpok_status()?;
        if status.registry!=policy.status.registry||status.progress.height<policy.status.progress.height
            ||status.progress.height>policy.target.height
            ||source.blackchpok_floor_at(0).map_err(E::Archive)?!=self.binding.genesis
            ||source.blackchpok_floor_at(policy.status.progress.height).map_err(E::Archive)?!=policy.status.progress
            ||source.blackchpok_floor_at(status.progress.height).map_err(E::Archive)?!=status.progress
            ||source.blackchpok_floor_at(policy.target.height).map_err(E::Archive)?!=policy.target{return Err(E::Denied);}
        if status.progress==policy.target{return Ok(None);}
        let (root,volume)=self.blackchpok_reconnect_root(&policy.root,policy.volume.as_ref())?;
        let target=source.blackchpok_floor_at(policy.target.height.min(status.progress.height+4)).map_err(E::Archive)?;
        let request=BlackChpokPendingDevice{operation:BlackChpokDeviceOperation::Sync(target),root:Some(root),
            volume,status,message:Vec::new(),issued:Instant::now()};
        self.blackchpok_execute_request(request,Some(source),gate,available).map(Some)
    }
}
impl BlackChpokReconnectPolicy{
    pub fn blackchpok_head(&self)->Result<BlackChpokReconnectHead,E>{if self.poisoned{Err(E::Poisoned)}else{Ok(self.head)}}
    /// Disabling a grant never requires access to the signing key and
    /// never deletes history. Serialized with the live policy lease.
    pub fn blackchpok_revoke(&mut self,retain:impl FnOnce(BlackChpokReconnectHead)->Result<(),()>)->Result<BlackChpokReconnectHead,E>{
        if self.poisoned||self.head.revision!=1{return Err(E::Denied);}
        if blackchpok_candidate_count(&self.lease.root,2).map_err(E::Directory)?!=1{return Err(E::Conflict);}
        let mut bytes=BLACKCHPOK_RECONNECT_REVOKE.to_vec();bytes.extend_from_slice(&self.head.digest);
        let head=BlackChpokReconnectHead{revision:2,digest:blackchpok_reconnect_hash(&bytes)};
        self.poisoned=true;
        blackchpok_store_candidate(&self.lease.root,2,&bytes).map_err(E::Storage)?;
        blackchpok_resync_candidate(&self.lease.root,2,&bytes).map_err(E::Storage)?;
        retain(head).map_err(|_|E::Poisoned)?;
        self.head=head;self.poisoned=false;Ok(head)
    }
}

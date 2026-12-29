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
        self.blackchpok_service_media_root(root,volume)
    }
    /// Host must display exact destination and ceiling, and obtain explicit
    /// independent approval. Native observation is mandatory in real host
    /// integration; None is only a trusted review fixture.
    pub fn blackchpok_prepare_reconnect(&mut self,root:&Path,volume:Option<&BlackChpokNativeVolume>,
        source:&dyn BlackChpokCertifiedSource,target:BlackChpokPhaseArchiveFloor)->Result<BlackChpokReconnectApproval,E>{
        self.blackchpok_stop_auto_sync();
        let status=self.blackchpok_status()?;
        let (root,volume)=self.blackchpok_reconnect_root(root,volume)?;
        if source.blackchpok_source_floor(0)?!=self.binding.genesis
            ||source.blackchpok_source_floor(status.progress.height)?!=status.progress
            ||source.blackchpok_source_floor(target.height)?!=target{return Err(E::Scope);}
        let mut nonce=[0;48];SystemRandom::new().fill(&mut nonce).map_err(|_|E::Denied)?;
        let message=blackchpok_reconnect_message(self.policy_scope,status,target,&root,volume.as_ref(),nonce)?;
        Ok(BlackChpokReconnectApproval{message,issued:Instant::now(),status,target,root,volume})
    }
    fn blackchpok_reconnect_lease(&self,policy_root:&Path,media:&Path)->Result<BlackChpokStorageLease,E>{
        let root=blackchpok_checked_root(policy_root).map_err(|e|E::Io(e.kind()))?;
        for p in [&self.registry.lease.root,self.policy.blackchpok_root(),self.progress.blackchpok_root(),media]{
            blackchpok_media_disjoint(&root,p)?;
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
        let boundary=volume.as_ref().map(|v|v.blackchpok_mount()).unwrap_or(root.as_path());
        let lease=self.blackchpok_reconnect_lease(policy_root,boundary)?;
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
        std::fs::symlink_metadata(policy_root.join(crate::blackchpok_storage_lease::BLACKCHPOK_LEASE_NAME)).map_err(|e|E::Io(e.kind()))?;
        let boundary=volume.as_ref().map(|v|v.blackchpok_mount()).unwrap_or(root.as_path());
        let lease=self.blackchpok_reconnect_lease(policy_root,boundary)?;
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
        source:&dyn BlackChpokCertifiedSource,gate:&BlackChpokResourceGate,available:u64)
        ->Result<Option<BlackChpokDeviceOutcome>,E>{
        self.blackchpok_stop_auto_sync();
        if policy.poisoned||policy.head.revision!=1||policy.scope!=self.policy_scope{return Err(E::Denied);}
        if blackchpok_candidate_count(&policy.lease.root,2).map_err(E::Directory)?!=1{return Err(E::Conflict);}
        let bytes=blackchpok_read_candidate_bounded(&policy.lease.root,1,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
        if blackchpok_reconnect_hash(&bytes)!=policy.head.digest{return Err(E::Conflict);}
        let status=self.blackchpok_status()?;
        if status.registry!=policy.status.registry||status.progress.height<policy.status.progress.height
            ||status.progress.height>policy.target.height
            ||source.blackchpok_source_floor(0)?!=self.binding.genesis
            ||source.blackchpok_source_floor(policy.status.progress.height)?!=policy.status.progress
            ||source.blackchpok_source_floor(status.progress.height)?!=status.progress
            ||source.blackchpok_source_floor(policy.target.height)?!=policy.target{return Err(E::Denied);}
        if status.progress==policy.target{return Ok(None);}
        let (root,volume)=self.blackchpok_reconnect_root(&policy.root,policy.volume.as_ref())?;
        let boundary=volume.as_ref().map(|v|v.blackchpok_mount()).unwrap_or(root.as_path());
        blackchpok_media_disjoint(boundary,&policy.lease.root)?;
        let target=source.blackchpok_source_floor(policy.target.height.min(status.progress.height+4))?;
        let request=BlackChpokPendingDevice{operation:BlackChpokDeviceOperation::Sync(target),root:Some(root),
            volume,status,message:Vec::new(),issued:Instant::now()};
        self.blackchpok_execute_request(request,Some(source),gate,available).map(Some)
    }
}
impl BlackChpokReconnectPolicy{
    pub fn blackchpok_head(&self)->Result<BlackChpokReconnectHead,E>{
        if self.poisoned{return Err(E::Poisoned);}
        if blackchpok_candidate_count(&self.lease.root,2).map_err(E::Directory)?!=self.head.revision{return Err(E::Conflict);}
        let first=blackchpok_read_candidate_bounded(&self.lease.root,1,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
        let original=BlackChpokReconnectHead{revision:1,digest:blackchpok_reconnect_hash(&first)};
        if self.head.revision==1{
            if original!=self.head{return Err(E::Conflict);}
        }else{
            let terminal=blackchpok_read_candidate_bounded(&self.lease.root,2,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
            if terminal!=blackchpok_reconnect_revocation(original)||blackchpok_reconnect_hash(&terminal)!=self.head.digest{
                return Err(E::Conflict);
            }
        }
        Ok(self.head)
    }
    /// Disabling a grant never requires access to the signing key and
    /// never deletes history. Serialized with the live policy lease.
    pub fn blackchpok_revoke(&mut self,retain:impl FnOnce(BlackChpokReconnectHead)->Result<(),()>)->Result<BlackChpokReconnectHead,E>{
        if self.blackchpok_head()?.revision!=1{return Err(E::Denied);}
        let mut bytes=BLACKCHPOK_RECONNECT_REVOKE.to_vec();bytes.extend_from_slice(&self.head.digest);
        let head=BlackChpokReconnectHead{revision:2,digest:blackchpok_reconnect_hash(&bytes)};
        self.poisoned=true;
        blackchpok_store_candidate(&self.lease.root,2,&bytes).map_err(E::Storage)?;
        blackchpok_resync_candidate(&self.lease.root,2,&bytes).map_err(E::Storage)?;
        retain(head).map_err(|_|E::Poisoned)?;
        self.head=head;self.poisoned=false;Ok(head)
    }
}


/// Protected, separately provisioned authority for one reconnect generation.
/// The caller still needs an independently pinned minimum head. Separate
/// directories do not establish physical independence or stop host rollback.
pub struct BlackChpokAnchoredReconnect{
    policy:BlackChpokReconnectPolicy,anchor:BlackChpokRecoveryAnchorStore,scope:[u8;48],
}
fn blackchpok_reconnect_anchor_head(head:BlackChpokReconnectHead)->BlackChpokRecoveryJournalHead{
    BlackChpokRecoveryJournalHead{revision:head.revision,digest:head.digest}
}
fn blackchpok_reconnect_initial(scope:[u8;48])->BlackChpokRecoveryJournalHead{
    let mut bytes=b"BLACKCHPOK:DEVICE:RECONNECT:INITIAL:v1\0".to_vec();
    bytes.extend_from_slice(&scope);
    BlackChpokRecoveryJournalHead{revision:0,digest:blackchpok_reconnect_hash(&bytes)}
}
fn blackchpok_reconnect_revocation(head:BlackChpokReconnectHead)->Vec<u8>{
    let mut bytes=BLACKCHPOK_RECONNECT_REVOKE.to_vec();bytes.extend_from_slice(&head.digest);bytes
}
impl BlackChpokDeviceService{
    fn blackchpok_reconnect_anchor_roots(&self,policy_root:&Path,anchor_root:&Path,media:Option<&Path>)
        ->Result<(PathBuf,PathBuf,[u8;48]),E>{
        let policy=blackchpok_checked_root(policy_root).map_err(|e|E::Io(e.kind()))?;
        let anchor=blackchpok_checked_root(anchor_root).map_err(|e|E::Io(e.kind()))?;
        blackchpok_media_disjoint(&anchor,&policy)?;
        for path in [self.registry.lease.root.as_path(),self.policy.blackchpok_root(),self.progress.blackchpok_root()]
            .into_iter().chain(media){
            blackchpok_media_disjoint(&anchor,path)?;
            blackchpok_media_disjoint(&policy,path)?;
        }
        let mut scoped=b"BLACKCHPOK:DEVICE:RECONNECT:ANCHOR:v1\0".to_vec();
        scoped.extend_from_slice(&self.policy_scope);
        scoped.extend_from_slice(policy.as_os_str().as_encoded_bytes());
        let scope=blackchpok_reconnect_hash(&scoped);
        Ok((policy,anchor,scope))
    }
    /// Explicit generation creation; a failed publication leaves an
    /// unprovisioned or incomplete generation, never an active permission.
    pub fn blackchpok_commit_anchored_reconnect(&mut self,policy_root:&Path,anchor_root:&Path,
        approval:BlackChpokReconnectApproval,signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
        ->Result<BlackChpokAnchoredReconnect,E>{
        self.blackchpok_stop_auto_sync();
        if approval.issued.elapsed()>=BLACKCHPOK_DEVICE_CHALLENGE_LIFETIME
            ||self.blackchpok_status()?!=approval.status{return Err(E::Denied);}
        blackchpok_verify_mldsa65(&self.authority,&approval.message,signature).map_err(|_|E::Denied)?;
        let (media,volume)=self.blackchpok_reconnect_root(&approval.root,approval.volume.as_ref())?;
        let boundary=volume.as_ref().map(|v|v.blackchpok_mount()).unwrap_or(media.as_path());
        let (policy_root,anchor_root,scope)=self.blackchpok_reconnect_anchor_roots(policy_root,anchor_root,Some(boundary))?;
        let initial=blackchpok_reconnect_initial(scope);
        let mut anchor=BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(&anchor_root,scope,initial)
            .map_err(blackchpok_service_anchor_error)?;
        let policy=self.blackchpok_commit_reconnect(&policy_root,approval,signature,|head|
            anchor.blackchpok_compare_and_set(&scope,initial,blackchpok_reconnect_anchor_head(head)).map_err(|_|()))?;
        Ok(BlackChpokAnchoredReconnect{policy,anchor,scope})
    }
    /// Exact retained active generation only. A newer trusted revoked
    /// anchor denies even if the old policy bytes were restored.
    pub fn blackchpok_open_anchored_reconnect(&self,policy_root:&Path,anchor_root:&Path,media:&Path,
        volume:Option<&BlackChpokNativeVolume>,approved:BlackChpokDeviceStatus,target:BlackChpokPhaseArchiveFloor,
        expected:BlackChpokReconnectHead)->Result<BlackChpokAnchoredReconnect,E>{
        if expected.revision!=1{return Err(E::Denied);}
        let (media,volume)=self.blackchpok_reconnect_root(media,volume)?;
        let boundary=volume.as_ref().map(|v|v.blackchpok_mount()).unwrap_or(media.as_path());
        let (policy_root,anchor_root,scope)=self.blackchpok_reconnect_anchor_roots(policy_root,anchor_root,Some(boundary))?;
        std::fs::symlink_metadata(anchor_root.join(crate::blackchpok_storage_lease::BLACKCHPOK_LEASE_NAME))
            .map_err(|e|E::Io(e.kind()))?;
        let retained=blackchpok_reconnect_anchor_head(expected);
        let anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&anchor_root,scope,
            blackchpok_reconnect_initial(scope),retained).map_err(blackchpok_service_anchor_error)?;
        if anchor.blackchpok_head(&scope).map_err(blackchpok_service_anchor_error)?!=retained{return Err(E::Denied);}
        let policy=self.blackchpok_open_reconnect(&policy_root,&media,volume.as_ref(),approved,target,expected)?;
        Ok(BlackChpokAnchoredReconnect{policy,anchor,scope})
    }
    /// Trusted local stop while the USB is absent. Revocation may be
    /// retried after a lost acknowledgement, but only for the exact old
    /// pinned generation and exact terminal record. No signing key needed.
    pub fn blackchpok_revoke_anchored_reconnect(&mut self,policy_root:&Path,anchor_root:&Path,
        expected:BlackChpokReconnectHead,consent:bool)->Result<BlackChpokReconnectHead,E>{
        self.blackchpok_stop_auto_sync();
        if !consent{return Err(E::Denied);}
        self.blackchpok_inspect_anchored_reconnect(policy_root,anchor_root,expected,true)
    }
    /// Check the exact independently retained policy without requiring USB.
    /// An uncertain revoke is not reported as either active or complete.
    pub fn blackchpok_anchored_reconnect_status(&self,policy_root:&Path,anchor_root:&Path,
        expected:BlackChpokReconnectHead)->Result<BlackChpokReconnectHead,E>{
        self.blackchpok_inspect_anchored_reconnect(policy_root,anchor_root,expected,false)
    }
    fn blackchpok_inspect_anchored_reconnect(&self,policy_root:&Path,anchor_root:&Path,
        expected:BlackChpokReconnectHead,stop:bool)->Result<BlackChpokReconnectHead,E>{
        if expected.revision!=1||expected.digest==[0;48]{return Err(E::Denied);}
        let (policy_root,anchor_root,scope)=self.blackchpok_reconnect_anchor_roots(policy_root,anchor_root,None)?;
        for root in [&policy_root,&anchor_root]{
            std::fs::symlink_metadata(root.join(crate::blackchpok_storage_lease::BLACKCHPOK_LEASE_NAME))
                .map_err(|e|E::Io(e.kind()))?;
        }
        let prior=blackchpok_reconnect_anchor_head(expected);
        let mut anchor=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&anchor_root,scope,
            blackchpok_reconnect_initial(scope),prior).map_err(blackchpok_service_anchor_error)?;
        let lease=BlackChpokStorageLease::blackchpok_claim(&policy_root).map_err(|e|E::Io(e.kind()))?;
        let count=blackchpok_candidate_count(&lease.root,2).map_err(E::Directory)?;
        if !(1..=2).contains(&count){return Err(E::Conflict);}
        let original=blackchpok_read_candidate_bounded(&lease.root,1,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
        if blackchpok_reconnect_hash(&original)!=expected.digest{return Err(E::Conflict);}
        let rest=original.strip_prefix(BLACKCHPOK_RECONNECT_DOMAIN).ok_or(E::Layout)?;
        if rest.get(..48)!=Some(self.policy_scope.as_slice()){return Err(E::Scope);}
        let split=original.len().checked_sub(BLACKCHPOK_ML_DSA_SIGNATURE_BYTES).ok_or(E::Layout)?;
        let signature=original[split..].try_into().map_err(|_|E::Layout)?;
        blackchpok_verify_mldsa65(&self.authority,&original[..split],signature).map_err(|_|E::Denied)?;
        let bytes=blackchpok_reconnect_revocation(expected);
        let head=BlackChpokReconnectHead{revision:2,digest:blackchpok_reconnect_hash(&bytes)};
        let next=blackchpok_reconnect_anchor_head(head);
        let current=anchor.blackchpok_head(&scope).map_err(blackchpok_service_anchor_error)?;
        if current!=prior&&current!=next{return Err(E::Conflict);}
        if !stop{
            if count==1&&current==prior{return Ok(expected);}
            if count==2&&current==next{
                let terminal=blackchpok_read_candidate_bounded(&lease.root,2,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
                if terminal==bytes{return Ok(head);}
            }
            return Err(E::Conflict);
        }
        if current==next{
            if count!=2{return Err(E::Conflict);}
            let terminal=blackchpok_read_candidate_bounded(&lease.root,2,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
            if terminal!=bytes{return Err(E::Conflict);}
            return Ok(head);
        }
        if count==1{
            blackchpok_store_candidate(&lease.root,2,&bytes).map_err(E::Storage)?;
        }else{
            let terminal=blackchpok_read_candidate_bounded(&lease.root,2,BLACKCHPOK_RECONNECT_MAX).map_err(E::Storage)?;
            if terminal!=bytes{return Err(E::Conflict);}
        }
        blackchpok_resync_candidate(&lease.root,2,&bytes).map_err(E::Storage)?;
        if current==prior{
            anchor.blackchpok_compare_and_set(&scope,prior,next).map_err(blackchpok_service_anchor_error)?;
        }
        Ok(head)
    }
}
impl BlackChpokAnchoredReconnect{
    pub fn blackchpok_head(&self)->Result<BlackChpokReconnectHead,E>{
        let head=self.policy.blackchpok_head()?;
        if self.anchor.blackchpok_head(&self.scope).map_err(blackchpok_service_anchor_error)?
            !=blackchpok_reconnect_anchor_head(head){return Err(E::Conflict);}
        Ok(head)
    }
    /// Single bounded scheduler tick. The host may call on a verified
    /// reconnect, but errors suspend the generation in this session until
    /// an explicit reopen; no busy-loop, idle writes or key retrieval.
    pub fn blackchpok_tick(&mut self,service:&mut BlackChpokDeviceService,
        source:&dyn BlackChpokCertifiedSource,gate:&BlackChpokResourceGate,available:u64)
        ->Result<Option<BlackChpokDeviceOutcome>,E>{
        let result=(||{
            if self.blackchpok_head()?.revision!=1{return Err(E::Denied);}
            let (root,volume)=service.blackchpok_reconnect_root(&self.policy.root,self.policy.volume.as_ref())?;
            let boundary=volume.as_ref().map(|v|v.blackchpok_mount()).unwrap_or(root.as_path());
            blackchpok_media_disjoint(boundary,self.anchor.blackchpok_root())?;
            service.blackchpok_reconnect_next(&self.policy,source,gate,available)
        })();
        if result.is_err(){self.policy.poisoned=true;}
        result
    }
    pub fn blackchpok_revoke(&mut self)->Result<BlackChpokReconnectHead,E>{
        let prior=blackchpok_reconnect_anchor_head(self.blackchpok_head()?);
        let anchor=&mut self.anchor;let scope=self.scope;
        self.policy.blackchpok_revoke(|head|
            anchor.blackchpok_compare_and_set(&scope,prior,blackchpok_reconnect_anchor_head(head)).map_err(|_|()))
    }
}

#[cfg(test)]
mod blackchpok_reconnect_integrity_tests{
    use super::*;
    #[test]
    fn blackchpok_live_policy_rejects_changed_record_before_terminal_write(){
        let root=crate::blackchpok_storage_lease::blackchpok_tests::BlackChpokTestRoot::blackchpok_new();
        let lease=BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        // Synthetic retained bytes, not an admitted grant.
        let bytes=b"fixture retained policy";
        blackchpok_store_candidate(&lease.root,1,bytes).unwrap();
        let head=BlackChpokReconnectHead{revision:1,digest:blackchpok_reconnect_hash(bytes)};
        let floor=BlackChpokPhaseArchiveFloor{height:0,record_digest:[3;48]};
        let mut policy=BlackChpokReconnectPolicy{lease,head,scope:[1;48],
            status:BlackChpokDeviceStatus{registry:BlackChpokDeviceRegistryHead{revision:1,digest:[2;48]},progress:floor},
            target:floor,root:root.0.clone(),volume:None,poisoned:false};
        assert_eq!(policy.blackchpok_head(),Ok(head));
        let path=root.0.join("blackchpok_review_0000000000000001.bin");
        fs::write(&path,b"changed policy").unwrap();
        assert!(policy.blackchpok_head().is_err());
        assert!(policy.blackchpok_revoke(|_|panic!("must not retain a changed policy")).is_err());
        assert!(!root.0.join("blackchpok_review_0000000000000002.bin").exists());
        fs::write(&path,bytes).unwrap();
        let next=policy.blackchpok_revoke(|_|Ok(())).unwrap();
        assert_eq!(policy.blackchpok_head(),Ok(next));
        fs::write(&path,b"changed original").unwrap();
        assert!(policy.blackchpok_head().is_err());
    }
}

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-SERVICE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: exact signed local device operations and independent retained copy progress.
//! INVARIANT: one-use challenge, pinned operator, exact scope, revocation before new grants.
//! BOUNDARY: trusted provisioner, externally pinned authority and recovery floors;
//! no network listener, wallet signing, OS credential service or physical independence claim.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use super::*;
use crate::{blackchpok_verify_mldsa65,BLACKCHPOK_ML_DSA_PUBLIC_BYTES,BLACKCHPOK_ML_DSA_SIGNATURE_BYTES};
use aws_lc_rs::rand::{SecureRandom,SystemRandom};
use super::super::{blackchpok_recovery_anchor_store::BlackChpokRecoveryAnchorStore,
    blackchpok_recovery_journal::{BlackChpokRecoveryJournalHead,BLACKCHPOK_RECOVERY_JOURNAL_MAX}};
use std::time::{Duration,Instant};

const BLACKCHPOK_DEVICE_SERVICE_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:SERVICE:v1\0";
const BLACKCHPOK_DEVICE_CHALLENGE_LIFETIME:Duration=Duration::from_secs(120);
const BLACKCHPOK_DEVICE_AUTO_LIFETIME:Duration=Duration::from_secs(600);
const BLACKCHPOK_DEVICE_AUTO_MAX_BLOCKS:u64=16;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokDeviceOperation{
    Enroll,Sync(BlackChpokPhaseArchiveFloor),Revoke,Eject,Recover(BlackChpokPhaseArchiveFloor),
    AuthorizeSync(BlackChpokPhaseArchiveFloor),
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokDeviceStatus{
    pub registry:BlackChpokDeviceRegistryHead,pub progress:BlackChpokPhaseArchiveFloor,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokDeviceOutcome{
    Enrolled,Synced(BlackChpokPhaseArchiveFloor),Revoked(BlackChpokDeviceRegistryHead),
    Removal(BlackChpokNativeRemoval),SyncAuthorized(BlackChpokPhaseArchiveFloor),
}
/// Trusted host display model. No signing key or binding secret.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokDeviceApproval{
    pub operation:BlackChpokDeviceOperation,pub root:Option<PathBuf>,
    pub native:bool,pub budget:u64,pub status:BlackChpokDeviceStatus,
    pub remaining_seconds:u64,pub automatic_seconds:u64,
}
struct BlackChpokAutoSync{
    root:PathBuf,volume:Option<BlackChpokNativeVolume>,registry:BlackChpokDeviceRegistryHead,
    progress:BlackChpokPhaseArchiveFloor,target:BlackChpokPhaseArchiveFloor,issued:Instant,
}
struct BlackChpokPendingDevice{
    operation:BlackChpokDeviceOperation,root:Option<PathBuf>,volume:Option<BlackChpokNativeVolume>,
    status:BlackChpokDeviceStatus,message:Vec<u8>,issued:Instant,
}
/// Local service core. The trusted host provisions the three separate
/// protected roots and pins the approval key independently of the USB and
/// cabinet inputs. The approval key must not be a spending/validator key.
/// A mutable service borrow serializes all operations. Do not expose the
/// lower-level review APIs to untrusted clients.
pub struct BlackChpokDeviceService{
    registry:BlackChpokDeviceRegistry,binding:BlackChpokDeviceBinding,
    policy:BlackChpokRecoveryAnchorStore,progress:BlackChpokRecoveryAnchorStore,
    policy_scope:[u8;48],progress_scope:[u8;48],
    authority:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],pending:Option<BlackChpokPendingDevice>,
    auto_sync:Option<BlackChpokAutoSync>,
}
fn blackchpok_service_digest(domain:u8,binding:[u8;48],authority:&[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])->[u8;48]{
    let mut bytes=BLACKCHPOK_DEVICE_SERVICE_DOMAIN.to_vec();
    bytes.push(domain);bytes.extend_from_slice(&binding);bytes.extend_from_slice(authority);
    digest(&SHA384,&bytes).as_ref().try_into().expect("SHA-384 width")
}
fn blackchpok_service_roots(roots:[&Path;3])->Result<[PathBuf;3],BlackChpokDeviceError>{
    use BlackChpokDeviceError as E;
    let [a,b,c]=roots;
    let roots=[a,b,c].map(|p|blackchpok_checked_root(p).map_err(|e|E::Io(e.kind())));
    let [a,b,c]=roots;let result=[a?,b?,c?];
    for i in 0..3{for j in i+1..3{
        if result[i].starts_with(&result[j])||result[j].starts_with(&result[i]){return Err(E::Scope);}
    }}
    Ok(result)
}
fn blackchpok_service_registry(head:BlackChpokDeviceRegistryHead)->BlackChpokRecoveryJournalHead{
    BlackChpokRecoveryJournalHead{revision:head.revision,digest:head.digest}
}
fn blackchpok_service_floor(floor:BlackChpokPhaseArchiveFloor)->BlackChpokRecoveryJournalHead{
    BlackChpokRecoveryJournalHead{revision:floor.height,digest:floor.record_digest}
}
fn blackchpok_service_anchor_error(_:super::super::blackchpok_recovery_anchor_store::BlackChpokAnchorStoreError)->BlackChpokDeviceError{
    BlackChpokDeviceError::Conflict
}
impl BlackChpokDeviceService{
    /// Explicit trusted setup only. A partial provisioning failure is not
    /// repaired by reinitialization or overwriting any existing root.
    pub fn blackchpok_initialize(roots:[&Path;3],binding:BlackChpokDeviceBinding,
        authority:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],consent:bool)->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !consent||authority==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]{return Err(E::Denied);}
        let [registry_root,policy_root,progress_root]=blackchpok_service_roots(roots)?;
        let scoped=binding.blackchpok_digest()?;
        let policy_scope=blackchpok_service_digest(1,scoped,&authority);
        let progress_scope=blackchpok_service_digest(2,scoped,&authority);
        let initial=BlackChpokRecoveryJournalHead{revision:0,digest:blackchpok_service_digest(3,scoped,&authority)};
        let mut policy=BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(&policy_root,policy_scope,initial)
            .map_err(blackchpok_service_anchor_error)?;
        let progress=BlackChpokRecoveryAnchorStore::blackchpok_initialize_scoped(&progress_root,progress_scope,
            blackchpok_service_floor(binding.genesis)).map_err(blackchpok_service_anchor_error)?;
        let registry=BlackChpokDeviceRegistry::blackchpok_initialize(&registry_root,&binding,true,
            |head|policy.blackchpok_compare_and_set(&policy_scope,initial,blackchpok_service_registry(head)).map_err(|_|()))?;
        Ok(Self{registry,binding,policy,progress,policy_scope,progress_scope,authority,pending:None,auto_sync:None})
    }
    /// Explicit reconciliation of the final initial registry publication.
    /// All three authority roots and exact initial records must already
    /// exist. Only the missing initial policy CAS can be completed; never
    /// recreate a missing authority or reset progressed/revoked history.
    /// The profile pin and independently administered roots are trusted.
    pub fn blackchpok_reconcile_initial(roots:[&Path;3],binding:BlackChpokDeviceBinding,
        authority:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],expected:BlackChpokDeviceStatus,consent:bool)
        ->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if !consent||authority==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]
            ||expected.registry.revision!=1||expected.progress!=binding.genesis{
            return Err(E::Denied);
        }
        let scoped=binding.blackchpok_digest()?;
        let first=blackchpok_registry_record(scoped,false,[0;48]);
        if blackchpok_registry_head(1,&first)!=expected.registry{return Err(E::Scope);}
        let [registry_root,policy_root,progress_root]=blackchpok_service_roots(roots)?;
        // Existing markers are mandatory: the ordinary claim API can
        // create a marker, which must not turn missing storage into setup.
        for path in [&registry_root,&policy_root,&progress_root]{
            fs::symlink_metadata(path.join(crate::blackchpok_storage_lease::BLACKCHPOK_LEASE_NAME))
                .map_err(|e|E::Io(e.kind()))?;
        }
        let policy_scope=blackchpok_service_digest(1,scoped,&authority);
        let progress_scope=blackchpok_service_digest(2,scoped,&authority);
        let initial=BlackChpokRecoveryJournalHead{revision:0,digest:blackchpok_service_digest(3,scoped,&authority)};
        let mut policy=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&policy_root,policy_scope,initial,initial)
            .map_err(blackchpok_service_anchor_error)?;
        let progress_initial=blackchpok_service_floor(binding.genesis);
        let progress=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&progress_root,progress_scope,
            progress_initial,progress_initial).map_err(blackchpok_service_anchor_error)?;
        let current=policy.blackchpok_head(&policy_scope).map_err(blackchpok_service_anchor_error)?;
        let retained=blackchpok_service_registry(expected.registry);
        if (current!=initial&&current!=retained)
            ||progress.blackchpok_head(&progress_scope).map_err(blackchpok_service_anchor_error)?!=progress_initial{
            return Err(E::Conflict);
        }
        // Exact first record, no extra revocation or unknown suffix.
        // Existing open performs byte comparison and synchronization.
        let registry=BlackChpokDeviceRegistry::blackchpok_open(&registry_root,&binding,expected.registry)?;
        if current==initial{
            policy.blackchpok_compare_and_set(&policy_scope,initial,retained)
                .map_err(blackchpok_service_anchor_error)?;
        }
        Ok(Self{registry,binding,policy,progress,policy_scope,progress_scope,authority,pending:None,auto_sync:None})
    }
    /// Reopen against independently retained exact status, never infer the
    /// current permission from removable media or a cabinet checkbox.
    /// Trusted authority roots may contain a complete newer retained head.
    pub fn blackchpok_open(roots:[&Path;3],binding:BlackChpokDeviceBinding,
        authority:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],expected:BlackChpokDeviceStatus)
        ->Result<Self,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if authority==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]||!(1..=2).contains(&expected.registry.revision){
            return Err(E::Denied);
        }
        let [registry_root,policy_root,progress_root]=blackchpok_service_roots(roots)?;
        let scoped=binding.blackchpok_digest()?;
        let policy_scope=blackchpok_service_digest(1,scoped,&authority);
        let progress_scope=blackchpok_service_digest(2,scoped,&authority);
        let initial=BlackChpokRecoveryJournalHead{revision:0,digest:blackchpok_service_digest(3,scoped,&authority)};
        let policy=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&policy_root,policy_scope,initial,
            blackchpok_service_registry(expected.registry)).map_err(blackchpok_service_anchor_error)?;
        let progress=BlackChpokRecoveryAnchorStore::blackchpok_claim_scoped(&progress_root,progress_scope,
            blackchpok_service_floor(binding.genesis),blackchpok_service_floor(expected.progress))
            .map_err(blackchpok_service_anchor_error)?;
        let retained=policy.blackchpok_head(&policy_scope).map_err(blackchpok_service_anchor_error)?;
        let registry=BlackChpokDeviceRegistry::blackchpok_open(&registry_root,&binding,
            BlackChpokDeviceRegistryHead{revision:retained.revision,digest:retained.digest})?;
        Ok(Self{registry,binding,policy,progress,policy_scope,progress_scope,authority,pending:None,auto_sync:None})
    }
    pub fn blackchpok_status(&self)->Result<BlackChpokDeviceStatus,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let registry=self.registry.blackchpok_head()?;
        if self.policy.blackchpok_head(&self.policy_scope).map_err(blackchpok_service_anchor_error)?
            !=blackchpok_service_registry(registry){return Err(E::Conflict);}
        let progress=self.progress.blackchpok_head(&self.progress_scope).map_err(blackchpok_service_anchor_error)?;
        Ok(BlackChpokDeviceStatus{registry,progress:BlackChpokPhaseArchiveFloor{height:progress.revision,record_digest:progress.digest}})
    }
    fn blackchpok_service_media_root(&self,root:&Path,volume:Option<&BlackChpokNativeVolume>)
        ->Result<(PathBuf,Option<BlackChpokNativeVolume>),BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let root=BlackChpokPublicMedia::blackchpok_open(root)?.blackchpok_root().to_path_buf();
        let volume=volume.map(|v|v.blackchpok_refresh(&root).map_err(|e|E::Io(e.kind()))).transpose()?;
        let boundary=volume.as_ref().map(|v|v.blackchpok_mount()).unwrap_or(root.as_path());
        for protected in [&self.registry.lease.root,self.policy.blackchpok_root(),self.progress.blackchpok_root()]{
            blackchpok_media_disjoint(boundary,protected)?;
        }
        Ok((root,volume))
    }
    /// Prepare one exact request for external approval. A new preparation
    /// invalidates the previous challenge. The UI must show the operation,
    /// selected path, budget and target before obtaining the signature.
    /// Without a native observation this is only a trusted review fixture;
    /// an authenticated role must use the native entry for actual USB.
    pub fn blackchpok_prepare(&mut self,operation:BlackChpokDeviceOperation,root:Option<&Path>,
        volume:Option<&BlackChpokNativeVolume>)->Result<Vec<u8>,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_stop_auto_sync();
        let status=self.blackchpok_status()?;
        if status.registry.revision!=1{return Err(E::Denied);}
        let (root,volume)=if operation==BlackChpokDeviceOperation::Revoke{
            if root.is_some()||volume.is_some(){return Err(E::Scope);}
            (None,None)
        }else{
            let (root,volume)=self.blackchpok_service_media_root(root.ok_or(E::Scope)?,volume)?;
            if operation==BlackChpokDeviceOperation::Eject&&volume.is_none(){return Err(E::Denied);}
            (Some(root),volume)
        };
        if operation==BlackChpokDeviceOperation::Enroll&&status.progress!=self.binding.genesis{return Err(E::Conflict);}
        if let BlackChpokDeviceOperation::Sync(target)|BlackChpokDeviceOperation::Recover(target)
            |BlackChpokDeviceOperation::AuthorizeSync(target)=operation{
            let n=target.height.checked_sub(status.progress.height).ok_or(E::Scope)?;
            let maximum=if matches!(operation,BlackChpokDeviceOperation::AuthorizeSync(_)){
                BLACKCHPOK_DEVICE_AUTO_MAX_BLOCKS
            }else{4};
            if !(1..=maximum).contains(&n)||matches!(operation,BlackChpokDeviceOperation::Recover(_))&&n!=1
                ||target.height>BLACKCHPOK_PHASE_STORE_MAX_HEIGHT
                ||target.height>BLACKCHPOK_RECOVERY_JOURNAL_MAX||target.record_digest==[0;48]{return Err(E::Scope);}
        }
        let mut nonce=[0;48];
        SystemRandom::new().fill(&mut nonce).map_err(|_|E::Denied)?;
        if nonce==[0;48]{return Err(E::Denied);}
        let mut message=BLACKCHPOK_DEVICE_SERVICE_DOMAIN.to_vec();
        message.extend_from_slice(&self.policy_scope);message.extend_from_slice(&nonce);
        message.extend_from_slice(&status.registry.revision.to_be_bytes());message.extend_from_slice(&status.registry.digest);
        message.extend_from_slice(&status.progress.height.to_be_bytes());message.extend_from_slice(&status.progress.record_digest);
        let (code,target)=match operation{
            BlackChpokDeviceOperation::Enroll=>(1,None),BlackChpokDeviceOperation::Sync(f)=>(2,Some(f)),
            BlackChpokDeviceOperation::Revoke=>(3,None),BlackChpokDeviceOperation::Eject=>(4,None),
            BlackChpokDeviceOperation::Recover(f)=>(5,Some(f)),
            BlackChpokDeviceOperation::AuthorizeSync(f)=>(6,Some(f)),
        };
        message.push(code);message.push(u8::from(volume.is_some()));
        if let Some(f)=target{message.extend_from_slice(&f.height.to_be_bytes());message.extend_from_slice(&f.record_digest);}
        let path=root.as_ref().map(|p|p.as_os_str().as_encoded_bytes()).unwrap_or(&[]);
        if path.len()>4096{return Err(E::Scope);}
        message.extend_from_slice(&(path.len() as u32).to_be_bytes());message.extend_from_slice(path);
        // Bind the current OS observation as well as the selected path.
        // This is a cloneable mount observation, NOT hardware attestation.
        if let Some(v)=&volume{
            let (identity,device)=v.blackchpok_observation();
            let mut observed=b"BLACKCHPOK:DEVICE:OBSERVATION:v1\0".to_vec();
            for value in [identity,device]{
                if value.len()>4096{return Err(E::Scope);}
                observed.extend_from_slice(&(value.len() as u32).to_be_bytes());
                observed.extend_from_slice(value.as_bytes());
            }
            message.extend_from_slice(digest(&SHA384,&observed).as_ref());
        }
        if matches!(operation,BlackChpokDeviceOperation::AuthorizeSync(_)){
            message.extend_from_slice(&BLACKCHPOK_DEVICE_AUTO_LIFETIME.as_secs().to_be_bytes());
            message.extend_from_slice(&self.binding.budget.to_be_bytes());
        }
        self.pending=Some(BlackChpokPendingDevice{operation,root,volume,status,message:message.clone(),issued:Instant::now()});
        Ok(message)
    }
    /// Derive the next exact bounded sync request from retained progress
    /// and a verified local source. No work is performed until the operator
    /// signs the resulting one-use challenge. A cabinet event may call this
    /// only after explicit selection; no unattended permission is created.
    /// None means the retained progress is current, not that the physical
    /// medium has been inspected or verified.
    pub fn blackchpok_prepare_latest(&mut self,source:&dyn BlackChpokCertifiedSource,
        root:&Path,volume:Option<&BlackChpokNativeVolume>)->Result<Option<Vec<u8>>,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_stop_auto_sync();
        let status=self.blackchpok_status()?;
        if status.registry.revision!=1{return Err(E::Denied);}
        if source.blackchpok_source_floor(0)?!=self.binding.genesis
            ||source.blackchpok_source_floor(status.progress.height)?!=status.progress{return Err(E::Scope);}
        let latest=source.blackchpok_source_height()?;
        if latest==status.progress.height{return Ok(None);}
        let target=source.blackchpok_source_floor(latest.min(status.progress.height+4))?;
        self.blackchpok_prepare(BlackChpokDeviceOperation::Sync(target),Some(root),volume).map(Some)
    }
    /// Preview from the exact pending request; the trusted UI must show
    /// this before it requests an external operator signature.
    pub fn blackchpok_pending_approval(&self)->Option<BlackChpokDeviceApproval>{
        let request=self.pending.as_ref()?;
        let remaining=BLACKCHPOK_DEVICE_CHALLENGE_LIFETIME.checked_sub(request.issued.elapsed())?;
        Some(BlackChpokDeviceApproval{operation:request.operation,root:request.root.clone(),
            native:request.volume.is_some(),budget:self.binding.budget,status:request.status,
            remaining_seconds:remaining.as_secs(),automatic_seconds:if matches!(request.operation,
                BlackChpokDeviceOperation::AuthorizeSync(_)){BLACKCHPOK_DEVICE_AUTO_LIFETIME.as_secs()}else{0}})
    }
    pub fn blackchpok_cancel(&mut self){self.pending=None;}
    /// Stop is deliberately available without a signing key. The trusted
    /// host calls it on disconnect, lock, user stop or any scope change.
    /// Serialized service: an already running IO operation is not interrupted.
    pub fn blackchpok_stop_auto_sync(&mut self){self.pending=None;self.auto_sync=None;}
    /// Run one bounded batch under a previously signed volatile permit.
    /// No signing key, disk-stored token or unattended restart permission.
    /// Any error consumes the permit. No automatic retry after uncertainty.
    pub fn blackchpok_auto_sync_next(&mut self,source:&dyn BlackChpokCertifiedSource,
        gate:&BlackChpokResourceGate,available:u64)->Result<Option<BlackChpokDeviceOutcome>,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let Some(mut permit)=self.auto_sync.take()else{return Ok(None);};
        self.pending=None;
        let status=self.blackchpok_status()?;
        if permit.issued.elapsed()>=BLACKCHPOK_DEVICE_AUTO_LIFETIME
            ||status.registry!=permit.registry||status.registry.revision!=1||status.progress!=permit.progress
            ||source.blackchpok_source_floor(0)?!=self.binding.genesis
            ||source.blackchpok_source_floor(permit.target.height)?!=permit.target
            ||source.blackchpok_source_floor(status.progress.height)?!=status.progress{
            return Err(E::Denied);
        }
        let end=permit.target.height.min(status.progress.height.checked_add(4).ok_or(E::Scope)?);
        if end<=status.progress.height{return Err(E::Scope);}
        let target=source.blackchpok_source_floor(end)?;
        let request=BlackChpokPendingDevice{operation:BlackChpokDeviceOperation::Sync(target),
            root:Some(permit.root.clone()),volume:permit.volume.clone(),status,message:Vec::new(),issued:Instant::now()};
        let result=self.blackchpok_execute_request(request,Some(source),gate,available)?;
        if result!=BlackChpokDeviceOutcome::Synced(target){return Err(E::Conflict);}
        if target!=permit.target{
            permit.progress=target;
            self.auto_sync=Some(permit);
        }
        Ok(Some(result))
    }
    /// Dedicated native signer only for a locally confirmed revocation.
    /// No arbitrary message signing interface. The independently pinned
    /// authority must match the credential before the service executes.
    pub fn blackchpok_revoke_native(&mut self,root:&Path,consent:bool,gate:&BlackChpokResourceGate)
        ->Result<BlackChpokDeviceOutcome,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        self.blackchpok_stop_auto_sync();
        if !consent||!root.is_absolute(){return Err(E::Denied);}
        let root=blackchpok_checked_root(root).map_err(|e|E::Io(e.kind()))?;
        for protected in [&self.registry.lease.root,self.policy.blackchpok_root(),self.progress.blackchpok_root()]{
            if root.starts_with(protected)||protected.starts_with(&root){return Err(E::Scope);}
        }
        let result=(||{
            let challenge=self.blackchpok_prepare(BlackChpokDeviceOperation::Revoke,None,None)?;
            let signature=super::super::blackchpok_device_key_vault::blackchpok_sign_device(&root,&self.authority,&challenge)
                .map_err(|e|E::Io(e.kind()))?;
            self.blackchpok_execute(&signature,None,gate,0)
        })();
        self.blackchpok_cancel();
        result
    }
    /// Single attempt, including bad signature or failed execution. No
    /// arbitrary command bytes accepted from client. The exact pending
    /// target and path are selected before signing and never substituted.
    pub fn blackchpok_execute(&mut self,signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        source:Option<&dyn BlackChpokCertifiedSource>,gate:&BlackChpokResourceGate,available:u64)
        ->Result<BlackChpokDeviceOutcome,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        let request=self.pending.take().ok_or(E::Denied)?;
        if request.issued.elapsed()>=BLACKCHPOK_DEVICE_CHALLENGE_LIFETIME
            ||self.blackchpok_status()?!=request.status||request.status.registry.revision!=1{
            return Err(E::Denied);
        }
        blackchpok_verify_mldsa65(&self.authority,&request.message,signature).map_err(|_|E::Denied)?;
        self.blackchpok_execute_request(request,source,gate,available)
    }
    fn blackchpok_execute_request(&mut self,request:BlackChpokPendingDevice,
        source:Option<&dyn BlackChpokCertifiedSource>,gate:&BlackChpokResourceGate,available:u64)
        ->Result<BlackChpokDeviceOutcome,BlackChpokDeviceError>{
        use BlackChpokDeviceError as E;
        if request.operation==BlackChpokDeviceOperation::Revoke{
            self.blackchpok_stop_auto_sync();
            let prior=blackchpok_service_registry(request.status.registry);
            let policy=&mut self.policy;let scope=self.policy_scope;
            let revoked=self.registry.blackchpok_revoke(|head|
                policy.blackchpok_compare_and_set(&scope,prior,blackchpok_service_registry(head)).map_err(|_|()))?;
            return Ok(BlackChpokDeviceOutcome::Revoked(revoked));
        }
        // Native optional writes contend with Chain maintenance on the
        // same OS-wide slot. Revoke/eject never wait for optional work.
        let _host_storage=if request.volume.is_some()&&matches!(request.operation,
            BlackChpokDeviceOperation::Enroll|BlackChpokDeviceOperation::Sync(_)|BlackChpokDeviceOperation::Recover(_)|BlackChpokDeviceOperation::AuthorizeSync(_)){
            Some(crate::blackchpok_host_storage::BlackChpokHostStorageLease::blackchpok_claim().map_err(|e|E::Io(e.kind()))?)
        }else{None};
        let root=request.root.ok_or(E::Scope)?;
        let (current,_)=self.blackchpok_service_media_root(&root,request.volume.as_ref())?;
        if current!=root{return Err(E::Scope);}
        let progress=&mut self.progress;let scope=self.progress_scope;
        let mut grant=match &request.volume{
            Some(volume)=>self.registry.blackchpok_select_native(&root,&self.binding,volume,true)?,
            None=>self.registry.blackchpok_select(&root,&self.binding,true)?,
        };
        match request.operation{
            BlackChpokDeviceOperation::AuthorizeSync(target)=>{
                let source=source.ok_or(E::Scope)?;
                if source.blackchpok_source_floor(0)?!=self.binding.genesis
                    ||source.blackchpok_source_floor(target.height)?!=target{return Err(E::Scope);}
                let session=grant.blackchpok_attach()?;
                session.blackchpok_verify_prefix(source,request.status.progress,gate,true)?;
                session.blackchpok_disconnect();
                drop(grant);
                self.auto_sync=Some(BlackChpokAutoSync{root,volume:request.volume,
                    registry:request.status.registry,progress:request.status.progress,target,issued:Instant::now()});
                Ok(BlackChpokDeviceOutcome::SyncAuthorized(target))
            }
            BlackChpokDeviceOperation::Enroll=>{
                let reservation=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_DEVICE_MARKER_BYTES).map_err(E::Resources)?;
                reservation.blackchpok_check().map_err(E::Resources)?;
                let session=grant.blackchpok_enroll(available)?;
                session.blackchpok_disconnect();
                reservation.blackchpok_check().map_err(E::Resources)?;
                Ok(BlackChpokDeviceOutcome::Enrolled)
            }
            BlackChpokDeviceOperation::Sync(target)=>{
                let source=source.ok_or(E::Scope)?;
                if source.blackchpok_source_floor(request.status.progress.height)?!=request.status.progress{
                    return Err(E::Scope);
                }
                let mut session=grant.blackchpok_attach()?;
                session.blackchpok_verify_prefix(source,request.status.progress,gate,true)?;
                // A fresh signed sync can reconcile one exact existing
                // suffix, but only inside its approved target range.
                if source.blackchpok_source_floor(target.height)?!=target{return Err(E::Scope);}
                let mut start=request.status.progress;
                let mut prior=blackchpok_service_floor(start);
                if session.backend.blackchpok_count()?==start.height+2{
                    let next=source.blackchpok_source_floor(start.height+1)?;
                    let receipt=session.blackchpok_recover_next(source,start,next,gate,|receipt|{
                        progress.blackchpok_compare_and_set(&scope,prior,blackchpok_service_floor(receipt.floor)).map_err(|_|())
                    })?;
                    start=receipt.floor;prior=blackchpok_service_floor(start);
                }
                if start==target{
                    session.blackchpok_disconnect();
                    return Ok(BlackChpokDeviceOutcome::Synced(target));
                }
                let floor=session.blackchpok_sync_retained(source,start,target,gate,||Ok(available),
                    |receipt|{
                        let next=blackchpok_service_floor(receipt.floor);
                        progress.blackchpok_compare_and_set(&scope,prior,next).map_err(|_|())?;
                        prior=next;Ok(())
                    })?;
                session.blackchpok_disconnect();
                Ok(BlackChpokDeviceOutcome::Synced(floor))
            }
            BlackChpokDeviceOperation::Recover(target)=>{
                let source=source.ok_or(E::Scope)?;
                let mut session=grant.blackchpok_attach()?;
                session.blackchpok_verify_prefix(source,request.status.progress,gate,true)?;
                let prior=blackchpok_service_floor(request.status.progress);
                let receipt=session.blackchpok_recover_next(source,request.status.progress,target,gate,|receipt|{
                    progress.blackchpok_compare_and_set(&scope,prior,blackchpok_service_floor(receipt.floor)).map_err(|_|())
                })?;
                session.blackchpok_disconnect();
                Ok(BlackChpokDeviceOutcome::Synced(receipt.floor))
            }
            BlackChpokDeviceOperation::Eject=>{
                let session=grant.blackchpok_attach()?;
                let result=session.blackchpok_unmount(true)?;
                Ok(BlackChpokDeviceOutcome::Removal(result))
            }
            BlackChpokDeviceOperation::Revoke=>Err(E::Denied),
        }
    }
}


// The trusted host selects operation, path and volume before opening a
// one-shot inherited-pipe exchange. This is application-level operator
// authentication, not transport encryption or an OS peer credential.
#[path="blackchpok_device_ipc.rs"]
pub mod blackchpok_device_ipc;

#[path="blackchpok_device_reconnect.rs"]
pub mod blackchpok_device_reconnect;

#[path="blackchpok_device_rotation.rs"]
pub mod blackchpok_device_rotation;

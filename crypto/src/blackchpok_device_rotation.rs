//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-ROTATION; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: dual-authorized succession of an entire Device Service generation.
//! INVARIANT: old authority terminally revoked before new authority initialization;
//! no old archive, credential, history or policy deletion or overwrite.
//! BOUNDARY: trusted provisioner, independent floors and distinct protected roots;
//! no in-place key swap, existing media adoption, wallet authority or lost-key bypass.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use super::*;
use super::super::blackchpok_device_profile::{blackchpok_profile_initial,blackchpok_profile_encode,BlackChpokProfileReceipt,BLACKCHPOK_PROFILE_DOMAIN,BLACKCHPOK_PROFILE_BYTES};
use BlackChpokDeviceError as E;
const BLACKCHPOK_ROTATION_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:ROTATION:v1\0";
const BLACKCHPOK_ROTATION_PROOF_MAX:usize=32768;
fn blackchpok_rotation_commitment(proof:&[u8])->[u8;48]{
    let mut bytes=b"BLACKCHPOK:DEVICE:ROTATION:COMMITMENT:v1\0".to_vec();
    bytes.extend_from_slice(proof);
    digest(&SHA384,&bytes).as_ref().try_into().expect("SHA-384 width")
}

pub struct BlackChpokRotationApproval{
    scope:[u8;48],status:BlackChpokDeviceStatus,authority:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    binding:BlackChpokDeviceBinding,roots:[PathBuf;4],bytes:Vec<u8>,message:Vec<u8>,issued:Instant,
}
impl BlackChpokRotationApproval{
    pub fn blackchpok_message(&self)->&[u8]{&self.message}
}
pub struct BlackChpokRotationReceipt{
    pub predecessor:BlackChpokDeviceStatus,pub successor:BlackChpokProfileReceipt,
}
fn blackchpok_rotation_message(scope:[u8;48],status:BlackChpokDeviceStatus,nonce:[u8;48],
    bytes:&[u8],roots:&[PathBuf;4])->Result<Vec<u8>,E>{
    if nonce==[0;48]{return Err(E::Denied);}
        let mut message=BLACKCHPOK_ROTATION_DOMAIN.to_vec();
        message.extend_from_slice(&scope);
        message.extend_from_slice(&nonce);
        message.extend_from_slice(&status.registry.revision.to_be_bytes());
        message.extend_from_slice(&status.registry.digest);
        message.extend_from_slice(&status.progress.height.to_be_bytes());
        message.extend_from_slice(&status.progress.record_digest);
        message.extend_from_slice(digest(&SHA384,bytes).as_ref());
        for path in roots{
            let value=path.as_os_str().as_encoded_bytes();
            if value.is_empty()||value.len()>1024{return Err(E::Scope);}
            message.extend_from_slice(&(value.len() as u32).to_be_bytes());
            message.extend_from_slice(value);
        }
        // Native signer accepts at most 8192 bytes; the proof is bounded too.
        if message.len()>8192{return Err(E::Scope);}
    Ok(message)
}
fn blackchpok_rotation_take<const N:usize>(rest:&mut &[u8])->Result<[u8;N],E>{
    let (head,tail)=rest.split_at_checked(N).ok_or(E::Layout)?;
    *rest=tail;head.try_into().map_err(|_|E::Layout)
}
impl BlackChpokDeviceService{
    fn blackchpok_rotation_roots(&self,profile:&Path,roots:[&Path;3],empty:bool)->Result<[PathBuf;4],E>{
        let canonical=[profile,roots[0],roots[1],roots[2]].map(|p|blackchpok_checked_root(p).map_err(|e|E::Io(e.kind())));
        let [a,b,c,d]=canonical;let paths=[a?,b?,c?,d?];
        for (i,path) in paths.iter().enumerate(){
            for other in paths.iter().skip(i+1).map(PathBuf::as_path).chain(
                [self.registry.lease.root.as_path(),self.policy.blackchpok_root(),self.progress.blackchpok_root()]){
                if path.starts_with(other)||other.starts_with(path){return Err(E::Scope);}
            }
            if empty&&fs::read_dir(path).map_err(|e|E::Io(e.kind()))?.next().is_some(){return Err(E::Conflict);}
        }
        Ok(paths)
    }
    /// The trusted host displays the old generation, new public key and
    /// destination roots and obtains both signatures over this exact message.
    /// A fresh binding forces fresh media enrollment; old media stays intact.
    pub fn blackchpok_prepare_rotation(&mut self,profile:&Path,roots:[&Path;3],
        authority:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])->Result<BlackChpokRotationApproval,E>{
        self.blackchpok_stop_auto_sync();
        let status=self.blackchpok_status()?;
        if status.registry.revision!=1||authority==self.authority||authority==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]{
            return Err(E::Denied);
        }
        let roots=self.blackchpok_rotation_roots(profile,roots,true)?;
        let rng=SystemRandom::new();
        let mut binding=BlackChpokDeviceBinding{id:[0;48],genesis:self.binding.genesis,account:self.binding.account,
            budget:self.binding.budget,salt:[0;48]};
        rng.fill(&mut binding.id).map_err(|_|E::Denied)?;
        rng.fill(&mut binding.salt).map_err(|_|E::Denied)?;
        if binding.id==self.binding.id{return Err(E::Denied);}
        let bytes=blackchpok_profile_encode(&binding,&authority)?;
        let mut nonce=[0;48];rng.fill(&mut nonce).map_err(|_|E::Denied)?;
        if nonce==[0;48]{return Err(E::Denied);}
        let message=blackchpok_rotation_message(self.policy_scope,status,nonce,&bytes,&roots)?;
        Ok(BlackChpokRotationApproval{scope:self.policy_scope,status,authority,binding,roots,bytes,message,issued:Instant::now()})
    }
    /// A dual-signed successor is published create-only before terminally
    /// revoking the old registry, and initialized only after its independent
    /// revocation CAS succeeds. Any failure preserves the evidence. There
    /// is intentionally no automatic rollback or second successor attempt.
    pub fn blackchpok_commit_rotation(&mut self,approval:BlackChpokRotationApproval,
        old_signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        new_signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],consent:bool)->Result<BlackChpokRotationReceipt,E>{
        self.blackchpok_stop_auto_sync();
        if !consent||approval.scope!=self.policy_scope||approval.issued.elapsed()>=BLACKCHPOK_DEVICE_CHALLENGE_LIFETIME
            ||approval.status.registry.revision!=1||self.blackchpok_status()?!=approval.status
            ||approval.authority==self.authority{return Err(E::Denied);}
        blackchpok_verify_mldsa65(&self.authority,&approval.message,old_signature).map_err(|_|E::Denied)?;
        blackchpok_verify_mldsa65(&approval.authority,&approval.message,new_signature).map_err(|_|E::Denied)?;
        let roots=self.blackchpok_rotation_roots(&approval.roots[0],
            [approval.roots[1].as_path(),approval.roots[2].as_path(),approval.roots[3].as_path()],true)?;
        if roots!=approval.roots{return Err(E::Scope);}
        let expected=blackchpok_profile_initial(&approval.binding)?;
        let pin=digest(&SHA384,&approval.bytes).as_ref().try_into().expect("SHA-384 width");
        let mut proof=approval.message;
        proof.extend_from_slice(&self.authority);proof.extend_from_slice(&approval.authority);
        proof.extend_from_slice(old_signature);proof.extend_from_slice(new_signature);
        if proof.len()>BLACKCHPOK_ROTATION_PROOF_MAX{return Err(E::Scope);}
        let lease=BlackChpokStorageLease::blackchpok_claim(&roots[0]).map_err(|e|E::Io(e.kind()))?;
        if blackchpok_candidate_count(&lease.root,2).map_err(E::Directory)?!=0{return Err(E::Conflict);}
        blackchpok_store_candidate(&lease.root,1,&approval.bytes).map_err(E::Storage)?;
        blackchpok_resync_candidate(&lease.root,1,&approval.bytes).map_err(E::Storage)?;
        blackchpok_store_candidate(&lease.root,2,&proof).map_err(E::Storage)?;
        blackchpok_resync_candidate(&lease.root,2,&proof).map_err(E::Storage)?;
        let prior=blackchpok_service_registry(approval.status.registry);
        let policy=&mut self.policy;let scope=self.policy_scope;
        // The independent predecessor authority retains exactly this
        // terminal record digest, binding both signatures and the successor
        // profile/roots. A different valid proof cannot replace it.
        let commitment=blackchpok_rotation_commitment(&proof);
        self.registry.blackchpok_revoke_with_successor(Some(commitment),|head|
            policy.blackchpok_compare_and_set(&scope,prior,blackchpok_service_registry(head)).map_err(|_|()))?;
        let predecessor=self.blackchpok_status()?;
        if predecessor.registry.revision!=2||predecessor.progress!=approval.status.progress{return Err(E::Conflict);}
        let successor=Self::blackchpok_initialize([roots[1].as_path(),roots[2].as_path(),roots[3].as_path()],
            approval.binding,approval.authority,true)?;
        let status=successor.blackchpok_status()?;
        if status!=expected{return Err(E::Conflict);}
        Ok(BlackChpokRotationReceipt{predecessor,successor:BlackChpokProfileReceipt{digest:pin,status}})
    }
    /// Recover a completed receipt without creating new logical records.
    /// Legacy unbound terminal records remain readable, never resumable.
    pub fn blackchpok_recover_rotation_receipt(&self,profile:&Path,roots:[&Path;3],consent:bool)
        ->Result<BlackChpokRotationReceipt,E>{
        self.blackchpok_reconcile_rotation(profile,roots,consent,false)
    }
    /// Explicit recovery of the exact successor's final initial policy CAS.
    /// All original authority roots and their initial records must exist.
    /// Missing roots are not proof that initialization never occurred.
    pub fn blackchpok_resume_rotation(&self,profile:&Path,roots:[&Path;3],consent:bool)
        ->Result<BlackChpokRotationReceipt,E>{
        self.blackchpok_reconcile_rotation(profile,roots,consent,true)
    }
    fn blackchpok_reconcile_rotation(&self,profile:&Path,roots:[&Path;3],consent:bool,resume:bool)
        ->Result<BlackChpokRotationReceipt,E>{
        if !consent{return Err(E::Denied);}
        let predecessor=self.blackchpok_status()?;
        let scope=self.binding.blackchpok_digest()?;
        let prior=blackchpok_registry_head(1,&blackchpok_registry_record(scope,false,[0;48]));
        let legacy=blackchpok_registry_head(2,&blackchpok_registry_terminal(scope,prior.digest,None));
        if predecessor.registry.revision!=2{return Err(E::Denied);}
        let paths=self.blackchpok_rotation_roots(profile,roots,false)?;
        for path in &paths{
            fs::symlink_metadata(path.join(crate::blackchpok_storage_lease::BLACKCHPOK_LEASE_NAME))
                .map_err(|e|E::Io(e.kind()))?;
        }
        let lease=BlackChpokStorageLease::blackchpok_claim(&paths[0]).map_err(|e|E::Io(e.kind()))?;
        if blackchpok_candidate_count(&lease.root,2).map_err(E::Directory)?!=2{return Err(E::Conflict);}
        let bytes=blackchpok_read_candidate_bounded(&lease.root,1,BLACKCHPOK_PROFILE_BYTES).map_err(E::Storage)?;
        if bytes.len()!=BLACKCHPOK_PROFILE_BYTES{return Err(E::Layout);}
        let mut rest=bytes.strip_prefix(BLACKCHPOK_PROFILE_DOMAIN).ok_or(E::Layout)?;
        let binding=BlackChpokDeviceBinding{id:blackchpok_rotation_take(&mut rest)?,
            genesis:BlackChpokPhaseArchiveFloor{height:0,record_digest:blackchpok_rotation_take(&mut rest)?},
            account:blackchpok_rotation_take(&mut rest)?,budget:u64::from_be_bytes(blackchpok_rotation_take(&mut rest)?),
            salt:blackchpok_rotation_take(&mut rest)?};
        let authority=blackchpok_rotation_take::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(&mut rest)?;
        if binding.id==self.binding.id||binding.genesis!=self.binding.genesis||binding.account!=self.binding.account
            ||binding.budget!=self.binding.budget||authority==self.authority
            ||blackchpok_profile_encode(&binding,&authority)?!=bytes{return Err(E::Scope);}
        let proof=blackchpok_read_candidate_bounded(&lease.root,2,BLACKCHPOK_ROTATION_PROOF_MAX).map_err(E::Storage)?;
        let n=BLACKCHPOK_ROTATION_DOMAIN.len()+48;
        let nonce=proof.get(n..n+48).ok_or(E::Layout)?.try_into().map_err(|_|E::Layout)?;
        let message=blackchpok_rotation_message(self.policy_scope,
            BlackChpokDeviceStatus{registry:prior,progress:predecessor.progress},nonce,&bytes,&paths)?;
        let mut rest=proof.strip_prefix(message.as_slice()).ok_or(E::Scope)?;
        if blackchpok_rotation_take::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(&mut rest)?!=self.authority
            ||blackchpok_rotation_take::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(&mut rest)?!=authority{return Err(E::Denied);}
        let old=blackchpok_rotation_take::<BLACKCHPOK_ML_DSA_SIGNATURE_BYTES>(&mut rest)?;
        let new=blackchpok_rotation_take::<BLACKCHPOK_ML_DSA_SIGNATURE_BYTES>(&mut rest)?;
        if !rest.is_empty(){return Err(E::Layout);}
        blackchpok_verify_mldsa65(&self.authority,&message,&old).map_err(|_|E::Denied)?;
        blackchpok_verify_mldsa65(&authority,&message,&new).map_err(|_|E::Denied)?;
        let committed=blackchpok_registry_head(2,&blackchpok_registry_terminal(scope,prior.digest,
            Some(blackchpok_rotation_commitment(&proof))));
        if predecessor.registry!=committed&&(resume||predecessor.registry!=legacy){return Err(E::Denied);}
        let expected=blackchpok_profile_initial(&binding)?;
        let roots=[paths[1].as_path(),paths[2].as_path(),paths[3].as_path()];
        // Resume is deliberately narrower than initial provisioning. The
        // independent anchor must name this exact proof, and reconcile_initial
        // refuses missing, progressed, revoked or divergent authority records.
        let successor=if resume{Self::blackchpok_reconcile_initial(roots,binding,authority,expected,true)?}
            else{Self::blackchpok_open(roots,binding,authority,expected)?};
        if successor.blackchpok_status()?!=expected{return Err(E::Conflict);}
        Ok(BlackChpokRotationReceipt{predecessor,successor:BlackChpokProfileReceipt{
            digest:digest(&SHA384,&bytes).as_ref().try_into().expect("SHA-384 width"),status:expected}})
    }
    /// Native one-shot handover. Both vaults already exist and the new
    /// key is explicitly recovered, never created or exported here.
    pub fn blackchpok_rotate_native(&mut self,old_vault:&Path,new_vault:&Path,profile:&Path,roots:[&Path;3],
        consent:bool)->Result<BlackChpokRotationReceipt,E>{
        self.blackchpok_stop_auto_sync();
        if !consent{return Err(E::Denied);}
        let paths=self.blackchpok_rotation_roots(profile,roots,true)?;
        let old=blackchpok_checked_root(old_vault).map_err(|e|E::Io(e.kind()))?;
        let new=blackchpok_checked_root(new_vault).map_err(|e|E::Io(e.kind()))?;
        if old.starts_with(&new)||new.starts_with(&old){return Err(E::Scope);}
        for path in paths.iter().map(PathBuf::as_path).chain(
            [self.registry.lease.root.as_path(),self.policy.blackchpok_root(),self.progress.blackchpok_root()]){
            for vault in [&old,&new]{
                if path.starts_with(vault)||vault.starts_with(path){return Err(E::Scope);}
            }
        }
        if self.blackchpok_status()?.registry.revision!=1{return Err(E::Denied);}
        use crate::blackchpok_storage_lease::blackchpok_device_key_vault::{
            blackchpok_recover_device_key,blackchpok_sign_device};
        let public=blackchpok_recover_device_key(&new,true).map_err(|e|E::Io(e.kind()))?;
        let approval=self.blackchpok_prepare_rotation(profile,roots,public)?;
        let old_signature=blackchpok_sign_device(&old,&self.authority,approval.blackchpok_message()).map_err(|e|E::Io(e.kind()))?;
        let new_signature=blackchpok_sign_device(&new,&public,approval.blackchpok_message()).map_err(|e|E::Io(e.kind()))?;
        self.blackchpok_commit_rotation(approval,&old_signature,&new_signature,true)
    }
}

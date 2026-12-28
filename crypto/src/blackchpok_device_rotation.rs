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
use super::super::blackchpok_device_profile::{blackchpok_profile_initial,blackchpok_profile_encode,BlackChpokProfileReceipt};
use BlackChpokDeviceError as E;
const BLACKCHPOK_ROTATION_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:ROTATION:v1\0";
const BLACKCHPOK_ROTATION_PROOF_MAX:usize=32768;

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
impl BlackChpokDeviceService{
    fn blackchpok_rotation_roots(&self,profile:&Path,roots:[&Path;3])->Result<[PathBuf;4],E>{
        let canonical=[profile,roots[0],roots[1],roots[2]].map(|p|blackchpok_checked_root(p).map_err(|e|E::Io(e.kind())));
        let [a,b,c,d]=canonical;let paths=[a?,b?,c?,d?];
        for (i,path) in paths.iter().enumerate(){
            for other in paths.iter().skip(i+1).map(PathBuf::as_path).chain(
                [self.registry.lease.root.as_path(),self.policy.blackchpok_root(),self.progress.blackchpok_root()]){
                if path.starts_with(other)||other.starts_with(path){return Err(E::Scope);}
            }
            if fs::read_dir(path).map_err(|e|E::Io(e.kind()))?.next().is_some(){return Err(E::Conflict);}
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
        let roots=self.blackchpok_rotation_roots(profile,roots)?;
        let rng=SystemRandom::new();
        let mut binding=BlackChpokDeviceBinding{id:[0;48],genesis:self.binding.genesis,account:self.binding.account,
            budget:self.binding.budget,salt:[0;48]};
        rng.fill(&mut binding.id).map_err(|_|E::Denied)?;
        rng.fill(&mut binding.salt).map_err(|_|E::Denied)?;
        if binding.id==self.binding.id{return Err(E::Denied);}
        let bytes=blackchpok_profile_encode(&binding,&authority)?;
        let mut nonce=[0;48];rng.fill(&mut nonce).map_err(|_|E::Denied)?;
        if nonce==[0;48]{return Err(E::Denied);}
        let mut message=BLACKCHPOK_ROTATION_DOMAIN.to_vec();
        message.extend_from_slice(&self.policy_scope);
        message.extend_from_slice(&nonce);
        message.extend_from_slice(&status.registry.revision.to_be_bytes());
        message.extend_from_slice(&status.registry.digest);
        message.extend_from_slice(&status.progress.height.to_be_bytes());
        message.extend_from_slice(&status.progress.record_digest);
        message.extend_from_slice(digest(&SHA384,&bytes).as_ref());
        for path in &roots{
            let value=path.as_os_str().as_encoded_bytes();
            if value.is_empty()||value.len()>1024{return Err(E::Scope);}
            message.extend_from_slice(&(value.len() as u32).to_be_bytes());
            message.extend_from_slice(value);
        }
        // Native signer accepts at most 8192 bytes; the proof is bounded too.
        if message.len()>8192{return Err(E::Scope);}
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
            [approval.roots[1].as_path(),approval.roots[2].as_path(),approval.roots[3].as_path()])?;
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
        self.registry.blackchpok_revoke(|head|
            policy.blackchpok_compare_and_set(&scope,prior,blackchpok_service_registry(head)).map_err(|_|()))?;
        let predecessor=self.blackchpok_status()?;
        if predecessor.registry.revision!=2||predecessor.progress!=approval.status.progress{return Err(E::Conflict);}
        let successor=Self::blackchpok_initialize([roots[1].as_path(),roots[2].as_path(),roots[3].as_path()],
            approval.binding,approval.authority,true)?;
        let status=successor.blackchpok_status()?;
        if status!=expected{return Err(E::Conflict);}
        Ok(BlackChpokRotationReceipt{predecessor,successor:BlackChpokProfileReceipt{digest:pin,status}})
    }
    /// Native one-shot handover. Both vaults already exist and the new
    /// key is explicitly recovered, never created or exported here.
    pub fn blackchpok_rotate_native(&mut self,old_vault:&Path,new_vault:&Path,profile:&Path,roots:[&Path;3],
        consent:bool)->Result<BlackChpokRotationReceipt,E>{
        self.blackchpok_stop_auto_sync();
        if !consent{return Err(E::Denied);}
        let paths=self.blackchpok_rotation_roots(profile,roots)?;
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

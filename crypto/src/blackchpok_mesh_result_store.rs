//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-MESH-RESULT-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: exact single accepted synthetic result retained independently before exposure.
//! INVARIANT: latest consumed attempt, pinned keys, immutable record, exact independent floor.
//! BOUNDARY: trusted host and separately retained floor; no remote authority, automatic retry,
//! global terminal state, settlement authorization, or private payload persistence.
//! HANDOFF: docs/blackchpok_handoff.md
use std::{io,path::Path};
use aws_lc_rs::digest::{Context,SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate,
    blackchpok_read_candidate_bounded,BlackChpokCheckpointError,BlackChpokCheckpointSync};
use super::{BlackChpokStorageLease,BlackChpokRevisionError,blackchpok_candidate_count,
    blackchpok_mesh_disclosure_store::{BlackChpokMeshDisclosureStore,BlackChpokMeshDisclosureError}};
use crate::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES,BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_code_mesh::{BlackChpokMeshRequest,BlackChpokMeshError,BlackChpokMeshAttempt,blackchpok_mesh_dot_execute}};

const BLACKCHPOK_RESULT_SCOPE: &[u8]=b"BLACKCHPOK:CODE-MESH:ACCEPTED-DOT:SCOPE:v1\0";
const BLACKCHPOK_RESULT_LINK: &[u8]=b"BLACKCHPOK:CODE-MESH:ACCEPTED-DOT:LINK:v1\0";
const BLACKCHPOK_RESULT_RECORD: usize=16+2*BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokMeshResultHead { pub accepted:bool,pub digest:[u8;48] }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokMeshResultReceipt { pub head:BlackChpokMeshResultHead,pub sync:BlackChpokCheckpointSync }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokMeshResultError { Disclosure(BlackChpokMeshDisclosureError),Mesh(BlackChpokMeshError),
    Io(io::ErrorKind),Directory(BlackChpokRevisionError),Storage(BlackChpokCheckpointError),
    Scope,FloorMismatch,Integrity,Replay,RetentionUncertain,Poisoned }

pub struct BlackChpokMeshResultStore<'a> {
    // Retain a borrow to prevent mutation of the consumed disclosure during acceptance.
    _disclosure:&'a BlackChpokMeshDisclosureStore,
    lease:BlackChpokStorageLease, request:BlackChpokMeshRequest, earliest:u64,
    body:&'a [u8], worker:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES], auditor:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    head:BlackChpokMeshResultHead, output:Option<[u8;8]>, accepted_at:Option<u64>, poisoned:bool,
}
impl<'a> BlackChpokMeshResultStore<'a> {
    pub fn blackchpok_initial(disclosure:&BlackChpokMeshDisclosureStore,
        worker:&[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],auditor:&[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])
        -> Result<BlackChpokMeshResultHead,BlackChpokMeshResultError> {
        use BlackChpokMeshResultError as E;
        let (request,earliest,sender)=disclosure.blackchpok_result_context().map_err(E::Disclosure)?;
        if worker==auditor || worker==&sender || auditor==&sender
            || *worker==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] || *auditor==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] { return Err(E::Scope); }
        let floor=disclosure.blackchpok_head().map_err(E::Disclosure)?;
        let mut hash=Context::new(&SHA384);
        hash.update(BLACKCHPOK_RESULT_SCOPE);hash.update(&floor.revision.to_be_bytes());hash.update(&floor.digest);
        hash.update(&request.blackchpok_message().map_err(E::Mesh)?);hash.update(&earliest.to_be_bytes());
        hash.update(worker);hash.update(auditor);
        Ok(BlackChpokMeshResultHead{accepted:false,digest:hash.finish().as_ref().try_into().expect("SHA-384 width")})
    }
    /// Empty roots need explicit trusted initial floor; ordinary recovery
    /// must supply independently retained exact accepted floor, not local newest.
    /// Body is borrowed from an approved verified synthetic source, never persisted.
    pub fn blackchpok_open(root:&Path,disclosure:&'a BlackChpokMeshDisclosureStore,body:&'a [u8],
        worker:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],auditor:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
        expected:BlackChpokMeshResultHead) -> Result<Self,BlackChpokMeshResultError> {
        use BlackChpokMeshResultError as E;
        let initial=Self::blackchpok_initial(disclosure,&worker,&auditor)?;
        let (request,earliest,_)=disclosure.blackchpok_result_context().map_err(E::Disclosure)?;
        blackchpok_mesh_dot_execute(&request,body).map_err(E::Mesh)?;
        let lease=BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count=blackchpok_candidate_count(&lease.root,1).map_err(E::Directory)?;
        if count!=u64::from(expected.accepted) { return Err(E::FloorMismatch); }
        let mut store=Self{_disclosure:disclosure,lease,request,earliest,body,worker,auditor,head:initial,output:None,accepted_at:None,poisoned:false};
        if count==1 {
            let record=blackchpok_read_candidate_bounded(&store.lease.root,1,BLACKCHPOK_RESULT_RECORD).map_err(E::Storage)?;
            let output=store.blackchpok_validate(&record)?;
            store.head=store.blackchpok_successor(&record);store.output=Some(output);
            store.accepted_at=Some(u64::from_be_bytes(record[..8].try_into().map_err(|_|E::Integrity)?));
        }
        if store.head!=expected { return Err(E::FloorMismatch); }
        Ok(store)
    }
    fn blackchpok_successor(&self,record:&[u8]) -> BlackChpokMeshResultHead {
        let mut hash=Context::new(&SHA384);
        hash.update(BLACKCHPOK_RESULT_LINK);hash.update(&self.head.digest);hash.update(record);
        BlackChpokMeshResultHead{accepted:true,digest:hash.finish().as_ref().try_into().expect("SHA-384 width")}
    }
    fn blackchpok_validate(&self,record:&[u8]) -> Result<[u8;8],BlackChpokMeshResultError> {
        use BlackChpokMeshResultError as E;
        if record.len()!=BLACKCHPOK_RESULT_RECORD { return Err(E::Integrity); }
        let now=u64::from_be_bytes(record[..8].try_into().map_err(|_| E::Integrity)?);
        let output:[u8;8]=record[8..16].try_into().map_err(|_| E::Integrity)?;
        if blackchpok_mesh_dot_execute(&self.request,self.body).map_err(E::Mesh)?!=output { return Err(E::Integrity); }
        let w=record[16..16+BLACKCHPOK_ML_DSA_SIGNATURE_BYTES].try_into().map_err(|_| E::Integrity)?;
        let a=record[16+BLACKCHPOK_ML_DSA_SIGNATURE_BYTES..].try_into().map_err(|_| E::Integrity)?;
        let mut attempt=BlackChpokMeshAttempt::blackchpok_new(self.request,self.worker,self.auditor,self.earliest).map_err(E::Mesh)?;
        attempt.blackchpok_accept(&self.request,&output,now,w,a).map_err(E::Mesh)?;
        Ok(output)
    }
    /// Build an unsigned v8 full-hold payout candidate from retained exact
    /// accepted evidence and originally approved reserve terms. The caller
    /// supplies a fresh secret high-entropy salt (never on chain) and trusted
    /// mesh-to-chain network mapping. No mutation or permission to sign.
    pub fn blackchpok_resource_receipt(&self,
        reserve:&blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::BlackChpokEscrowIntent,
        mut settlement:blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::BlackChpokSettlement,
        mesh_network:[u8;48],salt:[u8;48],now:u64,height:u64)
        ->Result<blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::BlackChpokSettlement,BlackChpokMeshResultError>{
        use BlackChpokMeshResultError as E;
        use blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::{
            blackchpok_escrow_message,blackchpok_settlement_message};
        let head=self.blackchpok_head()?;
        if !head.accepted||self.output.is_none()||now<self.accepted_at.ok_or(E::Scope)?||now>=self.request.expires
            ||height>=reserve.expires||!reserve.reserve||salt==[0;48]||mesh_network!=self.request.network
            ||reserve.job!=self.request.job||settlement.receipt!=[0;48]
            ||settlement.scope!=reserve.scope||settlement.network!=reserve.network
            ||settlement.payer!=reserve.actor||settlement.beneficiary!=reserve.beneficiary
            ||settlement.job!=reserve.job||settlement.reservation!=reserve.reservation
            ||settlement.expires!=reserve.expires||settlement.amount!=reserve.amount
            ||settlement.nonce<=reserve.nonce{return Err(E::Scope);}
        let reserve_message=blackchpok_escrow_message(reserve).map_err(|_|E::Scope)?;
        // Nonzero placeholder only for the commitment preimage, not an
        // accepted settlement. Bind every exact term and retained result.
        settlement.receipt=[1;48];
        let message=blackchpok_settlement_message(&settlement).map_err(|_|E::Scope)?;
        let mut hash=Context::new(&SHA384);
        hash.update(b"BLACKCHPOK:RESOURCE-REWARDS:RECEIPT:v1\0");
        hash.update(&salt);hash.update(&head.digest);hash.update(&mesh_network);
        hash.update(&reserve_message);hash.update(&message);
        settlement.receipt=hash.finish().as_ref().try_into().expect("SHA-384 width");
        Ok(settlement)
    }
    /// Stage an exact four-signature payout through the existing canonical
    /// proposal validator. Worker/auditor result identities must match the
    /// settlement signers; the Chain independently checks current account
    /// pins, approval key, nonce, finalized hold, epoch and conservation.
    /// Returns proposal bytes, NOT a finality certificate or payment.
    pub fn blackchpok_resource_proposal(&self,
        blocks:&crate::blackchpok_review_block::BlackChpokReviewBlocks,
        reserve:&blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::BlackChpokEscrowIntent,
        settlement:blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::BlackChpokSettlement,
        mesh_network:[u8;48],salt:[u8;48],now:u64,
        signatures:&[[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];4])
        ->Result<Vec<u8>,BlackChpokMeshResultError>{
        use BlackChpokMeshResultError as E;
        use blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::{
            blackchpok_settlement_message,blackchpok_settlement_envelope};
        let height=blocks.blackchpok_head().height.checked_add(1).ok_or(E::Scope)?;
        let expected=self.blackchpok_resource_receipt(reserve,
            blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::BlackChpokSettlement{
                receipt:[0;48],..settlement},mesh_network,salt,now,height)?;
        if expected!=settlement{return Err(E::Integrity);}
        let message=blackchpok_settlement_message(&expected).map_err(|_|E::Scope)?;
        let (_,_,payer)=self._disclosure.blackchpok_result_context().map_err(E::Disclosure)?;
        for (key,index) in [(&payer,0),(&self.worker,2),(&self.auditor,3)] {
            crate::blackchpok_verify_mldsa65(key,&message,&signatures[index]).map_err(|_|E::Integrity)?;
        }
        let envelope=blackchpok_settlement_envelope(&expected,signatures).map_err(|_|E::Scope)?;
        blocks.blackchpok_propose(&[envelope.as_slice()]).map_err(|_|E::Integrity)
    }
    pub fn blackchpok_head(&self) -> Result<BlackChpokMeshResultHead,BlackChpokMeshResultError> {
        if self.poisoned { Err(BlackChpokMeshResultError::Poisoned) } else { Ok(self.head) }
    }
    /// Historical accepted evidence, not a current payment authorization.
    pub fn blackchpok_output(&self) -> Result<Option<[u8;8]>,BlackChpokMeshResultError> {
        self.blackchpok_head()?;Ok(self.output)
    }
    /// Verify deterministic output and both actual signatures before write,
    /// then independently retain exact head before exposing accepted output.
    /// Trusted caller must maintain one job-level terminal floor and reconcile
    /// ambiguous effects before retry, including after dropping this borrow.
    pub fn blackchpok_accept(&mut self,output:[u8;8],now:u64,
        worker:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],auditor:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        retain:impl FnOnce(BlackChpokMeshResultReceipt)->Result<(),()>)
        -> Result<(),BlackChpokMeshResultError> {
        use BlackChpokMeshResultError as E;
        if self.blackchpok_head()?.accepted { return Err(E::Replay); }
        let mut record=Vec::with_capacity(BLACKCHPOK_RESULT_RECORD);
        record.extend_from_slice(&now.to_be_bytes());record.extend_from_slice(&output);
        record.extend_from_slice(worker);record.extend_from_slice(auditor);
        self.blackchpok_validate(&record)?;
        let next=self.blackchpok_successor(&record);
        let sync=match blackchpok_store_candidate(&self.lease.root,1,&record) {
            Ok(sync)=>sync,Err(error)=>{self.poisoned=true;return Err(E::Storage(error));}
        };
        if retain(BlackChpokMeshResultReceipt{head:next,sync}).is_err() {
            self.poisoned=true;return Err(E::RetentionUncertain);
        }
        self.head=next;self.output=Some(output);self.accepted_at=Some(now);Ok(())
    }
}

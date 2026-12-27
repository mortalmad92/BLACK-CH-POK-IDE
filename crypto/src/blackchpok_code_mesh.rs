//! First-party BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CODE-MESH; STATE=IMPLEMENTED_UNVERIFIED
//! Bounded DAG and local disclosure boundary; not a remote execution engine.
use std::collections::{BTreeMap,BTreeSet};
use aws_lc_rs::digest::{digest,SHA384};
use crate::{blackchpok_verify_mldsa65,BLACKCHPOK_ML_DSA_PUBLIC_BYTES,BLACKCHPOK_ML_DSA_SIGNATURE_BYTES};
pub const BLACKCHPOK_MESH_MAX_BODY:usize=262144;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokMeshError { Invalid, Cycle, Denied, Expired, Replay, Integrity }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokMeshPiece {pub id:u32,pub dependencies:Vec<u32>}
pub fn blackchpok_mesh_order(pieces:&[BlackChpokMeshPiece])->Result<Vec<u32>,BlackChpokMeshError>{
    use BlackChpokMeshError as E;
    if pieces.is_empty()||pieces.len()>2048{return Err(E::Invalid);}
    let mut counts=BTreeMap::new();let mut edges=BTreeMap::<u32,Vec<u32>>::new();let mut total=0usize;
    for p in pieces {
        if p.id==0||counts.insert(p.id,p.dependencies.len()).is_some(){return Err(E::Invalid);}
        total=total.checked_add(p.dependencies.len()).ok_or(E::Invalid)?;
        if total>8192{return Err(E::Invalid);}
    }
    for p in pieces {
        let mut unique=BTreeSet::new();
        for &d in &p.dependencies {
            if !counts.contains_key(&d)||!unique.insert(d){return Err(E::Invalid);}
            edges.entry(d).or_default().push(p.id);
        }
    }
    let mut ready:BTreeSet<_>=counts.iter().filter_map(|(&id,&n)|(n==0).then_some(id)).collect();
    let mut order=Vec::with_capacity(pieces.len());
    while let Some(id)=ready.pop_first(){
        order.push(id);
        for child in edges.get(&id).into_iter().flatten(){
            let n=counts.get_mut(child).ok_or(E::Invalid)?;*n=n.checked_sub(1).ok_or(E::Invalid)?;
            if *n==0{ready.insert(*child);}
        }
    }
    if order.len()!=pieces.len(){return Err(E::Cycle);} Ok(order)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum BlackChpokClassification {Public,Synthetic,Private,Confidential,Secret,Unknown}
pub fn blackchpok_inherited_classification(inputs:&[BlackChpokClassification])->BlackChpokClassification{
    inputs.iter().copied().max().unwrap_or(BlackChpokClassification::Unknown)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokMeshRequest {
    pub network:[u8;48],pub job:[u8;48],pub recipient:[u8;48],pub session:[u8;48],
    pub artifact:[u8;48],pub piece:u32,pub attempt:u32,pub revision:u64,pub expires:u64,pub bytes:u32,
}
impl BlackChpokMeshRequest {
    pub fn blackchpok_message(&self)->Result<Vec<u8>,BlackChpokMeshError>{
        if [self.network,self.job,self.recipient,self.session,self.artifact].contains(&[0;48])
            ||self.piece==0||self.attempt==0||self.revision==0||self.expires==0||self.bytes==0
            ||self.bytes as usize>BLACKCHPOK_MESH_MAX_BODY{return Err(BlackChpokMeshError::Invalid);}
        let mut msg=b"BLACKCHPOK:CODE-MESH:REQUEST:v1\0".to_vec();
        for field in [self.network,self.job,self.recipient,self.session,self.artifact]{msg.extend_from_slice(&field);}
        msg.extend_from_slice(&self.piece.to_be_bytes());msg.extend_from_slice(&self.attempt.to_be_bytes());
        msg.extend_from_slice(&self.revision.to_be_bytes());msg.extend_from_slice(&self.expires.to_be_bytes());
        msg.extend_from_slice(&self.bytes.to_be_bytes());Ok(msg)
    }
}
/// Created only by trusted local consent UI, never from a remote envelope.
/// Single-use grant; transport caller must hold this gate exclusively during
/// send admission. No TEE bypass, no persistent consent or network I/O.
pub struct BlackChpokDisclosure {
    request:BlackChpokMeshRequest, classification:BlackChpokClassification,
    local_key:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],last_now:u64, closed:bool,
}
impl BlackChpokDisclosure {
    pub fn blackchpok_new(request:BlackChpokMeshRequest, classification:BlackChpokClassification, now:u64,
        local_key:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])
        ->Result<Self,BlackChpokMeshError>{
        request.blackchpok_message()?;
        if local_key==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]{return Err(BlackChpokMeshError::Invalid);}
        if now>=request.expires{return Err(BlackChpokMeshError::Expired);}
        if !matches!(classification,BlackChpokClassification::Public|BlackChpokClassification::Synthetic){
            return Err(BlackChpokMeshError::Denied);}
        Ok(Self{request,classification,local_key,last_now:now,closed:false})
    }
    pub fn blackchpok_revoke(&mut self){self.closed=true;}
    /// Verify actual bytes before release and authenticate the exact request.
    /// Peer/session IDs must originate from the authenticated transport adapter,
    /// not packet fields. A new grant is required after any consumed attempt.
    pub fn blackchpok_authorize(&mut self,request:&BlackChpokMeshRequest,peer:[u8;48],session:[u8;48],
        body:&[u8],now:u64,
        signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])->Result<(),BlackChpokMeshError>{
        use BlackChpokMeshError as E;
        if self.closed{return Err(E::Replay);}
        if now<self.last_now{self.closed=true;return Err(E::Denied);}
        self.last_now=now;
        if now>=self.request.expires{self.closed=true;return Err(E::Expired);}
        if *request!=self.request||peer!=request.recipient||session!=request.session
            ||!matches!(self.classification,BlackChpokClassification::Public|BlackChpokClassification::Synthetic){return Err(E::Denied);}
        if body.len()!=request.bytes as usize||digest(&SHA384,body).as_ref()!=request.artifact.as_slice(){return Err(E::Integrity);}
        blackchpok_verify_mldsa65(&self.local_key,&request.blackchpok_message()?,signature).map_err(|_|E::Integrity)?;
        self.closed=true;Ok(())
    }
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key,blackchpok_public,blackchpok_sign};
    #[test]
    fn blackchpok_dag_rejects_cycles_and_duplicate_dependencies(){
        let a=BlackChpokMeshPiece{id:1,dependencies:vec![]};let b=BlackChpokMeshPiece{id:2,dependencies:vec![1]};
        assert_eq!(blackchpok_mesh_order(&[b.clone(),a.clone()]),Ok(vec![1,2]));
        assert_eq!(blackchpok_mesh_order(&[BlackChpokMeshPiece{id:1,dependencies:vec![2]},b.clone()]),Err(BlackChpokMeshError::Cycle));
        assert!(blackchpok_mesh_order(&[a,BlackChpokMeshPiece{id:2,dependencies:vec![1,1]}]).is_err());
    }
    #[test]
    fn blackchpok_exact_disclosure_denies_private_replay_and_tamper(){
        let body=b"public fixture";let key=blackchpok_key();
        let req=BlackChpokMeshRequest{network:[1;48],job:[2;48],recipient:[3;48],session:[4;48],
            artifact:digest(&SHA384,body).as_ref().try_into().unwrap(),piece:1,attempt:1,revision:1,expires:10,bytes:body.len() as u32};
        let sig=blackchpok_sign(&key,&req.blackchpok_message().unwrap());let public=blackchpok_public(&key);
        for class in [BlackChpokClassification::Private,BlackChpokClassification::Confidential,BlackChpokClassification::Secret,BlackChpokClassification::Unknown]{
            assert!(BlackChpokDisclosure::blackchpok_new(req,class,1,public).is_err());
        }
        let mut gate=BlackChpokDisclosure::blackchpok_new(req,BlackChpokClassification::Public,1,public).unwrap();
        assert!(gate.blackchpok_authorize(&req,[8;48],req.session,body,2,&sig).is_err());
        assert!(gate.blackchpok_authorize(&req,req.recipient,req.session,b"wrong payload!",2,&sig).is_err());
        assert!(gate.blackchpok_authorize(&req,req.recipient,req.session,body,2,&[0;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]).is_err());
        let wrong=blackchpok_sign(&blackchpok_key(),&req.blackchpok_message().unwrap());
        assert!(gate.blackchpok_authorize(&req,req.recipient,req.session,body,2,&wrong).is_err());
        assert_eq!(gate.blackchpok_authorize(&req,req.recipient,req.session,body,2,&sig),Ok(()));
        assert_eq!(gate.blackchpok_authorize(&req,req.recipient,req.session,body,2,&sig),Err(BlackChpokMeshError::Replay));
        let mut gate=BlackChpokDisclosure::blackchpok_new(req,BlackChpokClassification::Synthetic,3,public).unwrap();
        assert!(gate.blackchpok_authorize(&req,req.recipient,req.session,body,2,&sig).is_err());
        assert!(gate.blackchpok_authorize(&req,req.recipient,req.session,body,4,&sig).is_err());
    }
}

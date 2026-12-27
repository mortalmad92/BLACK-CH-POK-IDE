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
/// Bounded exact-request framing for an already authenticated encrypted
/// stream. No peer-controlled allocation length, no automatic retry after
/// partial write, no plaintext fallback. Caller owns exclusive connection
/// and deadline; on any error close it and provision a fresh attempt.
pub fn blackchpok_mesh_send(io:&mut impl std::io::Write,gate:&mut BlackChpokDisclosure,
    request:&BlackChpokMeshRequest,peer:[u8;48],session:[u8;48],body:&[u8],now:u64,
    signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])->Result<(),BlackChpokMeshError>{
    gate.blackchpok_authorize(request,peer,session,body,now,signature)?;
    blackchpok_mesh_write_authorized(io,request,body,signature)
}

/// Internal framing shared by the isolated RAM and durable disclosure paths.
/// The caller must consume exact consent before invoking this function.
pub(crate) fn blackchpok_mesh_write_authorized(io:&mut impl std::io::Write,
    request:&BlackChpokMeshRequest,body:&[u8],
    signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])->Result<(),BlackChpokMeshError>{
    io.write_all(&request.blackchpok_message()?).map_err(|_|BlackChpokMeshError::Integrity)?;
    io.write_all(signature).map_err(|_|BlackChpokMeshError::Integrity)?;
    io.write_all(body).map_err(|_|BlackChpokMeshError::Integrity)?;
    io.flush().map_err(|_|BlackChpokMeshError::Integrity)
}
/// The receiver provisions its own exact request, authenticated session
/// and sender key, not a self-declared key from the packet. Consume the
/// single-use grant before returning payload to local execution.
pub fn blackchpok_mesh_receive(io:&mut impl std::io::Read,gate:&mut BlackChpokDisclosure,
    expected:&BlackChpokMeshRequest,recipient:[u8;48],session:[u8;48],now:u64)
    ->Result<Vec<u8>,BlackChpokMeshError>{
    use BlackChpokMeshError as E;
    if gate.closed||now<gate.last_now||now>=gate.request.expires||*expected!=gate.request
        ||recipient!=expected.recipient||session!=expected.session {
        gate.blackchpok_revoke();return Err(E::Denied);
    }
    let result=(||{
        let msg=expected.blackchpok_message()?;
        let mut wire=vec![0;msg.len()];
        io.read_exact(&mut wire).map_err(|_|E::Integrity)?;
        if wire!=msg{return Err(E::Integrity);}
        let mut sig=[0;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
        io.read_exact(&mut sig).map_err(|_|E::Integrity)?;
        blackchpok_verify_mldsa65(&gate.local_key,&msg,&sig).map_err(|_|E::Integrity)?;
        let mut body=vec![0;expected.bytes as usize];
        io.read_exact(&mut body).map_err(|_|E::Integrity)?;
        gate.blackchpok_authorize(expected,recipient,session,&body,now,&sig)?;
        Ok(body)
    })();
    if result.is_err(){gate.blackchpok_revoke();}
    result
}

/// In-memory attempt fence. A transport failure never accepts old results
/// or resumes an old session. Persistent crash recovery needs a separately
/// authenticated durable floor; this object is not such a store.
pub struct BlackChpokMeshAttempt {
    request:BlackChpokMeshRequest, worker:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    auditor:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],last_now:u64,accepted:bool,failed:bool,
}
pub fn blackchpok_mesh_result_message(request:&BlackChpokMeshRequest,output:&[u8])
    ->Result<Vec<u8>,BlackChpokMeshError>{
    if output.is_empty()||output.len()>BLACKCHPOK_MESH_MAX_BODY{return Err(BlackChpokMeshError::Invalid);}
    let mut m=b"BLACKCHPOK:CODE-MESH:RESULT:v1\0".to_vec();
    m.extend_from_slice(&request.blackchpok_message()?);
    m.extend_from_slice(&(output.len() as u32).to_be_bytes());
    m.extend_from_slice(digest(&SHA384,output).as_ref());Ok(m)
}
impl BlackChpokMeshAttempt{
    pub fn blackchpok_new(request:BlackChpokMeshRequest,worker:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
        auditor:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],now:u64)->Result<Self,BlackChpokMeshError>{
        request.blackchpok_message()?;
        if worker==auditor||worker==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]||auditor==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]
            ||request.attempt>8||now>=request.expires{return Err(BlackChpokMeshError::Invalid);}
        Ok(Self{request,worker,auditor,last_now:now,accepted:false,failed:false})
    }
    pub fn blackchpok_fail(&mut self){self.failed=true;}
    pub fn blackchpok_retry(&mut self,next:BlackChpokMeshRequest,worker:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
        now:u64)->Result<(),BlackChpokMeshError>{
        use BlackChpokMeshError as E;
        if !self.failed||self.accepted||now<self.last_now||now>=self.request.expires
            ||self.request.attempt.checked_add(1)!=Some(next.attempt)||next.attempt>8
            ||next.session==self.request.session||next.expires>self.request.expires
            ||next!=(BlackChpokMeshRequest{recipient:next.recipient,session:next.session,attempt:next.attempt,
                expires:next.expires,..self.request}){return Err(E::Denied);}
        *self=Self::blackchpok_new(next,worker,self.auditor,now)?;Ok(())
    }
    /// The auditor signs only after an independently registered real check.
    /// This function checks attestations, not semantic correctness.
    pub fn blackchpok_accept(&mut self,request:&BlackChpokMeshRequest,output:&[u8],now:u64,
        worker_signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        auditor_signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])->Result<(),BlackChpokMeshError>{
        use BlackChpokMeshError as E;
        if self.accepted||self.failed{return Err(E::Replay);}
        if now<self.last_now||now>=self.request.expires{self.failed=true;return Err(E::Expired);}
        self.last_now=now;
        if *request!=self.request{return Err(E::Denied);}
        let msg=blackchpok_mesh_result_message(request,output)?;
        blackchpok_verify_mldsa65(&self.worker,&msg,worker_signature).map_err(|_|E::Integrity)?;
        blackchpok_verify_mldsa65(&self.auditor,&msg,auditor_signature).map_err(|_|E::Integrity)?;
        self.accepted=true;Ok(())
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

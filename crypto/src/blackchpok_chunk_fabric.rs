//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHUNK-FABRIC; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded signed manifest, scoped raw chunk repair and verified reconstruction.
//! INVARIANT: no output before every chunk and whole artifact match; duplicate work not counted.
//! BOUNDARY: trusted local scope/key/classification, authenticated exclusive streams;
//! RAM-only per-artifact reservation, no disk cache, codec, global quota or payment authority.
//! HANDOFF: docs/blackchpok_handoff.md
use aws_lc_rs::digest::{digest, SHA384};
use crate::{blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_code_mesh::{BlackChpokClassification, BlackChpokDisclosure, BlackChpokMeshRequest,
        BlackChpokMeshError, blackchpok_mesh_receive}};

pub const BLACKCHPOK_CHUNK_BYTES: usize = 64 * 1024;
pub const BLACKCHPOK_CHUNK_MAX: usize = 128;
pub const BLACKCHPOK_ARTIFACT_MAX: usize = BLACKCHPOK_CHUNK_BYTES * BLACKCHPOK_CHUNK_MAX;
const BLACKCHPOK_MANIFEST_DOMAIN: &[u8] = b"BLACKCHPOK:CHUNK-FABRIC:MANIFEST:v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokChunkError { Scope, Invalid, Integrity, Expired, Replay, Budget, Allocation, Incomplete, Mesh(BlackChpokMeshError) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokChunkScope {
    pub network: [u8;48], pub job: [u8;48], pub recipient: [u8;48],
    pub revision: u64, pub expires: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokChunkManifest {
    pub scope: BlackChpokChunkScope,
    pub bytes: u32, pub artifact: [u8;48], pub chunks: Vec<[u8;48]>,
}
fn blackchpok_chunk_digest(body: &[u8]) -> [u8;48] {
    digest(&SHA384, body).as_ref().try_into().expect("SHA-384 digest width")
}
impl BlackChpokChunkManifest {
    /// Only trusted local approved public/synthetic bytes may be described.
    pub fn blackchpok_build(scope: BlackChpokChunkScope, body: &[u8]) -> Result<Self, BlackChpokChunkError> {
        if body.is_empty() || body.len() > BLACKCHPOK_ARTIFACT_MAX { return Err(BlackChpokChunkError::Invalid); }
        let manifest = Self { scope, bytes: body.len() as u32, artifact: blackchpok_chunk_digest(body),
            chunks: body.chunks(BLACKCHPOK_CHUNK_BYTES).map(blackchpok_chunk_digest).collect() };
        manifest.blackchpok_message()?;
        Ok(manifest)
    }
    pub fn blackchpok_message(&self) -> Result<Vec<u8>, BlackChpokChunkError> {
        use BlackChpokChunkError as E;
        let total = self.bytes as usize;
        if total == 0 || total > BLACKCHPOK_ARTIFACT_MAX || self.scope.revision == 0 || self.scope.expires == 0
            || [self.scope.network, self.scope.job, self.scope.recipient, self.artifact].contains(&[0;48])
            || self.chunks.len() != total.div_ceil(BLACKCHPOK_CHUNK_BYTES)
            || self.chunks.contains(&[0;48]) { return Err(E::Invalid); }
        let mut message = BLACKCHPOK_MANIFEST_DOMAIN.to_vec();
        for field in [self.scope.network,self.scope.job,self.scope.recipient,self.artifact] {
            message.extend_from_slice(&field);
        }
        message.extend_from_slice(&self.scope.revision.to_be_bytes());
        message.extend_from_slice(&self.scope.expires.to_be_bytes());
        message.extend_from_slice(&self.bytes.to_be_bytes());
        message.extend_from_slice(&(self.chunks.len() as u32).to_be_bytes());
        for hash in &self.chunks { message.extend_from_slice(hash); }
        Ok(message)
    }
    pub(crate) fn blackchpok_range(&self, index: usize) -> Result<std::ops::Range<usize>, BlackChpokChunkError> {
        if index >= self.chunks.len() { return Err(BlackChpokChunkError::Invalid); }
        let start = index * BLACKCHPOK_CHUNK_BYTES;
        Ok(start..(start + BLACKCHPOK_CHUNK_BYTES).min(self.bytes as usize))
    }
    /// Exact per-piece request; the session must come from the TLS adapter.
    /// Full current request signatures and durable sender consent still apply.
    pub fn blackchpok_request(&self, index: usize, session: [u8;48], attempt: u32, expires: u64)
        -> Result<BlackChpokMeshRequest, BlackChpokChunkError> {
        self.blackchpok_message()?;
        let range = self.blackchpok_range(index)?;
        if attempt == 0 || attempt > 8 || expires > self.scope.expires { return Err(BlackChpokChunkError::Scope); }
        let request = BlackChpokMeshRequest { network:self.scope.network, job:self.scope.job,
            recipient:self.scope.recipient, session, artifact:self.chunks[index], piece:index as u32+1,
            attempt, revision:self.scope.revision, expires, bytes:range.len() as u32 };
        request.blackchpok_message().map_err(BlackChpokChunkError::Mesh)?;
        Ok(request)
    }
}


/// Fixed 48-byte manifest reference plus 128-bit verified-presence bitmap.
/// This is a repair hint, never a proof of storage or service. Transport
/// must authenticate the peer and authorize the exact scope before use.
pub const BLACKCHPOK_CHUNK_INVENTORY_BYTES:usize=64;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokChunkInventory {
    pub manifest:[u8;48], pub present:[u8;16],
}
impl BlackChpokChunkInventory {
    pub fn blackchpok_new(manifest:&BlackChpokChunkManifest,indices:&[usize])
        -> Result<Self,BlackChpokChunkError> {
        use BlackChpokChunkError as E;
        let mut inventory=Self{manifest:blackchpok_chunk_digest(&manifest.blackchpok_message()?),present:[0;16]};
        if indices.len()>manifest.chunks.len(){return Err(E::Invalid);}
        for &index in indices {
            if index>=manifest.chunks.len(){return Err(E::Invalid);}
            let bit=1u8<<(index%8);
            if inventory.present[index/8]&bit!=0{return Err(E::Replay);}
            inventory.present[index/8]|=bit;
        }
        Ok(inventory)
    }
    pub fn blackchpok_encode(&self)->[u8;BLACKCHPOK_CHUNK_INVENTORY_BYTES] {
        let mut bytes=[0;BLACKCHPOK_CHUNK_INVENTORY_BYTES];
        bytes[..48].copy_from_slice(&self.manifest);bytes[48..].copy_from_slice(&self.present);bytes
    }
    pub fn blackchpok_decode(bytes:&[u8],manifest:&BlackChpokChunkManifest)->Result<Self,BlackChpokChunkError>{
        use BlackChpokChunkError as E;
        if bytes.len()!=BLACKCHPOK_CHUNK_INVENTORY_BYTES{return Err(E::Invalid);}
        let inventory=Self{manifest:bytes[..48].try_into().map_err(|_|E::Invalid)?,
            present:bytes[48..].try_into().map_err(|_|E::Invalid)?};
        inventory.blackchpok_missing(manifest)?;Ok(inventory)
    }
    pub fn blackchpok_missing(&self,manifest:&BlackChpokChunkManifest)->Result<Vec<usize>,BlackChpokChunkError>{
        use BlackChpokChunkError as E;
        if self.manifest!=blackchpok_chunk_digest(&manifest.blackchpok_message()?){return Err(E::Scope);}
        let bit=|i:usize|self.present[i/8]&(1u8<<(i%8))!=0;
        if (manifest.chunks.len()..BLACKCHPOK_CHUNK_MAX).any(bit){return Err(E::Invalid);}
        Ok((0..manifest.chunks.len()).filter(|&i|!bit(i)).collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokChunkProgress {
    pub total_bytes: usize, pub missing_bytes: usize, pub cached_bytes: usize, pub received_bytes: usize,
}
/// These are local exact raw-byte counters, not measured wire bytes or proof of service.
pub struct BlackChpokChunkAssembly {
    manifest: BlackChpokChunkManifest,
    classification: BlackChpokClassification,
    data: Vec<u8>, present: [bool;BLACKCHPOK_CHUNK_MAX],
    cached: usize, received: usize, last_now: u64, closed: bool,
    // Failed frame reads consume this attempt for this piece. A new
    // authenticated session must use a strictly newer bounded attempt.
    attempts: [u32;BLACKCHPOK_CHUNK_MAX],
}
impl BlackChpokChunkAssembly {
    /// Caller reserves per-job and global memory separately and pins scope
    /// and manifest signer locally. Includes space for one bounded receive.
    pub fn blackchpok_new(manifest: BlackChpokChunkManifest, expected: BlackChpokChunkScope,
        class: BlackChpokClassification, now: u64, budget: usize,
        signer: &[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES], sig: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
        -> Result<Self, BlackChpokChunkError> {
        use BlackChpokChunkError as E;
        if manifest.scope != expected || *signer == [0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]
            || !matches!(class,BlackChpokClassification::Public|BlackChpokClassification::Synthetic) { return Err(E::Scope); }
        if now >= expected.expires { return Err(E::Expired); }
        blackchpok_verify_mldsa65(signer,&manifest.blackchpok_message()?,sig).map_err(|_| E::Integrity)?;
        let total = manifest.bytes as usize;
        if total + BLACKCHPOK_CHUNK_BYTES > budget { return Err(E::Budget); }
        let mut data = Vec::new();
        data.try_reserve_exact(total).map_err(|_| E::Allocation)?;
        data.resize(total,0);
        Ok(Self { manifest,classification:class,data,present:[false;BLACKCHPOK_CHUNK_MAX],
            cached:0,received:0,last_now:now,closed:false,attempts:[0;BLACKCHPOK_CHUNK_MAX] })
    }
    fn blackchpok_observe(&mut self, now: u64) -> Result<(),BlackChpokChunkError> {
        if self.closed { return Err(BlackChpokChunkError::Replay); }
        if now < self.last_now || now >= self.manifest.scope.expires {
            self.closed=true; return Err(BlackChpokChunkError::Expired);
        }
        self.last_now=now; Ok(())
    }
    pub fn blackchpok_revoke(&mut self) { self.closed=true; }
    pub fn blackchpok_missing(&mut self,now:u64) -> Result<Vec<usize>,BlackChpokChunkError> {
        self.blackchpok_observe(now)?;
        Ok((0..self.manifest.chunks.len()).filter(|&i| !self.present[i]).collect())
    }
    pub fn blackchpok_inventory(&mut self,now:u64)->Result<BlackChpokChunkInventory,BlackChpokChunkError>{
        self.blackchpok_observe(now)?;
        let indices=(0..self.manifest.chunks.len()).filter(|&i|self.present[i]).collect::<Vec<_>>();
        BlackChpokChunkInventory::blackchpok_new(&self.manifest,&indices)
    }
    pub fn blackchpok_progress(&self) -> BlackChpokChunkProgress {
        BlackChpokChunkProgress {total_bytes:self.data.len(),missing_bytes:self.data.len()-self.cached-self.received,
            cached_bytes:self.cached,received_bytes:self.received}
    }
    fn blackchpok_insert(&mut self,index:usize,body:&[u8],cached:bool) -> Result<(),BlackChpokChunkError> {
        use BlackChpokChunkError as E;
        let range=self.manifest.blackchpok_range(index)?;
        if self.present[index] { return Err(E::Replay); }
        if body.len()!=range.len() || blackchpok_chunk_digest(body)!=self.manifest.chunks[index] { return Err(E::Integrity); }
        self.data[range].copy_from_slice(body);
        self.present[index]=true;
        if cached { self.cached+=body.len(); } else { self.received+=body.len(); }
        Ok(())
    }
    /// Only a trusted local cache authorized for this exact scope may call
    /// this method; verify bytes again, never accept a digest-only hit.
    /// Cache imports do not count as newly delivered service bytes.
    pub fn blackchpok_import_cached(&mut self,index:usize,body:&[u8],now:u64) -> Result<(),BlackChpokChunkError> {
        self.blackchpok_observe(now)?;
        self.blackchpok_insert(index,body,true)
    }
    /// Repair only a missing index, via existing exact signed consent frame.
    /// Caller supplies pinned sender key, authenticated recipient/session and
    /// exclusive deadline-bound stream. Close stream on every error.
    pub fn blackchpok_receive(&mut self,io:&mut impl std::io::Read,index:usize,
        request:&BlackChpokMeshRequest,peer:[u8;48],session:[u8;48],now:u64,
        sender:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]) -> Result<(),BlackChpokChunkError> {
        use BlackChpokChunkError as E;
        self.blackchpok_observe(now)?;
        let expected=self.manifest.blackchpok_request(index,session,request.attempt,request.expires)?;
        if *request!=expected || peer!=expected.recipient { return Err(E::Scope); }
        if self.present[index] || request.attempt<=self.attempts[index] { return Err(E::Replay); }
        let mut gate=BlackChpokDisclosure::blackchpok_new(expected,self.classification,now,sender).map_err(E::Mesh)?;
        // Consume before reading the stream, including truncated or
        // invalid frames. Cache imports remain separately verified.
        self.attempts[index]=request.attempt;
        let body=blackchpok_mesh_receive(io,&mut gate,&expected,peer,session,now).map_err(E::Mesh)?;
        self.blackchpok_insert(index,&body,false)
    }
    /// Return owned canonical bytes without allocating a second artifact.
    /// No output or reward authority on incomplete or corrupted assemblies.
    pub fn blackchpok_finish(mut self,now:u64) -> Result<Vec<u8>,BlackChpokChunkError> {
        use BlackChpokChunkError as E;
        self.blackchpok_observe(now)?;
        if self.present[..self.manifest.chunks.len()].iter().any(|&p| !p) { return Err(E::Incomplete); }
        if blackchpok_chunk_digest(&self.data)!=self.manifest.artifact { return Err(E::Integrity); }
        Ok(self.data)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::{blackchpok_tests::{blackchpok_key,blackchpok_public,blackchpok_sign},
        blackchpok_code_mesh::blackchpok_mesh_send};
    fn blackchpok_scope() -> BlackChpokChunkScope {
        BlackChpokChunkScope{network:[1;48],job:[2;48],recipient:[3;48],revision:1,expires:20}
    }
    #[test]
    fn blackchpok_chunk_repair_reconstructs_and_counts_only_missing_bytes() {
        let mut body=vec![7;BLACKCHPOK_CHUNK_BYTES];body.extend_from_slice(b"tail");
        let scope=blackchpok_scope();let key=blackchpok_key();let public=blackchpok_public(&key);
        let manifest=BlackChpokChunkManifest::blackchpok_build(scope,&body).unwrap();
        let sig=blackchpok_sign(&key,&manifest.blackchpok_message().unwrap());
        let budget=body.len()+BLACKCHPOK_CHUNK_BYTES;
        let mut assembly=BlackChpokChunkAssembly::blackchpok_new(manifest.clone(),scope,BlackChpokClassification::Synthetic,1,budget,&public,&sig).unwrap();
        assert_eq!(assembly.blackchpok_import_cached(0,b"bad",2),Err(BlackChpokChunkError::Integrity));
        assembly.blackchpok_import_cached(0,&body[..BLACKCHPOK_CHUNK_BYTES],2).unwrap();
        assert_eq!(assembly.blackchpok_import_cached(0,&body[..BLACKCHPOK_CHUNK_BYTES],2),Err(BlackChpokChunkError::Replay));
        assert_eq!(assembly.blackchpok_missing(2).unwrap(),vec![1]);
        let request=manifest.blackchpok_request(1,[4;48],1,10).unwrap();
        let sig=blackchpok_sign(&key,&request.blackchpok_message().unwrap());
        let mut gate=BlackChpokDisclosure::blackchpok_new(request,BlackChpokClassification::Synthetic,2,public).unwrap();
        let mut wire=Vec::new();
        blackchpok_mesh_send(&mut wire,&mut gate,&request,scope.recipient,request.session,b"tail",2,&sig).unwrap();
        assert!(assembly.blackchpok_receive(&mut wire.as_slice(),1,&request,scope.recipient,[5;48],3,public).is_err());
        assembly.blackchpok_receive(&mut wire.as_slice(),1,&request,scope.recipient,request.session,3,public).unwrap();
        assert_eq!(assembly.blackchpok_receive(&mut wire.as_slice(),1,&request,scope.recipient,request.session,3,public),Err(BlackChpokChunkError::Replay));
        assert_eq!(assembly.blackchpok_progress(),BlackChpokChunkProgress{total_bytes:body.len(),missing_bytes:0,cached_bytes:BLACKCHPOK_CHUNK_BYTES,received_bytes:4});
        assert_eq!(assembly.blackchpok_finish(4).unwrap(),body);
    }
    #[test]
    fn blackchpok_failed_chunk_attempt_cannot_be_reused() {
        let scope=blackchpok_scope();let key=blackchpok_key();let public=blackchpok_public(&key);
        let body=b"repair";
        let manifest=BlackChpokChunkManifest::blackchpok_build(scope,body).unwrap();
        let sig=blackchpok_sign(&key,&manifest.blackchpok_message().unwrap());
        let mut assembly=BlackChpokChunkAssembly::blackchpok_new(manifest.clone(),scope,
            BlackChpokClassification::Synthetic,1,body.len()+BLACKCHPOK_CHUNK_BYTES,&public,&sig).unwrap();
        let first=manifest.blackchpok_request(0,[4;48],1,10).unwrap();
        assert!(assembly.blackchpok_receive(&mut &b""[..],0,&first,scope.recipient,first.session,2,public).is_err());
        assert_eq!(assembly.blackchpok_progress().received_bytes,0);
        let encode=|request:&BlackChpokMeshRequest|{
            let sig=blackchpok_sign(&key,&request.blackchpok_message().unwrap());
            let mut gate=BlackChpokDisclosure::blackchpok_new(*request,BlackChpokClassification::Synthetic,2,public).unwrap();
            let mut wire=Vec::new();
            blackchpok_mesh_send(&mut wire,&mut gate,request,scope.recipient,request.session,body,2,&sig).unwrap();
            wire
        };
        let old=encode(&first);
        let mut input=old.as_slice();
        assert_eq!(assembly.blackchpok_receive(&mut input,0,&first,scope.recipient,first.session,3,public),
            Err(BlackChpokChunkError::Replay));
        assert_eq!(input.len(),old.len());
        let second=manifest.blackchpok_request(0,[5;48],2,10).unwrap();
        let wire=encode(&second);
        assembly.blackchpok_receive(&mut wire.as_slice(),0,&second,scope.recipient,second.session,3,public).unwrap();
        assert_eq!(assembly.blackchpok_finish(4).unwrap(),body);
    }
    #[test]
    fn blackchpok_chunk_manifest_refuses_wrong_scope_budget_and_whole_digest() {
        let scope=blackchpok_scope();let key=blackchpok_key();let public=blackchpok_public(&key);
        let mut manifest=BlackChpokChunkManifest::blackchpok_build(scope,b"one").unwrap();
        let sig=blackchpok_sign(&key,&manifest.blackchpok_message().unwrap());
        let budget=3+BLACKCHPOK_CHUNK_BYTES;
        let open=|m:BlackChpokChunkManifest,s:BlackChpokChunkScope,c,b,signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]|
            BlackChpokChunkAssembly::blackchpok_new(m,s,c,1,b,&public,signature);
        assert!(open(manifest.clone(),BlackChpokChunkScope{revision:2,..scope},BlackChpokClassification::Public,budget,&sig).is_err());
        assert!(open(manifest.clone(),scope,BlackChpokClassification::Private,budget,&sig).is_err());
        assert!(open(manifest.clone(),scope,BlackChpokClassification::Public,budget-1,&sig).is_err());
        let mut assembly=open(manifest.clone(),scope,BlackChpokClassification::Public,budget,&sig).unwrap();
        assert_eq!(assembly.blackchpok_missing(0),Err(BlackChpokChunkError::Expired));
        assert!(assembly.blackchpok_missing(2).is_err());
        let assembly=open(manifest.clone(),scope,BlackChpokClassification::Public,budget,&sig).unwrap();
        assert_eq!(assembly.blackchpok_finish(2),Err(BlackChpokChunkError::Incomplete));
        manifest.artifact=[9;48];
        assert!(open(manifest.clone(),scope,BlackChpokClassification::Public,budget,&sig).is_err());
        let sig=blackchpok_sign(&key,&manifest.blackchpok_message().unwrap());
        let mut assembly=open(manifest,scope,BlackChpokClassification::Public,budget,&sig).unwrap();
        assembly.blackchpok_import_cached(0,b"one",2).unwrap();
        assert_eq!(assembly.blackchpok_finish(3),Err(BlackChpokChunkError::Integrity));
    }
}

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHUNK-CACHE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: scope-bound create-only verified public/synthetic chunk cache.
//! INVARIANT: reverify on reopen/read; bounded immutable records; no payment on reuse.
//! BOUNDARY: trusted private filesystem, external current consent and resource budget;
//! cache loss is not an authorization rollback; no confidential storage or global quota.
//! HANDOFF: docs/blackchpok_handoff.md
use std::{io,path::Path};
use aws_lc_rs::digest::{digest,SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate,
    blackchpok_read_candidate_bounded,blackchpok_resync_candidate,BlackChpokCheckpointError};
use super::{BlackChpokStorageLease,BlackChpokRevisionError,blackchpok_candidate_count};
use crate::{blackchpok_verify_mldsa65,BLACKCHPOK_ML_DSA_PUBLIC_BYTES,BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_chunk_fabric::{BlackChpokChunkManifest,BlackChpokChunkScope,BlackChpokChunkError,
        BlackChpokChunkAssembly,BlackChpokChunkInventory,BLACKCHPOK_CHUNK_BYTES,BLACKCHPOK_CHUNK_MAX},
    blackchpok_code_mesh::BlackChpokClassification};
const BLACKCHPOK_CACHE_DOMAIN:&[u8]=b"BLACKCHPOK:CHUNK-CACHE:v1\0";
const BLACKCHPOK_CACHE_HEADER:usize=BLACKCHPOK_CACHE_DOMAIN.len()+48+4+8;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokChunkCacheError { Chunk(BlackChpokChunkError),Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),Storage(BlackChpokCheckpointError),Scope,Integrity,Budget,Expired,Replay,Poisoned }
pub struct BlackChpokChunkCache {
    lease:BlackChpokStorageLease,manifest:BlackChpokChunkManifest,scope:[u8;48],
    records:[u64;BLACKCHPOK_CHUNK_MAX],count:u64,last_now:u64,closed:bool,
}
impl BlackChpokChunkCache {
    /// Fresh trusted authorization is required on each open; neither local
    /// files nor a cache hit renew consent. Caller owns global disk reservation.
    /// Reserve full possible encoded records before opening the cache.
    pub fn blackchpok_open(root:&Path,manifest:BlackChpokChunkManifest,expected:BlackChpokChunkScope,
        class:BlackChpokClassification,now:u64,disk_budget:usize,
        signer:&[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],signature:&[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
        ->Result<Self,BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        if manifest.scope!=expected||*signer==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]
            ||!matches!(class,BlackChpokClassification::Public|BlackChpokClassification::Synthetic){return Err(E::Scope);}
        if now>=expected.expires{return Err(E::Expired);}
        let message=manifest.blackchpok_message().map_err(E::Chunk)?;
        blackchpok_verify_mldsa65(signer,&message,signature).map_err(|_|E::Integrity)?;
        if manifest.bytes as usize+manifest.chunks.len()*BLACKCHPOK_CACHE_HEADER>disk_budget{return Err(E::Budget);}
        let scope=digest(&SHA384,&message).as_ref().try_into().expect("SHA-384 width");
        let lease=BlackChpokStorageLease::blackchpok_claim(root).map_err(|e|E::Io(e.kind()))?;
        let count=blackchpok_candidate_count(&lease.root,manifest.chunks.len() as u64).map_err(E::Directory)?;
        let mut cache=Self{lease,manifest,scope,records:[0;BLACKCHPOK_CHUNK_MAX],count:0,last_now:now,closed:false};
        let mut previous=0;
        for revision in 1..=count {
            let record=blackchpok_read_candidate_bounded(&cache.lease.root,revision,
                BLACKCHPOK_CACHE_HEADER+BLACKCHPOK_CHUNK_BYTES).map_err(E::Storage)?;
            let (index,observed,_)=cache.blackchpok_decode(&record)?;
            if observed<previous||observed>now||cache.records[index]!=0{return Err(E::Integrity);}
            // A complete verified candidate may survive an interrupted sync.
            // Resync before advertising; no historical reward or grant is recovered.
            blackchpok_resync_candidate(&cache.lease.root,revision,&record).map_err(E::Storage)?;
            previous=observed;cache.records[index]=revision;cache.count=revision;
        }
        Ok(cache)
    }
    fn blackchpok_observe(&mut self,now:u64)->Result<(),BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        if self.closed{return Err(E::Poisoned);}
        if now<self.last_now||now>=self.manifest.scope.expires{self.closed=true;return Err(E::Expired);}
        self.last_now=now;Ok(())
    }
    pub fn blackchpok_revoke(&mut self){self.closed=true;}
    fn blackchpok_check_inventory(&mut self)->Result<(),BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        let result=blackchpok_candidate_count(&self.lease.root,self.manifest.chunks.len() as u64)
            .map_err(E::Directory).and_then(|count|if count==self.count{Ok(())}else{Err(E::Integrity)});
        if result.is_err(){self.closed=true;}
        result
    }
    fn blackchpok_check(&self,index:usize,body:&[u8])->Result<(),BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        let range=self.manifest.blackchpok_range(index).map_err(E::Chunk)?;
        if body.len()!=range.len()||digest(&SHA384,body).as_ref()!=self.manifest.chunks[index].as_slice(){return Err(E::Integrity);}
        Ok(())
    }
    fn blackchpok_decode<'a>(&self,record:&'a [u8])->Result<(usize,u64,&'a [u8]),BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        let fields=record.strip_prefix(BLACKCHPOK_CACHE_DOMAIN).ok_or(E::Integrity)?;
        if fields.len()<60||fields[..48]!=self.scope{return Err(E::Scope);}
        let index=u32::from_be_bytes(fields[48..52].try_into().map_err(|_|E::Integrity)?) as usize;
        let observed=u64::from_be_bytes(fields[52..60].try_into().map_err(|_|E::Integrity)?);
        if observed>=self.manifest.scope.expires{return Err(E::Expired);}
        let body=&fields[60..];self.blackchpok_check(index,body)?;Ok((index,observed,body))
    }
    /// Caller passes already authorized bytes; duplicate writes are refused.
    /// Verify readback and sync before publishing any cache presence.
    pub fn blackchpok_store(&mut self,index:usize,body:&[u8],now:u64)->Result<(),BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        self.blackchpok_observe(now)?;self.blackchpok_check_inventory()?;self.blackchpok_check(index,body)?;
        if self.records[index]!=0{return Err(E::Replay);}
        let mut record=BLACKCHPOK_CACHE_DOMAIN.to_vec();record.extend_from_slice(&self.scope);
        record.extend_from_slice(&(index as u32).to_be_bytes());record.extend_from_slice(&now.to_be_bytes());
        record.extend_from_slice(body);
        let revision=self.count+1;
        if let Err(error)=blackchpok_store_candidate(&self.lease.root,revision,&record){
            self.closed=true;return Err(E::Storage(error));
        }
        if let Err(error)=blackchpok_resync_candidate(&self.lease.root,revision,&record){
            self.closed=true;return Err(E::Storage(error));
        }
        self.records[index]=revision;self.count=revision;Ok(())
    }
    pub fn blackchpok_read(&mut self,index:usize,now:u64)->Result<Option<Vec<u8>>,BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        self.blackchpok_observe(now)?;
        self.manifest.blackchpok_range(index).map_err(E::Chunk)?;
        let revision=self.records[index];if revision==0{return Ok(None);}
        let result=(||{
            let record=blackchpok_read_candidate_bounded(&self.lease.root,revision,
                BLACKCHPOK_CACHE_HEADER+BLACKCHPOK_CHUNK_BYTES).map_err(E::Storage)?;
            let (actual,observed,body)=self.blackchpok_decode(&record)?;
            if actual!=index||observed>now{return Err(E::Integrity);}
            Ok(Some(body.to_vec()))
        })();
        if result.is_err(){self.closed=true;}result
    }
    /// Reverify on every inventory or import. This small bitmap is a local
    /// repair hint; never treat it as a remotely verified delivery receipt.
    pub fn blackchpok_inventory(&mut self,now:u64)->Result<BlackChpokChunkInventory,BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        self.blackchpok_observe(now)?;
        self.blackchpok_check_inventory()?;
        let mut indices=Vec::new();
        for index in 0..self.manifest.chunks.len(){
            if self.blackchpok_read(index,now)?.is_some(){indices.push(index);}
        }
        BlackChpokChunkInventory::blackchpok_new(&self.manifest,&indices).map_err(E::Chunk)
    }
    pub fn blackchpok_restore(&mut self,assembly:&mut BlackChpokChunkAssembly,now:u64)
        ->Result<(),BlackChpokChunkCacheError>{
        use BlackChpokChunkCacheError as E;
        // The assembly's complete manifest, not a matching chunk alone, must
        // agree with this cache's exact recipient/job/revision/expiry.
        self.blackchpok_observe(now)?;
        self.blackchpok_check_inventory()?;
        let inventory=assembly.blackchpok_inventory(now).map_err(E::Chunk)?;
        if inventory.manifest!=self.scope{return Err(E::Scope);}
        for index in inventory.blackchpok_missing(&self.manifest).map_err(E::Chunk)? {
            if let Some(body)=self.blackchpok_read(index,now)? {
                assembly.blackchpok_import_cached(index,&body,now).map_err(E::Chunk)?;
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key,blackchpok_public,blackchpok_sign};
    use std::{fs,path::PathBuf,sync::atomic::{AtomicUsize,Ordering}};
    static BLACKCHPOK_CACHE_TEST_SEQ:AtomicUsize=AtomicUsize::new(0);
    struct BlackChpokCacheRoot(PathBuf);
    impl BlackChpokCacheRoot{
        fn blackchpok_new()->Self{
            let base=std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128{
                let path=base.join(format!("blackchpok_chunk_cache_{}_{}",std::process::id(),
                    BLACKCHPOK_CACHE_TEST_SEQ.fetch_add(1,Ordering::Relaxed)));
                let mut builder=fs::DirBuilder::new();
                #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
                match builder.create(&path){Ok(())=>return Self(path),
                    Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>continue,Err(e)=>panic!("{e}")}
            }panic!("cache root exhausted")
        }
    }
    impl Drop for BlackChpokCacheRoot{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    #[test]
    fn blackchpok_live_cache_refuses_unexpected_candidate_before_repair(){
        use BlackChpokChunkCacheError as E;
        let root=BlackChpokCacheRoot::blackchpok_new();
        let scope=BlackChpokChunkScope{network:[1;48],job:[2;48],recipient:[3;48],revision:1,expires:20};
        let key=blackchpok_key();let public=blackchpok_public(&key);
        let body=b"fixture";
        let manifest=BlackChpokChunkManifest::blackchpok_build(scope,body).unwrap();
        let sig=blackchpok_sign(&key,&manifest.blackchpok_message().unwrap());
        let mut cache=BlackChpokChunkCache::blackchpok_open(&root.0,manifest.clone(),scope,
            BlackChpokClassification::Synthetic,1,body.len()+BLACKCHPOK_CACHE_HEADER,&public,&sig).unwrap();
        let mut assembly=BlackChpokChunkAssembly::blackchpok_new(manifest,scope,
            BlackChpokClassification::Synthetic,1,body.len()+BLACKCHPOK_CHUNK_BYTES,&public,&sig).unwrap();
        blackchpok_store_candidate(&root.0,1,b"unexpected unretained candidate").unwrap();
        assert_eq!(cache.blackchpok_restore(&mut assembly,2),Err(E::Integrity));
        assert_eq!(assembly.blackchpok_progress().cached_bytes,0);
        assert_eq!(cache.blackchpok_store(0,body,2),Err(E::Poisoned));
        assert_eq!(cache.blackchpok_inventory(2),Err(E::Poisoned));
    }
    #[test]
    fn blackchpok_cache_reopen_inventory_and_scope_fence(){
        use BlackChpokChunkCacheError as E;
        let root=BlackChpokCacheRoot::blackchpok_new();
        let scope=BlackChpokChunkScope{network:[1;48],job:[2;48],recipient:[3;48],revision:1,expires:20};
        let key=blackchpok_key();let public=blackchpok_public(&key);
        let mut body=vec![7;BLACKCHPOK_CHUNK_BYTES];body.extend_from_slice(b"tail");
        let manifest=BlackChpokChunkManifest::blackchpok_build(scope,&body).unwrap();
        let sig=blackchpok_sign(&key,&manifest.blackchpok_message().unwrap());
        let budget=body.len()+2*BLACKCHPOK_CACHE_HEADER;
        let open=|now,b|BlackChpokChunkCache::blackchpok_open(&root.0,manifest.clone(),scope,
            BlackChpokClassification::Synthetic,now,b,&public,&sig);
        assert!(open(1,budget-1).is_err());
        let mut cache=open(1,budget).unwrap();
        assert!(open(1,budget).is_err());
        cache.blackchpok_store(1,b"tail",2).unwrap();
        assert_eq!(cache.blackchpok_store(1,b"tail",2),Err(E::Replay));
        drop(cache);
        assert!(open(1,budget).is_err());
        let mut cache=open(3,budget).unwrap();
        let hint=cache.blackchpok_inventory(3).unwrap().blackchpok_encode();
        assert_eq!(BlackChpokChunkInventory::blackchpok_decode(&hint,&manifest).unwrap().blackchpok_missing(&manifest).unwrap(),vec![0]);
        let mut malformed=hint;malformed[63]=128;
        assert!(BlackChpokChunkInventory::blackchpok_decode(&malformed,&manifest).is_err());
        let mut assembly=BlackChpokChunkAssembly::blackchpok_new(manifest.clone(),scope,
            BlackChpokClassification::Synthetic,3,body.len()+BLACKCHPOK_CHUNK_BYTES,&public,&sig).unwrap();
        cache.blackchpok_restore(&mut assembly,3).unwrap();
        assert_eq!(assembly.blackchpok_progress().cached_bytes,4);
        cache.blackchpok_store(0,&body[..BLACKCHPOK_CHUNK_BYTES],3).unwrap();
        cache.blackchpok_restore(&mut assembly,3).unwrap();
        assert_eq!(assembly.blackchpok_finish(3).unwrap(),body);
        drop(cache);
        let path=root.0.join("blackchpok_review_0000000000000001.bin");
        let mut record=fs::read(&path).unwrap();*record.last_mut().unwrap()^=1;fs::write(path,record).unwrap();
        assert!(open(4,budget).is_err());
    }
}

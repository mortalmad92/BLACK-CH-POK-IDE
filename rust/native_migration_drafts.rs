//! Private inert draft store for a pinned local migration pass.
//! No generated code is executed, compiled, copied into the product, or
//! counted as an accepted migration. The checksum detects accidental
//! corruption only; this is a cooperative trusted-profile store.
#![forbid(unsafe_code)]
use crate::{native_migration::Source,native_local_model::Completion,
    native_queue::{WriterLease,plain_file,checksum},native_durable::sync_directory};
use std::{fs::{self,File,OpenOptions},io::{self,Read,Write},path::{Path,PathBuf}};

const MAX_MANIFEST:usize=64*1024*1024;
const MAX_DRAFT:usize=4*1024*1024;
fn invalid()->io::Error{io::Error::new(io::ErrorKind::InvalidData,"Migration draft evidence invalid or incomplete")}
fn oid(s:&str)->bool{matches!(s.len(),40|64)&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn write_new(path:&Path,data:&[u8])->io::Result<()>{
    let mut opts=OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut f=opts.open(path)?;f.write_all(data)?;f.sync_all()?;drop(f);
    sync_directory(path.parent().ok_or_else(invalid)?)
}
fn read(path:&Path,max:usize)->io::Result<Option<Vec<u8>>>{
    if !plain_file(path)?{return Ok(None);}
    let mut bytes=Vec::new();File::open(path)?.take(max as u64+1).read_to_end(&mut bytes)?;
    if bytes.len()>max{return Err(invalid());}Ok(Some(bytes))
}
fn directory(path:&Path)->io::Result<()>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_dir()||m.file_type().is_symlink(){return Err(invalid());}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes()&0x400!=0{return Err(invalid());}
    }
    Ok(())
}
fn create_directory(path:&Path)->io::Result<()>{
    let mut builder=fs::DirBuilder::new();
    #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
    match builder.create(path){
        Ok(())=>sync_directory(path.parent().ok_or_else(invalid)?)?,
        Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>(),
        Err(e)=>return Err(e),
    }
    directory(path)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Status{Pending,VerifiedDraft,ReviewRequired}
pub struct Store{root:PathBuf,sources:Vec<Source>,_lease:WriterLease}
impl Store{
    /// The trusted caller validates the pinned Git revision and blob list.
    /// A different inventory for the same revision is a hard error.
    pub fn open(profile:&Path,revision:&str,sources:&[Source])->io::Result<Self>{
        if !oid(revision)||sources.is_empty(){return Err(invalid());}
        let profile=fs::canonicalize(profile)?;directory(&profile)?;
        let _lease=WriterLease::acquire_named(&profile,"native-migration-drafts.writer")?;
        let root=profile.join(format!("native-drafts-{revision}"));create_directory(&root)?;
        let mut manifest=format!("BC-DRAFTS-1\n{revision}\n").into_bytes();
        let mut previous=None;
        for s in sources{
            if !oid(&s.blob)||s.blob.len()!=revision.len()||s.path.is_empty()
                ||s.path.chars().any(char::is_control)||!s.path.ends_with(".py")
                ||previous.is_some_and(|p:&str|p>=s.path.as_str()){return Err(invalid());}
            previous=Some(s.path.as_str());
            manifest.extend_from_slice(format!("{}\t{}\n",s.blob,s.path).as_bytes());
            if manifest.len()>MAX_MANIFEST{return Err(invalid());}
        }
        let path=root.join("inventory.tsv");
        match read(&path,MAX_MANIFEST)?{
            Some(existing) if existing!=manifest=>return Err(invalid()),
            Some(_)=>(),
            None=>{
                // Do not attach a new inventory to an orphaned nonempty run.
                if fs::read_dir(&root)?.next().is_some(){return Err(invalid());}
                write_new(&path,&manifest)?;
            }
        }
        Ok(Self{root,sources:sources.to_vec(),_lease})
    }
    pub fn root(&self)->&Path{&self.root}
    fn paths(&self,index:usize)->io::Result<(PathBuf,PathBuf,PathBuf)>{
        let s=self.sources.get(index).ok_or_else(invalid)?;
        let base=format!("{index:06}-{}",s.blob);
        Ok((self.root.join(format!("{base}.pending")),self.root.join(format!("{base}.rs.txt")),
            self.root.join(format!("{base}.receipt"))))
    }
    fn identity(&self,index:usize)->io::Result<String>{
        let s=self.sources.get(index).ok_or_else(invalid)?;
        Ok(format!("BC-DRAFT-1\n{}\t{}\n",s.blob,s.path))
    }
    pub fn status(&self,index:usize)->io::Result<Status>{
        let (pending,draft,receipt)=self.paths(index)?;
        let identity=self.identity(index)?;
        let p=read(&pending,32768)?;
        let d=read(&draft,MAX_DRAFT)?;
        let r=read(&receipt,65536)?;
        match (p,d,r){
            (None,None,None)=>Ok(Status::Pending),
            (Some(p),Some(d),Some(r))=>{
                if p!=identity.as_bytes(){return Ok(Status::ReviewRequired);}
                let prefix=format!("{identity}{}\t{:016x}\t",d.len(),checksum(&d));
                let Ok(receipt)=std::str::from_utf8(&r) else{return Ok(Status::ReviewRequired);};
                let Some(tail)=receipt.strip_prefix(&prefix).and_then(|t|t.strip_suffix('\n')) else{return Ok(Status::ReviewRequired);};
                let parts:Vec<_>=tail.split('\t').collect();
                let valid=parts.len()==3&&parts.iter().all(|x|x.parse::<u32>().ok().is_some_and(|n|n>0))
                    &&parts[1].parse::<u32>().unwrap()<=parts[2].parse::<u32>().unwrap();
                Ok(if valid&&!d.is_empty(){Status::VerifiedDraft}else{Status::ReviewRequired})
            },
            _=>Ok(Status::ReviewRequired),
        }
    }
    /// Exact stored draft only; no compiler receives an incomplete result.
    pub fn verified_draft(&self,index:usize)->io::Result<String>{
        if self.status(index)?!=Status::VerifiedDraft{return Err(invalid());}
        let (_,draft,_)=self.paths(index)?;
        String::from_utf8(read(&draft,MAX_DRAFT)?.ok_or_else(invalid)?).map_err(|_|invalid())
    }
    fn compile_path(&self,index:usize,image:&str)->io::Result<PathBuf>{
        let (_,draft,_)=self.paths(index)?;
        let id=image.strip_prefix("sha256:").ok_or_else(invalid)?;
        if id.len()!=64||!id.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err(invalid());}
        Ok(draft.with_extension(format!("compile-{id}.receipt")))
    }
    pub fn compile_receipt(&self,index:usize,image:&str)->io::Result<Option<crate::native_migration_compiler::Receipt>>{
        let source=self.verified_draft(index)?;
        read(&self.compile_path(index,image)?,65536)?.map(|raw|
            crate::native_migration_compiler::Receipt::decode(&raw,&source,image).map_err(|_|invalid())).transpose()
    }
    pub fn save_compile_receipt(&self,index:usize,receipt:&crate::native_migration_compiler::Receipt)->io::Result<()>{
        use crate::native_migration_compiler::{Receipt,State};
        let source=self.verified_draft(index)?;
        if receipt.state==State::Blocked{return Err(invalid());}
        let raw=receipt.encode();
        Receipt::decode(raw.as_bytes(),&source,&receipt.image).map_err(|_|invalid())?;
        write_new(&self.compile_path(index,&receipt.image)?,raw.as_bytes())?;
        if self.compile_receipt(index,&receipt.image)?.as_ref()!=Some(receipt){return Err(invalid());}
        Ok(())
    }
    /// Persist intent before inference. An interrupted task is not
    /// automatically retried or mistaken for a verified draft.
    pub fn begin(&self,index:usize)->io::Result<()>{
        if self.status(index)?!=Status::Pending{return Err(invalid());}
        let (pending,_,_)=self.paths(index)?;
        write_new(&pending,self.identity(index)?.as_bytes())
    }
    /// Commit inert bytes only. A complete receipt identifies the exact
    /// inventory row and local result bytes, not behavioral parity.
    pub fn finish(&self,index:usize,result:&Completion)->io::Result<()>{
        let (pending,draft,receipt)=self.paths(index)?;
        let identity=self.identity(index)?;
        if read(&pending,32768)?.as_deref()!=Some(identity.as_bytes())||plain_file(&draft)?||plain_file(&receipt)?
            ||result.text.trim().is_empty()||result.text.len()>MAX_DRAFT||result.text.contains('\0')
            ||result.prompt_tokens==0||result.generated_tokens==0||result.generated_tokens>result.output_budget{
            return Err(invalid());
        }
        write_new(&draft,result.text.as_bytes())?;
        if read(&draft,MAX_DRAFT)?.as_deref()!=Some(result.text.as_bytes()){return Err(invalid());}
        let evidence=format!("{identity}{}\t{:016x}\t{}\t{}\t{}\n",result.text.len(),checksum(result.text.as_bytes()),
            result.prompt_tokens,result.generated_tokens,result.output_budget);
        write_new(&receipt,evidence.as_bytes())?;
        if self.status(index)?!=Status::VerifiedDraft{return Err(invalid());}
        Ok(())
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::atomic::{AtomicUsize,Ordering};
    struct Temp(PathBuf);
    impl Temp{fn new()->Self{
        static N:AtomicUsize=AtomicUsize::new(0);
        let p=std::env::temp_dir().join(format!("chpok-drafts-{}-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),N.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();Self(p)
    }}
    impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    fn sources()->Vec<Source>{vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}]}
    #[test]
    fn drafts_resume_without_overwriting_and_partial_intent_is_fenced(){
        let p=Temp::new();let rev="c".repeat(40);let src=sources();
        let s=Store::open(&p.0,&rev,&src).unwrap();
        assert_eq!(s.status(0).unwrap(),Status::Pending);
        assert!(Store::open(&p.0,&rev,&src).is_err());
        s.begin(0).unwrap();s.finish(0,&Completion{text:"fn f() {}".into(),prompt_tokens:3,generated_tokens:5,output_budget:100}).unwrap();
        s.begin(1).unwrap();drop(s);
        let s=Store::open(&p.0,&rev,&src).unwrap();
        assert_eq!(s.status(0).unwrap(),Status::VerifiedDraft);
        assert_eq!(s.status(1).unwrap(),Status::ReviewRequired);
        assert!(s.begin(0).is_err());assert!(s.begin(1).is_err());
        let (_,draft,_)=s.paths(0).unwrap();fs::write(draft,b"changed").unwrap();
        assert_eq!(s.status(0).unwrap(),Status::ReviewRequired);
    }
    #[test]
    fn inventory_mismatch_and_orphan_directory_are_refused(){
        let p=Temp::new();let rev="c".repeat(40);let mut src=sources();
        drop(Store::open(&p.0,&rev,&src).unwrap());
        src[0].blob="d".repeat(40);assert!(Store::open(&p.0,&rev,&src).is_err());
        let rev="e".repeat(40);let root=p.0.join(format!("native-drafts-{rev}"));
        fs::create_dir(&root).unwrap();fs::write(root.join("orphan.rs.txt"),b"orphan").unwrap();
        assert!(Store::open(&p.0,&rev,&src).is_err());
    }
}

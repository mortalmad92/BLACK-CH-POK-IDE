//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RUNTIME-BUNDLE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Exact externally pinned flat runtime inventory and model verification, no execution.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: Historical STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8 runtime bridge admission, strengthened to complete inventory.
#![forbid(unsafe_code)]
use crate::{blackchpok_os_sha256::{blackchpok_sha256,blackchpok_sha256_cancellable,blackchpok_hash_stop,blackchpok_parse_sha256},
    blackchpok_verification::{blackchpok_open_read,blackchpok_single_link,blackchpok_linked,blackchpok_same_revision}};
use std::{collections::{BTreeMap,BTreeSet},fs::{self,File},io::{self,Read},path::{Path,PathBuf},sync::atomic::AtomicBool};
const BLACKCHPOK_MANIFEST:&str="blackchpok_runtime.sha256";
#[cfg(windows)]
const BLACKCHPOK_BRIDGE:&str="blackchpok_native_bridge.dll";
#[cfg(target_os="macos")]
const BLACKCHPOK_BRIDGE:&str="libblackchpok_native_bridge.dylib";
#[cfg(not(any(windows,target_os="macos")))]
const BLACKCHPOK_BRIDGE:&str="libblackchpok_native_bridge.so";
const BLACKCHPOK_MAX_FILES:usize=64;
const BLACKCHPOK_MAX_MANIFEST:u64=65536;
fn blackchpok_invalid()->io::Error{io::ErrorKind::InvalidData.into()}
fn blackchpok_denied()->io::Error{io::ErrorKind::PermissionDenied.into()}
fn blackchpok_name(name:&str)->bool{
    // Single statically linked bridge only. No additional loadable library,
    // nested directory, alternate stream, device name or backend plugin.
    name==BLACKCHPOK_BRIDGE||(name.len()<=128&&name.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||matches!(b,b'_'|b'-'|b'.'))
        &&["license","notice","readme","provenance"].iter().any(|p|name.starts_with(p))
        &&(name.ends_with(".txt")||name.ends_with(".md")))
}
fn blackchpok_manifest(raw:&str)->io::Result<BTreeMap<String,[u8;32]>>{
    if raw.is_empty()||!raw.ends_with('\n'){return Err(blackchpok_invalid());}
    let mut files=BTreeMap::new();
    for line in raw.lines(){
        let (digest,name)=line.split_once("  ").ok_or_else(blackchpok_invalid)?;
        if !blackchpok_name(name)||files.len()>=BLACKCHPOK_MAX_FILES{return Err(blackchpok_invalid());}
        let digest=blackchpok_parse_sha256(digest).ok_or_else(blackchpok_invalid)?;
        if files.insert(name.to_owned(),digest).is_some(){return Err(blackchpok_invalid());}
    }
    if !files.contains_key(BLACKCHPOK_BRIDGE){return Err(blackchpok_invalid());}
    Ok(files)
}
fn blackchpok_inventory(root:&Path)->io::Result<BTreeSet<String>>{
    let meta=fs::symlink_metadata(root)?;
    if !meta.is_dir()||blackchpok_linked(&meta)||root.canonicalize()?!=root{return Err(blackchpok_denied());}
    let mut names=BTreeSet::new();
    for entry in fs::read_dir(root)?{
        let entry=entry?;
        let name=entry.file_name().into_string().map_err(|_|blackchpok_invalid())?;
        let meta=fs::symlink_metadata(entry.path())?;
        if !meta.is_file()||blackchpok_linked(&meta)||names.len()>BLACKCHPOK_MAX_FILES
            ||(name!=BLACKCHPOK_MANIFEST&&!blackchpok_name(&name))||!names.insert(name){
            return Err(blackchpok_denied());
        }
    }
    Ok(names)
}
pub(crate) fn blackchpok_open_exact(path:&Path,max:u64)->io::Result<File>{
    let before=fs::symlink_metadata(path)?;
    if !before.is_file()||blackchpok_linked(&before)||before.len()==0||before.len()>max{
        return Err(blackchpok_denied());
    }
    let file=blackchpok_open_read(path)?;
    if !blackchpok_single_link(&file)?||!blackchpok_same_revision(&before,&file.metadata()?){
        return Err(blackchpok_denied());
    }
    Ok(file)
}
pub(crate) fn blackchpok_check_digest(file:&mut File,path:&Path,expected:[u8;32],stop:Option<&AtomicBool>)->io::Result<()>{
    let before=file.metadata()?;
    let actual=match stop{Some(stop)=>blackchpok_sha256_cancellable(file,stop)?,None=>blackchpok_sha256(file)?};
    if actual!=expected{return Err(blackchpok_invalid());}
    if !blackchpok_single_link(file)?||!blackchpok_same_revision(&before,&file.metadata()?)
        ||!blackchpok_same_revision(&before,&fs::symlink_metadata(path)?){
        return Err(blackchpok_denied());
    }
    Ok(())
}
pub(crate) struct BlackChpokVerifiedBundle{
    root:PathBuf,digest:[u8;32],files:BTreeMap<String,([u8;32],File,fs::Metadata)>,manifest:File,
    manifest_revision:fs::Metadata,
    #[cfg(windows)]
    root_identity:crate::blackchpok_verification::BlackChpokWindowsRootIdentity,
}
impl BlackChpokVerifiedBundle{
    pub(crate) fn blackchpok_count(&self)->usize{self.files.len()}
    pub(crate) fn blackchpok_digest(&self)->[u8;32]{self.digest}
    pub(crate) fn blackchpok_bridge(&self)->PathBuf{self.root.join(BLACKCHPOK_BRIDGE)}
    // Bind the displayed binary identity and size to the checked revision.
    // Neither the manifest nor this observation grants execution authority.
    fn blackchpok_bridge_observation(&self)->io::Result<([u8;32],u64)>{
        let (digest,file,revision)=self.files.get(BLACKCHPOK_BRIDGE).ok_or_else(blackchpok_invalid)?;
        if !blackchpok_single_link(file)?||!blackchpok_same_revision(revision,&file.metadata()?)
            ||!blackchpok_same_revision(revision,&fs::symlink_metadata(self.blackchpok_bridge())?){
            return Err(blackchpok_denied());
        }
        Ok((*digest,revision.len()))
    }
    pub(crate) fn blackchpok_root(&self)->&Path{&self.root}
    // Cheap retained-revision check after a potentially long GGUF hash.
    // Windows read handles fence cooperating writers; on Unix metadata
    // checks are observational, not hostile-storage attestation.
    pub(crate) fn blackchpok_check_inventory_revision(&self,stop:Option<&AtomicBool>)->io::Result<()>{
        if let Some(stop)=stop{blackchpok_hash_stop(stop)?;}
        #[cfg(windows)]
        self.root_identity.blackchpok_verify(&self.root)?;
        let expected=self.files.keys().cloned().chain(Some(BLACKCHPOK_MANIFEST.to_owned())).collect::<BTreeSet<_>>();
        if blackchpok_inventory(&self.root)?!=expected{return Err(blackchpok_invalid());}
        let check=|name:&str,file:&File,revision:&fs::Metadata|->io::Result<()>{
            if let Some(stop)=stop{blackchpok_hash_stop(stop)?;}
            let path=fs::symlink_metadata(self.root.join(name))?;
            if blackchpok_linked(&path)||!blackchpok_single_link(file)?
                ||!blackchpok_same_revision(revision,&file.metadata()?)
                ||!blackchpok_same_revision(revision,&path){return Err(blackchpok_denied());}
            Ok(())
        };
        check(BLACKCHPOK_MANIFEST,&self.manifest,&self.manifest_revision)?;
        for (name,(_,file,revision)) in &self.files{check(name,file,revision)?;}
        if blackchpok_inventory(&self.root)?!=expected{return Err(blackchpok_invalid());}
        #[cfg(windows)]
        self.root_identity.blackchpok_verify(&self.root)?;
        if let Some(stop)=stop{blackchpok_hash_stop(stop)?;}
        Ok(())
    }
    // Recheck the entire inventory, not just the DLL, before entering
    // the separately approved native execution boundary.
    pub(crate) fn blackchpok_recheck(&mut self)->io::Result<()>{self.blackchpok_recheck_inner(None)}
    pub(crate) fn blackchpok_recheck_cancellable(&mut self,stop:&AtomicBool)->io::Result<()>{self.blackchpok_recheck_inner(Some(stop))}
    fn blackchpok_recheck_inner(&mut self,stop:Option<&AtomicBool>)->io::Result<()>{
        self.blackchpok_check_inventory_revision(stop)?;
        blackchpok_check_digest(&mut self.manifest,&self.root.join(BLACKCHPOK_MANIFEST),self.digest,stop)?;
        for (name,(digest,file,revision)) in &mut self.files{
            if !blackchpok_same_revision(revision,&file.metadata()?){return Err(blackchpok_denied());}
            blackchpok_check_digest(file,&self.root.join(name),*digest,stop)?;
            if !blackchpok_same_revision(revision,&file.metadata()?){return Err(blackchpok_denied());}
        }
        self.blackchpok_check_inventory_revision(stop)
    }
}
/// The expected digest must originate outside the selected folder. A matching
/// inventory is integrity evidence, NOT trust, licensing or permission to load.
/// Cooperative filesystem only; Windows handles prevent normal concurrent writes.
pub(crate) fn blackchpok_verify_bundle(root:&Path,pin:&str)->io::Result<BlackChpokVerifiedBundle>{
    blackchpok_verify_bundle_inner(root,pin,None)
}
pub(crate) fn blackchpok_verify_bundle_cancellable(root:&Path,pin:&str,stop:&AtomicBool)->io::Result<BlackChpokVerifiedBundle>{
    blackchpok_verify_bundle_inner(root,pin,Some(stop))
}
fn blackchpok_verify_bundle_inner(root:&Path,pin:&str,stop:Option<&AtomicBool>)->io::Result<BlackChpokVerifiedBundle>{
    if let Some(stop)=stop{blackchpok_hash_stop(stop)?;}
    let digest=blackchpok_parse_sha256(pin).ok_or_else(blackchpok_invalid)?;
    if !root.is_absolute(){return Err(blackchpok_denied());}
    let meta=fs::symlink_metadata(root)?;
    if !meta.is_dir()||blackchpok_linked(&meta){return Err(blackchpok_denied());}
    let root=root.canonicalize()?;
    if root.parent().is_none(){return Err(blackchpok_denied());}
    #[cfg(windows)]
    let root_identity=crate::blackchpok_verification::BlackChpokWindowsRootIdentity::blackchpok_capture(&root)?;
    let path=root.join(BLACKCHPOK_MANIFEST);
    let mut manifest=blackchpok_open_exact(&path,BLACKCHPOK_MAX_MANIFEST)?;
    let manifest_revision=manifest.metadata()?;
    blackchpok_check_digest(&mut manifest,&path,digest,stop)?;
    let mut text=String::new();
    (&mut manifest).take(BLACKCHPOK_MAX_MANIFEST+1).read_to_string(&mut text)?;
    if text.len() as u64>BLACKCHPOK_MAX_MANIFEST{return Err(blackchpok_invalid());}
    if crate::blackchpok_os_sha256::blackchpok_sha256_bytes(text.as_bytes())?!=digest{return Err(blackchpok_invalid());}
    let entries=blackchpok_manifest(&text)?;
    let expected=entries.keys().cloned().chain(Some(BLACKCHPOK_MANIFEST.to_owned())).collect::<BTreeSet<_>>();
    if blackchpok_inventory(&root)?!=expected{return Err(blackchpok_invalid());}
    let mut files=BTreeMap::new();
    for (name,digest) in entries{
        let path=root.join(&name);
        let max=if name==BLACKCHPOK_BRIDGE{1024*1024*1024}else{4*1024*1024};
        let mut file=blackchpok_open_exact(&path,max)?;
        let revision=file.metadata()?;
        blackchpok_check_digest(&mut file,&path,digest,stop)?;
        if !blackchpok_same_revision(&revision,&file.metadata()?){return Err(blackchpok_denied());}
        files.insert(name,(digest,file,revision));
    }
    blackchpok_check_digest(&mut manifest,&root.join(BLACKCHPOK_MANIFEST),digest,stop)?;
    let bundle=BlackChpokVerifiedBundle{root,digest,files,manifest,manifest_revision,
        #[cfg(windows)]
        root_identity,
    };
    bundle.blackchpok_check_inventory_revision(stop)?;
    Ok(bundle)
}
pub(crate) struct BlackChpokVerifiedModel{path:PathBuf,digest:[u8;32],file:File,revision:fs::Metadata}
impl BlackChpokVerifiedModel{
    pub(crate) fn blackchpok_path(&self)->&Path{&self.path}
    pub(crate) fn blackchpok_digest(&self)->[u8;32]{self.digest}
    pub(crate) fn blackchpok_check_revision(&self)->io::Result<()>{
        if !blackchpok_single_link(&self.file)?||
            !blackchpok_same_revision(&self.revision,&self.file.metadata()?)||
            !blackchpok_same_revision(&self.revision,&fs::symlink_metadata(&self.path)?){
            return Err(blackchpok_denied());
        }
        Ok(())
    }
    pub(crate) fn blackchpok_recheck(&mut self)->io::Result<()>{self.blackchpok_recheck_inner(None)}
    pub(crate) fn blackchpok_recheck_cancellable(&mut self,stop:&AtomicBool)->io::Result<()>{self.blackchpok_recheck_inner(Some(stop))}
    fn blackchpok_recheck_inner(&mut self,stop:Option<&AtomicBool>)->io::Result<()>{
        if let Some(stop)=stop{blackchpok_hash_stop(stop)?;}
        self.blackchpok_check_revision()?;
        blackchpok_check_digest(&mut self.file,&self.path,self.digest,stop)?;
        self.blackchpok_check_revision()
    }
    /// Reuse the exact digest-verified open file for layout inspection.
    /// Avoid hashing multi-GB weights twice during Model Hub inspection.
    /// This remains a cooperative-filesystem revision check, not hostile
    /// storage attestation; native loading requires independent admission.
    pub(crate) fn blackchpok_inspect_layout(&mut self)->io::Result<crate::blackchpok_gguf::BlackChpokTensorLayout>{
        self.blackchpok_check_revision()?;
        let result=crate::blackchpok_gguf::blackchpok_inspect_open_layout(&mut self.file,self.revision.len());
        self.blackchpok_check_revision()?;
        result
    }
}
pub(crate) fn blackchpok_verify_model(path:&Path,pin:&str)->io::Result<BlackChpokVerifiedModel>{
    blackchpok_verify_model_inner(path,pin,None)
}
pub(crate) fn blackchpok_verify_model_cancellable(path:&Path,pin:&str,stop:&AtomicBool)->io::Result<BlackChpokVerifiedModel>{
    blackchpok_verify_model_inner(path,pin,Some(stop))
}
fn blackchpok_verify_model_inner(path:&Path,pin:&str,stop:Option<&AtomicBool>)->io::Result<BlackChpokVerifiedModel>{
    if let Some(stop)=stop{blackchpok_hash_stop(stop)?;}
    let digest=blackchpok_parse_sha256(pin).ok_or_else(blackchpok_invalid)?;
    if !path.is_absolute()||!path.extension().is_some_and(|e|e.eq_ignore_ascii_case("gguf")){return Err(blackchpok_denied());}
    let before=fs::symlink_metadata(path)?;
    if blackchpok_linked(&before){return Err(blackchpok_denied());}
    let path=path.canonicalize()?;
    let mut file=blackchpok_open_exact(&path,1024u64*1024*1024*1024)?;
    let revision=file.metadata()?;
    blackchpok_check_digest(&mut file,&path,digest,stop)?;
    let selected=BlackChpokVerifiedModel{path,digest,file,revision};
    selected.blackchpok_check_revision()?;
    Ok(selected)
}
/// Combined review only. Both independently supplied pins are required;
/// neither matching hashes nor geometry is a native execution admission.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokV5PairReview{
    pub(crate) bundle_files:usize,
    pub(crate) bundle_digest:[u8;32],
    pub(crate) model_digest:[u8;32],
    pub(crate) bridge_digest:[u8;32],
    pub(crate) bridge_bytes:u64,
    pub(crate) model_bytes:u64,
    pub(crate) budget:crate::blackchpok_native_profile::BlackChpokV5Budget,
    pub(crate) memory:crate::blackchpok_host_memory::BlackChpokHostMemory,
    pub(crate) generation_context:crate::blackchpok_native_profile::BlackChpokV5ContextEstimate,
    pub(crate) embedding_context:crate::blackchpok_native_profile::BlackChpokV5ContextEstimate,
}
pub(crate) fn blackchpok_review_v5_pair(root:&Path,bundle_pin:&str,path:&Path,model_pin:&str)
    ->io::Result<BlackChpokV5PairReview>{
    blackchpok_review_v5_pair_cancellable(root,bundle_pin,path,model_pin,&AtomicBool::new(false))
}
pub(crate) fn blackchpok_review_v5_pair_cancellable(root:&Path,bundle_pin:&str,path:&Path,model_pin:&str,stop:&AtomicBool)
    ->io::Result<BlackChpokV5PairReview>{
    let (bundle,mut model)=blackchpok_verify_v5_pair_cancellable(root,bundle_pin,path,model_pin,stop)?;
    if model.blackchpok_path().starts_with(bundle.blackchpok_root()){return Err(blackchpok_denied());}
    let layout=model.blackchpok_inspect_layout()?;
    let budget=crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&layout,
        crate::blackchpok_native_profile::BLACKCHPOK_V5_REVIEW_CONTEXT).map_err(|_|blackchpok_invalid())?;
    // Same verified layout, one host observation after the expensive hash.
    // Do not reuse a previous inspection's RAM or treat this as admission.
    let memory=crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect();
    let generation_context=crate::blackchpok_native_profile::blackchpok_v5_context_estimate(&layout,memory.available_bytes,false);
    let embedding_context=crate::blackchpok_native_profile::blackchpok_v5_context_estimate(&layout,memory.available_bytes,true);
    blackchpok_hash_stop(stop)?;
    let (bridge_digest,bridge_bytes)=bundle.blackchpok_bridge_observation()?;
    model.blackchpok_check_revision()?;
    bundle.blackchpok_check_inventory_revision(Some(stop))?;
    blackchpok_hash_stop(stop)?;
    Ok(BlackChpokV5PairReview{bundle_files:bundle.blackchpok_count(),bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),
        bridge_digest,bridge_bytes,model_bytes:model.revision.len(),budget,memory,generation_context,embedding_context})
}
/// Fresh pinned handles for review or independently authorized host
/// admission. This function never confers native execution authority.
pub(crate) fn blackchpok_verify_v5_pair_cancellable(root:&Path,bundle_pin:&str,path:&Path,model_pin:&str,stop:&AtomicBool)
    ->io::Result<(BlackChpokVerifiedBundle,BlackChpokVerifiedModel)>{
    let bundle=blackchpok_verify_bundle_cancellable(root,bundle_pin,stop)?;
    let model=blackchpok_verify_model_cancellable(path,model_pin,stop)?;
    if model.blackchpok_path().starts_with(bundle.blackchpok_root()){return Err(blackchpok_denied());}
    bundle.blackchpok_check_inventory_revision(Some(stop))?;
    model.blackchpok_check_revision()?;
    blackchpok_hash_stop(stop)?;
    Ok((bundle,model))
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    use crate::blackchpok_os_sha256::blackchpok_hex_sha256;
    struct BlackChpokTemp(PathBuf);
    impl BlackChpokTemp{
        fn blackchpok_new()->Self{
            let p=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_bundle_{}_{}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir(&p).unwrap();Self(p)
        }
    }
    impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    fn blackchpok_digest(path:&Path)->String{blackchpok_hex_sha256(blackchpok_sha256(&mut File::open(path).unwrap()).unwrap())}
    fn blackchpok_fixture()->(BlackChpokTemp,String){
        let root=BlackChpokTemp::blackchpok_new();
        let bridge=root.0.join(BLACKCHPOK_BRIDGE);fs::write(&bridge,b"abc").unwrap();
        assert_eq!(blackchpok_digest(&bridge),"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let notice=root.0.join("license.txt");fs::write(&notice,b"fixture only").unwrap();
        let manifest=root.0.join(BLACKCHPOK_MANIFEST);
        fs::write(&manifest,format!("{}  {}\n{}  license.txt\n",blackchpok_digest(&bridge),BLACKCHPOK_BRIDGE,blackchpok_digest(&notice))).unwrap();
        let pin=blackchpok_digest(&manifest);(root,pin)
    }
    #[test]
    fn blackchpok_v5_pair_requires_both_pins_and_exact_budget(){
        let (root,pin)=blackchpok_fixture();
        let outside=BlackChpokTemp::blackchpok_new();
        let model=outside.0.join("model.gguf");
        fs::write(&model,crate::blackchpok_gguf::blackchpok_tests::blackchpok_review_fixture_bytes()).unwrap();
        let model_pin=blackchpok_digest(&model);
        let result=blackchpok_review_v5_pair(&root.0,&pin,&model,&model_pin).unwrap();
        let layout=crate::blackchpok_gguf::blackchpok_inspect_layout(&model).unwrap();
        assert_eq!(result.bundle_files,2);
        assert_eq!(blackchpok_hex_sha256(result.bundle_digest),pin);
        assert_eq!(blackchpok_hex_sha256(result.model_digest),model_pin);
        assert_eq!(blackchpok_hex_sha256(result.bridge_digest),blackchpok_digest(&root.0.join(BLACKCHPOK_BRIDGE)));
        assert_eq!(result.bridge_bytes,3);
        assert_eq!(result.model_bytes,fs::metadata(&model).unwrap().len());
        assert_ne!(result.bridge_digest,result.bundle_digest);
        let stop=AtomicBool::new(true);
        assert!(matches!(blackchpok_verify_v5_pair_cancellable(&root.0,&pin,&model,&model_pin,&stop),
            Err(e) if e.kind()==io::ErrorKind::Interrupted));
        stop.store(false,std::sync::atomic::Ordering::Release);
        let (mut checked_bundle,mut checked_model)=blackchpok_verify_v5_pair_cancellable(&root.0,&pin,&model,&model_pin,&stop).unwrap();
        stop.store(true,std::sync::atomic::Ordering::Release);
        assert_eq!(checked_bundle.blackchpok_recheck_cancellable(&stop).unwrap_err().kind(),io::ErrorKind::Interrupted);
        assert_eq!(checked_model.blackchpok_recheck_cancellable(&stop).unwrap_err().kind(),io::ErrorKind::Interrupted);
        drop((checked_bundle,checked_model));
        assert_eq!(result.generation_context,crate::blackchpok_native_profile::blackchpok_v5_context_estimate(&layout,result.memory.available_bytes,false));
        assert_eq!(result.embedding_context,crate::blackchpok_native_profile::blackchpok_v5_context_estimate(&layout,result.memory.available_bytes,true));
        assert_eq!(result.budget.context,2048);
        assert_eq!(result.budget.kv_bytes,402653184);
        assert_eq!(result.budget.generation_bytes,layout.tensor_data_bytes+402653184+2*1024*1024*1024);
        assert_eq!(result.budget.embedding_bytes,result.budget.generation_bytes+805306368+2*1024*1024*1024);
        assert!(!result.budget.blackchpok_fits(result.budget.generation_bytes-1,false));
        assert!(result.budget.blackchpok_fits(result.budget.generation_bytes,false));
        assert!(!result.budget.blackchpok_fits(result.budget.embedding_bytes-1,true));
        assert!(result.budget.blackchpok_fits(result.budget.embedding_bytes,true));
        assert!(crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&layout,511).is_err());
        assert!(crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&layout,32769).is_err());
        let mut invalid=layout.clone();invalid.metadata.split_count=Some(2);
        assert!(crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&invalid,2048).is_err());
        invalid=layout.clone();invalid.tensor_data_bytes=u64::MAX;
        assert!(crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(&invalid,2048).is_err());
        assert!(blackchpok_review_v5_pair(&root.0,&"0".repeat(64),&model,&model_pin).is_err());
        assert!(blackchpok_review_v5_pair(&root.0,&pin,&model,&"0".repeat(64)).is_err());
        fs::write(&model,b"not a model").unwrap();
        assert!(blackchpok_review_v5_pair(&root.0,&pin,&model,&model_pin).is_err());
        assert!(blackchpok_review_v5_pair(&root.0,&pin,&model,&blackchpok_digest(&model)).is_err());
    }
    #[test]
    fn blackchpok_complete_inventory_and_external_pin(){
        let (root,pin)=blackchpok_fixture();
        let mut bundle=blackchpok_verify_bundle(&root.0,&pin).unwrap();
        assert_eq!(bundle.blackchpok_count(),2);bundle.blackchpok_recheck().unwrap();drop(bundle);
        assert!(blackchpok_verify_bundle(&root.0,&"0".repeat(64)).is_err());
        fs::write(root.0.join("extra.dll"),b"extra").unwrap();
        assert!(blackchpok_verify_bundle(&root.0,&pin).is_err());
        fs::remove_file(root.0.join("extra.dll")).unwrap();
        fs::write(root.0.join("license.txt"),b"changed").unwrap();
        assert!(blackchpok_verify_bundle(&root.0,&pin).is_err());
    }
    #[test]
    fn blackchpok_pair_review_rejects_late_inventory_addition(){
        let (root,pin)=blackchpok_fixture();
        let bundle=blackchpok_verify_bundle(&root.0,&pin).unwrap();
        bundle.blackchpok_check_inventory_revision(None).unwrap();
        fs::write(root.0.join("notice_extra.txt"),b"not admitted").unwrap();
        assert!(bundle.blackchpok_check_inventory_revision(None).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_pair_review_rejects_late_notice_or_manifest_change(){
        for name in ["license.txt",BLACKCHPOK_MANIFEST]{
            let (root,pin)=blackchpok_fixture();
            let mut bundle=blackchpok_verify_bundle(&root.0,&pin).unwrap();
            fs::write(root.0.join(name),b"changed while hashing model").unwrap();
            assert!(bundle.blackchpok_check_inventory_revision(None).is_err());
            assert!(bundle.blackchpok_recheck().is_err());
        }
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_bridge_review_rejects_changed_retained_revision(){
        let (root,pin)=blackchpok_fixture();
        let mut bundle=blackchpok_verify_bundle(&root.0,&pin).unwrap();
        assert_eq!(bundle.blackchpok_bridge_observation().unwrap().1,3);
        fs::write(root.0.join(BLACKCHPOK_BRIDGE),b"changed bridge").unwrap();
        assert!(bundle.blackchpok_bridge_observation().is_err());
        assert!(bundle.blackchpok_recheck().is_err());
    }
    #[test]
    fn blackchpok_alias_duplicate_missing_and_model_identity(){
        let (root,pin)=blackchpok_fixture();
        let outside=BlackChpokTemp::blackchpok_new();
        fs::hard_link(root.0.join(BLACKCHPOK_BRIDGE),outside.0.join("alias")).unwrap();
        assert!(blackchpok_verify_bundle(&root.0,&pin).is_err());
        fs::remove_file(outside.0.join("alias")).unwrap();
        fs::remove_file(root.0.join("license.txt")).unwrap();
        assert!(blackchpok_verify_bundle(&root.0,&pin).is_err());
        let digest="0".repeat(64);
        for name in ["../outside.dll","license.txt:stream","LICENSE.TXT","ggml-cpu.dll"]{
            assert!(blackchpok_manifest(&format!("{digest}  {BLACKCHPOK_BRIDGE}\n{digest}  {name}\n")).is_err());
        }
        assert!(blackchpok_manifest(&format!("{digest}  {BLACKCHPOK_BRIDGE}\n{digest}  {BLACKCHPOK_BRIDGE}\n")).is_err());
        let model=outside.0.join("model.gguf");fs::write(&model,b"model fixture").unwrap();
        let model_pin=blackchpok_digest(&model);
        assert!(blackchpok_verify_model(&model,&digest).is_err());
        let mut selected=blackchpok_verify_model(&model,&model_pin).unwrap();selected.blackchpok_recheck().unwrap();
    }
}

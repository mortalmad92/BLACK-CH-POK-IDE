//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! Independently admitted host profile -> retained Engine V5/Guardian -> IDE Start.
//! The trusted executable embeds only independently reviewed exact profile pins.
//! Model Hub, CLI arguments, environment and workspace data never confer authority.
//! HANDOFF: docs/blackchpok_handoff.md
#![deny(unsafe_op_in_unsafe_fn)]
use std::{collections::{BTreeMap,BTreeSet},io,path::{Path,PathBuf}};
use crate::blackchpok_os_sha256::blackchpok_parse_sha256;
const BLACKCHPOK_ADMISSION_MAX:usize=32768;
const BLACKCHPOK_ADMISSION_PINS:&str=include_str!("blackchpok_host_admission_pins.txt");
fn blackchpok_invalid()->io::Error{io::ErrorKind::InvalidData.into()}
fn blackchpok_denied()->io::Error{io::ErrorKind::PermissionDenied.into()}
fn blackchpok_pin(s:&str)->io::Result<[u8;32]>{
    blackchpok_parse_sha256(s).filter(|p|*p!=[0;32]).ok_or_else(blackchpok_invalid)
}
fn blackchpok_authorized_digest(pins:&str,digest:[u8;32])->io::Result<()>{
    let mut seen=BTreeSet::new();
    for line in pins.lines(){
        if line.is_empty()||line.starts_with('#'){continue;}
        if seen.len()>=64||!seen.insert(blackchpok_pin(line)?){return Err(blackchpok_invalid());}
    }
    if !seen.contains(&digest){return Err(blackchpok_denied());}
    Ok(())
}
#[derive(Debug)]
struct BlackChpokCompilerAdmission{
    root:PathBuf,sysroot:PathBuf,scratch:PathBuf,rustc_pin:[u8;32],profile:String,
}
#[derive(Debug)]
struct BlackChpokHostAdmission{
    workspace:PathBuf,queue:PathBuf,chat:String,bundle:PathBuf,bundle_pin:String,
    model:PathBuf,model_pin:String,alternates:Vec<(PathBuf,String)>,ram:u64,context:u32,embeddings:bool,
    compiler:Option<BlackChpokCompilerAdmission>,
    research:Option<BlackChpokResearchAdmission>,
}
struct BlackChpokResearchAdmission{
    curl:PathBuf,pin:[u8;32],
    catalog:Option<crate::blackchpok_public_research::BlackChpokResearchSource>,
    sources:Vec<crate::blackchpok_public_research::BlackChpokResearchSource>,
}
impl std::fmt::Debug for BlackChpokResearchAdmission{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        f.debug_struct("BlackChpokResearchAdmission").field("sources",&self.sources.len()).finish_non_exhaustive()
    }
}
fn blackchpok_research_source(value:&str)->io::Result<crate::blackchpok_public_research::BlackChpokResearchSource>{
    let parts=value.split('|').collect::<Vec<_>>();
    if !matches!(parts.len(),3|4){return Err(blackchpok_invalid());}
    let ip=parts[2].parse::<std::net::Ipv4Addr>().map_err(|_|blackchpok_invalid())?;
    let source=crate::blackchpok_public_research::BlackChpokResearchSource::blackchpok_new(parts[0],parts[1],ip)?;
    if parts.len()==4{source.blackchpok_with_body_pin(blackchpok_pin(parts[3])?)}else{Ok(source)}
}
fn blackchpok_research_admission<'a>(fields:&mut BTreeMap<&'a str,&'a str>,guardian:bool)->io::Result<Option<BlackChpokResearchAdmission>>{
    let Some(curl)=fields.remove("research_curl")else{return Ok(None);};
    if !guardian{return Err(blackchpok_denied());}
    let curl=blackchpok_path(curl)?;
    let pin=blackchpok_pin(blackchpok_take(fields,"research_sha256")?)?;
    let catalog=fields.remove("research_catalog").map(blackchpok_research_source).transpose()?;
    let limit=if catalog.is_some(){32}else{3};
    let mut sources=Vec::new();
    for i in 1..=limit{
        let key=format!("research_source_{i}");
        let Some(value)=fields.remove(key.as_str())else{break;};
        let source=blackchpok_research_source(value)?;
        if sources.iter().any(|old|old==&source)||catalog.as_ref()==Some(&source){return Err(blackchpok_invalid());}
        sources.push(source);
    }
    if sources.is_empty(){return Err(blackchpok_invalid());}
    Ok(Some(BlackChpokResearchAdmission{curl,pin,catalog,sources}))
}
fn blackchpok_take<'a>(fields:&mut BTreeMap<&'a str,&'a str>,key:&str)->io::Result<&'a str>{
    fields.remove(key).ok_or_else(blackchpok_invalid)
}
fn blackchpok_path(s:&str)->io::Result<PathBuf>{
    let p=PathBuf::from(s);
    if !p.is_absolute()||p.parent().is_none()||s.len()>4096{return Err(blackchpok_invalid());}
    Ok(p)
}
impl BlackChpokHostAdmission{
    // Path and digest are selectors, never independent grants. A saved
    // digest uniquely names one entry of the exact previously pinned
    // profile. Explicit selection has no silent fallback to the default.
    fn blackchpok_select_model(&mut self,requested:Option<&Path>,remembered:Option<[u8;32]>)->io::Result<()>{
        let mut entries=std::iter::once((&self.model,&self.model_pin)).chain(
            self.alternates.iter().map(|(path,pin)|(path,pin)));
        let chosen=if let Some(path)=requested{
            entries.find(|(candidate,_)|candidate.as_path()==path)
        }else if let Some(pin)=remembered{
            entries.find(|(_,candidate)|blackchpok_parse_sha256(candidate)==Some(pin))
        }else{
            entries.next()
        }.ok_or_else(blackchpok_denied)?;
        let (path,pin)=(chosen.0.clone(),chosen.1.clone());
        self.model=path;self.model_pin=pin;
        Ok(())
    }
}
fn blackchpok_parse_admission(bytes:&[u8])->io::Result<BlackChpokHostAdmission>{
    if bytes.is_empty()||bytes.len()>BLACKCHPOK_ADMISSION_MAX||!bytes.ends_with(b"\n"){return Err(blackchpok_invalid());}
    let raw=std::str::from_utf8(bytes).map_err(|_|blackchpok_invalid())?;
    if raw.chars().any(|c|c.is_control()&&c!='\n'){return Err(blackchpok_invalid());}
    let mut lines=raw.lines();
    if lines.next()!=Some("BLACKCHPOK_AGENT_PROFILE_V1"){return Err(blackchpok_invalid());}
    let mut fields=BTreeMap::new();
    for line in lines{
        let (key,value)=line.split_once('=').ok_or_else(blackchpok_invalid)?;
        if key.is_empty()||value.is_empty()||value.trim()!=value||fields.len()>=60
            ||fields.insert(key,value).is_some(){return Err(blackchpok_invalid());}
    }
    let workspace=blackchpok_path(blackchpok_take(&mut fields,"workspace")?)?;
    let queue=blackchpok_path(blackchpok_take(&mut fields,"queue_root")?)?;
    let bundle=blackchpok_path(blackchpok_take(&mut fields,"bundle")?)?;
    let model=blackchpok_path(blackchpok_take(&mut fields,"model")?)?;
    let bundle_pin=blackchpok_take(&mut fields,"bundle_sha256")?.to_owned();
    let model_pin=blackchpok_take(&mut fields,"model_sha256")?.to_owned();
    blackchpok_pin(&bundle_pin)?;blackchpok_pin(&model_pin)?;
    let mut alternates=Vec::new();
    let mut paths=BTreeSet::from([model.to_string_lossy().to_ascii_lowercase()]);
    let mut pins=BTreeSet::from([model_pin.clone()]);
    for index in 1..=8{
        let name=format!("model_option_{index}");
        let Some(value)=fields.remove(name.as_str())else{break;};
        let (path,pin)=value.split_once('|').ok_or_else(blackchpok_invalid)?;
        let path=blackchpok_path(path)?;blackchpok_pin(pin)?;
        if !paths.insert(path.to_string_lossy().to_ascii_lowercase())||!pins.insert(pin.to_owned()){
            return Err(blackchpok_invalid());
        }
        alternates.push((path,pin.to_owned()));
    }
    let chat=blackchpok_take(&mut fields,"chat")?.to_owned();
    if chat.len()>64{return Err(blackchpok_invalid());}
    let ram=blackchpok_take(&mut fields,"ram_bytes")?.parse::<u64>().map_err(|_|blackchpok_invalid())?;
    let context=blackchpok_take(&mut fields,"context")?.parse::<u32>().map_err(|_|blackchpok_invalid())?;
    if ram==0||(context!=0&&!(512..=131072).contains(&context)){return Err(blackchpok_invalid());}
    let embeddings=match blackchpok_take(&mut fields,"embeddings")?{"0"=>false,"1"=>true,_=>return Err(blackchpok_invalid())};
    let compiler=match blackchpok_take(&mut fields,"mode")?{
        "readonly"=>None,
        "guardian"=>{
            let root=blackchpok_path(blackchpok_take(&mut fields,"compiler_root")?)?;
            let sysroot=blackchpok_path(blackchpok_take(&mut fields,"compiler_sysroot")?)?;
            let scratch=blackchpok_path(blackchpok_take(&mut fields,"compiler_scratch")?)?;
            let rustc_pin=blackchpok_pin(blackchpok_take(&mut fields,"rustc_sha256")?)?;
            let profile=blackchpok_take(&mut fields,"compiler_profile")?.to_owned();
            if !crate::blackchpok_verification_compiler::blackchpok_valid_compiler_profile(&profile){
                return Err(blackchpok_invalid());
            }
            Some(BlackChpokCompilerAdmission{root,sysroot,scratch,rustc_pin,profile})
        }
        _=>return Err(blackchpok_invalid()),
    };
    let research=blackchpok_research_admission(&mut fields,compiler.is_some())?;
    if !fields.is_empty(){return Err(blackchpok_invalid());}
    Ok(BlackChpokHostAdmission{workspace,queue,chat,bundle,bundle_pin,model,model_pin,alternates,ram,context,embeddings,compiler,research})
}
fn blackchpok_separate(a:&Path,b:&Path)->bool{
    let a=PathBuf::from(a.to_string_lossy().to_ascii_lowercase());
    let b=PathBuf::from(b.to_string_lossy().to_ascii_lowercase());
    !a.starts_with(&b)&&!b.starts_with(&a)
}

#[cfg(all(windows,target_arch="x86_64"))]
mod blackchpok_host{
    use super::*;
    use std::{fs,io::Read,sync::atomic::AtomicBool};
    use crate::{
        blackchpok_file_verification::{blackchpok_linked,blackchpok_open_exact,blackchpok_same_revision,blackchpok_single_link},
        blackchpok_os_sha256::{blackchpok_hash_stop,blackchpok_sha256_bytes},
        blackchpok_native_profile::BlackChpokV5SessionIdentity,
        blackchpok_queue::BlackChpokNativeQueue,
        blackchpok_agent_worker::BlackChpokWorkerCompiler,
        blackchpok_runtime_bundle::{BlackChpokVerifiedBundle,BlackChpokVerifiedModel},
        blackchpok_verification::{BlackChpokWorkspaceTools,BlackChpokPermissionMode},
    };
    fn blackchpok_load_admission(path:&Path,expected:Option<[u8;32]>,stop:&AtomicBool)
        ->io::Result<(BlackChpokHostAdmission,[u8;32])>{
        blackchpok_hash_stop(stop)?;
        if !path.is_absolute(){return Err(blackchpok_invalid());}
        let mut file=blackchpok_open_exact(path,BLACKCHPOK_ADMISSION_MAX as u64)?;
        let before=file.metadata()?;
        let mut bytes=Vec::new();
        (&mut file).take((BLACKCHPOK_ADMISSION_MAX+1) as u64).read_to_end(&mut bytes)?;
        if bytes.len()>BLACKCHPOK_ADMISSION_MAX||!blackchpok_same_revision(&before,&file.metadata()?)
            ||!blackchpok_same_revision(&before,&fs::symlink_metadata(path)?)||!blackchpok_single_link(&file)?{
            return Err(blackchpok_denied());
        }
        let digest=blackchpok_sha256_bytes(&bytes)?;
        // A remembered locator can narrow the trusted build's authority,
        // never expand it or silently switch to another admitted profile.
        if expected.is_some_and(|pin|pin!=digest){return Err(blackchpok_denied());}
        blackchpok_authorized_digest(BLACKCHPOK_ADMISSION_PINS,digest)?;
        blackchpok_hash_stop(stop)?;
        Ok((blackchpok_parse_admission(&bytes)?,digest))
    }
    fn blackchpok_exact_directory(path:&Path)->io::Result<()>{
        let meta=fs::symlink_metadata(path)?;
        if !meta.is_dir()||blackchpok_linked(&meta)||path.canonicalize()?!=path{
            return Err(blackchpok_denied());
        }
        Ok(())
    }
    pub(crate) struct BlackChpokPreparedHost{
        queue_root:PathBuf,queue:Option<BlackChpokNativeQueue>,workspace:PathBuf,chat:String,
        identity:BlackChpokV5SessionIdentity,ram:u64,
        bundle:BlackChpokVerifiedBundle,model:BlackChpokVerifiedModel,
        compiler:Option<BlackChpokWorkerCompiler>,
        research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,
        workspace_scope:BlackChpokWorkspaceTools,
        preference:Option<crate::blackchpok_preferences::BlackChpokHostPreference>,
    }
    impl BlackChpokPreparedHost{
        pub(crate) fn blackchpok_stage(self,panel:&mut crate::blackchpok_queue_panel::BlackChpokQueuePanel)->io::Result<()>{
            self.workspace_scope.blackchpok_verify_root().map_err(|_|blackchpok_denied())?;
            panel.blackchpok_adopt_host_queue(self.queue,&self.queue_root)?;
            // SAFETY: only the exact externally reviewed compile-time
            // profile pin can construct this host. Its review must cover
            // ABI, dependency loading, storage and compiler confinement.
            // The worker rehashes and checks measured RAM before loading.
            let factory=unsafe{crate::blackchpok_native_bridge::blackchpok_admitted_model_factory(
                self.bundle,self.model,self.ram,self.identity.context,self.identity.allow_embeddings)};
            panel.blackchpok_stage_agent_with_scope(self.workspace,self.chat,self.identity,factory,self.compiler,self.research,self.workspace_scope)?;
            panel.blackchpok_set_prepared_host_preference(self.preference);
            Ok(())
        }
    }
    pub(crate) fn blackchpok_prepare_host(path:&Path,open_root:Option<&Path>,
        resume:Option<BlackChpokV5SessionIdentity>,expected:Option<[u8;32]>,remembered_context:Option<u32>,
        remembered_model:Option<[u8;32]>,selected_model:Option<&Path>,
        stop:&AtomicBool)->io::Result<BlackChpokPreparedHost>{
        let (mut grant,digest)=blackchpok_load_admission(path,expected,stop)?;
        if remembered_model.is_some()&&expected.is_none(){return Err(blackchpok_denied());}
        let selection=selected_model.map(Path::canonicalize).transpose()?;
        let selector=remembered_model.or_else(||resume.map(|identity|identity.model_digest));
        grant.blackchpok_select_model(selection.as_deref(),selector)?;
        let selected_digest=blackchpok_pin(&grant.model_pin)?;
        // A context remembered for another model is not a resource
        // guarantee for this explicitly chosen model. Exact resume still
        // requires the old model identity and cannot switch implicitly.
        let remembered_context=if selection.is_some()&&remembered_model!=Some(selected_digest){
            None
        }else{remembered_context};
        if !crate::blackchpok_native_profile::blackchpok_v5_cpu_supported(){return Err(io::ErrorKind::Unsupported.into());}
        if remembered_context.is_some_and(|n|expected.is_none()||!(512..=131072).contains(&n)
            ||(grant.context!=0&&grant.context!=n)||resume.is_some_and(|identity|identity.context!=n)){
            return Err(blackchpok_denied());
        }
        if open_root.is_some_and(|root|root!=grant.queue.as_path()){return Err(blackchpok_denied());}
        for dir in [&grant.workspace,&grant.queue,&grant.bundle]{blackchpok_exact_directory(dir)?;}
        if grant.model.canonicalize()?!=grant.model||blackchpok_linked(&fs::symlink_metadata(&grant.model)?){
            return Err(blackchpok_denied());
        }
        let mut scopes=vec![&grant.workspace,&grant.queue,&grant.bundle,&grant.model];
        if let Some(compiler)=grant.compiler.as_ref(){
            for dir in [&compiler.root,&compiler.sysroot,&compiler.scratch]{
                blackchpok_exact_directory(dir)?;scopes.push(dir);
            }
        }
        if let Some(research)=grant.research.as_ref(){
            if research.curl.canonicalize()?!=research.curl||blackchpok_linked(&fs::symlink_metadata(&research.curl)?){
                return Err(blackchpok_denied());
            }
            scopes.push(&research.curl);
        }
        for (i,a) in scopes.iter().enumerate(){
            for b in &scopes[i+1..]{if !blackchpok_separate(a,b){return Err(blackchpok_denied());}}
        }
        let mode=if grant.compiler.is_some(){BlackChpokPermissionMode::Workspace}else{BlackChpokPermissionMode::ReadOnly};
        let workspace_scope=BlackChpokWorkspaceTools::blackchpok_new_with_mode(&grant.workspace,mode)
            .map_err(|_|blackchpok_denied())?;
        let (bundle,mut model)=crate::blackchpok_runtime_bundle::blackchpok_verify_v5_pair_cancellable(
            &grant.bundle,&grant.bundle_pin,&grant.model,&grant.model_pin,stop)?;
        if bundle.blackchpok_root()!=grant.bundle.as_path()||model.blackchpok_path()!=grant.model.as_path(){return Err(blackchpok_denied());}
        let requested=if let Some(identity)=resume{
            if !identity.blackchpok_matches_pair(bundle.blackchpok_digest(),model.blackchpok_digest())
                ||identity.allow_embeddings!=grant.embeddings||(grant.context!=0&&identity.context!=grant.context){
                return Err(blackchpok_denied());
            }
            identity.context
        }else{remembered_context.unwrap_or(grant.context)};
        let layout=model.blackchpok_inspect_layout()?;
        let context=crate::blackchpok_native_profile::blackchpok_v5_select_initial_context(&layout,grant.ram,
            crate::blackchpok_host_memory::BlackChpokHostMemory::blackchpok_detect(),requested,grant.embeddings)?;
        let identity=BlackChpokV5SessionIdentity{bundle_digest:bundle.blackchpok_digest(),model_digest:model.blackchpok_digest(),
            context,allow_embeddings:grant.embeddings};
        let preference=path.to_str().and_then(|p|crate::blackchpok_preferences::BlackChpokHostPreference::blackchpok_new(p.to_owned(),digest))
            .and_then(|saved|saved.blackchpok_with_context(context))
            .and_then(|saved|saved.blackchpok_with_model(identity.model_digest));
        blackchpok_hash_stop(stop)?;
        workspace_scope.blackchpok_verify_root().map_err(|_|blackchpok_denied())?;
        let compiler=match grant.compiler{
            Some(c)=>{
                // SAFETY: exact independent profile binds complete
                // preprovisioned LPAC/ACL/toolchain review and the rustc pin.
                // Constructor does not create or relax the confinement.
                let backend=unsafe{crate::blackchpok_windows_compiler::BlackChpokWindowsCompiler::blackchpok_open(
                    &c.root,&grant.workspace,&c.sysroot,&c.scratch,c.rustc_pin,&c.profile)}
                    .map_err(|_|blackchpok_denied())?;
                Some(BlackChpokWorkerCompiler::blackchpok_new(c.profile,backend)?)
            }
            None=>None,
        };
        blackchpok_hash_stop(stop)?;
        let research=match grant.research{
            Some(r)=>{
                use crate::blackchpok_public_research::BlackChpokPublicResearch as R;
                Some(if let Some(catalog)=r.catalog{
                    R::blackchpok_open_admitted_catalog(&r.curl,r.pin,catalog,r.sources)?
                }else{R::blackchpok_open_admitted(&r.curl,r.pin,r.sources)?})
            }
            None=>None,
        };
        blackchpok_hash_stop(stop)?;
        bundle.blackchpok_check_inventory_revision(Some(stop))?;
        model.blackchpok_check_revision()?;
        blackchpok_exact_directory(&grant.queue)?;
        // Open only the reviewed existing directory, never create an
        // arbitrary tree. If already owned, keep the existing writer.
        let queue=if open_root.is_none(){Some(BlackChpokNativeQueue::blackchpok_open_indexed(&grant.queue)?)}else{None};
        blackchpok_hash_stop(stop)?;
        Ok(BlackChpokPreparedHost{queue_root:grant.queue,queue,workspace:grant.workspace,chat:grant.chat,
            identity,ram:grant.ram,bundle,model,compiler,research,workspace_scope,preference})
    }
}
#[cfg(all(windows,target_arch="x86_64"))]
pub(crate) use blackchpok_host::{BlackChpokPreparedHost,blackchpok_prepare_host};

#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    fn blackchpok_fixture()->String{
        let root=std::env::temp_dir();
        let path=|name:&str|root.join(name).to_string_lossy().into_owned();
        format!("BLACKCHPOK_AGENT_PROFILE_V1\nworkspace={}\nqueue_root={}\nchat=chat\nbundle={}\nbundle_sha256={}\nmodel={}\nmodel_sha256={}\nram_bytes=8589934592\ncontext=0\nembeddings=1\nmode=readonly\n",
            path("workspace"),path("queue"),path("bundle"),"a".repeat(64),path("model.gguf"),"b".repeat(64))
    }
    #[test]
    fn blackchpok_profile_never_accepts_self_generated_authority(){
        let pin=[1;32];
        let hex="01".repeat(32);
        assert!(blackchpok_authorized_digest("",pin).is_err());
        assert!(blackchpok_authorized_digest(&hex,[2;32]).is_err());
        assert!(blackchpok_authorized_digest(&format!("{hex}\n{hex}\n"),pin).is_err());
        assert!(blackchpok_authorized_digest(&format!("{hex}\nmalformed\n"),pin).is_err());
        assert!(blackchpok_authorized_digest(&hex,pin).is_ok());
    }
    #[test]
    fn blackchpok_research_grant_is_explicit_bounded_and_guardian_only(){
        let curl=std::env::temp_dir().join("curl.exe");
        let pin="c".repeat(64);
        let curl=curl.to_str().unwrap();
        let base=[("research_curl",curl),("research_sha256",pin.as_str()),
            ("research_source_1","docs.rust-lang.org|/reference|1.1.1.1")];
        let mut fields=BTreeMap::from(base);
        assert!(blackchpok_research_admission(&mut fields,false).is_err());
        let mut fields=BTreeMap::from(base);
        let grant=blackchpok_research_admission(&mut fields,true).unwrap().unwrap();
        assert_eq!(grant.sources.len(),1);assert!(fields.is_empty());
        for source in ["docs.rust-lang.org|/reference|127.0.0.1",
            "docs.rust-lang.org|/reference?private=1|1.1.1.1",
            "docs.rust-lang.org|/reference|1.1.1.1|bad"]{
            assert!(blackchpok_research_source(source).is_err());
        }
        let mut fields=BTreeMap::from(base);
        fields.insert("research_source_2",base[2].1);
        assert!(blackchpok_research_admission(&mut fields,true).is_err());
        let mut fields=BTreeMap::from(base);
        fields.insert("research_source_3","docs.rust-lang.org|/book|1.1.1.1");
        assert!(blackchpok_research_admission(&mut fields,true).unwrap().is_some());
        assert!(!fields.is_empty()); // Full profile rejects skipped indexes.
    }
    #[test]
    fn blackchpok_alternate_models_only_narrow_exact_profile(){
        let fixture=blackchpok_fixture();
        let path=std::env::temp_dir().join("alternative.gguf");
        let extra=format!("model_option_1={}|{}\n",path.display(),"c".repeat(64));
        let source=format!("{fixture}{extra}");
        let mut profile=blackchpok_parse_admission(source.as_bytes()).unwrap();
        assert_eq!(profile.alternates.len(),1);
        profile.blackchpok_select_model(Some(&path),None).unwrap();
        assert_eq!(profile.model_pin,"c".repeat(64));
        let mut profile=blackchpok_parse_admission(source.as_bytes()).unwrap();
        profile.blackchpok_select_model(None,Some([0xcc;32])).unwrap();
        assert_eq!(profile.model,path);
        let mut profile=blackchpok_parse_admission(source.as_bytes()).unwrap();
        assert!(profile.blackchpok_select_model(None,Some([0xdd;32])).is_err());
        assert!(profile.blackchpok_select_model(Some(&path.with_file_name("unknown.gguf")),None).is_err());
        for invalid in [
            extra.replace("model_option_1","model_option_2"),
            extra.replace(&"c".repeat(64),&"b".repeat(64)),
            extra.replace(&"c".repeat(64),&"0".repeat(64)),
            format!("{extra}{}",extra.replace("model_option_1","model_option_2")),
        ]{
            assert!(blackchpok_parse_admission(format!("{fixture}{invalid}").as_bytes()).is_err());
        }
    }
    #[test]
    fn blackchpok_exact_host_profile_rejects_ambiguous_inputs(){
        let fixture=blackchpok_fixture();
        let parsed=blackchpok_parse_admission(fixture.as_bytes()).unwrap();
        assert!(parsed.embeddings&&parsed.compiler.is_none()&&parsed.context==0);
        for bad in [
            format!("{fixture}chat=other\n"),format!("{fixture}extra=1\n"),
            fixture.replace("context=0","context=511"),fixture.replace("embeddings=1","embeddings=true"),
            fixture.replace("mode=readonly","mode=guardian"),fixture.replace('\n',"\r\n"),
            fixture.replace(&"a".repeat(64),&"0".repeat(64)),
            fixture.replace("chat=chat","chat= chat"),fixture.trim_end().to_owned(),
        ]{assert!(blackchpok_parse_admission(bad.as_bytes()).is_err());}
        let parent=std::env::temp_dir().join("BlackChpok");
        assert!(!blackchpok_separate(&parent,&parent.join("child")));
        assert!(blackchpok_separate(&parent,&parent.with_file_name("other")));
    }
}

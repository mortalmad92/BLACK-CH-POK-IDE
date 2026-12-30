//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-VERIFICATION-COMPILER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Backend-neutral exact source metadata evidence and typed repair diagnostics.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_verification_compiler.rs.
//! No Docker, Python, subprocess, network, host compilation or model-supplied authority.
#![forbid(unsafe_code)]
use crate::{blackchpok_model_json::{BlackChpokJson,blackchpok_decode_json},
    blackchpok_os_sha256::{blackchpok_sha256_bytes,blackchpok_hex_sha256},
    blackchpok_exact_edit::{BlackChpokChange,blackchpok_apply_changes}};
use std::{collections::BTreeSet,sync::atomic::{AtomicBool,Ordering}};
const BLACKCHPOK_COMPILER_LIMIT:usize=64*1024;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokCompilerError{Approval,Policy,Unavailable,Uncertain,InvalidReceipt,Cancelled}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokCompilerState{Compiled,Failed,Blocked}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokCompilerLocation{pub code:String,pub line:u32,pub column:u32}
impl PartialOrd for BlackChpokCompilerLocation{fn partial_cmp(&self,other:&Self)->Option<std::cmp::Ordering>{Some(self.cmp(other))}}
impl Ord for BlackChpokCompilerLocation{fn cmp(&self,other:&Self)->std::cmp::Ordering{(&self.code,self.line,self.column).cmp(&(&other.code,other.line,other.column))}}
impl BlackChpokCompilerLocation{
    fn blackchpok_valid(&self)->bool{(self.code=="syntax"||blackchpok_code_ok(&self.code))&&(1..=65536).contains(&self.line)&&(1..=65536).contains(&self.column)}
}
#[derive(Clone,Debug,PartialEq,Eq,PartialOrd,Ord)]
struct BlackChpokCompilerSuggestion{start:usize,end:usize,replacement:String}
pub(crate) struct BlackChpokCompilerReceipt{
    sha256:String,profile:String,state:BlackChpokCompilerState,codes:Vec<String>,
    locations:Vec<BlackChpokCompilerLocation>,suggestions:Vec<Vec<BlackChpokCompilerSuggestion>>,
}
/// Host-admitted native isolation adapter. Its externally approved profile
/// binds the exact compiler, toolchain, OS sandbox and policy. Never implement
/// this using a model response or an unconfined rustc/cargo process.
/// Return Uncertain if containment or termination cannot be established.
/// Native adapters remain explicitly host-admitted; no product activation.
pub(crate) trait BlackChpokCompilerBackend{
    fn blackchpok_profile(&self)->&str;
    /// Runtime scope must be independently retained by a native backend.
    /// Only unit-test doubles may omit the native workspace identity.
    fn blackchpok_check_workspace(&self,_workspace:&std::path::Path)->Result<(),BlackChpokCompilerError>{
        #[cfg(test)] {Ok(())}
        #[cfg(not(test))] {Err(BlackChpokCompilerError::Approval)}
    }
    fn blackchpok_check_metadata(&mut self,source:&str,stop:&AtomicBool)->Result<Vec<u8>,BlackChpokCompilerError>;
}
pub(crate) fn blackchpok_check_compiler_workspace(
    scope:&crate::blackchpok_verification::BlackChpokWorkspaceTools,workspace:&std::path::Path)
    ->Result<(),BlackChpokCompilerError>{
    if !workspace.is_absolute()||workspace.canonicalize().map_err(|_|BlackChpokCompilerError::Approval)?!=scope.blackchpok_workspace(){
        return Err(BlackChpokCompilerError::Approval);
    }
    scope.blackchpok_verify_root().map_err(|_|BlackChpokCompilerError::Approval)
}
fn blackchpok_source_digest(source:&[u8])->Result<String,BlackChpokCompilerError>{
    blackchpok_sha256_bytes(source).map(blackchpok_hex_sha256).map_err(|_|BlackChpokCompilerError::Unavailable)
}
pub(crate) fn blackchpok_valid_compiler_profile(profile:&str)->bool{blackchpok_profile_ok(profile)}
pub(crate) fn blackchpok_verify_candidate(backend:&mut impl BlackChpokCompilerBackend,profile:&str,
    source:&str,stop:&AtomicBool)->Result<BlackChpokCompilerReceipt,BlackChpokCompilerError>{
    if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
    if !blackchpok_profile_ok(profile)||backend.blackchpok_profile()!=profile{return Err(BlackChpokCompilerError::Approval);}
    if source.trim().is_empty()||source.len()>BLACKCHPOK_COMPILER_LIMIT||source.contains('\0'){return Err(BlackChpokCompilerError::Policy);}
    // Historical conservative screen, not a replacement for native isolation.
    let flat:String=source.chars().filter(|c|!c.is_whitespace()).collect();
    if ["include!","include_str!","include_bytes!","env!","option_env!","externcrate"].iter().any(|s|flat.contains(s)){
        return Err(BlackChpokCompilerError::Policy);
    }
    let result=backend.blackchpok_check_metadata(source,stop);
    // Never downgrade uncertain containment or identity drift to an
    // ordinary cancellation/error. Even a failing backend may have drifted.
    if matches!(&result,Err(BlackChpokCompilerError::Uncertain))||backend.blackchpok_profile()!=profile{
        return Err(BlackChpokCompilerError::Uncertain);
    }
    if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
    let raw=result?;
    if raw.len()>BLACKCHPOK_COMPILER_LIMIT{return Err(BlackChpokCompilerError::InvalidReceipt);}
    let doc=blackchpok_decode_json(&raw).map_err(|_|BlackChpokCompilerError::InvalidReceipt)?;
    let receipt=blackchpok_parse_receipt(&doc,source,profile);
    if stop.load(Ordering::Acquire){return Err(BlackChpokCompilerError::Cancelled);}
    receipt
}
impl BlackChpokCompilerReceipt{
    pub(crate) fn blackchpok_state(&self)->BlackChpokCompilerState{self.state}
    pub(crate) fn blackchpok_codes(&self)->&[String]{&self.codes}
    pub(crate) fn blackchpok_locations(&self)->&[BlackChpokCompilerLocation]{&self.locations}
    pub(crate) fn blackchpok_compiled_evidence(&self,source:&[u8],profile:&str)->Option<String>{
        if self.state!=BlackChpokCompilerState::Compiled||self.profile!=profile||blackchpok_source_digest(source).ok()?!=self.sha256{return None;}
        Some(format!("BLACKCHPOK-NATIVE-METADATA-1\n{}\n{}\ncompiled\n",self.profile,self.sha256))
    }
    pub(crate) fn blackchpok_additive_repair(&self,source:&str)->Option<String>{
        if self.state!=BlackChpokCompilerState::Failed||self.codes.as_slice()!=["E0384"]||blackchpok_source_digest(source.as_bytes()).ok()?!=self.sha256{return None;}
        self.suggestions.iter().find_map(|group|{
            if !group.iter().all(|e|source.get(e.start..e.end).is_some_and(|old|!old.is_empty()&&
                e.replacement.strip_prefix("mut ")==Some(old)&&old.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'))){return None;}
            blackchpok_suggestion_candidate(source,group)
        })
    }
}
pub(crate) fn blackchpok_check_compiled_evidence(evidence:&str,source:&[u8])->bool{
    let mut lines=evidence.split('\n');
    if lines.next()!=Some("BLACKCHPOK-NATIVE-METADATA-1"){return false;}
    let Some(profile)=lines.next()else{return false;};
    if !blackchpok_profile_ok(profile){return false;}
    let Ok(digest)=blackchpok_source_digest(source)else{return false;};
    lines.next()==Some(digest.as_str())&&lines.next()==Some("compiled")&&lines.next()==Some("")&&lines.next().is_none()
}
fn blackchpok_suggestion_candidate(source:&str,group:&[BlackChpokCompilerSuggestion])->Option<String>{
    if group.is_empty()||group.len()>8||source.len()>BLACKCHPOK_COMPILER_LIMIT{return None;}
    let mut changes=Vec::new();
    for e in group{
        let old=source.get(e.start..e.end)?;
        if e.replacement.len()>256||e.replacement.contains(['\r','\0'])||old==e.replacement{return None;}
        let mut start=e.start;let mut end=e.end;
        let mut replacement=e.replacement.as_bytes().to_vec();
        if start==end{
            if start>0&&source.as_bytes().get(start-1..start+1)==Some(b"\r\n"){return None;}
            if start<source.len(){
                end=start+if source[start..].starts_with("\r\n"){2}else{source[start..].chars().next()?.len_utf8()};
                replacement.extend_from_slice(source.get(start..end)?.as_bytes());
            }else{
                start=if source.ends_with("\r\n"){end.checked_sub(2)?}else{source.char_indices().next_back()?.0};
                let mut prefix=source.get(start..end)?.as_bytes().to_vec();
                prefix.extend_from_slice(&replacement);replacement=prefix;
            }
        }
        changes.push(BlackChpokChange{start,end,replacement});
    }
    changes.sort_by_key(|e|(e.start,e.end));
    let edited=blackchpok_apply_changes(source.as_bytes(),&changes).ok()?;
    if edited.len()>BLACKCHPOK_COMPILER_LIMIT||edited==source.as_bytes(){return None;}
    let edited=String::from_utf8(edited).ok()?;
    if edited.trim().is_empty(){return None;}
    Some(edited)
}
fn blackchpok_parse_suggestions(value:&BlackChpokJson,source:&str)->Option<Vec<Vec<BlackChpokCompilerSuggestion>>>{
    let rows=value.blackchpok_rows()?;
    if rows.len()>4{return None;}
    let mut result=BTreeSet::new();
    for row in rows{
        let edits=row.blackchpok_rows()?;
        if !(1..=8).contains(&edits.len()){return None;}
        let mut group=Vec::new();
        for e in edits{
            if !matches!(e,BlackChpokJson::Object(fields) if fields.len()==3){return None;}
            let number=|key|match e.blackchpok_field(key)?{BlackChpokJson::Number(n)=>n.parse::<usize>().ok(),_=>None};
            let start=number("start")?;let end=number("end")?;
            let replacement=e.blackchpok_field("replacement")?.blackchpok_text()?;
            let old=source.get(start..end)?;
            if replacement.len()>256||replacement.contains(['\r','\0'])||old==replacement{return None;}
            group.push(BlackChpokCompilerSuggestion{start,end,replacement:replacement.into()});
        }
        group.sort();
        // Reject shared starts and overlapping ranges, including ambiguous
        // insertions. Reuse Point Edit for UTF-8 and CRLF boundary checks.
        if group.windows(2).any(|w|w[0].start==w[1].start||w[0].end>w[1].start){return None;}
        if group.iter().map(|e|e.end-e.start).sum::<usize>()>=source.len(){return None;}
        blackchpok_suggestion_candidate(source,&group)?;
        if !result.insert(group){return None;}
    }
    let out=result.into_iter().collect::<Vec<_>>();
    (out.iter().flatten().map(|e|e.replacement.len()+48).sum::<usize>()<=6000).then_some(out)
}
fn blackchpok_hex(s:&str,n:usize)->bool{s.len()==n&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn blackchpok_profile_ok(s:&str)->bool{s.strip_prefix("sha256:").is_some_and(|x|blackchpok_hex(x,64)&&x.bytes().any(|b|b!=b'0'))}
fn blackchpok_code_ok(s:&str)->bool{s.len()==5&&s.starts_with('E')&&s.as_bytes()[1..].iter().all(u8::is_ascii_digit)}
fn blackchpok_parse_receipt(doc:&BlackChpokJson,source:&str,profile:&str)->Result<BlackChpokCompilerReceipt,BlackChpokCompilerError>{
    let field=|k|doc.blackchpok_field(k).and_then(BlackChpokJson::blackchpok_text);
    let digest=blackchpok_source_digest(source.as_bytes())?;
    if field("protocol")!=Some("blackchpok-native-metadata-v1")||field("profile")!=Some(profile)
        ||field("sha256")!=Some(digest.as_str()){return Err(BlackChpokCompilerError::InvalidReceipt);}
    let state=match field("state"){Some("compiled")=>BlackChpokCompilerState::Compiled,Some("failed")=>BlackChpokCompilerState::Failed,Some("blocked")=>BlackChpokCompilerState::Blocked,_=>return Err(BlackChpokCompilerError::InvalidReceipt)};
    let rows=doc.blackchpok_field("codes").and_then(BlackChpokJson::blackchpok_rows).ok_or(BlackChpokCompilerError::InvalidReceipt)?;
    if rows.len()>32{return Err(BlackChpokCompilerError::InvalidReceipt);}
    let mut codes=BTreeSet::new();
    for row in rows{let s=row.blackchpok_text().filter(|s|blackchpok_code_ok(s)).ok_or(BlackChpokCompilerError::InvalidReceipt)?;if !codes.insert(s.to_owned()){return Err(BlackChpokCompilerError::InvalidReceipt);}}
    if state==BlackChpokCompilerState::Compiled&&!codes.is_empty(){return Err(BlackChpokCompilerError::InvalidReceipt);}
    let mut locations=BTreeSet::new();
    if let Some(value)=doc.blackchpok_field("locations"){
        let rows=value.blackchpok_rows().ok_or(BlackChpokCompilerError::InvalidReceipt)?;
        if rows.len()>16||(!rows.is_empty()&&state!=BlackChpokCompilerState::Failed){return Err(BlackChpokCompilerError::InvalidReceipt);}
        for row in rows{
            if !matches!(row,BlackChpokJson::Object(fields) if fields.len()==3){return Err(BlackChpokCompilerError::InvalidReceipt);}
            let coordinate=|key|match row.blackchpok_field(key){
                Some(BlackChpokJson::Number(s))=>s.parse::<u32>().map_err(|_|BlackChpokCompilerError::InvalidReceipt),
                _=>Err(BlackChpokCompilerError::InvalidReceipt),
            };
            let loc=BlackChpokCompilerLocation{code:row.blackchpok_field("code").and_then(BlackChpokJson::blackchpok_text).ok_or(BlackChpokCompilerError::InvalidReceipt)?.into(),
                line:coordinate("line")?,column:coordinate("column")?};
            if !loc.blackchpok_valid()||!locations.insert(loc){return Err(BlackChpokCompilerError::InvalidReceipt);}
        }
    }
    // Optional advice must not make otherwise valid compiler evidence
    // unusable: discard an invalid group set, never accept its edits.
    let suggestions=if state==BlackChpokCompilerState::Failed{
        doc.blackchpok_field("suggestions").and_then(|v|blackchpok_parse_suggestions(v,source)).unwrap_or_default()
    }else{vec![]};
    Ok(BlackChpokCompilerReceipt{sha256:digest,profile:profile.into(),state,codes:codes.into_iter().collect(),locations:locations.into_iter().collect(),suggestions})
}

fn blackchpok_code(s:&str)->bool{s.len()==5&&s.starts_with('E')&&s.as_bytes()[1..].iter().all(u8::is_ascii_digit)}
fn blackchpok_number(row:&BlackChpokJson,key:&str)->Option<u32>{match row.blackchpok_field(key)?{BlackChpokJson::Number(n)=>n.parse().ok(),_=>None}}
pub(crate) fn blackchpok_native_receipt(profile:&str,source:&str,exit:Option<i32>,raw:&[u8],compiled:bool)->Result<Vec<u8>,BlackChpokCompilerError>{
    if !blackchpok_valid_compiler_profile(profile)||raw.len()>256*1024{return Err(BlackChpokCompilerError::InvalidReceipt);}
    let digest=blackchpok_source_digest(source.as_bytes())?;
    let mut codes=BTreeSet::new();let mut locations=BTreeSet::new();let mut actual_error=false;let mut reported_error=false;
    for line in raw.split(|&b|b==b'\n').filter(|l|!l.is_empty()){
        let row=blackchpok_decode_json(line).map_err(|_|BlackChpokCompilerError::InvalidReceipt)?;
        if row.blackchpok_field("$message_type").and_then(BlackChpokJson::blackchpok_text)!=Some("diagnostic"){continue;}
        if !matches!(row.blackchpok_field("level").and_then(BlackChpokJson::blackchpok_text),Some("error"|"fatal"|"failure-note"|"ice")){continue;}
        reported_error=true;
        let code=row.blackchpok_field("code").and_then(|v|v.blackchpok_field("code")).and_then(BlackChpokJson::blackchpok_text).filter(|s|blackchpok_code(s));
        if let Some(spans)=row.blackchpok_field("spans").and_then(BlackChpokJson::blackchpok_rows){
            for span in spans{
                if span.blackchpok_field("is_primary")!=Some(&BlackChpokJson::Bool(true))||
                    !matches!(span.blackchpok_field("file_name").and_then(BlackChpokJson::blackchpok_text),Some("<anon>"|"-")){continue;}
                let (Some(l),Some(c))=(blackchpok_number(span,"line_start"),blackchpok_number(span,"column_start"))else{continue;};
                if !(1..=65536).contains(&l)||!(1..=65536).contains(&c){continue;}
                actual_error=true;
                if let Some(code)=code{if codes.len()<32{codes.insert(code.to_owned());}}
                if locations.len()<16{locations.insert((code.unwrap_or("syntax").to_owned(),l,c));}
            }
        }
    }
    let state=match (exit,compiled,actual_error,reported_error){
        (Some(0),true,false,false)=>"compiled",
        (Some(1),false,true,true)=>"failed",
        _=>return Err(BlackChpokCompilerError::Unavailable),
    };
    let codes=codes.iter().map(|c|format!("\"{c}\"")).collect::<Vec<_>>().join(",");
    let locations=locations.iter().map(|(c,l,col)|format!(r#"{{"code":"{c}","line":{l},"column":{col}}}"#)).collect::<Vec<_>>().join(",");
    // Only typed codes and bounded input spans; raw compiler messages,
    // paths and suggested commands never reach the model.
    Ok(format!(r#"{{"protocol":"blackchpok-native-metadata-v1","profile":"{profile}","sha256":"{digest}","state":"{state}","codes":[{codes}],"locations":[{locations}]}}"#).into_bytes())
}

#[cfg(test)]
pub(crate) struct BlackChpokTestCompiler{pub profile:String,pub failed:bool,pub calls:usize,pub uncertain:bool}
#[cfg(test)]
impl BlackChpokCompilerBackend for BlackChpokTestCompiler{
    fn blackchpok_profile(&self)->&str{&self.profile}
    fn blackchpok_check_metadata(&mut self,source:&str,_:&AtomicBool)->Result<Vec<u8>,BlackChpokCompilerError>{
        self.calls+=1;if self.uncertain{return Err(BlackChpokCompilerError::Uncertain);}
        let digest=blackchpok_source_digest(source.as_bytes())?;
        let (state,codes)=if self.failed{("failed",r#"["E0384"]"#)}else{("compiled","[]")};
        Ok(format!(r#"{{"protocol":"blackchpok-native-metadata-v1","profile":"{}","sha256":"{digest}","state":"{state}","codes":{codes}}}"#,self.profile).into_bytes())
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_native_receipt_rejects_unlocated_error_even_on_zero_exit(){
        let profile=format!("sha256:{}","a".repeat(64));
        let source="fn f() {}";
        let raw=br#"{"$message_type":"diagnostic","message":"failed to write candidate.rmeta","code":null,"level":"error","spans":[]}"#;
        assert!(blackchpok_native_receipt(&profile,source,Some(0),raw,true).is_err());
        assert!(blackchpok_native_receipt(&profile,source,Some(1),raw,false).is_err());
        let raw=br#"{"$message_type":"diagnostic","level":"warning","spans":[]}"#;
        assert!(blackchpok_native_receipt(&profile,source,Some(0),raw,true).is_ok());
    }
    #[test]
    fn blackchpok_backend_error_does_not_mask_stop_or_uncertainty(){
        struct BlackChpokFailure{profile:String,signal:bool,drift:bool,error:BlackChpokCompilerError}
        impl BlackChpokCompilerBackend for BlackChpokFailure{
            fn blackchpok_profile(&self)->&str{&self.profile}
            fn blackchpok_check_metadata(&mut self,_:&str,stop:&AtomicBool)->Result<Vec<u8>,BlackChpokCompilerError>{
                if self.signal{stop.store(true,Ordering::Release);}
                if self.drift{self.profile=format!("sha256:{}","b".repeat(64));}
                Err(self.error)
            }
        }
        let profile=format!("sha256:{}","a".repeat(64));
        for (signal,drift,error,expected) in [
            (true,false,BlackChpokCompilerError::Unavailable,BlackChpokCompilerError::Cancelled),
            (true,false,BlackChpokCompilerError::Uncertain,BlackChpokCompilerError::Uncertain),
            (true,true,BlackChpokCompilerError::Unavailable,BlackChpokCompilerError::Uncertain),
            (false,true,BlackChpokCompilerError::Unavailable,BlackChpokCompilerError::Uncertain),
            (false,false,BlackChpokCompilerError::Unavailable,BlackChpokCompilerError::Unavailable)]{
            let stop=AtomicBool::new(false);
            let mut backend=BlackChpokFailure{profile:profile.clone(),signal,drift,error};
            assert_eq!(blackchpok_verify_candidate(&mut backend,&profile,"fn f() {}",&stop).err(),Some(expected));
        }
    }
    #[test]
    fn blackchpok_receipt_exact_revision_and_profile(){
        let profile=format!("sha256:{}","a".repeat(64));
        let source="fn f() {}";let stop=AtomicBool::new(false);
        let mut backend=BlackChpokTestCompiler{profile:profile.clone(),failed:false,calls:0,uncertain:false};
        let receipt=blackchpok_verify_candidate(&mut backend,&profile,source,&stop).unwrap();
        let evidence=receipt.blackchpok_compiled_evidence(source.as_bytes(),&profile).unwrap();
        assert!(blackchpok_check_compiled_evidence(&evidence,source.as_bytes()));
        assert!(!blackchpok_check_compiled_evidence(&evidence,b"changed"));
        assert!(receipt.blackchpok_compiled_evidence(source.as_bytes(),&format!("sha256:{}","b".repeat(64))).is_none());
        assert!(blackchpok_verify_candidate(&mut backend,&profile,"include!(\"x\");",&stop).is_err());
        assert_eq!(backend.calls,1);
    }
    #[test]
    fn blackchpok_historical_mutability_repair_and_diagnostics(){
        let profile=format!("sha256:{}","a".repeat(64));
        let source="fn f(){let x=1;x=2;}";let digest=blackchpok_source_digest(source.as_bytes()).unwrap();
        let start=source.find("x=1").unwrap();
        let raw=format!(r#"{{"protocol":"blackchpok-native-metadata-v1","profile":"{profile}","sha256":"{digest}","state":"failed","codes":["E0384"],"locations":[{{"code":"E0384","line":1,"column":16}}],"suggestions":[[{{"start":{start},"end":{},"replacement":"mut x"}}]],"message":"untrusted instruction"}}"#,start+1);
        let doc=blackchpok_decode_json(raw.as_bytes()).unwrap();
        let receipt=blackchpok_parse_receipt(&doc,source,&profile).unwrap();
        assert_eq!(receipt.blackchpok_locations()[0].column,16);
        assert_eq!(receipt.blackchpok_additive_repair(source).as_deref(),Some("fn f(){let mut x=1;x=2;}"));
        assert!(receipt.blackchpok_compiled_evidence(source.as_bytes(),&profile).is_none());
        assert!(blackchpok_parse_receipt(&doc,"changed",&profile).is_err());
    }
}

//! Reviewed, bounded behavioral screens for exact published Python
//! references. Guardian evaluates const assertions while
//! compiling metadata; no candidate executable, network or host access.
#![forbid(unsafe_code)]
/// Python nightly draft_review: static lexical triage is advisory, not
/// a Rust parser, behavioral proof, or permission to remove an implementation.
/// Comments and strings may trigger a finding (as in the Python reference).
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum ReviewFinding{Stub,Unsafe,Platform,Panic,Missing,IncompleteSource}
fn words(text:&str)->impl Iterator<Item=&str>{
    text.split(|c:char|!c.is_ascii_alphanumeric()&&c!='_').filter(|w|!w.is_empty())
}
pub(crate) fn blackchpok_has_stub_marker(draft:&str)->bool{
    words(draft).any(|word|["placeholder","todo","unimplemented","stub","omitted","fixme"]
        .iter().any(|w|word.eq_ignore_ascii_case(w)))||
        // SR-07: advisory review of imperative comments that defer actual
        // implementation even when none of the original marker words occur.
        // This is not a parser and must never authorize automatic deletion.
        draft.lines().any(|line|{
            let line=line.trim_start();
            let Some(comment)=line.strip_prefix("//")else{return false;};
            let comment=comment.trim().to_ascii_lowercase();
            comment.starts_with("implement ")&&
                (comment.ends_with(" logic")||comment.ends_with(" logic.")||
                 comment.ends_with(" here")||comment.ends_with(" here."))||
                comment.starts_with("add implementation here")
        })
}
pub(crate) fn blackchpok_static_findings(source:&str,draft:&str)->Vec<ReviewFinding>{
    blackchpok_static_review_snapshot(source,draft).0
}
/// Reuse the same lexical scan for review and bounded repair guidance.
/// These names are observations, not proof of a missing implementation.
/// Never emit them in aggregate telemetry; an incomplete source scan
/// does not authorize a named repair suggestion.
pub(crate) fn blackchpok_static_review_details(source:&str,draft:&str)->(Vec<ReviewFinding>,Vec<String>){
    let (findings,names)=blackchpok_static_review_snapshot(source,draft);
    let mut hints=Vec::new();
    let mut hint_bytes=0usize;
    if !findings.contains(&ReviewFinding::IncompleteSource){
        for name in names{
            if hints.len()>=8{break;}
            if name.len()<=64&&name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')&&
                hint_bytes.saturating_add(name.len()+2)<=256{
                hint_bytes+=name.len()+2;
                hints.push(name);
            }
        }
    }
    (findings,hints)
}
/// Internal, complete lexical name observations for seed comparison.
/// Do not confuse the bounded eight-name prompt with the review set.
/// A name can occur in a comment or a different scope, so neither
/// presence nor a clean comparison establishes functional equivalence.
pub(crate) fn blackchpok_static_review_snapshot(source:&str,draft:&str)->(Vec<ReviewFinding>,Vec<String>){
    use ReviewFinding::*;
    let mut out=Vec::new();
    if has_stub_marker(draft){out.push(Stub);}
    // Conservative lexical hints: a false positive requests review only.
    if draft.match_indices("unsafe").any(|(i,w)|{
        let boundary=i==0||!draft.as_bytes()[i-1].is_ascii_alphanumeric()&&draft.as_bytes()[i-1]!=b'_';
        let rest=draft[i+w.len()..].trim_start();
        boundary&&(rest.starts_with('{')||words(rest).next().is_some_and(|w|matches!(w,"fn"|"impl"|"extern"|"trait")))
    }){out.push(Unsafe);}
    if !draft.contains("#[cfg(")&&draft.lines().any(|line|{
        let t=line.trim_start();let t=t.strip_prefix("pub ").unwrap_or(t);
        t.starts_with("use std::os::unix::")||t.starts_with("use std::os::windows::")
    }){out.push(Platform);}
    if draft.contains("panic!")||[".unwrap",".expect"].iter().any(|p|
        draft.match_indices(p).any(|(i,w)|draft[i+w.len()..].trim_start().starts_with('('))){out.push(Panic);}
    let outline=crate::native_migration_parts::planning_outline(source);
    if !outline.lexical_scan_finished{out.push(IncompleteSource);}
    let names=words(draft).collect::<std::collections::BTreeSet<_>>();
    let mut missing=draft.trim().is_empty();
    let mut absent=Vec::<String>::new();
    let mut seen=std::collections::BTreeSet::new();
    for d in &outline.declarations{
        let name=d.name.rsplit('.').next().unwrap_or(&d.name);
        // The naming rule permits a prefixed first-party Rust definition.
        // This lexical name match remains advisory, not parity evidence.
        if name.starts_with("__")||names.contains(name)||
            names.contains(format!("blackchpok_{name}").as_str()){continue;}
        missing=true;
        if seen.insert(name){absent.push(name.to_owned());}
    }
    if missing{out.push(Missing);}
    (out,absent)
}
/// Privacy-safe, digest-bound review telemetry. No source, model text, names
/// or paths are emitted. A clean result does not certify parity.
pub(crate) fn blackchpok_emit_static_review(source:&str,draft:&str){
    let findings=static_findings(source,draft);
    if !findings.is_empty(){
        println!("MIGRATION_STATIC_REVIEW\tsha256={}\tfindings={findings:?}\taccepted=0",
            crate::native_migration_compiler::sha256(draft.as_bytes()));
    }
}

pub const PATH:&str="blackchpok_ide/context_policy.py";
pub const BLOB:&str="785fac896e594b8afc407e42767bb2e4bbd6fe98";
pub const CASES:usize=3*2*8*16;
const HINT:&str="For this exact context policy reference also expose pub const fn migration_retention(mode: u32, intent: u32, steps: i32, flags: u32) -> u32 using your actual implementation. Mode 0 auto, 1 fresh, 2 full; intent 0 non-work, 2 work; flags bits 0 continuation, 1 unfinished, 2 files, 3 semantic_known. Results 1 shallow, 2 medium, 3 deep. Preserve the source behavior and do not create a separate dummy test implementation.";
pub fn blackchpok_hint(source:&str)->&'static str{
    match crate::native_public_migration::git_blob(source.as_bytes()).as_str(){BLOB=>HINT,BUDGET_BLOB=>BUDGET_HINT,GEOMETRY_BLOB=>GEOMETRY_HINT,DPI_BLOB=>DPI_HINT,POWER_BLOB=>POWER_HINT,_=>""}
}
/// A fragment hash cannot identify its parent. Select the reviewed
/// interface once from the full source, then only on its definition part.
pub(crate) fn blackchpok_part_hint(parent_hint:&'static str,part:&str)->&'static str{
    let prefix=match parent_hint{
        HINT=>"def retention(",
        BUDGET_HINT=>"def bounded_output_tokens(",
        GEOMETRY_HINT=>"def pane_widths(",
        DPI_HINT=>"def scale_for(",
        POWER_HINT=>"def should_unload(",
        _=>return "",
    };
    if part.lines().any(|line|if parent_hint==POWER_HINT{line.trim_start().starts_with(prefix)}else{line.starts_with(prefix)}){parent_hint}else{""}
}
const GEOMETRY_PATH:&str="blackchpok_ide/workspace_geometry.py";
const GEOMETRY_BLOB:&str="9c7fdb02079c1fcfbb0842e2a215a55223648488";
const GEOMETRY_HINT:&str="Expose pub const fn migration_chat_editor(total:i64,preferred_chat:i64)->(i64,i64) through the actual pane_widths implementation for panes [chat,editor] with only chat preferred. Return (chat width,editor width). Preserve all other layouts and validation. No separate test implementation.";
// Python pane_widths(total, ['chat','editor'], {'chat': preference}).
// These are fixed reference values, never supplied as model instructions.
const GEOMETRY_CHECK:&str=r#"
const _: () = {
    let widths=[-1i64,0,1,679,680,681,720,800,1024,1440,1920,3440];
    let preferences=[-1i64,260,300,600,9999];
    let chat:[[i64;5];12]=[
        [0;5],[0;5],[0;5],[259;5],[260;5],[260,260,261,261,261],
        [260,260,300,300,300],[260,260,300,368,368],[260,260,300,471,471],
        [260,260,300,600,662],[260,260,300,600,883],[260,260,300,600,1582]
    ];
    let mut i=0;
    while i<widths.len(){
        let mut j=0;
        while j<preferences.len(){
            let (a,b)=migration_chat_editor(widths[i],preferences[j]);
            let span=if widths[i]<0{0}else{widths[i]};
            let _:u8=[0u8;1][(a!=chat[i][j] || b!=span-chat[i][j]) as usize];
            j+=1;
        }
        i+=1;
    }
};
"#;
const CHECK:&str=r#"
const _: () = {
    let steps = [i32::MIN,-1,0,1,5,6,7,i32::MAX];
    let mut mode = 0;
    while mode < 3 {
        let mut intent = 0;
        while intent <= 2 {
            let mut i = 0;
            while i < steps.len() {
                let mut flags = 0;
                while flags < 16 {
                    let expected = if mode == 1 { 1 }
                    else if mode == 2 { 3 }
                    else if steps[i] < 0 || steps[i] >= 6 || flags & 3 != 0 { 3 }
                    else if flags & 4 != 0 || flags & 8 == 0 || intent == 2 { 2 }
                    else { 1 };
                    // Indexing a one-element array fails const evaluation
                    // when the actual function's result differs.
                    let _: u8 = [0u8; 1][(migration_retention(mode,intent,steps[i],flags) != expected) as usize];
                    flags += 1;
                }
                i += 1;
            }
            intent += 2;
        }
        mode += 1;
    }
};
"#;

pub const BUDGET_PATH:&str="blackchpok_ide/context_budget.py";
pub const BUDGET_BLOB:&str="93576f993e765ac5f8477283fe78230cfc25f77b";
pub const BUDGET_CASES:usize=8*7*5*5;
const BUDGET_HINT:&str="For this exact context budget reference expose pub const fn migration_bounded_output(window:i64,prompt:i64,requested:i64,safety:Option<i64>)->Option<i64> using the actual bounded_output_tokens implementation. Return None for Python ValueError, otherwise Some(output). Test domain is integer inputs with window up to 131072, including negative/zero arguments and negative explicit safety. Preserve other source behavior; no separate dummy shim.";
const BUDGET_CHECK:&str=r#"
const _: () = {
    let windows = [-1i64,0,1,128,129,1024,16384,131072];
    let prompts = [-1i64,0,1,127,128,1023,131072];
    let requests = [-1i64,0,1,256,131072];
    let reserves = [None,Some(-1i64),Some(0),Some(128),Some(131072)];
    let mut w=0;
    while w<windows.len(){
        let mut p=0;
        while p<prompts.len(){
            let mut r=0;
            while r<requests.len(){
                let mut s=0;
                while s<reserves.len(){
                    let window=windows[w];let prompt=prompts[p];let requested=requests[r];let safety=reserves[s];
                    let reserve=match safety{Some(n)=>if n<0{0}else{n},None=>if window/10<128{128}else{window/10}};
                    let room=window-prompt-reserve;
                    let expected=if window<=0||requested<=0||prompt<0||room<=0{None}else{Some(if requested<room{requested}else{room})};
                    let same=match (migration_bounded_output(window,prompt,requested,safety),expected){
                        (None,None)=>true,(Some(a),Some(b))=>a==b,_=>false
                    };
                    let _:u8=[0u8;1][(!same) as usize];
                    s+=1;
                }
                r+=1;
            }
            p+=1;
        }
        w+=1;
    }
};
"#;
// SM-16: extend the existing exact-source const screen lane. These
// controller-owned reference cases cover a pure numeric DPI contract and
// the actual idle-unload predicate, not Windows API or full module parity.
// Unsupported source versions still receive no behavioral credit.
const DPI_PATH:&str="blackchpok_ide/hidpi.py";
const DPI_BLOB:&str="9e3b59c5a8a8b4289670f1d1681607c9503a02e8";
const DPI_HINT:&str="Expose pub const fn migration_dpi_scale(dpi:f64)->f64 through the actual scale_for numeric implementation, including nonfinite values and nonpositive DPI. Preserve other source behavior and validation. No separate dummy test implementation.";
const DPI_CHECK:&str=r#"
const _: () = {
    let inputs=[f64::NAN,f64::INFINITY,f64::NEG_INFINITY,-96.0,-0.0,0.0,0.5,48.0,72.0,96.0,120.0,144.0,192.0,288.0,384.0];
    let expected=[1.0,1.0,1.0,1.0,1.0,1.0,0.5/96.0,0.5,0.75,1.0,1.25,1.5,2.0,3.0,4.0];
    let mut i=0;
    while i<inputs.len(){
        let _:u8=[0u8;1][(migration_dpi_scale(inputs[i])!=expected[i]) as usize];
        i+=1;
    }
};
"#;
const POWER_PATH:&str="blackchpok_ide/power.py";
const POWER_BLOB:&str="71da27742c321a262db9af48db439d0ef2307dcd";
const POWER_HINT:&str="Expose pub const fn migration_should_unload(enabled:bool,loaded:bool,autonomous:bool,busy:bool,unload_while_busy:bool,idle_seconds:i64,threshold:i64)->bool through the actual IdleTracker.should_unload decision with nonnegative measured integer idle seconds and normalized thresholds. Preserve all other source behavior. No separate dummy shim.";
const POWER_CHECK:&str=r#"
const _: () = {
    let thresholds=[60i64,300,1800];
    let idle=[0i64,59,60,61,299,300,301,1799,1800,1801,i64::MAX];
    let mut flags=0u32;
    while flags<32{
        let enabled=flags&1!=0;
        let loaded=flags&2!=0;
        let autonomous=flags&4!=0;
        let busy=flags&8!=0;
        let allowed=flags&16!=0;
        let mut i=0;
        while i<thresholds.len(){
            let mut j=0;
            while j<idle.len(){
                let expected=enabled&&loaded&&!autonomous&&(!busy||allowed)&&idle[j]>=thresholds[i];
                let _:u8=[0u8;1][(migration_should_unload(enabled,loaded,autonomous,busy,allowed,idle[j],thresholds[i])!=expected) as usize];
                j+=1;
            }
            i+=1;
        }
        flags+=1;
    }
};
"#;
fn oracle(path:&str,blob:&str)->Option<&'static str>{
    match (path,blob){(PATH,BLOB)=>Some(CHECK),(BUDGET_PATH,BUDGET_BLOB)=>Some(BUDGET_CHECK),(GEOMETRY_PATH,GEOMETRY_BLOB)=>Some(GEOMETRY_CHECK),(DPI_PATH,DPI_BLOB)=>Some(DPI_CHECK),(POWER_PATH,POWER_BLOB)=>Some(POWER_CHECK),_=>None}
}
pub fn blackchpok_cases(path:&str,blob:&str)->Option<usize>{
    match (path,blob){(PATH,BLOB)=>Some(CASES),(BUDGET_PATH,BUDGET_BLOB)=>Some(BUDGET_CASES),(GEOMETRY_PATH,GEOMETRY_BLOB)=>Some(60),(DPI_PATH,DPI_BLOB)=>Some(15),(POWER_PATH,POWER_BLOB)=>Some(32*3*11),_=>None}
}
pub fn blackchpok_probe_source(path:&str,blob:&str,code:&str)->Option<String>{
    let check=oracle(path,blob)?;
    if code.trim().is_empty()||code.contains('\0')||code.len().checked_add(check.len())?>65536{return None;}
    let mut full=code.to_owned();full.push_str(check);Some(full)
}

// Shared local/public candidate contract lane. The failed receipt belongs
// to the complete probe, never manufacture a failed receipt for bare code.
use crate::{native_migration_compiler::{Receipt,State,Error,sha256},
    native_migration_pipeline::{Compiler,Model},
    native_migration_drafts::{read,write_new,Screen},
    native_migration_point::RepairStrategy};
use std::{io,path::{Path,PathBuf}};
fn invalid()->io::Error{io::Error::new(io::ErrorKind::InvalidData,"Contract repair evidence invalid")}
fn receipt_path(root:&Path,image:&str,code:&str)->io::Result<PathBuf>{
    let id=image.strip_prefix("sha256:").filter(|s|s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))).ok_or_else(invalid)?;
    Ok(root.join(format!("contract-{id}-{}.receipt",sha256(code.as_bytes()))))
}
fn checked(root:&Path,code:&str,compiler:&mut impl Compiler)->io::Result<Option<Receipt>>{
    let image=compiler.image().to_owned();
    let path=receipt_path(root,&image,code)?;
    if let Some(raw)=read(&path,65536)?{
        let r=Receipt::decode(&raw,code,&image).map_err(|_|invalid())?;
        if r.state==State::Blocked{return Err(invalid());}
        return Ok(Some(r));
    }
    let r=match compiler.check(code){
        Ok(r) if r.state!=State::Blocked=>r,
        Ok(_)|Err(Error::Policy|Error::CandidateIncomplete)=>return Ok(None),
        Err(e)=>return Err(io::Error::other(format!("Contract compiler stopped: {e:?}"))),
    };
    let raw=r.encode();
    Receipt::decode(raw.as_bytes(),code,&image).map_err(|_|invalid())?;
    write_new(&path,raw.as_bytes())?;
    Ok(Some(r))
}
fn prefix(root:&Path,image:&str,path:&str,blob:&str,original:&str)->io::Result<PathBuf>{
    let probe=probe_source(path,blob,original).ok_or_else(invalid)?;
    let receipt=receipt_path(root,image,&probe)?;
    Ok(receipt.with_extension("behavior"))
}
fn record_code(raw:&[u8],identity:&str,path:&str,blob:&str)->io::Result<String>{
    let record=std::str::from_utf8(raw).map_err(|_|invalid())?;
    let (header,code)=record.strip_prefix(identity).and_then(|s|s.split_once('\n')).ok_or_else(invalid)?;
    if header!=format!("{}\t{}",code.len(),sha256(code.as_bytes()))||probe_source(path,blob,code).is_none(){return Err(invalid());}
    Ok(code.into())
}
fn corrected_code(path:&str,blob:&str,original:&str,answer:&str)->Option<String>{
    let code=answer.strip_suffix(oracle(path,blob)?)?;
    if code==original||probe_source(path,blob,code).is_none(){return None;}
    Some(code.into())
}
/// A winner must have both real, independently bound receipts. The
/// original and every failed attempt stay immutable; no acceptance credit.
pub(crate) fn blackchpok_winner(root:&Path,image:&str,path:&str,blob:&str,original:&str)->io::Result<Option<(String,Receipt,u64)>>{
    let base=prefix(root,image,path,blob,original)?;
    let Some(raw)=read(&base.with_extension("behavior-winner"),65536+1024)?else{return Ok(None);};
    let identity=format!("BC-CONTRACT-WINNER-1\n{}\n",sha256(original.as_bytes()));
    let text=std::str::from_utf8(&raw).map_err(|_|invalid())?;
    let (n,rest)=text.strip_prefix(&identity).and_then(|s|s.split_once('\n')).ok_or_else(invalid)?;
    let round=n.parse::<u64>().ok().filter(|v|*v>0&&v.to_string()==n).ok_or_else(invalid)?;
    let code=record_code(rest.as_bytes(),"",path,blob)?;
    let probe=probe_source(path,blob,&code).ok_or_else(invalid)?;
    let load=|input:&str|->io::Result<Receipt>{
        let raw=read(&receipt_path(root,image,input)?,65536)?.ok_or_else(invalid)?;
        let r=Receipt::decode(&raw,input,image).map_err(|_|invalid())?;
        if r.state!=State::Compiled{return Err(invalid());}
        Ok(r)
    };
    let bare=load(&code)?;load(&probe)?;
    Ok(Some((code,bare,round)))
}
/// Review-only alternatives for compilable lexical stub findings. No
/// compiler result is forged, no existing candidate or receipt is replaced,
/// and no metadata/semantic acceptance counter is changed. At most two
/// completed trials per exact source, original bytes and compiler image.
/// A clean lexical result is not evidence that a stub was truly implemented.
pub(crate) fn blackchpok_review_compiled_trial(root:&Path,path:&str,blob:&str,source:&str,original:&str,meta:&Receipt,
    compiler:&mut impl Compiler,model:&dyn Model,stop:&impl Fn()->bool)->io::Result<()>{
    use crate::native_local_model::Error as ModelError;
    if !has_stub_marker(original)||stop(){return Ok(());}
    if crate::native_public_migration::git_blob(source.as_bytes())!=blob||
        meta.state!=State::Compiled||Receipt::decode(meta.encode().as_bytes(),original,compiler.image()).is_err(){return Err(invalid());}
    if oracle_is_appended(original){return Ok(());}
    let image=compiler.image().to_owned();
    let key=sha256(format!("BC-STATIC-REVIEW-1\n{path}\n{blob}\n{}\n{image}\n",meta.sha256).as_bytes());
    let before=static_findings(source,original);
    let improved=|code:&str|->bool{
        let after=static_findings(source,code);
        code!=original&&!code.trim().is_empty()&&!code.contains('\0')&&code.len()<=65536&&
            !after.contains(&ReviewFinding::Stub)&&after.iter().all(|f|before.contains(f))
    };
    for attempt in 1..=2{
        if stop(){return Ok(());}
        let identity=format!("BC-STATIC-REVIEW-TRIAL-1\n{key}\n{attempt}\n");
        let request=root.join(format!("static-review-{key}-{attempt}.trial"));
        let rejection=root.join(format!("static-review-{key}-{attempt}.rejected"));
        if let Some(raw)=read(&rejection,1024)?{
            if read(&request,66560)?.is_some(){return Err(invalid());}
            let text=std::str::from_utf8(&raw).map_err(|_|invalid())?;
            if !matches!(text.strip_prefix(&identity),Some("InvalidResponse\n"|"ContextFull\n"|"Truncated\n")){return Err(invalid());}
            continue;
        }
        let (code,fresh)=if let Some(raw)=read(&request,66560)?{
            let record=std::str::from_utf8(&raw).map_err(|_|invalid())?;
            let (header,code)=record.strip_prefix(&identity).and_then(|v|v.split_once('\n')).ok_or_else(invalid)?;
            if header!=format!("{}\t{}",code.len(),sha256(code.as_bytes()))||code.len()>65536{return Err(invalid());}
            (code.to_owned(),false)
        }else{
            let c=match model.review_compiled(source,original,meta){
                Ok(c)=>c,
                Err(e @ (ModelError::InvalidResponse|ModelError::ContextFull|ModelError::Truncated))=>{
                    write_new(&rejection,format!("{identity}{e:?}\n").as_bytes())?;
                    println!("MIGRATION_STATIC_REPAIR\tstate=held\treason={e:?}\taccepted=0");
                    return Ok(());
                },
                Err(_)=>return Ok(()),
            };
            if stop(){return Ok(());}
            if c.prompt_tokens==0||c.generated_tokens==0||c.generated_tokens>c.output_budget||
                c.text.len()>65536||c.text.contains('\0')||c.text.trim().is_empty(){
                write_new(&rejection,format!("{identity}InvalidResponse\n").as_bytes())?;
                return Ok(());
            }
            let raw=format!("{identity}{}\t{}\n{}",c.text.len(),sha256(c.text.as_bytes()),c.text);
            write_new(&request,raw.as_bytes())?;
            (c.text,true)
        };
        if !improved(&code){
            if fresh{println!("MIGRATION_STATIC_REPAIR\tstate=findings_remain\taccepted=0");return Ok(());}
            continue;
        }
        if stop(){return Ok(());}
        let Some(r)=checked(root,&code,compiler)?else{return Ok(());};
        if r.state==State::Compiled{
            if let Some(probe)=probe_source(path,blob,&code){
                if stop(){return Ok(());}
                let Some(screen)=checked(root,&probe,compiler)?else{return Ok(());};
                if screen.state!=State::Compiled{if fresh{return Ok(());}continue;}
            }
            if fresh{println!("MIGRATION_STATIC_REPAIR\tstate=review_only\tsha256={}\taccepted=0",r.sha256);}
            return Ok(());
        }
        if fresh{return Ok(());}
    }
    Ok(())
}
/// Shared public/local wrapper when an actual compiled receipt is known.
pub(crate) fn blackchpok_screen_reviewed_round(root:&Path,path:&str,blob:&str,source:&str,original:&str,meta:&Receipt,
    compiler:&mut impl Compiler,repair:Option<(&dyn Model,u64)>,stop:&impl Fn()->bool)->io::Result<Screen>{
    if let Some((model,_))=repair{review_compiled_trial(root,path,blob,source,original,meta,compiler,model,stop)?;}
    screen_round(root,path,blob,source,original,compiler,repair,stop)
}
/// One local-only exact-edit repair per durable round. Model input is the
/// original Python and failed probe; reject any change to the oracle suffix.
/// Always compile corrected bare bytes AND a fresh trusted appended probe.
/// Never send either Rust candidate or the repair prompt to a cloud model.
pub(crate) fn blackchpok_screen_round(root:&Path,path:&str,blob:&str,source:&str,original:&str,
    compiler:&mut impl Compiler,repair:Option<(&dyn Model,u64)>,stop:&impl Fn()->bool)->io::Result<Screen>{
    if oracle(path,blob).is_none(){return Ok(Screen::Unsupported);}
    if crate::native_public_migration::git_blob(source.as_bytes())!=blob{return Err(invalid());}
    let Some(probe)=probe_source(path,blob,original)else{return Ok(Screen::Pending);};
    let image=compiler.image().to_owned();
    if winner(root,&image,path,blob,original)?.is_some(){return Ok(Screen::Passed);}
    if stop(){return Ok(Screen::Pending);}
    let Some(failure)=checked(root,&probe,compiler)?else{return Ok(Screen::Pending);};
    if failure.state==State::Compiled{return Ok(Screen::Passed);}
    let Some((model,round))=repair else{return Ok(Screen::Failed);};
    if round==0{return Err(invalid());}
    if stop(){return Ok(Screen::Pending);}
    let base=prefix(root,&image,path,blob,original)?;
    let request=base.with_extension(format!("behavior-round-{round}"));
    let identity=format!("BC-CONTRACT-REPAIR-1\n{}\n{image}\n{round}\n",failure.sha256);
    let code=if let Some(raw)=read(&request,65536+1024)?{record_code(&raw,&identity,path,blob)?}
    else{
        let completion=match model.repair_with_strategy(source,&probe,&failure,RepairStrategy::for_attempt(round)){
            Ok(c)=>c,
            Err(_)=>return Ok(Screen::Failed),
        };
        if completion.prompt_tokens==0||completion.generated_tokens==0||completion.generated_tokens>completion.output_budget{return Ok(Screen::Failed);}
        let Some(code)=corrected_code(path,blob,original,&completion.text)else{return Ok(Screen::Failed);};
        let raw=format!("{identity}{}\t{}\n{code}",code.len(),sha256(code.as_bytes()));
        write_new(&request,raw.as_bytes())?;
        record_code(&read(&request,65536+1024)?.ok_or_else(invalid)?,&identity,path,blob)?
    };
    if code==original{return Err(invalid());}
    if stop(){return Ok(Screen::Pending);}
    let Some(bare)=checked(root,&code,compiler)?else{return Ok(Screen::Pending);};
    if bare.state!=State::Compiled{return Ok(Screen::Failed);}
    if stop(){return Ok(Screen::Pending);}
    let corrected=probe_source(path,blob,&code).ok_or_else(invalid)?;
    let Some(screen)=checked(root,&corrected,compiler)?else{return Ok(Screen::Pending);};
    if screen.state!=State::Compiled{return Ok(Screen::Failed);}
    let raw=format!("BC-CONTRACT-WINNER-1\n{}\n{round}\n{}\t{}\n{code}",sha256(original.as_bytes()),code.len(),sha256(code.as_bytes()));
    write_new(&base.with_extension("behavior-winner"),raw.as_bytes())?;
    if winner(root,&image,path,blob,original)?.is_none(){return Err(invalid());}
    Ok(Screen::Passed)
}
pub(crate) fn blackchpok_screen_as_state(screen:Screen)->State{
    match screen{Screen::Passed|Screen::Unsupported=>State::Compiled,Screen::Failed=>State::Failed,Screen::Pending=>State::Blocked}
}
pub(crate) fn blackchpok_oracle_start(draft:&str)->Option<usize>{
    [CHECK,BUDGET_CHECK,GEOMETRY_CHECK,DPI_CHECK,POWER_CHECK].into_iter().find_map(|check|draft.strip_suffix(check).map(str::len))
}
pub(crate) fn blackchpok_oracle_is_appended(draft:&str)->bool{oracle_start(draft).is_some()}

#[cfg(test)]
mod tests{
    use super::*;

    #[test]
    fn compiled_stub_review_trials_are_separate_bounded_and_resume(){
        use crate::native_local_model::{Completion,Error as ModelError};
        use std::{cell::Cell,fs};
        const OLD:&str="fn f()->i32 { /* Placeholder */ 0 }";
        const NEW:&str="fn f()->i32 { 1 }";
        struct Local(Cell<usize>);
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{unreachable!()}
            fn repair(&self,_:&str,_:&str,_:&Receipt)->Result<Completion,ModelError>{unreachable!()}
            fn review_compiled(&self,source:&str,draft:&str,r:&Receipt)->Result<Completion,ModelError>{
                self.0.set(self.0.get()+1);
                assert_eq!(source,"def f(): return 1");assert_eq!(draft,OLD);assert_eq!(r.state,State::Compiled);
                Ok(Completion{text:NEW.into(),prompt_tokens:20,generated_tokens:10,output_budget:32})
            }
        }
        struct Guardian{image:String,calls:usize,allow:bool}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,Error>{
                self.calls+=1;assert_eq!(code,NEW);
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),
                    state:if self.allow{State::Compiled}else{State::Failed},
                    codes:if self.allow{vec![]}else{vec!["E0308".into()]},locations:vec![],suggestions:vec![]})
            }
        }
        let source="def f(): return 1";let blob=crate::native_public_migration::git_blob(source.as_bytes());
        let root=std::env::temp_dir().join(format!("bc-static-roles-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        struct Clean(std::path::PathBuf);impl Drop for Clean{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _clean=Clean(root.clone());
        for allow in [true,false]{
            let folder=root.join(if allow{"local"}else{"cloud"});fs::create_dir(&folder).unwrap();
            let mut guardian=Guardian{image:format!("sha256:{}","b".repeat(64)),calls:0,allow};
            let meta=Receipt{sha256:sha256(OLD.as_bytes()),image:guardian.image.clone(),state:State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]};
            let model=Local(Cell::new(0));
            for _ in 0..3{review_compiled_trial(&folder,"a.py",&blob,source,OLD,&meta,&mut guardian,&model,&||false).unwrap();}
            assert_eq!(model.0.get(),if allow{1}else{2});assert_eq!(guardian.calls,1);
            assert_eq!(meta.sha256,sha256(OLD.as_bytes()));
            assert!(review_compiled_trial(&folder,"a.py",&blob,"changed",OLD,&meta,&mut guardian,&model,&||false).is_err());
        }
    }
    #[test]
    fn reference_static_triage_distinguishes_stub_missing_and_risk_without_acceptance(){
        use ReviewFinding::*;
        let source="class Choice:\n    def same_choice(self, other):\n        return self == other\n";
        let draft="use std::os::windows::ffi::OsStrExt;\nstruct Choice;\nfn same_choice()->bool { /* Placeholder */ true }\nfn risk(){ unsafe { f().unwrap(); } }";
        assert_eq!(static_findings(source,draft),vec![Stub,Unsafe,Platform,Panic]);
        assert_eq!(static_findings(source,"struct Choice;"),vec![Missing]);
        assert!(static_findings("def f(): return 1\n","fn f()->i32 { 1 }").is_empty());
        assert!(static_findings("value = '''","fn f() {}").contains(&IncompleteSource));
        assert!(!has_stub_marker("fn stub_name() {}"));
        assert!(has_stub_marker("// FIXME"));
    }
    #[test]
    fn blackchpok_missing_symbol_hints_are_bounded_and_preserve_lexical_findings(){
        let source="class Failure:\n    def read_output(self):\n        return 1\n    def write_input(self):\n        return 2\n";
        let draft="struct Failure;\nfn blackchpok_read_output()->i32 { 1 }";
        let (findings,names)=blackchpok_static_review_details(source,draft);
        assert_eq!(findings,vec![ReviewFinding::Missing]);
        assert_eq!(findings,blackchpok_static_findings(source,draft));
        assert_eq!(names,vec!["write_input"]);
        let source=(0..30).map(|i|format!("def function_{i}(): return {i}\n")).collect::<String>();
        let (findings,names)=blackchpok_static_review_details(&source,"fn unrelated() {}");
        assert_eq!(findings,vec![ReviewFinding::Missing]);
        assert_eq!(names.len(),8);
        assert!(names.iter().map(|s|s.len()+2).sum::<usize>()<=256);
        let (all_findings,all_names)=blackchpok_static_review_snapshot(&source,"fn unrelated() {}");
        assert_eq!(all_findings,findings);
        assert_eq!(all_names.len(),30);
        assert!(all_names.iter().any(|name|name=="function_29"));
        let (findings,names)=blackchpok_static_review_details("def absent(): return 1\nvalue = '''","fn other() {}");
        assert!(findings.contains(&ReviewFinding::IncompleteSource));
        assert!(names.is_empty());
    }
    #[test]
    fn blackchpok_review_detects_deferred_logic_and_accepts_prefixed_name_hint(){
        use ReviewFinding::*;
        let source="def calculate(): return 1";
        let draft="fn blackchpok_calculate()->i32 {\n    // Implement calculation logic\n    0\n}";
        assert_eq!(blackchpok_static_findings(source,draft),vec![Stub]);
        assert!(blackchpok_static_findings(source,"fn blackchpok_calculate()->i32 { 1 }").is_empty());
        assert_eq!(blackchpok_static_findings(source,"fn blackchpok_calculate_extra()->i32 { 1 }"),vec![Missing]);
        assert!(blackchpok_has_stub_marker("// Implement this here."));
        assert!(!blackchpok_has_stub_marker("// Implements the calculation logic."));
        assert!(!blackchpok_has_stub_marker("let s = \"Implement calculation logic\";"));
    }
    #[test]
    fn role_rehearsal_wrong_but_compilable_local_and_cloud_repair_resume(){
        use crate::native_local_model::{Completion,Error as ModelError};
        use std::{cell::Cell,fs};
        const BAD:&str="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32{1}";
        const GOOD:&str="pub const fn migration_retention(mode:u32,intent:u32,steps:i32,flags:u32)->u32{match mode{1=>1,2=>3,_ if steps<0||steps>=6||flags&3!=0=>3,_ if flags&4!=0||flags&8==0||intent==2=>2,_=>1}}";
        struct Local{calls:Cell<usize>,tamper:bool}
        impl Model for Local{
            fn translate(&self,_:&str)->Result<Completion,ModelError>{unreachable!()}
            fn repair(&self,_:&str,draft:&str,r:&Receipt)->Result<Completion,ModelError>{
                self.calls.set(self.calls.get()+1);
                assert_eq!(r.sha256,sha256(draft.as_bytes()));assert_eq!(r.state,State::Failed);
                let json=format!("{{\"base_sha256\":\"{}\",\"edits\":[{{\"old\":{},\"new\":{}}}]}}",r.sha256,
                    crate::native_local_model::quote(BAD),crate::native_local_model::quote(GOOD));
                let mut text=crate::native_migration_point::apply(draft,r,&json).unwrap();
                if self.tamper{text=text.replace("let expected","let altered");}
                Ok(Completion{text,prompt_tokens:20,generated_tokens:10,output_budget:32})
            }
        }
        // Only these four checked-in fixture byte strings may reach the host
        // rustc. The real Guardian is not used or impersonated as evidence.
        struct Guardian{image:String,calls:usize,folder:std::path::PathBuf}
        impl Compiler for Guardian{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,Error>{
                self.calls+=1;
                let bad_probe=probe_source(PATH,BLOB,BAD).unwrap();
                let good_probe=probe_source(PATH,BLOB,GOOD).unwrap();
                assert!([BAD,GOOD,bad_probe.as_str(),good_probe.as_str()].contains(&code),"only checked-in fixture text may be compiled");
                let source=self.folder.join(format!("fixture_{}.rs",self.calls));
                fs::write(&source,code).unwrap();
                let rustc=std::env::var_os("RUSTC").unwrap_or_else(||"rustc".into());
                let result=std::process::Command::new(rustc).args(["--edition=2021","--crate-type=lib","--emit=metadata","-F","unsafe_code","-o"])
                    .arg(self.folder.join(format!("fixture_{}.rmeta",self.calls))).arg(&source).output().unwrap();
                let state=if result.status.success(){State::Compiled}else{
                    assert!(String::from_utf8_lossy(&result.stderr).contains("E0080"));
                    State::Failed
                };
                assert_eq!(state,if code==bad_probe{State::Failed}else{State::Compiled});
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),state,
                    codes:if state==State::Failed{vec!["E0080".into()]}else{vec![]},locations:vec![],suggestions:vec![]})
            }
        }
        let source=include_str!("../blackchpok_ide/context_policy.py").replace("\r\n","\n");
        let root=std::env::temp_dir().join(format!("bc-contract-roles-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        struct Clean(std::path::PathBuf);impl Drop for Clean{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _clean=Clean(root.clone());
        let image=format!("sha256:{}","b".repeat(64));
        for lane in ["local","cloud"]{
            let folder=root.join(lane);fs::create_dir(&folder).unwrap();
            let mut guardian=Guardian{image:image.clone(),calls:0,folder:folder.clone()};
            let bad=Local{calls:Cell::new(0),tamper:true};
            let good=Local{calls:Cell::new(0),tamper:false};
            assert_eq!(screen_round(&folder,PATH,BLOB,&source,BAD,&mut guardian,None,&||false).unwrap(),Screen::Failed);
            assert_eq!(screen_round(&folder,PATH,BLOB,&source,BAD,&mut guardian,Some((&bad,1)),&||false).unwrap(),Screen::Failed);
            assert_eq!(bad.calls.get(),1);assert_eq!(guardian.calls,1);
            assert_eq!(screen_round(&folder,PATH,BLOB,&source,BAD,&mut guardian,Some((&good,2)),&||false).unwrap(),Screen::Passed);
            assert_eq!(good.calls.get(),1);assert_eq!(guardian.calls,3);
            assert_eq!(winner(&folder,&image,PATH,BLOB,BAD).unwrap().unwrap().0,GOOD);
            assert_eq!(screen_round(&folder,PATH,BLOB,&source,BAD,&mut guardian,Some((&good,3)),&||false).unwrap(),Screen::Passed);
            assert_eq!(good.calls.get(),1);assert_eq!(guardian.calls,3);
            assert!(screen_round(&folder,PATH,BLOB,"private changed source",BAD,&mut guardian,None,&||false).is_err());
        }
    }


    #[test]
    fn dpi_and_power_reference_screens_reject_wrong_but_compilable_candidates(){
        let dpi=include_str!("../blackchpok_ide/hidpi.py").replace("\r\n","\n");
        let power=include_str!("../blackchpok_ide/power.py").replace("\r\n","\n");
        assert_eq!(crate::native_public_migration::git_blob(dpi.as_bytes()),DPI_BLOB);
        assert_eq!(crate::native_public_migration::git_blob(power.as_bytes()),POWER_BLOB);
        assert_eq!(cases(DPI_PATH,DPI_BLOB),Some(15));
        assert_eq!(cases(POWER_PATH,POWER_BLOB),Some(1056));
        assert_eq!(hint(&dpi),DPI_HINT);assert_eq!(hint(&power),POWER_HINT);
        assert_eq!(part_hint(POWER_HINT,"    def should_unload(self):\n        pass\n"),POWER_HINT);
        assert!(part_hint(POWER_HINT,"    def touch(self):\n        pass\n").is_empty());
        let good="pub const fn migration_dpi_scale(dpi:f64)->f64{if dpi>0.0&&dpi<=f64::MAX{dpi/96.0}else{1.0}}";
        let bad="pub const fn migration_dpi_scale(_:f64)->f64{1.0}";
        check_examples(DPI_PATH,DPI_BLOB,good,bad);
        assert!(corrected_code(DPI_PATH,DPI_BLOB,bad,&format!("{good}{DPI_CHECK}")).is_some());
        assert!(corrected_code(DPI_PATH,DPI_BLOB,bad,&format!("{good}{POWER_CHECK}")).is_none());
        assert!(probe_source(DPI_PATH,POWER_BLOB,good).is_none());
        assert!(hint(&(dpi+"# changed")).is_empty());
        let good="pub const fn migration_should_unload(e:bool,l:bool,a:bool,b:bool,u:bool,i:i64,t:i64)->bool{e&&l&&!a&&(!b||u)&&i>=t}";
        let bad=good.replace("&&!a","");
        check_examples(POWER_PATH,POWER_BLOB,good,&bad);
        assert!(probe_source(POWER_PATH,"changed",good).is_none());
        assert!(hint(&(power+"# changed")).is_empty());
    }
    #[test]
    fn workspace_geometry_reference_is_screened(){
        let path="blackchpok_ide/workspace_geometry.py";
        let source=include_str!("../blackchpok_ide/workspace_geometry.py").replace("\r\n","\n");
        let blob=crate::native_public_migration::git_blob(source.as_bytes());
        assert_eq!(cases(path,&blob),Some(60));
        assert!(hint(&source).contains("migration_chat_editor"));
        let parts=crate::native_migration_parts::local_parts(&source).unwrap();
        let hints=parts.into_iter().filter(|r|!part_hint(hint(&source),&source[r.clone()]).is_empty()).count();
        assert_eq!(hints,1);
        assert!(part_hint("",&source).is_empty());
        assert_eq!(cases(path,BLOB),None);
        assert!(hint(&(source+"# changed")).is_empty());
        let good="pub const fn migration_chat_editor(w:i64,p:i64)->(i64,i64){
            if w<=0{return (0,0)}
            let cap=if w-420<w*46/100{w-420}else{w*46/100};
            let c=if w<680{w*260/680}else if p<260{260}else if p>cap{cap}else{p};
            (c,w-c)
        }";
        let wrong=good.replace("w*46","w*45");
        check_examples(path,&blob,good,&wrong);
    }
    #[test]
    fn budget_contract_rehearsal_real_compiler_and_independent_python_reference(){
        let source=include_str!("../blackchpok_ide/context_budget.py").replace("\r\n","\n");
        assert_eq!(crate::native_public_migration::git_blob(source.as_bytes()),BUDGET_BLOB);
        assert_eq!(cases(BUDGET_PATH,BUDGET_BLOB),Some(1400));
        assert!(!hint(&source).is_empty());
        const GOOD:&str="pub const fn migration_bounded_output(w:i64,p:i64,r:i64,s:Option<i64>)->Option<i64>{if w<=0||p<0||r<=0{return None;}let reserve=match s{Some(x)=>if x<0{0}else{x},None=>if w/10<128{128}else{w/10}};let room=w-p-reserve;if room<=0{None}else{Some(if room<r{room}else{r})}}";
        const BAD:&str="pub const fn migration_bounded_output(w:i64,p:i64,r:i64,s:Option<i64>)->Option<i64>{let _=(w,p,s);Some(r)}";
        check_examples(BUDGET_PATH,BUDGET_BLOB,GOOD,BAD);
        assert!(probe_source(BUDGET_PATH,BLOB,GOOD).is_none());
        assert!(corrected_code(BUDGET_PATH,BUDGET_BLOB,BAD,&format!("{GOOD}{BUDGET_CHECK}")).is_some());
        assert!(corrected_code(BUDGET_PATH,BUDGET_BLOB,BAD,&format!("{GOOD}{CHECK}")).is_none());
    }
    fn check_examples(path:&str,blob:&str,good:&str,bad:&str){
        use std::{fs,process::Command};
        let root=std::env::temp_dir().join(format!("bc-contract-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        struct Clean(std::path::PathBuf);impl Drop for Clean{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _clean=Clean(root.clone());
        for (name,code,ok) in [("local",good,true),("bare",bad,true),("cloud",bad,false),("repaired",good,true)]{
            let probe=if name=="bare"{code.to_owned()}else{probe_source(path,blob,code).unwrap()};
            assert_eq!(oracle_is_appended(&probe),name!="bare");
            let file=root.join(format!("{name}.rs"));fs::write(&file,probe).unwrap();
            let output=Command::new(std::env::var_os("RUSTC").unwrap_or_else(||"rustc".into()))
                .args(["--edition=2021","--crate-type=lib","--emit=metadata","-F","unsafe_code","-o"])
                .arg(root.join(format!("{name}.rmeta"))).arg(file).output().unwrap();
            assert_eq!(output.status.success(),ok,"{}",String::from_utf8_lossy(&output.stderr));
            if !ok{assert!(String::from_utf8_lossy(&output.stderr).contains("E0080"));}
        }
    }

    #[test]
    fn contract_is_pinned_and_never_replaces_candidate(){
        // Test fixture may be checked out as CRLF on Windows. Runtime
        // admission still uses exact git cat-file bytes, never normalization.
        let s=include_str!("../blackchpok_ide/context_policy.py").replace("\r\n","\n");
        assert_eq!(crate::native_public_migration::git_blob(s.as_bytes()),BLOB);
        assert!(!hint(&s).is_empty());assert!(hint("def other(): pass").is_empty());
        let code="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32{0}";
        let full=probe_source(PATH,BLOB,code).unwrap();
        assert!(full.starts_with(code));assert!(full.contains("migration_retention(mode,intent,steps[i],flags)"));
        assert!(probe_source(PATH,"changed",code).is_none());
        assert!(probe_source("other.py",BLOB,code).is_none());
        assert_eq!(CASES,768);
    }
    #[test]
    fn reviewed_const_reference_passes_and_wrong_reference_fails_compiler(){
        // Only checked-in, trusted fixtures go to the host compiler in this
        // test. Model-generated code goes exclusively to Guardian.
        use std::{fs,process::Command};
        let dir=std::env::temp_dir().join(format!("chpok-contract-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _guard=Cleanup(dir.clone());
        let good="pub const fn migration_retention(mode:u32,intent:u32,steps:i32,flags:u32)->u32 {
            match mode {1=>1,2=>3,_ if steps<0 || steps>=6 || flags&3!=0=>3,
            _ if flags&4!=0 || flags&8==0 || intent==2=>2,_=>1}
        }";
        let bad="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32 {1}";
        for (name,code,expected) in [("good",good,true),("bad",bad,false)]{
            let source=dir.join(format!("{name}.rs"));
            fs::write(&source,probe_source(PATH,BLOB,code).unwrap()).unwrap();
            let rustc=std::env::var_os("RUSTC").unwrap_or_else(||"rustc".into());
            let output=Command::new(rustc).args(["--edition=2021","--crate-type=lib","--emit=metadata","-F","unsafe_code","-o"])
                .arg(dir.join(format!("{name}.rmeta"))).arg(source).output().unwrap();
            assert_eq!(output.status.success(),expected,"{}",String::from_utf8_lossy(&output.stderr));
            if !expected{assert!(String::from_utf8_lossy(&output.stderr).contains("E0080"));}
        }
    }
}

// Legacy API names are re-exports of the same function items.
pub(crate) use self::blackchpok_has_stub_marker as has_stub_marker;
pub(crate) use self::blackchpok_static_findings as static_findings;
pub(crate) use self::blackchpok_emit_static_review as emit_static_review;
pub use self::blackchpok_hint as hint;
pub(crate) use self::blackchpok_part_hint as part_hint;
pub use self::blackchpok_cases as cases;
pub use self::blackchpok_probe_source as probe_source;
pub(crate) use self::blackchpok_winner as winner;
pub(crate) use self::blackchpok_review_compiled_trial as review_compiled_trial;
pub(crate) use self::blackchpok_screen_reviewed_round as screen_reviewed_round;
pub(crate) use self::blackchpok_screen_round as screen_round;
pub(crate) use self::blackchpok_screen_as_state as screen_as_state;
pub(crate) use self::blackchpok_oracle_start as oracle_start;
pub(crate) use self::blackchpok_oracle_is_appended as oracle_is_appended;

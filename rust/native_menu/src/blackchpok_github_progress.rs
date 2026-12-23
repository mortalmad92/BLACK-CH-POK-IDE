//! Owner-authorized collaboration: public aggregate channel and separately
//! enabled private review snapshots. Neither channel executes draft code.
use eframe::egui;
use std::{fs,io::{Read,Write},path::Path};
use blackchpok_point_edit::native_migration_compiler::{sha256,Receipt,State};
use std::{path::PathBuf,process::{Command,Stdio},sync::{Arc,atomic::{AtomicBool,Ordering},mpsc},thread,time::{Duration,Instant}};
pub const URL:&str="https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/62";
const ROUTE:&str="repos/mortalmad92/BLACK-CH-POK-IDE/issues/62";
const INTERVAL:Duration=Duration::from_secs(300);
const DEADLINE:Duration=Duration::from_secs(20);

#[derive(Default)]
pub struct Progress{
    pub inventory:Option<usize>,pub processed:usize,pub drafts:usize,
    pub chunks:u64,pub metadata:Option<usize>,pub accepted:Option<usize>,
    pub local_replies:u64,pub local_errors:u64,pub failures:u64,
    pub cloud_models:usize,pub cloud_requests:u64,pub cloud_errors:u64,
    pub cloud_saves:usize,pub local_running:bool,pub cloud_running:bool,
    pub local_rate:Option<f64>,pub round:Option<u64>,
}
impl Progress{
    fn body(&self)->String{
        let number=|v:Option<usize>|v.map(|n|n.to_string()).unwrap_or_else(||"unknown".into());
        let rate=self.local_rate.filter(|v|v.is_finite()&&*v>=0.).map(|v|format!("{v:.2}")).unwrap_or_else(||"unknown".into());
        format!("<!-- blackchpok-public-progress-v1 -->\nOwner-enabled aggregate snapshot. Not acceptance evidence. Counts refer to the reporting session and may include recovered evidence. Lane snapshots are not atomic.\n\n| Metric | Observed |\n|---|---:|\n| Local worker running | {} |\n| Cloud worker running | {} |\n| Inventory | {} |\n| Processed slots | {} |\n| Verified draft slots | {} |\n| Chunk save/recovery events | {} |\n| Metadata compiled | {} |\n| Accepted | {} |\n| Local replies | {} |\n| Local errors | {} |\n| Pipeline failures | {} |\n| Last measured local tok/s | {} |\n| Round | {:?} |\n| Catalog models | {} |\n| Cloud requests | {} |\n| Cloud errors | {} |\n| Observed saved cloud tasks (including restored) | {} |\n\nNo credentials, source text, file names, machine paths, endpoint identifiers or raw logs are published.\n",self.local_running,self.cloud_running,number(self.inventory),self.processed,self.drafts,self.chunks,number(self.metadata),number(self.accepted),self.local_replies,self.local_errors,self.failures,rate,self.round,self.cloud_models,self.cloud_requests,self.cloud_errors,self.cloud_saves)
    }
}
fn gh_path()->Option<PathBuf>{
    #[cfg(windows)]
    let candidates=["ProgramFiles","ProgramFiles(x86)"].into_iter().filter_map(std::env::var_os).map(|p|PathBuf::from(p).join("GitHub CLI").join("gh.exe")).collect::<Vec<_>>();
    #[cfg(not(windows))]
    let candidates=vec![PathBuf::from("/usr/bin/gh"),PathBuf::from("/usr/local/bin/gh"),PathBuf::from("/opt/homebrew/bin/gh")];
    candidates.into_iter().find(|p|p.is_absolute()&&p.is_file())
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum Status{#[default] Disabled,Waiting,Sending,Published,Unavailable,Failed,PrivateDestinationRequired,NoCandidates,SnapshotTooLarge}
fn send(progress:Progress,cancel:&AtomicBool)->Status{
    if cancel.load(Ordering::Acquire){return Status::Disabled;}
    let Some(exe)=gh_path()else{return Status::Unavailable;};
    let mut cmd=Command::new(exe);
    cmd.args(["api","--hostname","github.com","--method","PATCH",ROUTE,"--raw-field"])
        .arg(format!("body={}",progress.body()))
        .env("GH_PROMPT_DISABLED","1").env("GH_NO_UPDATE_NOTIFIER","1")
        .env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN")
        .env_remove("GH_ENTERPRISE_TOKEN").env_remove("GITHUB_ENTERPRISE_TOKEN")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    let Ok(mut child)=cmd.spawn()else{return Status::Unavailable;};
    let start=Instant::now();
    loop{
        match child.try_wait(){
            Ok(Some(exit))=>return if exit.success(){Status::Published}else{Status::Failed},
            Ok(None)=>(),
            Err(_)=>{let _=child.kill();let _=child.wait();return Status::Failed;}
        }
        if cancel.load(Ordering::Acquire)||start.elapsed()>=DEADLINE{
            let _=child.kill();let _=child.wait();
            return if cancel.load(Ordering::Acquire){Status::Disabled}else{Status::Failed};
        }
        thread::sleep(Duration::from_millis(100));
    }
}
#[derive(Default)]
pub struct Publisher{
    enabled:bool,next:Option<Instant>,pending:Option<mpsc::Receiver<Status>>,
    cancel:Option<Arc<AtomicBool>>,status:Status,
}
impl Publisher{
    /// The owner explicitly enabled aggregate-only publication by default
    /// for Supervisor. Source-code transfer retains independent opt-in.
    pub fn blackchpok_public_default()->Self{
        let mut p=Self::default();p.set_enabled(true);p
    }
    pub fn enabled(&self)->bool{self.enabled}
    pub fn status(&self)->Status{self.status}
    pub fn set_enabled(&mut self,enabled:bool){
        if self.enabled==enabled{return;}
        self.enabled=enabled;
        if !enabled{
            if let Some(c)=&self.cancel{c.store(true,Ordering::Release);}
            self.status=Status::Disabled;
        }else{
            self.status=Status::Waiting;
        }
    }
    pub fn poll(&mut self,ctx:&egui::Context){
        if let Some(rx)=&self.pending{
            let result=match rx.try_recv(){
                Ok(status)=>Some(status),
                Err(mpsc::TryRecvError::Disconnected)=>Some(Status::Failed),
                Err(mpsc::TryRecvError::Empty)=>None,
            };
            if let Some(status)=result{
                self.pending=None;self.cancel=None;
                self.status=if self.enabled{status}else{Status::Disabled};
            }else{ctx.request_repaint_after(Duration::from_millis(200));}
        }
        if self.enabled{
            if let Some(next)=self.next{let delay=next.saturating_duration_since(Instant::now());if !delay.is_zero(){ctx.request_repaint_after(delay);}}
        }
    }
    pub fn ready(&self)->bool{self.enabled&&self.pending.is_none()&&self.next.is_none_or(|t|Instant::now()>=t)}
    pub fn submit(&mut self,progress:Progress,ctx:&egui::Context){
        self.blackchpok_submit_job(ctx,move|halt|send(progress,halt));
    }
    pub fn blackchpok_submit_review(&mut self,source:BlackchpokReviewSource,ctx:&egui::Context)->bool{
        self.blackchpok_submit_job(ctx,move|halt|blackchpok_send_review(source,halt))
    }
    pub fn blackchpok_in_flight(&self)->bool{self.pending.is_some()}
    fn blackchpok_submit_job(&mut self,ctx:&egui::Context,task:impl FnOnce(&AtomicBool)->Status+Send+'static)->bool{
        if !self.ready(){return false;}
        self.next=Some(Instant::now()+INTERVAL);
        let (tx,rx)=mpsc::channel();let cancel=Arc::new(AtomicBool::new(false));
        let halt=cancel.clone();let gui=ctx.clone();
        match thread::Builder::new().name("blackchpok-github-sync".into()).spawn(move||{
            let status=task(&halt);let _=tx.send(status);gui.request_repaint();
        }){
            Ok(_)=>{self.pending=Some(rx);self.cancel=Some(cancel);self.status=Status::Sending;true},
            Err(_)=>{self.status=Status::Failed;false},
        }
    }
}
impl Drop for Publisher{fn drop(&mut self){if let Some(c)=&self.cancel{c.store(true,Ordering::Release);}}}

pub const BLACKCHPOK_PRIVATE_REVIEW_REPO:&str="mortalmad92/BLACKCHPOK-REVIEW";
const BLACKCHPOK_PRIVATE_ROUTE:&str="repos/mortalmad92/BLACKCHPOK-REVIEW";
pub const BLACKCHPOK_PRIVATE_REVIEW_URL:&str="https://github.com/mortalmad92/BLACKCHPOK-REVIEW";
const BLACKCHPOK_TREE_LIMIT:usize=8*1024*1024;
const BLACKCHPOK_MANIFEST_LIMIT:usize=512*1024;
const BLACKCHPOK_DRAFT_LIMIT:usize=4*1024*1024;
#[derive(Clone,PartialEq,Eq)]
pub struct BlackchpokReviewSource{pub root:PathBuf,pub exe:PathBuf,pub profile:PathBuf,pub revision:String,pub image:String}

fn blackchpok_oid(s:&str,len:usize)->bool{
    s.len()==len&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))
}
fn blackchpok_json_string(s:&str)->String{
    let mut out=String::from("\"");
    for c in s.chars(){match c{
        '"'=>out.push_str("\\\""),'\\'=>out.push_str("\\\\"),
        '\n'=>out.push_str("\\n"),'\r'=>out.push_str("\\r"),'\t'=>out.push_str("\\t"),
        c if c<='\u{1f}'=>{use std::fmt::Write as _;let _=write!(out,"\\u{:04x}",c as u32);},
        c=>out.push(c),
    }}
    out.push('"');out
}
fn blackchpok_plain_read(path:&Path,max:usize)->Result<Vec<u8>,Status>{
    let m=fs::symlink_metadata(path).map_err(|_|Status::Failed)?;
    if !m.is_file()||m.file_type().is_symlink()||m.len()>max as u64{return Err(Status::Failed);}
    #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return Err(Status::Failed);}}
    let mut bytes=Vec::new();
    fs::File::open(path).and_then(|f|f.take(max as u64+1).read_to_end(&mut bytes)).map_err(|_|Status::Failed)?;
    if bytes.len()>max{return Err(Status::Failed);}Ok(bytes)
}
fn blackchpok_dir(path:&Path)->Result<(),Status>{
    let m=fs::symlink_metadata(path).map_err(|_|Status::Failed)?;
    if !m.is_dir()||m.file_type().is_symlink(){return Err(Status::Failed);}
    #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return Err(Status::Failed);}}
    Ok(())
}
// Durable owner intent for this exact destination, not provider admission.
// Missing, damaged or non-regular records never authorize source transfer.
const BLACKCHPOK_REVIEW_PREFERENCE:&str="blackchpok_private_review.consent";
const BLACKCHPOK_REVIEW_ON:&[u8]=b"BC-PRIVATE-REVIEW-1\nmortalmad92/BLACKCHPOK-REVIEW\nallow\n";
const BLACKCHPOK_REVIEW_OFF:&[u8]=b"BC-PRIVATE-REVIEW-1\nmortalmad92/BLACKCHPOK-REVIEW\ndeny\n";
pub fn blackchpok_review_preference(profile:&Path)->Result<bool,Status>{
    blackchpok_dir(profile)?;
    let path=profile.join(BLACKCHPOK_REVIEW_PREFERENCE);
    match fs::symlink_metadata(&path){
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(false),
        Err(_)=>return Err(Status::Failed),
        Ok(_)=>(),
    }
    let raw=blackchpok_plain_read(&path,256)?;
    match raw.as_slice(){
        BLACKCHPOK_REVIEW_ON=>Ok(true),
        BLACKCHPOK_REVIEW_OFF=>Ok(false),
        _=>Err(Status::Failed),
    }
}
pub fn blackchpok_set_review_preference(profile:&Path,enabled:bool)->Result<(),Status>{
    blackchpok_dir(profile)?;
    let path=profile.join(BLACKCHPOK_REVIEW_PREFERENCE);
    match fs::symlink_metadata(&path){
        Ok(_)=>{blackchpok_plain_read(&path,256)?;},
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),
        Err(_)=>return Err(Status::Failed),
    }
    let mut stage=tempfile::NamedTempFile::new_in(profile).map_err(|_|Status::Failed)?;
    stage.write_all(if enabled{BLACKCHPOK_REVIEW_ON}else{BLACKCHPOK_REVIEW_OFF}).map_err(|_|Status::Failed)?;
    stage.as_file().sync_all().map_err(|_|Status::Failed)?;
    let file=stage.persist(&path).map_err(|_|Status::Failed)?;
    file.sync_all().map_err(|_|Status::Failed)?;
    #[cfg(unix)]
    fs::File::open(profile).and_then(|f|f.sync_all()).map_err(|_|Status::Failed)?;
    if blackchpok_review_preference(profile)?!=enabled{return Err(Status::Failed);}
    Ok(())
}
fn blackchpok_review_authorized(profile:&Path,cancel:&AtomicBool)->Result<(),Status>{
    if cancel.load(Ordering::Acquire)||!blackchpok_review_preference(profile)?{return Err(Status::Disabled);}
    Ok(())
}
// Validate the complete snapshot before any source is written to GitHub.
// Partition only the transport, not the evidence or publication transaction.
fn blackchpok_tree_batches(dir:&Path,source:&BlackchpokReviewSource,limit:usize)->Result<Vec<String>,Status>{
    const ENVELOPE:usize="{\"base_tree\":\"\",\"tree\":}".len()+40;
    if !(128..=BLACKCHPOK_TREE_LIMIT).contains(&limit)||!matches!(source.revision.len(),40|64)||!blackchpok_oid(&source.revision,source.revision.len())
        ||!source.image.strip_prefix("sha256:").is_some_and(|s|blackchpok_oid(s,64)){return Err(Status::Failed);}
    blackchpok_dir(dir)?;
    let manifest=blackchpok_plain_read(&dir.join("blackchpok_review.tsv"),BLACKCHPOK_MANIFEST_LIMIT)?;
    let text=std::str::from_utf8(&manifest).map_err(|_|Status::Failed)?;
    if !text.ends_with('\n'){return Err(Status::Failed);}
    let mut lines=text.lines();
    if lines.next()!=Some("BC-LOCAL-REVIEW-1")||lines.next()!=Some(source.revision.as_str())||lines.next()!=Some(source.image.as_str()){return Err(Status::Failed);}
    let mut rows:Vec<&str>=lines.collect();
    let end=rows.pop().ok_or(Status::Failed)?;
    let footer:Vec<_>=end.split('\t').collect();
    if footer.len()!=4||footer[0]!="COMPLETE"||footer[1].parse::<usize>().ok()!=Some(rows.len())
        ||!footer[2].strip_prefix("held=").is_some_and(|s|s.parse::<usize>().is_ok())||footer[3]!="accepted=0"||rows.len()>4096{return Err(Status::Failed);}
    if rows.is_empty(){return Ok(Vec::new());}
    let snapshot=sha256(&manifest);
    let prefix=format!("review/{}/{snapshot}/",source.revision);
    let mut batches=Vec::new();
    let mut body=String::from("[");
    let mut seen=std::collections::BTreeSet::new();
    let mut append=|name:&str,contents:&str|->Result<(),Status>{
        if !seen.insert(name.to_owned()){return Err(Status::Failed);}
        let path=blackchpok_json_string(&format!("{prefix}{name}"));
        let content=blackchpok_json_string(contents);
        let entry=format!("{{\"path\":{path},\"mode\":\"100644\",\"type\":\"blob\",\"content\":{content}}}");
        if ENVELOPE+2+entry.len()>limit{return Err(Status::SnapshotTooLarge);}
        let comma=usize::from(body.len()>1);
        if ENVELOPE+body.len()+comma+entry.len()+1>limit{
            body.push(']');
            batches.push(std::mem::replace(&mut body,String::from("[")));
        }
        if body.len()>1{body.push(',');}
        body.push_str(&entry);
        Ok(())
    };
    let mut originals=std::collections::BTreeMap::new();
    let mut repairs=std::collections::BTreeSet::new();
    for line in rows{
        let fields:Vec<_>=line.split('\t').collect();
        if fields.len()!=6{return Err(Status::Failed);}
        let index=fields[0].parse::<usize>().map_err(|_|Status::Failed)?;
        let blob=fields[1];let path=fields[2];let digest=fields[3];let state=fields[4];let name=fields[5];
        if index>999999||!blackchpok_oid(blob,source.revision.len())||!blackchpok_oid(digest,64)
            ||path.is_empty()||!path.ends_with(".py")||path.chars().any(char::is_control){return Err(Status::Failed);}
        let stem=format!("blackchpok_{index:06}_{blob}");
        if name==format!("{stem}.rs"){
            if originals.insert(index,(blob,path,state)).is_some(){return Err(Status::Failed);}
        }else{
            let attempt=name.strip_prefix(&format!("{stem}_repair_")).and_then(|s|s.strip_suffix(".rs")).ok_or(Status::Failed)?;
            let n=attempt.parse::<u64>().map_err(|_|Status::Failed)?;
            if n==0||n.to_string()!=attempt||state=="unchecked"
                ||originals.get(&index)!=Some(&(blob,path,"metadata-failed"))||!repairs.insert(index){return Err(Status::Failed);}
        }
        let code=blackchpok_plain_read(&dir.join(name),BLACKCHPOK_DRAFT_LIMIT)?;
        if code.is_empty()||sha256(&code)!=digest{return Err(Status::Failed);}
        let code=std::str::from_utf8(&code).map_err(|_|Status::Failed)?;
        if code.contains('\0'){return Err(Status::Failed);}
        append(name,code)?;
        match state{
            "metadata-compiled"|"metadata-failed"=>{
                let receipt_name=format!("{name}.receipt");
                let receipt=blackchpok_plain_read(&dir.join(&receipt_name),65536)?;
                let proof=Receipt::decode(&receipt,code,&source.image).map_err(|_|Status::Failed)?;
                if (state=="metadata-compiled"&&proof.state!=State::Compiled)||(state=="metadata-failed"&&proof.state!=State::Failed){return Err(Status::Failed);}
                append(&receipt_name,std::str::from_utf8(&receipt).map_err(|_|Status::Failed)?)?;
            }
            "unchecked"=>(),
            _=>return Err(Status::Failed),
        }
    }
    append("blackchpok_review.tsv",text)?;
    drop(append);
    body.push(']');batches.push(body);Ok(batches)
}
fn blackchpok_batch_payload(base_tree:&str,entries:&str)->Result<String,Status>{
    if !blackchpok_oid(base_tree,40){return Err(Status::Failed);}
    let payload=format!("{{\"base_tree\":\"{base_tree}\",\"tree\":{entries}}}");
    if payload.len()>BLACKCHPOK_TREE_LIMIT{return Err(Status::SnapshotTooLarge);}
    Ok(payload)
}
// Every intermediate tree is content-addressed but unpublished. Only the
// caller may commit the last tree and move the ref after ALL batches succeed.
fn blackchpok_stage_review_trees(base_tree:&str,batches:&[String],mut stage:impl FnMut(&str)->Result<String,Status>)->Result<String,Status>{
    if batches.is_empty()||!blackchpok_oid(base_tree,40){return Err(Status::Failed);}
    let mut tree=base_tree.to_owned();
    for entries in batches{
        let payload=blackchpok_batch_payload(&tree,entries)?;
        let next=stage(&payload)?;
        if !blackchpok_oid(&next,40){return Err(Status::Failed);}
        tree=next;
    }
    Ok(tree)
}
#[cfg(test)]
fn blackchpok_tree_payload(dir:&Path,source:&BlackchpokReviewSource,base_tree:&str)->Result<Option<String>,Status>{
    let batches=blackchpok_tree_batches(dir,source,BLACKCHPOK_TREE_LIMIT)?;
    match batches.as_slice(){
        []=>Ok(None),
        [batch]=>Ok(Some(blackchpok_batch_payload(base_tree,batch)?)),
        _=>Err(Status::SnapshotTooLarge),
    }
}
fn blackchpok_wait(mut cmd:Command,profile:&Path,cancel:&AtomicBool,deadline:Duration)->Result<String,Status>{
    if cancel.load(Ordering::Acquire){return Err(Status::Disabled);}
    // A bounded, private local output file avoids a child blocked on a pipe.
    let mut capture=tempfile::tempfile_in(profile).map_err(|_|Status::Failed)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::from(capture.try_clone().map_err(|_|Status::Failed)?)).stderr(Stdio::null());
    #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    let mut child=cmd.spawn().map_err(|_|Status::Unavailable)?;
    let started=Instant::now();
    loop{
        match child.try_wait(){
            Ok(Some(exit))=>{
                if !exit.success(){return Err(Status::Failed);}
                break;
            }
            Ok(None)=>(),
            Err(_)=>{let _=child.kill();let _=child.wait();return Err(Status::Failed);}
        }
        if cancel.load(Ordering::Acquire)||started.elapsed()>=deadline{
            let _=child.kill();let _=child.wait();
            return Err(if cancel.load(Ordering::Acquire){Status::Disabled}else{Status::Failed});
        }
        thread::sleep(Duration::from_millis(100));
    }
    use std::io::{Seek,SeekFrom};
    capture.seek(SeekFrom::Start(0)).map_err(|_|Status::Failed)?;
    let mut bytes=Vec::new();capture.take(8193).read_to_end(&mut bytes).map_err(|_|Status::Failed)?;
    if bytes.len()>8192{return Err(Status::Failed);}
    String::from_utf8(bytes).map(|s|s.trim().to_owned()).map_err(|_|Status::Failed)
}
fn blackchpok_private_api(gh:&Path,profile:&Path,method:&str,route:&str,jq:&str,body:Option<&str>,cancel:&AtomicBool)->Result<String,Status>{
    if !route.starts_with(BLACKCHPOK_PRIVATE_ROUTE)||!matches!(method,"GET"|"POST"|"PATCH"){return Err(Status::Failed);}
    let mut cmd=Command::new(gh);
    cmd.args(["api","--hostname","github.com","--method",method,route,"--jq",jq])
        .env("GH_PROMPT_DISABLED","1").env("GH_NO_UPDATE_NOTIFIER","1")
        .env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN").env_remove("GH_ENTERPRISE_TOKEN").env_remove("GITHUB_ENTERPRISE_TOKEN")
        .env_remove("GH_REPO").current_dir(profile);
    let input=if let Some(body)=body{
        if body.len()>BLACKCHPOK_TREE_LIMIT{return Err(Status::SnapshotTooLarge);}
        let mut file=tempfile::NamedTempFile::new_in(profile).map_err(|_|Status::Failed)?;
        file.write_all(body.as_bytes()).and_then(|_|file.flush()).map_err(|_|Status::Failed)?;
        cmd.arg("--input").arg(file.path());
        Some(file)
    }else{None};
    let result=blackchpok_wait(cmd,profile,cancel,Duration::from_secs(45));
    drop(input);result
}
fn blackchpok_private_destination(gh:&Path,profile:&Path,cancel:&AtomicBool)->Result<(),Status>{
    // A fixed owner-approved private data repository only. Never a fallback
    // to the public source repository, a fork, or an arbitrary user URL.
    let jq=r#"select(.private == true and .visibility == "private" and .full_name == "mortalmad92/BLACKCHPOK-REVIEW" and .default_branch == "main" and .archived == false and .fork == false and .permissions.push == true) | "private-ready""#;
    match blackchpok_private_api(gh,profile,"GET",BLACKCHPOK_PRIVATE_ROUTE,jq,None,cancel){
        Ok(s) if s=="private-ready"=>Ok(()),
        Err(Status::Disabled)=>Err(Status::Disabled),
        _=>Err(Status::PrivateDestinationRequired),
    }
}
fn blackchpok_send_review(source:BlackchpokReviewSource,cancel:&AtomicBool)->Status{
    let run=||->Result<Status,Status>{
        blackchpok_review_authorized(&source.profile,cancel)?;
        let gh=gh_path().ok_or(Status::Unavailable)?;
        blackchpok_dir(&source.profile)?;
        blackchpok_private_destination(&gh,&source.profile,cancel)?;
        if !matches!(source.revision.len(),40|64)||!blackchpok_oid(&source.revision,source.revision.len()){return Err(Status::Failed);}
        let mut random=[0u8;16];getrandom::fill(&mut random).map_err(|_|Status::Failed)?;
        let name=random.iter().map(|b|format!("{b:02x}")).collect::<String>();
        let dir=source.profile.join(format!("native-drafts-{}",source.revision)).join(format!("blackchpok_review-{name}"));
        if dir.exists(){return Err(Status::Failed);}
        let mut cmd=Command::new(&source.exe);
        cmd.arg("--migration-review-export").arg(&source.root).arg(&source.revision).arg(&source.profile).arg(&source.image).arg(&name)
            .current_dir(&source.root).env_remove("CHPOK_LOCAL_API_KEY").env_remove("GEMINI_API_KEY").env_remove("GOOGLE_API_KEY");
        blackchpok_wait(cmd,&source.profile,cancel,Duration::from_secs(90))?;
        // Only remove this unique temporary copy after the transaction.
        // The immutable original receipts and drafts are never removed.
        struct CopyGuard(PathBuf);
        impl Drop for CopyGuard{fn drop(&mut self){if blackchpok_dir(&self.0).is_ok(){let _=fs::remove_dir_all(&self.0);}}}
        let _copy=CopyGuard(dir.clone());
        let call=|method:&str,suffix:&str,jq:&str,body:Option<&str>|{
            // Re-read owner intent before each write, including ref advance.
            // An interrupted/revoked transaction cannot publish a new ref.
            if method!="GET"{blackchpok_review_authorized(&source.profile,cancel)?;}
            blackchpok_private_api(&gh,&source.profile,method,&format!("{BLACKCHPOK_PRIVATE_ROUTE}{suffix}"),jq,body,cancel)
        };
        let head=call("GET","/git/ref/heads/main",".object.sha",None)?;
        if !blackchpok_oid(&head,40){return Err(Status::Failed);}
        let tree=call("GET",&format!("/git/commits/{head}"),".tree.sha",None)?;
        if !blackchpok_oid(&tree,40){return Err(Status::Failed);}
        let batches=blackchpok_tree_batches(&dir,&source,BLACKCHPOK_TREE_LIMIT)?;
        if batches.is_empty(){return Ok(Status::NoCandidates);}
        let next=blackchpok_stage_review_trees(&tree,&batches,|payload|{
            // Check privacy and owner permission before EACH source-bearing
            // request; no public fallback and no ref mutation on partial upload.
            blackchpok_private_destination(&gh,&source.profile,cancel)?;
            call("POST","/git/trees",".sha",Some(payload))
        })?;
        if next==tree{return Ok(Status::Published);} // identical content; no duplicate commit
        let commit=format!("{{\"message\":\"Review-only native migration snapshot\",\"tree\":\"{next}\",\"parents\":[\"{head}\"]}}");
        let sha=call("POST","/git/commits",".sha",Some(&commit))?;
        if !blackchpok_oid(&sha,40){return Err(Status::Failed);}
        blackchpok_private_destination(&gh,&source.profile,cancel)?;
        let patch=format!("{{\"sha\":\"{sha}\",\"force\":false}}");
        if call("PATCH","/git/refs/heads/main",".object.sha",Some(&patch))?!=sha{return Err(Status::Failed);}
        Ok(Status::Published)
    };
    run().unwrap_or_else(|e|e)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn blackchpok_publisher_reports_actual_submission_and_terminal_status(){
        let ctx=egui::Context::default();
        let mut p=Publisher::default();
        assert!(!p.blackchpok_submit_job(&ctx,|_|panic!("disabled publisher must not dispatch")));
        p.set_enabled(true);
        assert!(p.blackchpok_submit_job(&ctx,|_|Status::Failed));
        assert!(p.blackchpok_in_flight());
        assert!(!p.blackchpok_submit_job(&ctx,|_|panic!("duplicate submission")));
        let start=Instant::now();
        while p.blackchpok_in_flight()&&start.elapsed()<Duration::from_secs(5){
            p.poll(&ctx);thread::yield_now();
        }
        assert!(!p.blackchpok_in_flight());
        assert_eq!(p.status(),Status::Failed);
        assert!(!p.ready()); // retain existing cooldown, no busy retry
        p.next=None; // deterministic fixture only
        assert!(p.ready());
        assert!(p.blackchpok_submit_job(&ctx,|_|Status::Published));
        let start=Instant::now();
        while p.blackchpok_in_flight()&&start.elapsed()<Duration::from_secs(5){
            p.poll(&ctx);thread::yield_now();
        }
        assert!(!p.blackchpok_in_flight());
        assert_eq!(p.status(),Status::Published);
    }
    #[test]
    fn blackchpok_private_tree_rejects_torn_and_changed_review_records(){
        let tmp=tempfile::tempdir().unwrap();let dir=tmp.path();
        let source=BlackchpokReviewSource{root:dir.into(),exe:dir.into(),profile:dir.into(),revision:"a".repeat(40),image:format!("sha256:{}","b".repeat(64))};
        let blob="c".repeat(40);let name=format!("blackchpok_000001_{blob}.rs");let code="fn f(){ let x=0; x=1; }";
        let receipt=Receipt{sha256:sha256(code.as_bytes()),image:source.image.clone(),state:State::Failed,codes:vec!["E0384".into()],locations:vec![],suggestions:vec![]};
        fs::write(dir.join(&name),code).unwrap();
        fs::write(dir.join(format!("{name}.receipt")),receipt.encode()).unwrap();
        let manifest=format!("BC-LOCAL-REVIEW-1\n{}\n{}\n1\t{blob}\ta.py\t{}\tmetadata-failed\t{name}\nCOMPLETE\t1\theld=0\taccepted=0\n",source.revision,source.image,sha256(code.as_bytes()));
        let path=dir.join("blackchpok_review.tsv");fs::write(&path,&manifest).unwrap();
        let tree="d".repeat(40);
        let body=blackchpok_tree_payload(dir,&source,&tree).unwrap().unwrap();
        assert!(body.contains(&name)&&body.contains("E0384")&&body.contains("accepted=0"));
        assert_eq!(blackchpok_tree_payload(dir,&source,&tree).unwrap().unwrap(),body);
        let repair_name=format!("blackchpok_000001_{blob}_repair_2.rs");
        let fixed="fn f() {}";
        let compiled=Receipt{sha256:sha256(fixed.as_bytes()),image:source.image.clone(),state:State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]};
        fs::write(dir.join(&repair_name),fixed).unwrap();
        fs::write(dir.join(format!("{repair_name}.receipt")),compiled.encode()).unwrap();
        let repair_row=format!("1\t{blob}\ta.py\t{}\tmetadata-compiled\t{repair_name}\n",sha256(fixed.as_bytes()));
        let expanded=manifest.replace("COMPLETE\t1\t",&format!("{repair_row}COMPLETE\t2\t"));
        fs::write(&path,&expanded).unwrap();
        assert!(blackchpok_tree_payload(dir,&source,&tree).unwrap().unwrap().contains(&repair_name));
        fs::write(&path,expanded.replace("_repair_2.rs","_repair_0.rs")).unwrap();
        assert_eq!(blackchpok_tree_payload(dir,&source,&tree),Err(Status::Failed));
        fs::write(&path,expanded.replace("a.py\t","b.py\t").replacen("b.py\t","a.py\t",1)).unwrap();
        assert_eq!(blackchpok_tree_payload(dir,&source,&tree),Err(Status::Failed));
        fs::write(&path,&manifest).unwrap();
        fs::write(dir.join(&name),"changed").unwrap();
        assert_eq!(blackchpok_tree_payload(dir,&source,&tree),Err(Status::Failed));
        fs::write(dir.join(&name),code).unwrap();
        fs::write(&path,manifest.replace("accepted=0","accepted=1")).unwrap();
        assert_eq!(blackchpok_tree_payload(dir,&source,&tree),Err(Status::Failed));
        fs::write(&path,manifest.replace(&name,"../outside.rs")).unwrap();
        assert_eq!(blackchpok_tree_payload(dir,&source,&tree),Err(Status::Failed));
        assert_eq!(blackchpok_json_string("a\n\"\\\t"),"\"a\\n\\\"\\\\\\t\"");
        assert_eq!(blackchpok_send_review(source,&AtomicBool::new(true)),Status::Disabled);
    }
    #[test]
    fn blackchpok_review_batches_preserve_complete_evidence_and_stop_on_failure(){
        let tmp=tempfile::tempdir().unwrap();let dir=tmp.path();
        let source=BlackchpokReviewSource{root:dir.into(),exe:dir.into(),profile:dir.into(),revision:"a".repeat(40),image:format!("sha256:{}","b".repeat(64))};
        let blob="c".repeat(40);let mut manifest=format!("BC-LOCAL-REVIEW-1\n{}\n{}\n",source.revision,source.image);
        for index in 0..2{
            let name=format!("blackchpok_{index:06}_{blob}.rs");
            let code=format!("// {}\nfn f(){{}}\n","x".repeat(460));
            fs::write(dir.join(&name),&code).unwrap();
            manifest.push_str(&format!("{index}\t{blob}\t{index}.py\t{}\tunchecked\t{name}\n",sha256(code.as_bytes())));
        }
        manifest.push_str("COMPLETE\t2\theld=0\taccepted=0\n");
        fs::write(dir.join("blackchpok_review.tsv"),&manifest).unwrap();
        let batches=blackchpok_tree_batches(dir,&source,1000).unwrap();
        assert_eq!(batches.len(),3);
        assert!(batches.last().unwrap().contains("blackchpok_review.tsv"));
        assert_eq!(blackchpok_tree_batches(dir,&source,1000).unwrap(),batches);
        let tree="d".repeat(40);
        assert!(batches.iter().all(|b|blackchpok_batch_payload(&tree,b).unwrap().len()<=1000));
        let mut staged=0;
        let final_tree=blackchpok_stage_review_trees(&tree,&batches,|payload|{
            let expected=if staged==0{tree.clone()}else{format!("{staged:040x}")};
            assert!(payload.starts_with(&format!("{{\"base_tree\":\"{expected}\",\"tree\":")));
            staged+=1;Ok(format!("{staged:040x}"))
        }).unwrap();
        assert_eq!((staged,final_tree),(3,format!("{:040x}",3)));
        let mut staged=0;
        assert_eq!(blackchpok_stage_review_trees(&tree,&batches,|_|{
            staged+=1;if staged==2{Err(Status::Disabled)}else{Ok("e".repeat(40))}
        }),Err(Status::Disabled));
        assert_eq!(staged,2);
        assert_eq!(blackchpok_stage_review_trees(&tree,&batches,|_|Ok("bad".into())),Err(Status::Failed));
        assert_eq!(blackchpok_tree_batches(dir,&source,300),Err(Status::SnapshotTooLarge));
        fs::write(dir.join(format!("blackchpok_000001_{blob}.rs")),"changed").unwrap();
        assert_eq!(blackchpok_tree_batches(dir,&source,1000),Err(Status::Failed));
    }
    #[test]
    fn blackchpok_review_owner_intent_survives_restart_and_revokes(){
        let tmp=tempfile::tempdir().unwrap();let profile=tmp.path();
        let other=tempfile::tempdir().unwrap();
        let cancel=AtomicBool::new(false);
        assert_eq!(blackchpok_review_preference(profile),Ok(false));
        assert_eq!(blackchpok_review_authorized(profile,&cancel),Err(Status::Disabled));
        blackchpok_set_review_preference(profile,true).unwrap();
        assert_eq!(blackchpok_review_preference(profile),Ok(true));
        assert_eq!(blackchpok_review_authorized(profile,&cancel),Ok(()));
        assert_eq!(blackchpok_review_preference(other.path()),Ok(false));
        cancel.store(true,Ordering::Release);
        assert_eq!(blackchpok_review_authorized(profile,&cancel),Err(Status::Disabled));
        cancel.store(false,Ordering::Release);
        blackchpok_set_review_preference(profile,false).unwrap();
        assert_eq!(blackchpok_review_authorized(profile,&cancel),Err(Status::Disabled));
        fs::write(profile.join(BLACKCHPOK_REVIEW_PREFERENCE),b"allow").unwrap();
        assert_eq!(blackchpok_review_preference(profile),Err(Status::Failed));
        blackchpok_set_review_preference(profile,true).unwrap();
        assert_eq!(blackchpok_review_preference(profile),Ok(true));
        #[cfg(unix)]{
            let path=profile.join(BLACKCHPOK_REVIEW_PREFERENCE);
            fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(other.path().join("target"),&path).unwrap();
            assert_eq!(blackchpok_review_preference(profile),Err(Status::Failed));
            assert_eq!(blackchpok_set_review_preference(profile,true),Err(Status::Failed));
        }
    }
    #[test]
    fn aggregate_snapshot_never_invents_acceptance_or_rate(){
        let p=Progress{inventory:Some(367),processed:28,drafts:27,local_rate:Some(f64::NAN),..Default::default()};
        let body=p.body();
        assert!(body.contains("| Inventory | 367 |"));
        assert!(body.contains("| Accepted | unknown |"));
        assert!(body.contains("| Last measured local tok/s | unknown |"));
        assert!(!body.contains("NaN"));
    }
    #[test]
    fn publisher_requires_explicit_consent_and_respects_cadence(){
        assert!(Publisher::blackchpok_public_default().enabled());
        assert!(Publisher::blackchpok_public_default().ready());
        assert!(!Publisher::default().enabled());
        let mut p=Publisher::default();assert!(!p.ready());
        p.set_enabled(true);assert!(p.ready());
        p.next=Some(Instant::now()+INTERVAL);assert!(!p.ready());
        p.set_enabled(false);p.set_enabled(true);assert!(!p.ready());
        p.next=Some(Instant::now());assert!(p.ready());
        let cancel=AtomicBool::new(true);
        assert_eq!(send(Progress::default(),&cancel),Status::Disabled);
        assert_eq!(ROUTE,"repos/mortalmad92/BLACK-CH-POK-IDE/issues/62");
    }
}

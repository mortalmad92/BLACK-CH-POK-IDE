//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-EDITOR-PREVIEW; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: connect historical exact edits and Guardian observations to the existing IDE editor.
//! INVARIANT: user-selected root, one worker, exact preimage, no writes or automatic agent grants.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use crate::{blackchpok_language::BlackChpokLanguage,blackchpok_verification::{
    BlackChpokWorkspaceTools,BlackChpokRequest,BlackChpokObservation,BlackChpokEdit,BlackChpokToolCode,BlackChpokEntryKind,BlackChpokEntry}};
use eframe::egui;
use std::{path::{Path,PathBuf},sync::{Arc,mpsc::{self,Receiver}}};

const BLACKCHPOK_EDITOR_MAX_BYTES:usize=64*1024;
// Historical STABLE native workspace search: retain bounded traversal, literal
// matching, stable result ordering and negative tests. All filesystem access
// goes through the current Guardian; this is an explicit local UI action only.
const BLACKCHPOK_SEARCH_ENTRIES:usize=8192;
const BLACKCHPOK_SEARCH_DIRS:usize=64;
const BLACKCHPOK_SEARCH_DEPTH:usize=32;
const BLACKCHPOK_SEARCH_MATCHES:usize=400;
const BLACKCHPOK_SEARCH_BYTES:usize=16*1024*1024;
const BLACKCHPOK_SEARCH_QUERY:usize=1024;

#[derive(Debug)]
struct BlackChpokSearchHit{path:String,line:usize,preview:String}
#[derive(Default)]
struct BlackChpokSearchResult{hits:Vec<BlackChpokSearchHit>,files:usize,skipped:usize,limited:bool}

fn blackchpok_search_excluded(name:&str)->bool{
    let n=name.to_lowercase();
    n.starts_with('.')||n.starts_with("owner_master")||n.contains(".bak")||n.ends_with("_secret.json")
        ||matches!(n.as_str(),"userdata"|"logs"|"build"|"dist"|"downloads"|"node_modules"|"target"|
            "venv"|"__pycache__"|"chats.json"|"queue.json"|"session.json"|"secrets.json"|
            "credentials.json"|"wallet.json"|"tokens.json")
}
fn blackchpok_searchable(name:&str)->bool{
    let ext=std::path::Path::new(name).extension().and_then(|x|x.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(),"rs"|"py"|"pyi"|"js"|"jsx"|"ts"|"tsx"|"md"|"txt"|"toml"|"json"|
        "yaml"|"yml"|"html"|"css"|"c"|"h"|"cpp"|"hpp"|"java"|"kt"|"go"|"rb"|"php"|"sh"|"ps1"|"bat"|"sql"|"xml"|"swift")
}
fn blackchpok_project_search(tools:&BlackChpokWorkspaceTools,query:&str,insensitive:bool)
    ->Result<BlackChpokSearchResult,BlackChpokToolCode>{
    if query.trim().is_empty()||query.len()>BLACKCHPOK_SEARCH_QUERY||query.chars().any(char::is_control){
        return Err(BlackChpokToolCode::InvalidArguments);
    }
    let needle=if insensitive{query.to_lowercase()}else{query.to_owned()};
    let mut result=BlackChpokSearchResult::default();
    let mut pending=vec![(".".to_owned(),0usize)];
    let(mut entries,mut dirs,mut bytes)=(0usize,0usize,0usize);
    'scan: while let Some((folder,depth))=pending.pop(){
        dirs+=1;
        let listing=match tools.blackchpok_execute(BlackChpokRequest::ListDir{path:&folder}){
            Ok(BlackChpokObservation::Directory{entries})=>entries,
            Err(error) if folder=="."&&error!=BlackChpokToolCode::LimitExceeded=>return Err(error),
            Err(error)=>{
                result.skipped+=1;
                result.limited|=error==BlackChpokToolCode::LimitExceeded;
                continue;
            }
            _=>return Err(BlackChpokToolCode::Unavailable),
        };
        let mut children=Vec::new();
        for entry in listing{
            if entries==BLACKCHPOK_SEARCH_ENTRIES{result.limited=true;break 'scan;}
            entries+=1;
            if blackchpok_search_excluded(&entry.name){continue;}
            let relative=if folder=="."{entry.name.clone()}else{format!("{folder}/{}",entry.name)};
            if relative.len()>4096{result.skipped+=1;result.limited=true;continue;}
            if entry.kind==BlackChpokEntryKind::Directory{
                if depth<BLACKCHPOK_SEARCH_DEPTH&&dirs+pending.len()+children.len()<BLACKCHPOK_SEARCH_DIRS{
                    children.push(relative);
                }else{result.limited=true;}
                continue;
            }
            if !blackchpok_searchable(&entry.name){continue;}
            // Charge a maximum-size attempt, including the one-byte overflow
            // probe. On failed reads retain the full charge.
            let charge=BLACKCHPOK_EDITOR_MAX_BYTES+1;
            if bytes+charge>BLACKCHPOK_SEARCH_BYTES{result.limited=true;break 'scan;}
            bytes+=charge;
            let raw=match tools.blackchpok_read_bounded(&relative,BLACKCHPOK_EDITOR_MAX_BYTES){
                Ok(raw)=>raw,
                Err(_)=>{result.skipped+=1;continue;}
            };
            bytes-=charge-raw.len();
            let text=match blackchpok_editor_text(raw){
                Ok(text)=>text,
                Err(_)=>{result.skipped+=1;continue;}
            };
            result.files+=1;
            for(index,line)in text.lines().enumerate(){
                let found=if insensitive{line.to_lowercase().contains(&needle)}else{line.contains(&needle)};
                if found{
                    if result.hits.len()==BLACKCHPOK_SEARCH_MATCHES{result.limited=true;break 'scan;}
                    result.hits.push(BlackChpokSearchHit{path:relative.clone(),line:index+1,preview:line.chars().take(240).collect()});
                }
            }
        }
        // Guardian returns sorted entries. Reverse for ascending DFS.
        pending.extend(children.into_iter().rev().map(|path|(path,depth+1)));
    }
    result.hits.sort_by(|a,b|a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
    Ok(result)
}

// Historical line_target adapted to a fresh Guardian snapshot. A prior
// search hit is never evidence that the current line still matches.
fn blackchpok_search_context(text:&str,line:usize,query:&str,insensitive:bool)->Option<Vec<(usize,String)>>{
    let row=text.lines().nth(line.checked_sub(1)?)?;
    if query.is_empty()||!(if insensitive{row.to_lowercase().contains(&query.to_lowercase())}else{row.contains(query)}){
        return None;
    }
    let first=line.saturating_sub(3).max(1);
    Some(text.lines().enumerate().skip(first-1).take(line-first+4)
        .map(|(i,row)|(i+1,format!("{:?}",row))).collect())
}
struct BlackChpokSearchTarget{line:usize,query:String,insensitive:bool}
struct BlackChpokScopedSearch{
    tools:Arc<BlackChpokWorkspaceTools>,
    result:BlackChpokSearchResult,
}
// Reuse the already observed root across navigation, never silently
// recapture a different directory at the same pathname.
fn blackchpok_editor_scope(root:PathBuf,retained:Option<Arc<BlackChpokWorkspaceTools>>)
    ->Result<Arc<BlackChpokWorkspaceTools>,BlackChpokToolCode>{
    if let Some(tools)=retained{
        tools.blackchpok_verify_root()?;
        if root.canonicalize().map_err(|_|BlackChpokToolCode::StaleRevision)?!=tools.blackchpok_workspace(){
            return Err(BlackChpokToolCode::StaleRevision);
        }
        Ok(tools)
    }else{Ok(Arc::new(BlackChpokWorkspaceTools::blackchpok_new(&root)?))}
}

struct BlackChpokEditorSnapshot {
    tools:Arc<BlackChpokWorkspaceTools>,
    path:String,
    before:String,
}
impl BlackChpokEditorSnapshot {
    fn blackchpok_read(root:PathBuf,path:String)->Result<Self,BlackChpokToolCode>{
        let tools=Arc::new(BlackChpokWorkspaceTools::blackchpok_new(&root)?);
        Self::blackchpok_read_scoped(tools,path)
    }
    fn blackchpok_read_scoped(tools:Arc<BlackChpokWorkspaceTools>,path:String)->Result<Self,BlackChpokToolCode>{
        let before=blackchpok_editor_text(tools.blackchpok_read_bounded(&path,BLACKCHPOK_EDITOR_MAX_BYTES)?)?;
        Ok(Self{tools,path,before})
    }
    // Direct human-authored draft, not a model tool or a write grant.
    // Preserve exact bytes (including BOM and mixed line endings); only
    // the explicit changed range is presented for review.
    fn blackchpok_preview_draft(&self,draft:&str)->Result<String,BlackChpokToolCode>{
        let proposed=blackchpok_editor_text(draft.as_bytes().to_vec())?;
        if self.before.starts_with('\u{feff}')!=proposed.starts_with('\u{feff}'){
            return Err(BlackChpokToolCode::InvalidArguments);
        }
        let current=self.tools.blackchpok_read_bounded(&self.path,BLACKCHPOK_EDITOR_MAX_BYTES)?;
        if current!=self.before.as_bytes(){return Err(BlackChpokToolCode::StaleRevision);}
        Ok(proposed)
    }
    fn blackchpok_preview(&self,old:&str,new:&str)->Result<String,BlackChpokToolCode>{
        let BlackChpokObservation::Preview{proposed}=self.tools.blackchpok_execute(
            BlackChpokRequest::PreviewEdit{path:&self.path,expected:self.before.as_bytes(),
                edit:BlackChpokEdit::Exact{old,new,replace_all:false}})?
            else{return Err(BlackChpokToolCode::InvalidArguments);};
        blackchpok_editor_text(proposed)
    }
}
fn blackchpok_editor_text(bytes:Vec<u8>)->Result<String,BlackChpokToolCode>{
    if bytes.len()>BLACKCHPOK_EDITOR_MAX_BYTES{return Err(BlackChpokToolCode::LimitExceeded);}
    if bytes.contains(&0){return Err(BlackChpokToolCode::InvalidArguments);}
    String::from_utf8(bytes).map_err(|_|BlackChpokToolCode::InvalidArguments)
}

// Reused from STABLE rust/native_menu/src/blackchpok_workspace.rs.
// Exact changed range, not a minimal edit script or approval receipt.
fn blackchpok_changed_range<'a>(old: &'a str, new: &'a str) -> (usize, Vec<&'a str>, Vec<&'a str>) {
    let a: Vec<_> = old.split_inclusive('\n').collect();
    let b: Vec<_> = new.split_inclusive('\n').collect();
    let prefix = a.iter().zip(&b).take_while(|(x,y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev())
        .take_while(|(x,y)| x == y).count();
    (prefix+1, a[prefix..a.len()-suffix].to_vec(), b[prefix..b.len()-suffix].to_vec())
}
// Match Unicode characters without confusing folded byte offsets with
// the original draft. Whole-character boundaries remain exact.
fn blackchpok_draft_matches(text:&str,needle:&str,case:bool)->Vec<std::ops::Range<usize>>{
    if needle.is_empty()||needle.len()>1024{return Vec::new();}
    if case{return text.match_indices(needle).map(|(i,s)|i..i+s.len()).collect();}
    let mut folded=String::new();
    let mut boundaries=std::collections::BTreeMap::new();
    for (offset,ch) in text.char_indices(){
        boundaries.insert(folded.len(),offset);
        folded.extend(ch.to_lowercase());
    }
    boundaries.insert(folded.len(),text.len());
    let needle=needle.to_lowercase();
    folded.match_indices(&needle).filter_map(|(i,s)|{
        Some(*boundaries.get(&i)?..*boundaries.get(&(i+s.len()))?)
    }).collect()
}

fn blackchpok_replace_draft(text:&str,needle:&str,replacement:&str,case:bool,one:Option<usize>)
    ->Result<String,BlackChpokToolCode>{
    if replacement.contains('\0')||replacement.len()>BLACKCHPOK_EDITOR_MAX_BYTES{
        return Err(BlackChpokToolCode::InvalidArguments);
    }
    let ranges=blackchpok_draft_matches(text,needle,case);
    let mut out=String::with_capacity(text.len());
    let mut end=0;
    for (index,range) in ranges.into_iter().enumerate(){
        if one.is_some_and(|selected|selected!=index){continue;}
        let size=out.len().saturating_add(range.start-end).saturating_add(replacement.len());
        if size>BLACKCHPOK_EDITOR_MAX_BYTES{return Err(BlackChpokToolCode::LimitExceeded);}
        out.push_str(&text[end..range.start]);
        out.push_str(replacement);
        end=range.end;
    }
    if out.len().saturating_add(text.len()-end)>BLACKCHPOK_EDITOR_MAX_BYTES{
        return Err(BlackChpokToolCode::LimitExceeded);
    }
    out.push_str(&text[end..]);
    if text.starts_with('\u{feff}')!=out.starts_with('\u{feff}'){
        return Err(BlackChpokToolCode::InvalidArguments);
    }
    Ok(out)
}

struct BlackChpokEditorDelta{
    line:usize,removed:usize,added:usize,before:String,after:String,
}
impl BlackChpokEditorDelta{
    fn blackchpok_new(old:&str,new:&str)->Self{
        let (line,removed,added)=blackchpok_changed_range(old,new);
        // Render control characters and line endings explicitly. Keep the
        // original full before/after views unchanged for context.
        Self{line,removed:removed.len(),added:added.len(),
            before:format!("{:?}",removed.concat()),after:format!("{:?}",added.concat())}
    }
}
struct BlackChpokEditorResult{
    snapshot:Arc<BlackChpokEditorSnapshot>,
    proposed:Option<String>,
    delta:Option<BlackChpokEditorDelta>,
}
// Adapt the historical workspace list and folder navigation to the
// existing Guardian. Keep the root identity for the entire browsing session.
struct BlackChpokBrowserListing{
    tools:Arc<BlackChpokWorkspaceTools>,folder:String,entries:Vec<BlackChpokEntry>,
}
fn blackchpok_browser_listing(tools:Arc<BlackChpokWorkspaceTools>,folder:String)
    ->Result<BlackChpokBrowserListing,BlackChpokToolCode>{
    let BlackChpokObservation::Directory{mut entries}=tools.blackchpok_execute(BlackChpokRequest::ListDir{path:&folder})?
        else{return Err(BlackChpokToolCode::Unavailable);};
    entries.retain(|entry|!blackchpok_search_excluded(&entry.name));
    entries.sort_by(|a,b|(b.kind==BlackChpokEntryKind::Directory).cmp(&(a.kind==BlackChpokEntryKind::Directory))
        .then(a.name.cmp(&b.name)));
    Ok(BlackChpokBrowserListing{tools,folder,entries})
}
fn blackchpok_browser_child(folder:&str,name:&str)->Option<String>{
    // Only one observed child component; Guardian still validates every read.
    if name.is_empty()||matches!(name,"."|"..")||name.contains(['/', '\\']){return None;}
    let path=if folder=="."{name.to_owned()}else{format!("{folder}/{name}")};
    (path.len()<=4096).then_some(path)
}
fn blackchpok_browser_parent(folder:&str)->&str{
    folder.rsplit_once('/').map_or(".",|(parent,_)|parent)
}

// main/STABLE workspace.py quick_open_index and palette.py compact picker.
// All traversal uses the existing Guardian workspace boundary.
struct BlackChpokQuickIndex{
    tools:Arc<BlackChpokWorkspaceTools>,
    files:Vec<String>,
    limited:bool,
    skipped:usize,
}
fn blackchpok_quick_index(tools:Arc<BlackChpokWorkspaceTools>)->Result<BlackChpokQuickIndex,BlackChpokToolCode>{
    let mut index=BlackChpokQuickIndex{tools:tools.clone(),files:Vec::new(),limited:false,skipped:0};
    let mut pending=vec![(".".to_owned(),0usize)];
    let(mut entries,mut dirs)=(0usize,0usize);
    'scan: while let Some((folder,depth))=pending.pop(){
        dirs+=1;
        let listing=match blackchpok_browser_listing(tools.clone(),folder.clone()){
            Ok(listing)=>listing,
            Err(error) if folder=="."=>return Err(error),
            Err(error)=>{
                index.skipped+=1;
                index.limited|=error==BlackChpokToolCode::LimitExceeded;
                continue;
            }
        };
        let mut children=Vec::new();
        for entry in listing.entries{
            if entries==BLACKCHPOK_SEARCH_ENTRIES{index.limited=true;break 'scan;}
            entries+=1;
            let Some(path)=blackchpok_browser_child(&folder,&entry.name)else{
                index.skipped+=1;index.limited=true;continue;
            };
            if entry.kind==BlackChpokEntryKind::Directory{
                if depth<BLACKCHPOK_SEARCH_DEPTH&&dirs+pending.len()+children.len()<BLACKCHPOK_SEARCH_DIRS{
                    children.push(path);
                }else{index.limited=true;}
            }else if blackchpok_searchable(&entry.name){
                if index.files.len()==5000{index.limited=true;break 'scan;}
                index.files.push(path);
            }
        }
        pending.extend(children.into_iter().rev().map(|path|(path,depth+1)));
    }
    tools.blackchpok_verify_root()?;
    index.files.sort();
    Ok(index)
}
fn blackchpok_quick_matches(path:&str,query:&str)->bool{
    let path=path.to_lowercase();
    query.to_lowercase().split_whitespace().all(|term|path.contains(term))
}

#[derive(Default)]
pub(crate) struct BlackChpokEditor{
    tabs:Vec<String>,
    root:String,path:String,old:String,new:String,
    manual_draft:Option<String>,
    manual_io:Option<Receiver<Result<(Arc<BlackChpokEditorSnapshot>,Option<String>,bool),BlackChpokToolCode>>>,
    manual_notice:Option<&'static str>,
    find_open:bool,
    find_query:String,
    find_replacement:String,
    find_case:bool,
    find_selected:usize,
    find_focus:bool,
    worker:Option<Receiver<Result<BlackChpokEditorResult,BlackChpokToolCode>>>,
    view:Option<BlackChpokEditorResult>,
    error:Option<BlackChpokToolCode>,
    search_query:String,
    search_insensitive:bool,
    search_worker:Option<Receiver<Result<BlackChpokScopedSearch,BlackChpokToolCode>>>,
    search_result:Option<BlackChpokScopedSearch>,
    scope:Option<Arc<BlackChpokWorkspaceTools>>,
    search_error:Option<BlackChpokToolCode>,
    search_target:Option<BlackChpokSearchTarget>,
    browser:Option<BlackChpokBrowserListing>,
    browser_worker:Option<Receiver<Result<BlackChpokBrowserListing,BlackChpokToolCode>>>,
    browser_error:Option<BlackChpokToolCode>,
    quick_open:bool,
    quick_focus:bool,
    quick_query:String,
    quick_selection:usize,
    quick_index:Option<BlackChpokQuickIndex>,
    quick_worker:Option<Receiver<Result<BlackChpokQuickIndex,BlackChpokToolCode>>>,
    quick_error:Option<BlackChpokToolCode>,
}
impl BlackChpokEditor {
    pub(crate) fn blackchpok_shutdown_has_draft(&self)->bool{
        !self.old.is_empty()||!self.new.is_empty()||self.blackchpok_manual_dirty()
    }
    fn blackchpok_manual_dirty(&self)->bool{
        self.manual_draft.as_ref().is_some_and(|draft|
            self.view.as_ref().is_none_or(|view|draft!=&view.snapshot.before))
    }
    fn blackchpok_clear_draft_review(&mut self){
        if let Some(view)=&mut self.view{view.proposed=None;view.delta=None;}
    }
    fn blackchpok_reset_manual(&mut self){
        self.manual_draft=None;self.find_open=false;self.find_selected=0;self.manual_notice=None;
    }
    pub(crate) fn blackchpok_busy(&self)->bool{
        self.worker.is_some()||self.search_worker.is_some()||self.browser_worker.is_some()||self.quick_worker.is_some()||self.manual_io.is_some()
    }
    pub(crate) fn blackchpok_root(&self)->&str{&self.root}
    pub(crate) fn blackchpok_project(&mut self,ctx:&egui::Context,root:String){
        if self.blackchpok_can_navigate()&&PathBuf::from(&root).is_absolute(){self.blackchpok_reset_root();self.root=root;self.blackchpok_start_browser(ctx,".".into());}
    }
    pub(crate) fn blackchpok_search_panel(&mut self,ui:&mut egui::Ui,lang:&BlackChpokLanguage){self.blackchpok_show_search(ui,lang,&PathBuf::from(&self.root));}
    pub(crate) fn blackchpok_can_navigate(&self)->bool{
        !self.blackchpok_busy()&&!self.blackchpok_shutdown_has_draft()
    }
    fn blackchpok_discard_preview_draft(&mut self){
        self.old.clear();self.new.clear();self.blackchpok_reset_manual();
        self.blackchpok_clear_draft_review();
    }
    fn blackchpok_reset_root(&mut self){
        self.tabs.clear();self.blackchpok_reset_manual();
        self.path.clear();self.view=None;self.error=None;self.old.clear();self.new.clear();
        self.search_target=None;self.search_result=None;self.search_error=None;
        self.browser=None;self.browser_error=None;self.scope=None;
        self.quick_index=None;self.quick_error=None;self.quick_open=false;self.quick_query.clear();
    }
    fn blackchpok_retained_scope(&self)->Option<Arc<BlackChpokWorkspaceTools>>{
        self.scope.clone().or_else(||self.browser.as_ref().map(|v|v.tools.clone()))
            .or_else(||self.view.as_ref().map(|v|v.snapshot.tools.clone()))
    }
    pub(crate) fn blackchpok_workspace_draft(&self)->Option<Arc<BlackChpokWorkspaceTools>>{
        if self.blackchpok_busy(){return None;}
        let scope=self.blackchpok_retained_scope()?;
        scope.blackchpok_workspace().to_str().filter(|s|s.len()<=4096)?;
        Some(scope)
    }
    pub(crate) fn blackchpok_model_folder_draft(&self)->Option<PathBuf>{
        if self.blackchpok_busy(){return None;}
        let browser=self.browser.as_ref()?;
        let root=browser.tools.blackchpok_workspace();
        let path=if browser.folder=="."{root.to_path_buf()}else{root.join(&browser.folder)};
        path.to_str().filter(|s|s.len()<=4096)?;
        Some(path)
    }
    fn blackchpok_start_browser(&mut self,ctx:&egui::Context,folder:String){
        if self.blackchpok_busy(){return;}
        let tools=self.blackchpok_retained_scope();
        let root=PathBuf::from(&self.root);
        self.browser_error=None;
        let (send,receive)=mpsc::sync_channel(1);let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_workspace_list".into()).spawn(move||{
            let result=blackchpok_editor_scope(root,tools)
                .and_then(|tools|blackchpok_browser_listing(tools,folder));
            let _=send.send(result);ctx.request_repaint();
        }){
            Ok(_)=>self.browser_worker=Some(receive),
            Err(_)=>self.browser_error=Some(BlackChpokToolCode::Unavailable),
        }
    }
    fn blackchpok_poll_browser(&mut self){
        let Some(worker)=&self.browser_worker else{return;};
        match worker.try_recv(){
            Ok(result)=>{
                self.browser_worker=None;
                match result{
                    Ok(listing)=>{self.scope=Some(listing.tools.clone());self.browser=Some(listing);}
                    Err(error)=>{self.browser=None;self.browser_error=Some(error);}
                }
            }
            Err(mpsc::TryRecvError::Empty)=>{}
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.browser_worker=None;self.browser=None;self.browser_error=Some(BlackChpokToolCode::Unavailable);
            }
        }
    }
    pub(crate) fn blackchpok_tick(&mut self){
        self.blackchpok_poll();self.blackchpok_poll_search();self.blackchpok_poll_browser();self.blackchpok_poll_quick();self.blackchpok_poll_manual_io();
    }
    pub(crate) fn blackchpok_begin_quick_open(&mut self){
        self.quick_open=true;self.quick_focus=true;self.quick_query.clear();self.quick_selection=0;
        self.quick_index=None;self.quick_error=None;
    }
    pub(crate) fn blackchpok_close_quick_open(&mut self){self.quick_open=false;}
    fn blackchpok_start_quick_index(&mut self,ctx:&egui::Context){
        if !self.blackchpok_can_navigate(){return;}
        let root=PathBuf::from(&self.root);
        let retained=self.blackchpok_retained_scope();
        let (send,receive)=mpsc::sync_channel(1);
        let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_quick_open".into()).spawn(move||{
            let result=blackchpok_editor_scope(root,retained).and_then(blackchpok_quick_index);
            let _=send.send(result);ctx.request_repaint();
        }){
            Ok(_)=>self.quick_worker=Some(receive),
            Err(_)=>self.quick_error=Some(BlackChpokToolCode::Unavailable),
        }
    }
    fn blackchpok_poll_quick(&mut self){
        let Some(worker)=&self.quick_worker else{return;};
        match worker.try_recv(){
            Ok(result)=>{
                self.quick_worker=None;
                match result{
                    Ok(index)=>{self.scope=Some(index.tools.clone());self.quick_index=Some(index);}
                    Err(error)=>self.quick_error=Some(error),
                }
            }
            Err(mpsc::TryRecvError::Empty)=>{}
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.quick_worker=None;self.quick_error=Some(BlackChpokToolCode::Unavailable);
            }
        }
    }
    // Compact Tk picker. Never index an unbound home directory.
    pub(crate) fn blackchpok_quick_open_dialog(&mut self,ctx:&egui::Context,lang:&BlackChpokLanguage)->Option<usize>{
        if !self.quick_open{return None;}
        let tr=|key:&str|lang.blackchpok_text(key);
        let has_project=PathBuf::from(&self.root).is_absolute();
        if has_project&&self.quick_index.is_none()&&self.quick_error.is_none()&&self.blackchpok_can_navigate(){
            self.blackchpok_start_quick_index(ctx);
        }
        let mut open=true;let mut cancel=false;let mut project=false;let mut selected=None;
        let ready=self.blackchpok_can_navigate();
        let field=egui::Id::new("blackchpok_quick_open_filter");
        egui::Window::new(tr("blackchpok_quick_title"))
            .id(egui::Id::new("blackchpok_quick_open"))
            .default_width(460.).collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER,[0.,0.]).open(&mut open)
            .show(ctx,|ui|{
                let focused=self.quick_focus||ctx.memory(|m|m.has_focus(field));
                let (up,down,enter)=if focused{
                    ui.input_mut(|i|{
                        cancel|=i.consume_key(egui::Modifiers::NONE,egui::Key::Escape);
                        (i.consume_key(egui::Modifiers::NONE,egui::Key::ArrowUp),
                         i.consume_key(egui::Modifiers::NONE,egui::Key::ArrowDown),
                         i.consume_key(egui::Modifiers::NONE,egui::Key::Enter))
                    })
                }else{(false,false,false)};
                ui.label(tr("blackchpok_quick_hint"));
                let input=ui.add(egui::TextEdit::singleline(&mut self.quick_query)
                    .id(field).char_limit(256).desired_width(f32::INFINITY));
                if self.quick_focus{input.request_focus();self.quick_focus=false;}
                if input.changed(){self.quick_selection=0;}
                if !has_project{
                    ui.weak(tr("blackchpok_quick_project"));
                    project=ui.add_enabled(ready,egui::Button::new(tr("blackchpok_wb_project"))).clicked();
                }
                if self.blackchpok_shutdown_has_draft(){ui.weak(tr("blackchpok_editor_draft_navigation"));}
                if self.quick_worker.is_some(){ui.spinner();ui.label(tr("blackchpok_files_busy"));}
                if let Some(error)=self.quick_error{
                    ui.label(tr(match error{
                        BlackChpokToolCode::LimitExceeded=>"blackchpok_editor_limit",
                        BlackChpokToolCode::StaleRevision=>"blackchpok_editor_stale",
                        BlackChpokToolCode::PermissionDenied=>"blackchpok_editor_denied",
                        _=>"blackchpok_editor_unavailable",
                    }));
                    if ui.button(tr("blackchpok_files_refresh")).clicked(){self.quick_error=None;}
                }
                if let Some(index)=&self.quick_index{
                    let matches:Vec<_>=index.files.iter().filter(|path|blackchpok_quick_matches(path,&self.quick_query)).collect();
                    let count=matches.len();
                    let visible=count.min(200);
                    let step=i32::from(down)-i32::from(up);
                    self.quick_selection=self.quick_selection.min(visible.saturating_sub(1))
                        .saturating_add_signed(step as isize).min(visible.saturating_sub(1));
                    egui::Frame::group(ui.style()).inner_margin(6.).show(ui,|ui|{
                        egui::ScrollArea::vertical().id_salt("blackchpok_quick_results").max_height(170.).show(ui,|ui|{
                            ui.set_min_height(150.);
                            if matches.is_empty(){ui.weak(tr("blackchpok_quick_empty"));}
                            for (number,path) in matches.iter().take(visible).enumerate(){
                                let row=ui.add_sized([ui.available_width(),26.],
                                    egui::Button::new(path.as_str()).selected(number==self.quick_selection));
                                if number==self.quick_selection&&(step!=0||input.changed()){
                                    row.scroll_to_me(Some(egui::Align::Center));
                                }
                                if row.clicked(){self.quick_selection=number;input.request_focus();}
                                if ready&&row.double_clicked(){selected=Some((index.tools.clone(),(*path).to_string()));}
                            }
                        });
                    });
                    if index.limited||index.skipped>0{
                        ui.weak(format!("{} · {}: {}",tr("blackchpok_editor_search_limited"),
                            tr("blackchpok_editor_search_skipped"),index.skipped));
                    }
                    ui.horizontal_wrapped(|ui|{
                        ui.weak(format!("{}: {} / {}",tr("blackchpok_wb_results"),visible,count));
                        let choose=ui.add_enabled(ready&&visible>0,egui::Button::new(tr("blackchpok_quick_open"))
                            .fill(ui.visuals().selection.bg_fill));
                        if choose.clicked()||(enter&&ready){
                            if let Some(path)=matches.get(self.quick_selection){
                                selected=Some((index.tools.clone(),(*path).to_string()));
                            }
                        }
                        cancel|=ui.button(tr("blackchpok_review_cancel")).clicked();
                    });
                }else{cancel|=ui.button(tr("blackchpok_review_cancel")).clicked();}
            });
        if !open||cancel{self.quick_open=false;return None;}
        if project{self.quick_open=false;return Some(0);}
        if let Some((tools,path))=selected{
            if !self.blackchpok_can_navigate(){return None;}
            let root=PathBuf::from(&self.root);
            self.path=path.clone();self.view=None;self.error=None;self.search_target=None;
            self.blackchpok_start(ctx,move||{
                let tools=blackchpok_editor_scope(root,Some(tools))?;
                Ok(BlackChpokEditorResult{snapshot:Arc::new(BlackChpokEditorSnapshot::blackchpok_read_scoped(tools,path)?),
                    proposed:None,delta:None})
            });
            self.quick_open=false;
            return Some(1);
        }
        None
    }
    pub(crate) fn blackchpok_show_files(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage)->bool{
        let tr=|key:&str|language.blackchpok_text(key);
        let busy=self.blackchpok_busy();
        let navigate=self.blackchpok_can_navigate();
        if !navigate&&!busy{ui.weak(tr("blackchpok_editor_draft_navigation"));}
        if ui.add_enabled(navigate,egui::TextEdit::singleline(&mut self.root)
            .hint_text(tr("blackchpok_editor_root")).char_limit(4096).desired_width(f32::INFINITY)).changed(){
            self.blackchpok_reset_root();
        }
        let mut folder=None;let mut selected=None;
        if ui.add_enabled(!busy&&std::path::Path::new(&self.root).is_absolute(),
            egui::Button::new(tr("blackchpok_files_refresh"))).on_hover_text(tr("blackchpok_files_notice")).clicked(){
            folder=Some(self.browser.as_ref().map_or(".".to_owned(),|b|b.folder.clone()));
        }
        if self.browser_worker.is_some(){ui.label(tr("blackchpok_files_busy"));}
        if let Some(error)=self.browser_error{
            ui.label(tr(match error{
                BlackChpokToolCode::LimitExceeded=>"blackchpok_editor_limit",
                BlackChpokToolCode::StaleRevision=>"blackchpok_editor_stale",
                BlackChpokToolCode::PermissionDenied=>"blackchpok_editor_denied",
                _=>"blackchpok_editor_unavailable",
            }));
        }
        if let Some(listing)=&self.browser{
            ui.add(egui::Label::new(format!("{:?}",listing.folder)).selectable(true));
            if ui.add_enabled(!busy&&listing.folder!=".",egui::Button::new(tr("blackchpok_files_parent"))).clicked(){
                folder=Some(blackchpok_browser_parent(&listing.folder).to_owned());
            }
            egui::ScrollArea::both().id_salt("blackchpok_files_list").show(ui,|ui|{
                for entry in &listing.entries{
                    let is_dir=entry.kind==BlackChpokEntryKind::Directory;
                    let label=format!("{} {:?}",if is_dir{"▸"}else{"·"},entry.name);
                    let allowed=is_dir||blackchpok_searchable(&entry.name);
                    if ui.add_enabled(!busy&&allowed&&(is_dir||navigate),egui::Button::new(label).frame(false)).clicked(){
                        if let Some(path)=blackchpok_browser_child(&listing.folder,&entry.name){
                            if is_dir{folder=Some(path);}
                            else{selected=Some((Arc::clone(&listing.tools),path));}
                        }
                    }
                }
            });
        }
        if let Some(folder)=folder{self.blackchpok_start_browser(ui.ctx(),folder);}
        if let Some((tools,path))=selected{
            if !self.blackchpok_can_navigate(){return false;}
            self.path=path.clone();self.view=None;self.error=None;self.search_target=None;
            self.blackchpok_start(ui.ctx(),move||Ok(BlackChpokEditorResult{
                snapshot:Arc::new(BlackChpokEditorSnapshot::blackchpok_read_scoped(tools,path)?),proposed:None,delta:None}));
            return true;
        }
        false
    }
    fn blackchpok_start_search(&mut self,ctx:&egui::Context,root:PathBuf){
        if self.blackchpok_busy(){return;}
        self.search_result=None;self.search_error=None;
        let query=self.search_query.clone();let insensitive=self.search_insensitive;
        let retained=self.blackchpok_retained_scope();
        let(send,receive)=mpsc::sync_channel(1);
        let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_editor_search".into()).spawn(move||{
            let result=blackchpok_editor_scope(root,retained).and_then(|tools|{
                let result=blackchpok_project_search(&tools,&query,insensitive)?;
                tools.blackchpok_verify_root()?;
                Ok(BlackChpokScopedSearch{tools,result})
            });
            let _=send.send(result);ctx.request_repaint();
        }){
            Ok(_)=>self.search_worker=Some(receive),
            Err(_)=>self.search_error=Some(BlackChpokToolCode::Unavailable),
        }
    }
    fn blackchpok_poll_search(&mut self){
        let Some(worker)=&self.search_worker else{return;};
        match worker.try_recv(){
            Ok(result)=>{
                self.search_worker=None;
                match result{
                    Ok(result)=>{self.scope=Some(result.tools.clone());self.search_result=Some(result);}
                    Err(error)=>self.search_error=Some(error)
                }
            }
            Err(mpsc::TryRecvError::Empty)=>{}
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.search_worker=None;self.search_error=Some(BlackChpokToolCode::Unavailable);
            }
        }
    }
    fn blackchpok_show_search(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage,root:&std::path::Path){
        let tr=|key:&str|language.blackchpok_text(key);
        let busy=self.blackchpok_busy();
        egui::CollapsingHeader::new(tr("blackchpok_editor_search_title")).default_open(true).show(ui,|ui|{
            ui.weak(tr("blackchpok_editor_search_notice"));
            let changed=ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.search_query)
                .hint_text(tr("blackchpok_editor_search_query")).char_limit(BLACKCHPOK_SEARCH_QUERY)
                .desired_width(f32::INFINITY)).changed();
            let case_changed=ui.add_enabled(!busy,egui::Checkbox::new(&mut self.search_insensitive,
                tr("blackchpok_editor_search_case"))).changed();
            if changed||case_changed{self.search_result=None;self.search_error=None;}
            if ui.add_enabled(!busy&&root.is_absolute()&&!self.search_query.trim().is_empty(),
                egui::Button::new(tr("blackchpok_editor_search_start"))).clicked(){
                self.blackchpok_start_search(ui.ctx(),root.to_path_buf());
            }
            if self.search_worker.is_some(){ui.label(tr("blackchpok_editor_search_busy"));}
            if let Some(error)=self.search_error{
                ui.label(tr(match error{
                    BlackChpokToolCode::PermissionDenied=>"blackchpok_editor_denied",
                    BlackChpokToolCode::InvalidArguments=>"blackchpok_editor_search_invalid",
                    BlackChpokToolCode::StaleRevision=>"blackchpok_editor_stale",
                    _=>"blackchpok_editor_unavailable",
                }));
            }
            let mut selected=None;
            if let Some(search)=&self.search_result{
                let result=&search.result;
                ui.label(format!("{}: {} · {}: {} · {}: {}",tr("blackchpok_editor_search_matches"),result.hits.len(),
                    tr("blackchpok_editor_search_files"),result.files,tr("blackchpok_editor_search_skipped"),result.skipped));
                if result.limited{ui.weak(tr("blackchpok_editor_search_limited"));}
                egui::ScrollArea::vertical().id_salt("blackchpok_editor_search_hits").max_height(240.).show(ui,|ui|{
                    for hit in &result.hits{
                        if ui.add_enabled(self.blackchpok_can_navigate(),egui::Button::new(format!("{:?}:{}",hit.path,hit.line))).clicked(){
                            selected=Some((search.tools.clone(),hit.path.clone(),hit.line));
                        }
                        ui.add(egui::Label::new(egui::RichText::new(format!("{:?}",hit.preview)).monospace()).selectable(true));
                    }
                });
            }
            if let Some((tools,path,line))=selected{
                if !self.blackchpok_can_navigate(){return;}
                self.path=path.clone();self.view=None;self.error=None;
                self.search_target=Some(BlackChpokSearchTarget{line,query:self.search_query.clone(),insensitive:self.search_insensitive});
                self.blackchpok_start(ui.ctx(),move||Ok(BlackChpokEditorResult{
                    snapshot:Arc::new(BlackChpokEditorSnapshot::blackchpok_read_scoped(tools,path)?),proposed:None,delta:None}));
            }
        });
    }
    fn blackchpok_start(&mut self,ctx:&egui::Context,
        work:impl FnOnce()->Result<BlackChpokEditorResult,BlackChpokToolCode>+Send+'static){
        if self.blackchpok_busy(){return;}
        self.error=None;
        let (send,receive)=mpsc::sync_channel(1);
        let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_editor_preview".into()).spawn(move||{
            let _=send.send(work());ctx.request_repaint();
        }){
            Ok(_)=>self.worker=Some(receive),
            Err(_)=>self.error=Some(BlackChpokToolCode::Unavailable),
        }
    }
    fn blackchpok_poll(&mut self){
        let Some(worker)=&self.worker else{return;};
        match worker.try_recv(){
            Ok(result)=>{
                self.worker=None;
                match result{
                    Ok(view)=>{
                        if !self.tabs.contains(&view.snapshot.path){
                            if self.tabs.len()>=16{self.tabs.remove(0);}
                            self.tabs.push(view.snapshot.path.clone());
                        }
                        if self.view.as_ref().is_none_or(|previous|!Arc::ptr_eq(&previous.snapshot,&view.snapshot)){
                            self.blackchpok_reset_manual();
                        }
                        self.scope=Some(view.snapshot.tools.clone());self.view=Some(view);
                    }
                    Err(error)=>self.error=Some(error)
                }
            }
            Err(mpsc::TryRecvError::Empty)=>{}
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.worker=None;self.error=Some(BlackChpokToolCode::Unavailable);
            }
        }
    }
    pub(crate) fn blackchpok_manual_io_busy(&self)->bool{self.manual_io.is_some()}
    fn blackchpok_start_manual_io(&mut self,ctx:&egui::Context,profile:PathBuf,recover:bool){
        if self.blackchpok_busy()||!self.old.is_empty()||!self.new.is_empty(){return;}
        let Some(view)=&self.view else{return;};
        let snapshot=view.snapshot.clone();
        let draft=self.manual_draft.clone();
        if !recover&&(draft.as_ref()==Some(&snapshot.before)||draft.is_none()||view.proposed.as_ref()!=draft.as_ref()){return;}
        let (send,receive)=mpsc::sync_channel(1);
        let ctx=ctx.clone();
        self.manual_notice=None;
        self.error=None;
        match std::thread::Builder::new().name("blackchpok_editor_save".into()).spawn(move||{
            let result=(||{
                if recover{
                    let (live,restored)=snapshot.tools.blackchpok_manual_reconcile(&snapshot.path,&profile,
                        snapshot.before.as_bytes(),draft.as_deref().map(str::as_bytes))?;
                    let restored=restored.map(blackchpok_editor_text).transpose()?;
                    let updated=Arc::new(BlackChpokEditorSnapshot{tools:snapshot.tools.clone(),path:snapshot.path.clone(),before:blackchpok_editor_text(live)?});
                    Ok((updated,restored,true))
                }else{
                    let after=draft.ok_or(BlackChpokToolCode::InvalidArguments)?;
                    snapshot.tools.blackchpok_manual_save(&snapshot.path,&profile,snapshot.before.as_bytes(),after.as_bytes())?;
                    let updated=Arc::new(BlackChpokEditorSnapshot{tools:snapshot.tools.clone(),path:snapshot.path.clone(),before:after});
                    Ok((updated,None,false))
                }
            })();
            let _=send.send(result);ctx.request_repaint();
        }){
            Ok(_)=>self.manual_io=Some(receive),
            Err(_)=>self.error=Some(BlackChpokToolCode::Unavailable),
        }
    }
    fn blackchpok_poll_manual_io(&mut self){
        let Some(worker)=&self.manual_io else{return;};
        match worker.try_recv(){
            Ok(result)=>{
                self.manual_io=None;
                match result{
                    Ok((snapshot,draft,recovered))=>{
                        self.manual_notice=Some(if recovered&&draft.is_some(){"blackchpok_editor_recovered_draft"}
                            else if recovered{"blackchpok_editor_recovered_save"}else{"blackchpok_editor_saved"});
                        self.manual_draft=Some(draft.unwrap_or_else(||snapshot.before.clone()));
                        self.view=Some(BlackChpokEditorResult{snapshot,proposed:None,delta:None});
                        self.error=None;
                    }
                    Err(error)=>self.error=Some(error),
                }
            }
            Err(mpsc::TryRecvError::Empty)=>(),
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.manual_io=None;self.error=Some(BlackChpokToolCode::UncertainEffect);
            }
        }
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage,profile:Option<&Path>,write_allowed:bool){
        self.blackchpok_tick();
        let tr=|key:&str|language.blackchpok_text(key);
        let mut switch=None;
        let mut close=None;
        let mut review_manual=false;
        let mut draft_changed=false;
        let mut invalid_draft=false;
        let navigate=self.blackchpok_can_navigate();
        ui.horizontal_wrapped(|ui|{
            for (i,path) in self.tabs.iter().enumerate(){
                ui.push_id(path,|ui|{
                    let name=path.rsplit('/').next().unwrap_or(path);
                    let name=if self.path==*path&&self.blackchpok_manual_dirty(){format!("{name} *")}else{name.to_owned()};
                    if ui.add_enabled(navigate,egui::Button::selectable(self.path==*path,name)).on_hover_text(path).clicked(){
                        switch=Some(path.clone());
                    }
                    if ui.add_enabled(navigate,egui::Button::new("×").frame(false)).clicked(){close=Some(i);}
                });
            }
        });
        if let Some(i)=close{
            if self.tabs.remove(i)==self.path{
                self.path.clear();self.view=None;self.search_target=None;self.error=None;
                self.blackchpok_reset_manual();
                switch=self.tabs.last().cloned();
            }
        }
        if let Some(path)=switch{
            if let Some(tools)=self.blackchpok_retained_scope(){
                self.path=path.clone();self.view=None;self.search_target=None;self.error=None;
                self.blackchpok_reset_manual();
                self.blackchpok_start(ui.ctx(),move||Ok(BlackChpokEditorResult{
                    snapshot:Arc::new(BlackChpokEditorSnapshot::blackchpok_read_scoped(tools,path)?),proposed:None,delta:None}));
            }
        }
        let busy=self.blackchpok_busy();
        if let Some(snapshot)=self.view.as_ref().map(|view|view.snapshot.clone()){
            let lang=snapshot.path.rsplit_once('.').map_or("",|(_,ext)|ext);
            ui.horizontal_wrapped(|ui|{
                ui.strong(&snapshot.path);
                ui.weak(format!("{} B",self.manual_draft.as_ref().map_or(snapshot.before.len(),String::len)));
                if self.manual_draft.is_none()&&ui.add_enabled(!busy&&self.old.is_empty()&&self.new.is_empty(),
                    egui::Button::new(tr("blackchpok_editor_edit_text"))).clicked(){
                    self.manual_draft=Some(snapshot.before.clone());
                    self.blackchpok_clear_draft_review();
                }
                if ui.button(tr("blackchpok_editor_find_file")).clicked(){
                    self.find_open=!self.find_open;self.find_focus=self.find_open;
                }
                if self.manual_draft.is_some(){
                    if self.blackchpok_manual_dirty(){ui.weak(tr("blackchpok_editor_unsaved_text"));}
                    review_manual=ui.add_enabled(!busy&&self.blackchpok_manual_dirty(),
                        egui::Button::new(tr("blackchpok_editor_review_text"))).clicked();
                }
            });
            let h=(ui.available_height()*0.63).clamp(240.,720.);
            egui::ScrollArea::both().id_salt(("blackchpok_editor_before",&snapshot.path)).max_height(h).auto_shrink([false,false]).show(ui,|ui|{
                let mut layout=|ui:&egui::Ui,text:&dyn egui::TextBuffer,_:f32|
                    crate::blackchpok_syntax::blackchpok_highlight(ui,text,f32::INFINITY,15.,lang);
                let mut readonly=snapshot.before.as_str();
                let previous=self.manual_draft.clone();
                let text:&mut dyn egui::TextBuffer=match &mut self.manual_draft{
                    Some(draft) if !busy=>draft,
                    Some(draft)=>{readonly=draft.as_str();&mut readonly},
                    None=>&mut readonly,
                };
                let output=egui::TextEdit::multiline(text).id_salt(&snapshot.path).code_editor()
                    .char_limit(BLACKCHPOK_EDITOR_MAX_BYTES)
                    .frame(false).margin(egui::Margin{left:62,right:8,top:4,bottom:4})
                    .desired_width(f32::INFINITY).layouter(&mut layout).show(ui);
                draft_changed|=output.response.changed();
                if output.response.has_focus()&&ui.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::F)){
                    self.find_open=true;self.find_focus=true;
                }
                let clip=ui.clip_rect();
                for (i,row) in output.galley.rows.iter().enumerate(){
                    let pos=output.galley_pos+row.pos.to_vec2();
                    if pos.y>clip.bottom(){break;}
                    if pos.y+row.size.y>=clip.top(){
                        ui.painter().text(pos-egui::vec2(14.,0.),egui::Align2::RIGHT_TOP,(i+1).to_string(),
                            egui::FontId::monospace(15.),ui.visuals().weak_text_color());
                    }
                }
                if draft_changed&&self.manual_draft.as_ref().is_some_and(|draft|
                    draft.len()>BLACKCHPOK_EDITOR_MAX_BYTES||draft.contains('\0')
                    ||draft.starts_with('\u{feff}')!=snapshot.before.starts_with('\u{feff}')){
                    self.manual_draft=previous;
                    invalid_draft=true;
                    draft_changed=false;
                }
            });
            if self.find_open{
                let mut open=true;
                let mut replace=None;
                egui::Window::new(tr("blackchpok_editor_find_file"))
                    .id(egui::Id::new("blackchpok_editor_find_dialog"))
                    .default_width(480.).collapsible(false).open(&mut open).show(ui.ctx(),|ui|{
                        ui.label(tr("blackchpok_editor_find_text"));
                        let input=ui.add(egui::TextEdit::singleline(&mut self.find_query).char_limit(256).desired_width(f32::INFINITY));
                        if self.find_focus{input.request_focus();self.find_focus=false;}
                        let case_changed=ui.checkbox(&mut self.find_case,tr("blackchpok_editor_find_case")).changed();
                        if input.changed()||case_changed{self.find_selected=0;}
                        let current=self.manual_draft.as_deref().unwrap_or(&snapshot.before);
                        let ranges=blackchpok_draft_matches(current,&self.find_query,self.find_case);
                        self.find_selected=self.find_selected.min(ranges.len().saturating_sub(1));
                        ui.horizontal(|ui|{
                            if ui.add_enabled(!ranges.is_empty(),egui::Button::new("◀")).clicked(){
                                self.find_selected=(self.find_selected+ranges.len()-1)%ranges.len();
                            }
                            ui.label(format!("{}: {} / {}",tr("blackchpok_wb_results"),
                                if ranges.is_empty(){0}else{self.find_selected+1},ranges.len()));
                            if ui.add_enabled(!ranges.is_empty(),egui::Button::new("▶")).clicked(){
                                self.find_selected=(self.find_selected+1)%ranges.len();
                            }
                        });
                        if let Some(range)=ranges.get(self.find_selected){
                            let line=current[..range.start].bytes().filter(|&b|b==b'\n').count()+1;
                            ui.weak(format!("{}: {line}",tr("blackchpok_editor_search_line")));
                            ui.add(egui::Label::new(&current[range.clone()]).selectable(true));
                        }
                        ui.label(tr("blackchpok_editor_replace_text"));
                        ui.add(egui::TextEdit::singleline(&mut self.find_replacement).char_limit(8192).desired_width(f32::INFINITY));
                        let can_replace=!busy&&self.manual_draft.is_some()&&!ranges.is_empty();
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(can_replace,egui::Button::new(tr("blackchpok_editor_replace_one"))).clicked(){replace=Some(Some(self.find_selected));}
                            if ui.add_enabled(can_replace,egui::Button::new(tr("blackchpok_editor_replace_all"))).clicked(){replace=Some(None);}
                            if ui.button(tr("blackchpok_review_cancel")).clicked(){self.find_open=false;}
                        });
                    });
                self.find_open&=open;
                if let (Some(which),Some(draft))=(replace,self.manual_draft.as_ref()){
                    match blackchpok_replace_draft(draft,&self.find_query,&self.find_replacement,self.find_case,which){
                        Ok(updated)=>{self.manual_draft=Some(updated);draft_changed=true;}
                        Err(error)=>self.error=Some(error),
                    }
                }
            }
        }
        if draft_changed{self.blackchpok_clear_draft_review();self.error=None;self.manual_notice=None;}
        if invalid_draft{self.error=Some(BlackChpokToolCode::InvalidArguments);}
        if review_manual&&!draft_changed&&!invalid_draft{
            if let (Some(view),Some(draft))=(&self.view,&self.manual_draft){
                let snapshot=view.snapshot.clone();let draft=draft.clone();
                self.blackchpok_clear_draft_review();
                self.blackchpok_start(ui.ctx(),move||{
                    let proposed=snapshot.blackchpok_preview_draft(&draft)?;
                    let delta=BlackChpokEditorDelta::blackchpok_new(&snapshot.before,&proposed);
                    Ok(BlackChpokEditorResult{snapshot,proposed:Some(proposed),delta:Some(delta)})
                });
            }
        }
        ui.separator();
        ui.heading(tr("blackchpok_editor_preview_title"));
        ui.label(tr(if self.manual_draft.is_some(){"blackchpok_editor_draft_notice"}else{"blackchpok_editor_readonly_notice"}));
        let busy=self.blackchpok_busy();
        if self.blackchpok_shutdown_has_draft(){
            ui.weak(tr("blackchpok_editor_draft_navigation"));
            if ui.add_enabled(!busy,egui::Button::new(tr("blackchpok_editor_discard_draft"))).clicked(){
                self.blackchpok_discard_preview_draft();
            }
        }
        let navigate=self.blackchpok_can_navigate();
        let root_changed=ui.add_enabled(navigate,egui::TextEdit::singleline(&mut self.root)
            .hint_text(tr("blackchpok_editor_root")).char_limit(4096).desired_width(f32::INFINITY)).changed();
        let path_changed=ui.add_enabled(navigate,egui::TextEdit::singleline(&mut self.path)
            .hint_text(tr("blackchpok_editor_path")).char_limit(4096).desired_width(f32::INFINITY)).changed();
        if root_changed{self.blackchpok_reset_root();}
        else if path_changed{self.view=None;self.error=None;self.old.clear();self.new.clear();self.search_target=None;self.blackchpok_reset_manual();}
        let root=PathBuf::from(&self.root);
        if ui.add_enabled(navigate&&root.is_absolute()&&!self.path.is_empty(),egui::Button::new(tr("blackchpok_editor_read"))).clicked(){
            let path=self.path.clone();let root=root.clone();let retained=self.blackchpok_retained_scope();
            self.view=None;self.search_target=None;
            self.blackchpok_start(ui.ctx(),move||Ok(BlackChpokEditorResult{
                snapshot:Arc::new(BlackChpokEditorSnapshot::blackchpok_read_scoped(blackchpok_editor_scope(root,retained)?,path)?),
                proposed:None,delta:None}));
        }
        if self.worker.is_some()||self.manual_io.is_some(){ui.label(tr("blackchpok_editor_busy"));}
        if let Some(notice)=self.manual_notice{ui.label(tr(notice));}
        if let Some(error)=self.error{
            ui.label(tr(match error{
                BlackChpokToolCode::PermissionDenied=>"blackchpok_editor_denied",
                BlackChpokToolCode::StaleRevision=>"blackchpok_editor_stale",
                BlackChpokToolCode::LimitExceeded=>"blackchpok_editor_limit",
                BlackChpokToolCode::InvalidArguments=>"blackchpok_editor_invalid",
                BlackChpokToolCode::UncertainEffect=>"blackchpok_editor_save_uncertain",
                _=>"blackchpok_editor_unavailable",
            }));
        }
        if self.view.is_some()&&self.manual_draft.is_none(){
            ui.label(tr("blackchpok_editor_old"));
            let changed_old=ui.add_enabled(!busy,egui::TextEdit::multiline(&mut self.old).char_limit(8192)
                .desired_rows(3).desired_width(f32::INFINITY)).changed();
            ui.label(tr("blackchpok_editor_new"));
            let changed_new=ui.add_enabled(!busy,egui::TextEdit::multiline(&mut self.new).char_limit(8192)
                .desired_rows(3).desired_width(f32::INFINITY)).changed();
            if changed_old||changed_new{if let Some(view)=&mut self.view{view.proposed=None;view.delta=None;}}
            if ui.add_enabled(!busy&&!self.old.is_empty(),egui::Button::new(tr("blackchpok_editor_preview"))).clicked(){
                if let Some(view)=&self.view{
                    let snapshot=Arc::clone(&view.snapshot);let old=self.old.clone();let new=self.new.clone();
                    if let Some(view)=&mut self.view{view.proposed=None;view.delta=None;}
                    self.blackchpok_start(ui.ctx(),move||{
                        let proposed=snapshot.blackchpok_preview(&old,&new)?;
                        let delta=BlackChpokEditorDelta::blackchpok_new(&snapshot.before,&proposed);
                        Ok(BlackChpokEditorResult{snapshot,proposed:Some(proposed),delta:Some(delta)})
                    });
                }
            }
        }
        if let Some(view)=&self.view{
            if let Some(target)=&self.search_target{
                ui.label(format!("{} {}",tr("blackchpok_editor_search_line"),target.line));
                if let Some(rows)=blackchpok_search_context(&view.snapshot.before,target.line,&target.query,target.insensitive){
                    egui::ScrollArea::both().id_salt("blackchpok_search_context").max_height(140.).show(ui,|ui|{
                        for (line,row) in rows{
                            let text=egui::RichText::new(format!("{line}: {row}")).monospace();
                            ui.add(egui::Label::new(if line==target.line{text.strong()}else{text}).selectable(true));
                        }
                    });
                }else{ui.weak(tr("blackchpok_editor_search_line_changed"));}
            }
            if let Some(delta)=&view.delta{
                ui.label(format!("{} {} · -{} / +{}",tr("blackchpok_editor_changed_range"),delta.line,delta.removed,delta.added));
                ui.weak(tr("blackchpok_editor_range_notice"));
                ui.collapsing(tr("blackchpok_editor_exact_delta"),|ui|{
                    egui::ScrollArea::both().id_salt("blackchpok_editor_delta").max_height(160.).show(ui,|ui|{
                        ui.label(tr("blackchpok_editor_before"));
                        ui.add(egui::Label::new(egui::RichText::new(&delta.before).monospace()).selectable(true));
                        ui.label(tr("blackchpok_editor_after"));
                        ui.add(egui::Label::new(egui::RichText::new(&delta.after).monospace()).selectable(true));
                    });
                });
            }
            if let Some(proposed)=&view.proposed{
                ui.label(format!("{} — {} B",tr("blackchpok_editor_after"),proposed.len()));
                egui::ScrollArea::both().id_salt("blackchpok_editor_after").max_height(240.).show(ui,|ui|{
                    let mut text=proposed.as_str();
                    ui.add(egui::TextEdit::multiline(&mut text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                });
            }
        }
        let writable=write_allowed&&profile.is_some()&&!self.blackchpok_busy()&&self.old.is_empty()&&self.new.is_empty();
        let reviewed=self.blackchpok_manual_dirty()&&self.view.as_ref().is_some_and(|view|view.proposed.as_ref()==self.manual_draft.as_ref());
        if self.view.is_some(){
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(writable&&reviewed,egui::Button::new(tr("blackchpok_editor_save_reviewed"))).clicked(){
                    if let Some(profile)=profile{self.blackchpok_start_manual_io(ui.ctx(),profile.to_path_buf(),false);}
                }
                if ui.add_enabled(writable,egui::Button::new(tr("blackchpok_editor_reconcile")))
                    .on_hover_text(tr("blackchpok_editor_reconcile_hint")).clicked(){
                    if let Some(profile)=profile{self.blackchpok_start_manual_io(ui.ctx(),profile.to_path_buf(),true);}
                }
            });
            if !write_allowed{ui.weak(tr("blackchpok_editor_save_reserved"));}
        }
        if ui.add_enabled(self.blackchpok_can_navigate()&&(self.view.is_some()||self.error.is_some()),egui::Button::new(tr("blackchpok_editor_clear"))).clicked(){
            self.view=None;self.error=None;self.old.clear();self.new.clear();self.search_target=None;self.blackchpok_reset_manual();
        }
        self.blackchpok_show_search(ui,language,&root);
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_changed_range_handles_insert_delete_and_final_newline() {
        assert_eq!(blackchpok_changed_range("a\nb\nc\n", "a\nx\nc\n"), (2, vec!["b\n"], vec!["x\n"]));
        assert_eq!(blackchpok_changed_range("a\n", "a\nb"), (2, vec![], vec!["b"]));
        assert_eq!(blackchpok_changed_range("a\n", "a"), (1, vec!["a\n"], vec!["a"]));
        assert_eq!(blackchpok_changed_range("a\nb", "a\n"), (2, vec!["b"], vec![]));
        assert_eq!(blackchpok_changed_range("same", "same"), (2, vec![], vec![]));
    }
    #[test]
    fn blackchpok_editor_delta_preserves_crlf_and_control_bytes(){
        let d=BlackChpokEditorDelta::blackchpok_new("one\r\ntwo\r\n","one\r\nthree\t\r\n");
        assert_eq!((d.line,d.removed,d.added),(2,1,1));
        assert_eq!(d.before,format!("{:?}","two\r\n"));
        assert_eq!(d.after,format!("{:?}","three\t\r\n"));
    }
    #[test]
    fn blackchpok_browser_uses_guardian_scope_and_directory_order(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_browser_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokBrowserTemp(PathBuf);
        impl Drop for BlackChpokBrowserTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let temp=BlackChpokBrowserTemp(root);
        std::fs::create_dir(temp.0.join("src")).unwrap();
        std::fs::create_dir(temp.0.join("userdata")).unwrap();
        std::fs::write(temp.0.join("a.rs"),"hello").unwrap();
        std::fs::write(temp.0.join("src/b.rs"),"Привіт").unwrap();
        std::fs::write(temp.0.join("credentials.json"),"private").unwrap();
        #[cfg(unix)] std::os::unix::fs::symlink(temp.0.join("a.rs"),temp.0.join("alias.rs")).unwrap();
        let tools=Arc::new(BlackChpokWorkspaceTools::blackchpok_new(&temp.0).unwrap());
        let listing=blackchpok_browser_listing(Arc::clone(&tools),".".into()).unwrap();
        assert_eq!(listing.entries.iter().map(|e|e.name.as_str()).collect::<Vec<_>>(),["src","a.rs"]);
        let path=blackchpok_browser_child("src","b.rs").unwrap();
        assert_eq!(blackchpok_browser_parent(&path),"src");
        assert_eq!(blackchpok_browser_parent("src"),".");
        assert!(blackchpok_browser_child(".","../secret").is_none());
        assert!(blackchpok_browser_child(".","a\\\\b").is_none());
        assert!(blackchpok_browser_listing(Arc::clone(&tools),"../".into()).is_err());
        let index=blackchpok_quick_index(tools.clone()).unwrap();
        assert_eq!(index.files,["a.rs","src/b.rs"]);
        assert!(blackchpok_quick_matches("src/Привіт.rs","SRC ПРИВІТ"));
        assert!(!blackchpok_quick_matches("src/Привіт.rs","secret"));
        let snapshot=BlackChpokEditorSnapshot::blackchpok_read_scoped(tools,path).unwrap();
        assert_eq!(snapshot.before,"Привіт");
        let mut editor=BlackChpokEditor{browser:Some(listing),..Default::default()};
        assert!(editor.blackchpok_workspace_draft().is_some());
        editor.blackchpok_reset_root();assert!(editor.blackchpok_workspace_draft().is_none());
    }
    #[test]
    fn blackchpok_editor_draft_protects_navigation_and_retained_scope(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_editor_scope_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let tmp=BlackChpokTemp(root);
        let workspace=tmp.0.join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::write(workspace.join("source.rs"),"original").unwrap();
        let tools=blackchpok_editor_scope(workspace.clone(),None).unwrap();
        let mut editor=BlackChpokEditor{root:workspace.to_str().unwrap().into(),scope:Some(tools.clone()),..Default::default()};
        editor.old="original".into();editor.new="draft".into();
        assert!(!editor.blackchpok_can_navigate());
        assert_eq!(editor.new,"draft");
        editor.blackchpok_discard_preview_draft();assert!(editor.blackchpok_can_navigate());
        let original=tmp.0.join("original");
        std::fs::rename(&workspace,&original).unwrap();
        std::fs::create_dir(&workspace).unwrap();
        std::fs::write(workspace.join("source.rs"),"replacement").unwrap();
        assert!(blackchpok_editor_scope(workspace.clone(),editor.blackchpok_retained_scope()).is_err());
        assert!(BlackChpokEditorSnapshot::blackchpok_read_scoped(tools.clone(),"source.rs".into()).is_err());
        assert!(blackchpok_project_search(&tools,"replacement",false).is_err());
        assert_eq!(std::fs::read_to_string(workspace.join("source.rs")).unwrap(),"replacement");
        editor.blackchpok_reset_root();
        assert!(blackchpok_editor_scope(workspace,editor.blackchpok_retained_scope()).is_ok());
    }
    #[test]
    fn blackchpok_search_navigation_rechecks_fresh_unicode_line(){
        let text="first\r\nПривіт\r\nlast\r\n";
        let rows=blackchpok_search_context(text,2,"ПРИВІТ",true).unwrap();
        assert_eq!(rows.len(),3);assert_eq!(rows[1],(2,format!("{:?}","Привіт")));
        assert!(blackchpok_search_context(text,2,"ПРИВІТ",false).is_none());
        assert!(blackchpok_search_context(text,1,"Привіт",true).is_none());
        assert!(blackchpok_search_context(text,0,"first",false).is_none());
        assert!(blackchpok_search_context(text,4,"last",false).is_none());
        assert!(blackchpok_search_context(text,2,"",false).is_none());
    }
    #[test]
    fn blackchpok_editor_bounded_utf8(){
        assert_eq!(blackchpok_editor_text("рядок\r\n".as_bytes().to_vec()).unwrap(),"рядок\r\n");
        assert_eq!(blackchpok_editor_text(vec![b'x';BLACKCHPOK_EDITOR_MAX_BYTES+1]),Err(BlackChpokToolCode::LimitExceeded));
        assert_eq!(blackchpok_editor_text(vec![0]),Err(BlackChpokToolCode::InvalidArguments));
        assert_eq!(blackchpok_editor_text(vec![255]),Err(BlackChpokToolCode::InvalidArguments));
    }
    #[test]
    fn blackchpok_project_search_historical_scope_and_bounds(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_search_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokSearchTemp(PathBuf);
        impl Drop for BlackChpokSearchTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let tmp=BlackChpokSearchTemp(root);
        std::fs::create_dir(tmp.0.join("src")).unwrap();
        std::fs::create_dir(tmp.0.join("userdata")).unwrap();
        let original="Привіт\r\nHELLO\r\nhello\r\n";
        std::fs::write(tmp.0.join("src/a.rs"),original).unwrap();
        for path in ["userdata/private.txt",".env.txt","secret.key","credentials.json","owner_master.txt"]{
            std::fs::write(tmp.0.join(path),"hello").unwrap();
        }
        std::fs::write(tmp.0.join("binary.rs"),b"hello\0").unwrap();
        std::fs::write(tmp.0.join("large.rs"),vec![b'x';BLACKCHPOK_EDITOR_MAX_BYTES+1]).unwrap();
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&tmp.0).unwrap();
        assert_eq!(tools.blackchpok_read_bounded("large.rs",BLACKCHPOK_EDITOR_MAX_BYTES),Err(BlackChpokToolCode::LimitExceeded));
        let exact=blackchpok_project_search(&tools,"hello",false).unwrap();
        assert_eq!(exact.hits.len(),1);
        assert_eq!(exact.hits[0].path,"src/a.rs");
        assert_eq!(exact.hits[0].line,3);
        assert_eq!(exact.skipped,2);
        let folded=blackchpok_project_search(&tools,"hello",true).unwrap();
        assert_eq!(folded.hits.iter().map(|h|h.line).collect::<Vec<_>>(),[2,3]);
        assert_eq!(blackchpok_project_search(&tools,"ПРИВІТ",true).unwrap().hits.len(),1);
        assert_eq!(std::fs::read_to_string(tmp.0.join("src/a.rs")).unwrap(),original);
        std::fs::write(tmp.0.join("many.txt"),"hello\n".repeat(BLACKCHPOK_SEARCH_MATCHES+1)).unwrap();
        let many=blackchpok_project_search(&tools,"hello",false).unwrap();
        assert_eq!(many.hits.len(),BLACKCHPOK_SEARCH_MATCHES);
        assert!(many.limited);
        for query in [""," ","hello\n","hello\0"]{
            assert!(blackchpok_project_search(&tools,query,false).is_err());
        }
        assert!(blackchpok_project_search(&tools,&"x".repeat(BLACKCHPOK_SEARCH_QUERY+1),false).is_err());
        #[cfg(unix)]{
            std::os::unix::fs::symlink(tmp.0.join("src/a.rs"),tmp.0.join("alias.rs")).unwrap();
            assert!(tools.blackchpok_read_bounded("alias.rs",BLACKCHPOK_EDITOR_MAX_BYTES).is_err());
            let hits=blackchpok_project_search(&tools,"Привіт",false).unwrap().hits;
            assert_eq!(hits.len(),1);assert_eq!(hits[0].path,"src/a.rs");
        }
    }
    #[test]
    fn blackchpok_draft_find_replace_preserves_utf8_and_exact_bytes(){
        let original="\u{feff}Привіт\r\nПРИВІТ\r\n";
        let ranges=blackchpok_draft_matches(original,"привіт",false);
        assert_eq!(ranges.len(),2);
        assert_eq!(&original[ranges[1].clone()],"ПРИВІТ");
        assert_eq!(blackchpok_replace_draft(original,"привіт","Hello",false,Some(1)).unwrap(),
            "\u{feff}Привіт\r\nHello\r\n");
        assert_eq!(blackchpok_replace_draft(original,"привіт","",false,None).unwrap(),"\u{feff}\r\n\r\n");
        assert!(blackchpok_replace_draft(original,"\u{feff}","",true,None).is_err());
        assert!(blackchpok_replace_draft(original,"Привіт","\0",true,None).is_err());
        assert!(blackchpok_replace_draft("aa","a",&"x".repeat(BLACKCHPOK_EDITOR_MAX_BYTES),true,None).is_err());
    }
    #[test]
    fn blackchpok_editor_uses_guardian_without_writing(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_editor_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let tmp=BlackChpokTemp(root);
        let path=tmp.0.join("source.rs");
        let bytes=b"one\r\ntwo\r\n";
        std::fs::write(&path,bytes).unwrap();
        let snapshot=BlackChpokEditorSnapshot::blackchpok_read(tmp.0.clone(),"source.rs".into()).unwrap();
        assert_eq!(snapshot.blackchpok_preview("two","three").unwrap(),"one\r\nthree\r\n");
        assert_eq!(snapshot.blackchpok_preview_draft("one\r\nmanual\r\n").unwrap(),"one\r\nmanual\r\n");
        assert!(snapshot.blackchpok_preview_draft("\0").is_err());
        let mut editor=BlackChpokEditor{view:Some(BlackChpokEditorResult{
            snapshot:Arc::new(BlackChpokEditorSnapshot::blackchpok_read(tmp.0.clone(),"source.rs".into()).unwrap()),
            proposed:None,delta:None}),manual_draft:Some("edited".into()),..Default::default()};
        assert!(editor.blackchpok_shutdown_has_draft());
        assert!(!editor.blackchpok_can_navigate());
        editor.blackchpok_discard_preview_draft();
        assert!(editor.blackchpok_can_navigate());
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
        assert!(snapshot.blackchpok_preview("absent","three").is_err());
        std::fs::write(&path,b"changed").unwrap();
        assert_eq!(snapshot.blackchpok_preview("two","three"),Err(BlackChpokToolCode::StaleRevision));
        assert_eq!(snapshot.blackchpok_preview_draft("manual"),Err(BlackChpokToolCode::StaleRevision));
    }
}

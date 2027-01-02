//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-MODEL-HUB; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: explicit local GGUF inspection in the existing IDE agent panel.
//! INVARIANT: a single bounded inspection worker, no automatic model load/download.
//! BOUNDARY: user-selected local file, unknown runtime fit; no agent or remote file authority.
//! HANDOFF: docs/blackchpok_handoff.md

use crate::{blackchpok_context::{blackchpok_estimate_kv,BlackChpokKvFormat},
    blackchpok_gguf::{blackchpok_inspect_layout,BlackChpokTensorLayout},
    blackchpok_language::BlackChpokLanguage};
use crate::blackchpok_host_memory::BlackChpokHostMemory;
use crate::blackchpok_runtime_profile::BlackChpokHostCpu;
use crate::blackchpok_verification::{BlackChpokWorkspaceTools,BlackChpokRequest,BlackChpokObservation,BlackChpokEntryKind,BlackChpokToolCode};
type BlackChpokModelInspection=(BlackChpokTensorLayout,bool,BlackChpokHostMemory,BlackChpokHostCpu);
use eframe::egui;
use std::{io,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,Receiver}}};

#[derive(Debug,PartialEq,Eq)]
struct BlackChpokCatalogListing{
    paths:Vec<PathBuf>,
    sizes:std::collections::BTreeMap<PathBuf,u64>,
    unavailable:Vec<PathBuf>,
}
#[derive(Default)]
pub(crate) struct BlackChpokModelHub{
    tab:u8,
    hardware:Option<(BlackChpokHostMemory,BlackChpokHostCpu)>,
    path:String,
    catalog_root:String,
    catalog_query:String,
    standard_catalog_roots:Vec<PathBuf>,
    sibling_catalog:Option<PathBuf>,
    catalog_worker:Option<Receiver<Result<BlackChpokCatalogListing,BlackChpokToolCode>>>,
    catalog_result:Option<Result<BlackChpokCatalogListing,BlackChpokToolCode>>,
    catalog_cancelled:bool,
    model_pin:String,
    worker:Option<Receiver<io::Result<BlackChpokModelInspection>>>,
    result:Option<io::Result<BlackChpokModelInspection>>,
    bundle_path:String,
    bundle_pin:String,
    bundle_worker:Option<Receiver<io::Result<usize>>>,
    bundle_result:Option<io::Result<usize>>,
    pair_worker:Option<Receiver<io::Result<crate::blackchpok_runtime_bundle::BlackChpokV5PairReview>>>,
    pair_result:Option<io::Result<crate::blackchpok_runtime_bundle::BlackChpokV5PairReview>>,
    inspection_stop:Option<Arc<AtomicBool>>,
    profile_help:String,
    profile_context:u32,
    profile_budget_mib:u32,
    profile:Option<Result<crate::blackchpok_runtime_profile::BlackChpokProfileCandidate,crate::blackchpok_runtime_profile::BlackChpokProfileError>>,
}
// Historical Model Hub recognizes portable userdata/models next to
// the application. Preserve that layout as an explicit local scan
// candidate, plus the current app profile's models directory. No
// automatic provisioning, recursive scan, environment override or trust.
fn blackchpok_standard_catalog_roots(config:Option<&Path>,executable:Option<&Path>)->Vec<PathBuf>{
    let mut roots=Vec::new();
    for root in [executable.filter(|p|p.is_absolute()).and_then(Path::parent).map(|p|p.join("userdata").join("models")),
        config.filter(|p|p.is_absolute()).map(|p|p.join("models"))].into_iter().flatten(){
        if root.to_str().is_some_and(|s|s.len()<=4096)&&!roots.contains(&root){roots.push(root);}
    }
    roots
}
fn blackchpok_model_path(path:&Path)->bool{
    if !path.is_absolute(){return false;}
    #[cfg(windows)]{
        use std::path::{Component,Prefix};
        if !matches!(path.components().next(),Some(Component::Prefix(p))
            if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_))){return false;}
    }
    let Some(name)=path.file_name().and_then(|n|n.to_str())else{return false;};
    let name=name.to_ascii_lowercase();
    if !name.ends_with(".gguf")||name.contains("mmproj"){return false;}
    let parts:Vec<_>=name.split(['-','_','.']).collect();
    // Historical model_hub.py separates projectors even when the
    // component suffix follows the model name. Do not load a projector.
    !parts.contains(&"projector")&&!parts.windows(2).any(|p|p[0]=="vision"&&p[1]=="proj")
        &&!parts.contains(&"visionproj")
}
// Reuse the historical local model listing, but use current Guardian
// scope and bounds. Names are observations, never verified model identity.
fn blackchpok_model_catalog_details(root:&Path,stop:&AtomicBool)
    ->Result<Vec<(PathBuf,Option<u64>)>,BlackChpokToolCode>{
    if !blackchpok_model_path(&root.join("blackchpok_probe.gguf")){
        return Err(BlackChpokToolCode::PermissionDenied);
    }
    let tools=BlackChpokWorkspaceTools::blackchpok_new(root)?;
    let BlackChpokObservation::Directory{entries}=tools.blackchpok_execute(BlackChpokRequest::ListDir{path:"."})?
        else{return Err(BlackChpokToolCode::Unavailable);};
    let mut files=Vec::new();
    for entry in entries{
        if stop.load(Ordering::Acquire){return Err(BlackChpokToolCode::Unavailable);}
        if entry.kind!=BlackChpokEntryKind::File{continue;}
        let path=tools.blackchpok_workspace().join(&entry.name);
        if !blackchpok_model_path(&path)||!path.to_str().is_some_and(|p|p.len()<=4096){continue;}
        let size=tools.blackchpok_observed_file_size(&entry.name).ok();
        files.push((path,size));
    }
    tools.blackchpok_verify_root()?;
    Ok(files)
}
#[cfg(test)]
fn blackchpok_model_catalog(root:&Path)->Result<Vec<PathBuf>,BlackChpokToolCode>{
    Ok(blackchpok_model_catalog_details(root,&AtomicBool::new(false))?.into_iter().map(|(path,_)|path).collect())
}
// At most two standard roots; keep successful results even if the other
// folder is missing or denied. Never treat failure as an empty catalog.
fn blackchpok_scan_catalogs(roots:&[PathBuf],stop:&AtomicBool)->Result<BlackChpokCatalogListing,BlackChpokToolCode>{
    if roots.is_empty()||roots.len()>2{return Err(BlackChpokToolCode::InvalidArguments);}
    let mut listing=BlackChpokCatalogListing{paths:Vec::new(),sizes:Default::default(),unavailable:Vec::new()};
    let mut first_error=None;
    let mut successful=0;
    for root in roots{
        if stop.load(Ordering::Acquire){return Err(BlackChpokToolCode::Unavailable);}
        match blackchpok_model_catalog_details(root,stop){
            Ok(files)=>{
                successful+=1;
                for (path,size) in files{
                    // A later failed observation of the same path never
                    // inherits an earlier size from another root.
                    listing.sizes.remove(&path);
                    if let Some(bytes)=size{listing.sizes.insert(path.clone(),bytes);}
                    listing.paths.push(path);
                }
            }
            Err(error)=>{first_error.get_or_insert(error);listing.unavailable.push(root.clone());}
        }
    }
    if stop.load(Ordering::Acquire){return Err(BlackChpokToolCode::Unavailable);}
    if successful==0{return Err(first_error.unwrap_or(BlackChpokToolCode::Unavailable));}
    listing.paths.sort();listing.paths.dedup();
    Ok(listing)
}
fn blackchpok_catalog_matches(path:&Path,query:&str)->bool{
    let Some(path)=path.to_str()else{return false;};
    let path=path.to_lowercase();
    query.split_whitespace().all(|word|path.contains(&word.to_lowercase()))
}
fn blackchpok_context_label(estimate:crate::blackchpok_native_profile::BlackChpokV5ContextEstimate,language:&BlackChpokLanguage)->String{
    use crate::blackchpok_native_profile::BlackChpokV5ContextEstimate as E;
    match estimate{
        E::Fits(tokens)=>format!("{tokens}"),
        E::Unknown=>language.blackchpok_text("blackchpok_model_context_unknown").into(),
        E::Unsupported=>language.blackchpok_text("blackchpok_model_context_unsupported").into(),
        E::Insufficient=>language.blackchpok_text("blackchpok_model_context_insufficient").into(),
    }
}
fn blackchpok_inspection_result<T>(result:io::Result<T>,stop:Option<&AtomicBool>)->io::Result<T>{
    if stop.is_some_and(|stop|stop.load(Ordering::Acquire)){Err(io::ErrorKind::Interrupted.into())}else{result}
}
impl BlackChpokModelHub{
    pub(crate) fn blackchpok_set_standard_catalogs(&mut self,config:Option<&Path>,executable:Option<&Path>){
        self.standard_catalog_roots=blackchpok_standard_catalog_roots(config,executable);
        self.sibling_catalog=executable.filter(|p|p.is_absolute()).and_then(Path::parent)
            .map(|p|p.join("models")).filter(|p|!self.standard_catalog_roots.contains(p));
    }
    fn blackchpok_begin_catalog_scan(&mut self,root:PathBuf,ctx:&egui::Context)->bool{
        self.blackchpok_begin_catalogs(vec![root],ctx)
    }
    fn blackchpok_begin_standard_scan(&mut self,ctx:&egui::Context)->bool{
        self.blackchpok_begin_catalogs(self.standard_catalog_roots.clone(),ctx)
    }
    fn blackchpok_begin_catalogs(&mut self,roots:Vec<PathBuf>,ctx:&egui::Context)->bool{
        if self.blackchpok_shutdown_busy()||roots.is_empty()||roots.len()>2||
            roots.iter().any(|root|!root.is_absolute()||!root.to_str().is_some_and(|s|s.len()<=4096)){return false;}
        self.catalog_root=if roots.len()==1{roots[0].to_str().unwrap().to_owned()}else{String::new()};
        self.catalog_query.clear();
        self.catalog_result=None;self.catalog_cancelled=false;
        let (send,receive)=mpsc::sync_channel(1);let ctx=ctx.clone();
        let stop=self.blackchpok_inspection_flag();
        match std::thread::Builder::new().name("blackchpok_model_catalog".into()).spawn(move||{
            let result=blackchpok_scan_catalogs(&roots,&stop);
            let _=send.send(result);ctx.request_repaint();
        }){
            Ok(_)=>{self.catalog_worker=Some(receive);true}
            Err(_)=>{self.catalog_result=Some(Err(BlackChpokToolCode::Unavailable));self.inspection_stop=None;false}
        }
    }
    fn blackchpok_inspection_flag(&mut self)->Arc<AtomicBool>{
        let stop=Arc::new(AtomicBool::new(false));self.inspection_stop=Some(stop.clone());stop
    }
    pub(crate) fn blackchpok_shutdown_busy(&self)->bool{
        self.worker.is_some()||self.bundle_worker.is_some()||self.pair_worker.is_some()||self.catalog_worker.is_some()
    }
    pub(crate) fn blackchpok_stop_inspection(&self){
        if let Some(stop)=&self.inspection_stop{stop.store(true,Ordering::Release);}
    }
    fn blackchpok_activity_key(&self)->Option<&'static str>{
        if self.inspection_stop.as_ref().is_some_and(|stop|stop.load(Ordering::Acquire)){
            Some("blackchpok_model_cancelling")
        }else if self.bundle_worker.is_some(){
            Some("blackchpok_model_bundle_busy")
        }else if self.worker.is_some()||self.pair_worker.is_some()||self.catalog_worker.is_some(){
            Some("blackchpok_model_inspecting")
        }else{None}
    }
    // Keep the controls accessible even when the Agent panel is hidden.
    // Inspection still grants no execution or model admission authority.
    pub(crate) fn blackchpok_show_global_status(&self,ui:&mut egui::Ui,language:&BlackChpokLanguage)->bool{
        let Some(key)=self.blackchpok_activity_key()else{return false;};
        let tr=|key:&str|language.blackchpok_text(key);
        // A panicking/disconnected worker may not request its final
        // repaint. Poll only while a worker exists, never on idle.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        ui.label(tr(key));
        let show=ui.button(tr("blackchpok_model_show")).clicked();
        if let Some(stop)=&self.inspection_stop{
            if ui.add_enabled(!stop.load(Ordering::Acquire),
                egui::Button::new(tr("blackchpok_model_cancel_inspection"))).clicked(){
                self.blackchpok_stop_inspection();
            }
        }
        show
    }
    pub(crate) fn blackchpok_review_observation(&self)->Option<crate::blackchpok_runtime_bundle::BlackChpokV5PairReview>{
        if self.worker.is_some()||self.bundle_worker.is_some()||self.pair_worker.is_some()||self.catalog_worker.is_some(){return None;}
        self.pair_result.as_ref()?.as_ref().ok().copied()
    }
    pub(crate) fn blackchpok_show_review_observation(ui:&mut egui::Ui,language:&BlackChpokLanguage,
        review:crate::blackchpok_runtime_bundle::BlackChpokV5PairReview){
        let tr=|key:&str|language.blackchpok_text(key);
        let mib=|bytes:Option<u64>|bytes.map_or_else(||"?".into(),|n|format!("{:.0}",n as f64/1048576.));
        ui.label(format!("{}: {} / {} MiB",tr("blackchpok_model_ram_observed"),
            mib(review.memory.available_bytes),mib(review.memory.total_bytes)));
        ui.label(format!("{}: {} MiB",tr("blackchpok_model_ram_reserve"),mib(review.memory.blackchpok_model_ram_reserve())));
        ui.label(format!("{}: {} MiB",tr("blackchpok_model_ram_budget"),mib(review.memory.blackchpok_model_ram_budget())));
        ui.label(tr(if review.cpu_supported{"blackchpok_v5_cpu_compatible"}else{"blackchpok_v5_cpu_incompatible"}));
        if review.cpu_supported{ui.label(format!("{}: {}",tr("blackchpok_v5_worker_threads"),review.cpu_threads));}
        ui.label(format!("{}: {}",tr("blackchpok_model_auto_generation"),blackchpok_context_label(review.generation_context,language)));
        ui.label(format!("{}: {}",tr("blackchpok_model_auto_embedding"),blackchpok_context_label(review.embedding_context,language)));
        ui.collapsing(tr("blackchpok_model_pair_identity"),|ui|{
            ui.add(egui::Label::new(format!("Bundle SHA-256: {}",crate::blackchpok_os_sha256::blackchpok_hex_sha256(review.bundle_digest))).selectable(true));
            ui.add(egui::Label::new(format!("Bridge SHA-256: {} ({} B)",crate::blackchpok_os_sha256::blackchpok_hex_sha256(review.bridge_digest),review.bridge_bytes)).selectable(true));
            ui.add(egui::Label::new(format!("GGUF SHA-256: {} ({} B)",crate::blackchpok_os_sha256::blackchpok_hex_sha256(review.model_digest),review.model_bytes)).selectable(true));
        });
        ui.weak(tr("blackchpok_model_auto_notice"));
    }
    pub(crate) fn blackchpok_selected_model(&self)->Option<PathBuf>{
        let path=PathBuf::from(&self.path);
        blackchpok_model_path(&path).then_some(path)
    }
    fn blackchpok_select_catalog_path(&mut self,path:String){
        if self.path!=path{
            self.path=path;self.model_pin.clear();self.result=None;self.profile=None;self.pair_result=None;
            self.profile_context=0;
        }
    }
    pub(crate) fn blackchpok_offer_folder(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage,folder:Option<PathBuf>){
        if self.worker.is_some()||self.bundle_worker.is_some()||self.pair_worker.is_some()||self.catalog_worker.is_some(){return;}
        let Some(folder)=folder else{return;};
        let Some(folder)=folder.to_str() else{return;};
        if self.catalog_root!=folder&&ui.button(language.blackchpok_text("blackchpok_model_use_folder")).clicked(){
            self.catalog_root=folder.to_owned();self.catalog_result=None;self.catalog_cancelled=false;
        }
    }
    pub(crate) fn blackchpok_tick(&mut self){
        if let Some(worker)=&self.catalog_worker{
            match worker.try_recv(){
                Ok(result)=>{
                    self.catalog_cancelled=self.inspection_stop.as_ref().is_some_and(|stop|stop.load(Ordering::Acquire));
                    self.catalog_result=if self.catalog_cancelled{None}else{Some(result)};
                    self.catalog_worker=None;self.inspection_stop=None;
                }
                Err(mpsc::TryRecvError::Disconnected)=>{
                    self.catalog_cancelled=self.inspection_stop.as_ref().is_some_and(|stop|stop.load(Ordering::Acquire));
                    self.catalog_result=if self.catalog_cancelled{None}else{Some(Err(BlackChpokToolCode::Unavailable))};
                    self.catalog_worker=None;self.inspection_stop=None;
                }
                Err(mpsc::TryRecvError::Empty)=>{}
            }
        }
        if let Some(worker)=&self.worker{
            match worker.try_recv(){
                Ok(result)=>{self.result=Some(blackchpok_inspection_result(result,self.inspection_stop.as_deref()));self.worker=None;self.inspection_stop=None;}
                Err(mpsc::TryRecvError::Disconnected)=>{
                    self.result=Some(blackchpok_inspection_result(Err(io::ErrorKind::BrokenPipe.into()),self.inspection_stop.as_deref()));self.worker=None;self.inspection_stop=None;
                }
                Err(mpsc::TryRecvError::Empty)=>{}
            }
        }
        if let Some(worker)=&self.bundle_worker{
            match worker.try_recv(){
                Ok(result)=>{self.bundle_result=Some(blackchpok_inspection_result(result,self.inspection_stop.as_deref()));self.bundle_worker=None;self.inspection_stop=None;}
                Err(mpsc::TryRecvError::Disconnected)=>{self.bundle_result=Some(blackchpok_inspection_result(Err(io::ErrorKind::BrokenPipe.into()),self.inspection_stop.as_deref()));self.bundle_worker=None;self.inspection_stop=None;}
                Err(mpsc::TryRecvError::Empty)=>(),
            }
        }
        if let Some(worker)=&self.pair_worker{
            match worker.try_recv(){
                Ok(result)=>{self.pair_result=Some(blackchpok_inspection_result(result,self.inspection_stop.as_deref()));self.pair_worker=None;self.inspection_stop=None;}
                Err(mpsc::TryRecvError::Disconnected)=>{
                    self.pair_result=Some(blackchpok_inspection_result(Err(io::ErrorKind::BrokenPipe.into()),self.inspection_stop.as_deref()));self.pair_worker=None;self.inspection_stop=None;
                }
                Err(mpsc::TryRecvError::Empty)=>{}
            }
        }
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        self.blackchpok_tick();
        let tr=|key:&str|language.blackchpok_text(key);
        let (memory,cpu)=self.hardware.get_or_insert_with(||(BlackChpokHostMemory::blackchpok_detect(),BlackChpokHostCpu::blackchpok_detect()));
        ui.horizontal_wrapped(|ui|{
            let gib=|v:Option<u64>|v.map_or_else(||"?".to_owned(),|n|format!("{:.1}",n as f64/1073741824.));
            ui.strong(format!("{}  {}",tr("blackchpok_model_cpu_threads"),cpu.threads.map_or_else(||"?".to_owned(),|n|n.to_string())));
            ui.separator();
            ui.label(format!("RAM   {} / {} GiB",gib(memory.available_bytes),gib(memory.total_bytes))).on_hover_text(tr("blackchpok_model_ram_observed"));
            if ui.button("↻").on_hover_text(tr("blackchpok_hub_refresh")).clicked(){
                *memory=BlackChpokHostMemory::blackchpok_detect();*cpu=BlackChpokHostCpu::blackchpok_detect();
            }
        });
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui|{
            for (n,key) in ["blackchpok_hub_local","blackchpok_hub_engine","blackchpok_model_pair_title"].into_iter().enumerate(){
                ui.selectable_value(&mut self.tab,n as u8,tr(key));
            }
        });
        ui.separator();
        let busy=self.blackchpok_shutdown_busy();
        if self.tab==1{
        ui.heading(tr("blackchpok_model_bundle"));
        ui.label(tr("blackchpok_model_bundle_notice"));
        let busy=self.worker.is_some()||self.bundle_worker.is_some()||self.pair_worker.is_some()||self.catalog_worker.is_some();
        let mut changed=false;
        changed|=ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.bundle_path).char_limit(4096)
            .hint_text(tr("blackchpok_model_bundle_path")).desired_width(f32::INFINITY)).changed();
        changed|=ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.bundle_pin).char_limit(64)
            .hint_text(tr("blackchpok_model_bundle_pin")).desired_width(f32::INFINITY)).changed();
        if changed{self.bundle_result=None;self.pair_result=None;}
        if ui.add_enabled(!busy&&Path::new(&self.bundle_path).is_absolute()&&
            crate::blackchpok_os_sha256::blackchpok_parse_sha256(&self.bundle_pin).is_some(),
            egui::Button::new(tr("blackchpok_model_bundle_check"))).clicked(){
            let path=PathBuf::from(&self.bundle_path);let pin=self.bundle_pin.clone();
            let (send,receive)=mpsc::sync_channel(1);let ctx=ui.ctx().clone();
            self.bundle_result=None;self.pair_result=None;
            let stop=self.blackchpok_inspection_flag();
            match std::thread::Builder::new().name("blackchpok_bundle_verify".into()).spawn(move||{
                let result=crate::blackchpok_runtime_bundle::blackchpok_verify_bundle_cancellable(&path,&pin,&stop).map(|bundle|bundle.blackchpok_count());
                let _=send.send(result);ctx.request_repaint();
            }){
                Ok(_)=>self.bundle_worker=Some(receive),
                Err(e)=>{self.bundle_result=Some(Err(e));self.inspection_stop=None;},
            }
        }
        if self.bundle_worker.is_some(){ui.label(tr("blackchpok_model_bundle_busy"));}
        if let Some(result)=&self.bundle_result{
            match result{
                Ok(count)=>{ui.label(format!("{}: {count}",tr("blackchpok_model_bundle_match")));}
                Err(e)=>{ui.label(tr(if e.kind()==io::ErrorKind::Interrupted{"blackchpok_model_cancelled"}else{"blackchpok_model_bundle_denied"}));}
            }
        }
        }
        if self.tab==0{
        ui.heading(tr("blackchpok_model_local"));
        ui.label(tr("blackchpok_model_local_notice"));
        let busy=self.worker.is_some()||self.bundle_worker.is_some()||self.pair_worker.is_some()||self.catalog_worker.is_some();
        egui::CollapsingHeader::new(tr("blackchpok_model_catalog_title")).default_open(true).show(ui,|ui|{
            ui.weak(tr("blackchpok_model_catalog_notice"));
            if !self.standard_catalog_roots.is_empty(){
                ui.label(tr("blackchpok_model_standard_catalogs"));
                if ui.add_enabled(!busy,egui::Button::new(tr("blackchpok_model_catalog_all"))).clicked(){
                    self.blackchpok_begin_standard_scan(ui.ctx());
                }
                let busy=busy||self.catalog_worker.is_some();
                let mut selected=None;
                for root in self.standard_catalog_roots.iter().chain(self.sibling_catalog.iter()){
                    ui.push_id(root,|ui|{
                        if ui.add_enabled(!busy,egui::Button::new(root.display().to_string())).clicked(){selected=Some(root.clone());}
                    });
                }
                if let Some(root)=selected{self.blackchpok_begin_catalog_scan(root,ui.ctx());}
            }
            let busy=busy||self.catalog_worker.is_some();
            if ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.catalog_root).char_limit(4096)
                .hint_text(tr("blackchpok_model_catalog_root")).desired_width(f32::INFINITY)).changed(){self.catalog_result=None;self.catalog_cancelled=false;}
            if ui.add_enabled(!busy&&Path::new(&self.catalog_root).is_absolute(),
                egui::Button::new(tr("blackchpok_model_catalog_scan"))).clicked(){
                self.blackchpok_begin_catalog_scan(PathBuf::from(&self.catalog_root),ui.ctx());
            }
            if self.catalog_worker.is_some(){ui.label(tr("blackchpok_model_inspecting"));}
            if self.catalog_cancelled{ui.label(tr("blackchpok_model_cancelled"));}
            let mut selected=None;
            match &self.catalog_result{
                Some(Ok(listing))=>{
                    ui.label(format!("{}: {}",tr("blackchpok_model_catalog_count"),listing.paths.len()));
                    for root in &listing.unavailable{
                        ui.label(tr("blackchpok_model_catalog_denied"));
                        ui.weak(root.display().to_string());
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.catalog_query).char_limit(256)
                        .hint_text(tr("blackchpok_model_catalog_filter")));
                    let matches=listing.paths.iter().filter(|path|blackchpok_catalog_matches(path,&self.catalog_query));
                    let count=matches.clone().count();
                    ui.weak(format!("{}: {count} / {}",tr("blackchpok_wb_results"),listing.paths.len()));
                    if count==0{ui.weak(tr("blackchpok_model_catalog_no_match"));}
                    egui::ScrollArea::both().id_salt("blackchpok_model_catalog").max_height(250.).show(ui,|ui|{
                        egui::Grid::new("blackchpok_model_catalog_table").striped(true).spacing([12.,6.]).show(ui,|ui|{
                            ui.strong(tr("blackchpok_model_catalog_file"));
                            ui.strong(tr("blackchpok_model_catalog_size"));
                            ui.strong(tr("blackchpok_model_catalog_state"));
                            ui.end_row();
                            for path in matches{
                                if let Some(name)=path.file_name().and_then(|n|n.to_str()){
                                    let chosen=path.to_str()==Some(self.path.as_str());
                                    if ui.add_enabled(!busy,egui::Button::new(name).selected(chosen))
                                        .on_hover_text(path.display().to_string()).clicked(){
                                        selected=path.to_str().map(str::to_owned);
                                    }
                                    if let Some(bytes)=listing.sizes.get(path){
                                        ui.label(format!("{:.2} GiB",*bytes as f64/1073741824.));
                                        ui.weak(tr("blackchpok_model_catalog_on_disk"));
                                    }else{
                                        ui.label("—");
                                        ui.weak(tr("blackchpok_model_catalog_unobserved"));
                                    }
                                    ui.end_row();
                                }
                            }
                        });
                    });
                    ui.weak(tr("blackchpok_model_catalog_fit_unknown"));
                }
                Some(Err(_))=>{ui.label(tr("blackchpok_model_catalog_denied"));}
                None=>{}
            }
            if let Some(path)=selected{self.blackchpok_select_catalog_path(path);}
        });
        let busy=busy||self.catalog_worker.is_some();
        if ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.path)
            .hint_text(tr("blackchpok_model_path")).char_limit(4096)).changed(){
            self.model_pin.clear();self.result=None;self.profile=None;self.pair_result=None;self.profile_context=0;
        }
        if ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.model_pin).char_limit(64)
            .hint_text(tr("blackchpok_model_optional_pin")).desired_width(f32::INFINITY)).changed(){self.result=None;self.profile=None;self.pair_result=None;}
        let path=PathBuf::from(&self.path);
        let pin_ok=self.model_pin.is_empty()||crate::blackchpok_os_sha256::blackchpok_parse_sha256(&self.model_pin).is_some();
        if ui.add_enabled(!busy&&pin_ok&&blackchpok_model_path(&path),
            egui::Button::new(tr("blackchpok_model_inspect"))).clicked(){
            self.result=None;self.profile=None;self.pair_result=None;
            let pin=self.model_pin.clone();
            let (send,receive)=mpsc::sync_channel(1);
            let ctx=ui.ctx().clone();
            let stop=self.blackchpok_inspection_flag();
            match std::thread::Builder::new().name("blackchpok_model_inspection".into()).spawn(move||{
                let result=(||->io::Result<BlackChpokModelInspection>{
                    crate::blackchpok_os_sha256::blackchpok_hash_stop(&stop)?;
                    let (layout,pinned)=if pin.is_empty(){(blackchpok_inspect_layout(&path)?,false)}else{
                        let mut selected=crate::blackchpok_runtime_bundle::blackchpok_verify_model_cancellable(&path,&pin,&stop)?;
                        (selected.blackchpok_inspect_layout()?,true)
                    };
                    // Capture exactly one observation per explicit inspection.
                    // Do not poll the OS or modify preferences during repaint.
                    crate::blackchpok_os_sha256::blackchpok_hash_stop(&stop)?;
                    Ok((layout,pinned,BlackChpokHostMemory::blackchpok_detect(),BlackChpokHostCpu::blackchpok_detect()))
                })();
                let _=send.send(result);
                ctx.request_repaint();
            }){
                Ok(_)=>self.worker=Some(receive),
                Err(e)=>{self.result=Some(Err(e));self.inspection_stop=None;},
            }
        }
        }
        if self.tab==2{
        ui.heading(tr("blackchpok_model_pair_title"));
        ui.label(tr("blackchpok_model_pair_notice"));
        let pair_busy=self.worker.is_some()||self.bundle_worker.is_some()||self.pair_worker.is_some()||self.catalog_worker.is_some();
        if ui.add_enabled(!pair_busy&&blackchpok_model_path(Path::new(&self.path))&&Path::new(&self.bundle_path).is_absolute()
            &&crate::blackchpok_os_sha256::blackchpok_parse_sha256(&self.model_pin).is_some()
            &&crate::blackchpok_os_sha256::blackchpok_parse_sha256(&self.bundle_pin).is_some(),
            egui::Button::new(tr("blackchpok_model_pair_check"))).clicked(){
            let root=PathBuf::from(&self.bundle_path);
            let path=PathBuf::from(&self.path);
            let bundle_pin=self.bundle_pin.clone();let model_pin=self.model_pin.clone();
            let (send,receive)=mpsc::sync_channel(1);let ctx=ui.ctx().clone();
            self.pair_result=None;
            let stop=self.blackchpok_inspection_flag();
            match std::thread::Builder::new().name("blackchpok_v5_pair_review".into()).spawn(move||{
                let result=crate::blackchpok_runtime_bundle::blackchpok_review_v5_pair_cancellable(&root,&bundle_pin,&path,&model_pin,&stop);
                let _=send.send(result);ctx.request_repaint();
            }){
                Ok(_)=>self.pair_worker=Some(receive),
                Err(e)=>{self.pair_result=Some(Err(e));self.inspection_stop=None;},
            }
        }
        if self.pair_worker.is_some(){ui.label(tr("blackchpok_model_inspecting"));}
        if let Some(result)=&self.pair_result{
            match result{
                Ok(review)=>{
                    ui.label(format!("{}: {} · CPU/F16 · {}",tr("blackchpok_model_pair_match"),review.bundle_files,review.budget.context));
                    ui.label(format!("{}: {:.2} MiB",tr("blackchpok_model_pair_generation"),review.budget.generation_bytes as f64/1048576.));
                    ui.label(format!("{}: {:.2} MiB",tr("blackchpok_model_pair_embedding"),review.budget.embedding_bytes as f64/1048576.));
                    Self::blackchpok_show_review_observation(ui,language,*review);
                    ui.label(tr("blackchpok_model_pair_blocked"));
                }
                Err(e)=>{ui.label(tr(if e.kind()==io::ErrorKind::Interrupted{"blackchpok_model_cancelled"}else{"blackchpok_model_pair_rejected"}));}
            }
        }
        }
        if let Some(stop)=&self.inspection_stop{
            let stopping=stop.load(Ordering::Acquire);
            if ui.add_enabled(!stopping,egui::Button::new(tr("blackchpok_model_cancel_inspection"))).clicked(){
                self.blackchpok_stop_inspection();
            }
            if stopping{ui.label(tr("blackchpok_model_cancelling"));}
        }
        if busy{ui.label(tr("blackchpok_model_inspecting"));}
        if self.tab!=0{return;}
        if let Some(result)=&self.result{
            match result{
                Err(e)=>{ui.label(tr(if e.kind()==io::ErrorKind::Interrupted{"blackchpok_model_cancelled"}else{"blackchpok_model_invalid"}));}
                Ok((layout,pinned,memory,cpu))=>{
                    if *pinned{ui.label(tr("blackchpok_model_pin_match"));}
                    let meta=&layout.metadata;
                    ui.label(format!("{} {}",tr("blackchpok_model_architecture"),meta.architecture));
                    ui.label(format!("{} {}",tr("blackchpok_model_tensors"),meta.tensor_count));
                    ui.label(format!("{} {:.2} MiB",tr("blackchpok_model_weights"),
                        layout.tensor_data_bytes as f64/1048576.));
                    if let Some(context)=meta.context_length{
                        ui.label(format!("{} {}",tr("blackchpok_model_context"),context));
                        let tokens=context.min(2048);
                        if let Some(estimate)=meta.blackchpok_uniform_kv_shape(1).and_then(|shape|
                            blackchpok_estimate_kv(shape,BlackChpokKvFormat::F16,BlackChpokKvFormat::F16,tokens,0)){
                            ui.label(format!("{} ({tokens}): {:.2} MiB",tr("blackchpok_model_kv"),
                                estimate.payload_bytes as f64/1048576.));
                        }
                    }
                    if meta.split_count.is_some_and(|n|n>1){ui.label(tr("blackchpok_model_split"));}
                    ui.label(tr("blackchpok_model_unknown"));
                    // Historical native memory observation and existing exact
                    // CPU/F16 budget: estimate only, not runtime admission.
                    let mib=|bytes:Option<u64>|bytes.map_or_else(||"?".into(),|n|format!("{:.0}",n as f64/1048576.));
                    ui.label(format!("{}: {} / {} MiB",tr("blackchpok_model_ram_observed"),
                        mib(memory.available_bytes),mib(memory.total_bytes)));
                    ui.label(format!("{}: {} MiB",tr("blackchpok_model_ram_reserve"),mib(memory.blackchpok_model_ram_reserve())));
                    ui.label(format!("{}: {} MiB",tr("blackchpok_model_ram_budget"),mib(memory.blackchpok_model_ram_budget())));
                    if let Ok(budget)=crate::blackchpok_native_profile::blackchpok_v5_cpu_budget(
                        layout,crate::blackchpok_native_profile::BLACKCHPOK_V5_REVIEW_CONTEXT){
                        ui.label(format!("{}: {} MiB",tr("blackchpok_model_ram_required"),mib(Some(budget.generation_bytes))));
                        ui.label(tr(match memory.blackchpok_model_ram_budget(){
                            Some(n) if budget.blackchpok_fits(n,false)=>"blackchpok_model_ram_estimate_fits",
                            Some(_)=>"blackchpok_model_ram_estimate_insufficient",
                            None=>"blackchpok_model_ram_estimate_unknown",
                        }));
                    }
                    // Keep the review-only geometry candidate unchanged;
                    // no automatic model load or GPU placement.
                    if let Ok(profile)=crate::blackchpok_native_profile::BlackChpokNativeOptions::blackchpok_for_model(
                        |name|match name{"BLACKCHPOK_NATIVE_GPU_LAYERS"=>Some("0".into()),
                            "BLACKCHPOK_NATIVE_CACHE_K"|"BLACKCHPOK_NATIVE_CACHE_V"=>Some("f16".into()),
                            "BLACKCHPOK_NATIVE_FLASH"=>Some("off".into()),_=>None},
                        meta,layout.tensor_data_bytes,layout.expert_tensor_bytes,None,None,0){
                        ui.label(format!("{}: {} · CPU/F16",tr("blackchpok_model_native_candidate"),profile.context));
                    }
                    use crate::blackchpok_runtime_profile::*;
                    ui.label(format!("{}: {} · {}{}{}",tr("blackchpok_model_cpu_threads"),cpu.threads.map_or("?".into(),|n|n.to_string()),
                        if cpu.avx2{"AVX2 "}else{""},if cpu.avx512f{"AVX512F "}else{""},if cpu.neon{"NEON"}else{""}));
                    ui.separator();
                    ui.label(tr("blackchpok_model_profile_notice"));
                    let ceiling=meta.context_length.unwrap_or(0).min(131072);
                    if self.profile_context==0{self.profile_context=ceiling.min(2048);}
                    let mut changed=false;
                    ui.horizontal_wrapped(|ui|{
                        ui.label(tr("blackchpok_model_profile_context"));
                        changed|=ui.add(egui::DragValue::new(&mut self.profile_context).range(1..=ceiling.max(1))).changed();
                        ui.label(tr("blackchpok_model_profile_budget"));
                        changed|=ui.add(egui::DragValue::new(&mut self.profile_budget_mib).range(0..=1048576)).changed();
                    });
                    changed|=ui.add(egui::TextEdit::multiline(&mut self.profile_help).char_limit(32768).desired_rows(3)
                        .hint_text(tr("blackchpok_model_profile_help")).desired_width(f32::INFINITY)).changed();
                    if changed{self.profile=None;}
                    if ui.add_enabled(!busy&&ceiling>0&&self.profile_budget_mib>0&&!self.profile_help.is_empty(),
                        egui::Button::new(tr("blackchpok_model_profile_check"))).clicked(){
                        let req=BlackChpokProfileRequest{context:self.profile_context,kv_budget_bytes:u64::from(self.profile_budget_mib)*1048576,
                            cache:BlackChpokCacheChoice::F16,loading:BlackChpokLoading::Default,placement:BlackChpokPlacement::Cpu,
                            flash_attention:false,ngram:false,cpu_moe:false};
                        self.profile=Some(BlackChpokHelpCaps::blackchpok_parse(&self.profile_help).and_then(|help|blackchpok_candidate(layout,req,&help)));
                    }
                    if let Some(profile)=&self.profile{
                        match profile{
                            Ok(candidate)=>{
                                ui.label(tr("blackchpok_model_profile_candidate"));
                                ui.monospace(candidate.args.join(" "));
                            }
                            Err(_)=>{ui.label(tr("blackchpok_model_profile_rejected"));}
                        }
                    }
                }
            }
        }
    }
}

impl Drop for BlackChpokModelHub{
    fn drop(&mut self){
        // Cancel expensive hashing when the IDE is closing. Do not
        // block the GUI waiting for an operating-system file read.
        self.blackchpok_stop_inspection();
    }
}

#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_model_catalog_scoped_and_selection_invalidates_pin(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_catalog_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokCatalogTemp(PathBuf);
        impl Drop for BlackChpokCatalogTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let temp=BlackChpokCatalogTemp(root);
        for name in ["b.gguf","a.GGUF","mmproj-model.gguf","notes.txt"]{
            std::fs::write(temp.0.join(name),b"not inspected").unwrap();
        }
        std::fs::create_dir(temp.0.join("folder.gguf")).unwrap();
        #[cfg(unix)] std::os::unix::fs::symlink(temp.0.join("a.GGUF"),temp.0.join("link.gguf")).unwrap();
        let files=blackchpok_model_catalog(&temp.0).unwrap();
        assert_eq!(files.iter().map(|p|p.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(),["a.GGUF","b.gguf"]);
        assert!(blackchpok_model_catalog(Path::new("relative")).is_err());
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&temp.0).unwrap();
        assert_eq!(tools.blackchpok_observed_file_size("a.GGUF").unwrap(),b"not inspected".len() as u64);
        assert!(tools.blackchpok_observed_file_size("../escape.gguf").is_err());
        assert!(tools.blackchpok_observed_file_size("folder.gguf").is_err());
        #[cfg(unix)] assert!(tools.blackchpok_observed_file_size("link.gguf").is_err());
        let mut hub=BlackChpokModelHub::default();
        hub.path=files[0].to_str().unwrap().into();hub.model_pin="a".repeat(64);hub.profile_context=8192;
        hub.blackchpok_select_catalog_path(files[0].to_str().unwrap().into());
        assert_eq!(hub.model_pin.len(),64);
        hub.blackchpok_select_catalog_path(files[1].to_str().unwrap().into());
        assert!(hub.model_pin.is_empty());assert_eq!(hub.profile_context,0);
    }
    #[test]
    fn blackchpok_standard_catalog_scan_reuses_local_layout_without_provisioning(){
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_standard_catalog_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let config=root.0.join("config");let executable=root.0.join("blackchpok.exe");
        let mut hub=BlackChpokModelHub::default();
        hub.blackchpok_set_standard_catalogs(Some(&config),Some(&executable));
        assert_eq!(hub.standard_catalog_roots,[root.0.join("userdata/models"),config.join("models")]);
        assert!(std::fs::read_dir(&root.0).unwrap().next().is_none());
        assert_eq!(hub.sibling_catalog,Some(root.0.join("models")));
        let portable=hub.standard_catalog_roots[0].clone();
        let ctx=egui::Context::default();
        assert!(hub.blackchpok_begin_catalog_scan(portable.clone(),&ctx));
        assert!(!hub.blackchpok_begin_catalog_scan(config.join("models"),&ctx));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        while hub.blackchpok_shutdown_busy(){
            hub.blackchpok_tick();
            assert!(std::time::Instant::now()<deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(hub.catalog_result.as_ref().unwrap().is_err());
        assert!(!portable.exists());
        std::fs::create_dir_all(&portable).unwrap();
        std::fs::write(portable.join("existing.gguf"),b"catalog only").unwrap();
        assert!(hub.blackchpok_begin_catalog_scan(portable.clone(),&ctx));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        while hub.blackchpok_shutdown_busy(){
            hub.blackchpok_tick();
            assert!(std::time::Instant::now()<deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(hub.catalog_result.as_ref().unwrap().as_ref().unwrap().paths,vec![portable.join("existing.gguf")]);
        let other=config.join("models");
        assert!(hub.blackchpok_begin_standard_scan(&ctx));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        while hub.blackchpok_shutdown_busy(){
            hub.blackchpok_tick();assert!(std::time::Instant::now()<deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let listing=hub.catalog_result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(listing.paths,vec![portable.join("existing.gguf")]);
        assert_eq!(listing.unavailable,vec![other.clone()]);
        assert!(!other.exists());
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("existing.gguf"),b"distinct model").unwrap();
        let stop=AtomicBool::new(false);
        let listing=blackchpok_scan_catalogs(&[portable.clone(),other.clone()],&stop).unwrap();
        assert_eq!(listing.paths.len(),2);assert!(listing.unavailable.is_empty());
        assert_eq!(listing.sizes.get(&portable.join("existing.gguf")),Some(&(b"catalog only".len() as u64)));
        assert_eq!(listing.sizes.get(&other.join("existing.gguf")),Some(&(b"distinct model".len() as u64)));
        assert!(listing.paths.contains(&other.join("existing.gguf")));
        assert!(blackchpok_catalog_matches(&other.join("existing.gguf"),"CONFIG EXISTING"));
        assert!(!blackchpok_catalog_matches(&other.join("existing.gguf"),"missing"));
        assert_eq!(blackchpok_scan_catalogs(&[portable.clone(),portable.clone()],&stop).unwrap().paths.len(),1);
        stop.store(true,Ordering::Release);
        assert!(blackchpok_scan_catalogs(&[portable,other],&stop).is_err());
        assert!(hub.model_pin.is_empty()&&hub.path.is_empty());
        assert!(blackchpok_standard_catalog_roots(Some(Path::new("relative")),None).is_empty());
    }
    #[test]
    fn blackchpok_model_selection_never_confuses_projector_with_model(){
        let root=std::env::temp_dir().canonicalize().unwrap();
        for name in ["mmproj-Qwen-F16.gguf","Ministral-BF16-mmproj.gguf","model-projector.gguf","model-vision_proj.gguf"]{
            assert!(!blackchpok_model_path(&root.join(name)));
        }
        assert!(blackchpok_model_path(&root.join("Qwen2.5-Q4_K_M.GGUF")));
        assert!(!blackchpok_model_path(Path::new("relative.gguf")));
        assert!(!blackchpok_model_path(&root.join("model.exe")));
    }
}

#[test]
fn blackchpok_cancelled_inspection_discards_late_success(){
    let mut hub=BlackChpokModelHub::default();
    let stop=hub.blackchpok_inspection_flag();
    let (tx,rx)=mpsc::sync_channel(1);
    hub.bundle_worker=Some(rx);
    assert_eq!(hub.blackchpok_activity_key(),Some("blackchpok_model_bundle_busy"));
    tx.send(Ok(2)).unwrap();
    hub.blackchpok_stop_inspection();
    assert!(stop.load(Ordering::Acquire));
    assert_eq!(hub.blackchpok_activity_key(),Some("blackchpok_model_cancelling"));
    hub.blackchpok_tick();
    assert_eq!(hub.blackchpok_activity_key(),None);
    assert!(hub.inspection_stop.is_none());
    assert!(hub.bundle_worker.is_none());
    assert_eq!(hub.bundle_result.as_ref().unwrap().as_ref().unwrap_err().kind(),io::ErrorKind::Interrupted);
}

#[test]
fn blackchpok_cancelled_catalog_discards_late_listing(){
    let mut hub=BlackChpokModelHub::default();
    let (tx,rx)=mpsc::sync_channel(1);
    hub.catalog_worker=Some(rx);
    let stop=hub.blackchpok_inspection_flag();
    tx.send(Ok(BlackChpokCatalogListing{paths:vec![PathBuf::from("stale.gguf")],sizes:Default::default(),unavailable:Vec::new()})).unwrap();
    hub.blackchpok_stop_inspection();
    assert!(stop.load(Ordering::Acquire));
    hub.blackchpok_tick();
    assert!(hub.catalog_cancelled&&hub.catalog_result.is_none());
    assert!(hub.catalog_worker.is_none()&&hub.inspection_stop.is_none());
    assert_eq!(hub.blackchpok_activity_key(),None);
}
#[test]
fn blackchpok_model_hub_drop_cancels_inspection(){
    let mut hub=BlackChpokModelHub::default();
    let stop=hub.blackchpok_inspection_flag();
    assert!(!stop.load(Ordering::Acquire));
    drop(hub);
    assert!(stop.load(Ordering::Acquire));
}

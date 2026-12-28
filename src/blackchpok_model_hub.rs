//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-MODEL-HUB; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: explicit local GGUF inspection in the existing IDE agent panel.
//! INVARIANT: a single bounded inspection worker, no automatic model load/download.
//! BOUNDARY: user-selected local file, unknown runtime fit; no agent or remote file authority.
//! HANDOFF: docs/blackchpok_handoff.md

use crate::{blackchpok_context::{blackchpok_estimate_kv,BlackChpokKvFormat},
    blackchpok_gguf::{blackchpok_inspect_layout,BlackChpokTensorLayout},
    blackchpok_language::BlackChpokLanguage};
use eframe::egui;
use std::{io,path::{Path,PathBuf},sync::mpsc::{self,Receiver}};

#[derive(Default)]
pub(crate) struct BlackChpokModelHub{
    path:String,
    worker:Option<Receiver<io::Result<BlackChpokTensorLayout>>>,
    result:Option<io::Result<BlackChpokTensorLayout>>,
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
impl BlackChpokModelHub{
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        let tr=|key:&str|language.blackchpok_text(key);
        if let Some(worker)=&self.worker{
            match worker.try_recv(){
                Ok(result)=>{self.result=Some(result);self.worker=None;}
                Err(mpsc::TryRecvError::Disconnected)=>{
                    self.result=Some(Err(io::ErrorKind::BrokenPipe.into()));self.worker=None;
                }
                Err(mpsc::TryRecvError::Empty)=>{}
            }
        }
        ui.separator();
        ui.heading(tr("blackchpok_model_local"));
        ui.label(tr("blackchpok_model_local_notice"));
        let busy=self.worker.is_some();
        if ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.path)
            .hint_text(tr("blackchpok_model_path")).char_limit(4096)).changed(){self.result=None;}
        let path=PathBuf::from(&self.path);
        if ui.add_enabled(!busy&&blackchpok_model_path(&path),
            egui::Button::new(tr("blackchpok_model_inspect"))).clicked(){
            self.result=None;
            let (send,receive)=mpsc::sync_channel(1);
            let ctx=ui.ctx().clone();
            match std::thread::Builder::new().name("blackchpok_model_inspection".into()).spawn(move||{
                let result=blackchpok_inspect_layout(&path);
                let _=send.send(result);
                ctx.request_repaint();
            }){
                Ok(_)=>self.worker=Some(receive),
                Err(e)=>self.result=Some(Err(e)),
            }
        }
        if busy{ui.label(tr("blackchpok_model_inspecting"));}
        if let Some(result)=&self.result{
            match result{
                Err(_)=>{ui.label(tr("blackchpok_model_invalid"));}
                Ok(layout)=>{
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
                }
            }
        }
    }
}

#[cfg(test)]
mod blackchpok_tests{
    use super::*;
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

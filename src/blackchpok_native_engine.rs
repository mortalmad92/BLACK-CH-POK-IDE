//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-ENGINE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Exact token preparation, prefix reuse, cancellation and bounded native decode orchestration.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_embedded_runtime.rs.
#![forbid(unsafe_code)]
use crate::blackchpok_agent::BlackChpokModelError;
use std::sync::atomic::{AtomicBool,Ordering};
type BlackChpokResult<T>=Result<T,BlackChpokModelError>;
const BLACKCHPOK_MAX_OUTPUT_BYTES:usize=1024*1024;
const BLACKCHPOK_MAX_PROMPT_BYTES:usize=4*1024*1024;
/// Exclusive trusted native session. Implementation must come from an
/// independently approved exact adapter/runtime bundle. No loader here.
pub(crate) trait BlackChpokNativeSession{
    fn blackchpok_window(&self)->u32;
    /// Exact host-admitted model/session configuration identity; zero is invalid.
    fn blackchpok_cache_scope(&self)->[u8;48];
    fn blackchpok_tokenize(&mut self,system:&str,user:&str,stop:&AtomicBool)->BlackChpokResult<Vec<u32>>;
    fn blackchpok_position(&self)->BlackChpokResult<usize>;
    fn blackchpok_clear(&mut self)->BlackChpokResult<()>;
    fn blackchpok_trim(&mut self,keep:usize)->BlackChpokResult<()>;
    fn blackchpok_decode(&mut self,ids:&[u32],position:usize,last:bool,stop:&AtomicBool)->BlackChpokResult<()>;
    fn blackchpok_begin_sampling(&mut self)->BlackChpokResult<()>;
    fn blackchpok_sample(&mut self)->BlackChpokResult<Option<u32>>;
    fn blackchpok_piece(&mut self,token:u32)->BlackChpokResult<Vec<u8>>;
    fn blackchpok_end_sampling(&mut self);
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokCompletion{pub text:String,pub prompt_tokens:u32,pub generated_tokens:u32,pub cached_tokens:u32}
pub(crate) struct BlackChpokNativeEngine<S:BlackChpokNativeSession>{
    session:S,window:u32,scope:[u8;48],cached:Vec<u32>,
}
fn blackchpok_check(stop:&AtomicBool)->BlackChpokResult<()>{
    if stop.load(Ordering::Acquire){Err(BlackChpokModelError::Cancelled)}else{Ok(())}
}
impl<S:BlackChpokNativeSession> BlackChpokNativeEngine<S>{
    pub(crate) fn blackchpok_new(session:S)->BlackChpokResult<Self>{
        let window=session.blackchpok_window();
        let scope=session.blackchpok_cache_scope();
        if !(512..=131072).contains(&window)||scope==[0;48]{return Err(BlackChpokModelError::Unavailable);}
        Ok(Self{session,window,scope,cached:Vec::new()})
    }
    pub(crate) fn blackchpok_window(&self)->u32{self.window}
    pub(crate) fn blackchpok_prepare(&mut self,system:&str,user:&str,stop:&AtomicBool)->BlackChpokResult<Vec<u32>>{
        blackchpok_check(stop)?;
        if system.len().saturating_add(user.len())>BLACKCHPOK_MAX_PROMPT_BYTES||system.contains('\0')||user.contains('\0'){
            return Err(BlackChpokModelError::ContextUnavailable);
        }
        if self.session.blackchpok_window()!=self.window||self.session.blackchpok_cache_scope()!=self.scope{return Err(BlackChpokModelError::Unavailable);}
        let result=self.session.blackchpok_tokenize(system,user,stop);
        if self.session.blackchpok_window()!=self.window||self.session.blackchpok_cache_scope()!=self.scope{
            self.cached.clear();blackchpok_check(stop)?;return Err(BlackChpokModelError::Unavailable);
        }
        blackchpok_check(stop)?;
        let ids=result?;
        if ids.is_empty()||ids.len()>self.window as usize{return Err(BlackChpokModelError::ContextUnavailable);}
        Ok(ids)
    }
    pub(crate) fn blackchpok_generate(&mut self,ids:&[u32],max:u32,stop:&AtomicBool)->BlackChpokResult<BlackChpokCompletion>{
        // No reuse of stale cache after any failed or interrupted decode.
        let cached=std::mem::take(&mut self.cached);
        blackchpok_check(stop)?;
        let used=u32::try_from(ids.len()).map_err(|_|BlackChpokModelError::ContextUnavailable)?;
        if used==0||max==0||used.checked_add(max).is_none_or(|n|n>self.window){
            return Err(BlackChpokModelError::ContextUnavailable);
        }
        if self.session.blackchpok_window()!=self.window||self.session.blackchpok_cache_scope()!=self.scope{return Err(BlackChpokModelError::Unavailable);}
        // Cache belongs to the exclusively owned session; always regenerate
        // last prompt logits. This is the historical exact prefix algorithm.
        let mut prefix=crate::blackchpok_context::blackchpok_common_prefix(self.scope,self.session.blackchpok_cache_scope(),&cached,ids);
        if prefix==0||self.session.blackchpok_position()?!=cached.len()
            ||self.session.blackchpok_trim(prefix).is_err()||self.session.blackchpok_position()?!=prefix{
            self.session.blackchpok_clear()?;prefix=0;
            if self.session.blackchpok_position()?!=0{return Err(BlackChpokModelError::Unavailable);}
        }
        for (i,chunk) in ids[prefix..].chunks(512).enumerate(){
            let pos=prefix+i*512;
            blackchpok_check(stop)?;
            self.session.blackchpok_decode(chunk,pos,pos+chunk.len()==ids.len(),stop)?;
            if self.session.blackchpok_position()?!=pos+chunk.len(){return Err(BlackChpokModelError::Unavailable);}
        }
        self.session.blackchpok_begin_sampling()?;
        let result=(||{
            let mut committed=ids.to_vec();let mut bytes=Vec::new();
            for generated in 0..max{
                blackchpok_check(stop)?;
                let Some(token)=self.session.blackchpok_sample()? else{
                    let text=String::from_utf8(bytes).map_err(|_|BlackChpokModelError::InvalidResponse)?;
                    if generated==0||text.trim().is_empty()||text.contains('\0'){return Err(BlackChpokModelError::InvalidResponse);}
                    blackchpok_check(stop)?;
                    return Ok((BlackChpokCompletion{text,prompt_tokens:used,generated_tokens:generated,cached_tokens:prefix as u32},committed));
                };
                let piece=self.session.blackchpok_piece(token)?;
                if piece.len()>65536||bytes.len().saturating_add(piece.len())>BLACKCHPOK_MAX_OUTPUT_BYTES{return Err(BlackChpokModelError::InvalidResponse);}
                bytes.extend_from_slice(&piece);
                if generated+1<max{
                    let pos=committed.len();
                    self.session.blackchpok_decode(&[token],pos,true,stop)?;
                    if self.session.blackchpok_position()?!=pos+1{return Err(BlackChpokModelError::Unavailable);}
                    committed.push(token);
                }
            }
            // Budget exhaustion is never a complete action.
            Err(BlackChpokModelError::InvalidResponse)
        })();
        self.session.blackchpok_end_sampling();
        let (reply,committed)=result?;
        // Cleanup is also a native call. Do not publish a completion or
        // cache identity if cancellation or session drift occurred there.
        blackchpok_check(stop)?;
        if self.session.blackchpok_window()!=self.window||self.session.blackchpok_cache_scope()!=self.scope
            ||self.session.blackchpok_position()?!=committed.len(){return Err(BlackChpokModelError::Unavailable);}
        blackchpok_check(stop)?;
        self.cached=committed;Ok(reply)
    }
}

impl<S:BlackChpokNativeSession+crate::blackchpok_rag::BlackChpokLocalEmbedder> BlackChpokNativeEngine<S>{
    pub(crate) fn blackchpok_embedding_identity(&self)->&str{self.session.blackchpok_identity()}
    pub(crate) fn blackchpok_embed(&mut self,text:&str)->Result<Vec<f64>,crate::blackchpok_rag::BlackChpokRagError>{
        use crate::blackchpok_rag::BlackChpokRagError;
        if self.session.blackchpok_window()!=self.window||self.session.blackchpok_cache_scope()!=self.scope{
            self.cached.clear();return Err(BlackChpokRagError::ModelMismatch);
        }
        let before=self.session.blackchpok_position().map_err(|_|{self.cached.clear();BlackChpokRagError::Embedding})?;
        let result=self.session.blackchpok_embed(text);
        if result.is_err(){self.cached.clear();}
        if self.session.blackchpok_position().ok()!=Some(before)||self.session.blackchpok_window()!=self.window||self.session.blackchpok_cache_scope()!=self.scope{
            self.cached.clear();return Err(BlackChpokRagError::Embedding);
        }
        result
    }
}

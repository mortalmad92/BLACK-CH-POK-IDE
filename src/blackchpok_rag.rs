//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RAG; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Local scoped semantic retrieval with exact current-source validation.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_rag.rs.
//! Native scoped, in-memory semantic retrieval candidate. No Python,
//! SQLite, cloud export, background crawl or persistence. Embeddings come
//! from a trusted local adapter; its identity must include weights,
//! tokenizer, pooling and normalization configuration. BlackChpokSource text is
//! untrusted data and cannot authorize tool calls.
#![forbid(unsafe_code)]
use crate::{blackchpok_verification::{BlackChpokWorkspaceTools,BlackChpokRequest,BlackChpokObservation,BlackChpokToolCode},
    blackchpok_queue::{BlackChpokNativeQueue,BlackChpokTicket},blackchpok_vector_rank::{blackchpok_cosine_scores,BLACKCHPOK_MAX_DIM,BLACKCHPOK_MAX_ROWS}};
use std::collections::BTreeMap;

const BLACKCHPOK_CHUNK_BYTES: usize = 4096;
const BLACKCHPOK_MAX_INDEX_BYTES: usize = 64 * 1024 * 1024;
const BLACKCHPOK_MAX_QUERY_BYTES: usize = 64 * 1024;
const BLACKCHPOK_MAX_HITS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokRagError { Scope, ModelMismatch, InvalidInput, Embedding, Capacity, Tool(BlackChpokToolCode) }

/// Trusted local adapter only. No external provider is invoked by BlackChpokRagIndex.
pub trait BlackChpokLocalEmbedder {
    fn blackchpok_identity(&self) -> &str;
    fn blackchpok_embed(&mut self, text: &str) -> Result<Vec<f64>, BlackChpokRagError>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokHit {
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// Quantized presentation score in millionths; ranking uses raw f64.
    pub score_millionths: i64,
}
struct BlackChpokChunk { start: usize, end: usize, vector: Vec<f64> }
struct BlackChpokSource { bytes: String, chunks: Vec<BlackChpokChunk> }
impl BlackChpokSource {
    fn blackchpok_cost(&self) -> Option<usize> {
        self.chunks.iter().try_fold(self.bytes.len(), |acc,c|
            acc.checked_add(c.vector.len().checked_mul(8)?.checked_add(64)?))
    }
}
pub struct BlackChpokRagIndex {
    chat: String,
    workspace: String,
    model: String,
    dimension: Option<usize>,
    sources: BTreeMap<String, BlackChpokSource>,
    bytes: usize,
}
impl BlackChpokRagIndex {
    /// Scope is a trusted host selection, never a model-granted identity.
    pub fn blackchpok_new(chat: &str, workspace: &str, model: &str) -> Result<Self, BlackChpokRagError> {
        if chat.trim().is_empty() || workspace.trim().is_empty() || model.trim().is_empty()
            || chat.len()>256 || workspace.len()>32768 || model.len()>1024 {
            return Err(BlackChpokRagError::InvalidInput);
        }
        Ok(Self { chat:chat.into(), workspace:workspace.into(), model:model.into(),
            dimension:None, sources:BTreeMap::new(), bytes:0 })
    }
    pub fn blackchpok_source_count(&self) -> usize { self.sources.len() }
    fn blackchpok_scope(&self, tools:&BlackChpokWorkspaceTools, ticket:&BlackChpokTicket, model:&impl BlackChpokLocalEmbedder)
        -> Result<(),BlackChpokRagError>
    {
        if ticket.chat_id != self.chat || ticket.workspace != self.workspace
            || tools.blackchpok_workspace().to_str() != Some(self.workspace.as_str()) {
            return Err(BlackChpokRagError::Scope);
        }
        if model.blackchpok_identity() != self.model { return Err(BlackChpokRagError::ModelMismatch); }
        Ok(())
    }
    fn blackchpok_read(tools:&BlackChpokWorkspaceTools, queue:&BlackChpokNativeQueue, ticket:&BlackChpokTicket, path:&str)
        -> Result<String,BlackChpokRagError>
    {
        match tools.blackchpok_execute_for_task(queue,ticket,BlackChpokRequest::ReadFile{path}).map_err(BlackChpokRagError::Tool)? {
            BlackChpokObservation::File{bytes} => {
                let text=String::from_utf8(bytes).map_err(|_|BlackChpokRagError::InvalidInput)?;
                if text.contains('\0') { return Err(BlackChpokRagError::InvalidInput); }
                Ok(text)
            }
            _=>Err(BlackChpokRagError::InvalidInput),
        }
    }
    /// Replaces one indexed source only after all embeddings and a second
    /// current-source read succeed. Failed refresh retains prior index;
    /// search independently excludes stale source revisions.
    pub fn blackchpok_index_file(&mut self, tools:&BlackChpokWorkspaceTools, queue:&BlackChpokNativeQueue,
                      ticket:&BlackChpokTicket, path:&str, model:&mut impl BlackChpokLocalEmbedder)
        -> Result<(),BlackChpokRagError>
    {
        self.blackchpok_index_file_bounded(tools,queue,ticket,path,model,BLACKCHPOK_MAX_INDEX_BYTES)
    }
    pub(crate) fn blackchpok_index_file_bounded(&mut self,tools:&BlackChpokWorkspaceTools,queue:&BlackChpokNativeQueue,
        ticket:&BlackChpokTicket,path:&str,model:&mut impl BlackChpokLocalEmbedder,limit:usize)->Result<(),BlackChpokRagError>{
        self.blackchpok_scope(tools,ticket,model)?;
        let bytes=Self::blackchpok_read(tools,queue,ticket,path)?;
        if bytes.trim().is_empty() { return Err(BlackChpokRagError::InvalidInput); }
        if bytes.len()>limit{return Err(BlackChpokRagError::Capacity);}
        if !self.sources.contains_key(path)&&self.sources.len()>=4096{return Err(BlackChpokRagError::Capacity);}
        let previous=self.sources.get(path).map(|s|s.blackchpok_cost().and_then(|n|n.checked_add(path.len()))).unwrap_or(Some(0))
            .ok_or(BlackChpokRagError::Capacity)?;
        let base=self.bytes.checked_sub(previous).ok_or(BlackChpokRagError::Capacity)?;
        let mut cost=base.checked_add(bytes.len()).and_then(|n|n.checked_add(path.len())).ok_or(BlackChpokRagError::Capacity)?;
        if cost>BLACKCHPOK_MAX_INDEX_BYTES { return Err(BlackChpokRagError::Capacity); }
        let mut chunks=Vec::new();
        let mut start=0;
        let mut dim=self.dimension;
        while start<bytes.len() {
            let mut end=(start+BLACKCHPOK_CHUNK_BYTES).min(bytes.len());
            while !bytes.is_char_boundary(end) { end-=1; }
            if end==start { return Err(BlackChpokRagError::InvalidInput); }
            let vector=model.blackchpok_embed(&bytes[start..end])?;
            self.blackchpok_scope(tools,ticket,model)?;
            blackchpok_validate_vector(&vector,dim)?;
            dim=Some(vector.len());
            cost=cost.checked_add(vector.len()*8+64).ok_or(BlackChpokRagError::Capacity)?;
            if cost>BLACKCHPOK_MAX_INDEX_BYTES { return Err(BlackChpokRagError::Capacity); }
            chunks.push(BlackChpokChunk{start,end,vector});
            start=end;
        }
        self.blackchpok_scope(tools,ticket,model)?;
        if Self::blackchpok_read(tools,queue,ticket,path)? != bytes { return Err(BlackChpokRagError::Tool(BlackChpokToolCode::StaleRevision)); }
        self.sources.insert(path.into(),BlackChpokSource{bytes,chunks});
        self.dimension=dim;
        self.bytes=cost;
        Ok(())
    }

    /// Reread each source through Guardian, compare the exact indexed bytes,
    /// then rank current chunks in existing numeric batches. No cross-chat
    /// or cross-model fallback. Recheck winners before returning excerpts.
    pub fn blackchpok_search(&self, tools:&BlackChpokWorkspaceTools, queue:&BlackChpokNativeQueue, ticket:&BlackChpokTicket,
                  query:&str, top_k:usize, model:&mut impl BlackChpokLocalEmbedder)
        -> Result<Vec<BlackChpokHit>,BlackChpokRagError>
    {
        self.blackchpok_scope(tools,ticket,model)?;
        if query.trim().is_empty() || query.len()>BLACKCHPOK_MAX_QUERY_BYTES || !(1..=BLACKCHPOK_MAX_HITS).contains(&top_k) {
            return Err(BlackChpokRagError::InvalidInput);
        }
        queue.blackchpok_authorize_read_scope(ticket,&self.workspace).map_err(|_|BlackChpokRagError::Scope)?;
        if self.sources.is_empty() { return Ok(Vec::new()); }
        let q=model.blackchpok_embed(query)?;
        self.blackchpok_scope(tools,ticket,model)?;
        blackchpok_validate_vector(&q,self.dimension)?;
        let mut ranked=Vec::new();
        for (path,source) in &self.sources {
            queue.blackchpok_authorize_read_scope(ticket,&self.workspace).map_err(|_|BlackChpokRagError::Scope)?;
            if !matches!(Self::blackchpok_read(tools,queue,ticket,path),Ok(ref current) if current==&source.bytes) {
                continue;
            }
            for batch in source.chunks.chunks(BLACKCHPOK_MAX_ROWS) {
                let rows:Vec<&[f64]>=batch.iter().map(|c|c.vector.as_slice()).collect();
                let scores=blackchpok_cosine_scores(&q,&rows).map_err(|_|BlackChpokRagError::Embedding)?;
                for (c,score) in batch.iter().zip(scores) {
                    if let Some(s)=score.filter(|s|s.is_finite() && *s>0.0) {
                        ranked.push((s,path.as_str(),c.start,c.end));
                    }
                }
            }
        }
        ranked.sort_by(|a,b|b.0.total_cmp(&a.0).then_with(||a.1.cmp(b.1)).then_with(||a.2.cmp(&b.2)));
        let mut hits=Vec::new();
        for (score,path,start,end) in ranked {
            if hits.len()==top_k { break; }
            let source=&self.sources[path];
            queue.blackchpok_authorize_read_scope(ticket,&self.workspace).map_err(|_|BlackChpokRagError::Scope)?;
            if !matches!(Self::blackchpok_read(tools,queue,ticket,path),Ok(ref current) if current==&source.bytes) {
                continue;
            }
            hits.push(BlackChpokHit{path:path.into(),start,end,text:source.bytes[start..end].into(),
                score_millionths:(score.clamp(-1.0,1.0)*1_000_000.0).round() as i64});
        }
        queue.blackchpok_authorize_read_scope(ticket,&self.workspace).map_err(|_|BlackChpokRagError::Scope)?;
        Ok(hits)
    }
}
fn blackchpok_validate_vector(v:&[f64],dim:Option<usize>)->Result<(),BlackChpokRagError> {
    if v.is_empty() || v.len()>BLACKCHPOK_MAX_DIM || dim.is_some_and(|n|n!=v.len())
        || v.iter().any(|x|!x.is_finite() || (*x!=0.0 && !(1e-100..=1e100).contains(&x.abs())))
        || v.iter().all(|x|*x==0.0) {
        return Err(BlackChpokRagError::Embedding);
    }
    Ok(())
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::{blackchpok_agent::{BlackChpokAgent,BlackChpokAgentEvent},blackchpok_verification::BlackChpokPermissionMode};
    use std::{fs,path::PathBuf,sync::atomic::{AtomicU64,Ordering}};
    static BLACKCHPOK_SEQ:AtomicU64=AtomicU64::new(0);
    struct BlackChpokTemp(PathBuf);
    impl BlackChpokTemp {
        fn blackchpok_new()->Self {
            let p=std::env::temp_dir().canonicalize().unwrap().join(format!("chpok-rag-{}-{}-{}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
                BLACKCHPOK_SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&p).unwrap(); Self(p)
        }
    }
    impl Drop for BlackChpokTemp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    struct BlackChpokTestEmbedder {id:String, fail:bool}
    impl BlackChpokLocalEmbedder for BlackChpokTestEmbedder {
        fn blackchpok_identity(&self)->&str{&self.id}
        fn blackchpok_embed(&mut self,t:&str)->Result<Vec<f64>,BlackChpokRagError>{
            if self.fail{return Err(BlackChpokRagError::Embedding);}
            Ok(if t.contains("alpha"){vec![1.,0.]}else{vec![0.,1.]})
        }
    }
    fn blackchpok_setup()->(BlackChpokTemp,BlackChpokTemp,BlackChpokAgent,BlackChpokRagIndex,BlackChpokTestEmbedder) {
        let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
        fs::write(w.0.join("a.rs"),"alpha українська").unwrap();
        fs::write(w.0.join("b.rs"),"beta").unwrap();
        fs::write(w.0.join(".env"),"alpha private").unwrap();
        let mut a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::ReadOnly).unwrap();
        a.blackchpok_enqueue("job".into(),"chat".into(),"search".into(),true,vec![]).unwrap();
        a.blackchpok_start_next("chat").unwrap();
        let root=fs::canonicalize(&w.0).unwrap();
        let index=BlackChpokRagIndex::blackchpok_new("chat",root.to_str().unwrap(),"test-embedding").unwrap();
        (p,w,a,index,BlackChpokTestEmbedder{id:"test-embedding".into(),fail:false})
    }
    #[test]
    fn blackchpok_local_retrieval_enters_agent_context_and_excludes_stale_sources() {
        let (_p,w,mut a,mut index,mut model)=blackchpok_setup();
        a.blackchpok_index_context(&mut index,"a.rs",&mut model).unwrap();
        a.blackchpok_index_context(&mut index,"b.rs",&mut model).unwrap();
        assert!(a.blackchpok_index_context(&mut index,".env",&mut model).is_err());
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Ok(1));
        match a.blackchpok_events().last().unwrap() {
            BlackChpokAgentEvent::Retrieved{hits}=>{assert_eq!(hits[0].path,"a.rs");assert_eq!(hits[0].text,"alpha українська");},
            _=>panic!("missing retrieval"),
        }
        fs::write(w.0.join("a.rs"),"changed").unwrap();
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Ok(0));
        model.fail=true;
        assert_eq!(a.blackchpok_index_context(&mut index,"a.rs",&mut model),Err(BlackChpokRagError::Embedding));
        assert_eq!(index.blackchpok_source_count(),2);
    }
    #[test]
    fn blackchpok_retrieval_rechecked_before_native_prompt_and_failed_search_retires_old_hits(){
        let (_p,w,mut a,mut index,mut model)=blackchpok_setup();
        a.blackchpok_index_context(&mut index,"a.rs",&mut model).unwrap();
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Ok(1));
        model.fail=true;
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Err(BlackChpokRagError::Embedding));
        assert!(!a.blackchpok_events().iter().any(|e|matches!(e,BlackChpokAgentEvent::Retrieved{..})));
        model.fail=false;
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Ok(1));
        fs::write(w.0.join("a.rs"),"changed after ranking").unwrap();
        let mut native=crate::blackchpok_native_model::blackchpok_tests::blackchpok_fixture_model(r#"{"action":"final","text":"done"}"#);
        assert_eq!(a.blackchpok_step(&mut native,128,&std::sync::atomic::AtomicBool::new(false)),
            Ok(crate::blackchpok_agent::BlackChpokAgentStep::ResultReview));
        assert!(!a.blackchpok_events().iter().any(|e|matches!(e,BlackChpokAgentEvent::Retrieved{..})));
    }
    #[test]
    fn blackchpok_model_and_chat_scope_and_utf8_chunk_boundaries() {
        let (_p,w,mut a,mut index,mut model)=blackchpok_setup();
        fs::write(w.0.join("long.rs"),format!("{}їalpha","a".repeat(BLACKCHPOK_CHUNK_BYTES-1))).unwrap();
        a.blackchpok_index_context(&mut index,"long.rs",&mut model).unwrap();
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Ok(1));
        match a.blackchpok_events().last().unwrap(){
            BlackChpokAgentEvent::Retrieved{hits}=>assert_eq!(hits[0].text,"їalpha"),
            _=>panic!("missing retrieval"),
        }
        model.id="other-model".into();
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Err(BlackChpokRagError::ModelMismatch));
        assert!(!a.blackchpok_events().iter().any(|e|matches!(e,BlackChpokAgentEvent::Retrieved{..})));
        model.id="test-embedding".into();
        let foreign=BlackChpokRagIndex::blackchpok_new("another-chat",&index.workspace,"test-embedding").unwrap();
        assert_eq!(a.blackchpok_retrieve_context(&foreign,"alpha",4,&mut model),Err(BlackChpokRagError::Scope));
        a.blackchpok_stop().unwrap();
        assert_eq!(a.blackchpok_retrieve_context(&index,"alpha",4,&mut model),Err(BlackChpokRagError::Scope));
    }
}

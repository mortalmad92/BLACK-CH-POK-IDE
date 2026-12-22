//! Native scoped, in-memory semantic retrieval candidate. No Python,
//! SQLite, cloud export, background crawl or persistence. Embeddings come
//! from a trusted local adapter; its identity must include weights,
//! tokenizer, pooling and normalization configuration. Source text is
//! untrusted data and cannot authorize tool calls.
#![forbid(unsafe_code)]
use crate::{blackchpok_verification::{WorkspaceTools, Request, Observation, ToolCode},
    native_queue::{NativeQueue, Ticket}, blackchpok_vector_rank::{blackchpok_cosine_scores as cosine_scores, MAX_DIM, MAX_ROWS}};
use std::collections::BTreeMap;

const CHUNK_BYTES: usize = 4096;
const MAX_INDEX_BYTES: usize = 64 * 1024 * 1024;
const MAX_QUERY_BYTES: usize = 64 * 1024;
const MAX_HITS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RagError { Scope, ModelMismatch, InvalidInput, Embedding, Capacity, Tool(ToolCode) }

/// Trusted local adapter only. No external provider is invoked by Index.
pub trait LocalEmbedder {
    fn identity(&self) -> &str;
    fn embed(&mut self, text: &str) -> Result<Vec<f64>, RagError>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// Quantized presentation score in millionths; ranking uses raw f64.
    pub score_millionths: i64,
}
struct Chunk { start: usize, end: usize, vector: Vec<f64> }
struct Source { bytes: String, chunks: Vec<Chunk> }
impl Source {
    fn cost(&self) -> Option<usize> {
        self.chunks.iter().try_fold(self.bytes.len(), |acc,c|
            acc.checked_add(c.vector.len().checked_mul(8)?.checked_add(64)?))
    }
}
pub struct Index {
    chat: String,
    workspace: String,
    model: String,
    dimension: Option<usize>,
    sources: BTreeMap<String, Source>,
    bytes: usize,
}
impl Index {
    /// Scope is a trusted host selection, never a model-granted identity.
    pub fn new(chat: &str, workspace: &str, model: &str) -> Result<Self, RagError> {
        if chat.trim().is_empty() || workspace.trim().is_empty() || model.trim().is_empty()
            || chat.len()>256 || workspace.len()>32768 || model.len()>1024 {
            return Err(RagError::InvalidInput);
        }
        Ok(Self { chat:chat.into(), workspace:workspace.into(), model:model.into(),
            dimension:None, sources:BTreeMap::new(), bytes:0 })
    }
    pub fn source_count(&self) -> usize { self.sources.len() }
    fn scope(&self, tools:&WorkspaceTools, ticket:&Ticket, model:&impl LocalEmbedder)
        -> Result<(),RagError>
    {
        if ticket.chat_id != self.chat || ticket.workspace != self.workspace
            || tools.workspace().to_str() != Some(self.workspace.as_str()) {
            return Err(RagError::Scope);
        }
        if model.identity() != self.model { return Err(RagError::ModelMismatch); }
        Ok(())
    }
    fn read(tools:&WorkspaceTools, queue:&NativeQueue, ticket:&Ticket, path:&str)
        -> Result<String,RagError>
    {
        match tools.execute_for_task(queue,ticket,Request::ReadFile{path}).map_err(RagError::Tool)? {
            Observation::File{bytes} => {
                let text=String::from_utf8(bytes).map_err(|_|RagError::InvalidInput)?;
                if text.contains('\0') { return Err(RagError::InvalidInput); }
                Ok(text)
            }
            _=>Err(RagError::InvalidInput),
        }
    }
    /// Replaces one indexed source only after all embeddings and a second
    /// current-source read succeed. Failed refresh retains prior index;
    /// search independently excludes stale source revisions.
    pub fn index_file(&mut self, tools:&WorkspaceTools, queue:&NativeQueue,
                      ticket:&Ticket, path:&str, model:&mut impl LocalEmbedder)
        -> Result<(),RagError>
    {
        self.scope(tools,ticket,model)?;
        let bytes=Self::read(tools,queue,ticket,path)?;
        if bytes.trim().is_empty() { return Err(RagError::InvalidInput); }
        let previous=self.sources.get(path).map(|s|s.cost()).unwrap_or(Some(0))
            .ok_or(RagError::Capacity)?;
        let base=self.bytes.checked_sub(previous).ok_or(RagError::Capacity)?;
        let mut cost=base.checked_add(bytes.len()).ok_or(RagError::Capacity)?;
        if cost>MAX_INDEX_BYTES { return Err(RagError::Capacity); }
        let mut chunks=Vec::new();
        let mut start=0;
        let mut dim=self.dimension;
        while start<bytes.len() {
            let mut end=(start+CHUNK_BYTES).min(bytes.len());
            while !bytes.is_char_boundary(end) { end-=1; }
            if end==start { return Err(RagError::InvalidInput); }
            let vector=model.embed(&bytes[start..end])?;
            self.scope(tools,ticket,model)?;
            blackchpok_validate_vector(&vector,dim)?;
            dim=Some(vector.len());
            cost=cost.checked_add(vector.len()*8+64).ok_or(RagError::Capacity)?;
            if cost>MAX_INDEX_BYTES { return Err(RagError::Capacity); }
            chunks.push(Chunk{start,end,vector});
            start=end;
        }
        if Self::read(tools,queue,ticket,path)? != bytes { return Err(RagError::Tool(ToolCode::StaleRevision)); }
        self.sources.insert(path.into(),Source{bytes,chunks});
        self.dimension=dim;
        self.bytes=cost;
        Ok(())
    }

    /// Reread each source through Guardian, compare the exact indexed bytes,
    /// then rank current chunks in existing numeric batches. No cross-chat
    /// or cross-model fallback. Recheck winners before returning excerpts.
    pub fn search(&self, tools:&WorkspaceTools, queue:&NativeQueue, ticket:&Ticket,
                  query:&str, top_k:usize, model:&mut impl LocalEmbedder)
        -> Result<Vec<Hit>,RagError>
    {
        self.scope(tools,ticket,model)?;
        if query.trim().is_empty() || query.len()>MAX_QUERY_BYTES || !(1..=MAX_HITS).contains(&top_k) {
            return Err(RagError::InvalidInput);
        }
        queue.authorize_read_scope(ticket,&self.workspace).map_err(|_|RagError::Scope)?;
        if self.sources.is_empty() { return Ok(Vec::new()); }
        let q=model.embed(query)?;
        self.scope(tools,ticket,model)?;
        blackchpok_validate_vector(&q,self.dimension)?;
        let mut ranked=Vec::new();
        for (path,source) in &self.sources {
            queue.authorize_read_scope(ticket,&self.workspace).map_err(|_|RagError::Scope)?;
            if !matches!(Self::read(tools,queue,ticket,path),Ok(ref current) if current==&source.bytes) {
                continue;
            }
            for batch in source.chunks.chunks(MAX_ROWS) {
                let rows:Vec<&[f64]>=batch.iter().map(|c|c.vector.as_slice()).collect();
                let scores=cosine_scores(&q,&rows).map_err(|_|RagError::Embedding)?;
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
            queue.authorize_read_scope(ticket,&self.workspace).map_err(|_|RagError::Scope)?;
            if !matches!(Self::read(tools,queue,ticket,path),Ok(ref current) if current==&source.bytes) {
                continue;
            }
            hits.push(Hit{path:path.into(),start,end,text:source.bytes[start..end].into(),
                score_millionths:(score.clamp(-1.0,1.0)*1_000_000.0).round() as i64});
        }
        queue.authorize_read_scope(ticket,&self.workspace).map_err(|_|RagError::Scope)?;
        Ok(hits)
    }
}
fn blackchpok_validate_vector(v:&[f64],dim:Option<usize>)->Result<(),RagError> {
    if v.is_empty() || v.len()>MAX_DIM || dim.is_some_and(|n|n!=v.len())
        || v.iter().any(|x|!x.is_finite() || (*x!=0.0 && !(1e-100..=1e100).contains(&x.abs())))
        || v.iter().all(|x|*x==0.0) {
        return Err(RagError::Embedding);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{native_agent::{Agent,Event},blackchpok_verification::PermissionMode};
    use std::{fs,path::PathBuf,sync::atomic::{AtomicU64,Ordering}};
    static SEQ:AtomicU64=AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new()->Self {
            let p=std::env::temp_dir().join(format!("chpok-rag-{}-{}-{}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
                SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&p).unwrap(); Self(p)
        }
    }
    impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    struct Emb {id:String, fail:bool}
    impl LocalEmbedder for Emb {
        fn identity(&self)->&str{&self.id}
        fn embed(&mut self,t:&str)->Result<Vec<f64>,RagError>{
            if self.fail{return Err(RagError::Embedding);}
            Ok(if t.contains("alpha"){vec![1.,0.]}else{vec![0.,1.]})
        }
    }
    fn setup()->(Temp,Temp,Agent,Index,Emb) {
        let p=Temp::new();let w=Temp::new();
        fs::write(w.0.join("a.rs"),"alpha українська").unwrap();
        fs::write(w.0.join("b.rs"),"beta").unwrap();
        fs::write(w.0.join(".env"),"alpha private").unwrap();
        let mut a=Agent::open(&p.0,&w.0,PermissionMode::ReadOnly).unwrap();
        a.enqueue("job".into(),"chat".into(),"search".into(),true,vec![]).unwrap();
        a.start_next("chat").unwrap();
        let root=fs::canonicalize(&w.0).unwrap();
        let index=Index::new("chat",root.to_str().unwrap(),"test-embedding").unwrap();
        (p,w,a,index,Emb{id:"test-embedding".into(),fail:false})
    }
    #[test]
    fn local_retrieval_enters_agent_context_and_excludes_stale_sources() {
        let (_p,w,mut a,mut index,mut model)=setup();
        a.index_context(&mut index,"a.rs",&mut model).unwrap();
        a.index_context(&mut index,"b.rs",&mut model).unwrap();
        assert!(a.index_context(&mut index,".env",&mut model).is_err());
        assert_eq!(a.retrieve_context(&index,"alpha",4,&mut model),Ok(1));
        match a.events().last().unwrap() {
            Event::Retrieved{hits}=>{assert_eq!(hits[0].path,"a.rs");assert_eq!(hits[0].text,"alpha українська");},
            _=>panic!("missing retrieval"),
        }
        fs::write(w.0.join("a.rs"),"changed").unwrap();
        assert_eq!(a.retrieve_context(&index,"alpha",4,&mut model),Ok(0));
        model.fail=true;
        assert_eq!(a.index_context(&mut index,"a.rs",&mut model),Err(RagError::Embedding));
        assert_eq!(index.source_count(),2);
    }
    #[test]
    fn model_and_chat_scope_and_utf8_chunk_boundaries() {
        let (_p,w,mut a,mut index,mut model)=setup();
        fs::write(w.0.join("long.rs"),format!("{}їalpha","a".repeat(CHUNK_BYTES-1))).unwrap();
        a.index_context(&mut index,"long.rs",&mut model).unwrap();
        assert_eq!(a.retrieve_context(&index,"alpha",4,&mut model),Ok(1));
        match a.events().last().unwrap(){
            Event::Retrieved{hits}=>assert_eq!(hits[0].text,"їalpha"),
            _=>panic!("missing retrieval"),
        }
        model.id="other-model".into();
        assert_eq!(a.retrieve_context(&index,"alpha",4,&mut model),Err(RagError::ModelMismatch));
        model.id="test-embedding".into();
        let foreign=Index::new("another-chat",&index.workspace,"test-embedding").unwrap();
        assert_eq!(a.retrieve_context(&foreign,"alpha",4,&mut model),Err(RagError::Scope));
        a.stop().unwrap();
        assert_eq!(a.retrieve_context(&index,"alpha",4,&mut model),Err(RagError::Scope));
    }
}

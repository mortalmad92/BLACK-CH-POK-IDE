//! Bounded read-only GGUF v2/v3 little-endian metadata inspection.
//! Not tensor-layout validation, model authentication or runtime admission.
//! Keep the complete Python GGUF reader as the migration/parity reference.
#![forbid(unsafe_code)]
use crate::context_policy::KvShape;
use std::{collections::{BTreeMap,BTreeSet},fs::File,io::{self,BufReader,Read},path::Path};
const MAX_META:u64=256*1024*1024;
const MAX_KEYS:u64=100_000;
const MAX_TENSORS:u64=1_000_000;
const MAX_ARRAY:u64=4_000_000;
const MAX_STRING:u64=16*1024*1024;
const MAX_KEY:u64=1024;
const MAX_RETAINED:usize=8*1024*1024;
fn invalid()->io::Error{io::Error::new(io::ErrorKind::InvalidData,"Invalid or unsupported GGUF metadata")}
struct Reader<R>{r:R,left:u64,items:u64}
impl<R:Read> Reader<R>{
    fn read(&mut self,b:&mut [u8])->io::Result<()>{
        self.left=self.left.checked_sub(b.len() as u64).ok_or_else(invalid)?;
        self.r.read_exact(b)
    }
    fn u32(&mut self)->io::Result<u32>{let mut b=[0;4];self.read(&mut b)?;Ok(u32::from_le_bytes(b))}
    fn u64(&mut self)->io::Result<u64>{let mut b=[0;8];self.read(&mut b)?;Ok(u64::from_le_bytes(b))}
    fn skip(&mut self,mut n:u64)->io::Result<()>{
        if n>self.left{return Err(invalid());}
        let mut buf=[0;8192];
        while n>0{let k=n.min(buf.len() as u64) as usize;self.read(&mut buf[..k])?;n-=k as u64;}
        Ok(())
    }
    fn string(&mut self,max:u64)->io::Result<String>{
        let n=self.u64()?;
        if n>max||n>self.left{return Err(invalid());}
        let mut bytes=vec![0;n as usize];self.read(&mut bytes)?;
        String::from_utf8(bytes).map_err(|_|invalid())
    }
    fn skip_string(&mut self)->io::Result<()>{let n=self.u64()?;if n>MAX_STRING{return Err(invalid());}self.skip(n)}
    fn unsigned(&mut self,kind:u32)->io::Result<Option<u64>>{
        match kind {
            0=>{let mut b=[0;1];self.read(&mut b)?;Ok(Some(b[0] as u64))}
            2=>{let mut b=[0;2];self.read(&mut b)?;Ok(Some(u16::from_le_bytes(b) as u64))}
            4=>Ok(Some(self.u32()? as u64)),
            10=>Ok(Some(self.u64()?)),
            _=>{self.skip_value(kind)?;Ok(None)}
        }
    }
    fn skip_value(&mut self,kind:u32)->io::Result<()>{
        if let Some(size)=scalar_bytes(kind){return self.skip(size);}
        match kind {
            8=>self.skip_string(),
            9=>{
                let element=self.u32()?;let count=self.u64()?;
                self.items=self.items.checked_add(count).filter(|n|*n<=MAX_ARRAY).ok_or_else(invalid)?;
                if let Some(size)=scalar_bytes(element){self.skip(size.checked_mul(count).ok_or_else(invalid)?)}
                else if element==8 {for _ in 0..count{self.skip_string()?;}Ok(())}
                else{Err(invalid())}
            }
            _=>Err(invalid())
        }
    }
}
fn scalar_bytes(kind:u32)->Option<u64>{
    match kind {0|1|7=>Some(1),2|3=>Some(2),4|5|6=>Some(4),10|11|12=>Some(8),_=>None}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ModelMetadata {
    pub file_bytes:u64,pub version:u32,pub tensor_count:u64,pub metadata_count:u64,
    pub architecture:String,pub file_type:Option<u64>,
    pub layers:Option<u32>,pub context_length:Option<u32>,pub embedding_length:Option<u32>,
    pub heads:Option<u32>,pub kv_heads:Option<u32>,
    pub key_length:Option<u32>,pub value_length:Option<u32>,
    pub experts:Option<u32>,pub experts_used:Option<u32>,pub split_count:Option<u32>,
    /// Non-scalar or unsupported geometry and explicit non-uniform attention markers.
    pub complex_geometry:bool,
}
impl ModelMetadata{
    /// Uniform full-attention payload estimate only, for the known dense llama/qwen2
    /// architecture names. Do not infer missing KV heads or admit hybrid/MoE.
    pub fn uniform_kv_shape(&self,slots:u32)->Option<KvShape>{
        if slots==0||self.complex_geometry||!matches!(self.architecture.as_str(),"llama"|"qwen2")
            ||self.experts.is_some(){return None;}
        let layers=self.layers?;let emb=self.embedding_length?;let heads=self.heads?;let kv=self.kv_heads?;
        if heads==0||kv==0||kv>heads||heads%kv!=0||emb%heads!=0||emb==0{return None;}
        let k=self.key_length.unwrap_or(emb/heads);
        let v=self.value_length.unwrap_or(emb/heads);
        Some(KvShape{layers,key_width:k.checked_mul(kv)?,value_width:v.checked_mul(kv)?,slots})
    }
}
fn wanted_numeric(key:&str)->bool{
    key=="general.file_type"||key=="split.count"||
    [".block_count",".context_length",".embedding_length",".attention.head_count",
     ".attention.head_count_kv",".attention.key_length",".attention.value_length",
     ".expert_count",".expert_used_count"].iter().any(|suffix|key.ends_with(suffix))
}
pub fn read_metadata<R:Read>(input:R,file_bytes:u64)->io::Result<ModelMetadata>{
    let mut r=Reader{r:input,left:file_bytes.min(MAX_META),items:0};
    let mut magic=[0;4];r.read(&mut magic)?;
    if &magic!=b"GGUF"{return Err(invalid());}
    let version=r.u32()?;if !matches!(version,2|3){return Err(invalid());}
    let tensor_count=r.u64()?;let metadata_count=r.u64()?;
    if tensor_count==0||tensor_count>MAX_TENSORS||metadata_count==0||metadata_count>MAX_KEYS{return Err(invalid());}
    let mut keys=BTreeSet::new();let mut retained=0usize;
    let mut architecture=None;let mut numeric=BTreeMap::new();let mut complex_geometry=false;
    for _ in 0..metadata_count{
        let key=r.string(MAX_KEY)?;
        retained=retained.checked_add(key.len()).ok_or_else(invalid)?;
        if retained>MAX_RETAINED||key.is_empty()||key.chars().any(|c|c.is_control())||!keys.insert(key.clone()){return Err(invalid());}
        let kind=r.u32()?;
        if key=="general.architecture" {
            if kind!=8{return Err(invalid());}
            let arch=r.string(64)?;
            if arch.is_empty()||!arch.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-'){return Err(invalid());}
            architecture=Some(arch);
        }else if wanted_numeric(&key){
            if let Some(n)=r.unsigned(kind)?{
                if n==0 && (key.ends_with(".attention.key_length")||key.ends_with(".attention.value_length")){complex_geometry=true;}
                numeric.insert(key,n);
            }else{complex_geometry=true;}
        }else{
            if key.contains("sliding_window")||key.contains(".ssm.")||key.contains(".attention.kv_lora_rank"){
                complex_geometry=true;
            }
            r.skip_value(kind)?;
        }
    }
    let architecture=architecture.ok_or_else(invalid)?;
    let positive=|suffix:&str|numeric.get(&format!("{architecture}.{suffix}")).and_then(|n|u32::try_from(*n).ok()).filter(|n|*n>0);
    let file_type=numeric.get("general.file_type").copied();
    let split_count=numeric.get("split.count").and_then(|n|u32::try_from(*n).ok()).filter(|n|*n>0);
    for suffix in ["attention.key_length","attention.value_length","expert_count","expert_used_count"]{
        if numeric.get(&format!("{architecture}.{suffix}")).is_some_and(|n|*n>u64::from(u32::MAX)){complex_geometry=true;}
    }
    Ok(ModelMetadata{file_bytes,version,tensor_count,metadata_count,file_type,split_count,complex_geometry,
        layers:positive("block_count"),context_length:positive("context_length"),embedding_length:positive("embedding_length"),
        heads:positive("attention.head_count"),kv_heads:positive("attention.head_count_kv"),
        key_length:positive("attention.key_length"),value_length:positive("attention.value_length"),
        experts:positive("expert_count"),experts_used:positive("expert_used_count"),architecture})
}
/// Explicit trusted local regular file, never a model-selected path. No writes
/// or mmap. Best-effort length/mtime check, not a cryptographic identity proof.
/// Does not protect against hostile concurrent replacement of a trusted path.
pub fn inspect(path:&Path)->io::Result<ModelMetadata>{
    let before=std::fs::symlink_metadata(path)?;
    if !before.is_file()||before.file_type().is_symlink(){return Err(invalid());}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if before.file_attributes()&0x400!=0{return Err(invalid());}
    }
    let mut f=File::open(path)?;
    let opened=f.metadata()?;
    if !opened.is_file()||opened.len()!=before.len()||opened.modified()?!=before.modified()?{return Err(invalid());}
    let out=read_metadata(BufReader::new(&mut f),opened.len())?;
    let after=f.metadata()?;
    if opened.len()!=after.len()||opened.modified()?!=after.modified()?{return Err(invalid());}
    Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn strval(out:&mut Vec<u8>,s:&str){out.extend((s.len() as u64).to_le_bytes());out.extend(s.as_bytes());}
    fn field(out:&mut Vec<u8>,key:&str,kind:u32){strval(out,key);out.extend(kind.to_le_bytes());}
    fn fixture()->Vec<u8>{
        let mut b=b"GGUF".to_vec();b.extend(3u32.to_le_bytes());b.extend(1u64.to_le_bytes());b.extend(8u64.to_le_bytes());
        for (k,v) in [("qwen2.block_count",48u32),("qwen2.context_length",32768),("qwen2.embedding_length",5120),("qwen2.attention.head_count",40),("qwen2.attention.head_count_kv",8),("general.file_type",15)]{
            field(&mut b,k,4);b.extend(v.to_le_bytes());
        }
        field(&mut b,"tokenizer.ggml.tokens",9);b.extend(8u32.to_le_bytes());b.extend(2u64.to_le_bytes());strval(&mut b,"abc");strval(&mut b,"їжак");
        field(&mut b,"general.architecture",8);strval(&mut b,"qwen2");b
    }
    #[test]
    fn metadata_and_gqa_without_loading_tensors(){
        let b=fixture();let m=read_metadata(b.as_slice(),b.len() as u64).unwrap();
        assert_eq!((m.layers,m.context_length,m.file_type),(Some(48),Some(32768),Some(15)));
        assert_eq!(m.uniform_kv_shape(1),Some(KvShape{layers:48,key_width:1024,value_width:1024,slots:1}));
        assert!(m.uniform_kv_shape(0).is_none());
        let mut moe=m.clone();moe.experts=Some(8);assert!(moe.uniform_kv_shape(1).is_none());
        let mut hybrid=m.clone();hybrid.complex_geometry=true;assert!(hybrid.uniform_kv_shape(1).is_none());
        for n in 0..b.len(){assert!(read_metadata(&b[..n],n as u64).is_err());}
    }
    #[test]
    fn malformed_header_counts_and_duplicate_keys_fail_closed(){
        let b=fixture();let mut bad=b.clone();bad[4]=1;
        assert!(read_metadata(bad.as_slice(),bad.len() as u64).is_err());
        let mut bad=b.clone();bad[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(read_metadata(bad.as_slice(),bad.len() as u64).is_err());
        let mut bad=b.clone();bad[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(read_metadata(bad.as_slice(),bad.len() as u64).is_err());
        let mut bad=b.clone();bad[16..24].copy_from_slice(&9u64.to_le_bytes());
        field(&mut bad,"general.file_type",4);bad.extend(1u32.to_le_bytes());
        assert!(read_metadata(bad.as_slice(),bad.len() as u64).is_err());
    }
    #[test]
    fn nonuniform_metadata_disables_scalar_estimate(){
        let mut b=fixture();b[16..24].copy_from_slice(&9u64.to_le_bytes());
        field(&mut b,"qwen2.attention.sliding_window",4);b.extend(4096u32.to_le_bytes());
        let m=read_metadata(b.as_slice(),b.len() as u64).unwrap();
        assert!(m.uniform_kv_shape(1).is_none());
    }
}

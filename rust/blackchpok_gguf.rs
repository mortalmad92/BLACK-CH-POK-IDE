//! Bounded read-only GGUF v2/v3 little-endian metadata inspection.
//! Optional bounded tensor directory/extent validation; not model authentication or runtime admission.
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
struct Reader<R>{r:R,left:u64,items:u64,skip_large:Option<fn(&mut R,u64)->io::Result<()>>}
impl<R:Read> Reader<R>{
    fn read(&mut self,b:&mut [u8])->io::Result<()>{
        self.left=self.left.checked_sub(b.len() as u64).ok_or_else(invalid)?;
        self.r.read_exact(b)
    }
    fn u32(&mut self)->io::Result<u32>{let mut b=[0;4];self.read(&mut b)?;Ok(u32::from_le_bytes(b))}
    fn u64(&mut self)->io::Result<u64>{let mut b=[0;8];self.read(&mut b)?;Ok(u64::from_le_bytes(b))}
    fn skip(&mut self,mut n:u64)->io::Result<()>{
        if n>self.left{return Err(invalid());}
        // Large unused blocks in an explicitly opened regular file can be
        // skipped without copying them through a userspace buffer. Generic
        // streams retain strict read_exact semantics and detect short input.
        if n>8192 {
            if let Some(skip)=self.skip_large{
                skip(&mut self.r,n)?;
                self.left-=n;
                return Ok(());
            }
        }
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
    pub architecture:String,pub file_type:Option<u64>,pub alignment:u32,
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
pub fn blackchpok_read_metadata<R:Read>(input:R,file_bytes:u64)->io::Result<ModelMetadata>{
    read_header(&mut Reader{r:input,left:file_bytes.min(MAX_META),items:0,skip_large:None},file_bytes)
}
fn read_header<R:Read>(r:&mut Reader<R>,file_bytes:u64)->io::Result<ModelMetadata>{
    let mut magic=[0;4];r.read(&mut magic)?;
    if &magic!=b"GGUF"{return Err(invalid());}
    let version=r.u32()?;if !matches!(version,2|3){return Err(invalid());}
    let tensor_count=r.u64()?;let metadata_count=r.u64()?;
    if tensor_count==0||tensor_count>MAX_TENSORS||metadata_count==0||metadata_count>MAX_KEYS{return Err(invalid());}
    let mut keys=BTreeSet::new();let mut retained=0usize;
    let mut architecture=None;let mut numeric=BTreeMap::new();let mut complex_geometry=false;let mut alignment=32u32;
    for _ in 0..metadata_count{
        let key=r.string(MAX_KEY)?;
        retained=retained.checked_add(key.len().checked_mul(2).ok_or_else(invalid)?).and_then(|n|n.checked_add(128)).ok_or_else(invalid)?;
        if retained>MAX_RETAINED||key.is_empty()||key.chars().any(|c|c.is_control())||!keys.insert(key.clone()){return Err(invalid());}
        let kind=r.u32()?;
        if key=="general.architecture" {
            if kind!=8{return Err(invalid());}
            let arch=r.string(64)?;
            if arch.is_empty()||!arch.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-'){return Err(invalid());}
            architecture=Some(arch);
        }else if key=="general.alignment"{
            if kind!=4{return Err(invalid());}
            alignment=r.u32()?;
            if !alignment.is_power_of_two()||alignment>1<<20{return Err(invalid());}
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
    Ok(ModelMetadata{file_bytes,version,tensor_count,metadata_count,file_type,split_count,complex_geometry,alignment,
        layers:positive("block_count"),context_length:positive("context_length"),embedding_length:positive("embedding_length"),
        heads:positive("attention.head_count"),kv_heads:positive("attention.head_count_kv"),
        key_length:positive("attention.key_length"),value_length:positive("attention.value_length"),
        experts:positive("expert_count"),experts_used:positive("expert_used_count"),architecture})
}
/// Exact on-disk tensor payload sizes for the admitted GGML storage types.
/// Keep this conservative subset synchronized with the existing Python
/// reference and upstream ggml.h/ggml-common.h. Unknown/new types fail closed.
fn tensor_block(kind:u32)->Option<(u64,u64)>{
    Some(match kind{
        0=>(1,4),1=>(1,2),2=>(32,18),3=>(32,20),6=>(32,22),7=>(32,24),
        8=>(32,34),9=>(32,36),10=>(256,84),11=>(256,110),12=>(256,144),
        13=>(256,176),14=>(256,210),15=>(256,292),16=>(256,66),17=>(256,74),
        18=>(256,98),19=>(256,50),20=>(32,18),21=>(256,110),22=>(256,82),
        23=>(256,136),24=>(1,1),25=>(1,2),26=>(1,4),27=>(1,8),28=>(1,8),
        29=>(256,56),30=>(1,2),34=>(256,54),35=>(256,66),
        _=>return None,
    })
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct TensorLayout {
    pub metadata:ModelMetadata,
    pub data_start:u64,
    /// Sum of actual tensor payload lengths (not file size or resident RAM).
    pub tensor_data_bytes:u64,
    /// Includes alignment gaps between tensors.
    pub data_span_bytes:u64,
    pub storage_type_counts:BTreeMap<u32,u64>,
    /// Payload matched by the reviewed CPU expert override pattern only.
    pub expert_tensor_bytes:u64,
}
fn expert_tensor_name(name:&str)->bool{
    // Match exactly the unanchored C adapter regex, without trusting
    // architecture names, filenames or arbitrary user-supplied patterns.
    ["up","down","gate","gate_up"].iter().any(|part|
        name.contains(&format!(".ffn_{part}_exps"))||name.contains(&format!(".ffn_{part}_chexps")))
}
fn tensor_directory<R:Read>(r:&mut Reader<R>,meta:ModelMetadata)->io::Result<TensorLayout>{
    let alignment=u64::from(meta.alignment);
    let mut names=BTreeSet::new();let mut spans=Vec::new();let mut retained=0usize;
    let mut type_counts=BTreeMap::new();let mut payload=0u64;let mut expert_tensor_bytes=0u64;
    for _ in 0..meta.tensor_count{
        let name=r.string(MAX_KEY)?;
        // Budget names and per-entry bookkeeping, not just UTF-8 payload.
        retained=retained.checked_add(name.len()).and_then(|n|n.checked_add(128)).ok_or_else(invalid)?;
        let expert=expert_tensor_name(&name);
        if retained>MAX_RETAINED||name.is_empty()||name.chars().any(|c|c.is_control())||!names.insert(name){return Err(invalid());}
        let rank=r.u32()?;if !(1..=4).contains(&rank){return Err(invalid());}
        let first=r.u64()?;if first==0||first>i64::MAX as u64{return Err(invalid());}
        let mut elements=first;
        for _ in 1..rank{
            let dim=r.u64()?;
            if dim==0||dim>i64::MAX as u64{return Err(invalid());}
            elements=elements.checked_mul(dim).filter(|n|*n<=i64::MAX as u64).ok_or_else(invalid)?;
        }
        let kind=r.u32()?;let offset=r.u64()?;
        let (block,bytes)=tensor_block(kind).ok_or_else(||io::Error::new(io::ErrorKind::Unsupported,"Unsupported GGML tensor storage type"))?;
        if first%block!=0||offset%alignment!=0{return Err(invalid());}
        let length=(elements/block).checked_mul(bytes).ok_or_else(invalid)?;
        let end=offset.checked_add(length).filter(|n|*n<=meta.file_bytes).ok_or_else(invalid)?;
        payload=payload.checked_add(length).ok_or_else(invalid)?;
        if expert{expert_tensor_bytes=expert_tensor_bytes.checked_add(length).ok_or_else(invalid)?;}
        *type_counts.entry(kind).or_insert(0u64)+=1;
        spans.push((offset,end));
    }
    let pos=meta.file_bytes.min(MAX_META)-r.left;
    let data_start=pos.checked_add(alignment-1).map(|n|n&!(alignment-1)).filter(|n|*n<=meta.file_bytes).ok_or_else(invalid)?;
    let available=meta.file_bytes-data_start;
    spans.sort_unstable();
    let mut previous_end=0;
    for (start,end) in spans{
        if start<previous_end||end>available{return Err(invalid());}
        previous_end=end;
    }
    Ok(TensorLayout{metadata:meta,data_start,tensor_data_bytes:payload,data_span_bytes:previous_end,storage_type_counts:type_counts,expert_tensor_bytes})
}
/// Checks header and directory extents against the supplied file size, but
/// deliberately does not read weight bytes or authenticate model contents.
pub fn blackchpok_read_layout<R:Read>(input:R,file_bytes:u64)->io::Result<TensorLayout>{
    let mut r=Reader{r:input,left:file_bytes.min(MAX_META),items:0,skip_large:None};
    let meta=read_header(&mut r,file_bytes)?;
    tensor_directory(&mut r,meta)
}
/// Explicit trusted local regular file, never a model-selected path. No writes
/// or mmap. Best-effort length/mtime check, not a cryptographic identity proof.
/// Does not protect against hostile concurrent replacement of a trusted path.
// The inspected regular file's actual length bounds every seek, with the
// existing before/opened/after modification fence. This is not a content hash.
// No model weights or private cache bytes are written.
fn file_reader(r:BufReader<&mut File>,size:u64)->Reader<BufReader<&mut File>>{
    Reader{r,left:size.min(MAX_META),items:0,skip_large:Some(|r,n|{
        r.seek_relative(i64::try_from(n).map_err(|_|invalid())?)
    })}
}
pub fn blackchpok_inspect(path:&Path)->io::Result<ModelMetadata>{
    inspect_with(path,|r,size|read_header(&mut file_reader(r,size),size))
}
pub fn blackchpok_inspect_layout(path:&Path)->io::Result<TensorLayout>{
    inspect_with(path,|r,size|{
        let mut r=file_reader(r,size);
        let meta=read_header(&mut r,size)?;
        tensor_directory(&mut r,meta)
    })
}
fn inspect_with<T>(path:&Path,read:impl FnOnce(BufReader<&mut File>,u64)->io::Result<T>)->io::Result<T>{
    let before=std::fs::symlink_metadata(path)?;
    if !before.is_file()||before.file_type().is_symlink(){return Err(invalid());}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if before.file_attributes()&0x400!=0{return Err(invalid());}
    }
    let mut f=File::open(path)?;
    let opened=f.metadata()?;
    if !opened.is_file()||opened.len()!=before.len()||opened.modified()?!=before.modified()?{return Err(invalid());}
    let out=read(BufReader::new(&mut f),opened.len())?;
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
    fn tensor(out:&mut Vec<u8>,name:&str,kind:u32,dims:&[u64],offset:u64){
        strval(out,name);out.extend((dims.len() as u32).to_le_bytes());
        for dim in dims{out.extend(dim.to_le_bytes());}out.extend(kind.to_le_bytes());out.extend(offset.to_le_bytes());
    }
    fn layout_fixture(second_offset:u64,second_kind:u32,first_dim:u64,second_name:&str)->Vec<u8>{
        let mut b=fixture();b[8..16].copy_from_slice(&2u64.to_le_bytes());
        tensor(&mut b,"first",16,&[first_dim,2],0); // IQ2_XXS: 2*66 bytes at width 256
        tensor(&mut b,second_name,second_kind,&[256],second_offset);
        b.resize((b.len()+31)&!31,0);b.resize(b.len()+512,0);b
    }
    #[test]
    fn large_metadata_skip_avoids_copying_payload_and_preserves_result(){
        use std::io::{Cursor,Seek,SeekFrom};
        struct Counted{inner:Cursor<Vec<u8>>,read_bytes:usize}
        impl Read for Counted{
            fn read(&mut self,b:&mut [u8])->io::Result<usize>{
                let n=self.inner.read(b)?;self.read_bytes+=n;Ok(n)
            }
        }
        let mut b=fixture();b[16..24].copy_from_slice(&9u64.to_le_bytes());
        field(&mut b,"unused.large.array",9);
        b.extend(0u32.to_le_bytes());b.extend((1024u64*1024).to_le_bytes());
        b.resize(b.len()+1024*1024,0);
        let size=b.len() as u64;
        let plain=read_metadata(b.as_slice(),size).unwrap();
        let mut r=Reader{r:Counted{inner:Cursor::new(b.clone()),read_bytes:0},
            left:size,items:0,skip_large:Some(|r,n|{
                r.inner.seek(SeekFrom::Current(n as i64))?;Ok(())
            })};
        assert_eq!(read_header(&mut r,size).unwrap(),plain);
        assert_eq!(r.left,0);
        assert!(r.r.read_bytes<4096);
        assert!(read_metadata(&b[..b.len()-1],size).is_err());
        // A physical file shorter than the declared array is refused by
        // the actual file-length bound, even in seek mode.
        let mut r=Reader{r:Counted{inner:Cursor::new(b[..b.len()-1].to_vec()),read_bytes:0},
            left:size-1,items:0,skip_large:Some(|r,n|{r.inner.seek(SeekFrom::Current(n as i64))?;Ok(())})};
        assert!(read_header(&mut r,size-1).is_err());
    }
    #[test]
    fn tensor_extents_and_iq_storage_counts_without_reading_weights(){
        let b=layout_fixture(160,18,256,"second"); // IQ3_XXS: 98 bytes
        let out=read_layout(b.as_slice(),b.len() as u64).unwrap();
        assert_eq!(out.tensor_data_bytes,230);
        assert_eq!(out.data_span_bytes,258);
        assert_eq!(out.data_start%32,0);
        assert_eq!(out.storage_type_counts.get(&16),Some(&1));
        assert_eq!(out.storage_type_counts.get(&18),Some(&1));
        // The reader needs only the directory; payload extents are checked
        // against the actual opened file's metadata, not loaded in RAM.
        assert_eq!(read_layout(&b[..out.data_start as usize],b.len() as u64).unwrap(),out);
        assert!(read_layout(b.as_slice(),out.data_start+257).is_err());
        for bad in [layout_fixture(128,18,256,"second"),layout_fixture(161,18,256,"second"),
                    layout_fixture(160,18,255,"second"),layout_fixture(160,999,256,"second"),
                    layout_fixture(160,18,256,"first"),layout_fixture(160,18,u64::MAX,"second")]{
            assert!(read_layout(bad.as_slice(),bad.len() as u64).is_err());
        }
        let mut b=fixture();b[16..24].copy_from_slice(&9u64.to_le_bytes());
        field(&mut b,"general.alignment",4);b.extend(3u32.to_le_bytes());
        assert!(read_metadata(b.as_slice(),b.len() as u64).is_err());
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

#[test]
fn expert_bytes_use_exact_override_names_and_checked_tensor_lengths(){
    let b=layout_fixture(160,18,256,"blk.0.ffn_gate_up_exps.weight");
    let layout=read_layout(b.as_slice(),b.len() as u64).unwrap();
    assert_eq!(layout.expert_tensor_bytes,98);
    assert!(expert_tensor_name("blk.9.ffn_down_chexps.weight"));
    assert!(!expert_tensor_name("blk.9.ffn_down.weight"));
}

}

// Legacy API names are re-exports of the same function items.
pub use self::blackchpok_read_metadata as read_metadata;
pub use self::blackchpok_read_layout as read_layout;
pub use self::blackchpok_inspect as inspect;
pub use self::blackchpok_inspect_layout as inspect_layout;

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-GGUF; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded local model metadata and tensor directory inspection.
//! INVARIANT: checked extents and conservative geometry, no executable metadata.
//! BOUNDARY: user-selected local file, no model authentication, download or allocation authority.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_gguf.rs; adapt canonical implementation and retain tests.
//! Bounded read-only GGUF v2/v3 little-endian metadata inspection.
//! Optional bounded tensor directory/extent validation; not model authentication or runtime admission.
//! Keep the complete Python GGUF reader as the migration/parity reference.
#![forbid(unsafe_code)]
use crate::blackchpok_context::BlackChpokKvShape;
use std::{collections::{BTreeMap,BTreeSet},fs::File,io::{self,BufReader,Read},path::Path};
const BLACKCHPOK_MAX_META:u64=256*1024*1024;
const BLACKCHPOK_MAX_KEYS:u64=100_000;
const BLACKCHPOK_MAX_TENSORS:u64=1_000_000;
const BLACKCHPOK_MAX_ARRAY:u64=4_000_000;
const BLACKCHPOK_MAX_STRING:u64=16*1024*1024;
const BLACKCHPOK_MAX_KEY:u64=1024;
const BLACKCHPOK_MAX_RETAINED:usize=8*1024*1024;
fn blackchpok_invalid()->io::Error{io::Error::new(io::ErrorKind::InvalidData,"Invalid or unsupported GGUF metadata")}
struct BlackChpokReader<R>{r:R,left:u64,items:u64,skip_large:Option<fn(&mut R,u64)->io::Result<()>>}
impl<R:Read> BlackChpokReader<R>{
    fn blackchpok_read_bytes(&mut self,b:&mut [u8])->io::Result<()>{
        self.left=self.left.checked_sub(b.len() as u64).ok_or_else(blackchpok_invalid)?;
        self.r.read_exact(b)
    }
    fn blackchpok_u32(&mut self)->io::Result<u32>{let mut b=[0;4];self.blackchpok_read_bytes(&mut b)?;Ok(u32::from_le_bytes(b))}
    fn blackchpok_u64(&mut self)->io::Result<u64>{let mut b=[0;8];self.blackchpok_read_bytes(&mut b)?;Ok(u64::from_le_bytes(b))}
    fn blackchpok_skip(&mut self,mut n:u64)->io::Result<()>{
        if n>self.left{return Err(blackchpok_invalid());}
        // Large unused blocks in an explicitly opened regular file can be
        // skipped without copying them through a userspace buffer. Generic
        // streams retain strict read_exact semantics and detect short input.
        if n>8192 {
            if let Some(blackchpok_skip)=self.skip_large{
                blackchpok_skip(&mut self.r,n)?;
                self.left-=n;
                return Ok(());
            }
        }
        let mut buf=[0;8192];
        while n>0{let k=n.min(buf.len() as u64) as usize;self.blackchpok_read_bytes(&mut buf[..k])?;n-=k as u64;}
        Ok(())
    }
    fn blackchpok_string(&mut self,max:u64)->io::Result<String>{
        let n=self.blackchpok_u64()?;
        if n>max||n>self.left{return Err(blackchpok_invalid());}
        let mut bytes=vec![0;n as usize];self.blackchpok_read_bytes(&mut bytes)?;
        String::from_utf8(bytes).map_err(|_|blackchpok_invalid())
    }
    fn blackchpok_skip_string(&mut self)->io::Result<()>{let n=self.blackchpok_u64()?;if n>BLACKCHPOK_MAX_STRING{return Err(blackchpok_invalid());}self.blackchpok_skip(n)}
    fn blackchpok_unsigned(&mut self,kind:u32)->io::Result<Option<u64>>{
        match kind {
            0=>{let mut b=[0;1];self.blackchpok_read_bytes(&mut b)?;Ok(Some(b[0] as u64))}
            2=>{let mut b=[0;2];self.blackchpok_read_bytes(&mut b)?;Ok(Some(u16::from_le_bytes(b) as u64))}
            4=>Ok(Some(self.blackchpok_u32()? as u64)),
            10=>Ok(Some(self.blackchpok_u64()?)),
            _=>{self.blackchpok_skip_value(kind)?;Ok(None)}
        }
    }
    fn blackchpok_skip_value(&mut self,kind:u32)->io::Result<()>{
        if let Some(size)=blackchpok_scalar_bytes(kind){return self.blackchpok_skip(size);}
        match kind {
            8=>self.blackchpok_skip_string(),
            9=>{
                let element=self.blackchpok_u32()?;let count=self.blackchpok_u64()?;
                self.items=self.items.checked_add(count).filter(|n|*n<=BLACKCHPOK_MAX_ARRAY).ok_or_else(blackchpok_invalid)?;
                if let Some(size)=blackchpok_scalar_bytes(element){self.blackchpok_skip(size.checked_mul(count).ok_or_else(blackchpok_invalid)?)}
                else if element==8 {for _ in 0..count{self.blackchpok_skip_string()?;}Ok(())}
                else{Err(blackchpok_invalid())}
            }
            _=>Err(blackchpok_invalid())
        }
    }
}
fn blackchpok_scalar_bytes(kind:u32)->Option<u64>{
    match kind {0|1|7=>Some(1),2|3=>Some(2),4|5|6=>Some(4),10|11|12=>Some(8),_=>None}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokModelMetadata {
    pub file_bytes:u64,pub version:u32,pub tensor_count:u64,pub metadata_count:u64,
    pub architecture:String,pub file_type:Option<u64>,pub alignment:u32,
    pub layers:Option<u32>,pub context_length:Option<u32>,pub embedding_length:Option<u32>,
    pub heads:Option<u32>,pub kv_heads:Option<u32>,
    pub key_length:Option<u32>,pub value_length:Option<u32>,
    pub experts:Option<u32>,pub experts_used:Option<u32>,pub split_count:Option<u32>,
    /// Non-scalar or unsupported geometry and explicit non-uniform attention markers.
    pub complex_geometry:bool,
}
impl BlackChpokModelMetadata{
    /// Uniform full-attention payload estimate only, for the known dense llama/qwen2
    /// architecture names. Do not infer missing KV heads or admit hybrid/MoE.
    pub fn blackchpok_uniform_kv_shape(&self,slots:u32)->Option<BlackChpokKvShape>{
        if slots==0||self.complex_geometry||!matches!(self.architecture.as_str(),"llama"|"qwen2")
            ||self.experts.is_some(){return None;}
        let layers=self.layers?;let emb=self.embedding_length?;let heads=self.heads?;let kv=self.kv_heads?;
        if heads==0||kv==0||kv>heads||heads%kv!=0||emb%heads!=0||emb==0{return None;}
        let k=self.key_length.unwrap_or(emb/heads);
        let v=self.value_length.unwrap_or(emb/heads);
        Some(BlackChpokKvShape{layers,key_width:k.checked_mul(kv)?,value_width:v.checked_mul(kv)?,slots})
    }
}
fn blackchpok_wanted_numeric(key:&str)->bool{
    key=="general.file_type"||key=="split.count"||
    [".block_count",".context_length",".embedding_length",".attention.head_count",
     ".attention.head_count_kv",".attention.key_length",".attention.value_length",
     ".expert_count",".expert_used_count"].iter().any(|suffix|key.ends_with(suffix))
}
pub fn blackchpok_read_metadata<R:Read>(input:R,file_bytes:u64)->io::Result<BlackChpokModelMetadata>{
    blackchpok_read_header(&mut BlackChpokReader{r:input,left:file_bytes.min(BLACKCHPOK_MAX_META),items:0,skip_large:None},file_bytes)
}
fn blackchpok_read_header<R:Read>(r:&mut BlackChpokReader<R>,file_bytes:u64)->io::Result<BlackChpokModelMetadata>{
    let mut magic=[0;4];r.blackchpok_read_bytes(&mut magic)?;
    if &magic!=b"GGUF"{return Err(blackchpok_invalid());}
    let version=r.blackchpok_u32()?;if !matches!(version,2|3){return Err(blackchpok_invalid());}
    let tensor_count=r.blackchpok_u64()?;let metadata_count=r.blackchpok_u64()?;
    if tensor_count==0||tensor_count>BLACKCHPOK_MAX_TENSORS||metadata_count==0||metadata_count>BLACKCHPOK_MAX_KEYS{return Err(blackchpok_invalid());}
    let mut keys=BTreeSet::new();let mut retained=0usize;
    let mut architecture=None;let mut numeric=BTreeMap::new();let mut complex_geometry=false;let mut alignment=32u32;
    for _ in 0..metadata_count{
        let key=r.blackchpok_string(BLACKCHPOK_MAX_KEY)?;
        retained=retained.checked_add(key.len().checked_mul(2).ok_or_else(blackchpok_invalid)?).and_then(|n|n.checked_add(128)).ok_or_else(blackchpok_invalid)?;
        if retained>BLACKCHPOK_MAX_RETAINED||key.is_empty()||key.chars().any(|c|c.is_control())||!keys.insert(key.clone()){return Err(blackchpok_invalid());}
        let kind=r.blackchpok_u32()?;
        if key=="general.architecture" {
            if kind!=8{return Err(blackchpok_invalid());}
            let arch=r.blackchpok_string(64)?;
            if arch.is_empty()||!arch.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-'){return Err(blackchpok_invalid());}
            architecture=Some(arch);
        }else if key=="general.alignment"{
            if kind!=4{return Err(blackchpok_invalid());}
            alignment=r.blackchpok_u32()?;
            if !alignment.is_power_of_two()||alignment>1<<20{return Err(blackchpok_invalid());}
        }else if blackchpok_wanted_numeric(&key){
            if let Some(n)=r.blackchpok_unsigned(kind)?{
                if n==0 && (key.ends_with(".attention.key_length")||key.ends_with(".attention.value_length")){complex_geometry=true;}
                numeric.insert(key,n);
            }else{complex_geometry=true;}
        }else{
            if key.contains("sliding_window")||key.contains(".ssm.")||key.contains(".attention.kv_lora_rank"){
                complex_geometry=true;
            }
            r.blackchpok_skip_value(kind)?;
        }
    }
    let architecture=architecture.ok_or_else(blackchpok_invalid)?;
    let positive=|suffix:&str|numeric.get(&format!("{architecture}.{suffix}")).and_then(|n|u32::try_from(*n).ok()).filter(|n|*n>0);
    let file_type=numeric.get("general.file_type").copied();
    let split_count=numeric.get("split.count").and_then(|n|u32::try_from(*n).ok()).filter(|n|*n>0);
    for suffix in ["attention.key_length","attention.value_length","expert_count","expert_used_count"]{
        if numeric.get(&format!("{architecture}.{suffix}")).is_some_and(|n|*n>u64::from(u32::MAX)){complex_geometry=true;}
    }
    Ok(BlackChpokModelMetadata{file_bytes,version,tensor_count,metadata_count,file_type,split_count,complex_geometry,alignment,
        layers:positive("block_count"),context_length:positive("context_length"),embedding_length:positive("embedding_length"),
        heads:positive("attention.head_count"),kv_heads:positive("attention.head_count_kv"),
        key_length:positive("attention.key_length"),value_length:positive("attention.value_length"),
        experts:positive("expert_count"),experts_used:positive("expert_used_count"),architecture})
}
/// Exact on-disk tensor payload sizes for the admitted GGML storage types.
/// Keep this conservative subset synchronized with the existing Python
/// reference and upstream ggml.h/ggml-common.h. Unknown/new types fail closed.
fn blackchpok_tensor_block(kind:u32)->Option<(u64,u64)>{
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
pub struct BlackChpokTensorLayout {
    pub metadata:BlackChpokModelMetadata,
    pub data_start:u64,
    /// Sum of actual tensor payload lengths (not file size or resident RAM).
    pub tensor_data_bytes:u64,
    /// Includes alignment gaps between tensors.
    pub data_span_bytes:u64,
    pub storage_type_counts:BTreeMap<u32,u64>,
    /// Payload matched by the reviewed CPU expert override pattern only.
    pub expert_tensor_bytes:u64,
}
fn blackchpok_expert_tensor_name(name:&str)->bool{
    // Match exactly the unanchored C adapter regex, without trusting
    // architecture names, filenames or arbitrary user-supplied patterns.
    ["up","down","gate","gate_up"].iter().any(|part|
        name.contains(&format!(".ffn_{part}_exps"))||name.contains(&format!(".ffn_{part}_chexps")))
}
fn blackchpok_tensor_directory<R:Read>(r:&mut BlackChpokReader<R>,meta:BlackChpokModelMetadata)->io::Result<BlackChpokTensorLayout>{
    let alignment=u64::from(meta.alignment);
    let mut names=BTreeSet::new();let mut spans=Vec::new();let mut retained=0usize;
    let mut type_counts=BTreeMap::new();let mut payload=0u64;let mut expert_tensor_bytes=0u64;
    for _ in 0..meta.tensor_count{
        let name=r.blackchpok_string(BLACKCHPOK_MAX_KEY)?;
        // Budget names and per-entry bookkeeping, not just UTF-8 payload.
        retained=retained.checked_add(name.len()).and_then(|n|n.checked_add(128)).ok_or_else(blackchpok_invalid)?;
        let expert=blackchpok_expert_tensor_name(&name);
        if retained>BLACKCHPOK_MAX_RETAINED||name.is_empty()||name.chars().any(|c|c.is_control())||!names.insert(name){return Err(blackchpok_invalid());}
        let rank=r.blackchpok_u32()?;if !(1..=4).contains(&rank){return Err(blackchpok_invalid());}
        let first=r.blackchpok_u64()?;if first==0||first>i64::MAX as u64{return Err(blackchpok_invalid());}
        let mut elements=first;
        for _ in 1..rank{
            let dim=r.blackchpok_u64()?;
            if dim==0||dim>i64::MAX as u64{return Err(blackchpok_invalid());}
            elements=elements.checked_mul(dim).filter(|n|*n<=i64::MAX as u64).ok_or_else(blackchpok_invalid)?;
        }
        let kind=r.blackchpok_u32()?;let offset=r.blackchpok_u64()?;
        let (block,bytes)=blackchpok_tensor_block(kind).ok_or_else(||io::Error::new(io::ErrorKind::Unsupported,"Unsupported GGML tensor storage type"))?;
        if first%block!=0||offset%alignment!=0{return Err(blackchpok_invalid());}
        let length=(elements/block).checked_mul(bytes).ok_or_else(blackchpok_invalid)?;
        let end=offset.checked_add(length).filter(|n|*n<=meta.file_bytes).ok_or_else(blackchpok_invalid)?;
        payload=payload.checked_add(length).ok_or_else(blackchpok_invalid)?;
        if expert{expert_tensor_bytes=expert_tensor_bytes.checked_add(length).ok_or_else(blackchpok_invalid)?;}
        *type_counts.entry(kind).or_insert(0u64)+=1;
        spans.push((offset,end));
    }
    let pos=meta.file_bytes.min(BLACKCHPOK_MAX_META)-r.left;
    let data_start=pos.checked_add(alignment-1).map(|n|n&!(alignment-1)).filter(|n|*n<=meta.file_bytes).ok_or_else(blackchpok_invalid)?;
    let available=meta.file_bytes-data_start;
    spans.sort_unstable();
    let mut previous_end=0;
    for (start,end) in spans{
        if start<previous_end||end>available{return Err(blackchpok_invalid());}
        previous_end=end;
    }
    Ok(BlackChpokTensorLayout{metadata:meta,data_start,tensor_data_bytes:payload,data_span_bytes:previous_end,storage_type_counts:type_counts,expert_tensor_bytes})
}
/// Checks header and directory extents against the supplied file size, but
/// deliberately does not read weight bytes or authenticate model contents.
pub fn blackchpok_read_layout<R:Read>(input:R,file_bytes:u64)->io::Result<BlackChpokTensorLayout>{
    let mut r=BlackChpokReader{r:input,left:file_bytes.min(BLACKCHPOK_MAX_META),items:0,skip_large:None};
    let meta=blackchpok_read_header(&mut r,file_bytes)?;
    blackchpok_tensor_directory(&mut r,meta)
}
/// Explicit trusted local regular file, never a model-selected path. No writes
/// or mmap. Best-effort length/mtime check, not a cryptographic identity proof.
/// Does not protect against hostile concurrent replacement of a trusted path.
// The inspected regular file's actual length bounds every seek, with the
// existing before/opened/after modification fence. This is not a content hash.
// No model weights or private cache bytes are written.
fn blackchpok_file_reader(r:BufReader<&mut File>,size:u64)->BlackChpokReader<BufReader<&mut File>>{
    BlackChpokReader{r,left:size.min(BLACKCHPOK_MAX_META),items:0,skip_large:Some(|r,n|{
        r.seek_relative(i64::try_from(n).map_err(|_|blackchpok_invalid())?)
    })}
}
pub fn blackchpok_inspect(path:&Path)->io::Result<BlackChpokModelMetadata>{
    blackchpok_inspect_with(path,|r,size|blackchpok_read_header(&mut blackchpok_file_reader(r,size),size))
}
fn blackchpok_buffered_layout(r:BufReader<&mut File>,size:u64)->io::Result<BlackChpokTensorLayout>{
    let mut r=blackchpok_file_reader(r,size);
    let meta=blackchpok_read_header(&mut r,size)?;
    blackchpok_tensor_directory(&mut r,meta)
}
pub fn blackchpok_inspect_layout(path:&Path)->io::Result<BlackChpokTensorLayout>{
    blackchpok_inspect_with(path,blackchpok_buffered_layout)
}
/// Parse the retained verified file, never reopen a path for geometry.
/// The owner of the handle must validate its exact revision around this
/// call. Preserve the bounded seek optimization for large metadata arrays.
pub(crate) fn blackchpok_inspect_open_layout(file:&mut File,size:u64)->io::Result<BlackChpokTensorLayout>{
    use std::io::{Seek,SeekFrom};
    file.seek(SeekFrom::Start(0))?;
    let result=blackchpok_buffered_layout(BufReader::new(&mut *file),size);
    file.seek(SeekFrom::Start(0))?;
    result
}
fn blackchpok_inspect_with<T>(path:&Path,read:impl FnOnce(BufReader<&mut File>,u64)->io::Result<T>)->io::Result<T>{
    let before=std::fs::symlink_metadata(path)?;
    if !before.is_file()||before.file_type().is_symlink(){return Err(blackchpok_invalid());}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if before.file_attributes()&0x400!=0{return Err(blackchpok_invalid());}
    }
    // Explicit user-selected path, not a model-proposed path. Reject
    // observed final links and nonregular files before opening; use
    // native no-follow/nonblocking flags to fence common replacement races.
    let mut options=std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os="linux")]{
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x20000|0x800);
    }
    #[cfg(target_os="macos")]{
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x100|0x4);
    }
    #[cfg(windows)]{
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000).share_mode(1);
    }
    let mut f=options.open(path)?;
    let opened=f.metadata()?;
    if !opened.is_file()||!blackchpok_same_metadata(&before,&opened)?{return Err(blackchpok_invalid());}
    let out=read(BufReader::new(&mut f),opened.len())?;
    let after=f.metadata()?;
    if !blackchpok_same_metadata(&opened,&after)?
        ||!blackchpok_same_metadata(&opened,&std::fs::symlink_metadata(path)?)?{return Err(blackchpok_invalid());}
    Ok(out)
}
// Best-effort identity/change fence, not a cryptographic artifact hash
// or a hostile-path sandbox. Directory ancestry is caller-trusted.
fn blackchpok_same_metadata(a:&std::fs::Metadata,b:&std::fs::Metadata)->io::Result<bool>{
    if !a.is_file()||!b.is_file()||a.file_type().is_symlink()||b.file_type().is_symlink()
        ||a.len()!=b.len()||a.modified()?!=b.modified()?{return Ok(false);}
    #[cfg(unix)]{
        use std::os::unix::fs::MetadataExt;
        return Ok((a.dev(),a.ino(),a.ctime(),a.ctime_nsec(),a.nlink())==
            (b.dev(),b.ino(),b.ctime(),b.ctime_nsec(),b.nlink()));
    }
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        return Ok(a.file_attributes()&0x400==0&&b.file_attributes()&0x400==0
            &&a.creation_time()==b.creation_time()&&a.file_attributes()==b.file_attributes());
    }
    #[cfg(not(any(unix,windows)))]{Ok(false)}
}
#[cfg(test)]
pub(crate) mod blackchpok_tests{
    use super::*;
    fn blackchpok_strval(out:&mut Vec<u8>,s:&str){out.extend((s.len() as u64).to_le_bytes());out.extend(s.as_bytes());}
    fn blackchpok_field(out:&mut Vec<u8>,key:&str,kind:u32){blackchpok_strval(out,key);out.extend(kind.to_le_bytes());}
    fn blackchpok_fixture()->Vec<u8>{
        let mut b=b"GGUF".to_vec();b.extend(3u32.to_le_bytes());b.extend(1u64.to_le_bytes());b.extend(8u64.to_le_bytes());
        for (k,v) in [("qwen2.block_count",48u32),("qwen2.context_length",32768),("qwen2.embedding_length",5120),("qwen2.attention.head_count",40),("qwen2.attention.head_count_kv",8),("general.file_type",15)]{
            blackchpok_field(&mut b,k,4);b.extend(v.to_le_bytes());
        }
        blackchpok_field(&mut b,"tokenizer.ggml.tokens",9);b.extend(8u32.to_le_bytes());b.extend(2u64.to_le_bytes());blackchpok_strval(&mut b,"abc");blackchpok_strval(&mut b,"їжак");
        blackchpok_field(&mut b,"general.architecture",8);blackchpok_strval(&mut b,"qwen2");b
    }
    fn blackchpok_tensor(out:&mut Vec<u8>,name:&str,kind:u32,dims:&[u64],offset:u64){
        blackchpok_strval(out,name);out.extend((dims.len() as u32).to_le_bytes());
        for dim in dims{out.extend(dim.to_le_bytes());}out.extend(kind.to_le_bytes());out.extend(offset.to_le_bytes());
    }
    fn blackchpok_layout_fixture(second_offset:u64,second_kind:u32,first_dim:u64,second_name:&str)->Vec<u8>{
        let mut b=blackchpok_fixture();b[8..16].copy_from_slice(&2u64.to_le_bytes());
        blackchpok_tensor(&mut b,"first",16,&[first_dim,2],0); // IQ2_XXS: 2*66 bytes at width 256
        blackchpok_tensor(&mut b,second_name,second_kind,&[256],second_offset);
        b.resize((b.len()+31)&!31,0);b.resize(b.len()+512,0);b
    }
    pub(crate) fn blackchpok_review_fixture_bytes()->Vec<u8>{
        blackchpok_layout_fixture(160,18,256,"second")
    }
    #[test]
    fn blackchpok_large_metadata_skip_avoids_copying_payload_and_preserves_result(){
        use std::io::{Cursor,Seek,SeekFrom};
        struct BlackChpokCounted{inner:Cursor<Vec<u8>>,read_bytes:usize}
        impl Read for BlackChpokCounted{
            fn read(&mut self,b:&mut [u8])->io::Result<usize>{
                let n=self.inner.read(b)?;self.read_bytes+=n;Ok(n)
            }
        }
        let mut b=blackchpok_fixture();b[16..24].copy_from_slice(&9u64.to_le_bytes());
        blackchpok_field(&mut b,"unused.large.array",9);
        b.extend(0u32.to_le_bytes());b.extend((1024u64*1024).to_le_bytes());
        b.resize(b.len()+1024*1024,0);
        let size=b.len() as u64;
        let plain=blackchpok_read_metadata(b.as_slice(),size).unwrap();
        let mut r=BlackChpokReader{r:BlackChpokCounted{inner:Cursor::new(b.clone()),read_bytes:0},
            left:size,items:0,skip_large:Some(|r,n|{
                r.inner.seek(SeekFrom::Current(n as i64))?;Ok(())
            })};
        assert_eq!(blackchpok_read_header(&mut r,size).unwrap(),plain);
        assert_eq!(r.left,0);
        assert!(r.r.read_bytes<4096);
        assert!(blackchpok_read_metadata(&b[..b.len()-1],size).is_err());
        // A physical file shorter than the declared array is refused by
        // the actual file-length bound, even in seek mode.
        let mut r=BlackChpokReader{r:BlackChpokCounted{inner:Cursor::new(b[..b.len()-1].to_vec()),read_bytes:0},
            left:size-1,items:0,skip_large:Some(|r,n|{r.inner.seek(SeekFrom::Current(n as i64))?;Ok(())})};
        assert!(blackchpok_read_header(&mut r,size-1).is_err());
    }
    #[test]
    fn blackchpok_tensor_extents_and_iq_storage_counts_without_reading_weights(){
        let b=blackchpok_layout_fixture(160,18,256,"second"); // IQ3_XXS: 98 bytes
        let out=blackchpok_read_layout(b.as_slice(),b.len() as u64).unwrap();
        assert_eq!(out.tensor_data_bytes,230);
        assert_eq!(out.data_span_bytes,258);
        assert_eq!(out.data_start%32,0);
        assert_eq!(out.storage_type_counts.get(&16),Some(&1));
        assert_eq!(out.storage_type_counts.get(&18),Some(&1));
        // The reader needs only the directory; payload extents are checked
        // against the actual opened file's metadata, not loaded in RAM.
        assert_eq!(blackchpok_read_layout(&b[..out.data_start as usize],b.len() as u64).unwrap(),out);
        assert!(blackchpok_read_layout(b.as_slice(),out.data_start+257).is_err());
        for bad in [blackchpok_layout_fixture(128,18,256,"second"),blackchpok_layout_fixture(161,18,256,"second"),
                    blackchpok_layout_fixture(160,18,255,"second"),blackchpok_layout_fixture(160,999,256,"second"),
                    blackchpok_layout_fixture(160,18,256,"first"),blackchpok_layout_fixture(160,18,u64::MAX,"second")]{
            assert!(blackchpok_read_layout(bad.as_slice(),bad.len() as u64).is_err());
        }
        let mut b=blackchpok_fixture();b[16..24].copy_from_slice(&9u64.to_le_bytes());
        blackchpok_field(&mut b,"general.alignment",4);b.extend(3u32.to_le_bytes());
        assert!(blackchpok_read_metadata(b.as_slice(),b.len() as u64).is_err());
    }
    #[test]
    fn blackchpok_inspect_regular_file_preserves_bytes(){
        use std::{io::Write,sync::atomic::{AtomicU64,Ordering}};
        static BLACKCHPOK_TEST_SEQ:AtomicU64=AtomicU64::new(0);
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_gguf_{}_{}",
            std::process::id(),BLACKCHPOK_TEST_SEQ.fetch_add(1,Ordering::Relaxed)));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokTemp(std::path::PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let temp=BlackChpokTemp(root);
        let file=temp.0.join("model.gguf");
        let bytes=blackchpok_layout_fixture(160,18,256,"second");
        let mut handle=std::fs::OpenOptions::new().write(true).create_new(true).open(&file).unwrap();
        handle.write_all(&bytes).unwrap();
        drop(handle);
        let layout=blackchpok_inspect_layout(&file).unwrap();
        assert_eq!(layout.tensor_data_bytes,230);
        let pin=crate::blackchpok_os_sha256::blackchpok_hex_sha256(
            crate::blackchpok_os_sha256::blackchpok_sha256_bytes(&bytes).unwrap());
        let mut verified=crate::blackchpok_runtime_bundle::blackchpok_verify_model(&file,&pin).unwrap();
        assert_eq!(verified.blackchpok_inspect_layout().unwrap(),layout);
        assert_eq!(verified.blackchpok_inspect_layout().unwrap(),layout);
        #[cfg(unix)]{
            // Same file length, different exact content; the retained
            // verified revision must not authorize a fresh inspection.
            let mut changed=bytes.clone();
            let end=changed.len()-1;changed[end]^=1;
            std::fs::write(&file,&changed).unwrap();
            assert!(verified.blackchpok_inspect_layout().is_err());
            std::fs::write(&file,&bytes).unwrap();
            assert!(verified.blackchpok_inspect_layout().is_err());
        }
        drop(verified);
        assert_eq!(std::fs::read(&file).unwrap(),bytes);
        assert!(blackchpok_inspect_layout(&temp.0).is_err());
        #[cfg(unix)]{
            let link=temp.0.join("link.gguf");
            std::os::unix::fs::symlink(&file,&link).unwrap();
            assert!(blackchpok_inspect_layout(&link).is_err());
        }
    }
    #[test]
    fn blackchpok_metadata_and_gqa_without_loading_tensors(){
        let b=blackchpok_fixture();let m=blackchpok_read_metadata(b.as_slice(),b.len() as u64).unwrap();
        assert_eq!((m.layers,m.context_length,m.file_type),(Some(48),Some(32768),Some(15)));
        assert_eq!(m.blackchpok_uniform_kv_shape(1),Some(BlackChpokKvShape{layers:48,key_width:1024,value_width:1024,slots:1}));
        assert!(m.blackchpok_uniform_kv_shape(0).is_none());
        let mut moe=m.clone();moe.experts=Some(8);assert!(moe.blackchpok_uniform_kv_shape(1).is_none());
        let mut hybrid=m.clone();hybrid.complex_geometry=true;assert!(hybrid.blackchpok_uniform_kv_shape(1).is_none());
        for n in 0..b.len(){assert!(blackchpok_read_metadata(&b[..n],n as u64).is_err());}
    }
    #[test]
    fn blackchpok_malformed_header_counts_and_duplicate_keys_fail_closed(){
        let b=blackchpok_fixture();let mut bad=b.clone();bad[4]=1;
        assert!(blackchpok_read_metadata(bad.as_slice(),bad.len() as u64).is_err());
        let mut bad=b.clone();bad[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(blackchpok_read_metadata(bad.as_slice(),bad.len() as u64).is_err());
        let mut bad=b.clone();bad[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(blackchpok_read_metadata(bad.as_slice(),bad.len() as u64).is_err());
        let mut bad=b.clone();bad[16..24].copy_from_slice(&9u64.to_le_bytes());
        blackchpok_field(&mut bad,"general.file_type",4);bad.extend(1u32.to_le_bytes());
        assert!(blackchpok_read_metadata(bad.as_slice(),bad.len() as u64).is_err());
    }
    #[test]
    fn blackchpok_nonuniform_metadata_disables_scalar_estimate(){
        let mut b=blackchpok_fixture();b[16..24].copy_from_slice(&9u64.to_le_bytes());
        blackchpok_field(&mut b,"qwen2.attention.sliding_window",4);b.extend(4096u32.to_le_bytes());
        let m=blackchpok_read_metadata(b.as_slice(),b.len() as u64).unwrap();
        assert!(m.blackchpok_uniform_kv_shape(1).is_none());
    }

#[test]
fn blackchpok_expert_bytes_use_exact_override_names_and_checked_tensor_lengths(){
    let b=blackchpok_layout_fixture(160,18,256,"blk.0.ffn_gate_up_exps.weight");
    let layout=blackchpok_read_layout(b.as_slice(),b.len() as u64).unwrap();
    assert_eq!(layout.expert_tensor_bytes,98);
    assert!(blackchpok_expert_tensor_name("blk.9.ffn_down_chexps.weight"));
    assert!(!blackchpok_expert_tensor_name("blk.9.ffn_down.weight"));
}

}


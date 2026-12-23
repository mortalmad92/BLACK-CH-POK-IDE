//! Private inert draft store for a pinned local migration pass.
//! No generated code is executed, compiled, copied into the product, or
//! counted as an accepted migration. The checksum detects accidental
//! corruption only; this is a cooperative trusted-profile store.
#![forbid(unsafe_code)]
use crate::{native_migration::Source,native_local_model::Completion,
    native_queue::{WriterLease,plain_file,checksum},native_durable::sync_directory};
use std::{fs::{self,File,OpenOptions},io::{self,Read,Write},path::{Path,PathBuf}};

const MAX_MANIFEST:usize=64*1024*1024;
const MAX_DRAFT:usize=4*1024*1024;
fn invalid()->io::Error{io::Error::new(io::ErrorKind::InvalidData,"Migration draft evidence invalid or incomplete")}
fn oid(s:&str)->bool{matches!(s.len(),40|64)&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
pub(crate) fn blackchpok_write_new(path:&Path,data:&[u8])->io::Result<()>{
    let mut opts=OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut f=opts.open(path)?;f.write_all(data)?;f.sync_all()?;drop(f);
    sync_directory(path.parent().ok_or_else(invalid)?)
}
pub(crate) fn blackchpok_read(path:&Path,max:usize)->io::Result<Option<Vec<u8>>>{
    if !plain_file(path)?{return Ok(None);}
    let mut bytes=Vec::new();File::open(path)?.take(max as u64+1).read_to_end(&mut bytes)?;
    if bytes.len()>max{return Err(invalid());}Ok(Some(bytes))
}
fn directory(path:&Path)->io::Result<()>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_dir()||m.file_type().is_symlink(){return Err(invalid());}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes()&0x400!=0{return Err(invalid());}
    }
    Ok(())
}
fn create_directory(path:&Path)->io::Result<()>{
    let mut builder=fs::DirBuilder::new();
    #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
    match builder.create(path){
        Ok(())=>sync_directory(path.parent().ok_or_else(invalid)?)?,
        Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>(),
        Err(e)=>return Err(e),
    }
    directory(path)
}
/// A bounded independent screen, never full semantic acceptance.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Screen{Unsupported,Pending,Passed,Failed}
fn screen_state(receipt:&crate::native_migration_compiler::Receipt)->io::Result<Screen>{
    use crate::native_migration_compiler::State;
    match receipt.state{State::Compiled=>Ok(Screen::Passed),State::Failed=>Ok(Screen::Failed),State::Blocked=>Err(invalid())}
}
fn screen_probe(source:&Source,code:&str)->Option<String>{
    crate::native_migration_contract::probe_source(&source.path,&source.blob,code)
}
/// Read-only handoff validation against the trusted exact Git inventory.
/// Does not trust a manifest alone or authenticate claimed compiler execution.
/// Never executes the exported code or follows manifest-supplied paths.
pub fn blackchpok_verify_handoff(path:&Path,revision:&str,sources:&[Source],image:&str)->io::Result<usize>{
    use crate::native_migration_compiler::{Receipt,State};
    if !oid(revision)||sources.is_empty()||!image.strip_prefix("sha256:").is_some_and(|s|s.len()==64&&oid(s)){return Err(invalid());}
    directory(path)?;
    let mut expected_inventory=format!("BC-DRAFTS-1\n{revision}\n");
    for s in sources{
        if !oid(&s.blob)||s.blob.len()!=revision.len()||s.path.is_empty()||s.path.chars().any(char::is_control){return Err(invalid());}
        expected_inventory.push_str(&format!("{}\t{}\n",s.blob,s.path));
        if expected_inventory.len()>MAX_MANIFEST{return Err(invalid());}
    }
    if read(&path.join("inventory.tsv"),MAX_MANIFEST)?.as_deref()!=Some(expected_inventory.as_bytes()){return Err(invalid());}
    let bytes=read(&path.join("handoff.tsv"),MAX_MANIFEST)?.ok_or_else(invalid)?;
    let manifest=std::str::from_utf8(&bytes).map_err(|_|invalid())?;
    // V1 retains inert .rs.txt names; V2 exports real Rust source files.
    // Both versions carry metadata-only evidence and zero acceptance.
    let (body,extension,screened,prefixed)=if let Some(body)=manifest.strip_prefix(&format!("BC-LOCAL-HANDOFF-4\n{image}\n")){
        (body,"rs",true,true)
    }else if let Some(body)=manifest.strip_prefix(&format!("BC-LOCAL-HANDOFF-3\n{image}\n")){
        (body,"rs",true,false)
    }else if let Some(body)=manifest.strip_prefix(&format!("BC-LOCAL-HANDOFF-2\n{image}\n")){
        (body,"rs",false,false)
    }else{(manifest.strip_prefix(&format!("BC-LOCAL-HANDOFF-1\n{image}\n")).ok_or_else(invalid)?,"rs.txt",false,false)};
    let mut lines=body.strip_suffix('\n').ok_or_else(invalid)?.split('\n');
    let mut count=0usize;
    let mut previous=None;
    let mut expected=std::collections::BTreeSet::from(["inventory.tsv".to_owned(),"handoff.tsv".to_owned()]);
    loop{
        let row=lines.next().ok_or_else(invalid)?;
        if row.starts_with("COMPLETE\t"){
            if row!=format!("COMPLETE\t{count}\taccepted=0")||lines.next().is_some(){return Err(invalid());}
            break;
        }
        let parts:Vec<_>=row.split('\t').collect();
        if parts.len()!=if screened{7}else{6}{return Err(invalid());}
        let index=parts[0].parse::<usize>().map_err(|_|invalid())?;
        let s=sources.get(index).ok_or_else(invalid)?;
        if index.to_string()!=parts[0]||previous.is_some_and(|p|p>=index)||parts[1]!=s.blob||parts[2]!=s.path{return Err(invalid());}
        let attempt=parts[4].parse::<u64>().map_err(|_|invalid())?;
        if attempt.to_string()!=parts[4]{return Err(invalid());}
        let name=if prefixed{format!("blackchpok_{index:06}_{}.rs",s.blob)}else{format!("{index:06}-{}.{extension}",s.blob)};
        if parts[5]!=name{return Err(invalid());}
        let receipt_name=format!("{name}.receipt");
        let raw=read(&path.join(&name),MAX_DRAFT)?.ok_or_else(invalid)?;
        let code=std::str::from_utf8(&raw).map_err(|_|invalid())?;
        if code.trim().is_empty()||code.contains('\0'){return Err(invalid());}
        let receipt=read(&path.join(&receipt_name),65536)?.ok_or_else(invalid)?;
        let decoded=Receipt::decode(&receipt,code,image).map_err(|_|invalid())?;
        if decoded.state!=State::Compiled||decoded.sha256!=parts[3]{return Err(invalid());}
        if screened{
            let probe=screen_probe(s,code);
            match (parts[6],probe){
                ("Unsupported",None)|("Pending",Some(_))=>(),
                (status @ ("Passed"|"Failed"),Some(probe))=>{
                    let name=format!("{name}.contract");
                    let bytes=read(&path.join(&name),65536)?.ok_or_else(invalid)?;
                    let r=Receipt::decode(&bytes,&probe,image).map_err(|_|invalid())?;
                    if format!("{:?}",screen_state(&r)?)!=status{return Err(invalid());}
                    expected.insert(name);
                },
                _=>return Err(invalid()),
            }
        }
        expected.insert(name);expected.insert(receipt_name);
        previous=Some(index);count+=1;
    }
    // Reject unexpected entries (including subdirectories) rather than
    // accidentally treating extra local data as part of a shareable handoff.
    for entry in fs::read_dir(path)?{
        let name=entry?.file_name().into_string().map_err(|_|invalid())?;
        if !expected.remove(&name){return Err(invalid());}
    }
    if !expected.is_empty(){return Err(invalid());}
    Ok(count)
}
/// An audit of one immutable review export, not of an entire product.
/// Counts refer to candidate rows; originals and repair alternatives are
/// deliberately separate. No source or model text enters this report.
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct BlackchpokReviewAudit {
    pub originals:usize,
    pub repairs:usize,
    pub compiled:usize,
    pub failed:usize,
    pub unchecked:usize,
    pub held:usize,
    pub stub_candidates:usize,
    pub missing_candidates:usize,
    pub diagnostics:std::collections::BTreeMap<String,usize>,
    // Separate compiler state from advisory lexical review. In particular,
    // a compiled candidate may still contain a serious review finding.
    pub findings:std::collections::BTreeMap<&'static str,BlackchpokReviewFindingCounts>,
}

#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct BlackchpokReviewFindingCounts {
    pub compiled:usize,
    pub failed:usize,
    pub unchecked:usize,
}

/// Read every exported candidate against the pinned Python inventory and
/// actual original source, using the same receipt and static-review logic
/// as migration. No writer lease, compilation, model call or acceptance.
/// No partial report is returned if an entry or its evidence is invalid.
pub fn blackchpok_audit_review(path:&Path,revision:&str,sources:&[Source],image:&str,
    mut source_text:impl FnMut(&Source)->io::Result<String>)->io::Result<BlackchpokReviewAudit>{
    use crate::native_migration_compiler::{Receipt,State,sha256};
    use crate::native_migration_contract::ReviewFinding;
    Store::inventory_record(revision,sources)?;
    if !image.strip_prefix("sha256:").is_some_and(|s|s.len()==64&&oid(s)){return Err(invalid());}
    directory(path)?;
    let manifest=read(&path.join("blackchpok_review.tsv"),MAX_MANIFEST)?.ok_or_else(invalid)?;
    let body=std::str::from_utf8(&manifest).map_err(|_|invalid())?
        .strip_prefix(&format!("BC-LOCAL-REVIEW-1\n{revision}\n{image}\n")).ok_or_else(invalid)?
        .strip_suffix('\n').ok_or_else(invalid)?;
    let mut lines=body.split('\n');
    let mut expected=std::collections::BTreeSet::from(["blackchpok_review.tsv".to_owned()]);
    let mut report=BlackchpokReviewAudit::default();
    let mut previous:Option<(usize,bool,bool)>=None; // slot, root failed, repair seen
    let mut total=0usize;
    loop{
        let row=lines.next().ok_or_else(invalid)?;
        let fields=row.split('\t').collect::<Vec<_>>();
        if fields.first()==Some(&"COMPLETE"){
            if fields.len()!=4||fields[1]!=(report.originals+report.repairs).to_string()
                ||fields[3]!="accepted=0"||lines.next().is_some(){return Err(invalid());}
            let held=fields[2].strip_prefix("held=").ok_or_else(invalid)?;
            report.held=held.parse::<usize>().map_err(|_|invalid())?;
            if held!=report.held.to_string(){return Err(invalid());}
            break;
        }
        if fields.len()!=6{return Err(invalid());}
        let index=fields[0].parse::<usize>().map_err(|_|invalid())?;
        let source=sources.get(index).ok_or_else(invalid)?;
        if fields[0]!=index.to_string()||fields[1]!=source.blob||fields[2]!=source.path{return Err(invalid());}
        let root_name=format!("blackchpok_{index:06}_{}",source.blob);
        let original_name=format!("{root_name}.rs");
        let is_repair=fields[5]!=original_name;
        if is_repair{
            let prefix=format!("{root_name}_repair_");
            let suffix=fields[5].strip_prefix(&prefix).and_then(|s|s.strip_suffix(".rs")).ok_or_else(invalid)?;
            let attempt=suffix.parse::<u64>().map_err(|_|invalid())?;
            if attempt==0||suffix!=attempt.to_string()||previous!=Some((index,true,false)){
                return Err(invalid());
            }
            previous=Some((index,true,true));
        }else{
            if previous.is_some_and(|(i,_,_)|i>=index){return Err(invalid());}
            previous=Some((index,fields[4]=="metadata-failed",false));
        }
        let name=fields[5];
        if !expected.insert(name.to_owned()){return Err(invalid());}
        let raw=read(&path.join(name),MAX_DRAFT)?.ok_or_else(invalid)?;
        let code=std::str::from_utf8(&raw).map_err(|_|invalid())?;
        if raw.is_empty()||code.contains('\0')||sha256(&raw)!=fields[3]{return Err(invalid());}
        total=total.checked_add(raw.len()).ok_or_else(invalid)?;
        match fields[4]{
            "unchecked" if !is_repair=>report.unchecked+=1,
            status @ ("metadata-compiled"|"metadata-failed")=>{
                let receipt_name=format!("{name}.receipt");
                if !expected.insert(receipt_name.clone()){return Err(invalid());}
                let bytes=read(&path.join(receipt_name),65536)?.ok_or_else(invalid)?;
                total=total.checked_add(bytes.len()).ok_or_else(invalid)?;
                let receipt=Receipt::decode(&bytes,code,image).map_err(|_|invalid())?;
                match (status,receipt.state){
                    ("metadata-compiled",State::Compiled)=>report.compiled+=1,
                    ("metadata-failed",State::Failed)=>report.failed+=1,
                    _=>return Err(invalid()),
                }
                // Count a diagnostic at most once per candidate.
                for diagnostic in receipt.codes.into_iter().collect::<std::collections::BTreeSet<_>>(){
                    *report.diagnostics.entry(diagnostic).or_default()+=1;
                }
            },
            _=>return Err(invalid()),
        }
        if total>64*1024*1024{return Err(invalid());}
        let python=source_text(source)?;
        if python.len()>1024*1024{return Err(invalid());}
        // Recheck the actual callback bytes, not just the manifest path.
        let blob=if source.blob.len()==40{
            crate::native_public_migration::git_blob(python.as_bytes())
        }else{
            let mut object=format!("blob {}\0",python.len()).into_bytes();
            object.extend_from_slice(python.as_bytes());
            sha256(&object)
        };
        if blob!=source.blob{return Err(invalid());}
        let findings=crate::native_migration_contract::static_findings(&python,code);
        if findings.contains(&ReviewFinding::Stub){report.stub_candidates+=1;}
        if findings.contains(&ReviewFinding::Missing){report.missing_candidates+=1;}
        // Preserve every family of the existing Python-derived static
        // reviewer. Aggregate only fixed labels, never paths or raw code.
        for finding in findings{
            let key=match finding{
                ReviewFinding::Stub=>"stub",
                ReviewFinding::Unsafe=>"unsafe",
                ReviewFinding::Platform=>"platform",
                ReviewFinding::Panic=>"panic",
                ReviewFinding::Missing=>"missing",
                ReviewFinding::IncompleteSource=>"incomplete-source",
            };
            let counts=report.findings.entry(key).or_default();
            match fields[4]{
                "metadata-compiled"=>counts.compiled+=1,
                "metadata-failed"=>counts.failed+=1,
                "unchecked"=>counts.unchecked+=1,
                _=>return Err(invalid()),
            }
        }
        if is_repair{report.repairs+=1;}else{report.originals+=1;}
    }
    for entry in fs::read_dir(path)?{
        let name=entry?.file_name().into_string().map_err(|_|invalid())?;
        if !expected.remove(&name){return Err(invalid());}
    }
    if !expected.is_empty(){return Err(invalid());}
    Ok(report)
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Status{Pending,VerifiedDraft,ReviewRequired}
fn blackchpok_original_paths(root:&Path,index:usize,s:&Source)->(PathBuf,PathBuf,PathBuf){
    let base=format!("{index:06}-{}",s.blob);
    (root.join(format!("{base}.pending")),root.join(format!("{base}.rs.txt")),root.join(format!("{base}.receipt")))
}
fn blackchpok_original_identity(s:&Source)->String{format!("BC-DRAFT-1\n{}\t{}\n",s.blob,s.path)}
// Use the same verifier for the writer and a concurrent read-only reviewer.
// Never re-read the candidate bytes after validating the receipt.
fn blackchpok_read_original(root:&Path,index:usize,s:&Source)->io::Result<(Status,Option<Vec<u8>>)>{
    let (pending,draft,receipt)=blackchpok_original_paths(root,index,s);
    let identity=blackchpok_original_identity(s);
    let p=read(&pending,32768)?;
    let d=read(&draft,MAX_DRAFT)?;
    let r=read(&receipt,65536)?;
    let held=||Ok((Status::ReviewRequired,None));
    match (p,d,r){
        (None,None,None)=>Ok((if plain_file(&pending.with_extension("original-generated"))?{Status::ReviewRequired}else{Status::Pending},None)),
        (Some(p),Some(d),Some(r))=>{
            if p!=identity.as_bytes(){return held();}
            let prefix=format!("{identity}{}\t{:016x}\t",d.len(),checksum(&d));
            let Ok(receipt)=std::str::from_utf8(&r)else{return held();};
            let Some(tail)=receipt.strip_prefix(&prefix).and_then(|t|t.strip_suffix('\n'))else{return held();};
            let parts:Vec<_>=tail.split('\t').collect();
            let valid=parts.len()==3&&parts.iter().all(|x|x.parse::<u32>().ok().is_some_and(|n|n>0))
                &&parts[1].parse::<u32>().unwrap()<=parts[2].parse::<u32>().unwrap();
            if valid&&!d.is_empty(){Ok((Status::VerifiedDraft,Some(d)))}else{held()}
        },
        _=>held(),
    }
}
/// Both the writer and the read-only reviewer use the same immutable
/// repair proof decoder. A partly written candidate grants no authority.
fn blackchpok_read_repair_proof(intent:&Path,draft:&Path,evidence:&Path,identity:&str,image:&str)
    ->io::Result<(Status,Option<(Vec<u8>,crate::native_migration_compiler::Receipt)>)>{
    use crate::native_migration_compiler::{Receipt,State,sha256};
    let held=||Ok((Status::ReviewRequired,None));
    match (read(intent,65536)?,read(draft,MAX_DRAFT)?,read(evidence,65536)?){
        (None,None,None)=>Ok((Status::Pending,None)),
        (Some(i),Some(d),Some(r))=>{
            if i!=identity.as_bytes(){return held();}
            let Ok(text)=std::str::from_utf8(&d)else{return held();};
            let prefix=format!("{identity}{}\t{}\n",d.len(),sha256(&d));
            let Some(raw)=r.strip_prefix(prefix.as_bytes())else{return held();};
            match Receipt::decode(raw,text,image){
                Ok(r) if r.state!=State::Blocked=>Ok((Status::VerifiedDraft,Some((d,r)))),
                _=>held(),
            }
        },
        _=>held(),
    }
}
fn blackchpok_repair_paths(base:&Path,attempt:u64)->io::Result<(PathBuf,PathBuf,PathBuf)>{
    if attempt==0{return Err(invalid());}
    Ok((base.with_extension(format!("repair-{attempt}.pending")),
        base.with_extension(format!("repair-{attempt}.rs.txt")),
        base.with_extension(format!("repair-{attempt}.receipt"))))
}
fn blackchpok_repair_identity(receipt:&crate::native_migration_compiler::Receipt,attempt:u64)->io::Result<String>{
    if attempt==0||receipt.state!=crate::native_migration_compiler::State::Failed{return Err(invalid());}
    Ok(format!("BC-REPAIR-1\n{}{}\n",receipt.encode(),attempt))
}
fn blackchpok_repair_attempts(root:&Path,base:&Path)->io::Result<Vec<u64>>{
    blackchpok_repair_attempts_with_suffix(root,base,".receipt")
}
fn blackchpok_repair_prefix(base:&Path)->io::Result<String>{
    let (_,_,example)=blackchpok_repair_paths(base,1)?;
    let name=example.file_name().and_then(|s|s.to_str()).ok_or_else(invalid)?;
    Ok(name.strip_suffix("1.receipt").ok_or_else(invalid)?.to_owned())
}
fn blackchpok_attempt_number(raw:&str)->Option<u64>{
    let n=raw.parse::<u64>().ok()?;
    (n!=0&&n.to_string()==raw).then_some(n)
}
fn blackchpok_repair_attempts_with_suffix(root:&Path,base:&Path,suffix:&str)->io::Result<Vec<u64>>{
    let prefix=blackchpok_repair_prefix(base)?;
    let mut rows=Vec::new();
    for entry in fs::read_dir(root)?{
        let entry=entry?;let name=entry.file_name();
        let Some(name)=name.to_str()else{continue;};
        let Some(n)=name.strip_prefix(prefix.as_str()).and_then(|s|s.strip_suffix(suffix)).and_then(blackchpok_attempt_number)else{continue;};
        rows.push(n);
    }
    rows.sort_unstable();Ok(rows)
}
/// A transient filename index for inventory-wide readers. No file bytes,
/// permissions or receipt validity are inferred from directory entries.
/// A concurrently published receipt can be picked up on the next scan;
/// each selected entry must still pass the original exact proof reader.
struct BlackchpokRepairIndex(std::collections::BTreeMap<String,Vec<u64>>);
impl BlackchpokRepairIndex{
    fn blackchpok_scan(root:&Path,image_id:&str)->io::Result<Self>{
        let mut rows=std::collections::BTreeMap::<String,Vec<u64>>::new();
        let expected=format!(".compile-{image_id}");
        for entry in fs::read_dir(root)?{
            let entry=entry?;
            let name=entry.file_name();
            let Some(name)=name.to_str()else{continue;};
            let Some((stem,raw))=name.rsplit_once(".repair-")else{continue;};
            if !stem.ends_with(&expected){continue;}
            let Some(n)=raw.strip_suffix(".receipt").and_then(blackchpok_attempt_number)else{continue;};
            rows.entry(format!("{stem}.repair-")).or_default().push(n);
        }
        for attempts in rows.values_mut(){attempts.sort_unstable();}
        Ok(Self(rows))
    }
    fn blackchpok_attempts(&self,base:&Path)->io::Result<&[u64]>{
        let prefix=blackchpok_repair_prefix(base)?;
        Ok(self.0.get(&prefix).map(Vec::as_slice).unwrap_or(&[]))
    }
}
/// Prefer the same earliest compiled alternative as the writer; otherwise
/// send the latest fully evidenced failed repair for independent diagnosis.
/// A malformed or torn repair never displaces a valid original.
fn blackchpok_review_repair(index:&BlackchpokRepairIndex,base:&Path,original:&crate::native_migration_compiler::Receipt,image:&str)
    ->io::Result<Option<(u64,Vec<u8>,crate::native_migration_compiler::Receipt)>>{
    use crate::native_migration_compiler::State;
    if original.state!=State::Failed{return Ok(None);}
    let mut failed=None;
    for &attempt in index.blackchpok_attempts(base)?{
        let (intent,draft,evidence)=blackchpok_repair_paths(base,attempt)?;
        let identity=blackchpok_repair_identity(original,attempt)?;
        let proof=match blackchpok_read_repair_proof(&intent,&draft,&evidence,&identity,image){
            Ok((Status::VerifiedDraft,Some(proof)))=>proof,
            Ok(_)=>continue,
            Err(e) if matches!(e.kind(),io::ErrorKind::InvalidData|io::ErrorKind::NotFound)=>continue,
            Err(e)=>return Err(e),
        };
        let (bytes,receipt)=proof;
        if receipt.state==State::Compiled{return Ok(Some((attempt,bytes,receipt)));}
        failed=Some((attempt,bytes,receipt));
    }
    Ok(failed)
}
/// Shared read-only lesson projection for both Supervisor and trusted local
/// agent hosts. All metadata and oracle evidence is decoded against exact
/// bytes in the same pinned inventory and compiler image. No new storage.
fn blackchpok_verified_repair_experience(root:&Path,sources:&[Source],current:Option<usize>,image:&str)->io::Result<Vec<String>>{
    use crate::native_migration_compiler::{Receipt,State,sha256};
    let id=image.strip_prefix("sha256:").filter(|s|s.len()==64&&oid(s)).ok_or_else(invalid)?;
    if current.is_some_and(|n|n>=sources.len()){return Err(invalid());}
    let mut learned=std::collections::BTreeSet::new();
    let repairs=BlackchpokRepairIndex::blackchpok_scan(root,id)?;
    for (index,source) in sources.iter().enumerate(){
        if current==Some(index)||crate::native_migration_contract::cases(&source.path,&source.blob).is_none(){continue;}
        let verified=(||->io::Result<Vec<String>>{
            let (status,bytes)=blackchpok_read_original(root,index,source)?;
            if status!=Status::VerifiedDraft{return Ok(vec![]);}
            let original=String::from_utf8(bytes.ok_or_else(invalid)?).map_err(|_|invalid())?;
            let (_,draft,_)=blackchpok_original_paths(root,index,source);
            let base=draft.with_extension(format!("compile-{id}.receipt"));
            let Some(raw)=read(&base,65536)?else{return Ok(vec![]);};
            let failed=Receipt::decode(&raw,&original,image).map_err(|_|invalid())?;
            if failed.state!=State::Failed{return Ok(vec![]);}
            // Keep each failed observation bound to its candidate digest.
            // A later pass for identical bytes is not a distinct repair.
            let mut observations=vec![(failed.sha256.clone(),failed.codes.clone())];
            // Select the same earliest compiled alternative used by export.
            // Every contributing earlier receipt must be fully verified.
            for &attempt in repairs.blackchpok_attempts(&base)?{
                let (intent,draft,evidence)=blackchpok_repair_paths(&base,attempt)?;
                let identity=blackchpok_repair_identity(&failed,attempt)?;
                let (_,proof)=blackchpok_read_repair_proof(&intent,&draft,&evidence,&identity,image)?;
                let (bytes,meta)=proof.ok_or_else(invalid)?;
                if meta.state==State::Failed{
                    observations.push((meta.sha256,meta.codes));continue;
                }
                if meta.state!=State::Compiled||meta.sha256==failed.sha256{return Ok(vec![]);}
                let candidate=String::from_utf8(bytes).map_err(|_|invalid())?;
                let Some(probe)=screen_probe(source,&candidate)else{return Ok(vec![]);};
                let probe_path=root.join(format!("contract-{id}-{}.receipt",sha256(probe.as_bytes())));
                let Some(raw)=read(&probe_path,65536)?else{return Ok(vec![]);};
                let screen=Receipt::decode(&raw,&probe,image).map_err(|_|invalid())?;
                let winner_digest=match screen.state{
                    State::Compiled=>Some(meta.sha256),
                    State::Failed=>crate::native_migration_contract::winner(root,image,&source.path,&source.blob,&candidate)?
                        .map(|(_,receipt,_)|receipt.sha256)
                        .filter(|digest|digest!=&meta.sha256&&digest!=&failed.sha256),
                    State::Blocked=>None,
                };
                let Some(winner_digest)=winner_digest else{return Ok(vec![]);};
                // Python migration_lessons requires a DIFFERENT candidate
                // for each failed observation, not merely a different root.
                return Ok(observations.into_iter().filter(|(digest,_)|digest!=&winner_digest)
                    .flat_map(|(_,codes)|codes)
                    .filter(|code|crate::native_migration_knowledge::blackchpok_repair_lesson(code).is_some())
                    .collect());
            }
            Ok(vec![])
        })();
        match verified{
            Ok(codes)=>learned.extend(codes),
            Err(e) if matches!(e.kind(),io::ErrorKind::InvalidData|io::ErrorKind::NotFound)=>continue,
            Err(e)=>return Err(e),
        }
    }
    Ok(learned.into_iter().collect())
}
/// Local review snapshot, including failed original candidates. No writer
/// lease acquisition, source execution, network action or acceptance credit.
/// Trusted caller supplies the exact Git inventory, not a profile manifest.
/// This remains a cooperative trusted-profile read, not a hostile-FS sandbox.
fn blackchpok_round_path(root:&Path,image:&str)->io::Result<PathBuf>{
        let id=image.strip_prefix("sha256:").filter(|s|s.len()==64&&oid(s)).ok_or_else(invalid)?;
        Ok(root.join(format!("round-{id}.checkpoint")))
    }
fn blackchpok_round_record(root:&Path,image:&str,attempt:u64)->io::Result<String>{
        let revision=root.file_name().and_then(|n|n.to_str()).and_then(|n|n.strip_prefix("native-drafts-")).filter(|s|oid(s)).ok_or_else(invalid)?;
        if attempt==0{return Err(invalid());}
        let body=format!("BC-MIGRATION-ROUND-1\n{revision}\n{image}\n{attempt}\n");
        Ok(format!("{body}{}\n",crate::native_migration_compiler::sha256(body.as_bytes())))
    }
fn blackchpok_read_round(root:&Path,image:&str)->io::Result<Option<u64>>{
        let Some(raw)=read(&blackchpok_round_path(root,image)?,1024)?else{return Ok(None);};
        let text=std::str::from_utf8(&raw).map_err(|_|invalid())?;
        let attempt=text.lines().nth(3).and_then(|s|s.parse::<u64>().ok()).ok_or_else(invalid)?;
        if blackchpok_round_record(root,image,attempt)?.as_bytes()!=raw.as_slice(){return Err(invalid());}
        Ok(Some(attempt))
    }
fn blackchpok_focus_record(root:&Path,sources:&[Source],image:&str,attempt:u64,(slot,turn):(usize,u8))->io::Result<String>{
    if !(1..=5).contains(&turn){return Err(invalid());}
    let source=sources.get(slot).ok_or_else(invalid)?;
    let body=format!("{}BC-MIGRATION-FOCUS-1\n{slot}\t{turn}\n{}",blackchpok_round_record(root,image,attempt)?,blackchpok_original_identity(source));
    Ok(format!("{body}{}\n",crate::native_migration_compiler::sha256(body.as_bytes())))
}
fn blackchpok_read_focus(root:&Path,sources:&[Source],image:&str,attempt:u64,path:&Path)->io::Result<Option<(usize,u8)>>{
    let Some(raw)=read(path,65536)?else{return Ok(None);};
    let text=std::str::from_utf8(&raw).map_err(|_|invalid())?;
    let (slot,turn)=text.lines().nth(6).and_then(|s|s.split_once('\t')).ok_or_else(invalid)?;
    let focus=(slot.parse::<usize>().map_err(|_|invalid())?,turn.parse::<u8>().map_err(|_|invalid())?);
    if blackchpok_focus_record(root,sources,image,attempt,focus)?.as_bytes()!=raw.as_slice(){return Err(invalid());}
    Ok(Some(focus))
}
pub struct BlackchpokReviewReader{root:PathBuf,revision:String,sources:Vec<Source>}
impl BlackchpokReviewReader{
    pub fn blackchpok_open(profile:&Path,revision:&str,sources:&[Source])->io::Result<Self>{
        let manifest=Store::inventory_record(revision,sources)?;
        let profile=fs::canonicalize(profile)?;directory(&profile)?;
        let root=profile.join(format!("native-drafts-{revision}"));directory(&root)?;
        if read(&root.join("inventory.tsv"),MAX_MANIFEST)?.as_deref()!=Some(manifest.as_slice()){return Err(invalid());}
        Ok(Self{root,revision:revision.to_owned(),sources:sources.to_vec()})
    }
    /// Read the current committed focus without acquiring a writer lease.
    /// Ignore a next-attempt intent until the round cursor commits it.
    /// A racing cursor change returns no priority, never a guessed slot.
    pub fn blackchpok_current_focus(&self,image:&str)->io::Result<Option<usize>>{
        let Some(attempt)=blackchpok_read_round(&self.root,image)?else{return Ok(None);};
        let id=image.strip_prefix("sha256:").filter(|s|s.len()==64&&oid(s)).ok_or_else(invalid)?;
        let path=self.root.join(format!("blackchpok_focus-{id}-{attempt}.checkpoint"));
        let focus=blackchpok_read_focus(&self.root,&self.sources,image,attempt,&path)?;
        if blackchpok_read_round(&self.root,image)?!=Some(attempt){return Ok(None);}
        Ok(focus.map(|(slot,_)|slot))
    }
    /// Trusted local host only. Scope matches the canonical profile used
    /// by the reader and the agent. Return only fixed diagnostic codes, not
    /// paths, source, receipts, or a new memory/permission grant.
    pub(crate) fn blackchpok_agent_repair_experience(&self,profile:&Path,image:&str)->io::Result<Vec<String>>{
        if self.root.parent()!=Some(fs::canonicalize(profile)?.as_path()){return Err(invalid());}
        let expected=Store::inventory_record(&self.revision,&self.sources)?;
        if read(&self.root.join("inventory.tsv"),MAX_MANIFEST)?.as_deref()!=Some(expected.as_slice()){return Err(invalid());}
        blackchpok_verified_repair_experience(&self.root,&self.sources,None,image)
    }
    /// Export inert .rs files for independent review, not product integration.
    /// A new private directory is exclusively created; only a final manifest
    /// proves completion. A torn receipt/candidate is held, not retried here.
    pub fn blackchpok_export(&self,image:&str,name:&str)->io::Result<(PathBuf,usize,usize)>{
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let id=image.strip_prefix("sha256:").filter(|s|s.len()==64&&oid(s)).ok_or_else(invalid)?;
        if name.is_empty()||name.len()>64||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){return Err(invalid());}
        let dest=self.root.join(format!("blackchpok_review-{name}"));
        let mut builder=fs::DirBuilder::new();
        #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
        builder.create(&dest)?;sync_directory(&self.root)?;
        let mut manifest=format!("BC-LOCAL-REVIEW-1\n{}\n{image}\n",self.revision);
        let mut count=0usize;let mut held=0usize;
        let mut total=0usize;
        let repairs=BlackchpokRepairIndex::blackchpok_scan(&self.root,id)?;
        for (index,source) in self.sources.iter().enumerate(){
            let (status,bytes)=match blackchpok_read_original(&self.root,index,source){
                Ok(v)=>v,Err(e) if matches!(e.kind(),io::ErrorKind::InvalidData|io::ErrorKind::NotFound)=>{held+=1;continue;},
                Err(e)=>return Err(e),
            };
            if status==Status::Pending{continue;}
            let Some(bytes)=bytes else{held+=1;continue;};
            let Ok(code)=std::str::from_utf8(&bytes)else{held+=1;continue;};
            if code.contains('\0'){held+=1;continue;}
            let (_,draft,_)=blackchpok_original_paths(&self.root,index,source);
            let receipt_path=draft.with_extension(format!("compile-{id}.receipt"));
            let receipt=match read(&receipt_path,65536){
                Ok(Some(raw))=>match Receipt::decode(&raw,code,image){
                    Ok(r) if r.state!=State::Blocked=>Some(r),
                    _=>{held+=1;continue;},
                },
                Ok(None)=>None,
                Err(e) if matches!(e.kind(),io::ErrorKind::InvalidData|io::ErrorKind::NotFound)=>{held+=1;continue;},
                Err(e)=>return Err(e),
            };
            let state=match receipt.as_ref().map(|r|r.state){Some(State::Compiled)=>"metadata-compiled",Some(State::Failed)=>"metadata-failed",_=>"unchecked"};
            let encoded=receipt.as_ref().map(|r|r.encode());
            let next=total.saturating_add(bytes.len()).saturating_add(encoded.as_ref().map_or(0,|r|r.len()));
            if next>64*1024*1024{held+=1;continue;}
            total=next;
            let filename=format!("blackchpok_{index:06}_{}.rs",source.blob);
            let digest=sha256(&bytes);
            write_new(&dest.join(&filename),&bytes)?;
            if let Some(raw)=encoded{write_new(&dest.join(format!("{filename}.receipt")),raw.as_bytes())?;}
            manifest.push_str(&format!("{index}\t{}\t{}\t{digest}\t{state}\t{filename}\n",source.blob,source.path));
            count+=1;
            if let Some(original)=receipt.as_ref(){
                if let Some((attempt,repair,proof))=blackchpok_review_repair(&repairs,&receipt_path,original,image)?{
                    let encoded=proof.encode();
                    let next=total.saturating_add(repair.len()).saturating_add(encoded.len());
                    if next<=64*1024*1024{
                        total=next;
                        let filename=format!("blackchpok_{index:06}_{}_repair_{attempt}.rs",source.blob);
                        let state=if proof.state==State::Compiled{"metadata-compiled"}else{"metadata-failed"};
                        let digest=sha256(&repair);
                        write_new(&dest.join(&filename),&repair)?;
                        write_new(&dest.join(format!("{filename}.receipt")),encoded.as_bytes())?;
                        manifest.push_str(&format!("{index}\t{}\t{}\t{digest}\t{state}\t{filename}\n",source.blob,source.path));
                        count+=1;
                    }else{held+=1;}
                }
            }
            if manifest.len()>MAX_MANIFEST{return Err(invalid());}
        }
        manifest.push_str(&format!("COMPLETE\t{count}\theld={held}\taccepted=0\n"));
        write_new(&dest.join("blackchpok_review.tsv"),manifest.as_bytes())?;
        Ok((dest,count,held))
    }
}

pub struct Store{root:PathBuf,sources:Vec<Source>,_lease:std::sync::Arc<WriterLease>}
impl Store{
    /// The trusted caller validates the pinned Git revision and blob list.
    /// A different inventory for the same revision is a hard error.
    pub fn open(profile:&Path,revision:&str,sources:&[Source])->io::Result<Self>{
        if !oid(revision)||sources.is_empty(){return Err(invalid());}
        let profile=fs::canonicalize(profile)?;directory(&profile)?;
        let _lease=std::sync::Arc::new(WriterLease::acquire_named(&profile,"native-migration-drafts.writer")?);
        let root=profile.join(format!("native-drafts-{revision}"));create_directory(&root)?;
        let manifest=Self::inventory_record(revision,sources)?;
        let path=root.join("inventory.tsv");
        match read(&path,MAX_MANIFEST)?{
            Some(existing) if existing!=manifest=>return Err(invalid()),
            Some(_)=>(),
            None=>{
                // Do not attach a new inventory to an orphaned nonempty run.
                if fs::read_dir(&root)?.next().is_some(){return Err(invalid());}
                write_new(&path,&manifest)?;
            }
        }
        Ok(Self{root,sources:sources.to_vec(),_lease})
    }
    fn inventory_record(revision:&str,sources:&[Source])->io::Result<Vec<u8>>{
        if !oid(revision)||sources.is_empty(){return Err(invalid());}
        let mut manifest=format!("BC-DRAFTS-1\n{revision}\n").into_bytes();
        let mut previous=None;
        for s in sources{
            if !oid(&s.blob)||s.blob.len()!=revision.len()||s.path.is_empty()
                ||s.path.chars().any(char::is_control)||!s.path.ends_with(".py")
                ||previous.is_some_and(|p:&str|p>=s.path.as_str()){return Err(invalid());}
            previous=Some(s.path.as_str());
            manifest.extend_from_slice(format!("{}\t{}\n",s.blob,s.path).as_bytes());
            if manifest.len()>MAX_MANIFEST{return Err(invalid());}
        }
        Ok(manifest)
    }
    /// Read a prior Git-validated inventory under the current exclusive lease.
    /// Import inert originals and complete chunks only, never acceptance or
    /// compiler/repair receipts from a different revision.
    pub fn reuse_originals_from(&self,revision:&str,sources:&[Source],
        source:impl Fn(&Source)->io::Result<String>,stop:impl Fn()->bool)->io::Result<(usize,usize,usize)>{
        let root=self.root.parent().ok_or_else(invalid)?.join(format!("native-drafts-{revision}"));
        let inventory=Self::inventory_record(revision,sources)?;
        if root==self.root{return Ok((0,0,0));}
        directory(&root)?;
        if read(&root.join("inventory.tsv"),MAX_MANIFEST)?.as_deref()!=Some(inventory.as_slice()){return Err(invalid());}
        let prior=Self{root,sources:sources.to_vec(),_lease:self._lease.clone()};
        let mut counts=(0,0,0);
        for (i,s) in self.sources.iter().enumerate(){
            if stop(){break;}
            let Ok(j)=prior.sources.binary_search_by(|old|old.path.as_str().cmp(s.path.as_str()))else{continue;};
            if prior.sources[j].blob!=s.blob{continue;}
            let status=self.status(i)?;
            if status==Status::VerifiedDraft||status==Status::ReviewRequired&&!self.retryable_intent(i)?{continue;}
            let candidate=(||->io::Result<_>{
                if prior.status(j)?==Status::VerifiedDraft{
                    let text=prior.verified_draft(j)?;
                    let (_,_,receipt)=prior.paths(j)?;
                    let raw=read(&receipt,65536)?.ok_or_else(invalid)?;
                    let receipt=std::str::from_utf8(&raw).map_err(|_|invalid())?;
                    let prefix=format!("{}{}\t{:016x}\t",prior.identity(j)?,text.len(),checksum(text.as_bytes()));
                    let tokens=receipt.strip_prefix(&prefix).and_then(|t|t.strip_suffix('\n')).ok_or_else(invalid)?
                        .split('\t').map(|n|n.parse::<u32>()).collect::<Result<Vec<_>,_>>().map_err(|_|invalid())?;
                    if tokens.len()!=3{return Err(invalid());}
                    let result=Completion{text,prompt_tokens:tokens[0],generated_tokens:tokens[1],output_budget:tokens[2]};
                    if let Some(record)=read(&prior.original_generated_path(j)?,MAX_DRAFT+65536)?{
                        if record.as_slice()!=prior.original_generation_record(j,&result)?.as_bytes(){return Err(invalid());}
                    }
                    return Ok((Some(result),None));
                }
                if !prior.retryable_intent(j)?||!prior.chunk_started(j)?{return Ok((None,None));}
                let text=source(s)?;
                let parts=prior.verified_chunk_ranges(j,&text)?;
                let mut saved=Vec::new();
                for (ordinal,range) in parts.into_iter().enumerate(){
                    if let Some(c)=prior.load_chunk(j,ordinal,&text[range.clone()])?{saved.push((ordinal,range,c));}
                }
                Ok((None,Some((text,saved))))
            })();
            let (original,parts)=match candidate{
                Ok(v)=>v,
                Err(e) if matches!(e.kind(),io::ErrorKind::InvalidData|io::ErrorKind::NotFound)=>{counts.2+=1;continue;},
                Err(e)=>return Err(e),
            };
            if let Some(result)=original{
                if status==Status::Pending{self.begin(i)?;}
                self.finish(i,&result)?;
                counts.0+=1;
            }else if let Some((text,saved))=parts{
                if saved.is_empty(){continue;}
                if status==Status::Pending{self.begin(i)?;}
                self.ensure_chunk_plan(i,&text)?;
                for (ordinal,range,result) in saved{
                    let part=&text[range];
                    if self.load_chunk(i,ordinal,part)?.is_none(){
                        self.save_chunk(i,ordinal,part,&result)?;
                        counts.1+=1;
                    }
                }
            }
        }
        Ok(counts)
    }
    fn round_path(&self,image:&str)->io::Result<PathBuf>{blackchpok_round_path(&self.root,image)}
    fn round_record(&self,image:&str,attempt:u64)->io::Result<String>{blackchpok_round_record(&self.root,image,attempt)}
    fn read_round(&self,image:&str)->io::Result<Option<u64>>{blackchpok_read_round(&self.root,image)}
    /// Only the existing exclusive Store writer may advance the cursor.
    /// Flush a new record before atomic same-directory replacement.
    fn write_round(&self,image:&str,attempt:u64)->io::Result<()>{
        let path=self.round_path(image)?;
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|_|invalid())?.as_nanos();
        let temp=self.root.join(format!(".round-{}-{stamp}.tmp",std::process::id()));
        write_new(&temp,self.round_record(image,attempt)?.as_bytes())?;
        crate::native_durable::publish_replace(&temp,&path)?;
        sync_directory(&self.root)?;
        if self.read_round(image)?!=Some(attempt){return Err(invalid());}
        Ok(())
    }
    /// Resume the same interrupted round, rather than restarting attempt 1.
    /// A legacy store without a checkpoint starts at the explicit floor.
    pub fn resume_round(&self,image:&str,initial:u64)->io::Result<u64>{
        if initial==0{return Err(invalid());}
        if let Some(saved)=self.read_round(image)?{return Ok(saved);}
        self.write_round(image,initial)?;Ok(initial)
    }
    /// Advance only after the caller completed the current sweep.
    pub fn advance_round(&self,image:&str,completed:u64)->io::Result<u64>{
        if self.read_round(image)?!=Some(completed){return Err(invalid());}
        let next=completed.checked_add(1).ok_or_else(invalid)?;
        self.write_round(image,next)?;Ok(next)
    }
    /// Durable file focus bound to the existing revision, image and attempt.
    /// A next-attempt intent is published BEFORE the round cursor advances.
    /// If interrupted between the two writes, the old cursor remains valid.
    pub fn blackchpok_focus_for_attempt(&self,image:&str,attempt:u64,proposed:(usize,u8))->io::Result<(usize,u8)>{
        self.blackchpok_focus_for_attempt_with(image,attempt,||Ok(proposed))
    }
    /// A valid durable cursor is authoritative. Only evaluate the initial
    /// inventory/repair search if no checkpoint exists. A corrupt cursor
    /// must fail closed before evaluating or publishing a new proposal.
    pub fn blackchpok_focus_for_attempt_with<E:From<io::Error>>(&self,image:&str,attempt:u64,
        propose:impl FnOnce()->Result<(usize,u8),E>)->Result<(usize,u8),E>{
        let id=image.strip_prefix("sha256:").filter(|s|s.len()==64&&oid(s)).ok_or_else(invalid)?;
        let path=self.root.join(format!("blackchpok_focus-{id}-{attempt}.checkpoint"));
        if let Some(focus)=blackchpok_read_focus(&self.root,&self.sources,image,attempt,&path)?{return Ok(focus);}
        let proposed=propose()?;
        let body=blackchpok_focus_record(&self.root,&self.sources,image,attempt,proposed)?;
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|invalid())?.as_nanos();
        let temp=self.root.join(format!(".blackchpok_focus-{}-{stamp}.tmp",std::process::id()));
        write_new(&temp,body.as_bytes())?;
        crate::native_durable::publish_replace(&temp,&path)?;
        sync_directory(&self.root)?;
        if read(&path,65536)?.as_deref()!=Some(body.as_bytes()){return Err(invalid().into());}
        Ok(proposed)
    }
    pub fn root(&self)->&Path{&self.root}
    pub fn sources(&self)->&[Source]{&self.sources}
    fn paths(&self,index:usize)->io::Result<(PathBuf,PathBuf,PathBuf)>{
        Ok(blackchpok_original_paths(&self.root,index,self.sources.get(index).ok_or_else(invalid)?))
    }
    fn identity(&self,index:usize)->io::Result<String>{
        Ok(blackchpok_original_identity(self.sources.get(index).ok_or_else(invalid)?))
    }
    pub fn status(&self,index:usize)->io::Result<Status>{
        blackchpok_read_original(&self.root,index,self.sources.get(index).ok_or_else(invalid)?).map(|(status,_)|status)
    }
    /// Exact stored draft only; validate and return the same read bytes.
    pub fn verified_draft(&self,index:usize)->io::Result<String>{
        let (status,bytes)=blackchpok_read_original(&self.root,index,self.sources.get(index).ok_or_else(invalid)?)?;
        if status!=Status::VerifiedDraft{return Err(invalid());}
        String::from_utf8(bytes.ok_or_else(invalid)?).map_err(|_|invalid())
    }
    fn compile_path(&self,index:usize,image:&str)->io::Result<PathBuf>{
        let (_,draft,_)=self.paths(index)?;
        let id=image.strip_prefix("sha256:").ok_or_else(invalid)?;
        if id.len()!=64||!id.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err(invalid());}
        Ok(draft.with_extension(format!("compile-{id}.receipt")))
    }
    /// Separate namespace: a linked trial can never satisfy compile_receipt.
    pub(crate) fn interface_path(&self,index:usize,image:&str,snapshot:&str)->io::Result<PathBuf>{
        let key=crate::native_migration_compiler::sha256(format!("{image}\n{snapshot}").as_bytes());
        let (_,draft,_)=self.paths(index)?;
        Ok(draft.with_extension(format!("interface-{key}.receipt")))
    }
    pub fn compile_receipt(&self,index:usize,image:&str)->io::Result<Option<crate::native_migration_compiler::Receipt>>{
        let source=self.verified_draft(index)?;
        read(&self.compile_path(index,image)?,65536)?.map(|raw|
            crate::native_migration_compiler::Receipt::decode(&raw,&source,image).map_err(|_|invalid())).transpose()
    }
    pub fn save_compile_receipt(&self,index:usize,receipt:&crate::native_migration_compiler::Receipt)->io::Result<()>{
        use crate::native_migration_compiler::{Receipt,State};
        let source=self.verified_draft(index)?;
        if receipt.state==State::Blocked{return Err(invalid());}
        let raw=receipt.encode();
        Receipt::decode(raw.as_bytes(),&source,&receipt.image).map_err(|_|invalid())?;
        write_new(&self.compile_path(index,&receipt.image)?,raw.as_bytes())?;
        if self.compile_receipt(index,&receipt.image)?.as_ref()!=Some(receipt){return Err(invalid());}
        Ok(())
    }
    fn repair_paths(&self,index:usize,image:&str,attempt:u64)->io::Result<(PathBuf,PathBuf,PathBuf)>{
        blackchpok_repair_paths(&self.compile_path(index,image)?,attempt)
    }
    fn repair_identity(&self,index:usize,image:&str,attempt:u64)->io::Result<String>{
        blackchpok_repair_identity(&self.compile_receipt(index,image)?.ok_or_else(invalid)?,attempt)
    }
    /// A completed alternative is never an accepted replacement.
    pub fn repair_status(&self,index:usize,image:&str,attempt:u64)->io::Result<Status>{
        let identity=self.repair_identity(index,image,attempt)?;
        let (intent,draft,evidence)=self.repair_paths(index,image,attempt)?;
        Ok(blackchpok_read_repair_proof(&intent,&draft,&evidence,&identity,image)?.0)
    }
    pub fn repair_receipt(&self,index:usize,image:&str,attempt:u64)->io::Result<crate::native_migration_compiler::Receipt>{
        let identity=self.repair_identity(index,image,attempt)?;
        let (intent,draft,evidence)=self.repair_paths(index,image,attempt)?;
        blackchpok_read_repair_proof(&intent,&draft,&evidence,&identity,image)?.1.map(|(_,r)|r).ok_or_else(invalid)
    }
    /// Return only verified metadata-compiled bytes with the exact compiler
    /// receipt. Never export a draft just because it exists.
    pub fn compiled_candidate(&self,index:usize,image:&str)
        ->io::Result<Option<(String,crate::native_migration_compiler::Receipt,Option<u64>)>>{
        use crate::native_migration_compiler::{Receipt,State};
        if self.status(index)?!=Status::VerifiedDraft{return Ok(None);}
        let Some(original)=self.compile_receipt(index,image)? else{return Ok(None);};
        if original.state==State::Compiled{return Ok(Some((self.verified_draft(index)?,original,None)));}
        let Some(attempt)=self.compiled_repair(index,image)? else{return Ok(None);};
        let receipt=self.repair_receipt(index,image,attempt)?;
        let (_,draft,_)=self.repair_paths(index,image,attempt)?;
        let text=String::from_utf8(read(&draft,MAX_DRAFT)?.ok_or_else(invalid)?).map_err(|_|invalid())?;
        Receipt::decode(receipt.encode().as_bytes(),&text,image).map_err(|_|invalid())?;
        Ok(Some((text,receipt,Some(attempt))))
    }
    /// Read-only projection of verified durable evidence for the live map.
    /// No compilation, inference, acceptance or change to stored bytes.
    pub fn blackchpok_saved_file_stages(&self,index:usize,image:&str)
        ->io::Result<(Option<crate::native_migration_compiler::State>,Option<Screen>)>{
        use crate::native_migration_compiler::State;
        if self.status(index)?!=Status::VerifiedDraft{return Ok((None,None));}
        let Some(original)=self.compile_receipt(index,image)?else{return Ok((None,None));};
        let Some((mut code,_,_))=self.compiled_candidate(index,image)?else{return Ok((Some(original.state),None));};
        let source=self.sources.get(index).ok_or_else(invalid)?;
        if screen_probe(source,&code).is_some(){
            if let Some((fixed,_,_))=crate::native_migration_contract::winner(&self.root,image,&source.path,&source.blob,&code)?{
                code=fixed;
            }
        }
        let (screen,_)=self.screen_evidence(source,&code,image)?;
        Ok((Some(State::Compiled),Some(screen)))
    }
    fn screen_path(&self,image:&str,probe:&str)->io::Result<PathBuf>{
        use crate::native_migration_compiler::sha256;
        let image=image.strip_prefix("sha256:").filter(|s|s.len()==64&&oid(s)).ok_or_else(invalid)?;
        Ok(self.root.join(format!("contract-{image}-{}.receipt",sha256(probe.as_bytes()))))
    }
    fn screen_evidence(&self,source:&Source,code:&str,image:&str)->io::Result<(Screen,Option<Vec<u8>>)>{
        use crate::native_migration_compiler::Receipt;
        let Some(probe)=screen_probe(source,code)else{return Ok((Screen::Unsupported,None));};
        let Some(bytes)=read(&self.screen_path(image,&probe)?,65536)?else{return Ok((Screen::Pending,None));};
        let receipt=Receipt::decode(&bytes,&probe,image).map_err(|_|invalid())?;
        Ok((screen_state(&receipt)?,Some(bytes)))
    }
    /// Screen the exact compiled candidate with the reviewed oracle. The
    /// metadata compiler never executes candidate code. Cached evidence
    /// binds the combined probe bytes and image; the original is immutable.
    pub fn screen_compiled(&self,index:usize,compiler:&mut impl crate::native_migration_pipeline::Compiler)->io::Result<Option<Screen>>{
        use crate::native_migration_compiler::{Receipt,State,Error};
        let image=compiler.image().to_owned();
        let Some((code,_,_))=self.compiled_candidate(index,&image)?else{return Ok(None);};
        let source=self.sources.get(index).ok_or_else(invalid)?;
        let (status,_)=self.screen_evidence(source,&code,&image)?;
        if status!=Screen::Pending{return Ok(Some(status));}
        let probe=screen_probe(source,&code).ok_or_else(invalid)?;
        let r=match compiler.check(&probe){
            Ok(r) if r.state!=State::Blocked=>r,
            Ok(_)|Err(Error::Policy|Error::CandidateIncomplete)=>return Ok(Some(Screen::Pending)),
            Err(e)=>return Err(io::Error::other(format!("Contract compiler stopped: {e:?}"))),
        };
        let bytes=r.encode();
        Receipt::decode(bytes.as_bytes(),&probe,&image).map_err(|_|invalid())?;
        let target=self.screen_path(&image,&probe)?;
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|invalid())?.as_nanos();
        let temp=self.root.join(format!(".contract-{}-{stamp}.tmp",std::process::id()));
        write_new(&temp,bytes.as_bytes())?;
        // The Store owns the exclusive writer lease; live snapshots
        // only read. Refuse an existing destination before atomic rename.
        // No transient Unix hard link, which plain_file rejects.
        if plain_file(&target)?{return Err(invalid());}
        crate::native_durable::publish_replace(&temp,&target)?;
        sync_directory(&self.root)?;
        Ok(Some(self.screen_evidence(source,&code,&image)?.0))
    }
    /// Read source only for a verified compiled candidate with a stub marker.
    pub fn review_static(&self,index:usize,compiler:&mut impl crate::native_migration_pipeline::Compiler,
        model:&dyn crate::native_migration_pipeline::Model,stop:&impl Fn()->bool,
        source:impl FnOnce()->io::Result<String>)->io::Result<()>{
        let Some((code,meta,_))=self.compiled_candidate(index,compiler.image())?else{return Ok(());};
        if !crate::native_migration_contract::has_stub_marker(&code)||stop(){return Ok(());}
        let item=self.sources.get(index).ok_or_else(invalid)?;
        crate::native_migration_contract::review_compiled_trial(&self.root,&item.path,&item.blob,&source()?,&code,&meta,compiler,model,stop)
    }
    pub fn repair_screened(&self,index:usize,source:&str,compiler:&mut impl crate::native_migration_pipeline::Compiler,
        model:&dyn crate::native_migration_pipeline::Model,round:u64,stop:&impl Fn()->bool)->io::Result<Option<Screen>>{
        let Some((code,_,_))=self.compiled_candidate(index,compiler.image())?else{return Ok(None);};
        let s=self.sources.get(index).ok_or_else(invalid)?;
        crate::native_migration_contract::screen_round(&self.root,&s.path,&s.blob,source,&code,compiler,Some((model,round)),stop).map(Some)
    }
    /// Write an inert local handoff into a NEW directory within this private
    /// pinned-revision store. Manifest written last; incomplete exports remain
    /// inspectable but must not be consumed. No network or Git mutation.
    pub fn export_compiled(&self,image:&str,name:&str)->io::Result<(PathBuf,usize,usize)>{
        if name.is_empty()||name.len()>64||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){
            return Err(invalid());
        }
        let id=image.strip_prefix("sha256:").ok_or_else(invalid)?;
        if id.len()!=64||!id.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err(invalid());}
        let path=self.root.join(format!("handoff-{name}"));
        let mut builder=fs::DirBuilder::new();
        #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
        builder.create(&path)?;
        sync_directory(&self.root)?;
        let inventory=read(&self.root.join("inventory.tsv"),MAX_MANIFEST)?.ok_or_else(invalid)?;
        write_new(&path.join("inventory.tsv"),&inventory)?;
        let mut manifest=format!("BC-LOCAL-HANDOFF-4\n{image}\n");
        let mut count=0;let mut invalid_count=0;
        for (index,s) in self.sources.iter().enumerate(){
            let candidate=match self.compiled_candidate(index,image){
                Ok(c)=>c,
                Err(e) if e.kind()==io::ErrorKind::InvalidData=>{invalid_count+=1;continue;},
                Err(e)=>return Err(e),
            };
            if let Some((mut code,mut receipt,mut attempt))=candidate{
                if screen_probe(s,&code).is_some(){
                    match crate::native_migration_contract::winner(&self.root,image,&s.path,&s.blob,&code){
                        Ok(Some((fixed,r,round)))=>{code=fixed;receipt=r;attempt=Some(round);},
                        Ok(None)=>(),
                        Err(e) if e.kind()==io::ErrorKind::InvalidData=>{invalid_count+=1;continue;},
                        Err(e)=>return Err(e),
                    }
                }
                let (screen,evidence)=match self.screen_evidence(s,&code,image){
                    Ok(v)=>v,
                    Err(e) if e.kind()==io::ErrorKind::InvalidData=>{invalid_count+=1;continue;},
                    Err(e)=>return Err(e),
                };
                let filename=format!("blackchpok_{index:06}_{}.rs",s.blob);
                if let Some(bytes)=evidence{write_new(&path.join(format!("{filename}.contract")),&bytes)?;}
                write_new(&path.join(&filename),code.as_bytes())?;
                write_new(&path.join(format!("{filename}.receipt")),receipt.encode().as_bytes())?;
                manifest.push_str(&format!("{index}\t{}\t{}\t{}\t{}\t{}\t{screen:?}\n",s.blob,s.path,
                    receipt.sha256,attempt.unwrap_or(0),filename));
                if manifest.len()>MAX_MANIFEST{return Err(invalid());}
                count+=1;
            }
        }
        manifest.push_str(&format!("COMPLETE\t{count}\taccepted=0\n"));
        write_new(&path.join("handoff.tsv"),manifest.as_bytes())?;
        let revision=self.root.file_name().and_then(|n|n.to_str()).and_then(|n|n.strip_prefix("native-drafts-")).ok_or_else(invalid)?;
        if verify_handoff(&path,revision,&self.sources,image)?!=count{return Err(invalid());}
        Ok((path,count,invalid_count))
    }
    /// Look only at actually persisted repair receipts for this source and
    /// image. No iteration over a potentially enormous attempt number.
    pub fn compiled_repair(&self,index:usize,image:&str)->io::Result<Option<u64>>{
        use crate::native_migration_compiler::State;
        Ok(self.repair_receipts(index,image)?.into_iter()
            .filter(|(_,r)|r.state==State::Compiled).map(|(n,_)|n).min())
    }
    fn repair_receipts(&self,index:usize,image:&str)->io::Result<Vec<(u64,crate::native_migration_compiler::Receipt)>>{
        blackchpok_repair_attempts(&self.root,&self.compile_path(index,image)?)?.into_iter()
            .map(|attempt|Ok((attempt,self.repair_receipt(index,image,attempt)?))).collect()
    }
    /// Latest verified failed alternative is the next repair input. The
    /// original draft and its receipt remain the immutable lineage root.
    pub fn previous_failed_repair(&self,index:usize,image:&str,before:u64)
        ->io::Result<Option<(String,crate::native_migration_compiler::Receipt)>>{
        use crate::native_migration_compiler::State;
        let Some((attempt,receipt))=self.repair_receipts(index,image)?.into_iter()
            .rev().find(|(n,r)|*n<before&&r.state==State::Failed)else{return Ok(None);};
        let (_,draft,_)=self.repair_paths(index,image,attempt)?;
        let text=String::from_utf8(read(&draft,MAX_DRAFT)?.ok_or_else(invalid)?).map_err(|_|invalid())?;
        crate::native_migration_compiler::Receipt::decode(receipt.encode().as_bytes(),&text,image)
            .map_err(|_|invalid())?;
        Ok(Some((text,receipt)))
    }
    /// SR-07: Python partial_repair_improves retains strictly reduced
    /// diagnostic families as unfinished seeds. Compare only exact failed
    /// standalone receipts in this source/image lineage. No credit for
    /// equal/incomparable sets, syntax errors, capped codes or compilation.
    /// Latest remains the default unless a strictly better seed is known.
    pub(crate) fn blackchpok_better_failed_seed(&self,index:usize,image:&str,before:u64,
        python:&str,latest_text:&str,latest:&crate::native_migration_compiler::Receipt)
        ->io::Result<Option<(String,crate::native_migration_compiler::Receipt)>>{
        use crate::native_migration_compiler::{Receipt,State};
        let comparable=|r:&Receipt|r.state==State::Failed&&r.image==image&&
            !r.codes.is_empty()&&r.codes.len()<32&&
            r.locations.len()<16&&!r.locations.iter().any(|v|v.code=="syntax");
        if !comparable(latest){return Ok(None);}
        Receipt::decode(latest.encode().as_bytes(),latest_text,image).map_err(|_|invalid())?;
        // Python partial-repair retention is not merely an error-count
        // ranking. Reject newly introduced static review concerns before
        // preferring any older seed. This is still lexical triage, not
        // a functional oracle or acceptance decision.
        let (baseline,absent)=crate::native_migration_contract::blackchpok_static_review_snapshot(python,latest_text);
        let absent=absent.iter().map(String::as_str).collect::<std::collections::BTreeSet<_>>();
        let retains_review=|text:&str|{
            let (findings,names)=crate::native_migration_contract::blackchpok_static_review_snapshot(python,text);
            findings.iter().all(|finding|baseline.contains(finding))&&
                names.iter().all(|name|absent.contains(name.as_str()))
        };
        let improves=|candidate:&Receipt,current:&Receipt|comparable(candidate)&&
            candidate.sha256!=current.sha256&&candidate.codes.len()<current.codes.len()&&
            candidate.codes.iter().all(|code|current.codes.contains(code));
        let mut best:Option<(String,Receipt)>=None;
        for (attempt,r) in self.repair_receipts(index,image)?.into_iter().rev(){
            if attempt>=before||!improves(&r,best.as_ref().map_or(latest,|(_,r)|r)){continue;}
            let (_,path,_)=self.repair_paths(index,image,attempt)?;
            let text=String::from_utf8(read(&path,MAX_DRAFT)?.ok_or_else(invalid)?).map_err(|_|invalid())?;
            Receipt::decode(r.encode().as_bytes(),&text,image).map_err(|_|invalid())?;
            if retains_review(&text){best=Some((text,r));}
        }
        if let Some(r)=self.compile_receipt(index,image)?{
            if improves(&r,best.as_ref().map_or(latest,|(_,r)|r)){
                let text=self.verified_draft(index)?;
                Receipt::decode(r.encode().as_bytes(),&text,image).map_err(|_|invalid())?;
                if retains_review(&text){best=Some((text,r));}
            }
        }
        Ok(best)
    }
    /// Derive local cross-module lessons from the same immutable evidence
    /// used by the writer. Only a distinct compiled alternative with its
    /// own exact bounded oracle pass can establish a lesson. Reconstruct
    /// from existing receipts after restart, without a second memory store.
    pub(crate) fn blackchpok_repair_experience(&self,current:usize,image:&str)->io::Result<Vec<String>>{
        blackchpok_verified_repair_experience(&self.root,&self.sources,Some(current),image)
    }
    /// Exact previously failed bytes under the same immutable compiler
    /// image already have a receipt. Reusing it is not a new compilation.
    pub fn known_failure(&self,index:usize,image:&str,source:&str)
        ->io::Result<Option<crate::native_migration_compiler::Receipt>>{
        use crate::native_migration_compiler::{State,Receipt};
        if let Some(r)=self.compile_receipt(index,image)?{
            if r.state==State::Failed&&Receipt::decode(r.encode().as_bytes(),source,image).is_ok(){return Ok(Some(r));}
        }
        Ok(self.repair_receipts(index,image)?.into_iter().map(|(_,r)|r)
            .find(|r|r.state==State::Failed&&Receipt::decode(r.encode().as_bytes(),source,image).is_ok()))
    }
    /// Check a small ordered batch of deterministic compiler proposals
    /// against one snapshot of verified failure evidence. Avoid repeating
    /// the directory scan and receipt decoding for each suggestion.
    /// Exact candidate bytes, not diagnostic similarity, establish a hit.
    pub(crate) fn blackchpok_first_unfailed_proposal(&self,index:usize,image:&str,
        proposals:&[(usize,String)])->io::Result<Option<usize>>{
        use crate::native_migration_compiler::{Receipt,State,sha256};
        if proposals.is_empty(){return Ok(None);}
        if proposals.len()>4{return Err(invalid());}
        let root=self.compile_receipt(index,image)?;
        let history=self.repair_receipts(index,image)?;
        let mut failed:std::collections::BTreeMap<&str,Vec<&Receipt>>=std::collections::BTreeMap::new();
        for r in root.iter().chain(history.iter().map(|(_,r)|r)){
            if r.state==State::Failed{failed.entry(r.sha256.as_str()).or_default().push(r);}
        }
        for (ordinal,text) in proposals{
            let digest=sha256(text.as_bytes());
            let known=failed.get(digest.as_str()).is_some_and(|rows|rows.iter().any(|r|
                Receipt::decode(r.encode().as_bytes(),text,image).is_ok()));
            if !known{return Ok(Some(*ordinal));}
        }
        Ok(None)
    }
    pub fn begin_repair(&self,index:usize,image:&str,attempt:u64)->io::Result<()>{
        if self.repair_status(index,image,attempt)?!=Status::Pending{return Err(invalid());}
        let (intent,_,_)=self.repair_paths(index,image,attempt)?;
        write_new(&intent,self.repair_identity(index,image,attempt)?.as_bytes())
    }
    fn generated_path(&self,index:usize,image:&str,attempt:u64)->io::Result<PathBuf>{
        let (_,_,receipt)=self.repair_paths(index,image,attempt)?;
        Ok(receipt.with_extension("generated"))
    }
    /// A complete generation proof is separate from a compiler receipt.
    /// Old/partial attempts lacking this proof stay held. The real compiler
    /// must independently clear its environment/uncertain-effect fence.
    pub(crate) fn blackchpok_earlier_recoverable_repair(&self,index:usize,image:&str,before:u64)
        ->io::Result<Option<(u64,String)>>{
        // Only complete generation proofs, not intent-only or torn files.
        // The existing exact verifier binds the bytes to the root receipt,
        // compiler image and original attempt. Never relabel old output.
        for attempt in blackchpok_repair_attempts_with_suffix(&self.root,&self.compile_path(index,image)?,".generated")?
            .into_iter().rev().filter(|n|*n<before){
            match self.recoverable_repair(index,image,attempt){
                Ok(Some(text))=>return Ok(Some((attempt,text))),
                Ok(None)=>(),
                Err(e) if e.kind()==io::ErrorKind::InvalidData=>continue,
                Err(e)=>return Err(e),
            }
        }
        Ok(None)
    }
    pub fn recoverable_repair(&self,index:usize,image:&str,attempt:u64)->io::Result<Option<String>>{
        let (intent,draft,evidence)=self.repair_paths(index,image,attempt)?;
        if plain_file(&evidence)?{return Ok(None);}
        let identity=self.repair_identity(index,image,attempt)?;
        if read(&intent,65536)?.as_deref()!=Some(identity.as_bytes()){return Ok(None);}
        let Some(raw)=read(&draft,MAX_DRAFT)?else{return Ok(None);};
        let Some(proof)=read(&self.generated_path(index,image,attempt)?,65536)?else{return Ok(None);};
        let machine=format!("BC-REPAIR-MACHINE-1\n{identity}{}\t{}\t",raw.len(),crate::native_migration_compiler::sha256(&raw));
        if let Some(value)=std::str::from_utf8(&proof).ok().and_then(|s|s.strip_prefix(&machine)).and_then(|s|s.strip_suffix('\n')){
            let Ok(ordinal)=value.parse::<usize>()else{return Ok(None);};
            if ordinal.to_string()!=value{return Ok(None);}
            let original=self.verified_draft(index)?;
            let meta=self.compile_receipt(index,image)?.ok_or_else(invalid)?;
            let expected=crate::native_migration_compiler::additive_machine_candidate(&original,&meta,ordinal);
            return Ok(expected.filter(|s|s.as_bytes()==raw.as_slice()));
        }
        let prefix=format!("BC-REPAIR-GENERATED-1\n{identity}{}\t{}\t",raw.len(),crate::native_migration_compiler::sha256(&raw));
        let Some(tail)=std::str::from_utf8(&proof).ok().and_then(|s|s.strip_prefix(&prefix)).and_then(|s|s.strip_suffix('\n'))else{return Ok(None);};
        let numbers=tail.split('\t').map(str::parse::<u32>).collect::<Result<Vec<_>,_>>();
        let Ok(n)=numbers else{return Ok(None);};
        if n.len()!=3||n.iter().any(|x|*x==0)||n[1]>n[2]{return Ok(None);}
        let Ok(text)=String::from_utf8(raw)else{return Ok(None);};
        if text.trim().is_empty()||text.contains('\0'){return Ok(None);}
        Ok(Some(text))
    }
    /// Persist the proposed repair before compilation. Preserve failed and
    /// interrupted attempts for review; a new explicit attempt never
    /// overwrites the original or a prior alternative.
    /// Deterministic candidate provenance is distinct from an LLM response.
    /// Reconstruct the exact edit from the immutable original receipt on
    /// resume; never invent prompt/output token counters.
    pub(crate) fn save_machine_repair_draft(&self,index:usize,image:&str,attempt:u64,ordinal:usize)->io::Result<String>{
        let (intent,draft,evidence)=self.repair_paths(index,image,attempt)?;
        let identity=self.repair_identity(index,image,attempt)?;
        let original=self.verified_draft(index)?;
        let meta=self.compile_receipt(index,image)?.ok_or_else(invalid)?;
        let text=crate::native_migration_compiler::additive_machine_candidate(&original,&meta,ordinal).ok_or_else(invalid)?;
        let proof_path=self.generated_path(index,image,attempt)?;
        if read(&intent,65536)?.as_deref()!=Some(identity.as_bytes())||
            plain_file(&draft)?||plain_file(&evidence)?||plain_file(&proof_path)?{return Err(invalid());}
        write_new(&draft,text.as_bytes())?;
        if read(&draft,MAX_DRAFT)?.as_deref()!=Some(text.as_bytes()){return Err(invalid());}
        let proof=format!("BC-REPAIR-MACHINE-1\n{identity}{}\t{}\t{ordinal}\n",text.len(),
            crate::native_migration_compiler::sha256(text.as_bytes()));
        write_new(&proof_path,proof.as_bytes())?;
        if self.recoverable_repair(index,image,attempt)?.as_deref()!=Some(text.as_str()){return Err(invalid());}
        Ok(text)
    }
    pub fn save_repair_draft(&self,index:usize,image:&str,attempt:u64,result:&Completion)->io::Result<()>{
        let (intent,draft,evidence)=self.repair_paths(index,image,attempt)?;
        let identity=self.repair_identity(index,image,attempt)?;
        if read(&intent,65536)?.as_deref()!=Some(identity.as_bytes())
            ||plain_file(&draft)?||plain_file(&evidence)?||plain_file(&self.generated_path(index,image,attempt)?)?||result.text.trim().is_empty()
            ||result.text.contains('\0')||result.text.len()>MAX_DRAFT||result.prompt_tokens==0
            ||result.generated_tokens==0||result.generated_tokens>result.output_budget{return Err(invalid());}
        write_new(&draft,result.text.as_bytes())?;
        if read(&draft,MAX_DRAFT)?.as_deref()!=Some(result.text.as_bytes()){return Err(invalid());}
        let proof=format!("BC-REPAIR-GENERATED-1\n{identity}{}\t{}\t{}\t{}\t{}\n",
            result.text.len(),crate::native_migration_compiler::sha256(result.text.as_bytes()),
            result.prompt_tokens,result.generated_tokens,result.output_budget);
        write_new(&self.generated_path(index,image,attempt)?,proof.as_bytes())?;
        if self.recoverable_repair(index,image,attempt)?.as_deref()!=Some(result.text.as_str()){return Err(invalid());}
        Ok(())
    }
    pub fn finish_repair(&self,index:usize,image:&str,attempt:u64,receipt:&crate::native_migration_compiler::Receipt)->io::Result<()>{
        use crate::native_migration_compiler::{Receipt,State};
        let (intent,draft,evidence)=self.repair_paths(index,image,attempt)?;
        let identity=self.repair_identity(index,image,attempt)?;
        if read(&intent,65536)?.as_deref()!=Some(identity.as_bytes())||receipt.state==State::Blocked{return Err(invalid());}
        let raw=read(&draft,MAX_DRAFT)?.ok_or_else(invalid)?;
        let text=std::str::from_utf8(&raw).map_err(|_|invalid())?;
        Receipt::decode(receipt.encode().as_bytes(),text,image).map_err(|_|invalid())?;
        let body=format!("{identity}{}\t{}\n{}",raw.len(),crate::native_migration_compiler::sha256(&raw),receipt.encode());
        write_new(&evidence,body.as_bytes())?;
        if self.repair_status(index,image,attempt)?!=Status::VerifiedDraft{return Err(invalid());}
        Ok(())
    }
    /// An exact intent without output is safe to retry only for pure local
    /// inference. Never remove intent or overwrite partial/unverified bytes.
    pub fn retryable_intent(&self,index:usize)->io::Result<bool>{
        let (intent,draft,evidence)=self.paths(index)?;
        Ok(read(&intent,32768)?.as_deref()==Some(self.identity(index)?.as_bytes())
            && !plain_file(&draft)? && !plain_file(&evidence)? && !plain_file(&self.original_generated_path(index)?)?)
    }
    pub fn retryable_repair_intent(&self,index:usize,image:&str,attempt:u64)->io::Result<bool>{
        let (intent,draft,evidence)=self.repair_paths(index,image,attempt)?;
        Ok(read(&intent,65536)?.as_deref()==Some(self.repair_identity(index,image,attempt)?.as_bytes())
            && !plain_file(&draft)? && !plain_file(&evidence)? && !plain_file(&self.generated_path(index,image,attempt)?)?)
    }
    fn chunk_marker(&self,index:usize)->io::Result<PathBuf>{
        Ok(self.paths(index)?.0.with_extension("chunk-plan"))
    }
    pub fn chunk_started(&self,index:usize)->io::Result<bool>{
        plain_file(&self.chunk_marker(index)?)
    }
    /// Persist exact source digest and algorithm version before any part
    /// inference. A different plan cannot reuse prior part outputs.
    pub fn ensure_chunk_plan(&self,index:usize,source:&str)->io::Result<()>{
        if !self.retryable_intent(index)?{return Err(invalid());}
        let parts=crate::native_migration_parts::local_parts(source).ok_or_else(invalid)?;
        let marker=self.chunk_marker(index)?;
        let proof=self.chunk_plan_record(index,source,parts.len())?;
        match read(&marker,65536)?{
            Some(raw) if raw==proof.as_bytes()=>Ok(()),
            Some(_)=>Err(invalid()),
            None=>write_new(&marker,proof.as_bytes()),
        }
    }
    fn chunk_plan_record(&self,index:usize,source:&str,count:usize)->io::Result<String>{
        Ok(format!("BC-CHUNK-PLAN-1\n{}{}\t{}\n",self.identity(index)?,
            crate::native_migration_compiler::sha256(source.as_bytes()),count))
    }
    fn verified_chunk_ranges(&self,index:usize,source:&str)->io::Result<Vec<std::ops::Range<usize>>>{
        let parts=crate::native_migration_parts::local_parts(source).ok_or_else(invalid)?;
        let proof=self.chunk_plan_record(index,source,parts.len())?;
        if read(&self.chunk_marker(index)?,65536)?.as_deref()!=Some(proof.as_bytes()){return Err(invalid());}
        Ok(parts)
    }
    /// Read-only projection of already saved parent chunks, including when
    /// the original draft has since completed. No new intent or inference.
    /// Caller supplies exact pinned source bytes; validate the persisted plan.
    pub fn replay_saved_chunks(&self,index:usize,source:&str,stop:&impl Fn()->bool,
        mut emit:impl FnMut(usize,usize,bool))->io::Result<(usize,usize)>{
        if stop()||!self.chunk_started(index)?{return Ok((0,0));}
        let parts=self.verified_chunk_ranges(index,source)?;
        let total=parts.len();
        let mut counts=(0,0);
        for (ordinal,range) in parts.into_iter().enumerate(){
            if stop(){break;}
            match self.load_chunk(index,ordinal,&source[range]){
                Ok(Some(_))=>{counts.0+=1;emit(ordinal+1,total,true);},
                Ok(None)=>(),
                Err(e) if matches!(e.kind(),io::ErrorKind::InvalidData|io::ErrorKind::NotFound)=>{
                    counts.1+=1;emit(ordinal+1,total,false);
                },
                Err(e)=>return Err(e),
            }
        }
        Ok(counts)
    }
    fn chunk_path(&self,index:usize,ordinal:usize)->io::Result<PathBuf>{
        Ok(self.paths(index)?.0.with_extension(format!("chunk-{ordinal}.part")))
    }
    fn chunk_identity(&self,index:usize,ordinal:usize,part:&str)->io::Result<String>{
        Ok(format!("BC-CHUNK-RESULT-1\n{}{ordinal}\t{}\n",self.identity(index)?,
            crate::native_migration_compiler::sha256(part.as_bytes())))
    }
    /// Each part is a single create-new record. Torn or altered records are
    /// refused; completed ones are reusable even after process death.
    pub fn load_chunk(&self,index:usize,ordinal:usize,part:&str)->io::Result<Option<Completion>>{
        Self::load_part_record(&self.chunk_path(index,ordinal)?,&self.chunk_identity(index,ordinal,part)?)
    }
    fn load_part_record(path:&Path,identity:&str)->io::Result<Option<Completion>>{
        let Some(raw)=read(path,MAX_DRAFT)?else{return Ok(None);};
        let text=std::str::from_utf8(&raw).map_err(|_|invalid())?;
        let tail=text.strip_prefix(identity).ok_or_else(invalid)?;
        let (header,code)=tail.split_once('\n').ok_or_else(invalid)?;
        let v:Vec<_>=header.split('\t').collect();
        if v.len()!=5||v[0]!=code.len().to_string()||v[1]!=crate::native_migration_compiler::sha256(code.as_bytes())
            ||code.trim().is_empty()||code.contains('\0'){return Err(invalid());}
        let n=v[2..].iter().map(|s|s.parse::<u32>()).collect::<Result<Vec<_>,_>>().map_err(|_|invalid())?;
        if n.iter().any(|x|*x==0)||n[1]>n[2]{return Err(invalid());}
        Ok(Some(Completion{text:code.to_owned(),prompt_tokens:n[0],generated_tokens:n[1],output_budget:n[2]}))
    }
    pub fn save_chunk(&self,index:usize,ordinal:usize,part:&str,result:&Completion)->io::Result<()>{
        if !self.retryable_intent(index)?||!self.chunk_started(index)?{return Err(invalid());}
        Self::save_part_record(&self.chunk_path(index,ordinal)?,&self.chunk_identity(index,ordinal,part)?,result)
    }
    fn save_part_record(path:&Path,identity:&str,result:&Completion)->io::Result<()>{
        if result.text.trim().is_empty()||result.text.contains('\0')||result.text.len()>65536||
            result.prompt_tokens==0||result.generated_tokens==0||result.generated_tokens>result.output_budget{return Err(invalid());}
        let raw=format!("{}{}\t{}\t{}\t{}\t{}\n{}",identity,
            result.text.len(),crate::native_migration_compiler::sha256(result.text.as_bytes()),
            result.prompt_tokens,result.generated_tokens,result.output_budget,result.text);
        write_new(path,raw.as_bytes())?;
        if Self::load_part_record(path,identity)?.map(|c|(c.text,c.prompt_tokens,c.generated_tokens,c.output_budget))
            !=Some((result.text.clone(),result.prompt_tokens,result.generated_tokens,result.output_budget)){return Err(invalid());}
        Ok(())
    }
    // Successful local recovery calls remain inert, keyed by the original
    // slot, exact source bytes, context and generation strategy. No old
    // compiler receipts or partial model outputs are promoted.
    fn recovery_record(&self,index:usize,parent:usize,part:&str,context:&str,strategy:crate::native_migration_point::GenerationStrategy)->io::Result<(PathBuf,String)>{
        use crate::native_migration_compiler::sha256;
        let identity=format!("BC-RECOVERY-RESULT-1\n{}{parent}\t{strategy:?}\t{}\t{}\n",
            self.identity(index)?,sha256(part.as_bytes()),sha256(context.as_bytes()));
        let path=self.paths(index)?.0.with_extension(format!("recovery-{}.part",sha256(identity.as_bytes())));
        Ok((path,identity))
    }
    pub(crate) fn load_recovery(&self,index:usize,parent:usize,part:&str,context:&str,strategy:crate::native_migration_point::GenerationStrategy)->io::Result<Option<Completion>>{
        if !self.retryable_intent(index)?{return Err(invalid());}
        let (path,identity)=self.recovery_record(index,parent,part,context,strategy)?;
        Self::load_part_record(&path,&identity)
    }
    pub(crate) fn save_recovery(&self,index:usize,parent:usize,part:&str,context:&str,strategy:crate::native_migration_point::GenerationStrategy,result:&Completion)->io::Result<()>{
        if !self.retryable_intent(index)?{return Err(invalid());}
        let (path,identity)=self.recovery_record(index,parent,part,context,strategy)?;
        Self::save_part_record(&path,&identity,result)
    }
    /// Persist intent before inference. An interrupted task is not
    /// automatically retried or mistaken for a verified draft.
    pub fn begin(&self,index:usize)->io::Result<()>{
        if self.status(index)?!=Status::Pending{return Err(invalid());}
        let (pending,_,_)=self.paths(index)?;
        write_new(&pending,self.identity(index)?.as_bytes())
    }
    fn original_generated_path(&self,index:usize)->io::Result<PathBuf>{
        Ok(self.paths(index)?.0.with_extension("original-generated"))
    }
    fn original_generation_record(&self,index:usize,result:&Completion)->io::Result<String>{
        if result.text.trim().is_empty()||result.text.len()>MAX_DRAFT||result.text.contains('\0')
            ||result.prompt_tokens==0||result.generated_tokens==0||result.generated_tokens>result.output_budget{return Err(invalid());}
        Ok(format!("BC-ORIGINAL-GENERATED-1\n{}{}\t{}\t{}\t{}\t{}\n{}",self.identity(index)?,
            result.text.len(),crate::native_migration_compiler::sha256(result.text.as_bytes()),
            result.prompt_tokens,result.generated_tokens,result.output_budget,result.text))
    }
    /// Commit completed inference before materializing the existing draft
    /// and receipt. Preserve genuine counts; no overwrite or execution.
    pub(crate) fn save_original_generation(&self,index:usize,result:&Completion)->io::Result<()>{
        if !self.retryable_intent(index)?{return Err(invalid());}
        let record=self.original_generation_record(index,result)?;
        write_new(&self.original_generated_path(index)?,record.as_bytes())
    }
    /// Recover only complete canonical evidence and an exact existing draft
    /// or absent draft. Never overwrite partial or different output.
    pub(crate) fn recover_original(&self,index:usize)->io::Result<bool>{
        let Some(raw)=read(&self.original_generated_path(index)?,MAX_DRAFT+65536)?else{return Ok(false);};
        let (pending,draft,receipt)=self.paths(index)?;
        let identity=self.identity(index)?;
        if read(&pending,32768)?.as_deref()!=Some(identity.as_bytes()){return Err(invalid());}
        if plain_file(&receipt)?{return Ok(false);}
        let text=std::str::from_utf8(&raw).map_err(|_|invalid())?;
        let tail=text.strip_prefix(&format!("BC-ORIGINAL-GENERATED-1\n{identity}")).ok_or_else(invalid)?;
        let (header,code)=tail.split_once('\n').ok_or_else(invalid)?;
        let fields=header.split('\t').collect::<Vec<_>>();
        if fields.len()!=5||fields[0]!=code.len().to_string()
            ||fields[1]!=crate::native_migration_compiler::sha256(code.as_bytes()){return Err(invalid());}
        let tokens=fields[2..].iter().map(|s|s.parse::<u32>()).collect::<Result<Vec<_>,_>>().map_err(|_|invalid())?;
        let result=Completion{text:code.to_owned(),prompt_tokens:tokens[0],generated_tokens:tokens[1],output_budget:tokens[2]};
        if self.original_generation_record(index,&result)?.as_bytes()!=raw.as_slice(){return Err(invalid());}
        match read(&draft,MAX_DRAFT)?{
            Some(existing) if existing==code.as_bytes()=>(),
            Some(_)=>return Err(invalid()),
            None=>write_new(&draft,code.as_bytes())?,
        }
        if read(&draft,MAX_DRAFT)?.as_deref()!=Some(code.as_bytes()){return Err(invalid());}
        let evidence=format!("{identity}{}\t{:016x}\t{}\t{}\t{}\n",code.len(),checksum(code.as_bytes()),
            result.prompt_tokens,result.generated_tokens,result.output_budget);
        write_new(&receipt,evidence.as_bytes())?;
        if self.status(index)?!=Status::VerifiedDraft{return Err(invalid());}
        Ok(true)
    }
    /// Commit inert bytes only. A complete receipt is not semantic parity.
    pub fn finish(&self,index:usize,result:&Completion)->io::Result<()>{
        self.save_original_generation(index,result)?;
        if !self.recover_original(index)?{return Err(invalid());}
        Ok(())
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::atomic::{AtomicUsize,Ordering};
    struct Temp(PathBuf);
    impl Temp{fn new()->Self{
        static N:AtomicUsize=AtomicUsize::new(0);
        let p=std::env::temp_dir().join(format!("chpok-drafts-{}-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),N.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();Self(p)
    }}
    impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    fn sources()->Vec<Source>{vec![Source{path:"a.py".into(),blob:"a".repeat(40)},Source{path:"b.py".into(),blob:"b".repeat(40)}]}
    #[test]
    fn exact_contract_evidence_is_cached_exported_and_verified_without_acceptance(){
        use crate::native_migration_compiler::{Receipt,State,Error,sha256};
        use crate::native_migration_pipeline::Compiler;
        use crate::native_migration_contract::{PATH,BLOB};
        struct Check{image:String,calls:usize,state:State}
        impl Compiler for Check{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,Error>{
                self.calls+=1;
                assert!(code.contains("migration_retention(mode,intent,steps[i],flags)"));
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),state:self.state,
                    codes:if self.state==State::Failed{vec!["E0080".into()]}else{vec![]},locations:vec![],suggestions:vec![]})
            }
        }
        for state in [State::Compiled,State::Failed]{
            let p=Temp::new();let rev="c".repeat(40);let src=vec![Source{path:PATH.into(),blob:BLOB.into()}];
            let s=Store::open(&p.0,&rev,&src).unwrap();let image=format!("sha256:{}","a".repeat(64));
            let code="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32{1}";
            s.begin(0).unwrap();s.finish(0,&Completion{text:code.into(),prompt_tokens:10,generated_tokens:20,output_budget:100}).unwrap();
            s.save_compile_receipt(0,&Receipt{sha256:sha256(code.as_bytes()),image:image.clone(),state:State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]}).unwrap();
            let mut checker=Check{image:image.clone(),calls:0,state};
            let expected=if state==State::Compiled{Screen::Passed}else{Screen::Failed};
            assert_eq!(s.screen_evidence(&src[0],code,&image).unwrap().0,Screen::Pending);
            assert_eq!(s.screen_compiled(0,&mut checker).unwrap(),Some(expected));
            assert_eq!(s.screen_compiled(0,&mut checker).unwrap(),Some(expected));assert_eq!(checker.calls,1);
            let (out,n,invalid)=s.export_compiled(&image,"screen").unwrap();assert_eq!((n,invalid),(1,0));
            assert_eq!(verify_handoff(&out,&rev,&src,&image).unwrap(),1);
            let manifest=fs::read_to_string(out.join("handoff.tsv")).unwrap();
            assert!(manifest.contains(&format!("\t{expected:?}\n")));assert!(manifest.ends_with("accepted=0\n"));
            fs::write(out.join(format!("blackchpok_000000_{BLOB}.rs.contract")),b"tampered").unwrap();
            assert!(verify_handoff(&out,&rev,&src,&image).is_err());
            assert_eq!(s.verified_draft(0).unwrap(),code);
        }
    }
    #[test]
    fn blackchpok_focus_resume_does_not_rescan_or_replace_saved_checkpoint(){
        let p=Temp::new();let src=sources();let rev="c".repeat(40);
        let image=format!("sha256:{}","a".repeat(64));
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let mut calls=0;
        let chosen=store.blackchpok_focus_for_attempt_with::<io::Error>(&image,1,||{
            calls+=1;Ok((0,2))
        }).unwrap();
        assert_eq!(chosen,(0,2));assert_eq!(calls,1);
        let path=store.root().join(format!("blackchpok_focus-{}-1.checkpoint","a".repeat(64)));
        let original=fs::read(&path).unwrap();
        let reader=BlackchpokReviewReader::blackchpok_open(&p.0,&rev,&src).unwrap();
        assert_eq!(reader.blackchpok_current_focus(&image).unwrap(),None);
        store.resume_round(&image,1).unwrap();
        assert_eq!(reader.blackchpok_current_focus(&image).unwrap(),Some(0));
        store.blackchpok_focus_for_attempt(&image,2,(1,1)).unwrap();
        assert_eq!(reader.blackchpok_current_focus(&image).unwrap(),Some(0));
        store.advance_round(&image,1).unwrap();
        assert_eq!(reader.blackchpok_current_focus(&image).unwrap(),Some(1));
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let restored=store.blackchpok_focus_for_attempt_with::<io::Error>(&image,1,||{
            calls+=1;Err(io::Error::other("inventory scan should not run"))
        }).unwrap();
        assert_eq!(restored,chosen);assert_eq!(calls,1);
        assert_eq!(fs::read(&path).unwrap(),original);
        fs::write(&path,b"corrupt").unwrap();
        let result=store.blackchpok_focus_for_attempt_with::<io::Error>(&image,1,||{
            calls+=1;Ok((0,1))
        });
        assert_eq!(result.unwrap_err().kind(),io::ErrorKind::InvalidData);
        assert_eq!(calls,1);assert_eq!(fs::read(&path).unwrap(),b"corrupt");
        fs::write(store.root().join(format!("blackchpok_focus-{}-2.checkpoint","a".repeat(64))),b"corrupt").unwrap();
        assert!(reader.blackchpok_current_focus(&image).is_err());
        let result=store.blackchpok_focus_for_attempt_with::<io::Error>(&image,3,||{
            calls+=1;Err(io::Error::other("inventory scan failed"))
        });
        assert!(result.is_err());assert_eq!(calls,2);
        assert!(!store.root().join(format!("blackchpok_focus-{}-3.checkpoint","a".repeat(64))).exists());
    }
    #[test]
    fn round_checkpoint_is_image_bound_monotonic_and_recovers_after_reopen(){
        let p=Temp::new();let rev="c".repeat(40);let src=sources();
        let image=format!("sha256:{}","a".repeat(64));
        let other=format!("sha256:{}","b".repeat(64));
        let s=Store::open(&p.0,&rev,&src).unwrap();
        assert_eq!(s.resume_round(&image,7).unwrap(),7);
        assert_eq!(s.advance_round(&image,7).unwrap(),8);
        assert!(s.advance_round(&image,7).is_err());
        assert_eq!(s.resume_round(&other,1).unwrap(),1);
        fs::write(s.root().join(".round-orphan.tmp"),b"partial").unwrap();
        drop(s);
        let s=Store::open(&p.0,&rev,&src).unwrap();
        assert_eq!(s.resume_round(&image,1).unwrap(),8);
        assert_eq!(s.resume_round(&image,99).unwrap(),8);
        assert_eq!(s.advance_round(&image,8).unwrap(),9);
        assert_eq!(s.resume_round(&other,1).unwrap(),1);
        fs::write(s.round_path(&image).unwrap(),b"damaged").unwrap();
        assert!(s.resume_round(&image,1).is_err());
        assert!(s.advance_round(&image,9).is_err());
    }
    #[test]
    fn startup_chunk_projection_reuses_only_verified_records_without_writes(){
        let p=Temp::new();let rev="c".repeat(40);let src=sources();
        let source="x = 1\n".repeat(900);
        let parts=crate::native_migration_parts::local_parts(&source).unwrap();
        assert!(parts.len()>=2);
        let completion=Completion{text:"fn f() {}".into(),prompt_tokens:3,generated_tokens:5,output_budget:100};
        let s=Store::open(&p.0,&rev,&src).unwrap();
        s.begin(0).unwrap();s.ensure_chunk_plan(0,&source).unwrap();
        s.save_chunk(0,0,&source[parts[0].clone()],&completion).unwrap();
        s.finish(0,&completion).unwrap();
        let saved_path=s.chunk_path(0,0).unwrap();
        let bytes=fs::read(&saved_path).unwrap();drop(s);
        let s=Store::open(&p.0,&rev,&src).unwrap();
        let mut events=vec![];
        assert_eq!(s.replay_saved_chunks(0,&source,&||false,|i,n,ok|events.push((i,n,ok))).unwrap(),(1,0));
        assert_eq!(events,vec![(1,parts.len(),true)]);
        assert_eq!(fs::read(&saved_path).unwrap(),bytes);
        assert_eq!(s.status(0).unwrap(),Status::VerifiedDraft);
        assert_eq!(s.replay_saved_chunks(1,&source,&||false,|_,_,_|panic!("no plan")).unwrap(),(0,0));
        assert_eq!(s.replay_saved_chunks(0,&source,&||true,|_,_,_|panic!("stopped")).unwrap(),(0,0));
        assert!(s.replay_saved_chunks(0,&source.replace("1","2"),&||false,|_,_,_|panic!("wrong source")).is_err());
        fs::write(&saved_path,b"damaged").unwrap();
        events.clear();
        assert_eq!(s.replay_saved_chunks(0,&source,&||false,|i,n,ok|events.push((i,n,ok))).unwrap(),(0,1));
        assert_eq!(events,vec![(1,parts.len(),false)]);
        assert_eq!(fs::read(&saved_path).unwrap(),b"damaged");
    }
    #[test]
    fn revision_update_reuses_exact_original_and_chunks_without_acceptance(){
        let p=Temp::new();let old_rev="c".repeat(40);let new_rev="d".repeat(40);
        let mut old_sources=sources();old_sources.push(Source{path:"c.py".into(),blob:"e".repeat(40)});
        let original=Completion{text:"fn original() {}".into(),prompt_tokens:3,generated_tokens:5,output_budget:100};
        let text="x = 1\n".repeat(900);
        let part=crate::native_migration_parts::local_parts(&text).unwrap()[0].clone();
        let old=Store::open(&p.0,&old_rev,&old_sources).unwrap();
        old.begin(0).unwrap();old.finish(0,&original).unwrap();
        old.begin(1).unwrap();old.ensure_chunk_plan(1,&text).unwrap();old.save_chunk(1,0,&text[part.clone()],&original).unwrap();
        old.begin(2).unwrap();old.finish(2,&original).unwrap();
        let image=format!("sha256:{}","a".repeat(64));
        old.save_compile_receipt(0,&crate::native_migration_compiler::Receipt{
            sha256:crate::native_migration_compiler::sha256(original.text.as_bytes()),image:image.clone(),
            state:crate::native_migration_compiler::State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]}).unwrap();
        let old_path=old.root().to_owned();drop(old);
        let mut new_sources=old_sources.clone();new_sources[2].blob="f".repeat(40);
        new_sources.insert(0,Source{path:"0.py".into(),blob:"0".repeat(40)});
        let current=Store::open(&p.0,&new_rev,&new_sources).unwrap();
        assert_eq!(current.reuse_originals_from(&old_rev,&old_sources,|_|Ok(text.clone()),||false).unwrap(),(1,1,0));
        assert_eq!(current.verified_draft(1).unwrap(),original.text);
        assert!(current.compile_receipt(1,&image).unwrap().is_none());
        assert_eq!(current.load_chunk(2,0,&text[part]).unwrap().unwrap().text,original.text);
        assert_eq!(current.status(3).unwrap(),Status::Pending);
        assert_eq!(current.status(0).unwrap(),Status::Pending);
        assert_eq!(current.reuse_originals_from(&old_rev,&old_sources,|_|Ok(text.clone()),||false).unwrap(),(0,0,0));
        assert!(old_path.join("inventory.tsv").exists());
        assert!(current.reuse_originals_from(&old_rev,&new_sources,|_|Ok(text.clone()),||false).is_err());
    }
    #[test]
    fn blackchpok_review_export_reads_failed_original_while_writer_is_active(){
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let p=Temp::new();let src=sources();let rev="c".repeat(40);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let code="fn f(){ let x=0; x=1; }";
        let image=format!("sha256:{}","a".repeat(64));
        store.begin(0).unwrap();
        store.finish(0,&Completion{text:code.into(),prompt_tokens:10,generated_tokens:10,output_budget:20}).unwrap();
        let failed=Receipt{sha256:sha256(code.as_bytes()),image:image.clone(),state:State::Failed,codes:vec!["E0384".into()],locations:vec![],suggestions:vec![]};
        store.save_compile_receipt(0,&failed).unwrap();
        store.begin(1).unwrap(); // no complete evidence
        let reader=BlackchpokReviewReader::blackchpok_open(&p.0,&rev,&src).unwrap();
        let (dest,count,held)=reader.blackchpok_export(&image,"fixture").unwrap();
        assert_eq!((count,held),(1,1));
        let filename=format!("blackchpok_000000_{}.rs",src[0].blob);
        assert_eq!(fs::read_to_string(dest.join(&filename)).unwrap(),code);
        let receipt=fs::read(dest.join(format!("{filename}.receipt"))).unwrap();
        assert_eq!(Receipt::decode(&receipt,code,&image).unwrap(),failed);
        let manifest=fs::read_to_string(dest.join("blackchpok_review.tsv")).unwrap();
        assert!(manifest.contains("metadata-failed"));
        assert!(manifest.ends_with("COMPLETE\t1\theld=1\taccepted=0\n"));
        assert!(reader.blackchpok_export(&image,"fixture").is_err());
        assert!(Store::open(&p.0,&rev,&src).is_err());
        let (_,draft,_)=store.paths(0).unwrap();fs::write(draft,b"changed").unwrap();
        let (_,count,held)=reader.blackchpok_export(&image,"changed").unwrap();
        assert_eq!((count,held),(0,2));
        let mut wrong=src.clone();wrong[0].blob="d".repeat(40);
        assert!(BlackchpokReviewReader::blackchpok_open(&p.0,&rev,&wrong).is_err());
    }
    #[test]
    fn blackchpok_audit_review_checks_every_original_and_repair_against_python(){
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let p=Temp::new();let rev="c".repeat(40);let image=format!("sha256:{}","a".repeat(64));
        let python="def f(): return 1\n";
        let incomplete="value = '''";
        let src=vec![Source{path:"a.py".into(),blob:crate::native_public_migration::git_blob(python.as_bytes())},
            Source{path:"b.py".into(),blob:crate::native_public_migration::git_blob(python.as_bytes())},
            Source{path:"c.py".into(),blob:crate::native_public_migration::git_blob(incomplete.as_bytes())}];
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let original="fn f()->i32 { /* Placeholder */ false }";
        let repaired="fn f()->i32 { Some(1).unwrap() }";
        let completion=|text:&str|Completion{text:text.into(),prompt_tokens:10,generated_tokens:10,output_budget:20};
        let receipt=|text:&str,state:State,codes:Vec<String>|Receipt{
            sha256:sha256(text.as_bytes()),image:image.clone(),state,codes,locations:vec![],suggestions:vec![]};
        store.begin(0).unwrap();store.finish(0,&completion(original)).unwrap();
        store.save_compile_receipt(0,&receipt(original,State::Failed,vec!["E0308".into()])).unwrap();
        store.begin_repair(0,&image,1).unwrap();store.save_repair_draft(0,&image,1,&completion(repaired)).unwrap();
        store.finish_repair(0,&image,1,&receipt(repaired,State::Compiled,vec![])).unwrap();
        store.begin(1).unwrap();store.finish(1,&completion("use std::os::unix::fs::MetadataExt;\nfn other() { unsafe {} }")).unwrap();
        store.begin(2).unwrap();store.finish(2,&completion("fn other() {}")).unwrap();
        let reader=BlackchpokReviewReader::blackchpok_open(&p.0,&rev,&src).unwrap();
        let (dest,count,held)=reader.blackchpok_export(&image,"audit").unwrap();assert_eq!((count,held),(4,0));
        let mut checked=0;
        let load=|source:&Source|Ok(if source.path=="c.py"{incomplete.into()}else{python.into()});
        let report=blackchpok_audit_review(&dest,&rev,&src,&image,|source|{checked+=1;load(source)}).unwrap();
        assert_eq!(checked,4);assert_eq!((report.originals,report.repairs),(3,1));
        assert_eq!((report.failed,report.compiled,report.unchecked),(1,1,2));
        assert_eq!((report.stub_candidates,report.missing_candidates),(1,1));
        assert_eq!(report.diagnostics.get("E0308"),Some(&1));
        assert_eq!(report.findings.len(),6);
        assert_eq!(report.findings["stub"],BlackchpokReviewFindingCounts{failed:1,..Default::default()});
        assert_eq!(report.findings["panic"],BlackchpokReviewFindingCounts{compiled:1,..Default::default()});
        for key in ["unsafe","platform","missing","incomplete-source"]{
            assert_eq!(report.findings[key],BlackchpokReviewFindingCounts{unchecked:1,..Default::default()});
        }
        assert!(blackchpok_audit_review(&dest,&rev,&src,&image,|_|Ok("wrong source".into())).is_err());
        fs::write(dest.join("unexpected"),b"x").unwrap();
        assert!(blackchpok_audit_review(&dest,&rev,&src,&image,load).is_err());
        fs::remove_file(dest.join("unexpected")).unwrap();
        let file=dest.join(format!("blackchpok_000000_{}.rs",src[0].blob));
        fs::write(file,b"changed").unwrap();
        assert!(blackchpok_audit_review(&dest,&rev,&src,&image,load).is_err());
        assert_eq!(store.verified_draft(0).unwrap(),original);
    }
    #[test]
    fn blackchpok_inventory_repair_index_matches_exact_per_slot_discovery(){
        let p=Temp::new();let src=sources();let rev="c".repeat(40);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let image=format!("sha256:{}","a".repeat(64));
        let other=format!("sha256:{}","b".repeat(64));
        let first=store.compile_path(0,&image).unwrap();
        let second=store.compile_path(1,&image).unwrap();
        let foreign=store.compile_path(0,&other).unwrap();
        for (base,attempt) in [(&first,10),(&first,2),(&second,7),(&foreign,3)]{
            let (_,_,receipt)=blackchpok_repair_paths(base,attempt).unwrap();
            fs::write(receipt,b"untrusted filename only").unwrap();
        }
        let prefix=blackchpok_repair_prefix(&first).unwrap();
        for suffix in ["0.receipt","02.receipt","-1.receipt","5.generated","6.pending","8.receipt.tmp"]{
            fs::write(store.root().join(format!("{prefix}{suffix}")),b"ignored").unwrap();
        }
        let id=image.strip_prefix("sha256:").unwrap();
        let index=BlackchpokRepairIndex::blackchpok_scan(store.root(),id).unwrap();
        assert_eq!(index.blackchpok_attempts(&first).unwrap(),&[2,10]);
        assert_eq!(index.blackchpok_attempts(&second).unwrap(),&[7]);
        assert_eq!(index.blackchpok_attempts(&first).unwrap(),blackchpok_repair_attempts(store.root(),&first).unwrap().as_slice());
        assert!(index.blackchpok_attempts(&foreign).unwrap().is_empty());
        let (_,_,later)=blackchpok_repair_paths(&first,11).unwrap();
        fs::write(later,b"next scan").unwrap();
        assert_eq!(index.blackchpok_attempts(&first).unwrap(),&[2,10]);
        assert_eq!(BlackchpokRepairIndex::blackchpok_scan(store.root(),id).unwrap().blackchpok_attempts(&first).unwrap(),&[2,10,11]);
        // Names alone cannot authorize a repair or expose source bytes.
        let reader=BlackchpokReviewReader::blackchpok_open(&p.0,&rev,&src).unwrap();
        let (_,count,_)=reader.blackchpok_export(&image,"names-only").unwrap();
        assert_eq!(count,0);
    }
    #[test]
    fn blackchpok_review_exports_compiled_repair_alongside_failed_original(){
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let p=Temp::new();let src=sources();let rev="c".repeat(40);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        let image=format!("sha256:{}","a".repeat(64));
        let original="fn f()->i32 { false }";let repaired="fn f()->i32 { 1 }";
        let completion=|text:&str|Completion{text:text.into(),prompt_tokens:10,generated_tokens:10,output_budget:20};
        store.begin(0).unwrap();store.finish(0,&completion(original)).unwrap();
        let failed=Receipt{sha256:sha256(original.as_bytes()),image:image.clone(),state:State::Failed,codes:vec!["E0308".into()],locations:vec![],suggestions:vec![]};
        store.save_compile_receipt(0,&failed).unwrap();
        store.begin_repair(0,&image,1).unwrap();
        store.save_repair_draft(0,&image,1,&completion(repaired)).unwrap();
        let checked=Receipt{sha256:sha256(repaired.as_bytes()),image:image.clone(),state:State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]};
        store.finish_repair(0,&image,1,&checked).unwrap();
        store.begin_repair(0,&image,2).unwrap(); // partial next attempt
        let reader=BlackchpokReviewReader::blackchpok_open(&p.0,&rev,&src).unwrap();
        let (dest,count,_)=reader.blackchpok_export(&image,"repaired").unwrap();
        assert_eq!(count,2);
        let name=format!("blackchpok_000000_{}_repair_1.rs",src[0].blob);
        assert_eq!(fs::read_to_string(dest.join(&name)).unwrap(),repaired);
        assert_eq!(Receipt::decode(&fs::read(dest.join(format!("{name}.receipt"))).unwrap(),repaired,&image).unwrap(),checked);
        let manifest=fs::read_to_string(dest.join("blackchpok_review.tsv")).unwrap();
        assert!(manifest.contains("metadata-failed")&&manifest.contains("metadata-compiled")&&manifest.contains("accepted=0"));
        let (_,draft,_)=store.repair_paths(0,&image,1).unwrap();fs::write(draft,"tampered").unwrap();
        let (_,count,_)=reader.blackchpok_export(&image,"tampered").unwrap();
        assert_eq!(count,1); // original still exportable; changed repair refused
        assert!(Store::open(&p.0,&rev,&src).is_err());
    }
    #[test]
    fn drafts_resume_without_overwriting_and_partial_intent_is_fenced(){
        let p=Temp::new();let rev="c".repeat(40);let src=sources();
        let s=Store::open(&p.0,&rev,&src).unwrap();
        assert_eq!(s.status(0).unwrap(),Status::Pending);
        assert!(Store::open(&p.0,&rev,&src).is_err());
        s.begin(0).unwrap();s.finish(0,&Completion{text:"fn f() {}".into(),prompt_tokens:3,generated_tokens:5,output_budget:100}).unwrap();
        s.begin(1).unwrap();drop(s);
        let s=Store::open(&p.0,&rev,&src).unwrap();
        assert_eq!(s.status(0).unwrap(),Status::VerifiedDraft);
        assert_eq!(s.status(1).unwrap(),Status::ReviewRequired);
        assert!(s.begin(0).is_err());assert!(s.begin(1).is_err());
        assert!(!s.retryable_intent(0).unwrap());assert!(s.retryable_intent(1).unwrap());
        let (_,partial,_)=s.paths(1).unwrap();fs::write(partial,b"partial").unwrap();
        assert!(!s.retryable_intent(1).unwrap());
        let (_,draft,_)=s.paths(0).unwrap();fs::write(draft,b"changed").unwrap();
        assert_eq!(s.status(0).unwrap(),Status::ReviewRequired);
    }
    #[test]
    fn complete_generation_survives_reopen_and_exact_draft_publication(){
        let p=Temp::new();let rev="c".repeat(40);let src=sources();
        let s=Store::open(&p.0,&rev,&src).unwrap();
        let result=Completion{text:"// ї\r\nfn f() {}\r\n".into(),prompt_tokens:21,generated_tokens:9,output_budget:32};
        for i in 0..2{s.begin(i).unwrap();s.save_original_generation(i,&result).unwrap();}
        let (_,draft,_)=s.paths(1).unwrap();write_new(&draft,result.text.as_bytes()).unwrap();
        assert!(!s.retryable_intent(0).unwrap());drop(s);
        let s=Store::open(&p.0,&rev,&src).unwrap();
        for i in 0..2{
            assert_eq!(s.status(i).unwrap(),Status::ReviewRequired);
            assert!(s.recover_original(i).unwrap());
            assert_eq!(s.verified_draft(i).unwrap(),result.text);
            assert!(!s.recover_original(i).unwrap());
        }
    }
    #[test]
    fn torn_or_conflicting_generation_is_not_overwritten_or_retried(){
        let p=Temp::new();let s=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let c=Completion{text:"fn f() {}".into(),prompt_tokens:4,generated_tokens:5,output_budget:8};
        for i in 0..2{s.begin(i).unwrap();s.save_original_generation(i,&c).unwrap();}
        let marker=s.original_generated_path(0).unwrap();
        let raw=fs::read(&marker).unwrap();fs::write(&marker,&raw[..raw.len()-1]).unwrap();
        let (_,draft,receipt)=s.paths(1).unwrap();fs::write(&draft,b"partial").unwrap();
        assert!(s.recover_original(0).is_err());assert!(s.recover_original(1).is_err());
        assert!(!s.retryable_intent(0).unwrap());assert!(!s.retryable_intent(1).unwrap());
        assert_eq!(fs::read(&draft).unwrap(),b"partial");
        assert!(!receipt.exists());assert!(!s.paths(0).unwrap().1.exists());
    }
    #[test]
    fn machine_repair_has_distinct_reconstructible_proof_and_preserves_original(){
        use crate::native_migration_compiler::{Receipt,State,Suggestion,sha256};
        let p=Temp::new();let src=sources();let rev="c".repeat(40);
        let original="fn f(){ let x=0; x=1; }";let fixed="fn f(){ let mut x=0; x=1; }";
        let at=original.find("x=0").unwrap();let image=format!("sha256:{}","a".repeat(64));
        let store=Store::open(&p.0,&rev,&src).unwrap();
        store.begin(0).unwrap();store.finish(0,&Completion{text:original.into(),prompt_tokens:10,generated_tokens:10,output_budget:20}).unwrap();
        let failed=Receipt{sha256:sha256(original.as_bytes()),image:image.clone(),state:State::Failed,
            codes:vec!["E0384".into()],locations:vec![],
            suggestions:vec![vec![Suggestion{start:at,end:at,replacement:"mut ".into()}]]};
        store.save_compile_receipt(0,&failed).unwrap();
        store.begin_repair(0,&image,1).unwrap();
        assert_eq!(store.save_machine_repair_draft(0,&image,1,0).unwrap(),fixed);
        let proof=store.generated_path(0,&image,1).unwrap();
        let bytes=fs::read(&proof).unwrap();
        assert!(bytes.starts_with(b"BC-REPAIR-MACHINE-1\n"));
        drop(store);
        let store=Store::open(&p.0,&rev,&src).unwrap();
        assert_eq!(store.recoverable_repair(0,&image,1).unwrap().as_deref(),Some(fixed));
        fs::write(&proof,String::from_utf8(bytes.clone()).unwrap().strip_suffix("0\n").unwrap().to_owned()+"1\n").unwrap();
        assert!(store.recoverable_repair(0,&image,1).unwrap().is_none());
        fs::write(&proof,&bytes).unwrap();
        let checked=Receipt{sha256:sha256(fixed.as_bytes()),image:image.clone(),state:State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]};
        store.finish_repair(0,&image,1,&checked).unwrap();
        assert_eq!(store.verified_draft(0).unwrap(),original);
        assert_eq!(store.compiled_repair(0,&image).unwrap(),Some(1));
    }
    #[test]
    fn compile_and_repair_evidence_preserve_original_and_detect_changes(){
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let p=Temp::new();let s=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let original="fn f() -> i32 { false }";
        let fixed="fn f() -> i32 { 1 }";
        let image=format!("sha256:{}","a".repeat(64));
        let completion=|text:&str|Completion{text:text.into(),prompt_tokens:20,generated_tokens:10,output_budget:100};
        s.begin(0).unwrap();s.finish(0,&completion(original)).unwrap();
        let failed=Receipt{sha256:sha256(original.as_bytes()),image:image.clone(),state:State::Failed,codes:vec!["E0308".into()],locations:vec![],suggestions:vec![]};
        s.save_compile_receipt(0,&failed).unwrap();
        assert_eq!(s.compile_receipt(0,&image).unwrap(),Some(failed));
        s.begin_repair(0,&image,1).unwrap();
        s.save_repair_draft(0,&image,1,&completion(fixed)).unwrap();
        assert_eq!(s.repair_status(0,&image,1).unwrap(),Status::ReviewRequired);
        assert_eq!(s.recoverable_repair(0,&image,1).unwrap().as_deref(),Some(fixed));
        let checked=Receipt{sha256:sha256(fixed.as_bytes()),image:image.clone(),state:State::Compiled,codes:vec![],locations:vec![],suggestions:vec![]};
        s.finish_repair(0,&image,1,&checked).unwrap();
        assert_eq!(s.repair_status(0,&image,1).unwrap(),Status::VerifiedDraft);
        assert_eq!(s.repair_receipt(0,&image,1).unwrap(),checked);
        assert_eq!(s.compiled_repair(0,&image).unwrap(),Some(1));
        let (code,receipt,attempt)=s.compiled_candidate(0,&image).unwrap().unwrap();
        assert_eq!((code.as_str(),receipt,attempt),(fixed,checked.clone(),Some(1)));
        let (out,n,invalid)=s.export_compiled(&image,"test").unwrap();
        assert_eq!((n,invalid),(1,0));
        assert_eq!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).unwrap(),1);
        assert!(verify_handoff(&out,&"d".repeat(40),&sources(),&image).is_err());
        fs::write(out.join("extra.txt"),b"extra").unwrap();
        assert!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).is_err());
        fs::remove_file(out.join("extra.txt")).unwrap();
        let manifest=fs::read_to_string(out.join("handoff.tsv")).unwrap();
        fs::write(out.join("handoff.tsv"),manifest.replace("COMPLETE\t1","COMPLETE\t2")).unwrap();
        assert!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).is_err());
        fs::write(out.join("handoff.tsv"),&manifest).unwrap();
        let code_path=out.join(format!("blackchpok_000000_{}.rs","a".repeat(40)));
        fs::write(&code_path,b"changed").unwrap();
        assert!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).is_err());
        fs::write(&code_path,fixed).unwrap();
        assert!(fs::read_to_string(out.join("handoff.tsv")).unwrap().ends_with("COMPLETE\t1\taccepted=0\n"));
        assert_eq!(fs::read_to_string(&code_path).unwrap(),fixed);
        let prefixed=format!("blackchpok_000000_{}.rs","a".repeat(40));
        let name=format!("000000-{}.rs","a".repeat(40));
        let legacy=format!("{name}.txt");
        let v4=fs::read_to_string(out.join("handoff.tsv")).unwrap();
        assert!(v4.starts_with("BC-LOCAL-HANDOFF-4\n"));
        fs::rename(out.join(&prefixed),out.join(&name)).unwrap();
        fs::rename(out.join(format!("{prefixed}.receipt")),out.join(format!("{name}.receipt"))).unwrap();
        assert!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).is_err());
        let v3=v4.replace("BC-LOCAL-HANDOFF-4","BC-LOCAL-HANDOFF-3").replace(&prefixed,&name);
        fs::write(out.join("handoff.tsv"),&v3).unwrap();
        assert_eq!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).unwrap(),1);
        let v2=v3.replace("BC-LOCAL-HANDOFF-3","BC-LOCAL-HANDOFF-2").replace("\tUnsupported\n","\n");
        fs::write(out.join("handoff.tsv"),&v2).unwrap();
        assert_eq!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).unwrap(),1);
        fs::rename(out.join(&name),out.join(&legacy)).unwrap();
        fs::rename(out.join(format!("{name}.receipt")),out.join(format!("{legacy}.receipt"))).unwrap();
        fs::write(out.join("handoff.tsv"),v2.replace("BC-LOCAL-HANDOFF-2","BC-LOCAL-HANDOFF-1").replace(&name,&legacy)).unwrap();
        assert_eq!(verify_handoff(&out,&"c".repeat(40),&sources(),&image).unwrap(),1);
        assert!(s.export_compiled(&image,"test").is_err());
        assert!(s.export_compiled(&image,"../bad").is_err());
        assert_eq!(s.verified_draft(0).unwrap(),original);
        assert!(s.begin_repair(0,&image,1).is_err());
        assert_eq!(s.repair_status(0,&image,2).unwrap(),Status::Pending);
        let (_,draft,_)=s.repair_paths(0,&image,1).unwrap();fs::write(draft,b"changed").unwrap();
        assert_eq!(s.repair_status(0,&image,1).unwrap(),Status::ReviewRequired);
    }
    #[test]
    fn blackchpok_repair_experience_requires_exact_distinct_screened_pass(){
        use crate::native_migration_compiler::{Receipt,State,Error,sha256};
        use crate::native_migration_pipeline::Compiler;
        use crate::native_migration_contract::{PATH,BLOB};
        struct Check{image:String,state:State}
        impl Compiler for Check{
            fn image(&self)->&str{&self.image}
            fn check(&mut self,code:&str)->Result<Receipt,Error>{
                Ok(Receipt{sha256:sha256(code.as_bytes()),image:self.image.clone(),state:self.state,
                    codes:if self.state==State::Failed{vec!["E0080".into()]}else{vec![]},locations:vec![],suggestions:vec![]})
            }
        }
        for state in [State::Compiled,State::Failed]{
            let p=Temp::new();let rev="c".repeat(40);
            let src=vec![Source{path:PATH.into(),blob:BLOB.into()},Source{path:"z.py".into(),blob:"b".repeat(40)}];
            let image=format!("sha256:{}","a".repeat(64));
            let other=format!("sha256:{}","b".repeat(64));
            let s=Store::open(&p.0,&rev,&src).unwrap();
            let completion=|text:&str|Completion{text:text.into(),prompt_tokens:20,generated_tokens:10,output_budget:100};
            let original="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32{false}";
            let fixed="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32{1}";
            s.begin(0).unwrap();s.finish(0,&completion(original)).unwrap();
            s.save_compile_receipt(0,&Receipt{sha256:sha256(original.as_bytes()),image:image.clone(),state:State::Failed,
                codes:vec!["E0308".into(),"E0428".into()],locations:vec![],suggestions:vec![]}).unwrap();
            // Deliberately contradictory fixture receipts: identical final
            // bytes previously reported failed. That error must NOT teach
            // a lesson from the later pass of those very same bytes.
            let corrected="pub const fn migration_retention(_:u32,_:u32,_:i32,_:u32)->u32{2}";
            let same_as_winner=if state==State::Compiled{fixed}else{corrected};
            s.begin_repair(0,&image,1).unwrap();s.save_repair_draft(0,&image,1,&completion(same_as_winner)).unwrap();
            s.finish_repair(0,&image,1,&Receipt{sha256:sha256(same_as_winner.as_bytes()),image:image.clone(),state:State::Failed,
                codes:vec!["E0599".into()],locations:vec![],suggestions:vec![]}).unwrap();
            s.begin_repair(0,&image,2).unwrap();s.save_repair_draft(0,&image,2,&completion(fixed)).unwrap();
            s.finish_repair(0,&image,2,&Receipt{sha256:sha256(fixed.as_bytes()),image:image.clone(),state:State::Compiled,
                codes:vec![],locations:vec![],suggestions:vec![]}).unwrap();
            assert!(s.blackchpok_repair_experience(1,&image).unwrap().is_empty());
            assert_eq!(s.blackchpok_saved_file_stages(0,&image).unwrap(),(Some(State::Compiled),Some(Screen::Pending)));
            assert_eq!(s.blackchpok_saved_file_stages(0,&other).unwrap(),(None,None));
            let mut compiler=Check{image:image.clone(),state};
            s.screen_compiled(0,&mut compiler).unwrap();
            assert_eq!(s.blackchpok_saved_file_stages(0,&image).unwrap(),
                (Some(State::Compiled),Some(if state==State::Compiled{Screen::Passed}else{Screen::Failed})));
            let expected=if state==State::Compiled{vec!["E0308".to_owned()]}else{vec![]};
            assert_eq!(s.blackchpok_repair_experience(1,&image).unwrap(),expected);
            let reader=BlackchpokReviewReader::blackchpok_open(&p.0,&rev,&src).unwrap();
            assert_eq!(reader.blackchpok_agent_repair_experience(&p.0,&image).unwrap(),expected);
            let other_profile=Temp::new();
            assert!(reader.blackchpok_agent_repair_experience(&other_profile.0,&image).is_err());
            assert!(s.blackchpok_repair_experience(0,&image).unwrap().is_empty());
            assert!(s.blackchpok_repair_experience(1,&other).unwrap().is_empty());
            drop(s);
            let s=Store::open(&p.0,&rev,&src).unwrap();
            assert_eq!(s.blackchpok_repair_experience(1,&image).unwrap(),expected);
            let probe=screen_probe(&src[0],fixed).unwrap();
            if state==State::Failed{
                // Synthetic exact fixture receipts for the separate reviewed
                // contract winner. Neither the failed screen nor a mere
                // candidate is allowed to teach before both passes exist.
                let corrected_probe=screen_probe(&src[0],corrected).unwrap();
                let winner=s.screen_path(&image,&probe).unwrap().with_extension("behavior-winner");
                let record=format!("BC-CONTRACT-WINNER-1\n{}\n2\n{}\t{}\n{}",sha256(fixed.as_bytes()),
                    corrected.len(),sha256(corrected.as_bytes()),corrected);
                write_new(&winner,record.as_bytes()).unwrap();
                assert!(s.blackchpok_repair_experience(1,&image).unwrap().is_empty());
                for code in [corrected,corrected_probe.as_str()]{
                    let pass=Receipt{sha256:sha256(code.as_bytes()),image:image.clone(),state:State::Compiled,
                        codes:vec![],locations:vec![],suggestions:vec![]};
                    write_new(&s.screen_path(&image,code).unwrap(),pass.encode().as_bytes()).unwrap();
                }
                assert_eq!(s.blackchpok_repair_experience(1,&image).unwrap(),vec!["E0308".to_owned()]);
                assert_eq!(reader.blackchpok_agent_repair_experience(&p.0,&image).unwrap(),vec!["E0308".to_owned()]);
                fs::write(s.screen_path(&image,&corrected_probe).unwrap(),b"tampered").unwrap();
                assert!(s.blackchpok_repair_experience(1,&image).unwrap().is_empty());
            }
            fs::write(s.screen_path(&image,&probe).unwrap(),b"tampered").unwrap();
            assert!(s.blackchpok_saved_file_stages(0,&image).is_err());
            assert!(s.blackchpok_repair_experience(1,&image).unwrap().is_empty());
            assert!(reader.blackchpok_agent_repair_experience(&p.0,&image).unwrap().is_empty());
            assert_eq!(s.verified_draft(0).unwrap(),original);
        }
    }
    #[test]
    fn blackchpok_better_failed_seed_preserves_verified_partial_progress(){
        use crate::native_migration_compiler::{Receipt,State,sha256,Location};
        let p=Temp::new();let s=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let image=format!("sha256:{}","a".repeat(64));
        let c=|text:&str|Completion{text:text.into(),prompt_tokens:20,generated_tokens:10,output_budget:100};
        let receipt=|text:&str,codes:&[&str]|Receipt{sha256:sha256(text.as_bytes()),image:image.clone(),state:State::Failed,
            codes:codes.iter().map(|v|(*v).to_owned()).collect(),locations:vec![],suggestions:vec![]};
        let root="fn f()->i32 { false }";
        s.begin(0).unwrap();s.finish(0,&c(root)).unwrap();
        s.save_compile_receipt(0,&receipt(root,&["E0308","E0432"])).unwrap();
        let better="fn f()->i32 { true }";
        let worse="fn f()->i32 { None }";
        let unrelated="fn f()->i32 { () }";
        for (n,text,codes) in [(1,better,&["E0308"][..]),(2,worse,&["E0308","E0432","E0599"][..]),(3,unrelated,&["E0277"][..]) ]{
            s.begin_repair(0,&image,n).unwrap();s.save_repair_draft(0,&image,n,&c(text)).unwrap();
            s.finish_repair(0,&image,n,&receipt(text,codes)).unwrap();
        }
        let latest=receipt(worse,&["E0308","E0432","E0599"]);
        let python="def f(): return 1";
        assert_eq!(s.blackchpok_better_failed_seed(0,&image,3,python,worse,&latest).unwrap().unwrap().0,better);
        assert_eq!(s.blackchpok_better_failed_seed(0,&image,4,python,worse,&latest).unwrap().unwrap().0,better);
        assert_eq!(s.blackchpok_better_failed_seed(0,&image,2,python,better,&receipt(better,&["E0308"])).unwrap(),None);
        let mut syntax=latest.clone();syntax.locations.push(Location{code:"syntax".into(),line:1,column:1});
        assert_eq!(s.blackchpok_better_failed_seed(0,&image,4,python,worse,&syntax).unwrap(),None);
        assert!(s.blackchpok_better_failed_seed(0,&image,4,python,"changed",&latest).is_err());
        // A more recent equally reduced seed with a new panic or lost
        // declaration must not displace an older safer partial seed.
        for (n,text) in [(4,"fn f()->i32 { None.unwrap() }"),(5,"fn unrelated()->i32 { false }"),
            (6,"fn f()->i32 { /* placeholder */ false }")]{
            s.begin_repair(0,&image,n).unwrap();s.save_repair_draft(0,&image,n,&c(text)).unwrap();
            s.finish_repair(0,&image,n,&receipt(text,&["E0308"])).unwrap();
        }
        assert_eq!(s.blackchpok_better_failed_seed(0,&image,7,python,worse,&latest).unwrap().unwrap().0,better);
        assert_eq!(s.verified_draft(0).unwrap(),root);
        assert_eq!(s.compiled_repair(0,&image).unwrap(),None);
    }
    #[test]
    fn blackchpok_partial_seed_cannot_trade_one_missing_symbol_for_another(){
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let p=Temp::new();let s=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let image=format!("sha256:{}","a".repeat(64));
        let python="def keep(): return 1\ndef absent(): return 2\n";
        let original="fn keep()->i32 { false }";
        let safer="fn blackchpok_keep()->i32 { true }";
        let traded="fn absent()->i32 { false }";
        let completion=|text:&str|Completion{text:text.into(),prompt_tokens:10,generated_tokens:10,output_budget:20};
        let receipt=|text:&str,codes:&[&str]|Receipt{sha256:sha256(text.as_bytes()),image:image.clone(),state:State::Failed,
            codes:codes.iter().map(|v|(*v).to_owned()).collect(),locations:vec![],suggestions:vec![]};
        let latest=receipt(original,&["E0308","E0432"]);
        s.begin(0).unwrap();s.finish(0,&completion(original)).unwrap();
        s.save_compile_receipt(0,&latest).unwrap();
        for (n,text) in [(1,safer),(2,traded)]{
            s.begin_repair(0,&image,n).unwrap();s.save_repair_draft(0,&image,n,&completion(text)).unwrap();
            s.finish_repair(0,&image,n,&receipt(text,&["E0308"])).unwrap();
        }
        let findings=crate::native_migration_contract::static_findings(python,original);
        assert_eq!(findings,crate::native_migration_contract::static_findings(python,traded));
        assert_eq!(s.blackchpok_better_failed_seed(0,&image,3,python,original,&latest).unwrap().unwrap().0,safer);
        assert_eq!(s.verified_draft(0).unwrap(),original);
        assert_eq!(s.compiled_repair(0,&image).unwrap(),None);
    }
    #[test]
    fn blackchpok_machine_proposals_skip_only_exact_verified_failures(){
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let p=Temp::new();let s=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let image=format!("sha256:{}","a".repeat(64));
        let other=format!("sha256:{}","b".repeat(64));
        let original="fn f(){ let x=0; x=1; }";
        let failed="fn f(){ let mut x=0; x=1; }";
        let distinct="fn f(){ let mut x=0; x=2; }";
        let complete=|text:&str|Completion{text:text.into(),prompt_tokens:10,generated_tokens:20,output_budget:100};
        let receipt=|text:&str,image:&str|Receipt{sha256:sha256(text.as_bytes()),image:image.into(),state:State::Failed,
            codes:vec!["E0384".into()],locations:vec![],suggestions:vec![]};
        s.begin(0).unwrap();s.finish(0,&complete(original)).unwrap();
        s.save_compile_receipt(0,&receipt(original,&image)).unwrap();
        s.save_compile_receipt(0,&receipt(original,&other)).unwrap();
        s.begin_repair(0,&image,1).unwrap();s.save_repair_draft(0,&image,1,&complete(failed)).unwrap();
        s.finish_repair(0,&image,1,&receipt(failed,&image)).unwrap();
        let candidates=vec![(0,original.into()),(1,failed.into()),(2,distinct.into())];
        assert_eq!(s.blackchpok_first_unfailed_proposal(0,&image,&candidates).unwrap(),Some(2));
        assert_eq!(s.blackchpok_first_unfailed_proposal(0,&image,&candidates[..2]).unwrap(),None);
        assert_eq!(s.blackchpok_first_unfailed_proposal(0,&other,&candidates).unwrap(),Some(1));
        assert_eq!(s.blackchpok_first_unfailed_proposal(0,&image,&[]).unwrap(),None);
        assert!(s.known_failure(0,&image,failed).unwrap().is_some());
        assert!(s.known_failure(0,&image,distinct).unwrap().is_none());
        let (_,draft,_)=s.repair_paths(0,&image,1).unwrap();fs::write(draft,b"tampered").unwrap();
        assert!(s.blackchpok_first_unfailed_proposal(0,&image,&candidates).is_err());
        assert_eq!(s.verified_draft(0).unwrap(),original);
    }
    #[test]
    fn recovery_proof_rejects_partial_legacy_or_modified_repair(){
        use crate::native_migration_compiler::{Receipt,State,sha256};
        let p=Temp::new();let s=Store::open(&p.0,&"c".repeat(40),&sources()).unwrap();
        let original="fn f()->i32 { false }";
        let image=format!("sha256:{}","a".repeat(64));
        let c=|text:&str|Completion{text:text.into(),prompt_tokens:20,generated_tokens:10,output_budget:100};
        s.begin(0).unwrap();s.finish(0,&c(original)).unwrap();
        s.save_compile_receipt(0,&Receipt{sha256:sha256(original.as_bytes()),image:image.clone(),state:State::Failed,codes:vec!["E0308".into()],locations:vec![],suggestions:vec![]}).unwrap();
        s.begin_repair(0,&image,1).unwrap();
        let (_,draft,_)=s.repair_paths(0,&image,1).unwrap();
        fs::write(draft,b"fn f()->i32 { 1 }").unwrap();
        assert_eq!(s.recoverable_repair(0,&image,1).unwrap(),None);
        s.begin_repair(0,&image,2).unwrap();
        s.save_repair_draft(0,&image,2,&c("fn f()->i32 { 1 }")).unwrap();
        let (_,draft,_)=s.repair_paths(0,&image,2).unwrap();
        fs::write(draft,b"fn f()->i32 { 2 }").unwrap();
        assert_eq!(s.recoverable_repair(0,&image,2).unwrap(),None);
        assert!(!s.retryable_repair_intent(0,&image,2).unwrap());
        s.begin_repair(0,&image,3).unwrap();
        s.save_repair_draft(0,&image,3,&c("fn f()->i32 { 3 }")).unwrap();
        s.begin_repair(0,&image,4).unwrap();
        s.save_repair_draft(0,&image,4,&c("fn f()->i32 { 4 }")).unwrap();
        let (_,draft,_)=s.repair_paths(0,&image,4).unwrap();
        fs::write(draft,b"changed").unwrap();
        assert!(s.blackchpok_earlier_recoverable_repair(0,&image,3).unwrap().is_none());
        assert_eq!(s.blackchpok_earlier_recoverable_repair(0,&image,5).unwrap(),
            Some((3,"fn f()->i32 { 3 }".into())));
        assert_eq!(fs::read_to_string(s.repair_paths(0,&image,4).unwrap().1).unwrap(),"changed");
    }
    #[test]
    fn inventory_mismatch_and_orphan_directory_are_refused(){
        let p=Temp::new();let rev="c".repeat(40);let mut src=sources();
        drop(Store::open(&p.0,&rev,&src).unwrap());
        src[0].blob="d".repeat(40);assert!(Store::open(&p.0,&rev,&src).is_err());
        let rev="e".repeat(40);let root=p.0.join(format!("native-drafts-{rev}"));
        fs::create_dir(&root).unwrap();fs::write(root.join("orphan.rs.txt"),b"orphan").unwrap();
        assert!(Store::open(&p.0,&rev,&src).is_err());
    }
}

// Compatibility names refer to the same function definitions.
pub(crate) use self::blackchpok_write_new as write_new;
pub(crate) use self::blackchpok_read as read;
pub use self::blackchpok_verify_handoff as verify_handoff;

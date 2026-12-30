//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RETAINED-CACHE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: IDE read-only consumer of an independently pinned public Explorer snapshot.
//! BOUNDARY: independent exact public snapshot pin or explicitly trusted offline archive reviewer; no native Light Node role,
//! live freshness, signing, network, cache publication or independently minted pin.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{ffi::{OsStr,OsString},path::Path,process::Command,fs::{self,File},io,
    sync::atomic::{AtomicBool,Ordering}};
use crate::{blackchpok_verification::{BlackChpokWorkspaceTools,blackchpok_linked,blackchpok_same_revision,blackchpok_single_link},
    blackchpok_os_sha256::{blackchpok_parse_sha384,blackchpok_sha384_bytes}};
use crate::blackchpok_durable::{blackchpok_lock_writer,blackchpok_unlock_writer};
use crate::{blackchpok_readonly_client::{BlackChpokQueryError as E,blackchpok_run_review_command},
    blackchpok_model_json::{BlackChpokJson as J,blackchpok_decode_json}};
const BLACKCHPOK_CACHE_MAX:usize=1024;
fn blackchpok_digest(value:&str)->bool{
    value.len()==96&&value.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))&&value.bytes().any(|b|b!=b'0')
}
fn blackchpok_height(value:&str)->bool{
    !value.is_empty()&&value.bytes().all(|b|b.is_ascii_digit())&&(value=="0"||!value.starts_with('0'))
        &&value.parse::<u64>().is_ok_and(|v|v<=4096)
}
// Mirror the existing Chain projection invariants at the UI boundary.
// This is not a second ledger verifier or a new source of authority.
fn blackchpok_native_units(value:Option<&J>)->Option<u128>{
    let value=value?.blackchpok_text()?;
    if value.is_empty()||!value.bytes().all(|b|b.is_ascii_digit())
        ||(value.len()>1&&value.starts_with('0')){return None;}
    value.parse().ok()
}
#[derive(Debug,PartialEq,Eq)]
pub(crate) struct BlackChpokCacheProjection{
    pub(crate) genesis:String,
    pub(crate) height:String,
    pub(crate) digests:[String;3],
    pub(crate) decimals:u8,
    // Maximum, lifetime issued, burned and circulating, respectively.
    pub(crate) units:[u128;4],
}
pub(crate) struct BlackChpokCacheObservation{
    pub(crate) projection:BlackChpokCacheProjection,
    pub(crate) bytes:Vec<u8>,
}
fn blackchpok_validate_native(value:Option<&J>)->Result<(u8,[u128;4]),E>{
    let Some(J::Object(fields))=value else{return Err(E::Output);};
    if fields.len()!=7||fields.get("symbol").and_then(J::blackchpok_text)!=Some("CHPOK")
        ||fields.get("mintable")!=Some(&J::Bool(false)){return Err(E::Output);}
    let decimals=match fields.get("decimals"){
        Some(J::Number(n)) if !n.is_empty()&&n.bytes().all(|b|b.is_ascii_digit())
            &&(n.len()==1||!n.starts_with('0'))=>n.parse::<u8>().map_err(|_|E::Output)?,
        _=>return Err(E::Output),
    };
    let maximum=blackchpok_native_units(fields.get("maximum_units")).ok_or(E::Output)?;
    let issued=blackchpok_native_units(fields.get("issued_units")).ok_or(E::Output)?;
    let burned=blackchpok_native_units(fields.get("burned_units")).ok_or(E::Output)?;
    let circulating=blackchpok_native_units(fields.get("circulating_units")).ok_or(E::Output)?;
    let cap=10u128.checked_pow(u32::from(decimals))
        .and_then(|scale|777_000_000u128.checked_mul(scale)).ok_or(E::Output)?;
    if maximum!=cap||issued>maximum||issued.checked_sub(burned)!=Some(circulating){return Err(E::Output);}
    Ok((decimals,[maximum,issued,burned,circulating]))
}
struct BlackChpokCacheQuery<'a>{exe:&'a Path,scope:BlackChpokCacheScope<'a>}
impl<'a> BlackChpokCacheQuery<'a>{
    fn blackchpok_parse(args:&'a[OsString])->Result<Self,E>{
        if args.len()!=5{return Err(E::Arguments);}
        let exe=Path::new(&args[0]);
        let name=if cfg!(windows){"blackchpok_archive_review.exe"}else{"blackchpok_archive_review"};
        if !exe.is_absolute()||exe.file_name()!=Some(OsStr::new(name)){return Err(E::Arguments);}
        Ok(Self{exe,scope:BlackChpokCacheScope::blackchpok_parse(&args[1..])?})
    }
}
struct BlackChpokCacheScope<'a>{cache:&'a Path,genesis:&'a str,height:&'a str,pin:&'a str}
impl<'a> BlackChpokCacheScope<'a>{
    fn blackchpok_parse(args:&'a[OsString])->Result<Self,E>{
        if args.len()!=4{return Err(E::Arguments);}
        let cache=Path::new(&args[0]);
        let genesis=args[1].to_str().ok_or(E::Arguments)?;
        let height=args[2].to_str().ok_or(E::Arguments)?;
        let pin=args[3].to_str().ok_or(E::Arguments)?;
        if !cache.is_absolute()||!blackchpok_digest(genesis)||!blackchpok_height(height)
            ||!blackchpok_digest(pin){return Err(E::Arguments);}
        Ok(Self{cache,genesis,height,pin})
    }
    fn blackchpok_verify_snapshot(&self,bytes:&[u8])->Result<BlackChpokCacheProjection,E>{
        if bytes.is_empty()||bytes.len()>BLACKCHPOK_CACHE_MAX{return Err(E::Output);}
        if blackchpok_sha384_bytes(bytes).map_err(|_|E::Output)?!=blackchpok_parse_sha384(self.pin).ok_or(E::Arguments)?{
            return Err(E::Scope);
        }
        self.blackchpok_validate(bytes)
    }
    fn blackchpok_validate(&self,bytes:&[u8])->Result<BlackChpokCacheProjection,E>{
        if bytes.is_empty()||bytes.len()>BLACKCHPOK_CACHE_MAX||!bytes.ends_with(b"\n"){return Err(E::Output);}
        let J::Object(fields)=blackchpok_decode_json(bytes).map_err(|_|E::Output)?else{return Err(E::Output);};
        let text=|key:&str|fields.get(key).and_then(J::blackchpok_text);
        if text("schema")!=Some("blackchpok-explorer-review-v1")||text("freshness")!=Some("retained-only")
            ||fields.get("live")!=Some(&J::Bool(false))||text("genesis_sha384")!=Some(self.genesis)
            ||!matches!(fields.get("height"),Some(J::Number(n)) if n==self.height){return Err(E::Scope);}
        let digest=|key:&str|text(key).filter(|value|blackchpok_digest(value))
            .map(str::to_owned).ok_or(E::Output);
        let digests=[digest("block_sha384")?,digest("state_sha384")?,digest("record_sha384")?];
        if fields.len()!=9{return Err(E::Output);}
        let (decimals,units)=blackchpok_validate_native(fields.get("native"))?;
        Ok(BlackChpokCacheProjection{genesis:self.genesis.to_owned(),height:self.height.to_owned(),
            digests,decimals,units})
    }
}
pub(crate) fn blackchpok_validate_cache_query(args:&[OsString])->Result<(),E>{
    BlackChpokCacheQuery::blackchpok_parse(args).map(|_|())
}
/// Preserve the explicitly provisioned native archive reviewer path.
/// Independently check the returned bytes with the same OS digest
/// provider as direct reading, not just the child-reported projection.
/// Neither the path nor the child response is a source of authority.
pub(crate) fn blackchpok_cache_query(args:&[OsString],cancel:Option<&AtomicBool>)->Result<Vec<u8>,E>{
    blackchpok_cache_observation(args,cancel).map(|observation|observation.bytes)
}
pub(crate) fn blackchpok_cache_observation(args:&[OsString],cancel:Option<&AtomicBool>)
    ->Result<BlackChpokCacheObservation,E>{
    let query=BlackChpokCacheQuery::blackchpok_parse(args)?;
    let exe=query.exe.canonicalize().map_err(|_|E::Launch)?;
    if !exe.is_file()||exe.file_name()!=query.exe.file_name(){return Err(E::Launch);}
    let mut command=Command::new(exe);
    command.arg("explorer-cache-read").arg(query.scope.cache).arg(query.scope.genesis).arg(query.scope.height).arg(query.scope.pin);
    let bytes=blackchpok_run_review_command(command,cancel)?;
    blackchpok_cache_cancel(cancel)?;
    let projection=query.scope.blackchpok_verify_snapshot(&bytes)?;
    blackchpok_cache_cancel(cancel)?;
    Ok(BlackChpokCacheObservation{projection,bytes})
}
pub(crate) fn blackchpok_validate_direct_cache(args:&[OsString])->Result<(),E>{
    BlackChpokCacheScope::blackchpok_parse(args).map(|_|())
}
// Compatible with the existing native producer's empty marker. Never
// create/open for write, even if an incomplete cache is selected. On Unix
// flock uses the very same kernel lease; Windows share-mode zero fences
// the cooperating writer. Neither is hostile-storage attestation.
struct BlackChpokCacheReadLease{file:File}
impl Drop for BlackChpokCacheReadLease{
    fn drop(&mut self){
        blackchpok_unlock_writer(&self.file);
    }
}
fn blackchpok_private(meta:&fs::Metadata)->bool{
    #[cfg(unix)]{
        use std::os::unix::fs::MetadataExt;
        meta.mode()&0o077==0
    }
    #[cfg(not(unix))]
    {let _=meta;true}
}
fn blackchpok_claim_read_cache(root:&Path)->io::Result<BlackChpokCacheReadLease>{
    let path=root.join("blackchpok_storage.lock");
    let before=fs::symlink_metadata(&path)?;
    if !before.is_file()||before.len()!=0||blackchpok_linked(&before)||!blackchpok_private(&before){
        return Err(io::ErrorKind::InvalidData.into());
    }
    #[cfg(windows)]
    let file={
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(0).custom_flags(0x00200000).open(&path)?
    };
    #[cfg(not(windows))]
    let file=crate::blackchpok_verification::blackchpok_open_read(&path)?;
    blackchpok_lock_writer(&file)?;
    let lease=BlackChpokCacheReadLease{file};
    let meta=lease.file.metadata()?;
    if !blackchpok_single_link(&lease.file)?||!blackchpok_same_revision(&before,&meta){
        return Err(io::ErrorKind::InvalidData.into());
    }
    // On Windows the exclusive share mode itself fences cooperating
    // deletion/replacement. Follow the native producer's Unix pathname
    // recheck rather than opening the already exclusively held marker.
    #[cfg(unix)]
    if !blackchpok_same_revision(&meta,&fs::symlink_metadata(&path)?){
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(lease)
}
fn blackchpok_cache_cancel(cancel:Option<&AtomicBool>)->Result<(),E>{
    if cancel.is_some_and(|v|v.load(Ordering::Acquire)){Err(E::Cancelled)}else{Ok(())}
}
fn blackchpok_cache_contended(error:&io::Error)->bool{
    if error.kind()==io::ErrorKind::WouldBlock{return true;}
    #[cfg(windows)]
    if matches!(error.raw_os_error(),Some(32|33)){return true;}
    false
}
fn blackchpok_read_cache_record(tools:&BlackChpokWorkspaceTools,name:&str,limit:usize)->Result<Vec<u8>,E>{
    let path=tools.blackchpok_workspace().join(name);
    let before=fs::symlink_metadata(&path).map_err(|_|E::Scope)?;
    if !blackchpok_private(&before)||!before.is_file()||blackchpok_linked(&before){return Err(E::Scope);}
    let bytes=tools.blackchpok_read_bounded(name,limit).map_err(|_|E::Scope)?;
    if !blackchpok_same_revision(&before,&fs::symlink_metadata(path).map_err(|_|E::Scope)?){return Err(E::Scope);}
    Ok(bytes)
}
/// Ordinary IDE path: verify the already published immutable public
/// snapshot in-process using the independently retained full digest and
/// exact domain/height. No execution of a reviewer, live freshness,
/// consensus state access, signing, auto-selected pin or cache mutation.
pub(crate) fn blackchpok_direct_cache_observation(args:&[OsString],cancel:Option<&AtomicBool>)
    ->Result<BlackChpokCacheObservation,E>{
    let scope=BlackChpokCacheScope::blackchpok_parse(args)?;
    blackchpok_cache_cancel(cancel)?;
    let meta=fs::symlink_metadata(scope.cache).map_err(|_|E::Scope)?;
    if !meta.is_dir()||blackchpok_linked(&meta)||!blackchpok_private(&meta){return Err(E::Scope);}
    let tools=BlackChpokWorkspaceTools::blackchpok_new(scope.cache).map_err(|_|E::Scope)?;
    let root=tools.blackchpok_workspace();
    let mut lease=None;
    for attempt in 0..=10{
        blackchpok_cache_cancel(cancel)?;
        match blackchpok_claim_read_cache(root){
            Ok(value)=>{lease=Some(value);break;}
            Err(error) if attempt<10&&blackchpok_cache_contended(&error)=>std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(_)=>return Err(E::Scope),
        }
    }
    let _lease=lease.ok_or(E::Scope)?;
    tools.blackchpok_verify_root().map_err(|_|E::Scope)?;
    let mut domain=b"BLACKCHPOK:EXPLORER:CACHE:v1\0".to_vec();
    domain.extend_from_slice(&blackchpok_parse_sha384(scope.genesis).ok_or(E::Arguments)?);
    if blackchpok_read_cache_record(&tools,"blackchpok_review_0000000000000001.bin",domain.len())?!=domain{
        return Err(E::Scope);
    }
    let height=scope.height.parse::<u64>().map_err(|_|E::Arguments)?;
    let bytes=blackchpok_read_cache_record(&tools,&format!("blackchpok_review_{:016x}.bin",height+2),BLACKCHPOK_CACHE_MAX)?;
    tools.blackchpok_verify_root().map_err(|_|E::Scope)?;
    // Hash the bounded immutable copy outside the lease. No filesystem
    // state is accepted as authority and the producer need not wait for
    // the platform hash utility to exit.
    drop(_lease);
    blackchpok_cache_cancel(cancel)?;
    let projection=scope.blackchpok_verify_snapshot(&bytes)?;
    tools.blackchpok_verify_root().map_err(|_|E::Scope)?;
    blackchpok_cache_cancel(cancel)?;
    Ok(BlackChpokCacheObservation{projection,bytes})
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_cache_scope_and_strict_input(){
        let root=std::env::temp_dir().canonicalize().unwrap();
        let exe=root.join(if cfg!(windows){"blackchpok_archive_review.exe"}else{"blackchpok_archive_review"});
        let genesis="11".repeat(48);let pin="22".repeat(48);
        let mut args=vec![exe.into_os_string(),root.into_os_string(),genesis.clone().into(),"0".into(),pin.into()];
        let query=BlackChpokCacheQuery::blackchpok_parse(&args).unwrap();
        let good=format!(r#"{{"schema":"blackchpok-explorer-review-v1","freshness":"retained-only","live":false,"genesis_sha384":"{genesis}","height":0,"block_sha384":"{}","state_sha384":"{}","record_sha384":"{}","native":{{"symbol":"CHPOK","decimals":0,"maximum_units":"777000000","issued_units":"100","burned_units":"1","circulating_units":"99","mintable":false}}}}"#,"33".repeat(48),"44".repeat(48),"55".repeat(48))+"\n";
        let projection=query.scope.blackchpok_validate(good.as_bytes()).unwrap();
        assert_eq!(projection.genesis,genesis);
        assert_eq!(projection.height,"0");
        assert_eq!(projection.digests,["33".repeat(48),"44".repeat(48),"55".repeat(48)]);
        assert_eq!(projection.decimals,0);
        assert_eq!(projection.units,[777000000,100,1,99]);
        let fractional=good.replace("\"decimals\":0","\"decimals\":8")
            .replace("777000000","77700000000000000")
            .replace("\"100\"","\"123456789\"")
            .replace("\"99\"","\"123456788\"");
        let projection=query.scope.blackchpok_validate(fractional.as_bytes()).unwrap();
        assert_eq!(projection.decimals,8);
        assert_eq!(projection.units,[77700000000000000,123456789,1,123456788]);
        for bad in [good.replace("\"live\":false","\"live\":true"),good.replace("\"height\":0","\"height\":1"),
            good.replace(&genesis,&"66".repeat(48)),good.replace("\"height\":0","\"height\":0,\"height\":0"),
            good.trim_end().to_owned(),good.replace("retained-only","live"),
            good.replace("777000000","777000001"),good.replace("\"100\"","\"777000001\""),
            good.replace("\"1\"","\"101\""),good.replace("\"99\"","\"98\""),
            good.replace("\"99\"","\"099\""),good.replace("\"decimals\":0","\"decimals\":255"),
            good.replace("\"mintable\":false","\"mintable\":true"),
            good.replace("\"mintable\":false","\"mintable\":false,\"unexpected\":true"),
            good.replace("\"height\":0","\"height\":0,\"unexpected\":true"),
            good.replace("\"symbol\":\"CHPOK\"","\"symbol\":\"OTHER\"")]{
            assert!(query.scope.blackchpok_validate(bad.as_bytes()).is_err());
        }
        // Native cache consumption with no external reviewer executable.
        let folder=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_direct_cache_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&folder).unwrap();
        struct BlackChpokTemp(std::path::PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let folder=BlackChpokTemp(folder);
        #[cfg(unix)]{
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&folder.0,fs::Permissions::from_mode(0o700)).unwrap();
        }
        let write=|name:&str,bytes:&[u8]|{
            let path=folder.0.join(name);fs::write(&path,bytes).unwrap();
            #[cfg(unix)]{
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path,fs::Permissions::from_mode(0o600)).unwrap();
            }
        };
        let hash=blackchpok_sha384_bytes(good.as_bytes()).unwrap();
        let pin=hash.iter().map(|b|format!("{b:02x}")).collect::<String>();
        let mut direct=vec![folder.0.clone().into_os_string(),genesis.clone().into(),"0".into(),pin.into()];
        assert!(blackchpok_direct_cache_observation(&direct,None).is_err());
        assert!(fs::read_dir(&folder.0).unwrap().next().is_none());
        write("blackchpok_storage.lock",b"");
        let mut domain=b"BLACKCHPOK:EXPLORER:CACHE:v1\0".to_vec();
        domain.extend_from_slice(&blackchpok_parse_sha384(&genesis).unwrap());
        write("blackchpok_review_0000000000000001.bin",&domain);
        write("blackchpok_review_0000000000000002.bin",good.as_bytes());
        assert_eq!(blackchpok_direct_cache_observation(&direct,None).unwrap().bytes,good.as_bytes());
        let held=blackchpok_claim_read_cache(&folder.0).unwrap();
        assert!(blackchpok_claim_read_cache(&folder.0).is_err());
        drop(held);
        assert!(blackchpok_claim_read_cache(&folder.0).is_ok());
        let scope=BlackChpokCacheScope::blackchpok_parse(&direct).unwrap();
        assert!(scope.blackchpok_verify_snapshot(good.as_bytes()).is_ok());
        let altered=good.replace(&"33".repeat(48),&"66".repeat(48));
        assert!(scope.blackchpok_validate(altered.as_bytes()).is_ok());
        assert!(matches!(scope.blackchpok_verify_snapshot(altered.as_bytes()),Err(E::Scope)));
        write("blackchpok_review_0000000000000001.bin",b"foreign");
        assert!(matches!(blackchpok_direct_cache_observation(&direct,None),Err(E::Scope)));
        write("blackchpok_review_0000000000000001.bin",&domain);
        assert!(matches!(blackchpok_direct_cache_observation(&direct,Some(&AtomicBool::new(true))),Err(E::Cancelled)));
        direct[3]="ff".repeat(48).into();
        assert!(matches!(blackchpok_direct_cache_observation(&direct,None),Err(E::Scope)));
        assert_eq!(fs::read(folder.0.join("blackchpok_review_0000000000000002.bin")).unwrap(),good.as_bytes());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(),3);
        args[3]="01".into();assert!(blackchpok_validate_cache_query(&args).is_err());
        args[3]="0".into();args[4]="00".repeat(48).into();assert!(blackchpok_validate_cache_query(&args).is_err());
    }
}

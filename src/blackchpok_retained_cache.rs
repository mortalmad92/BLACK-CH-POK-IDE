//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RETAINED-CACHE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: IDE read-only consumer of an independently pinned public Explorer snapshot.
//! BOUNDARY: explicitly trusted offline archive reviewer; no native Light Node role,
//! live freshness, signing, network, cache publication or independently minted pin.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{ffi::{OsStr,OsString},path::Path,process::Command,sync::atomic::AtomicBool};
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
struct BlackChpokCacheQuery<'a>{exe:&'a Path,cache:&'a Path,genesis:&'a str,height:&'a str,pin:&'a str}
impl<'a> BlackChpokCacheQuery<'a>{
    fn blackchpok_parse(args:&'a[OsString])->Result<Self,E>{
        if args.len()!=5{return Err(E::Arguments);}
        let exe=Path::new(&args[0]);let cache=Path::new(&args[1]);
        let name=if cfg!(windows){"blackchpok_archive_review.exe"}else{"blackchpok_archive_review"};
        let genesis=args[2].to_str().ok_or(E::Arguments)?;
        let height=args[3].to_str().ok_or(E::Arguments)?;
        let pin=args[4].to_str().ok_or(E::Arguments)?;
        if !exe.is_absolute()||exe.file_name()!=Some(OsStr::new(name))||!cache.is_absolute()
            ||!blackchpok_digest(genesis)||!blackchpok_height(height)||!blackchpok_digest(pin){return Err(E::Arguments);}
        Ok(Self{exe,cache,genesis,height,pin})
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
/// Full digest validation is performed by the existing native archive
/// reviewer with its established crypto provider. The IDE trusts the
/// explicitly provisioned reviewer, never a filename or response alone
/// as a new source of authority. Only an exact retained snapshot is shown.
pub(crate) fn blackchpok_cache_query(args:&[OsString],cancel:Option<&AtomicBool>)->Result<Vec<u8>,E>{
    blackchpok_cache_observation(args,cancel).map(|observation|observation.bytes)
}
pub(crate) fn blackchpok_cache_observation(args:&[OsString],cancel:Option<&AtomicBool>)
    ->Result<BlackChpokCacheObservation,E>{
    let query=BlackChpokCacheQuery::blackchpok_parse(args)?;
    let exe=query.exe.canonicalize().map_err(|_|E::Launch)?;
    if !exe.is_file()||exe.file_name()!=query.exe.file_name(){return Err(E::Launch);}
    let mut command=Command::new(exe);
    command.arg("explorer-cache-read").arg(query.cache).arg(query.genesis).arg(query.height).arg(query.pin);
    let bytes=blackchpok_run_review_command(command,cancel)?;
    let projection=query.blackchpok_validate(&bytes)?;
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
        let projection=query.blackchpok_validate(good.as_bytes()).unwrap();
        assert_eq!(projection.genesis,genesis);
        assert_eq!(projection.height,"0");
        assert_eq!(projection.digests,["33".repeat(48),"44".repeat(48),"55".repeat(48)]);
        assert_eq!(projection.decimals,0);
        assert_eq!(projection.units,[777000000,100,1,99]);
        let fractional=good.replace("\"decimals\":0","\"decimals\":8")
            .replace("777000000","77700000000000000")
            .replace("\"100\"","\"123456789\"")
            .replace("\"99\"","\"123456788\"");
        let projection=query.blackchpok_validate(fractional.as_bytes()).unwrap();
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
            assert!(query.blackchpok_validate(bad.as_bytes()).is_err());
        }
        args[3]="01".into();assert!(blackchpok_validate_cache_query(&args).is_err());
        args[3]="0".into();args[4]="00".repeat(48).into();assert!(blackchpok_validate_cache_query(&args).is_err());
    }
}

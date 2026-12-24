//! Native read-only client for the existing independent CHPOK chain.
//! Local health and session authentication NEVER grant wallet/OWNER rights.
use crate::native_migration::{decode_json,Json};
#[cfg(any(windows,test))]
use crate::native_local_model::quote;
use std::{io::{Read,Write},net::{Ipv4Addr,SocketAddrV4,TcpStream},time::{Duration,Instant}};
#[cfg(windows)]
#[path="native_chain_windows.rs"]
mod windows;
#[path="blackchpok_recovery_phrase.rs"]
pub mod blackchpok_recovery_phrase;
/// Canonical legacy CHPOK network signing identity, not an input from the UI.
pub(crate) const BLACKCHPOK_OWNER_SIGNING_PUBLIC:&str="7eb67c2b757f40cf1a918a135a776b8e8a166868607d06ab803154c30a788146";
/// M29 needs a live native wallet OWNER proof. No issuer exists in the
/// health/control client. In particular, a successful cabinet request is
/// not a login. Do not deserialize grants from disk or accept a UI flag.
#[derive(Clone)]
pub struct OwnerDevelopmentGrant(std::sync::Arc<OwnerSession>);
struct OwnerSession {
    expires: Instant,
    revoked: std::sync::atomic::AtomicBool,
}
impl OwnerDevelopmentGrant {
    // Match a specific login, never just a role or the same account after re-login.
    fn matches(&self, current: Option<&Self>, now: Instant) -> bool {
        current.is_some_and(|other| std::sync::Arc::ptr_eq(&self.0, &other.0))
            && now < self.0.expires
            && !self.0.revoked.load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn current(&self) -> bool {
        self.matches(owner_development_grant().as_ref(), Instant::now())
    }
}
#[test]
fn owner_session_requires_same_live_login_and_denies_revoked_or_expired_work() {
    let now=Instant::now();
    let expires=now+Duration::from_secs(1);
    let login=|| OwnerDevelopmentGrant(std::sync::Arc::new(OwnerSession{
        expires,revoked:std::sync::atomic::AtomicBool::new(false)
    }));
    let grant=login();
    let worker=grant.clone();
    assert!(worker.matches(Some(&grant),now));
    assert!(!worker.matches(None,now));
    assert!(!worker.matches(Some(&login()),now));
    assert!(!worker.matches(Some(&grant),expires));
    grant.0.revoked.store(true,std::sync::atomic::Ordering::Release);
    assert!(!worker.matches(Some(&grant),now));
    assert!(!worker.current());
}
pub fn blackchpok_owner_development_grant() -> Option<OwnerDevelopmentGrant> { None }

// Read-only mounted-vault discovery. A found folder is not an authenticated
// wallet, proof of synchronization, or a cloud account credential.
use std::{collections::BTreeSet,ffi::OsStr,path::{Path,PathBuf}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokVaultStatus {
    Located, InitializationRequired, Unavailable, Ambiguous, InvalidConfiguration, InspectionIncomplete,
    PinnedCopiesMatch, PinnedCopiesMissing, PinnedCopiesConflict, NativeCheckpointUnavailable,
}

// Deliberately no Debug: the selected local path is private metadata.
pub enum BlackchpokVaultDiscovery {
    Existing(PathBuf),
    Status(BlackchpokVaultStatus),
}
impl BlackchpokVaultDiscovery {
    pub fn blackchpok_status(&self)->BlackchpokVaultStatus{
        match self{Self::Existing(_)=>BlackchpokVaultStatus::Located,Self::Status(s)=>*s}
    }
}

pub fn blackchpok_chain_directory()->Option<PathBuf>{
    let home=std::env::home_dir()?;
    Some(home.join(if cfg!(windows){"AppData/Roaming/BlackChpokIDE/chain"}else{".local/share/BlackChpokIDE/chain"}))
}

fn blackchpok_path_contains(parent:&Path,child:&Path)->bool{
    #[cfg(windows)]{
        // Conservative case-folded component comparison for Windows aliases.
        child.components().map(|c|c.as_os_str().to_string_lossy().to_lowercase())
            .zip(parent.components().map(|c|c.as_os_str().to_string_lossy().to_lowercase()))
            .all(|(a,b)|a==b) && child.components().count()>=parent.components().count()
    }
    #[cfg(not(windows))]{child.starts_with(parent)}
}
fn blackchpok_paths_overlap(a:&Path,b:&Path)->bool{
    blackchpok_path_contains(a,b)||blackchpok_path_contains(b,a)
}
fn blackchpok_directory(path:&Path)->std::io::Result<Option<PathBuf>>{
    match std::fs::symlink_metadata(path){
        Ok(info) if info.is_dir()&&!info.file_type().is_symlink()=>std::fs::canonicalize(path).map(Some),
        Ok(_)=>Ok(None),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),
        #[cfg(windows)]
        Err(e) if matches!(e.raw_os_error(),Some(15|21))=>Ok(None), // missing drive / not ready
        Err(e)=>Err(e),
    }
}
fn blackchpok_configured_path(value:&OsStr,home:&Path)->Option<PathBuf>{
    let text=value.to_str()?.trim();
    if text.is_empty(){return None;}
    let path=Path::new(text);
    if text=="~"{Some(home.to_owned())}
    else if let Ok(rest)=path.strip_prefix("~"){Some(home.join(rest))}
    else{Some(path.to_owned())}
}

fn blackchpok_select_vault(local:&Path,home:&Path,configured:Option<&OsStr>,roots:&[PathBuf])->BlackchpokVaultDiscovery{
    use BlackchpokVaultDiscovery as D;
    use BlackchpokVaultStatus as S;
    let local=match std::fs::canonicalize(local){Ok(p)=>p,Err(_)=>return D::Status(S::InspectionIncomplete)};
    if let Some(value)=configured{
        let Some(path)=blackchpok_configured_path(value,home) else{return D::Status(S::InvalidConfiguration)};
        if !path.is_absolute(){return D::Status(S::InvalidConfiguration);}
        return match blackchpok_directory(&path){
            Ok(Some(resolved)) if !blackchpok_paths_overlap(&local,&resolved)=>D::Existing(resolved),
            _=>D::Status(S::InvalidConfiguration),
        };
    }
    let mut existing=BTreeSet::new();
    let mut empty=BTreeSet::new();
    for root in roots{
        let resolved_root=match blackchpok_directory(root){
            Ok(Some(path))=>path,Ok(None)=>continue,Err(_)=>return D::Status(S::InspectionIncomplete),
        };
        let vault=root.join("BlackChpokIDE_Vault");
        match blackchpok_directory(&vault){
            Ok(Some(path)) if !blackchpok_paths_overlap(&local,&path)=>{existing.insert(path);},
            Ok(Some(_))=>(),
            Ok(None)=>{
                // A symlink or non-directory is not a missing destination.
                match std::fs::symlink_metadata(&vault){
                    Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{
                        let recognized=root.file_name().and_then(OsStr::to_str)
                            .is_some_and(|n|matches!(n,"My Drive"|"Мій диск"|"Мой диск"|"Google Drive"));
                        if recognized&&!blackchpok_paths_overlap(&local,&resolved_root.join("BlackChpokIDE_Vault")){
                            empty.insert(resolved_root);
                        }
                    },
                    Err(_)=>return D::Status(S::InspectionIncomplete),
                    Ok(_)=>(),
                }
            },
            Err(_)=>return D::Status(S::InspectionIncomplete),
        }
    }
    // Never select by ordering or by the contents of private key files.
    if existing.len()==1{return D::Existing(existing.into_iter().next().unwrap());}
    if existing.len()>1{return D::Status(S::Ambiguous);}
    let leaves=empty.iter().filter(|p|!empty.iter().any(|other|*p!=other&&blackchpok_path_contains(p,other))).count();
    D::Status(match leaves{0=>S::Unavailable,1=>S::InitializationRequired,_=>S::Ambiguous})
}

/// Discover without creating directories, reading wallet bytes or writing keys.
/// Explicit configuration is authoritative even when invalid or offline.
pub fn blackchpok_discover_drive()->BlackchpokVaultDiscovery{
    use BlackchpokVaultDiscovery as D;
    use BlackchpokVaultStatus as S;
    let Some(home)=std::env::home_dir() else{return D::Status(S::InspectionIncomplete)};
    let Some(local)=blackchpok_chain_directory() else{return D::Status(S::InspectionIncomplete)};
    let configured=std::env::var_os("BLACKCHPOK_VAULT_DIR")
        .filter(|s|s.to_str().map_or(true,|v|!v.trim().is_empty()));
    if let Some(value)=configured.as_deref(){
        return blackchpok_select_vault(&local,&home,Some(value),&[]);
    }
    let mut roots=Vec::new();
    #[cfg(windows)]{
        match windows::blackchpok_drive_registry_roots(){
            Ok(paths)=>roots.extend(paths),
            Err(())=>return D::Status(S::InspectionIncomplete),
        }
        for letter in b"GHIJKLMNOPQRSTUVWXYZDEF"{
            let drive=PathBuf::from(format!("{}:\\",char::from(*letter)));
            for sub in ["My Drive","Мій диск","Мой диск",""]{roots.push(drive.join(sub));}
        }
    }
    roots.extend([home.join("Google Drive").join("My Drive"),home.join("Google Drive")]);
    #[cfg(target_os="macos")]{
        match std::fs::read_dir(home.join("Library").join("CloudStorage")){
            Ok(entries)=>{
                for (index,entry) in entries.enumerate(){
                    if index>=256{return D::Status(S::InspectionIncomplete);}
                    let entry=match entry{Ok(v)=>v,Err(_)=>return D::Status(S::InspectionIncomplete)};
                    if entry.file_name().to_string_lossy().starts_with("GoogleDrive-"){
                        roots.extend([entry.path().join("My Drive"),entry.path()]);
                    }
                }
            },
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),
            Err(_)=>return D::Status(S::InspectionIncomplete),
        }
    }
    blackchpok_select_vault(&local,&home,None,&roots)
}

/// Metadata-only launch admission, not wallet authentication or ledger audit.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokChainEvidenceError{History,Wallet}
fn blackchpok_regular_evidence(root:&Path,name:&str,maximum:Option<u64>)->bool{
    let path=root.join(name);
    let Ok(info)=path.symlink_metadata() else{return false;};
    if !info.is_file()||info.file_type().is_symlink()||info.len()==0||
        maximum.is_some_and(|limit|info.len()>limit){return false;}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes()&0x400!=0{return false;}
    }
    path.canonicalize().ok().as_ref()==Some(&path)
}
fn blackchpok_revision_evidence(root:&Path)->bool{
    let path=root.join("encrypted_key_revisions");
    let Ok(info)=path.symlink_metadata() else{return false;};
    if !info.is_dir()||info.file_type().is_symlink(){return false;}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes()&0x400!=0{return false;}
    }
    path.canonicalize().ok().as_ref()==Some(&path)
}
pub fn blackchpok_existing_chain_evidence(directory:&Path)->Result<(),BlackchpokChainEvidenceError>{
    use BlackchpokChainEvidenceError as E;
    let root=directory.canonicalize().map_err(|_|E::History)?;
    if !blackchpok_regular_evidence(&root,"chpok_ledger.json",None){return Err(E::History);}
    if blackchpok_regular_evidence(&root,"chpok_wallet.key",None)||
        blackchpok_regular_evidence(&root,".encrypted_wallet_startup.json",Some(512))||
        blackchpok_regular_evidence(&root,".encrypted_wallet_required",Some(512))||
        blackchpok_regular_evidence(&root,"chpok_wallet.key.enc",None)||
        blackchpok_revision_evidence(&root){return Ok(());}
    Err(E::Wallet)
}

// Ciphertext comparison for the existing immutable revision layout.
// No authority is inferred from identical ciphertext or a supplied digest.
const BLACKCHPOK_ENVELOPE_LIMIT:usize=1024*1024;
// Exact Python v2 format. A valid envelope is NOT an authenticated payload.
// Legacy v1 remains readable through its existing Python migration path.
const BLACKCHPOK_VAULT_V2_AAD:&[u8]=b"BlackChpokIDE:vault:v2:Argon2id:64MiB:3:4:AES-256-GCM";
struct BlackchpokVaultEnvelope{
    salt:[u8;16],nonce:[u8;12],cipher:Vec<u8>,
}
fn blackchpok_parse_vault_envelope(raw:&[u8])->Option<BlackchpokVaultEnvelope>{
    use crate::blackchpok_discovery::blackchpok_strict_base64;
    if raw.is_empty()||raw.len()>BLACKCHPOK_ENVELOPE_LIMIT{return None;}
    let decoded=blackchpok_strict_base64(std::str::from_utf8(raw).ok()?)?;
    let Json::Object(fields)=decode_json(&decoded).ok()? else{return None};
    if fields.len()!=4||fields.get("v")!=Some(&Json::Number("2".into())){return None;}
    let salt=blackchpok_strict_base64(fields.get("salt")?.text()?)?.try_into().ok()?;
    let nonce=blackchpok_strict_base64(fields.get("nonce")?.text()?)?.try_into().ok()?;
    let cipher=blackchpok_strict_base64(fields.get("cipher")?.text()?)?;
    if cipher.len()<16{return None;}
    Some(BlackchpokVaultEnvelope{salt,nonce,cipher})
}
#[cfg(test)]
const BLACKCHPOK_V2_FIXTURE:&[u8]=b"eyJ2IjogMiwgInNhbHQiOiAiQUFFQ0F3UUZCZ2NJQ1FvTERBME9Edz09IiwgIm5vbmNlIjogIkFBRUNBd1FGQmdjSUNRb0wiLCAiY2lwaGVyIjogIllHelFZQ3FudXdIYUNHZ2lueTYrVFA4WlB6TFZDUWo4QjRUbjU4ZEpHaGc9In0=";
#[cfg(all(test,windows))]
const BLACKCHPOK_V2_FIXTURE_KEY:[u8;32]=[0x8a,0x42,0xf1,0x0f,0x0e,0x33,0xfa,0x16,0x01,0xeb,0xee,0x9b,0x46,0xfe,0x25,0xb4,0xc6,0x20,0x7f,0x34,0xae,0xe1,0x41,0x67,0x32,0x5b,0xe9,0xc5,0xf4,0xd0,0x72,0xf2];
// Authenticator arithmetic from the existing Python six-digit login contract.
// This is only a factor verifier; it cannot issue a session or approve payments.
#[cfg(any(windows,test))]
fn blackchpok_totp_digits(digest:&[u8;20])->[u8;6]{
    let offset=usize::from(digest[19]&15);
    let mut code=(u32::from_be_bytes([digest[offset],digest[offset+1],digest[offset+2],digest[offset+3]])&0x7fff_ffff)%1_000_000;
    let mut digits=[b'0';6];
    for digit in digits.iter_mut().rev(){*digit+= (code%10) as u8;code/=10;}
    digits
}
#[cfg(any(windows,test))]
fn blackchpok_equal_bytes(left:&[u8],right:&[u8])->bool{
    if left.len()!=right.len(){return false;}
    let mut diff=0u8;
    for (a,b) in left.iter().zip(right){diff|=a^b;}
    std::hint::black_box(diff)==0
}
#[cfg(any(windows,test))]
fn blackchpok_match_totp(
    code:&str,unix_seconds:u64,mut mac:impl FnMut(u64)->Result<[u8;20],Error>,
)->Result<bool,Error>{
    // The primitive preserves Python's existing +/-120s tolerance. A
    // production caller must still enforce lockout, identity and replay rules.
    if code.len()!=6||!code.bytes().all(|b|b.is_ascii_digit()){return Ok(false);}
    let counter=unix_seconds/30;
    let mut matched=false;
    for delta in -4i64..=4{
        let Some(step)=counter.checked_add_signed(delta) else{continue};
        let digest=mac(step)?;
        matched|=blackchpok_equal_bytes(&blackchpok_totp_digits(&digest),code.as_bytes());
    }
    Ok(matched)
}

fn blackchpok_is_hex(value:&str,len:usize)->bool{
    value.len()==len&&value.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f'))
}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum BlackchpokReplicaCheck{MatchingCiphertext,Missing,Conflict}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum BlackchpokRevisionRole{Member,Owner}
#[derive(Clone,PartialEq,Eq)]
pub struct BlackchpokRevisionPin{
    revision:String,manifest:String,cipher:Option<String>,role:BlackchpokRevisionRole
}
impl BlackchpokRevisionPin{
    /// Digests must originate from the independently trusted native policy.
    /// This validates syntax only; it does not authenticate the source.
    pub fn blackchpok_new(role:BlackchpokRevisionRole,revision:&str,manifest:&str,cipher:Option<&str>)->Option<Self>{
        if !blackchpok_is_hex(revision,32)||!blackchpok_is_hex(manifest,64)||
            cipher.is_some_and(|v|!blackchpok_is_hex(v,64))||
            (role==BlackchpokRevisionRole::Owner&&cipher.is_none()){return None;}
        Some(Self{revision:revision.into(),manifest:manifest.into(),cipher:cipher.map(str::to_owned),role})
    }
}
// Authenticate the existing role-specific manifest, not the identity of
// the person who supplied the pin. OWNER's public key is the canonical
// Python network identity, not an input selected by the UI.
#[cfg(any(windows,test))]
fn blackchpok_manifest_binds_cipher(pin:&BlackchpokRevisionPin,raw:&[u8],cipher_digest:&str)->bool{
    if !blackchpok_is_hex(cipher_digest,64)||
        pin.cipher.as_ref().is_some_and(|expected|expected!=cipher_digest){return false;}
    let Ok(Json::Object(fields))=decode_json(raw) else{return false};
    if fields.get("revision").and_then(Json::text)!=Some(pin.revision.as_str()){return false;}
    match pin.role{
        BlackchpokRevisionRole::Member=>{
            fields.len()==3&&fields.get("format").and_then(Json::text)==Some("blackchpok-revision-v1")&&
                matches!(fields.get("keys"),Some(Json::Object(keys)) if keys.len()==1&&
                    keys.get("wallet").and_then(Json::text)==Some(cipher_digest))
        },
        BlackchpokRevisionRole::Owner=>{
            fields.len()==4&&fields.get("format").and_then(Json::text)==Some("blackchpok-owner-revision-v1")&&
                fields.get("owner_public").and_then(Json::text)==Some(BLACKCHPOK_OWNER_SIGNING_PUBLIC)&&
                fields.get("key_sha256").and_then(Json::text)==Some(cipher_digest)
        },
    }
}

// Borrow the exact ASCII fields emitted by the Python key-wrapper writer.
// Do not copy secret-bearing base64 into the general JSON decoder.
#[cfg(any(windows,test))]
fn blackchpok_wrapper_whitespace(input:&str)->&str{
    input.trim_start_matches(|ch:char|matches!(ch,' '|'\t'|'\r'|'\n'))
}
#[cfg(any(windows,test))]
fn blackchpok_wrapper_token<'a>(input:&mut &'a str,token:char)->Option<()>{
    *input=blackchpok_wrapper_whitespace(*input).strip_prefix(token)?;
    Some(())
}
#[cfg(any(windows,test))]
fn blackchpok_wrapper_string<'a>(input:&mut &'a str)->Option<&'a str>{
    let text=blackchpok_wrapper_whitespace(*input).strip_prefix('"')?;
    let (value,rest)=text.split_once('"')?;
    if !value.bytes().all(|b|matches!(b,0x20..=0x7e)&&b!=b'\\'){return None;}
    *input=rest;
    Some(value)
}
#[cfg(any(windows,test))]
fn blackchpok_key_wrapper_matches_role(raw:&[u8],role:BlackchpokRevisionRole)->Option<()>{
    use crate::blackchpok_discovery::blackchpok_base64_decoded_len;
    if raw.is_empty()||raw.len()>BLACKCHPOK_ENVELOPE_LIMIT{return None;}
    let mut input=std::str::from_utf8(raw).ok()?;
    blackchpok_wrapper_token(&mut input,'{')?;
    let mut format=None;let mut kind=None;let mut key=None;
    for index in 0..3{
        if index!=0{blackchpok_wrapper_token(&mut input,',')?;}
        let name=blackchpok_wrapper_string(&mut input)?;
        blackchpok_wrapper_token(&mut input,':')?;
        let value=blackchpok_wrapper_string(&mut input)?;
        let field=match name{"format"=>&mut format,"kind"=>&mut kind,"key"=>&mut key,_=>return None};
        if field.replace(value).is_some(){return None;}
    }
    blackchpok_wrapper_token(&mut input,'}')?;
    if !blackchpok_wrapper_whitespace(input).is_empty(){return None;}
    let expected=match role{BlackchpokRevisionRole::Member=>"wallet",BlackchpokRevisionRole::Owner=>"owner"};
    if format!=Some("blackchpok-key-v1")||kind!=Some(expected){return None;}
    let size=blackchpok_base64_decoded_len(key?)?;
    if !(1..=256*1024).contains(&size){return None;}
    Some(())
}

/// Candidate-only composition boundary. The caller supplies an independent
/// revision pin, ciphertext snapshots and the exact fixed-cost KDF.
/// Success authenticates both envelopes, manifest binding and role-specific
/// key wrapper. It does not validate embedded key identity, local/cloud file pair,
/// ledger anchor, native checkpoint freshness, PIN, TOTP or any session.
/// No decrypted key bytes are returned or passed to a callback.
#[cfg(windows)]
pub fn blackchpok_authenticate_revision_envelopes(
    pin:&BlackchpokRevisionPin,manifest:&[u8],cipher:&[u8],
    mut derive:impl FnMut(&[u8;16],&mut [u8;32])->Result<(),Error>,
)->Result<(),Error>{
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    if manifest.len()>BLACKCHPOK_ENVELOPE_LIMIT||cipher.len()>BLACKCHPOK_ENVELOPE_LIMIT||
        blackchpok_sha256(manifest)!=pin.manifest{return Err(Error::InvalidResponse);}
    let digest=blackchpok_sha256(cipher);
    if pin.cipher.as_ref().is_some_and(|expected|expected!=&digest){return Err(Error::InvalidResponse);}
    let manifest_envelope=blackchpok_parse_vault_envelope(manifest).ok_or(Error::InvalidResponse)?;
    let key_envelope=blackchpok_parse_vault_envelope(cipher).ok_or(Error::InvalidResponse)?;
    {
        let plain=windows::blackchpok_open_v2_with_derivation(&manifest_envelope,&mut derive)?;
        if !blackchpok_manifest_binds_cipher(pin,plain.blackchpok_bytes(),&digest){return Err(Error::InvalidResponse);}
    }
    // Validate the authenticated wrapper without allocating decoded secrets.
    let plain=windows::blackchpok_open_v2_with_derivation(&key_envelope,&mut derive)?;
    blackchpok_key_wrapper_matches_role(plain.blackchpok_bytes(),pin.role).ok_or(Error::InvalidResponse)
}

fn blackchpok_read_replica_pair(local:&Path,cloud:&Path,relative:&Path,expected:Option<&str>,strict_v2:bool)->std::io::Result<(BlackchpokReplicaCheck,Option<Vec<u8>>)> {
    use crate::native_durable::blackchpok_read_verified_file;
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    use BlackchpokReplicaCheck as R;
    let left=blackchpok_read_verified_file(local,relative,BLACKCHPOK_ENVELOPE_LIMIT)?;
    let right=blackchpok_read_verified_file(cloud,relative,BLACKCHPOK_ENVELOPE_LIMIT)?;
    for file in [left.as_ref(),right.as_ref()].into_iter().flatten(){
        if (strict_v2&&blackchpok_parse_vault_envelope(&file.bytes).is_none())||expected.is_some_and(|digest|blackchpok_sha256(&file.bytes)!=digest){return Ok((R::Conflict,None));}
    }
    match (left,right){
        (Some(a),Some(b)) if a.blackchpok_same_file(&b)||a.bytes!=b.bytes=>Ok((R::Conflict,None)),
        (Some(a),Some(_))=>Ok((R::MatchingCiphertext,Some(a.bytes))),
        _=>Ok((R::Missing,None)),
    }
}
/// Inspect only a supplied, exact revision. No latest pointer, writes,
/// plaintext fallback, unlock or wallet rights. A member ciphertext
/// still requires authentication against the decrypted manifest.
pub fn blackchpok_check_pinned_replicas(local:&Path,cloud:&Path,pin:&BlackchpokRevisionPin)->std::io::Result<BlackchpokReplicaCheck>{
    blackchpok_check_revision(local,cloud,pin,false)
}
fn blackchpok_check_revision(local:&Path,cloud:&Path,pin:&BlackchpokRevisionPin,strict_v2:bool)->std::io::Result<BlackchpokReplicaCheck>{
    blackchpok_read_revision_material(local,cloud,pin,strict_v2).map(|(status,_)|status)
}
#[derive(PartialEq,Eq)]
struct BlackchpokRevisionMaterial{manifest:Vec<u8>,cipher:Vec<u8>}
fn blackchpok_read_revision_material(local:&Path,cloud:&Path,pin:&BlackchpokRevisionPin,strict_v2:bool)
    ->std::io::Result<(BlackchpokReplicaCheck,Option<BlackchpokRevisionMaterial>)>{
    use crate::native_durable::blackchpok_checked_read_path;
    use BlackchpokReplicaCheck as R;
    let local_resolved=local.canonicalize()?;
    let cloud_resolved=cloud.canonicalize()?;
    if blackchpok_paths_overlap(&local_resolved,&cloud_resolved){return Ok((R::Conflict,None));}
    let owner=pin.role==BlackchpokRevisionRole::Owner;
    let root=PathBuf::from(if owner{"encrypted_owner_revisions"}else{"encrypted_key_revisions"}).join(&pin.revision);
    let unexpected=root.join(if owner{"chpok_wallet.key.enc"}else{"owner_master.key.enc"});
    if blackchpok_checked_read_path(local,&unexpected)?.is_some()||
        blackchpok_checked_read_path(cloud,&unexpected)?.is_some(){
        return Ok((R::Conflict,None));
    }
    let (manifest_status,manifest)=blackchpok_read_replica_pair(local,cloud,&root.join("revision.manifest.enc"),Some(&pin.manifest),strict_v2)?;
    let (key_status,cipher)=blackchpok_read_replica_pair(local,cloud,&root.join(if owner{"owner_master.key.enc"}else{"chpok_wallet.key.enc"}),pin.cipher.as_deref(),strict_v2)?;
    let status=blackchpok_merge_replica_checks(manifest_status,key_status);
    let material=match (manifest,cipher){
        (Some(manifest),Some(cipher)) if status==R::MatchingCiphertext=>Some(BlackchpokRevisionMaterial{manifest,cipher}),
        _=>None,
    };
    Ok((status,material))
}
fn blackchpok_merge_replica_checks(a:BlackchpokReplicaCheck,b:BlackchpokReplicaCheck)->BlackchpokReplicaCheck{
    use BlackchpokReplicaCheck as R;
    match (a,b){(R::Conflict,_)|(_,R::Conflict)=>R::Conflict,(R::Missing,_)|(_,R::Missing)=>R::Missing,_=>R::MatchingCiphertext}
}

// Read only the selected native startup policy and its independent pins.
// Nothing here opens an encrypted wallet or establishes a cabinet session.
fn blackchpok_valid_address(value:&str)->bool{
    value.strip_prefix("chpok1").is_some_and(|id|(38..=64).contains(&id.len())&&blackchpok_is_hex(id,id.len()))
}
#[derive(Clone,PartialEq,Eq)]
struct BlackchpokStartupPolicy{address:String,owner:Option<BlackchpokRevisionPin>}
fn blackchpok_parse_startup(raw:&[u8])->Option<BlackchpokStartupPolicy>{
    let text=std::str::from_utf8(raw).ok()?;
    if blackchpok_valid_address(text){return Some(BlackchpokStartupPolicy{address:text.into(),owner:None});}
    let Json::Object(fields)=decode_json(raw).ok()? else{return None};
    if fields.len()!=3||fields.get("format")!=Some(&Json::Number("2".into())){return None;}
    let address=fields.get("address")?.text()?;
    if !blackchpok_valid_address(address){return None;}
    let owner=match fields.get("owner")?{
        Json::Null=>None,
        Json::Array(items) if items.len()==3=>Some(BlackchpokRevisionPin::blackchpok_new(
            BlackchpokRevisionRole::Owner,items[0].text()?,items[1].text()?,Some(items[2].text()?))?),
        _=>return None,
    };
    Some(BlackchpokStartupPolicy{address:address.into(),owner})
}
fn blackchpok_parse_checkpoint(raw:&[u8])->Option<BlackchpokRevisionPin>{
    let Json::Object(fields)=decode_json(raw).ok()? else{return None};
    if fields.len()!=2{return None;}
    BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Member,
        fields.get("revision")?.text()?,fields.get("manifest_sha256")?.text()?,None)
}
fn blackchpok_valid_marker(raw:&[u8],address:&str)->bool{
    let Ok(Json::Object(fields))=decode_json(raw) else{return false};
    fields.len()==2&&fields.get("format").and_then(Json::text)==Some("encrypted-wallet-startup-v1")&&
        fields.get("address").and_then(Json::text)==Some(address)
}
fn blackchpok_parse_ledger_anchor(raw:&[u8])->Option<(u64,String)>{
    let Json::Object(fields)=decode_json(raw).ok()? else{return None};
    if fields.len()!=2{return None;}
    let Json::Number(n)=fields.get("height")? else{return None};
    if n.is_empty()||!n.bytes().all(|b|b.is_ascii_digit()){return None;}
    let height=n.parse::<u64>().ok()?;
    let hash=fields.get("block_hash")?.text()?;
    if !blackchpok_is_hex(hash,64){return None;}
    Some((height,hash.to_owned()))
}
fn blackchpok_valid_anchor(raw:&[u8])->bool{
    blackchpok_parse_ledger_anchor(raw).is_some()
}
#[cfg(any(windows,test))]
#[derive(Clone,PartialEq,Eq)]
struct BlackchpokPinSnapshot{
    policy:BlackchpokStartupPolicy,wallet:BlackchpokRevisionPin,anchor:Vec<u8>,markers:[Option<Vec<u8>>;2],
}
#[cfg(windows)]
fn blackchpok_startup_metadata_account(local:&Path)->Option<String>{
    let canonical=local.canonicalize().ok()?;
    let text=canonical.to_str()?;
    let text=text.strip_prefix("\\\\?\\").unwrap_or(text);
    let bytes=text.as_bytes();
    // Use the ordinary DOS path only when it resolves to the same object.
    // Device and UNC path conventions are not guessed.
    if bytes.len()<3||!bytes[0].is_ascii_alphabetic()||bytes[1]!=b':'||bytes[2]!=b'\\'||
        Path::new(text).canonicalize().ok()?!=canonical{return None;}
    let normalized=windows::blackchpok_normcase(text)?;
    Some(format!("startup:{}",crate::blackchpok_verification_compiler::blackchpok_sha256(normalized.as_bytes())))
}
#[cfg(windows)]
fn blackchpok_load_pin_snapshot(local:&Path)->Result<Option<BlackchpokPinSnapshot>,()>{
    use crate::native_durable::blackchpok_read_verified_file;
    let read_marker=|name:&str|blackchpok_read_verified_file(local,Path::new(name),512)
        .map(|value|value.map(|file|file.bytes)).map_err(|_|());
    let markers=[read_marker(".encrypted_wallet_startup.json")?,read_marker(".encrypted_wallet_required")?];
    let mut evidence=markers.iter().any(Option::is_some);
    for name in ["encrypted_key_revisions","chpok_wallet.key.enc"]{
        match std::fs::symlink_metadata(local.join(name)){
            Ok(_)=>evidence=true,
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),
            Err(_)=>return Err(()),
        }
    }
    if !evidence{return Ok(None);}
    let account=blackchpok_startup_metadata_account(local).ok_or(())?;
    let raw=windows::blackchpok_read_pin_metadata(&account).map_err(|_|())?;
    let Some(raw)=raw else{
        return if markers.iter().any(Option::is_some){Err(())}else{Ok(None)};
    };
    let policy=blackchpok_parse_startup(&raw).ok_or(())?;
    if markers.iter().flatten().any(|raw|!blackchpok_valid_marker(raw,&policy.address)){return Err(());}
    let raw=windows::blackchpok_read_pin_metadata(&format!("checkpoint:{}",policy.address))
        .map_err(|_|())?.ok_or(())?;
    let wallet=blackchpok_parse_checkpoint(&raw).ok_or(())?;
    let anchor=windows::blackchpok_read_pin_metadata(&format!("ledger-anchor:{}",policy.address))
        .map_err(|_|())?.ok_or(())?;
    if !blackchpok_valid_anchor(&anchor){return Err(());}
    Ok(Some(BlackchpokPinSnapshot{policy,wallet,anchor,markers}))
}
// Only the independently selected role and exact matching replicas can
// reach the provider. Repeat both checks around the expensive derivation.
#[cfg(any(windows,test))]
fn blackchpok_authenticate_pinned_snapshot(
    local:&Path,cloud:&Path,role:BlackchpokRevisionRole,
    mut load:impl FnMut()->Result<Option<BlackchpokPinSnapshot>,()>,
    authenticate:impl FnOnce(&BlackchpokRevisionPin,&BlackchpokRevisionMaterial)->Result<(),Error>,
)->Result<(),Error>{
    let snapshot=load().map_err(|_|Error::ControlUnavailable)?.ok_or(Error::ControlUnavailable)?;
    let pin=match role{
        BlackchpokRevisionRole::Member=>&snapshot.wallet,
        BlackchpokRevisionRole::Owner=>snapshot.policy.owner.as_ref().ok_or(Error::ControlUnavailable)?,
    };
    if pin.role!=role{return Err(Error::InvalidResponse);}
    let read=||->Result<BlackchpokRevisionMaterial,Error>{
        match blackchpok_read_revision_material(local,cloud,pin,true).map_err(|_|Error::ControlUnavailable)?{
            (BlackchpokReplicaCheck::MatchingCiphertext,Some(material))=>Ok(material),
            _=>Err(Error::InvalidResponse),
        }
    };
    let material=read()?;
    if load().map_err(|_|Error::ControlUnavailable)?.as_ref()!=Some(&snapshot){
        return Err(Error::ControlUnavailable);
    }
    authenticate(pin,&material)?;
    if read()?!=material||load().map_err(|_|Error::ControlUnavailable)?.as_ref()!=Some(&snapshot){
        return Err(Error::ControlUnavailable);
    }
    Ok(())
}

/// Isolated provider candidate: verify the current native pin, role,
/// exact local/cloud replicas and authenticated envelopes. No embedded
/// key identity proof, ledger audit, session grant, writes or payments.
#[cfg(windows)]
pub fn blackchpok_authenticate_current_revision_envelopes(
    role:BlackchpokRevisionRole,
    mut derive:impl FnMut(&[u8;16],&mut [u8;32])->Result<(),Error>,
)->Result<(),Error>{
    let local=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?;
    let cloud=match blackchpok_discover_drive(){
        BlackchpokVaultDiscovery::Existing(path)=>path,
        _=>return Err(Error::ControlUnavailable),
    };
    blackchpok_authenticate_pinned_snapshot(&local,&cloud,role,
        ||blackchpok_load_pin_snapshot(&local),
        |pin,material|blackchpok_authenticate_revision_envelopes(
            pin,&material.manifest,&material.cipher,&mut derive))
}

// Match migration_checkpoint._parse without exposing historical data.
// A recovery pin is review metadata, not a wallet or publication grant.
#[cfg(any(windows,test))]
#[derive(PartialEq,Eq)]
struct BlackchpokHistoryPin{
    archive:String,receipt:String,backup:String,rotation:Option<(String,String,String)>,
}
#[cfg(any(windows,test))]
fn blackchpok_parse_history_pin(raw:&[u8])->Result<BlackchpokHistoryPin,Error>{
    let E=Error::InvalidResponse;
    if raw.is_empty()||raw.len()>8192{return Err(E);}
    let Json::Object(fields)=decode_json(raw).map_err(|_|E)? else{return Err(E)};
    if fields.len()!=6||fields.get("format").and_then(Json::text)!=Some("blackchpok-migration-recovery-checkpoint-v1")
        ||fields.get("activation_authorized")!=Some(&Json::Bool(false)){return Err(E);}
    let hex=|key:&str,len:usize|fields.get(key).and_then(Json::text)
        .filter(|v|blackchpok_is_hex(v,len)).map(str::to_owned).ok_or(E);
    let rotation=match fields.get("rotation"){
        Some(Json::Null)=>None,
        Some(Json::Object(item)) if item.len()==3=>{
            let value=|key:&str,len:usize|item.get(key).and_then(Json::text)
                .filter(|v|blackchpok_is_hex(v,len)).map(str::to_owned).ok_or(E);
            Some((value("revision",32)?,value("checkpoint",64)?,value("staged_sha256",64)?))
        },
        _=>return Err(E),
    };
    Ok(BlackchpokHistoryPin{archive:hex("archive_sha256",64)?,receipt:hex("receipt_sha256",64)?,
        backup:hex("backup_id",64)?,rotation})
}
#[cfg(any(windows,test))]
fn blackchpok_with_pinned_history<T>(
    raw:&[u8],
    mut load:impl FnMut()->Result<(BlackchpokHistoryPin,Vec<u8>),Error>,
    consume:impl FnOnce(&str,&[u8],&str)->Result<T,Error>,
)->Result<T,Error>{
    use crate::blackchpok_public_feed::BlackchpokReviewReceipt;
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    let (pin,receipt)=load()?;
    if raw.is_empty()||raw.len()>crate::blackchpok_durable::BLACKCHPOK_HISTORY_ARCHIVE_LIMIT||blackchpok_sha256(raw)!=pin.archive{
        return Err(Error::InvalidResponse);
    }
    BlackchpokReviewReceipt::blackchpok_parse(&receipt,&pin.receipt).map_err(|_|Error::InvalidResponse)?;
    let candidate=consume(&pin.archive,&receipt,&pin.receipt)?;
    let (after,after_receipt)=load()?;
    if after!=pin||after_receipt!=receipt{return Err(Error::ControlUnavailable);}
    Ok(candidate)
}

// Python history_backup.py format. Deliberately bounded by the existing
// generic verified-reader and strict Base64 budgets (1 MiB), rather than
// claiming parity with the larger Python history export limit.
#[cfg(any(windows,test))]
const BLACKCHPOK_HISTORY_MAGIC:&[u8]=b"BLACKCHPOK-HISTORY-BACKUP-V1\0";
#[cfg(any(windows,test))]
const BLACKCHPOK_HISTORY_HEADER:usize=BLACKCHPOK_HISTORY_MAGIC.len()+16+12;
#[cfg(any(windows,test))]
fn blackchpok_history_backup_parts<'a>(raw:&'a [u8],expected:&str)
    ->Result<([u8;16],[u8;12],&'a [u8],&'a [u8]),Error>{
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    if !blackchpok_is_hex(expected,64)||raw.len()<=BLACKCHPOK_HISTORY_HEADER+16||
        raw.len()>BLACKCHPOK_ENVELOPE_LIMIT||!raw.starts_with(BLACKCHPOK_HISTORY_MAGIC)||
        blackchpok_sha256(raw)!=expected{return Err(Error::InvalidResponse);}
    let (header,cipher)=raw.split_at(BLACKCHPOK_HISTORY_HEADER);
    let salt=header[BLACKCHPOK_HISTORY_MAGIC.len()..BLACKCHPOK_HISTORY_MAGIC.len()+16]
        .try_into().map_err(|_|Error::InvalidResponse)?;
    let nonce=header[BLACKCHPOK_HISTORY_MAGIC.len()+16..]
        .try_into().map_err(|_|Error::InvalidResponse)?;
    Ok((salt,nonce,header,cipher))
}

// Only used after authenticated decryption. The independent native receipt
// and archive pins remain mandatory; parsing does NOT verify OWNER authority.
#[cfg(any(windows,test))]
fn blackchpok_decode_pinned_history_bundle(plain:&[u8],pin:&BlackchpokHistoryPin,receipt:&[u8])
    ->Result<Vec<u8>,Error>{
    use crate::blackchpok_public_feed::BlackchpokReviewReceipt;
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    let e=Error::InvalidResponse;
    BlackchpokReviewReceipt::blackchpok_parse(receipt,&pin.receipt).map_err(|_|e)?;
    let (raw,embedded)=blackchpok_decode_history_bundle(plain)?;
    if blackchpok_sha256(embedded.as_bytes())!=pin.receipt||blackchpok_sha256(&raw)!=pin.archive{return Err(e);}
    Ok(raw)
}

// Shared structural decoder for pinned recovery and explicitly selected,
// unpinned offline inspection. Neither decoding nor the filename grants
// authority. All hashes and the OWNER review are checked separately.
#[cfg(any(windows,test))]
fn blackchpok_decode_history_bundle(plain:&[u8])->Result<(Vec<u8>,String),Error>{
    use crate::blackchpok_public_feed::BlackchpokReviewReceipt;
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    use crate::blackchpok_discovery::blackchpok_strict_base64;
    let e=Error::InvalidResponse;
    if plain.is_empty()||plain.len()>BLACKCHPOK_ENVELOPE_LIMIT{return Err(e);}
    let Json::Object(fields)=decode_json(plain).map_err(|_|e)? else{return Err(e)};
    if fields.len()!=4||fields.get("format").and_then(Json::text)!=Some("blackchpok-portable-history-review-v1")||
        fields.get("activation_authorized")!=Some(&Json::Bool(false)){return Err(e);}
    let Some(Json::Object(review))=fields.get("receipt") else{return Err(e)};
    if review.len()!=4||review.get("format").and_then(Json::text)!=Some("blackchpok-signed-state-review-v1")||
        review.get("activation_authorized")!=Some(&Json::Bool(false)){return Err(e);}
    let proposal=review.get("proposal_sha256").and_then(Json::text).filter(|s|blackchpok_is_hex(s,64)).ok_or(e)?;
    let signature=review.get("signature").and_then(Json::text).filter(|s|blackchpok_is_hex(s,128)).ok_or(e)?;
    let receipt=format!(r#"{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":"{proposal}","signature":"{signature}"}}"#);
    BlackchpokReviewReceipt::blackchpok_parse(receipt.as_bytes(),&blackchpok_sha256(receipt.as_bytes())).map_err(|_|e)?;
    let raw=blackchpok_strict_base64(fields.get("ledger_base64").and_then(Json::text).ok_or(e)?).ok_or(e)?;
    if raw.is_empty(){return Err(e);}
    Ok((raw,receipt))
}

/// The result of explicitly selected offline inspection, not an anchor,
/// authorization, or assertion that the backup is the latest history.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackchpokHistoryInspection{
    pub candidate_genesis_hash:String,
    pub block_count:u64,
    pub signed_review_verified:bool,
}
#[cfg(any(windows,test))]
fn blackchpok_inspect_history_bundle(plain:&[u8],issued:u64,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<BlackchpokHistoryInspection,Error>{
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    use crate::blackchpok_public_feed::blackchpok_prepare_historical_review_candidate;
    let (raw,receipt)=blackchpok_decode_history_bundle(plain)?;
    // This inspection has no selected network or sequence. The all-zero
    // domain is used only to invoke the shared local audit; no projection
    // or candidate packet escapes this function.
    #[cfg(windows)]
    let owned=windows::BlackchpokVaultPlaintext::blackchpok_from_bytes(raw);
    #[cfg(windows)]
    let raw=owned.blackchpok_bytes();
    #[cfg(not(windows))]
    let raw=raw.as_slice();
    let doc=decode_json(raw).map_err(|_|Error::InvalidResponse)?;
    let rows=doc.rows().filter(|r|!r.is_empty()).ok_or(Error::InvalidResponse)?;
    let genesis=rows[0].field("block_hash").and_then(Json::text)
        .filter(|s|blackchpok_is_hex(s,64)).ok_or(Error::InvalidResponse)?.to_owned();
    let count=u64::try_from(rows.len()).map_err(|_|Error::InvalidResponse)?;
    drop(doc);
    let expires=issued.checked_add(60_000).ok_or(Error::InvalidResponse)?;
    let signed=blackchpok_prepare_historical_review_candidate(raw,&blackchpok_sha256(raw),&genesis,
        &"0".repeat(64),1,issued,expires,receipt.as_bytes(),&blackchpok_sha256(receipt.as_bytes()),verify).is_ok();
    Ok(BlackchpokHistoryInspection{candidate_genesis_hash:genesis,block_count:count,signed_review_verified:signed})
}

/// Read only an explicitly selected encrypted backup for discovery. Its
/// filename digest is a corruption check, not an independently retained
/// pin. This path cannot restore a ledger or authorize a Publisher.
#[cfg(windows)]
pub fn blackchpok_inspect_selected_encrypted_history_candidate(path:&Path,
    mut derive:impl FnMut(&[u8;16],&mut [u8;32])->Result<(),Error>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<BlackchpokHistoryInspection,Error>{
    use crate::blackchpok_durable::{blackchpok_read_verified_file,blackchpok_selected_local_path};
    if !blackchpok_selected_local_path(path){return Err(Error::InvalidResponse);}
    let name=path.file_name().and_then(|v|v.to_str()).ok_or(Error::InvalidResponse)?;
    let digest=name.strip_suffix(".chpok-history.enc").filter(|v|blackchpok_is_hex(v,64)).ok_or(Error::InvalidResponse)?;
    let root=path.parent().ok_or(Error::InvalidResponse)?;
    let read=||blackchpok_read_verified_file(root,Path::new(name),BLACKCHPOK_ENVELOPE_LIMIT)
        .map_err(|_|Error::ControlUnavailable)?.map(|v|v.bytes).ok_or(Error::ControlUnavailable);
    let encrypted=read()?;
    let (salt,nonce,header,cipher)=blackchpok_history_backup_parts(&encrypted,digest)?;
    let plain=windows::blackchpok_open_history_with_derivation(&salt,nonce,header,cipher,&mut derive)?;
    let issued=u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_|Error::InvalidResponse)?.as_millis()).map_err(|_|Error::InvalidResponse)?;
    let report=blackchpok_inspect_history_bundle(plain.blackchpok_bytes(),issued,verify)?;
    if read()?!=encrypted{return Err(Error::ControlUnavailable);}
    Ok(report)
}

#[cfg(windows)]
fn blackchpok_read_pinned_history_backup(local:&Path,cloud:&Path,pin:&BlackchpokHistoryPin)->Result<Vec<u8>,Error>{
    use crate::blackchpok_durable::blackchpok_read_verified_file;
    if !blackchpok_is_hex(&pin.backup,64){return Err(Error::InvalidResponse);}
    let relative=Path::new("encrypted_history_backups").join(format!("{}.chpok-history.enc",pin.backup));
    let read=|root:&Path|blackchpok_read_verified_file(root,&relative,BLACKCHPOK_ENVELOPE_LIMIT)
        .map(|v|v.map(|f|f.bytes)).map_err(|_|Error::ControlUnavailable);
    let left=read(local)?;
    let right=read(cloud)?;
    for bytes in [&left,&right].into_iter().flatten(){blackchpok_history_backup_parts(bytes,&pin.backup)?;}
    match (left,right){
        (Some(a),Some(b)) if a!=b=>Err(Error::InvalidResponse),
        (Some(a),_)|(_,Some(a))=>Ok(a),
        _=>Err(Error::ControlUnavailable),
    }
}

/// Offline encrypted-history check, using only the independently selected
/// backup ID and the existing read-only Drive discovery. No file restoration,
/// repair, key export, activation, network request or new trust selection.
/// Both providers must be trusted local implementations. A missing native
/// startup/review checkpoint remains a hard failure.
#[cfg(windows)]
pub fn blackchpok_check_native_encrypted_history_candidate(
    network:&str,expected_genesis:&str,
    mut derive:impl FnMut(&[u8;16],&mut [u8;32])->Result<(),Error>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<crate::blackchpok_public_feed::BlackchpokHistoricalCounts,Error>{
    if !blackchpok_is_hex(network,64)||!blackchpok_is_hex(expected_genesis,64){return Err(Error::InvalidResponse);}
    let local=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?;
    let cloud=match blackchpok_discover_drive(){
        BlackchpokVaultDiscovery::Existing(path)=>path,
        _=>return Err(Error::ControlUnavailable),
    };
    let selection=blackchpok_read_native_history_selection(&local)?;
    let encrypted=blackchpok_read_pinned_history_backup(&local,&cloud,&selection.pin)?;
    let (salt,nonce,header,cipher)=blackchpok_history_backup_parts(&encrypted,&selection.pin.backup)?;
    let plain=windows::blackchpok_open_history_with_derivation(&salt,nonce,header,cipher,&mut derive)?;
    let raw=windows::BlackchpokVaultPlaintext::blackchpok_from_bytes(
        blackchpok_decode_pinned_history_bundle(plain.blackchpok_bytes(),&selection.pin,&selection.receipt)?);
    drop(plain);
    let issued=u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_|Error::InvalidResponse)?.as_millis()).map_err(|_|Error::InvalidResponse)?;
    let expires=issued.checked_add(60_000).ok_or(Error::InvalidResponse)?;
    let (candidate,checked)=blackchpok_prepare_selected_history(&local,raw.blackchpok_bytes(),
        expected_genesis,network,1,issued,expires,None,verify)?;
    if checked!=selection||blackchpok_read_native_history_selection(&local)?!=selection||
        blackchpok_read_pinned_history_backup(&local,&cloud,&selection.pin)?!=encrypted{
        return Err(Error::ControlUnavailable);
    }
    candidate.blackchpok_review_counts().map_err(|_|Error::InvalidResponse)
}

// Read exactly the independently selected archive. No directory scan,
// alternate file name, automatic recovery, normalization or ledger write.
// A matching digest alone is not a valid receipt or proof of ledger state.
#[cfg(any(windows,test))]
fn blackchpok_read_pinned_history_archive(local:&Path,expected:&str)->Result<Option<Vec<u8>>,Error>{
    use crate::blackchpok_verification_compiler::blackchpok_sha256;
    if !blackchpok_is_hex(expected,64){return Err(Error::InvalidResponse);}
    let Some(file)=crate::blackchpok_durable::blackchpok_read_verified_history(local)
        .map_err(|_|Error::ControlUnavailable)? else{return Ok(None)};
    if blackchpok_sha256(&file.bytes)!=expected{return Err(Error::InvalidResponse);}
    Ok(Some(file.bytes))
}

// Exact local selection, retained only in process. Not public metadata.
#[cfg(windows)]
#[derive(PartialEq,Eq)]
struct BlackchpokNativeHistorySelection{
    startup:BlackchpokPinSnapshot,
    pin:BlackchpokHistoryPin,
    receipt:Vec<u8>,
}

#[cfg(windows)]
fn blackchpok_read_native_history_selection(local:&Path)->Result<BlackchpokNativeHistorySelection,Error>{
    // Match the Python checkpoint lock path and fail closed on contention.
    // Hold only while reading local metadata; never across HTTP or audit.
    let _lease=crate::blackchpok_durable::blackchpok_open_checkpoint_writer(local)
        .map_err(|_|Error::ControlUnavailable)?;
    let startup=blackchpok_load_pin_snapshot(local).map_err(|_|Error::ControlUnavailable)?
        .ok_or(Error::ControlUnavailable)?;
    let address=&startup.policy.address;
    let pin=windows::blackchpok_read_history_metadata(&format!("migration-recovery:{address}"))?
        .ok_or(Error::ControlUnavailable)?;
    let receipt=windows::blackchpok_read_history_metadata(&format!("historical-review:{address}"))?
        .ok_or(Error::ControlUnavailable)?;
    let after=blackchpok_load_pin_snapshot(local).map_err(|_|Error::ControlUnavailable)?
        .ok_or(Error::ControlUnavailable)?;
    if after!=startup{return Err(Error::ControlUnavailable);}
    Ok(BlackchpokNativeHistorySelection{startup,pin:blackchpok_parse_history_pin(&pin)?,receipt})
}

#[cfg(windows)]
fn blackchpok_prepare_selected_history(
    local:&Path,raw:&[u8],expected_genesis:&str,network:&str,sequence:u64,issued_ms:u64,expires_ms:u64,
    previous_publication:Option<(u64,&str)>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<(crate::blackchpok_public_feed::BlackchpokUnsignedHistoricalCandidate,BlackchpokNativeHistorySelection),Error>{
    let selection=blackchpok_read_native_history_selection(local)?;
    let (height,hash)=blackchpok_parse_ledger_anchor(&selection.startup.anchor).ok_or(Error::InvalidResponse)?;
    let candidate=blackchpok_with_pinned_history(raw,||{
        let current=blackchpok_read_native_history_selection(local)?;
        if current!=selection{return Err(Error::ControlUnavailable);}
        Ok((current.pin,current.receipt))
    },|archive,receipt,digest|{
        crate::blackchpok_public_feed::blackchpok_prepare_anchored_history_candidate(
            raw,archive,expected_genesis,network,sequence,issued_ms,expires_ms,receipt,digest,(height,&hash),previous_publication,verify)
            .map_err(|_|Error::InvalidResponse)
    })?;
    Ok((candidate,selection))
}

/// Read only the selected encrypted-startup wallet's independently retained
/// historical-review and migration-recovery metadata from WinVault.
/// Recheck the exact selection under the existing checkpoint marker before
/// and after the offline audit. No backup repair, unlock or publication grant.
#[cfg(windows)]
pub fn blackchpok_prepare_native_pinned_history_candidate(
    raw:&[u8],expected_genesis:&str,network:&str,sequence:u64,issued_ms:u64,expires_ms:u64,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<crate::blackchpok_public_feed::BlackchpokUnsignedHistoricalCandidate,Error>{
    let local=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?;
    blackchpok_prepare_selected_history(&local,raw,expected_genesis,network,sequence,issued_ms,expires_ms,None,verify)
        .map(|(candidate,_)|candidate)
}

/// Offline preflight for the native Publisher's actual historical input.
/// Requires the independently pinned local archive and signed OWNER review.
/// Does not require an enrolled Publisher, token, or unlocked wallet;
/// does not sign, reserve, send, enroll or activate anything.
/// Network and genesis must be independently trusted public inputs.
#[cfg(windows)]
pub fn blackchpok_check_local_publisher_history_candidate(
    network:&str,expected_genesis:&str,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<crate::blackchpok_public_feed::BlackchpokHistoricalCounts,Error>{
    if !blackchpok_is_hex(network,64)||!blackchpok_is_hex(expected_genesis,64){
        return Err(Error::InvalidResponse);
    }
    let local=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?;
    let selection=blackchpok_read_native_history_selection(&local)?;
    let raw=blackchpok_read_pinned_history_archive(&local,&selection.pin.archive)?
        .ok_or(Error::ControlUnavailable)?;
    if blackchpok_read_native_history_selection(&local)?!=selection{return Err(Error::ControlUnavailable);}
    let issued=u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_|Error::InvalidResponse)?.as_millis()).map_err(|_|Error::InvalidResponse)?;
    let expires=issued.checked_add(60_000).ok_or(Error::InvalidResponse)?;
    // Sequence one is a local projection fixture only, not a reservation.
    let (candidate,verified_selection)=blackchpok_prepare_selected_history(
        &local,&raw,expected_genesis,network,1,issued,expires,None,verify)?;
    if verified_selection!=selection||blackchpok_read_native_history_selection(&local)?!=selection{
        return Err(Error::ControlUnavailable);
    }
    candidate.blackchpok_review_counts().map_err(|_|Error::InvalidResponse)
}

/// Restore only a separately enrolled native Publisher selection.
/// Fixed local directory, separate read-only WinVault namespace, no
/// arbitrary credential target or caller-selected bundle digest.
/// No enrollment, signing, sending, wallet access or authority.
#[cfg(windows)]
pub fn blackchpok_restore_native_publisher_candidate(
    network:&str,verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<crate::blackchpok_public_feed::BlackchpokStoredPublicationRehearsal,Error>{
    use crate::blackchpok_public_feed::BlackchpokPublicFeedError as E;
    let root=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?.join("public_publisher");
    crate::blackchpok_public_feed::blackchpok_restore_native_pinned_publication(&root,network,||
        windows::blackchpok_read_publication_pin(network).map_err(|_|E::PublicationStorageUnavailable)?
            .ok_or(E::PublicationStorageUnavailable),verify).map_err(|_|Error::ControlUnavailable)
}

/// Reserve an already signed offline Publisher packet using the dedicated
/// native pin and existing writer lease. This is not authorization to send.
/// No initial enrollment, key changes, pending-clear or wallet access.
/// The caller must explicitly authorize this local state transition.
#[cfg(windows)]
pub fn blackchpok_reserve_native_publisher_candidate(
    network:&str,expected_bundle:&str,
    wire:&crate::blackchpok_public_feed::BlackchpokPublicWireRehearsal,
    now_ms:u64,consent:bool,verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<String,Error>{
    use crate::blackchpok_public_feed::BlackchpokPublicFeedError as E;
    if !consent||!blackchpok_is_hex(network,64)||!blackchpok_is_hex(expected_bundle,64){return Err(Error::ControlUnavailable);}
    let root=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?.join("public_publisher");
    let _lease=crate::blackchpok_durable::blackchpok_open_publication_writer(&root).map_err(|_|Error::ControlUnavailable)?;
    crate::blackchpok_public_feed::blackchpok_reserve_native_pinned_publication(&root,network,expected_bundle,wire,now_ms,
        ||windows::blackchpok_read_publication_pin(network).map_err(|_|E::PublicationStorageUnavailable)?
            .ok_or(E::PublicationStorageUnavailable),
        |prior,next|windows::blackchpok_advance_publication_pin(network,prior,next).map_err(|_|E::PublicationUnresolved),
        verify).map_err(|_|Error::ControlUnavailable)
}

/// Offline enrollment candidate, intentionally not called by the product.
/// Requires explicit local consent, a prepared private directory, and
/// absence of BOTH native records. A partial enrollment stays blocked;
/// no silent key replacement, recovery or deletion. Public key only exits.
#[cfg(windows)]
pub fn blackchpok_enroll_native_publisher_candidate(
    network:&str,consent:bool,
    derive:impl Fn(&[u8;32])->[u8;32],
)->Result<[u8;32],Error>{
    if !consent||!blackchpok_is_hex(network,64){return Err(Error::ControlUnavailable);}
    let root=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?.join("public_publisher");
    let _lease=crate::blackchpok_durable::blackchpok_open_publication_writer(&root).map_err(|_|Error::ControlUnavailable)?;
    if windows::blackchpok_read_publication_pin(network)?.is_some()||
        windows::blackchpok_read_publisher_seed(network)?.is_some(){return Err(Error::ControlUnavailable);}
    let seed=windows::blackchpok_generate_publisher_seed()?;
    let public=derive(seed.blackchpok_bytes());
    let pin=crate::blackchpok_public_feed::blackchpok_initial_publication_pin(&root,network,&public)
        .map_err(|_|Error::InvalidResponse)?;
    windows::blackchpok_enroll_publisher_seed(network,&seed)?;
    windows::blackchpok_enroll_publication_pin(network,&pin)?;
    let saved=windows::blackchpok_read_publisher_seed(network)?.ok_or(Error::ControlUnavailable)?;
    if derive(saved.blackchpok_bytes())!=public||
        windows::blackchpok_read_publication_pin(network)?.as_deref()!=Some(pin.as_slice()){
        return Err(Error::ControlUnavailable);
    }
    Ok(public)
}

/// Explicit local setup candidate. Verify original independently pinned
/// history before creating a dedicated Publisher directory or credential.
/// Idempotent for an already enrolled matching seed/pin and valid bundle;
/// incomplete or mismatched enrollment is blocked, never overwritten.
/// Returns only the Base64 public key required by Cloudflare. No PUT.
#[cfg(windows)]
pub fn blackchpok_setup_native_publisher_candidate(
    network:&str,expected_genesis:&str,consent:bool,
    derive:impl Fn(&[u8;32])->[u8;32],
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<String,Error>{
    use crate::blackchpok_public_feed::{self as feed,BlackchpokPublicFeedError as E};
    if !consent{return Err(Error::ControlUnavailable);}
    blackchpok_check_local_publisher_history_candidate(network,expected_genesis,&mut verify)?;
    let local=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?;
    let root=crate::blackchpok_durable::blackchpok_prepare_publication_root(&local)
        .map_err(|_|Error::ControlUnavailable)?;
    {
        let _lease=crate::blackchpok_durable::blackchpok_open_publication_writer(&root)
            .map_err(|_|Error::ControlUnavailable)?;
        let pin=windows::blackchpok_read_publication_pin(network)?;
        let seed=windows::blackchpok_read_publisher_seed(network)?;
        match (pin,seed){
            (Some(raw),Some(seed))=>{
                let public=feed::blackchpok_pinned_publication_key(&raw,network).map_err(|_|Error::InvalidResponse)?;
                if derive(seed.blackchpok_bytes())!=public{return Err(Error::ControlUnavailable);}
                drop(seed);
                feed::blackchpok_restore_native_pinned_publication(&root,network,
                    ||windows::blackchpok_read_publication_pin(network).map_err(|_|E::PublicationStorageUnavailable)?
                        .ok_or(E::PublicationStorageUnavailable),&mut verify).map_err(|_|Error::ControlUnavailable)?;
                if windows::blackchpok_read_publication_pin(network)?.as_deref()!=Some(raw.as_slice()){
                    return Err(Error::ControlUnavailable);
                }
                return Ok(crate::blackchpok_discovery::blackchpok_encode_base64(&public));
            }
            (None,None)=>(),
            _=>return Err(Error::ControlUnavailable),
        }
    }
    // The existing enrollment routine re-acquires the same lease and
    // rechecks absence of both records; concurrent enrollment fails closed.
    let public=blackchpok_enroll_native_publisher_candidate(network,consent,derive)?;
    Ok(crate::blackchpok_discovery::blackchpok_encode_base64(&public))
}

/// Sign only the existing typed offline projection using the separately
/// enrolled native Publisher seed. No generic message signing endpoint,
/// no seed return, no wallet access and no implicit publication grant.
/// Trusted in-process provider callback; not an untrusted plugin boundary.
#[cfg(windows)]
pub fn blackchpok_sign_native_publisher_candidate(
    candidate:&crate::blackchpok_public_feed::BlackchpokUnsignedHistoricalCandidate,
    network:&str,now_ms:u64,consent:bool,
    sign:impl FnOnce(&[u8;32],&[u8;32],&[u8])->Option<[u8;64]>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<crate::blackchpok_public_feed::BlackchpokPublicWireRehearsal,Error>{
    if !consent||!blackchpok_is_hex(network,64){return Err(Error::ControlUnavailable);}
    let root=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?.join("public_publisher");
    let _lease=crate::blackchpok_durable::blackchpok_open_publication_writer(&root).map_err(|_|Error::ControlUnavailable)?;
    let raw=windows::blackchpok_read_publication_pin(network)?.ok_or(Error::ControlUnavailable)?;
    let public=crate::blackchpok_public_feed::blackchpok_pinned_publication_key(&raw,network).map_err(|_|Error::InvalidResponse)?;
    let seed=windows::blackchpok_read_publisher_seed(network)?.ok_or(Error::ControlUnavailable)?;
    let signature=sign(seed.blackchpok_bytes(),&public,candidate.blackchpok_bytes_for_review()).ok_or(Error::InvalidResponse)?;
    drop(seed);
    let wire=crate::blackchpok_public_feed::blackchpok_prepare_public_wire_rehearsal(
        candidate,network,now_ms,&public,&signature,verify).map_err(|_|Error::InvalidResponse)?;
    if windows::blackchpok_read_publication_pin(network)?.as_deref()!=Some(raw.as_slice()){
        return Err(Error::ControlUnavailable);
    }
    Ok(wire)
}

/// Read and reconcile the fixed Cloudflare public cache under the same
/// publisher writer lease. No token, PUT or restored-packet resubmission.
/// Uses the actual local wall clock before/after GET. An expired packet
/// stays unresolved under the R6 contract. Run off the GUI thread.
#[cfg(windows)]
pub fn blackchpok_reconcile_native_publisher_candidate(
    network:&str,expected_bundle:&str,consent:bool,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<String,Error>{
    blackchpok_reconcile_native_publisher_observation(network,expected_bundle,consent,false,verify)
}

/// Internal expired recovery route. No PUT, token, archive or signing.
/// Requires the explicitly retained historical site read mode; if it is
/// not deployed or cannot return the exact envelope, fail closed.
#[cfg(windows)]
fn blackchpok_reconcile_native_publisher_observation(
    network:&str,expected_bundle:&str,consent:bool,historical:bool,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<String,Error>{
    use crate::blackchpok_public_feed::BlackchpokPublicFeedError as E;
    if !consent||!blackchpok_is_hex(network,64)||!blackchpok_is_hex(expected_bundle,64){return Err(Error::ControlUnavailable);}
    let root=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?.join("public_publisher");
    let _lease=crate::blackchpok_durable::blackchpok_open_publication_writer(&root).map_err(|_|Error::ControlUnavailable)?;
    let clock=||{
        let ms=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|_|E::InvalidClock)?.as_millis();
        u64::try_from(ms).map_err(|_|E::InvalidClock)
    };
    use crate::blackchpok_public_feed as feed;
    let load=||windows::blackchpok_read_publication_pin(network).map_err(|_|E::PublicationStorageUnavailable)?
        .ok_or(E::PublicationStorageUnavailable);
    let advance=|prior:&[u8],next:&[u8]|windows::blackchpok_advance_publication_pin(network,prior,next).map_err(|_|E::PublicationUnresolved);
    let result=if historical{
        feed::blackchpok_reconcile_expired_native_pinned_publication(&root,network,expected_bundle,clock,
            ||windows::blackchpok_read_retained_publication_snapshot().map_err(|_|E::PublicationUnresolved),
            load,advance,verify)
    }else{
        feed::blackchpok_reconcile_native_pinned_publication(&root,network,expected_bundle,clock,
            ||windows::blackchpok_read_publication_snapshot().map_err(|_|E::PublicationUnresolved),
            load,advance,verify)
    };
    result.map_err(|_|Error::ControlUnavailable)
}


/// Explicit, offline-gated integration candidate. Reconstruct the signed
/// public packet from the native pinned historical review, not arbitrary
/// caller JSON or an untrusted unsigned rehearsal. Token is supplied by the
/// trusted local host from its environment, never persisted or logged here.
/// The historical review is not network consensus or deployment approval.
#[cfg(windows)]
pub fn blackchpok_publish_native_history_candidate(
    raw:&[u8],expected_genesis:&str,network:&str,expected_bundle:&str,
    sequence:u64,consent:bool,token:&str,
    sign:impl FnOnce(&[u8;32],&[u8;32],&[u8])->Option<[u8;64]>,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<(String,crate::blackchpok_public_feed::BlackchpokPublicReply),Error>{
    use crate::blackchpok_public_feed::{self as feed,BlackchpokPublicFeedError as E};
    if !consent||!blackchpok_is_hex(network,64)||!blackchpok_is_hex(expected_bundle,64)||
        !windows::blackchpok_valid_publication_token(token){return Err(Error::ControlUnavailable);}
    let root=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?.join("public_publisher");
    let _lease=crate::blackchpok_durable::blackchpok_open_publication_writer(&root).map_err(|_|Error::ControlUnavailable)?;
    let clock=||{
        let ms=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|_|E::InvalidClock)?.as_millis();
        u64::try_from(ms).map_err(|_|E::InvalidClock)
    };
    let pin=windows::blackchpok_read_publication_pin(network)?.ok_or(Error::ControlUnavailable)?;
    let public=feed::blackchpok_pinned_publication_key(&pin,network).map_err(|_|Error::InvalidResponse)?;
    let issued=clock().map_err(|_|Error::InvalidResponse)?;
    let expires=issued.checked_add(90_000).ok_or(Error::InvalidResponse)?;
    let local=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?;
    let previous=feed::blackchpok_previous_publication_anchor(&root,network,expected_bundle,
        ||windows::blackchpok_read_publication_pin(network).map_err(|_|E::PublicationStorageUnavailable)?
            .ok_or(E::PublicationStorageUnavailable),&mut verify).map_err(|_|Error::ControlUnavailable)?;
    let (candidate,selection)=blackchpok_prepare_selected_history(&local,raw,expected_genesis,network,sequence,
        issued,expires,previous.as_ref().map(|(height,hash)|(*height,hash.as_str())),&mut verify)?;
    let seed=windows::blackchpok_read_publisher_seed(network)?.ok_or(Error::ControlUnavailable)?;
    let signature=sign(seed.blackchpok_bytes(),&public,candidate.blackchpok_bytes_for_review()).ok_or(Error::InvalidResponse)?;
    drop(seed);
    let wire=feed::blackchpok_prepare_public_wire_rehearsal(&candidate,network,clock().map_err(|_|Error::InvalidResponse)?,
        &public,&signature,&mut verify).map_err(|_|Error::InvalidResponse)?;
    if windows::blackchpok_read_publication_pin(network)?.as_deref()!=Some(pin.as_slice()){
        return Err(Error::ControlUnavailable);
    }
    feed::blackchpok_send_new_pinned_publication(&root,network,expected_bundle,&wire,clock,
        |body|{
            // Recheck the same wallet/anchor/receipt immediately before
            // the one-shot send, after immutable reservation. A change
            // leaves pending evidence intact. Release the wallet marker
            // before HTTP: never block wallet operations on the network.
            let current=blackchpok_read_native_history_selection(&local)
                .map_err(|_|E::PublicationUnresolved)?;
            if current!=selection{return Err(E::PublicationUnresolved);}
            let send_now=clock()?;
            if send_now<issued||send_now>=expires{return Err(E::PublicationUnresolved);}
            windows::blackchpok_put_publication_snapshot(body,token).map_err(|_|E::PublicationUnresolved)
        },
        ||windows::blackchpok_read_publication_pin(network).map_err(|_|E::PublicationStorageUnavailable)?
            .ok_or(E::PublicationStorageUnavailable),
        |prior,next|windows::blackchpok_advance_publication_pin(network,prior,next).map_err(|_|E::PublicationUnresolved),
        &mut verify).map_err(|_|Error::ControlUnavailable)
}

/// A cycle returns only redacted operation state, not the underlying
/// archive, native pin, key, token, or private account data.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokPublisherCycle{
    NeedsArchive,NeedsToken,ExpiredPending(u64),SequenceExhausted,
    Reconciled(u64),
    AwaitingReadback{sequence:u64,reply:crate::blackchpok_public_feed::BlackchpokPublicReply},
}

/// One host-driven synchronization cycle, not an autonomous timer.
/// Automatically select the existing native bundle and next sequence.
/// On restart, an existing pending packet can ONLY take the GET route.
/// No enrollment, configuration, retry loop, production grant or
/// fallback. Explicit consent remains required on every invocation.
/// Caller provides the already authorized local archive and genesis
/// only for a new packet. No archive or token is needed for GET.
#[cfg(windows)]
pub fn blackchpok_run_native_publisher_cycle_candidate(
    network:&str,archive:Option<(&[u8],&str)>,token:Option<&str>,consent:bool,
    sign:impl FnOnce(&[u8;32],&[u8;32],&[u8])->Option<[u8;64]>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<BlackchpokPublisherCycle,Error>{
    blackchpok_run_publisher_cycle_with_archive(network,token,consent,
        ||Ok(archive.map(|(raw,genesis)|(std::borrow::Cow::Borrowed(raw),genesis))),sign,verify)
}

/// Fixed local archive adapter for the existing host cycle. Read only the
/// canonical chain file, only on the new-packet route, and only if its
/// exact bytes match the independently retained native recovery selection.
/// The existing publisher rechecks that selection, receipt, full archive,
/// prior tip and signature before reservation and sending. This is an
/// audited historical snapshot, not a live ledger or automatic grant.
/// Genesis and network still require independent trusted configuration.
/// No secret or raw archive is returned to the caller.
#[cfg(windows)]
pub fn blackchpok_run_local_native_publisher_cycle_candidate(
    network:&str,expected_genesis:&str,token:Option<&str>,consent:bool,
    sign:impl FnOnce(&[u8;32],&[u8;32],&[u8])->Option<[u8;64]>,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<BlackchpokPublisherCycle,Error>{
    blackchpok_run_publisher_cycle_with_archive(network,token,consent,||{
        // Pending GET is deliberately independent of this archive/config
        // callback. Missing credentials must not block safe reconciliation.
        if !blackchpok_is_hex(expected_genesis,64){return Err(Error::InvalidResponse);}
        let local=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?;
        let selection=blackchpok_read_native_history_selection(&local)?;
        let raw=blackchpok_read_pinned_history_archive(&local,&selection.pin.archive)?;
        if blackchpok_read_native_history_selection(&local)?!=selection{return Err(Error::ControlUnavailable);}
        Ok(raw.map(|bytes|(std::borrow::Cow::Owned(bytes),expected_genesis)))
    },sign,verify)
}

#[cfg(windows)]
fn blackchpok_run_publisher_cycle_with_archive<'a>(
    network:&str,token:Option<&str>,consent:bool,
    load_archive:impl FnOnce()->Result<Option<(std::borrow::Cow<'a,[u8]>,&'a str)>,Error>,
    sign:impl FnOnce(&[u8;32],&[u8;32],&[u8])->Option<[u8;64]>,
    mut verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<BlackchpokPublisherCycle,Error>{
    use crate::blackchpok_public_feed::{self as feed,BlackchpokPublicFeedError as E,BlackchpokPublicationNext as N,BlackchpokPublicReply as R};
    use BlackchpokPublisherCycle as C;
    if !consent||!blackchpok_is_hex(network,64){return Err(Error::ControlUnavailable);}
    let root=blackchpok_chain_directory().ok_or(Error::ControlUnavailable)?.join("public_publisher");
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_|Error::InvalidResponse)?.as_millis();
    let now=u64::try_from(now).map_err(|_|Error::InvalidResponse)?;
    // No lock retained here: the existing action-specific methods each
    // acquire the same lease and compare the selected immutable digest.
    let (bundle,action)=feed::blackchpok_plan_native_publication(&root,network,now,
        ||windows::blackchpok_read_publication_pin(network).map_err(|_|E::PublicationStorageUnavailable)?
            .ok_or(E::PublicationStorageUnavailable),&mut verify).map_err(|_|Error::ControlUnavailable)?;
    match action{
        N::ExpiredPending(sequence)=>{
            blackchpok_reconcile_native_publisher_observation(network,&bundle,consent,true,&mut verify)?;
            Ok(C::Reconciled(sequence))
        },
        N::SequenceExhausted=>Ok(C::SequenceExhausted),
        N::Reconcile(sequence)=>{
            blackchpok_reconcile_native_publisher_candidate(network,&bundle,consent,&mut verify)?;
            Ok(C::Reconciled(sequence))
        },
        N::Publish(sequence)=>{
            let Some((raw,genesis))=load_archive()? else{return Ok(C::NeedsArchive)};
            let Some(token)=token else{return Ok(C::NeedsToken)};
            let (pending,reply)=blackchpok_publish_native_history_candidate(raw.as_ref(),genesis,network,&bundle,
                sequence,consent,token,sign,&mut verify)?;
            if reply==R::Accepted{
                // Do not wait for the next periodic host tick and risk
                // expiring a valid ACK. GET is safe; it never resubmits.
                blackchpok_reconcile_native_publisher_candidate(network,&pending,consent,&mut verify)?;
                Ok(C::Reconciled(sequence))
            }else{
                Ok(C::AwaitingReadback{sequence,reply})
            }
        }
    }
}

/// Redacted local observation. The native pin is sampled again afterwards.
/// Never grants rights or proves remote durability or successful decryption.
pub fn blackchpok_inspect_drive_replicas()->BlackchpokVaultStatus{
    use BlackchpokVaultStatus as S;
    let cloud=match blackchpok_discover_drive(){
        BlackchpokVaultDiscovery::Existing(path)=>path,
        BlackchpokVaultDiscovery::Status(status)=>return status,
    };
    #[cfg(windows)]{
        let Some(local)=blackchpok_chain_directory() else{return S::InspectionIncomplete};
        let snapshot=match blackchpok_load_pin_snapshot(&local){
            Ok(Some(pin))=>pin,Ok(None)=>return S::Located,Err(())=>return S::NativeCheckpointUnavailable,
        };
        let check=match blackchpok_check_revision(&local,&cloud,&snapshot.wallet,true){
            Ok(status)=>status,Err(_)=>return S::InspectionIncomplete,
        };
        let check=if let Some(pin)=snapshot.policy.owner.as_ref(){
            match blackchpok_check_revision(&local,&cloud,pin,true){
                Ok(status)=>blackchpok_merge_replica_checks(check,status),
                Err(_)=>return S::InspectionIncomplete,
            }
        }else{check};
        match blackchpok_load_pin_snapshot(&local){
            Ok(Some(after)) if after==snapshot=>(),
            _=>return S::NativeCheckpointUnavailable,
        }
        return match check{
            BlackchpokReplicaCheck::MatchingCiphertext=>S::PinnedCopiesMatch,
            BlackchpokReplicaCheck::Missing=>S::PinnedCopiesMissing,
            BlackchpokReplicaCheck::Conflict=>S::PinnedCopiesConflict,
        };
    }
    #[cfg(not(windows))]{let _=cloud;S::Located}
}

pub const PORT:u16=39930;
const HEALTH:&str="blackchpok-chain-health-v1";
#[cfg(any(windows,test))]
const CONTROL:&str="blackchpok-control-v1";
const MAX_HEADER:usize=8192;
const MAX_BODY:usize=32768;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error{Unavailable,InvalidResponse,ControlUnavailable,Unsupported}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Mode{LocalRelay,HistoricalReview}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Health{pub mode:Mode,pub audit_pass:bool,pub code:String,pub block_count:u32,pub first_block:Option<u32>,authenticated:bool}
impl Health{
    pub fn authenticated(&self)->bool{self.authenticated}
    /// Eligibility to request a protected window, never authorization to log in.
    /// The caller must independently establish a live owned process and fresh health.
    pub fn blackchpok_cabinet_ready(&self, owned:bool)->bool{
        owned && self.authenticated && self.audit_pass && self.mode==Mode::LocalRelay
    }
}
fn invalid<T>()->Result<T,Error>{Err(Error::InvalidResponse)}
fn field<'a>(v:&'a Json,k:&str)->Result<&'a Json,Error>{v.field(k).ok_or(Error::InvalidResponse)}
fn string<'a>(v:&'a Json,k:&str)->Result<&'a str,Error>{field(v,k)?.text().ok_or(Error::InvalidResponse)}
fn false_field(v:&Json,k:&str)->Result<(),Error>{if field(v,k)?==&Json::Bool(false){Ok(())}else{invalid()}}
fn uint(v:&Json)->Result<u32,Error>{
    let Json::Number(s)=v else{return invalid();};
    if s.is_empty()||!s.bytes().all(|b|b.is_ascii_digit()){return invalid();}
    s.parse().map_err(|_|Error::InvalidResponse)
}
fn health(v:&Json,authenticated:bool)->Result<Health,Error>{
    if string(v,"protocol")?!=HEALTH{return invalid();}
    false_field(v,"activation_authorized")?;
    let mode=match string(v,"mode")?{"LOCAL_RELAY"=>Mode::LocalRelay,"HISTORICAL_REVIEW_ONLY"=>Mode::HistoricalReview,_=>return invalid()};
    let audit=field(v,"audit")?;
    let audit_pass=match string(audit,"status")?{"PASS"=>true,"BLOCKED"=>false,_=>return invalid()};
    let code=string(audit,"code")?;
    if code.is_empty()||code.len()>80||!code.as_bytes()[0].is_ascii_uppercase()||
        !code.bytes().all(|b|b.is_ascii_uppercase()||b.is_ascii_digit()||b==b'_')||audit_pass!=(code=="OK"){return invalid();}
    let block_count=uint(field(audit,"block_count")?)?;
    if block_count>10_000_000{return invalid();}
    let first_block=match field(audit,"first_block")?{Json::Null=>None,v=>Some(uint(v)?)};
    if first_block.is_some_and(|n|n>=block_count){return invalid();}
    Ok(Health{mode,audit_pass,code:code.into(),block_count,first_block,authenticated})
}
fn remaining(deadline:Instant)->Result<Duration,Error>{
    deadline.checked_duration_since(Instant::now()).filter(|n|!n.is_zero()).ok_or(Error::Unavailable)
}
fn header_size(raw:&[u8])->Result<usize,Error>{
    let h=std::str::from_utf8(raw).map_err(|_|Error::InvalidResponse)?;
    if !h.is_ascii(){return invalid();}
    let mut lines=h.split("\r\n");
    let mut status=lines.next().ok_or(Error::InvalidResponse)?.split_whitespace();
    if !matches!(status.next(),Some("HTTP/1.0"|"HTTP/1.1"))||status.next()!=Some("200"){return invalid();}
    let mut length=None;let mut content_type=false;
    for line in lines{
        let(name,value)=line.split_once(':').ok_or(Error::InvalidResponse)?;
        if name.is_empty()||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'){return invalid();}
        let value=value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding"){return invalid();}
        if name.eq_ignore_ascii_case("content-length"){
            if length.is_some()||value.is_empty()||value.len()>5||!value.bytes().all(|b|b.is_ascii_digit()){return invalid();}
            let size=value.parse::<usize>().map_err(|_|Error::InvalidResponse)?;
            if size==0||size>MAX_BODY{return invalid();}length=Some(size);
        }else if name.eq_ignore_ascii_case("content-type"){
            if content_type||value.split(';').next().map(str::trim)!=Some("application/json"){return invalid();}content_type=true;
        }
    }
    if !content_type{return invalid();}length.ok_or(Error::InvalidResponse)
}
// Fixed literal loopback routes only. Absolute deadline, no proxy/redirect.
fn exchange(port:u16,request:Option<&str>)->Result<Json,Error>{
    if port==0{return invalid();}
    let deadline=Instant::now()+Duration::from_secs(3);
    let addr=SocketAddrV4::new(Ipv4Addr::LOCALHOST,port);
    let mut conn=TcpStream::connect_timeout(&addr.into(),Duration::from_secs(1)).map_err(|_|Error::Unavailable)?;
    let frame=if let Some(body)=request{
        if body.len()>MAX_BODY{return invalid();}
        format!("POST /control/v1/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
    }else{format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n")};
    conn.set_write_timeout(Some(remaining(deadline)?)).map_err(|_|Error::Unavailable)?;
    conn.write_all(frame.as_bytes()).map_err(|_|Error::Unavailable)?;
    let mut raw=Vec::new();let mut chunk=[0u8;2048];let mut end=None;
    loop{
        conn.set_read_timeout(Some(remaining(deadline)?)).map_err(|_|Error::Unavailable)?;
        let n=conn.read(&mut chunk).map_err(|_|Error::Unavailable)?;
        if n==0{return invalid();}
        raw.extend_from_slice(&chunk[..n]);
        if raw.len()>MAX_HEADER+MAX_BODY+4{return invalid();}
        if end.is_none(){
            if let Some(i)=raw.windows(4).position(|w|w==b"\r\n\r\n"){
                if i>MAX_HEADER{return invalid();}
                end=Some((i+4,header_size(&raw[..i])?));
            }else if raw.len()>MAX_HEADER+4{return invalid();}
        }
        if let Some((offset,size))=end{
            if raw.len()>offset+size{return invalid();}
            if raw.len()==offset+size{return decode_json(&raw[offset..]).map_err(|_|Error::InvalidResponse);}
        }
    }
}
pub fn blackchpok_read_health()->Result<Health,Error>{health(&exchange(PORT,None)?,false)}
// Python's existing sorted compact JSON wire uses only ASCII protocol
// strings and unsigned integer/null/bool values for these two actions.
#[cfg(any(windows,test))]
fn canonical(v:&Json)->Result<String,Error>{
    match v{
        Json::Null=>Ok("null".into()),Json::Bool(b)=>Ok(b.to_string()),
        Json::Number(n) if !n.is_empty()&&n.bytes().all(|b|b.is_ascii_digit())&&(n=="0"||!n.starts_with('0'))=>Ok(n.clone()),
        Json::String(s) if s.bytes().all(|b|(32..=126).contains(&b))=>Ok(quote(s)),
        Json::Object(m)=>{
            let mut fields=Vec::with_capacity(m.len());
            for(k,v)in m{
                if !k.bytes().all(|b|(32..=126).contains(&b)){return invalid();}
                fields.push(format!("{}:{}",quote(k),canonical(v)?));
            }
            Ok(format!("{{{}}}",fields.join(",")))
        },
        _=>invalid(),
    }
}
#[cfg(any(windows,test))]
fn hex(raw:&[u8])->String{
    use std::fmt::Write;let mut s=String::with_capacity(raw.len()*2);
    for b in raw{let _=write!(s,"{b:02x}");}s
}
#[cfg(any(windows,test))]
fn decode_hex(s:&str)->Option<[u8;32]>{
    if s.len()!=64{return None;}let mut bytes=[0;32];
    fn nibble(b:u8)->Option<u8>{match b{b'0'..=b'9'=>Some(b-b'0'),b'a'..=b'f'=>Some(b-b'a'+10),_=>None}}
    for(i,p)in s.as_bytes().chunks_exact(2).enumerate(){bytes[i]=nibble(p[0])?*16+nibble(p[1])?;}Some(bytes)
}
#[cfg(any(windows,test))]
fn verify_envelope<'a>(response:&'a Json,nonce:&str,mac:impl FnOnce(&[u8])->Result<[u8;32],Error>)->Result<&'a Json,Error>{
    let Json::Object(outer)=response else{return invalid();};
    if outer.len()!=2{return invalid();}
    let body=field(response,"body")?;
    let supplied=decode_hex(string(response,"mac")?).ok_or(Error::InvalidResponse)?;
    let expected=mac(format!("{CONTROL}:RESPONSE:{}",canonical(body)?).as_bytes())?;
    if supplied.iter().zip(expected.iter()).fold(0u8,|d,(a,b)|d|(*a^*b))!=0||
        string(body,"protocol")?!=CONTROL||string(body,"nonce")?!=nonce{return invalid();}
    false_field(body,"wallet_operations_authorized")?;Ok(body)
}
#[cfg(any(windows,test))]
fn opened(body:&Json)->Result<(),Error>{
    let Json::Object(m)=body else{return invalid();};
    if m.len()!=5||string(body,"view")?!="wallet"||field(body,"queued")?!=&Json::Bool(true){return invalid();}Ok(())
}
#[cfg(windows)]
fn control(open:bool)->Result<Option<Health>,Error>{
    let key=windows::load_session(PORT)?;
    let nonce=hex(&windows::nonce()?);
    let timestamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|Error::ControlUnavailable)?.as_secs();
    let action=if open{"open_account_ui"}else{"status"};
    let view=if open{",\"view\":\"wallet\""}else{""};
    let body=format!("{{\"action\":\"{action}\",\"nonce\":\"{nonce}\",\"protocol\":\"{CONTROL}\",\"timestamp\":{timestamp}{view}}}");
    let tag=hex(&key.mac(format!("{CONTROL}:REQUEST:{body}").as_bytes())?);
    let response=exchange(PORT,Some(&format!("{{\"body\":{body},\"mac\":\"{tag}\"}}")))?;
    let reply=verify_envelope(&response,&nonce,|data|key.mac(data))?;
    if open{opened(reply)?;return Ok(None);}
    let Json::Object(fields)=reply else{return invalid();};
    if !(fields.len()==4||(fields.len()==5&&fields.contains_key("financial"))){return invalid();}
    // Discard any returned financial snapshot; no MEMBER login was proved.
    Ok(Some(health(field(reply,"health")?,true)?))
}
pub const fn blackchpok_supports_control()->bool{cfg!(windows)}
pub fn blackchpok_authenticated_health()->Result<Health,Error>{
    #[cfg(windows)]{control(false)?.ok_or(Error::InvalidResponse)}
    #[cfg(not(windows))]{Err(Error::Unsupported)}
}
/// Success means queued only, not signed in, OWNER, or wallet authorization.
pub fn blackchpok_open_existing_cabinet()->Result<(),Error>{
    #[cfg(windows)]{control(true).map(|_|())}
    #[cfg(not(windows))]{Err(Error::Unsupported)}
}
#[cfg(test)]
mod tests{
    use super::*;
    const HEALTHY:&str=r#"{"protocol":"blackchpok-chain-health-v1","mode":"LOCAL_RELAY","activation_authorized":false,"audit":{"status":"PASS","code":"OK","block_count":7,"first_block":null}}"#;
    #[test]
    fn health_does_not_grant_identity_and_refuses_invalid_reports(){
        let h=health(&decode_json(HEALTHY.as_bytes()).unwrap(),false).unwrap();
        assert_eq!(h.mode,Mode::LocalRelay);assert_eq!(h.block_count,7);assert!(!h.authenticated());
        for s in [HEALTHY.replace("false","true"),HEALTHY.replace("null","7"),HEALTHY.replace("\"OK\"","\"BROKEN\""),HEALTHY.replace("LOCAL_RELAY","PUBLIC_NETWORK"),HEALTHY.replace("\"block_count\":7","\"block_count\":-1")]{
            assert!(health(&decode_json(s.as_bytes()).unwrap(),false).is_err());
        }
        let s=HEALTHY.replace("LOCAL_RELAY","HISTORICAL_REVIEW_ONLY").replace("\"PASS\"","\"BLOCKED\"").replace("\"OK\"","\"AUDIT_FAILED\"");
        let h=health(&decode_json(s.as_bytes()).unwrap(),false).unwrap();
        assert_eq!(h.mode,Mode::HistoricalReview);assert!(!h.audit_pass);
    }
    struct BlackchpokVaultFixture(PathBuf);
    impl BlackchpokVaultFixture{
        fn blackchpok_new()->Self{
            static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
            let id=NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
            let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let root=std::env::temp_dir().join(format!("blackchpok-vault-test-{}-{stamp}-{id}",std::process::id()));
            std::fs::create_dir(&root).unwrap();Self(root)
        }
        fn blackchpok_dir(&self,name:&str)->PathBuf{
            let p=self.0.join(name);std::fs::create_dir_all(&p).unwrap();p
        }
    }
    impl Drop for BlackchpokVaultFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    #[test]
    fn blackchpok_pinned_replica_comparison_never_repairs_or_selects_latest(){
        use BlackchpokReplicaCheck as R;
        use crate::blackchpok_verification_compiler::blackchpok_sha256;
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");let cloud=f.blackchpok_dir("cloud");
        let revision="a".repeat(32);
        let digest=blackchpok_sha256(b"manifest fixture");
        let pin=BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Member,&revision,&digest,None).unwrap();
        let rel=PathBuf::from("encrypted_key_revisions").join(&revision);
        let left=local.join(&rel);let right=cloud.join(&rel);
        std::fs::create_dir_all(&left).unwrap();std::fs::create_dir_all(&right).unwrap();
        for dir in [&left,&right]{
            std::fs::write(dir.join("revision.manifest.enc"),b"manifest fixture").unwrap();
            std::fs::write(dir.join("chpok_wallet.key.enc"),b"ciphertext fixture").unwrap();
        }
        assert_eq!(blackchpok_check_pinned_replicas(&local,&cloud,&pin).unwrap(),R::MatchingCiphertext);
        std::fs::remove_file(right.join("chpok_wallet.key.enc")).unwrap();
        assert_eq!(blackchpok_check_pinned_replicas(&local,&cloud,&pin).unwrap(),R::Missing);
        assert!(!right.join("chpok_wallet.key.enc").exists());
        std::fs::write(right.join("chpok_wallet.key.enc"),b"changed").unwrap();
        assert_eq!(blackchpok_check_pinned_replicas(&local,&cloud,&pin).unwrap(),R::Conflict);
        std::fs::write(right.join("chpok_wallet.key.enc"),b"ciphertext fixture").unwrap();
        for dir in [&left,&right]{std::fs::write(dir.join("revision.manifest.enc"),b"same but unpinned").unwrap();}
        assert_eq!(blackchpok_check_pinned_replicas(&local,&cloud,&pin).unwrap(),R::Conflict);
        assert_eq!(blackchpok_check_pinned_replicas(&local,&local,&pin).unwrap(),R::Conflict);
        assert!(!local.join("chpok_wallet.key").exists()&&!cloud.join("chpok_wallet.key").exists());
    }
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    #[test]
    fn blackchpok_owner_replica_requires_separate_cipher_pin(){
        use BlackchpokReplicaCheck as R;
        use crate::blackchpok_verification_compiler::blackchpok_sha256;
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");let cloud=f.blackchpok_dir("cloud");
        let revision="b".repeat(32);let manifest=blackchpok_sha256(b"owner manifest");
        let cipher=blackchpok_sha256(b"owner cipher");
        assert!(BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Owner,&revision,&manifest,None).is_none());
        assert!(BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Member,"../invalid",&manifest,None).is_none());
        let pin=BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Owner,&revision,&manifest,Some(&cipher)).unwrap();
        let rel=PathBuf::from("encrypted_owner_revisions").join(&revision);
        for dir in [&local,&cloud]{
            let dir=dir.join(&rel);std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("revision.manifest.enc"),b"owner manifest").unwrap();
            std::fs::write(dir.join("owner_master.key.enc"),b"owner cipher").unwrap();
        }
        assert_eq!(blackchpok_check_pinned_replicas(&local,&cloud,&pin).unwrap(),R::MatchingCiphertext);
        for dir in [&local,&cloud]{std::fs::write(dir.join(&rel).join("owner_master.key.enc"),b"same invalid").unwrap();}
        assert_eq!(blackchpok_check_pinned_replicas(&local,&cloud,&pin).unwrap(),R::Conflict);
        for dir in [&local,&cloud]{std::fs::write(dir.join(&rel).join("owner_master.key.enc"),b"owner cipher").unwrap();}
        std::fs::write(cloud.join(&rel).join("chpok_wallet.key.enc"),b"unexpected").unwrap();
        assert_eq!(blackchpok_check_pinned_replicas(&local,&cloud,&pin).unwrap(),R::Conflict);
    }
    #[test]
    fn blackchpok_totp_counter_window_is_bounded_and_code_is_strict(){
        let mut seen=Vec::new();
        let result=blackchpok_match_totp("000123",300,|step|{
            seen.push(step);
            let mut digest=[0u8;20];
            digest[0..4].copy_from_slice(&(if step==6{123u32}else{999u32}).to_be_bytes());
            Ok(digest)
        });
        assert_eq!(result,Ok(true));
        assert_eq!(seen,(6u64..=14).collect::<Vec<_>>());
        for code in ["123","000 123","１２３４５６","1234567",""]{
            assert_eq!(blackchpok_match_totp(code,300,|_|panic!("invalid code must not invoke provider")),Ok(false));
        }
        assert_eq!(blackchpok_match_totp("000123",300,|_|Err(Error::ControlUnavailable)),Err(Error::ControlUnavailable));
        let mut seen=Vec::new();
        assert_eq!(blackchpok_match_totp("000000",0,|step|{seen.push(step);Ok([0u8;20])}),Ok(true));
        assert_eq!(seen,vec![0,1,2,3,4]);
    }
    #[test]
    fn blackchpok_manifest_binding_rejects_cross_role_and_unpinned_cipher(){
        let revision="a".repeat(32);
        let digest="b".repeat(64);
        let manifest_pin="c".repeat(64);
        let member=BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Member,&revision,&manifest_pin,None).unwrap();
        let owner=BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Owner,&revision,&manifest_pin,Some(&digest)).unwrap();
        let raw=format!(r#"{{"format":"blackchpok-revision-v1","revision":"{revision}","keys":{{"wallet":"{digest}"}}}}"#);
        assert!(blackchpok_manifest_binds_cipher(&member,raw.as_bytes(),&digest));
        assert!(!blackchpok_manifest_binds_cipher(&owner,raw.as_bytes(),&digest));
        assert!(!blackchpok_manifest_binds_cipher(&member,raw.as_bytes(),&"d".repeat(64)));
        let mixed=raw.replace(&format!("\"wallet\":\"{digest}\""),&format!("\"wallet\":\"{digest}\",\"owner\":\"{digest}\""));
        assert!(!blackchpok_manifest_binds_cipher(&member,mixed.as_bytes(),&digest));
        assert!(!blackchpok_manifest_binds_cipher(&member,raw.replace(&revision,&"d".repeat(32)).as_bytes(),&digest));
        let raw=format!(r#"{{"format":"blackchpok-owner-revision-v1","revision":"{revision}","owner_public":"7eb67c2b757f40cf1a918a135a776b8e8a166868607d06ab803154c30a788146","key_sha256":"{digest}"}}"#);
        assert!(blackchpok_manifest_binds_cipher(&owner,raw.as_bytes(),&digest));
        assert!(!blackchpok_manifest_binds_cipher(&member,raw.as_bytes(),&digest));
        assert!(!blackchpok_manifest_binds_cipher(&owner,raw.replace("7eb67c2b","00000000").as_bytes(),&digest));
    }
    #[test]
    fn blackchpok_authenticated_key_wrapper_is_role_bound_and_bounded(){
        use BlackchpokRevisionRole as R;
        let member=br#"{"format":"blackchpok-key-v1","kind":"wallet","key":"e30="}"#;
        let owner=br#"{ "key": "e30=", "kind": "owner", "format": "blackchpok-key-v1" }"#;
        assert_eq!(blackchpok_key_wrapper_matches_role(member,R::Member),Some(()));
        assert_eq!(blackchpok_key_wrapper_matches_role(owner,R::Owner),Some(()));
        assert!(blackchpok_key_wrapper_matches_role(member,R::Owner).is_none());
        assert!(blackchpok_key_wrapper_matches_role(owner,R::Member).is_none());
        for invalid in [
            br#"{"format":"blackchpok-key-v1","kind":"wallet","key":"e31="}"#.as_slice(),
            br#"{"format":"blackchpok-key-v1","kind":"wallet","key":""}"#,
            br#"{"format":"blackchpok-key-v1","kind":"wallet","key":null}"#,
            br#"{"format":"blackchpok-key-v1","kind":"wallet","kind":"owner"}"#,
            br#"{"format":"blackchpok-key-v1","kind":"wallet","key":"e30=","extra":"x"}"#,
            br#"{"format":"blackchpok-key-v1","kind":"wallet","key":"e30=",}"#,
            br#"{"format":"blackchpok-key-v1","kind":"wallet","key":"e30="}{}"#,
            br#"{"format":"blackchpok-key-v1","kind":"w\u0061llet","key":"e30="}"#,
            br#"{"format":"blackchpok-key-v2","kind":"wallet","key":"e30="}"#,
        ]{
            assert!(blackchpok_key_wrapper_matches_role(invalid,R::Member).is_none());
        }
        let oversized=format!(r#"{{"format":"blackchpok-key-v1","kind":"wallet","key":"{}"}}"#,"AAAA".repeat(87_382));
        assert!(blackchpok_key_wrapper_matches_role(oversized.as_bytes(),R::Member).is_none());
    }
    #[cfg(windows)]
    #[test]
    fn blackchpok_authenticated_cipher_cannot_override_manifest_role(){
        // Independent AESGCM fixtures, fixed TEST key, four distinct nonces.
        // Both manifests bind exact ciphertext; only the first has wallet kind.
        const GOOD_KEY:&[u8]=b"eyJ2IjoyLCJzYWx0IjoiQVFFQkFRRUJBUUVCQVFFQkFRRUJBUT09Iiwibm9uY2UiOiJBUUVCQVFFQkFRRUJBUUVCIiwiY2lwaGVyIjoiRE9HRFdocm9DUkwyYmtWNmRBWXhzNmdHLzdUNnJuMjVpdlp4M2I4bDNGckZ1QVp0M0xRdFVqUk9rcXNRaWF3YjdweHFOMnlhc2luQVZGbnpYTG5rTFFMQW44QXVZS2p2SlVOUCJ9";
        const GOOD_MANIFEST:&[u8]=b"eyJ2IjoyLCJzYWx0IjoiQWdJQ0FnSUNBZ0lDQWdJQ0FnSUNBZz09Iiwibm9uY2UiOiJBZ0lDQWdJQ0FnSUNBZ0lDIiwiY2lwaGVyIjoiNEFwLzFNdTBVQy9wdjRDYVh4aTVlSCtCM3dQL2VRcVVORGVpYWhnRlpMVGgydlJBYlZPRnNhb0Q3ZC9Jd216NUU3aHQvQ2ZJdVFWdHN5dlRmSGdQTmIyaU1neGVTejd3aTl4c3BpMWZhOFRSbE9UUzI3YWMzVXlmMXM3UDVVM2RZNlV1NWtrSlF6REduVGZyemhzeGcyeEs4ZVFyRXpyWXJvK0ZSelNZTmNKUk1rUzkySTUxajI1WGc0NXhMOVdUWnlRNkVBMGM5VTNxOFBiak9tWUQ5ekUzTEpoQ0MxbHE1TXp5Mm5vSlBhRlJDWlhNeEFnPSJ9";
        const BAD_KEY:&[u8]=b"eyJ2IjoyLCJzYWx0IjoiQXdNREF3TURBd01EQXdNREF3TURBdz09Iiwibm9uY2UiOiJBd01EQXdNREF3TURBd01EIiwiY2lwaGVyIjoibFdsYXVYbi9NMkw4WnlRY29jczNiSGsraHAreDFWZlUrNUF3TENZT2l6bnliVmo4bjZVWWtpYk9OaXhIYVZaL2l2Uk5qczZSZHBjY2dCblloOExQWDFsRHhVb0V5SWpVcitNPSJ9";
        const BAD_MANIFEST:&[u8]=b"eyJ2IjoyLCJzYWx0IjoiQkFRRUJBUUVCQVFFQkFRRUJBUUVCQT09Iiwibm9uY2UiOiJCQVFFQkFRRUJBUUVCQVFFIiwiY2lwaGVyIjoiSDZXbzUxczQ4T25vUDNrSlNaekNhL2N4ZlFzWnBCV0lZVVpQeVdKNlJ2Mk1Wd3BESVZjUFF0Q0lSSEpmNUgrQVg0ZTAvL3pMcTZiVnhteWdjWnExYk5VWW1tRTlCbFI1RVBweitraHVycHNrN25IUEo2SlRYbGlUTXNQSTRnV2VQeWxFeXZuRXQ4UXJjRDJIY2lKcVoyaldkRFREVHlHM09aaU5KRzRHTG9iQitjK1B0L2FHaytQMHg3RGF0eHJWNjViSzRsU2dGVkJLM3ZQRHdMMUJNcGRucjhUcnE2RDkrY2R6LzloMHZiakZ5RzFSc3RRPSJ9";
        for (manifest,cipher,expected) in [
            (GOOD_MANIFEST,GOOD_KEY,Ok(())),(BAD_MANIFEST,BAD_KEY,Err(Error::InvalidResponse))
        ]{
            let pin=BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Member,
                &"a".repeat(32),&crate::blackchpok_verification_compiler::blackchpok_sha256(manifest),None).unwrap();
            assert_eq!(blackchpok_authenticate_revision_envelopes(&pin,manifest,cipher,|_,key|{
                *key=std::array::from_fn(|i|i as u8);Ok(())
            }),expected);
        }
        assert!(blackchpok_owner_development_grant().is_none());
    }
    #[test]
    fn blackchpok_history_pin_rejects_missing_ambiguous_and_activation_metadata(){
        let raw=format!(r#"{{"format":"blackchpok-migration-recovery-checkpoint-v1","archive_sha256":"{}","receipt_sha256":"{}","backup_id":"{}","rotation":null,"activation_authorized":false}}"#,
            "a".repeat(64),"b".repeat(64),"c".repeat(64));
        assert!(blackchpok_parse_history_pin(raw.as_bytes()).is_ok());
        for changed in [raw.replace("false","true"),raw.replace("null","{}"),
            raw.replace(r#""rotation":null"#,r#""rotation":null,"rotation":null"#),
            raw.replace(&"a".repeat(64),"not-a-digest")]{
            assert!(blackchpok_parse_history_pin(changed.as_bytes()).is_err());
        }
        let rotation=format!(r#"{{"revision":"{}","checkpoint":"{}","staged_sha256":"{}"}}"#,
            "d".repeat(32),"e".repeat(64),"f".repeat(64));
        assert!(blackchpok_parse_history_pin(raw.replace("null",&rotation).as_bytes()).is_ok());
    }
    #[test]
    fn blackchpok_native_ledger_anchor_rejects_overflow_and_noninteger_height(){
        let hash="a".repeat(64);
        let raw=format!(r#"{{"height":7,"block_hash":"{hash}"}}"#);
        assert_eq!(blackchpok_parse_ledger_anchor(raw.as_bytes()),Some((7,hash)));
        for height in ["-1","1.0","1e0","true","\"1\"","18446744073709551616"]{
            assert!(blackchpok_parse_ledger_anchor(raw.replace("\"height\":7",&format!("\"height\":{height}")).as_bytes()).is_none());
        }
        assert!(blackchpok_parse_ledger_anchor(raw.replace("\"height\":7","\"height\":7,\"height\":7").as_bytes()).is_none());
    }
    #[test]
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    fn blackchpok_pinned_history_reader_checks_exact_bytes_and_fixed_file_budget(){
        use crate::blackchpok_durable::{blackchpok_read_verified_file,BLACKCHPOK_HISTORY_ARCHIVE_LIMIT};
        use crate::blackchpok_verification_compiler::blackchpok_sha256;
        let root=std::env::temp_dir().join(format!("blackchpok-history-read-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackchpokHistoryFixture(PathBuf);
        impl Drop for BlackchpokHistoryFixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _fixture=BlackchpokHistoryFixture(root.clone());
        // File-reader test only: these bytes deliberately are not a ledger.
        let raw=vec![b'x';1024*1024+1];
        let digest=blackchpok_sha256(&raw);
        let path=root.join("chpok_ledger.json");
        std::fs::write(root.join("alternate.json"),&raw).unwrap();
        assert!(blackchpok_read_pinned_history_archive(&root,&digest).unwrap().is_none());
        std::fs::write(&path,&raw).unwrap();
        assert_eq!(blackchpok_read_pinned_history_archive(&root,&digest).unwrap(),Some(raw.clone()));
        assert!(blackchpok_read_verified_file(&root,Path::new("alternate.json"),BLACKCHPOK_HISTORY_ARCHIVE_LIMIT).is_err());
        assert!(matches!(blackchpok_read_pinned_history_archive(&root,&"0".repeat(64)),Err(Error::InvalidResponse)));
        assert!(matches!(blackchpok_read_pinned_history_archive(&root,"not-a-pin"),Err(Error::InvalidResponse)));
        std::fs::write(&path,b"changed").unwrap();
        assert!(matches!(blackchpok_read_pinned_history_archive(&root,&digest),Err(Error::InvalidResponse)));
        std::fs::File::create(&path).unwrap().set_len(BLACKCHPOK_HISTORY_ARCHIVE_LIMIT as u64+1).unwrap();
        assert!(matches!(blackchpok_read_pinned_history_archive(&root,&digest),Err(Error::ControlUnavailable)));
        std::fs::write(&path,&raw).unwrap();
        let alias=root.join("alias.json");
        if std::fs::hard_link(&path,&alias).is_ok(){
            assert!(matches!(blackchpok_read_pinned_history_archive(&root,&digest),Err(Error::ControlUnavailable)));
            std::fs::remove_file(alias).unwrap();
        }
        assert_eq!(std::fs::read(path).unwrap(),raw);
    }

    #[test]
    fn blackchpok_selected_history_inspection_does_not_promote_unverified_review(){
        let raw=format!(r#"[{{"block_hash":"{}"}}]"#,"a".repeat(64));
        let encoded=crate::blackchpok_discovery::blackchpok_encode_base64(raw.as_bytes());
        let bundle=format!(r#"{{"activation_authorized":false,"format":"blackchpok-portable-history-review-v1","ledger_base64":"{encoded}","receipt":{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":"{}","signature":"{}"}}}}"#,
            "b".repeat(64),"c".repeat(128));
        let report=blackchpok_inspect_history_bundle(bundle.as_bytes(),1_700_000_000_000,|_,_,_|false).unwrap();
        assert_eq!(report.candidate_genesis_hash,"a".repeat(64));
        assert_eq!(report.block_count,1);
        assert!(!report.signed_review_verified);
        assert!(blackchpok_inspect_history_bundle(bundle.replace("false","true").as_bytes(),1_700_000_000_000,|_,_,_|true).is_err());
    }

    #[test]
    fn blackchpok_encrypted_history_framing_and_bundle_require_exact_pins(){
        use crate::blackchpok_verification_compiler::blackchpok_sha256;
        let mut blob=BLACKCHPOK_HISTORY_MAGIC.to_vec();
        blob.extend(0u8..16);blob.extend(0u8..12);blob.extend([7u8;31]);
        let id=blackchpok_sha256(&blob);
        let (salt,nonce,header,cipher)=blackchpok_history_backup_parts(&blob,&id).unwrap();
        assert_eq!(salt,std::array::from_fn::<_,16,_>(|i|i as u8));
        assert_eq!(nonce,std::array::from_fn::<_,12,_>(|i|i as u8));
        assert_eq!(header,&blob[..BLACKCHPOK_HISTORY_HEADER]);assert_eq!(cipher,&[7u8;31]);
        assert!(blackchpok_history_backup_parts(&blob,&"0".repeat(64)).is_err());
        assert!(blackchpok_history_backup_parts(&blob[..BLACKCHPOK_HISTORY_HEADER+16],&id).is_err());
        blob[0]^=1;
        assert!(blackchpok_history_backup_parts(&blob,&blackchpok_sha256(&blob)).is_err());
        // Structural fixture only: synthetic receipt is NOT a valid OWNER signature.
        let receipt=format!(r#"{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":"{}","signature":"{}"}}"#,
            "d".repeat(64),"e".repeat(128));
        let pin=BlackchpokHistoryPin{archive:blackchpok_sha256(b"synthetic archive"),
            receipt:blackchpok_sha256(receipt.as_bytes()),backup:id,rotation:None};
        let plain=format!(r#"{{"activation_authorized":false,"format":"blackchpok-portable-history-review-v1","ledger_base64":"c3ludGhldGljIGFyY2hpdmU=","receipt":{receipt}}}"#);
        assert_eq!(blackchpok_decode_pinned_history_bundle(plain.as_bytes(),&pin,receipt.as_bytes()).unwrap(),b"synthetic archive");
        for altered in [plain.replacen("false","true",1),plain.replace("c3ludGhldGljIGFyY2hpdmU=","YQ=="),
            plain.replace(&"e".repeat(128),&"f".repeat(128)),
            plain.replacen("\"receipt\":","\"extra\":0,\"receipt\":",1),
            plain.replacen("\"format\":","\"format\":\"duplicate\",\"format\":",1)]{
            assert!(blackchpok_decode_pinned_history_bundle(altered.as_bytes(),&pin,receipt.as_bytes()).is_err());
        }
        let wrong=BlackchpokHistoryPin{archive:"0".repeat(64),..pin};
        assert!(blackchpok_decode_pinned_history_bundle(plain.as_bytes(),&wrong,receipt.as_bytes()).is_err());
    }

    #[test]
    fn blackchpok_history_candidate_rechecks_exact_native_selection(){
        use crate::blackchpok_verification_compiler::blackchpok_sha256;
        let raw=b"synthetic archive";
        let receipt=format!(r#"{{"activation_authorized":false,"format":"blackchpok-signed-state-review-v1","proposal_sha256":"{}","signature":"{}"}}"#,
            "d".repeat(64),"e".repeat(128)).into_bytes();
        let archive=blackchpok_sha256(raw);
        let digest=blackchpok_sha256(&receipt);
        let make_pin=|backup:&str|BlackchpokHistoryPin{
            archive:archive.clone(),receipt:digest.clone(),backup:backup.repeat(64),rotation:None,
        };
        let mut reads=0;
        assert_eq!(blackchpok_with_pinned_history(raw,||{
            reads+=1;Ok((make_pin("a"),receipt.clone()))
        },|a,r,d|{assert_eq!(a,archive);assert_eq!(r,receipt);assert_eq!(d,digest);Ok(7)}),Ok(7));
        assert_eq!(reads,2);
        let mut reads=0;
        assert_eq!(blackchpok_with_pinned_history(raw,||{
            reads+=1;Ok((make_pin(if reads==1{"a"}else{"b"}),receipt.clone()))
        },|_,_,_|Ok(7)),Err(Error::ControlUnavailable));
        let mut reads=0;
        assert_eq!(blackchpok_with_pinned_history(raw,||{
            reads+=1;
            Ok((make_pin("a"),if reads==1{receipt.clone()}else{b"changed receipt".to_vec()}))
        },|_,_,_|Ok(7)),Err(Error::ControlUnavailable));
        assert_eq!(blackchpok_with_pinned_history(b"changed",||Ok((make_pin("a"),receipt.clone())),
            |_,_,_|->Result<(),Error>{panic!("wrong archive reached verifier")}),Err(Error::InvalidResponse));
        assert_eq!(blackchpok_with_pinned_history(raw,||Ok((make_pin("a"),b"{}".to_vec())),
            |_,_,_|->Result<(),Error>{panic!("wrong receipt reached verifier")}),Err(Error::InvalidResponse));
    }
    #[test]
    fn blackchpok_v2_envelope_rejects_malformed_and_downgraded_input(){
        let parsed=blackchpok_parse_vault_envelope(BLACKCHPOK_V2_FIXTURE).unwrap();
        assert_eq!(parsed.salt,core::array::from_fn(|i|i as u8));
        assert_eq!(parsed.nonce,core::array::from_fn(|i|i as u8));
        assert_eq!(parsed.cipher.len(),32);
        for raw in [b"".as_slice(),b"not base64",b"e30=",b"eyJ2IjoxfQ==",b"eyJ2IjoyfQ=="]{
            assert!(blackchpok_parse_vault_envelope(raw).is_none());
        }
        assert!(blackchpok_parse_vault_envelope(&vec![b'A';BLACKCHPOK_ENVELOPE_LIMIT+1]).is_none());
    }
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    #[test]
    fn blackchpok_replica_shape_never_accepts_identical_malformed_copies(){
        use BlackchpokReplicaCheck as R;
        use crate::blackchpok_verification_compiler::blackchpok_sha256;
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");let cloud=f.blackchpok_dir("cloud");
        let revision="e".repeat(32);
        let pin=BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Member,&revision,&blackchpok_sha256(BLACKCHPOK_V2_FIXTURE),None).unwrap();
        let relative=PathBuf::from("encrypted_key_revisions").join(&revision);
        for dir in [&local,&cloud]{
            let path=dir.join(&relative);std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("revision.manifest.enc"),BLACKCHPOK_V2_FIXTURE).unwrap();
            std::fs::write(path.join("chpok_wallet.key.enc"),BLACKCHPOK_V2_FIXTURE).unwrap();
        }
        assert_eq!(blackchpok_check_revision(&local,&cloud,&pin,true).unwrap(),R::MatchingCiphertext);
        for dir in [&local,&cloud]{std::fs::write(dir.join(&relative).join("chpok_wallet.key.enc"),b"same invalid").unwrap();}
        assert_eq!(blackchpok_check_revision(&local,&cloud,&pin,true).unwrap(),R::Conflict);
        assert!(!local.join("chpok_wallet.key").exists());
    }
    #[cfg(any(windows,target_os="macos",all(target_os="linux",any(target_arch="x86",target_arch="x86_64"))))]
    #[test]
    fn blackchpok_current_revision_requires_stable_pin_and_both_copies(){
        use crate::blackchpok_verification_compiler::blackchpok_sha256;
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");let cloud=f.blackchpok_dir("cloud");
        let revision="a".repeat(32);
        let pin=BlackchpokRevisionPin::blackchpok_new(BlackchpokRevisionRole::Member,&revision,
            &blackchpok_sha256(BLACKCHPOK_V2_FIXTURE),None).unwrap();
        let snapshot=BlackchpokPinSnapshot{
            policy:BlackchpokStartupPolicy{address:format!("chpok1{}","a".repeat(38)),owner:None},
            wallet:pin,anchor:b"synthetic-anchor".to_vec(),markers:[None,None],
        };
        let relative=PathBuf::from("encrypted_key_revisions").join(&revision);
        for root in [&local,&cloud]{
            let dir=root.join(&relative);std::fs::create_dir_all(&dir).unwrap();
            for name in ["revision.manifest.enc","chpok_wallet.key.enc"]{
                std::fs::write(dir.join(name),BLACKCHPOK_V2_FIXTURE).unwrap();
            }
        }
        let load=||Ok(Some(snapshot.clone()));
        let member=BlackchpokRevisionRole::Member;
        let owner=BlackchpokRevisionRole::Owner;
        // Mock only the crypto provider; actual filesystem checks execute.
        assert_eq!(blackchpok_authenticate_pinned_snapshot(&local,&cloud,member,load,|pin,material|{
            assert!(pin==&snapshot.wallet);
            assert_eq!(material.manifest.as_slice(),BLACKCHPOK_V2_FIXTURE);
            assert_eq!(material.cipher.as_slice(),BLACKCHPOK_V2_FIXTURE);Ok(())
        }),Ok(()));
        assert!(blackchpok_authenticate_pinned_snapshot(&local,&cloud,owner,load,|_,_|panic!("no owner pin")).is_err());
        assert!(blackchpok_authenticate_pinned_snapshot(&local,&cloud,member,||Ok(None),|_,_|panic!("no native pin")).is_err());
        let mut changed=snapshot.clone();changed.anchor.push(0);
        for changed_at in [2,3]{
            let mut samples=0;
            assert!(blackchpok_authenticate_pinned_snapshot(&local,&cloud,member,||{
                samples+=1;Ok(Some(if samples==changed_at{changed.clone()}else{snapshot.clone()}))
            },|_,_|{assert_ne!(changed_at,2);Ok(())}).is_err());
        }
        let target=cloud.join(&relative).join("chpok_wallet.key.enc");
        assert!(blackchpok_authenticate_pinned_snapshot(&local,&cloud,member,load,|_,_|{
            std::fs::write(&target,b"changed while deriving").unwrap();Ok(())
        }).is_err());
        assert_eq!(std::fs::read(&target).unwrap(),b"changed while deriving");
        std::fs::remove_file(&target).unwrap();
        assert!(blackchpok_authenticate_pinned_snapshot(&local,&cloud,member,load,|_,_|panic!("missing replica")).is_err());
        assert!(!target.exists()&&!local.join("chpok_wallet.key").exists());
        assert!(blackchpok_owner_development_grant().is_none());
    }
    #[test]
    fn blackchpok_native_pin_metadata_rejects_wrong_scope_and_format(){
        let address=format!("chpok1{}","a".repeat(38));
        let revision="b".repeat(32);let manifest="c".repeat(64);let cipher="d".repeat(64);
        let raw=format!(r#"{{"format":2,"address":"{address}","owner":["{revision}","{manifest}","{cipher}"]}}"#);
        let policy=blackchpok_parse_startup(raw.as_bytes()).unwrap();
        assert_eq!(policy.address,address);
        assert_eq!(policy.owner.unwrap().cipher.as_deref(),Some(cipher.as_str()));
        assert!(blackchpok_parse_startup(address.as_bytes()).unwrap().owner.is_none());
        assert!(blackchpok_parse_startup(raw.replace(&revision,"../bad").as_bytes()).is_none());
        assert!(blackchpok_parse_startup(raw.replace("\"format\":2","\"format\":1").as_bytes()).is_none());
        let cp=format!(r#"{{"revision":"{revision}","manifest_sha256":"{manifest}"}}"#);
        assert!(blackchpok_parse_checkpoint(cp.as_bytes()).is_some());
        assert!(blackchpok_parse_checkpoint(cp.replace(&manifest,"0").as_bytes()).is_none());
        let marker=format!(r#"{{"format":"encrypted-wallet-startup-v1","address":"{address}"}}"#);
        assert!(blackchpok_valid_marker(marker.as_bytes(),&address));
        assert!(!blackchpok_valid_marker(marker.as_bytes(),"chpok1other"));
        let anchor=format!(r#"{{"height":0,"block_hash":"{manifest}"}}"#);
        assert!(blackchpok_valid_anchor(anchor.as_bytes()));
        assert!(!blackchpok_valid_anchor(anchor.replace("\"height\":0","\"height\":-1").as_bytes()));
    }
    #[test]
    fn blackchpok_existing_encrypted_evidence_never_requires_plaintext(){
        use BlackchpokChainEvidenceError as E;
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");
        let ledger=local.join("chpok_ledger.json");
        let marker=local.join(".encrypted_wallet_startup.json");
        let fence=local.join(".encrypted_wallet_required");
        let encrypted=local.join("chpok_wallet.key.enc");
        let revisions=local.join("encrypted_key_revisions");
        let legacy=local.join("chpok_wallet.key");
        assert_eq!(blackchpok_existing_chain_evidence(&local),Err(E::History));
        std::fs::write(&marker,b"fixture evidence only").unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Err(E::History));
        std::fs::write(&ledger,b"fixture ledger").unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Ok(()));
        std::fs::write(&marker,vec![0;513]).unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Err(E::Wallet));
        std::fs::remove_file(&marker).unwrap();
        std::fs::write(&fence,b"fixture fence").unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Ok(()));
        std::fs::remove_file(&fence).unwrap();
        std::fs::write(&encrypted,b"fixture ciphertext").unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Ok(()));
        std::fs::remove_file(&encrypted).unwrap();
        std::fs::create_dir(&revisions).unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Ok(()));
        assert!(!legacy.exists());
        std::fs::remove_dir(&revisions).unwrap();
        std::fs::create_dir(&marker).unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Err(E::Wallet));
        std::fs::remove_dir(&marker).unwrap();
        std::fs::write(&legacy,b"fixture legacy").unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Ok(()));
        assert_eq!(std::fs::read(&ledger).unwrap(),b"fixture ledger");
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_linked_startup_evidence_is_not_admission(){
        use BlackchpokChainEvidenceError as E;
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");
        std::fs::write(local.join("chpok_ledger.json"),b"fixture").unwrap();
        let outside=f.0.join("other");
        std::fs::write(&outside,b"fixture").unwrap();
        std::os::unix::fs::symlink(&outside,local.join(".encrypted_wallet_required")).unwrap();
        assert_eq!(blackchpok_existing_chain_evidence(&local),Err(E::Wallet));
    }
    #[test]
    fn blackchpok_explicit_drive_is_authoritative_and_independent(){
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");
        let root=f.blackchpok_dir("Google Drive");
        let vault=f.blackchpok_dir("Google Drive/BlackChpokIDE_Vault");
        let roots=[root];
        let select=|value:&Path|blackchpok_select_vault(&local,&f.0,Some(value.as_os_str()),&roots);
        assert!(matches!(select(&vault),BlackchpokVaultDiscovery::Existing(p) if p==vault.canonicalize().unwrap()));
        for path in [local.clone(),f.0.clone(),f.blackchpok_dir("local/cloud"),f.0.join("missing"),PathBuf::from("relative")]{
            assert_eq!(select(&path).blackchpok_status(),BlackchpokVaultStatus::InvalidConfiguration);
        }
        assert!(matches!(select(Path::new("~/Google Drive/BlackChpokIDE_Vault")),BlackchpokVaultDiscovery::Existing(_)));
        assert_eq!(std::fs::read_dir(&vault).unwrap().count(),0);
    }
    #[test]
    fn blackchpok_drive_discovery_refuses_ambiguity_and_never_initializes(){
        use BlackchpokVaultStatus as S;
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");
        let root=f.blackchpok_dir("Google Drive");
        let leaf=f.blackchpok_dir("Google Drive/My Drive");
        let select=|roots:&[PathBuf]|blackchpok_select_vault(&local,&f.0,None,roots);
        assert_eq!(select(&[root.clone(),leaf.clone()]).blackchpok_status(),S::InitializationRequired);
        assert!(!leaf.join("BlackChpokIDE_Vault").exists());
        let first=f.blackchpok_dir("Google Drive/My Drive/BlackChpokIDE_Vault");
        assert!(matches!(select(&[root.clone(),leaf.clone(),leaf.clone()]),BlackchpokVaultDiscovery::Existing(p) if p==first.canonicalize().unwrap()));
        let other=f.blackchpok_dir("account2/My Drive");
        f.blackchpok_dir("account2/My Drive/BlackChpokIDE_Vault");
        assert_eq!(select(&[leaf,other]).blackchpok_status(),S::Ambiguous);
        assert_eq!(select(&[f.0.join("missing")]).blackchpok_status(),S::Unavailable);
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_drive_discovery_rejects_symlink_vault(){
        let f=BlackchpokVaultFixture::blackchpok_new();
        let local=f.blackchpok_dir("local");
        let root=f.blackchpok_dir("Google Drive");
        let target=f.blackchpok_dir("other");
        let alias=root.join("BlackChpokIDE_Vault");
        std::os::unix::fs::symlink(&target,&alias).unwrap();
        assert_eq!(blackchpok_select_vault(&local,&f.0,Some(alias.as_os_str()),&[]).blackchpok_status(),BlackchpokVaultStatus::InvalidConfiguration);
        assert_eq!(blackchpok_select_vault(&local,&f.0,None,&[root]).blackchpok_status(),BlackchpokVaultStatus::Unavailable);
    }
    #[test]
    fn blackchpok_cabinet_requires_owned_authenticated_audited_relay(){
        for owned in [false,true]{
            for authenticated in [false,true]{
                let mut h=health(&decode_json(HEALTHY.as_bytes()).unwrap(),authenticated).unwrap();
                assert_eq!(h.blackchpok_cabinet_ready(owned),owned&&authenticated);
                h.mode=Mode::HistoricalReview;
                assert!(!h.blackchpok_cabinet_ready(owned));
                h.mode=Mode::LocalRelay;
                h.audit_pass=false;
                assert!(!h.blackchpok_cabinet_ready(owned));
            }
        }
        assert!(blackchpok_owner_development_grant().is_none());
    }
    #[test]
    fn http_requires_bounded_unique_length(){
        assert_eq!(header_size(b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: 14"),Ok(14));
        for bad in [b"HTTP/1.1 302 Found\r\nContent-Type: application/json\r\nContent-Length: 14".as_slice(),
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 14\r\ncontent-length: 14",
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 14\r\nTransfer-Encoding: chunked",
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 99999"]{assert!(header_size(bad).is_err());}
    }
    #[test]
    fn isolated_loopback_health(){
        let listener=std::net::TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();let port=listener.local_addr().unwrap().port();
        let server=std::thread::spawn(move||{
            let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut req=Vec::new();let mut b=[0u8;1];
            while !req.ends_with(b"\r\n\r\n"){s.read_exact(&mut b).unwrap();req.push(b[0]);assert!(req.len()<2048);}
            assert!(req.starts_with(b"GET /health HTTP/1.1\r\n"));
            s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{HEALTHY}",HEALTHY.len()).as_bytes()).unwrap();
        });
        let h=health(&exchange(port,None).unwrap(),false).unwrap();
        assert_eq!(h.block_count,7);assert!(!h.authenticated());server.join().unwrap();
    }
    #[test]
    fn ack_requires_nonce_mac_shape_and_no_authority(){
        let nonce="a".repeat(64);let tag=hex(&[42;32]);
        let raw=format!(r#"{{"mac":"{tag}","body":{{"view":"wallet","protocol":"{CONTROL}","queued":true,"wallet_operations_authorized":false,"nonce":"{nonce}"}}}}"#);
        let v=decode_json(raw.as_bytes()).unwrap();
        let body=verify_envelope(&v,&nonce,|data|{
            assert_eq!(std::str::from_utf8(data).unwrap(),format!("{CONTROL}:RESPONSE:{{\"nonce\":\"{nonce}\",\"protocol\":\"{CONTROL}\",\"queued\":true,\"view\":\"wallet\",\"wallet_operations_authorized\":false}}"));Ok([42;32])
        }).unwrap();
        assert_eq!(opened(body),Ok(()));
        assert!(verify_envelope(&v,&"b".repeat(64),|_|Ok([42;32])).is_err());
        assert!(verify_envelope(&v,&nonce,|_|Ok([43;32])).is_err());
        let wrong=decode_json(raw.replace("false","true").as_bytes()).unwrap();
        assert!(verify_envelope(&wrong,&nonce,|_|Ok([42;32])).is_err());
        let wrong=decode_json(raw.replace("\"wallet\"","\"owner\"").as_bytes()).unwrap();
        assert!(opened(verify_envelope(&wrong,&nonce,|_|Ok([42;32])).unwrap()).is_err());
    }
}

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_owner_development_grant as owner_development_grant;
pub use self::blackchpok_read_health as read_health;
pub use self::blackchpok_supports_control as supports_control;
pub use self::blackchpok_authenticated_health as authenticated_health;
pub use self::blackchpok_open_existing_cabinet as open_existing_cabinet;

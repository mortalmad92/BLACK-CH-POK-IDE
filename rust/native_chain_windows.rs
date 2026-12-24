//! Narrow Windows OS adapter for the existing read-only control session.
//! No wallet/OWNER key access or homemade cryptography. Publisher-only metadata updates are separately scoped.
use super::Error;
use std::{ffi::c_void,ptr};
type Handle=*mut c_void;
#[repr(C)]
struct Credential{
    flags:u32,kind:u32,target:*mut u16,comment:*mut u16,last_written:[u32;2],
    blob_size:u32,blob:*mut u8,persist:u32,attribute_count:u32,
    attributes:*mut c_void,target_alias:*mut u16,username:*mut u16,
}
#[link(name="advapi32")]
extern "system"{
    fn CredReadW(target:*const u16,kind:u32,flags:u32,result:*mut *mut Credential)->i32;
    fn CredFree(value:*mut c_void);
    fn CredWriteW(credential:*const Credential,flags:u32)->i32;
    fn RegOpenKeyExW(key:Handle,subkey:*const u16,options:u32,access:u32,result:*mut Handle)->i32;
    fn RegCloseKey(key:Handle)->i32;
    fn RegEnumKeyExW(key:Handle,index:u32,name:*mut u16,name_len:*mut u32,reserved:*mut u32,
        class:*mut u16,class_len:*mut u32,last_write:*mut c_void)->i32;
    fn RegEnumValueW(key:Handle,index:u32,name:*mut u16,name_len:*mut u32,reserved:*mut u32,
        kind:*mut u32,data:*mut u8,data_len:*mut u32)->i32;
}
#[link(name="bcrypt")]
extern "system"{
    fn BCryptOpenAlgorithmProvider(handle:*mut Handle,algorithm:*const u16,implementation:*const u16,flags:u32)->i32;
    fn BCryptCloseAlgorithmProvider(handle:Handle,flags:u32)->i32;
    fn BCryptHash(handle:Handle,secret:*const u8,secret_len:u32,input:*const u8,input_len:u32,output:*mut u8,output_len:u32)->i32;
    fn BCryptGenRandom(handle:Handle,buffer:*mut u8,len:u32,flags:u32)->i32;
    fn BCryptSetProperty(handle:Handle,name:*const u16,input:*const u8,len:u32,flags:u32)->i32;
    fn BCryptGenerateSymmetricKey(handle:Handle,key:*mut Handle,object:*mut u8,object_len:u32,
        secret:*const u8,secret_len:u32,flags:u32)->i32;
    fn BCryptDestroyKey(key:Handle)->i32;
    fn BCryptDecrypt(key:Handle,input:*mut u8,input_len:u32,info:*mut c_void,iv:*mut u8,iv_len:u32,
        output:*mut u8,output_len:u32,written:*mut u32,flags:u32)->i32;
}
const SERVICE:&str="BlackChpokIDE.PortableKeyVault.v1";
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(std::iter::once(0)).collect()}
struct OwnedCredential(*mut Credential);
impl Drop for OwnedCredential{
    fn drop(&mut self){if !self.0.is_null(){// SAFETY: allocation from CredReadW, freed once.
        unsafe{CredFree(self.0.cast());}
    }}
}
pub(super) struct SessionKey([u8;32]);
impl Drop for SessionKey{
    fn drop(&mut self){
        // Best effort, not a guarantee of erasing all provider/OS copies.
        for b in &mut self.0{unsafe{ptr::write_volatile(b,0);}}
    }
}
fn parse_blob(blob:&[u8])->Result<SessionKey,Error>{
    let blob=if blob.starts_with(&[0xff,0xfe]){&blob[2..]}else{blob};
    if blob.len()!=128{return Err(Error::ControlUnavailable);}
    fn nibble(pair:&[u8])->Result<u8,Error>{
        if pair[1]!=0{return Err(Error::ControlUnavailable);}
        match pair[0]{b'0'..=b'9'=>Ok(pair[0]-b'0'),b'a'..=b'f'=>Ok(pair[0]-b'a'+10),_=>Err(Error::ControlUnavailable)}
    }
    let mut result=SessionKey([0;32]);
    for(i,p)in blob.chunks_exact(4).enumerate(){result.0[i]=nibble(&p[..2])?*16+nibble(&p[2..])?;}Ok(result)
}
fn blackchpok_read_account<T>(target:&str,account:&str,parse:impl FnOnce(&[u8])->Result<T,Error>)->Result<Option<T>,Error>{
    blackchpok_read_account_inner(target,account,false,parse)
}
fn blackchpok_read_account_inner<T>(target:&str,account:&str,strict:bool,parse:impl FnOnce(&[u8])->Result<T,Error>)->Result<Option<T>,Error>{
    let target=wide(target);let account=wide(account);let mut raw=ptr::null_mut();
    // SAFETY: NUL-terminated target and valid out pointer, CRED_TYPE_GENERIC.
    let ok=unsafe{CredReadW(target.as_ptr(),1,0,&mut raw)};
    if ok==0{
        if std::io::Error::last_os_error().raw_os_error()==Some(1168){return Ok(None);}
        return Err(Error::ControlUnavailable);
    }
    let owned=OwnedCredential(raw);if owned.0.is_null(){return Err(Error::ControlUnavailable);}
    // SAFETY: live OS CREDENTIALW allocation; username is NUL-terminated.
    let cred=unsafe{&*owned.0};
    if cred.kind!=1||cred.username.is_null(){return Err(Error::ControlUnavailable);}
    // Compare username BEFORE accessing the credential blob. Service target
    // can belong to another keyring account; never copy that account's bytes.
    for(i,expected)in account.iter().enumerate(){if unsafe{*cred.username.add(i)}!=*expected{return if strict{Err(Error::ControlUnavailable)}else{Ok(None)};}}
    if cred.blob_size==0||cred.blob_size>2048||cred.blob.is_null(){return Err(Error::ControlUnavailable);}
    let bytes=unsafe{std::slice::from_raw_parts(cred.blob,cred.blob_size as usize)};
    parse(bytes).map(Some)
}
fn read(target:&str,account:&str)->Result<Option<SessionKey>,Error>{
    blackchpok_read_account(target,account,parse_blob)
}
fn blackchpok_parse_metadata_blob(blob:&[u8])->Result<Vec<u8>,Error>{
    let blob=if blob.starts_with(&[0xff,0xfe]){&blob[2..]}else{blob};
    if blob.is_empty()||blob.len()>2048||blob.len()%2!=0{return Err(Error::ControlUnavailable);}
    let mut result=Vec::with_capacity(blob.len()/2);
    for pair in blob.chunks_exact(2){
        if pair[1]!=0||!matches!(pair[0],b'\t'|b'\r'|b'\n'|0x20..=0x7e){return Err(Error::ControlUnavailable);}
        result.push(pair[0]);
    }
    Ok(result)
}
// Only native pin metadata accounts, never wallet/owner unlock credentials.
pub(super) fn blackchpok_read_pin_metadata(account:&str)->Result<Option<Vec<u8>>,Error>{
    let valid=if let Some(id)=account.strip_prefix("startup:"){
        super::blackchpok_is_hex(id,64)
    }else if let Some(id)=account.strip_prefix("checkpoint:").or_else(||account.strip_prefix("ledger-anchor:")){
        super::blackchpok_valid_address(id)
    }else{false};
    if !valid{return Err(Error::ControlUnavailable);}
    if let Some(value)=blackchpok_read_account(SERVICE,account,blackchpok_parse_metadata_blob)?{return Ok(Some(value));}
    blackchpok_read_account(&format!("{account}@{SERVICE}"),account,blackchpok_parse_metadata_blob)
}
// Historical review metadata only. Check both WinVault keyring layouts.
// Conflicting copies must not silently select one history over another.
pub(super) fn blackchpok_read_history_metadata(account:&str)->Result<Option<Vec<u8>>,Error>{
    let valid=account.strip_prefix("historical-review:")
        .or_else(||account.strip_prefix("migration-recovery:"))
        .is_some_and(super::blackchpok_valid_address);
    if !valid{return Err(Error::ControlUnavailable);}
    let primary=blackchpok_read_account(SERVICE,account,blackchpok_parse_metadata_blob)?;
    let alternate=blackchpok_read_account(&format!("{account}@{SERVICE}"),account,blackchpok_parse_metadata_blob)?;
    match (primary,alternate){
        (Some(a),Some(b)) if a!=b=>Err(Error::InvalidResponse),
        (Some(a),_)|(_,Some(a))=>Ok(Some(a)),
        _=>Ok(None),
    }
}
// Dedicated Publisher target, not either legacy wallet credential layout.
// Only public key and bundle digest/sequence metadata; never keys/tokens.
pub(super) fn blackchpok_read_publication_pin(network:&str)->Result<Option<Vec<u8>>,Error>{
    if !super::blackchpok_is_hex(network,64){return Err(Error::ControlUnavailable);}
    let account=format!("publisher:{network}");
    let target=format!("BlackChpokIDE.PublicPublisher.v1:{network}");
    blackchpok_read_account_inner(&target,&account,true,blackchpok_parse_metadata_blob)
}
// Only an existing network-bound Publisher record can be advanced.
// The caller holds the fixed local publisher lease and has validated the
// transition. The input is ASCII public metadata, never a secret.
// WinVault does not supply compare-and-swap: the cooperating lease and
// pre/post reads are required, and cannot protect against other same-user code.
pub(super) fn blackchpok_advance_publication_pin(network:&str,prior:&[u8],next:&[u8])->Result<(),Error>{
    if !super::blackchpok_is_hex(network,64)||next.is_empty()||next.len()>1024||
        !next.iter().all(|b|matches!(b,0x20..=0x7e))||prior==next{return Err(Error::InvalidResponse);}
    if blackchpok_read_publication_pin(network)?.as_deref()!=Some(prior){return Err(Error::ControlUnavailable);}
    let mut target=wide(&format!("BlackChpokIDE.PublicPublisher.v1:{network}"));
    let mut username=wide(&format!("publisher:{network}"));
    let mut blob=next.iter().flat_map(|&byte|[byte,0]).collect::<Vec<u8>>();
    let credential=Credential{flags:0,kind:1,target:target.as_mut_ptr(),comment:ptr::null_mut(),
        last_written:[0;2],blob_size:blob.len() as u32,blob:blob.as_mut_ptr(),
        persist:2,attribute_count:0,attributes:ptr::null_mut(),target_alias:ptr::null_mut(),username:username.as_mut_ptr()};
    // SAFETY: CRED_TYPE_GENERIC, local-machine persistence, owned live
    // NUL-terminated UTF-16 buffers and bounded non-secret credential blob.
    // No delete, fallback, generic arbitrary-target writer or retry.
    if unsafe{CredWriteW(&credential,0)}==0{return Err(Error::ControlUnavailable);}
    if blackchpok_read_publication_pin(network)?.as_deref()!=Some(next){return Err(Error::ControlUnavailable);}
    Ok(())
}
// Separate binary credential: no wallet key, passphrase or raw seed file.
// Secret lifetime is limited to the native operation and its in-process
// trusted crypto provider. No Debug, Clone, public export or logging.
pub(super) struct BlackchpokPublisherSeed([u8;32]);
impl BlackchpokPublisherSeed{
    pub(super) fn blackchpok_bytes(&self)->&[u8;32]{&self.0}
}
impl Drop for BlackchpokPublisherSeed{
    fn drop(&mut self){
        for byte in &mut self.0{unsafe{ptr::write_volatile(byte,0);}}
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
pub(super) fn blackchpok_generate_publisher_seed()->Result<BlackchpokPublisherSeed,Error>{
    let mut seed=BlackchpokPublisherSeed([0;32]);
    // SAFETY: system-preferred RNG, valid owned writable 32-byte buffer.
    if unsafe{BCryptGenRandom(ptr::null_mut(),seed.0.as_mut_ptr(),32,2)}!=0||seed.0==[0;32]{
        return Err(Error::ControlUnavailable);
    }
    Ok(seed)
}
pub(super) fn blackchpok_read_publisher_seed(network:&str)->Result<Option<BlackchpokPublisherSeed>,Error>{
    if !super::blackchpok_is_hex(network,64){return Err(Error::ControlUnavailable);}
    blackchpok_read_account_inner(&format!("BlackChpokIDE.PublicPublisherSeed.v1:{network}"),
        &format!("publisher-seed:{network}"),true,|bytes|{
            let mut seed=BlackchpokPublisherSeed([0;32]);
            if bytes.len()!=32{return Err(Error::InvalidResponse);}
            seed.0.copy_from_slice(bytes);
            if seed.0==[0;32]{return Err(Error::InvalidResponse);}
            Ok(seed)
        })
}
fn blackchpok_create_publisher_record(network:&str,is_seed:bool,bytes:&[u8])->Result<(),Error>{
    if !super::blackchpok_is_hex(network,64){return Err(Error::InvalidResponse);}
    let (target,account)=if is_seed{
        if bytes.len()!=32||blackchpok_read_publisher_seed(network)?.is_some(){return Err(Error::ControlUnavailable);}
        (format!("BlackChpokIDE.PublicPublisherSeed.v1:{network}"),format!("publisher-seed:{network}"))
    }else{
        if bytes.is_empty()||bytes.len()>1024||!bytes.iter().all(|b|matches!(b,0x20..=0x7e))||
            blackchpok_read_publication_pin(network)?.is_some(){return Err(Error::ControlUnavailable);}
        (format!("BlackChpokIDE.PublicPublisher.v1:{network}"),format!("publisher:{network}"))
    };
    let mut target=wide(&target);let mut username=wide(&account);
    // Only public metadata is encoded; seed borrowed directly from its
    // zeroizing owner. WinVault stores it under current-user OS protection.
    let mut metadata=Vec::new();
    let (blob,size)=if is_seed{(bytes.as_ptr() as *mut u8,bytes.len())}else{
        metadata.extend(bytes.iter().flat_map(|&b|[b,0]));
        (metadata.as_mut_ptr(),metadata.len())
    };
    let credential=Credential{flags:0,kind:1,target:target.as_mut_ptr(),comment:ptr::null_mut(),
        last_written:[0;2],blob_size:size as u32,blob,persist:2,attribute_count:0,
        attributes:ptr::null_mut(),target_alias:ptr::null_mut(),username:username.as_mut_ptr()};
    // SAFETY: bounded input-only buffers alive during synchronous CredWriteW.
    // Cooperating writer lease required; OS API is not an atomic create-only CAS.
    if unsafe{CredWriteW(&credential,0)}==0{return Err(Error::ControlUnavailable);}
    Ok(())
}
pub(super) fn blackchpok_enroll_publisher_seed(network:&str,seed:&BlackchpokPublisherSeed)->Result<(),Error>{
    blackchpok_create_publisher_record(network,true,seed.blackchpok_bytes())?;
    let saved=blackchpok_read_publisher_seed(network)?.ok_or(Error::ControlUnavailable)?;
    if saved.blackchpok_bytes()!=seed.blackchpok_bytes(){return Err(Error::ControlUnavailable);}
    Ok(())
}
pub(super) fn blackchpok_enroll_publication_pin(network:&str,pin:&[u8])->Result<(),Error>{
    blackchpok_create_publisher_record(network,false,pin)?;
    if blackchpok_read_publication_pin(network)?.as_deref()!=Some(pin){return Err(Error::ControlUnavailable);}
    Ok(())
}

// Fixed-origin public cache transport (GET and separately scoped PUT). WinHTTP/Schannel perform
// TLS and HTTP framing; no curl process, third-party TLS implementation,
// automatic credentials, redirects, proxy, cookies, user-controlled URL or application retry.
#[link(name="winhttp")]
extern "system"{
    fn WinHttpOpen(agent:*const u16,access:u32,proxy:*const u16,bypass:*const u16,flags:u32)->Handle;
    fn WinHttpConnect(session:Handle,server:*const u16,port:u16,reserved:u32)->Handle;
    fn WinHttpOpenRequest(connection:Handle,verb:*const u16,path:*const u16,version:*const u16,
        referer:*const u16,accept:*const *const u16,flags:u32)->Handle;
    fn WinHttpSetTimeouts(handle:Handle,resolve:i32,connect:i32,send:i32,receive:i32)->i32;
    fn WinHttpSetOption(handle:Handle,option:u32,value:*mut c_void,length:u32)->i32;
    fn WinHttpSendRequest(request:Handle,headers:*const u16,headers_len:u32,
        optional:*mut c_void,optional_len:u32,total_len:u32,context:usize)->i32;
    fn WinHttpReceiveResponse(request:Handle,reserved:*mut c_void)->i32;
    fn WinHttpQueryHeaders(request:Handle,level:u32,name:*const u16,buffer:*mut c_void,
        length:*mut u32,index:*mut u32)->i32;
    fn WinHttpReadData(request:Handle,buffer:*mut c_void,size:u32,read:*mut u32)->i32;
    fn WinHttpCloseHandle(handle:Handle)->i32;
}
struct BlackchpokHttpHandle(Handle);
impl BlackchpokHttpHandle{
    fn blackchpok_owned(handle:Handle)->Result<Self,Error>{
        if handle.is_null(){Err(Error::Unavailable)}else{Ok(Self(handle))}
    }
    fn blackchpok_option(&self,option:u32,mut value:u32)->Result<(),Error>{
        // SAFETY: live handle, correctly sized writable DWORD.
        if unsafe{WinHttpSetOption(self.0,option,(&mut value as *mut u32).cast(),4)}==0{
            return Err(Error::Unavailable);
        }
        Ok(())
    }
}
impl Drop for BlackchpokHttpHandle{
    fn drop(&mut self){unsafe{WinHttpCloseHandle(self.0);}}
}
pub(super) fn blackchpok_read_publication_snapshot()->Result<(u16,Vec<u8>),Error>{
    blackchpok_publication_exchange(None,false)
}
pub(super) fn blackchpok_read_retained_publication_snapshot()->Result<(u16,Vec<u8>),Error>{
    blackchpok_publication_exchange(None,true)
}
pub(super) fn blackchpok_valid_publication_token(token:&str)->bool{
    (32..=256).contains(&token.len())&&token.bytes().all(|b|
        b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))
}
pub(super) fn blackchpok_put_publication_snapshot(body:&[u8],token:&str)->Result<(u16,Vec<u8>),Error>{
    blackchpok_publication_exchange(Some((body,token)),false)
}
struct BlackchpokPublicationHeaders(Vec<u16>);
impl Drop for BlackchpokPublicationHeaders{
    fn drop(&mut self){
        for unit in &mut self.0{unsafe{ptr::write_volatile(unit,0);}}
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
fn blackchpok_publication_exchange(put:Option<(&[u8],&str)>,historical:bool)->Result<(u16,Vec<u8>),Error>{
    if historical&&put.is_some(){return Err(Error::InvalidResponse);}
    use std::time::{Duration,Instant};
    use crate::blackchpok_public_feed::BLACKCHPOK_PUBLIC_WIRE_LIMIT;
    const ACCESS_NO_PROXY:u32=1;
    const OPTION_CONNECT_RETRIES:u32=4;
    const OPTION_RECEIVE_RESPONSE_TIMEOUT:u32=7;
    const OPTION_DISABLE_FEATURE:u32=63;
    const OPTION_ENABLE_FEATURE:u32=79;
    const OPTION_SECURE_PROTOCOLS:u32=84;
    const OPTION_MAX_RESPONSE_HEADER_SIZE:u32=91;
    const DISABLE_COOKIES_REDIRECTS_AUTH_KEEPALIVE:u32=0x0f;
    const ENABLE_SSL_REVOCATION:u32=1;
    const TLS_1_2_AND_1_3:u32=0x0000_2800;
    const FLAG_SECURE_REFRESH:u32=0x0080_0100;
    const QUERY_STATUS_NUMBER:u32=0x2000_0013;
    let mut outgoing=Vec::new();
    let mut headers=BlackchpokPublicationHeaders(Vec::with_capacity(512));
    let limit=if let Some((body,token))=put{
        if body.is_empty()||body.len()>BLACKCHPOK_PUBLIC_WIRE_LIMIT||!blackchpok_valid_publication_token(token){return Err(Error::InvalidResponse);}
        outgoing.extend_from_slice(body);
        headers.0.extend("Content-Type: application/json\r\nAuthorization: Bearer ".encode_utf16());
        headers.0.extend(token.encode_utf16());
        headers.0.extend("\r\n".encode_utf16());
        4096
    }else{BLACKCHPOK_PUBLIC_WIRE_LIMIT};
    let started=Instant::now();
    let check=||if started.elapsed()>=Duration::from_secs(15){Err(Error::Unavailable)}else{Ok(())};
    let agent=wide("BLACK CH.POK Publisher");
    // SAFETY: synchronous WinHTTP handles and owned NUL-terminated strings;
    // null proxy/bypass is required for the explicit NO_PROXY access mode.
    let session=BlackchpokHttpHandle::blackchpok_owned(unsafe{
        WinHttpOpen(agent.as_ptr(),ACCESS_NO_PROXY,ptr::null(),ptr::null(),0)
    })?;
    if unsafe{WinHttpSetTimeouts(session.0,3000,3000,3000,3000)}==0{return Err(Error::Unavailable);}
    session.blackchpok_option(OPTION_CONNECT_RETRIES,1)?;
    session.blackchpok_option(OPTION_SECURE_PROTOCOLS,TLS_1_2_AND_1_3)?;
    session.blackchpok_option(OPTION_MAX_RESPONSE_HEADER_SIZE,64*1024)?;
    let host=wide("blackchpok.pages.dev");
    let connection=BlackchpokHttpHandle::blackchpok_owned(unsafe{WinHttpConnect(session.0,host.as_ptr(),443,0)})?;
    let verb=wide(if put.is_some(){"PUT"}else{"GET"});
    let path=wide(if historical{"/api/snapshot.json?view=history"}else{"/api/snapshot.json"});
    let json=wide("application/json");
    let accept=[json.as_ptr(),ptr::null()];
    let request=BlackchpokHttpHandle::blackchpok_owned(unsafe{
        WinHttpOpenRequest(connection.0,verb.as_ptr(),path.as_ptr(),ptr::null(),ptr::null(),
            accept.as_ptr(),FLAG_SECURE_REFRESH)
    })?;
    request.blackchpok_option(OPTION_DISABLE_FEATURE,DISABLE_COOKIES_REDIRECTS_AUTH_KEEPALIVE)?;
    request.blackchpok_option(OPTION_ENABLE_FEATURE,ENABLE_SSL_REVOCATION)?;
    request.blackchpok_option(OPTION_RECEIVE_RESPONSE_TIMEOUT,5000)?;
    check()?;
    // Fixed destination; token is present only on PUT. No OS default
    // authentication. Buffers outlive request handle/response completion.
    // The application never retries a failed or ambiguous send.
    let (header,header_len,body,body_len)=if put.is_some(){
        (headers.0.as_ptr(),headers.0.len() as u32,outgoing.as_mut_ptr().cast(),outgoing.len() as u32)
    }else{(ptr::null(),0,ptr::null_mut(),0)};
    if unsafe{WinHttpSendRequest(request.0,header,header_len,body,body_len,body_len,0)}==0{
        return Err(Error::Unavailable);
    }
    check()?;
    if unsafe{WinHttpReceiveResponse(request.0,ptr::null_mut())}==0{return Err(Error::Unavailable);}
    check()?;
    let mut status=0u32;
    let mut size=4u32;
    if unsafe{WinHttpQueryHeaders(request.0,QUERY_STATUS_NUMBER,ptr::null(),
        (&mut status as *mut u32).cast(),&mut size,ptr::null_mut())}==0||
        size!=4||!(100..=599).contains(&status){return Err(Error::InvalidResponse);}
    if status!=200{return Ok((status as u16,Vec::new()));}
    let mut body=Vec::new();
    let mut buffer=[0u8;8192];
    loop{
        check()?;
        // Read at most one byte beyond the budget to distinguish an exact
        // maximum-sized response from truncation. Never parse partial data.
        let wanted=(limit+1-body.len()).min(buffer.len());
        let mut received=0u32;
        if unsafe{WinHttpReadData(request.0,buffer.as_mut_ptr().cast(),wanted as u32,&mut received)}==0{
            return Err(Error::Unavailable);
        }
        check()?;
        if received as usize>wanted{return Err(Error::InvalidResponse);}
        if received==0{break;}
        body.extend_from_slice(&buffer[..received as usize]);
        if body.len()>limit{return Err(Error::InvalidResponse);}
    }
    if body.is_empty(){return Err(Error::InvalidResponse);}
    Ok((200,body))
}

pub(super) fn blackchpok_normcase(path:&str)->Option<String>{
    #[link(name="kernel32")]
    extern "system"{
        fn LCMapStringEx(locale:*const u16,flags:u32,src:*const u16,src_len:i32,
            dst:*mut u16,dst_len:i32,version:*mut c_void,reserved:*mut c_void,sort_handle:isize)->i32;
    }
    let input=path.replace('/',"\\").encode_utf16().collect::<Vec<_>>();
    if input.is_empty()||input.len()>32767||input.contains(&0){return None;}
    let locale=[0u16]; // LOCALE_NAME_INVARIANT, as in Python ntpath.normcase.
    // SAFETY: valid bounded UTF-16 input, documented size query and null optional arguments.
    let size=unsafe{LCMapStringEx(locale.as_ptr(),0x100,input.as_ptr(),input.len() as i32,
        ptr::null_mut(),0,ptr::null_mut(),ptr::null_mut(),0)};
    if !(1..=65536).contains(&size){return None;}
    let mut out=vec![0u16;size as usize];
    let written=unsafe{LCMapStringEx(locale.as_ptr(),0x100,input.as_ptr(),input.len() as i32,
        out.as_mut_ptr(),size,ptr::null_mut(),ptr::null_mut(),0)};
    if written!=size{return None;}
    String::from_utf16(&out).ok()
}
pub(super) fn load_session(port:u16)->Result<SessionKey,Error>{
    let account=format!("chain-control-session-v1:{port}");
    if let Some(key)=read(SERVICE,&account)?{return Ok(key);}
    read(&format!("{account}@{SERVICE}"),&account)?.ok_or(Error::ControlUnavailable)
}
struct Algorithm(Handle);
impl Drop for Algorithm{
    fn drop(&mut self){if !self.0.is_null(){unsafe{BCryptCloseAlgorithmProvider(self.0,0);}}}
}
struct BlackchpokAesKey(Handle);
impl Drop for BlackchpokAesKey{
    fn drop(&mut self){if !self.0.is_null(){unsafe{BCryptDestroyKey(self.0);}}}
}
// Plaintext remains in memory, never printable. Best-effort wipe on all exits.
pub(super) struct BlackchpokVaultPlaintext(Vec<u8>);
impl BlackchpokVaultPlaintext{
    pub(super) fn blackchpok_from_bytes(bytes:Vec<u8>)->Self{Self(bytes)}
    pub(super) fn blackchpok_bytes(&self)->&[u8]{&self.0}
}
struct BlackchpokDerivedBuffer([u8;32]);
impl Drop for BlackchpokDerivedBuffer{
    fn drop(&mut self){
        for byte in &mut self.0{unsafe{ptr::write_volatile(byte,0);}}
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
pub(super) fn blackchpok_open_v2_with_derivation(
    envelope:&super::BlackchpokVaultEnvelope,
    derive:&mut impl FnMut(&[u8;16],&mut [u8;32])->Result<(),Error>,
)->Result<BlackchpokVaultPlaintext,Error>{
    let mut key=BlackchpokDerivedBuffer([0;32]);
    derive(&envelope.salt,&mut key.0)?;
    blackchpok_open_v2_with_derived_key(&key.0,envelope)
}
impl Drop for BlackchpokVaultPlaintext{
    fn drop(&mut self){
        for byte in &mut self.0{unsafe{ptr::write_volatile(byte,0);}}
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
#[repr(C)]
struct BlackchpokAuthModeInfo{
    size:u32,version:u32,nonce:*mut u8,nonce_len:u32,aad:*mut u8,aad_len:u32,
    tag:*mut u8,tag_len:u32,mac:*mut u8,mac_len:u32,aad_used:u32,data_used:u64,flags:u32,
}
/// Windows CNG AES-256-GCM with the exact v2 AAD and 128-bit tag.
/// Caller must supply the real Argon2id-derived key; never a raw password.
/// Not connected to the cabinet or credential store until KDF parity is accepted.
pub(super) fn blackchpok_open_v2_with_derived_key(key:&[u8;32],envelope:&super::BlackchpokVaultEnvelope)
    ->Result<BlackchpokVaultPlaintext,Error>{
    blackchpok_open_aes_gcm(key,envelope.nonce,super::BLACKCHPOK_VAULT_V2_AAD,&envelope.cipher)
}
// History format authenticates its entire binary header, not the vault AAD.
pub(super) fn blackchpok_open_history_with_derivation(
    salt:&[u8;16],nonce:[u8;12],header:&[u8],cipher:&[u8],
    derive:&mut impl FnMut(&[u8;16],&mut [u8;32])->Result<(),Error>,
)->Result<BlackchpokVaultPlaintext,Error>{
    if header.len()!=super::BLACKCHPOK_HISTORY_HEADER||!header.starts_with(super::BLACKCHPOK_HISTORY_MAGIC)||
        header[super::BLACKCHPOK_HISTORY_MAGIC.len()..super::BLACKCHPOK_HISTORY_MAGIC.len()+16]!=salt[..]||
        header[super::BLACKCHPOK_HISTORY_MAGIC.len()+16..]!=nonce[..]||
        cipher.len()<=16||cipher.len()>super::BLACKCHPOK_ENVELOPE_LIMIT{return Err(Error::InvalidResponse);}
    let mut key=BlackchpokDerivedBuffer([0;32]);
    derive(salt,&mut key.0)?;
    blackchpok_open_aes_gcm(&key.0,nonce,header,cipher)
}
fn blackchpok_open_aes_gcm(key:&[u8;32],mut nonce:[u8;12],aad:&[u8],encrypted:&[u8])
    ->Result<BlackchpokVaultPlaintext,Error>{
    if encrypted.len()<=16||encrypted.len()>super::BLACKCHPOK_ENVELOPE_LIMIT||aad.is_empty()||aad.len()>128{
        return Err(Error::ControlUnavailable);
    }
    let mut handle=ptr::null_mut();
    let status=unsafe{BCryptOpenAlgorithmProvider(&mut handle,wide("AES").as_ptr(),ptr::null(),0)};
    if status<0||handle.is_null(){return Err(Error::ControlUnavailable);}
    let algorithm=Algorithm(handle);
    let mode=wide("ChainingModeGCM");
    let status=unsafe{BCryptSetProperty(algorithm.0,wide("ChainingMode").as_ptr(),
        mode.as_ptr().cast(),(mode.len()*2) as u32,0)};
    if status<0{return Err(Error::ControlUnavailable);}
    let mut raw_key=ptr::null_mut();
    // Windows 7+ CNG owns the allocated key object when object is NULL.
    let status=unsafe{BCryptGenerateSymmetricKey(algorithm.0,&mut raw_key,ptr::null_mut(),0,key.as_ptr(),32,0)};
    if status<0||raw_key.is_null(){return Err(Error::ControlUnavailable);}
    let native_key=BlackchpokAesKey(raw_key);
    let payload_len=encrypted.len()-16;
    let mut cipher=encrypted[..payload_len].to_vec();
    let mut tag=[0u8;16];tag.copy_from_slice(&encrypted[payload_len..]);
    let mut aad=aad.to_vec();
    let mut info=BlackchpokAuthModeInfo{
        size:std::mem::size_of::<BlackchpokAuthModeInfo>() as u32,version:1,
        nonce:nonce.as_mut_ptr(),nonce_len:12,aad:aad.as_mut_ptr(),aad_len:aad.len() as u32,
        tag:tag.as_mut_ptr(),tag_len:16,mac:ptr::null_mut(),mac_len:0,aad_used:0,data_used:0,flags:0,
    };
    let mut output=BlackchpokVaultPlaintext(vec![0;payload_len]);let mut written=0;
    // SAFETY: live key, owned buffers, exact lengths; one-shot authenticated
    // decryption. Failed authentication discards and wipes the output.
    let status=unsafe{BCryptDecrypt(native_key.0,cipher.as_mut_ptr(),payload_len as u32,
        (&mut info as *mut BlackchpokAuthModeInfo).cast(),ptr::null_mut(),0,
        output.0.as_mut_ptr(),payload_len as u32,&mut written,0)};
    if status<0||written as usize!=payload_len{return Err(Error::ControlUnavailable);}
    Ok(output)
}
// Share the platform hash primitive for both existing control HMAC and TOTP.
// Call sites fix algorithm/output size; no untrusted algorithm selection.
fn blackchpok_hash<const N:usize>(name:&str,secret:Option<&[u8]>,input:&[u8])->Result<[u8;N],Error>{
    let mut handle=ptr::null_mut();
    let flags=if secret.is_some(){8}else{0};
    let status=unsafe{BCryptOpenAlgorithmProvider(&mut handle,wide(name).as_ptr(),ptr::null(),flags)};
    if status<0||handle.is_null(){return Err(Error::ControlUnavailable);}
    let algorithm=Algorithm(handle);
    let size=u32::try_from(input.len()).map_err(|_|Error::ControlUnavailable)?;
    let (key,key_len)=match secret{
        Some(bytes) if !bytes.is_empty()=>(bytes.as_ptr(),u32::try_from(bytes.len()).map_err(|_|Error::ControlUnavailable)?),
        Some(_)=>return Err(Error::ControlUnavailable),
        None=>(ptr::null(),0),
    };
    let out_len=u32::try_from(N).map_err(|_|Error::ControlUnavailable)?;
    let mut out=[0u8;N];
    // SAFETY: owned live algorithm, fixed output length, input/key slices live through the call.
    let status=unsafe{BCryptHash(algorithm.0,key,key_len,input.as_ptr(),size,out.as_mut_ptr(),out_len)};
    if status<0{Err(Error::ControlUnavailable)}else{Ok(out)}
}
impl SessionKey{
    pub(super) fn mac(&self,input:&[u8])->Result<[u8;32],Error>{
        blackchpok_hash("SHA256",Some(&self.0),input)
    }
}
// Decode the existing Base32 Authenticator secret in memory only. The
// generated secrets are 20 bytes; bounded legacy Base32 lengths are accepted.
fn blackchpok_totp_secret(encoded:&str)->Result<BlackchpokVaultPlaintext,Error>{
    let raw=encoded.trim().as_bytes();
    if raw.is_empty()||raw.len()>512{return Err(Error::InvalidResponse);}
    let count=raw.iter().position(|&b|b==b'=').unwrap_or(raw.len());
    let pad=(8-count%8)%8;
    if count==0||!matches!(count%8,0|2|4|5|7)||raw.len()-count>pad||
        raw[count..].iter().any(|&b|b!=b'='){return Err(Error::InvalidResponse);}
    let mut result=BlackchpokVaultPlaintext(Vec::with_capacity(count*5/8));
    let(mut buffer,mut bits)=(0u16,0u8);
    for &byte in &raw[..count]{
        let value=match byte.to_ascii_uppercase(){
            b'A'..=b'Z'=>byte.to_ascii_uppercase()-b'A',
            b'2'..=b'7'=>byte-b'2'+26,
            _=>return Err(Error::InvalidResponse),
        };
        buffer=(buffer<<5)|u16::from(value);bits+=5;
        if bits>=8{
            bits-=8;result.0.push((buffer>>bits) as u8);
            buffer&=(1u16<<bits)-1;
        }
    }
    if result.0.is_empty(){return Err(Error::InvalidResponse);}
    Ok(result)
}
/// Verifies the code against an already authenticated secret and both
/// supplied commitment sources. Does not read keys, grant access, record
/// lockout attempts or consume a TOTP step. Those remain session-layer gates.
pub(super) fn blackchpok_verify_authenticator_factor(
    secret:&str,code:&str,unix_seconds:u64,wallet_commitment:Option<&str>,ledger_commitment:Option<&str>,
)->Result<bool,Error>{
    if code.len()!=6||!code.bytes().all(|b|b.is_ascii_digit()){return Ok(false);}
    let key=blackchpok_totp_secret(secret)?;
    let mut input=BlackchpokVaultPlaintext(b"CHPOK_2FA_COMMIT:".to_vec());
    input.0.extend_from_slice(secret.as_bytes());
    let digest=blackchpok_hash::<32>("SHA256",None,&input.0)?;
    let mut hex=[0u8;64];
    const ABC:&[u8;16]=b"0123456789abcdef";
    for (i,b) in digest.into_iter().enumerate(){hex[i*2]=ABC[(b>>4) as usize];hex[i*2+1]=ABC[(b&15) as usize];}
    for expected in [wallet_commitment,ledger_commitment].into_iter().flatten().filter(|v|!v.is_empty()){
        if !super::blackchpok_is_hex(expected,64)||!super::blackchpok_equal_bytes(&hex,expected.as_bytes()){
            return Err(Error::ControlUnavailable);
        }
    }
    super::blackchpok_match_totp(code,unix_seconds,|step|
        blackchpok_hash::<20>("SHA1",Some(&key.0),&step.to_be_bytes()))
}
pub(super) fn nonce()->Result<[u8;32],Error>{
    let mut n=[0;32];
    // SAFETY: system-preferred RNG, NULL provider, 32 writable bytes.
    let status=unsafe{BCryptGenRandom(ptr::null_mut(),n.as_mut_ptr(),32,2)};
    if status<0{Err(Error::ControlUnavailable)}else{Ok(n)}
}
// Only the existing DriveFS Share subtree, read access, bounded enumeration.
// Do not collect registry value names, account identifiers, credentials or logs.
struct BlackchpokRegistryKey(Handle);
impl Drop for BlackchpokRegistryKey{
    fn drop(&mut self){unsafe{RegCloseKey(self.0);}}
}
fn blackchpok_registry_open(parent:Handle,name:&[u16])->Result<Option<BlackchpokRegistryKey>,()>{
    let mut out=ptr::null_mut();
    // SAFETY: caller supplies NUL-terminated UTF-16 and a live/predefined HKEY.
    let status=unsafe{RegOpenKeyExW(parent,name.as_ptr(),0,0x20019,&mut out)};
    match status{0 if !out.is_null()=>Ok(Some(BlackchpokRegistryKey(out))),2|3=>Ok(None),_=>Err(())}
}
fn blackchpok_drive_path(raw:&[u16])->Option<std::path::PathBuf>{
    use std::{ffi::OsString,os::windows::ffi::OsStringExt,path::{Component,Prefix,PathBuf}};
    let end=raw.iter().rposition(|c|*c!=0).map_or(0,|i|i+1);
    if end==0||raw[..end].contains(&0){return None;}
    let path=PathBuf::from(OsString::from_wide(&raw[..end]));
    // No automatic UNC/network shares, relative paths or device namespaces.
    if path.is_absolute()&&matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_))){Some(path)}else{None}
}
pub(super) fn blackchpok_drive_registry_roots()->Result<Vec<std::path::PathBuf>,()>{
    use std::time::{Duration,Instant};
    const NO_MORE:i32=259;
    let hkcu=(-2147483647isize) as Handle; // HKEY_CURRENT_USER, sign-extended.
    let Some(root)=blackchpok_registry_open(hkcu,&wide("Software\\Google\\DriveFS\\Share"))? else{return Ok(Vec::new())};
    let deadline=Instant::now()+Duration::from_secs(3);
    let mut pending=vec![root];let mut visited=0usize;let mut budget=4096usize;let mut paths=Vec::new();
    let mut name=vec![0u16;16384];let mut data=vec![0u16;32768];
    while let Some(key)=pending.pop(){
        visited+=1;if visited>256{return Err(());}
        let mut index=0;
        loop{
            if budget==0||Instant::now()>=deadline{return Err(());}budget-=1;
            let mut n=name.len() as u32;let mut size=(data.len()*2) as u32;let mut kind=0;
            // SAFETY: buffers and in/out lengths cover all supplied capacity.
            let status=unsafe{RegEnumValueW(key.0,index,name.as_mut_ptr(),&mut n,ptr::null_mut(),
                &mut kind,data.as_mut_ptr().cast(),&mut size)};
            if status==NO_MORE{break;}
            if status!=0||size as usize>data.len()*2{return Err(());}
            if matches!(kind,1|2)&&size%2==0{
                if let Some(path)=blackchpok_drive_path(&data[..size as usize/2]){paths.push(path);}
            }
            index+=1;
        }
        let mut index=0;
        loop{
            if budget==0||Instant::now()>=deadline{return Err(());}budget-=1;
            let mut n=name.len() as u32;
            // SAFETY: name buffer is writable, optional outputs are NULL.
            let status=unsafe{RegEnumKeyExW(key.0,index,name.as_mut_ptr(),&mut n,ptr::null_mut(),
                ptr::null_mut(),ptr::null_mut(),ptr::null_mut())};
            if status==NO_MORE{break;}
            if status!=0||n as usize>=name.len(){return Err(());}
            name[n as usize]=0;
            let Some(child)=blackchpok_registry_open(key.0,&name[..=n as usize])? else{return Err(())};
            if visited+pending.len()>=256{return Err(());}
            pending.push(child);index+=1;
        }
    }
    Ok(paths)
}
#[cfg(test)]
mod tests{
    #[test]
    fn blackchpok_authenticator_matches_python_and_checks_both_commitments(){
        use super::*;
        const SECRET:&str="GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        const COMMIT:&str="1d177e8d0665c8915d2c30b10dff214738e9795f38f82811e6ebe3f57fee0640";
        let key=blackchpok_totp_secret(SECRET).unwrap();
        assert_eq!(key.0.as_slice(),b"12345678901234567890");
        assert_eq!(blackchpok_totp_secret(&SECRET.to_ascii_lowercase()).unwrap().0.as_slice(),key.0.as_slice());
        assert_eq!(blackchpok_totp_secret("MY======").unwrap().0.as_slice(),b"f");
        for bad in ["","A","MZ=======","MY=A====","MY0====="]{
            assert!(blackchpok_totp_secret(bad).is_err());
        }
        for (seconds,code) in [(59u64,"287082"),(1111111109,"081804"),(1111111111,"050471"),
            (1234567890,"005924"),(2000000000,"279037"),(20000000000,"353130")]{
            let digest=blackchpok_hash::<20>("SHA1",Some(&key.0),&(seconds/30).to_be_bytes()).unwrap();
            assert_eq!(&super::super::blackchpok_totp_digits(&digest),code.as_bytes());
            assert_eq!(blackchpok_verify_authenticator_factor(SECRET,code,seconds,Some(COMMIT),Some(COMMIT)),Ok(true));
        }
        for code in ["287922","403154","229903"]{
            assert_eq!(blackchpok_verify_authenticator_factor(SECRET,code,300,Some(COMMIT),Some(COMMIT)),Ok(true));
        }
        for code in ["254676","436521","403 154","000000"]{
            assert_eq!(blackchpok_verify_authenticator_factor(SECRET,code,300,Some(COMMIT),Some(COMMIT)),Ok(false));
        }
        let wrong="0".repeat(64);
        assert!(blackchpok_verify_authenticator_factor(SECRET,"403154",300,Some(&wrong),Some(COMMIT)).is_err());
        assert!(blackchpok_verify_authenticator_factor(SECRET,"403154",300,Some(COMMIT),Some(&wrong)).is_err());
        assert!(blackchpok_verify_authenticator_factor("MY======","403154",300,Some(COMMIT),Some(COMMIT)).is_err());
    }
    #[test]
    fn blackchpok_windows_v2_aes_matches_python_fixture_and_rejects_tampering(){
        use super::*;
        // Generated independently with Python argon2-cffi and AESGCM, synthetic input.
        let key=super::super::BLACKCHPOK_V2_FIXTURE_KEY;
        let mut envelope=super::super::blackchpok_parse_vault_envelope(super::super::BLACKCHPOK_V2_FIXTURE).unwrap();
        assert_eq!(blackchpok_open_v2_with_derived_key(&key,&envelope).unwrap().0.as_slice(),b"{\"fixture\":true}");
        let mut wrong=key;wrong[0]^=1;
        assert!(blackchpok_open_v2_with_derived_key(&wrong,&envelope).is_err());
        envelope.cipher[0]^=1;
        assert!(blackchpok_open_v2_with_derived_key(&key,&envelope).is_err());
        envelope.cipher[0]^=1;
        let last=envelope.cipher.len()-1;envelope.cipher[last]^=1;
        assert!(blackchpok_open_v2_with_derived_key(&key,&envelope).is_err());
        envelope.cipher[last]^=1;envelope.nonce[0]^=1;
        assert!(blackchpok_open_v2_with_derived_key(&key,&envelope).is_err());
    }
    #[test]
    fn blackchpok_windows_history_aad_matches_independent_python_fixture(){
        // Synthetic Argon2id + AESGCM fixture. No owner data or real receipt.
        let key=[247,236,150,196,247,158,20,192,123,40,229,121,7,1,197,124,151,150,69,127,27,5,101,217,85,196,96,26,132,173,233,201];
        let blob=[66,76,65,67,75,67,72,80,79,75,45,72,73,83,84,79,82,89,45,66,65,67,75,85,80,45,86,49,0,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,0,1,2,3,4,5,6,7,8,9,10,11,7,138,52,210,244,213,211,157,84,247,246,195,8,104,31,178,186,45,10,144,192,7,217,82,255,114,239,142,253,217,243];
        let (salt,nonce,header,cipher)=super::super::blackchpok_history_backup_parts(&blob,
            "dd686c68e62ece172e70d30fc678f1a65fcec0c465d2735f363b39350c5a15c9").unwrap();
        let derive=|_:&[u8;16],out:&mut [u8;32]|{*out=key;Ok(())};
        assert_eq!(blackchpok_open_history_with_derivation(&salt,nonce,header,cipher,&mut derive.clone()).unwrap().blackchpok_bytes(),b"history-fixture");
        let mut wrong=cipher.to_vec();wrong[0]^=1;
        assert!(blackchpok_open_history_with_derivation(&salt,nonce,header,&wrong,&mut derive.clone()).is_err());
        let mut wrong=header.to_vec();wrong[0]^=1;
        assert!(blackchpok_open_history_with_derivation(&salt,nonce,&wrong,cipher,&mut derive.clone()).is_err());
        assert!(blackchpok_open_history_with_derivation(&salt,nonce,header,cipher,&mut |_,out|{*out=[0;32];Ok(())}).is_err());
        assert!(blackchpok_open_aes_gcm(&key,nonce,super::super::BLACKCHPOK_VAULT_V2_AAD,cipher).is_err());
    }
    #[test]
    fn blackchpok_pin_metadata_and_normcase_preserve_native_contract(){
        use super::*;
        let raw=wide("{\"format\":2}");
        let bytes=raw[..raw.len()-1].iter().flat_map(|n|n.to_le_bytes()).collect::<Vec<_>>();
        assert_eq!(blackchpok_parse_metadata_blob(&bytes).unwrap(),b"{\"format\":2}");
        assert!(blackchpok_parse_metadata_blob(&bytes[..bytes.len()-1]).is_err());
        assert!(blackchpok_parse_metadata_blob(&[0,0]).is_err());
        assert!(blackchpok_parse_metadata_blob(&[b'a',1]).is_err());
        assert!(blackchpok_read_pin_metadata("wallet:forbidden").is_err());
        assert_eq!(blackchpok_normcase("C:/Users/ДМИТРО").as_deref(),Some("c:\\users\\дмитро"));
    }
    #[test]
    fn blackchpok_registry_path_only_accepts_absolute_drive(){
        use super::*;
        assert!(blackchpok_drive_path(&wide("G:\\My Drive")).is_some());
        for value in ["relative","G:relative","\\\\server\\share","\\\\?\\G:\\My Drive","C:\\a\0b"]{
            assert!(blackchpok_drive_path(&wide(value)).is_none());
        }
    }
    use super::*;
    #[test]
    fn exact_session_blob_and_independent_hmac_vector(){
        let raw=wide(&"0b".repeat(32));let bytes=raw[..64].iter().flat_map(|n|n.to_le_bytes()).collect::<Vec<_>>();
        let key=parse_blob(&bytes).unwrap();
        assert_eq!(key.0,[11;32]);assert!(parse_blob(&bytes[..127]).is_err());
        let mut bad=bytes.clone();bad[1]=1;assert!(parse_blob(&bad).is_err());
        assert_eq!(super::super::hex(&key.mac(b"Hi There").unwrap()),"198a607eb44bfbc69903a0f1cf2bbdc5ba0aa3f3d9ae3c1c7a3b1696a0b68cf7");
    }
}

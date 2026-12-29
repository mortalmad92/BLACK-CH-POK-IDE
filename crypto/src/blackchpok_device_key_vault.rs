//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-KEY-VAULT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: dedicated operator key in the current user's native credential store.
//! INVARIANT: generate locally; no plaintext file, wallet key, seed output or fallback.
//! BOUNDARY: trusted OS/user session, protected provisioning root and pinned public key;
//! not hardware-backed ML-DSA, malware isolation or wallet recovery.
//! HANDOFF: docs/blackchpok_handoff.md
use std::{io,path::Path};
use aws_lc_rs::{digest::{digest,SHA384},rand::{SecureRandom,SystemRandom},
    signature::{KeyPair,PqdsaKeyPair,ML_DSA_65_SIGNING}};
use crate::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES,BLACKCHPOK_ML_DSA_SIGNATURE_BYTES};
use super::{BlackChpokStorageLease,blackchpok_candidate_count};
use blackchpok_chain_core::blackchpok_checkpoint_store::{blackchpok_store_candidate,blackchpok_read_candidate_bounded,blackchpok_resync_candidate};
const BLACKCHPOK_KEY_MANIFEST:&[u8]=b"BLACKCHPOK:DEVICE:KEY-MANIFEST:v1\0";
const BLACKCHPOK_KEY_MANIFEST_BYTES:usize=BLACKCHPOK_KEY_MANIFEST.len()+BLACKCHPOK_ML_DSA_PUBLIC_BYTES;
fn blackchpok_manifest(public:&BlackChpokPublic)->Vec<u8>{
    let mut bytes=BLACKCHPOK_KEY_MANIFEST.to_vec();bytes.extend_from_slice(public);bytes
}
fn blackchpok_manifest_public(bytes:&[u8])->io::Result<BlackChpokPublic>{
    let public:BlackChpokPublic=bytes.strip_prefix(BLACKCHPOK_KEY_MANIFEST).ok_or_else(blackchpok_invalid)?
        .try_into().map_err(|_|blackchpok_invalid())?;
    if public==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]{return Err(blackchpok_invalid());}
    Ok(public)
}

type BlackChpokPublic=[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES];
type BlackChpokSignature=[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
fn blackchpok_denied()->io::Error{io::ErrorKind::PermissionDenied.into()}
fn blackchpok_invalid()->io::Error{io::ErrorKind::InvalidData.into()}
// Best effort for owned buffers, not a guarantee about compiler temporaries,
// provider internals, swapping or a compromised host.
fn blackchpok_clear(bytes:&mut [u8]){
    for byte in bytes{
        // SAFETY: unique live byte reference; volatile store avoids elision.
        unsafe{std::ptr::write_volatile(byte,0);}
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}
struct BlackChpokDeviceSeed([u8;32]);
impl Drop for BlackChpokDeviceSeed{fn drop(&mut self){blackchpok_clear(&mut self.0);}}
fn blackchpok_key(seed:&BlackChpokDeviceSeed)->io::Result<PqdsaKeyPair>{
    if seed.0==[0;32]{return Err(blackchpok_invalid());}
    PqdsaKeyPair::from_seed(&ML_DSA_65_SIGNING,&seed.0).map_err(|_|blackchpok_denied())
}
fn blackchpok_public(key:&PqdsaKeyPair)->io::Result<BlackChpokPublic>{
    key.public_key().as_ref().try_into().map_err(|_|blackchpok_invalid())
}
fn blackchpok_locator(public:&BlackChpokPublic)->[u8;48]{
    let mut data=b"BLACKCHPOK:DEVICE:LOCAL-KEY:v1\0".to_vec();
    data.extend_from_slice(public);
    digest(&SHA384,&data).as_ref().try_into().expect("SHA-384 width")
}
#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_account(locator:&[u8;48])->std::ffi::CString{
    std::ffi::CString::new(locator.iter().map(|b|format!("{b:02x}")).collect::<String>()).expect("hex")
}
fn blackchpok_sign_seed(seed:&BlackChpokDeviceSeed,expected:&BlackChpokPublic,message:&[u8])->io::Result<BlackChpokSignature>{
    let key=blackchpok_key(seed)?;
    if blackchpok_public(&key)?!=*expected||message.is_empty()||message.len()>8192{return Err(blackchpok_denied());}
    let mut signature=[0;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
    if key.sign(message,&mut signature).map_err(|_|blackchpok_denied())?!=signature.len(){
        return Err(blackchpok_invalid());
    }
    Ok(signature)
}
/// Explicit one-time provisioning only. Return PUBLIC key, never the seed.
/// A failed acknowledgement is uncertain; do not automatically create again.
pub fn blackchpok_create_device_key(root:&Path,consent:bool)->io::Result<BlackChpokPublic>{
    if !consent||!root.is_absolute(){return Err(blackchpok_denied());}
    let lease=BlackChpokStorageLease::blackchpok_claim(root)?;
    if blackchpok_candidate_count(&lease.root,2).map_err(|_|blackchpok_invalid())?!=0{return Err(blackchpok_denied());}
    let mut seed=BlackChpokDeviceSeed([0;32]);
    SystemRandom::new().fill(&mut seed.0).map_err(|_|blackchpok_denied())?;
    let public=blackchpok_public(&blackchpok_key(&seed)?)?;
    let locator=blackchpok_locator(&public);
    // Retain the public locator before invoking the OS. If publication or
    // the OS call is interrupted, never silently generate another key.
    let manifest=blackchpok_manifest(&public);
    blackchpok_store_candidate(&lease.root,1,&manifest).map_err(|_|blackchpok_denied())?;
    blackchpok_resync_candidate(&lease.root,1,&manifest).map_err(|_|blackchpok_denied())?;
    blackchpok_platform::blackchpok_store(&lease.root,&locator,&seed)?;
    let check=blackchpok_platform::blackchpok_load(&lease.root,&locator,2)?;
    if blackchpok_public(&blackchpok_key(&check)?)?!=public{return Err(blackchpok_denied());}
    Ok(public)
}
/// Recover the public locator after a lost provisioning acknowledgement.
/// This only returns an existing OS credential's public key; no replacement
/// or secret export. The host must pin it independently before service use.
pub fn blackchpok_recover_device_key(root:&Path,consent:bool)->io::Result<BlackChpokPublic>{
    if !consent||!root.is_absolute(){return Err(blackchpok_denied());}
    std::fs::symlink_metadata(root.join(super::BLACKCHPOK_LEASE_NAME))?;
    let lease=BlackChpokStorageLease::blackchpok_claim(root)?;
    let expected_count=if cfg!(windows){2}else{1};
    if blackchpok_candidate_count(&lease.root,2).map_err(|_|blackchpok_invalid())?!=expected_count{
        return Err(blackchpok_denied());
    }
    let bytes=blackchpok_read_candidate_bounded(&lease.root,1,BLACKCHPOK_KEY_MANIFEST_BYTES).map_err(|_|blackchpok_denied())?;
    let public=blackchpok_manifest_public(&bytes)?;
    let seed=blackchpok_platform::blackchpok_load(&lease.root,&blackchpok_locator(&public),2)?;
    if blackchpok_public(&blackchpok_key(&seed)?)?!=public{return Err(blackchpok_denied());}
    Ok(public)
}
// Only the Device Service calls this with its internally prepared challenge.
// There is no public generic signing command.
pub(super) fn blackchpok_sign_device(root:&Path,expected:&BlackChpokPublic,message:&[u8])->io::Result<BlackChpokSignature>{
    if !root.is_absolute()||*expected==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]
        ||message.is_empty()||message.len()>8192{return Err(blackchpok_denied());}
    // No implicit provisioning during signing. Keep the same lease
    // as create/recover across inventory validation and OS access.
    let root=super::blackchpok_require_existing_root(root)?;
    let lease=BlackChpokStorageLease::blackchpok_claim(&root)?;
    let revision=blackchpok_signing_revision(&lease,expected)?;
    let seed=blackchpok_platform::blackchpok_load(&lease.root,&blackchpok_locator(expected),revision)?;
    blackchpok_sign_seed(&seed,expected,message)
}
fn blackchpok_signing_revision(lease:&BlackChpokStorageLease,expected:&BlackChpokPublic)->io::Result<u64>{
    let root=&lease.root;
    let count=blackchpok_candidate_count(root,2).map_err(|_|blackchpok_invalid())?;
    // Old explicit provisioning used no manifest on Unix and one DPAPI
    // candidate on Windows. Preserve pinned-key access, never rewrite it.
    let manifest_path=root.join("blackchpok_review_0000000000000001.bin");
    let revision=match std::fs::symlink_metadata(&manifest_path){
        Ok(_)=>{
            let bytes=blackchpok_read_candidate_bounded(&root,1,4096).map_err(|_|blackchpok_denied())?;
            if bytes.starts_with(BLACKCHPOK_KEY_MANIFEST){
                if blackchpok_manifest_public(&bytes)?!=*expected{return Err(blackchpok_denied());}
                2
            }else if cfg!(windows){1}else{return Err(blackchpok_invalid());}
        }
        Err(e) if e.kind()==io::ErrorKind::NotFound&&!cfg!(windows)=>1,
        Err(e)=>return Err(e),
    };
    let expected_count=if cfg!(windows){revision}else{revision-1};
    if count!=expected_count{return Err(blackchpok_denied());}
    Ok(revision)
}

#[cfg(windows)]
mod blackchpok_platform{
    use super::*;
    use std::{ffi::c_void,ptr};

    #[repr(C)]
    struct BlackChpokBlob{len:u32,data:*mut u8}
    impl BlackChpokBlob{
        fn blackchpok_input(bytes:&mut [u8])->Self{Self{len:bytes.len()as u32,data:bytes.as_mut_ptr()}}
    }
    struct BlackChpokOutput(BlackChpokBlob);
    impl BlackChpokOutput{
        fn blackchpok_new()->Self{Self(BlackChpokBlob{len:0,data:ptr::null_mut()})}
        fn blackchpok_bytes(&self)->io::Result<&[u8]>{
            if self.0.data.is_null()||self.0.len==0||self.0.len>4096{return Err(blackchpok_invalid());}
            // SAFETY: DPAPI allocated initialized output; bounded live buffer.
            Ok(unsafe{std::slice::from_raw_parts(self.0.data,self.0.len as usize)})
        }
    }
    impl Drop for BlackChpokOutput{
        fn drop(&mut self){
            if !self.0.data.is_null(){
                // SAFETY: DPAPI owns the allocation contract; release exactly once.
                unsafe{
                    if self.0.len<=4096{blackchpok_clear(std::slice::from_raw_parts_mut(self.0.data,self.0.len as usize));}
                    LocalFree(self.0.data.cast());
                }
            }
        }
    }
    #[link(name="crypt32")]
    extern "system"{
        fn CryptProtectData(input:*const BlackChpokBlob,description:*const u16,entropy:*const BlackChpokBlob,
            reserved:*mut c_void,prompt:*mut c_void,flags:u32,output:*mut BlackChpokBlob)->i32;
        fn CryptUnprotectData(input:*const BlackChpokBlob,description:*mut *mut u16,entropy:*const BlackChpokBlob,
            reserved:*mut c_void,prompt:*mut c_void,flags:u32,output:*mut BlackChpokBlob)->i32;
    }
    #[link(name="kernel32")]
    extern "system"{fn LocalFree(memory:*mut c_void)->*mut c_void;}
    pub(super) fn blackchpok_store(root:&Path,locator:&[u8;48],seed:&BlackChpokDeviceSeed)->io::Result<()>{
        let mut raw=BlackChpokDeviceSeed(seed.0);let mut entropy=*locator;
        let input=BlackChpokBlob::blackchpok_input(&mut raw.0);
        let entropy=BlackChpokBlob::blackchpok_input(&mut entropy);
        let mut output=BlackChpokOutput::blackchpok_new();
        // SAFETY: valid live input/output structures; current-user scope,
        // UI forbidden, never CRYPTPROTECT_LOCAL_MACHINE.
        if unsafe{CryptProtectData(&input,ptr::null(),&entropy,ptr::null_mut(),ptr::null_mut(),1,&mut output.0)}==0{
            return Err(blackchpok_denied());
        }
        let bytes=output.blackchpok_bytes()?;
        blackchpok_store_candidate(root,2,bytes).map_err(|_|blackchpok_denied())?;
        blackchpok_resync_candidate(root,2,bytes).map_err(|_|blackchpok_denied())?;
        Ok(())
    }
    pub(super) fn blackchpok_load(root:&Path,locator:&[u8;48],revision:u64)->io::Result<BlackChpokDeviceSeed>{
        let mut bytes=blackchpok_read_candidate_bounded(root,revision,4096).map_err(|_|blackchpok_denied())?;
        let input=BlackChpokBlob::blackchpok_input(&mut bytes);let mut entropy=*locator;
        let entropy=BlackChpokBlob::blackchpok_input(&mut entropy);
        let mut output=BlackChpokOutput::blackchpok_new();
        // SAFETY: exact bounded encrypted blob, same entropy and user scope.
        if unsafe{CryptUnprotectData(&input,ptr::null_mut(),&entropy,ptr::null_mut(),ptr::null_mut(),1,&mut output.0)}==0{
            return Err(blackchpok_denied());
        }
        let mut seed=BlackChpokDeviceSeed([0;32]);
        let raw=output.blackchpok_bytes()?;
        if raw.len()!=32{return Err(blackchpok_invalid());}
        seed.0.copy_from_slice(raw);Ok(seed)
    }
}

#[cfg(target_os="macos")]
mod blackchpok_platform{
    use super::*;
    use std::{ffi::c_void,ptr};
    const BLACKCHPOK_SERVICE:&[u8]=b"BlackChpok.Device.Operator.v1";
    #[link(name="Security",kind="framework")]
    extern "C"{
        fn SecKeychainAddGenericPassword(keychain:*const c_void,service_len:u32,service:*const u8,
            account_len:u32,account:*const u8,password_len:u32,password:*const c_void,item:*mut *mut c_void)->i32;
        fn SecKeychainFindGenericPassword(keychain:*const c_void,service_len:u32,service:*const u8,
            account_len:u32,account:*const u8,password_len:*mut u32,password:*mut *mut c_void,item:*mut *mut c_void)->i32;
        fn SecKeychainItemFreeContent(attributes:*mut c_void,data:*mut c_void)->i32;
    }
    pub(super) fn blackchpok_store(_root:&Path,locator:&[u8;48],seed:&BlackChpokDeviceSeed)->io::Result<()>{
        let account=blackchpok_account(locator);
        // SAFETY: exact byte lengths; default user keychain, add only,
        // duplicate item is refused, no item reference requested.
        let code=unsafe{SecKeychainAddGenericPassword(ptr::null(),BLACKCHPOK_SERVICE.len()as u32,BLACKCHPOK_SERVICE.as_ptr(),
            96,account.as_ptr().cast(),32,seed.0.as_ptr().cast(),ptr::null_mut())};
        if code!=0{return Err(blackchpok_denied());}Ok(())
    }
    pub(super) fn blackchpok_load(_root:&Path,locator:&[u8;48],_revision:u64)->io::Result<BlackChpokDeviceSeed>{
        let account=blackchpok_account(locator);let mut len=0u32;let mut data=ptr::null_mut();
        // SAFETY: exact account/service and initialized outputs; OS controls
        // user access prompts. Caller runs in supervised non-GUI process.
        let code=unsafe{SecKeychainFindGenericPassword(ptr::null(),BLACKCHPOK_SERVICE.len()as u32,BLACKCHPOK_SERVICE.as_ptr(),
            96,account.as_ptr().cast(),&mut len,&mut data,ptr::null_mut())};
        if code!=0||data.is_null(){return Err(blackchpok_denied());}
        let mut seed=BlackChpokDeviceSeed([0;32]);
        // SAFETY: Keychain allocated buffer of returned length; free once.
        unsafe{
            if len==32{
                let bytes=std::slice::from_raw_parts_mut(data.cast::<u8>(),32);
                seed.0.copy_from_slice(bytes);blackchpok_clear(bytes);
            }
            SecKeychainItemFreeContent(ptr::null_mut(),data);
        }
        if len!=32{return Err(blackchpok_invalid());}Ok(seed)
    }
}

#[cfg(target_os="linux")]
mod blackchpok_platform{
    use super::*;
    use std::{ffi::{c_char,c_void,CStr},ptr};
    // Use installed system libsecret without a Cargo dependency or
    // shell/secret-tool subprocess. Missing library/service fails closed.
    // Absolute distro paths only; package and OS loader integrity trusted.
    #[link(name="dl")]
    extern "C"{
        fn dlopen(filename:*const c_char,flags:i32)->*mut c_void;
        fn dlsym(handle:*mut c_void,name:*const c_char)->*mut c_void;
    }
    type BlackChpokSchemaNew=unsafe extern "C" fn(*const c_char,i32,...)->*mut c_void;
    type BlackChpokSchemaFree=unsafe extern "C" fn(*mut c_void);
    type BlackChpokLookup=unsafe extern "C" fn(*const c_void,*mut c_void,*mut *mut c_void,...)->*mut c_char;
    type BlackChpokStore=unsafe extern "C" fn(*const c_void,*const c_char,*const c_char,*const c_char,
        *mut c_void,*mut *mut c_void,...)->i32;
    type BlackChpokPasswordFree=unsafe extern "C" fn(*mut c_char);
    type BlackChpokErrorFree=unsafe extern "C" fn(*mut c_void);
    struct BlackChpokSecretService{
        schema:*mut c_void,schema_free:BlackChpokSchemaFree,lookup:BlackChpokLookup,
        store:BlackChpokStore,password_free:BlackChpokPasswordFree,error_free:BlackChpokErrorFree,
    }
    impl BlackChpokSecretService{
        fn blackchpok_open()->io::Result<Self>{
            let mut handle=ptr::null_mut();
            for path in [c"/usr/lib/x86_64-linux-gnu/libsecret-1.so.0",c"/usr/lib/aarch64-linux-gnu/libsecret-1.so.0",
                c"/usr/lib64/libsecret-1.so.0",c"/usr/lib/libsecret-1.so.0"]{
                // SAFETY: NUL-terminated absolute library path, RTLD_NOW.
                handle=unsafe{dlopen(path.as_ptr(),2)};
                if !handle.is_null(){break;}
            }
            if handle.is_null(){return Err(io::ErrorKind::Unsupported.into());}
            // Keep the system library loaded for this one-shot role process.
            // GLib can register process-lifetime types and callbacks.
            macro_rules! blackchpok_symbol{($name:expr,$ty:ty)=>{{
                let p=unsafe{dlsym(handle,$name.as_ptr())};
                if p.is_null(){return Err(io::ErrorKind::Unsupported.into());}
                // SAFETY: exact documented function signature and live library.
                unsafe{std::mem::transmute::<*mut c_void,$ty>(p)}
            }}}
            let new=blackchpok_symbol!(c"secret_schema_new",BlackChpokSchemaNew);
            let schema_free=blackchpok_symbol!(c"secret_schema_unref",BlackChpokSchemaFree);
            let lookup=blackchpok_symbol!(c"secret_password_lookup_sync",BlackChpokLookup);
            let store=blackchpok_symbol!(c"secret_password_store_sync",BlackChpokStore);
            let password_free=blackchpok_symbol!(c"secret_password_free",BlackChpokPasswordFree);
            let error_free=blackchpok_symbol!(c"g_error_free",BlackChpokErrorFree);
            // SAFETY: schema flag 0; string attribute type 0; NULL terminator.
            let schema=unsafe{new(c"org.blackchpok.DeviceOperator".as_ptr(),0,
                c"account".as_ptr(),0i32,ptr::null::<c_char>())};
            if schema.is_null(){return Err(blackchpok_denied());}
            Ok(Self{schema,schema_free,lookup,store,password_free,error_free})
        }
        fn blackchpok_find(&self,account:&CStr)->io::Result<Option<BlackChpokDeviceSeed>>{
            let mut error=ptr::null_mut();
            // SAFETY: live schema, exact attribute pair, initialized error,
            // no cancellable; caller supervises the one-shot process.
            let password=unsafe{(self.lookup)(self.schema,ptr::null_mut(),&mut error,
                c"account".as_ptr(),account.as_ptr(),ptr::null::<c_char>())};
            if !error.is_null(){
                unsafe{(self.error_free)(error);if !password.is_null(){(self.password_free)(password);}}
                return Err(blackchpok_denied());
            }
            if password.is_null(){return Ok(None);}
            let result=(||{
                // SAFETY: libsecret guarantees a NUL-terminated password.
                let bytes=unsafe{CStr::from_ptr(password)}.to_bytes();
                if bytes.len()!=64{return Err(blackchpok_invalid());}
                let mut seed=BlackChpokDeviceSeed([0;32]);
                let nibble=|b:u8|match b{b'0'..=b'9'=>Ok(b-b'0'),b'a'..=b'f'=>Ok(b-b'a'+10),_=>Err(blackchpok_invalid())};
                for (out,pair) in seed.0.iter_mut().zip(bytes.chunks_exact(2)){*out=(nibble(pair[0])?<<4)|nibble(pair[1])?;}
                Ok(Some(seed))
            })();
            // SAFETY: provider-owned password; documented clear-and-free.
            unsafe{(self.password_free)(password);}
            result
        }
    }
    impl Drop for BlackChpokSecretService{fn drop(&mut self){unsafe{(self.schema_free)(self.schema);}}}
    pub(super) fn blackchpok_store(_root:&Path,locator:&[u8;48],seed:&BlackChpokDeviceSeed)->io::Result<()>{
        let service=BlackChpokSecretService::blackchpok_open()?;let account=blackchpok_account(locator);
        // Fresh random public-key locator. No update of any found item.
        // Secret Service has no atomic create-only API here; competing
        // same-user writers are outside the trusted provisioning boundary.
        if service.blackchpok_find(&account)?.is_some(){return Err(blackchpok_denied());}
        let mut password=[0u8;65];let hex=b"0123456789abcdef";
        for (out,b) in password[..64].chunks_exact_mut(2).zip(seed.0.iter()){
            out[0]=hex[(b>>4)as usize];out[1]=hex[(b&15)as usize];
        }
        let mut error=ptr::null_mut();
        // SAFETY: default persistent collection, exact NUL-terminated values,
        // live schema, initialized error, no shell or command-line secret.
        let ok=unsafe{(service.store)(service.schema,c"default".as_ptr(),c"BlackChpok Device Operator".as_ptr(),
            password.as_ptr().cast(),ptr::null_mut(),&mut error,c"account".as_ptr(),account.as_ptr(),ptr::null::<c_char>())};
        blackchpok_clear(&mut password);
        if !error.is_null(){unsafe{(service.error_free)(error);}return Err(blackchpok_denied());}
        if ok==0{return Err(blackchpok_denied());}Ok(())
    }
    pub(super) fn blackchpok_load(_root:&Path,locator:&[u8;48],_revision:u64)->io::Result<BlackChpokDeviceSeed>{
        BlackChpokSecretService::blackchpok_open()?.blackchpok_find(&blackchpok_account(locator))?.ok_or_else(blackchpok_denied)
    }
}
#[cfg(not(any(windows,target_os="linux",target_os="macos")))]
mod blackchpok_platform{
    use super::*;
    pub(super) fn blackchpok_store(_: &Path,_:&[u8;48],_:&BlackChpokDeviceSeed)->io::Result<()>{Err(io::ErrorKind::Unsupported.into())}
    pub(super) fn blackchpok_load(_: &Path,_:&[u8;48],_:u64)->io::Result<BlackChpokDeviceSeed>{Err(io::ErrorKind::Unsupported.into())}
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_signing_requires_complete_leased_inventory(){
        let root=crate::blackchpok_storage_lease::blackchpok_tests::BlackChpokTestRoot::blackchpok_new();
        let public=blackchpok_public(&blackchpok_key(&BlackChpokDeviceSeed([1;32])).unwrap()).unwrap();
        assert!(blackchpok_sign_device(&root.0,&public,b"fixture").is_err());
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(),0);
        let lease=BlackChpokStorageLease::blackchpok_claim(&root.0).unwrap();
        assert!(blackchpok_sign_device(&root.0,&public,b"fixture").is_err());
        blackchpok_store_candidate(&lease.root,1,&blackchpok_manifest(&public)).unwrap();
        if cfg!(windows){
            assert!(blackchpok_signing_revision(&lease,&public).is_err());
            blackchpok_store_candidate(&lease.root,2,b"synthetic encrypted placeholder").unwrap();
        }
        assert_eq!(blackchpok_signing_revision(&lease,&public).unwrap(),2);
        let other=blackchpok_public(&blackchpok_key(&BlackChpokDeviceSeed([2;32])).unwrap()).unwrap();
        assert!(blackchpok_signing_revision(&lease,&other).is_err());
        std::fs::write(lease.root.join("unexpected"),b"fixture").unwrap();
        assert!(blackchpok_signing_revision(&lease,&public).is_err());
    }
    #[test]
    fn blackchpok_operator_seed_must_match_exact_pinned_key(){
        // Synthetic fixed seeds, never a real credential-store operation.
        let seed=BlackChpokDeviceSeed([1;32]);let other=BlackChpokDeviceSeed([2;32]);
        let public=blackchpok_public(&blackchpok_key(&seed).unwrap()).unwrap();
        let msg=b"BLACKCHPOK:DEVICE:SERVICE:synthetic";
        let sig=blackchpok_sign_seed(&seed,&public,msg).unwrap();
        assert!(crate::blackchpok_verify_mldsa65(&public,msg,&sig).is_ok());
        assert!(blackchpok_sign_seed(&other,&public,msg).is_err());
        assert!(crate::blackchpok_verify_mldsa65(&public,b"wrong",&sig).is_err());
        assert!(blackchpok_sign_seed(&seed,&public,&[0;8193]).is_err());
        assert!(blackchpok_create_device_key(Path::new("unused"),false).is_err());
        assert!(blackchpok_recover_device_key(Path::new("unused"),false).is_err());
        let mut manifest=blackchpok_manifest(&public);
        assert_eq!(blackchpok_manifest_public(&manifest).unwrap(),public);
        manifest.pop();assert!(blackchpok_manifest_public(&manifest).is_err());
    }
}

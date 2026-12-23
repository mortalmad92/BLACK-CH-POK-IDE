//! Narrow Windows OS adapter for the existing read-only control session.
//! No wallet/OWNER key access, keyring writes, or homemade cryptography.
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
fn read(target:&str,account:&str)->Result<Option<SessionKey>,Error>{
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
    for(i,expected)in account.iter().enumerate(){if unsafe{*cred.username.add(i)}!=*expected{return Ok(None);}}
    if !matches!(cred.blob_size,128|130)||cred.blob.is_null(){return Err(Error::ControlUnavailable);}
    let bytes=unsafe{std::slice::from_raw_parts(cred.blob,cred.blob_size as usize)};
    parse_blob(bytes).map(Some)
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
impl SessionKey{
    pub(super) fn mac(&self,input:&[u8])->Result<[u8;32],Error>{
        let name=wide("SHA256");let mut handle=ptr::null_mut();
        // SAFETY: documented CNG HMAC flag, valid pointers.
        let status=unsafe{BCryptOpenAlgorithmProvider(&mut handle,name.as_ptr(),ptr::null(),8)};
        if status<0||handle.is_null(){return Err(Error::ControlUnavailable);}
        let algorithm=Algorithm(handle);let mut out=[0;32];let size=u32::try_from(input.len()).map_err(|_|Error::ControlUnavailable)?;
        // SAFETY: live provider; buffers valid for exact supplied lengths.
        let status=unsafe{BCryptHash(algorithm.0,self.0.as_ptr(),32,input.as_ptr(),size,out.as_mut_ptr(),32)};
        if status<0{Err(Error::ControlUnavailable)}else{Ok(out)}
    }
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

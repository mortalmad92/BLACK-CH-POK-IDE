//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-OS-SHA256; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Streaming SHA-256 through OS-provided implementations; no own cryptography.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: OS CNG / fixed system SHA-256 utilities.
#![deny(unsafe_op_in_unsafe_fn)]
use std::{fs::File,io::{self,Seek,SeekFrom},sync::atomic::{AtomicBool,Ordering}};
pub(crate) fn blackchpok_parse_sha256(s:&str)->Option<[u8;32]>{
    if s.len()!=64||!s.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f')){return None;}
    let mut out=[0u8;32];
    for (i,v) in out.iter_mut().enumerate(){*v=u8::from_str_radix(&s[i*2..i*2+2],16).ok()?;}
    Some(out)
}
pub(crate) fn blackchpok_hex_sha256(digest:[u8;32])->String{
    use std::fmt::Write;
    let mut out=String::with_capacity(64);
    for b in digest{let _=write!(&mut out,"{b:02x}");}
    out
}
pub(crate) fn blackchpok_sha256(file:&mut File)->io::Result<[u8;32]>{
    file.seek(SeekFrom::Start(0))?;
    let result=blackchpok_platform_sha256(file,None);
    file.seek(SeekFrom::Start(0))?;
    result
}
pub(crate) fn blackchpok_hash_stop(stop:&AtomicBool)->io::Result<()>{
    if stop.load(Ordering::Acquire){Err(io::ErrorKind::Interrupted.into())}else{Ok(())}
}
pub(crate) fn blackchpok_sha256_cancellable(file:&mut File,stop:&AtomicBool)->io::Result<[u8;32]>{
    blackchpok_hash_stop(stop)?;
    file.seek(SeekFrom::Start(0))?;
    let result=blackchpok_platform_sha256(file,Some(stop));
    file.seek(SeekFrom::Start(0))?;
    blackchpok_hash_stop(stop)?;
    result
}
#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_platform_sha256(file:&mut File,stop:Option<&AtomicBool>)->io::Result<[u8;32]>{
    use std::process::Stdio;
    let Some(stop)=stop else{return blackchpok_hash_output(blackchpok_hash_command().stdin(Stdio::from(file.try_clone()?)).output()?);};
    // The fixed system utility produces only one digest line. No shell,
    // path arguments or untrusted executable; always reap on cancellation.
    let mut child=blackchpok_hash_command().stdin(Stdio::from(file.try_clone()?)).spawn()?;
    loop{
        if blackchpok_hash_stop(stop).is_err(){
            let _=child.kill();child.wait()?;
            return Err(io::ErrorKind::Interrupted.into());
        }
        match child.try_wait(){
            Ok(Some(_))=>return blackchpok_hash_output(child.wait_with_output()?),
            Ok(None)=>std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(error)=>{let _=child.kill();child.wait()?;return Err(error);}
        }
    }
}
#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_hash_command()->std::process::Command{blackchpok_digest_command(false)}
#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_digest_command(sha384:bool)->std::process::Command{
    use std::process::{Command,Stdio};
    #[cfg(target_os="linux")]
    let mut command=Command::new(if sha384{"/usr/bin/sha384sum"}else{"/usr/bin/sha256sum"});
    #[cfg(target_os="macos")]
    let mut command={let mut c=Command::new("/usr/bin/shasum");c.args(["-a",if sha384{"384"}else{"256"}]);c};
    // Fixed OS utility, no shell, no user/model argument, no inherited
    // environment or output path. The caller retains the original handle.
    command.env_clear().stderr(Stdio::null()).stdout(Stdio::piped());
    command
}
#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_hash_output(result:std::process::Output)->io::Result<[u8;32]>{
    if !result.status.success()||result.stdout.len()!=68||&result.stdout[64..]!=b"  -\n"{
        return Err(io::ErrorKind::InvalidData.into());
    }
    blackchpok_parse_sha256(std::str::from_utf8(&result.stdout[..64]).map_err(|_|io::ErrorKind::InvalidData)?)
        .ok_or(io::ErrorKind::InvalidData.into())
}
#[cfg(windows)]
#[allow(unsafe_code)]
fn blackchpok_platform_sha256(file:&mut File,stop:Option<&AtomicBool>)->io::Result<[u8;32]>{blackchpok_cng_sha256(file,stop.unwrap_or(&AtomicBool::new(false)))}
#[cfg(windows)]
#[allow(unsafe_code)]
fn blackchpok_cng_sha256(file:&mut impl std::io::Read,stop:&AtomicBool)->io::Result<[u8;32]>{
    blackchpok_cng_digest::<32>(file,stop)
}
#[cfg(windows)]
#[allow(unsafe_code)]
fn blackchpok_cng_digest<const N:usize>(file:&mut impl std::io::Read,stop:&AtomicBool)->io::Result<[u8;N]>{
    let algorithm=match N{32=>"SHA256",48=>"SHA384",_=>return Err(io::ErrorKind::InvalidInput.into())};
    blackchpok_hash_stop(stop)?;
    use std::{ffi::c_void,ptr};
    type BlackChpokHandle=*mut c_void;
    #[link(name="bcrypt")]
    extern "system"{
        fn BCryptOpenAlgorithmProvider(out:*mut BlackChpokHandle,alg:*const u16,impl_name:*const u16,flags:u32)->i32;
        fn BCryptGetProperty(object:BlackChpokHandle,property:*const u16,out:*mut u8,size:u32,written:*mut u32,flags:u32)->i32;
        fn BCryptCreateHash(alg:BlackChpokHandle,out:*mut BlackChpokHandle,object:*mut u8,object_len:u32,secret:*const u8,secret_len:u32,flags:u32)->i32;
        fn BCryptHashData(hash:BlackChpokHandle,data:*const u8,len:u32,flags:u32)->i32;
        fn BCryptFinishHash(hash:BlackChpokHandle,out:*mut u8,len:u32,flags:u32)->i32;
        fn BCryptDestroyHash(hash:BlackChpokHandle)->i32;
        fn BCryptCloseAlgorithmProvider(alg:BlackChpokHandle,flags:u32)->i32;
    }
    struct BlackChpokAlgorithm(BlackChpokHandle);
    impl Drop for BlackChpokAlgorithm{fn drop(&mut self){unsafe{BCryptCloseAlgorithmProvider(self.0,0);}}}
    struct BlackChpokHash(BlackChpokHandle);
    impl Drop for BlackChpokHash{fn drop(&mut self){unsafe{BCryptDestroyHash(self.0);}}}
    fn blackchpok_status(s:i32)->io::Result<()>{if s<0{Err(io::Error::other("CNG digest unavailable"))}else{Ok(())}}
    let name:Vec<u16>=algorithm.encode_utf16().chain(Some(0)).collect();
    let property:Vec<u16>="ObjectLength".encode_utf16().chain(Some(0)).collect();
    let mut alg=ptr::null_mut();
    // SAFETY: synchronous CNG functions, live NUL-terminated strings, initialized output handles.
    blackchpok_status(unsafe{BCryptOpenAlgorithmProvider(&mut alg,name.as_ptr(),ptr::null(),0)})?;
    if alg.is_null(){return Err(io::ErrorKind::InvalidData.into());}
    let alg=BlackChpokAlgorithm(alg);
    let mut len=0u32;let mut written=0;
    blackchpok_status(unsafe{BCryptGetProperty(alg.0,property.as_ptr(),(&mut len as *mut u32).cast(),4,&mut written,0)})?;
    if written!=4||!(1..=1048576).contains(&len){return Err(io::ErrorKind::InvalidData.into());}
    let mut object=vec![0u8;len as usize];let mut hash=ptr::null_mut();
    blackchpok_status(unsafe{BCryptCreateHash(alg.0,&mut hash,object.as_mut_ptr(),len,ptr::null(),0,0)})?;
    if hash.is_null(){return Err(io::ErrorKind::InvalidData.into());}
    // Object storage stays alive until the hash handle is destroyed.
    let hash=BlackChpokHash(hash);
    let mut buf=vec![0u8;1024*1024];
    loop{
        blackchpok_hash_stop(stop)?;
        let n=file.read(&mut buf)?;
        blackchpok_hash_stop(stop)?;
        if n==0{break;}
        blackchpok_status(unsafe{BCryptHashData(hash.0,buf.as_ptr(),n as u32,0)})?;
    }
    let mut out=[0u8;N];
    blackchpok_status(unsafe{BCryptFinishHash(hash.0,out.as_mut_ptr(),N as u32,0)})?;
    Ok(out)
}
#[cfg(not(any(windows,target_os="linux",target_os="macos")))]
fn blackchpok_platform_sha256(_: &mut File,_:Option<&AtomicBool>)->io::Result<[u8;32]>{Err(io::ErrorKind::Unsupported.into())}

pub(crate) fn blackchpok_sha256_bytes(bytes:&[u8])->io::Result<[u8;32]>{
    #[cfg(windows)]
    {blackchpok_cng_sha256(&mut &bytes[..],&AtomicBool::new(false))}
    #[cfg(any(target_os="linux",target_os="macos"))]
    {
        use std::{io::Write,process::Stdio};
        let mut child=blackchpok_hash_command().stdin(Stdio::piped()).spawn()?;
        let written=match child.stdin.take(){Some(mut input)=>input.write_all(bytes),None=>Err(io::ErrorKind::BrokenPipe.into())};
        // Close stdin before waiting. Always reap the fixed trusted utility,
        // including on an early broken pipe; never put source data in argv.
        let output=child.wait_with_output()?;
        written?;
        blackchpok_hash_output(output)
    }
    #[cfg(not(any(windows,target_os="linux",target_os="macos")))]
    {let _=bytes;Err(io::ErrorKind::Unsupported.into())}
}
// Public snapshot bytes only, using the same OS digest provider. No
// private algorithm, dynamic executable, shell or new library dependency.
pub(crate) fn blackchpok_sha384_bytes(bytes:&[u8])->io::Result<[u8;48]>{
    if bytes.len()>1024{return Err(io::ErrorKind::InvalidInput.into());}
    #[cfg(windows)]
    {blackchpok_cng_digest::<48>(&mut &bytes[..],&AtomicBool::new(false))}
    #[cfg(any(target_os="linux",target_os="macos"))]
    {
        use std::{io::Write,process::Stdio};
        let mut child=blackchpok_digest_command(true).stdin(Stdio::piped()).spawn()?;
        let written=match child.stdin.take(){Some(mut input)=>input.write_all(bytes),None=>Err(io::ErrorKind::BrokenPipe.into())};
        let output=child.wait_with_output()?;written?;
        if !output.status.success()||output.stdout.len()!=100||&output.stdout[96..]!=b"  -\n"{
            return Err(io::ErrorKind::InvalidData.into());
        }
        blackchpok_parse_sha384(std::str::from_utf8(&output.stdout[..96]).map_err(|_|io::ErrorKind::InvalidData)?)
            .ok_or(io::ErrorKind::InvalidData.into())
    }
    #[cfg(not(any(windows,target_os="linux",target_os="macos")))]
    {let _=bytes;Err(io::ErrorKind::Unsupported.into())}
}
pub(crate) fn blackchpok_parse_sha384(s:&str)->Option<[u8;48]>{
    if s.len()!=96||!s.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f')){return None;}
    let mut out=[0u8;48];
    for (i,v) in out.iter_mut().enumerate(){*v=u8::from_str_radix(&s[i*2..i*2+2],16).ok()?;}
    Some(out)
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_cancellable_file_hash_preserves_digest_and_rewinds(){
        let path=std::env::temp_dir().join(format!("blackchpok_hash_{}_{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::write(&path,b"abc").unwrap();
        let mut file=File::open(&path).unwrap();
        let stop=AtomicBool::new(true);
        assert_eq!(blackchpok_sha256_cancellable(&mut file,&stop).unwrap_err().kind(),io::ErrorKind::Interrupted);
        stop.store(false,Ordering::Release);
        assert_eq!(blackchpok_hex_sha256(blackchpok_sha256_cancellable(&mut file,&stop).unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(file.stream_position().unwrap(),0);
        drop(file);std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn blackchpok_public_sha384_vectors(){
        for (bytes,expected) in [
            (b"".as_slice(),"38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b"),
            (b"abc".as_slice(),"cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7")]{
            assert_eq!(blackchpok_sha384_bytes(bytes).unwrap(),blackchpok_parse_sha384(expected).unwrap());
        }
        assert!(blackchpok_sha384_bytes(&[0;1025]).is_err());
    }
    #[test]
    fn blackchpok_historical_sha256_vectors(){
        for (bytes,digest) in [
            (b"".as_slice(),"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (b"abc".as_slice(),"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            (&[b'a';1000][..],"41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3")]{
            assert_eq!(blackchpok_hex_sha256(blackchpok_sha256_bytes(bytes).unwrap()),digest);
        }
    }
}

//! Offline candidate only: no restore, enrollment or publication command.
#![forbid(unsafe_code)]
use std::path::{Path,PathBuf};

fn blackchpok_parse_args(args:&[std::ffi::OsString])->Option<PathBuf>{
    let [mode,path]=args else{return None};
    if mode!="--inspect-backup"{return None;}
    let p=PathBuf::from(path);
    let name=p.file_name()?.to_str()?.strip_suffix(".chpok-history.enc")?;
    if !p.is_absolute()||name.len()!=64||!name.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f')){
        return None;
    }
    Some(p)
}

// The host uses a local hidden PowerShell prompt and an ephemeral stdin
// pipe. Never accept a password in argv, environment, or terminal echo.
#[cfg(any(windows,test))]
fn blackchpok_phrase(bytes:&[u8])->Option<&str>{
    let line=bytes.strip_suffix(b"\n")?;
    let line=line.strip_suffix(b"\r").unwrap_or(line);
    let s=std::str::from_utf8(line).ok()?;
    if s.chars().any(|c|matches!(c,'\r'|'\n'|'\0'))||!(16..=1024).contains(&s.chars().count()){return None;}
    Some(s)
}
#[cfg(windows)]
fn blackchpok_execute(path:&Path)->u8{
    use std::io::{Read,IsTerminal};
    use zeroize::Zeroize;
    struct BlackchpokPhraseBuffer(Vec<u8>);
    impl Drop for BlackchpokPhraseBuffer{fn drop(&mut self){self.0.as_mut_slice().zeroize();}}
    let stdin=std::io::stdin();
    if stdin.is_terminal(){return blackchpok_status("HIDDEN_LOCAL_INPUT_REQUIRED");}
    let mut secret=BlackchpokPhraseBuffer(Vec::with_capacity(4099));
    if stdin.lock().take(4099).read_to_end(&mut secret.0).is_err()||secret.0.len()>4098{
        return blackchpok_status("INVALID_LOCAL_INPUT");
    }
    let Some(phrase)=blackchpok_phrase(&secret.0) else{return blackchpok_status("INVALID_LOCAL_INPUT")};
    match blackchpok_vault_kdf_candidate::blackchpok_inspect_selected_history_candidate(path,phrase,
        blackchpok_ed25519_candidate::blackchpok_verify_ed25519){
        Ok(r)=>{
            let status=if r.signed_review_verified{"SIGNED_HISTORICAL_REVIEW_VERIFIED"}else{"AUTHENTICATED_BACKUP_REVIEW_BLOCKED"};
            println!(r#"{{"status":"{}","candidate_genesis_hash":"{}","block_count":{},"signed_review_verified":{},"native_pin_verified":false,"publication_authorized":false,"activation_authorized":false}}"#,
                status,r.candidate_genesis_hash,r.block_count,r.signed_review_verified);
            if r.signed_review_verified{0}else{1}
        },
        Err(_)=>blackchpok_status("BACKUP_INSPECTION_BLOCKED"),
    }
}
#[cfg(not(windows))]
fn blackchpok_execute(_: &Path)->u8{blackchpok_status("NATIVE_STORE_UNSUPPORTED")}
fn blackchpok_status(code:&str)->u8{
    println!(r#"{{"status":"{}","native_pin_verified":false,"publication_authorized":false,"activation_authorized":false}}"#,code);
    1
}
fn main()->std::process::ExitCode{
    let args=std::env::args_os().skip(1).collect::<Vec<_>>();
    let Some(path)=blackchpok_parse_args(&args) else{
        eprintln!("Usage: blackchpok_history_inspection --inspect-backup ABSOLUTE_BACKUP_PATH (hidden local stdin required)");
        return std::process::ExitCode::from(2);
    };
    std::process::ExitCode::from(blackchpok_execute(&path))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn blackchpok_only_accepts_explicit_backup_and_no_secret_argument(){
        let path=std::env::temp_dir().join(format!("{}.chpok-history.enc","a".repeat(64)));
        let args=["--inspect-backup".into(),path.as_os_str().to_owned()];
        assert_eq!(blackchpok_parse_args(&args),Some(path));
        assert!(blackchpok_parse_args(&["--restore".into(),args[1].clone()]).is_none());
        assert!(blackchpok_parse_args(&[args[0].clone(),args[1].clone(),"secret".into()]).is_none());
        assert!(blackchpok_parse_args(&[args[0].clone(),"relative.chpok-history.enc".into()]).is_none());
    }
    #[test]
    fn blackchpok_phrase_preserves_whitespace_and_refuses_multiline(){
        assert_eq!(blackchpok_phrase(b" synthetic test phrase \r\n"),Some(" synthetic test phrase "));
        assert_eq!(blackchpok_phrase(b" synthetic test phrase \n"),Some(" synthetic test phrase "));
        for bad in [b"short\n".as_slice(),b"synthetic\nsecond line\n",b"synthetic test phrase",b"synthetic test\0phrase\n"]{
            assert!(blackchpok_phrase(bad).is_none());
        }
        assert!(blackchpok_phrase(format!("{}\n","x".repeat(1025)).as_bytes()).is_none());
    }
}

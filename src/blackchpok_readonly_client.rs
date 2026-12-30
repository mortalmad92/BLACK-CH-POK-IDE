//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-READONLY-CLIENT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded, exact-receipt read-only client of trusted native Chain and Light Node.
//! INVARIANT: no shell, writes, wallet authority, signing, or implicit freshness.
//! BOUNDARY: explicitly provisioned local executable and independently retained
//! expected head; OS/process integrity is trusted. Not a remote proof verifier.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{ffi::{OsStr, OsString}, io::Read, path::Path, process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant}};

#[path = "blackchpok_role_wire.rs"]
mod blackchpok_role_wire;
use blackchpok_role_wire::*;

const BLACKCHPOK_RESPONSE_MAX: usize = 1024;
const BLACKCHPOK_QUERY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlackChpokQueryError { Arguments, Launch, Timeout, Output, Scope, Cancelled, Role(i32) }

fn blackchpok_text(value: &OsStr) -> Result<&str, BlackChpokQueryError> {
    value.to_str().ok_or(BlackChpokQueryError::Arguments)
}
fn blackchpok_hex(value: &str, bytes: usize) -> bool {
    value.len() == bytes * 2 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn blackchpok_number(value: &str) -> Option<u128> {
    if value.is_empty() || value.len() > 39 || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0')) { return None; }
    value.parse().ok()
}

fn blackchpok_balance_selector(asset: &str, account: &str) -> bool {
    if !blackchpok_hex(account, 32) || account.bytes().all(|b| b == b'0') { return false; }
    asset == "native" || asset.split_once(':').is_some_and(|(creator, nonce)|
        blackchpok_hex(creator, 32) && creator.bytes().any(|b| b != b'0')
        && blackchpok_number(nonce).is_some_and(|v| v <= u64::MAX as u128))
}

struct BlackChpokQuery<'a> {
    executable: &'a Path,
    config: &'a Path,
    hash: &'a str,
    archive: &'a Path,
    anchor: &'a Path,
    height: &'a str,
    record: &'a str,
    head: String,
    receipt: Vec<u8>,
    balance: Option<(&'a str, &'a str)>,
}

impl<'a> BlackChpokQuery<'a> {
    fn blackchpok_parse(args: &'a [OsString]) -> Result<Self, BlackChpokQueryError> {
        Self::blackchpok_parse_inner(args,false)
    }
    fn blackchpok_parse_inner(args: &'a [OsString],pinned:bool) -> Result<Self, BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if !matches!(args.len(), 9 | 11) { return Err(E::Arguments); }
        let executable = Path::new(&args[0]);
        let config = Path::new(&args[1]);
        let hash = blackchpok_text(&args[2])?;
        let archive = Path::new(&args[3]);
        let anchor = Path::new(&args[4]);
        let height = blackchpok_text(&args[5])?;
        let block = blackchpok_text(&args[6])?;
        let state = blackchpok_text(&args[7])?;
        let record = blackchpok_text(&args[8])?;
        let light = if cfg!(windows) { "blackchpok_light_node.exe" } else { "blackchpok_light_node" };
        let chain = if cfg!(windows) { "blackchpok_chain.exe" } else { "blackchpok_chain" };
        let is_chain=executable.file_name()==Some(OsStr::new(chain));
        // Chain head is admitted only via the independently pinned,
        // non-mutating session. Legacy unpinned review remains Light Node only.
        if [executable, config, archive, anchor].iter().any(|path| !path.is_absolute())
            || !(executable.file_name()==Some(OsStr::new(light))||pinned&&is_chain&&args.len()==9)
            || ![hash, block, state, record].iter().all(|v| blackchpok_hex(v, 48))
            || !blackchpok_number(height).is_some_and(|v| v <= u64::MAX as u128) {
            return Err(E::Arguments);
        }
        let balance = if args.len() == 11 {
            let asset = blackchpok_text(&args[9])?;
            let account = blackchpok_text(&args[10])?;
            if !blackchpok_balance_selector(asset, account) { return Err(E::Arguments); }
            Some((asset, account))
        } else { None };
        let mut receipt = height.parse::<u64>().map_err(|_| E::Arguments)?.to_be_bytes().to_vec();
        for digest in [block, state, record] {
            for pair in digest.as_bytes().chunks_exact(2) {
                let text = std::str::from_utf8(pair).map_err(|_| E::Arguments)?;
                receipt.push(u8::from_str_radix(text, 16).map_err(|_| E::Arguments)?);
            }
        }
        Ok(Self { executable, config, hash, archive, anchor, height, record, receipt,
            head: format!("BLACKCHPOK_REVIEW_HEAD_V1 {height} {block} {state} {record}\n"), balance })
    }

    fn blackchpok_validate(&self, bytes: &[u8]) -> Result<(), BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if bytes.len() > BLACKCHPOK_RESPONSE_MAX { return Err(E::Output); }
        let text = std::str::from_utf8(bytes).map_err(|_| E::Output)?;
        let rest = text.strip_prefix(&self.head).ok_or(E::Scope)?;
        let Some((asset, _)) = self.balance else {
            return if rest.is_empty() { Ok(()) } else { Err(E::Output) };
        };
        let line = rest.strip_prefix("BLACKCHPOK_REVIEW_BALANCE_V1 ")
            .and_then(|v| v.strip_suffix('\n')).ok_or(E::Output)?;
        if line == "unknown" {
            return if asset != "native" { Ok(()) } else { Err(E::Output) };
        }
        let parts: Vec<_> = line.split(' ').collect();
        let [amount, symbol, decimals, maximum, issued, burned, mintable] = parts.as_slice()
            else { return Err(E::Output); };
        let amount = blackchpok_number(amount).ok_or(E::Output)?;
        let decimals = blackchpok_number(decimals).ok_or(E::Output)?;
        let maximum = blackchpok_number(maximum).ok_or(E::Output)?;
        let issued = blackchpok_number(issued).ok_or(E::Output)?;
        let burned = blackchpok_number(burned).ok_or(E::Output)?;
        if !(2..=12).contains(&symbol.len()) || !symbol.as_bytes()[0].is_ascii_uppercase()
            || !symbol.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            || (*symbol == "CHPOK") != (asset == "native")
            || decimals > 38 || maximum == 0 || issued > maximum || burned > issued
            || amount > issued - burned || !matches!(*mintable, "0" | "1") {
            return Err(E::Output);
        }
        if asset == "native" && (*mintable != "0" ||
            10u128.checked_pow(decimals as u32).and_then(|v| v.checked_mul(777_000_000)) != Some(maximum)) {
            return Err(E::Output);
        }
        if asset != "native" && *mintable == "0" && issued != maximum { return Err(E::Output); }
        Ok(())
    }

    fn blackchpok_execute(&self, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) { return Err(E::Cancelled); }
        // Caller must provision a trusted native executable and trusted local
        // directories. A filename or successful spawn does not authenticate it.
        let exe = self.executable.canonicalize().map_err(|_| E::Launch)?;
        if !exe.is_file() || exe.file_name() != self.executable.file_name() { return Err(E::Launch); }
        let mut command = Command::new(exe);
        command.arg("review").arg(if self.balance.is_some() { "balance" } else { "head" })
            .arg(self.config).arg(self.hash).arg(self.archive).arg(self.anchor)
            .arg(self.height).arg(self.record);
        if let Some((asset, account)) = self.balance { command.arg(asset).arg(account); }
        let bytes=blackchpok_run_review_command(command,cancel)?;
        self.blackchpok_validate(&bytes)?;
        Ok(bytes)
    }
}

/// Shared bounded one-shot supervisor for explicitly trusted review tools.
pub(crate) fn blackchpok_run_review_command(command:Command,cancel:Option<&AtomicBool>)->Result<Vec<u8>,BlackChpokQueryError>{
    blackchpok_run_scoped_command(command,cancel,false)
}
fn blackchpok_run_scoped_command(mut command:Command,cancel:Option<&AtomicBool>,service_check:bool)->Result<Vec<u8>,BlackChpokQueryError>{
    use BlackChpokQueryError as E;
    if cancel.is_some_and(|flag|flag.load(Ordering::Acquire)){return Err(E::Cancelled);}
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_| E::Launch)?;
    let stdout = child.stdout.take().expect("owned child stdout");
    let stderr = child.stderr.take().expect("owned child stderr");
    // Both pipes are drained concurrently and capped. No raw diagnostics
    // are displayed. This trusted one-command child never spawns descendants.
    let output = std::thread::spawn(move || blackchpok_read_bounded(stdout));
    let errors = std::thread::spawn(move || blackchpok_read_bounded(stderr));
    let deadline = Instant::now() + BLACKCHPOK_QUERY_TIMEOUT;
    let status = loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            let _ = child.kill();
            let _ = child.wait();
            break Err(E::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            result => {
                let error = if result.is_err() { E::Launch } else { E::Timeout };
                let _ = child.kill();
                let _ = child.wait();
                break Err(error);
            }
        }
    };
    let bytes = output.join().map_err(|_| E::Output);
    let diagnostics = errors.join().map_err(|_| E::Output);
    let status = status?;
    let bytes = bytes??;
    let diagnostics = diagnostics??;
    if !status.success() {
        let code = status.code().ok_or(E::Output)?;
        let (prefix,valid)=if service_check{("BLACKCHPOK_SERVICE_ERROR_V1",matches!(code,2|7))}
            else{("BLACKCHPOK_REVIEW_ERROR_V1",(2..=7).contains(&code))};
        if !bytes.is_empty() || !valid
            || diagnostics != format!("{prefix} {code}\n").as_bytes() {
            return Err(E::Output);
        }
        return Err(E::Role(code));
    }
    if !diagnostics.is_empty() { return Err(E::Output); }
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) { return Err(E::Cancelled); }
    Ok(bytes)
}

fn blackchpok_read_bounded(input: impl Read) -> Result<Vec<u8>, BlackChpokQueryError> {
    let mut bytes = Vec::new();
    input.take((BLACKCHPOK_RESPONSE_MAX + 1) as u64).read_to_end(&mut bytes)
        .map_err(|_| BlackChpokQueryError::Output)?;
    if bytes.len() > BLACKCHPOK_RESPONSE_MAX { return Err(BlackChpokQueryError::Output); }
    Ok(bytes)
}

/// Local IDE proof query delegates cryptographic verification to an
/// independently reviewed, exact native role executable. The response
/// is a scoped offline observation only, not an authenticated peer,
/// live freshness, network permission or a replacement for host review.
fn blackchpok_discovery_expected(args:&[OsString])->Result<String,BlackChpokQueryError>{
    use BlackChpokQueryError as E;
    if args.len()!=9||args[8]!="confirm-discovery-proof"{return Err(E::Arguments);}
    let exe=Path::new(&args[0]);
    let role=match exe.file_name().and_then(OsStr::to_str){
        Some("blackchpok_chain") if !cfg!(windows)=>"chain",
        Some("blackchpok_light_node") if !cfg!(windows)=>"light",
        Some("blackchpok_chain.exe") if cfg!(windows)=>"chain",
        Some("blackchpok_light_node.exe") if cfg!(windows)=>"light",
        _=>return Err(E::Arguments),
    };
    if !exe.is_absolute()||!Path::new(&args[7]).is_absolute(){return Err(E::Arguments);}
    let pin=crate::blackchpok_os_sha256::blackchpok_parse_sha256(blackchpok_text(&args[1])?)
        .filter(|pin|*pin!=[0;32]).ok_or(E::Arguments)?;
    let _=pin;
    let network=blackchpok_text(&args[2])?;
    let publisher=blackchpok_text(&args[3])?;
    if [network,publisher].iter().any(|v|!blackchpok_hex(v,48)||v.bytes().all(|b|b==b'0')){
        return Err(E::Arguments);
    }
    let target=blackchpok_text(&args[4])?;
    if !matches!(target,"chain"|"light"|"ide"){return Err(E::Arguments);}
    let now=blackchpok_number(blackchpok_text(&args[5])?).and_then(|v|u64::try_from(v).ok()).ok_or(E::Arguments)?;
    let issued=blackchpok_number(blackchpok_text(&args[6])?).and_then(|v|u64::try_from(v).ok()).ok_or(E::Arguments)?;
    let expires=issued.checked_add(120).ok_or(E::Arguments)?;
    if issued>now||expires<=now{return Err(E::Arguments);}
    Ok(format!("BLACKCHPOK_DISCOVERY_OFFLINE_V1 {role} {network} {publisher} {target} {now} {issued} {expires}\n"))
}
pub(crate) fn blackchpok_discovery_query(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    use BlackChpokQueryError as E;
    let expected=blackchpok_discovery_expected(args)?;
    if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
    let exe=Path::new(&args[0]);
    let resolved=exe.canonicalize().map_err(|_|E::Launch)?;
    // Trusted local immutable installation, not a hostile-filesystem
    // execution sandbox. Require exact pin before and after child run.
    if resolved.file_name()!=exe.file_name()||std::fs::symlink_metadata(exe).map_err(|_|E::Launch)?.file_type().is_symlink(){
        return Err(E::Launch);
    }
    let pin=crate::blackchpok_os_sha256::blackchpok_parse_sha256(blackchpok_text(&args[1])?).ok_or(E::Arguments)?;
    let check=||->Result<(),E>{
        if exe.canonicalize().map_err(|_|E::Launch)?!=resolved{return Err(E::Scope);}
        let mut file=std::fs::File::open(&resolved).map_err(|_|E::Launch)?;
        let meta=file.metadata().map_err(|_|E::Launch)?;
        if !meta.is_file()||meta.len()==0||meta.len()>512*1024*1024{return Err(E::Launch);}
        if crate::blackchpok_os_sha256::blackchpok_sha256(&mut file).map_err(|_|E::Launch)?!=pin{return Err(E::Scope);}
        Ok(())
    };
    check()?;
    let mut command=Command::new(&resolved);
    command.args(["review","discovery-proof"]).args(&args[2..]);
    let response=blackchpok_run_review_command(command,Some(cancel))?;
    check()?;
    if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
    if response!=expected.as_bytes(){return Err(E::Scope);}
    Ok(response)
}

/// Explicit review-only query. No access to mutable ledger internals.
pub(crate) fn blackchpok_query(args: &[OsString]) -> Result<Vec<u8>, BlackChpokQueryError> {
    BlackChpokQuery::blackchpok_parse(args)?.blackchpok_execute(None)
}

pub(crate) fn blackchpok_validate_query(args: &[OsString]) -> Result<(), BlackChpokQueryError> {
    BlackChpokQuery::blackchpok_parse(args).map(|_| ())
}

pub(crate) fn blackchpok_validate_pinned_query(args:&[OsString])->Result<(),BlackChpokQueryError>{
    BlackChpokQuery::blackchpok_parse_inner(args,true).map(|_|())
}

pub(crate) fn blackchpok_query_cancellable(args: &[OsString], cancel: &AtomicBool) -> Result<Vec<u8>, BlackChpokQueryError> {
    BlackChpokQuery::blackchpok_parse(args)?.blackchpok_execute(Some(cancel))
}


// A host-supplied pin verifies an already independently trusted
// installation. A filename or self-generated pin is never authority.
// Retain the opened executable through the owned offline session.
struct BlackChpokPinnedReviewExecutable{
    path:std::path::PathBuf,
    file:std::fs::File,
    revision:std::fs::Metadata,
}
impl BlackChpokPinnedReviewExecutable{
    fn blackchpok_open(path:&Path,pin:[u8;32],cancel:&AtomicBool)->Result<Self,BlackChpokQueryError>{
        use BlackChpokQueryError as E;
        use crate::blackchpok_file_verification::blackchpok_linked;
        if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
        let resolved=path.canonicalize().map_err(|_|E::Launch)?;
        if resolved.file_name()!=path.file_name()||blackchpok_linked(&std::fs::symlink_metadata(path).map_err(|_|E::Launch)?){
            return Err(E::Scope);
        }
        let mut file=crate::blackchpok_file_verification::blackchpok_open_exact(&resolved,512*1024*1024).map_err(|_|E::Scope)?;
        let revision=file.metadata().map_err(|_|E::Scope)?;
        let checked=crate::blackchpok_file_verification::blackchpok_check_digest(&mut file,&resolved,pin,Some(cancel));
        if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
        checked.map_err(|_|E::Scope)?;
        let held=Self{path:resolved,file,revision};
        held.blackchpok_verify(path,cancel)?;
        Ok(held)
    }
    fn blackchpok_verify(&self,original:&Path,cancel:&AtomicBool)->Result<(),BlackChpokQueryError>{
        use BlackChpokQueryError as E;
        use crate::blackchpok_file_verification::{blackchpok_linked,blackchpok_same_revision,blackchpok_single_link};
        if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
        let current=std::fs::symlink_metadata(&self.path).map_err(|_|E::Scope)?;
        if original.canonicalize().map_err(|_|E::Scope)?!=self.path
            ||blackchpok_linked(&std::fs::symlink_metadata(original).map_err(|_|E::Scope)?)
            ||blackchpok_linked(&current)||!blackchpok_single_link(&self.file).map_err(|_|E::Scope)?
            ||!blackchpok_same_revision(&self.revision,&current)
            ||!blackchpok_same_revision(&self.revision,&self.file.metadata().map_err(|_|E::Scope)?){
            return Err(E::Scope);
        }
        if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
        Ok(())
    }
}
pub(crate) fn blackchpok_review_pin(value:&str)->Result<[u8;32],BlackChpokQueryError>{
    crate::blackchpok_os_sha256::blackchpok_parse_sha256(value).filter(|pin|*pin!=[0;32])
        .ok_or(BlackChpokQueryError::Arguments)
}
/// Same pinned owned session used by the IDE cabinet. A successful
/// response requires acknowledged Stop before returning.
pub(crate) fn blackchpok_pinned_query(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    let (pin,args)=args.split_first().ok_or(BlackChpokQueryError::Arguments)?;
    let pin=blackchpok_review_pin(blackchpok_text(pin)?)?;
    let mut session=BlackChpokReadonlySession::blackchpok_open_pinned(args,pin,cancel)?;
    let bytes=session.blackchpok_read(cancel)?;
    session.blackchpok_stop(cancel)?;
    Ok(bytes)
}

// Reuse the same independently trusted executable pin and bounded
// owned-child supervisor for actual service admission checks. The
// exact check-only argument set excludes recovery and service starts.
pub(crate) fn blackchpok_service_check_expected(args:&[OsString])->Result<&'static [u8],BlackChpokQueryError>{
    use BlackChpokQueryError as E;
    if !matches!(args.len(),14|16){return Err(E::Arguments);}
    blackchpok_review_pin(blackchpok_text(&args[0])?)?;
    let exe=Path::new(&args[1]);
    if !exe.is_absolute(){return Err(E::Arguments);}
    let chain=if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"};
    let light=if cfg!(windows){"blackchpok_light_node.exe"}else{"blackchpok_light_node"};
    let tail=&args[2..];
    let (paths,hashes,numbers,expected):(&[usize],&[usize],&[usize],&[u8])=
        if exe.file_name()==Some(OsStr::new(chain))&&tail.len()==12
            &&tail[0]=="segmented-offline"&&tail[11]=="confirm-segmented-offline"{
            (&[1,3,4],&[2,9,10],&[5,6,7,8],b"BLACKCHPOK_SERVICE_CHECK_V1 chain retained-only\n")
        }else if exe.file_name()==Some(OsStr::new(light))&&tail.len()==14
            &&tail[0]=="retained-offline"&&tail[13]=="confirm-retained-offline"{
            (&[1,3,4,7,10,12],&[2,6,8,11],&[5,9],b"BLACKCHPOK_SERVICE_CHECK_V1 light-node retained-only\n")
        }else{return Err(E::Arguments);};
    if paths.iter().any(|&i|!Path::new(&tail[i]).is_absolute())
        ||hashes.iter().any(|&i|!tail[i].to_str().is_some_and(|s|blackchpok_hex(s,48)))
        ||numbers.iter().any(|&i|!tail[i].to_str().and_then(blackchpok_number).is_some_and(|n|n<=u64::MAX as u128)){
        return Err(E::Arguments);
    }
    Ok(expected)
}
pub(crate) fn blackchpok_service_check(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    use BlackChpokQueryError as E;
    let expected=blackchpok_service_check_expected(args)?;
    let pin=blackchpok_review_pin(blackchpok_text(&args[0])?)?;
    let exe=Path::new(&args[1]);
    let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
    blackchpok_service_check_held(args,cancel,&held,expected)
}
fn blackchpok_service_check_held(args:&[OsString],cancel:&AtomicBool,held:&BlackChpokPinnedReviewExecutable,expected:&[u8])->Result<Vec<u8>,BlackChpokQueryError>{
    use BlackChpokQueryError as E;
    let exe=Path::new(&args[1]);
    let mut command=Command::new(&held.path);
    command.arg("service-check").args(&args[2..]);
    held.blackchpok_verify(exe,cancel)?;
    let result=blackchpok_run_scoped_command(command,Some(cancel),true);
    // A child error must not conceal installation revision drift.
    held.blackchpok_verify(exe,cancel)?;
    let bytes=result?;
    if bytes!=expected{return Err(E::Scope);}
    Ok(bytes)
}

// Explicit start of an independently provisioned, exact Windows
// demand-start service. The local check is not service-account admission;
// the native service performs its own retained-state verification.
pub(crate) fn blackchpok_start_registered_service(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        let expected=blackchpok_service_check_expected(args)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(blackchpok_text(&args[0])?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        blackchpok_service_check_held(args,cancel,&held,expected)?;
        crate::blackchpok_service_observation::blackchpok_request_service_control(args,true,||held.blackchpok_verify(exe,cancel))?;
        // No cancellation override after dispatch. The request may
        // have succeeded even if readiness subsequently fails.
        let name=if args.len()==14{"chain"}else{"light-node"};
        Ok(format!("BLACKCHPOK_SERVICE_START_V1 {name} requested\n").into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

// Register only after an actual retained-state preflight and executable
// revision fence. Registration neither grants LocalService filesystem
// rights nor starts the role. The administrator must provision those
// rights independently; a caller-account preflight is not their proof.
pub(crate) fn blackchpok_register_offline_service(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        let expected=blackchpok_service_check_expected(args)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(blackchpok_text(&args[0])?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        blackchpok_service_check_held(args,cancel,&held,expected)?;
        crate::blackchpok_service_observation::blackchpok_register_service(args,||held.blackchpok_verify(exe,cancel))?;
        let name=if args.len()==14{"chain"}else{"light-node"};
        Ok(format!("BLACKCHPOK_SERVICE_REGISTER_V1 {name} demand-start\n").into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

// A running service holds the role/store lease, so a check-only child
// cannot be used to authorize Stop. Validate the same pinned installation
// and exact stopped/started registration, then request cooperative SCM Stop.
pub(crate) fn blackchpok_stop_registered_service(args:&[OsString],cancel:&AtomicBool)->Result<Vec<u8>,BlackChpokQueryError>{
    #[cfg(windows)]{
        blackchpok_service_check_expected(args)?;
        let exe=Path::new(&args[1]);
        let pin=blackchpok_review_pin(blackchpok_text(&args[0])?)?;
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(exe,pin,cancel)?;
        crate::blackchpok_service_observation::blackchpok_request_service_control(args,false,||held.blackchpok_verify(exe,cancel))?;
        let name=if args.len()==14{"chain"}else{"light-node"};
        Ok(format!("BLACKCHPOK_SERVICE_STOP_V1 {name} requested\n").into_bytes())
    }
    #[cfg(not(windows))]{
        let _=(args,cancel);
        Err(BlackChpokQueryError::Launch)
    }
}

// A session is owned by exactly one worker, never attached by PID or name.
// It exposes only head/balance/stop. The child holds the host and store leases.
// Small requests are sent one at a time after acknowledgment; the trusted
// native child does not spawn descendants. A failed request ends this session.
pub(crate) struct BlackChpokReadonlySession<'a> {
    query: BlackChpokQuery<'a>,
    child: std::process::Child,
    input: Option<std::process::ChildStdin>,
    responses: Option<std::sync::mpsc::Receiver<Result<Option<Vec<u8>>, BlackChpokQueryError>>>,
    reader: Option<std::thread::JoinHandle<()>>,
    errors: Option<std::thread::JoinHandle<Result<Vec<u8>, BlackChpokQueryError>>>,
    reads: usize,
    pinned:Option<BlackChpokPinnedReviewExecutable>,
}

impl<'a> BlackChpokReadonlySession<'a> {
    pub(crate) fn blackchpok_open(args: &'a [OsString], cancel: &AtomicBool) -> Result<Self, BlackChpokQueryError> {
        Self::blackchpok_open_inner(args,None,cancel)
    }
    pub(crate) fn blackchpok_open_pinned(args:&'a[OsString],pin:[u8;32],cancel:&AtomicBool)->Result<Self,BlackChpokQueryError>{
        Self::blackchpok_open_inner(args,Some(pin),cancel)
    }
    fn blackchpok_open_inner(args:&'a[OsString],pin:Option<[u8;32]>,cancel:&AtomicBool)->Result<Self,BlackChpokQueryError>{
        use BlackChpokQueryError as E;
        let query = BlackChpokQuery::blackchpok_parse_inner(args,pin.is_some())?;
        if cancel.load(Ordering::Acquire) { return Err(E::Cancelled); }
        let pinned=pin.map(|pin|BlackChpokPinnedReviewExecutable::blackchpok_open(query.executable,pin,cancel)).transpose()?;
        let exe = query.executable.canonicalize().map_err(|_| E::Launch)?;
        if !exe.is_file() || exe.file_name() != query.executable.file_name() { return Err(E::Launch); }
        if let Some(held)=&pinned{
            held.blackchpok_verify(query.executable,cancel)?;
            if exe!=held.path{return Err(E::Scope);}
        }
        if cancel.load(Ordering::Acquire){return Err(E::Cancelled);}
        let mode=if pinned.is_some(){"inspect-session"}else{"session"};
        let mut child = Command::new(exe).args(["review", mode])
            .arg(query.config).arg(query.hash).arg(query.archive).arg(query.anchor)
            .arg(query.height).arg(query.record)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|_| E::Launch)?;
        let input = child.stdin.take().expect("owned stdin");
        let mut output = child.stdout.take().expect("owned stdout");
        let stderr = child.stderr.take().expect("owned stderr");
        let (send, responses) = std::sync::mpsc::sync_channel(1);
        let mut session = Self { query, child, input: Some(input), responses: Some(responses),
            reader: None, errors: None, reads: 0,pinned };
        session.reader = Some(std::thread::Builder::new().name("blackchpok_session_reader".into()).spawn(move || {
            loop {
                let result = blackchpok_read_frame_bounded(&mut output, BLACKCHPOK_RESPONSE_MAX).map_err(|_| E::Output);
                let terminal = !matches!(&result, Ok(Some(_)));
                if send.send(result).is_err() || terminal { break; }
            }
        }).map_err(|_| E::Launch)?);
        session.errors = Some(std::thread::Builder::new().name("blackchpok_session_stderr".into())
            .spawn(move || blackchpok_read_bounded(stderr)).map_err(|_| E::Launch)?);
        let bytes = session.blackchpok_response(cancel)?;
        if bytes != session.query.head.as_bytes() { return Err(E::Scope); }
        session.blackchpok_verify_pin(cancel)?;
        Ok(session)
    }
    fn blackchpok_verify_pin(&self,cancel:&AtomicBool)->Result<(),BlackChpokQueryError>{
        if let Some(pinned)=&self.pinned{pinned.blackchpok_verify(self.query.executable,cancel)?;}
        Ok(())
    }

    fn blackchpok_receive(&self, deadline: Instant, cancel: &AtomicBool) -> Result<Option<Vec<u8>>, BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        use std::sync::mpsc::RecvTimeoutError;
        loop {
            if cancel.load(Ordering::Acquire) { return Err(E::Cancelled); }
            let remaining = deadline.checked_duration_since(Instant::now()).ok_or(E::Timeout)?;
            match self.responses.as_ref().ok_or(E::Output)?.recv_timeout(remaining.min(Duration::from_millis(20))) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(E::Output),
            }
        }
    }

    fn blackchpok_exit(&mut self, deadline: Instant, cancel: &AtomicBool) -> Result<(), BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        self.input.take();
        let status = loop {
            if cancel.load(Ordering::Acquire) { return Err(E::Cancelled); }
            if let Some(status) = self.child.try_wait().map_err(|_| E::Launch)? { break status; }
            if Instant::now() >= deadline { return Err(E::Timeout); }
            std::thread::sleep(Duration::from_millis(5));
        };
        let diagnostics = self.errors.take().ok_or(E::Output)?.join().map_err(|_| E::Output)??;
        if status.success() {
            if diagnostics.is_empty() { Ok(()) } else { Err(E::Output) }
        } else {
            let code = status.code().ok_or(E::Output)?;
            if (2..=7).contains(&code) && diagnostics == format!("BLACKCHPOK_REVIEW_ERROR_V1 {code}\n").as_bytes() {
                Err(E::Role(code))
            } else { Err(E::Output) }
        }
    }

    fn blackchpok_response(&mut self, cancel: &AtomicBool) -> Result<Vec<u8>, BlackChpokQueryError> {
        let deadline = Instant::now() + BLACKCHPOK_QUERY_TIMEOUT;
        if let Some(bytes) = self.blackchpok_receive(deadline, cancel)? { return Ok(bytes); }
        self.blackchpok_exit(deadline, cancel)?;
        Err(BlackChpokQueryError::Output)
    }

    fn blackchpok_send(&mut self, opcode: u8, payload: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>, BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if cancel.load(Ordering::Acquire) { return Err(E::Cancelled); }
        let mut bytes = vec![opcode];
        bytes.extend_from_slice(&self.query.receipt);
        bytes.extend_from_slice(payload);
        // One small command in flight, no arbitrary payload or ingest API.
        blackchpok_write_frame_bounded(self.input.as_mut().ok_or(E::Output)?, &bytes,
            1 + BLACKCHPOK_ROLE_RECEIPT_BYTES + 160).map_err(|_| E::Output)?;
        self.blackchpok_response(cancel)
    }

    pub(crate) fn blackchpok_read(&mut self, cancel: &AtomicBool) -> Result<Vec<u8>, BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if self.reads >= BLACKCHPOK_ROLE_COMMAND_LIMIT - 1 { return Err(E::Arguments); }
        let (opcode, payload) = match self.query.balance {
            Some((asset, account)) => (BLACKCHPOK_ROLE_BALANCE, format!("{asset} {account}")),
            None => (BLACKCHPOK_ROLE_HEAD, String::new()),
        };
        let result = self.blackchpok_verify_pin(cancel)
            .and_then(|()|self.blackchpok_send(opcode,payload.as_bytes(),cancel))
            .and_then(|bytes| { self.query.blackchpok_validate(&bytes)?;self.blackchpok_verify_pin(cancel)?; Ok(bytes) });
        match result {
            Ok(bytes) => { self.reads += 1; Ok(bytes) }
            Err(error) => {
                // Fence future requests after an ambiguous or failed exchange.
                self.input.take();
                Err(error)
            }
        }
    }

    pub(crate) fn blackchpok_check_alive(&mut self, cancel: &AtomicBool) -> Result<(), BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if cancel.load(Ordering::Acquire) { return Err(E::Cancelled); }
        if self.input.is_none() { return Err(E::Output); }
        // Never retain a displayed accepted response for a replaced
        // local executable while the owned review session is idle.
        self.blackchpok_verify_pin(cancel)?;
        if self.child.try_wait().map_err(|_| E::Launch)?.is_some() {
            self.blackchpok_exit(Instant::now() + BLACKCHPOK_QUERY_TIMEOUT, cancel)?;
            return Err(E::Output);
        }
        Ok(())
    }

    pub(crate) fn blackchpok_exhausted(&self) -> bool {
        self.reads >= BLACKCHPOK_ROLE_COMMAND_LIMIT - 1
    }

    pub(crate) fn blackchpok_stop(mut self, cancel: &AtomicBool) -> Result<(), BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        self.blackchpok_verify_pin(cancel)?;
        if self.blackchpok_send(BLACKCHPOK_ROLE_STOP, &[], cancel)? != BLACKCHPOK_ROLE_STOPPED { return Err(E::Output); }
        self.input.take();
        let deadline = Instant::now() + BLACKCHPOK_QUERY_TIMEOUT;
        if self.blackchpok_receive(deadline, cancel)?.is_some() { return Err(E::Output); }
        self.blackchpok_exit(deadline, cancel)?;
        self.blackchpok_verify_pin(cancel)
    }
}

impl Drop for BlackChpokReadonlySession<'_> {
    fn drop(&mut self) {
        self.input.take();
        self.responses.take(); // Unblock any bounded-channel sender before joining.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() { let _ = reader.join(); }
        if let Some(errors) = self.errors.take() { let _ = errors.join(); }
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    fn blackchpok_args(balance: bool) -> Vec<OsString> {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let exe = root.join(if cfg!(windows) { "blackchpok_light_node.exe" } else { "blackchpok_light_node" });
        let mut args = vec![exe.into_os_string(), root.join("config").into_os_string(), "11".repeat(48).into(),
            root.join("archive").into_os_string(), root.join("anchor").into_os_string(), "2".into(),
            "22".repeat(48).into(), "33".repeat(48).into(), "44".repeat(48).into()];
        if balance { args.extend([OsString::from(format!("{}:0", "01".repeat(32))), "02".repeat(32).into()]); }
        args
    }
    #[test]
    fn blackchpok_discovery_query_checks_scope_and_cancellation_before_launch(){
        let root=std::env::temp_dir();
        let mut args=vec![root.join(if cfg!(windows){"blackchpok_light_node.exe"}else{"blackchpok_light_node"}).into_os_string(),
            "11".repeat(32).into(),"22".repeat(48).into(),"33".repeat(48).into(),"ide".into(),
            "100".into(),"99".into(),root.join("proof.bin").into_os_string(),"confirm-discovery-proof".into()];
        let expected=format!("BLACKCHPOK_DISCOVERY_OFFLINE_V1 light {} {} ide 100 99 219\n","22".repeat(48),"33".repeat(48));
        assert_eq!(blackchpok_discovery_expected(&args).unwrap(),expected);
        assert_eq!(blackchpok_discovery_query(&args,&AtomicBool::new(true)),Err(BlackChpokQueryError::Cancelled));
        args[5]="219".into();assert!(blackchpok_discovery_expected(&args).is_err());
        args[5]="100".into();args[4]="validator".into();assert!(blackchpok_discovery_expected(&args).is_err());
        args[4]="ide".into();args[1]="00".repeat(32).into();assert!(blackchpok_discovery_expected(&args).is_err());
    }

    #[test]
    fn blackchpok_pinned_review_refuses_wrong_digest_before_spawn(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_review_pin_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokTemp(std::path::PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(root);
        let mut args=blackchpok_args(false);
        let exe=root.0.join(Path::new(&args[0]).file_name().unwrap());
        std::fs::write(&exe,b"non executable fixture").unwrap();args[0]=exe.clone().into_os_string();
        let cancel=AtomicBool::new(false);
        assert!(matches!(BlackChpokReadonlySession::blackchpok_open_pinned(&args,[1;32],&cancel),Err(BlackChpokQueryError::Scope)));
        assert!(blackchpok_review_pin(&"00".repeat(32)).is_err());
        let pin=crate::blackchpok_os_sha256::blackchpok_sha256_bytes(b"non executable fixture").unwrap();
        let held=BlackChpokPinnedReviewExecutable::blackchpok_open(&exe,pin,&cancel).unwrap();
        held.blackchpok_verify(&exe,&cancel).unwrap();
        #[cfg(unix)]{
            std::fs::write(&exe,b"changed").unwrap();
            assert!(held.blackchpok_verify(&exe,&cancel).is_err());
        }
        cancel.store(true,Ordering::Release);
        assert!(matches!(BlackChpokReadonlySession::blackchpok_open_pinned(&args,pin,&cancel),Err(BlackChpokQueryError::Cancelled)));
    }
    #[test]
    fn blackchpok_pinned_chain_only_allows_head(){
        let mut args=blackchpok_args(false);
        let chain=if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"};
        args[0]=Path::new(&args[0]).with_file_name(chain).into_os_string();
        assert!(blackchpok_validate_query(&args).is_err());
        assert!(blackchpok_validate_pinned_query(&args).is_ok());
        assert!(matches!(BlackChpokReadonlySession::blackchpok_open_pinned(&args,[1;32],&AtomicBool::new(true)),Err(BlackChpokQueryError::Cancelled)));
        args.extend([OsString::from("native"),OsString::from("01".repeat(32))]);
        assert!(blackchpok_validate_pinned_query(&args).is_err());
        args[0]=Path::new(&args[0]).with_file_name("other.exe").into_os_string();
        assert!(blackchpok_validate_pinned_query(&args).is_err());
        assert!(blackchpok_validate_pinned_query(&blackchpok_args(true)).is_ok());
    }
    #[test]
    fn blackchpok_cancelled_query_never_launches() {
        let args = blackchpok_args(false);
        assert_eq!(blackchpok_query_cancellable(&args, &AtomicBool::new(true)), Err(BlackChpokQueryError::Cancelled));
    }
    #[test]
    fn blackchpok_query_exact_head_and_balance() {
        let args = blackchpok_args(true);
        let query = BlackChpokQuery::blackchpok_parse(&args).unwrap();
        assert_eq!(query.receipt.len(), BLACKCHPOK_ROLE_RECEIPT_BYTES);
        assert_eq!(&query.receipt[..8], &2u64.to_be_bytes());
        assert_eq!(&query.receipt[8..56], &[0x22; 48]);
        assert_eq!(&query.receipt[56..104], &[0x33; 48]);
        assert_eq!(&query.receipt[104..], &[0x44; 48]);
        let good = query.head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 30 TEST 2 100 100 0 0\n";
        assert_eq!(query.blackchpok_validate(good.as_bytes()), Ok(()));
        let unknown = query.head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n";
        assert_eq!(query.blackchpok_validate(unknown.as_bytes()), Ok(()));
        for bad in ["030 TEST 2 100 100 0 0", "101 TEST 2 100 100 0 0",
            "30 TEST 39 100 100 0 0", "30 TEST 2 100 101 0 0", "30 TEST 2 100 100 101 0",
            "30 TEST 2 100 100 0 2", "30 CHPOK 2 100 100 0 0", "30 TEST 2 100 99 0 0",
            "30 TEST 2 100 100 0 0 extra"] {
            let text = query.head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 " + bad + "\n";
            assert!(query.blackchpok_validate(text.as_bytes()).is_err());
        }
        let wrong = good.replacen(&"33".repeat(48), &"ff".repeat(48), 1);
        assert_eq!(query.blackchpok_validate(wrong.as_bytes()), Err(BlackChpokQueryError::Scope));
        assert!(query.blackchpok_validate(&(good.clone() + "\n").into_bytes()).is_err());
        assert!(query.blackchpok_validate(&[b'x'; BLACKCHPOK_RESPONSE_MAX + 1]).is_err());
        assert!(blackchpok_read_bounded(&[0u8; BLACKCHPOK_RESPONSE_MAX + 1][..]).is_err());
    }
    #[test]
    fn blackchpok_query_rejects_noncanonical_arguments_and_extra_output() {
        let mut args = blackchpok_args(false);
        let query = BlackChpokQuery::blackchpok_parse(&args).unwrap();
        assert_eq!(query.blackchpok_validate(query.head.as_bytes()), Ok(()));
        assert!(query.blackchpok_validate(&(query.head.clone() + "extra\n").into_bytes()).is_err());
        args[5] = "02".into();
        assert!(BlackChpokQuery::blackchpok_parse(&args).is_err());
        let mut args = blackchpok_args(true);
        args[9] = "initialize".into();
        assert!(BlackChpokQuery::blackchpok_parse(&args).is_err());
        let mut args = blackchpok_args(true);
        args[0] = "blackchpok_light_node".into();
        assert!(BlackChpokQuery::blackchpok_parse(&args).is_err());
    }
}

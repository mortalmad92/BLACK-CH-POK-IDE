//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! Shared native role admission and exclusive ownership for installed services
//! and independently authorized transport hosts. The normal installed
//! binaries remain retained-only. Transport callers cannot bypass replay,
//! exact floor/receipt checks, role leases or stop/recovery fences.
//! No key provisioning, remote paths, signer grant or production activation.
#![deny(unsafe_code)]
use std::{ffi::OsString,fs::{self,File,OpenOptions},io::{self,Read,Write},path::{Path,PathBuf}};
#[path="blackchpok_review_bootstrap.rs"]
mod blackchpok_review_bootstrap;
use blackchpok_review_bootstrap::{blackchpok_role_genesis,BlackChpokProcessError,BLACKCHPOK_BOOTSTRAP_MAX};
#[cfg(windows)]
#[allow(unsafe_code)]
#[path="../../src/blackchpok_host_lease.rs"]
mod blackchpok_host_lease;
#[cfg(any(target_os="linux",target_os="macos"))]
#[allow(unsafe_code)]
#[path="../../src/blackchpok_unix_host_lease.rs"]
mod blackchpok_host_lease;
use blackchpok_host_lease::{BlackChpokHostLease,BlackChpokHostRole};
use crate::{blackchpok_explorer_cache,
    blackchpok_service_control::{BlackChpokServiceControl,blackchpok_serve_retained_idle},
    blackchpok_history_exchange::{BlackChpokHistoryRequest,BlackChpokHistorySync,BlackChpokRetainedRole},
    blackchpok_storage_lease::{
        blackchpok_adaptive_archive::BlackChpokVerifiedSegmentSource,
        blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor,
        blackchpok_recovery_anchor_store::BlackChpokHistoryRetention},
    blackchpok_public_archive::BLACKCHPOK_PUBLIC_MAX_BYTES};
fn blackchpok_read_file(path: &Path, max: usize) -> Result<Vec<u8>, BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    // Host-provisioned local paths only; reject links and concurrent
    // replacement. Cryptographic request/bundle checks remain authoritative.
    let before=fs::symlink_metadata(path).map_err(|_|E::Input)?;
    if !before.is_file()||before.file_type().is_symlink()||before.len()>max as u64{return Err(E::Input);}
    let file=File::open(path).map_err(|_|E::Input)?;
    let opened=file.metadata().map_err(|_|E::Input)?;
    if !opened.is_file()||opened.len()!=before.len(){return Err(E::Input);}
    let mut bytes=Vec::new();
    file.take(max as u64+1).read_to_end(&mut bytes).map_err(|_|E::Input)?;
    let after=fs::symlink_metadata(path).map_err(|_|E::Input)?;
    if bytes.len()>max||bytes.len() as u64!=before.len()||!after.is_file()||after.len()!=before.len()
        ||after.file_type().is_symlink()||after.modified().ok()!=before.modified().ok(){
        return Err(E::Input);
    }
    Ok(bytes)
}

fn blackchpok_hex<const N: usize>(value: &str) -> Result<[u8; N], BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    fn blackchpok_nibble(byte: u8) -> Result<u8, BlackChpokProcessError> {
        match byte {
            b'0'..=b'9' => Ok(byte - b'0'),
            b'a'..=b'f' => Ok(byte - b'a' + 10),
            _ => Err(BlackChpokProcessError::Arguments),
        }
    }
    if value.len() != 2 * N { return Err(E::Arguments); }
    let mut out = [0; N];
    for (slot, pair) in out.iter_mut().zip(value.as_bytes().chunks_exact(2)) {
        *slot = blackchpok_nibble(pair[0])? * 16 + blackchpok_nibble(pair[1])?;
    }
    Ok(out)
}


fn blackchpok_number(value: &str) -> Result<u64, BlackChpokProcessError> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0')) {
        return Err(BlackChpokProcessError::Arguments);
    }
    value.parse().map_err(|_| BlackChpokProcessError::Arguments)
}

/// Explicit segmented Chain service. The existing canonical verifier,
/// independent anchor and native role lease remain the authority.
/// No validator, signer, network listener or implicit initialization.
pub fn blackchpok_native_segmented_service_with(args:&[OsString],
    control:BlackChpokServiceControl<'_>,check_only:bool,
    serve:impl FnOnce(&BlackChpokVerifiedSegmentSource<'_>,[u8;48],BlackChpokServiceControl<'_>)->io::Result<()>
    )->io::Result<()>{
    use blackchpok_crypto::{blackchpok_storage_lease::{
        blackchpok_adaptive_archive::{BlackChpokChainAdaptiveArchive,BlackChpokAdaptiveHead,BLACKCHPOK_SEGMENT_WORK_BYTES},
        blackchpok_phase_block_store::BlackChpokPhaseBlockStore},
        blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit},
        blackchpok_host_storage::BlackChpokHostStorageLease};
    use io::ErrorKind as I;
    if !matches!(args.len(),12|15)||args[0]!="segmented-offline"||args[11]!="confirm-segmented-offline"
        ||(args.len()==15&&args[12]!="recover-target")||(check_only&&args.len()!=12){return Err(I::InvalidInput.into());}
    let _role=BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::Chain)?;
    let number=|i:usize|blackchpok_number(args[i].to_str().ok_or(I::InvalidInput)?).map_err(|_|I::InvalidInput);
    let hash=|i:usize|blackchpok_hex::<48>(args[i].to_str().ok_or(I::InvalidInput)?).map_err(|_|I::InvalidInput);
    let config=Path::new(&args[1]);let root=Path::new(&args[3]);let anchor=Path::new(&args[4]);
    blackchpok_explorer_cache::blackchpok_check_paths(root,anchor,config,config)?;
    blackchpok_explorer_cache::blackchpok_check_paths(anchor,root,config,config)?;
    for path in [root,anchor]{std::fs::symlink_metadata(path.join("blackchpok_storage.lock"))?;}
    let budget=number(5)?;let reserve=number(6)?;
    if budget==0||reserve==0{return Err(I::InvalidInput.into());}
    let pin=hash(2)?;
    let expected=BlackChpokAdaptiveHead{revision:number(7)?,floor:BlackChpokPhaseArchiveFloor{
        height:number(8)?,record_digest:hash(9)?},digest:hash(10)?};
    let bytes=blackchpok_read_file(config,BLACKCHPOK_BOOTSTRAP_MAX).map_err(|_|I::InvalidData)?;
    let genesis=blackchpok_role_genesis(&bytes,pin).map_err(|_|I::InvalidData)?;
    let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|I::InvalidData)?;
    let gate=BlackChpokResourceGate::blackchpok_new(
        BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES+32*1024*1024,slots:2},
        BlackChpokResourceLimit{bytes:32*1024*1024,slots:1}).map_err(|_|I::InvalidData)?;
    gate.blackchpok_configure_optional(true).map_err(|_|I::PermissionDenied)?;
    if control.blackchpok_stop_requested(){return Ok(());}
    // Hold the shared maintenance slot only during admission/recovery,
    // not during idle retained service. The role and archive leases stay.
    let admission=BlackChpokHostStorageLease::blackchpok_claim()?;
    // Cancellation remains cooperative. Do not begin a new recovery
    // after STOP while admission was being prepared or the slot acquired.
    if control.blackchpok_stop_requested(){return Ok(());}
    let archive=if args.len()==15{
        let target=BlackChpokPhaseArchiveFloor{height:number(13)?,record_digest:hash(14)?};
        BlackChpokChainAdaptiveArchive::blackchpok_canonical_recover(root,anchor,
            blackchpok_role_genesis(&bytes,pin).map_err(|_|I::InvalidData)?,budget,reserve,expected,target,&gate)
            .map_err(|_|I::InvalidData)?
    }else{
        BlackChpokChainAdaptiveArchive::blackchpok_open(root,anchor,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial),budget,expected,&gate)
            .map_err(|_|I::InvalidData)?
    };
    let source=archive.blackchpok_verified_source(genesis,&gate).map_err(|_|I::InvalidData)?;
    drop(admission);
    if check_only{return source.blackchpok_verify_retained_tail().map_err(|_|I::InvalidData.into());}
    serve(&source,pin,control)
}

fn blackchpok_new_output_path(path:&Path,roots:&[&Path])->io::Result<PathBuf>{
    use io::ErrorKind as E;
    if !path.is_absolute(){return Err(E::InvalidInput.into());}
    let name=path.file_name().ok_or(E::InvalidInput)?;
    let parent=path.parent().ok_or(E::InvalidInput)?.canonicalize()?;
    let output=parent.join(name);
    match fs::symlink_metadata(&output){
        Ok(_)=>return Err(E::AlreadyExists.into()),
        Err(error) if error.kind()==E::NotFound=>{},
        Err(error)=>return Err(error),
    }
    for root in roots{
        let canonical=root.canonicalize()?;
        if output.starts_with(&canonical)||canonical.starts_with(&output){
            return Err(E::InvalidInput.into());
        }
    }
    Ok(output)
}

/// Export one independently pinned successor as a bounded, authenticated
/// offline envelope. The source rechecks its retained tail before every
/// frame; the output is create-new and never overwrites an existing file.
pub fn blackchpok_native_export_history_file(
    args:&[OsString],prior_height:&str,prior_digest:&str,output_path:&Path,
    control:BlackChpokServiceControl<'_>,
)->io::Result<()>{
    use io::ErrorKind as E;
    if args.len()!=12||args[0]!="segmented-offline"||args[11]!="confirm-segmented-offline"{
        return Err(E::InvalidInput.into());
    }
    let prior=BlackChpokPhaseArchiveFloor{
        height:blackchpok_number(prior_height).map_err(|_|E::InvalidInput)?,
        record_digest:blackchpok_hex(prior_digest).map_err(|_|E::InvalidInput)?};
    let target=BlackChpokPhaseArchiveFloor{
        height:blackchpok_number(args[8].to_str().ok_or(E::InvalidInput)?).map_err(|_|E::InvalidInput)?,
        record_digest:blackchpok_hex(args[9].to_str().ok_or(E::InvalidInput)?).map_err(|_|E::InvalidInput)?};
    if prior.height.checked_add(1)!=Some(target.height){return Err(E::InvalidInput.into());}
    let output=blackchpok_new_output_path(output_path,&[
        Path::new(&args[1]),Path::new(&args[3]),Path::new(&args[4])])?;
    blackchpok_native_segmented_service_with(args,control,false,|source,pin,control|{
        if control.blackchpok_stop_requested(){return Ok(());}
        let request=BlackChpokHistoryRequest::blackchpok_new(pin,prior,target)?;
        let mut envelope=Vec::new();
        request.blackchpok_write_segmented(&mut envelope,source)?;
        if envelope.len()>BLACKCHPOK_PUBLIC_MAX_BYTES+4096{return Err(E::InvalidData.into());}
        let mut file=OpenOptions::new().write(true).create_new(true).open(&output)?;
        file.write_all(&envelope)?;
        file.sync_all()?;
        #[cfg(unix)]
        File::open(output.parent().ok_or(E::InvalidInput)?)?.sync_all()?;
        Ok(())
    })
}

/// Import a pre-staged authenticated successor through the same native
/// resume/replay fence as the TLS transport. The file path is host-selected;
/// its envelope must match the exact local config, predecessor and target.
pub fn blackchpok_native_resume_file_with(
    args:&[OsString],proof_path:&Path,control:BlackChpokServiceControl<'_>,
    serve:impl FnOnce(BlackChpokRetainedRole<'_>,&mut BlackChpokHistorySync,
        &mut BlackChpokHistoryRetention,[u8;48],BlackChpokServiceControl<'_>)->io::Result<()>,
)->io::Result<()>{
    use io::ErrorKind as E;
    let max=BLACKCHPOK_PUBLIC_MAX_BYTES+4096;
    if args.len()!=17||args[14]!="resume-target"||!proof_path.is_absolute(){
        return Err(E::InvalidInput.into());
    }
    let metadata=fs::symlink_metadata(proof_path)?;
    if !metadata.is_file()||metadata.file_type().is_symlink()||metadata.len()>max as u64{
        return Err(E::InvalidInput.into());
    }
    let archive=Path::new(&args[3]);let anchor=Path::new(&args[4]);
    blackchpok_explorer_cache::blackchpok_check_paths(proof_path,archive,anchor,Path::new(&args[1]))?;
    blackchpok_explorer_cache::blackchpok_check_paths(proof_path,archive,anchor,Path::new(&args[7]))?;
    blackchpok_explorer_cache::blackchpok_check_paths(proof_path,archive,anchor,Path::new(&args[10]))?;
    blackchpok_explorer_cache::blackchpok_check_paths(proof_path,archive,anchor,Path::new(&args[12]))?;
    // Shared recovery can reopen a completed transition without fetching.
    // A one-shot file command must never start a service on an unused proof.
    let consumed=std::cell::Cell::new(false);
    blackchpok_native_resume_service_with(args,control,|request,_attempt|{
        let bytes=blackchpok_read_file(proof_path,max).map_err(|_|E::InvalidData)?;
        let mut input=bytes.as_slice();
        let bundles=request.blackchpok_read_local_response(&mut input)?;
        if bundles.len()!=1{return Err(E::InvalidData.into());}
        consumed.set(true);
        Ok(bytes)
    },|role,sync,retention,config,control|{
        if !consumed.get(){return Err(E::AlreadyExists.into());}
        serve(role,sync,retention,config,control)
    })
}

fn blackchpok_serve_native_retained_idle(
    role:BlackChpokRetainedRole<'_>,sync:&mut BlackChpokHistorySync,
    retention:&mut BlackChpokHistoryRetention,control:BlackChpokServiceControl<'_>,
)->io::Result<()>{
    role.blackchpok_serve_managed(sync,retention,control,std::time::Duration::from_secs(1),1,
        |_,_|Ok(None),|_,_|Err(io::ErrorKind::Unsupported.into()),|_,_,_|Ok(()))
}

/// Installed Light Node service path for a one-shot authenticated file
/// resume followed by the existing retained-only managed service.
pub fn blackchpok_native_resume_file_service(
    args:&[OsString],proof_path:&Path,control:BlackChpokServiceControl<'_>,
)->io::Result<()>{
    blackchpok_native_resume_file_with(args,proof_path,control,
        |role,sync,retention,_,control|
            blackchpok_serve_native_retained_idle(role,sync,retention,control))
}

/// Explicit retained-only native service admission. No network endpoint
/// until the existing transport approval gate is satisfied. This is the
/// same direct retained-role engine and managed loop, not a second
/// synchronization implementation or a fake online readiness report.
pub fn blackchpok_native_retained_service_with(args:&[OsString],
    control:BlackChpokServiceControl<'_>,check_only:bool,
    serve:impl FnOnce(BlackChpokRetainedRole<'_>,&mut BlackChpokHistorySync,&mut BlackChpokHistoryRetention,
        [u8;48],BlackChpokServiceControl<'_>)->io::Result<()>
    )->io::Result<()>{
    blackchpok_native_retained_service_inner(args,control,check_only,None,serve)
}

/// Explicit authenticated pre-publication resume. Offline service
/// entrypoints cannot select this mode. The host must already own the
/// exact independent target and peer admission; the supplied exchange
/// can read proof bytes only. Existing canonical replay and separate
/// retention journals decide whether a mutation is still necessary.
pub fn blackchpok_native_resume_service_with(args:&[OsString],
    control:BlackChpokServiceControl<'_>,
    mut exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
    serve:impl FnOnce(BlackChpokRetainedRole<'_>,&mut BlackChpokHistorySync,&mut BlackChpokHistoryRetention,
        [u8;48],BlackChpokServiceControl<'_>)->io::Result<()>
    )->io::Result<()>{
    if args.len()!=17||args[14]!="resume-target"{return Err(io::ErrorKind::InvalidInput.into());}
    blackchpok_native_retained_service_inner(args,control,false,Some(&mut exchange),serve)
}
fn blackchpok_native_retained_service_inner(args:&[OsString],
    control:BlackChpokServiceControl<'_>,check_only:bool,
    mut resume:Option<&mut dyn FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>>,
    serve:impl FnOnce(BlackChpokRetainedRole<'_>,&mut BlackChpokHistorySync,&mut BlackChpokHistoryRetention,
        [u8;48],BlackChpokServiceControl<'_>)->io::Result<()>
    )->io::Result<()>{
    use blackchpok_crypto::blackchpok_storage_lease::{blackchpok_phase_block_store::BlackChpokPhaseBlockStore,
        blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt};
    use io::ErrorKind as I;
    if !matches!(args.len(),14|17)||args[0]!="retained-offline"||args[13]!="confirm-retained-offline"
        ||(args.len()==17&&args[14]!=if resume.is_some(){"resume-target"}else{"recover-target"})
        ||(check_only&&args.len()!=14)||(resume.is_some()&&args.len()!=17){
        return Err(I::InvalidInput.into());
    }
    let _role=BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::LightNode)?;
    let text=|index:usize|args[index].to_str().ok_or(I::InvalidInput);
    let hash=blackchpok_hex::<48>(text(2)?).map_err(|_|I::InvalidInput)?;
    let floor=BlackChpokPhaseArchiveFloor{
        height:blackchpok_number(text(5)?).map_err(|_|I::InvalidInput)?,
        record_digest:blackchpok_hex(text(6)?).map_err(|_|I::InvalidInput)?};
    let native_profile=blackchpok_hex::<48>(text(8)?).map_err(|_|I::InvalidInput)?;
    let receipt=BlackChpokHistoryReceipt{revision:blackchpok_number(text(9)?).map_err(|_|I::InvalidInput)?,floor};
    let host_profile=blackchpok_hex::<48>(text(11)?).map_err(|_|I::InvalidInput)?;
    if native_profile==host_profile{return Err(I::PermissionDenied.into());}
    let config=Path::new(&args[1]);let archive=Path::new(&args[3]);let anchor=Path::new(&args[4]);
    let native=Path::new(&args[7]);let host=Path::new(&args[10]);let cache=Path::new(&args[12]);
    blackchpok_explorer_cache::blackchpok_check_paths(host,archive,anchor,config)?;
    blackchpok_explorer_cache::blackchpok_check_paths(native,archive,anchor,host)?;
    blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,host)?;
    blackchpok_explorer_cache::blackchpok_check_paths(native,archive,anchor,config)?;
    blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,config)?;
    blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,native)?;
    let bytes=blackchpok_read_file(config,BLACKCHPOK_BOOTSTRAP_MAX).map_err(|_|I::InvalidData)?;
    let genesis=blackchpok_role_genesis(&bytes,hash).map_err(|_|I::InvalidData)?;
    let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|I::InvalidData)?;
    // Stop before opening authority stores or beginning explicit recovery.
    // Once a recovery mutation starts, the existing completion fence owns it.
    if control.blackchpok_stop_requested(){return Ok(());}
    let (role,mut sync,mut retention)=if args.len()==17{
        let target=BlackChpokPhaseArchiveFloor{
            height:blackchpok_number(text(15)?).map_err(|_|I::InvalidInput)?,
            record_digest:blackchpok_hex(text(16)?).map_err(|_|I::InvalidInput)?};
        if let Some(exchange)=resume.take(){
            let stop=control.blackchpok_stop_flag();
            BlackChpokRetainedRole::blackchpok_resume_direct(config,archive,anchor,native,Some(cache),
                hash,native_profile,host,host_profile,genesis,receipt,target,true,
                |request,attempt|{
                    use std::sync::atomic::Ordering;
                    if stop.load(Ordering::Acquire){return Err(I::Interrupted.into());}
                    let bytes=exchange(request,attempt)?;
                    if stop.load(Ordering::Acquire){return Err(I::Interrupted.into());}
                    Ok(bytes)
                })?
        }else{
            BlackChpokRetainedRole::blackchpok_recover_direct(config,archive,anchor,native,Some(cache),
                hash,native_profile,host,host_profile,genesis,receipt,target,true)?
        }
    }else{
        let retention=BlackChpokHistoryRetention::blackchpok_claim(host,archive,anchor,hash,host_profile,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial),receipt).map_err(|_|I::PermissionDenied)?;
        let role=BlackChpokRetainedRole::blackchpok_open_direct(config,archive,anchor,native,Some(cache),
            hash,native_profile,genesis,&retention,true)?;
        (role,BlackChpokHistorySync::blackchpok_new(hash,floor)?,retention)
    };
    if check_only{return role.blackchpok_verify_direct_readiness(&retention);}
    serve(role,&mut sync,&mut retention,hash,control)
}


/// Installed Chain host adapter: the same native role admission and
/// retained canonical source, served only over an authenticated loopback
/// TLS channel. The identity is backed by the OS key vault; peer pin and
/// authorization remain independently provisioned by the trusted host.
pub fn blackchpok_native_segmented_tls_service_with(
    args:&[OsString],
    control:BlackChpokServiceControl<'_>,
    check_only:bool,
    listener:std::net::TcpListener,
    allowed:&[BlackChpokHistoryRequest],
    identity:&crate::blackchpok_tls_identity::BlackChpokTlsIdentity,
    peer:Vec<u8>,
    authorized:&dyn Fn()->bool,
)->io::Result<()>{
    blackchpok_native_segmented_service_with(args,control,check_only,|source,_,control|
        crate::blackchpok_history_transport::blackchpok_serve_segmented_loopback(
            listener,source,allowed,identity.blackchpok_certified_key(),peer,control,authorized))
}

/// Clean installed Light Node host adapter. Unlike the explicit resume
/// path this cannot initiate recovery. The trusted service host supplies
/// an already independently admitted OS-vault identity and exact plan.
/// Native role admission, exclusive leases and canonical replay are shared.
pub fn blackchpok_native_retained_tls_service_with(
    args:&[OsString],
    endpoint:std::net::SocketAddr,
    identity:&crate::blackchpok_tls_identity::BlackChpokTlsIdentity,
    peer:Vec<u8>,
    control:BlackChpokServiceControl<'_>,
    poll:std::time::Duration,
    max_steps:usize,
    authorized:&dyn Fn()->bool,
    select:impl FnMut(crate::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt,
        crate::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity)
        ->io::Result<Option<Vec<crate::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity>>>,
    publish:impl FnMut(crate::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt,
        crate::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>,
)->io::Result<()>{
    crate::blackchpok_history_transport::blackchpok_start_retained_loopback(
        args,endpoint,identity.blackchpok_certified_key(),peer,control,poll,max_steps,authorized,select,publish)
}

/// Installed Light Node host adapter: exact native resume/replay followed
/// by the existing managed retained service, with the same OS-vault TLS
/// identity and explicit loopback endpoint. No network/head authority is
/// inferred from peer data.
pub fn blackchpok_native_resume_tls_service_with(
    args:&[OsString],
    endpoint:std::net::SocketAddr,
    identity:&crate::blackchpok_tls_identity::BlackChpokTlsIdentity,
    peer:Vec<u8>,
    control:BlackChpokServiceControl<'_>,
    poll:std::time::Duration,
    max_steps:usize,
    authorized:&dyn Fn()->bool,
    select:impl FnMut(crate::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt,
        crate::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity)
        ->io::Result<Option<Vec<crate::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity>>>,
    publish:impl FnMut(crate::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt,
        crate::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>,
)->io::Result<()>{
    crate::blackchpok_history_transport::blackchpok_resume_retained_loopback(
        args,endpoint,identity.blackchpok_certified_key(),peer,control,poll,max_steps,authorized,select,publish)
}

pub fn blackchpok_native_segmented_service(args:&[OsString],control:BlackChpokServiceControl<'_>,
    check_only:bool)->io::Result<()>{
    blackchpok_native_segmented_service_with(args,control,check_only,|source,_,control|
        blackchpok_serve_retained_idle(control,std::time::Duration::from_secs(30),||
            source.blackchpok_verify_retained_tail().map_err(|_|io::ErrorKind::InvalidData.into())))
}
pub fn blackchpok_native_retained_service(args:&[OsString],control:BlackChpokServiceControl<'_>,
    check_only:bool)->io::Result<()>{
    blackchpok_native_retained_service_with(args,control,check_only,|role,sync,retention,_,control|
        blackchpok_serve_native_retained_idle(role,sync,retention,control))
}

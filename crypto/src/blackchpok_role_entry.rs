//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-ROLE-ENTRY; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: separate product-named, explicitly gated offline review entrypoints.
//! INVARIANT: native host lease before touching stores, no production activation.
//! HANDOFF: docs/blackchpok_handoff.md
#[path = "blackchpok_review_bootstrap.rs"]
mod blackchpok_review_bootstrap;
#[path = "blackchpok_archive_command.rs"]
mod blackchpok_archive_command;

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../src/blackchpok_host_lease.rs"]
mod blackchpok_host_lease;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "../../src/blackchpok_unix_host_lease.rs"]
mod blackchpok_host_lease;

pub(crate) use blackchpok_archive_command::BlackChpokArchiveRole;

pub(crate) fn blackchpok_entry(role: BlackChpokArchiveRole) -> std::process::ExitCode {
    use std::{ffi::OsStr, process::ExitCode};
    // Longest review command: review + 17 arguments. Read one extra
    // argument to detect overflow, never silently truncate a request.
    const BLACKCHPOK_ROLE_MAX_ARGS:usize=19;
    let args: Vec<_> = std::env::args_os().skip(1).take(BLACKCHPOK_ROLE_MAX_ARGS+1).collect();
    if args.len()>BLACKCHPOK_ROLE_MAX_ARGS {
        eprintln!("BLACKCHPOK_REVIEW_ERROR_V1 2");
        return ExitCode::from(2);
    }
    // Compile-time product metadata only. Never acquire a service lease,
    // touch storage, start another role or treat this text as admission.
    if args.len()==1&&args[0]=="--version"{
        let name=match role{
            BlackChpokArchiveRole::Chain=>"BlackChpok Chain",
            BlackChpokArchiveRole::LightNode=>"BlackChpok Light Node",
            BlackChpokArchiveRole::Review=>return ExitCode::from(2),
        };
        println!("{name} {}",env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    // One-shot Chain export creates a single authenticated successor
    // envelope from the retained canonical source. The Light Node verifies
    // it against its independent local predecessor before any mutation.
    #[cfg(any(windows,target_os="linux",target_os="macos"))]
    if role==BlackChpokArchiveRole::Chain&&args.first().is_some_and(|arg|arg=="export-history"){
        use blackchpok_crypto::blackchpok_native_role_service::blackchpok_native_export_history_file;
        use blackchpok_crypto::blackchpok_service_control::BlackChpokServiceControl;
        if args.len()!=15{
            eprintln!("BLACKCHPOK_HISTORY_EXPORT_ERROR_V1 2");
            return ExitCode::from(2);
        }
        let mut chain_args=Vec::with_capacity(12);
        chain_args.push(std::ffi::OsString::from("segmented-offline"));
        chain_args.extend_from_slice(&args[1..12]);
        let prior_height=match args[12].to_str(){Some(value)=>value,None=>{
            eprintln!("BLACKCHPOK_HISTORY_EXPORT_ERROR_V1 2");return ExitCode::from(2);
        }};
        let prior_digest=match args[13].to_str(){Some(value)=>value,None=>{
            eprintln!("BLACKCHPOK_HISTORY_EXPORT_ERROR_V1 2");return ExitCode::from(2);
        }};
        let stop=std::sync::atomic::AtomicBool::new(false);
        let mut ready=||std::io::Result::<()>::Ok(());
        let control=BlackChpokServiceControl::blackchpok_from_host(&stop,&mut ready);
        if blackchpok_native_export_history_file(&chain_args,prior_height,prior_digest,
            std::path::Path::new(&args[14]),control).is_ok(){
            println!("BLACKCHPOK_HISTORY_ENVELOPE_EXPORTED_V1");
            return ExitCode::SUCCESS;
        }
        eprintln!("BLACKCHPOK_HISTORY_EXPORT_ERROR_V1 7");
        return ExitCode::from(7);
    }
    // Explicit service admission runs inside native SCM/Unix control,
    // taking the real role lease inside that entrypoint, not spawning a
    // second Light Node or pretending that review IPC is a network.
    #[cfg(any(windows,target_os="linux",target_os="macos"))]
    if args.first().is_some_and(|arg|arg=="service"||arg=="service-check"){
        let check_only=args[0]=="service-check";
        use blackchpok_crypto::blackchpok_service_control::{blackchpok_run_system_service,BlackChpokSystemRole};
        use blackchpok_crypto::blackchpok_native_role_service::{
            blackchpok_native_segmented_service,blackchpok_native_retained_service,
            blackchpok_native_resume_file_service};
        let system=match role{
            BlackChpokArchiveRole::LightNode
                if (args.len()==15&&args[1]=="retained-offline"&&args[14]=="confirm-retained-offline")
                ||(args.len()==18&&args[1]=="retained-offline"&&args[14]=="confirm-retained-offline"&&args[15]=="recover-target")
                ||(args.len()==19&&args[1]=="retained-offline"&&args[14]=="confirm-retained-offline"&&args[15]=="resume-target")=>
                BlackChpokSystemRole::LightNode,
            BlackChpokArchiveRole::Chain if matches!(args.len(),13|16)
                &&args[1]=="segmented-offline"&&args[12]=="confirm-segmented-offline"
                &&(args.len()==13||args[13]=="recover-target")=>
                BlackChpokSystemRole::Chain,
            _=>{eprintln!("BLACKCHPOK_SERVICE_ERROR_V1 2");return ExitCode::from(2);}
        };
        // A preflight is a bounded one-shot local admission, never an
        // SCM dispatcher, recovery request, readiness signal or service start.
        if check_only&&match system{BlackChpokSystemRole::Chain=>args.len()!=13,BlackChpokSystemRole::LightNode=>args.len()!=15}{
            eprintln!("BLACKCHPOK_SERVICE_ERROR_V1 2");return ExitCode::from(2);
        }
        let work=move|control:blackchpok_crypto::blackchpok_service_control::BlackChpokServiceControl<'_>|{
            match system{
                BlackChpokSystemRole::Chain=>blackchpok_native_segmented_service(&args[1..],control,check_only),
                BlackChpokSystemRole::LightNode=>{
                    if args.len()==19{
                        blackchpok_native_resume_file_service(&args[1..18],std::path::Path::new(&args[18]),control)
                    }else{
                        blackchpok_native_retained_service(&args[1..],control,check_only)
                    }
                },
            }
        };
        let result=if check_only{
            let stop=std::sync::atomic::AtomicBool::new(false);
            let mut forbidden_ready=||Err(std::io::ErrorKind::PermissionDenied.into());
            work(blackchpok_crypto::blackchpok_service_control::BlackChpokServiceControl::blackchpok_from_host(&stop,&mut forbidden_ready))
        }else{blackchpok_run_system_service(system,work)};
        if check_only&&result.is_ok(){
            let name=match system{BlackChpokSystemRole::Chain=>"chain",BlackChpokSystemRole::LightNode=>"light-node"};
            println!("BLACKCHPOK_SERVICE_CHECK_V1 {name} retained-only");
        }
        if result.is_ok(){return ExitCode::SUCCESS;}
        eprintln!("BLACKCHPOK_SERVICE_ERROR_V1 7");return ExitCode::from(7);
    }
    // No implicit initialization, unlocking, network or production mode.
    if args.first().map(|arg| arg.as_os_str()) != Some(OsStr::new("review")) {
        eprintln!("BLACKCHPOK_REVIEW_ERROR_V1 2");
        return ExitCode::from(2);
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        use blackchpok_host_lease::{BlackChpokHostLease, BlackChpokHostRole};
        let host = match role {
            BlackChpokArchiveRole::Chain => BlackChpokHostRole::Chain,
            BlackChpokArchiveRole::LightNode => BlackChpokHostRole::LightNode,
            BlackChpokArchiveRole::Review => return ExitCode::from(2),
        };
        let _lease = match BlackChpokHostLease::blackchpok_claim(host) {
            Ok(lease) => lease,
            Err(error) => {
                // Contention is not permission failure or an unsupported host.
                let code = if matches!(error.kind(), std::io::ErrorKind::AlreadyExists
                    | std::io::ErrorKind::WouldBlock) { 6 } else { 7 };
                eprintln!("BLACKCHPOK_REVIEW_ERROR_V1 {code}");
                return ExitCode::from(code);
            }
        };
        // A shared optional slot spans cooperating Chain maintenance and
        // native Device Service writes. Primary role startup never needs it.
        let _optional=if role==BlackChpokArchiveRole::Chain&&args.get(1).and_then(|a|a.to_str())
            .is_some_and(|s|s.starts_with("adaptive-")||s.starts_with("segmented-")||matches!(s,"device-profile-provision-native"|"device-rotate-native"|"device-rotation-resume")){
            match blackchpok_crypto::blackchpok_host_storage::BlackChpokHostStorageLease::blackchpok_claim(){
                Ok(lease)=>Some(lease),
                Err(error)=>{
                    let code=if matches!(error.kind(),std::io::ErrorKind::AlreadyExists|std::io::ErrorKind::WouldBlock){6}else{7};
                    eprintln!("BLACKCHPOK_REVIEW_ERROR_V1 {code}");
                    return ExitCode::from(code);
                }
            }
        }else{None};
        blackchpok_archive_command::blackchpok_main(&args[1..], role)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = role;
        eprintln!("BLACKCHPOK_REVIEW_ERROR_V1 7");
        ExitCode::from(7)
    }
}

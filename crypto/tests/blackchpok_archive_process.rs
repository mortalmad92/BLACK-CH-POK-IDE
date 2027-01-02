//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ARCHIVE-PROCESS-TEST; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: spawn the independent native review executable with public-only inputs.
//! BOUNDARY: ephemeral synthetic roots and keys; no live network or issuance.
//! HANDOFF: docs/blackchpok_handoff.md
#![cfg(feature = "chain-admission")]
#![deny(unsafe_code)]

#[path = "support/blackchpok_archive_child.rs"]
mod blackchpok_archive_child;
use blackchpok_archive_child::{blackchpok_config, blackchpok_hex, blackchpok_head,
    blackchpok_success, blackchpok_failure};
use std::{ffi::OsString, path::{Path, PathBuf}, process::Output,
    sync::atomic::{AtomicUsize, Ordering}};
use aws_lc_rs::{digest::{digest, SHA384}, signature::{KeyPair, PqdsaKeyPair, ML_DSA_65_SIGNING}};
use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokExecutionRequest, BlackChpokLedgerLimits,
    BlackChpokOperation, BlackChpokSupplyPolicy, blackchpok_chain_admission::{
        blackchpok_review_envelope, blackchpok_review_message,
    }};
use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_consensus_quorum::{BlackChpokCommitVote, BlackChpokValidator, BlackChpokValidatorSet},
    blackchpok_consensus_phases::{BlackChpokPhaseContext, BlackChpokPhaseValue,
        BlackChpokPhaseVotes, BlackChpokVotePhase},
    blackchpok_public_archive::{BlackChpokPublicBundle, BlackChpokPublicObserver},
    blackchpok_review_block::{BlackChpokReviewBlocks, BlackChpokPhaseReview},
    blackchpok_storage_lease::blackchpok_phase_block_store::{
        BlackChpokPhaseArchiveFloor,
    },
};

static BLACKCHPOK_TEST_SEQ: AtomicUsize = AtomicUsize::new(0);
struct BlackChpokProcessDir(PathBuf);
impl BlackChpokProcessDir {
    fn blackchpok_new() -> Self {
        let base = std::env::temp_dir().canonicalize().unwrap();
        for _ in 0..128 {
            let n = BLACKCHPOK_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("blackchpok_archive_process_{}_{n}", std::process::id()));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Synthetic directory: {error}"),
            }
        }
        panic!("Synthetic directory exhausted")
    }
}
impl Drop for BlackChpokProcessDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

// Read the actual readiness acknowledgement from the owned child pipe,
// not a sleep, file-existence observation or an unrelated process's PID.
#[cfg(any(target_os="linux",target_os="macos"))]
fn blackchpok_wait_service_ready(child:&mut std::process::Child,role:&str){
    use std::io::Read;
    let mut stdout=child.stdout.take().expect("piped service stdout");
    let (tx,rx)=std::sync::mpsc::sync_channel(1);
    let reader=std::thread::spawn(move||{
        let mut line=Vec::new();
        for _ in 0..128{
            let mut byte=[0;1];
            if stdout.read_exact(&mut byte).is_err(){break;}
            line.push(byte[0]);
            if byte[0]==b'\n'{break;}
        }
        let _=tx.send(line);
    });
    let expected=format!("BLACKCHPOK_SERVICE_READY_V1 {role} retained-only\n");
    let ready=rx.recv_timeout(std::time::Duration::from_secs(30)).is_ok_and(|line|line==expected.as_bytes());
    if !ready{let _=child.kill();let _=child.wait();}
    reader.join().unwrap();
    assert!(ready,"native service did not acknowledge verified readiness");
}
fn blackchpok_key() -> PqdsaKeyPair { PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap() }
fn blackchpok_public(key: &PqdsaKeyPair) -> [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] {
    key.public_key().as_ref().try_into().unwrap()
}
fn blackchpok_sign(key: &PqdsaKeyPair, message: &[u8]) -> [u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] {
    let mut signature = [0; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
    assert_eq!(key.sign(message, &mut signature).unwrap(), signature.len());
    signature
}
fn blackchpok_genesis(actor: &PqdsaKeyPair, keys: &[PqdsaKeyPair]) -> BlackChpokReviewBlocks {
    let members: Vec<_> = keys.iter().enumerate().map(|(i, key)| BlackChpokValidator {
        id: [(i + 1) as u8; 32], public: blackchpok_public(key),
    }).collect();
    BlackChpokReviewBlocks::blackchpok_new([9; 32], 8,
        BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 },
        &[([1; 32], blackchpok_public(actor))],
        BlackChpokValidatorSet::blackchpok_new([9; 32], 1, &members).unwrap(), [7; 48]).unwrap()
}
fn blackchpok_frame(actor: &PqdsaKeyPair, nonce: u64, operation: BlackChpokOperation) -> Vec<u8> {
    let request = BlackChpokExecutionRequest { network: [9; 32], actor: [1; 32], nonce, operation };
    let signature = blackchpok_sign(actor, &blackchpok_review_message(&request).unwrap());
    blackchpok_review_envelope(&request, &signature).unwrap()
}
fn blackchpok_certificate(blocks: &BlackChpokReviewBlocks, keys: &[PqdsaKeyPair],
    phase: BlackChpokVotePhase, value: BlackChpokPhaseValue) -> Vec<u8> {
    let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap();
    let message = context.blackchpok_message(value).unwrap();
    let mut votes = BlackChpokPhaseVotes::blackchpok_new(context);
    for (i, key) in keys.iter().take(3).enumerate() {
        votes.blackchpok_submit(value, BlackChpokCommitVote {
            index: i as u16, signature: blackchpok_sign(key, &message),
        }).unwrap();
    }
    votes.blackchpok_certificate(value).unwrap()
}

fn blackchpok_child(mode: &str, config: &Path, config_hash: &str, archive: &Path, anchor: &Path,
    floor: Option<BlackChpokPhaseArchiveFloor>, extra: &[OsString]) -> Output {
    blackchpok_archive_child::blackchpok_child(Path::new(env!("CARGO_BIN_EXE_blackchpok_archive_review")),
        mode, config, config_hash, archive, anchor, floor, extra, None)
}

fn blackchpok_pipe(config: &Path, config_hash: &str, archive: &Path, anchor: &Path,
    floor: BlackChpokPhaseArchiveFloor, bytes: &[u8]) -> Output {
    blackchpok_archive_child::blackchpok_child(Path::new(env!("CARGO_BIN_EXE_blackchpok_archive_review")),
        "ingest-stdin", config, config_hash, archive, anchor, Some(floor), &[], Some(bytes))
}

#[test]
fn blackchpok_independent_archive_process_verifies_two_blocks_and_restarts() {
    let root = BlackChpokProcessDir::blackchpok_new();
    let archive = root.0.join("archive");
    let anchor = root.0.join("anchor");
    let ref_archive = root.0.join("reference_archive");
    let ref_anchor = root.0.join("reference_anchor");
    for path in [&archive, &anchor, &ref_archive, &ref_anchor] {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(path).unwrap();
    }
    let actor = blackchpok_key();
    let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
    let config = root.0.join("public_genesis.bin");
    let bytes = blackchpok_config(&actor, &keys);
    let config_hash = blackchpok_hex(digest(&SHA384, &bytes).as_ref());
    std::fs::write(&config, &bytes).unwrap();
    let mut reference = BlackChpokPublicObserver::blackchpok_initialize(&ref_archive, &ref_anchor,
        blackchpok_genesis(&actor, &keys)).unwrap();
    let mut review = BlackChpokPhaseReview::blackchpok_new(blackchpok_genesis(&actor, &keys)).unwrap();
    let initial = reference.blackchpok_identity().unwrap();
    let initial_floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
    blackchpok_failure(blackchpok_child("initialize", &config, &"00".repeat(48), &archive, &anchor, None, &[]), 3);
    let wrong_config = root.0.join("noncanonical.bin");
    let mut trailing = bytes.clone();
    trailing.push(0);
    std::fs::write(&wrong_config, &trailing).unwrap();
    blackchpok_failure(blackchpok_child("initialize", &wrong_config,
        &blackchpok_hex(digest(&SHA384, &trailing).as_ref()), &archive, &anchor, None, &[]), 3);
    blackchpok_success(blackchpok_child("initialize", &config, &config_hash, &archive, &anchor, None, &[]),
        &blackchpok_head(initial));
    let asset = BlackChpokAssetId::Issued { creator: [1; 32], nonce: 0 };
    let frames = [
        blackchpok_frame(&actor, 0, BlackChpokOperation::CreateAsset { symbol: "TEST".into(),
            decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed }),
        blackchpok_frame(&actor, 1, BlackChpokOperation::Transfer { asset, recipient: [2; 32], amount: 30 }),
    ];
    let mut accepted = initial;
    for (index, frame) in frames.iter().enumerate() {
        let blocks = review.blackchpok_blocks();
        let proposal = blocks.blackchpok_propose(&[frame.as_slice()]).unwrap();
        let value = BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Prevote, value);
        let precommit = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Precommit, value);
        let bundle = BlackChpokPublicBundle { round: 0, proposal: &proposal, prevote: &prevote,
            precommit: &precommit }.blackchpok_encode().unwrap();
        let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
        let bad_path = root.0.join(format!("bad_{index}.bin"));
        let mut bad = bundle.clone();
        *bad.last_mut().unwrap() ^= 1;
        std::fs::write(&bad_path, bad).unwrap();
        blackchpok_failure(blackchpok_child("ingest", &config, &config_hash, &archive, &anchor,
            Some(floor), &[bad_path.into_os_string()]), 4);
        let path = root.0.join(format!("proof_{index}.bin"));
        std::fs::write(&path, &bundle).unwrap();
        accepted = reference.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal, 0, &prevote, &precommit).unwrap(), accepted.head);
        if index == 0 {
            blackchpok_success(blackchpok_child("ingest", &config, &config_hash, &archive, &anchor,
                Some(floor), &[path.clone().into_os_string()]), &blackchpok_head(accepted));
        } else {
            let mut trailing = bundle.clone();
            trailing.push(0);
            blackchpok_failure(blackchpok_pipe(&config, &config_hash, &archive, &anchor, floor, &trailing), 3);
            blackchpok_failure(blackchpok_pipe(&config, &config_hash, &archive, &anchor, floor,
                &bundle[..bundle.len() - 1]), 3);
            blackchpok_success(blackchpok_pipe(&config, &config_hash, &archive, &anchor, floor, &bundle),
                &blackchpok_head(accepted));
        }
        // Reopening with the now-current floor still rejects a replay.
        blackchpok_failure(blackchpok_child("ingest", &config, &config_hash, &archive, &anchor,
            Some(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted)),
            &[path.into_os_string()]), 4);
    }
    assert_eq!(accepted.head.height, 2);
    let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
    // Separate synthetic removable root and staged observer. No actual USB,
    // live signer, wallet secret or production state is accessed.
    use blackchpok_crypto::{blackchpok_storage_lease::blackchpok_device_manager::{
        BlackChpokDeviceGrant,BlackChpokDeviceSession,BlackChpokDeviceError},
        blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit,BlackChpokResourceLane}};
    let media=BlackChpokProcessDir::blackchpok_new();
    let stage=BlackChpokProcessDir::blackchpok_new();
    let stage_anchor=BlackChpokProcessDir::blackchpok_new();
    let quota=BlackChpokResourceGate::blackchpok_new(BlackChpokResourceLimit{bytes:128*1024*1024,slots:2},
        BlackChpokResourceLimit{bytes:32*1024*1024,slots:1}).unwrap();
    assert!(BlackChpokDeviceGrant::blackchpok_approve(&media.0,[7;48],initial_floor,[1;32],32*1024*1024,false).is_err());
    let mut grant=BlackChpokDeviceGrant::blackchpok_approve(&media.0,[7;48],initial_floor,[1;32],32*1024*1024,true).unwrap();
    let mut device=BlackChpokDeviceSession::blackchpok_enroll(&mut grant,32*1024*1024).unwrap();
    let first=reference.blackchpok_floor_at(1).unwrap();
    assert!(device.blackchpok_sync_next(&reference,initial_floor,first,&quota,32*1024*1024).is_err());
    quota.blackchpok_configure_optional(true).unwrap();
    assert_eq!(device.blackchpok_sync_next(&reference,initial_floor,first,&quota,0),Err(BlackChpokDeviceError::Budget));
    let copied=device.blackchpok_sync_next(&reference,initial_floor,first,&quota,32*1024*1024).unwrap();
    assert_eq!(copied.floor,first);
    assert_eq!(device.blackchpok_sync_next(&reference,initial_floor,first,&quota,32*1024*1024),Err(BlackChpokDeviceError::Conflict));
    device.blackchpok_disconnect();
    let mut device=BlackChpokDeviceSession::blackchpok_attach(&mut grant).unwrap();
    let priority=quota.blackchpok_reserve(BlackChpokResourceLane::Priority,1).unwrap();
    assert!(device.blackchpok_sync_next(&reference,first,floor,&quota,32*1024*1024).is_err());
    drop(priority);
    quota.blackchpok_configure_optional(true).unwrap();
    device.blackchpok_sync_next(&reference,first,floor,&quota,32*1024*1024).unwrap();
    let mut staging=BlackChpokPublicObserver::blackchpok_initialize(&stage.0,&stage_anchor.0,
        blackchpok_genesis(&actor,&keys)).unwrap();
    assert!(device.blackchpok_personal_balance(&staging,floor,asset).is_err());
    device.blackchpok_restore_next(&mut staging,first,&quota).unwrap();
    let record=media.0.join("blackchpok_review_0000000000000003.bin");
    let exact=std::fs::read(&record).unwrap();
    let mut damaged=exact.clone();*damaged.last_mut().unwrap()^=1;
    std::fs::write(&record,&damaged).unwrap();
    assert!(device.blackchpok_restore_next(&mut staging,floor,&quota).is_err());
    assert_eq!(staging.blackchpok_identity().unwrap().head.height,1);
    // Restore only this test-owned fixture; product never overwrites media.
    std::fs::write(&record,&exact).unwrap();
    device.blackchpok_restore_next(&mut staging,floor,&quota).unwrap();
    assert_eq!(device.blackchpok_personal_balance(&staging,floor,asset).unwrap().unwrap().amount,70);
    device.blackchpok_revoke();
    assert!(matches!(BlackChpokDeviceSession::blackchpok_attach(&mut grant),Err(BlackChpokDeviceError::Denied)));
    let mut wrong=BlackChpokDeviceGrant::blackchpok_approve(&media.0,[8;48],initial_floor,[1;32],32*1024*1024,true).unwrap();
    assert!(BlackChpokDeviceSession::blackchpok_attach(&mut wrong).is_err());
    // Public media mode uses a separate protected local registry, including
    // on filesystems with synthetic/nonprivate Unix permission modes.
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::{
        BlackChpokDeviceBinding,BlackChpokDeviceRegistry};
    let portable=BlackChpokProcessDir::blackchpok_new();
    let registry_root=BlackChpokProcessDir::blackchpok_new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&portable.0,std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let binding=BlackChpokDeviceBinding{id:[23;48],genesis:initial_floor,account:[2;32],
        budget:32*1024*1024,salt:[24;48]};
    let mut retained=None;
    let mut registry=BlackChpokDeviceRegistry::blackchpok_initialize(&registry_root.0,&binding,true,
        |head|{retained=Some(head);Ok(())}).unwrap();
    let enrolled=retained.unwrap();
    assert!(registry.blackchpok_select(&registry_root.0,&binding,true).is_err());
    assert!(registry.blackchpok_select(&portable.0,&binding,false).is_err());
    {
        let mut grant=registry.blackchpok_select(&portable.0,&binding,true).unwrap();
        assert!(grant.blackchpok_attach().is_err());
        assert_eq!(std::fs::read_dir(&portable.0).unwrap().count(),0);
        let mut device=grant.blackchpok_enroll(32*1024*1024).unwrap();
        device.blackchpok_sync_next(&reference,initial_floor,first,&quota,32*1024*1024).unwrap();
        device.blackchpok_prepare_eject().unwrap();
    }
    drop(registry);
    let mut registry=BlackChpokDeviceRegistry::blackchpok_open(&registry_root.0,&binding,enrolled).unwrap();
    let mut other=BlackChpokDeviceBinding{id:binding.id,genesis:binding.genesis,account:[1;32],
        budget:binding.budget,salt:binding.salt};
    assert!(registry.blackchpok_select(&portable.0,&other,true).is_err());
    other.account=binding.account;other.budget-=1;
    assert!(registry.blackchpok_select(&portable.0,&other,true).is_err());
    {
        let mut grant=registry.blackchpok_select(&portable.0,&binding,true).unwrap();
        let mut device=grant.blackchpok_attach().unwrap();
        let mut copy_floor=first;
        assert_eq!(device.blackchpok_sync_retained(&reference,first,floor,&quota,
            ||Ok(32*1024*1024),|receipt|{copy_floor=receipt.floor;Ok(())}).unwrap(),floor);
        assert_eq!(copy_floor,floor);
        let new_stage=BlackChpokProcessDir::blackchpok_new();
        let new_anchor=BlackChpokProcessDir::blackchpok_new();
        let mut offline=BlackChpokPublicObserver::blackchpok_initialize(&new_stage.0,&new_anchor.0,
            blackchpok_genesis(&actor,&keys)).unwrap();
        device.blackchpok_restore_next(&mut offline,first,&quota).unwrap();
        device.blackchpok_restore_next(&mut offline,floor,&quota).unwrap();
        assert_eq!(device.blackchpok_personal_balance(&offline,floor,asset).unwrap().unwrap().amount,30);
        device.blackchpok_prepare_eject().unwrap();
    }
    let revoked=registry.blackchpok_revoke(|head|{retained=Some(head);Ok(())}).unwrap();
    assert_eq!(retained,Some(revoked));
    drop(registry);
    assert!(BlackChpokDeviceRegistry::blackchpok_open(&registry_root.0,&binding,enrolled).is_err());
    let mut registry=BlackChpokDeviceRegistry::blackchpok_open(&registry_root.0,&binding,revoked).unwrap();
    assert!(registry.blackchpok_select(&portable.0,&binding,true).is_err());
    assert_eq!(std::fs::read_dir(&portable.0).unwrap().count(),3);
    // Independent operator key and protected policy/progress anchors.
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::blackchpok_device_service::{
        BlackChpokDeviceService,BlackChpokDeviceOperation as DeviceOp,BlackChpokDeviceOutcome as DeviceResult};
    let service_root=BlackChpokProcessDir::blackchpok_new();
    let policy_root=BlackChpokProcessDir::blackchpok_new();
    let progress_root=BlackChpokProcessDir::blackchpok_new();
    let service_media=BlackChpokProcessDir::blackchpok_new();
    let operator=blackchpok_key();
    let service_binding=||BlackChpokDeviceBinding{id:[41;48],genesis:initial_floor,account:[2;32],
        budget:32*1024*1024,salt:[42;48]};
    let roots=[service_root.0.as_path(),policy_root.0.as_path(),progress_root.0.as_path()];
    let mut service=BlackChpokDeviceService::blackchpok_initialize(roots,service_binding(),blackchpok_public(&operator),true).unwrap();
    let original=service.blackchpok_status().unwrap();
    assert_eq!(original.progress,initial_floor);
    assert!(service.blackchpok_prepare(DeviceOp::Enroll,Some(&policy_root.0),None).is_err());
    let message=service.blackchpok_prepare(DeviceOp::Enroll,Some(&service_media.0),None).unwrap();
    let valid=blackchpok_sign(&operator,&message);
    assert_eq!(service.blackchpok_execute(&blackchpok_sign(&actor,&message),None,&quota,32*1024*1024),Err(BlackChpokDeviceError::Denied));
    assert_eq!(service.blackchpok_execute(&valid,None,&quota,32*1024*1024),Err(BlackChpokDeviceError::Denied));
    assert_eq!(std::fs::read_dir(&service_media.0).unwrap().count(),0);
    let message=service.blackchpok_prepare(DeviceOp::Enroll,Some(&service_media.0),None).unwrap();
    assert_eq!(service.blackchpok_execute(&blackchpok_sign(&operator,&message),None,&quota,32*1024*1024).unwrap(),DeviceResult::Enrolled);
    // Persistent signed permission with concrete separate durable anchor.
    let reconnect_root=BlackChpokProcessDir::blackchpok_new();
    let reconnect_anchor=BlackChpokProcessDir::blackchpok_new();
    let approval=service.blackchpok_prepare_reconnect(&service_media.0,None,&reference,first).unwrap();
    let signature=blackchpok_sign(&operator,approval.blackchpok_message());
    assert!(service.blackchpok_open_anchored_reconnect(&reconnect_root.0,&reconnect_root.0,
        &service_media.0,None,original,first,
        blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::blackchpok_device_service::blackchpok_device_reconnect::BlackChpokReconnectHead{revision:1,digest:[1;48]}).is_err());
    let policy=service.blackchpok_commit_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,approval,&signature).unwrap();
    let head=policy.blackchpok_head().unwrap();
    drop(policy);drop(service);
    let mut service=BlackChpokDeviceService::blackchpok_open(roots,service_binding(),blackchpok_public(&operator),original).unwrap();
    let policy=service.blackchpok_open_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,
        &service_media.0,None,original,first,head).unwrap();
    assert_eq!(policy.blackchpok_head().unwrap(),head);
    drop(policy);
    assert_eq!(service.blackchpok_anchored_reconnect_status(&reconnect_root.0,&reconnect_anchor.0,head).unwrap(),head);
    assert!(service.blackchpok_open_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,
        &service_media.0,None,original,floor,head).is_err());
    assert!(service.blackchpok_revoke_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,head,false).is_err());
    let revoked=service.blackchpok_revoke_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,head,true).unwrap();
    assert_eq!(revoked.revision,2);
    assert_eq!(service.blackchpok_anchored_reconnect_status(&reconnect_root.0,&reconnect_anchor.0,head).unwrap(),revoked);
    assert_eq!(service.blackchpok_revoke_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,head,true).unwrap(),revoked);
    // Simulate rollback of ONLY the untrusted policy suffix; the trusted
    // independent revoked anchor still refuses old active policy.
    std::fs::remove_file(reconnect_root.0.join("blackchpok_review_0000000000000002.bin")).unwrap();
    assert!(service.blackchpok_anchored_reconnect_status(&reconnect_root.0,&reconnect_anchor.0,head).is_err());
    assert!(service.blackchpok_open_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,
        &service_media.0,None,original,first,head).is_err());
    assert!(service.blackchpok_revoke_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,head,true).is_err());
    assert_eq!(std::fs::read_dir(&service_media.0).unwrap().count(),1);
    // Signed, bounded volatile permission does not expose a private key
    // or write any history before the authorized worker is invoked.
    let permission=service.blackchpok_prepare(DeviceOp::AuthorizeSync(first),Some(&service_media.0),None).unwrap();
    let preview=service.blackchpok_pending_approval().unwrap();
    assert_eq!(preview.operation,DeviceOp::AuthorizeSync(first));
    assert_eq!(preview.budget,32*1024*1024);assert_eq!(preview.automatic_seconds,600);
    assert_eq!(service.blackchpok_execute(&blackchpok_sign(&actor,&permission),Some(&reference),&quota,0),
        Err(BlackChpokDeviceError::Denied));
    assert_eq!(service.blackchpok_auto_sync_next(&reference,&quota,0).unwrap(),None);
    let permission=service.blackchpok_prepare(DeviceOp::AuthorizeSync(first),Some(&service_media.0),None).unwrap();
    assert_eq!(service.blackchpok_execute(&blackchpok_sign(&operator,&permission),Some(&reference),&quota,0).unwrap(),
        DeviceResult::SyncAuthorized(first));
    service.blackchpok_stop_auto_sync();
    assert_eq!(service.blackchpok_auto_sync_next(&reference,&quota,0).unwrap(),None);
    assert_eq!(std::fs::read_dir(&service_media.0).unwrap().count(),1);
    // A complete candidate reached the media but the independent progress
    // anchor did not advance. Explicit signed recovery must not rewrite it.
    let exact=reference.blackchpok_export_range(initial_floor,first.height).unwrap().remove(0);
    let suffix=service_media.0.join("blackchpok_review_0000000000000002.bin");
    let mut torn=exact.clone();torn.pop();
    std::fs::write(&suffix,&torn).unwrap();
    let message=service.blackchpok_prepare(DeviceOp::Recover(first),Some(&service_media.0),None).unwrap();
    assert!(service.blackchpok_execute(&blackchpok_sign(&operator,&message),Some(&reference),&quota,0).is_err());
    assert_eq!(service.blackchpok_status().unwrap().progress,initial_floor);
    assert_eq!(std::fs::read(&suffix).unwrap(),torn);
    // Only the test fixture may replace the damaged candidate.
    std::fs::write(&suffix,&exact).unwrap();
    let reconnect_root=BlackChpokProcessDir::blackchpok_new();
    let reconnect_anchor=BlackChpokProcessDir::blackchpok_new();
    // Connect the existing segmented canonical history directly to the
    // same signed reconnect path. No duplicate per-block source store.
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_adaptive_archive::{
        BlackChpokChainAdaptiveArchive,BLACKCHPOK_SEGMENT_WORK_BYTES};
    let segment_root=BlackChpokProcessDir::blackchpok_new();
    let segment_anchor=BlackChpokProcessDir::blackchpok_new();
    let segment_gate=BlackChpokResourceGate::blackchpok_new(
        BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES+128*1024*1024,slots:3},
        BlackChpokResourceLimit{bytes:32*1024*1024,slots:1}).unwrap();
    segment_gate.blackchpok_configure_optional(true).unwrap();
    let mut segments=BlackChpokChainAdaptiveArchive::blackchpok_initialize(&segment_root.0,&segment_anchor.0,
        initial_floor,32*1024*1024,true).unwrap();
    let bundles=reference.blackchpok_export_range(initial_floor,floor.height).unwrap();
    segments.blackchpok_canonical_publish(blackchpok_genesis(&actor,&keys),floor,&bundles,&segment_gate,1).unwrap();
    let segment_head=segments.blackchpok_head().unwrap();drop(segments);
    let segments=BlackChpokChainAdaptiveArchive::blackchpok_open(&segment_root.0,&segment_anchor.0,
        initial_floor,32*1024*1024,segment_head,&segment_gate).unwrap();
    let view=segments.blackchpok_verified_source(blackchpok_genesis(&actor,&keys),&segment_gate).unwrap();
    assert_eq!(view.blackchpok_floor_at(first.height).unwrap(),first);
    assert_eq!(view.blackchpok_export_range(initial_floor,floor.height).unwrap(),bundles);
    assert!(view.blackchpok_export_range(BlackChpokPhaseArchiveFloor{height:0,record_digest:[7;48]},1).is_err());
    let approval=service.blackchpok_prepare_reconnect(&service_media.0,None,&view,first).unwrap();
    let signature=blackchpok_sign(&operator,approval.blackchpok_message());
    let policy=service.blackchpok_commit_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,approval,&signature).unwrap();
    let head=policy.blackchpok_head().unwrap();drop(policy);
    let mut policy=service.blackchpok_open_anchored_reconnect(&reconnect_root.0,&reconnect_anchor.0,
        &service_media.0,None,original,first,head).unwrap();
    assert_eq!(policy.blackchpok_tick(&mut service,&view,&segment_gate,0).unwrap(),Some(DeviceResult::Synced(first)));
    assert_eq!(policy.blackchpok_tick(&mut service,&view,&segment_gate,0).unwrap(),None);
    drop(policy);
    // Priority demand invalidates the live source as well as copy work.
    let priority=segment_gate.blackchpok_reserve(BlackChpokResourceLane::Priority,1).unwrap();
    assert!(view.blackchpok_export_range(first,floor.height).is_err());
    drop(priority);drop(view);
    assert_eq!(segments.blackchpok_head().unwrap(),segment_head);
    assert_eq!(std::fs::read_dir(&segment_root.0).unwrap().count(),2);
    assert_eq!(std::fs::read(&suffix).unwrap(),exact);
    // A malformed IPC reply consumes/cancels the prepared request.
    let mut challenge=Vec::new();
    assert!(service.blackchpok_exchange(DeviceOp::Sync(floor),Some(&service_media.0),None,
        &mut &b"invalid"[..],&mut challenge,Some(&reference),&quota,32*1024*1024).is_err());
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::blackchpok_device_service::blackchpok_device_ipc::{
        blackchpok_read_device_challenge,blackchpok_write_device_signature};
    let message=blackchpok_read_device_challenge(&mut challenge.as_slice()).unwrap();
    assert_eq!(service.blackchpok_execute(&blackchpok_sign(&operator,&message),Some(&reference),&quota,32*1024*1024),
        Err(BlackChpokDeviceError::Denied));
    // Separate synthetic pipe endpoints share only bounded test bytes.
    use std::{cell::RefCell,io::{Read,Write}};
    struct BlackChpokApprovalOutput<'a>{key:&'a PqdsaKeyPair,challenge:Vec<u8>,reply:&'a RefCell<std::io::Cursor<Vec<u8>>>}
    impl Write for BlackChpokApprovalOutput<'_>{
        fn write(&mut self,buf:&[u8])->std::io::Result<usize>{self.challenge.extend_from_slice(buf);Ok(buf.len())}
        fn flush(&mut self)->std::io::Result<()>{
            let msg=blackchpok_read_device_challenge(&mut self.challenge.as_slice()).unwrap();
            let mut reply=Vec::new();blackchpok_write_device_signature(&mut reply,&blackchpok_sign(self.key,&msg)).unwrap();
            *self.reply.borrow_mut()=std::io::Cursor::new(reply);Ok(())
        }
    }
    struct BlackChpokApprovalInput<'a>(&'a RefCell<std::io::Cursor<Vec<u8>>>);
    impl Read for BlackChpokApprovalInput<'_>{
        fn read(&mut self,buf:&mut [u8])->std::io::Result<usize>{self.0.borrow_mut().read(buf)}
    }
    let reply=RefCell::new(std::io::Cursor::new(Vec::new()));
    let mut input=BlackChpokApprovalInput(&reply);
    let mut output=BlackChpokApprovalOutput{key:&operator,challenge:Vec::new(),reply:&reply};
    assert_eq!(service.blackchpok_exchange_latest(&reference,&service_media.0,None,
        &mut input,&mut output,&quota,32*1024*1024).unwrap(),Some(DeviceResult::Synced(floor)));
    let mut no_output=Vec::new();
    assert_eq!(service.blackchpok_exchange_latest(&reference,&service_media.0,None,
        &mut &b""[..],&mut no_output,&quota,0).unwrap(),None);
    assert!(no_output.is_empty());
    let copied=service.blackchpok_status().unwrap();
    assert!(service.blackchpok_prepare_latest(&reference,&service_media.0,None).unwrap().is_none());
    // Actual OS anonymous pipe exchange using a separate test worker.
    // No production signer or device access.
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::blackchpok_device_service::blackchpok_device_ipc::blackchpok_device_pipe_pair;
    let (mut host,mut cabinet)=blackchpok_device_pipe_pair().unwrap();
    let pipe_signature=blackchpok_sign(&operator,b"fixture");
    std::thread::scope(|scope|{
        let worker=scope.spawn(move||{
            blackchpok_read_device_challenge(&mut cabinet.input).unwrap();
            blackchpok_write_device_signature(&mut cabinet.output,&pipe_signature).unwrap();
        });
        // Incorrect signature must be rejected, even over a real pipe.
        assert_eq!(service.blackchpok_exchange(DeviceOp::Revoke,None,None,&mut host.input,&mut host.output,None,&quota,0),
            Err(BlackChpokDeviceError::Denied));
        worker.join().unwrap();
    });
    assert_eq!(service.blackchpok_status().unwrap(),copied);
    assert_eq!(copied.progress,floor);
    drop(service);
    assert!(BlackChpokDeviceService::blackchpok_open(roots,service_binding(),blackchpok_public(&actor),copied).is_err());
    let mut service=BlackChpokDeviceService::blackchpok_open(roots,service_binding(),blackchpok_public(&operator),original).unwrap();
    assert_eq!(service.blackchpok_status().unwrap(),copied);
    assert_eq!(service.blackchpok_auto_sync_next(&reference,&quota,32*1024*1024).unwrap(),None);
    let pending=service.blackchpok_prepare(DeviceOp::Revoke,None,None).unwrap();
    service.blackchpok_cancel();
    assert_eq!(service.blackchpok_execute(&blackchpok_sign(&operator,&pending),None,&quota,0),Err(BlackChpokDeviceError::Denied));
    // Dual-authorized rotation to fresh immutable roots. Neither old nor
    // new secret is taken from a real OS vault in hosted CI.
    let new_profile=BlackChpokProcessDir::blackchpok_new();
    let new_registry=BlackChpokProcessDir::blackchpok_new();
    let new_policy=BlackChpokProcessDir::blackchpok_new();
    let new_progress=BlackChpokProcessDir::blackchpok_new();
    let new_operator=blackchpok_key();
    let new_roots=[new_registry.0.as_path(),new_policy.0.as_path(),new_progress.0.as_path()];
    assert!(service.blackchpok_prepare_rotation(&new_profile.0,new_roots,blackchpok_public(&operator)).is_err());
    assert!(service.blackchpok_prepare_rotation(&policy_root.0,new_roots,blackchpok_public(&new_operator)).is_err());
    let approval=service.blackchpok_prepare_rotation(&new_profile.0,new_roots,blackchpok_public(&new_operator)).unwrap();
    let old_sig=blackchpok_sign(&operator,approval.blackchpok_message());
    let wrong_sig=blackchpok_sign(&actor,approval.blackchpok_message());
    assert!(service.blackchpok_commit_rotation(approval,&old_sig,&wrong_sig,true).is_err());
    assert_eq!(service.blackchpok_status().unwrap(),copied);
    assert_eq!(std::fs::read_dir(&new_profile.0).unwrap().count(),0);
    let approval=service.blackchpok_prepare_rotation(&new_profile.0,new_roots,blackchpok_public(&new_operator)).unwrap();
    let old_sig=blackchpok_sign(&operator,approval.blackchpok_message());
    let new_sig=blackchpok_sign(&new_operator,approval.blackchpok_message());
    let receipt=service.blackchpok_commit_rotation(approval,&old_sig,&new_sig,true).unwrap();
    assert_eq!(receipt.predecessor.progress,copied.progress);
    assert_eq!(receipt.predecessor.registry.revision,2);
    assert_eq!(receipt.successor.status.progress,initial_floor);
    let new_bytes=std::fs::read(new_profile.0.join("blackchpok_review_0000000000000001.bin")).unwrap();
    assert_eq!(digest(&SHA384,&new_bytes).as_ref(),receipt.successor.digest);
    assert_eq!(std::fs::read_dir(&new_profile.0).unwrap().count(),3);
    let recovered=service.blackchpok_recover_rotation_receipt(&new_profile.0,new_roots,true).unwrap();
    assert_eq!(recovered.predecessor,receipt.predecessor);
    assert_eq!(recovered.successor.digest,receipt.successor.digest);
    assert_eq!(recovered.successor.status,receipt.successor.status);
    // The independent predecessor terminal digest now commits to the
    // complete dual-signed proof. Simulate loss of only the successor's
    // final initial CAS before first exposure, preserving its initial roots.
    let successor_cas=new_policy.0.join("blackchpok_review_0000000000000002.bin");
    let cas=std::fs::read(&successor_cas).unwrap();
    std::fs::remove_file(&successor_cas).unwrap();
    assert!(service.blackchpok_recover_rotation_receipt(&new_profile.0,new_roots,true).is_err());
    assert!(service.blackchpok_resume_rotation(&new_profile.0,new_roots,false).is_err());
    assert!(!successor_cas.exists());
    let resumed=service.blackchpok_resume_rotation(&new_profile.0,new_roots,true).unwrap();
    assert_eq!(resumed.predecessor,receipt.predecessor);
    assert_eq!(resumed.successor.digest,receipt.successor.digest);
    assert_eq!(std::fs::read(&successor_cas).unwrap(),cas);
    assert_eq!(service.blackchpok_resume_rotation(&new_profile.0,new_roots,true).unwrap().successor.digest,
        receipt.successor.digest);
    assert!(service.blackchpok_recover_rotation_receipt(&new_profile.0,new_roots,false).is_err());
    let missing=BlackChpokProcessDir::blackchpok_new();
    assert!(service.blackchpok_recover_rotation_receipt(&new_profile.0,
        [missing.0.as_path(),new_roots[1],new_roots[2]],true).is_err());
    assert!(service.blackchpok_resume_rotation(&new_profile.0,
        [missing.0.as_path(),new_roots[1],new_roots[2]],true).is_err());
    assert_eq!(std::fs::read_dir(&missing.0).unwrap().count(),0);
    let proof_path=new_profile.0.join("blackchpok_review_0000000000000002.bin");
    let proof=std::fs::read(&proof_path).unwrap();
    let mut damaged=proof.clone();let last=damaged.len()-1;damaged[last]^=1;
    std::fs::write(&proof_path,&damaged).unwrap();
    assert!(service.blackchpok_recover_rotation_receipt(&new_profile.0,new_roots,true).is_err());
    assert!(service.blackchpok_resume_rotation(&new_profile.0,new_roots,true).is_err());
    assert_eq!(std::fs::read(&proof_path).unwrap(),damaged);
    // Test fixture only; restore exact original proof for remaining checks.
    std::fs::write(&proof_path,&proof).unwrap();
    assert!(service.blackchpok_prepare_rotation(&new_profile.0,new_roots,blackchpok_public(&new_operator)).is_err());
    let revoked_service=service.blackchpok_status().unwrap();
    drop(service);
    let mut service=BlackChpokDeviceService::blackchpok_open(roots,service_binding(),blackchpok_public(&operator),copied).unwrap();
    assert_eq!(service.blackchpok_status().unwrap(),revoked_service);
    assert!(service.blackchpok_prepare(DeviceOp::Enroll,Some(&service_media.0),None).is_err());
    assert_eq!(std::fs::read_dir(&service_media.0).unwrap().count(),3);
    let uncertain=BlackChpokProcessDir::blackchpok_new();
    let mut uncertain_grant=BlackChpokDeviceGrant::blackchpok_approve(&uncertain.0,[31;48],initial_floor,
        [1;32],32*1024*1024,true).unwrap();
    let mut session=BlackChpokDeviceSession::blackchpok_enroll(&mut uncertain_grant,32*1024*1024).unwrap();
    assert_eq!(session.blackchpok_sync_retained(&reference,initial_floor,floor,&quota,
        ||Ok(32*1024*1024),|_|Err(())),Err(BlackChpokDeviceError::Poisoned));
    assert_eq!(session.blackchpok_sync_next(&reference,first,floor,&quota,32*1024*1024),
        Err(BlackChpokDeviceError::Poisoned));
    assert!(session.blackchpok_prepare_eject().is_err());
    assert!(uncertain.0.join("blackchpok_review_0000000000000002.bin").exists());
    assert!(!uncertain.0.join("blackchpok_review_0000000000000003.bin").exists());
    // Independent auxiliary archive: two certified blocks in one sealed
    // file, exact retained head, read-only staged consensus replay.
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_adaptive_archive::{
        BlackChpokAdaptiveArchive,BlackChpokAdaptiveError};
    let segments=BlackChpokProcessDir::blackchpok_new();
    let mut segment_floor=None;
    let mut adaptive=BlackChpokAdaptiveArchive::blackchpok_initialize(&segments.0,initial_floor,
        32*1024*1024,true,|head|{segment_floor=Some(head);Ok(())}).unwrap();
    let initial_segment=segment_floor.unwrap();
    assert_eq!(adaptive.blackchpok_used_bytes().unwrap(),0);
    assert_eq!(adaptive.blackchpok_append(&reference,floor,&quota,0,|_|Ok(())),Err(BlackChpokAdaptiveError::Budget));
    let receipt=adaptive.blackchpok_append(&reference,floor,&quota,32*1024*1024,
        |head|{segment_floor=Some(head);Ok(())}).unwrap();
    assert_eq!(receipt.head.revision,1);
    assert_eq!(receipt.head.floor,floor);
    assert_eq!(std::fs::read_dir(&segments.0).unwrap().count(),2);
    assert_eq!(adaptive.blackchpok_used_bytes().unwrap(),receipt.bytes);
    drop(adaptive);
    assert!(BlackChpokAdaptiveArchive::blackchpok_open(&segments.0,initial_floor,32*1024*1024,
        initial_segment,&quota).is_err());
    let adaptive=BlackChpokAdaptiveArchive::blackchpok_open(&segments.0,initial_floor,32*1024*1024,
        segment_floor.unwrap(),&quota).unwrap();
    let segment_stage=BlackChpokProcessDir::blackchpok_new();
    let segment_anchor=BlackChpokProcessDir::blackchpok_new();
    let mut offline=BlackChpokPublicObserver::blackchpok_initialize(&segment_stage.0,&segment_anchor.0,
        blackchpok_genesis(&actor,&keys)).unwrap();
    let segment_path=segments.0.join("blackchpok_review_0000000000000001.bin");
    let original_segment=std::fs::read(&segment_path).unwrap();
    let mut damaged=original_segment.clone();*damaged.last_mut().unwrap()^=1;
    std::fs::write(&segment_path,&damaged).unwrap();
    assert!(adaptive.blackchpok_restore(1,&mut offline,&quota).is_err());
    assert_eq!(offline.blackchpok_identity().unwrap().head.height,0);
    // Test-owned fixture only; production never overwrites.
    std::fs::write(&segment_path,&original_segment).unwrap();
    assert_eq!(adaptive.blackchpok_restore(1,&mut offline,&quota).unwrap(),floor);
    assert_eq!(offline.blackchpok_balance(asset,[2;32]).unwrap().unwrap().amount,30);
    let resume_root=BlackChpokProcessDir::blackchpok_new();
    let resume_anchor=BlackChpokProcessDir::blackchpok_new();
    let mut resume=BlackChpokPublicObserver::blackchpok_initialize(&resume_root.0,&resume_anchor.0,
        blackchpok_genesis(&actor,&keys)).unwrap();
    resume.blackchpok_catch_up(first,&reference.blackchpok_export_range(initial_floor,first.height).unwrap()).unwrap();
    assert!(adaptive.blackchpok_restore_next(&mut resume,first,&quota).is_err());
    assert_eq!(adaptive.blackchpok_restore_next(&mut resume,floor,&quota).unwrap(),floor);
    assert_eq!(resume.blackchpok_identity().unwrap(),accepted);
    // Interrupted segment retention: only exact complete successor may
    // be adopted after fresh source comparison. No original file changes.
    let orphan_root=BlackChpokProcessDir::blackchpok_new();
    let mut orphan=BlackChpokAdaptiveArchive::blackchpok_initialize(&orphan_root.0,initial_floor,
        32*1024*1024,true,|_|Ok(())).unwrap();
    let orphan_initial=orphan.blackchpok_head().unwrap();
    assert_eq!(orphan.blackchpok_append(&reference,floor,&quota,32*1024*1024,|_|Err(())),
        Err(BlackChpokAdaptiveError::Retention));
    assert_eq!(orphan.blackchpok_head(),Err(BlackChpokAdaptiveError::Poisoned));
    drop(orphan);
    let orphan_path=orphan_root.0.join("blackchpok_review_0000000000000001.bin");
    let exact=std::fs::read(&orphan_path).unwrap();
    assert!(BlackChpokAdaptiveArchive::blackchpok_recover(&orphan_root.0,initial_floor,32*1024*1024,
        orphan_initial,&reference,first,&quota,|_|Ok(())).is_err());
    let recovered=BlackChpokAdaptiveArchive::blackchpok_recover(&orphan_root.0,initial_floor,32*1024*1024,
        orphan_initial,&reference,floor,&quota,|_|Ok(())).unwrap();
    assert_eq!(recovered.blackchpok_head().unwrap(),receipt.head);
    assert_eq!(std::fs::read(&orphan_path).unwrap(),exact);
    let selector = format!("{}:0", blackchpok_hex(&[1; 32]));
    for (account, balance) in [([1; 32], 70u128), ([2; 32], 30u128)] {
        let args = [OsString::from(&selector), OsString::from(blackchpok_hex(&account))];
        let expected = blackchpok_head(accepted) + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {balance} TEST 2 100 100 0 0\n");
        assert_eq!(reference.blackchpok_balance(asset, account).unwrap().unwrap().amount, balance);
        blackchpok_success(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
            Some(floor), &args), &expected);
        blackchpok_failure(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
            Some(initial_floor), &args), 4);
    }
    let mut wrong_floor = floor;
    wrong_floor.record_digest[0] ^= 1;
    blackchpok_failure(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
        Some(wrong_floor), &[OsString::from(&selector), OsString::from(blackchpok_hex(&[1; 32]))]), 4);
    let unknown = [OsString::from(format!("{}:99", blackchpok_hex(&[1; 32]))),
        OsString::from(blackchpok_hex(&[1; 32]))];
    blackchpok_success(blackchpok_child("balance", &config, &config_hash, &archive, &anchor,
        Some(floor), &unknown), &(blackchpok_head(accepted) + "BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n"));
}


/// Synthetic v3 public config, genuine independent signatures, both phase
/// certificates and fresh process reconstruction at every retained height.





#[test]
fn blackchpok_settlement_independent_attestation_and_archive_replay(){
    use blackchpok_validator_scenario::blackchpok_scenario_fee_config;
    use blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::{
        BlackChpokEscrowIntent,blackchpok_escrow_message,blackchpok_escrow_envelope,
        BlackChpokSettlement,blackchpok_settlement_message,blackchpok_settlement_envelope};
    let root=BlackChpokProcessDir::blackchpok_new();
    let archive=BlackChpokProcessDir::blackchpok_new();let anchor=BlackChpokProcessDir::blackchpok_new();
    let ref_archive=BlackChpokProcessDir::blackchpok_new();let ref_anchor=BlackChpokProcessDir::blackchpok_new();
    let owner=(blackchpok_key(),blackchpok_key(),blackchpok_key());
    let treasury=(blackchpok_key(),blackchpok_key(),blackchpok_key());
    let member=(blackchpok_key(),blackchpok_key(),blackchpok_key());
    let auditor=(blackchpok_key(),blackchpok_key(),blackchpok_key());
    let rewards:Vec<_>=(0..4).map(|_|(blackchpok_key(),blackchpok_key(),blackchpok_key())).collect();
    let keys:Vec<_>=(0..4).map(|_|blackchpok_key()).collect();
    let public:Vec<_>=keys.iter().map(blackchpok_public).collect();
    let mut config=blackchpok_scenario_fee_config((&owner.0,&owner.1,&owner.2),(&treasury.0,&treasury.1,&treasury.2),(&member.0,&member.1,&member.2),&public,&rewards);
    let domain=b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v6\0";
    config[domain.len()-2]=b'8';
    let offset=domain.len()+32+8+48+1+12+4;
    config[offset-2..offset].copy_from_slice(&8u16.to_be_bytes());
    let at=offset+8+120+2+3*48+160;
    drop(config.splice(at..at,[8u8;32]));
    config.extend_from_slice(&[8;32]);
    for k in [&auditor.0,&auditor.1,&auditor.2]{config.extend_from_slice(&blackchpok_public(k));}
    let scope:[u8;48]=digest(&SHA384,&config).as_ref().try_into().unwrap();
    let make=||blackchpok_review_bootstrap::blackchpok_genesis(&config,scope,None).unwrap();
    let mut bad=config.clone();bad[at..at+32].copy_from_slice(&[1;32]);
    let bad_scope=digest(&SHA384,&bad).as_ref().try_into().unwrap();
    assert!(blackchpok_review_bootstrap::blackchpok_genesis(&bad,bad_scope,None).is_err());
    let mut review=BlackChpokPhaseReview::blackchpok_new(make()).unwrap();
    let mut observer=BlackChpokPublicObserver::blackchpok_initialize(&ref_archive.0,&ref_anchor.0,make()).unwrap();
    let mut current=observer.blackchpok_identity().unwrap();
    let path=root.0.join("blackchpok_settlement_genesis.bin");std::fs::write(&path,&config).unwrap();
    let hash=blackchpok_hex(&scope);
    blackchpok_success(blackchpok_child("initialize",&path,&hash,&archive.0,&anchor.0,None,&[]),&blackchpok_head(current));
    let mut prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    let reserve=BlackChpokEscrowIntent{scope,network:[9;32],actor:[1;32],beneficiary:[3;32],job:[9;48],epoch:1,nonce:0,reservation:0,expires:5,amount:10,reserve:true};
    let sign_hold=|i:&BlackChpokEscrowIntent|{let msg=blackchpok_escrow_message(i).unwrap();blackchpok_escrow_envelope(i,&blackchpok_sign(&owner.0,&msg),&blackchpok_sign(&owner.1,&msg)).unwrap()};
    let reserved=sign_hold(&reserve);
    use blackchpok_crypto::{
        blackchpok_code_mesh::{BlackChpokMeshRequest,BlackChpokClassification,BlackChpokDisclosure,
            blackchpok_mesh_dot_body,blackchpok_mesh_dot_execute,blackchpok_mesh_dot_audit,
            blackchpok_mesh_result_message,blackchpok_mesh_receive},
        blackchpok_storage_lease::{
            blackchpok_mesh_disclosure_store::BlackChpokMeshDisclosureStore,
            blackchpok_mesh_result_store::BlackChpokMeshResultStore},
    };
    let body=blackchpok_mesh_dot_body(&[(7,3),(-4,2)]).unwrap();
    let request=BlackChpokMeshRequest{network:[9;48],job:reserve.job,recipient:[3;48],session:[4;48],
        artifact:digest(&SHA384,&body).as_ref().try_into().unwrap(),piece:1,attempt:1,revision:1,expires:20,
        bytes:body.len() as u32};
    let sender=blackchpok_public(&owner.0);let worker=blackchpok_public(&member.0);
    let audit=blackchpok_public(&auditor.0);let authority=blackchpok_key();let authority_pub=blackchpok_public(&authority);
    let disclosure_root=BlackChpokProcessDir::blackchpok_new();
    let replica_root=BlackChpokProcessDir::blackchpok_new();
    let result_root=BlackChpokProcessDir::blackchpok_new();
    let floor=BlackChpokMeshDisclosureStore::blackchpok_initial(request,&sender).unwrap();
    let mut disclosure=BlackChpokMeshDisclosureStore::blackchpok_open(&disclosure_root.0,request,sender,floor).unwrap();
    let mut replica=BlackChpokMeshDisclosureStore::blackchpok_open(&replica_root.0,request,sender,floor).unwrap();
    let mut gate=BlackChpokDisclosure::blackchpok_new(request,BlackChpokClassification::Synthetic,1,sender).unwrap();
    let mut wire=Vec::new();
    disclosure.blackchpok_send_attested(&mut wire,&mut gate,request,request.recipient,request.session,&body,2,
        &blackchpok_sign(&owner.0,&request.blackchpok_message().unwrap()),&authority_pub,
        |prior,next,record|replica.blackchpok_retain_attested(&authority_pub,prior,next,record,
            |message|Ok(blackchpok_sign(&authority,message))).map_err(|_|())).unwrap();
    assert_eq!(disclosure.blackchpok_head().unwrap(),replica.blackchpok_head().unwrap());
    let mut gate=BlackChpokDisclosure::blackchpok_new(request,BlackChpokClassification::Synthetic,1,sender).unwrap();
    let received=blackchpok_mesh_receive(&mut wire.as_slice(),&mut gate,&request,request.recipient,request.session,2).unwrap();
    let output=blackchpok_mesh_dot_execute(&request,&received).unwrap();
    assert_eq!(i64::from_be_bytes(output),13);
    let worker_sig=blackchpok_sign(&member.0,&blackchpok_mesh_result_message(&request,&output).unwrap());
    let audit_sig=blackchpok_mesh_dot_audit(&request,&body,&output,3,&worker,&audit,&worker_sig,
        |message|Ok(blackchpok_sign(&auditor.0,message))).unwrap();
    let empty=BlackChpokMeshResultStore::blackchpok_initial(&disclosure,&worker,&audit).unwrap();
    let mut retained=empty;
    let mut result=BlackChpokMeshResultStore::blackchpok_open(&result_root.0,&disclosure,&body,worker,audit,empty).unwrap();
    result.blackchpok_accept(output,3,&worker_sig,&audit_sig,|receipt|{retained=receipt.head;Ok(())}).unwrap();
    drop(result);
    let result=BlackChpokMeshResultStore::blackchpok_open(&result_root.0,&disclosure,&body,worker,audit,retained).unwrap();
    assert_eq!(result.blackchpok_output().unwrap(),Some(output));
    // Synthetic fixed salt only; actual deployment requires a fresh secret salt.
    let salt=[17;48];
    let terms=BlackChpokSettlement{scope,network:[9;32],payer:[1;32],beneficiary:[3;32],auditor:[8;32],job:reserve.job,receipt:[0;48],payer_epoch:1,provider_epoch:1,auditor_epoch:1,nonce:1,reservation:0,expires:5,amount:10};
    let payout=result.blackchpok_resource_receipt(&reserve,terms,request.network,salt,4,3).unwrap();
    let message=blackchpok_settlement_message(&payout).unwrap();
    let signatures=[blackchpok_sign(&owner.0,&message),blackchpok_sign(&owner.1,&message),
        blackchpok_sign(&member.0,&message),blackchpok_sign(&auditor.0,&message)];
    let sign=|i:&BlackChpokSettlement,verifier:&PqdsaKeyPair|{
        let msg=blackchpok_settlement_message(i).unwrap();
        blackchpok_settlement_envelope(i,&[blackchpok_sign(&owner.0,&msg),blackchpok_sign(&owner.1,&msg),blackchpok_sign(&member.0,&msg),blackchpok_sign(verifier,&msg)]).unwrap()
    };
    let paid=blackchpok_settlement_envelope(&payout,&signatures).unwrap();
    let sequence:[&[&[u8]];4]=[&[],&[&reserved],&[&paid],&[]];
    for (index,frames) in sequence.into_iter().enumerate(){
        let blocks=review.blackchpok_blocks();let before=blocks.blackchpok_head();
        if index==1{
            assert!(blocks.blackchpok_propose(&[&paid]).is_err());
            assert!(blocks.blackchpok_propose(&[&reserved,&paid]).is_err());
        }
        if index==2{
            let staged=result.blackchpok_resource_proposal(blocks,&reserve,payout,request.network,salt,4,&signatures).unwrap();
            // Independent signatures may have randomized encodings: compare
            // against an envelope made from the exact same signatures.
            let exact=blackchpok_settlement_envelope(&payout,&signatures).unwrap();
            assert_eq!(staged,blocks.blackchpok_propose(&[&exact]).unwrap());
            let mut forged=payout;forged.receipt[0]^=1;
            assert!(result.blackchpok_resource_proposal(blocks,&reserve,forged,request.network,salt,4,&signatures).is_err());
            let mut wrong=signatures;wrong[2][0]^=1;
            assert!(result.blackchpok_resource_proposal(blocks,&reserve,payout,request.network,salt,4,&wrong).is_err());
            for invalid in [sign(&payout,&member.0),sign(&BlackChpokSettlement{amount:9,..payout},&auditor.0),
                sign(&BlackChpokSettlement{provider_epoch:2,..payout},&auditor.0),sign(&BlackChpokSettlement{scope:[2;48],..payout},&auditor.0)]{
                assert!(blocks.blackchpok_propose(&[&invalid]).is_err());
            }
            let mut changed=paid.clone();*changed.last_mut().unwrap()^=1;
            assert!(blocks.blackchpok_propose(&[&changed]).is_err());
            assert!(blocks.blackchpok_propose(&[&paid,&paid]).is_err());
        }
        if index==3{assert!(blocks.blackchpok_propose(&[&paid]).is_err());
            assert!(result.blackchpok_resource_proposal(blocks,&reserve,payout,request.network,salt,4,&signatures).is_err());}
        let proposal=blocks.blackchpok_propose(frames).unwrap();
        assert_eq!(blocks.blackchpok_head(),before);
        let value=BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal,0).unwrap().block);
        let prevote=blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Prevote,value);
        let precommit=blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Precommit,value);
        assert!(review.blackchpok_accept(&proposal,0,&prevote,&prevote).is_err());
        let bundle=BlackChpokPublicBundle{round:0,proposal:&proposal,prevote:&prevote,precommit:&precommit}.blackchpok_encode().unwrap();
        current=observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal,0,&prevote,&precommit).unwrap(),current.head);
        blackchpok_success(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&bundle),&blackchpok_head(current));
        prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        let ledger=review.blackchpok_blocks().blackchpok_ledger();
        let locked=[0,10,0,0][index];assert_eq!(ledger.blackchpok_locked([1;32]),locked);
        assert_eq!(observer.blackchpok_locked([1;32]).unwrap(),locked);
        assert_eq!(ledger.blackchpok_balance(BlackChpokAssetId::Native,[3;32]),if index<2{5}else{15});
        assert_eq!(ledger.blackchpok_asset(BlackChpokAssetId::Native).unwrap().lifetime_issued,115);
        ledger.blackchpok_audit().unwrap();
        let args=[OsString::from("native"),OsString::from(blackchpok_hex(&[3;32]))];
        let expected=blackchpok_head(current)+&format!("BLACKCHPOK_REVIEW_BALANCE_V1 {} CHPOK 8 {} 115 0 0\n",if index<2{5}else{15},blackchpok_chain_core::blackchpok_native_cap(8).unwrap());
        blackchpok_success(blackchpok_child("balance",&path,&hash,&archive.0,&anchor.0,Some(prior),&args),&expected);
    }
}

#[test]
fn blackchpok_escrow_dual_authorization_and_certified_replay() {
    use blackchpok_validator_scenario::blackchpok_scenario_fee_config;
    use blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::{
        BlackChpokEscrowIntent,blackchpok_escrow_message,blackchpok_escrow_envelope};
    let root=BlackChpokProcessDir::blackchpok_new();
    let archive=BlackChpokProcessDir::blackchpok_new();let anchor=BlackChpokProcessDir::blackchpok_new();
    let ref_archive=BlackChpokProcessDir::blackchpok_new();let ref_anchor=BlackChpokProcessDir::blackchpok_new();
    let owner=(blackchpok_key(),blackchpok_key(),blackchpok_key());
    let treasury=(blackchpok_key(),blackchpok_key(),blackchpok_key());
    let member=(blackchpok_key(),blackchpok_key(),blackchpok_key());
    let rewards:Vec<_>=(0..4).map(|_|(blackchpok_key(),blackchpok_key(),blackchpok_key())).collect();
    let keys:Vec<_>=(0..4).map(|_|blackchpok_key()).collect();
    let public:Vec<_>=keys.iter().map(blackchpok_public).collect();
    let mut config=blackchpok_scenario_fee_config((&owner.0,&owner.1,&owner.2),(&treasury.0,&treasury.1,&treasury.2),(&member.0,&member.1,&member.2),&public,&rewards);
    let domain=b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v6\0";
    assert!(config.starts_with(domain));
    let old=config.clone();config[domain.len()-2]=b'7';
    let scope:[u8;48]=digest(&SHA384,&config).as_ref().try_into().unwrap();
    let old_scope:[u8;48]=digest(&SHA384,&old).as_ref().try_into().unwrap();
    let make=||blackchpok_review_bootstrap::blackchpok_genesis(&config,scope,None).unwrap();
    let mut review=BlackChpokPhaseReview::blackchpok_new(make()).unwrap();
    let mut observer=BlackChpokPublicObserver::blackchpok_initialize(&ref_archive.0,&ref_anchor.0,make()).unwrap();
    let mut current=observer.blackchpok_identity().unwrap();
    let path=root.0.join("blackchpok_escrow_genesis.bin");std::fs::write(&path,&config).unwrap();
    let hash=blackchpok_hex(&scope);
    blackchpok_success(blackchpok_child("initialize",&path,&hash,&archive.0,&anchor.0,None,&[]),&blackchpok_head(current));
    let mut prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    let reserve=BlackChpokEscrowIntent{scope,network:[9;32],actor:[1;32],beneficiary:[3;32],job:[8;48],epoch:1,nonce:0,reservation:0,expires:4,amount:10,reserve:true};
    let refund=BlackChpokEscrowIntent{nonce:1,reserve:false,..reserve};
    let signed=|i:&BlackChpokEscrowIntent,approval:&PqdsaKeyPair|{
        let msg=blackchpok_escrow_message(i).unwrap();blackchpok_escrow_envelope(i,&blackchpok_sign(&owner.0,&msg),&blackchpok_sign(approval,&msg)).unwrap()
    };
    let reserved=signed(&reserve,&owner.1);let refunded=signed(&refund,&owner.1);
    let burn=|nonce|blackchpok_validator_scenario::blackchpok_scenario_protected_actor(&owner.0,&owner.1,scope,[1;32],1,nonce,BlackChpokOperation::Burn{asset:BlackChpokAssetId::Native,amount:1});
    let last=burn(2);
    let old_blocks=blackchpok_review_bootstrap::blackchpok_genesis(&old,old_scope,None).unwrap();
    assert_ne!(old_blocks.blackchpok_head().state,review.blackchpok_blocks().blackchpok_head().state);
    let sequence:[&[&[u8]];5]=[&[],&[&reserved],&[],&[&refunded],&[&last]];
    for (index,frames) in sequence.into_iter().enumerate(){
        let blocks=review.blackchpok_blocks();let before=blocks.blackchpok_head();
        match index {
            0=>assert!(blocks.blackchpok_propose(&[&reserved]).is_err()),
            1=>{
                for bad in [signed(&reserve,&owner.0),signed(&BlackChpokEscrowIntent{scope:old_scope,..reserve},&owner.1),
                    signed(&BlackChpokEscrowIntent{amount:11,..reserve},&owner.1)]{
                    assert!(blocks.blackchpok_propose(&[&bad]).is_err());
                }
                assert!(blocks.blackchpok_propose(&[&reserved,&reserved]).is_err());
            },
            2=>{assert!(blocks.blackchpok_propose(&[&refunded]).is_err());assert!(blocks.blackchpok_propose(&[&burn(1)]).is_err());},
            3=>{assert!(blocks.blackchpok_propose(&[&signed(&BlackChpokEscrowIntent{amount:9,..refund},&owner.1)]).is_err());},
            4=>assert!(blocks.blackchpok_propose(&[&refunded]).is_err()),
            _=>unreachable!(),
        }
        let proposal=blocks.blackchpok_propose(frames).unwrap();
        assert_eq!(blocks.blackchpok_head(),before);
        let value=BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal,0).unwrap().block);
        let prevote=blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Prevote,value);
        let precommit=blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Precommit,value);
        assert!(review.blackchpok_accept(&proposal,0,&prevote,&prevote).is_err());
        let bundle=BlackChpokPublicBundle{round:0,proposal:&proposal,prevote:&prevote,precommit:&precommit}.blackchpok_encode().unwrap();
        let mut damaged=bundle.clone();*damaged.last_mut().unwrap()^=1;
        blackchpok_failure(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&damaged),4);
        current=observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal,0,&prevote,&precommit).unwrap(),current.head);
        blackchpok_success(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&bundle),&blackchpok_head(current));
        prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        let ledger=review.blackchpok_blocks().blackchpok_ledger();
        let available=[10,0,0,10,9][index];let locked=[0,10,10,0,0][index];
        assert_eq!(ledger.blackchpok_balance(BlackChpokAssetId::Native,[1;32]),available);
        assert_eq!(ledger.blackchpok_locked([1;32]),locked);
        ledger.blackchpok_audit().unwrap();
        assert_eq!(observer.blackchpok_locked([1;32]).unwrap(),locked);
        let args=[OsString::from("native"),OsString::from(blackchpok_hex(&[1;32]))];
        let expected=blackchpok_head(current)+&format!("BLACKCHPOK_REVIEW_BALANCE_V1 {available} CHPOK 8 {} 115 {} 0\n",blackchpok_chain_core::blackchpok_native_cap(8).unwrap(),if index==4{1}else{0});
        blackchpok_success(blackchpok_child("balance",&path,&hash,&archive.0,&anchor.0,Some(prior),&args),&expected);
        let args=[OsString::from(blackchpok_hex(&[1;32]))];
        blackchpok_success(blackchpok_child("locked",&path,&hash,&archive.0,&anchor.0,Some(prior),&args),
            &(blackchpok_head(current)+&format!("BLACKCHPOK_REVIEW_LOCKED_V1 {locked}\n")));
    }
}

#[test]
fn blackchpok_fee_rewards_atomic_governance_and_native_replay() {
    use blackchpok_validator_scenario::{blackchpok_scenario_fee_config,blackchpok_scenario_fees};
    let root = BlackChpokProcessDir::blackchpok_new();
    let archive = BlackChpokProcessDir::blackchpok_new();
    let anchor = BlackChpokProcessDir::blackchpok_new();
    let ref_archive = BlackChpokProcessDir::blackchpok_new();
    let ref_anchor = BlackChpokProcessDir::blackchpok_new();
    let owner = (blackchpok_key(),blackchpok_key(),blackchpok_key());
    let treasury = (blackchpok_key(),blackchpok_key(),blackchpok_key());
    let member = (blackchpok_key(),blackchpok_key(),blackchpok_key());
    let rewards: Vec<_> = (0..4).map(|_| (blackchpok_key(),blackchpok_key(),blackchpok_key())).collect();
    let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
    let public: Vec<_> = keys.iter().map(blackchpok_public).collect();
    let config = blackchpok_scenario_fee_config((&owner.0,&owner.1,&owner.2),
        (&treasury.0,&treasury.1,&treasury.2),(&member.0,&member.1,&member.2),&public,&rewards);
    let scope: [u8;48] = digest(&SHA384,&config).as_ref().try_into().unwrap();
    let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v6\0";
    let fee_offset = domain.len()+32+8+48+1+12+4+8+120+2+3*48;
    for (at,replacement) in [(fee_offset+16,2u128.to_be_bytes().to_vec()),
        (fee_offset+32,vec![1;32]),(fee_offset+64,vec![4;32])] {
        let mut bad = config.clone();
        bad[at..at+replacement.len()].copy_from_slice(&replacement);
        let pin = digest(&SHA384,&bad).as_ref().try_into().unwrap();
        assert!(blackchpok_review_bootstrap::blackchpok_genesis(&bad,pin,None).is_err());
    }
    let path = root.0.join("blackchpok_fee_genesis.bin");
    std::fs::write(&path,&config).unwrap();
    let hash = blackchpok_hex(&scope);
    let make = || blackchpok_review_bootstrap::blackchpok_genesis(&config,scope,None).unwrap();
    let mut review = BlackChpokPhaseReview::blackchpok_new(make()).unwrap();
    let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&ref_archive.0,&ref_anchor.0,make()).unwrap();
    let mut current = observer.blackchpok_identity().unwrap();
    blackchpok_success(blackchpok_child("initialize",&path,&hash,&archive.0,&anchor.0,None,&[]),&blackchpok_head(current));
    let mut prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    let fixture = blackchpok_scenario_fees(scope,(&owner.0,&owner.1),(&treasury.0,&treasury.1));
    // Same enrolled accounts and balances but an explicit v5 genesis:
    // a v6 fee transfer signed against the old scope still has no authority.
    let mut old = config.clone();
    old[domain.len()-2] = b'5';
    drop(old.drain(fee_offset..fee_offset+160));
    let old_scope: [u8;48] = digest(&SHA384,&old).as_ref().try_into().unwrap();
    let old_blocks = blackchpok_review_bootstrap::blackchpok_genesis(&old,old_scope,None).unwrap();
    let old_fixture = blackchpok_scenario_fees(old_scope,(&owner.0,&owner.1),(&treasury.0,&treasury.1));
    assert!(old_blocks.blackchpok_fee_review().is_none());
    assert_ne!(old_blocks.blackchpok_head().state,review.blackchpok_blocks().blackchpok_head().state);
    assert!(old_blocks.blackchpok_propose(&[&old_fixture.frames[0]]).is_err());
    assert!(review.blackchpok_blocks().blackchpok_propose(&[&old_fixture.frames[0]]).is_err());
    for (index,frame) in fixture.frames.iter().enumerate() {
        let blocks = review.blackchpok_blocks();
        let before = blocks.blackchpok_head();
        let fee_before = blocks.blackchpok_fee_review().unwrap();
        for invalid in &fixture.invalids[index] {
            assert!(blocks.blackchpok_propose(&[invalid]).is_err(),"fee invalid record at height {}",index+1);
        }
        if index == 2 {
            // A duplicate following a valid fee transfer must discard the
            // whole staged block, including all recipient/reward credits.
            assert!(blocks.blackchpok_propose(&[frame,frame]).is_err());
        }
        let proposal = blocks.blackchpok_propose(&[frame]).unwrap();
        assert_eq!(blocks.blackchpok_head(),before);
        assert_eq!(blocks.blackchpok_fee_review().unwrap(),fee_before);
        let value = BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal,0).unwrap().block);
        let prevote = blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Prevote,value);
        let precommit = blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Precommit,value);
        assert!(review.blackchpok_accept(&proposal,0,&prevote,&prevote).is_err());
        assert_eq!(review.blackchpok_blocks().blackchpok_head(),before);
        let bundle = BlackChpokPublicBundle { round:0,proposal:&proposal,prevote:&prevote,precommit:&precommit }
            .blackchpok_encode().unwrap();
        let mut damaged = bundle.clone();
        *damaged.last_mut().unwrap() ^= 1;
        blackchpok_failure(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&damaged),4);
        current = observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal,0,&prevote,&precommit).unwrap(),current.head);
        blackchpok_success(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&bundle),&blackchpok_head(current));
        prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        let fees = review.blackchpok_blocks().blackchpok_fee_review().unwrap();
        assert_eq!(fees.policy.schedule.fee,if index<3 {6} else {10});
        assert_eq!(fees.policy.schedule.reward_each,if index<3 {1} else {2});
        assert_eq!(fees.block_fees,[6,0,6,10,0,0,0,10,0][index]);
        assert_eq!(fees.block_rewards,[4,0,4,8,0,0,0,8,0][index]);
        assert_eq!(fees.pending.map(|p| p.fee),[None,Some(10),Some(10),None,None,Some(0),None,None,None][index]);
        assert_eq!(observer.blackchpok_fee_review().unwrap(),Some(fees));
        let policy = review.blackchpok_blocks().blackchpok_economic_review().unwrap();
        let mut expected = blackchpok_head(current)+&format!("BLACKCHPOK_REVIEW_ECONOMIC_V1 {} {} {} 115 500 100 7 {}\n",
            if index<3 {1} else {2},blackchpok_hex(&[1;32]),blackchpok_hex(&[2;32]),if index==4 {50} else {0});
        match policy.pending {
            Some(p) => expected.push_str(&format!("BLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 {} {} {} {}\n",p.activation,p.lifetime_budget,p.block_budget,p.valid_through)),
            None => expected.push_str("BLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 none\n"),
        }
        expected.push_str(&format!("BLACKCHPOK_REVIEW_FEE_V1 {} {} {} {}\n",fees.policy.schedule.fee,fees.policy.schedule.reward_each,fees.block_fees,fees.block_rewards));
        expected.push_str(&format!("BLACKCHPOK_REVIEW_REWARDS_V1 {} {} {} {}\n",blackchpok_hex(&[4;32]),blackchpok_hex(&[5;32]),blackchpok_hex(&[6;32]),blackchpok_hex(&[7;32])));
        match fees.pending {
            Some(p) => expected.push_str(&format!("BLACKCHPOK_REVIEW_FEE_PENDING_V1 {} {}\n",p.fee,p.reward_each)),
            None => expected.push_str("BLACKCHPOK_REVIEW_FEE_PENDING_V1 none\n"),
        }
        blackchpok_success(blackchpok_child("economic-policy",&path,&hash,&archive.0,&anchor.0,Some(prior),&[]),&expected);
    }
    let ledger = review.blackchpok_blocks().blackchpok_ledger();
    let native = ledger.blackchpok_asset(BlackChpokAssetId::Native).unwrap();
    assert_eq!(native.lifetime_issued,fixture.issued);
    assert_eq!(native.burned,fixture.burned);
    assert_eq!(ledger.blackchpok_next_nonce([1;32]),8);
    assert_eq!(ledger.blackchpok_next_nonce([2;32]),1);
    ledger.blackchpok_audit().unwrap();
    for (actor,amount) in fixture.expected {
        assert_eq!(observer.blackchpok_balance(BlackChpokAssetId::Native,actor).unwrap().unwrap().amount,amount);
        let args = [OsString::from("native"),OsString::from(blackchpok_hex(&actor))];
        let expected = blackchpok_head(current)+&format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} CHPOK 8 {} {} {} 0\n",
            native.maximum_issuance,fixture.issued,fixture.burned);
        blackchpok_success(blackchpok_child("balance",&path,&hash,&archive.0,&anchor.0,Some(prior),&args),&expected);
    }
}

#[test]
fn blackchpok_economic_governance_delayed_quorum_and_native_replay() {
    use blackchpok_validator_scenario::{blackchpok_scenario_treasury_config,blackchpok_scenario_economic};
    let root = BlackChpokProcessDir::blackchpok_new();
    let archive = BlackChpokProcessDir::blackchpok_new();
    let anchor = BlackChpokProcessDir::blackchpok_new();
    let ref_archive = BlackChpokProcessDir::blackchpok_new();
    let ref_anchor = BlackChpokProcessDir::blackchpok_new();
    let owner = (blackchpok_key(),blackchpok_key(),blackchpok_key());
    let treasury = (blackchpok_key(),blackchpok_key(),blackchpok_key());
    let member = (blackchpok_key(),blackchpok_key(),blackchpok_key());
    let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
    let public: Vec<_> = keys.iter().map(blackchpok_public).collect();
    let config = blackchpok_scenario_treasury_config((&owner.0,&owner.1,&owner.2),
        (&treasury.0,&treasury.1,&treasury.2),(&member.0,&member.1,&member.2),&public,true);
    let scope: [u8;48] = digest(&SHA384,&config).as_ref().try_into().unwrap();
    let path = root.0.join("blackchpok_governed_genesis.bin");
    std::fs::write(&path,&config).unwrap();
    let hash = blackchpok_hex(&scope);
    let make = || blackchpok_review_bootstrap::blackchpok_genesis(&config,scope,None).unwrap();
    let mut review = BlackChpokPhaseReview::blackchpok_new(make()).unwrap();
    let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&ref_archive.0,&ref_anchor.0,make()).unwrap();
    let mut current = observer.blackchpok_identity().unwrap();
    blackchpok_success(blackchpok_child("initialize",&path,&hash,&archive.0,&anchor.0,None,&[]),&blackchpok_head(current));
    let mut prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    let fixture = blackchpok_scenario_economic(scope,(&owner.0,&owner.1),(&treasury.0,&treasury.1));
    let initial = review.blackchpok_blocks().blackchpok_economic_review().unwrap();
    assert_eq!(initial.revision,1);
    assert_eq!(initial.policy.lifetime_budget,500);
    assert!(initial.pending.is_none());
    // A v4 genesis cannot install the new record type, even when the
    // proposal is signed against its own exact config digest.
    let old = blackchpok_scenario_treasury_config((&owner.0,&owner.1,&owner.2),
        (&treasury.0,&treasury.1,&treasury.2),(&member.0,&member.1,&member.2),&public,false);
    let old_scope: [u8;48] = digest(&SHA384,&old).as_ref().try_into().unwrap();
    let mut old_review = BlackChpokPhaseReview::blackchpok_new(
        blackchpok_review_bootstrap::blackchpok_genesis(&old,old_scope,None).unwrap()).unwrap();
    let first = old_review.blackchpok_blocks().blackchpok_propose(&[]).unwrap();
    let value = BlackChpokPhaseValue::Block(old_review.blackchpok_blocks().blackchpok_validate(&first,0).unwrap().block);
    let p = blackchpok_certificate(old_review.blackchpok_blocks(),&keys,BlackChpokVotePhase::Prevote,value);
    let c = blackchpok_certificate(old_review.blackchpok_blocks(),&keys,BlackChpokVotePhase::Precommit,value);
    old_review.blackchpok_accept(&first,0,&p,&c).unwrap();
    let old_fixture = blackchpok_scenario_economic(old_scope,(&owner.0,&owner.1),(&treasury.0,&treasury.1));
    assert!(old_review.blackchpok_blocks().blackchpok_economic_review().is_none());
    assert!(old_review.blackchpok_blocks().blackchpok_propose(&[&old_fixture.frames[1]]).is_err());
    assert!(old_review.blackchpok_blocks().blackchpok_propose(&[&old_fixture.invalids[0][0]]).is_err());
    let expected_revision = [1,1,1,2,2,2,2,2,3];
    let expected_pending = [None,Some(4),Some(4),None,Some(7),None,Some(9),Some(9),None];
    for (index,frame) in fixture.frames.iter().enumerate() {
        let blocks = review.blackchpok_blocks();
        let before = blocks.blackchpok_head();
        let policy_before = blocks.blackchpok_economic_review().unwrap();
        for invalid in &fixture.invalids[index] {
            assert!(blocks.blackchpok_propose(&[invalid]).is_err(),"invalid record at height {}",index+1);
        }
        let proposal = blocks.blackchpok_propose(&[frame]).unwrap();
        assert_eq!(blocks.blackchpok_head(),before);
        assert_eq!(blocks.blackchpok_economic_review().unwrap(),policy_before);
        let value = BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal,0).unwrap().block);
        let prevote = blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Prevote,value);
        let precommit = blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Precommit,value);
        // A single phase, corrupted certificate or truncated quorum cannot
        // activate the policy or alter the retained archive.
        assert!(review.blackchpok_accept(&proposal,0,&prevote,&prevote).is_err());
        let mut damaged = precommit.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert!(review.blackchpok_accept(&proposal,0,&prevote,&damaged).is_err());
        assert!(review.blackchpok_accept(&proposal,0,&prevote,&precommit[..precommit.len()-1]).is_err());
        assert_eq!(review.blackchpok_blocks().blackchpok_economic_review().unwrap(),policy_before);
        let bundle = BlackChpokPublicBundle { round:0,proposal:&proposal,prevote:&prevote,precommit:&precommit }
            .blackchpok_encode().unwrap();
        let mut wrong_bundle = bundle.clone();
        *wrong_bundle.last_mut().unwrap() ^= 1;
        blackchpok_failure(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&wrong_bundle),4);
        blackchpok_success(blackchpok_child("head",&path,&hash,&archive.0,&anchor.0,Some(prior),&[]),&blackchpok_head(current));
        current = observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal,0,&prevote,&precommit).unwrap(),current.head);
        blackchpok_success(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&bundle),&blackchpok_head(current));
        prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        let policy = review.blackchpok_blocks().blackchpok_economic_review().unwrap();
        assert_eq!(policy.revision,expected_revision[index]);
        assert_eq!(policy.pending.map(|p| p.activation),expected_pending[index]);
        assert_eq!(policy.policy.lifetime_budget,if index<3 {500} else if index<8 {150} else {200});
        assert_eq!(policy.policy.owner,[1;32]);
        assert_eq!(policy.policy.treasury,[2;32]);
        assert_eq!(policy.policy.genesis_units,115);
        assert_eq!(observer.blackchpok_economic_review().unwrap(),Some(policy));
        let mut expected = blackchpok_head(current)+&format!("BLACKCHPOK_REVIEW_ECONOMIC_V1 {} {} {} 115 {} {} {} {}\n",
            expected_revision[index],blackchpok_hex(&[1;32]),blackchpok_hex(&[2;32]),
            if index<3 {500} else if index<8 {150} else {200},
            if index<3 {100} else if index<8 {25} else {30},
            if index<3 {7} else if index<8 {9} else {12},
            [0,0,20,15,0,0,0,0,30][index]);
        match expected_pending[index] {
            Some(4) => expected.push_str("BLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 4 150 25 9\n"),
            Some(activation) => expected.push_str(&format!("BLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 {activation} 200 30 12\n")),
            None => expected.push_str("BLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 none\n"),
        }
        blackchpok_success(blackchpok_child("economic-policy",&path,&hash,&archive.0,&anchor.0,Some(prior),&[]),&expected);
    }
    let ledger = review.blackchpok_blocks().blackchpok_ledger();
    let native = ledger.blackchpok_asset(BlackChpokAssetId::Native).unwrap();
    assert_eq!(native.lifetime_issued,fixture.issued);
    assert_eq!(native.burned,fixture.burned);
    assert_eq!(ledger.blackchpok_next_nonce([1;32]),8);
    assert_eq!(ledger.blackchpok_next_nonce([2;32]),1);
    ledger.blackchpok_audit().unwrap();
    for (actor,amount) in fixture.expected {
        assert_eq!(observer.blackchpok_balance(BlackChpokAssetId::Native,actor).unwrap().unwrap().amount,amount);
        let args = [OsString::from("native"),OsString::from(blackchpok_hex(&actor))];
        let expected = blackchpok_head(current)+&format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} CHPOK 8 {} {} {} 0\n",
            native.maximum_issuance,fixture.issued,fixture.burned);
        blackchpok_success(blackchpok_child("balance",&path,&hash,&archive.0,&anchor.0,Some(prior),&args),&expected);
    }
}

#[test]
fn blackchpok_treasury_policy_native_cap_and_certified_archive_replay() {
    use blackchpok_chain_core::{blackchpok_native_cap, blackchpok_chain_admission::{
        blackchpok_protected_message, blackchpok_protected_envelope}};
    let root = BlackChpokProcessDir::blackchpok_new();
    let archive = BlackChpokProcessDir::blackchpok_new();
    let anchor = BlackChpokProcessDir::blackchpok_new();
    let ref_archive = BlackChpokProcessDir::blackchpok_new();
    let ref_anchor = BlackChpokProcessDir::blackchpok_new();
    let owner = blackchpok_key();
    let approval = blackchpok_key();
    let offline = blackchpok_key();
    let treasury = blackchpok_key();
    let treasury_approval = blackchpok_key();
    let treasury_offline = blackchpok_key();
    let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
    let cap = blackchpok_native_cap(8).unwrap();
    let mut config = blackchpok_config(&owner, &keys);
    let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1\0";
    config[domain.len()-2] = b'4';
    let offset = domain.len() + 32 + 8 + 48 + 1 + 12 + 4;
    config[offset-2..offset].copy_from_slice(&2u16.to_be_bytes());
    let mut policy = 2u64.to_be_bytes().to_vec();
    policy.extend_from_slice(&[1;32]);
    policy.extend_from_slice(&[2;32]);
    policy.extend_from_slice(&(cap-150).to_be_bytes());
    policy.extend_from_slice(&cap.to_be_bytes());
    policy.extend_from_slice(&100u128.to_be_bytes());
    policy.extend_from_slice(&4u64.to_be_bytes());
    policy.extend_from_slice(&2u16.to_be_bytes());
    policy.extend_from_slice(&[1;32]);
    policy.extend_from_slice(&10u128.to_be_bytes());
    policy.extend_from_slice(&[2;32]);
    policy.extend_from_slice(&(cap-160).to_be_bytes());
    drop(config.splice(offset..offset, policy));
    config.extend_from_slice(&blackchpok_public(&approval));
    config.extend_from_slice(&blackchpok_public(&offline));
    config.extend_from_slice(&[2;32]);
    config.extend_from_slice(&blackchpok_public(&treasury));
    config.extend_from_slice(&blackchpok_public(&treasury_approval));
    config.extend_from_slice(&blackchpok_public(&treasury_offline));
    let scope: [u8;48] = digest(&SHA384, &config).as_ref().try_into().unwrap();
    let path = root.0.join("blackchpok_treasury_genesis.bin");
    std::fs::write(&path, &config).unwrap();
    let hash = blackchpok_hex(&scope);
    let make = || blackchpok_review_bootstrap::blackchpok_genesis(&config, scope, None).unwrap();
    // Wrong digest, budget greater than immutable cap, and owner/treasury
    // aliasing must fail independently, even if a new digest is supplied.
    assert!(blackchpok_review_bootstrap::blackchpok_genesis(&config, [0;48], None).is_err());
    for (at, replacement) in [(offset+8+64+16, (cap+1).to_be_bytes().to_vec()),
        (offset+8+32, vec![1;32]),
        (offset+8+120+2+48, vec![1;32]),
        (offset+8+120+2+32, 11u128.to_be_bytes().to_vec()),
        (offset+8+120+2+48, vec![3;32])] {
        let mut bad = config.clone();
        bad[at..at+replacement.len()].copy_from_slice(&replacement);
        let pin = digest(&SHA384, &bad).as_ref().try_into().unwrap();
        assert!(blackchpok_review_bootstrap::blackchpok_genesis(&bad, pin, None).is_err());
    }
    let mut review = BlackChpokPhaseReview::blackchpok_new(make()).unwrap();
    let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&ref_archive.0, &ref_anchor.0, make()).unwrap();
    let mut current = observer.blackchpok_identity().unwrap();
    blackchpok_success(blackchpok_child("initialize", &path, &hash, &archive.0, &anchor.0, None, &[]),
        &blackchpok_head(current));
    let mut prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    let native = BlackChpokAssetId::Native;
    let frame = |p: &PqdsaKeyPair, a: &PqdsaKeyPair, actor, nonce, operation| {
        let request = BlackChpokExecutionRequest { network: [9;32], actor, nonce, operation };
        let message = blackchpok_protected_message(scope, &request, 1).unwrap();
        blackchpok_protected_envelope(scope, &request, 1, &blackchpok_sign(p, &message),
            &blackchpok_sign(a, &message)).unwrap()
    };
    let mint = |recipient, amount| BlackChpokOperation::Mint { asset: native, recipient, amount };
    let burn = |amount| BlackChpokOperation::Burn { asset: native, amount };
    let owner_mint = |nonce, recipient, amount| frame(&owner, &approval, [1;32], nonce, mint(recipient, amount));
    // An independently valid v3 genesis has no native authority even
    // with a correct pair of protected operation signatures.
    let mut legacy = config.clone();
    legacy[domain.len()-2] = b'3';
    drop(legacy.drain(offset+8..offset+8+120+2+96));
    let legacy_scope: [u8;48] = digest(&SHA384,&legacy).as_ref().try_into().unwrap();
    let legacy_blocks = blackchpok_review_bootstrap::blackchpok_genesis(&legacy,legacy_scope,None).unwrap();
    let legacy_request = BlackChpokExecutionRequest { network:[9;32], actor:[1;32], nonce:0, operation:mint([1;32],1) };
    let legacy_message = blackchpok_protected_message(legacy_scope,&legacy_request,1).unwrap();
    let legacy_frame = blackchpok_protected_envelope(legacy_scope,&legacy_request,1,
        &blackchpok_sign(&owner,&legacy_message),&blackchpok_sign(&approval,&legacy_message)).unwrap();
    assert!(legacy_blocks.blackchpok_propose(&[&legacy_frame]).is_err());
    let first = owner_mint(0, [1;32], 100);
    let grant = frame(&treasury, &treasury_approval, [2;32], 0,
        BlackChpokOperation::Transfer { asset: native, recipient: [1;32], amount: 20 });
    let first_burn = frame(&owner, &approval, [1;32], 1, burn(10));
    let second = owner_mint(2, [2;32], 50);
    let final_burn = frame(&owner, &approval, [1;32], 3, burn(5));
    let sequence: [&[&[u8]];5] = [&[], &[&first], &[&grant,&first_burn], &[&second], &[&final_burn]];
    for (index, frames) in sequence.into_iter().enumerate() {
        let blocks = review.blackchpok_blocks();
        let before = blocks.blackchpok_head();
        match index {
            0 => assert!(blocks.blackchpok_propose(&[&first]).is_err()),
            1 => {
                let a = owner_mint(0, [1;32], 60);
                let b = owner_mint(1, [2;32], 60);
                assert!(blocks.blackchpok_propose(&[&a,&b]).is_err());
                for bad in [owner_mint(0,[1;32],101),owner_mint(0,[3;32],1),
                    owner_mint(0,[1;32],u128::MAX),
                    frame(&treasury,&treasury_approval,[2;32],0,mint([2;32],1)),
                    frame(&owner,&owner,[1;32],0,mint([1;32],1))] {
                    assert!(blocks.blackchpok_propose(&[&bad]).is_err());
                }
                assert!(blocks.blackchpok_propose(&[&legacy_frame]).is_err());
                let mut damaged = first.clone();
                *damaged.last_mut().unwrap() ^= 1;
                assert!(blocks.blackchpok_propose(&[&damaged]).is_err());
            }
            2 => {
                assert!(blocks.blackchpok_propose(&[&first]).is_err());
                let invalid = frame(&owner,&approval,[1;32],1,burn(111));
                assert!(blocks.blackchpok_propose(&[&invalid]).is_err());
            }
            3 => {
                assert!(blocks.blackchpok_propose(&[&owner_mint(2,[2;32],51)]).is_err());
                assert!(blocks.blackchpok_propose(&[&second,&owner_mint(3,[1;32],1)]).is_err());
            }
            4 => assert!(blocks.blackchpok_propose(&[&owner_mint(3,[1;32],1)]).is_err()),
            _ => unreachable!(),
        }
        assert_eq!(blocks.blackchpok_head(), before);
        let proposal = blocks.blackchpok_propose(frames).unwrap();
        let value = BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal,0).unwrap().block);
        let prevote = blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Prevote,value);
        let precommit = blackchpok_certificate(blocks,&keys,BlackChpokVotePhase::Precommit,value);
        let bundle = BlackChpokPublicBundle { round:0, proposal:&proposal, prevote:&prevote,
            precommit:&precommit }.blackchpok_encode().unwrap();
        // Wrong phase cannot commit an otherwise valid mint.
        assert!(review.blackchpok_accept(&proposal,0,&prevote,&prevote).is_err());
        assert_eq!(review.blackchpok_blocks().blackchpok_head(),before);
        current = observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal,0,&prevote,&precommit).unwrap(),current.head);
        blackchpok_success(blackchpok_pipe(&path,&hash,&archive.0,&anchor.0,prior,&bundle),&blackchpok_head(current));
        prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        blackchpok_success(blackchpok_child("head",&path,&hash,&archive.0,&anchor.0,Some(prior),&[]),&blackchpok_head(current));
    }
    let ledger = review.blackchpok_blocks().blackchpok_ledger();
    let metadata = ledger.blackchpok_asset(native).unwrap();
    assert_eq!(metadata.lifetime_issued,cap);
    assert_eq!(metadata.burned,15);
    assert_eq!(metadata.blackchpok_circulating().unwrap(),cap-15);
    assert_eq!(ledger.blackchpok_next_nonce([1;32]),4);
    assert_eq!(ledger.blackchpok_next_nonce([2;32]),1);
    ledger.blackchpok_audit().unwrap();
    for (actor,amount) in [([1;32],115u128),([2;32],cap-130)] {
        assert_eq!(observer.blackchpok_balance(native,actor).unwrap().unwrap().amount,amount);
        let args = [OsString::from("native"),OsString::from(blackchpok_hex(&actor))];
        let expected = blackchpok_head(current) + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} CHPOK 8 {cap} {cap} 15 0\n");
        blackchpok_success(blackchpok_child("balance",&path,&hash,&archive.0,&anchor.0,Some(prior),&args),&expected);
    }
}

#[test]
fn blackchpok_recoverable_wallet_delayed_rotation_and_archive_replay() {
    use blackchpok_chain_core::blackchpok_chain_admission::{
        BlackChpokRecoveryAction as A, BlackChpokRecoveryIntent,
        blackchpok_recovery_message, blackchpok_recovery_envelope,
        blackchpok_protected_message, blackchpok_protected_envelope,
    };
    let root = BlackChpokProcessDir::blackchpok_new();
    let archive = BlackChpokProcessDir::blackchpok_new();
    let anchor = BlackChpokProcessDir::blackchpok_new();
    let ref_archive = BlackChpokProcessDir::blackchpok_new();
    let ref_anchor = BlackChpokProcessDir::blackchpok_new();
    let primary = blackchpok_key();
    let approval = blackchpok_key();
    let offline = blackchpok_key();
    let new_primary = blackchpok_key();
    let new_approval = blackchpok_key();
    let new_offline = blackchpok_key();
    let final_primary = blackchpok_key();
    let donor = blackchpok_key();
    let donor_approval = blackchpok_key();
    let donor_offline = blackchpok_key();
    let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
    let mut config = blackchpok_config(&primary, &keys);
    let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1\0";
    config[domain.len()-2] = b'3';
    let delay_offset = domain.len() + 32 + 8 + 48 + 1 + 12 + 4;
    // The fixture header originally contains one actor. Preserve sorted IDs
    // and add an independent donor to test incoming credits during a freeze.
    config[delay_offset-2..delay_offset].copy_from_slice(&2u16.to_be_bytes());
    drop(config.splice(delay_offset..delay_offset, 2u64.to_be_bytes()));
    config.extend_from_slice(&blackchpok_public(&approval));
    config.extend_from_slice(&blackchpok_public(&offline));
    config.extend_from_slice(&[2;32]);
    config.extend_from_slice(&blackchpok_public(&donor));
    config.extend_from_slice(&blackchpok_public(&donor_approval));
    config.extend_from_slice(&blackchpok_public(&donor_offline));
    let scope: [u8;48] = digest(&SHA384, &config).as_ref().try_into().unwrap();
    let path = root.0.join("blackchpok_recovery_genesis.bin");
    std::fs::write(&path, &config).unwrap();
    let hash = blackchpok_hex(&scope);
    let make = || blackchpok_review_bootstrap::blackchpok_genesis(&config, scope, None).unwrap();
    let mut review = BlackChpokPhaseReview::blackchpok_new(make()).unwrap();
    let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&ref_archive.0, &ref_anchor.0, make()).unwrap();
    let mut current = observer.blackchpok_identity().unwrap();
    blackchpok_success(blackchpok_child("initialize", &path, &hash, &archive.0, &anchor.0, None, &[]),
        &blackchpok_head(current));
    let wallet = |p: &PqdsaKeyPair, a: &PqdsaKeyPair, epoch, nonce, operation| {
        let request = BlackChpokExecutionRequest { network: [9;32], actor: [1;32], nonce, operation };
        let message = blackchpok_protected_message(scope, &request, epoch).unwrap();
        blackchpok_protected_envelope(scope, &request, epoch, &blackchpok_sign(p, &message),
            &blackchpok_sign(a, &message)).unwrap()
    };
    let intent = |action, epoch, nonce, height, replacement| BlackChpokRecoveryIntent {
        scope, network: [9;32], actor: [1;32], epoch, nonce, height, action, replacement };
    let recovery = |i: &BlackChpokRecoveryIntent, signers: &[&PqdsaKeyPair]| {
        let message = blackchpok_recovery_message(i).unwrap();
        let signatures: Vec<_> = signers.iter().map(|key| blackchpok_sign(key, &message)).collect();
        blackchpok_recovery_envelope(i, &signatures).unwrap()
    };
    let asset = BlackChpokAssetId::Issued { creator: [1;32], nonce: 0 };
    let transfer = || BlackChpokOperation::Transfer { asset, recipient: [2;32], amount: 10 };
    let create = wallet(&primary, &approval, 1, 0, BlackChpokOperation::CreateAsset {
        symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed });
    let donor_frame = |nonce, operation| {
        let request = BlackChpokExecutionRequest { network: [9;32], actor: [2;32], nonce, operation };
        let message = blackchpok_protected_message(scope, &request, 1).unwrap();
        blackchpok_protected_envelope(scope, &request, 1, &blackchpok_sign(&donor, &message),
            &blackchpok_sign(&donor_approval, &message)).unwrap()
    };
    let gift = BlackChpokAssetId::Issued { creator: [2;32], nonce: 0 };
    let donor_create = donor_frame(0, BlackChpokOperation::CreateAsset {
        symbol: "GIFT".into(), decimals: 2, initial: 50, policy: BlackChpokSupplyPolicy::Fixed });
    let donor_credit = donor_frame(1, BlackChpokOperation::Transfer { asset: gift, recipient: [1;32], amount: 7 });
    let first = intent(A::ReplacePrimary, 1, 1, 2, blackchpok_public(&new_primary));
    let first_frame = recovery(&first, &[&approval, &offline, &new_primary]);
    let cancel = intent(A::Cancel, 1, 2, 3, blackchpok_public(&new_primary));
    let cancel_frame = recovery(&cancel, &[&primary, &approval]);
    let second = intent(A::ReplacePrimary, 1, 3, 4, blackchpok_public(&new_primary));
    let second_frame = recovery(&second, &[&approval, &offline, &new_primary]);
    let third = intent(A::ReplaceApproval, 2, 5, 7, blackchpok_public(&new_approval));
    let third_frame = recovery(&third, &[&new_primary, &offline, &new_approval]);
    let new_spend = wallet(&new_primary, &approval, 2, 4, transfer());
    let final_spend = wallet(&new_primary, &new_approval, 3, 6, transfer());
    // Both working factors can replace a lost offline key, but the old
    // offline key cannot authorize its own replacement. Cancellation and
    // activation retain the same account, balances and monotonic nonce.
    let offline_first = intent(A::ReplaceOffline, 3, 7, 10, blackchpok_public(&new_offline));
    let offline_first_frame = recovery(&offline_first, &[&new_primary, &new_approval, &new_offline]);
    let offline_cancel = intent(A::Cancel, 3, 8, 11, blackchpok_public(&new_offline));
    let offline_cancel_frame = recovery(&offline_cancel, &[&new_primary, &new_approval]);
    let offline_second = intent(A::ReplaceOffline, 3, 9, 12, blackchpok_public(&new_offline));
    let offline_second_frame = recovery(&offline_second, &[&new_primary, &new_approval, &new_offline]);
    let recovered = intent(A::ReplacePrimary, 4, 10, 14, blackchpok_public(&final_primary));
    let recovered_frame = recovery(&recovered, &[&new_approval, &new_offline, &final_primary]);
    let recovered_spend = wallet(&final_primary, &new_approval, 5, 11, transfer());
    let sequence: [&[&[u8]];16] = [&[&create, &donor_create], &[&first_frame], &[&cancel_frame], &[&second_frame],
        &[&donor_credit], &[&new_spend], &[&third_frame], &[], &[&final_spend],
        &[&offline_first_frame], &[&offline_cancel_frame], &[&offline_second_frame],
        &[], &[&recovered_frame], &[], &[&recovered_spend]];
    let mut prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    for (index, frames) in sequence.into_iter().enumerate() {
        let height = index as u64 + 1;
        let blocks = review.blackchpok_blocks();
        let before = blocks.blackchpok_head();
        let mut rejected = Vec::new();
        match height {
            2 => {
                // Neither an offline key alone nor a stolen primary can reset.
                rejected.push(recovery(&first, &[&offline, &offline, &new_primary]));
                rejected.push(recovery(&first, &[&primary, &offline, &new_primary]));
                rejected.push(recovery(&first, &[&approval, &offline, &approval]));
                let validator = intent(A::ReplacePrimary, 1, 1, 2, blackchpok_public(&keys[0]));
                rejected.push(recovery(&validator, &[&approval, &offline, &keys[0]]));
                let wrong_height = BlackChpokRecoveryIntent { height: 3, ..first };
                rejected.push(recovery(&wrong_height, &[&approval, &offline, &new_primary]));
                assert!(blocks.blackchpok_propose(&[&first_frame, &first_frame]).is_err());
                assert_eq!(blocks.blackchpok_head(), before);
            }
            3 => {
                rejected.push(wallet(&primary, &approval, 1, 2, transfer()));
                rejected.push(first_frame.clone());
                rejected.push(recovery(&cancel, &[&approval, &offline]));
            }
            4 => rejected.push(first_frame.clone()),
            5 => {
                rejected.push(new_spend.clone());
                rejected.push(wallet(&primary, &approval, 1, 4, transfer()));
            }
            6 => {
                rejected.push(wallet(&primary, &approval, 1, 4, transfer()));
                rejected.push(wallet(&primary, &approval, 2, 4, transfer()));
            }
            7 => {
                let retired = intent(A::ReplaceApproval, 2, 5, 7, blackchpok_public(&primary));
                rejected.push(recovery(&retired, &[&new_primary, &offline, &primary]));
            }
            8 => rejected.push(final_spend.clone()),
            9 => rejected.push(wallet(&new_primary, &approval, 3, 6, transfer())),
            10 => {
                rejected.push(recovery(&offline_first, &[&new_primary, &offline, &new_offline]));
                rejected.push(recovery(&offline_first, &[&offline, &new_approval, &new_offline]));
                rejected.push(recovery(&offline_first, &[&new_primary, &new_primary, &new_offline]));
                rejected.push(recovery(&offline_first, &[&new_primary, &new_approval, &offline]));
                let reused = intent(A::ReplaceOffline, 3, 7, 10, blackchpok_public(&donor_offline));
                rejected.push(recovery(&reused, &[&new_primary, &new_approval, &donor_offline]));
            }
            11 => {
                rejected.push(wallet(&new_primary, &new_approval, 3, 8, transfer()));
                rejected.push(recovery(&offline_cancel, &[&new_primary, &offline]));
            }
            12 => rejected.push(offline_first_frame.clone()),
            13 => {
                rejected.push(wallet(&new_primary, &new_approval, 3, 10, transfer()));
                rejected.push(recovered_frame.clone());
            }
            14 => {
                // After activation the old offline credential is no longer
                // sufficient even with the surviving valid spend factor.
                rejected.push(recovery(&recovered, &[&new_approval, &offline, &final_primary]));
                let retired = intent(A::ReplaceOffline, 4, 10, 14, blackchpok_public(&offline));
                rejected.push(recovery(&retired, &[&new_primary, &new_approval, &offline]));
                rejected.push(wallet(&new_primary, &new_approval, 3, 10, transfer()));
            }
            15 => rejected.push(recovered_spend.clone()),
            16 => rejected.push(wallet(&new_primary, &new_approval, 5, 11, transfer())),
            _ => {}
        }
        for bad in rejected {
            assert!(blocks.blackchpok_propose(&[&bad]).is_err(), "Invalid recovery accepted at {height}");
            assert_eq!(blocks.blackchpok_head(), before);
        }
        let proposal = blocks.blackchpok_propose(frames).unwrap();
        let value = BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Prevote, value);
        let precommit = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Precommit, value);
        let bundle = BlackChpokPublicBundle { round: 0, proposal: &proposal, prevote: &prevote,
            precommit: &precommit }.blackchpok_encode().unwrap();
        if height == 6 {
            // Activation is staged at the start of the block. Even valid
            // phase quorums over an invalid spend must not publish the new
            // epoch or advance the accepted archive.
            let mut tampered = proposal.clone();
            *tampered.last_mut().unwrap() ^= 1;
            let wrong_value = BlackChpokPhaseValue::Block(digest(&SHA384, &tampered).as_ref().try_into().unwrap());
            let pv = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Prevote, wrong_value);
            let pc = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Precommit, wrong_value);
            let invalid = BlackChpokPublicBundle { round: 0, proposal: &tampered, prevote: &pv,
                precommit: &pc }.blackchpok_encode().unwrap();
            assert!(observer.blackchpok_ingest(&invalid).is_err());
            assert_eq!(observer.blackchpok_identity().unwrap(), current);
            assert!(review.blackchpok_accept(&tampered, 0, &pv, &pc).is_err());
            assert_eq!(review.blackchpok_blocks().blackchpok_head(), before);
            blackchpok_failure(blackchpok_pipe(&path, &hash, &archive.0, &anchor.0, prior, &invalid), 4);
            blackchpok_success(blackchpok_child("head", &path, &hash, &archive.0, &anchor.0, Some(prior), &[]),
                &blackchpok_head(current));
        }
        current = observer.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal, 0, &prevote, &precommit).unwrap(), current.head);
        blackchpok_success(blackchpok_pipe(&path, &hash, &archive.0, &anchor.0, prior, &bundle),
            &blackchpok_head(current));
        prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        blackchpok_success(blackchpok_child("head", &path, &hash, &archive.0, &anchor.0, Some(prior), &[]),
            &blackchpok_head(current));
        if height == 5 {
            assert_eq!(observer.blackchpok_balance(gift, [1;32]).unwrap().unwrap().amount, 7);
            let args = [OsString::from(format!("{}:0", blackchpok_hex(&[2;32]))),
                OsString::from(blackchpok_hex(&[1;32]))];
            let expected = blackchpok_head(current) + "BLACKCHPOK_REVIEW_BALANCE_V1 7 GIFT 2 50 50 0 0\n";
            blackchpok_success(blackchpok_child("balance", &path, &hash, &archive.0, &anchor.0, Some(prior), &args), &expected);
        }
    }
    assert_eq!(current.head.height, 16);
    assert_eq!(review.blackchpok_blocks().blackchpok_ledger().blackchpok_next_nonce([1;32]), 12);
    for (account, amount) in [([1;32],70u128), ([2;32],30u128)] {
        let args = [OsString::from(format!("{}:0", blackchpok_hex(&[1;32]))),
            OsString::from(blackchpok_hex(&account))];
        let expected = blackchpok_head(current)
            + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n");
        blackchpok_success(blackchpok_child("balance", &path, &hash, &archive.0, &anchor.0, Some(prior), &args), &expected);
    }
}

#[path = "../src/blackchpok_review_bootstrap.rs"]
mod blackchpok_review_bootstrap;
#[path = "../src/blackchpok_validator_protocol.rs"]
mod blackchpok_validator_protocol;

struct BlackChpokValidatorChild {
    child: std::process::Child,
    requests: Option<std::sync::mpsc::Sender<Vec<u8>>>,
    responses: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    floor: Vec<u8>,
    _roots: Vec<BlackChpokProcessDir>,
}

impl BlackChpokValidatorChild {
    fn blackchpok_spawn(index: usize) -> Self {
        use std::process::{Command, Stdio};
        use blackchpok_validator_protocol::{blackchpok_read_frame, blackchpok_write_frame};
        let roots: Vec<_> = (0..6).map(|_| BlackChpokProcessDir::blackchpok_new()).collect();
        let mut child = Command::new(env!("CARGO_BIN_EXE_blackchpok_validator_review"))
            .arg(index.to_string()).args(roots.iter().map(|root| &root.0))
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (send, receive) = std::sync::mpsc::channel::<Vec<u8>>();
        let (reply, responses) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            if reply.send(blackchpok_read_frame(&mut output)).is_err() { return; }
            while let Ok(request) = receive.recv() {
                let response = blackchpok_write_frame(&mut input, &request)
                    .and_then(|_| blackchpok_read_frame(&mut output));
                let failed = response.is_err();
                if reply.send(response).is_err() || failed { break; }
            }
        });
        Self { child, requests: Some(send), responses, worker: Some(worker),
            floor: Vec::new(), _roots: roots }
    }

    fn blackchpok_receive(&self) -> Vec<u8> {
        self.responses.recv_timeout(std::time::Duration::from_secs(30))
            .expect("Validator process response deadline").expect("Validator process pipe")
    }

    fn blackchpok_request(&self, bytes: Vec<u8>) -> Vec<u8> {
        self.requests.as_ref().unwrap().send(bytes).unwrap();
        self.blackchpok_receive()
    }

    fn blackchpok_command(&self, command: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = vec![command];
        bytes.extend_from_slice(&self.floor);
        bytes.extend_from_slice(payload);
        self.blackchpok_request(bytes)
    }

    fn blackchpok_retain(&mut self, floor: Vec<u8>) {
        use blackchpok_validator_protocol::BLACKCHPOK_FLOOR_BYTES;
        assert_eq!(floor.len(), BLACKCHPOK_FLOOR_BYTES);
        if !self.floor.is_empty() {
            let previous = u64::from_be_bytes(self.floor[..8].try_into().unwrap());
            let next = u64::from_be_bytes(floor[..8].try_into().unwrap());
            assert_eq!(next, previous + 1);
        }
        self.floor = floor;
    }

    fn blackchpok_stop(&mut self) {
        use blackchpok_validator_protocol::BLACKCHPOK_STOP;
        assert_eq!(self.blackchpok_command(BLACKCHPOK_STOP, &[]), vec![BLACKCHPOK_STOP]);
        self.requests.take();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(std::time::Instant::now() < deadline, "Validator stop deadline");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.worker.take().unwrap().join().unwrap();
    }
}

impl Drop for BlackChpokValidatorChild {
    fn drop(&mut self) {
        self.requests.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

#[path = "support/blackchpok_validator_scenario.rs"]
mod blackchpok_validator_scenario;

impl blackchpok_validator_scenario::BlackChpokValidatorHarness for BlackChpokValidatorChild {
    fn blackchpok_receive(&mut self) -> Vec<u8> { BlackChpokValidatorChild::blackchpok_receive(self) }
    fn blackchpok_request(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        BlackChpokValidatorChild::blackchpok_request(self, bytes)
    }
    fn blackchpok_floor(&self) -> &[u8] { &self.floor }
    fn blackchpok_retain(&mut self, floor: Vec<u8>) { BlackChpokValidatorChild::blackchpok_retain(self, floor) }
    fn blackchpok_stop(&mut self) { BlackChpokValidatorChild::blackchpok_stop(self) }
}

#[test]
fn blackchpok_independent_validator_processes_finalize_two_blocks_without_key_export() {
    for protected in [false, true] {
        let mut nodes: Vec<_> = (0..3).map(BlackChpokValidatorChild::blackchpok_spawn).collect();
        let archive = BlackChpokProcessDir::blackchpok_new();
        let anchor = BlackChpokProcessDir::blackchpok_new();
        blackchpok_validator_scenario::blackchpok_run_scenario(&mut nodes, &archive.0, &anchor.0, protected);
    }
}


#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../src/blackchpok_host_lease.rs"]
mod blackchpok_host_lease;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "../../src/blackchpok_unix_host_lease.rs"]
mod blackchpok_host_lease;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[test]
#[ignore = "requires isolated host-wide role lease provisioning; mandatory native CI runs explicitly"]
fn blackchpok_native_roles_export_and_independently_verify_two_blocks() {
    // Keep historical v1 regression coverage while adding protected v2,
    // under the existing serialized mandatory native CI gate.
    blackchpok_native_roles_scenario(false);
    blackchpok_native_roles_scenario(true);
    if std::env::var_os("BLACKCHPOK_TEST_IDE_QUERY_BIN").is_some() {
        println!("BLACKCHPOK_CHAIN_LIGHT_IDE_QUERY_VERTICAL_OK");
        #[cfg(any(target_os="linux",target_os="macos"))]
        println!("BLACKCHPOK_RETAINED_SERVICE_IDE_CACHE_VERTICAL_OK");
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn blackchpok_native_roles_scenario(protected: bool) {
    use blackchpok_host_lease::{BlackChpokHostLease, BlackChpokHostRole};
    use blackchpok_archive_child::blackchpok_child_with_prefix;
    let chain = Path::new(env!("CARGO_BIN_EXE_blackchpok_chain"));
    let light = Path::new(env!("CARGO_BIN_EXE_blackchpok_light_node"));
    let root = BlackChpokProcessDir::blackchpok_new();
    let chain_archive = BlackChpokProcessDir::blackchpok_new();
    let chain_anchor = BlackChpokProcessDir::blackchpok_new();
    let light_archive = BlackChpokProcessDir::blackchpok_new();
    let light_anchor = BlackChpokProcessDir::blackchpok_new();
    let actor = blackchpok_key();
    let device = blackchpok_key();
    let keys: Vec<_> = (0..4).map(|_| blackchpok_key()).collect();
    // Run in the existing serialized native role gate; not a competing
    // test that could steal the host role lease. Dedicated public fixture.
    if !protected{
        for (exe,name) in [(chain,"BlackChpok Chain"),(light,"BlackChpok Light Node")]{
            let output=std::process::Command::new(exe).arg("--version").output().unwrap();
            blackchpok_success(output,&format!("{name} {}\n",env!("CARGO_PKG_VERSION")));
            blackchpok_failure(std::process::Command::new(exe).args(["--version","extra"]).output().unwrap(),2);
        }
        if let Some(ide)=std::env::var_os("BLACKCHPOK_TEST_IDE_QUERY_BIN"){
            blackchpok_success(std::process::Command::new(&ide).arg("--version").output().unwrap(),
                &format!("BlackChpok IDE {}\n",env!("CARGO_PKG_VERSION")));
            let invalid=std::process::Command::new(&ide).args(["--version","extra"]).output().unwrap();
            assert_eq!(invalid.status.code(),Some(2));assert!(invalid.stdout.is_empty());
        }
        use blackchpok_crypto::blackchpok_discovery_hint::{blackchpok_discovery_message,BlackChpokDiscoveryRole as R};
        use aws_lc_rs::digest::SHA256;
        let key=blackchpok_key();
        let public=blackchpok_public(&key);
        let pin=blackchpok_hex(digest(&SHA384,&public).as_ref());
        let network=blackchpok_hex(&[5;48]);
        let message=blackchpok_discovery_message([5;48],digest(&SHA384,&public).as_ref().try_into().unwrap(),R::Ide,100).unwrap();
        let mut proof=public.to_vec();proof.extend_from_slice(&message);proof.extend_from_slice(&blackchpok_sign(&key,&message));
        let path=root.0.join("discovery_proof.bin");
        std::fs::write(&path,&proof).unwrap();
        let args:Vec<OsString>=vec![network.clone().into(),pin.clone().into(),"ide".into(),"101".into(),"100".into(),
            path.clone().into_os_string(),"confirm-discovery-proof".into()];
        let call=|exe:&Path,fields:&[OsString]|std::process::Command::new(exe).args(["review","discovery-proof"]).args(fields).output().unwrap();
        let expected=|role:&str|format!("BLACKCHPOK_DISCOVERY_OFFLINE_V1 {role} {network} {pin} ide 101 100 220\n");
        for (exe,role) in [(chain,"chain"),(light,"light")]{
            blackchpok_success(call(exe,&args),&expected(role));
            let mut bad=args.clone();bad[2]="chain".into();
            blackchpok_failure(call(exe,&bad),4);
            bad=args.clone();bad[3]="220".into();
            blackchpok_failure(call(exe,&bad),4);
            bad=args.clone();bad[6]="no-confirm".into();
            blackchpok_failure(call(exe,&bad),2);
        }
        if let Some(ide)=std::env::var_os("BLACKCHPOK_TEST_IDE_QUERY_BIN"){
            let exe=light.canonicalize().unwrap();
            let hash=blackchpok_hex(digest(&SHA256,&std::fs::read(&exe).unwrap()).as_ref());
            let mut fields=vec![exe.into_os_string(),hash.into()];
            fields.extend_from_slice(&args);
            let call_ide=|fields:&[OsString]|std::process::Command::new(&ide).arg("--discovery-proof").args(fields).output().unwrap();
            blackchpok_success(call_ide(&fields),&expected("light"));
            fields[1]="11".repeat(32).into();
            let refused=call_ide(&fields);
            assert_eq!(refused.status.code(),Some(2));assert!(refused.stdout.is_empty());
            assert_eq!(refused.stderr,b"BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Scope\n");
        }
        let mut damaged=proof.clone();*damaged.last_mut().unwrap()^=1;
        std::fs::write(&path,&damaged).unwrap();
        blackchpok_failure(call(light,&args),4);
        assert_eq!(std::fs::read(path).unwrap(),damaged);
    }
    let config = root.0.join("public_genesis.bin");
    use blackchpok_chain_core::blackchpok_chain_admission::{BlackChpokApprovalPin,
        blackchpok_protected_message, blackchpok_protected_envelope};
    let mut bytes = blackchpok_config(&actor, &keys);
    let domain = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1\0";
    assert!(bytes.starts_with(domain));
    if protected {
        bytes[domain.len()-2] = b'2';
        bytes.extend_from_slice(&blackchpok_public(&device));
    }
    let scope: [u8;48] = digest(&SHA384, &bytes).as_ref().try_into().unwrap();
    let config_hash = blackchpok_hex(&scope);
    std::fs::write(&config, &bytes).unwrap();
    let make = || {
        if !protected { return blackchpok_genesis(&actor, &keys); }
        let members: Vec<_> = keys.iter().enumerate().map(|(i, key)| BlackChpokValidator {
            id: [(i+1) as u8;32], public: blackchpok_public(key),
        }).collect();
        BlackChpokReviewBlocks::blackchpok_new_protected([9;32], 8,
            BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 }, scope,
            &[BlackChpokApprovalPin { actor: [1;32], epoch: 1, primary: blackchpok_public(&actor),
                approval: blackchpok_public(&device) }],
            BlackChpokValidatorSet::blackchpok_new([9;32], 1, &members).unwrap(), [7;48]).unwrap()
    };
    let protected_frame = |nonce, operation| {
        if !protected { return blackchpok_frame(&actor, nonce, operation); }
        let request = BlackChpokExecutionRequest { network: [9;32], actor: [1;32], nonce, operation };
        let message = blackchpok_protected_message(scope, &request, 1).unwrap();
        blackchpok_protected_envelope(scope, &request, 1, &blackchpok_sign(&actor, &message),
            &blackchpok_sign(&device, &message)).unwrap()
    };
    let mut review = BlackChpokPhaseReview::blackchpok_new(make()).unwrap();
    let reference_root = BlackChpokProcessDir::blackchpok_new();
    let reference_anchor = BlackChpokProcessDir::blackchpok_new();
    let mut reference = BlackChpokPublicObserver::blackchpok_initialize(&reference_root.0,
        &reference_anchor.0, make()).unwrap();
    let call_chain = |mode: &str, floor, extra: &[OsString], input: Option<&[u8]>|
        blackchpok_child_with_prefix(chain, &["review"], mode, &config, &config_hash,
            &chain_archive.0, &chain_anchor.0, floor, extra, input);
    let call_light = |mode: &str, floor, extra: &[OsString], input: Option<&[u8]>|
        blackchpok_child_with_prefix(light, &["review"], mode, &config, &config_hash,
            &light_archive.0, &light_anchor.0, floor, extra, input);
    let first = reference.blackchpok_identity().unwrap();
    // A second process using another directory cannot claim the same role.
    let lease = BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::Chain).unwrap();
    blackchpok_failure(call_chain("initialize", None, &[], None), 6);
    assert!(std::fs::read_dir(&chain_archive.0).unwrap().next().is_none());
    // Different role can run independently while Chain's host lease is held.
    blackchpok_success(call_light("initialize", None, &[], None), &blackchpok_head(first));
    drop(lease);
    blackchpok_success(call_chain("initialize", None, &[], None), &blackchpok_head(first));
    let light_lease = BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::LightNode).unwrap();
    let initial_floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(first);
    blackchpok_failure(call_light("head", Some(initial_floor), &[], None), 6);
    blackchpok_success(call_chain("head", Some(initial_floor), &[], None), &blackchpok_head(first));
    drop(light_lease);
    // Actual product entrypoint; no network, registration or extra role.
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryRetention;
    let native=BlackChpokProcessDir::blackchpok_new();
    let host=BlackChpokProcessDir::blackchpok_new();
    let retained_cache=BlackChpokProcessDir::blackchpok_new();
    let native_profile=[81;48];let host_profile=[82;48];
    for (root,profile) in [(&native.0,native_profile),(&host.0,host_profile)]{
        BlackChpokHistoryRetention::blackchpok_initialize(root,&light_archive.0,&light_anchor.0,
            scope,profile,initial_floor,true).unwrap();
    }
    // The independent archive reviewer can read a pinned public cache
    // while the native Light Node is running; never start another node.
    #[cfg(any(target_os="linux",target_os="macos"))]
    let cache_query=|cache:&Path,height:u64,expected:&[u8]|{
        let Some(ide)=std::env::var_os("BLACKCHPOK_TEST_IDE_QUERY_BIN")else{return;};
        let ide=PathBuf::from(ide);
        let reviewer=Path::new(env!("CARGO_BIN_EXE_blackchpok_archive_review"));
        let pin=blackchpok_hex(digest(&SHA384,expected).as_ref());
        let height=height.to_string();
        let query=|pin:&str|blackchpok_child_with_prefix(&ide,&["--review-cache-query"],
            reviewer.to_str().unwrap(),cache,&config_hash,Path::new(&height),Path::new(pin),None,&[],None);
        blackchpok_success(query(&pin),std::str::from_utf8(expected).unwrap());
        let denied=query(&"ff".repeat(48));
        assert_eq!(denied.status.code(),Some(2));
        assert!(denied.stdout.is_empty());
        assert_eq!(denied.stderr,b"BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Role(4)\n");
        // The same actual IDE executable now verifies the exact pinned
        // public cache without executing an external archive reviewer.
        let direct=|pin:&str|std::process::Command::new(&ide).arg("--retained-cache-query")
            .arg(cache).arg(&config_hash).arg(&height).arg(pin).output().unwrap();
        blackchpok_success(direct(&pin),std::str::from_utf8(expected).unwrap());
        let denied=direct(&"ff".repeat(48));
        assert_eq!(denied.status.code(),Some(2));assert!(denied.stdout.is_empty());
        assert_eq!(denied.stderr,b"BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Scope\n");
    };
    let service=|exe:&Path,cache:&Path|{
        let mut command=std::process::Command::new(exe);
        command.args(["service","retained-offline"]).arg(&config).arg(&config_hash)
            .arg(&light_archive.0).arg(&light_anchor.0).arg("0").arg(blackchpok_hex(&initial_floor.record_digest))
            .arg(&native.0).arg(blackchpok_hex(&native_profile)).arg("0")
            .arg(&host.0).arg(blackchpok_hex(&host_profile)).arg(cache)
            .arg("confirm-retained-offline");
        command
    };
    assert_eq!(service(chain,&retained_cache.0).output().unwrap().status.code(),Some(2));
    let check_light=|exe:&Path,cache:&Path|{
        let configured=service(exe,cache);
        let mut command=std::process::Command::new(exe);
        command.arg("service-check").args(configured.get_args().skip(1));
        command
    };
    blackchpok_success(check_light(light,&retained_cache.0).output().unwrap(),
        "BLACKCHPOK_SERVICE_CHECK_V1 light-node retained-only\n");
    if let Some(ide)=std::env::var_os("BLACKCHPOK_TEST_IDE_QUERY_BIN"){
        let installation=BlackChpokProcessDir::blackchpok_new();
        let installed=installation.0.join(light.file_name().unwrap());
        std::fs::copy(light,&installed).unwrap();
        let pin=blackchpok_hex(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256,
            &std::fs::read(&installed).unwrap()).as_ref());
        let query=|pin:&str,cache:&Path,extra:&[OsString]|{
            let native=check_light(light,cache);
            std::process::Command::new(&ide).args(["--service-preflight",pin]).arg(&installed)
                .args(native.get_args().skip(1)).args(extra).output().unwrap()
        };
        blackchpok_success(query(&pin,&retained_cache.0,&[]),"BLACKCHPOK_SERVICE_CHECK_V1 light-node retained-only\n");
        for (output,error) in [
            (query(&"ff".repeat(32),&retained_cache.0,&[]),"Scope"),
            (query(&pin,&retained_cache.0.join("missing"),&[]),"Role(7)"),
            (query(&pin,&retained_cache.0,&["recover-target".into()]),"Arguments"),
        ]{
            assert_eq!(output.status.code(),Some(2),"{output:?}");
            assert!(output.stdout.is_empty());
            assert_eq!(output.stderr,format!("BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 {error}\n").as_bytes());
        }
        assert!(!retained_cache.0.join("missing").exists());
    }
    assert!(std::fs::read_dir(&retained_cache.0).unwrap().next().is_none());
    assert_eq!(check_light(chain,&retained_cache.0).output().unwrap().status.code(),Some(2));
    let missing=retained_cache.0.join("absent");
    let refused=check_light(light,&missing).output().unwrap();
    assert_eq!(refused.status.code(),Some(7));
    assert!(refused.stdout.is_empty()&&!missing.exists());
    let refused=check_light(light,&retained_cache.0).args(["recover-target","1",&"01".repeat(48)]).output().unwrap();
    assert_eq!(refused.status.code(),Some(2));
    assert!(std::fs::read_dir(&retained_cache.0).unwrap().next().is_none());
    #[cfg(windows)]
    {
        // Not launched by SCM; must not fall back to a console process.
        assert_eq!(service(light,&retained_cache.0).output().unwrap().status.code(),Some(7));
        assert!(std::fs::read_dir(&retained_cache.0).unwrap().next().is_none());
    }
    #[cfg(any(target_os="linux",target_os="macos"))]
    {
        // Disposable fixture only: temporarily remove the native archive
        // lease marker from its original pathname, keeping its exact bytes.
        // A service restart must refuse rather than silently re-provision.
        let saved=BlackChpokProcessDir::blackchpok_new();
        let marker=light_archive.0.join("blackchpok_storage.lock");
        let backup=saved.0.join("original.lock");
        std::fs::rename(&marker,&backup).unwrap();
        let refused=service(light,&retained_cache.0).output().unwrap();
        assert_eq!(refused.status.code(),Some(7));
        assert!(refused.stdout.is_empty());
        assert!(!marker.exists());
        assert!(std::fs::read_dir(&retained_cache.0).unwrap().next().is_none());
        std::fs::rename(&backup,&marker).unwrap();
        let expected_snapshot=call_light("explorer-snapshot",Some(initial_floor),&[],None);
        assert!(expected_snapshot.status.success());
        let mut child=service(light,&retained_cache.0).stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        blackchpok_wait_service_ready(&mut child,"light-node");
        let snapshot=retained_cache.0.join("blackchpok_review_0000000000000002.bin");
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
        while !snapshot.is_file(){
            if child.try_wait().unwrap().is_some()||std::time::Instant::now()>=deadline{
                let _=child.kill();let _=child.wait();panic!("retained service failed admission");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let contender=call_light("head",Some(initial_floor),&[],None);
        // Wait only for the cache publication lease, not for the native
        // service to stop. The digest comes from the prior verified query.
        while blackchpok_crypto::blackchpok_storage_lease::BlackChpokStorageLease::blackchpok_claim(&retained_cache.0).is_err(){
            if child.try_wait().unwrap().is_some()||std::time::Instant::now()>=deadline{
                let _=child.kill();let _=child.wait();panic!("retained cache not readable");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cache_query(&retained_cache.0,0,&expected_snapshot.stdout);
        assert!(child.try_wait().unwrap().is_none());
        let signalled=std::process::Command::new("/bin/kill").arg("-TERM").arg(child.id().to_string()).status();
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        let status=loop{
            if let Some(status)=child.try_wait().unwrap(){break status;}
            if std::time::Instant::now()>=deadline{
                let _=child.kill();let _=child.wait();panic!("retained service stop timeout");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        blackchpok_failure(contender,6);
        assert!(signalled.unwrap().success()&&status.success());
        let bytes=std::fs::read(snapshot).unwrap();
        assert!(std::str::from_utf8(&bytes).unwrap().contains("\"live\":false"));
        blackchpok_success(call_light("head",Some(initial_floor),&[],None),&blackchpok_head(first));

        // A separate disposable cache preserves the successful service
        // fixture above. Corrupt only its published snapshot, not the
        // ledger or either independently retained receipt. A service
        // must not report a clean stop with a known damaged public view.
        let damaged=BlackChpokProcessDir::blackchpok_new();
        let mut child=service(light,&damaged.0).stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        blackchpok_wait_service_ready(&mut child,"light-node");
        let snapshot=damaged.0.join("blackchpok_review_0000000000000002.bin");
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
        let lease=loop{
            if snapshot.is_file(){
                if let Ok(lease)=blackchpok_crypto::blackchpok_storage_lease::BlackChpokStorageLease::blackchpok_claim(&damaged.0){
                    break lease;
                }
            }
            if child.try_wait().unwrap().is_some()||std::time::Instant::now()>=deadline{
                let _=child.kill();let _=child.wait();panic!("damaged cache fixture admission timeout");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let mut corrupt=std::fs::read(&snapshot).unwrap();
        assert_eq!(corrupt,expected_snapshot.stdout);
        corrupt[0]^=1;
        std::fs::write(&snapshot,&corrupt).unwrap();
        drop(lease);
        let signal=std::process::Command::new("/bin/kill").arg("-TERM").arg(child.id().to_string()).status();
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        let status=loop{
            if let Some(status)=child.try_wait().unwrap(){break status;}
            if std::time::Instant::now()>=deadline{
                let _=child.kill();let _=child.wait();panic!("damaged cache fixture stop timeout");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(signal.unwrap().success());
        assert_eq!(status.code(),Some(7));
        assert_eq!(std::fs::read(snapshot).unwrap(),corrupt);
        blackchpok_success(call_light("head",Some(initial_floor),&[],None),&blackchpok_head(first));
        for (root,profile) in [(&native.0,native_profile),(&host.0,host_profile)]{
            let expected=blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt{
                revision:0,floor:initial_floor};
            let retained=BlackChpokHistoryRetention::blackchpok_claim(root,&light_archive.0,&light_anchor.0,
                scope,profile,initial_floor,expected).unwrap();
            assert_eq!(retained.blackchpok_receipt(scope).unwrap(),expected);
        }
    }
    blackchpok_failure(call_chain("export", Some(initial_floor), &[], None), 4);
    blackchpok_failure(call_light("export", Some(initial_floor), &[], None), 2);
    // No implicit activation and no production-scope bootstrap.
    let output = std::process::Command::new(chain).output().unwrap();
    blackchpok_failure(output, 2);
    let wrong_config = root.0.join("other_network.bin");
    let mut wrong = bytes.clone();
    let offset = domain.len();
    wrong[offset] ^= 1;
    std::fs::write(&wrong_config, &wrong).unwrap();
    let wrong_root = BlackChpokProcessDir::blackchpok_new();
    let wrong_anchor = BlackChpokProcessDir::blackchpok_new();
    blackchpok_failure(blackchpok_child_with_prefix(chain, &["review"], "initialize", &wrong_config,
        &blackchpok_hex(digest(&SHA384, &wrong).as_ref()), &wrong_root.0, &wrong_anchor.0,
        None, &[], None), 3);
    assert!(std::fs::read_dir(&wrong_root.0).unwrap().next().is_none());
    if protected {
        let legacy = blackchpok_config(&actor, &keys);
        let old_config = root.0.join("blackchpok_legacy_genesis.bin");
        std::fs::write(&old_config, &legacy).unwrap();
        blackchpok_failure(blackchpok_child_with_prefix(chain, &["review"], "head", &old_config,
            &blackchpok_hex(digest(&SHA384, &legacy).as_ref()), &chain_archive.0,
            &chain_anchor.0, Some(initial_floor), &[], None), 4);
        let mut duplicate = bytes.clone();
        let end = duplicate.len();
        duplicate[end-BLACKCHPOK_ML_DSA_PUBLIC_BYTES..].copy_from_slice(&blackchpok_public(&actor));
        let bad_config = root.0.join("blackchpok_duplicate_approval.bin");
        std::fs::write(&bad_config, &duplicate).unwrap();
        blackchpok_failure(blackchpok_child_with_prefix(chain, &["review"], "initialize", &bad_config,
            &blackchpok_hex(digest(&SHA384, &duplicate).as_ref()), &wrong_root.0, &wrong_anchor.0,
            None, &[], None), 3);
        let old_frame = blackchpok_frame(&actor, 0, BlackChpokOperation::CreateAsset {
            symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed });
        assert!(review.blackchpok_blocks().blackchpok_propose(&[&old_frame]).is_err());
    }

    let asset = BlackChpokAssetId::Issued { creator: [1;32], nonce: 0 };
    let frames = [
        protected_frame(0, BlackChpokOperation::CreateAsset { symbol: "TEST".into(),
            decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed }),
        protected_frame(1, BlackChpokOperation::Transfer { asset, recipient: [2;32], amount: 30 }),
    ];
    let mut current = first;
    let mut proofs = Vec::new();
    for frame in frames {
        let blocks = review.blackchpok_blocks();
        let proposal = blocks.blackchpok_propose(&[frame.as_slice()]).unwrap();
        let value = BlackChpokPhaseValue::Block(blocks.blackchpok_validate(&proposal, 0).unwrap().block);
        let prevote = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Prevote, value);
        let precommit = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Precommit, value);
        let bundle = BlackChpokPublicBundle { round: 0, proposal: &proposal, prevote: &prevote,
            precommit: &precommit }.blackchpok_encode().unwrap();
        let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        // Independently quorum-signed but invalid transaction: neither
        // native process may publish it, even when the validator quorum agrees.
        let mut forged = proposal.clone();
        *forged.last_mut().unwrap() ^= 1;
        let forged_value = BlackChpokPhaseValue::Block(digest(&SHA384, &forged).as_ref().try_into().unwrap());
        let pv = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Prevote, forged_value);
        let pc = blackchpok_certificate(blocks, &keys, BlackChpokVotePhase::Precommit, forged_value);
        let bad = BlackChpokPublicBundle { round: 0, proposal: &forged, prevote: &pv,
            precommit: &pc }.blackchpok_encode().unwrap();
        blackchpok_failure(call_chain("ingest-stdin", Some(prior), &[], Some(&bad)), 4);
        blackchpok_failure(call_light("ingest-stdin", Some(prior), &[], Some(&bad)), 4);
        blackchpok_success(call_chain("head", Some(prior), &[], None), &blackchpok_head(current));
        blackchpok_success(call_light("head", Some(prior), &[], None), &blackchpok_head(current));
        current = reference.blackchpok_ingest(&bundle).unwrap();
        assert_eq!(review.blackchpok_accept(&proposal, 0, &prevote, &precommit).unwrap(), current.head);
        blackchpok_success(call_chain("ingest-stdin", Some(prior), &[], Some(&bundle)), &blackchpok_head(current));
        let next = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
        blackchpok_failure(call_chain("export", Some(prior), &[], None), 4);
        let export = call_chain("export", Some(next), &[], None);
        assert!(export.status.success() && export.stderr.is_empty());
        assert_eq!(export.stdout, bundle);
        let mut invalid = export.stdout.clone();
        *invalid.last_mut().unwrap() ^= 1;
        blackchpok_failure(call_light("ingest-stdin", Some(prior), &[], Some(&invalid)), 4);
        // Model an interrupted real service after both authority intents
        // but before their completion records. The first canonical block
        // is published by the existing native proof admission path.
        #[cfg(any(target_os="linux",target_os="macos"))]
        {
            use blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt;
            for (root,profile) in [(&native.0,native_profile),(&host.0,host_profile)]{
                let mut retention=BlackChpokHistoryRetention::blackchpok_claim(root,&light_archive.0,&light_anchor.0,
                    scope,profile,initial_floor,BlackChpokHistoryReceipt{revision:prior.height*2,floor:prior}).unwrap();
                retention.blackchpok_begin(scope,next).unwrap();
            }
        }
        blackchpok_success(call_light("ingest-stdin", Some(prior), &[], Some(&export.stdout)), &blackchpok_head(current));
        #[cfg(any(target_os="linux",target_os="macos"))]
        {
            use blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt;
            let expected_snapshot=call_light("explorer-snapshot",Some(next),&[],None);
            assert!(expected_snapshot.status.success());
            let mut command=std::process::Command::new(light);
            command.args(["service","retained-offline"]).arg(&config).arg(&config_hash)
                .arg(&light_archive.0).arg(&light_anchor.0).arg(prior.height.to_string()).arg(blackchpok_hex(&prior.record_digest))
                .arg(&native.0).arg(blackchpok_hex(&native_profile)).arg((prior.height*2).to_string())
                .arg(&host.0).arg(blackchpok_hex(&host_profile)).arg(&retained_cache.0)
                .arg("confirm-retained-offline");
            command.args(["recover-target",&next.height.to_string(),&blackchpok_hex(&next.record_digest)]);
            let mut child=command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null()).spawn().unwrap();
            blackchpok_wait_service_ready(&mut child,"light-node");
            let snapshot=retained_cache.0.join(format!("blackchpok_review_{:016x}.bin",next.height+2));
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
            while !snapshot.is_file(){
                if child.try_wait().unwrap().is_some()||std::time::Instant::now()>=deadline{
                    let _=child.kill();let _=child.wait();panic!("direct recovery service failed admission");
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            while blackchpok_crypto::blackchpok_storage_lease::BlackChpokStorageLease::blackchpok_claim(&retained_cache.0).is_err(){
                if child.try_wait().unwrap().is_some()||std::time::Instant::now()>=deadline{
                    let _=child.kill();let _=child.wait();panic!("recovered cache not readable");
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            cache_query(&retained_cache.0,next.height,&expected_snapshot.stdout);
            assert!(child.try_wait().unwrap().is_none());
            let signal=std::process::Command::new("/bin/kill").arg("-TERM").arg(child.id().to_string()).status();
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
            let status=loop{
                if let Some(status)=child.try_wait().unwrap(){break status;}
                if std::time::Instant::now()>=deadline{
                    let _=child.kill();let _=child.wait();panic!("direct recovery service stop timeout");
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            };
            assert!(signal.unwrap().success()&&status.success());
            for (root,profile) in [(&native.0,native_profile),(&host.0,host_profile)]{
                let expected=BlackChpokHistoryReceipt{revision:next.height*2,floor:next};
                let retained=BlackChpokHistoryRetention::blackchpok_claim(root,&light_archive.0,&light_anchor.0,
                    scope,profile,initial_floor,expected).unwrap();
                assert_eq!(retained.blackchpok_receipt(scope).unwrap(),expected);
            }
            blackchpok_success(call_light("head",Some(next),&[],None),&blackchpok_head(current));
        }
        blackchpok_failure(call_light("ingest-stdin", Some(next), &[], Some(&export.stdout)), 4);
        proofs.push((bundle, current));
    }
    let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    for (account, amount) in [([1;32], 70u128), ([2;32], 30u128)] {
        let args = [OsString::from(format!("{}:0", blackchpok_hex(&[1;32]))),
            OsString::from(blackchpok_hex(&account))];
        let expected = blackchpok_head(current)
            + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n");
        blackchpok_success(call_light("balance", Some(floor), &args, None), &expected);
        blackchpok_failure(call_chain("balance", Some(floor), &args, None), 2);
    }
    assert_eq!(current.head.height, 2);
    // On the designated isolated CI lane, exercise the actual IDE entrypoint
    // against the independently replayed Light Node, not a mock response.
    if let Some(ide) = std::env::var_os("BLACKCHPOK_TEST_IDE_QUERY_BIN") {
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity;
        let ide = PathBuf::from(ide);
        let expected_name = if cfg!(windows) { "blackchpok.exe" } else { "blackchpok" };
        assert!(ide.is_absolute() && ide.is_file() && ide.file_name() == Some(std::ffi::OsStr::new(expected_name)));
        let query = |identity: BlackChpokPhaseBlockIdentity, extra: &[OsString]| {
            let mut args: Vec<OsString> = vec![identity.head.height.to_string().into(),
                blackchpok_hex(&identity.head.block).into(), blackchpok_hex(&identity.head.state).into(),
                blackchpok_hex(&identity.record_digest).into()];
            args.extend_from_slice(extra);
            // Existing bounded child supervisor. The first positional
            // argument after --review-query is the Light Node executable.
            blackchpok_child_with_prefix(&ide, &["--review-query"], light.to_str().unwrap(),
                &config, &config_hash, &light_archive.0, &light_anchor.0, None, &args, None)
        };
        let rejected = |output: Output, error: &str| {
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert!(output.stdout.is_empty());
            assert_eq!(output.stderr, format!("BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 {error}\n").as_bytes());
        };
        blackchpok_success(query(current, &[]), &blackchpok_head(current));
        // Exercise the actual IDE binary and the same pinned owned
        // session as the cabinet using disposable fixture authority.
        // Cargo may hard-link target binaries to its build cache. The
        // actual product admission deliberately rejects multiple links.
        // Stage an exact copy as a disposable, single-link installation;
        // do not relax the production verifier or change Cargo's files.
        let installation=BlackChpokProcessDir::blackchpok_new();
        let installed=installation.0.join(light.file_name().unwrap());
        let copied=std::fs::copy(light,&installed).unwrap();
        assert_eq!(copied,std::fs::metadata(light).unwrap().len());
        let source_hash=aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256,&std::fs::read(light).unwrap());
        let installed_hash=aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256,&std::fs::read(&installed).unwrap());
        assert_eq!(source_hash.as_ref(),installed_hash.as_ref());
        #[cfg(unix)]{
            use std::os::unix::fs::MetadataExt;
            eprintln!("BlackChpok pinned review fixture: cargo links={}, installed links={}",
                std::fs::metadata(light).unwrap().nlink(),std::fs::metadata(&installed).unwrap().nlink());
            assert_eq!(std::fs::metadata(&installed).unwrap().nlink(),1);
        }
        let pin=blackchpok_hex(installed_hash.as_ref());
        let pinned=|pin:&str,extra:&[OsString]|{
            let mut cmd=std::process::Command::new(&ide);
            cmd.args(["--review-pinned-query",pin]).arg(&installed).arg(&config).arg(&config_hash)
                .arg(&light_archive.0).arg(&light_anchor.0)
                .arg(current.head.height.to_string()).arg(blackchpok_hex(&current.head.block))
                .arg(blackchpok_hex(&current.head.state)).arg(blackchpok_hex(&current.record_digest)).args(extra);
            cmd.output().unwrap()
        };
        rejected(pinned(&"ff".repeat(32),&[]),"Scope");
        #[cfg(unix)]{
            let alias=installation.0.join("alias");
            std::fs::hard_link(&installed,&alias).unwrap();
            rejected(pinned(&pin,&[]),"Scope");
            std::fs::remove_file(alias).unwrap(); // Disposable fixture only.
        }
        let observed=pinned(&pin,&[]);
        assert!(observed.status.success(),"Pinned installed native head: {observed:?}");
        blackchpok_success(observed,&blackchpok_head(current));
        let extra=[OsString::from(format!("{}:0",blackchpok_hex(&[1;32]))),OsString::from(blackchpok_hex(&[1;32]))];
        blackchpok_success(pinned(&pin,&extra),&(blackchpok_head(current)+"BLACKCHPOK_REVIEW_BALANCE_V1 70 TEST 2 100 100 0 0\n"));
        // The same pinned IDE boundary now reads the native Chain head.
        // No balance or mutating command is admitted for that role.
        let installed_chain=installation.0.join(chain.file_name().unwrap());
        std::fs::copy(chain,&installed_chain).unwrap();
        let chain_pin=blackchpok_hex(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256,
            &std::fs::read(&installed_chain).unwrap()).as_ref());
        let pinned_chain=|archive:&Path,anchor:&Path,extra:&[OsString]|{
            std::process::Command::new(&ide).args(["--review-pinned-query",chain_pin.as_str()])
                .arg(&installed_chain).arg(&config).arg(&config_hash)
                .arg(archive).arg(anchor)
                .arg(current.head.height.to_string()).arg(blackchpok_hex(&current.head.block))
                .arg(blackchpok_hex(&current.head.state)).arg(blackchpok_hex(&current.record_digest))
                .args(extra).output().unwrap()
        };
        blackchpok_success(pinned_chain(&chain_archive.0,&chain_anchor.0,&[]),&blackchpok_head(current));
        rejected(pinned_chain(&chain_archive.0,&chain_anchor.0,&extra),"Arguments");
        let missing_archive=installation.0.join("missing_archive");
        let missing_anchor=installation.0.join("missing_anchor");
        let absent=pinned_chain(&missing_archive,&missing_anchor,&[]);
        assert!(!absent.status.success()&&absent.stdout.is_empty());
        assert!(!missing_archive.exists()&&!missing_anchor.exists());
        let lease=BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::Chain).unwrap();
        rejected(pinned_chain(&chain_archive.0,&chain_anchor.0,&[]),"Role(6)");
        drop(lease);
        blackchpok_success(pinned_chain(&chain_archive.0,&chain_anchor.0,&[]),&blackchpok_head(current));
        for (account, amount) in [([1;32], 70u128), ([2;32], 30u128)] {
            let args = [OsString::from(format!("{}:0", blackchpok_hex(&[1;32]))),
                OsString::from(blackchpok_hex(&account))];
            blackchpok_success(query(current, &args), &(blackchpok_head(current)
                + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n")));
        }
        let mut wrong = current;
        wrong.head.state[0] ^= 1;
        rejected(query(wrong, &[]), "Scope");
        rejected(query(first, &[]), "Role(4)");
        let lease = BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::LightNode).unwrap();
        rejected(query(current, &[]), "Role(6)");
        drop(lease);
        blackchpok_success(query(current, &[]), &blackchpok_head(current));
        blackchpok_success(call_light("head", Some(floor), &[], None), &blackchpok_head(current));
        assert!(BlackChpokHostLease::blackchpok_claim(BlackChpokHostRole::Ide).is_ok());
    }
    // Explicit Chain archival command, independent retained segment root.
    // The source archive remains intact and exports identical proof bytes.
    let adaptive_root=BlackChpokProcessDir::blackchpok_new();
    let adaptive_anchor=BlackChpokProcessDir::blackchpok_new();
    let mut adaptive_args=vec![adaptive_root.0.clone().into_os_string(),
        adaptive_anchor.0.clone().into_os_string(),"33554432".into(),"1048576".into()];
    blackchpok_failure(call_light("adaptive-init",Some(floor),&adaptive_args,None),2);
    // A separate process holding the cooperative host slot denies only
    // optional maintenance; the primary read-only Chain role remains usable.
    let host_storage=blackchpok_crypto::blackchpok_host_storage::BlackChpokHostStorageLease::blackchpok_claim().unwrap();
    blackchpok_failure(call_chain("adaptive-init",Some(floor),&adaptive_args,None),6);
    blackchpok_success(call_chain("head",Some(floor),&[],None),&blackchpok_head(current));
    drop(host_storage);
    let init=call_chain("adaptive-init",Some(floor),&adaptive_args,None);
    assert!(init.status.success()&&init.stderr.is_empty(),"{:?}",init);
    let line=std::str::from_utf8(&init.stdout).unwrap();
    let fields:Vec<_>=line.split_whitespace().collect();
    assert_eq!(fields.len(),6);assert_eq!(&fields[..3],&["BLACKCHPOK_ADAPTIVE_HEAD_V1","0","0"]);
    assert_eq!(fields[3],blackchpok_hex(&initial_floor.record_digest));
    assert_eq!(fields[5],"0");
    adaptive_args.extend(fields[1..5].iter().map(|v|OsString::from(*v)));
    adaptive_args.push(floor.height.to_string().into());
    adaptive_args.push(blackchpok_hex(&floor.record_digest).into());
    let mut oversized=adaptive_args.clone();oversized.push("unexpected".into());
    blackchpok_failure(call_chain("adaptive-sync",Some(floor),&oversized,None),2);
    let sync=call_chain("adaptive-sync",Some(floor),&adaptive_args,None);
    assert!(sync.status.success()&&sync.stderr.is_empty(),"{:?}",sync);
    let output=std::str::from_utf8(&sync.stdout).unwrap();
    let fields:Vec<_>=output.split_whitespace().collect();
    assert_eq!(&fields[..3],&["BLACKCHPOK_ADAPTIVE_HEAD_V1","1","2"]);
    assert_eq!(fields[3],blackchpok_hex(&floor.record_digest));
    assert!(fields[5].parse::<u64>().unwrap()>0);
    assert_eq!(std::fs::read_dir(&adaptive_root.0).unwrap().count(),2);
    blackchpok_failure(call_chain("adaptive-sync",Some(floor),&adaptive_args,None),4);
    blackchpok_success(call_chain("head",Some(floor),&[],None),&blackchpok_head(current));
    assert_eq!(call_chain("export",Some(floor),&[],None).stdout,proofs[1].0);

    #[cfg(unix)]
    {
    // Exercise the actual one-shot Chain export -> Light Node file resume path.
    // The Light Node first commits the predecessor, then both independent
    // retention journals record intent for exactly one successor.
    let file_prior_identity=proofs[0].1;
    let file_target_identity=proofs[1].1;
    let file_prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(file_prior_identity);
    let file_target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(file_target_identity);
    let file_envelope_root=BlackChpokProcessDir::blackchpok_new();
    let proof_path=file_envelope_root.0.join("one-successor.bin");
    let mut export_extra=adaptive_args[2..4].to_vec();
    export_extra.extend(fields[1..5].iter().map(|value|OsString::from(*value)));
    export_extra.push("confirm-segmented-offline".into());
    export_extra.push(file_prior.height.to_string().into());
    export_extra.push(blackchpok_hex(&file_prior.record_digest).into());
    export_extra.push(proof_path.clone().into_os_string());
    let export=blackchpok_child_with_prefix(chain,&[],"export-history",
        &config,&config_hash,&adaptive_root.0,&adaptive_anchor.0,None,&export_extra,None);
    assert!(export.status.success()&&export.stderr.is_empty(),
        "Chain export-history failed: {:?}",export);
    assert!(proof_path.is_file());
    let request=blackchpok_crypto::blackchpok_history_exchange::BlackChpokHistoryRequest::blackchpok_new(
        scope,file_prior,file_target).unwrap();
    let mut exported=std::fs::File::open(&proof_path).unwrap();
    let exported_bundles=request.blackchpok_read_local_response(&mut exported).unwrap();
    assert_eq!(exported_bundles.len(),1,"export must contain exactly one successor");
    let duplicate_export=blackchpok_child_with_prefix(chain,&[],"export-history",
        &config,&config_hash,&adaptive_root.0,&adaptive_anchor.0,None,&export_extra,None);
    assert!(!duplicate_export.status.success(),"export must never overwrite an existing envelope");

    let file_light_archive=BlackChpokProcessDir::blackchpok_new();
    let file_light_anchor=BlackChpokProcessDir::blackchpok_new();
    let file_native_root=BlackChpokProcessDir::blackchpok_new();
    let file_host_root=BlackChpokProcessDir::blackchpok_new();
    let file_cache=BlackChpokProcessDir::blackchpok_new();
    let file_call_light=|mode:&str,floor,extra:&[OsString],input:Option<&[u8]>|
        blackchpok_child_with_prefix(light,&["review"],mode,&config,&config_hash,
            &file_light_archive.0,&file_light_anchor.0,floor,extra,input);
    blackchpok_success(file_call_light("initialize",None,&[],None),&blackchpok_head(first));
    let mut file_native=blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::
        BlackChpokHistoryRetention::blackchpok_initialize(&file_native_root.0,&file_light_archive.0,
            &file_light_anchor.0,scope,native_profile,initial_floor,true).unwrap();
    let mut file_host=blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::
        BlackChpokHistoryRetention::blackchpok_initialize(&file_host_root.0,&file_light_archive.0,
            &file_light_anchor.0,scope,host_profile,initial_floor,true).unwrap();
    file_native.blackchpok_begin(scope,file_prior).unwrap();
    file_host.blackchpok_begin(scope,file_prior).unwrap();
    blackchpok_success(file_call_light("ingest-stdin",Some(initial_floor),&[],Some(&proofs[0].0)),
        &blackchpok_head(file_prior_identity));
    let prior_receipt=blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::
        BlackChpokHistoryReceipt{revision:2,floor:file_prior};
    assert_eq!(file_native.blackchpok_complete(file_prior).unwrap(),prior_receipt);
    assert_eq!(file_host.blackchpok_complete(file_prior).unwrap(),prior_receipt);
    file_native.blackchpok_begin(scope,file_target).unwrap();
    file_host.blackchpok_begin(scope,file_target).unwrap();
    drop(file_native);
    drop(file_host);

    let file_resume_command=|envelope:&std::path::Path|{
        let mut command=std::process::Command::new(&light);
        command.args(["service","retained-offline"])
            .arg(&config).arg(&config_hash)
            .arg(&file_light_archive.0).arg(&file_light_anchor.0)
            .arg(file_prior.height.to_string()).arg(blackchpok_hex(&file_prior.record_digest))
            .arg(&file_native_root.0).arg(blackchpok_hex(&native_profile)).arg(prior_receipt.revision.to_string())
            .arg(&file_host_root.0).arg(blackchpok_hex(&host_profile)).arg(&file_cache.0)
            .arg("confirm-retained-offline").arg("resume-target")
            .arg(file_target.height.to_string()).arg(blackchpok_hex(&file_target.record_digest))
            .arg(envelope);
        command
    };
    let file_expect_quick_failure=|case:&str,envelope:&std::path::Path|{
        let mut child=file_resume_command(envelope)
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(5);
        loop{
            if let Some(status)=child.try_wait().unwrap(){
                assert!(!status.success(),"{case} envelope must fail closed");
                break;
            }
            if std::time::Instant::now()>=deadline{
                let pid=child.id().to_string();
                let _=std::process::Command::new("/bin/kill").args(["-KILL",pid.as_str()]).status();
                let _=child.wait();
                panic!("{case} envelope did not exit within the rejection deadline");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };

    // Corrupt and symlink inputs must fail before either retained journal or
    // the Light Node head is mutated; the valid envelope remains reusable.
    let mut tampered=std::fs::read(&proof_path).unwrap();
    assert!(tampered.len()>1);
    let tamper_at=tampered.len()/2;
    tampered[tamper_at]^=1;
    let tampered_path=file_envelope_root.0.join("tampered.bin");
    std::fs::write(&tampered_path,&tampered).unwrap();
    file_expect_quick_failure("tampered",&tampered_path);
    let symlink_path=file_envelope_root.0.join("linked.bin");
    std::os::unix::fs::symlink(&proof_path,&symlink_path).unwrap();
    file_expect_quick_failure("symlink",&symlink_path);
    blackchpok_success(file_call_light("head",Some(file_prior),&[],None),&blackchpok_head(file_prior_identity));

    // A valid file resumes the exact successor and then starts the retained
    // service. Wait for its published snapshot before cooperative shutdown.
    let mut file_service=file_resume_command(&proof_path)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null()).spawn().unwrap();
    blackchpok_wait_service_ready(&mut file_service,"light-node");
    let snapshot_path=file_cache.0.join(format!("blackchpok_review_{:016x}.bin",file_target.height+2));
    let snapshot_deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
    while !snapshot_path.is_file(){
        assert!(file_service.try_wait().unwrap().is_none(),"file-resumed retained service exited early");
        assert!(std::time::Instant::now()<snapshot_deadline,"file-resumed service did not publish Explorer snapshot");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let file_service_pid=file_service.id().to_string();
    let file_signal=std::process::Command::new("/bin/kill").args(["-TERM",file_service_pid.as_str()]).status().unwrap();
    let stop_deadline=std::time::Instant::now()+std::time::Duration::from_secs(40);
    let mut file_service_status=None;
    while std::time::Instant::now()<stop_deadline{
        if let Some(status)=file_service.try_wait().unwrap(){file_service_status=Some(status);break;}
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let file_service_status=match file_service_status{
        Some(status)=>status,
        None=>{
            let _=std::process::Command::new("/bin/kill").args(["-KILL",file_service_pid.as_str()]).status();
            let _=file_service.wait();
            panic!("file-resumed retained service did not stop within 40 seconds");
        }
    };
    assert!(file_signal.success()&&file_service_status.success(),
        "file-resumed retained service must stop cooperatively");
    // Query only after the service releases its exclusive archive/cache leases.
    // Pin the IDE view to the independently ingested node, not to the cache
    // being tested. Reopen the resumed archive and compare exact bytes.
    let expected_snapshot=call_light("explorer-snapshot",Some(file_target),&[],None);
    assert!(expected_snapshot.status.success()&&expected_snapshot.stderr.is_empty(),"{:?}",expected_snapshot);
    blackchpok_success(file_call_light("explorer-snapshot",Some(file_target),&[],None),
        std::str::from_utf8(&expected_snapshot.stdout).unwrap());
    assert_eq!(std::fs::read(&snapshot_path).unwrap(),expected_snapshot.stdout);

    let final_receipt=blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::
        BlackChpokHistoryReceipt{revision:4,floor:file_target};
    let verified_native=blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::
        BlackChpokHistoryRetention::blackchpok_claim(&file_native_root.0,&file_light_archive.0,
            &file_light_anchor.0,scope,native_profile,initial_floor,final_receipt).unwrap();
    drop(verified_native);
    let verified_host=blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::
        BlackChpokHistoryRetention::blackchpok_claim(&file_host_root.0,&file_light_archive.0,
            &file_light_anchor.0,scope,host_profile,initial_floor,final_receipt).unwrap();
    drop(verified_host);
    blackchpok_success(file_call_light("head",Some(file_target),&[],None),&blackchpok_head(file_target_identity));

    file_expect_quick_failure("replayed",&proof_path);
    blackchpok_success(file_call_light("head",Some(file_target),&[],None),&blackchpok_head(file_target_identity));
    #[cfg(any(target_os="linux",target_os="macos"))]
    cache_query(&file_cache.0,file_target.height,&expected_snapshot.stdout);

    }
    // Reconstruct a fresh canonical Chain store from the sealed archive
    // and its separate anchor, without opening the original Chain roots.
    let rebuilt_root=BlackChpokProcessDir::blackchpok_new();
    let rebuilt_anchor=BlackChpokProcessDir::blackchpok_new();
    let call_rebuilt=|mode:&str,floor,extra:&[OsString]|
        blackchpok_child_with_prefix(chain,&["review"],mode,&config,&config_hash,
            &rebuilt_root.0,&rebuilt_anchor.0,floor,extra,None);
    blackchpok_success(call_rebuilt("initialize",None,&[]),&blackchpok_head(first));
    let mut replay_args=adaptive_args[..4].to_vec();
    replay_args.extend(fields[1..5].iter().map(|v|OsString::from(*v)));
    replay_args.push(floor.height.to_string().into());
    replay_args.push(blackchpok_hex(&floor.record_digest).into());
    blackchpok_success(call_rebuilt("adaptive-replay",Some(initial_floor),&replay_args),&blackchpok_head(current));
    assert_eq!(call_rebuilt("export-range",Some(floor),&[
        initial_floor.height.to_string().into(),blackchpok_hex(&initial_floor.record_digest).into(),
        floor.height.to_string().into()]).stdout,
        call_chain("export-range",Some(floor),&[initial_floor.height.to_string().into(),
            blackchpok_hex(&initial_floor.record_digest).into(),floor.height.to_string().into()],None).stdout);
    blackchpok_failure(call_rebuilt("adaptive-replay",Some(floor),&replay_args),4);
    // Canonical segmented review mode with no per-block archive root.
    // Exercise actual native entrypoint, full quorum validation and exact
    // target, then export the same certified history as the original.
    // Automatic create-only profile provisioning with synthetic public
    // authority, independently pinned genesis and private fixture roots.
    let provision_profile=BlackChpokProcessDir::blackchpok_new();
    let provision_registry=BlackChpokProcessDir::blackchpok_new();
    let provision_policy=BlackChpokProcessDir::blackchpok_new();
    let provision_progress=BlackChpokProcessDir::blackchpok_new();
    let provision_operator=blackchpok_key();
    let mut provision_args:Vec<OsString>=vec![provision_policy.0.clone().into_os_string(),
        provision_progress.0.clone().into_os_string(),blackchpok_hex(&[2;32]).into(),
        "33554432".into(),blackchpok_hex(&blackchpok_public(&provision_operator)).into(),
        "provision-device-profile".into()];
    let provision=|exe:&Path,extra:&[OsString]|blackchpok_child_with_prefix(exe,&["review"],
        "device-profile-provision",&config,&config_hash,&provision_profile.0,&provision_registry.0,None,extra,None);
    blackchpok_failure(provision(light,&provision_args),2);
    provision_args[5]="unconfirmed".into();
    blackchpok_failure(provision(chain,&provision_args),2);
    assert_eq!(std::fs::read_dir(&provision_profile.0).unwrap().count(),0);
    provision_args[5]="provision-device-profile".into();
    // Native wizard preflight must reject a wrong action or overlapping
    // vault before invoking any credential backend. Hosted CI never
    // creates real DPAPI/Keychain/Secret Service material in this test.
    let mut native_args=provision_args.clone();
    native_args[4]=provision_profile.0.clone().into_os_string();
    native_args[5]="unconfirmed".into();
    let native_setup=|extra:&[OsString]|blackchpok_child_with_prefix(chain,&["review"],
        "device-profile-provision-native",&config,&config_hash,&provision_profile.0,&provision_registry.0,None,extra,None);
    blackchpok_failure(native_setup(&native_args),2);
    native_args[5]="create-dedicated-operator".into();
    blackchpok_failure(native_setup(&native_args),2);
    assert_eq!(std::fs::read_dir(&provision_profile.0).unwrap().count(),0);
    let blocked_vault=BlackChpokProcessDir::blackchpok_new();
    native_args[4]=blocked_vault.0.clone().into_os_string();
    let host_slot=blackchpok_crypto::blackchpok_host_storage::BlackChpokHostStorageLease::blackchpok_claim().unwrap();
    blackchpok_failure(native_setup(&native_args),6);
    drop(host_slot);
    assert_eq!(std::fs::read_dir(&blocked_vault.0).unwrap().count(),0);
    let result=provision(chain,&provision_args);
    assert!(result.status.success()&&result.stderr.is_empty(),"{:?}",result);
    let output=std::str::from_utf8(&result.stdout).unwrap();
    let mut lines=output.lines();
    let pin=lines.next().unwrap().strip_prefix("BLACKCHPOK_DEVICE_PROFILE_V1 ").unwrap();
    let provision_status=format!("{}\n",lines.next().unwrap());
    assert!(lines.next().is_none());
    let prepared=provision_profile.0.join("blackchpok_review_0000000000000001.bin");
    let exact=std::fs::read(&prepared).unwrap();
    assert_eq!(blackchpok_hex(digest(&SHA384,&exact).as_ref()),pin);
    blackchpok_success(blackchpok_child_with_prefix(chain,&["review"],"device-status",&prepared,pin,
        &provision_registry.0,&provision_policy.0,None,&[provision_progress.0.clone().into_os_string()],None),
        &provision_status);
    blackchpok_failure(provision(chain,&provision_args),4);
    assert_eq!(std::fs::read(&prepared).unwrap(),exact);
    let recover=|pin:&str,action:&str|blackchpok_child_with_prefix(chain,&["review"],"device-profile-recover",
        &prepared,pin,&provision_registry.0,&provision_policy.0,None,
        &[provision_progress.0.clone().into_os_string(),action.into()],None);
    blackchpok_failure(recover(pin,"unconfirmed"),2);
    blackchpok_failure(recover(&"00".repeat(48),"reconcile-initial-profile"),3);
    let retained_policy=provision_policy.0.join("blackchpok_review_0000000000000002.bin");
    let retained_bytes=std::fs::read(&retained_policy).unwrap();
    let registry_path=provision_registry.0.join("blackchpok_review_0000000000000001.bin");
    let registry_bytes=std::fs::read(&registry_path).unwrap();
    // Test-only simulation of interruption immediately before the first
    // policy CAS. No production record is removed or rewritten.
    std::fs::remove_file(&retained_policy).unwrap();
    blackchpok_failure(blackchpok_child_with_prefix(chain,&["review"],"device-status",&prepared,pin,
        &provision_registry.0,&provision_policy.0,None,&[provision_progress.0.clone().into_os_string()],None),4);
    blackchpok_success(recover(pin,"reconcile-initial-profile"),&provision_status);
    assert_eq!(std::fs::read(&retained_policy).unwrap(),retained_bytes);
    blackchpok_success(recover(pin,"reconcile-initial-profile"),&provision_status);
    assert_eq!(std::fs::read(&registry_path).unwrap(),registry_bytes);
    assert_eq!(std::fs::read(&prepared).unwrap(),exact);
    // Missing registry cannot be recreated by reconciliation.
    std::fs::remove_file(&registry_path).unwrap();
    blackchpok_failure(recover(pin,"reconcile-initial-profile"),4);
    assert!(!registry_path.exists());
    // Actual native Device Service profile/status/revocation exchange.
    // Only synthetic operator material and private temporary roots.
    let registry=BlackChpokProcessDir::blackchpok_new();
    let policy=BlackChpokProcessDir::blackchpok_new();
    let progress=BlackChpokProcessDir::blackchpok_new();
    let operator=blackchpok_key();
    let profile_path=root.0.join("blackchpok_device_profile.bin");
    let mut profile=b"BLACKCHPOK:DEVICE:HOST-PROFILE:v1\0".to_vec();
    profile.extend_from_slice(&[41;48]);profile.extend_from_slice(&initial_floor.record_digest);
    profile.extend_from_slice(&[2;32]);profile.extend_from_slice(&(32u64*1024*1024).to_be_bytes());
    profile.extend_from_slice(&[42;48]);profile.extend_from_slice(&blackchpok_public(&operator));
    let base_len=profile.len();
    profile.extend_from_slice(&0u64.to_be_bytes());profile.extend_from_slice(&[0;48]);
    profile.extend_from_slice(&0u64.to_be_bytes());profile.extend_from_slice(&initial_floor.record_digest);
    std::fs::write(&profile_path,&profile).unwrap();
    let profile_pin=blackchpok_hex(digest(&SHA384,&profile).as_ref());
    let extra=[progress.0.clone().into_os_string()];
    let init=blackchpok_child_with_prefix(chain,&["review"],"device-init",&profile_path,&profile_pin,
        &registry.0,&policy.0,None,&extra,None);
    assert!(init.status.success()&&init.stderr.is_empty(),"{:?}",init);
    let init_line=String::from_utf8(init.stdout).unwrap();
    let fields:Vec<_>=init_line.split_whitespace().collect();
    assert_eq!(fields.len(),6);assert_eq!(&fields[..2],&["BLACKCHPOK_DEVICE_STATUS_V1","1"]);
    profile.truncate(base_len);profile.extend_from_slice(&1u64.to_be_bytes());
    for pair in fields[2].as_bytes().chunks_exact(2){
        profile.push(u8::from_str_radix(std::str::from_utf8(pair).unwrap(),16).unwrap());
    }
    profile.extend_from_slice(&0u64.to_be_bytes());profile.extend_from_slice(&initial_floor.record_digest);
    std::fs::write(&profile_path,&profile).unwrap();
    let profile_pin=blackchpok_hex(digest(&SHA384,&profile).as_ref());
    let status=|pin:&str|blackchpok_child_with_prefix(chain,&["review"],"device-status",&profile_path,pin,
        &registry.0,&policy.0,None,&extra,None);
    blackchpok_success(status(&profile_pin),&init_line);
    blackchpok_failure(status(&"00".repeat(48)),3);
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::blackchpok_device_service::blackchpok_device_ipc::{
        blackchpok_read_device_challenge,blackchpok_write_device_signature};
    use std::io::Read;
    use std::process::{Command,Stdio};
    let mut child=Command::new(chain).args(["review","device-revoke"]).arg(&profile_path).arg(&profile_pin)
        .arg(&registry.0).arg(&policy.0).arg(&progress.0).args(&fields[1..5])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut output=child.stdout.take().unwrap();let mut input=child.stdin.take().unwrap();
    let mut error=child.stderr.take().unwrap();
    let exchange=std::thread::spawn(move||{
        let challenge=blackchpok_read_device_challenge(&mut output).unwrap();
        blackchpok_write_device_signature(&mut input,&blackchpok_sign(&operator,&challenge)).unwrap();
        drop(input);
        let mut bytes=Vec::new();output.take(513).read_to_end(&mut bytes).unwrap();bytes
    });
    let errors=std::thread::spawn(move||{let mut bytes=Vec::new();error.by_ref().take(513).read_to_end(&mut bytes).unwrap();bytes});
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
    while child.try_wait().unwrap().is_none(){
        if std::time::Instant::now()>=deadline{let _=child.kill();let _=child.wait();panic!("device revoke timeout");}
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(child.wait().unwrap().success());assert!(errors.join().unwrap().is_empty());
    let revoked=String::from_utf8(exchange.join().unwrap()).unwrap();
    assert!(revoked.starts_with("BLACKCHPOK_DEVICE_STATUS_V1 2 "));
    blackchpok_success(status(&profile_pin),&revoked);
    blackchpok_failure(blackchpok_child_with_prefix(chain,&["review"],"device-profile-recover",&profile_path,
        &profile_pin,&registry.0,&policy.0,None,
        &[progress.0.clone().into_os_string(),"reconcile-initial-profile".into()],None),4);
    blackchpok_success(status(&profile_pin),&revoked);
    let sealed_root=BlackChpokProcessDir::blackchpok_new();
    let sealed_anchor=BlackChpokProcessDir::blackchpok_new();
    let sealed_call=|mode:&str,extra:&[OsString],input:Option<&[u8]>|
        blackchpok_child_with_prefix(chain,&["review"],mode,&config,&config_hash,
            &sealed_root.0,&sealed_anchor.0,None,extra,input);
    let mut sealed_args:Vec<OsString>=vec!["33554432".into(),"1048576".into()];
    let initialized=sealed_call("segmented-init",&sealed_args,None);
    assert!(initialized.status.success()&&initialized.stderr.is_empty(),"{:?}",initialized);
    let line=std::str::from_utf8(&initialized.stdout).unwrap();
    let header:Vec<_>=line.lines().next().unwrap().split_whitespace().collect();
    assert_eq!(&header[..3],&["BLACKCHPOK_ADAPTIVE_HEAD_V1","0","0"]);
    sealed_args.extend(header[1..5].iter().map(|v|OsString::from(*v)));
    let mut ingest_args=sealed_args.clone();
    ingest_args.push(floor.height.to_string().into());ingest_args.push(blackchpok_hex(&floor.record_digest).into());
    let mut wire=Vec::new();
    for (bundle,_) in &proofs{blackchpok_role_protocol::blackchpok_write_role_frame(&mut wire,bundle).unwrap();}
    let mut damaged_wire=wire.clone();*damaged_wire.last_mut().unwrap()^=1;
    blackchpok_failure(sealed_call("segmented-ingest-stdin",&ingest_args,Some(&damaged_wire)),4);
    assert_eq!(std::fs::read_dir(&sealed_root.0).unwrap().count(),1);
    let committed=sealed_call("segmented-ingest-stdin",&ingest_args,Some(&wire));
    assert!(committed.status.success()&&committed.stderr.is_empty(),"{:?}",committed);
    let response=std::str::from_utf8(&committed.stdout).unwrap();
    let header:Vec<_>=response.lines().next().unwrap().split_whitespace().collect();
    assert_eq!(&header[..3],&["BLACKCHPOK_ADAPTIVE_HEAD_V1","1","2"]);
    assert_eq!(response.lines().nth(1).unwrap(),blackchpok_head(current).trim_end());
    assert_eq!(std::fs::read_dir(&sealed_root.0).unwrap().count(),2);
    let mut latest=sealed_args[..2].to_vec();latest.extend(header[1..5].iter().map(|v|OsString::from(*v)));
    let reopened=sealed_call("segmented-head",&latest,None);
    assert_eq!(reopened.stdout,committed.stdout);assert!(reopened.status.success());
    let mut export_args=latest.clone();export_args.push(initial_floor.height.to_string().into());
    export_args.push(blackchpok_hex(&initial_floor.record_digest).into());export_args.push(floor.height.to_string().into());
    let exported=sealed_call("segmented-export-range",&export_args,None);
    assert!(exported.status.success()&&exported.stderr.is_empty(),"{:?}",exported);
    assert_eq!(exported.stdout,wire);
    blackchpok_failure(sealed_call("segmented-head",&sealed_args,None),4);
    // Native Chain service: exact existing segmented state, no network
    // or signer, same process role lease. Windows must require SCM.
    let chain_service=|exe:&Path,extra:&[OsString]|{
        let mut command=std::process::Command::new(exe);
        command.args(["service","segmented-offline"]).arg(&config).arg(&config_hash)
            .arg(&sealed_root.0).arg(&sealed_anchor.0).args(extra).arg("confirm-segmented-offline");
        command
    };
    assert_eq!(chain_service(light,&latest).output().unwrap().status.code(),Some(2));
    let check_chain=|exe:&Path,extra:&[OsString]|{
        let configured=chain_service(exe,extra);
        let mut command=std::process::Command::new(exe);
        command.arg("service-check").args(configured.get_args().skip(1));
        command
    };
    blackchpok_success(check_chain(chain,&latest).output().unwrap(),
        "BLACKCHPOK_SERVICE_CHECK_V1 chain retained-only\n");
    if let Some(ide)=std::env::var_os("BLACKCHPOK_TEST_IDE_QUERY_BIN"){
        let installation=BlackChpokProcessDir::blackchpok_new();
        let installed=installation.0.join(chain.file_name().unwrap());
        std::fs::copy(chain,&installed).unwrap();
        let pin=blackchpok_hex(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256,
            &std::fs::read(&installed).unwrap()).as_ref());
        let query=|extra:&[OsString]|{
            let native=check_chain(chain,extra);
            std::process::Command::new(&ide).args(["--service-preflight",pin.as_str()]).arg(&installed)
                .args(native.get_args().skip(1)).output().unwrap()
        };
        blackchpok_success(query(&latest),"BLACKCHPOK_SERVICE_CHECK_V1 chain retained-only\n");
        let denied=query(&sealed_args);
        assert_eq!(denied.status.code(),Some(2));assert!(denied.stdout.is_empty());
        assert_eq!(denied.stderr,b"BLACKCHPOK_IDE_REVIEW_QUERY_ERROR_V1 Role(7)\n");
    }
    let denied=check_chain(chain,&sealed_args).output().unwrap();
    assert_eq!(denied.status.code(),Some(7));assert!(denied.stdout.is_empty());
    assert_eq!(check_chain(light,&latest).output().unwrap().status.code(),Some(2));
    assert_eq!(check_chain(chain,&latest).args(["recover-target","1",&"01".repeat(48)]).output().unwrap().status.code(),Some(2));
    assert_eq!(std::fs::read_dir(&sealed_root.0).unwrap().count(),2);
    #[cfg(windows)]
    assert_eq!(chain_service(chain,&latest).output().unwrap().status.code(),Some(7));
    #[cfg(any(target_os="linux",target_os="macos"))]
    {
        assert_eq!(chain_service(chain,&sealed_args).output().unwrap().status.code(),Some(7));
        // Existing canonical archive and independent anchor are both
        // required. Exercise actual native binary admission, not a mock.
        for root in [&sealed_root.0,&sealed_anchor.0]{
            let saved=BlackChpokProcessDir::blackchpok_new();
            let marker=root.join("blackchpok_storage.lock");
            let backup=saved.0.join("original.lock");
            std::fs::rename(&marker,&backup).unwrap();
            let refused=chain_service(chain,&latest).output().unwrap();
            assert_eq!(refused.status.code(),Some(7));
            assert!(refused.stdout.is_empty());
            assert!(!marker.exists());
            std::fs::rename(&backup,&marker).unwrap();
        }
        // Both distinct native roles retain the same verified final floor.
        // Use the independent snapshot pin before either service starts.
        let expected_snapshot=call_light("explorer-snapshot",Some(floor),&[],None);
        assert!(expected_snapshot.status.success());
        struct BlackChpokOwnedService(std::process::Child);
        impl Drop for BlackChpokOwnedService{
            fn drop(&mut self){
                if self.0.try_wait().ok().flatten().is_none(){let _=self.0.kill();let _=self.0.wait();}
            }
        }
        let mut chain_child=BlackChpokOwnedService(chain_service(chain,&latest).stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap());
        let service=&mut chain_child.0;
        blackchpok_wait_service_ready(service,"chain");
        let mut light_command=std::process::Command::new(light);
        light_command.args(["service","retained-offline"]).arg(&config).arg(&config_hash)
            .arg(&light_archive.0).arg(&light_anchor.0).arg(floor.height.to_string()).arg(blackchpok_hex(&floor.record_digest))
            .arg(&native.0).arg(blackchpok_hex(&native_profile)).arg((floor.height*2).to_string())
            .arg(&host.0).arg(blackchpok_hex(&host_profile)).arg(&retained_cache.0)
            .arg("confirm-retained-offline");
        let mut light_child=BlackChpokOwnedService(light_command.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap());
        blackchpok_wait_service_ready(&mut light_child.0,"light-node");
        cache_query(&retained_cache.0,floor.height,&expected_snapshot.stdout);
        assert!(service.try_wait().unwrap().is_none());
        assert!(light_child.0.try_wait().unwrap().is_none());
        blackchpok_failure(call_light("head",Some(floor),&[],None),6);
        let signal=std::process::Command::new("/bin/kill").arg("-TERM").arg(light_child.0.id().to_string()).status().unwrap();
        assert!(signal.success());
        let stop_deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
        loop{
            if let Some(status)=light_child.0.try_wait().unwrap(){assert!(status.success());break;}
            assert!(std::time::Instant::now()<stop_deadline,"joint Light Node stop timeout");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(service.try_wait().unwrap().is_none());
        blackchpok_success(call_light("head",Some(floor),&[],None),&blackchpok_head(current));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
        // Wait for the actual segmented archive lease. No duplicate role.
        loop{
            if blackchpok_crypto::blackchpok_storage_lease::BlackChpokStorageLease::blackchpok_claim(&sealed_root.0).is_err(){break;}
            if service.try_wait().unwrap().is_some()||std::time::Instant::now()>=deadline{
                let _=service.kill();let _=service.wait();panic!("segmented service admission timeout");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let contender=sealed_call("segmented-head",&latest,None);
        // The exact readiness acknowledgement already fenced startup.
        let signalled=std::process::Command::new("/bin/kill").arg("-TERM").arg(service.id().to_string()).status();
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
        let stopped=loop{
            if let Some(status)=service.try_wait().unwrap(){break status;}
            if std::time::Instant::now()>=deadline{
                let _=service.kill();let _=service.wait();panic!("segmented service stop timeout");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(signalled.unwrap().success()&&stopped.success());
        blackchpok_failure(contender,6);
        let exact=sealed_call("segmented-head",&latest,None);
        assert!(exact.status.success());assert_eq!(exact.stdout,committed.stdout);
    }
    // Lost acknowledgement: retained successor already exists. Recovery
    // checks the exact target without appending another anchor record.
    let sealed_path=sealed_root.0.join("blackchpok_review_0000000000000001.bin");
    let sealed_bytes=std::fs::read(&sealed_path).unwrap();
    let anchor_count=std::fs::read_dir(&sealed_anchor.0).unwrap().count();
    let recovered=sealed_call("segmented-recover",&ingest_args,None);
    assert!(recovered.status.success()&&recovered.stderr.is_empty(),"{:?}",recovered);
    assert_eq!(recovered.stdout,committed.stdout);
    assert_eq!(std::fs::read_dir(&sealed_anchor.0).unwrap().count(),anchor_count);
    assert_eq!(std::fs::read(&sealed_path).unwrap(),sealed_bytes);
    // Separate synthetic crash fixture: segment persisted, anchor not yet
    // advanced. Copy exact bytes from the independently verified fixture.
    let orphan_root=BlackChpokProcessDir::blackchpok_new();
    let orphan_anchor=BlackChpokProcessDir::blackchpok_new();
    let orphan_call=|mode:&str,extra:&[OsString]|
        blackchpok_child_with_prefix(chain,&["review"],mode,&config,&config_hash,
            &orphan_root.0,&orphan_anchor.0,None,extra,None);
    assert!(orphan_call("segmented-init",&sealed_args[..2]).status.success());
    let orphan_path=orphan_root.0.join("blackchpok_review_0000000000000001.bin");
    std::fs::copy(&sealed_path,&orphan_path).unwrap();
    let mut wrong_target=ingest_args.clone();wrong_target[7]=blackchpok_hex(&[7;48]).into();
    blackchpok_failure(orphan_call("segmented-recover",&wrong_target),4);
    let mut torn=sealed_bytes.clone();torn.pop();
    std::fs::write(&orphan_path,&torn).unwrap();
    blackchpok_failure(orphan_call("segmented-recover",&ingest_args),4);
    assert_eq!(std::fs::read(&orphan_path).unwrap(),torn);
    // Only the disposable test fixture may overwrite a damaged record.
    std::fs::write(&orphan_path,&sealed_bytes).unwrap();
    let recovered=orphan_call("segmented-recover",&ingest_args);
    assert!(recovered.status.success()&&recovered.stderr.is_empty(),"{:?}",recovered);
    assert_eq!(recovered.stdout,committed.stdout);
    assert_eq!(std::fs::read(&orphan_path).unwrap(),sealed_bytes);
    blackchpok_review_sessions(chain, light, &config, &config_hash, first, &proofs);
    // The independent consumer starts at genesis after the source already
    // finalized two blocks. No IDE or validator process is required.
    let catchup_root = BlackChpokProcessDir::blackchpok_new();
    let catchup_anchor = BlackChpokProcessDir::blackchpok_new();
    let call_catchup = |mode: &str, floor, extra: &[OsString], input: Option<&[u8]>|
        blackchpok_child_with_prefix(light, &["review"], mode, &config, &config_hash,
            &catchup_root.0, &catchup_anchor.0, floor, extra, input);
    blackchpok_success(call_catchup("initialize", None, &[], None), &blackchpok_head(first));
    let range = [first.head.height.to_string().into(), blackchpok_hex(&first.record_digest).into(),
        current.head.height.to_string().into()];
    let exported = call_chain("export-range", Some(floor), &range, None);
    assert!(exported.status.success() && exported.stderr.is_empty());
    let mut input = exported.stdout.as_slice();
    for (bundle, _) in &proofs {
        assert_eq!(blackchpok_role_protocol::blackchpok_read_role_frame(&mut input).unwrap().unwrap(), *bundle);
    }
    assert!(input.is_empty());
    let target = [current.head.height.to_string().into(), blackchpok_hex(&current.record_digest).into()];
    let initial = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(first);
    let wrong_prior = [range[0].clone(), OsString::from("ff".repeat(48)), range[2].clone()];
    blackchpok_failure(call_chain("export-range", Some(floor), &wrong_prior, None), 4);
    let future = [range[0].clone(), range[1].clone(), OsString::from("3")];
    blackchpok_failure(call_chain("export-range", Some(floor), &future, None), 4);
    blackchpok_failure(call_light("export-range", Some(floor), &range, None), 2);
    blackchpok_failure(call_chain("catch-up-stdin", Some(floor), &target, None), 2);
    let mut wrong_target = target.clone();
    wrong_target[1] = "ff".repeat(48).into();
    blackchpok_failure(call_catchup("catch-up-stdin", Some(initial), &wrong_target, Some(&exported.stdout)), 4);
    let mut damaged = exported.stdout.clone();
    *damaged.last_mut().unwrap() ^= 1;
    blackchpok_failure(call_catchup("catch-up-stdin", Some(initial), &target, Some(&damaged)), 4);
    blackchpok_failure(call_catchup("catch-up-stdin", Some(initial), &target,
        Some(&exported.stdout[..exported.stdout.len()-1])), 3);
    let mut extra = exported.stdout.clone();
    extra.push(0);
    blackchpok_failure(call_catchup("catch-up-stdin", Some(initial), &target, Some(&extra)), 3);
    blackchpok_success(call_catchup("head", Some(initial), &[], None), &blackchpok_head(first));
    blackchpok_success(call_catchup("catch-up-stdin", Some(initial), &target,
        Some(&exported.stdout)), &blackchpok_head(current));
    blackchpok_failure(call_catchup("catch-up-stdin", Some(initial), &target,
        Some(&exported.stdout)), 4);
    blackchpok_success(call_catchup("head", Some(floor), &[], None), &blackchpok_head(current));
    // Explorer only consumes a verified independent snapshot. No account,
    // private key, filesystem path or live-network assertion in its schema.
    let native = reference.blackchpok_native_asset().unwrap().unwrap();
    let expected = format!(concat!(
        "{{\"schema\":\"blackchpok-explorer-review-v1\",",
        "\"freshness\":\"retained-only\",\"live\":false,",
        "\"genesis_sha384\":\"{}\",\"height\":2,",
        "\"block_sha384\":\"{}\",\"state_sha384\":\"{}\",\"record_sha384\":\"{}\",",
        "\"native\":{{\"symbol\":\"CHPOK\",\"decimals\":{},\"maximum_units\":\"{}\",",
        "\"issued_units\":\"{}\",\"burned_units\":\"{}\",\"circulating_units\":\"{}\",",
        "\"mintable\":false}}}}\n"), config_hash, blackchpok_hex(&current.head.block),
        blackchpok_hex(&current.head.state), blackchpok_hex(&current.record_digest),
        native.decimals, native.maximum_issuance, native.lifetime_issued, native.burned,
        native.blackchpok_circulating().unwrap());
    blackchpok_success(call_light("explorer-snapshot", Some(floor), &[], None), &expected);
    blackchpok_success(call_catchup("explorer-snapshot", Some(floor), &[], None), &expected);
    blackchpok_failure(call_catchup("explorer-snapshot", Some(initial), &[], None), 4);
    blackchpok_failure(call_chain("explorer-snapshot", Some(floor), &[], None), 2);
    // Cache is a separate, explicitly provisioned public-data directory.
    let cache = BlackChpokProcessDir::blackchpok_new();
    let cache_args = [cache.0.clone().into_os_string()];
    let snapshot_pin = blackchpok_hex(digest(&SHA384, expected.as_bytes()).as_ref());
    // Offline read has no genesis, archive, anchor or network dependency.
    let read_cache = |exe: &Path, height: &str, pin: &str| {
        std::process::Command::new(exe).args(["review", "explorer-cache-read"])
            .arg(&cache.0).arg(&config_hash).arg(height).arg(pin).output().unwrap()
    };
    blackchpok_failure(read_cache(light, "2", &snapshot_pin), 4);
    assert!(std::fs::read_dir(&cache.0).unwrap().next().is_none());
    blackchpok_failure(call_chain("explorer-cache-publish", Some(floor), &cache_args, None), 2);
    blackchpok_failure(call_catchup("explorer-cache-publish", Some(initial), &cache_args, None), 4);
    assert!(std::fs::read_dir(&cache.0).unwrap().next().is_none());
    let overlap = [catchup_root.0.clone().into_os_string()];
    blackchpok_failure(call_catchup("explorer-cache-publish", Some(floor), &overlap, None), 4);
    blackchpok_success(call_catchup("explorer-cache-publish", Some(floor), &cache_args, None), &expected);
    blackchpok_success(call_light("explorer-cache-publish", Some(floor), &cache_args, None), &expected);
    let cached = cache.0.join("blackchpok_review_0000000000000004.bin");
    assert_eq!(std::fs::read(&cached).unwrap(), expected.as_bytes());
    blackchpok_success(read_cache(light, "2", &snapshot_pin), &expected);
    blackchpok_failure(read_cache(chain, "2", &snapshot_pin), 2);
    blackchpok_failure(read_cache(light, "1", &snapshot_pin), 4);
    blackchpok_failure(read_cache(light, "4097", &snapshot_pin), 4);
    blackchpok_failure(read_cache(light, "2", &"ff".repeat(48)), 4);
    blackchpok_failure(std::process::Command::new(light).args(["review", "explorer-cache-read"])
        .arg(&cache.0).arg("ff".repeat(48)).arg("2").arg(&snapshot_pin).output().unwrap(), 4);
    // No reinterpreting a snapshot under another height, even with its pin.
    let false_height = cache.0.join("blackchpok_review_0000000000000003.bin");
    std::fs::copy(&cached, &false_height).unwrap();
    blackchpok_failure(read_cache(light, "1", &snapshot_pin), 4);
    let foreign = [light_archive.0.clone().into_os_string()];
    blackchpok_failure(call_catchup("explorer-cache-publish", Some(floor), &foreign, None), 4);
    // Independent ephemeral review authority, never a validator or wallet key.
    use blackchpok_crypto::blackchpok_explorer_attestation::blackchpok_explorer_message;
    let authority = blackchpok_key();
    let public = blackchpok_public(&authority);
    let key_pin = blackchpok_hex(digest(&SHA384, &public).as_ref());
    let genesis: [u8;48] = digest(&SHA384, &std::fs::read(&config).unwrap()).as_ref().try_into().unwrap();
    let message = blackchpok_explorer_message(genesis, floor, expected.as_bytes()).unwrap();
    let unsigned = call_catchup("explorer-attestation-message", Some(floor), &[], None);
    assert!(unsigned.status.success() && unsigned.stderr.is_empty());
    assert_eq!(unsigned.stdout, message);
    blackchpok_failure(call_chain("explorer-attestation-message", Some(floor), &[], None), 2);
    blackchpok_failure(call_catchup("explorer-attestation-message", Some(initial), &[], None), 4);
    let proof_root = BlackChpokProcessDir::blackchpok_new();
    let key_file = proof_root.0.join("blackchpok_explorer_authority.bin");
    let proof_file = proof_root.0.join("blackchpok_explorer_attestation.bin");
    std::fs::write(&key_file, public).unwrap();
    let signature = blackchpok_sign(&authority, &message);
    let mut attestation = message;
    attestation.extend_from_slice(&signature);
    std::fs::write(&proof_file, &attestation).unwrap();
    let read_attested = |exe: &Path, height: &str, record: &str, pin: &str| {
        std::process::Command::new(exe).args(["review", "explorer-cache-read-attested"])
            .arg(&cache.0).arg(&config_hash).arg(height).arg(record).arg(&key_file)
            .arg(pin).arg(&proof_file).output().unwrap()
    };
    let record = blackchpok_hex(&floor.record_digest);
    blackchpok_success(read_attested(light, "2", &record, &key_pin), &expected);
    // Website staging needs no archive, cache lease or network connection.
    // Supply only separately pinned public files to the native verifier.
    let snapshot_file = proof_root.0.join("blackchpok_explorer_snapshot.json");
    std::fs::write(&snapshot_file, expected.as_bytes()).unwrap();
    let preview = |exe: &Path, height: &str, pin: &str, locale: &str| {
        std::process::Command::new(exe).args(["review", "explorer-web-preview"])
            .arg(&snapshot_file).arg(&config_hash).arg(height).arg(&record).arg(&key_file)
            .arg(pin).arg(&proof_file).arg(locale).output().unwrap()
    };
    for (locale, notice) in [("en", "Historical development snapshot"), ("uk", "Історичний знімок для розробки")] {
        let page = preview(light, "2", &key_pin, locale);
        assert!(page.status.success() && page.stderr.is_empty());
        assert!(page.stdout.len() <= 16 * 1024);
        let page = std::str::from_utf8(&page.stdout).unwrap();
        assert!(page.starts_with(&format!("<!doctype html>\n<html lang=\"{locale}\">")));
        assert!(page.contains(notice) && page.contains(&record));
        assert!(page.contains("777000000.00000000 CHPOK"));
        assert!(!page.contains("<script") && !page.contains("<form"));
    }
    blackchpok_failure(preview(chain, "2", &key_pin, "en"), 2);
    blackchpok_failure(preview(light, "1", &key_pin, "en"), 4);
    blackchpok_failure(preview(light, "2", &"ff".repeat(48), "en"), 4);
    blackchpok_failure(preview(light, "2", &key_pin, "invalid"), 2);
    let mut corrupt_snapshot = expected.as_bytes().to_vec();
    corrupt_snapshot[0] ^= 1;
    std::fs::write(&snapshot_file, corrupt_snapshot).unwrap();
    blackchpok_failure(preview(light, "2", &key_pin, "en"), 4);
    std::fs::write(&snapshot_file, expected.as_bytes()).unwrap();
    blackchpok_failure(read_attested(chain, "2", &record, &key_pin), 2);
    blackchpok_failure(read_attested(light, "1", &record, &key_pin), 4);
    blackchpok_failure(read_attested(light, "2", &"ff".repeat(48), &key_pin), 4);
    blackchpok_failure(read_attested(light, "2", &record, &"ff".repeat(48)), 4);
    let mut forged = attestation.clone();
    *forged.last_mut().unwrap() ^= 1;
    std::fs::write(&proof_file, forged).unwrap();
    blackchpok_failure(read_attested(light, "2", &record, &key_pin), 4);
    blackchpok_failure(preview(light, "2", &key_pin, "en"), 4);
    std::fs::write(&proof_file, &attestation).unwrap();
    // A damaged or conflicting snapshot never becomes active or is replaced.
    let mut damaged_cache = expected.as_bytes().to_vec();
    damaged_cache[0] ^= 1;
    std::fs::write(&cached, &damaged_cache).unwrap();
    blackchpok_failure(read_cache(light, "2", &snapshot_pin), 4);
    blackchpok_failure(call_catchup("explorer-cache-publish", Some(floor), &cache_args, None), 4);
    assert_eq!(std::fs::read(&cached).unwrap(), damaged_cache);
    blackchpok_failure(read_attested(light, "2", &record, &key_pin), 4);
    // The verified ledger is unaffected by the cache's failure.
    blackchpok_success(call_catchup("head", Some(floor), &[], None), &blackchpok_head(current));
    // A damaged retained record must never be exported as accepted evidence.
    let record = chain_archive.0.join("blackchpok_review_0000000000000002.bin");
    let mut corrupt = std::fs::read(&record).unwrap();
    *corrupt.last_mut().unwrap() ^= 1;
    std::fs::write(&record, corrupt).unwrap();
    blackchpok_failure(call_chain("export", Some(floor), &[], None), 4);
    blackchpok_success(call_light("head", Some(floor), &[], None), &blackchpok_head(current));
}


#[path = "../src/blackchpok_role_protocol.rs"]
mod blackchpok_role_protocol;

use blackchpok_archive_child::BlackChpokRoleChild;

fn blackchpok_review_sessions(chain: &Path, light: &Path, config: &Path, hash: &str,
    first: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
    proofs: &[(Vec<u8>, blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity)]) {
    use blackchpok_role_protocol::*;
    use blackchpok_archive_child::blackchpok_child_with_prefix;
    let roots: Vec<_> = (0..4).map(|_| BlackChpokProcessDir::blackchpok_new()).collect();
    let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(first);
    let call = |exe: &Path, index: usize, mode: &str, floor| blackchpok_child_with_prefix(
        exe, &["review"], mode, config, hash, &roots[index].0, &roots[index+1].0, floor, &[], None);
    blackchpok_success(call(chain, 0, "initialize", None), &blackchpok_head(first));
    blackchpok_success(call(light, 2, "initialize", None), &blackchpok_head(first));
    let mut source = BlackChpokRoleChild::blackchpok_spawn(chain, config, hash, &roots[0].0, &roots[1].0, floor);
    let mut consumer = BlackChpokRoleChild::blackchpok_spawn(light, config, hash, &roots[2].0, &roots[3].0, floor);
    assert_eq!(source.blackchpok_receive().unwrap(), blackchpok_head(first).into_bytes());
    assert_eq!(consumer.blackchpok_receive().unwrap(), blackchpok_head(first).into_bytes());
    blackchpok_failure(call(chain, 0, "head", Some(floor)), 6);
    blackchpok_failure(call(light, 2, "head", Some(floor)), 6);
    let mut current = first;
    for (bundle, accepted) in proofs {
        assert_eq!(source.blackchpok_request(BLACKCHPOK_ROLE_INGEST, current, bundle).unwrap(),
            blackchpok_head(*accepted).into_bytes());
        let proof = source.blackchpok_request(BLACKCHPOK_ROLE_EXPORT, *accepted, &[]).unwrap();
        assert_eq!(&proof, bundle);
        assert_eq!(consumer.blackchpok_request(BLACKCHPOK_ROLE_INGEST, current, &proof).unwrap(),
            blackchpok_head(*accepted).into_bytes());
        current = *accepted;
    }
    let selector = format!("{}:0 {}", blackchpok_hex(&[1;32]), blackchpok_hex(&[2;32]));
    let expected = blackchpok_head(current) + "BLACKCHPOK_REVIEW_BALANCE_V1 30 TEST 2 100 100 0 0\n";
    assert_eq!(consumer.blackchpok_request(BLACKCHPOK_ROLE_BALANCE, current, selector.as_bytes()).unwrap(),
        expected.into_bytes());
    // Refuse stale receipt without replaying or undoing an accepted block.
    assert_eq!(consumer.blackchpok_request(BLACKCHPOK_ROLE_HEAD, first, &[]), None);
    consumer.blackchpok_exit(4);
    let retained = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(current);
    blackchpok_success(call(light, 2, "head", Some(retained)), &blackchpok_head(current));
    // Explicit stop, then reopen the exact archive through the existing CLI.
    assert_eq!(source.blackchpok_request(BLACKCHPOK_ROLE_STOP, current, &[]).unwrap(), BLACKCHPOK_ROLE_STOPPED);
    source.blackchpok_exit(0);
    blackchpok_success(call(chain, 0, "head", Some(retained)), &blackchpok_head(current));
    // A new read-only session can close cleanly on supervisor EOF.
    let mut reopened = BlackChpokRoleChild::blackchpok_spawn(light, config, hash, &roots[2].0, &roots[3].0, retained);
    assert_eq!(reopened.blackchpok_receive().unwrap(), blackchpok_head(current).into_bytes());
    reopened.blackchpok_exit(0);
}

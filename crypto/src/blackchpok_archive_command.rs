//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ARCHIVE-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: independent native offline proof verifier and exact archive query.
//! INVARIANT: independently pinned public genesis and retained floor, no signer.
//! BOUNDARY: review executable only; trusted local paths and external freshness,
//! no network listener, production genesis, release, or automatic startup.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{ffi::OsString, fs::File, io::{self, Read, Write}, path::Path};
#[path = "blackchpok_role_protocol.rs"]
mod blackchpok_role_protocol;
use blackchpok_crypto::blackchpok_explorer_cache;
use blackchpok_role_protocol::*;
use blackchpok_crypto::blackchpok_history_exchange::{BlackChpokHistoryRequest,blackchpok_hex_string,blackchpok_head_line,blackchpok_history_receipt_line,blackchpok_pending_history_line};
use super::blackchpok_review_bootstrap::{blackchpok_genesis, blackchpok_role_genesis, BlackChpokProcessError, BLACKCHPOK_BOOTSTRAP_MAX};
use blackchpok_chain_core::{BlackChpokAccountId, BlackChpokAssetId};
use blackchpok_crypto::{
    blackchpok_public_archive::{BlackChpokPublicBundle, BlackChpokPublicObserver,
        BLACKCHPOK_PUBLIC_MAX_BYTES, BLACKCHPOK_PUBLIC_HEADER_BYTES, BLACKCHPOK_CATCHUP_MAX_BLOCKS,
        blackchpok_public_frame_len},
    blackchpok_storage_lease::blackchpok_phase_block_store::{
        BlackChpokPhaseArchiveFloor, BlackChpokPhaseBlockIdentity,
    },
};

fn blackchpok_read_file(path: &Path, max: usize) -> Result<Vec<u8>, BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    // Host-provisioned local paths only; no peer-selected file paths.
    let file = File::open(path).map_err(|_| E::Input)?;
    let meta = file.metadata().map_err(|_| E::Input)?;
    if !meta.is_file() || meta.len() > max as u64 { return Err(E::Input); }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes).map_err(|_| E::Input)?;
    if bytes.len() > max || bytes.len() as u64 != meta.len() { return Err(E::Input); }
    Ok(bytes)
}

// Read a single exact frame from an owned, supervised local pipe. EOF
// terminates the message; any extra byte is rejected before opening stores.
// The supervising process owns the wall-clock timeout and closes stdin.
fn blackchpok_read_bundle(mut input: impl Read) -> Result<Vec<u8>, BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    let mut header = [0; BLACKCHPOK_PUBLIC_HEADER_BYTES];
    input.read_exact(&mut header).map_err(|_| E::Input)?;
    let length = blackchpok_public_frame_len(&header)?;
    let mut bytes = vec![0; length];
    bytes[..header.len()].copy_from_slice(&header);
    input.read_exact(&mut bytes[header.len()..]).map_err(|_| E::Input)?;
    let mut trailing = [0; 1];
    loop {
        match input.read(&mut trailing) {
            Ok(0) => break,
            Ok(_) => return Err(E::Input),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(E::Input),
        }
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


fn blackchpok_text(value: &OsString) -> Result<&str, BlackChpokProcessError> {
    value.to_str().ok_or(BlackChpokProcessError::Arguments)
}

fn blackchpok_number(value: &str) -> Result<u64, BlackChpokProcessError> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0')) {
        return Err(BlackChpokProcessError::Arguments);
    }
    value.parse().map_err(|_| BlackChpokProcessError::Arguments)
}

fn blackchpok_asset(value: &str) -> Result<BlackChpokAssetId, BlackChpokProcessError> {
    if value == "native" { return Ok(BlackChpokAssetId::Native); }
    let (creator, nonce) = value.split_once(':').ok_or(BlackChpokProcessError::Arguments)?;
    let creator = blackchpok_hex(creator)?;
    if creator == [0; 32] { return Err(BlackChpokProcessError::Arguments); }
    Ok(BlackChpokAssetId::Issued { creator, nonce: blackchpok_number(nonce)? })
}


#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlackChpokArchiveRole { Review, Chain, LightNode }

enum BlackChpokProcessAction {
    Initialize,
    Head(BlackChpokPhaseArchiveFloor),
    EconomicPolicy(BlackChpokPhaseArchiveFloor),
    ExplorerSnapshot(BlackChpokPhaseArchiveFloor),
    ExplorerAttestationMessage(BlackChpokPhaseArchiveFloor),
    ExplorerCachePublish(BlackChpokPhaseArchiveFloor),
    Export(BlackChpokPhaseArchiveFloor),
    ExportRange(BlackChpokPhaseArchiveFloor, BlackChpokPhaseArchiveFloor, u64),
    CatchUp(BlackChpokPhaseArchiveFloor, BlackChpokPhaseArchiveFloor, Vec<Vec<u8>>),
    Ingest(BlackChpokPhaseArchiveFloor, Vec<u8>),
    Balance(BlackChpokPhaseArchiveFloor, BlackChpokAssetId, BlackChpokAccountId),
    Locked(BlackChpokPhaseArchiveFloor, BlackChpokAccountId),
}

/// Native role-owned, read-only proof inspection under the existing
/// process lease. No archive, network, signer or transport admission.
fn blackchpok_discovery_proof(args:&[OsString],role:BlackChpokArchiveRole)->Result<Vec<u8>,BlackChpokProcessError>{
    use BlackChpokProcessError as E;
    use blackchpok_crypto::blackchpok_discovery_hint::{BlackChpokDiscoveryRole as R,
        blackchpok_verify_offline_hint,BLACKCHPOK_DISCOVERY_WIRE_BYTES};
    if args.len()!=8||args[7]!="confirm-discovery-proof"{return Err(E::Arguments);}
    let verifier=match role{
        BlackChpokArchiveRole::Chain=>"chain",
        BlackChpokArchiveRole::LightNode=>"light",
        BlackChpokArchiveRole::Review=>return Err(E::Arguments),
    };
    let network=blackchpok_hex::<48>(blackchpok_text(&args[1])?)?;
    let publisher=blackchpok_hex::<48>(blackchpok_text(&args[2])?)?;
    if network==[0;48]||publisher==[0;48]{return Err(E::Arguments);}
    let target=match blackchpok_text(&args[3])?{
        "chain"=>R::Chain,"light"=>R::LightNode,"ide"=>R::Ide,_=>return Err(E::Arguments),
    };
    let now=blackchpok_number(blackchpok_text(&args[4])?)?;
    let issued=blackchpok_number(blackchpok_text(&args[5])?)?;
    let path=Path::new(&args[6]);
    if !path.is_absolute()||std::fs::symlink_metadata(path).map_err(|_|E::Input)?.file_type().is_symlink(){
        return Err(E::Input);
    }
    let proof=blackchpok_read_file(path,blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES+BLACKCHPOK_DISCOVERY_WIRE_BYTES)?;
    let hint=blackchpok_verify_offline_hint(network,publisher,target,now,issued,&proof).map_err(|_|E::Archive)?;
    Ok(format!("BLACKCHPOK_DISCOVERY_OFFLINE_V1 {verifier} {} {} {} {now} {issued} {}\n",
        blackchpok_text(&args[1])?,blackchpok_text(&args[2])?,blackchpok_text(&args[3])?,hint.expires).into_bytes())
}

fn blackchpok_run(args: &[OsString], role: BlackChpokArchiveRole) -> Result<Vec<u8>, BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    // initialize CONFIG CONFIG_SHA384 ARCHIVE ANCHOR
    // ingest CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384 BUNDLE
    // ingest-stdin CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384
    // balance CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384 ASSET ACCOUNT
    let mode = args.first().ok_or(E::Arguments).and_then(blackchpok_text)?;
    if mode=="discovery-proof"{return blackchpok_discovery_proof(args,role);}
    if matches!(mode,"device-profile-provision"|"device-profile-provision-native"){
        if role!=BlackChpokArchiveRole::Chain||args.len()!=11{return Err(E::Arguments);}
        let native=mode=="device-profile-provision-native";
        if if native{args[10]!="create-dedicated-operator"&&args[10]!="recover-dedicated-operator"}
            else{args[10]!="provision-device-profile"}{return Err(E::Arguments);}
        return blackchpok_profile_provision(args,native);
    }
    if matches!(mode,"device-key-create"|"device-key-recover"){
        let action=if mode=="device-key-create"{"create-dedicated-operator"}else{"recover-dedicated-operator"};
        if role!=BlackChpokArchiveRole::Chain||args.len()!=3||args[2]!=action{return Err(E::Arguments);}
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_key_vault::{
            blackchpok_create_device_key,blackchpok_recover_device_key};
        let public=if mode=="device-key-create"{blackchpok_create_device_key(Path::new(&args[1]),true)}
            else{blackchpok_recover_device_key(Path::new(&args[1]),true)}.map_err(|_|E::Archive)?;
        return Ok(format!("BLACKCHPOK_DEVICE_PUBLIC_V1 {}\n",blackchpok_hex_string(&public)).into_bytes());
    }
    if matches!(mode,"device-init"|"device-status"|"device-profile-recover"|"device-revoke"|"device-revoke-native"|"device-rotate-native"|"device-rotation-receipt"|"device-rotation-resume"|"device-reconnect-status"|"device-reconnect-tick"|"device-reconnect-stop"){
        if role!=BlackChpokArchiveRole::Chain{return Err(E::Arguments);}
        return blackchpok_device_command(args,mode);
    }
    if mode=="history-retention-init"{
        if role!=BlackChpokArchiveRole::LightNode||args.len()!=8||args[7]!="provision-history-retention"{
            return Err(E::Arguments);
        }
        use blackchpok_crypto::blackchpok_storage_lease::{
            blackchpok_phase_block_store::BlackChpokPhaseBlockStore,
            blackchpok_recovery_anchor_store::BlackChpokHistoryRetention};
        let config=Path::new(&args[1]);let archive=Path::new(&args[3]);let anchor=Path::new(&args[4]);
        let root=Path::new(&args[5]);
        blackchpok_explorer_cache::blackchpok_check_paths(root,archive,anchor,config).map_err(|_|E::Arguments)?;
        let hash=blackchpok_hex(blackchpok_text(&args[2])?)?;
        let profile=blackchpok_hex(blackchpok_text(&args[6])?)?;
        let genesis=blackchpok_role_genesis(&blackchpok_read_file(config,BLACKCHPOK_BOOTSTRAP_MAX)?,hash)?;
        let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Genesis)?;
        let floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
        let observer=BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,genesis,floor)?;
        let retention=BlackChpokHistoryRetention::blackchpok_initialize(root,archive,anchor,hash,profile,floor,true)
            .map_err(|_|E::Archive)?;
        return Ok(blackchpok_history_receipt_line(retention.blackchpok_receipt(hash).map_err(|_|E::Archive)?,
            observer.blackchpok_identity()?));
    }
    if matches!(mode,"history-reconcile"|"history-resume-stdin"){
        if role!=BlackChpokArchiveRole::LightNode{return Err(E::Arguments);}
        return blackchpok_history_recovery(args,mode=="history-resume-stdin");
    }
    if matches!(mode,"segmented-init"|"segmented-head"|"segmented-ingest-stdin"|"segmented-export-range"|"segmented-recover"|"segmented-history-serve-stdin"|"segmented-session"){
        if role!=BlackChpokArchiveRole::Chain{return Err(E::Arguments);}
        return blackchpok_segmented_command(args,mode);
    }
    if matches!(mode,"adaptive-init"|"adaptive-sync"|"adaptive-recover"|"adaptive-replay"){
        if role!=BlackChpokArchiveRole::Chain{return Err(E::Arguments);}
        return blackchpok_adaptive_command(args,mode);
    }
    // The independent offline review executable is not a second native
    // Light Node. It may read this exact immutable public cache under its
    // own storage lease, never publish or select a newer retained floor.
    if mode == "explorer-cache-read" && matches!(role,BlackChpokArchiveRole::LightNode|BlackChpokArchiveRole::Review) {
        if args.len() != 5 { return Err(E::Arguments); }
        let genesis = blackchpok_hex(blackchpok_text(&args[2])?)?;
        let height = blackchpok_number(blackchpok_text(&args[3])?)?;
        let expected = blackchpok_hex(blackchpok_text(&args[4])?)?;
        return blackchpok_explorer_cache::blackchpok_read(Path::new(&args[1]), genesis, height, expected)
            .map_err(|_| E::Archive);
    }
    if matches!(mode, "explorer-cache-read-attested" | "explorer-web-preview") && role == BlackChpokArchiveRole::LightNode {
        use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES, blackchpok_explorer_attestation::{
            BlackChpokExplorerAttestation, BlackChpokExplorerLocale,
            BLACKCHPOK_EXPLORER_ATTESTATION_BYTES, BLACKCHPOK_EXPLORER_SNAPSHOT_MAX,
        }};
        let locale = if mode == "explorer-web-preview" {
            if args.len() != 9 { return Err(E::Arguments); }
            Some(match blackchpok_text(&args[8])? {
                "en" => BlackChpokExplorerLocale::English,
                "uk" => BlackChpokExplorerLocale::Ukrainian,
                _ => return Err(E::Arguments),
            })
        } else {
            if args.len() != 8 { return Err(E::Arguments); }
            None
        };
        let genesis = blackchpok_hex(blackchpok_text(&args[2])?)?;
        let floor = BlackChpokPhaseArchiveFloor {
            height: blackchpok_number(blackchpok_text(&args[3])?)?,
            record_digest: blackchpok_hex(blackchpok_text(&args[4])?)?,
        };
        let key_path = Path::new(&args[5]);
        let pin = blackchpok_hex(blackchpok_text(&args[6])?)?;
        let proof_path = Path::new(&args[7]);
        if !key_path.is_absolute() || !proof_path.is_absolute() { return Err(E::Arguments); }
        let key: [u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] = blackchpok_read_file(key_path, BLACKCHPOK_ML_DSA_PUBLIC_BYTES)?
            .try_into().map_err(|_| E::Input)?;
        let proof = blackchpok_read_file(proof_path, BLACKCHPOK_EXPLORER_ATTESTATION_BYTES)?;
        let attestation = BlackChpokExplorerAttestation::blackchpok_verify(genesis, floor, &key, pin, &proof)
            .map_err(|_| E::Archive)?;
        if let Some(locale) = locale {
            let path = Path::new(&args[1]);
            if !path.is_absolute() { return Err(E::Arguments); }
            let bytes = blackchpok_read_file(path, BLACKCHPOK_EXPLORER_SNAPSHOT_MAX)?;
            return attestation.blackchpok_render_web_preview(&bytes, locale).map_err(|_| E::Archive);
        }
        let bytes = blackchpok_explorer_cache::blackchpok_read(Path::new(&args[1]), genesis, floor.height,
            attestation.blackchpok_snapshot_digest()).map_err(|_| E::Archive)?;
        attestation.blackchpok_verify_snapshot(&bytes).map_err(|_| E::Archive)?;
        return Ok(bytes);
    }
    let expected_len = match mode { "initialize" => 5, "ingest" => 8,
        "ingest-stdin" | "head" => 7,
        "economic-policy" if role != BlackChpokArchiveRole::Chain => 7,
        "explorer-snapshot" | "explorer-attestation-message" if role == BlackChpokArchiveRole::LightNode => 7,
        "explorer-cache-publish" if role == BlackChpokArchiveRole::LightNode => 8,
        "export" if role == BlackChpokArchiveRole::Chain => 7,
        "export-range" if role == BlackChpokArchiveRole::Chain => 10,
        "catch-up-stdin" | "history-catch-up-stdin" if role == BlackChpokArchiveRole::LightNode => 9,
        "balance" if role != BlackChpokArchiveRole::Chain => 9,
        "locked" if role != BlackChpokArchiveRole::Chain => 8,
        _ => return Err(E::Arguments) };
    if args.len() != expected_len { return Err(E::Arguments); }
    let config_digest = blackchpok_hex(blackchpok_text(&args[2])?)?;
    let floor = || -> Result<BlackChpokPhaseArchiveFloor, E> {
        Ok(BlackChpokPhaseArchiveFloor {
            height: blackchpok_number(blackchpok_text(&args[5])?)?,
            record_digest: blackchpok_hex(blackchpok_text(&args[6])?)?,
        })
    };
    let action = match mode {
        "initialize" => BlackChpokProcessAction::Initialize,
        "head" => BlackChpokProcessAction::Head(floor()?),
        "economic-policy" => BlackChpokProcessAction::EconomicPolicy(floor()?),
        "explorer-snapshot" => BlackChpokProcessAction::ExplorerSnapshot(floor()?),
        "explorer-attestation-message" => BlackChpokProcessAction::ExplorerAttestationMessage(floor()?),
        "explorer-cache-publish" => BlackChpokProcessAction::ExplorerCachePublish(floor()?),
        "export" => BlackChpokProcessAction::Export(floor()?),
        "export-range" => BlackChpokProcessAction::ExportRange(floor()?, BlackChpokPhaseArchiveFloor {
            height: blackchpok_number(blackchpok_text(&args[7])?)?,
            record_digest: blackchpok_hex(blackchpok_text(&args[8])?)?,
        }, blackchpok_number(blackchpok_text(&args[9])?)?),
        "history-catch-up-stdin" => {
            let prior=floor()?;
            let target=BlackChpokPhaseArchiveFloor{
                height:blackchpok_number(blackchpok_text(&args[7])?)?,
                record_digest:blackchpok_hex(blackchpok_text(&args[8])?)?,
            };
            let request=BlackChpokHistoryRequest::blackchpok_new(config_digest,prior,target).map_err(|_|E::Arguments)?;
            let bundles=request.blackchpok_read_local_response(&mut io::stdin().lock()).map_err(|_|E::Input)?;
            BlackChpokProcessAction::CatchUp(prior,target,bundles)
        }
        "catch-up-stdin" => {
            let prior = floor()?;
            let target = BlackChpokPhaseArchiveFloor {
                height: blackchpok_number(blackchpok_text(&args[7])?)?,
                record_digest: blackchpok_hex(blackchpok_text(&args[8])?)?,
            };
            let count = target.height.checked_sub(prior.height).ok_or(E::Arguments)?;
            if count == 0 || count > BLACKCHPOK_CATCHUP_MAX_BLOCKS as u64 { return Err(E::Arguments); }
            let mut input = io::stdin().lock();
            let mut bundles = Vec::new();
            for _ in 0..count {
                let bytes = blackchpok_read_frame_bounded(&mut input, BLACKCHPOK_PUBLIC_MAX_BYTES)
                    .map_err(|_| E::Input)?.ok_or(E::Input)?;
                BlackChpokPublicBundle::blackchpok_decode(&bytes)?;
                bundles.push(bytes);
            }
            // Reject extra data before opening the archive, without allocating
            // a further frame or waiting for its advertised body.
            let mut extra = [0; 1];
            loop {
                match input.read(&mut extra) {
                    Ok(0) => break,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    _ => return Err(E::Input),
                }
            }
            BlackChpokProcessAction::CatchUp(prior, target, bundles)
        }
        "ingest" => {
            let floor = floor()?;
            let bytes = blackchpok_read_file(Path::new(&args[7]), BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            BlackChpokPublicBundle::blackchpok_decode(&bytes)?;
            BlackChpokProcessAction::Ingest(floor, bytes)
        }
        "ingest-stdin" => {
            let floor = floor()?;
            let bytes = blackchpok_read_bundle(io::stdin().lock())?;
            BlackChpokPublicBundle::blackchpok_decode(&bytes)?;
            BlackChpokProcessAction::Ingest(floor, bytes)
        }
        "locked" => {
            let account = blackchpok_hex(blackchpok_text(&args[7])?)?;
            if account == [0;32] {return Err(E::Arguments);}
            BlackChpokProcessAction::Locked(floor()?,account)
        }
        "balance" => {
            let account = blackchpok_hex(blackchpok_text(&args[8])?)?;
            if account == [0; 32] { return Err(E::Arguments); }
            BlackChpokProcessAction::Balance(floor()?, blackchpok_asset(blackchpok_text(&args[7])?)?, account)
        }
        _ => return Err(E::Arguments),
    };
    // Parse all supplied arguments and bounded input before opening stores.
    let bytes = blackchpok_read_file(Path::new(&args[1]), BLACKCHPOK_BOOTSTRAP_MAX)?;
    let genesis = if role == BlackChpokArchiveRole::Review {
        blackchpok_genesis(&bytes, config_digest, None)?
    } else {
        blackchpok_role_genesis(&bytes, config_digest)?
    };
    let archive = Path::new(&args[3]);
    let anchor = Path::new(&args[4]);
    match action {
        BlackChpokProcessAction::Initialize => {
            let observer = BlackChpokPublicObserver::blackchpok_initialize(archive, anchor, genesis)?;
            Ok(blackchpok_head_line(observer.blackchpok_identity()?).into_bytes())
        }
        BlackChpokProcessAction::Head(floor) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            Ok(blackchpok_head_line(observer.blackchpok_identity()?).into_bytes())
        }
        BlackChpokProcessAction::EconomicPolicy(floor) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            let mut response = blackchpok_head_line(observer.blackchpok_identity()?);
            let policy = observer.blackchpok_economic_review()?.ok_or(E::Archive)?;
            response.push_str(&format!("BLACKCHPOK_REVIEW_ECONOMIC_V1 {} {} {} {} {} {} {} {}\n",
                policy.revision, blackchpok_hex_string(&policy.policy.owner),
                blackchpok_hex_string(&policy.policy.treasury), policy.policy.genesis_units,
                policy.policy.lifetime_budget, policy.policy.block_budget,
                policy.policy.valid_through, policy.block_issued));
            match policy.pending {
                Some(p) => response.push_str(&format!("BLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 {} {} {} {}\n",
                    p.activation,p.lifetime_budget,p.block_budget,p.valid_through)),
                None => response.push_str("BLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 none\n"),
            }
            if let Some(fees) = observer.blackchpok_fee_review()? {
                response.push_str(&format!("BLACKCHPOK_REVIEW_FEE_V1 {} {} {} {}\n",
                    fees.policy.schedule.fee,fees.policy.schedule.reward_each,fees.block_fees,fees.block_rewards));
                response.push_str(&format!("BLACKCHPOK_REVIEW_REWARDS_V1 {} {} {} {}\n",
                    blackchpok_hex_string(&fees.policy.rewards[0]),blackchpok_hex_string(&fees.policy.rewards[1]),
                    blackchpok_hex_string(&fees.policy.rewards[2]),blackchpok_hex_string(&fees.policy.rewards[3])));
                match fees.pending {
                    Some(p) => response.push_str(&format!("BLACKCHPOK_REVIEW_FEE_PENDING_V1 {} {}\n",p.fee,p.reward_each)),
                    None => response.push_str("BLACKCHPOK_REVIEW_FEE_PENDING_V1 none\n"),
                }
            }
            Ok(response.into_bytes())
        }
        BlackChpokProcessAction::ExplorerSnapshot(floor) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            blackchpok_explorer_snapshot(&observer, &config_digest)
        }
        BlackChpokProcessAction::ExplorerAttestationMessage(floor) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            let snapshot = blackchpok_explorer_snapshot(&observer, &config_digest)?;
            blackchpok_crypto::blackchpok_explorer_attestation::blackchpok_explorer_message(config_digest, floor, &snapshot)
                .map_err(|_| E::Archive)
        }
        BlackChpokProcessAction::ExplorerCachePublish(floor) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            let bytes = blackchpok_explorer_snapshot(&observer, &config_digest)?;
            blackchpok_explorer_cache::blackchpok_publish(Path::new(&args[7]), archive, anchor,
                Path::new(&args[1]), &config_digest, floor.height, &bytes).map_err(|_| E::Archive)?;
            Ok(bytes)
        }
        BlackChpokProcessAction::Export(floor) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            Ok(observer.blackchpok_export_latest()?)
        }
        BlackChpokProcessAction::ExportRange(floor, prior, end) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            let mut output = Vec::new();
            for bundle in observer.blackchpok_export_range(prior, end)? {
                blackchpok_write_frame_bounded(&mut output, &bundle, BLACKCHPOK_PUBLIC_MAX_BYTES)
                    .map_err(|_| E::Output)?;
            }
            Ok(output)
        }
        BlackChpokProcessAction::CatchUp(prior, target, bundles) => {
            let mut observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, prior)?;
            Ok(blackchpok_head_line(observer.blackchpok_catch_up(target, &bundles)?).into_bytes())
        }
        BlackChpokProcessAction::Ingest(floor, bytes) => {
            let mut observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            Ok(blackchpok_head_line(observer.blackchpok_ingest(&bytes)?).into_bytes())
        }
        BlackChpokProcessAction::Locked(floor,account) => {
            let observer=BlackChpokPublicObserver::blackchpok_claim(archive,anchor,genesis,floor)?;
            let mut response=blackchpok_head_line(observer.blackchpok_identity()?);
            response.push_str(&format!("BLACKCHPOK_REVIEW_LOCKED_V1 {}\n",observer.blackchpok_locked(account)?));
            Ok(response.into_bytes())
        }
        BlackChpokProcessAction::Balance(floor, asset, account) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            blackchpok_balance_response(&observer, asset, account)
        }
    }
}


/// Provisioned device authority only. Profile is independently pinned;
/// it holds public key and local association metadata, never private keys.
/// No USB operation or automatic provisioning from the GUI.
/// Explicit local provisioner for the existing immutable host profile.
fn blackchpok_profile_provision(args:&[OsString],native:bool)->Result<Vec<u8>,BlackChpokProcessError>{
    use BlackChpokProcessError as E;
    use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
        blackchpok_storage_lease::{blackchpok_device_manager::blackchpok_device_profile::{
            blackchpok_provision_device_profile,blackchpok_preflight_device_profile},
            blackchpok_device_key_vault::{blackchpok_create_device_key,blackchpok_recover_device_key},
            blackchpok_phase_block_store::BlackChpokPhaseBlockStore}};
    let paths=[1,3,4,5,6].map(|i|Path::new(&args[i]));
    if paths.iter().any(|p|!p.is_absolute()){return Err(E::Arguments);}
    let mut canonical=Vec::new();
    for path in paths{canonical.push(path.canonicalize().map_err(|_|E::Input)?);}
    let vault=Path::new(&args[9]);
    if native{
        if !vault.is_absolute(){return Err(E::Arguments);}
        canonical.push(vault.canonicalize().map_err(|_|E::Input)?);
    }
    for i in 0..canonical.len(){for j in i+1..canonical.len(){
        if canonical[i].starts_with(&canonical[j])||canonical[j].starts_with(&canonical[i]){return Err(E::Arguments);}
    }}
    // Scan is advisory, not an OS permission check or disk attestation.
    let volumes=blackchpok_crypto::blackchpok_native_media::blackchpok_scan().map_err(|_|E::Archive)?;
    for path in &canonical{
        if volumes.iter().any(|v|path.starts_with(v.blackchpok_mount())){return Err(E::Arguments);}
    }
    let config=blackchpok_read_file(paths[0],BLACKCHPOK_BOOTSTRAP_MAX)?;
    let genesis=blackchpok_role_genesis(&config,blackchpok_hex(blackchpok_text(&args[2])?)?)?;
    let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Archive)?;
    let floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
    let account=blackchpok_hex(blackchpok_text(&args[7])?)?;
    let budget=blackchpok_number(blackchpok_text(&args[8])?)?;
    let roots=[paths[2],paths[3],paths[4]];
    let authority=if native{
        blackchpok_preflight_device_profile(paths[1],roots,vault,floor,account,budget).map_err(|_|E::Archive)?;
        // Never automatically turn a failed recovery into a create.
        // These are separate explicit operator decisions.
        if args[10]=="create-dedicated-operator"{
            blackchpok_create_device_key(vault,true)
        }else{blackchpok_recover_device_key(vault,true)}.map_err(|_|E::Archive)?
    }else{blackchpok_hex::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(blackchpok_text(&args[9])?)?};
    let receipt=blackchpok_provision_device_profile(paths[1],roots,floor,account,budget,authority,true)
        .map_err(|_|E::Archive)?;
    Ok(format!("BLACKCHPOK_DEVICE_PROFILE_V1 {}\nBLACKCHPOK_DEVICE_STATUS_V1 {} {} {} {} {}\n",
        blackchpok_hex_string(&receipt.digest),receipt.status.registry.revision,
        blackchpok_hex_string(&receipt.status.registry.digest),receipt.status.progress.height,
        blackchpok_hex_string(&receipt.status.progress.record_digest),blackchpok_text(&args[8])?).into_bytes())
}

fn blackchpok_device_command(args:&[OsString],mode:&str)->Result<Vec<u8>,BlackChpokProcessError>{
    use BlackChpokProcessError as E;
    use aws_lc_rs::digest::{digest,SHA384};
    use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
        blackchpok_storage_lease::blackchpok_device_manager::{
            BlackChpokDeviceBinding,BlackChpokDeviceRegistryHead,
            blackchpok_device_service::{BlackChpokDeviceService,BlackChpokDeviceStatus,
                BlackChpokDeviceOperation,BlackChpokDeviceOutcome}},
        blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit}};
    const BLACKCHPOK_PROFILE_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:HOST-PROFILE:v1\0";
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::blackchpok_device_profile::BLACKCHPOK_PROFILE_BYTES;
    fn blackchpok_take<const N:usize>(rest:&mut &[u8])->Result<[u8;N],BlackChpokProcessError>{
        let (head,tail)=rest.split_at_checked(N).ok_or(E::Input)?;
        *rest=tail;head.try_into().map_err(|_|E::Input)
    }
    if args.len()!=match mode{"device-revoke"=>10,"device-revoke-native"=>11,
        "device-reconnect-status"|"device-reconnect-tick"|"device-reconnect-stop"=>8,"device-profile-recover"=>7,"device-rotate-native"|"device-rotation-receipt"|"device-rotation-resume"=>17,_=>6}{return Err(E::Arguments);}
    let paths=[Path::new(&args[1]),Path::new(&args[3]),Path::new(&args[4]),Path::new(&args[5])];
    if paths.iter().any(|p|!p.is_absolute()){return Err(E::Arguments);}
    let profile=blackchpok_read_file(paths[0],BLACKCHPOK_PROFILE_BYTES)?;
    let pin=blackchpok_hex::<48>(blackchpok_text(&args[2])?)?;
    if profile.len()!=BLACKCHPOK_PROFILE_BYTES||digest(&SHA384,&profile).as_ref()!=pin{return Err(E::Input);}
    let mut rest=profile.strip_prefix(BLACKCHPOK_PROFILE_DOMAIN).ok_or(E::Input)?;
    let binding=BlackChpokDeviceBinding{id:blackchpok_take(&mut rest)?,
        genesis:BlackChpokPhaseArchiveFloor{height:0,record_digest:blackchpok_take(&mut rest)?},
        account:blackchpok_take(&mut rest)?,budget:u64::from_be_bytes(blackchpok_take(&mut rest)?),
        salt:blackchpok_take(&mut rest)?};
    let budget=binding.budget;let genesis=binding.genesis;
    let authority=blackchpok_take::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(&mut rest)?;
    let expected=BlackChpokDeviceStatus{
        registry:BlackChpokDeviceRegistryHead{revision:u64::from_be_bytes(blackchpok_take(&mut rest)?),digest:blackchpok_take(&mut rest)?},
        progress:BlackChpokPhaseArchiveFloor{height:u64::from_be_bytes(blackchpok_take(&mut rest)?),record_digest:blackchpok_take(&mut rest)?}};
    if !rest.is_empty(){return Err(E::Input);}
    let profile_path=paths[0].canonicalize().map_err(|_|E::Input)?;
    for root in &paths[1..]{
        let root=root.canonicalize().map_err(|_|E::Input)?;
        if profile_path.starts_with(&root){return Err(E::Arguments);}
    }
    let roots=[paths[1],paths[2],paths[3]];
    let mut service=if mode=="device-profile-recover"{
        if args[6]!="reconcile-initial-profile"{return Err(E::Arguments);}
        // No actual device or native credential is needed. Reject known
        // removable authority roots, including the immutable profile.
        let volumes=blackchpok_crypto::blackchpok_native_media::blackchpok_scan().map_err(|_|E::Archive)?;
        for path in paths{
            let path=path.canonicalize().map_err(|_|E::Input)?;
            if volumes.iter().any(|v|path.starts_with(v.blackchpok_mount())){return Err(E::Arguments);}
        }
        BlackChpokDeviceService::blackchpok_reconcile_initial(roots,binding,authority,expected,true)
    }else if mode=="device-init"{
        if expected.registry.revision!=0||expected.registry.digest!=[0;48]||expected.progress!=genesis{return Err(E::Arguments);}
        BlackChpokDeviceService::blackchpok_initialize(roots,binding,authority,true)
    }else{BlackChpokDeviceService::blackchpok_open(roots,binding,authority,expected)}.map_err(|_|E::Archive)?;
    if matches!(mode,"device-rotate-native"|"device-rotation-receipt"|"device-rotation-resume"){
        let recover=mode!="device-rotate-native";
        let resume=mode=="device-rotation-resume";
        let confirmation=if resume{"resume-dedicated-rotation"}else if recover{"recover-dedicated-rotation"}else{"rotate-dedicated-operator"};
        if args[16]!=confirmation{return Err(E::Arguments);}
        let displayed=BlackChpokDeviceStatus{registry:BlackChpokDeviceRegistryHead{
            revision:blackchpok_number(blackchpok_text(&args[6])?)?,digest:blackchpok_hex(blackchpok_text(&args[7])?)?},
            progress:BlackChpokPhaseArchiveFloor{height:blackchpok_number(blackchpok_text(&args[8])?)?,
                record_digest:blackchpok_hex(blackchpok_text(&args[9])?)?}};
        if displayed.registry.revision!=if recover{2}else{1}{return Err(E::Archive);}
        if service.blackchpok_status().map_err(|_|E::Archive)?!=displayed{return Err(E::Archive);}
        let destinations=[10,11,12,13,14,15].map(|i|Path::new(&args[i]));
        let mut canonical=Vec::new();
        for p in paths.into_iter().chain(destinations){
            if !p.is_absolute(){return Err(E::Arguments);}
            canonical.push(p.canonicalize().map_err(|_|E::Input)?);
        }
        for i in 0..canonical.len(){for j in i+1..canonical.len(){
            if canonical[i].starts_with(&canonical[j])||canonical[j].starts_with(&canonical[i]){return Err(E::Arguments);}
        }}
        let volumes=blackchpok_crypto::blackchpok_native_media::blackchpok_scan().map_err(|_|E::Archive)?;
        if canonical.iter().any(|p|volumes.iter().any(|v|p.starts_with(v.blackchpok_mount()))){return Err(E::Arguments);}
        let roots=[destinations[2],destinations[3],destinations[4]];
        let receipt=if resume{service.blackchpok_resume_rotation(destinations[1],roots,true)}
            else if recover{service.blackchpok_recover_rotation_receipt(destinations[1],roots,true)}
            else{service.blackchpok_rotate_native(destinations[0],destinations[5],destinations[1],roots,true)}
            .map_err(|_|E::Archive)?;
        let old=receipt.predecessor;let next=receipt.successor.status;
        return Ok(format!("BLACKCHPOK_DEVICE_ROTATION_V1 {} {} {} {}\nBLACKCHPOK_DEVICE_PROFILE_V1 {}\nBLACKCHPOK_DEVICE_STATUS_V1 {} {} {} {} {}\n",
            old.registry.revision,blackchpok_hex_string(&old.registry.digest),old.progress.height,
            blackchpok_hex_string(&old.progress.record_digest),blackchpok_hex_string(&receipt.successor.digest),
            next.registry.revision,blackchpok_hex_string(&next.registry.digest),next.progress.height,
            blackchpok_hex_string(&next.progress.record_digest),budget).into_bytes());
    }
    if matches!(mode,"device-revoke"|"device-revoke-native"){
        let displayed=BlackChpokDeviceStatus{registry:BlackChpokDeviceRegistryHead{
            revision:blackchpok_number(blackchpok_text(&args[6])?)?,digest:blackchpok_hex(blackchpok_text(&args[7])?)?},
            progress:BlackChpokPhaseArchiveFloor{height:blackchpok_number(blackchpok_text(&args[8])?)?,
                record_digest:blackchpok_hex(blackchpok_text(&args[9])?)?}};
        if displayed.registry.revision!=1||service.blackchpok_status().map_err(|_|E::Archive)?!=displayed{return Err(E::Archive);}
        // Revoke must remain available even while optional storage is busy.
        let gate=BlackChpokResourceGate::blackchpok_new(BlackChpokResourceLimit{bytes:2,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).map_err(|_|E::Archive)?;
        let outcome=if mode=="device-revoke-native"{
            let vault=Path::new(&args[10]);
            if !vault.is_absolute(){return Err(E::Arguments);}
            let vault=vault.canonicalize().map_err(|_|E::Input)?;
            if profile_path.starts_with(&vault){return Err(E::Arguments);}
            service.blackchpok_revoke_native(&vault,true,&gate)
        }else{
            service.blackchpok_exchange(BlackChpokDeviceOperation::Revoke,None,None,
                &mut io::stdin().lock(),&mut io::stdout().lock(),None,&gate,0)
        }.map_err(|_|E::Archive)?;
        if !matches!(outcome,BlackChpokDeviceOutcome::Revoked(_)){return Err(E::Archive);}
    }
    let reconnect=if mode.starts_with("device-reconnect-"){
        Some(blackchpok_reconnect_command(&mut service,mode,&args[6..],&paths)?)
    }else{None};
    let status=service.blackchpok_status().map_err(|_|E::Archive)?;
    let mut response=format!("BLACKCHPOK_DEVICE_STATUS_V1 {} {} {} {} {}\n",status.registry.revision,
        blackchpok_hex_string(&status.registry.digest),status.progress.height,
        blackchpok_hex_string(&status.progress.record_digest),budget);
    if let Some(line)=reconnect{response.push_str(&line);}
    Ok(response.into_bytes())
}

/// Fixed host-provisioned profile, independently hash-pinned. System
/// notifications are hints only; the native role checks the exact grant,
/// canonical source and fresh OS volume observation before each batch.
fn blackchpok_reconnect_command(
    service:&mut blackchpok_crypto::blackchpok_storage_lease::blackchpok_device_manager::blackchpok_device_service::BlackChpokDeviceService,
    mode:&str,args:&[OsString],service_paths:&[&Path;4])->Result<String,BlackChpokProcessError>{
    use BlackChpokProcessError as E;
    use aws_lc_rs::digest::{digest,SHA384};
    use blackchpok_crypto::{
        blackchpok_storage_lease::blackchpok_device_manager::{
            BlackChpokDeviceRegistryHead,
            blackchpok_device_service::{BlackChpokDeviceStatus,BlackChpokDeviceOutcome,
                blackchpok_device_reconnect::BlackChpokReconnectHead}},
        blackchpok_native_media::blackchpok_scan,
        blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit}};
    let profile=Path::new(&args[0]);
    if !profile.is_absolute(){return Err(E::Arguments);}
    let bytes=blackchpok_read_file(profile,32768)?;
    if digest(&SHA384,&bytes).as_ref()!=blackchpok_hex::<48>(blackchpok_text(&args[1])?)?{return Err(E::Input);}
    let text=std::str::from_utf8(&bytes).map_err(|_|E::Input)?;
    let fields:Vec<_>=text.strip_suffix('\n').ok_or(E::Input)?.split('\n').collect();
    let segmented=match (fields.first().copied(),fields.len()){
        (Some("BLACKCHPOK_RECONNECT_PROFILE_V1"),16)=>None,
        (Some("BLACKCHPOK_RECONNECT_PROFILE_V2"),19)=>Some((
            blackchpok_number(fields[16])?,blackchpok_hex::<48>(fields[17])?,blackchpok_number(fields[18])?)),
        _=>return Err(E::Input),
    };
    let [_,policy,anchor,media,config,config_pin,source,source_anchor,
        source_height,source_digest,registry_digest,approved_height,approved_digest,target_height,target_digest,grant_digest]
        = &fields[..16]else{return Err(E::Input);};
    if fields.iter().any(|v|v.is_empty()||v.chars().any(char::is_control)){return Err(E::Input);}
    let [policy,anchor,media,config,source,source_anchor]=[*policy,*anchor,*media,*config,*source,*source_anchor].map(Path::new);
    if [policy,anchor,media,config,source,source_anchor].iter().any(|p|!p.is_absolute()){return Err(E::Arguments);}
    let floor=|height:&str,hash:&str|->Result<BlackChpokPhaseArchiveFloor,BlackChpokProcessError>{
        Ok(BlackChpokPhaseArchiveFloor{height:blackchpok_number(height)?,record_digest:blackchpok_hex(hash)?})
    };
    let expected=BlackChpokReconnectHead{revision:1,digest:blackchpok_hex(grant_digest)?};
    let target=floor(target_height,target_digest)?;
    let approved=BlackChpokDeviceStatus{registry:BlackChpokDeviceRegistryHead{revision:1,digest:blackchpok_hex(registry_digest)?},
        progress:floor(approved_height,approved_digest)?};
    let source_floor=floor(source_height,source_digest)?;
    if target.height<=approved.progress.height||target.height>source_floor.height||source_floor.height>4096{return Err(E::Arguments);}
    // Offline stop must not need the medium or the source to be online.
    // The anchor APIs independently validate protected policy roots.
    let head=if mode=="device-reconnect-stop"{
        service.blackchpok_revoke_anchored_reconnect(policy,anchor,expected,true).map_err(|_|E::Archive)?
    }else{
        service.blackchpok_anchored_reconnect_status(policy,anchor,expected).map_err(|_|E::Archive)?
    };
    let current=service.blackchpok_status().map_err(|_|E::Archive)?;
    if head.revision==1&&current.registry==approved.registry
        &&(current.progress.height<approved.progress.height||current.progress.height>target.height
            ||current.progress.height==target.height&&current.progress!=target
            ||current.progress.height==approved.progress.height&&current.progress!=approved.progress){
        return Err(E::Archive);
    }
    let mut state=if head.revision==2{"revoked"}else if current.registry!=approved.registry{"disabled"}
        else if current.progress==target{"complete"}else{"ready"};
    if mode=="device-reconnect-tick"&&state=="ready"{
        // Reject overlap with primary/archive authority, including a
        // profile or config stored on the selected removable medium.
        let paths=[policy,anchor,media,config,source,source_anchor,profile,
            service_paths[0],service_paths[1],service_paths[2],service_paths[3]];
        let mut canonical=Vec::new();
        // Native scan is observation only. No fallback to a local folder.
        let volumes=blackchpok_scan().map_err(|_|E::Archive)?;
        let matched:Vec<_>=volumes.iter().filter_map(|v|v.blackchpok_refresh(media).ok()).collect();
        if matched.is_empty(){state="waiting";}
        else{
            if matched.len()!=1{return Err(E::Archive);}
            for path in paths{canonical.push(path.canonicalize().map_err(|_|E::Input)?);}
            // Protect the entire observed USB mount, not merely the
            // selected archive subdirectory. A sibling directory could
            // otherwise hold a primary source or independent authority.
            let mount=matched[0].blackchpok_mount();
            for (index,path) in canonical.iter().enumerate(){
                if index!=2&&path.starts_with(mount){return Err(E::Arguments);}
            }
            for i in 0..canonical.len(){for j in i+1..canonical.len(){
                if canonical[i].starts_with(&canonical[j])||canonical[j].starts_with(&canonical[i]){
                    return Err(E::Arguments);
                }
            }}
            // The source is opened at its independently pinned floor.
            // No signer or consensus state is modified by this command.
            let bootstrap=blackchpok_read_file(config,BLACKCHPOK_BOOTSTRAP_MAX)?;
            let genesis=blackchpok_role_genesis(&bootstrap,blackchpok_hex(config_pin)?)?;
            use blackchpok_crypto::blackchpok_storage_lease::{
                blackchpok_adaptive_archive::{BlackChpokAdaptiveHead,BlackChpokChainAdaptiveArchive,BLACKCHPOK_SEGMENT_WORK_BYTES},
                blackchpok_phase_block_store::BlackChpokPhaseBlockStore};
            // The segment view holds one optional lease throughout the
            // batch; the copy gets its own bounded lease. Priority reserve
            // is separate and cannot be borrowed.
            let gate=BlackChpokResourceGate::blackchpok_new(
                BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES+64*1024*1024,slots:3},
                BlackChpokResourceLimit{bytes:32*1024*1024,slots:1}).map_err(|_|E::Archive)?;
            gate.blackchpok_configure_optional(true).map_err(|_|E::Archive)?;
            let mut grant=service.blackchpok_open_anchored_reconnect(policy,anchor,media,Some(&matched[0]),
                approved,target,expected).map_err(|_|E::Archive)?;
            // Coordinate expensive source opening/replay with other
            // cooperating processes. Release before the existing native
            // copy path claims its own host slot; source lease stays held.
            let slot=blackchpok_crypto::blackchpok_host_storage::BlackChpokHostStorageLease::blackchpok_claim()
                .map_err(|_|E::Archive)?;
            let outcome=if let Some((revision,segment_digest,budget))=segmented{
                let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Archive)?;
                let archive=BlackChpokChainAdaptiveArchive::blackchpok_open(source,source_anchor,
                    BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial),budget,
                    BlackChpokAdaptiveHead{revision,floor:source_floor,digest:segment_digest},&gate)
                    .map_err(|_|E::Archive)?;
                let view=archive.blackchpok_verified_source(genesis,&gate).map_err(|_|E::Archive)?;
                drop(slot);
                grant.blackchpok_tick(service,&view,&gate,matched[0].blackchpok_available())
            }else{
                let observer=BlackChpokPublicObserver::blackchpok_claim(source,source_anchor,genesis,source_floor)?;
                drop(slot);
                grant.blackchpok_tick(service,&observer,&gate,matched[0].blackchpok_available())
            }.map_err(|_|E::Archive)?;
            state=match outcome{Some(BlackChpokDeviceOutcome::Synced(f)) if f==target=>"complete",
                Some(BlackChpokDeviceOutcome::Synced(_))=>"copied",None=>"complete",_=>return Err(E::Archive)};
        }
    }
    Ok(format!("BLACKCHPOK_RECONNECT_STATUS_V1 {} {} {} {}\n",head.revision,
        blackchpok_hex_string(&head.digest),target.height,state))
}

/// Explicit segmented Chain review store; no per-block source root.
fn blackchpok_segmented_command(args:&[OsString],mode:&str)->Result<Vec<u8>,BlackChpokProcessError>{
    use BlackChpokProcessError as E;
    use blackchpok_crypto::{blackchpok_storage_lease::{
        blackchpok_adaptive_archive::{BlackChpokChainAdaptiveArchive,BlackChpokAdaptiveHead,BLACKCHPOK_SEGMENT_WORK_BYTES},
        blackchpok_phase_block_store::BlackChpokPhaseBlockStore},
        blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit},
        blackchpok_native_media::blackchpok_disk_available};
    let expected_len=match mode{"segmented-init"=>7,"segmented-head"=>11,
        "segmented-ingest-stdin"|"segmented-recover"=>13,"segmented-export-range"=>14,"segmented-history-serve-stdin"|"segmented-session"=>15,_=>return Err(E::Arguments)};
    if args.len()!=expected_len{return Err(E::Arguments);}
    let number=|i:usize|blackchpok_number(blackchpok_text(&args[i])?);
    let hash=|i:usize|blackchpok_hex::<48>(blackchpok_text(&args[i])?);
    let root=Path::new(&args[3]);let anchor=Path::new(&args[4]);
    if !root.is_absolute()||!anchor.is_absolute(){return Err(E::Arguments);}
    let budget=number(5)?;let reserve=number(6)?;
    if budget==0||reserve==0{return Err(E::Arguments);}
    let config=blackchpok_read_file(Path::new(&args[1]),BLACKCHPOK_BOOTSTRAP_MAX)?;
    let config_hash=hash(2)?;
    let history=if matches!(mode,"segmented-history-serve-stdin"|"segmented-session"){
        let prior=BlackChpokPhaseArchiveFloor{height:number(11)?,record_digest:hash(12)?};
        let target=BlackChpokPhaseArchiveFloor{height:number(13)?,record_digest:hash(14)?};
        let request=BlackChpokHistoryRequest::blackchpok_new(config_hash,prior,target).map_err(|_|E::Arguments)?;
        if mode!="segmented-session"{
            request.blackchpok_read_local_query(&mut io::stdin().lock()).map_err(|_|E::Input)?;
        }
        Some((request,prior,target))
    }else{None};
    let genesis=blackchpok_role_genesis(&config,config_hash)?;
    let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Archive)?;
    let initial_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
    let gate=BlackChpokResourceGate::blackchpok_new(
        BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES+32*1024*1024,slots:2},
        BlackChpokResourceLimit{bytes:32*1024*1024,slots:1}).map_err(|_|E::Archive)?;
    gate.blackchpok_configure_optional(true).map_err(|_|E::Archive)?;
    let mut archive=if mode=="segmented-init"{
        let required=reserve.checked_add(1024*1024).ok_or(E::Arguments)?;
        for path in [root,anchor]{
            if blackchpok_disk_available(path).map_err(|_|E::Archive)?<required{return Err(E::Archive);}
        }
        BlackChpokChainAdaptiveArchive::blackchpok_initialize(root,anchor,initial_floor,budget,true).map_err(|_|E::Archive)?
    }else{
        let expected=BlackChpokAdaptiveHead{revision:number(7)?,floor:BlackChpokPhaseArchiveFloor{
            height:number(8)?,record_digest:hash(9)?},digest:hash(10)?};
        if mode=="segmented-recover"{
            let target=BlackChpokPhaseArchiveFloor{height:number(11)?,record_digest:hash(12)?};
            BlackChpokChainAdaptiveArchive::blackchpok_canonical_recover(root,anchor,blackchpok_role_genesis(&config,config_hash)?,budget,reserve,expected,target,&gate)
                .map_err(|_|E::Archive)?
        }else{
            BlackChpokChainAdaptiveArchive::blackchpok_open(root,anchor,initial_floor,budget,expected,&gate).map_err(|_|E::Archive)?
        }
    };
    if let Some((request,prior,target))=history{
        let source=archive.blackchpok_verified_source(genesis,&gate).map_err(|_|E::Archive)?;
        if source.blackchpok_floor_at(target.height).map_err(|_|E::Archive)?!=target{return Err(E::Archive);}
        let export=||->Result<Vec<u8>,E>{
            let bundles=source.blackchpok_export_range(prior,target.height).map_err(|_|E::Archive)?;
            let mut bytes=Vec::new();
            for bundle in bundles{
                blackchpok_write_frame_bounded(&mut bytes,&bundle,BLACKCHPOK_PUBLIC_MAX_BYTES).map_err(|_|E::Output)?;
            }
            let mut output=Vec::new();
            request.blackchpok_write_response(&mut output,&bytes).map_err(|_|E::Output)?;
            Ok(output)
        };
        if mode!="segmented-session"{return export();}
        // Keep the exact pinned source and both independent storage leases
        // through multiple supervised TLS requests. No mutable command or
        // network-selected range; EOF/STOP or the existing command limit
        // releases the source. A trusted supervisor owns the deadline.
        if source.blackchpok_floor_at(prior.height).map_err(|_|E::Archive)?!=prior{return Err(E::Archive);}
        let mut input=io::stdin().lock();let mut output=io::stdout().lock();
        let identity=source.blackchpok_identity().map_err(|_|E::Archive)?;
        blackchpok_write_session_frame(&mut output,blackchpok_head_line(identity).as_bytes(),true).map_err(|_|E::Output)?;
        for _ in 0..BLACKCHPOK_ROLE_COMMAND_LIMIT{
            let Some(frame)=blackchpok_read_session_frame(&mut input,true).map_err(|_|E::Input)?else{return Ok(Vec::new());};
            let header=1+BLACKCHPOK_ROLE_RECEIPT_BYTES;
            if frame.len()<header{return Err(E::Input);}
            let current=source.blackchpok_identity().map_err(|_|E::Archive)?;
            if frame[1..header]!=blackchpok_role_receipt(current){return Err(E::Archive);}
            let payload=&frame[header..];
            let response=match frame[0]{
                BLACKCHPOK_ROLE_HEAD if payload.is_empty()=>blackchpok_head_line(current).into_bytes(),
                BLACKCHPOK_ROLE_HISTORY=>{
                    request.blackchpok_read_local_query(&mut &payload[..]).map_err(|_|E::Input)?;
                    export()?
                }
                BLACKCHPOK_ROLE_STOP if payload.is_empty()=>{
                    blackchpok_write_session_frame(&mut output,BLACKCHPOK_ROLE_STOPPED,true).map_err(|_|E::Output)?;
                    return Ok(Vec::new());
                }
                _=>return Err(E::Arguments),
            };
            blackchpok_write_session_frame(&mut output,&response,true).map_err(|_|E::Output)?;
        }
        return Ok(Vec::new());
    }
    if mode=="segmented-export-range"{
        let prior=BlackChpokPhaseArchiveFloor{height:number(11)?,record_digest:hash(12)?};
        let bundles=archive.blackchpok_canonical_export(genesis,prior,number(13)?,&gate).map_err(|_|E::Archive)?;
        let mut response=Vec::new();
        for bundle in bundles{blackchpok_write_frame_bounded(&mut response,&bundle,BLACKCHPOK_PUBLIC_MAX_BYTES).map_err(|_|E::Output)?;}
        return Ok(response);
    }
    if mode=="segmented-ingest-stdin"{
        let target=BlackChpokPhaseArchiveFloor{height:number(11)?,record_digest:hash(12)?};
        let count=target.height.checked_sub(archive.blackchpok_head().map_err(|_|E::Archive)?.floor.height).ok_or(E::Arguments)?;
        if !(1..=4).contains(&count){return Err(E::Arguments);}
        let mut input=io::stdin().lock();let mut bundles=Vec::new();
        for _ in 0..count{
            let bytes=blackchpok_read_frame_bounded(&mut input,BLACKCHPOK_PUBLIC_MAX_BYTES)
                .map_err(|_|E::Input)?.ok_or(E::Input)?;
            BlackChpokPublicBundle::blackchpok_decode(&bytes)?;
            bundles.push(bytes);
        }
        let mut extra=[0;1];
        loop{match input.read(&mut extra){Ok(0)=>break,Err(e) if e.kind()==io::ErrorKind::Interrupted=>continue,_=>return Err(E::Input)}}
        archive.blackchpok_canonical_publish(genesis,target,&bundles,&gate,reserve).map_err(|_|E::Archive)?;
    }
    let identity=archive.blackchpok_canonical_identity(blackchpok_role_genesis(&config,config_hash)?,&gate).map_err(|_|E::Archive)?;
    let head=archive.blackchpok_head().map_err(|_|E::Archive)?;
    let used=archive.blackchpok_used_bytes().map_err(|_|E::Archive)?;
    Ok(format!("BLACKCHPOK_ADAPTIVE_HEAD_V1 {} {} {} {} {}\n{}",head.revision,head.floor.height,
        blackchpok_hex_string(&head.floor.record_digest),blackchpok_hex_string(&head.digest),used,
        blackchpok_head_line(identity)).into_bytes())
}

/// Chain-only explicit maintenance command. All paths are trusted local
/// provisioning inputs; no wallet, network or client-selected IPC paths.
fn blackchpok_adaptive_command(args:&[OsString],mode:&str)->Result<Vec<u8>,BlackChpokProcessError>{
    use BlackChpokProcessError as E;
    use blackchpok_crypto::{blackchpok_storage_lease::blackchpok_adaptive_archive::{
        BlackChpokChainAdaptiveArchive,BlackChpokAdaptiveHead,BlackChpokAdaptiveError,
        BLACKCHPOK_SEGMENT_WORK_BYTES,BLACKCHPOK_SEGMENT_MAX_BYTES},
        blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit},
        blackchpok_native_media::blackchpok_disk_available};
    if args.len()!=if mode=="adaptive-init"{11}else{17}{return Err(E::Arguments);}
    let number=|i:usize|blackchpok_number(blackchpok_text(&args[i])?);
    let hash=|i:usize|blackchpok_hex::<48>(blackchpok_text(&args[i])?);
    let floor=BlackChpokPhaseArchiveFloor{height:number(5)?,record_digest:hash(6)?};
    let budget=number(9)?;let reserve=number(10)?;
    if budget==0||reserve==0{return Err(E::Arguments);}
    let request=if mode=="adaptive-init"{None}else{
        Some((BlackChpokAdaptiveHead{revision:number(11)?,floor:BlackChpokPhaseArchiveFloor{
            height:number(12)?,record_digest:hash(13)?},digest:hash(14)?},
            BlackChpokPhaseArchiveFloor{height:number(15)?,record_digest:hash(16)?}))
    };
    let mut roots=Vec::new();
    for index in [3,4,7,8]{
        let path=Path::new(&args[index]);
        if !path.is_absolute(){return Err(E::Arguments);}
        roots.push(path.canonicalize().map_err(|_|E::Input)?);
    }
    for i in 0..roots.len(){for j in i+1..roots.len(){
        if roots[i].starts_with(&roots[j])||roots[j].starts_with(&roots[i]){return Err(E::Arguments);}
    }}
    // A quota is a local budget and a fresh OS space observation, not an
    // OS reservation. Keep primary consensus/recovery space available.
    let protected=reserve.checked_add(1024*1024).ok_or(E::Arguments)?;
    // Check the primary roots as well as both auxiliary roots. Use a
    // conservative extra allowance for a bounded canonical replay batch.
    let required=if mode=="adaptive-replay"{
        protected.checked_add((BLACKCHPOK_SEGMENT_MAX_BYTES*2) as u64).ok_or(E::Arguments)?
    }else{protected};
    for root in &roots{
        if blackchpok_disk_available(root).map_err(|_|E::Archive)?<required{return Err(E::Archive);}
    }
    let config=blackchpok_read_file(Path::new(&args[1]),BLACKCHPOK_BOOTSTRAP_MAX)?;
    let genesis=blackchpok_role_genesis(&config,hash(2)?)?;
    let mut observer=BlackChpokPublicObserver::blackchpok_claim(Path::new(&args[3]),Path::new(&args[4]),genesis,floor)?;
    let initial=observer.blackchpok_floor_at(0)?;
    // This is one offline maintenance operation under the existing Chain
    // role lease. No parallel consensus is running in this process.
    let gate=BlackChpokResourceGate::blackchpok_new(
        BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES+32*1024*1024,slots:2},
        BlackChpokResourceLimit{bytes:32*1024*1024,slots:1}).map_err(|_|E::Archive)?;
    gate.blackchpok_configure_optional(true).map_err(|_|E::Archive)?;
    if mode=="adaptive-replay"{
        let (expected,target)=request.ok_or(E::Arguments)?;
        let adaptive=BlackChpokChainAdaptiveArchive::blackchpok_open(Path::new(&args[7]),Path::new(&args[8]),
            initial,budget,expected,&gate).map_err(|_|E::Archive)?;
        adaptive.blackchpok_restore_next(&mut observer,target,&gate).map_err(|_|E::Archive)?;
        return Ok(blackchpok_head_line(observer.blackchpok_identity()?).into_bytes());
    }
    let adaptive=match request{
        None=>BlackChpokChainAdaptiveArchive::blackchpok_initialize(Path::new(&args[7]),Path::new(&args[8]),initial,budget,true),
        Some((expected,target)) if mode=="adaptive-recover"=>
            BlackChpokChainAdaptiveArchive::blackchpok_recover(Path::new(&args[7]),Path::new(&args[8]),
                initial,budget,expected,&observer,target,&gate),
        Some((expected,target))=>{
            match BlackChpokChainAdaptiveArchive::blackchpok_open(Path::new(&args[7]),Path::new(&args[8]),
                initial,budget,expected,&gate){
                Ok(mut adaptive)=>{
                    adaptive.blackchpok_sync(&observer,target,&gate,reserve).map_err(|_|E::Archive)?;
                    Ok(adaptive)
                }
                // Only an exact single orphan matching the requested
                // certified range and independently retained predecessor
                // can recover. Stale anchors and torn records still fail.
                Err(BlackChpokAdaptiveError::Conflict)=>
                    BlackChpokChainAdaptiveArchive::blackchpok_recover(Path::new(&args[7]),Path::new(&args[8]),
                        initial,budget,expected,&observer,target,&gate),
                Err(error)=>Err(error),
            }
        }
    }.map_err(|_|E::Archive)?;
    let head=adaptive.blackchpok_head().map_err(|_|E::Archive)?;
    let used=adaptive.blackchpok_used_bytes().map_err(|_|E::Archive)?;
    Ok(format!("BLACKCHPOK_ADAPTIVE_HEAD_V1 {} {} {} {} {}\n",head.revision,head.floor.height,
        blackchpok_hex_string(&head.floor.record_digest),blackchpok_hex_string(&head.digest),used).into_bytes())
}

/// BLACKCHPOK_AI: MODULE=BLACKCHPOK-EXPLORER-SNAPSHOT; STATE=IMPLEMENTED_UNVERIFIED
/// Fixed schema and canonical public values only, not arbitrary JSON strings.
/// All monetary values are integer-unit strings to preserve u128 precision.
/// This is a local observation at an exact receipt, never live freshness.
fn blackchpok_explorer_snapshot(observer:&BlackChpokPublicObserver,config:&[u8;48])
    ->Result<Vec<u8>,BlackChpokProcessError>{
    blackchpok_crypto::blackchpok_history_exchange::blackchpok_explorer_snapshot(observer,config)
        .map_err(|_|BlackChpokProcessError::Archive)
}

fn blackchpok_balance_response(observer: &BlackChpokPublicObserver, asset: BlackChpokAssetId,
    account: BlackChpokAccountId) -> Result<Vec<u8>, BlackChpokProcessError> {
    let mut response = blackchpok_head_line(observer.blackchpok_identity()?);
    match observer.blackchpok_balance(asset, account)? {
        Some(view) => response.push_str(&format!("BLACKCHPOK_REVIEW_BALANCE_V1 {} {} {} {} {} {} {}\n",
            view.amount, view.metadata.symbol, view.metadata.decimals,
            view.metadata.maximum_issuance, view.metadata.lifetime_issued, view.metadata.burned,
            u8::from(view.metadata.mintable))),
        None => response.push_str("BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n"),
    }
    Ok(response.into_bytes())
}

/// Explicit local review lifecycle. The host lease is held by the native
/// entrypoint for the entire session, and the observer holds its own storage
/// leases. No network, signer, path supplied by a request, or implicit retry.
/// The trusted supervisor owns the wall-clock deadline and pipe closure.
// Explicit supervised recovery. All pins come from the trusted host.
fn blackchpok_history_recovery(args:&[OsString],resume:bool)->Result<Vec<u8>,BlackChpokProcessError>{
    use BlackChpokProcessError as E;
    use blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::{
        BlackChpokHistoryReceipt,BlackChpokHistoryRetention};
    if args.len()!=13||args[12]!="reconcile-history-intent"{return Err(E::Arguments);}
    let config=Path::new(&args[1]);
    let archive=Path::new(&args[3]);
    let anchor=Path::new(&args[4]);
    let retention=Path::new(&args[5]);
    if ![config,archive,anchor,retention].iter().all(|path|path.is_absolute()){return Err(E::Arguments);}
    blackchpok_explorer_cache::blackchpok_check_paths(retention,archive,anchor,config).map_err(|_|E::Arguments)?;
    let hash=blackchpok_hex(blackchpok_text(&args[2])?)?;
    let profile=blackchpok_hex(blackchpok_text(&args[6])?)?;
    let prior=BlackChpokHistoryReceipt{revision:blackchpok_number(blackchpok_text(&args[7])?)?,
        floor:BlackChpokPhaseArchiveFloor{height:blackchpok_number(blackchpok_text(&args[8])?)?,
            record_digest:blackchpok_hex(blackchpok_text(&args[9])?)?}};
    let target=BlackChpokPhaseArchiveFloor{height:blackchpok_number(blackchpok_text(&args[10])?)?,
        record_digest:blackchpok_hex(blackchpok_text(&args[11])?)?};
    let bundles=if resume{
        let request=BlackChpokHistoryRequest::blackchpok_new(hash,prior.floor,target).map_err(|_|E::Arguments)?;
        Some(request.blackchpok_read_local_response(&mut io::stdin().lock()).map_err(|_|E::Input)?)
    }else{None};
    let genesis=blackchpok_role_genesis(&blackchpok_read_file(config,BLACKCHPOK_BOOTSTRAP_MAX)?,hash)?;
    let (retention,observer)=BlackChpokHistoryRetention::blackchpok_recover_verified(retention,archive,anchor,
        hash,profile,genesis,prior,target,bundles.as_deref(),true).map_err(|_|E::Archive)?;
    let receipt=retention.blackchpok_receipt(hash).map_err(|_|E::Archive)?;
    let identity=observer.blackchpok_identity()?;
    Ok(blackchpok_history_receipt_line(receipt,identity))
}

// Pinned IDE inspection is a strict subset of the legacy review wire.
// Never let an inspection supervisor submit certified ingest or export.
fn blackchpok_inspection_opcode(role:BlackChpokArchiveRole,opcode:u8)->bool{
    matches!(opcode,BLACKCHPOK_ROLE_HEAD|BLACKCHPOK_ROLE_STOP)
        ||role==BlackChpokArchiveRole::LightNode&&opcode==BLACKCHPOK_ROLE_BALANCE
}
fn blackchpok_session(args: &[OsString], role: BlackChpokArchiveRole,
    input: &mut impl Read, output: &mut impl Write) -> Result<(), BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    use blackchpok_crypto::blackchpok_storage_lease::{
        blackchpok_phase_block_store::BlackChpokPhaseBlockStore,
        blackchpok_recovery_anchor_store::{BlackChpokHistoryReceipt,BlackChpokHistoryRetention}};
    let inspect=args[0]=="inspect-session";
    let resume=args[0]=="history-resume-session";
    let recovery=resume||args[0]=="history-recovery-session";
    let durable=recovery||args[0]=="history-retained-session";
    let history=durable||args[0]=="history-session";
    let valid=if recovery{matches!(args.len(),13|14)&&args[12]=="reconcile-history-intent"}
        else if durable{matches!(args.len(),10|11)}else{args.len()==7||history&&args.len()==8};
    if role==BlackChpokArchiveRole::Review||!valid||history&&role!=BlackChpokArchiveRole::LightNode{
        return Err(E::Arguments);
    }
    let config = Path::new(&args[1]);
    let archive = Path::new(&args[3]);
    let anchor = Path::new(&args[4]);
    if [config, archive, anchor].iter().any(|path| !path.is_absolute()) { return Err(E::Arguments); }
    // Optional cache root comes only from explicit local provisioning,
    // never from the TLS envelope or a session command. Validate before
    // opening any mutable authority. Existing seven-argument mode is read-only for Explorer.
    let cache=args.get(if recovery{13}else if durable{10}else{7}).map(Path::new);
    if let Some(root)=cache{
        blackchpok_explorer_cache::blackchpok_check_paths(root,archive,anchor,config).map_err(|_|E::Arguments)?;
    }
    let mut cached=None;
    let hash = blackchpok_hex(blackchpok_text(&args[2])?)?;
    let floor = BlackChpokPhaseArchiveFloor {
        height: blackchpok_number(blackchpok_text(&args[5])?)?,
        record_digest: blackchpok_hex(blackchpok_text(&args[6])?)?,
    };
    let bytes = blackchpok_read_file(config, BLACKCHPOK_BOOTSTRAP_MAX)?;
    let genesis = blackchpok_role_genesis(&bytes, hash)?;
    let mut pending_resume=None;
    let (mut retention,mut observer)=if durable{
        let root=Path::new(&args[7]);
        blackchpok_explorer_cache::blackchpok_check_paths(root,archive,anchor,config).map_err(|_|E::Arguments)?;
        if let Some(cache)=cache{
            blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,root).map_err(|_|E::Arguments)?;
        }
        let profile=blackchpok_hex(blackchpok_text(&args[8])?)?;
        let revision=blackchpok_number(blackchpok_text(&args[9])?)?;
        let prior=BlackChpokHistoryReceipt{revision,floor};
        if recovery{
            let target=BlackChpokPhaseArchiveFloor{
                height:blackchpok_number(blackchpok_text(&args[10])?)?,
                record_digest:blackchpok_hex(blackchpok_text(&args[11])?)?};
            if floor.height.checked_add(1)!=Some(target.height){return Err(E::Arguments);}
            // Recover and retain the very same observer/retention leases
            // throughout the subsequent native command session.
            let (retention,observer)=if resume{
                let pair=BlackChpokHistoryRetention::blackchpok_claim_pending_prior(
                    root,archive,anchor,hash,profile,genesis,prior,target).map_err(|_|E::Archive)?;
                pending_resume=Some((prior,target));
                pair
            }else{
                BlackChpokHistoryRetention::blackchpok_recover_verified(
                    root,archive,anchor,hash,profile,genesis,prior,target,None,true).map_err(|_|E::Archive)?
            };
            (Some(retention),observer)
        }else{
            let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::Genesis)?;
            let retention=BlackChpokHistoryRetention::blackchpok_claim(root,archive,anchor,hash,profile,
                BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial),prior).map_err(|_|E::Archive)?;
            (Some(retention),BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,genesis,floor)?)
        }
    }else if inspect{
        (None,BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,genesis,floor)?)
    }else{(None,BlackChpokPublicObserver::blackchpok_claim(archive,anchor,genesis,floor)?)};
    let identity=observer.blackchpok_identity()?;
    let head=if let Some((prior,target))=pending_resume{
        blackchpok_pending_history_line(prior,identity,target)
    }else if let Some(retention)=&retention{
        blackchpok_history_receipt_line(retention.blackchpok_receipt(hash).map_err(|_|E::Archive)?,identity)
    }else{blackchpok_head_line(identity).into_bytes()};
    blackchpok_write_session_frame(output,&head,history).map_err(|_| E::Output)?;
    for _ in 0..BLACKCHPOK_ROLE_COMMAND_LIMIT {
        let Some(frame) = blackchpok_read_session_frame(input,history).map_err(|_| E::Input)? else { return Ok(()); };
        let header = 1 + BLACKCHPOK_ROLE_RECEIPT_BYTES;
        if frame.len() < header { return Err(E::Input); }
        if inspect&&!blackchpok_inspection_opcode(role,frame[0]){return Err(E::Arguments);}
        let identity = observer.blackchpok_identity()?;
        if frame[1..header] != blackchpok_role_receipt(identity) { return Err(E::Archive); }
        let mut payload = &frame[header..];
        // The independently retained revision must accompany every
        // durable command. A stale supervisor may not advance or query.
        let receipt=if let Some(retention)=&retention{
            let receipt=if let Some((prior,_))=pending_resume{
                // Pending admission is not a completed receipt and grants
                // no Explorer, balance or ordinary head query.
                if !matches!(frame[0],BLACKCHPOK_ROLE_HISTORY|BLACKCHPOK_ROLE_STOP){return Err(E::Archive);}
                prior
            }else{retention.blackchpok_receipt(hash).map_err(|_|E::Archive)?};
            if payload.len()<8||payload[..8]!=receipt.revision.to_be_bytes()
                ||receipt.floor!=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity){return Err(E::Archive);}
            payload=&payload[8..];
            Some(receipt)
        }else{None};
        let response = match frame[0] {
            BLACKCHPOK_ROLE_HEAD if payload.is_empty() => match receipt{
                Some(receipt)=>blackchpok_history_receipt_line(receipt,identity),
                None=>blackchpok_head_line(identity).into_bytes(),
            },
            BLACKCHPOK_ROLE_EXPORT if role == BlackChpokArchiveRole::Chain && payload.is_empty() =>
                observer.blackchpok_export_latest()?,
            BLACKCHPOK_ROLE_HISTORY if history&&payload.len()>56=>{
                let prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity);
                // The independently selected target is a separate local
                // supervisor input, never derived from the TLS response.
                let (target,bundles)=BlackChpokHistoryRequest::blackchpok_decode_apply(hash,prior,payload)
                    .map_err(|error|if error.kind()==io::ErrorKind::InvalidInput{E::Arguments}else{E::Input})?;
                if let Some(retention)=retention.as_mut(){
                    let (receipt,identity)=blackchpok_crypto::blackchpok_history_exchange::blackchpok_apply_retained(
                        &mut observer,retention,hash,target,&bundles,pending_resume.map(|(_,target)|target))
                        .map_err(|error|if error.kind()==io::ErrorKind::InvalidInput{E::Arguments}else{E::Archive})?;
                    pending_resume=None;
                    blackchpok_history_receipt_line(receipt,identity)
                }else{blackchpok_head_line(observer.blackchpok_catch_up(target,&bundles)?).into_bytes()}
            }
            BLACKCHPOK_ROLE_EXPLORER if history&&payload.is_empty()=>{
                let bytes=blackchpok_explorer_snapshot(&observer,&hash)?;
                if let Some(root)=cache{
                    let expected:[u8;48]=aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384,&bytes)
                        .as_ref().try_into().map_err(|_|E::Archive)?;
                    if cached==Some(identity){
                        // A repeated unchanged view verifies existing bytes
                        // without publishing or issuing another sync write.
                        if blackchpok_explorer_cache::blackchpok_read(root,hash,identity.head.height,expected)
                            .map_err(|_|E::Archive)?!=bytes{return Err(E::Archive);}
                    }else{
                        blackchpok_explorer_cache::blackchpok_publish(root,archive,anchor,config,&hash,
                            identity.head.height,&bytes).map_err(|_|E::Archive)?;
                        cached=Some(identity);
                    }
                }
                bytes
            }
            BLACKCHPOK_ROLE_INGEST if !history => {
                // Commit only independently verified finality. The next
                // request must acknowledge the exact newly retained receipt.
                BlackChpokPublicBundle::blackchpok_decode(payload)?;
                blackchpok_head_line(observer.blackchpok_ingest(payload)?).into_bytes()
            }
            BLACKCHPOK_ROLE_BALANCE if role == BlackChpokArchiveRole::LightNode && payload.len() <= 160 => {
                let text = std::str::from_utf8(payload).map_err(|_| E::Arguments)?;
                let (asset, account) = text.split_once(' ').ok_or(E::Arguments)?;
                let account = blackchpok_hex(account)?;
                if account == [0; 32] { return Err(E::Arguments); }
                blackchpok_balance_response(&observer, blackchpok_asset(asset)?, account)?
            }
            BLACKCHPOK_ROLE_STOP if payload.is_empty() => {
                blackchpok_write_session_frame(output, BLACKCHPOK_ROLE_STOPPED,history).map_err(|_| E::Output)?;
                return Ok(());
            }
            _ => return Err(E::Arguments),
        };
        blackchpok_write_session_frame(output, &response,history).map_err(|_| E::Output)?;
    }
    // Finite session; no implicit restart or retry.
    Ok(())
}

/// Explicit segmented Chain service. The existing canonical verifier,
/// independent anchor and native role lease remain the authority.
/// No validator, signer, network listener or implicit initialization.
pub(crate) fn blackchpok_native_segmented_service(args:&[OsString],
    control:blackchpok_crypto::blackchpok_service_control::BlackChpokServiceControl<'_>,check_only:bool)->io::Result<()>{
    use blackchpok_crypto::{blackchpok_storage_lease::{
        blackchpok_adaptive_archive::{BlackChpokChainAdaptiveArchive,BlackChpokAdaptiveHead,BLACKCHPOK_SEGMENT_WORK_BYTES},
        blackchpok_phase_block_store::BlackChpokPhaseBlockStore},
        blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit},
        blackchpok_host_storage::BlackChpokHostStorageLease,
        blackchpok_service_control::blackchpok_serve_retained_idle};
    use io::ErrorKind as I;
    if !matches!(args.len(),12|15)||args[0]!="segmented-offline"||args[11]!="confirm-segmented-offline"
        ||(args.len()==15&&args[12]!="recover-target")||(check_only&&args.len()!=12){return Err(I::InvalidInput.into());}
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
    blackchpok_serve_retained_idle(control,std::time::Duration::from_secs(30),||
        source.blackchpok_verify_retained_tail().map_err(|_|I::InvalidData.into()))
}

/// Explicit retained-only native service admission. No network endpoint
/// until the existing transport approval gate is satisfied. This is the
/// same direct retained-role engine and managed loop, not a second
/// synchronization implementation or a fake online readiness report.
pub(crate) fn blackchpok_native_retained_service(args:&[OsString],
    control:blackchpok_crypto::blackchpok_service_control::BlackChpokServiceControl<'_>,check_only:bool)->io::Result<()>{
    use blackchpok_crypto::{blackchpok_history_exchange::{BlackChpokRetainedRole,BlackChpokHistorySync},
        blackchpok_storage_lease::{blackchpok_phase_block_store::BlackChpokPhaseBlockStore,
            blackchpok_recovery_anchor_store::{BlackChpokHistoryReceipt,BlackChpokHistoryRetention}}};
    use io::ErrorKind as I;
    if !matches!(args.len(),14|17)||args[0]!="retained-offline"||args[13]!="confirm-retained-offline"
        ||(args.len()==17&&args[14]!="recover-target")||(check_only&&args.len()!=14){
        return Err(I::InvalidInput.into());
    }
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
        BlackChpokRetainedRole::blackchpok_recover_direct(config,archive,anchor,native,Some(cache),
            hash,native_profile,host,host_profile,genesis,receipt,target,true)?
    }else{
        let retention=BlackChpokHistoryRetention::blackchpok_claim(host,archive,anchor,hash,host_profile,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial),receipt).map_err(|_|I::PermissionDenied)?;
        let role=BlackChpokRetainedRole::blackchpok_open_direct(config,archive,anchor,native,Some(cache),
            hash,native_profile,genesis,&retention,true)?;
        (role,BlackChpokHistorySync::blackchpok_new(hash,floor)?,retention)
    };
    if check_only{return role.blackchpok_verify_direct_readiness(&retention);}
    role.blackchpok_serve_managed(&mut sync,&mut retention,control,std::time::Duration::from_secs(1),1,
        |_,_|Ok(None),|_,_|Err(I::Unsupported.into()),|_,_,_|Ok(()))
}

pub(crate) fn blackchpok_main(args: &[OsString], role: BlackChpokArchiveRole) -> std::process::ExitCode {
    let result = if args.first().is_some_and(|arg| arg == "session"||arg=="inspect-session"||arg=="history-session"||arg=="history-retained-session"||arg=="history-recovery-session"||arg=="history-resume-session") {
        blackchpok_session(args, role, &mut io::stdin().lock(), &mut io::stdout().lock())
    } else { blackchpok_run(args, role).and_then(|response| {
        // A failed response is not an undo of a completed archive operation.
        // Caller must reconcile the independently retained floor, not retry.
        let mut stdout = io::stdout().lock();
        stdout.write_all(&response).and_then(|_| stdout.flush())
            .map_err(|_| BlackChpokProcessError::Output)
    }) };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let code = match error {
                BlackChpokProcessError::Arguments => 2,
                BlackChpokProcessError::Input | BlackChpokProcessError::Genesis => 3,
                BlackChpokProcessError::Archive => 4,
                BlackChpokProcessError::Output => 5,
            };
            let _ = writeln!(io::stderr().lock(), "BLACKCHPOK_REVIEW_ERROR_V1 {code}");
            std::process::ExitCode::from(code)
        }
    }
}

#[cfg(test)]
#[test]
fn blackchpok_inspection_wire_denies_mutating_and_foreign_opcodes(){
    for role in [BlackChpokArchiveRole::Chain,BlackChpokArchiveRole::LightNode]{
        assert!(blackchpok_inspection_opcode(role,BLACKCHPOK_ROLE_HEAD));
        assert!(blackchpok_inspection_opcode(role,BLACKCHPOK_ROLE_STOP));
        assert_eq!(blackchpok_inspection_opcode(role,BLACKCHPOK_ROLE_BALANCE),role==BlackChpokArchiveRole::LightNode);
        for opcode in [BLACKCHPOK_ROLE_INGEST,BLACKCHPOK_ROLE_EXPORT,BLACKCHPOK_ROLE_HISTORY,BLACKCHPOK_ROLE_EXPLORER,255]{
            assert!(!blackchpok_inspection_opcode(role,opcode));
        }
    }
}

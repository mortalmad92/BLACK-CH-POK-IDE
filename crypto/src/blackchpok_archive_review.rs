//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ARCHIVE-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: independent native offline proof verifier and exact archive query.
//! INVARIANT: independently pinned public genesis and retained floor, no signer.
//! BOUNDARY: review executable only; trusted local paths and external freshness,
//! no network listener, production genesis, release, or automatic startup.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::{ffi::OsString, fs::File, io::{self, Read, Write}, path::Path};
use aws_lc_rs::digest::{digest, SHA384};
use blackchpok_chain_core::{BlackChpokAccountId, BlackChpokAssetId, BlackChpokLedgerLimits};
use blackchpok_crypto::{
    BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
    blackchpok_consensus_quorum::{BlackChpokValidator, BlackChpokValidatorSet, BLACKCHPOK_MAX_VALIDATORS},
    blackchpok_public_archive::{BlackChpokPublicBundle, BlackChpokPublicObserver,
        BlackChpokPublicError, BLACKCHPOK_PUBLIC_MAX_BYTES, BLACKCHPOK_PUBLIC_HEADER_BYTES,
        blackchpok_public_frame_len},
    blackchpok_review_block::BlackChpokReviewBlocks,
    blackchpok_storage_lease::blackchpok_phase_block_store::{
        BlackChpokPhaseArchiveFloor, BlackChpokPhaseBlockIdentity,
    },
};

const BLACKCHPOK_BOOTSTRAP_DOMAIN: &[u8] = b"BLACKCHPOK:ARCHIVE-REVIEW:GENESIS:v1\0";
const BLACKCHPOK_BOOTSTRAP_PINS: usize = 64;
const BLACKCHPOK_BOOTSTRAP_ENTRY: usize = 32 + BLACKCHPOK_ML_DSA_PUBLIC_BYTES;
const BLACKCHPOK_BOOTSTRAP_MAX: usize = BLACKCHPOK_BOOTSTRAP_DOMAIN.len() + 32 + 8 + 48 + 1 + 12 + 4
    + (BLACKCHPOK_MAX_VALIDATORS + BLACKCHPOK_BOOTSTRAP_PINS) * BLACKCHPOK_BOOTSTRAP_ENTRY;

#[derive(Debug)]
enum BlackChpokProcessError {
    Arguments,
    Input,
    Genesis,
    Archive,
    Output,
}

impl From<BlackChpokPublicError> for BlackChpokProcessError {
    fn from(_: BlackChpokPublicError) -> Self { Self::Archive }
}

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

fn blackchpok_take<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], BlackChpokProcessError> {
    let (head, tail) = rest.split_at_checked(N).ok_or(BlackChpokProcessError::Genesis)?;
    *rest = tail;
    head.try_into().map_err(|_| BlackChpokProcessError::Genesis)
}

fn blackchpok_genesis(bytes: &[u8], expected: [u8; 48])
    -> Result<BlackChpokReviewBlocks, BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    if bytes.len() > BLACKCHPOK_BOOTSTRAP_MAX || digest(&SHA384, bytes).as_ref() != expected.as_slice() {
        return Err(E::Genesis);
    }
    let mut rest = bytes.strip_prefix(BLACKCHPOK_BOOTSTRAP_DOMAIN).ok_or(E::Genesis)?;
    let network = blackchpok_take::<32>(&mut rest)?;
    let epoch = u64::from_be_bytes(blackchpok_take(&mut rest)?);
    let parent = blackchpok_take::<48>(&mut rest)?;
    let [decimals] = blackchpok_take::<1>(&mut rest)?;
    let limits = BlackChpokLedgerLimits {
        assets: u32::from_be_bytes(blackchpok_take(&mut rest)?),
        balances: u32::from_be_bytes(blackchpok_take(&mut rest)?),
        actors: u32::from_be_bytes(blackchpok_take(&mut rest)?),
    };
    let members_count = u16::from_be_bytes(blackchpok_take(&mut rest)?) as usize;
    let pins_count = u16::from_be_bytes(blackchpok_take(&mut rest)?) as usize;
    if members_count == 0 || members_count > BLACKCHPOK_MAX_VALIDATORS
        || pins_count == 0 || pins_count > BLACKCHPOK_BOOTSTRAP_PINS
        || rest.len() != (members_count + pins_count) * BLACKCHPOK_BOOTSTRAP_ENTRY {
        return Err(E::Genesis);
    }
    let mut members = Vec::with_capacity(members_count);
    let mut previous = None;
    for _ in 0..members_count {
        let id = blackchpok_take::<32>(&mut rest)?;
        if previous.is_some_and(|old| old >= id) { return Err(E::Genesis); }
        previous = Some(id);
        members.push(BlackChpokValidator { id, public: blackchpok_take(&mut rest)? });
    }
    let mut pins = Vec::with_capacity(pins_count);
    previous = None;
    for _ in 0..pins_count {
        let id = blackchpok_take::<32>(&mut rest)?;
        if previous.is_some_and(|old| old >= id) { return Err(E::Genesis); }
        previous = Some(id);
        pins.push((id, blackchpok_take::<BLACKCHPOK_ML_DSA_PUBLIC_BYTES>(&mut rest)?));
    }
    if !rest.is_empty() { return Err(E::Genesis); }
    let set = BlackChpokValidatorSet::blackchpok_new(network, epoch, &members).map_err(|_| E::Genesis)?;
    BlackChpokReviewBlocks::blackchpok_new(network, decimals, limits, &pins, set, parent)
        .map_err(|_| E::Genesis)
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

fn blackchpok_hex_string(bytes: &[u8]) -> String {
    const BLACKCHPOK_HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(BLACKCHPOK_HEX[(byte >> 4) as usize] as char);
        out.push(BLACKCHPOK_HEX[(byte & 15) as usize] as char);
    }
    out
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

fn blackchpok_head_line(identity: BlackChpokPhaseBlockIdentity) -> String {
    format!("BLACKCHPOK_REVIEW_HEAD_V1 {} {} {} {}\n", identity.head.height,
        blackchpok_hex_string(&identity.head.block), blackchpok_hex_string(&identity.head.state),
        blackchpok_hex_string(&identity.record_digest))
}

enum BlackChpokProcessAction {
    Initialize,
    Ingest(BlackChpokPhaseArchiveFloor, Vec<u8>),
    Balance(BlackChpokPhaseArchiveFloor, BlackChpokAssetId, BlackChpokAccountId),
}

fn blackchpok_run(args: &[OsString]) -> Result<String, BlackChpokProcessError> {
    use BlackChpokProcessError as E;
    // initialize CONFIG CONFIG_SHA384 ARCHIVE ANCHOR
    // ingest CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384 BUNDLE
    // ingest-stdin CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384
    // balance CONFIG CONFIG_SHA384 ARCHIVE ANCHOR HEIGHT RECORD_SHA384 ASSET ACCOUNT
    let mode = args.first().ok_or(E::Arguments).and_then(blackchpok_text)?;
    let expected_len = match mode { "initialize" => 5, "ingest" => 8,
        "ingest-stdin" => 7, "balance" => 9,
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
        "balance" => {
            let account = blackchpok_hex(blackchpok_text(&args[8])?)?;
            if account == [0; 32] { return Err(E::Arguments); }
            BlackChpokProcessAction::Balance(floor()?, blackchpok_asset(blackchpok_text(&args[7])?)?, account)
        }
        _ => return Err(E::Arguments),
    };
    // Parse all supplied arguments and bounded input before opening stores.
    let bytes = blackchpok_read_file(Path::new(&args[1]), BLACKCHPOK_BOOTSTRAP_MAX)?;
    let genesis = blackchpok_genesis(&bytes, config_digest)?;
    let archive = Path::new(&args[3]);
    let anchor = Path::new(&args[4]);
    match action {
        BlackChpokProcessAction::Initialize => {
            let observer = BlackChpokPublicObserver::blackchpok_initialize(archive, anchor, genesis)?;
            Ok(blackchpok_head_line(observer.blackchpok_identity()?))
        }
        BlackChpokProcessAction::Ingest(floor, bytes) => {
            let mut observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            Ok(blackchpok_head_line(observer.blackchpok_ingest(&bytes)?))
        }
        BlackChpokProcessAction::Balance(floor, asset, account) => {
            let observer = BlackChpokPublicObserver::blackchpok_claim(archive, anchor, genesis, floor)?;
            let mut response = blackchpok_head_line(observer.blackchpok_identity()?);
            match observer.blackchpok_balance(asset, account)? {
                Some(view) => response.push_str(&format!("BLACKCHPOK_REVIEW_BALANCE_V1 {} {} {} {} {} {} {}\n",
                    view.amount, view.metadata.symbol, view.metadata.decimals,
                    view.metadata.maximum_issuance, view.metadata.lifetime_issued, view.metadata.burned,
                    u8::from(view.metadata.mintable))),
                None => response.push_str("BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n"),
            }
            Ok(response)
        }
    }
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).take(10).collect();
    let result = blackchpok_run(&args).and_then(|response| {
        // A failed response is not an undo of a completed archive operation.
        // Caller must reconcile the independently retained floor, not retry.
        let mut stdout = io::stdout().lock();
        stdout.write_all(response.as_bytes()).and_then(|_| stdout.flush())
            .map_err(|_| BlackChpokProcessError::Output)
    });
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

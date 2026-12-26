//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-EXPLORER-ATTESTATION; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: externally authorized, exact public snapshot authentication for offline consumers.
//! INVARIANT: pinned authority and exact independent floor; no implicit trust or freshness.
//! BOUNDARY: attestation is not a consensus certificate, ancestry proof or live observation.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use aws_lc_rs::digest::{digest, SHA384};
use crate::{blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_storage_lease::blackchpok_phase_block_store::{
        BlackChpokPhaseArchiveFloor, BLACKCHPOK_PHASE_STORE_MAX_HEIGHT,
    }};

const BLACKCHPOK_EXPLORER_DOMAIN: &[u8] = b"BLACKCHPOK:EXPLORER:ATTESTATION:v1\0";
pub const BLACKCHPOK_EXPLORER_SNAPSHOT_MAX: usize = 1024;
pub const BLACKCHPOK_EXPLORER_MESSAGE_BYTES: usize = BLACKCHPOK_EXPLORER_DOMAIN.len() + 48 + 8 + 48 + 48;
pub const BLACKCHPOK_EXPLORER_ATTESTATION_BYTES: usize = BLACKCHPOK_EXPLORER_MESSAGE_BYTES + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokExplorerError { Scope, Layout, Authority, Signature, Snapshot }

fn blackchpok_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes { write!(&mut text, "{byte:02x}").expect("String write"); }
    text
}

fn blackchpok_field<'a>(input: &mut &'a str, prefix: &str, end: &str) -> Result<&'a str, BlackChpokExplorerError> {
    let (value, rest) = input.strip_prefix(prefix).and_then(|s| s.split_once(end))
        .ok_or(BlackChpokExplorerError::Snapshot)?;
    *input = rest;
    Ok(value)
}

fn blackchpok_integer(value: &str) -> Result<u128, BlackChpokExplorerError> {
    if value.is_empty() || value.len() > 39 || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0')) { return Err(BlackChpokExplorerError::Snapshot); }
    value.parse().map_err(|_| BlackChpokExplorerError::Snapshot)
}

fn blackchpok_check_scope(genesis: &[u8;48], floor: BlackChpokPhaseArchiveFloor) -> Result<(), BlackChpokExplorerError> {
    if *genesis == [0;48] || floor.record_digest == [0;48] || floor.height > BLACKCHPOK_PHASE_STORE_MAX_HEIGHT {
        return Err(BlackChpokExplorerError::Scope);
    }
    Ok(())
}

#[path = "blackchpok_explorer_web.rs"]
mod blackchpok_explorer_web;
pub use blackchpok_explorer_web::{BlackChpokExplorerLocale, BLACKCHPOK_EXPLORER_WEB_MAX};

struct BlackChpokExplorerProjection<'a> {
    genesis: &'a str,
    height: u64,
    block: &'a str,
    state: &'a str,
    record: &'a str,
    decimals: u8,
    maximum: u128,
    issued: u128,
    burned: u128,
    circulating: u128,
}

// Validate the exact existing machine-readable projection, not general JSON.
// No duplicate keys, extra fields, executable text, floats or lossy integers.
fn blackchpok_snapshot<'a>(genesis: &[u8;48], floor: BlackChpokPhaseArchiveFloor, bytes: &'a [u8])
    -> Result<BlackChpokExplorerProjection<'a>, BlackChpokExplorerError> {
    use BlackChpokExplorerError as E;
    blackchpok_check_scope(genesis, floor)?;
    if bytes.len() > BLACKCHPOK_EXPLORER_SNAPSHOT_MAX { return Err(E::Snapshot); }
    let mut input = std::str::from_utf8(bytes).map_err(|_| E::Snapshot)?;
    let scope = blackchpok_field(&mut input, "{\"schema\":\"blackchpok-explorer-review-v1\",\"freshness\":\"retained-only\",\"live\":false,\"genesis_sha384\":\"", "\",")?;
    if scope != blackchpok_hex(genesis) { return Err(E::Scope); }
    let height = blackchpok_integer(blackchpok_field(&mut input, "\"height\":", ",")?)?;
    if height != floor.height as u128 { return Err(E::Scope); }
    let block = blackchpok_field(&mut input, "\"block_sha384\":\"", "\",")?;
    let state = blackchpok_field(&mut input, "\"state_sha384\":\"", "\",")?;
    for value in [block, state] {
        if value.len() != 96 || !value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(E::Snapshot);
        }
    }
    let record = blackchpok_field(&mut input, "\"record_sha384\":\"", "\",")?;
    if record != blackchpok_hex(&floor.record_digest) { return Err(E::Scope); }
    let decimals = blackchpok_integer(blackchpok_field(&mut input, "\"native\":{\"symbol\":\"CHPOK\",\"decimals\":", ",")?)?;
    let decimals = u8::try_from(decimals).map_err(|_| E::Snapshot)?;
    let maximum = blackchpok_integer(blackchpok_field(&mut input, "\"maximum_units\":\"", "\",")?)?;
    let issued = blackchpok_integer(blackchpok_field(&mut input, "\"issued_units\":\"", "\",")?)?;
    let burned = blackchpok_integer(blackchpok_field(&mut input, "\"burned_units\":\"", "\",")?)?;
    let circulating = blackchpok_integer(blackchpok_field(&mut input, "\"circulating_units\":\"", "\",")?)?;
    if input != "\"mintable\":false}}\n" || blackchpok_chain_core::blackchpok_native_cap(decimals).ok() != Some(maximum)
        || issued > maximum || issued.checked_sub(burned) != Some(circulating) {
        return Err(E::Snapshot);
    }
    Ok(BlackChpokExplorerProjection { genesis: scope, height: floor.height, block, state, record,
        decimals, maximum, issued, burned, circulating })
}

/// Canonical bytes for an independently authorized external signer.
/// This validates the projection, not the ledger. The signer must obtain
/// the bytes from its independently verified Light Node, not a peer claim.
pub fn blackchpok_explorer_message(genesis: [u8;48], floor: BlackChpokPhaseArchiveFloor, snapshot: &[u8])
    -> Result<Vec<u8>, BlackChpokExplorerError> {
    blackchpok_snapshot(&genesis, floor, snapshot)?;
    let mut message = Vec::with_capacity(BLACKCHPOK_EXPLORER_MESSAGE_BYTES);
    message.extend_from_slice(BLACKCHPOK_EXPLORER_DOMAIN);
    message.extend_from_slice(&genesis);
    message.extend_from_slice(&floor.height.to_be_bytes());
    message.extend_from_slice(&floor.record_digest);
    message.extend_from_slice(digest(&SHA384, snapshot).as_ref());
    Ok(message)
}

/// Capability returned only after verification against separately pinned
/// authority and exact retained floor. No serialization or signing API.
pub struct BlackChpokExplorerAttestation {
    genesis: [u8;48],
    floor: BlackChpokPhaseArchiveFloor,
    snapshot: [u8;48],
}

impl BlackChpokExplorerAttestation {
    pub fn blackchpok_verify(genesis: [u8;48], floor: BlackChpokPhaseArchiveFloor,
        authority: &[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES], authority_pin: [u8;48], bytes: &[u8])
        -> Result<Self, BlackChpokExplorerError> {
        use BlackChpokExplorerError as E;
        blackchpok_check_scope(&genesis, floor)?;
        if authority_pin == [0;48] || digest(&SHA384, authority).as_ref() != authority_pin.as_slice() {
            return Err(E::Authority);
        }
        if bytes.len() != BLACKCHPOK_EXPLORER_ATTESTATION_BYTES || !bytes.starts_with(BLACKCHPOK_EXPLORER_DOMAIN) {
            return Err(E::Layout);
        }
        let offset = BLACKCHPOK_EXPLORER_DOMAIN.len();
        if bytes[offset..offset+48] != genesis || bytes[offset+48..offset+56] != floor.height.to_be_bytes()
            || bytes[offset+56..offset+104] != floor.record_digest { return Err(E::Scope); }
        let snapshot: [u8;48] = bytes[offset+104..BLACKCHPOK_EXPLORER_MESSAGE_BYTES].try_into().map_err(|_| E::Layout)?;
        if snapshot == [0;48] { return Err(E::Layout); }
        let signature = bytes[BLACKCHPOK_EXPLORER_MESSAGE_BYTES..].try_into().map_err(|_| E::Layout)?;
        blackchpok_verify_mldsa65(authority, &bytes[..BLACKCHPOK_EXPLORER_MESSAGE_BYTES], signature)
            .map_err(|_| E::Signature)?;
        Ok(Self { genesis, floor, snapshot })
    }

    pub fn blackchpok_snapshot_digest(&self) -> [u8;48] { self.snapshot }

    /// Independent consumer validation, including canonical schema and scope.
    /// No cache, native role, network or database required.
    pub fn blackchpok_verify_snapshot(&self, bytes: &[u8]) -> Result<(), BlackChpokExplorerError> {
        self.blackchpok_verified_projection(bytes).map(|_| ())
    }

    fn blackchpok_verified_projection<'a>(&self, bytes: &'a [u8])
        -> Result<BlackChpokExplorerProjection<'a>, BlackChpokExplorerError> {
        let projection = blackchpok_snapshot(&self.genesis, self.floor, bytes)?;
        if digest(&SHA384, bytes).as_ref() != self.snapshot.as_slice() {
            return Err(BlackChpokExplorerError::Snapshot);
        }
        Ok(projection)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    fn blackchpok_fixture() -> ([u8;48], BlackChpokPhaseArchiveFloor, Vec<u8>) {
        let genesis = [1;48];
        let floor = BlackChpokPhaseArchiveFloor { height: 2, record_digest: [4;48] };
        let snapshot = format!(concat!(
            "{{\"schema\":\"blackchpok-explorer-review-v1\",\"freshness\":\"retained-only\",\"live\":false,",
            "\"genesis_sha384\":\"{}\",\"height\":2,\"block_sha384\":\"{}\",\"state_sha384\":\"{}\",",
            "\"record_sha384\":\"{}\",\"native\":{{\"symbol\":\"CHPOK\",\"decimals\":0,",
            "\"maximum_units\":\"777000000\",\"issued_units\":\"100\",\"burned_units\":\"1\",",
            "\"circulating_units\":\"99\",\"mintable\":false}}}}\n"),
            blackchpok_hex(&genesis), blackchpok_hex(&[2;48]), blackchpok_hex(&[3;48]), blackchpok_hex(&floor.record_digest));
        (genesis, floor, snapshot.into_bytes())
    }
    #[test]
    fn blackchpok_explorer_attestation_exact_pin_and_snapshot() {
        let (genesis, floor, snapshot) = blackchpok_fixture();
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let pin = digest(&SHA384, &public).as_ref().try_into().unwrap();
        let mut signed = blackchpok_explorer_message(genesis, floor, &snapshot).unwrap();
        let signature = blackchpok_sign(&key, &signed);
        signed.extend_from_slice(&signature);
        let verify = |bytes: &[u8]| BlackChpokExplorerAttestation::blackchpok_verify(genesis, floor, &public, pin, bytes);
        let proof = verify(&signed).unwrap();
        assert_eq!(proof.blackchpok_verify_snapshot(&snapshot), Ok(()));
        for locale in [BlackChpokExplorerLocale::English, BlackChpokExplorerLocale::Ukrainian] {
            let html = proof.blackchpok_render_web_preview(&snapshot, locale).unwrap();
            let html = std::str::from_utf8(&html).unwrap();
            assert!(html.starts_with("<!doctype html>\n<html lang="));
            assert!(html.contains("777000000 CHPOK") && html.contains("99 CHPOK"));
            assert!(html.contains("noindex,nofollow") && html.contains("default-src 'none'"));
            assert!(!html.contains("<script") && !html.contains("<form") && !html.contains("http://") && !html.contains("https://"));
        }
        assert!(BlackChpokExplorerAttestation::blackchpok_verify(genesis, floor, &public, [9;48], &signed).is_err());
        assert!(BlackChpokExplorerAttestation::blackchpok_verify([9;48], floor, &public, pin, &signed).is_err());
        assert!(BlackChpokExplorerAttestation::blackchpok_verify(genesis,
            BlackChpokPhaseArchiveFloor { height: 1, ..floor }, &public, pin, &signed).is_err());
        for len in 0..signed.len() { assert!(verify(&signed[..len]).is_err()); }
        let mut changed = signed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(verify(&changed).is_err());
        changed = signed.clone();
        changed[BLACKCHPOK_EXPLORER_MESSAGE_BYTES-1] ^= 1;
        assert!(verify(&changed).is_err());
        changed = signed;
        changed.push(0);
        assert!(verify(&changed).is_err());
        let different = String::from_utf8(snapshot).unwrap().replace("\"issued_units\":\"100\",\"burned_units\":\"1\",\"circulating_units\":\"99\"",
            "\"issued_units\":\"101\",\"burned_units\":\"1\",\"circulating_units\":\"100\"");
        assert!(blackchpok_explorer_message(genesis, floor, different.as_bytes()).is_ok());
        assert!(proof.blackchpok_verify_snapshot(different.as_bytes()).is_err());
        assert!(proof.blackchpok_render_web_preview(different.as_bytes(), BlackChpokExplorerLocale::English).is_err());
    }
    #[test]
    fn blackchpok_explorer_rejects_noncanonical_projection() {
        let (genesis, floor, snapshot) = blackchpok_fixture();
        let text = std::str::from_utf8(&snapshot).unwrap();
        for (old, new) in [("\"live\":false", "\"live\":true"), ("\"height\":2", "\"height\":02"),
            ("\"circulating_units\":\"99\"", "\"circulating_units\":\"100\""),
            ("\"maximum_units\":\"777000000\"", "\"maximum_units\":\"777000001\""),
            ("\"mintable\":false", "\"mintable\":false,\"extra\":true"),
            ("\"burned_units\":\"1\"", "\"burned_units\":\"101\"")] {
            let invalid = text.replace(old, new);
            assert_ne!(invalid, text);
            assert!(blackchpok_explorer_message(genesis, floor, invalid.as_bytes()).is_err());
        }
        assert!(blackchpok_explorer_message(genesis, floor, &[b'x';1025]).is_err());
        let mut wrong = floor;
        wrong.record_digest[0] ^= 1;
        assert!(blackchpok_explorer_message(genesis, wrong, &snapshot).is_err());
    }
}

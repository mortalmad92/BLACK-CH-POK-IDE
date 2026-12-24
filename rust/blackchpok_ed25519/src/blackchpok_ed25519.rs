//! Isolated local Ed25519 verification candidate. Not linked into the IDE.
//! Offline Publisher signing candidate uses scoped native custody; no network or production authority.
#![forbid(unsafe_code)]

use blackchpok_point_edit::blackchpok_public_feed::{
    blackchpok_prepare_historical_review_candidate, blackchpok_prepare_historical_signature_candidate,
    BlackchpokPublicFeedError,
    BlackchpokUnsignedHistoricalCandidate,
};
use curve25519_dalek::edwards::CompressedEdwardsY;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// Reject ambiguous encodings and points outside the prime-order subgroup
/// before using the maintained strict verifier. No custom curve arithmetic.
fn blackchpok_canonical_point(bytes: &[u8; 32]) -> bool {
    let Some(point) = CompressedEdwardsY(*bytes).decompress() else {
        return false;
    };
    point.compress().to_bytes() == *bytes && point.is_torsion_free() && !point.is_small_order()
}

/// Plain Ed25519 (not Ed25519ph). Exact bytes, no normalization or fallback.
/// A true result is cryptographic verification only, never authorization.
pub fn blackchpok_verify_ed25519(
    public: &[u8; 32],
    message: &[u8],
    signature: &[u8; 64],
) -> bool {
    let mut r = [0u8; 32];
    r.copy_from_slice(&signature[..32]);
    if !blackchpok_canonical_point(public) || !blackchpok_canonical_point(&r) {
        return false;
    }
    let Ok(key) = VerifyingKey::from_bytes(public) else {
        return false;
    };
    key.verify_strict(message, &Signature::from_bytes(signature)).is_ok()
}

/// Connect the actual native provider to the existing shared ledger adapter.
/// No caller-selected verifier, process/network adapter or Python fallback.
/// The result remains an unsigned offline candidate. Trusted receipt,
/// publication approval and transport are separate.
pub fn blackchpok_prepare_verified_signature_candidate(
    raw: &[u8],
    expected_archive: &str,
    expected_genesis: &str,
    network: &str,
    sequence: u64,
    issued_ms: u64,
    expires_ms: u64,
) -> Result<BlackchpokUnsignedHistoricalCandidate, BlackchpokPublicFeedError> {
    blackchpok_prepare_historical_signature_candidate(
        raw, expected_archive, expected_genesis, network,
        sequence, issued_ms, expires_ms, blackchpok_verify_ed25519,
    )
}

/// Verify the clean historical review candidate with the same local
/// provider. The receipt digest must come from independent trusted local
/// metadata. Neither this API nor its result establishes publication rights.
pub fn blackchpok_prepare_verified_review_candidate(
    raw: &[u8],
    expected_archive: &str,
    expected_genesis: &str,
    network: &str,
    sequence: u64,
    issued_ms: u64,
    expires_ms: u64,
    receipt: &[u8],
    expected_receipt_digest: &str,
) -> Result<BlackchpokUnsignedHistoricalCandidate, BlackchpokPublicFeedError> {
    blackchpok_prepare_historical_review_candidate(
        raw, expected_archive, expected_genesis, network,
        sequence, issued_ms, expires_ms, receipt, expected_receipt_digest,
        blackchpok_verify_ed25519,
    )
}

/// Verify the exact R6 publication envelope with the local Ed25519 provider.
/// The detached signature and separately selected publication public key are
/// rehearsal inputs. This does not obtain keys, grant consent or send HTTP.
pub fn blackchpok_prepare_verified_public_wire_rehearsal(
    candidate: &BlackchpokUnsignedHistoricalCandidate,
    network: &str,
    now_ms: u64,
    publication_public: &[u8; 32],
    signature: &[u8; 64],
) -> Result<blackchpok_point_edit::blackchpok_public_feed::BlackchpokPublicWireRehearsal, BlackchpokPublicFeedError> {
    blackchpok_point_edit::blackchpok_public_feed::blackchpok_prepare_public_wire_rehearsal(
        candidate, network, now_ms, publication_public, signature, blackchpok_verify_ed25519,
    )
}

/// Windows offline candidate bound to existing native review metadata.
/// The provider is fixed, never selected by UI or a remote service.
#[cfg(windows)]
pub fn blackchpok_prepare_verified_native_history_candidate(
    raw:&[u8],expected_genesis:&str,network:&str,sequence:u64,issued_ms:u64,expires_ms:u64,
)->Result<BlackchpokUnsignedHistoricalCandidate,blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_prepare_native_pinned_history_candidate(
        raw,expected_genesis,network,sequence,issued_ms,expires_ms,blackchpok_verify_ed25519,
    )
}

/// Restore an independently enrolled Windows Publisher candidate with
/// the fixed actual local verifier. No fresh publication authorization.
#[cfg(windows)]
pub fn blackchpok_restore_verified_native_publisher_candidate(
    network:&str,
)->Result<blackchpok_point_edit::blackchpok_public_feed::BlackchpokStoredPublicationRehearsal,
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_restore_native_publisher_candidate(
        network,blackchpok_verify_ed25519,
    )
}

/// Windows reservation using the fixed local signature verifier. No
/// publication authorization or transport is granted by this candidate.
#[cfg(windows)]
pub fn blackchpok_reserve_verified_native_publisher_candidate(
    network:&str,expected_bundle:&str,
    wire:&blackchpok_point_edit::blackchpok_public_feed::BlackchpokPublicWireRehearsal,
    now_ms:u64,consent:bool,
)->Result<String,blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_reserve_native_publisher_candidate(
        network,expected_bundle,wire,now_ms,consent,blackchpok_verify_ed25519,
    )
}

// Plain Ed25519 over exact R6 payload bytes, using the existing maintained
// primitive and zeroize feature. Refuse mismatch before signing.
fn blackchpok_publisher_public(seed:&[u8;32])->[u8;32]{
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}
fn blackchpok_publisher_sign(seed:&[u8;32],expected:&[u8;32],message:&[u8])->Option<[u8;64]>{
    if *seed==[0;32]||message.is_empty()||message.len()>384*1024{return None;}
    let key=SigningKey::from_bytes(seed);
    if key.verifying_key().to_bytes()!=*expected{return None;}
    let signature=key.sign(message).to_bytes();
    blackchpok_verify_ed25519(expected,message,&signature).then_some(signature)
}
/// Explicit local offline enrollment. Only the publication public key is returned.
#[cfg(windows)]
pub fn blackchpok_enroll_verified_native_publisher_candidate(
    network:&str,consent:bool,
)->Result<[u8;32],blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_enroll_native_publisher_candidate(
        network,consent,blackchpok_publisher_public)
}
/// Sign the existing typed projection using the dedicated enrolled key.
#[cfg(windows)]
pub fn blackchpok_sign_verified_native_publisher_candidate(
    candidate:&BlackchpokUnsignedHistoricalCandidate,network:&str,now_ms:u64,consent:bool,
)->Result<blackchpok_point_edit::blackchpok_public_feed::BlackchpokPublicWireRehearsal,
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_sign_native_publisher_candidate(
        candidate,network,now_ms,consent,blackchpok_publisher_sign,blackchpok_verify_ed25519)
}

/// Actual fixed-origin GET reconciliation candidate. This does not publish
/// data or grant consensus authority; only the local pin can advance.
#[cfg(windows)]
pub fn blackchpok_reconcile_verified_native_publisher_candidate(
    network:&str,expected_bundle:&str,consent:bool,
)->Result<String,blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_reconcile_native_publisher_candidate(
        network,expected_bundle,consent,blackchpok_verify_ed25519)
}

/// Fixed-provider one-shot historical Publisher candidate; only invoke
/// after independent production admission and explicit local approval.
#[cfg(windows)]
pub fn blackchpok_publish_verified_native_history_candidate(
    raw:&[u8],expected_genesis:&str,network:&str,expected_bundle:&str,
    sequence:u64,consent:bool,token:&str,
)->Result<(String,blackchpok_point_edit::blackchpok_public_feed::BlackchpokPublicReply),
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_publish_native_history_candidate(
        raw,expected_genesis,network,expected_bundle,sequence,consent,token,
        blackchpok_publisher_sign,blackchpok_verify_ed25519)
}

/// A single explicit host-driven cycle with automatically selected
/// native sequence and recovery route; fixed local provider, no scheduler
/// or production invocation in this isolated candidate.
#[cfg(windows)]
pub fn blackchpok_run_verified_native_publisher_cycle_candidate(
    network:&str,archive:Option<(&[u8],&str)>,token:Option<&str>,consent:bool,
)->Result<blackchpok_point_edit::blackchpok_chain_client::BlackchpokPublisherCycle,
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_run_native_publisher_cycle_candidate(
        network,archive,token,consent,blackchpok_publisher_sign,blackchpok_verify_ed25519)
}

/// Fixed-provider host adapter using the canonical local archive reader.
/// Isolated candidate: no scheduler, automatic enrollment or production
/// invocation. The selected network and genesis must be trusted inputs.
#[cfg(windows)]
pub fn blackchpok_run_local_verified_native_publisher_cycle_candidate(
    network:&str,expected_genesis:&str,token:Option<&str>,consent:bool,
)->Result<blackchpok_point_edit::blackchpok_chain_client::BlackchpokPublisherCycle,
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_run_local_native_publisher_cycle_candidate(
        network,expected_genesis,token,consent,blackchpok_publisher_sign,blackchpok_verify_ed25519)
}

/// Redacted offline native history check with the actual strict provider.
/// No signer, wallet unlock, publisher key/token, network or deployment.
#[cfg(windows)]
pub fn blackchpok_check_local_verified_publisher_history_candidate(
    network:&str,expected_genesis:&str,
)->Result<blackchpok_point_edit::blackchpok_public_feed::BlackchpokHistoricalCounts,
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_check_local_publisher_history_candidate(
        network,expected_genesis,blackchpok_verify_ed25519)
}

/// Isolated explicit setup host adapter. Existing provider and native
/// storage only; no new cryptographic implementation or production link.
#[cfg(windows)]
pub fn blackchpok_setup_verified_native_publisher_candidate(
    network:&str,expected_genesis:&str,consent:bool,
)->Result<String,blackchpok_point_edit::blackchpok_chain_client::Error>{
    blackchpok_point_edit::blackchpok_chain_client::blackchpok_setup_native_publisher_candidate(
        network,expected_genesis,consent,blackchpok_publisher_public,blackchpok_verify_ed25519)
}

#[cfg(test)]
mod tests {
    use super::*;
    use blackchpok_point_edit::blackchpok_verification_compiler::blackchpok_sha256;

    fn blackchpok_hex<const N: usize>(raw: &str) -> [u8; N] {
        assert_eq!(raw.len(), N * 2);
        let mut bytes = [0u8; N];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&raw[index * 2..index * 2 + 2], 16).unwrap();
        }
        bytes
    }

    #[test]
    fn blackchpok_publisher_signing_is_exact_and_key_bound(){
        // RFC 8032 TEST 2 synthetic seed, public key, one-byte message.
        let seed=blackchpok_hex::<32>("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb");
        let public=blackchpok_hex::<32>("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c");
        let expected=blackchpok_hex::<64>(concat!(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da",
            "085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"));
        assert_eq!(blackchpok_publisher_public(&seed),public);
        assert_eq!(blackchpok_publisher_sign(&seed,&public,&[0x72]),Some(expected));
        assert!(blackchpok_publisher_sign(&seed,&[1;32],&[0x72]).is_none());
        assert!(blackchpok_publisher_sign(&[0;32],&public,&[0x72]).is_none());
        assert!(blackchpok_publisher_sign(&seed,&public,b"").is_none());
        assert!(!blackchpok_verify_ed25519(&public,&[0x73],&expected));
    }

    #[test]
    fn blackchpok_rfc8032_and_negative_vectors() {
        // RFC 8032 section 7.1, TEST 1, empty message.
        let public = blackchpok_hex::<32>("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        let signature = blackchpok_hex::<64>(concat!(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
            "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        ));
        assert!(blackchpok_verify_ed25519(&public, b"", &signature));
        assert!(!blackchpok_verify_ed25519(&public, b"x", &signature));
        let mut tampered = signature;
        tampered[0] ^= 1;
        assert!(!blackchpok_verify_ed25519(&public, b"", &tampered));
        assert!(!blackchpok_verify_ed25519(&[0; 32], b"", &signature));
        let mut identity = [0; 32];
        identity[0] = 1;
        assert!(!blackchpok_verify_ed25519(&identity, b"", &signature));
        let mut weak_r = signature;
        weak_r[..32].copy_from_slice(&identity);
        assert!(!blackchpok_verify_ed25519(&public, b"", &weak_r));
        let mut noncanonical_s = signature;
        noncanonical_s[32..].fill(255);
        assert!(!blackchpok_verify_ed25519(&public, b"", &noncanonical_s));
        // Noncanonical encoding of the identity (y = p + 1).
        let mut noncanonical = [255u8; 32];
        noncanonical[0] = 0xee;
        noncanonical[31] = 0x7f;
        assert!(!blackchpok_canonical_point(&noncanonical));
    }

    // Independently generated Python cryptography fixture; not a real ledger.
    // Both signatures were verified independently before adding this vector.
    const ARCHIVE: &str = r#"[{"index":0,"timestamp":1700000000.125,"prev_hash":"0000000000000000000000000000000000000000000000000000000000000000","sender":"GENESIS","recipient":"chpok1owner044705e7ad01b86cbf6bd656e0e2379f","amount_chpok":1000000.0,"fee_treasury":0.0,"burned_chpok":0.0,"gpu_fingerprint":"GENESIS","tokens_computed":0,"signature":"test-genesis-only","block_hash":"32d6b3982be68b28510ba2e06332138765a470beff73dd22105335bed1534969"},{"index":1,"timestamp":1700000001.125,"prev_hash":"32d6b3982be68b28510ba2e06332138765a470beff73dd22105335bed1534969","sender":"COINBASE_POI","recipient":"chpok1286d8ad3ed572d81cd7d8e5e7073854d60af56","amount_chpok":0.01,"fee_treasury":0.001,"burned_chpok":0.0005,"gpu_fingerprint":"synthetic-private-canary|ALLOC:100%","tokens_computed":1000,"signature":"ed25519:f119b1a99bba0b0e0b6f1d4b95537cfe2f24ab97eb00bc8a6a3cff49c7652a74:4d9e79ca109baf624b64703525e3ff55aaff948277c223a6920c9d389915af02f94a5565a60d1dd12fa3cca78eb4f37812be0ba5c5c46dd2cf99c97999ccc907","block_hash":"7a00f43239f766e451ae3940ff34336e4d19b1e790889d70bde1fc91603aa15c"},{"index":2,"timestamp":1700000002.125,"prev_hash":"7a00f43239f766e451ae3940ff34336e4d19b1e790889d70bde1fc91603aa15c","sender":"chpok1286d8ad3ed572d81cd7d8e5e7073854d60af56","recipient":"chpok1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","amount_chpok":0.001,"fee_treasury":0.0,"burned_chpok":0.0,"gpu_fingerprint":"fixture","tokens_computed":0,"signature":"ed25519:f119b1a99bba0b0e0b6f1d4b95537cfe2f24ab97eb00bc8a6a3cff49c7652a74:a2399731fe9e16380485c32026a1ae465cd09becc6808b821ac587177d5e6d039092b57a43a3e19a54a721c57ccfe8a2c48763c9204ac5610f9d045fa1ce0c0d","block_hash":"0eea443b4a91364fe2b6d48ea1537df6606e4caa7cee36c0a5d61093b8ebac40"}]"#;
    const GENESIS: &str = "32d6b3982be68b28510ba2e06332138765a470beff73dd22105335bed1534969";
    const DIGEST: &str = "26b7169f2b24797c3d50b98a361a4a41466616466d8edb651cb416c615f293fd";

    fn blackchpok_project(raw: &str, digest: &str) -> Result<BlackchpokUnsignedHistoricalCandidate, BlackchpokPublicFeedError> {
        blackchpok_prepare_verified_signature_candidate(
            raw.as_bytes(), digest, GENESIS, &"b".repeat(64),
            1, 1_700_000_010_000, 1_700_000_070_000,
        )
    }

    #[test]
    fn blackchpok_real_provider_is_connected_to_existing_projection() {
        assert_eq!(blackchpok_sha256(ARCHIVE.as_bytes()), DIGEST);
        let candidate = blackchpok_project(ARCHIVE, DIGEST).unwrap();
        let output = std::str::from_utf8(candidate.blackchpok_bytes_for_review()).unwrap();
        assert!(output.contains("\"amount_micro\":\"1000\""));
        assert!(!output.contains("synthetic-private-canary"));
        assert!(!output.contains("ed25519:"));
        assert!(!output.contains("gpu_fingerprint"));
        // Rehash a forged signature so hash and accounting checks still pass.
        let changed = ARCHIVE.replace(":a2399731", ":b2399731").replace(
            "0eea443b4a91364fe2b6d48ea1537df6606e4caa7cee36c0a5d61093b8ebac40",
            "723d395517d565dd4b15e5c9092e3507f81e8b89bd1b8c59d0ab060423c35922",
        );
        assert!(matches!(blackchpok_project(&changed, &blackchpok_sha256(changed.as_bytes())),
            Err(BlackchpokPublicFeedError::InvalidSignature)));
    }
}

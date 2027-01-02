//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-TLS-PROBE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: isolated Rustls dependency and post-quantum mutual TLS evaluation.
//! INVARIANT: only TLS 1.3, X25519MLKEM768, AES-256-GCM and pinned ML-DSA-65
//! transport identities in the positive test; no session resumption or early data.
//! BOUNDARY: test-only ephemeral keys; Windows tests use temporary DPAPI vault roots;
//! no live endpoint, production trust provisioning, wallet/validator keys or transport attachment.
//! HANDOFF: docs/blackchpok_handoff.md
#![deny(unsafe_code)]

// Both review modules run in the same test binary. The TLS module forbids
// unsafe code, while the sibling native ABI has its own narrow exception.
mod blackchpok_tls_channel;
pub mod blackchpok_history_transport;

#[cfg(test)]
mod blackchpok_native_readiness;

#[cfg(test)]
#[path = "../../../crypto/tests/support/blackchpok_archive_child.rs"]
mod blackchpok_archive_child;

#[cfg(test)]
#[path = "../../../crypto/src/blackchpok_review_bootstrap.rs"]
mod blackchpok_review_bootstrap;
#[cfg(test)]
#[path = "../../../crypto/src/blackchpok_validator_protocol.rs"]
mod blackchpok_validator_protocol;
#[cfg(test)]
#[path = "../../../crypto/src/blackchpok_validator_session.rs"]
mod blackchpok_validator_session;
#[cfg(test)]
#[path = "../../../crypto/tests/support/blackchpok_validator_scenario.rs"]
mod blackchpok_validator_scenario;

#[cfg(test)]
#[path = "../../../src/blackchpok_os_sha256.rs"]
mod blackchpok_os_sha256;
#[cfg(test)]
#[path = "../../../src/blackchpok_file_verification.rs"]
mod blackchpok_file_verification;
#[cfg(test)]
#[path = "../../../src/blackchpok_readonly_client.rs"]
mod blackchpok_readonly_client;

#[cfg(test)]
mod blackchpok_history_exchange;

#[cfg(test)]
mod blackchpok_tests {
    #![forbid(unsafe_code)]
    use std::{io::{Cursor, Read, Write}, sync::Arc};
    use super::blackchpok_tls_channel::*;
    use aws_lc_rs::signature::{PqdsaKeyPair, ML_DSA_65_SIGNING};
    use rustls::{
        client::{AlwaysResolvesClientRawPublicKeys, Resumption,
            danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier}},
        crypto::{self, aws_lc_rs as provider, CryptoProvider, WebPkiSupportedAlgorithms},
        pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName,
            SubjectPublicKeyInfoDer, UnixTime},
        server::{AlwaysResolvesServerRawPublicKeys, NoServerSessionStorage,
            danger::{ClientCertVerified, ClientCertVerifier}},
        sign::CertifiedKey,
        ClientConfig, ClientConnection, ServerConfig, ServerConnection,
        CertificateError, DigitallySignedStruct, DistinguishedName, Error, NamedGroup,
        ProtocolVersion, SignatureScheme, CipherSuite,
    };

    fn blackchpok_ephemeral_identity() -> (Arc<CertifiedKey>, Vec<u8>) {
        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let der = key.to_pkcs8v1().unwrap();
        let key = blackchpok_provider(false).key_provider.load_private_key(
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der.as_ref().to_vec()))).unwrap();
        let public = key.public_key().unwrap().to_vec();
        assert!(key.choose_scheme(&[SignatureScheme::ML_DSA_65]).is_some());
        (Arc::new(CertifiedKey::new(vec![CertificateDer::from(public.clone())], key)), public)
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PEER-PINS; STATE=IMPLEMENTED_UNVERIFIED
    // Isolated trust-policy model. Only an independently authorized local
    // provisioner may call replace; discovery and TLS bytes cannot provision
    // trust. The revision fence is in-memory, not persistent anti-rollback.
    const BLACKCHPOK_PEER_PIN_LIMIT: usize = 64;
    const BLACKCHPOK_PEER_PIN_BYTES: usize = 4096;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum BlackChpokPinError {
        WrongNetwork,
        StaleRevision,
        Capacity,
        InvalidPin,
        DuplicatePeer,
        DuplicatePin,
        Unavailable,
        VerificationRejected,
        InvalidAuthority,
    }

    struct BlackChpokPeerPins {
        network: [u8; 32],
        revision: u64,
        pins: std::collections::BTreeMap<[u8; 32], Vec<u8>>,
    }

    impl BlackChpokPeerPins {
        fn blackchpok_new(network: [u8; 32]) -> Self {
            Self { network, revision: 0, pins: std::collections::BTreeMap::new() }
        }

        // Full trusted snapshot, not a merge of network hints. Empty is
        // allowed to revoke all pins. Validate everything before mutation.
        fn blackchpok_replace(&mut self, network: [u8; 32], revision: u64,
            entries: &[([u8; 32], Vec<u8>)]) -> Result<(), BlackChpokPinError> {
            use BlackChpokPinError as E;
            if network != self.network { return Err(E::WrongNetwork); }
            if revision <= self.revision { return Err(E::StaleRevision); }
            if entries.len() > BLACKCHPOK_PEER_PIN_LIMIT { return Err(E::Capacity); }
            let mut next = std::collections::BTreeMap::new();
            let mut unique = std::collections::BTreeSet::new();
            for (peer, spki) in entries {
                // Bound exact SPKI bytes; the existing Rustls verifier still
                // validates the key and ML-DSA-65 proof of possession.
                if spki.is_empty() || spki.len() > BLACKCHPOK_PEER_PIN_BYTES {
                    return Err(E::InvalidPin);
                }
                if next.contains_key(peer) { return Err(E::DuplicatePeer); }
                if !unique.insert(spki.as_slice()) { return Err(E::DuplicatePin); }
                next.insert(*peer, spki.clone());
            }
            self.pins = next;
            self.revision = revision;
            Ok(())
        }

        fn blackchpok_lookup(&self, network: [u8; 32], peer: [u8; 32])
            -> Option<BlackChpokPeerPin> {
            if network != self.network { return None; }
            self.pins.get(&peer).map(|spki| BlackChpokPeerPin {
                network, revision: self.revision, peer, spki: spki.clone(),
            })
        }

        // A caller must recheck before admission and at the actual owner
        // boundary. Any snapshot change fences older tickets, including
        // unchanged peers. This model does not close live channels itself.
        fn blackchpok_is_current(&self, ticket: &BlackChpokPeerPin) -> bool {
            ticket.network == self.network && ticket.revision == self.revision
                && self.pins.get(&ticket.peer) == Some(&ticket.spki)
        }
    }

    // Domain-separated canonical snapshot. The provisioned policy ID scopes
    // independent trust sets even when they share a network and authority.
    const BLACKCHPOK_PIN_DOMAIN: &[u8] = b"BLACKCHPOK:TLS:PEER-PINS:v1\0";
    struct BlackChpokPinAuthority {
        policy: [u8; 32],
        public: [u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    }

    fn blackchpok_pin_message(policy: [u8; 32], pins: &BlackChpokPeerPins) -> Vec<u8> {
        let mut message = Vec::new();
        message.extend_from_slice(BLACKCHPOK_PIN_DOMAIN);
        message.extend_from_slice(&policy);
        message.extend_from_slice(&pins.network);
        message.extend_from_slice(&pins.revision.to_be_bytes());
        message.extend_from_slice(&(pins.pins.len() as u16).to_be_bytes());
        for (peer, spki) in &pins.pins {
            message.extend_from_slice(peer);
            message.extend_from_slice(&(spki.len() as u16).to_be_bytes());
            message.extend_from_slice(spki);
        }
        message
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PEER-PINS; STATE=IMPLEMENTED_UNVERIFIED
    // Immutable signed snapshot record. The externally trusted anchor
    // identifies exact bytes, not just a revision or a valid signature.
    // File synchronization is not an atomic external-anchor commit.
    const BLACKCHPOK_PIN_RECORD_MAX: usize = BLACKCHPOK_PIN_DOMAIN.len() + 32 + 32 + 8 + 2
        + BLACKCHPOK_PEER_PIN_LIMIT * (32 + 2 + BLACKCHPOK_PEER_PIN_BYTES)
        + blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct BlackChpokPinAnchor {
        revision: u64,
        digest: [u8; 48],
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum BlackChpokPinRecordError {
        Policy(BlackChpokPinError),
        Framing,
        AnchorMismatch,
        Io(std::io::ErrorKind),
        Uncertain(std::io::ErrorKind),
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum BlackChpokPinCommitMode {
        Volatile,
        Anchored(Option<BlackChpokPinAnchor>),
    }

    // Trusted independent compare-and-set adapter outcomes. Conflict
    // means the expected anchor was not current; Uncertain means the
    // adapter cannot attest whether its durable commit happened.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum BlackChpokPinPublishError {
        Conflict,
        Uncertain,
    }

    #[derive(Debug)]
    enum BlackChpokPinCommitFailure {
        BeforeCommit(BlackChpokPinRecordError),
        Unconfirmed { cause: BlackChpokPinPublishError, outcome: BlackChpokNativeTurn },
    }

    fn blackchpok_pin_record_anchor(revision: u64, record: &[u8]) -> BlackChpokPinAnchor {
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384, record);
        BlackChpokPinAnchor { revision, digest: digest.as_ref().try_into().unwrap() }
    }

    fn blackchpok_pin_record_take<'a>(input: &mut &'a [u8], count: usize)
        -> Result<&'a [u8], BlackChpokPinRecordError> {
        let (head, tail) = input.split_at_checked(count).ok_or(BlackChpokPinRecordError::Framing)?;
        *input = tail;
        Ok(head)
    }

    fn blackchpok_verify_pin_record(network: [u8; 32], authority: &BlackChpokPinAuthority,
        expected: BlackChpokPinAnchor, record: &[u8])
        -> Result<BlackChpokPeerPins, BlackChpokPinRecordError> {
        use BlackChpokPinRecordError as E;
        if record.len() > BLACKCHPOK_PIN_RECORD_MAX || record.len() < BLACKCHPOK_PIN_DOMAIN.len() + 74
            + blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES {
            return Err(E::Framing);
        }
        if expected.revision == 0 || blackchpok_pin_record_anchor(expected.revision, record) != expected {
            return Err(E::AnchorMismatch);
        }
        let message_len = record.len() - blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
        let (message, signature) = record.split_at(message_len);
        let signature = signature.try_into().map_err(|_| E::Framing)?;
        let mut input = message;
        if blackchpok_pin_record_take(&mut input, BLACKCHPOK_PIN_DOMAIN.len())? != BLACKCHPOK_PIN_DOMAIN
            || blackchpok_pin_record_take(&mut input, 32)? != authority.policy.as_slice()
            || blackchpok_pin_record_take(&mut input, 32)? != network.as_slice() {
            return Err(E::Framing);
        }
        let revision = u64::from_be_bytes(blackchpok_pin_record_take(&mut input, 8)?.try_into().unwrap());
        if revision != expected.revision { return Err(E::AnchorMismatch); }
        let count = u16::from_be_bytes(blackchpok_pin_record_take(&mut input, 2)?.try_into().unwrap()) as usize;
        if count > BLACKCHPOK_PEER_PIN_LIMIT { return Err(E::Framing); }
        let mut entries = Vec::with_capacity(count);
        let mut previous = None;
        for _ in 0..count {
            let peer: [u8; 32] = blackchpok_pin_record_take(&mut input, 32)?.try_into().unwrap();
            if previous.is_some_and(|old| old >= peer) { return Err(E::Framing); }
            previous = Some(peer);
            let size = u16::from_be_bytes(blackchpok_pin_record_take(&mut input, 2)?.try_into().unwrap()) as usize;
            if size == 0 || size > BLACKCHPOK_PEER_PIN_BYTES { return Err(E::Framing); }
            entries.push((peer, blackchpok_pin_record_take(&mut input, size)?.to_vec()));
        }
        if !input.is_empty() { return Err(E::Framing); }
        let mut candidate = BlackChpokPeerPins::blackchpok_new(network);
        candidate.blackchpok_replace(network, revision, &entries).map_err(E::Policy)?;
        if blackchpok_pin_message(authority.policy, &candidate) != message { return Err(E::Framing); }
        blackchpok_crypto::blackchpok_verify_mldsa65(&authority.public, message, signature)
            .map_err(|_| E::Policy(BlackChpokPinError::VerificationRejected))?;
        Ok(candidate)
    }

    // Trusted private parent directory and exclusive host storage ownership
    // are prerequisites. Never overwrite, truncate, delete or reuse a failed
    // file. On an uncertain write, no anchor is returned. The caller must
    // not advance independent freshness until its storage commit succeeds.
    fn blackchpok_stage_pin_record(path: &std::path::Path, network: [u8; 32],
        authority: &BlackChpokPinAuthority, revision_floor: u64, revision: u64,
        entries: &[([u8; 32], Vec<u8>)],
        signature: &[u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
        -> Result<BlackChpokPinAnchor, BlackChpokPinRecordError> {
        use BlackChpokPinRecordError as E;
        let mut candidate = BlackChpokPeerPins::blackchpok_new(network);
        candidate.revision = revision_floor;
        candidate.blackchpok_replace(network, revision, entries).map_err(E::Policy)?;
        let mut record = blackchpok_pin_message(authority.policy, &candidate);
        record.extend_from_slice(signature);
        let expected = blackchpok_pin_record_anchor(revision, &record);
        blackchpok_verify_pin_record(network, authority, expected, &record)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(|error| E::Io(error.kind()))?;
        file.write_all(&record).map_err(|error| E::Uncertain(error.kind()))?;
        file.sync_all().map_err(|error| E::Uncertain(error.kind()))?;
        // Parent-directory durability and independent anchor publication are
        // deliberately outside this staging operation.
        Ok(expected)
    }

    fn blackchpok_read_pin_record(file: std::fs::File, network: [u8; 32],
        authority: &BlackChpokPinAuthority, expected: BlackChpokPinAnchor)
        -> Result<BlackChpokPeerPins, BlackChpokPinRecordError> {
        use BlackChpokPinRecordError as E;
        let metadata = file.metadata().map_err(|error| E::Io(error.kind()))?;
        if !metadata.is_file() || metadata.len() > BLACKCHPOK_PIN_RECORD_MAX as u64 {
            return Err(E::Framing);
        }
        let mut record = Vec::new();
        file.take(BLACKCHPOK_PIN_RECORD_MAX as u64 + 1).read_to_end(&mut record)
            .map_err(|error| E::Io(error.kind()))?;
        blackchpok_verify_pin_record(network, authority, expected, &record)
    }

    // Bounded in-memory test pump: real TLS records, never plaintext
    // handoff or network I/O. Failure returns only an opaque test label.
    fn blackchpok_pump(client: &mut ClientConnection, server: &mut ServerConnection) -> Result<(), &'static str> {
        for _ in 0..32 {
            if !client.is_handshaking() && !server.is_handshaking() && !client.wants_write() && !server.wants_write() {
                return Ok(());
            }
            let mut progress = false;
            if client.wants_write() {
                let mut wire = Vec::new();
                let written = client.write_tls(&mut wire).map_err(|_| "client write")?;
                if written == 0 || wire.len() > BLACKCHPOK_WIRE_MAX { return Err("client record bounds"); }
                let mut cursor = Cursor::new(wire.as_slice());
                while (cursor.position() as usize) < wire.len() {
                    if server.read_tls(&mut cursor).map_err(|_| "server read")? == 0 { return Err("server stalled"); }
                    server.process_new_packets().map_err(|_| "server rejected")?;
                }
                progress = true;
            }
            if server.wants_write() {
                let mut wire = Vec::new();
                let written = server.write_tls(&mut wire).map_err(|_| "server write")?;
                if written == 0 || wire.len() > BLACKCHPOK_WIRE_MAX { return Err("server record bounds"); }
                let mut cursor = Cursor::new(wire.as_slice());
                while (cursor.position() as usize) < wire.len() {
                    if client.read_tls(&mut cursor).map_err(|_| "client read")? == 0 { return Err("client stalled"); }
                    client.process_new_packets().map_err(|_| "client rejected")?;
                }
                progress = true;
            }
            if !progress { return Err("handshake stalled"); }
        }
        Err("handshake step limit")
    }

    #[test]
    fn blackchpok_tls_mutual_pq_and_encrypted_application_bytes() {
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let mut client = blackchpok_client(Some(client_key), server_pin.clone(), false);
        let mut server = blackchpok_server(server_key, client_pin.clone());
        blackchpok_pump(&mut client, &mut server).unwrap();
        for group in [client.negotiated_key_exchange_group(), server.negotiated_key_exchange_group()] {
            assert_eq!(group.unwrap().name(), NamedGroup::X25519MLKEM768);
        }
        assert_eq!(client.protocol_version(), Some(ProtocolVersion::TLSv1_3));
        assert_eq!(server.protocol_version(), Some(ProtocolVersion::TLSv1_3));
        assert_eq!(client.negotiated_cipher_suite().unwrap().suite(), CipherSuite::TLS13_AES_256_GCM_SHA384);
        assert_eq!(client.alpn_protocol(), Some(BLACKCHPOK_ALPN));
        assert_eq!(server.alpn_protocol(), Some(BLACKCHPOK_ALPN));
        assert_eq!(client.peer_certificates().unwrap()[0].as_ref(), server_pin.as_slice());
        assert_eq!(server.peer_certificates().unwrap()[0].as_ref(), client_pin.as_slice());
        let payload = b"blackchpok isolated TLS test payload";
        client.writer().write_all(payload).unwrap();
        let mut wire = Vec::new();
        client.write_tls(&mut wire).unwrap();
        assert!(!wire.windows(payload.len()).any(|window| window == payload));
        let mut cursor = Cursor::new(wire.as_slice());
        while (cursor.position() as usize) < wire.len() {
            assert_ne!(server.read_tls(&mut cursor).unwrap(), 0);
            server.process_new_packets().unwrap();
        }
        let mut received = vec![0; payload.len()];
        server.reader().read_exact(&mut received).unwrap();
        assert_eq!(received.as_slice(), payload);
    }

    #[test]
    fn blackchpok_tls_peer_pin_snapshot_rejects_invalid_updates_atomically() {
        use BlackChpokPinError as E;
        let network = [1; 32];
        let other_network = [2; 32];
        let peer = [3; 32];
        let other_peer = [4; 32];
        let (_, pin) = blackchpok_ephemeral_identity();
        let (_, replacement) = blackchpok_ephemeral_identity();
        let mut pins = BlackChpokPeerPins::blackchpok_new(network);
        assert!(pins.blackchpok_lookup(network, peer).is_none());
        pins.blackchpok_replace(network, 1, &[(peer, pin.clone())]).unwrap();
        let ticket = pins.blackchpok_lookup(network, peer).unwrap();
        assert!(pins.blackchpok_lookup(other_network, peer).is_none());
        assert!(pins.blackchpok_lookup(network, other_peer).is_none());
        assert_eq!(pins.blackchpok_replace(other_network, 2, &[]), Err(E::WrongNetwork));
        for revision in [0, 1] {
            assert_eq!(pins.blackchpok_replace(network, revision, &[]), Err(E::StaleRevision));
        }
        assert_eq!(pins.blackchpok_replace(network, 2, &[(peer, Vec::new())]), Err(E::InvalidPin));
        assert_eq!(pins.blackchpok_replace(network, 2,
            &[(peer, vec![1; BLACKCHPOK_PEER_PIN_BYTES + 1])]), Err(E::InvalidPin));
        assert_eq!(pins.blackchpok_replace(network, 2,
            &[(peer, pin.clone()), (peer, replacement.clone())]), Err(E::DuplicatePeer));
        assert_eq!(pins.blackchpok_replace(network, 2,
            &[(peer, pin.clone()), (other_peer, pin.clone())]), Err(E::DuplicatePin));
        let oversized = vec![(peer, pin.clone()); BLACKCHPOK_PEER_PIN_LIMIT + 1];
        assert_eq!(pins.blackchpok_replace(network, 2, &oversized), Err(E::Capacity));
        assert!(pins.blackchpok_is_current(&ticket));
        assert_eq!(pins.blackchpok_lookup(network, peer).unwrap().spki, pin);
        assert!(pins.blackchpok_lookup(network, other_peer).is_none());
        pins.blackchpok_replace(network, 2, &[(peer, replacement.clone())]).unwrap();
        assert!(!pins.blackchpok_is_current(&ticket));
        assert_eq!(pins.blackchpok_lookup(network, peer).unwrap().spki, replacement);
    }

    #[test]
    fn blackchpok_tls_peer_pin_rotation_fences_old_handshake_and_revokes_peer() {
        let network = [1; 32];
        let peer = [2; 32];
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (old_key, old_pin) = blackchpok_ephemeral_identity();
        let (new_key, new_pin) = blackchpok_ephemeral_identity();
        let mut pins = BlackChpokPeerPins::blackchpok_new(network);
        pins.blackchpok_replace(network, 1, &[(peer, old_pin.clone())]).unwrap();
        let old = pins.blackchpok_lookup(network, peer).unwrap();
        let mut client = blackchpok_client(Some(client_key.clone()), old.spki.clone(), false);
        let mut server = blackchpok_server(old_key.clone(), client_pin.clone());
        blackchpok_pump(&mut client, &mut server).unwrap();
        assert!(pins.blackchpok_is_current(&old));

        // A valid transcript made with a previously trusted key is not
        // admission authority after the local trust snapshot changes.
        pins.blackchpok_replace(network, 2, &[(peer, new_pin.clone())]).unwrap();
        assert!(!pins.blackchpok_is_current(&old));
        let current = pins.blackchpok_lookup(network, peer).unwrap();
        let mut stale_client = blackchpok_client(Some(client_key.clone()), current.spki.clone(), false);
        let mut stale_server = blackchpok_server(old_key, client_pin.clone());
        assert!(blackchpok_pump(&mut stale_client, &mut stale_server).is_err());

        let mut client = blackchpok_client(Some(client_key), current.spki.clone(), false);
        let mut server = blackchpok_server(new_key, client_pin);
        blackchpok_pump(&mut client, &mut server).unwrap();
        assert!(pins.blackchpok_is_current(&current));
        assert_eq!(client.peer_certificates().unwrap()[0].as_ref(), new_pin.as_slice());

        // Removing the peer also fences a completed but unadmitted handshake.
        pins.blackchpok_replace(network, 3, &[]).unwrap();
        assert!(!pins.blackchpok_is_current(&current));
        assert!(pins.blackchpok_lookup(network, peer).is_none());
        assert_eq!(pins.blackchpok_replace(network, 2, &[(peer, new_pin)]),
            Err(BlackChpokPinError::StaleRevision));
    }

    #[test]
    fn blackchpok_tls_rejects_unpinned_server_and_client() {
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let (_, wrong_pin) = blackchpok_ephemeral_identity();
        let mut client = blackchpok_client(Some(client_key.clone()), wrong_pin.clone(), false);
        let mut server = blackchpok_server(server_key.clone(), client_pin);
        assert!(blackchpok_pump(&mut client, &mut server).is_err());
        let mut client = blackchpok_client(Some(client_key), server_pin, false);
        let mut server = blackchpok_server(server_key, wrong_pin);
        assert!(blackchpok_pump(&mut client, &mut server).is_err());
    }

    #[test]
    fn blackchpok_tls_rejects_classical_only_and_missing_client_identity() {
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let mut client = blackchpok_client(Some(client_key), server_pin.clone(), true);
        let mut server = blackchpok_server(server_key.clone(), client_pin.clone());
        assert!(blackchpok_pump(&mut client, &mut server).is_err());
        let mut client = blackchpok_client(None, server_pin, false);
        let mut server = blackchpok_server(server_key, client_pin);
        assert!(blackchpok_pump(&mut client, &mut server).is_err());
    }

    #[test]
    fn blackchpok_tls_rejects_modified_ciphertext_before_plaintext_delivery() {
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let mut client = blackchpok_client(Some(client_key), server_pin, false);
        let mut server = blackchpok_server(server_key, client_pin);
        blackchpok_pump(&mut client, &mut server).unwrap();
        let payload = b"blackchpok authenticated record regression";
        client.writer().write_all(payload).unwrap();
        let mut wire = Vec::new();
        client.write_tls(&mut wire).unwrap();
        assert!(wire.len() > payload.len());
        *wire.last_mut().unwrap() ^= 1;
        let mut cursor = Cursor::new(wire.as_slice());
        let mut rejected = false;
        while (cursor.position() as usize) < wire.len() {
            assert_ne!(server.read_tls(&mut cursor).unwrap(), 0);
            if server.process_new_packets().is_err() {
                rejected = true;
                break;
            }
        }
        assert!(rejected);
        let mut received = [0u8; 128];
        assert!(!matches!(server.reader().read(&mut received), Ok(n) if n > 0));
    }

    // Loopback only: ephemeral port, no external interface, no live keys.
    fn blackchpok_loopback_pair() -> (std::net::TcpStream, std::net::TcpStream) {
        use std::net::{TcpListener, TcpStream, Ipv4Addr};
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let client = TcpStream::connect_timeout(&listener.local_addr().unwrap(),
            std::time::Duration::from_secs(3)).unwrap();
        let (server, remote) = listener.accept().unwrap();
        assert!(remote.ip().is_loopback());
        drop(listener);
        for stream in [&client, &server] {
            stream.set_nodelay(true).unwrap();
            stream.set_nonblocking(true).unwrap();
        }
        (client, server)
    }

    #[test]
    fn blackchpok_tls_gate_real_loopback_mutual_handshake_and_payload() {
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let (client_io, server_io) = blackchpok_loopback_pair();
        let mut client = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key), server_pin.clone(), false)),
            client_io, server_pin).unwrap();
        let mut server = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            server_io, client_pin).unwrap();
        let mut complete = false;
        for _ in 0..10_000 {
            let a = client.blackchpok_step().unwrap();
            let b = server.blackchpok_step().unwrap();
            if a && b { complete = true; break; }
            std::thread::yield_now();
        }
        assert!(complete);
        for gate in [&client, &server] {
            assert!(gate.sent > 0 && gate.sent <= BLACKCHPOK_WIRE_MAX);
            assert!(gate.received > 0 && gate.received <= BLACKCHPOK_WIRE_MAX);
        }
        let (mut client, mut client_io) = client.blackchpok_take_authenticated().unwrap();
        let (mut server, mut server_io) = server.blackchpok_take_authenticated().unwrap();
        let payload = b"blackchpok loopback TLS payload";
        client.writer().write_all(payload).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut received = Vec::new();
        for _ in 0..10_000 {
            assert!(std::time::Instant::now() < deadline);
            if client.wants_write() {
                match client.write_tls(&mut BlackChpokHandshakeWriter { writer: &mut client_io,
                    limit: BLACKCHPOK_HANDSHAKE_STEP_BYTES }) {
                    Ok(n) => assert!(n > 0),
                    Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                    Err(error) => panic!("TLS loopback write: {:?}", error.kind()),
                }
            }
            let mut reader = (&mut server_io).take(BLACKCHPOK_HANDSHAKE_STEP_BYTES as u64);
            match server.read_tls(&mut reader) {
                Ok(n) => { assert!(n > 0); server.process_new_packets().unwrap(); }
                Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                Err(error) => panic!("TLS loopback read: {:?}", error.kind()),
            }
            let mut bytes = [0u8; 64];
            match server.reader().read(&mut bytes) {
                Ok(n) => received.extend_from_slice(&bytes[..n]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => panic!("TLS plaintext read: {:?}", error.kind()),
            }
            if received.len() >= payload.len() { break; }
            std::thread::yield_now();
        }
        assert_eq!(received.as_slice(), payload);
    }

    #[test]
    fn blackchpok_tls_gate_fails_closed_on_deadline_capacity_and_premature_handoff() {
        use BlackChpokHandshakeError as E;
        let (client_key, _) = blackchpok_ephemeral_identity();
        let (_, server_pin) = blackchpok_ephemeral_identity();
        let blackchpok_make = || {
            let (io, peer) = blackchpok_loopback_pair();
            let gate = BlackChpokHandshakeGate::blackchpok_new(
                rustls::Connection::Client(blackchpok_client(Some(client_key.clone()), server_pin.clone(), false)),
                io, server_pin.clone()).unwrap();
            (gate, peer)
        };
        let (gate, _peer) = blackchpok_make();
        assert!(matches!(gate.blackchpok_take_authenticated(), Err(E::Policy)));
        let (mut gate, _peer) = blackchpok_make();
        gate.deadline = std::time::Instant::now();
        assert_eq!(gate.blackchpok_step(), Err(E::Timeout));
        assert_eq!(gate.blackchpok_step(), Err(E::Closed));
        let (mut gate, _peer) = blackchpok_make();
        gate.wire_limit = 1;
        assert_eq!(gate.blackchpok_step(), Ok(false));
        assert_eq!(gate.sent, 1);
        assert_eq!(gate.blackchpok_step(), Err(E::Capacity));
        assert!(gate.channel.is_none());
        assert_eq!(gate.blackchpok_step(), Err(E::Closed));
    }

    #[test]
    fn blackchpok_tls_gate_rejects_wrong_pin_over_loopback() {
        use BlackChpokHandshakeError as E;
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, _) = blackchpok_ephemeral_identity();
        let (_, wrong_pin) = blackchpok_ephemeral_identity();
        let (client_io, server_io) = blackchpok_loopback_pair();
        let mut client = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key), wrong_pin.clone(), false)),
            client_io, wrong_pin).unwrap();
        let mut server = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            server_io, client_pin).unwrap();
        let mut rejected = false;
        for _ in 0..10_000 {
            match client.blackchpok_step() {
                Err(E::Rejected) => { rejected = true; break; }
                Ok(false) => {}
                other => panic!("unexpected client state: {other:?}"),
            }
            assert!(!server.blackchpok_step().unwrap());
            std::thread::yield_now();
        }
        assert!(rejected);
        assert!(client.channel.is_none());
        assert_eq!(client.blackchpok_step(), Err(E::Closed));
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-HANDSHAKE-POOL; STATE=IMPLEMENTED_UNVERIFIED
    // Private review-only admission owner. Enforce limits before invoking
    // the connection factory. No packet-derived identity, per-IP state or
    // authentication bypass. One owner for all pending handshakes in a lane.
    const BLACKCHPOK_HANDSHAKE_POOL_MAX: usize = 16;
    const BLACKCHPOK_HANDSHAKE_START_MAX: usize = 8;
    const BLACKCHPOK_HANDSHAKE_START_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum BlackChpokHandshakePoolError {
        Limits,
        Capacity,
        Rate,
        Clock,
        HandleExhausted,
        Unknown,
        NotReady,
        Gate(BlackChpokHandshakeError),
    }

    struct BlackChpokHandshakePool<R> {
        gates: std::collections::BTreeMap<u64, BlackChpokHandshakeGate<R>>,
        starts: std::collections::VecDeque<std::time::Instant>,
        limit: usize,
        start_limit: usize,
        last_admission: Option<std::time::Instant>,
        next_handle: u64,
    }

    impl<R: Read + Write> BlackChpokHandshakePool<R> {
        fn blackchpok_new(limit: usize, start_limit: usize) -> Result<Self, BlackChpokHandshakePoolError> {
            if limit == 0 || limit > BLACKCHPOK_HANDSHAKE_POOL_MAX
                || start_limit == 0 || start_limit > BLACKCHPOK_HANDSHAKE_START_MAX {
                return Err(BlackChpokHandshakePoolError::Limits);
            }
            Ok(Self { gates: std::collections::BTreeMap::new(),
                starts: std::collections::VecDeque::new(), limit, start_limit,
                last_admission: None, next_handle: 1 })
        }

        fn blackchpok_admit(&mut self, factory: impl FnOnce() -> Result<BlackChpokHandshakeGate<R>, BlackChpokHandshakeError>)
            -> Result<u64, BlackChpokHandshakePoolError> {
            self.blackchpok_admit_at(std::time::Instant::now(), factory)
        }

        // Trusted private clock input; never decoded from the connection.
        // Reserve a start credit before constructing TLS state. Failed
        // factories consume it too; cancellation does not refund credits.
        fn blackchpok_admit_at(&mut self, now: std::time::Instant,
            factory: impl FnOnce() -> Result<BlackChpokHandshakeGate<R>, BlackChpokHandshakeError>)
            -> Result<u64, BlackChpokHandshakePoolError> {
            use BlackChpokHandshakePoolError as E;
            if self.last_admission.is_some_and(|last| now < last) { return Err(E::Clock); }
            self.last_admission = Some(now);
            while self.starts.front().is_some_and(|start|
                now.duration_since(*start) >= BLACKCHPOK_HANDSHAKE_START_WINDOW) {
                self.starts.pop_front();
            }
            if self.gates.len() >= self.limit { return Err(E::Capacity); }
            if self.starts.len() >= self.start_limit { return Err(E::Rate); }
            let next = self.next_handle.checked_add(1).ok_or(E::HandleExhausted)?;
            let deadline = now.checked_add(BLACKCHPOK_HANDSHAKE_TIMEOUT)
                .ok_or(E::Gate(BlackChpokHandshakeError::Timeout))?;
            self.starts.push_back(now);
            let mut gate = factory().map_err(E::Gate)?;
            // Construction time counts against the same absolute deadline.
            gate.deadline = gate.deadline.min(deadline);
            gate.blackchpok_check_deadline().map_err(E::Gate)?;
            let handle = self.next_handle;
            self.next_handle = next;
            self.gates.insert(handle, gate);
            Ok(handle)
        }

        fn blackchpok_count(&self) -> usize { self.gates.len() }

        fn blackchpok_cancel(&mut self, handle: u64) -> bool {
            self.gates.remove(&handle).is_some()
        }

        fn blackchpok_next_deadline(&self) -> Option<std::time::Instant> {
            self.gates.values().map(|gate| gate.deadline).min()
        }

        // The event loop calls this even when no socket becomes ready.
        // Return bounded local handles for deregistration. A completed
        // but not yet transferred handshake still occupies its slot.
        fn blackchpok_expire(&mut self) -> Vec<u64> {
            self.blackchpok_expire_at(std::time::Instant::now())
        }

        fn blackchpok_expire_at(&mut self, now: std::time::Instant) -> Vec<u64> {
            let expired: Vec<_> = self.gates.iter().filter_map(|(handle, gate)|
                (now >= gate.deadline).then_some(*handle)).collect();
            for handle in &expired { self.gates.remove(handle); }
            expired
        }

        // A readiness callback services one gate exactly once. Failure
        // drops that gate and socket, never resets the shared start quota.
        fn blackchpok_step(&mut self, handle: u64) -> Result<bool, BlackChpokHandshakePoolError> {
            self.blackchpok_step_ready(handle, true, true)
        }

        fn blackchpok_step_ready(&mut self, handle: u64, readable: bool, writable: bool)
            -> Result<bool, BlackChpokHandshakePoolError> {
            use BlackChpokHandshakePoolError as E;
            let result = self.gates.get_mut(&handle).ok_or(E::Unknown)?
                .blackchpok_step_ready(readable, writable);
            if result.is_err() { self.gates.remove(&handle); }
            result.map_err(E::Gate)
        }

        fn blackchpok_take_authenticated(&mut self, handle: u64)
            -> Result<(rustls::Connection, R), BlackChpokHandshakePoolError> {
            use BlackChpokHandshakePoolError as E;
            let gate = self.gates.get(&handle).ok_or(E::Unknown)?;
            if let Err(error) = gate.blackchpok_check_deadline() {
                self.gates.remove(&handle);
                return Err(E::Gate(error));
            }
            if !gate.ready { return Err(E::NotReady); }
            self.gates.remove(&handle).ok_or(E::Unknown)?
                .blackchpok_take_authenticated().map_err(E::Gate)
        }
    }

    #[test]
    fn blackchpok_tls_pool_refuses_excess_starts_before_factory_and_retains_failed_attempts() {
        use BlackChpokHandshakePoolError as E;
        use BlackChpokHandshakeError as H;
        let mut pool = BlackChpokHandshakePool::<std::net::TcpStream>::blackchpok_new(2, 2).unwrap();
        let now = std::time::Instant::now();
        let calls = std::cell::Cell::new(0);
        let factory = || {
            calls.set(calls.get() + 1);
            Err(H::Rejected)
        };
        for _ in 0..2 {
            assert_eq!(pool.blackchpok_admit_at(now, factory), Err(E::Gate(H::Rejected)));
        }
        for _ in 0..100_000 {
            assert_eq!(pool.blackchpok_admit_at(now, factory), Err(E::Rate));
        }
        assert_eq!(calls.get(), 2);
        assert_eq!(pool.blackchpok_count(), 0);
        assert_eq!(pool.starts.len(), 2);
        let later = now + std::time::Duration::from_millis(999);
        assert_eq!(pool.blackchpok_admit_at(later, factory), Err(E::Rate));
        assert_eq!(pool.blackchpok_admit_at(now, factory), Err(E::Clock));
        assert_eq!(pool.blackchpok_admit_at(now + std::time::Duration::from_secs(1), factory),
            Err(E::Gate(H::Rejected)));
        assert_eq!(calls.get(), 3);
        assert_eq!(pool.starts.len(), 1);
    }

    #[test]
    fn blackchpok_tls_pool_capacity_expiry_and_cancel_preserve_start_quota() {
        use BlackChpokHandshakePoolError as E;
        let (key, _) = blackchpok_ephemeral_identity();
        let (_, pin) = blackchpok_ephemeral_identity();
        let mut peers = Vec::new();
        let mut factory = || {
            let (io, peer) = blackchpok_loopback_pair();
            peers.push(peer);
            BlackChpokHandshakeGate::blackchpok_new(rustls::Connection::Client(
                blackchpok_client(Some(key.clone()), pin.clone(), false)), io, pin.clone())
        };
        let mut pool = BlackChpokHandshakePool::blackchpok_new(2, 3).unwrap();
        let now = std::time::Instant::now();
        let a = pool.blackchpok_admit_at(now, &mut factory).unwrap();
        let b = pool.blackchpok_admit_at(now, &mut factory).unwrap();
        assert_ne!(a, b);
        assert_eq!(pool.blackchpok_count(), 2);
        assert_eq!(pool.blackchpok_admit_at(now, &mut factory), Err(E::Capacity));
        assert!(matches!(pool.blackchpok_take_authenticated(a), Err(E::NotReady)));
        assert_eq!(pool.blackchpok_count(), 2);
        assert!(pool.blackchpok_cancel(a));
        let c = pool.blackchpok_admit_at(now, &mut factory).unwrap();
        assert!(c > b);
        assert!(pool.blackchpok_cancel(b));
        assert_eq!(pool.blackchpok_admit_at(now, &mut factory), Err(E::Rate));
        drop(factory);
        assert_eq!(peers.len(), 3);
        let deadline = pool.blackchpok_next_deadline().unwrap();
        assert!(pool.blackchpok_expire_at(deadline - std::time::Duration::from_millis(1)).is_empty());
        assert_eq!(pool.blackchpok_expire_at(deadline), vec![c]);
        assert_eq!(pool.blackchpok_count(), 0);
        assert_eq!(pool.blackchpok_step(c), Err(E::Unknown));
        assert_eq!(pool.blackchpok_next_deadline(), None);
        assert_eq!(pool.starts.len(), 3);
    }

    #[test]
    fn blackchpok_tls_pool_transfers_only_completed_mutual_handshakes_once() {
        use BlackChpokHandshakePoolError as E;
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let (client_io, server_io) = blackchpok_loopback_pair();
        let mut pool = BlackChpokHandshakePool::blackchpok_new(2, 2).unwrap();
        let client = pool.blackchpok_admit(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key), server_pin.clone(), false)),
            client_io, server_pin)).unwrap();
        let server = pool.blackchpok_admit(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            server_io, client_pin)).unwrap();
        assert!(matches!(pool.blackchpok_take_authenticated(client), Err(E::NotReady)));
        let mut completed = false;
        for _ in 0..10_000 {
            let a = pool.blackchpok_step(client).unwrap();
            let b = pool.blackchpok_step(server).unwrap();
            if a && b { completed = true; break; }
            std::thread::yield_now();
        }
        assert!(completed);
        assert!(pool.blackchpok_expire().is_empty());
        assert_eq!(pool.blackchpok_count(), 2);
        let (client_conn, _client_io) = pool.blackchpok_take_authenticated(client).unwrap();
        let (server_conn, _server_io) = pool.blackchpok_take_authenticated(server).unwrap();
        assert!(!client_conn.is_handshaking() && !server_conn.is_handshaking());
        assert_eq!(client_conn.alpn_protocol(), Some(BLACKCHPOK_ALPN));
        assert_eq!(server_conn.alpn_protocol(), Some(BLACKCHPOK_ALPN));
        assert!(matches!(pool.blackchpok_take_authenticated(client), Err(E::Unknown)));
        assert_eq!(pool.blackchpok_count(), 0);
        assert_eq!(pool.blackchpok_next_deadline(), None);
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-CHANNEL; STATE=IMPLEMENTED_UNVERIFIED
    // Private TCP loopback prototype of the adapter required by Phase
    // Transport. Read/Write/flush only access TLS buffers, not the socket.
    // A separate trusted event loop must service wire readiness and enforce
    // application deadlines. No new wire format or cryptographic primitive.
    impl BlackChpokHandshakePool<std::net::TcpStream> {
        // The only constructor path uses the completed, policy-checked
        // handshake. Set a smaller outgoing buffer before application I/O.
        fn blackchpok_take_channel(&mut self, handle: u64)
            -> Result<BlackChpokTlsChannel, BlackChpokHandshakePoolError> {
            let pin = self.gates.get(&handle).and_then(|gate| gate.pin.clone());
            let (mut conn, io) = self.blackchpok_take_authenticated(handle)?;
            conn.set_buffer_limit(Some(BLACKCHPOK_TLS_CHANNEL_BUFFER));
            Ok(BlackChpokTlsChannel { channel: Some((conn, io)), pin })
        }
    }

    fn blackchpok_channel_pair() -> (BlackChpokTlsChannel, BlackChpokTlsChannel) {
        let (client, server, _) = blackchpok_channel_pair_with_source();
        (client, server)
    }

    fn blackchpok_channel_pair_with_source() -> (BlackChpokTlsChannel, BlackChpokTlsChannel, [u8;48]) {
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        blackchpok_channel_pair_with_keys(client_key, client_pin, server_key, server_pin)
    }

    fn blackchpok_channel_pair_with_keys(client_key: Arc<CertifiedKey>, client_pin: Vec<u8>,
        server_key: Arc<CertifiedKey>, server_pin: Vec<u8>) -> (BlackChpokTlsChannel, BlackChpokTlsChannel, [u8;48]) {
        let source = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384, &server_pin)
            .as_ref().try_into().expect("SHA-384 length");
        let (client_io, server_io) = blackchpok_loopback_pair();
        let mut pool = BlackChpokHandshakePool::blackchpok_new(2, 2).unwrap();
        let client = pool.blackchpok_admit(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key), server_pin.clone(), false)),
            client_io, server_pin)).unwrap();
        let server = pool.blackchpok_admit(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            server_io, client_pin)).unwrap();
        assert!(matches!(pool.blackchpok_take_channel(client), Err(BlackChpokHandshakePoolError::NotReady)));
        for _ in 0..10_000 {
            let a = pool.blackchpok_step(client).unwrap();
            let b = pool.blackchpok_step(server).unwrap();
            if a && b {
                return (pool.blackchpok_take_channel(client).unwrap(),
                    pool.blackchpok_take_channel(server).unwrap(), source);
            }
            std::thread::yield_now();
        }
        panic!("Loopback handshake did not complete");
    }

    #[test]
    fn blackchpok_tls_discovery_hint_does_not_provision_trust() {
        use aws_lc_rs::{digest::{digest, SHA384}, signature::KeyPair};
        use blackchpok_crypto::blackchpok_discovery_hint::{
            blackchpok_discovery_message, BlackChpokDiscoveryTable, BlackChpokDiscoveryError,
            BlackChpokDiscoveryRole, BLACKCHPOK_DISCOVERY_WIRE_BYTES,
        };
        // Separate ephemeral Discovery key, not either TLS transport key.
        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public: [u8;blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES] =
            key.public_key().as_ref().try_into().unwrap();
        let pin: [u8;48] = digest(&SHA384, &public).as_ref().try_into().unwrap();
        let network = [7;48];
        let mut wire = blackchpok_discovery_message(network, pin, BlackChpokDiscoveryRole::LightNode, 100).unwrap();
        let signature = blackchpok_testnet_sign(&key, &wire);
        wire.extend_from_slice(&signature);
        assert_eq!(wire.len(), BLACKCHPOK_DISCOVERY_WIRE_BYTES);
        let (client, server) = blackchpok_channel_pair();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut client = BlackChpokReviewTlsIo { channel: client, deadline };
        let mut server = BlackChpokReviewTlsIo { channel: server, deadline };
        let mut received = vec![0; BLACKCHPOK_DISCOVERY_WIRE_BYTES];
        std::thread::scope(|scope| {
            let send = scope.spawn(move || {
                server.write_all(&wire).unwrap();
                server.flush().unwrap();
            });
            client.read_exact(&mut received).unwrap();
            send.join().unwrap();
        });
        let mut table = BlackChpokDiscoveryTable::blackchpok_new(network, 4, 100).unwrap();
        // Even a mutually authenticated transport cannot supply new trust.
        assert_eq!(table.blackchpok_admit(100, [9;48], &public, &received),
            Err(BlackChpokDiscoveryError::Authority));
        let hint = table.blackchpok_admit(100, pin, &public, &received).unwrap();
        assert_eq!(table.blackchpok_candidates(100, BlackChpokDiscoveryRole::LightNode).unwrap(), vec![hint]);
        assert!(table.blackchpok_candidates(220, BlackChpokDiscoveryRole::LightNode).unwrap().is_empty());
    }

    #[test]
    fn blackchpok_tls_discovery_exchange_reserves_independent_source_budget() {
        use aws_lc_rs::{digest::{digest, SHA384}, signature::KeyPair};
        use blackchpok_crypto::blackchpok_discovery_hint::{
            blackchpok_discovery_message, blackchpok_exchange_encode, BlackChpokDiscoveryExchange,
            BlackChpokDiscoveryTarget, BlackChpokDiscoveryRole as R, BlackChpokDiscoveryError as E,
        };
        let network = [7;48];
        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public: [u8;blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES] =
            key.public_key().as_ref().try_into().unwrap();
        let pin = digest(&SHA384, &public).as_ref().try_into().unwrap();
        let mut wire = blackchpok_discovery_message(network, pin, R::LightNode, 100).unwrap();
        let signature = blackchpok_testnet_sign(&key, &wire);
        wire.extend_from_slice(&signature);
        let batch = blackchpok_exchange_encode(network, &[(&public, &wire)]).unwrap();
        let (client_a, _, source_a) = blackchpok_channel_pair_with_source();
        drop(client_a);
        let (client, server, source_b) = blackchpok_channel_pair_with_source();
        assert_ne!(source_a, source_b);
        // These source pins come from the local fixture's provisioned TLS
        // public keys, not from a packet. Check the completed peer identity.
        let authenticated: [u8;48] = digest(&SHA384, client.channel.as_ref().unwrap().0
            .peer_certificates().unwrap()[0].as_ref()).as_ref().try_into().unwrap();
        assert_eq!(authenticated, source_b);
        let mut exchange = BlackChpokDiscoveryExchange::blackchpok_new(network,
            &[source_a, source_b], &[BlackChpokDiscoveryTarget { pin, role: R::LightNode }], 100).unwrap();
        for _ in 0..2 {
            assert_eq!(exchange.blackchpok_receive(100, source_a, &[]), Err(E::Layout));
        }
        assert_eq!(exchange.blackchpok_receive(100, source_a, &batch), Err(E::Budget));
        assert_eq!(exchange.blackchpok_next_source(100), Ok(Some(source_b)));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut client = BlackChpokReviewTlsIo { channel: client, deadline };
        let mut server = BlackChpokReviewTlsIo { channel: server, deadline };
        let mut received = vec![0; batch.len()];
        std::thread::scope(|scope| {
            let send = scope.spawn(move || {
                server.write_all(&batch).unwrap();
                server.flush().unwrap();
            });
            client.read_exact(&mut received).unwrap();
            send.join().unwrap();
        });
        let outcomes = exchange.blackchpok_receive(100, authenticated, &received).unwrap();
        let hint = outcomes[0].unwrap();
        assert_eq!(exchange.blackchpok_candidates(100, R::LightNode).unwrap(), vec![hint]);
        assert!(exchange.blackchpok_candidates(220, R::LightNode).unwrap().is_empty());
    }

    // Review-only direct bootstrap. Literal loopback endpoints and exact
    // independently provisioned SPKI bytes; no DNS/HTTP/GitHub lookup.
    // Every candidate is attempted at most once within one absolute deadline.
    fn blackchpok_bootstrap_gate(mut gate: BlackChpokHandshakeGate<std::net::TcpStream>,
        deadline: std::time::Instant) -> std::io::Result<BlackChpokReviewTlsIo> {
        gate.deadline = gate.deadline.min(deadline);
        while !gate.blackchpok_step().map_err(|_| std::io::ErrorKind::PermissionDenied)? {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let (mut conn, io) = gate.blackchpok_take_authenticated().map_err(|_| std::io::ErrorKind::PermissionDenied)?;
        conn.set_buffer_limit(Some(BLACKCHPOK_TLS_CHANNEL_BUFFER));
        Ok(BlackChpokReviewTlsIo { channel: BlackChpokTlsChannel { channel: Some((conn, io)), pin: None }, deadline })
    }

    enum BlackChpokBootstrapRoute {
        Configured(std::net::SocketAddr),
        Offered(blackchpok_crypto::blackchpok_discovery_hint::BlackChpokEndpointGrant,
            blackchpok_crypto::blackchpok_discovery_hint::BlackChpokOwnerRouteApproval),
    }

    fn blackchpok_bootstrap_connect(key: Arc<CertifiedKey>,
        contacts: Vec<(BlackChpokBootstrapRoute, Vec<u8>)>, deadline: std::time::Instant,
        now: impl Fn() -> u64, policy: &blackchpok_crypto::blackchpok_discovery_hint::BlackChpokOwnerPolicy,
        floor: blackchpok_crypto::blackchpok_discovery_hint::BlackChpokOwnerPolicyFloor) -> std::io::Result<(usize, BlackChpokReviewTlsIo)> {
        use std::{io::ErrorKind as K, net::SocketAddr, time::{Duration, Instant}};
        use BlackChpokBootstrapRoute as R;
        let canonical = |addr: &SocketAddr| addr.ip().is_loopback() && addr.port() != 0
            && match addr { SocketAddr::V4(_) => true, SocketAddr::V6(a) => a.scope_id() == 0 && a.flowinfo() == 0 };
        if contacts.is_empty() || contacts.len() > 8
            || contacts.iter().any(|(route, pin)| {
                pin.is_empty() || pin.len() > BLACKCHPOK_HANDSHAKE_PIN_MAX
                    || matches!(route, R::Configured(addr) if !canonical(addr))
            }) {
            return Err(K::InvalidInput.into());
        }
        for (index, (_, pin)) in contacts.iter().enumerate() {
            if contacts[..index].iter().any(|(_, previous_pin)| previous_pin == pin) {
                return Err(K::InvalidInput.into());
            }
        }
        let mut attempted = Vec::with_capacity(contacts.len());
        for (index, (route, pin)) in contacts.into_iter().enumerate() {
            let remaining = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(K::TimedOut)?;
            let attempt = (Instant::now() + remaining.min(Duration::from_secs(5))).min(deadline);
            let address = match route {
                R::Configured(addr) => addr,
                R::Offered(grant, approval) => {
                    // Consume the exact destination capability immediately
                    // before this actual dial, not when building the list.
                    let target = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384, &pin)
                        .as_ref().try_into().expect("SHA-384 length");
                    grant.blackchpok_take(now(), target, floor, &approval, policy).map_err(|_| K::PermissionDenied)?
                }
            };
            if !canonical(&address) || attempted.contains(&address) { return Err(K::InvalidInput.into()); }
            attempted.push(address);
            let result = (|| -> std::io::Result<BlackChpokReviewTlsIo> {
                let remaining = attempt.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(K::TimedOut)?;
                let stream = std::net::TcpStream::connect_timeout(&address, remaining)?;
                stream.set_nodelay(true)?;
                stream.set_nonblocking(true)?;
                let gate = BlackChpokHandshakeGate::blackchpok_new(
                    rustls::Connection::Client(blackchpok_client(Some(key.clone()), pin.clone(), false)),
                    stream, pin).map_err(|_| K::PermissionDenied)?;
                let mut channel = blackchpok_bootstrap_gate(gate, attempt)?;
                let mut ready = [0;1];
                channel.read_exact(&mut ready)?;
                if ready != [1] { return Err(K::InvalidData.into()); }
                channel.deadline = deadline;
                Ok(channel)
            })();
            if let Ok(channel) = result { return Ok((index, channel)); }
        }
        Err(K::NotConnected.into())
    }

    fn blackchpok_bootstrap_accept(listener: &std::net::TcpListener, deadline: std::time::Instant)
        -> std::io::Result<std::net::TcpStream> {
        use std::io::ErrorKind as K;
        listener.set_nonblocking(true)?;
        loop {
            if std::time::Instant::now() >= deadline { return Err(K::TimedOut.into()); }
            match listener.accept() {
                Ok((stream, remote)) if remote.ip().is_loopback() => {
                    stream.set_nodelay(true)?;
                    stream.set_nonblocking(true)?;
                    return Ok(stream);
                }
                Ok(_) => return Err(K::PermissionDenied.into()),
                Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) =>
                    std::thread::sleep(std::time::Duration::from_millis(1)),
                Err(error) => return Err(error),
            }
        }
    }

    fn blackchpok_discovered_exchange<T>(network: [u8;48], role: blackchpok_crypto::blackchpok_discovery_hint::BlackChpokDiscoveryRole,
        serve: impl FnOnce(&mut BlackChpokReviewTlsIo) + Send,
        fetch: impl FnOnce(&mut BlackChpokReviewTlsIo) -> T) -> T {
        use aws_lc_rs::{digest::{digest, SHA384}, rand::{SecureRandom, SystemRandom}, signature::KeyPair};
        use blackchpok_crypto::blackchpok_discovery_hint::{
            BlackChpokEndpointChallenge, BlackChpokEndpointScope, BlackChpokOwnerRoute,
            BlackChpokOwnerRouteApproval, blackchpok_owner_route_message, BlackChpokOwnerPolicy,
            BlackChpokOwnerPolicyFloor, BlackChpokOwnerPolicyTrust, blackchpok_owner_policy_message,
            blackchpok_endpoint_message, BLACKCHPOK_ENDPOINT_WIRE_BYTES,
            blackchpok_discovery_message, blackchpok_exchange_encode,
            BlackChpokDiscoveryTarget,BlackChpokRoleDiscovery,BLACKCHPOK_LOOKUP_BYTES,
            blackchpok_read_lookup_response,blackchpok_write_lookup_response,
        };
        use std::{net::{Ipv4Addr, TcpListener}, time::{Instant, Duration}};
        let (consumer_key, consumer_pin) = blackchpok_ephemeral_identity();
        let (source_key, source_pin) = blackchpok_ephemeral_identity();
        let (target_key, target_pin) = blackchpok_ephemeral_identity();
        let (upstream_key,upstream_pin)=blackchpok_ephemeral_identity();
        let (_, failed_pin) = blackchpok_ephemeral_identity();
        let publisher = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public: [u8;blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES] =
            publisher.public_key().as_ref().try_into().unwrap();
        let hash = |bytes: &[u8]| -> [u8;48] { digest(&SHA384, bytes).as_ref().try_into().unwrap() };
        let target = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let failed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let target_addr = target.local_addr().unwrap();
        let failed_addr = failed.local_addr().unwrap();
        let source_identity = hash(&source_pin);
        let (client, server, _) = blackchpok_channel_pair_with_keys(
            consumer_key.clone(), consumer_pin.clone(), source_key.clone(), source_pin.clone());
        let authenticated_source = hash(client.channel.as_ref().unwrap().0.peer_certificates().unwrap()[0].as_ref());
        assert_eq!(authenticated_source, source_identity);
        let recipient = hash(server.channel.as_ref().unwrap().0.peer_certificates().unwrap()[0].as_ref());
        assert_eq!(recipient, hash(&consumer_pin));
        let mut nonce = [0;32];
        SystemRandom::new().fill(&mut nonce).unwrap();
        let scope = BlackChpokEndpointScope { network, recipient,
            transport: hash(&target_pin), publisher: hash(&public),
            role, challenge: nonce };
        let origin = Instant::now();
        let now = || 100 + origin.elapsed().as_secs();
        let challenge = BlackChpokEndpointChallenge::blackchpok_new(scope, now()).unwrap();
        let deadline = origin + Duration::from_secs(45);
        let mut client = BlackChpokReviewTlsIo { channel: client, deadline };
        let mut server = BlackChpokReviewTlsIo { channel: server, deadline };
        let mut hint = blackchpok_discovery_message(network, scope.publisher, role, now()).unwrap();
        let signature = blackchpok_testnet_sign(&publisher, &hint);
        hint.extend_from_slice(&signature);
        let batch = blackchpok_exchange_encode(network, &[(&public, &hint)]).unwrap();
        // Fixed single-record fixture. Never allocate from a peer-declared length.
        let batch_len=batch.len();
        use blackchpok_crypto::blackchpok_discovery_hint::BlackChpokDiscoveryRole as DiscoveryRole;
        let (local_role,relay_role)=match role{
            DiscoveryRole::Chain=>(DiscoveryRole::LightNode,DiscoveryRole::Ide),
            DiscoveryRole::LightNode=>(DiscoveryRole::Ide,DiscoveryRole::Chain),
            DiscoveryRole::Ide=>(DiscoveryRole::Chain,DiscoveryRole::LightNode),
        };
        let mut exchange = BlackChpokRoleDiscovery::blackchpok_new(network,local_role,recipient,
            hash(b"synthetic local discovery identity"),&[source_identity],
            &[BlackChpokDiscoveryTarget { pin: scope.publisher, role }], now()).unwrap();
        use blackchpok_crypto::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit};
        let discovery_gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:blackchpok_crypto::blackchpok_discovery_hint::BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        discovery_gate.blackchpok_configure_optional(true).unwrap();
        let upstream_identity=hash(&upstream_pin);
        let (up_client,up_server,_)=blackchpok_channel_pair_with_keys(source_key,source_pin,upstream_key,upstream_pin);
        let actual_upstream=hash(up_client.channel.as_ref().unwrap().0.peer_certificates().unwrap()[0].as_ref());
        assert_eq!(actual_upstream,upstream_identity);
        let mut up_client=BlackChpokReviewTlsIo{channel:up_client,deadline};
        let mut up_server=BlackChpokReviewTlsIo{channel:up_server,deadline};
        let mut retained=BlackChpokRoleDiscovery::blackchpok_new(network,relay_role,source_identity,
            hash(b"synthetic relay discovery identity"),&[upstream_identity],
            &[BlackChpokDiscoveryTarget{pin:scope.publisher,role}],now()).unwrap();
        let relay_stop=std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|threads|{
            let upstream=threads.spawn(move||{
                up_server.write_all(&batch).unwrap();up_server.flush().unwrap();
            });
            let received=retained.blackchpok_bootstrap(&now,&relay_stop,&discovery_gate,|pin,out|{
                assert_eq!(pin,actual_upstream);up_client.read_exact(&mut out[..batch_len])?;
                Ok((actual_upstream,batch_len))
            }).unwrap().unwrap();
            assert_eq!(received.len(),1);assert!(received[0].is_ok());
            upstream.join().unwrap();
        });
        drop(up_client);
        let stopped=std::sync::atomic::AtomicBool::new(false);
        let serving_gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:blackchpok_crypto::blackchpok_discovery_hint::BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        serving_gate.blackchpok_configure_optional(true).unwrap();
        let relay_gate=&serving_gate;
        let expected_recipient=hash(&consumer_pin);
        let mut offer = vec![0;BLACKCHPOK_ENDPOINT_WIRE_BYTES];
        std::thread::scope(|threads| {
            let relay = threads.spawn(move || {
                let mut request=[0;BLACKCHPOK_LOOKUP_BYTES];
                server.read_exact(&mut request).unwrap();
                retained.blackchpok_serve_lookup(now(),&relay_stop,expected_recipient,recipient,&request,relay_gate,|body|{
                    let reply=body.unwrap();
                    assert_eq!(reply.len(),batch_len);
                    assert_eq!(relay_gate.blackchpok_snapshot().unwrap().optional.slots,1);
                    blackchpok_write_lookup_response(&mut server,Some(reply))
                }).unwrap();
                let mut received = [0;32];
                server.read_exact(&mut received).unwrap();
                let mut wire = blackchpok_endpoint_message(BlackChpokEndpointScope { challenge: received, ..scope },
                    now(), target_addr).unwrap();
                let signature = blackchpok_testnet_sign(&publisher, &wire);
                wire.extend_from_slice(&signature);
                server.write_all(&wire).unwrap();
                server.flush().unwrap();
            });
            let tick=exchange.blackchpok_tick(&now,&stopped,&discovery_gate,|pin,query,buffer|{
                assert_eq!(pin,authenticated_source);
                client.write_all(query)?;client.flush()?;
                let len=blackchpok_read_lookup_response(&mut client,buffer)?;
                Ok((authenticated_source,len))
            }).unwrap().unwrap();
            assert_eq!((tick.local_role,tick.target_role),(local_role,role));
            let result=tick.report;
            assert_eq!(discovery_gate.blackchpok_snapshot().unwrap().optional.slots,0);
            assert_eq!((result.attempted,result.failed),(1,0));
            let admitted=result.exact.unwrap();
            assert_eq!(exchange.blackchpok_candidates(now(), role).unwrap(), vec![admitted]);
            // No address offer is requested before the pinned PEX hint passes.
            client.write_all(&nonce).unwrap();
            client.flush().unwrap();
            client.read_exact(&mut offer).unwrap();
            relay.join().unwrap();
        });
        let grant = challenge.blackchpok_accept(now(), &public, &offer).unwrap();
        drop(client);
        // Synthetic independent owner and approval device only. In a real
        // cabinet both signatures come from separately enrolled credentials.
        let owner = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let device = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let owner_public: [u8;blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES] =
            owner.public_key().as_ref().try_into().unwrap();
        let device_public: [u8;blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES] =
            device.public_key().as_ref().try_into().unwrap();
        let route = BlackChpokOwnerRoute { network, transport: scope.transport, publisher: scope.publisher,
            role, endpoint: target_addr, revision: 1 };
        let message = blackchpok_owner_route_message(route).unwrap();
        let approval = BlackChpokOwnerRouteApproval::blackchpok_verify(route, 1,
            &owner_public, hash(&owner_public), &device_public, hash(&device_public),
            &blackchpok_testnet_sign(&owner, &message), &blackchpok_testnet_sign(&device, &message)).unwrap();
        let trust = BlackChpokOwnerPolicyTrust { network, owner: &owner_public, owner_pin: hash(&owner_public),
            device: &device_public, device_pin: hash(&device_public) };
        let mut policy_bytes = blackchpok_owner_policy_message(&trust, 1, [0;48], &[route]).unwrap();
        let os = blackchpok_testnet_sign(&owner, &policy_bytes);
        let ds = blackchpok_testnet_sign(&device, &policy_bytes);
        policy_bytes.extend_from_slice(&os);
        policy_bytes.extend_from_slice(&ds);
        let floor = BlackChpokOwnerPolicyFloor { revision: 1, digest: hash(&policy_bytes) };
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_owner_policy_store::BlackChpokOwnerPolicyStore;
        let policy_root = BlackChpokPinTestDir::blackchpok_new();
        let stored = BlackChpokOwnerPolicyStore::blackchpok_publish(&policy_root.0, &trust, None, floor, &policy_bytes).unwrap();
        drop(stored);
        let stored = BlackChpokOwnerPolicyStore::blackchpok_open(&policy_root.0, &trust, floor).unwrap();
        let policy: &BlackChpokOwnerPolicy = stored.blackchpok_policy();
        // First approved route deliberately disconnects during handshake;
        // the next route is the one-use signed offer for the exact target pin.
        use BlackChpokBootstrapRoute as R;
        assert!(matches!(blackchpok_bootstrap_connect(consumer_key.clone(), Vec::new(), deadline, now, policy, floor),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput));
        assert!(matches!(blackchpok_bootstrap_connect(consumer_key.clone(),
            vec![(R::Configured("192.0.2.1:1234".parse().unwrap()), failed_pin.clone())], deadline, now, policy, floor),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput));
        let contacts = vec![(R::Configured(failed_addr), failed_pin), (R::Offered(grant, approval), target_pin.clone())];
        std::thread::scope(|threads| {
            let unavailable = threads.spawn(move || {
                drop(blackchpok_bootstrap_accept(&failed, deadline).unwrap());
            });
            let source = threads.spawn(move || {
                let stream = blackchpok_bootstrap_accept(&target, deadline).unwrap();
                let gate = BlackChpokHandshakeGate::blackchpok_new(
                    rustls::Connection::Server(blackchpok_server(target_key, consumer_pin.clone())),
                    stream, consumer_pin).unwrap();
                let mut channel = blackchpok_bootstrap_gate(gate, deadline).unwrap();
                channel.write_all(&[1]).unwrap();
                channel.flush().unwrap();
                serve(&mut channel);
            });
            let (index, mut channel) = blackchpok_bootstrap_connect(consumer_key, contacts, deadline, now, policy, floor).unwrap();
            assert_eq!(index, 1);
            let result = fetch(&mut channel);
            drop(channel);
            unavailable.join().unwrap();
            source.join().unwrap();
            result
        })
    }

    #[test]
    fn blackchpok_tls_recipient_offer_direct_bootstrap_without_site() {
        use blackchpok_crypto::blackchpok_discovery_hint::BlackChpokDiscoveryRole as R;
        let result = blackchpok_discovered_exchange([7;48], R::LightNode, |channel| {
            let mut request = [0;4];
            channel.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"head");
            channel.write_all(b"okay").unwrap();
            channel.flush().unwrap();
        }, |channel| {
            channel.write_all(b"head").unwrap();
            channel.flush().unwrap();
            let mut result = [0;4];
            channel.read_exact(&mut result).unwrap();
            result
        });
        assert_eq!(&result, b"okay");
    }

    #[test]
    fn blackchpok_tls_channel_plaintext_api_does_not_drive_wire() {
        use std::io::ErrorKind as K;
        let (mut client, mut server) = blackchpok_channel_pair();
        let input = [0x5a; 4096];
        let mut out = [0u8; 4096];
        assert_eq!(server.read(&mut out).unwrap_err().kind(), K::WouldBlock);
        assert_eq!(client.write(&input).unwrap(), BLACKCHPOK_TLS_CHANNEL_STEP);
        assert!(client.blackchpok_wants_wire_write());
        assert_eq!(client.write(&input).unwrap_err().kind(), K::WouldBlock);
        assert_eq!(client.flush().unwrap_err().kind(), K::WouldBlock);
        assert_eq!(server.read(&mut out).unwrap_err().kind(), K::WouldBlock);
        client.blackchpok_service_wire(false, false).unwrap();
        assert!(client.blackchpok_wants_wire_write());
        let mut received = 0;
        for _ in 0..10_000 {
            client.blackchpok_service_wire(false, true).unwrap();
            server.blackchpok_service_wire(true, false).unwrap();
            match server.read(&mut out[received..]) {
                Ok(n) => received += n,
                Err(error) if error.kind() == K::WouldBlock => {}
                Err(error) => panic!("Unexpected channel error: {:?}", error.kind()),
            }
            if received == BLACKCHPOK_TLS_CHANNEL_STEP { break; }
            std::thread::yield_now();
        }
        assert_eq!(received, BLACKCHPOK_TLS_CHANNEL_STEP);
        assert_eq!(&out[..received], &input[..received]);
        assert!(!client.blackchpok_wants_wire_write());
        client.flush().unwrap();
        assert!(!server.blackchpok_is_closed());
    }


    #[test]
    fn blackchpok_tls_code_mesh_exact_disclosure_and_retry() {
        use aws_lc_rs::{digest::{digest,SHA384},signature::KeyPair};
        use blackchpok_crypto::blackchpok_code_mesh::{
            BlackChpokMeshRequest,BlackChpokDisclosure,BlackChpokClassification,BlackChpokMeshAttempt,
            blackchpok_mesh_send,blackchpok_mesh_receive,blackchpok_mesh_result_message};
        let _scenario=BLACKCHPOK_PROCESS_SCENARIO_GATE.lock().unwrap_or_else(|e|e.into_inner());
        let key=||PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let sender=key();let worker=key();let auditor=key();
        let sender_pub:[u8;1952]=sender.public_key().as_ref().try_into().unwrap();
        let worker_pub:[u8;1952]=worker.public_key().as_ref().try_into().unwrap();
        let auditor_pub:[u8;1952]=auditor.public_key().as_ref().try_into().unwrap();
        let body=b"synthetic public task";
        let hash=|b:&[u8]|-> [u8;48]{digest(&SHA384,b).as_ref().try_into().unwrap()};
        let (client_key,client_pin)=blackchpok_ephemeral_identity();
        let (server_key,server_pin)=blackchpok_ephemeral_identity();
        let mut previous=None;let mut attempt=None;let mut stale=None;
        for number in 1..=2{
            let (client,server,recipient)=blackchpok_channel_pair_with_keys(client_key.clone(),client_pin.clone(),server_key.clone(),server_pin.clone());
            let session=client.channel.as_ref().unwrap().0.export_keying_material([0u8;48],b"EXPORTER-BlackChpok-CodeMesh-v1",None).unwrap();
            assert_eq!(session,server.channel.as_ref().unwrap().0.export_keying_material([0u8;48],b"EXPORTER-BlackChpok-CodeMesh-v1",None).unwrap());
            assert_eq!(recipient,hash(&server_pin));assert_ne!(previous,Some(session));previous=Some(session);
            let req=BlackChpokMeshRequest{network:[1;48],job:[2;48],recipient,session,artifact:hash(body),piece:1,attempt:number,revision:1,expires:100,bytes:body.len() as u32};
            let sig=blackchpok_testnet_sign(&sender,&req.blackchpok_message().unwrap());
            let mut send=BlackChpokDisclosure::blackchpok_new(req,BlackChpokClassification::Synthetic,1,sender_pub).unwrap();
            let mut recv=BlackChpokDisclosure::blackchpok_new(req,BlackChpokClassification::Synthetic,1,sender_pub).unwrap();
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(20);
            let mut client=BlackChpokReviewTlsIo{channel:client,deadline};let mut server=BlackChpokReviewTlsIo{channel:server,deadline};
            assert!(blackchpok_mesh_send(&mut client,&mut send,&req,recipient,[0;48],body,2,&sig).is_err());
            std::thread::scope(|threads|{
                let receiver=threads.spawn(||blackchpok_mesh_receive(&mut server,&mut recv,&req,recipient,session,2).unwrap());
                blackchpok_mesh_send(&mut client,&mut send,&req,recipient,session,body,2,&sig).unwrap();
                assert_eq!(receiver.join().unwrap().as_slice(),body);
            });
            assert!(blackchpok_mesh_send(&mut client,&mut send,&req,recipient,session,body,2,&sig).is_err());
            // Synthetic deterministic fixture, not GPU inference. Independent
            // auditor recomputes exact output before signing.
            let output=body.iter().rev().copied().collect::<Vec<_>>();
            let message=blackchpok_mesh_result_message(&req,&output).unwrap();
            let w=blackchpok_testnet_sign(&worker,&message);
            if number==1{
                let mut current=BlackChpokMeshAttempt::blackchpok_new(req,worker_pub,auditor_pub,2).unwrap();
                assert!(current.blackchpok_accept(&req,&output,3,&w,&w).is_err());
                current.blackchpok_fail();attempt=Some(current);stale=Some((req,w));continue;
            }
            let current=attempt.as_mut().unwrap();current.blackchpok_retry(req,worker_pub,3).unwrap();
            let (old,old_sig)=stale.as_ref().unwrap();
            assert!(current.blackchpok_accept(old,&output,4,old_sig,old_sig).is_err());
            assert_eq!(output.iter().rev().copied().collect::<Vec<_>>().as_slice(),body);
            let a=blackchpok_testnet_sign(&auditor,&message);
            assert!(current.blackchpok_accept(&req,b"incorrect",4,&w,&a).is_err());
            current.blackchpok_accept(&req,&output,4,&w,&a).unwrap();
            assert!(current.blackchpok_accept(&req,&output,4,&w,&a).is_err());
        }
    }


    #[test]
    fn blackchpok_tls_mesh_replica_then_independent_dot_audit() {
        use aws_lc_rs::{digest::{digest,SHA384},signature::KeyPair};
        use blackchpok_crypto::{
            blackchpok_code_mesh::{BlackChpokMeshRequest, BlackChpokDisclosure, BlackChpokClassification,
                BlackChpokMeshAttempt, blackchpok_mesh_receive, blackchpok_mesh_dot_body,
                blackchpok_mesh_dot_execute, blackchpok_mesh_dot_audit, blackchpok_mesh_result_message},
            blackchpok_storage_lease::{
                blackchpok_mesh_disclosure_store::BlackChpokMeshDisclosureStore,
                blackchpok_mesh_result_store::{BlackChpokMeshResultStore,BlackChpokMeshResultError},
            },
        };
        let _scenario = BLACKCHPOK_PROCESS_SCENARIO_GATE.lock().unwrap_or_else(|e|e.into_inner());
        let primary_root = BlackChpokPinTestDir::blackchpok_new();
        let replica_root = BlackChpokPinTestDir::blackchpok_new();
        let key = || PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let sender = key(); let worker = key(); let auditor = key(); let authority = key();
        let sender_pub: [u8;1952] = sender.public_key().as_ref().try_into().unwrap();
        let worker_pub: [u8;1952] = worker.public_key().as_ref().try_into().unwrap();
        let auditor_pub: [u8;1952] = auditor.public_key().as_ref().try_into().unwrap();
        let authority_pub: [u8;1952] = authority.public_key().as_ref().try_into().unwrap();
        let body = blackchpok_mesh_dot_body(&[(1,7),(-2,8),(3,9)]).unwrap();
        let (client_key,client_pin) = blackchpok_ephemeral_identity();
        let (server_key,server_pin) = blackchpok_ephemeral_identity();
        let (client,server,recipient) = blackchpok_channel_pair_with_keys(client_key,client_pin,server_key,server_pin);
        let session = client.channel.as_ref().unwrap().0.export_keying_material([0u8;48],
            b"EXPORTER-BlackChpok-CodeMesh-v1",None).unwrap();
        assert_eq!(session,server.channel.as_ref().unwrap().0.export_keying_material([0u8;48],
            b"EXPORTER-BlackChpok-CodeMesh-v1",None).unwrap());
        let req = BlackChpokMeshRequest { network:[1;48],job:[2;48],recipient,session,
            artifact:digest(&SHA384,&body).as_ref().try_into().unwrap(),piece:1,attempt:1,
            revision:1,expires:100,bytes:body.len() as u32 };
        let zero = BlackChpokMeshDisclosureStore::blackchpok_initial(req,&sender_pub).unwrap();
        let mut primary = BlackChpokMeshDisclosureStore::blackchpok_open(&primary_root.0,req,sender_pub,zero).unwrap();
        let mut replica = BlackChpokMeshDisclosureStore::blackchpok_open(&replica_root.0,req,sender_pub,zero).unwrap();
        let mut send = BlackChpokDisclosure::blackchpok_new(req,BlackChpokClassification::Synthetic,1,sender_pub).unwrap();
        let mut recv = BlackChpokDisclosure::blackchpok_new(req,BlackChpokClassification::Synthetic,1,sender_pub).unwrap();
        let sig = blackchpok_testnet_sign(&sender,&req.blackchpok_message().unwrap());
        let deadline = std::time::Instant::now()+std::time::Duration::from_secs(20);
        let mut client = BlackChpokReviewTlsIo {channel:client,deadline};
        let mut server = BlackChpokReviewTlsIo {channel:server,deadline};
        let output = std::thread::scope(|threads| {
            let receiver = threads.spawn(|| {
                let bytes = blackchpok_mesh_receive(&mut server,&mut recv,&req,recipient,session,2).unwrap();
                blackchpok_mesh_dot_execute(&req,&bytes).unwrap()
            });
            primary.blackchpok_send_attested(&mut client,&mut send,req,recipient,session,&body,2,&sig,&authority_pub,
                |prior,next,record| replica.blackchpok_retain_attested(&authority_pub,prior,next,record,
                    |message| Ok(blackchpok_testnet_sign(&authority,message))).map_err(|_| ())).unwrap();
            receiver.join().unwrap()
        });
        assert_eq!(i64::from_be_bytes(output),18);
        let head = primary.blackchpok_head().unwrap();
        assert_eq!(replica.blackchpok_head().unwrap(),head);
        drop(primary); drop(replica);
        let primary = BlackChpokMeshDisclosureStore::blackchpok_open(&primary_root.0,req,sender_pub,head).unwrap();
        let replica = BlackChpokMeshDisclosureStore::blackchpok_open(&replica_root.0,req,sender_pub,head).unwrap();
        assert_eq!(primary.blackchpok_latest().unwrap(),Some(req));
        assert_eq!(replica.blackchpok_latest().unwrap(),Some(req));
        let w = blackchpok_testnet_sign(&worker,&blackchpok_mesh_result_message(&req,&output).unwrap());
        let bad = 19i64.to_be_bytes();
        let bad_sig = blackchpok_testnet_sign(&worker,&blackchpok_mesh_result_message(&req,&bad).unwrap());
        assert!(blackchpok_mesh_dot_audit(&req,&body,&bad,3,&worker_pub,&auditor_pub,&bad_sig,
            |_| panic!("bad result reached auditor signer")).is_err());
        let a = blackchpok_mesh_dot_audit(&req,&body,&output,3,&worker_pub,&auditor_pub,&w,
            |message| Ok(blackchpok_testnet_sign(&auditor,message))).unwrap();
        let mut attempt = BlackChpokMeshAttempt::blackchpok_new(req,worker_pub,auditor_pub,2).unwrap();
        attempt.blackchpok_accept(&req,&output,3,&w,&a).unwrap();
        assert!(attempt.blackchpok_accept(&req,&output,3,&w,&a).is_err());

        let result_root=BlackChpokPinTestDir::blackchpok_new();
        let empty=BlackChpokMeshResultStore::blackchpok_initial(&primary,&worker_pub,&auditor_pub).unwrap();
        let mut store=BlackChpokMeshResultStore::blackchpok_open(&result_root.0,&primary,&body,worker_pub,auditor_pub,empty).unwrap();
        assert!(store.blackchpok_accept(bad,3,&bad_sig,&a,|_| panic!("invalid retained")).is_err());
        assert!(store.blackchpok_accept(output,1,&w,&a,|_| panic!("rollback retained")).is_err());
        let mut retained=empty;
        store.blackchpok_accept(output,3,&w,&a,|receipt| {retained=receipt.head;Ok(())}).unwrap();
        assert_eq!(store.blackchpok_output().unwrap(),Some(output));
        assert_eq!(store.blackchpok_accept(output,3,&w,&a,|_| panic!("duplicate retained")),Err(BlackChpokMeshResultError::Replay));
        drop(store);
        assert!(BlackChpokMeshResultStore::blackchpok_open(&result_root.0,&primary,&body,worker_pub,auditor_pub,empty).is_err());
        let store=BlackChpokMeshResultStore::blackchpok_open(&result_root.0,&primary,&body,worker_pub,auditor_pub,retained).unwrap();
        assert_eq!(store.blackchpok_output().unwrap(),Some(output));
        use blackchpok_chain_core::blackchpok_chain_admission::blackchpok_escrow::{
            BlackChpokEscrowIntent,BlackChpokSettlement};
        let reserve=BlackChpokEscrowIntent{scope:[8;48],network:[9;32],actor:[1;32],beneficiary:[2;32],
            job:req.job,epoch:1,nonce:0,reservation:0,expires:20,amount:100,reserve:true};
        let terms=BlackChpokSettlement{scope:reserve.scope,network:reserve.network,payer:reserve.actor,
            beneficiary:reserve.beneficiary,auditor:[3;32],job:reserve.job,receipt:[0;48],
            payer_epoch:1,provider_epoch:1,auditor_epoch:1,nonce:1,reservation:0,expires:20,amount:100};
        let receipt=store.blackchpok_resource_receipt(&reserve,terms,req.network,[9;48],4,3).unwrap();
        assert_ne!(receipt.receipt,[0;48]);
        assert_ne!(receipt.receipt,store.blackchpok_resource_receipt(&reserve,terms,req.network,[8;48],4,3).unwrap().receipt);
        assert!(store.blackchpok_resource_receipt(&reserve,BlackChpokSettlement{amount:101,..terms},req.network,[9;48],4,3).is_err());
        assert!(store.blackchpok_resource_receipt(&reserve,terms,req.network,[9;48],4,20).is_err());
        assert!(store.blackchpok_resource_receipt(&reserve,terms,req.network,[9;48],2,3).is_err());
        assert!(store.blackchpok_resource_receipt(&reserve,terms,[0;48],[9;48],4,3).is_err());
        drop(store);
        let uncertain_root=BlackChpokPinTestDir::blackchpok_new();
        let mut store=BlackChpokMeshResultStore::blackchpok_open(&uncertain_root.0,&primary,&body,worker_pub,auditor_pub,empty).unwrap();
        assert_eq!(store.blackchpok_accept(output,3,&w,&a,|_| Err(())),Err(BlackChpokMeshResultError::RetentionUncertain));
        assert_eq!(store.blackchpok_output(),Err(BlackChpokMeshResultError::Poisoned));
        drop(store);
        assert!(BlackChpokMeshResultStore::blackchpok_open(&uncertain_root.0,&primary,&body,worker_pub,auditor_pub,empty).is_err());
    }

    #[test]
    fn blackchpok_tls_channel_bidirectional_short_io_preserves_exact_bytes() {
        use std::io::ErrorKind as K;
        // Do not spin against concurrent multi-process crypto/archive fixtures
        // on shared CI runners. Keep exact byte/short-write assertions and
        // production handshake, frame and channel deadlines unchanged.
        let _scenario = BLACKCHPOK_PROCESS_SCENARIO_GATE.lock().unwrap_or_else(|error| error.into_inner());
        let (mut client, mut server) = blackchpok_channel_pair();
        let a: Vec<u8> = (0..8193).map(|i| (i % 251) as u8).collect();
        let b: Vec<u8> = (0..7199).map(|i| (i % 239) as u8).collect();
        let (mut sent_a, mut sent_b) = (0, 0);
        let (mut got_a, mut got_b) = (Vec::new(), Vec::new());
        let mut scratch = [0u8; 257];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        for _ in 0..10_000 {
            assert!(std::time::Instant::now() < deadline,
                "Bidirectional fixture deadline: sent {sent_a}/{} {sent_b}/{}, received {}/{} {}/{}",
                a.len(), b.len(), got_a.len(), a.len(), got_b.len(), b.len());
            let before = (sent_a, sent_b, got_a.len(), got_b.len());
            for (channel, bytes, sent) in [
                (&mut client, a.as_slice(), &mut sent_a),
                (&mut server, b.as_slice(), &mut sent_b),
            ] {
                if *sent < bytes.len() {
                    match channel.write(&bytes[*sent..]) {
                        Ok(n) => { assert!(n > 0 && n <= BLACKCHPOK_TLS_CHANNEL_STEP); *sent += n; }
                        Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                        Err(error) => panic!("Unexpected plaintext write error: {:?}", error.kind()),
                    }
                }
                let readable = channel.blackchpok_wants_wire_read();
                let writable = channel.blackchpok_wants_wire_write();
                channel.blackchpok_service_wire(readable, writable).unwrap();
            }
            for (channel, received, expected) in [
                (&mut client, &mut got_b, b.len()),
                (&mut server, &mut got_a, a.len()),
            ] {
                match channel.read(&mut scratch) {
                    Ok(n) => { assert!(n > 0); received.extend_from_slice(&scratch[..n]); }
                    Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                    Err(error) => panic!("Unexpected plaintext read error: {:?}", error.kind()),
                }
                assert!(received.len() <= expected);
            }
            if got_a.len() == a.len() && got_b.len() == b.len()
                && client.flush().is_ok() && server.flush().is_ok() { break; }
            if before == (sent_a, sent_b, got_a.len(), got_b.len()) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        assert_eq!(sent_a, a.len());
        assert_eq!(sent_b, b.len());
        assert_eq!(got_a, a);
        assert_eq!(got_b, b);
    }

    #[test]
    fn blackchpok_tls_channel_drops_on_peer_eof_and_refuses_later_io() {
        use std::io::ErrorKind as K;
        let (mut client, server) = blackchpok_channel_pair();
        drop(server);
        let mut closed = false;
        for _ in 0..10_000 {
            match client.blackchpok_service_wire(true, true) {
                Ok(()) => {}
                Err(error) => {
                    assert!(matches!(error.kind(), K::UnexpectedEof | K::ConnectionReset | K::ConnectionAborted));
                    closed = true;
                    break;
                }
            }
            std::thread::yield_now();
        }
        assert!(closed);
        assert!(client.blackchpok_is_closed());
        assert!(!client.blackchpok_wants_wire_read());
        assert!(!client.blackchpok_wants_wire_write());
        assert_eq!(client.read(&mut [0u8;1]).unwrap_err().kind(), K::BrokenPipe);
        assert_eq!(client.write(&[1]).unwrap_err().kind(), K::BrokenPipe);
        assert_eq!(client.flush().unwrap_err().kind(), K::BrokenPipe);
    }

    // Test-only wiring: the transport owns the application adapter;
    // the fixture's separate wire handle cannot keep a dropped session alive.
    use std::{cell::RefCell, rc::Rc};
    use blackchpok_chain_core::{BlackChpokLedgerLimits,
        blackchpok_adaptive_shield::{BlackChpokShieldLimits, BlackChpokShieldSession}};
    use blackchpok_crypto::{
        blackchpok_consensus_quorum::{BlackChpokCommitVote, BlackChpokValidator, BlackChpokValidatorSet},
        blackchpok_consensus_phases::{BlackChpokPhaseContext, BlackChpokPhaseInbox,
            BlackChpokPhaseObservation, BlackChpokPhaseValue, BlackChpokVotePhase},
        blackchpok_review_block::{BlackChpokPhaseReview, BlackChpokReviewBlocks},
        blackchpok_phase_transport::{BlackChpokPhaseTransport, BlackChpokTransportReady,
            BlackChpokTransportProgress, BlackChpokTransportBatch},
    };

    type BlackChpokTestWire = Rc<RefCell<BlackChpokTlsChannel>>;
    struct BlackChpokTestTlsAdapter(BlackChpokTestWire);

    impl Drop for BlackChpokTestTlsAdapter {
        fn drop(&mut self) { self.0.borrow_mut().channel = None; }
    }
    impl Read for BlackChpokTestTlsAdapter {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().read(out)
        }
    }
    impl Write for BlackChpokTestTlsAdapter {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().write(data)
        }
        fn flush(&mut self) -> std::io::Result<()> { self.0.borrow_mut().flush() }
    }

    struct BlackChpokTestEndpoint {
        wire: BlackChpokTestWire,
        transport: BlackChpokPhaseTransport<BlackChpokTestTlsAdapter>,
        session: BlackChpokShieldSession,
    }

    impl BlackChpokTestEndpoint {
        fn blackchpok_new(channel: BlackChpokTlsChannel) -> Self {
            let wire = Rc::new(RefCell::new(channel));
            let limits = BlackChpokShieldLimits { sessions: 1, frame_bytes: 65_536,
                global_burst: 32, session_burst: 16, faults: 2,
                fault_window_ms: 1000, cooldown_ms: 2000 };
            let mut transport = BlackChpokPhaseTransport::blackchpok_new(limits, 5000).unwrap();
            let session = transport.blackchpok_attach_authenticated(BlackChpokTestTlsAdapter(wire.clone())).unwrap();
            Self { wire, transport, session }
        }

        fn blackchpok_step(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>) -> BlackChpokTransportBatch {
            // Nonblocking loopback fixture; a real event loop must use
            // OS readiness plus buffered plaintext and deadline notifications.
            {
                let mut channel = self.wire.borrow_mut();
                if !channel.blackchpok_is_closed() {
                    let readable = channel.blackchpok_wants_wire_read();
                    let writable = channel.blackchpok_wants_wire_write();
                    // On wire failure the channel drops its socket; release the
                    // borrow before deregistering and dropping the adapter.
                    let _ = channel.blackchpok_service_wire(readable, writable);
                }
            }
            if self.wire.borrow().blackchpok_is_closed() {
                self.transport.blackchpok_close(self.session);
            }
            let ready = BlackChpokTransportReady { session: self.session,
                readable: true, writable: self.transport.blackchpok_wants_write(self.session) };
            self.transport.blackchpok_service_ready(inbox, &[ready]).unwrap()
        }
    }

    fn blackchpok_test_review(actor: &PqdsaKeyPair, keys: &[PqdsaKeyPair]) -> BlackChpokPhaseReview {
        BlackChpokPhaseReview::blackchpok_new(blackchpok_test_genesis(actor, keys)).unwrap()
    }

    fn blackchpok_test_genesis(actor: &PqdsaKeyPair, keys: &[PqdsaKeyPair]) -> BlackChpokReviewBlocks {
        use aws_lc_rs::signature::KeyPair;
        let network = [9;32];
        let members: Vec<_> = keys.iter().enumerate().map(|(index, key)| BlackChpokValidator {
            id: [(index+1) as u8;32], public: key.public_key().as_ref().try_into().unwrap(),
        }).collect();
        let set = BlackChpokValidatorSet::blackchpok_new(network, 1, &members).unwrap();
        let limits = BlackChpokLedgerLimits { assets: 4, balances: 8, actors: 4 };
        BlackChpokReviewBlocks::blackchpok_new(
            network, 8, limits, &[([1;32], actor.public_key().as_ref().try_into().unwrap())],
            set, [7;48]).unwrap()
    }

    fn blackchpok_test_vote(context: &BlackChpokPhaseContext<'_>, value: BlackChpokPhaseValue,
        index: u16, key: &PqdsaKeyPair) -> BlackChpokCommitVote {
        let mut signature = [0; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
        let message = context.blackchpok_message(value).unwrap();
        assert_eq!(key.sign(&message, &mut signature).unwrap(), signature.len());
        BlackChpokCommitVote { index, signature }
    }

    fn blackchpok_exchange_vote(a: &mut BlackChpokTestEndpoint, b: &mut BlackChpokTestEndpoint,
        inbox_a: &mut BlackChpokPhaseInbox<'_>, inbox_b: &mut BlackChpokPhaseInbox<'_>,
        context: &BlackChpokPhaseContext<'_>, value: BlackChpokPhaseValue, vote: &BlackChpokCommitVote,
        expected: BlackChpokPhaseObservation) {
        a.transport.blackchpok_queue_vote(a.session, context, value, vote).unwrap();
        b.transport.blackchpok_queue_vote(b.session, context, value, vote).unwrap();
        let mut received = [0;2];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        for _ in 0..10_000 {
            assert!(std::time::Instant::now() < deadline);
            for (index, batch) in [a.blackchpok_step(inbox_a), b.blackchpok_step(inbox_b)].into_iter().enumerate() {
                assert!(batch.expired.is_empty());
                assert_eq!(batch.events.len(), 1);
                let event = &batch.events[0];
                assert!(!event.closed);
                if let Some(Ok(BlackChpokTransportProgress::Complete(observation))) = event.read {
                    assert_eq!(observation, expected);
                    received[index] += 1;
                } else if let Some(Err(error)) = event.read {
                    panic!("Unexpected receive error: {error:?}");
                }
                if let Some(Err(error)) = event.write { panic!("Unexpected send error: {error:?}"); }
            }
            if received == [1,1] && !a.transport.blackchpok_wants_write(a.session)
                && !b.transport.blackchpok_wants_write(b.session) { break; }
            std::thread::yield_now();
        }
        assert_eq!(received, [1,1]);
        assert!(!a.transport.blackchpok_wants_write(a.session));
        assert!(!b.transport.blackchpok_wants_write(b.session));
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-CHANNEL; STATE=IMPLEMENTED_UNVERIFIED
    // Integrated local review testnet. Real native sockets, signed trust,
    // independent durable signers and archives; no external listener or
    // production identity. Proposal and certificate delivery are trusted
    // fixture handoffs, not a new network protocol.
    fn blackchpok_testnet_sign(key: &PqdsaKeyPair, message: &[u8])
        -> [u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] {
        let mut signature = [0; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
        assert_eq!(key.sign(message, &mut signature).unwrap(), signature.len());
        signature
    }

    fn blackchpok_testnet_frame(key: &PqdsaKeyPair, nonce: u64,
        operation: blackchpok_chain_core::BlackChpokOperation) -> Vec<u8> {
        use blackchpok_chain_core::{BlackChpokExecutionRequest,
            blackchpok_chain_admission::{blackchpok_review_message, blackchpok_review_envelope}};
        let request = BlackChpokExecutionRequest { network: [9; 32], actor: [1; 32], nonce, operation };
        let signature = blackchpok_testnet_sign(key, &blackchpok_review_message(&request).unwrap());
        blackchpok_review_envelope(&request, &signature).unwrap()
    }

    fn blackchpok_testnet_connect(blocks: &[&BlackChpokReviewBlocks])
        -> (Vec<BlackChpokTestHost>, Vec<Vec<BlackChpokShieldSession>>) {
        use aws_lc_rs::signature::KeyPair;
        use std::time::{Duration, Instant};
        assert_eq!(blocks.len(), 3);
        let network = [9; 32];
        let authority = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public = authority.public_key().as_ref().try_into().unwrap();
        let identities: Vec<_> = (0..3).map(|_| blackchpok_ephemeral_identity()).collect();
        let mut hosts = Vec::new();
        let mut sessions = vec![Vec::new(); 3];
        for i in 0..3 {
            // Each distinct local peer list has its own authority scope.
            let policy = [(i + 20) as u8; 32];
            let mut host = BlackChpokTestHost::blackchpok_new_signed(5000, network, policy, public, 0).unwrap();
            let entries: Vec<_> = identities.iter().enumerate().filter(|(j, _)| *j != i)
                .map(|(j, identity)| ([(j + 10) as u8; 32], identity.1.clone())).collect();
            let signature = blackchpok_sign_pin_fixture(&authority, policy, network, 1, &entries);
            let turn = host.blackchpok_replace_signed_pins(network, 1, &entries, &signature).unwrap();
            assert!(turn.handshakes.is_empty() && turn.batch.events.is_empty());
            hosts.push(host);
        }
        for (i, j) in [(0usize, 1usize), (0, 2), (1, 2)] {
            let (client_io, server_io) = blackchpok_loopback_pair();
            let client_ticket = hosts[i].pins.as_ref().unwrap()
                .blackchpok_lookup(network, [(j + 10) as u8; 32]).unwrap();
            let server_ticket = hosts[j].pins.as_ref().unwrap()
                .blackchpok_lookup(network, [(i + 10) as u8; 32]).unwrap();
            let client = hosts[i].blackchpok_admit_pinned_handshake(client_ticket, || BlackChpokHandshakeGate::blackchpok_new(
                rustls::Connection::Client(blackchpok_client(Some(identities[i].0.clone()), identities[j].1.clone(), false)),
                client_io, identities[j].1.clone())).unwrap();
            let server = hosts[j].blackchpok_admit_pinned_handshake(server_ticket, || BlackChpokHandshakeGate::blackchpok_new(
                rustls::Connection::Server(blackchpok_server(identities[j].0.clone(), identities[i].1.clone())),
                server_io, identities[i].1.clone())).unwrap();
            let mut inboxes = [BlackChpokPhaseInbox::blackchpok_new(blocks[i], 0).unwrap(),
                BlackChpokPhaseInbox::blackchpok_new(blocks[j], 0).unwrap()];
            let mut complete = [false; 2];
            let guard = Instant::now() + Duration::from_secs(5);
            while !complete.iter().all(|done| *done) {
                assert!(Instant::now() < guard, "Integrated TLS handshake deadline");
                for (slot, node, handle) in [(0, i, client), (1, j, server)] {
                    let turn = hosts[node].blackchpok_native_turn_full(&mut inboxes[slot],
                        Instant::now() + Duration::from_millis(5), None).unwrap();
                    assert!(!turn.stopped && turn.batch.expired.is_empty());
                    assert!(turn.batch.events.iter().all(|event| !event.closed));
                    for (observed, outcome) in turn.handshakes {
                        assert_eq!(observed, handle);
                        match outcome {
                            BlackChpokHandshakeOutcome::Authenticated(session) => {
                                assert!(!complete[slot]);
                                complete[slot] = true;
                                sessions[node].push(session);
                            }
                            other => panic!("Integrated handshake rejected: {other:?}"),
                        }
                    }
                }
            }
        }
        assert!(sessions.iter().all(|list| list.len() == 2));
        assert!(hosts.iter().all(|host| host.transport.blackchpok_session_count() == 2
            && host.handshakes.blackchpok_count() == 0));
        (hosts, sessions)
    }

    fn blackchpok_testnet_exchange(blocks: &[&BlackChpokReviewBlocks],
        hosts: &mut [BlackChpokTestHost], sessions: &[Vec<BlackChpokShieldSession>],
        local: &mut [blackchpok_crypto::blackchpok_consensus_phases::BlackChpokPhaseIngress],
        origin: std::time::Instant, phase: BlackChpokVotePhase, value: BlackChpokPhaseValue,
        votes: &[BlackChpokCommitVote]) -> Vec<Vec<u8>> {
        use blackchpok_crypto::blackchpok_consensus_phases::blackchpok_phase_frame;
        use std::time::{Duration, Instant};
        assert_eq!(votes.len(), 3);
        let mut inboxes: Vec<_> = blocks.iter().map(|blocks|
            BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap()).collect();
        for (source, vote) in votes.iter().enumerate() {
            assert_eq!(vote.index, source as u16);
            let context = BlackChpokPhaseContext::blackchpok_new(blocks[source], 0, phase).unwrap();
            let frame = blackchpok_phase_frame(&context, value, vote).unwrap();
            // Local votes traverse the same canonical frame/signature
            // verification, but do not need a TCP connection to self.
            assert_eq!(local[source].blackchpok_submit(&mut inboxes[source], [77; 32], &frame,
                u64::try_from(origin.elapsed().as_millis()).unwrap()).unwrap(),
                BlackChpokPhaseObservation::Accepted);
            for session in &sessions[source] {
                hosts[source].transport.blackchpok_queue_vote(*session, &context, value, vote).unwrap();
            }
            let guard = Instant::now() + Duration::from_secs(5);
            loop {
                assert!(Instant::now() < guard, "Integrated vote delivery deadline");
                for i in 0..3 {
                    let turn = hosts[i].blackchpok_native_turn_full(&mut inboxes[i],
                        Instant::now() + Duration::from_millis(2), None).unwrap();
                    assert!(!turn.stopped && turn.handshakes.is_empty() && turn.batch.expired.is_empty());
                    assert!(turn.batch.events.iter().all(|event| !event.closed
                        && event.read.as_ref().is_none_or(|result| result.is_ok())
                        && event.write.as_ref().is_none_or(|result| result.is_ok())));
                }
                if inboxes.iter().all(|inbox| inbox.blackchpok_count(phase, value) == source + 1)
                    && sessions[source].iter().all(|session| !hosts[source].transport.blackchpok_wants_write(*session)) {
                    break;
                }
            }
            if source < 2 {
                // One configured validator is offline throughout, and
                // even two available votes must not manufacture a quorum.
                assert!(inboxes.iter().all(|inbox| inbox.blackchpok_certificate(phase, value).is_err()));
            }
        }
        let certificates: Vec<_> = inboxes.iter().map(|inbox|
            inbox.blackchpok_certificate(phase, value).unwrap()).collect();
        assert!(certificates.iter().all(|certificate| certificate == &certificates[0]));
        certificates
    }

    // One bounded proof frame on a dedicated authenticated channel, not
    // multiplexed into the fixed-size vote lane. Read the exact header
    // before allocating the body; no out-of-band expected receive length.
    fn blackchpok_testnet_public_transfer(sender: &mut BlackChpokTlsChannel,
        receiver: &mut BlackChpokTlsChannel, bytes: &[u8]) -> Vec<u8> {
        use blackchpok_crypto::blackchpok_public_archive::{
            blackchpok_public_frame_len, BLACKCHPOK_PUBLIC_HEADER_BYTES,
        };
        blackchpok_testnet_frame_transfer(sender, receiver, bytes, BLACKCHPOK_PUBLIC_HEADER_BYTES,
            |header| blackchpok_public_frame_len(header).unwrap())
    }

    fn blackchpok_testnet_frame_transfer(sender: &mut BlackChpokTlsChannel,
        receiver: &mut BlackChpokTlsChannel, bytes: &[u8], header_bytes: usize,
        frame_len: impl FnOnce(&[u8]) -> usize) -> Vec<u8> {
        use std::{io::ErrorKind as K, time::{Duration, Instant}};
        let mut sent = 0;
        let mut received = Vec::with_capacity(header_bytes);
        let mut expected = header_bytes;
        let mut frame_len = Some(frame_len);
        let mut header_checked = false;
        let mut scratch = [0; 1024];
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(Instant::now() < deadline, "Testnet frame delivery deadline");
            if sent < bytes.len() {
                match sender.write(&bytes[sent..]) {
                    Ok(n) => { assert!(n > 0); sent += n; }
                    Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                    Err(error) => panic!("Public proof write: {error}"),
                }
            }
            sender.blackchpok_service_wire(true, true).unwrap();
            receiver.blackchpok_service_wire(true, true).unwrap();
            if received.len() < expected {
                let limit = scratch.len().min(expected - received.len());
                match receiver.read(&mut scratch[..limit]) {
                    Ok(n) => { assert!(n > 0); received.extend_from_slice(&scratch[..n]); }
                    Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                    Err(error) => panic!("Public proof read: {error}"),
                }
            }
            if !header_checked && received.len() == header_bytes {
                expected = frame_len.take().unwrap()(&received);
                received.reserve_exact(expected - received.len());
                header_checked = true;
            }
            if header_checked && received.len() == expected && sent == bytes.len()
                && !sender.blackchpok_wants_wire_write() {
                sender.flush().unwrap();
                return received;
            }
            std::thread::yield_now();
        }
    }

    // The test executable is also the isolated TLS validator child.
    // Public pins are exchanged through a trusted private fixture directory,
    // never learned from the connection. The socket carries only the
    // synthetic supervisor protocol, not public peer commands.
    struct BlackChpokReviewTlsIo {
        channel: BlackChpokTlsChannel,
        deadline: std::time::Instant,
    }
    impl BlackChpokReviewTlsIo {
        fn blackchpok_new(mut gate: BlackChpokHandshakeGate<std::net::TcpStream>) -> Self {
            while !gate.blackchpok_step().unwrap() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let (mut conn, io) = gate.blackchpok_take_authenticated().unwrap();
            conn.set_buffer_limit(Some(BLACKCHPOK_TLS_CHANNEL_BUFFER));
            Self { channel: BlackChpokTlsChannel { channel: Some((conn, io)), pin: None },
                deadline: std::time::Instant::now() + std::time::Duration::from_secs(60) }
        }
        fn blackchpok_check(&self) -> std::io::Result<()> {
            if std::time::Instant::now() >= self.deadline {
                Err(std::io::ErrorKind::TimedOut.into())
            } else { Ok(()) }
        }
    }
    impl Read for BlackChpokReviewTlsIo {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            if bytes.is_empty() { return Ok(0); }
            loop {
                self.blackchpok_check()?;
                match self.channel.read(bytes) {
                    Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {
                        self.channel.blackchpok_service_wire(true, true)?;
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    result => return result,
                }
            }
        }
    }
    impl Write for BlackChpokReviewTlsIo {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.is_empty() { return Ok(0); }
            loop {
                self.blackchpok_check()?;
                match self.channel.write(bytes) {
                    Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {
                        self.channel.blackchpok_service_wire(false, true)?;
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    result => return result,
                }
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            loop {
                self.blackchpok_check()?;
                match self.channel.flush() {
                    Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {
                        self.channel.blackchpok_service_wire(false, true)?;
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    result => return result,
                }
            }
        }
    }

    fn blackchpok_review_pin(path: &std::path::Path) -> Vec<u8> {
        let file = std::fs::File::open(path).unwrap();
        let mut pin = Vec::new();
        file.take(BLACKCHPOK_PEER_PIN_BYTES as u64 + 1).read_to_end(&mut pin).unwrap();
        assert!(!pin.is_empty() && pin.len() <= BLACKCHPOK_PEER_PIN_BYTES);
        pin
    }

    #[test]
    #[ignore = "isolated child entry; spawned only by the TLS process scenario"]
    fn blackchpok_tls_validator_child_entry() {
        if std::env::var_os("BLACKCHPOK_HISTORY_CHILD_ROOT").is_some() {
            blackchpok_history_child_entry();
            return;
        }
        use std::net::{Ipv4Addr, SocketAddr, TcpStream};
        use std::time::Duration;
        let root = std::path::PathBuf::from(std::env::var_os("BLACKCHPOK_TLS_CHILD_ROOT").expect("fixture root"));
        let index: u16 = std::env::var("BLACKCHPOK_TLS_CHILD_INDEX").unwrap().parse().unwrap();
        let port: u16 = std::env::var("BLACKCHPOK_TLS_CHILD_PORT").unwrap().parse().unwrap();
        let recovery_mesh = std::env::var_os("BLACKCHPOK_TLS_CHILD_RECOVERY_MESH").as_deref()
            == Some(std::ffi::OsStr::new("1"));
        let mesh = std::env::var_os("BLACKCHPOK_TLS_CHILD_MESH").as_deref()
            == Some(std::ffi::OsStr::new("1"));
        assert!(root.is_absolute() && port != 0 && (!recovery_mesh || mesh));
        let members = if recovery_mesh { 4 } else { 3 };
        let heights = if recovery_mesh { 9 } else { 2 };
        assert!((index as usize) < members);
        let parent_pin = blackchpok_review_pin(&root.join("supervisor.spki"));
        let (key, pin) = blackchpok_ephemeral_identity();
        // Publish only a complete public pin into the private directory.
        let pending = root.join("child.pending");
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&pending).unwrap();
        file.write_all(&pin).unwrap();
        drop(file);
        std::fs::rename(pending, root.join("child.spki")).unwrap();
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let io = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
        io.set_nodelay(true).unwrap();
        io.set_nonblocking(true).unwrap();
        let gate = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(key.clone()), parent_pin.clone(), false)),
            io, parent_pin).unwrap();
        let mut channel = BlackChpokReviewTlsIo::blackchpok_new(gate);
        // Wait for supervisor's authenticated readiness before sending
        // application bytes (the handshake gate forbids early data).
        let mut ready = [0; 1];
        channel.read_exact(&mut ready).unwrap();
        assert_eq!(ready, [1]);
        let roots: Vec<_> = (0..4 + heights).map(|n| root.join(format!("blackchpok_store_{n}"))).collect();
        if mesh {
            blackchpok_run_peer_mesh(index as usize, &roots, key, pin, &mut channel, members, heights);
        } else {
            super::blackchpok_validator_session::blackchpok_run_validator(index, &roots, &mut channel).unwrap();
        }
    }

    struct BlackChpokTlsValidatorChild {
        child: std::process::Child,
        channel: Option<BlackChpokReviewTlsIo>,
        floor: Vec<u8>,
        segment_head: Option<blackchpok_crypto::blackchpok_storage_lease::blackchpok_adaptive_archive::BlackChpokAdaptiveHead>,
        root: BlackChpokPinTestDir,
    }
    impl Drop for BlackChpokTlsValidatorChild {
        fn drop(&mut self) {
            self.channel.take();
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
    impl BlackChpokTlsValidatorChild {
        fn blackchpok_spawn(index: usize) -> Self {
            Self::blackchpok_spawn_mode(index, false)
        }
        fn blackchpok_spawn_mode(index: usize, mesh: bool) -> Self {
            Self::blackchpok_spawn_config(index, mesh, false)
        }
        fn blackchpok_spawn_config(index: usize, mesh: bool, recovery_mesh: bool) -> Self {
            use std::{net::{Ipv4Addr, TcpListener}, process::{Command, Stdio}, time::{Duration, Instant}};
            assert!(!recovery_mesh || mesh);
            let root = BlackChpokPinTestDir::blackchpok_new();
            let heights = if recovery_mesh { 9 } else { 2 };
            for n in 0..4 + heights {
                let mut builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                builder.create(root.0.join(format!("blackchpok_store_{n}"))).unwrap();
            }
            let (key, pin) = blackchpok_ephemeral_identity();
            std::fs::write(root.0.join("supervisor.spki"), &pin).unwrap();
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "blackchpok_tests::blackchpok_tls_validator_child_entry", "--ignored", "--nocapture"])
                .env("BLACKCHPOK_TLS_CHILD_ROOT", &root.0)
                .env("BLACKCHPOK_TLS_CHILD_INDEX", index.to_string())
                .env("BLACKCHPOK_TLS_CHILD_PORT", port.to_string())
                .env("BLACKCHPOK_TLS_CHILD_MESH", if mesh { "1" } else { "0" })
                .env("BLACKCHPOK_TLS_CHILD_RECOVERY_MESH", if recovery_mesh { "1" } else { "0" })
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit()).spawn().unwrap();
            // Install cleanup before any fallible handshake or provisioning.
            let mut owner = Self { child, channel: None, floor: Vec::new(), segment_head: None, root };
            let deadline = Instant::now() + Duration::from_secs(10);
            let pin_path = owner.root.0.join("child.spki");
            while !pin_path.is_file() {
                assert!(owner.child.try_wait().unwrap().is_none());
                assert!(Instant::now() < deadline, "Child public pin deadline");
                std::thread::sleep(Duration::from_millis(2));
            }
            let child_pin = blackchpok_review_pin(&pin_path);
            let io = loop {
                assert!(Instant::now() < deadline, "Child connection deadline");
                match listener.accept() {
                    Ok((io, peer)) => {
                        assert!(peer.ip().is_loopback());
                        break io;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(owner.child.try_wait().unwrap().is_none());
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("Child connection: {error}"),
                }
            };
            drop(listener);
            io.set_nodelay(true).unwrap();
            io.set_nonblocking(true).unwrap();
            let gate = BlackChpokHandshakeGate::blackchpok_new(
                rustls::Connection::Server(blackchpok_server(key, child_pin.clone())),
                io, child_pin).unwrap();
            let mut channel = BlackChpokReviewTlsIo::blackchpok_new(gate);
            channel.write_all(&[1]).unwrap();
            channel.flush().unwrap();
            owner.channel = Some(channel);
            owner
        }
    }
    impl super::blackchpok_validator_scenario::BlackChpokValidatorHarness for BlackChpokTlsValidatorChild {
        fn blackchpok_receive(&mut self) -> Vec<u8> {
            super::blackchpok_validator_protocol::blackchpok_read_frame(self.channel.as_mut().unwrap()).unwrap()
        }
        fn blackchpok_request(&mut self, bytes: Vec<u8>) -> Vec<u8> {
            super::blackchpok_validator_protocol::blackchpok_write_frame(self.channel.as_mut().unwrap(), &bytes).unwrap();
            self.blackchpok_receive()
        }
        fn blackchpok_floor(&self) -> &[u8] { &self.floor }
        fn blackchpok_retain(&mut self, floor: Vec<u8>) {
            assert_eq!(floor.len(), super::blackchpok_validator_protocol::BLACKCHPOK_FLOOR_BYTES);
            if !self.floor.is_empty() {
                let previous = u64::from_be_bytes(self.floor[..8].try_into().unwrap());
                let next = u64::from_be_bytes(floor[..8].try_into().unwrap());
                assert_eq!(next, previous + 1);
            }
            self.floor = floor;
        }
        fn blackchpok_stop(&mut self) {
            use super::blackchpok_validator_protocol::BLACKCHPOK_STOP;
            let response = super::blackchpok_validator_scenario::BlackChpokValidatorHarness::blackchpok_command(
                self, BLACKCHPOK_STOP, &[]);
            assert_eq!(response, vec![BLACKCHPOK_STOP]);
            self.channel.take();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    assert!(status.success());
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "TLS validator stop deadline");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    // Isolate unrelated child-spawning scenarios; concurrency inside each remains.
    static BLACKCHPOK_PROCESS_SCENARIO_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn blackchpok_tls_independent_validator_processes_finalize_two_blocks() {
        let _scenario = BLACKCHPOK_PROCESS_SCENARIO_GATE.lock().unwrap_or_else(|error| error.into_inner());
        for protected in [false, true] {
            let mut nodes: Vec<_> = (0..3).map(BlackChpokTlsValidatorChild::blackchpok_spawn).collect();
            let archive = BlackChpokPinTestDir::blackchpok_new();
            let anchor = BlackChpokPinTestDir::blackchpok_new();
            super::blackchpok_validator_scenario::blackchpok_run_scenario(&mut nodes, &archive.0, &anchor.0, protected);
        }
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-VALIDATOR-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
    // Direct data plane, isolated synthetic membership. The trusted fixture
    // still provisions peer pins/genesis and acknowledges durable floors.
    // It does not relay proposals, votes, or quorum certificates.
    fn blackchpok_mesh_write(io: &mut BlackChpokReviewTlsIo, bytes: &[u8]) {
        super::blackchpok_validator_protocol::blackchpok_write_frame(io, bytes).unwrap();
    }
    fn blackchpok_mesh_read(io: &mut BlackChpokReviewTlsIo) -> Vec<u8> {
        super::blackchpok_validator_protocol::blackchpok_read_frame(io).unwrap()
    }

    fn blackchpok_mesh_ack(io: &mut BlackChpokReviewTlsIo,
        floor: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseSignerFloor) {
        let bytes = super::blackchpok_validator_protocol::blackchpok_floor_bytes(floor);
        blackchpok_mesh_write(io, &bytes);
        assert_eq!(blackchpok_mesh_read(io), bytes, "External floor acknowledgment required");
    }

    // Retain the exact segment receipt separately from the existing signer
    // tuple. Never derive a segment digest from the primary directory.
    fn blackchpok_mesh_retain_segments(nodes:&mut [BlackChpokTlsValidatorChild]){
        use blackchpok_crypto::blackchpok_storage_lease::{
            blackchpok_adaptive_archive::BlackChpokAdaptiveHead,
            blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor};
        for node in nodes{
            let bytes=blackchpok_mesh_read(node.channel.as_mut().unwrap());
            assert_eq!(bytes.len(),112);
            let head=BlackChpokAdaptiveHead{
                revision:u64::from_be_bytes(bytes[..8].try_into().unwrap()),
                floor:BlackChpokPhaseArchiveFloor{
                    height:u64::from_be_bytes(bytes[8..16].try_into().unwrap()),
                    record_digest:bytes[16..64].try_into().unwrap()},
                digest:bytes[64..112].try_into().unwrap(),
            };
            assert_ne!(head.digest,[0;48]);
            assert_eq!(head.revision,node.segment_head.map_or(1,|prior|prior.revision+1));
            // One finalized block per segment in the scheduler backend.
            assert_eq!(head.revision,head.floor.height);
            assert_eq!(&node.floor[8..16],&bytes[8..16]);
            assert_eq!(&node.floor[112..160],&bytes[16..64]);
            node.segment_head=Some(head);
            blackchpok_mesh_write(node.channel.as_mut().unwrap(),&bytes);
        }
    }

    fn blackchpok_mesh_reopen_segment(node:&BlackChpokTlsValidatorChild,
        genesis: blackchpok_crypto::blackchpok_review_block::BlackChpokReviewBlocks,
        expected:blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity)
        ->blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveAuthority{
        use blackchpok_crypto::{blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit},
            blackchpok_storage_lease::{blackchpok_adaptive_archive::BLACKCHPOK_SEGMENT_WORK_BYTES,
                blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority,BlackChpokPhaseArchiveFloor}}};
        let retained=node.segment_head.expect("Independently acknowledged segment receipt");
        assert_eq!(retained.floor,BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected));
        let gate=Arc::new(BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:2*BLACKCHPOK_SEGMENT_WORK_BYTES,slots:2},
            BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES,slots:1}).unwrap());
        let root=node.root.0.join("blackchpok_store_0");
        let anchor=node.root.0.join("blackchpok_store_1");
        let archive=BlackChpokPhaseArchiveAuthority::blackchpok_claim_segmented(
            &root,&anchor,genesis,64*1024*1024,1024*1024,retained,gate.clone()).unwrap();
        assert_eq!(archive.blackchpok_identity().unwrap(),expected);
        assert_eq!(archive.blackchpok_segment_head().unwrap(),Some(retained));
        assert_eq!(std::fs::read_dir(root).unwrap().count(),retained.revision as usize+1);
        gate.blackchpok_configure_optional(true).unwrap();
        archive
    }

    fn blackchpok_mesh_channels(index: usize, listeners: &[Option<std::net::TcpListener>],
        key: Arc<CertifiedKey>, pin: &[u8], directory: &[u8])
        -> Vec<Option<BlackChpokReviewTlsIo>> {
        use std::{net::{Ipv4Addr, SocketAddr, TcpStream}, time::{Duration, Instant}};
        let mut rest = directory;
        let mut endpoints = Vec::new();
        let mut used_ports = std::collections::BTreeSet::new();
        let mut used_pins = std::collections::BTreeSet::new();
        let members = listeners.len();
        assert!(matches!(members, 3 | 4));
        let header = members * 2;
        for node in 0..members {
            assert!(rest.len() >= header + 2);
            let mut ports = vec![0u16; members];
            for peer in 0..members {
                let offset = peer * 2;
                let port = u16::from_be_bytes(rest[offset..offset+2].try_into().unwrap());
                if peer < node {
                    assert!(port != 0 && used_ports.insert(port));
                } else {
                    assert_eq!(port, 0);
                }
                ports[peer] = port;
            }
            let len = u16::from_be_bytes(rest[header..header+2].try_into().unwrap()) as usize;
            rest = &rest[header+2..];
            assert!(len > 0 && len <= BLACKCHPOK_PEER_PIN_BYTES && rest.len() >= len);
            let spki = rest[..len].to_vec();
            assert!(used_pins.insert(spki.clone()));
            endpoints.push((ports, spki));
            rest = &rest[len..];
        }
        assert!(rest.is_empty());
        for (peer, listener) in listeners.iter().enumerate() {
            assert_eq!(endpoints[index].0[peer],
                listener.as_ref().map_or(0, |io| io.local_addr().unwrap().port()));
        }
        assert_eq!(endpoints[index].1, pin);
        let mut channels: Vec<Option<BlackChpokReviewTlsIo>> = (0..members).map(|_| None).collect();
        let deadline = Instant::now() + Duration::from_secs(15);
        // Each incoming edge has its own listener and exact expected pin.
        // Independent processes may progress at different rates; TCP accept
        // order on a shared listener cannot establish peer identity.
        for (a, b) in (0..members).flat_map(|a| (a+1..members).map(move |b| (a,b))) {
            if index != a && index != b { continue; }
            let peer = if index == a { b } else { a };
            let peer_pin = endpoints[peer].1.clone();
            let io = if index == a {
                if (a, b) == (0, 2) {
                    // Force peer 1 to dial peer 2 first, while peer 2 is
                    // still expecting peer 0. Separate listeners must
                    // preserve the intended pin despite reversed arrival.
                    assert_eq!(blackchpok_mesh_read(channels[1].as_mut().unwrap()), [2]);
                }
                let io = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, endpoints[peer].0[index])),
                    Duration::from_secs(3)).unwrap();
                if (a, b) == (1, 2) {
                    blackchpok_mesh_write(channels[0].as_mut().unwrap(), &[2]);
                }
                io
            } else {
                loop {
                    assert!(Instant::now() < deadline, "Peer accept deadline");
                    match listeners[peer].as_ref().unwrap().accept() {
                        Ok((io, remote)) => { assert!(remote.ip().is_loopback()); break io; }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock =>
                            std::thread::sleep(Duration::from_millis(1)),
                        Err(error) => panic!("Peer accept: {error}"),
                    }
                }
            };
            io.set_nodelay(true).unwrap();
            io.set_nonblocking(true).unwrap();
            let conn = if index == a {
                rustls::Connection::Client(blackchpok_client(Some(key.clone()), peer_pin.clone(), false))
            } else {
                rustls::Connection::Server(blackchpok_server(key.clone(), peer_pin.clone()))
            };
            let gate = BlackChpokHandshakeGate::blackchpok_new(conn, io, peer_pin).unwrap();
            let mut channel = BlackChpokReviewTlsIo::blackchpok_new(gate);
            if index == a {
                assert_eq!(blackchpok_mesh_read(&mut channel), [1]);
            } else {
                blackchpok_mesh_write(&mut channel, &[1]);
            }
            channels[peer] = Some(channel);
        }
        assert_eq!(channels.iter().filter(|channel| channel.is_some()).count(), members - 1);
        channels
    }

    fn blackchpok_mesh_broadcast(index: usize, source: usize, channels: &mut [Option<BlackChpokReviewTlsIo>],
        payload: Option<&[u8]>) -> Vec<u8> {
        if index == source {
            let bytes = payload.expect("Local broadcast");
            for peer in 0..channels.len() {
                if let Some(channel) = channels[peer].as_mut() {
                    if super::blackchpok_validator_protocol::blackchpok_write_frame(channel, bytes).is_err() {
                        channels[peer] = None;
                    }
                }
            }
            bytes.to_vec()
        } else {
            assert!(payload.is_none());
            blackchpok_mesh_read(channels[source].as_mut().unwrap())
        }
    }

    fn blackchpok_mesh_certificate(index: usize, channels: &mut [Option<BlackChpokReviewTlsIo>],
        blocks: &BlackChpokReviewBlocks, phase: BlackChpokVotePhase, value: BlackChpokPhaseValue,
        local: &BlackChpokCommitVote) -> std::io::Result<Option<Vec<u8>>> {
        use blackchpok_crypto::{BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
            blackchpok_consensus_phases::BlackChpokPhaseVotes};
        assert_eq!(local.index as usize, index);
        let mut encoded = local.index.to_be_bytes().to_vec();
        encoded.extend_from_slice(&local.signature);
        let mut votes = BlackChpokPhaseVotes::blackchpok_new(BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap());
        for source in 0..channels.len() {
            // Missing/closed peer is never a vote. Preserve prior durable
            // reservation and do not proceed to precommit without quorum.
            let bytes = if source == index {
                for peer in 0..channels.len() {
                    if let Some(channel) = channels[peer].as_mut() {
                        if super::blackchpok_validator_protocol::blackchpok_write_frame(channel, &encoded).is_err() {
                            channels[peer] = None;
                        }
                    }
                }
                encoded.clone()
            } else {
                let received = channels[source].as_mut().map(|channel|
                    super::blackchpok_validator_protocol::blackchpok_read_frame(channel));
                match received {
                    Some(Ok(bytes)) => bytes,
                    Some(Err(_)) | None => { channels[source] = None; continue; }
                }
            };
            if bytes.len() != 2 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            let observed = u16::from_be_bytes(bytes[..2].try_into().unwrap());
            assert_eq!(observed as usize, source);
            let vote = BlackChpokCommitVote { index: observed, signature: bytes[2..].try_into().unwrap() };
            // Exercise the actual verification path against a corrupted vote
            // before accepting the exact received signature.
            let mut invalid = vote.signature;
            invalid[0] ^= 1;
            assert!(votes.blackchpok_submit(value, BlackChpokCommitVote { index: observed, signature: invalid }).is_err());
            votes.blackchpok_submit(value, vote).unwrap();
            if source < 2 { assert!(votes.blackchpok_certificate(value).is_err()); }
        }
        if votes.blackchpok_count(value) < 3 {
            return Ok(None);
        }
        votes.blackchpok_certificate(value).map(Some).map_err(|_| std::io::ErrorKind::InvalidData.into())
    }

    fn blackchpok_run_peer_mesh(index: usize, roots: &[std::path::PathBuf],
        transport_key: Arc<CertifiedKey>, transport_pin: Vec<u8>, control: &mut BlackChpokReviewTlsIo,
        members: usize, heights: usize) {
        use aws_lc_rs::signature::KeyPair;
        use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
            blackchpok_proposal_exchange::BlackChpokProposalFrame,
            blackchpok_public_archive::BlackChpokPublicBundle,
            blackchpok_storage_lease::{
                blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority as A,
                    BlackChpokPhaseSignerAuthority as S, BlackChpokPhaseScheduler as T},
                blackchpok_phase_lock::{BlackChpokPhaseAction as L, blackchpok_phase_proposal_message},
            }};
        use BlackChpokVotePhase as P;
        let key = Rc::new(PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap());
        let public: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES] = key.public_key().as_ref().try_into().unwrap();
        assert!(matches!((members, heights), (3, 2) | (4, 9)));
        assert_eq!(roots.len(), 4 + heights);
        let listeners: Vec<_> = (0..members).map(|peer| {
            if peer >= index { return None; }
            let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            Some(listener)
        }).collect();
        let mut hello = Vec::new();
        for listener in &listeners {
            let port = listener.as_ref().map_or(0, |io| io.local_addr().unwrap().port());
            hello.extend_from_slice(&port.to_be_bytes());
        }
        hello.extend_from_slice(&public);
        blackchpok_mesh_write(control, &hello);
        let config = blackchpok_mesh_read(control);
        assert!(config.len() > 48);
        let hash = config[..48].try_into().unwrap();
        let blocks = super::blackchpok_review_bootstrap::blackchpok_genesis(&config[48..], hash,
            Some((index as u16, &public))).unwrap();
        let directory = blackchpok_mesh_read(control);
        let mut peers = blackchpok_mesh_channels(index, &listeners, transport_key.clone(), &transport_pin, &directory);
        use blackchpok_crypto::{blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit},
            blackchpok_storage_lease::blackchpok_adaptive_archive::BLACKCHPOK_SEGMENT_WORK_BYTES};
        let gate=Arc::new(BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:2*BLACKCHPOK_SEGMENT_WORK_BYTES,slots:2},
            BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES,slots:1}).unwrap());
        let archive = A::blackchpok_initialize_segmented(&roots[0], &roots[1], blocks,64*1024*1024,1024*1024,gate.clone()).unwrap();
        let vote_key = Rc::clone(&key);
        let signer = S::blackchpok_initialize(archive, index as u16, &roots[2], &roots[3],
            move |message: &[u8]| Ok(blackchpok_testnet_sign(&vote_key, message))).unwrap();
        let mut scheduler = T::blackchpok_new(signer, &roots[3]).unwrap();
        blackchpok_mesh_ack(control, scheduler.blackchpok_floor().unwrap());
        for height in 0..heights {
            // Supervisor supplies only a signed transaction to its designated
            // proposer; other nodes receive a one-byte round start signal.
            let mut input = blackchpok_mesh_read(control);
            if height > 0 && input == [8] {
                // Close every old peer channel at a finalized boundary.
                // Keep provisioned endpoints, pins, signer and archive.
                let before = scheduler.blackchpok_floor().unwrap();
                peers.clear();
                blackchpok_mesh_write(control, &[8]);
                assert_eq!(blackchpok_mesh_read(control), [9]);
                peers = blackchpok_mesh_channels(index, &listeners, transport_key.clone(),
                    &transport_pin, &directory);
                assert_eq!(scheduler.blackchpok_floor().unwrap(), before);
                blackchpok_mesh_write(control, &[9]);
                input = blackchpok_mesh_read(control);
            }
            if height == 1 && input == [7] {
                // Explicitly stop one member between committed blocks.
                blackchpok_mesh_write(control, &[7]);
                return;
            }
            let proposer_index = height % 4;
            let local = if index == proposer_index {
                let blocks = scheduler.blackchpok_blocks().unwrap();
                // The one-byte empty-block sentinel is fixture-only. An
                // invalid wallet record must not consume a vote or advance
                // the floor. Other peers wait for a valid proposal.
                let proposal = loop {
                    let result = if members == 4 && input == [0] {
                        blocks.blackchpok_propose(&[])
                    } else { blocks.blackchpok_propose(&[input.as_slice()]) };
                    match result {
                        Ok(proposal) => break proposal,
                        Err(error) if members == 4 => {
                            let _ = error;
                            blackchpok_mesh_write(control, &[super::blackchpok_validator_protocol::BLACKCHPOK_REJECTED]);
                            input = blackchpok_mesh_read(control);
                        }
                        Err(error) => panic!("Invalid fixture proposal: {error:?}"),
                    }
                };
                let (proposer, _, message) = blackchpok_phase_proposal_message(blocks, 0, &proposal, None).unwrap();
                assert_eq!(proposer as usize, index);
                let signature = blackchpok_testnet_sign(&key, &message);
                Some(BlackChpokProposalFrame { round: 0, valid_round: None, proposal: &proposal,
                    proof: &[], proposer_signature: &signature }.blackchpok_encode().unwrap())
            } else {
                assert_eq!(input, [1]);
                None
            };
            let encoded = blackchpok_mesh_broadcast(index, proposer_index, &mut peers, local.as_deref());
            let decoded = BlackChpokProposalFrame::blackchpok_decode(&encoded).unwrap();
            let value = decoded.blackchpok_verify(scheduler.blackchpok_blocks().unwrap(), 0).unwrap();
            let floor = scheduler.blackchpok_floor().unwrap();
            let receipt = scheduler.blackchpok_reserve(floor, L::PrevoteBlock {
                proposal: decoded.proposal, valid_round: decoded.valid_round, proof: decoded.proof,
                proposer_signature: decoded.proposer_signature,
            }).unwrap();
            blackchpok_mesh_ack(control, receipt.floor);
            let local_vote = scheduler.blackchpok_sign_reserved(receipt.floor).unwrap();
            let Some(prevote) = blackchpok_mesh_certificate(index, &mut peers,
                scheduler.blackchpok_blocks().unwrap(), P::Prevote, value, &local_vote).unwrap() else {
                blackchpok_mesh_write(control, &[0]);
                return;
            };
            let receipt = scheduler.blackchpok_reserve(receipt.floor, L::PrecommitBlock { proof: &prevote }).unwrap();
            blackchpok_mesh_ack(control, receipt.floor);
            let local_vote = scheduler.blackchpok_sign_reserved(receipt.floor).unwrap();
            let Some(precommit) = blackchpok_mesh_certificate(index, &mut peers,
                scheduler.blackchpok_blocks().unwrap(), P::Precommit, value, &local_vote).unwrap() else {
                blackchpok_mesh_write(control, &[0]);
                return;
            };
            let bundle = BlackChpokPublicBundle { round: 0, proposal: decoded.proposal,
                prevote: &prevote, precommit: &precommit }.blackchpok_encode().unwrap();
            let accepted = scheduler.blackchpok_advance(receipt.floor, &roots[height + 4],
                decoded.proposal, 0, &prevote, &precommit).unwrap();
            let segment=scheduler.blackchpok_segment_head().unwrap().unwrap();
            assert_eq!(segment.floor,
                blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted.floor.archive));
            blackchpok_mesh_ack(control, accepted.floor);
            let mut retained=segment.revision.to_be_bytes().to_vec();
            retained.extend_from_slice(&segment.floor.height.to_be_bytes());
            retained.extend_from_slice(&segment.floor.record_digest);
            retained.extend_from_slice(&segment.digest);
            blackchpok_mesh_write(control,&retained);
            assert_eq!(blackchpok_mesh_read(control),retained,"External segment acknowledgment required");
            // Export directly from the still-running durable scheduler,
            // after both supervisor acknowledgments. Do not publish the
            // proposal/certificates merely because they remain in RAM.
            use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor;
            let prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(receipt.floor.archive);
            assert!(scheduler.blackchpok_export_retained(accepted.floor,prior,segment.floor).is_err());
            gate.blackchpok_configure_optional(true).unwrap();
            assert!(scheduler.blackchpok_export_retained(receipt.floor,prior,segment.floor).is_err());
            let exported=scheduler.blackchpok_export_retained(accepted.floor,prior,segment.floor).unwrap();
            assert_eq!(exported.len(),1);
            assert_eq!(exported[0],bundle);
            gate.blackchpok_configure_optional(false).unwrap();
            blackchpok_mesh_write(control,&exported[0]);
        }
        assert_eq!(blackchpok_mesh_read(control), [7]);
        blackchpok_mesh_write(control, &[7]);
    }

    // Four independent validators directly exchange proposals and votes.
    // The supervisor sees only signed wallet records, public bundles and
    // exact durable floor acknowledgments, never validator private keys.
    #[test]
    fn blackchpok_tls_direct_mesh_rotates_wallet_factors_and_replays_native_roles() {
        blackchpok_test_protected_mesh(false,false,false);
    }

    #[test]
    fn blackchpok_tls_direct_mesh_treasury_policy_and_recovery() {
        blackchpok_test_protected_mesh(true,false,false);
    }

    #[test]
    fn blackchpok_tls_direct_mesh_economic_governance_and_native_replay() {
        blackchpok_test_protected_mesh(true,true,false);
    }

    #[test]
    fn blackchpok_tls_direct_mesh_fee_rewards_and_native_replay() {
        blackchpok_test_protected_mesh(true,true,true);
    }

    fn blackchpok_test_protected_mesh(treasury_mode: bool, governed: bool, fee_mode: bool) {
        assert!(!governed || treasury_mode);
        assert!(!fee_mode || governed);
        let _scenario = BLACKCHPOK_PROCESS_SCENARIO_GATE.lock().unwrap_or_else(|error| error.into_inner());
        use aws_lc_rs::{digest::{digest, SHA384}, signature::KeyPair};
        use blackchpok_chain_core::{blackchpok_native_cap, BlackChpokAssetId, BlackChpokOperation, BlackChpokSupplyPolicy,
            blackchpok_chain_admission::{BlackChpokRecoveryAction as A, BlackChpokRecoveryIntent}};
        use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES,
            blackchpok_public_archive::BlackChpokPublicObserver,
            blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor};
        use super::blackchpok_validator_scenario::{BlackChpokValidatorHarness,
            blackchpok_scenario_recoverable_config, blackchpok_scenario_protected_epoch,
            blackchpok_scenario_protected_actor, blackchpok_scenario_recovery,
            blackchpok_scenario_treasury_config,blackchpok_scenario_economic,
            blackchpok_scenario_fee_config,blackchpok_scenario_fees};
        use super::blackchpok_archive_child::{blackchpok_failure, blackchpok_head, blackchpok_hex, blackchpok_success};
        let mut nodes: Vec<_> = (0..4).map(|index| BlackChpokTlsValidatorChild::blackchpok_spawn_config(index, true, true)).collect();
        let key = || PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let primary = key();
        let approval = key();
        let offline = key();
        let new_primary = key();
        let new_approval = key();
        let new_offline = key();
        let treasury_keys = treasury_mode.then(|| (key(), key(), key()));
        let member_keys = treasury_mode.then(|| (key(), key(), key()));
        let reward_keys: Vec<_> = if fee_mode { (0..4).map(|_| (key(),key(),key())).collect() } else { Vec::new() };
        let public_key = |key: &PqdsaKeyPair| -> [u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] {
            key.public_key().as_ref().try_into().unwrap()
        };
        let mut directory = Vec::new();
        let mut public = Vec::new();
        for node in &mut nodes {
            let hello = node.blackchpok_receive();
            assert_eq!(hello.len(), 8 + BLACKCHPOK_ML_DSA_PUBLIC_BYTES);
            let pin = blackchpok_review_pin(&node.root.0.join("child.spki"));
            directory.extend_from_slice(&hello[..8]);
            directory.extend_from_slice(&(pin.len() as u16).to_be_bytes());
            directory.extend_from_slice(&pin);
            public.push(hello[8..].try_into().unwrap());
        }
        let config = if let (Some(treasury),Some(member)) = (&treasury_keys,&member_keys) {
            if fee_mode {
                blackchpok_scenario_fee_config((&primary,&approval,&offline),(&treasury.0,&treasury.1,&treasury.2),
                    (&member.0,&member.1,&member.2),&public,&reward_keys)
            } else {
                blackchpok_scenario_treasury_config((&primary,&approval,&offline),
                    (&treasury.0,&treasury.1,&treasury.2),(&member.0,&member.1,&member.2),&public,governed)
            }
        } else { blackchpok_scenario_recoverable_config(&primary,&approval,&offline,&public) };
        let scope: [u8;48] = digest(&SHA384, &config).as_ref().try_into().unwrap();
        let mut init = scope.to_vec();
        init.extend_from_slice(&config);
        for node in &mut nodes {
            blackchpok_mesh_write(node.channel.as_mut().unwrap(), &init);
            blackchpok_mesh_write(node.channel.as_mut().unwrap(), &directory);
        }
        let archive = BlackChpokPinTestDir::blackchpok_new();
        let anchor = BlackChpokPinTestDir::blackchpok_new();
        let genesis = || super::blackchpok_review_bootstrap::blackchpok_genesis(&config, scope, None).unwrap();
        let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&archive.0, &anchor.0, genesis()).unwrap();
        let initial = observer.blackchpok_identity().unwrap();
        let acknowledge = |nodes: &mut [BlackChpokTlsValidatorChild]| {
            for node in nodes {
                let floor = node.blackchpok_receive();
                node.blackchpok_retain(floor.clone());
                blackchpok_mesh_write(node.channel.as_mut().unwrap(), &floor);
            }
        };
        acknowledge(&mut nodes);
        let asset = if treasury_mode { BlackChpokAssetId::Native }
            else { BlackChpokAssetId::Issued { creator: [1;32], nonce: 0 } };
        let spend = |p: &PqdsaKeyPair, a: &PqdsaKeyPair, epoch, nonce, op| {
            blackchpok_scenario_protected_epoch(p, a, scope, epoch, nonce, op)
        };
        let intent = |action, epoch, nonce, height, replacement| BlackChpokRecoveryIntent {
            scope, network: [9;32], actor: [1;32], epoch, nonce, height, action, replacement,
        };
        let (frames, invalids, expected, metadata) = if fee_mode {
            let treasury = treasury_keys.as_ref().unwrap();
            let fixture = blackchpok_scenario_fees(scope,(&primary,&approval),(&treasury.0,&treasury.1));
            (fixture.frames,fixture.invalids.into_iter().map(|bad| bad.into_iter().next()).collect(),
                fixture.expected,format!("CHPOK 8 {} {} {} 0",blackchpok_native_cap(8).unwrap(),fixture.issued,fixture.burned))
        } else if governed {
            let treasury = treasury_keys.as_ref().unwrap();
            let fixture = blackchpok_scenario_economic(scope,(&primary,&approval),(&treasury.0,&treasury.1));
            (fixture.frames,fixture.invalids.into_iter().map(|bad| bad.into_iter().next()).collect(),
                fixture.expected,format!("CHPOK 8 {} {} {} 0",blackchpok_native_cap(8).unwrap(),fixture.issued,fixture.burned))
        } else if let Some(treasury) = &treasury_keys {
            let mint = |recipient, amount| BlackChpokOperation::Mint { asset, recipient, amount };
            let transfer = |recipient, amount| BlackChpokOperation::Transfer { asset, recipient, amount };
            let burn = |amount| BlackChpokOperation::Burn { asset, amount };
            let treasury_spend = |nonce, op| blackchpok_scenario_protected_actor(
                &treasury.0, &treasury.1, scope, [2;32], 1, nonce, op);
            let recovery = intent(A::ReplacePrimary, 1, 1, 3, public_key(&new_primary));
            let frames = vec![
                treasury_spend(0, transfer([1;32],20)),
                spend(&primary,&approval,1,0,mint([1;32],50)),
                blackchpok_scenario_recovery(&recovery, &[&approval,&offline,&new_primary]),
                treasury_spend(1, transfer([1;32],10)),
                spend(&new_primary,&approval,2,2,mint([2;32],30)),
                spend(&new_primary,&approval,2,3,burn(15)),
                spend(&new_primary,&approval,2,4,mint([3;32],20)),
                spend(&new_primary,&approval,2,5,transfer([3;32],5)),
                treasury_spend(2,burn(5)),
            ];
            let invalids = vec![
                Some(spend(&primary,&approval,1,0,mint([1;32],1))),
                Some(spend(&primary,&approval,1,0,mint([1;32],101))),
                Some(blackchpok_scenario_recovery(&recovery,&[&primary,&offline,&new_primary])),
                Some(spend(&primary,&approval,1,2,mint([1;32],1))),
                Some(spend(&primary,&approval,2,2,mint([2;32],30))),
                Some(spend(&new_primary,&approval,2,3,burn(91))),
                Some(treasury_spend(2,mint([2;32],1))),
                // Expiry is independently tested with 285 unused policy
                // units, a current epoch/nonce, and both valid signatures.
                Some(spend(&new_primary,&approval,2,5,mint([3;32],1))),
                Some(treasury_spend(2,burn(101))),
            ];
            (frames, invalids, vec![([1;32],70u128),([2;32],95),([3;32],30)],
                format!("CHPOK 8 {} 215 20 0",blackchpok_native_cap(8).unwrap()))
        } else {
            let transfer = || BlackChpokOperation::Transfer { asset, recipient: [2;32], amount: 10 };
            let create = spend(&primary, &approval, 1, 0, BlackChpokOperation::CreateAsset {
                symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed });
            let replace_primary = intent(A::ReplacePrimary, 1, 1, 2, public_key(&new_primary));
            let replace_offline = intent(A::ReplaceOffline, 2, 3, 5, public_key(&new_offline));
            let replace_approval = intent(A::ReplaceApproval, 3, 4, 7, public_key(&new_approval));
            let frames = vec![
                create,
                blackchpok_scenario_recovery(&replace_primary, &[&approval, &offline, &new_primary]),
                vec![0],
                spend(&new_primary, &approval, 2, 2, transfer()),
                blackchpok_scenario_recovery(&replace_offline, &[&new_primary, &approval, &new_offline]),
                vec![0],
                blackchpok_scenario_recovery(&replace_approval, &[&new_primary, &new_offline, &new_approval]),
                vec![0],
                spend(&new_primary, &new_approval, 4, 5, transfer()),
            ];
            let invalids = vec![None,
                Some(blackchpok_scenario_recovery(&replace_primary, &[&primary, &offline, &new_primary])),
                Some(spend(&primary, &approval, 1, 2, transfer())),
                Some(spend(&primary, &approval, 2, 2, transfer())),
                Some(blackchpok_scenario_recovery(&replace_offline, &[&new_primary, &offline, &new_offline])),
                None,
                Some(blackchpok_scenario_recovery(&replace_approval, &[&new_primary, &offline, &new_approval])),
                Some(spend(&new_primary, &approval, 3, 5, transfer())),
                Some(spend(&new_primary, &approval, 4, 5, transfer())),
            ];
            (frames, invalids, vec![([1;32],80u128),([2;32],20)], String::from("TEST 2 100 100 0 0"))
        };
        let (issued,burned) = if fee_mode { (165u128,5u128) } else if governed { (180,5) } else { (215,20) };
        assert_eq!(frames.len(),9);
        assert_eq!(invalids.len(),frames.len());
        let mut history = Vec::new();
        for (height, frame) in frames.iter().enumerate() {
            // Break and re-establish all six peer channels during a pending
            // recovery. Retained reservations/committed floors must not move.
            if height == (if treasury_mode { 3 } else { 2 }) {
                let floors: Vec<_> = nodes.iter().map(|node| node.floor.clone()).collect();
                for node in &mut nodes { blackchpok_mesh_write(node.channel.as_mut().unwrap(), &[8]); }
                for node in &mut nodes { assert_eq!(node.blackchpok_receive(), [8]); }
                for node in &mut nodes { blackchpok_mesh_write(node.channel.as_mut().unwrap(), &[9]); }
                for node in &mut nodes { assert_eq!(node.blackchpok_receive(), [9]); }
                assert!(nodes.iter().zip(&floors).all(|(node, floor)| &node.floor == floor));
            }
            let proposer = height % 4;
            // The proposer rejects bad signatures/frozen spends before
            // broadcasting. Then the same slot accepts the exact valid record.
            if let Some(invalid) = &invalids[height] {
                let before = nodes[proposer].floor.clone();
                blackchpok_mesh_write(nodes[proposer].channel.as_mut().unwrap(), invalid);
                assert_eq!(nodes[proposer].blackchpok_receive(), [super::blackchpok_validator_protocol::BLACKCHPOK_REJECTED]);
                assert_eq!(nodes[proposer].floor, before);
            }
            for (index, node) in nodes.iter_mut().enumerate() {
                blackchpok_mesh_write(node.channel.as_mut().unwrap(), if index == proposer { frame } else { &[1] });
            }
            for _ in 0..3 { acknowledge(&mut nodes); }
            blackchpok_mesh_retain_segments(&mut nodes);
            let bundles: Vec<_> = nodes.iter_mut().map(|node| node.blackchpok_receive()).collect();
            assert!(bundles.iter().all(|bundle| bundle == &bundles[0]));
            let previous = observer.blackchpok_identity().unwrap();
            let accepted = observer.blackchpok_ingest(&bundles[0]).unwrap();
            assert_eq!(accepted.head.height, height as u64 + 1);
            let mut identity = accepted.head.height.to_be_bytes().to_vec();
            identity.extend_from_slice(&accepted.head.block);
            identity.extend_from_slice(&accepted.head.state);
            identity.extend_from_slice(&accepted.record_digest);
            for node in &nodes { assert_eq!(&node.floor[8..8 + identity.len()], identity.as_slice()); }
            history.push((previous, accepted, bundles[0].clone()));
        }
        for node in &mut nodes { blackchpok_mesh_write(node.channel.as_mut().unwrap(), &[7]); }
        for node in &mut nodes {
            assert_eq!(node.blackchpok_receive(), [7]);
            blackchpok_mesh_wait_exit(node);
        }
        let final_identity = observer.blackchpok_identity().unwrap();
        assert_eq!(final_identity.head.height, 9);
        let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(final_identity);
        for node in &nodes {
            let restored=blackchpok_mesh_reopen_segment(node,genesis(),final_identity);
            let ledger=restored.blackchpok_blocks().unwrap().blackchpok_ledger();
            assert!(ledger.blackchpok_asset(asset).is_some());
            for &(actor, amount) in &expected {
                assert_eq!(ledger.blackchpok_balance(asset,actor),amount);
            }
            let prior=restored.blackchpok_floor_at(floor.height-1).unwrap();
            assert_eq!(restored.blackchpok_export_range(prior,floor.height).unwrap(),
                observer.blackchpok_export_range(prior,floor.height).unwrap());
            if treasury_mode {
                let native = ledger.blackchpok_asset(BlackChpokAssetId::Native).unwrap();
                assert_eq!(native.lifetime_issued, issued);
                assert_eq!(native.burned, burned);
                assert_eq!(native.blackchpok_circulating().unwrap(), issued-burned);
            }
        }
        // Run native consumers only after validator exit: no in-process
        // authority or access to private signer roots is necessary.
        if let Some(roles) = BlackChpokMeshRolePair::blackchpok_new(&config, &scope, initial) {
            for (previous, accepted, bundle) in &history {
                let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(*previous);
                let next = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(*accepted);
                blackchpok_success(roles.blackchpok_call(true, "ingest-stdin", Some(prior), &[], Some(bundle)),
                    &blackchpok_head(*accepted));
                let exported = roles.blackchpok_call(true, "export", Some(next), &[], None);
                assert!(exported.status.success() && exported.stderr.is_empty());
                assert_eq!(&exported.stdout, bundle);
                let mut damaged = exported.stdout.clone();
                *damaged.last_mut().unwrap() ^= 1;
                blackchpok_failure(roles.blackchpok_call(false, "ingest-stdin", Some(prior), &[], Some(&damaged)), 4);
                blackchpok_success(roles.blackchpok_call(false, "ingest-stdin", Some(prior), &[], Some(&exported.stdout)),
                    &blackchpok_head(*accepted));
            }
            let query = vec![roles.light.clone().into_os_string(), roles.config.clone().into_os_string(),
                roles.hash.clone().into(), roles.light_root.0.clone().into_os_string(),
                roles.light_anchor.0.clone().into_os_string(), final_identity.head.height.to_string().into(),
                blackchpok_hex(&final_identity.head.block).into(), blackchpok_hex(&final_identity.head.state).into(),
                blackchpok_hex(&final_identity.record_digest).into()];
            assert_eq!(super::blackchpok_readonly_client::blackchpok_query(&query).unwrap(),
                blackchpok_head(final_identity).into_bytes());
            if fee_mode {
                let mut expected_policy = blackchpok_head(final_identity)
                    + &format!("BLACKCHPOK_REVIEW_ECONOMIC_V1 2 {} {} 115 500 100 7 0\nBLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 none\n",
                        blackchpok_hex(&[1;32]),blackchpok_hex(&[2;32]));
                expected_policy.push_str("BLACKCHPOK_REVIEW_FEE_V1 10 2 0 0\n");
                expected_policy.push_str(&format!("BLACKCHPOK_REVIEW_REWARDS_V1 {} {} {} {}\n",
                    blackchpok_hex(&[4;32]),blackchpok_hex(&[5;32]),blackchpok_hex(&[6;32]),blackchpok_hex(&[7;32])));
                expected_policy.push_str("BLACKCHPOK_REVIEW_FEE_PENDING_V1 none\n");
                blackchpok_success(roles.blackchpok_call(false,"economic-policy",Some(floor),&[],None),&expected_policy);
            } else if governed {
                let expected_policy = blackchpok_head(final_identity)
                    + &format!("BLACKCHPOK_REVIEW_ECONOMIC_V1 3 {} {} 115 200 30 12 30\nBLACKCHPOK_REVIEW_ECONOMIC_PENDING_V1 none\n",
                        blackchpok_hex(&[1;32]),blackchpok_hex(&[2;32]));
                blackchpok_success(roles.blackchpok_call(false,"economic-policy",Some(floor),&[],None),&expected_policy);
                blackchpok_failure(roles.blackchpok_call(true,"economic-policy",Some(floor),&[],None),2);
            }
            if treasury_mode {
                // Exact local public projection, explicitly retained-only.
                // Nothing is published or connected to the website.
                let snapshot = roles.blackchpok_call(false, "explorer-snapshot", Some(floor), &[], None);
                assert!(snapshot.status.success() && snapshot.stderr.is_empty());
                let expected_json = format!(concat!(
                    "{{\"schema\":\"blackchpok-explorer-review-v1\",",
                    "\"freshness\":\"retained-only\",\"live\":false,",
                    "\"genesis_sha384\":\"{}\",\"height\":9,",
                    "\"block_sha384\":\"{}\",\"state_sha384\":\"{}\",\"record_sha384\":\"{}\",",
                    "\"native\":{{\"symbol\":\"CHPOK\",\"decimals\":8,\"maximum_units\":\"{}\",",
                    "\"issued_units\":\"{}\",\"burned_units\":\"{}\",\"circulating_units\":\"{}\",",
                    "\"mintable\":false}}}}\n"),
                    blackchpok_hex(&scope), blackchpok_hex(&final_identity.head.block),
                    blackchpok_hex(&final_identity.head.state), blackchpok_hex(&final_identity.record_digest),
                    blackchpok_native_cap(8).unwrap(),issued,burned,issued-burned);
                assert_eq!(snapshot.stdout, expected_json.into_bytes());
                blackchpok_failure(roles.blackchpok_call(true, "explorer-snapshot", Some(floor), &[], None), 2);
            }
            for &(account, amount) in &expected {
                let selector = if treasury_mode { String::from("native") }
                    else { format!("{}:0", blackchpok_hex(&[1;32])) };
                let args = [std::ffi::OsString::from(selector), std::ffi::OsString::from(blackchpok_hex(&account))];
                let response = blackchpok_head(final_identity)
                    + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} {metadata}\n");
                blackchpok_success(roles.blackchpok_call(false, "balance", Some(floor), &args, None), &response);
                let mut request = query.clone();
                request.extend(args);
                assert_eq!(super::blackchpok_readonly_client::blackchpok_query(&request).unwrap(), response.into_bytes());
            }
        }
    }

    #[test]
    fn blackchpok_tls_direct_validator_mesh_without_vote_relay() {
        blackchpok_test_peer_mesh(false, false, false);
    }

    #[test]
    fn blackchpok_tls_direct_mesh_preserves_finality_after_peer_loss() {
        blackchpok_test_peer_mesh(true, false, false);
        blackchpok_test_peer_mesh(true, false, true);
    }

    #[test]
    fn blackchpok_tls_direct_mesh_reconnects_and_exports_to_independent_archive() {
        blackchpok_test_peer_mesh(false, true, false);
        blackchpok_test_peer_mesh(false, true, true);
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-NATIVE-ROLE-ENTRY; STATE=IMPLEMENTED_UNVERIFIED
    // The actual independently built, host-leased role executables consume
    // only public evidence, never the validator stores or signing keys.
    struct BlackChpokMeshRolePair {
        chain: std::path::PathBuf,
        light: std::path::PathBuf,
        chain_root: BlackChpokPinTestDir,
        chain_anchor: BlackChpokPinTestDir,
        light_root: BlackChpokPinTestDir,
        light_anchor: BlackChpokPinTestDir,
        _provision: BlackChpokPinTestDir,
        config: std::path::PathBuf,
        hash: String,
    }

    impl BlackChpokMeshRolePair {
        fn blackchpok_new(config: &[u8], hash: &[u8; 48],
            initial: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity)
            -> Option<Self> {
            use super::blackchpok_archive_child::{blackchpok_head, blackchpok_hex, blackchpok_success};
            let chain = std::env::var_os("BLACKCHPOK_CHAIN_REVIEW_EXE");
            let light = std::env::var_os("BLACKCHPOK_LIGHT_NODE_REVIEW_EXE");
            let (chain, light) = match (chain, light) {
                (Some(chain), Some(light)) => (std::path::PathBuf::from(chain), std::path::PathBuf::from(light)),
                (None, None) if std::env::var_os("GITHUB_ACTIONS").is_none() => return None,
                _ => panic!("Native role verification requires both executables"),
            };
            assert!(chain.is_absolute() && light.is_absolute() && chain.is_file() && light.is_file());
            assert_ne!(chain.canonicalize().unwrap(), light.canonicalize().unwrap());
            let provision = BlackChpokPinTestDir::blackchpok_new();
            let path = provision.0.join("blackchpok_public_genesis.bin");
            std::fs::write(&path, config).unwrap();
            let roles = Self { chain, light, chain_root: BlackChpokPinTestDir::blackchpok_new(),
                chain_anchor: BlackChpokPinTestDir::blackchpok_new(),
                light_root: BlackChpokPinTestDir::blackchpok_new(),
                light_anchor: BlackChpokPinTestDir::blackchpok_new(),
                _provision: provision, config: path, hash: blackchpok_hex(hash) };
            for chain in [true, false] {
                blackchpok_success(roles.blackchpok_call(chain, "initialize", None, &[], None),
                    &blackchpok_head(initial));
            }
            Some(roles)
        }

        fn blackchpok_call(&self, chain: bool, mode: &str,
            floor: Option<blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor>,
            extra: &[std::ffi::OsString], input: Option<&[u8]>) -> std::process::Output {
            let (exe, root, anchor) = if chain {
                (&self.chain, &self.chain_root, &self.chain_anchor)
            } else {
                (&self.light, &self.light_root, &self.light_anchor)
            };
            super::blackchpok_archive_child::blackchpok_child_with_prefix(exe, &["review"], mode,
                &self.config, &self.hash, &root.0, &anchor.0, floor, extra, input)
        }
    }

    // The actual native source and consumer retain separate stores. Only
    // public proof frames cross the authenticated loopback transport.
    // Isolated process acceptance only. Private transport keys are generated
    // inside each child and never written to disk or sent to the supervisor.
    #[test]
    fn blackchpok_history_transport_rejects_cancelled_or_revoked_admission(){
        use super::blackchpok_history_transport::{blackchpok_fetch_history,blackchpok_serve_history};
        use super::blackchpok_history_exchange::BlackChpokHistoryRequest;
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor;
        use std::{sync::atomic::AtomicBool,time::{Duration,Instant},io::ErrorKind};
        let request=BlackChpokHistoryRequest::blackchpok_new([1;48],
            BlackChpokPhaseArchiveFloor{height:0,record_digest:[2;48]},
            BlackChpokPhaseArchiveFloor{height:1,record_digest:[3;48]}).unwrap();
        let (key,pin)=blackchpok_ephemeral_identity();
        let (peer,peer_pin)=blackchpok_ephemeral_identity();
        let (client,server)=blackchpok_loopback_pair();
        let deadline=Instant::now()+Duration::from_secs(3);
        assert_eq!(blackchpok_fetch_history(client,key,peer_pin,&request,deadline,&AtomicBool::new(true),&||true)
            .unwrap_err().kind(),ErrorKind::ConnectionAborted);
        assert_eq!(blackchpok_serve_history(server,peer,pin,&request,deadline,&AtomicBool::new(false),&||false,
            ||panic!("revoked exporter called")).unwrap_err().kind(),ErrorKind::PermissionDenied);
    }

    fn blackchpok_history_child_entry() {
        use super::blackchpok_history_exchange::BlackChpokHistoryRequest;
        use super::blackchpok_archive_child::{blackchpok_child_with_prefix, blackchpok_hex};
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor;
        use std::{ffi::OsString, net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream}, path::PathBuf,
            time::{Duration, Instant}};
        let path = |name: &str| {
            let value = PathBuf::from(std::env::var_os(name).expect("Provisioned fixture path"));
            assert!(value.is_absolute());
            value
        };
        let root = path("BLACKCHPOK_HISTORY_CHILD_ROOT");
        let executable = path("BLACKCHPOK_HISTORY_CHILD_EXE");
        let config = path("BLACKCHPOK_HISTORY_CHILD_CONFIG");
        let archive = path("BLACKCHPOK_HISTORY_CHILD_ARCHIVE");
        let anchor = path("BLACKCHPOK_HISTORY_CHILD_ANCHOR");
        let source = match std::env::var("BLACKCHPOK_HISTORY_CHILD_ROLE").unwrap().as_str() {
            "source" => true, "consumer" => false, _ => panic!("Invalid history role"),
        };
        let hash = std::env::var("BLACKCHPOK_HISTORY_CHILD_HASH").unwrap();
        let decode = |text: &str| -> [u8;48] {
            assert_eq!(text.len(), 96);
            assert!(text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
            let mut bytes = [0;48];
            for (index, byte) in bytes.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&text[index*2..index*2+2], 16).unwrap();
            }
            bytes
        };
        let floor = |height: &str, digest: &str| BlackChpokPhaseArchiveFloor {
            height: std::env::var(height).unwrap().parse().unwrap(),
            record_digest: decode(&std::env::var(digest).unwrap()),
        };
        let prior = floor("BLACKCHPOK_HISTORY_CHILD_PRIOR_HEIGHT", "BLACKCHPOK_HISTORY_CHILD_PRIOR_DIGEST");
        let target = floor("BLACKCHPOK_HISTORY_CHILD_TARGET_HEIGHT", "BLACKCHPOK_HISTORY_CHILD_TARGET_DIGEST");
        let source_head = floor("BLACKCHPOK_HISTORY_CHILD_HEAD_HEIGHT", "BLACKCHPOK_HISTORY_CHILD_HEAD_DIGEST");
        assert!(source_head.height >= target.height);
        let interrupt = match std::env::var("BLACKCHPOK_HISTORY_CHILD_INTERRUPT").unwrap().as_str() {
            "0" => false, "1" => true, _ => panic!("Invalid interruption fixture"),
        };
        let request = BlackChpokHistoryRequest::blackchpok_new(decode(&hash), prior, target).unwrap();
        let deadline = Instant::now() + Duration::from_secs(90);
        let (key, pin) = blackchpok_ephemeral_identity();
        let listener = if source {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            std::fs::write(root.join("blackchpok_history_port"), listener.local_addr().unwrap().port().to_be_bytes()).unwrap();
            Some(listener)
        } else { None };
        // The supervisor independently provisions the peer's public pin.
        // The listener port is published before the atomic ready marker.
        let pending = root.join("blackchpok_history_pin_pending");
        std::fs::write(&pending, &pin).unwrap();
        std::fs::rename(pending, root.join("blackchpok_history_pin")).unwrap();
        let peer_path = root.join("blackchpok_history_peer_pin");
        while !peer_path.is_file() {
            assert!(Instant::now() < deadline, "History peer provisioning deadline");
            std::thread::sleep(Duration::from_millis(5));
        }
        let peer = blackchpok_review_pin(&peer_path);
        assert_ne!(peer, pin);
        let stream = if let Some(listener) = listener {
            let stream = loop {
                assert!(Instant::now() < deadline, "History accept deadline");
                match listener.accept() {
                    Ok((stream, address)) => { assert!(address.ip().is_loopback()); break stream; }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock =>
                        std::thread::sleep(Duration::from_millis(5)),
                    Err(error) => panic!("History accept: {error}"),
                }
            };
            stream
        } else {
            let port = u16::from_be_bytes(std::fs::read(root.join("blackchpok_history_port")).unwrap().try_into().unwrap());
            assert_ne!(port, 0);
            let remaining = deadline.checked_duration_since(Instant::now()).unwrap();
            let stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                remaining.min(Duration::from_secs(5))).unwrap();
            stream
        };
        if interrupt {
            stream.set_nodelay(true).unwrap();
            stream.set_nonblocking(true).unwrap();
            let conn=if source{rustls::Connection::Server(blackchpok_server(key,peer.clone()))}
                else{rustls::Connection::Client(blackchpok_client(Some(key),peer.clone(),false))};
            let gate=BlackChpokHandshakeGate::blackchpok_new(conn,stream,peer).unwrap();
            let mut channel=BlackChpokReviewTlsIo::blackchpok_new(gate);
            channel.deadline=deadline;
            if source{
                channel.write_all(&[1]).unwrap();channel.flush().unwrap();
                let mut unexpected=[0;1];assert!(channel.read_exact(&mut unexpected).is_err());
            }else{
                let mut ready=[0;1];channel.read_exact(&mut ready).unwrap();assert_eq!(ready,[1]);
            }
            return;
        }
        use super::blackchpok_history_transport::{blackchpok_serve_history,blackchpok_fetch_history};
        let stop=std::sync::atomic::AtomicBool::new(false);
        let deadline=deadline.min(Instant::now()+Duration::from_secs(60));
        if source {
            let range = [OsString::from(prior.height.to_string()), blackchpok_hex(&prior.record_digest).into(),
                target.height.to_string().into()];
            blackchpok_serve_history(stream,key,peer,&request,deadline,&stop,&||true,|| {
                let result = blackchpok_child_with_prefix(&executable, &["review"], "export-range",
                    &config, &hash, &archive, &anchor, Some(source_head), &range, None);
                if !result.status.success() || !result.stderr.is_empty() {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                Ok(result.stdout)
            }).unwrap();
        } else {
            let envelope=blackchpok_fetch_history(stream,key,peer,&request,deadline,&stop,&||true).unwrap();
            let bundles=request.blackchpok_read_local_response(&mut envelope.as_slice()).unwrap();
            let mut received=Vec::new();
            for bundle in bundles{
                received.extend_from_slice(&(bundle.len() as u32).to_be_bytes());
                received.extend_from_slice(&bundle);
            }
            let args = [OsString::from(target.height.to_string()), blackchpok_hex(&target.record_digest).into()];
            let result = blackchpok_child_with_prefix(&executable, &["review"], "catch-up-stdin",
                &config, &hash, &archive, &anchor, Some(prior), &args, Some(&received));
            assert!(result.status.success() && result.stderr.is_empty());
        }
    }

    struct BlackChpokHistoryChild(std::process::Child);
    impl Drop for BlackChpokHistoryChild {
        fn drop(&mut self) {
            if !matches!(self.0.try_wait(), Ok(Some(_))) { let _ = self.0.kill(); }
            let _ = self.0.wait();
        }
    }

    fn blackchpok_mesh_history_process_range(roles: &BlackChpokMeshRolePair,
        root: &std::path::Path, anchor: &std::path::Path,
        prior: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor,
        target: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor,
        source_head: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor,
        interrupt: bool) {
        use super::blackchpok_archive_child::blackchpok_hex;
        use std::{path::Path, process::{Command, Stdio}, time::{Duration, Instant}};
        assert!(source_head.height >= target.height);
        let source_control = BlackChpokPinTestDir::blackchpok_new();
        let consumer_control = BlackChpokPinTestDir::blackchpok_new();
        let spawn = |role: &str, control: &Path, executable: &Path, archive: &Path, anchor: &Path| {
            BlackChpokHistoryChild(Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "blackchpok_tests::blackchpok_tls_validator_child_entry", "--ignored", "--nocapture"])
                .env("BLACKCHPOK_HISTORY_CHILD_ROOT", control)
                .env("BLACKCHPOK_HISTORY_CHILD_ROLE", role)
                .env("BLACKCHPOK_HISTORY_CHILD_EXE", executable)
                .env("BLACKCHPOK_HISTORY_CHILD_CONFIG", &roles.config)
                .env("BLACKCHPOK_HISTORY_CHILD_ARCHIVE", archive)
                .env("BLACKCHPOK_HISTORY_CHILD_ANCHOR", anchor)
                .env("BLACKCHPOK_HISTORY_CHILD_HASH", &roles.hash)
                .env("BLACKCHPOK_HISTORY_CHILD_PRIOR_HEIGHT", prior.height.to_string())
                .env("BLACKCHPOK_HISTORY_CHILD_PRIOR_DIGEST", blackchpok_hex(&prior.record_digest))
                .env("BLACKCHPOK_HISTORY_CHILD_TARGET_HEIGHT", target.height.to_string())
                .env("BLACKCHPOK_HISTORY_CHILD_TARGET_DIGEST", blackchpok_hex(&target.record_digest))
                .env("BLACKCHPOK_HISTORY_CHILD_HEAD_HEIGHT", source_head.height.to_string())
                .env("BLACKCHPOK_HISTORY_CHILD_HEAD_DIGEST", blackchpok_hex(&source_head.record_digest))
                .env("BLACKCHPOK_HISTORY_CHILD_INTERRUPT", if interrupt { "1" } else { "0" })
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit()).spawn().unwrap())
        };
        let mut source = spawn("source", &source_control.0, &roles.chain, &roles.chain_root.0, &roles.chain_anchor.0);
        let mut consumer = spawn("consumer", &consumer_control.0, &roles.light, root, anchor);
        let deadline = Instant::now() + Duration::from_secs(15);
        let source_pin = source_control.0.join("blackchpok_history_pin");
        let consumer_pin = consumer_control.0.join("blackchpok_history_pin");
        while !source_pin.is_file() || !consumer_pin.is_file() {
            assert!(source.0.try_wait().unwrap().is_none() && consumer.0.try_wait().unwrap().is_none());
            assert!(Instant::now() < deadline, "History process provisioning deadline");
            std::thread::sleep(Duration::from_millis(5));
        }
        let source_pin = blackchpok_review_pin(&source_pin);
        let consumer_pin = blackchpok_review_pin(&consumer_pin);
        assert_ne!(source_pin, consumer_pin);
        let port = std::fs::read(source_control.0.join("blackchpok_history_port")).unwrap();
        assert_eq!(port.len(), 2);
        std::fs::write(consumer_control.0.join("blackchpok_history_port"), port).unwrap();
        // Only public provisioning is relayed. Neither proof frames nor
        // transport private keys ever pass through this supervisor.
        for (control, pin) in [(&source_control.0, consumer_pin), (&consumer_control.0, source_pin)] {
            let pending = control.join("blackchpok_history_peer_pending");
            std::fs::write(&pending, pin).unwrap();
            std::fs::rename(pending, control.join("blackchpok_history_peer_pin")).unwrap();
        }
        // Allow the children's own bounded native CLI calls to finish before
        // the outer supervisor deadline. No automatic restart or replay.
        let deadline = Instant::now() + Duration::from_secs(130);
        loop {
            let a = source.0.try_wait().unwrap();
            let b = consumer.0.try_wait().unwrap();
            if let (Some(a), Some(b)) = (a, b) {
                assert!(a.success() && b.success(), "Independent history process failure");
                break;
            }
            assert!(Instant::now() < deadline, "Independent history process deadline");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn blackchpok_mesh_history_processes(roles: &BlackChpokMeshRolePair,
        initial: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
        checkpoint: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
        accepted: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity) {
        use super::blackchpok_archive_child::{blackchpok_child_with_prefix, blackchpok_head, blackchpok_hex, blackchpok_success, blackchpok_failure};
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor;
        use std::ffi::OsString;
        let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
        let middle = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(checkpoint);
        let target = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
        let root = BlackChpokPinTestDir::blackchpok_new();
        let anchor = BlackChpokPinTestDir::blackchpok_new();
        let call = |mode: &str, floor, extra: &[OsString]|
            blackchpok_child_with_prefix(&roles.light, &["review"], mode, &roles.config,
                &roles.hash, &root.0, &anchor.0, floor, extra, None);
        blackchpok_success(call("initialize", None, &[]), &blackchpok_head(initial));
        use blackchpok_crypto::blackchpok_public_archive::BlackChpokSyncPlan;
        // The independently retained observer supplies every checkpoint.
        // The source is already at block 2; each range target may be older.
        let checkpoints = [prior, middle, target];
        let plan = BlackChpokSyncPlan::blackchpok_new(&checkpoints).unwrap();
        let mut retained = prior;
        let mut interrupted = false;
        while let Some(range) = plan.blackchpok_next(retained).unwrap() {
            let expected = if retained == prior { initial } else { checkpoint };
            blackchpok_success(call("head", Some(retained), &[]), &blackchpok_head(expected));
            blackchpok_failure(call("head", Some(range.target), &[]), 4);
            if retained == middle && !interrupted {
                // Deliberate pre-request disconnect, followed by exact
                // reconciliation. Do not retry an ambiguous publication.
                blackchpok_mesh_history_process_range(roles, &root.0, &anchor.0,
                    range.prior, range.target, target, true);
                blackchpok_success(call("head", Some(retained), &[]), &blackchpok_head(expected));
                blackchpok_failure(call("head", Some(range.target), &[]), 4);
                interrupted = true;
            }
            blackchpok_mesh_history_process_range(roles, &root.0, &anchor.0,
                range.prior, range.target, target, false);
            let expected = if range.target == middle { checkpoint } else { accepted };
            // The actual independently opened native consumer must return
            // all four receipt fields, not merely a successful exit status.
            blackchpok_success(call("head", Some(range.target), &[]), &blackchpok_head(expected));
            blackchpok_failure(call("head", Some(range.prior), &[]), 4);
            retained = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected);
            plan.blackchpok_confirm(range, retained).unwrap();
        }
        assert!(interrupted);
        assert_eq!(retained, target);
        blackchpok_success(call("head", Some(target), &[]), &blackchpok_head(accepted));
        let snapshot = call("explorer-snapshot", Some(target), &[]);
        assert!(snapshot.status.success() && snapshot.stderr.is_empty() && snapshot.stdout.len() <= 1024);
        let snapshot = std::str::from_utf8(&snapshot.stdout).unwrap();
        assert!(snapshot.starts_with("{\"schema\":\"blackchpok-explorer-review-v1\",\"freshness\":\"retained-only\",\"live\":false,"));
        assert!(snapshot.contains(&format!("\"record_sha384\":\"{}\"", blackchpok_hex(&accepted.record_digest))));
        assert!(snapshot.contains("\"height\":2,"));
        blackchpok_failure(call("explorer-snapshot", Some(middle), &[]), 4);
        for (account, amount) in [([1;32], 70u128), ([2;32], 30u128)] {
            let args = [OsString::from(format!("{}:0", blackchpok_hex(&[1;32]))),
                blackchpok_hex(&account).into()];
            let expected = blackchpok_head(accepted)
                + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n");
            blackchpok_success(call("balance", Some(target), &args), &expected);
        }
    }

    // Real separate managed Chain process. Only public fixture authority
    // crosses the supervisor boundary; its private TLS key remains local.
    #[test]
    #[ignore="isolated managed Chain process entrypoint"]
    fn blackchpok_managed_chain_child_entry(){
        use super::blackchpok_history_transport::blackchpok_serve_segmented_loopback;
        use super::blackchpok_history_exchange::BlackChpokHistoryRequest;
        use blackchpok_crypto::{
            blackchpok_native_role_service::blackchpok_native_segmented_service_with,
            blackchpok_service_control::BlackChpokServiceControl,
            blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor,
        };
        use std::{ffi::OsString,net::{TcpListener,Ipv4Addr},path::PathBuf,
            sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
        let root=PathBuf::from(std::env::var_os("BLACKCHPOK_MANAGED_CHAIN_ROOT").unwrap());
        assert!(root.is_absolute()&&root.is_dir());
        let args:Vec<OsString>=(0..12).map(|i|
            std::env::var_os(format!("BLACKCHPOK_MANAGED_CHAIN_ARG_{i}")).unwrap()).collect();
        let floor=|i:usize|{
            let value=std::env::var(format!("BLACKCHPOK_MANAGED_CHAIN_FLOOR_{i}")).unwrap();
            let (height,digest)=value.split_once(':').unwrap();
            assert_eq!(digest.len(),96);
            assert!(digest.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)));
            let mut bytes=[0u8;48];
            for (i,b) in bytes.iter_mut().enumerate(){*b=u8::from_str_radix(&digest[2*i..2*i+2],16).unwrap();}
            BlackChpokPhaseArchiveFloor{height:height.parse().unwrap(),record_digest:bytes}
        };
        let [prior,middle,target]=[floor(0),floor(1),floor(2)];
        assert_eq!(prior.height.checked_add(1),Some(middle.height));
        assert_eq!(middle.height.checked_add(1),Some(target.height));
        let (key,pin)=blackchpok_ephemeral_identity();
        let listener=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();
        std::fs::write(root.join("blackchpok_history_port"),listener.local_addr().unwrap().port().to_be_bytes()).unwrap();
        let pending=root.join("blackchpok_history_pin_pending");
        std::fs::write(&pending,&pin).unwrap();
        std::fs::rename(pending,root.join("blackchpok_history_pin")).unwrap();
        let peer_path=root.join("blackchpok_history_peer_pin");
        let provision=Instant::now()+Duration::from_secs(20);
        while !peer_path.is_file(){
            assert!(Instant::now()<provision,"managed Chain public pin provisioning deadline");
            std::thread::sleep(Duration::from_millis(5));
        }
        let peer=blackchpok_review_pin(&peer_path);
        assert_ne!(peer,pin);
        let stop=AtomicBool::new(false);
        let stop_path=root.join("blackchpok_managed_stop");
        let deadline=Instant::now()+Duration::from_secs(60);
        let mut ready=||std::fs::write(root.join("blackchpok_managed_ready"),b"ready");
        let control=BlackChpokServiceControl::blackchpok_from_host(&stop,&mut ready);
        blackchpok_native_segmented_service_with(&args,control,false,|source,hash,control|{
            for expected in [prior,middle,target]{
                let actual=source.blackchpok_identity_at(expected.height)
                    .map_err(|_|std::io::ErrorKind::InvalidData)?;
                if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(actual)!=expected{
                    return Err(std::io::ErrorKind::PermissionDenied.into());
                }
            }
            let allowed=[
                BlackChpokHistoryRequest::blackchpok_new(hash,prior,middle)?,
                BlackChpokHistoryRequest::blackchpok_new(hash,middle,target)?,
            ];
            blackchpok_serve_segmented_loopback(listener,source,&allowed,key,peer,control,&||{
                if stop_path.is_file(){stop.store(true,Ordering::Release);}
                Instant::now()<deadline
            })
        }).unwrap();
        assert!(stop.load(Ordering::Acquire),"managed Chain must stop cooperatively");
    }

    fn blackchpok_mesh_history_catchup(roles: &BlackChpokMeshRolePair, hash: [u8;48],
        initial: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
        checkpoint: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
        accepted: blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity) {
        use super::blackchpok_history_exchange::BlackChpokHistoryRequest;
        use super::blackchpok_archive_child::{blackchpok_child_with_prefix, blackchpok_head, blackchpok_hex,
            blackchpok_success, blackchpok_failure};
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor;
        use std::ffi::OsString;
        use blackchpok_crypto::blackchpok_discovery_hint::BlackChpokDiscoveryRole as R;
        let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
        let target = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
        let range = [OsString::from(prior.height.to_string()), blackchpok_hex(&prior.record_digest).into(),
            target.height.to_string().into()];
        // Connect the consensus-derived public proof to the existing
        // canonical segmented Chain role. The old per-block store is a
        // fixture source, not the TLS service's history authority.
        let finalized = roles.blackchpok_call(true, "export-range", Some(target), &range, None);
        assert!(finalized.status.success() && finalized.stderr.is_empty());
        let segment_root = BlackChpokPinTestDir::blackchpok_new();
        let segment_anchor = BlackChpokPinTestDir::blackchpok_new();
        let segment_call = |mode: &str, extra: &[OsString], bytes: Option<&[u8]>|
            blackchpok_child_with_prefix(&roles.chain, &["review"], mode, &roles.config,
                &roles.hash, &segment_root.0, &segment_anchor.0, None, extra, bytes);
        let budget: Vec<OsString> = vec!["33554432".into(), "1048576".into()];
        // Verify the exact existing native lease contract before attempting
        // initialization. No test-specific marker creation or fallback.
        let optional = blackchpok_crypto::blackchpok_host_storage::BlackChpokHostStorageLease::blackchpok_claim()
            .expect("Segmented TLS history requires a provisioned, available optional storage lease");
        drop(optional);
        let initial_segment = segment_call("segmented-init", &budget, None);
        assert!(initial_segment.status.success() && initial_segment.stderr.is_empty(),
            "Native segmented initialization failed: status={}, stderr={}",
            initial_segment.status, String::from_utf8_lossy(&initial_segment.stderr));
        let receipt_args = |bytes: &[u8], revision: &str, identity| {
            let text = std::str::from_utf8(bytes).unwrap();
            let mut lines = text.lines();
            let fields: Vec<_> = lines.next().unwrap().split(' ').collect();
            assert_eq!(fields.len(), 6);
            assert_eq!(fields[0], "BLACKCHPOK_ADAPTIVE_HEAD_V1");
            assert_eq!(fields[1], revision);
            let floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity);
            assert_eq!(fields[2], floor.height.to_string());
            assert_eq!(fields[3], blackchpok_hex(&floor.record_digest));
            assert!(fields[4].len() == 96 && fields[4].bytes().all(|b|b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            assert!(fields[5].parse::<u64>().unwrap() <= 33554432);
            assert_eq!(lines.next().unwrap(), blackchpok_head(identity).trim_end());
            assert!(lines.next().is_none());
            let mut args = budget.clone();
            args.extend(fields[1..5].iter().map(|field| OsString::from(*field)));
            args
        };
        let initial_args = receipt_args(&initial_segment.stdout, "0", initial);
        let mut ingest = initial_args.clone();
        ingest.extend([OsString::from(target.height.to_string()), blackchpok_hex(&target.record_digest).into()]);
        let mut invalid = finalized.stdout.clone();
        *invalid.last_mut().unwrap() ^= 1;
        blackchpok_failure(segment_call("segmented-ingest-stdin", &ingest, Some(&invalid)), 4);
        blackchpok_success(segment_call("segmented-head", &initial_args, None),
            std::str::from_utf8(&initial_segment.stdout).unwrap());
        let committed = segment_call("segmented-ingest-stdin", &ingest, Some(&finalized.stdout));
        assert!(committed.status.success() && committed.stderr.is_empty());
        let retained = receipt_args(&committed.stdout, "1", accepted);
        blackchpok_failure(segment_call("segmented-head", &initial_args, None), 4);
        blackchpok_success(segment_call("segmented-head", &retained, None),
            std::str::from_utf8(&committed.stdout).unwrap());
        // Export from the exact independently pinned segment receipt,
        // through the native role after reopening, on the authenticated
        // discovered channel. Never pass the legacy source to the server.
        let mut segment_range = retained.clone();
        segment_range.extend(range);
        segment_range.push(blackchpok_hex(&target.record_digest).into());
        let request = BlackChpokHistoryRequest::blackchpok_new(hash, prior, target).unwrap();
        let mut extra=request.blackchpok_query_frame().unwrap();extra.push(0);
        blackchpok_failure(segment_call("segmented-history-serve-stdin",&segment_range,Some(&extra)),3);
        let mut wrong=segment_range.clone();wrong[9]=blackchpok_hex(&[7;48]).into();
        let wrong_query=BlackChpokHistoryRequest::blackchpok_new(hash,prior,
            BlackChpokPhaseArchiveFloor{height:target.height,record_digest:[7;48]}).unwrap().blackchpok_query_frame().unwrap();
        blackchpok_failure(segment_call("segmented-history-serve-stdin",&wrong,Some(&wrong_query)),4);
        use super::blackchpok_archive_child::{BlackChpokRoleChild,blackchpok_role_protocol::*};
        let mut expected=Vec::new();
        request.blackchpok_write_response(&mut expected,&finalized.stdout).unwrap();
        // Preserve the existing standalone command's acceptance.
        let standalone=segment_call("segmented-history-serve-stdin",&segment_range,Some(&request.blackchpok_query_frame().unwrap()));
        assert!(standalone.status.success()&&standalone.stderr.is_empty());
        assert_eq!(standalone.stdout,expected);
        let mut source=BlackChpokRoleChild::blackchpok_spawn_mode(&roles.chain,"segmented-session",
            &roles.config,&roles.hash,&segment_root.0,&segment_anchor.0,&segment_range);
        assert_eq!(source.blackchpok_receive().unwrap(),blackchpok_head(accepted).into_bytes());
        blackchpok_failure(segment_call("segmented-head",&retained,None),6);
        let mut received=Vec::new();
        // Two independently authenticated connections reuse one native
        // process and one pinned verified source. No second history store.
        for _ in 0..2{
            let native=&mut source;
            let request=&request;
            received=blackchpok_discovered_exchange(hash,R::Chain,move |server|{
                request.blackchpok_relay(server,|query|
                    native.blackchpok_request(BLACKCHPOK_ROLE_HISTORY,accepted,query)
                        .ok_or(std::io::ErrorKind::UnexpectedEof.into())).unwrap();
            },|client|request.blackchpok_fetch_envelope(client).unwrap());
            assert_eq!(received,expected);
        }
        assert_eq!(source.blackchpok_request(BLACKCHPOK_ROLE_HEAD,accepted,&[]).unwrap(),blackchpok_head(accepted).into_bytes());
        assert_eq!(source.blackchpok_request(BLACKCHPOK_ROLE_STOP,accepted,&[]).unwrap(),BLACKCHPOK_ROLE_STOPPED);
        source.blackchpok_exit(0);
        blackchpok_success(segment_call("segmented-head", &retained, None),
            std::str::from_utf8(&committed.stdout).unwrap());
        assert_eq!(std::fs::read_dir(&segment_root.0).unwrap().count(), 2);
        // Use the exact installed role admission path for the TLS
        // review host: same host-wide role lease, genesis check, archive,
        // independent retention and Explorer publication. No extra ledger.
        {
            use blackchpok_crypto::{
                blackchpok_storage_lease::blackchpok_recovery_anchor_store::{BlackChpokHistoryRetention,BlackChpokHistoryReceipt},
                blackchpok_service_control::BlackChpokServiceControl,
            };
            use super::blackchpok_history_transport::{blackchpok_start_retained_loopback,
                blackchpok_resume_retained_loopback,blackchpok_fetch_history};
            use std::{net::{TcpStream,Ipv4Addr,SocketAddr},process::{Command,Stdio},sync::atomic::{AtomicBool,Ordering},time::{Instant,Duration}};
            let mut chain_args=vec!["segmented-offline".into(),roles.config.clone().into_os_string(),roles.hash.clone().into(),
                segment_root.0.clone().into_os_string(),segment_anchor.0.clone().into_os_string()];
            chain_args.extend(retained.iter().cloned());
            chain_args.push("confirm-segmented-offline".into());
            let consumer=BlackChpokPinTestDir::blackchpok_new();
            let consumer_anchor=BlackChpokPinTestDir::blackchpok_new();
            let native=BlackChpokPinTestDir::blackchpok_new();
            let host=BlackChpokPinTestDir::blackchpok_new();
            let cache=BlackChpokPinTestDir::blackchpok_new();
            blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"initialize",
                &roles.config,&roles.hash,&consumer.0,&consumer_anchor.0,None,&[],None),&blackchpok_head(initial));
            let native_profile=[31;48];let host_profile=[32;48];
            drop(BlackChpokHistoryRetention::blackchpok_initialize(&native.0,&consumer.0,&consumer_anchor.0,
                hash,native_profile,prior,true).unwrap());
            let initial_receipt=BlackChpokHistoryRetention::blackchpok_initialize(&host.0,&consumer.0,&consumer_anchor.0,
                hash,host_profile,prior,true).unwrap();
            let revision=initial_receipt.blackchpok_receipt(hash).unwrap().revision;
            drop(initial_receipt);
            let light_args=vec!["retained-offline".into(),roles.config.clone().into_os_string(),roles.hash.clone().into(),
                consumer.0.clone().into_os_string(),consumer_anchor.0.clone().into_os_string(),
                prior.height.to_string().into(),blackchpok_hex(&prior.record_digest).into(),native.0.clone().into_os_string(),
                blackchpok_hex(&native_profile).into(),revision.to_string().into(),host.0.clone().into_os_string(),
                blackchpok_hex(&host_profile).into(),cache.0.clone().into_os_string(),"confirm-retained-offline".into()];
            // A second independent retained fixture starts with both
            // durable intents recorded but no successor block published.
            // It must resume through TLS, then continue without duplicate
            // application or implicit authority adoption.
            let interrupted=BlackChpokPinTestDir::blackchpok_new();
            let interrupted_anchor=BlackChpokPinTestDir::blackchpok_new();
            let interrupted_native=BlackChpokPinTestDir::blackchpok_new();
            let interrupted_host=BlackChpokPinTestDir::blackchpok_new();
            let interrupted_cache=BlackChpokPinTestDir::blackchpok_new();
            blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"initialize",
                &roles.config,&roles.hash,&interrupted.0,&interrupted_anchor.0,None,&[],None),&blackchpok_head(initial));
            // Post-publication restart must never re-fetch or apply the
            // same block. Exercise archive-only, archive+anchor and native
            // completion with the supervisor intent still pending.
            {
                use blackchpok_crypto::{
                    blackchpok_native_role_service::blackchpok_native_resume_service_with,
                    blackchpok_public_archive::BlackChpokPublicBundle,
                    blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockStore,
                };
                let middle=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(checkpoint);
                let range=[prior.height.to_string().into(),blackchpok_hex(&prior.record_digest).into(),
                    middle.height.to_string().into()];
                let first=roles.blackchpok_call(true,"export-range",Some(target),&range,None);
                assert!(first.status.success()&&first.stderr.is_empty());
                let length=u32::from_be_bytes(first.stdout[..4].try_into().unwrap()) as usize;
                assert_eq!(first.stdout.len(),4+length);
                let bundle=BlackChpokPublicBundle::blackchpok_decode(&first.stdout[4..]).unwrap();
                let request=BlackChpokHistoryRequest::blackchpok_new(hash,prior,middle).unwrap();
                let mut first_envelope=Vec::new();
                request.blackchpok_write_response(&mut first_envelope,&first.stdout).unwrap();
                // 0..2: published exact target; 3: damaged publication;
                // 4: valid but unauthorized suffix; 5: publication
                // without native intent; 6: host intent before native.
                for stage in 0..7{
                    let a=BlackChpokPinTestDir::blackchpok_new();
                    let b=BlackChpokPinTestDir::blackchpok_new();
                    let n=BlackChpokPinTestDir::blackchpok_new();
                    let h=BlackChpokPinTestDir::blackchpok_new();
                    let v=BlackChpokPinTestDir::blackchpok_new();
                    blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"initialize",
                        &roles.config,&roles.hash,&a.0,&b.0,None,&[],None),&blackchpok_head(initial));
                    let mut native_retention=BlackChpokHistoryRetention::blackchpok_initialize(
                        &n.0,&a.0,&b.0,hash,native_profile,prior,true).unwrap();
                    let mut supervisor=BlackChpokHistoryRetention::blackchpok_initialize(
                        &h.0,&a.0,&b.0,hash,host_profile,prior,true).unwrap();
                    supervisor.blackchpok_begin(hash,middle).unwrap();
                    if !matches!(stage,5|6){native_retention.blackchpok_begin(hash,middle).unwrap();}
                    if stage==0{
                        let config=std::fs::read(&roles.config).unwrap();
                        let genesis=super::blackchpok_review_bootstrap::blackchpok_genesis(&config,hash,None).unwrap();
                        let mut archive=BlackChpokPhaseBlockStore::blackchpok_claim(&a.0,genesis,initial).unwrap();
                        let receipt=archive.blackchpok_publish(initial,bundle.proposal,bundle.round,bundle.prevote,bundle.precommit).unwrap();
                        assert_eq!(receipt.identity,checkpoint);
                    }else if stage!=6{
                        let (floor,bytes,identity)=if stage==4{(target,finalized.stdout.as_slice(),accepted)}
                            else{(middle,first.stdout.as_slice(),checkpoint)};
                        let args=[floor.height.to_string().into(),blackchpok_hex(&floor.record_digest).into()];
                        blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"catch-up-stdin",
                            &roles.config,&roles.hash,&a.0,&b.0,Some(prior),&args,Some(bytes)),&blackchpok_head(identity));
                    }
                    if stage==3{
                        let path=a.0.join("blackchpok_review_0000000000000001.bin");
                        let mut bytes=std::fs::read(&path).unwrap();
                        bytes[0]^=1;std::fs::write(path,bytes).unwrap();
                    }
                    if stage==2{native_retention.blackchpok_complete(middle).unwrap();}
                    drop(native_retention);drop(supervisor);
                    let mut args=light_args.clone();
                    args[3]=a.0.clone().into_os_string();args[4]=b.0.clone().into_os_string();
                    args[7]=n.0.clone().into_os_string();args[10]=h.0.clone().into_os_string();
                    args[12]=v.0.clone().into_os_string();
                    args.extend(["resume-target".into(),middle.height.to_string().into(),
                        blackchpok_hex(&middle.record_digest).into()]);
                    // Invalid states must leave all canonical records and
                    // both journals byte-for-byte intact, without dialing.
                    if matches!(stage,3|4|5){
                        let snapshot=||{
                            let mut records=std::collections::BTreeMap::new();
                            for root in [&a.0,&b.0,&n.0,&h.0]{
                                for entry in std::fs::read_dir(root).unwrap(){
                                    let path=entry.unwrap().path();
                                    if path.extension().is_some_and(|s|s=="bin"){
                                        records.insert(path.clone(),std::fs::read(path).unwrap());
                                    }
                                }
                            }
                            records
                        };
                        let before=snapshot();
                        assert!(!before.is_empty());
                        let stop=AtomicBool::new(false);
                        let mut ready=||panic!("invalid recovery became ready");
                        assert!(blackchpok_native_resume_service_with(&args,
                            BlackChpokServiceControl::blackchpok_from_host(&stop,&mut ready),
                            |_,_|panic!("invalid publication must not fetch"),
                            |_,_,_,_,_|panic!("invalid publication escaped recovery")).is_err());
                        assert_eq!(snapshot(),before);
                        continue;
                    }
                    // A pre-native crash needs exactly one read; all
                    // already-published states and repeats need none.
                    let fetches=std::cell::Cell::new(0usize);
                    for attempt in 0..2{
                        let stop=AtomicBool::new(false);
                        let mut ready=||Ok(());
                        blackchpok_native_resume_service_with(&args,BlackChpokServiceControl::blackchpok_from_host(&stop,&mut ready),
                            |query,_|{
                                assert_eq!(stage,6,"published block must not be fetched again");
                                assert_eq!(attempt,0);
                                assert_eq!(query.blackchpok_query_frame().unwrap(),request.blackchpok_query_frame().unwrap());
                                fetches.set(fetches.get()+1);
                                Ok(first_envelope.clone())
                            },
                            |role,sync,retention,config,_|{
                                assert_eq!(config,hash);
                                assert_eq!(sync.blackchpok_retained(),Some(middle));
                                assert_eq!(retention.blackchpok_receipt(hash).unwrap(),
                                    BlackChpokHistoryReceipt{revision:revision+2,floor:middle});
                                role.blackchpok_verify_direct_readiness(retention)
                            }).unwrap();
                    }
                    assert_eq!(fetches.get(),usize::from(stage==6));
                    blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"head",
                        &roles.config,&roles.hash,&a.0,&b.0,Some(middle),&[],None),&blackchpok_head(checkpoint));
                    if stage==6{
                        use blackchpok_crypto::blackchpok_native_role_service::blackchpok_native_resume_file_with;
                        let a=BlackChpokPinTestDir::blackchpok_new();
                        let b=BlackChpokPinTestDir::blackchpok_new();
                        let n=BlackChpokPinTestDir::blackchpok_new();
                        let h=BlackChpokPinTestDir::blackchpok_new();
                        let v=BlackChpokPinTestDir::blackchpok_new();
                        let proof=BlackChpokPinTestDir::blackchpok_new();
                        let proof_path=proof.0.join("blackchpok_history_resume_envelope.bin");
                        std::fs::write(&proof_path,&first_envelope).unwrap();
                        blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"initialize",
                            &roles.config,&roles.hash,&a.0,&b.0,None,&[],None),&blackchpok_head(initial));
                        let native_retention=BlackChpokHistoryRetention::blackchpok_initialize(
                            &n.0,&a.0,&b.0,hash,native_profile,prior,true).unwrap();
                        let mut supervisor=BlackChpokHistoryRetention::blackchpok_initialize(
                            &h.0,&a.0,&b.0,hash,host_profile,prior,true).unwrap();
                        supervisor.blackchpok_begin(hash,middle).unwrap();
                        drop(native_retention);drop(supervisor);
                        let mut file_args=light_args.clone();
                        file_args[3]=a.0.clone().into_os_string();file_args[4]=b.0.clone().into_os_string();
                        file_args[7]=n.0.clone().into_os_string();file_args[10]=h.0.clone().into_os_string();
                        file_args[12]=v.0.clone().into_os_string();
                        file_args.extend(["resume-target".into(),middle.height.to_string().into(),
                            blackchpok_hex(&middle.record_digest).into()]);
                        let stop=AtomicBool::new(false);
                        let mut ready=||Ok(());
                        blackchpok_native_resume_file_with(&file_args,&proof_path,
                            BlackChpokServiceControl::blackchpok_from_host(&stop,&mut ready),
                            |role,sync,retention,config,_|{
                                assert_eq!(config,hash);
                                assert_eq!(sync.blackchpok_retained(),Some(middle));
                                assert_eq!(retention.blackchpok_receipt(hash).unwrap(),
                                    BlackChpokHistoryReceipt{revision:revision+2,floor:middle});
                                role.blackchpok_verify_direct_readiness(retention)
                            }).unwrap();
                        blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"head",
                            &roles.config,&roles.hash,&a.0,&b.0,Some(middle),&[],None),&blackchpok_head(checkpoint));
                    }
                }
            }
            // The independent consensus observer, not the TLS source,
            // supplies every identity including the intermediate checkpoint.
            let plan=[initial,checkpoint,accepted];
            let source_control=BlackChpokPinTestDir::blackchpok_new();
            let (client_key,client_pin)=blackchpok_ephemeral_identity();
            let mut command=Command::new(std::env::current_exe().unwrap());
            command.args(["--exact","blackchpok_tests::blackchpok_managed_chain_child_entry","--ignored","--nocapture"])
                .env("BLACKCHPOK_MANAGED_CHAIN_ROOT",&source_control.0)
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit());
            assert_eq!(chain_args.len(),12);
            for (i,arg) in chain_args.iter().enumerate(){
                command.env(format!("BLACKCHPOK_MANAGED_CHAIN_ARG_{i}"),arg);
            }
            for (i,identity) in plan.iter().enumerate(){
                let floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(*identity);
                command.env(format!("BLACKCHPOK_MANAGED_CHAIN_FLOOR_{i}"),
                    format!("{}:{}",floor.height,blackchpok_hex(&floor.record_digest)));
            }
            let mut source=BlackChpokHistoryChild(command.spawn().unwrap());
            let deadline=Instant::now()+Duration::from_secs(60);
            let pin_path=source_control.0.join("blackchpok_history_pin");
            let ready_path=source_control.0.join("blackchpok_managed_ready");
            let provision=Instant::now()+Duration::from_secs(15);
            while !pin_path.is_file(){
                assert!(source.0.try_wait().unwrap().is_none()&&Instant::now()<provision,
                    "managed Chain pin deadline");
                std::thread::sleep(Duration::from_millis(5));
            }
            let server_pin=blackchpok_review_pin(&pin_path);
            assert_ne!(client_pin,server_pin);
            let port=u16::from_be_bytes(std::fs::read(source_control.0.join("blackchpok_history_port"))
                .unwrap().try_into().unwrap());
            assert_ne!(port,0);
            let endpoint=SocketAddr::from((Ipv4Addr::LOCALHOST,port));
            let pending=source_control.0.join("blackchpok_history_peer_pending");
            std::fs::write(&pending,&client_pin).unwrap();
            std::fs::rename(pending,source_control.0.join("blackchpok_history_peer_pin")).unwrap();
            while !ready_path.is_file(){
                assert!(source.0.try_wait().unwrap().is_none()&&Instant::now()<deadline,
                    "managed Chain readiness deadline");
                std::thread::sleep(Duration::from_millis(5));
            }
            // A second native Chain process cannot reopen the retained
            // store while the managed listener owns the actual role lease.
            blackchpok_failure(segment_call("segmented-head",&retained,None),6);
            let stop=AtomicBool::new(false);
            {
                let stop_ref=&stop;
                let interrupted_ref=&interrupted.0;let interrupted_anchor_ref=&interrupted_anchor.0;
                let interrupted_native_ref=&interrupted_native.0;let interrupted_host_ref=&interrupted_host.0;
                let interrupted_cache_ref=&interrupted_cache.0;

                    let unknown=BlackChpokHistoryRequest::blackchpok_new(hash,prior,target).unwrap();
                    assert!(blackchpok_fetch_history(TcpStream::connect_timeout(&endpoint,Duration::from_secs(2)).unwrap(),
                        client_key.clone(),server_pin.clone(),&unknown,Instant::now()+Duration::from_secs(10),
                        stop_ref,&||true).is_err());
                    let middle_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(plan[1]);
                    for (root,pin) in [(interrupted_native_ref,native_profile),(interrupted_host_ref,host_profile)]{
                        let mut retained=BlackChpokHistoryRetention::blackchpok_initialize(root,interrupted_ref,
                            interrupted_anchor_ref,hash,pin,prior,true).unwrap();
                        assert_eq!(retained.blackchpok_receipt(hash).unwrap().revision,revision);
                        retained.blackchpok_begin(hash,middle_floor).unwrap();
                    }
                    let mut resume_args=light_args.clone();
                    resume_args[3]=interrupted_ref.clone().into_os_string();
                    resume_args[4]=interrupted_anchor_ref.clone().into_os_string();
                    resume_args[7]=interrupted_native_ref.clone().into_os_string();
                    resume_args[10]=interrupted_host_ref.clone().into_os_string();
                    resume_args[12]=interrupted_cache_ref.clone().into_os_string();
                    resume_args.extend(["resume-target".into(),middle_floor.height.to_string().into(),
                        blackchpok_hex(&middle_floor.record_digest).into()]);
                    let interrupted_stop=AtomicBool::new(false);
                    let recovered_views=std::cell::Cell::new(0);
                    let mut recovered_ready=||{assert_eq!(recovered_views.get(),1);Ok(())};
                    blackchpok_resume_retained_loopback(&resume_args,endpoint,client_key.clone(),server_pin.clone(),
                        BlackChpokServiceControl::blackchpok_from_host(&interrupted_stop,&mut recovered_ready),
                        Duration::from_millis(250),2,&||Instant::now()<deadline,
                        |_,_|Ok(Some(plan.to_vec())),
                        |receipt,identity,snapshot|{
                            let index=recovered_views.get();
                            assert_eq!(identity,plan[index+1]);
                            assert_eq!(receipt.revision,revision+2*(index as u64+1));
                            assert!(std::str::from_utf8(snapshot).unwrap().contains("\"freshness\":\"retained-only\""));
                            recovered_views.set(index+1);
                            if identity==accepted{interrupted_stop.store(true,Ordering::Release);}
                            Ok(())
                        }).unwrap();
                    assert_eq!(recovered_views.get(),2);
                    // Fail closed before opening stores when host admission
                    // or bounds are invalid. No read plan, publication or
                    // readiness callback may run on those paths.
                    for (poll,steps,admitted,expected) in [
                        (Duration::from_millis(249),2,true,std::io::ErrorKind::InvalidInput),
                        (Duration::from_millis(250),0,true,std::io::ErrorKind::InvalidInput),
                        (Duration::from_millis(250),2,false,std::io::ErrorKind::PermissionDenied),
                    ]{
                        let mut forbidden_ready=||panic!("invalid transport must not announce ready");
                        let error=blackchpok_start_retained_loopback(&light_args,endpoint,
                            client_key.clone(),server_pin.clone(),
                            BlackChpokServiceControl::blackchpok_from_host(stop_ref,&mut forbidden_ready),
                            poll,steps,&||admitted,|_,_|panic!("invalid transport must not select"),
                            |_,_,_|panic!("invalid transport must not publish")).unwrap_err();
                        assert_eq!(error.kind(),expected);
                    }
                    // Revocation during initial publication must not allow
                    // readiness or another fetch. The retained head remains
                    // unchanged and a subsequent independently admitted start
                    // can acquire the same role lease.
                    let admitted=std::cell::Cell::new(true);
                    let mut forbidden_ready=||panic!("revoked transport must not announce ready");
                    let revoked=blackchpok_start_retained_loopback(&light_args,endpoint,
                        client_key.clone(),server_pin.clone(),
                        BlackChpokServiceControl::blackchpok_from_host(stop_ref,&mut forbidden_ready),
                        Duration::from_millis(250),2,&||admitted.get(),
                        |_,_|panic!("revoked transport must not select"),
                        |receipt,identity,_|{
                            assert_eq!(receipt.floor,prior);
                            assert_eq!(identity,initial);
                            admitted.set(false);
                            Ok(())
                        }).unwrap_err();
                    assert_eq!(revoked.kind(),std::io::ErrorKind::PermissionDenied);
                    let views=std::cell::Cell::new(0);
                    let mut ready=||{assert_eq!(views.get(),1);Ok(())};
                    blackchpok_start_retained_loopback(&light_args,endpoint,client_key,server_pin,
                        BlackChpokServiceControl::blackchpok_from_host(stop_ref,&mut ready),
                        Duration::from_millis(250),2,&||Instant::now()<deadline,
                        |_,_|Ok(Some(plan.to_vec())),
                        |receipt,identity,snapshot|{
                            assert!(std::str::from_utf8(snapshot).unwrap().contains("\"freshness\":\"retained-only\""));
                            let index=views.get();
                            assert_eq!(identity,plan[index]);
                            assert_eq!(receipt.revision,revision+2*index as u64);
                            assert_eq!(receipt.floor,BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity));
                            views.set(index+1);
                            if identity==accepted{stop_ref.store(true,Ordering::Release);}
                            Ok(())
                        }).unwrap();
                    assert_eq!(views.get(),3);
                    let retained=BlackChpokHistoryRetention::blackchpok_claim(
                        &host.0,&consumer.0,&consumer_anchor.0,hash,host_profile,prior,
                        BlackChpokHistoryReceipt{revision:revision+4,floor:target}).unwrap();
                    assert_eq!(retained.blackchpok_receipt(hash).unwrap(),BlackChpokHistoryReceipt{revision:revision+4,floor:target});
                    drop(retained);
            }
            // Normal cooperative stop is mandatory. The child guard
            // terminates only a failed or abandoned isolated test process.
            std::fs::write(source_control.0.join("blackchpok_managed_stop"),b"stop").unwrap();
            let stopped=Instant::now()+Duration::from_secs(10);
            loop{
                if let Some(status)=source.0.try_wait().unwrap(){
                    assert!(status.success(),"managed Chain child failed");
                    break;
                }
                assert!(Instant::now()<stopped,"managed Chain cooperative stop deadline");
                std::thread::sleep(Duration::from_millis(5));
            }
            // Native binaries can reopen after both shared service leases
            // are released; a second writer never overlapped either role.
            blackchpok_success(segment_call("segmented-head",&retained,None),
                std::str::from_utf8(&committed.stdout).unwrap());
            blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"head",
                &roles.config,&roles.hash,&consumer.0,&consumer_anchor.0,Some(target),&[],None),&blackchpok_head(accepted));
            blackchpok_success(blackchpok_child_with_prefix(&roles.light,&["review"],"head",
                &roles.config,&roles.hash,&interrupted.0,&interrupted_anchor.0,Some(target),&[],None),&blackchpok_head(accepted));
        }
        // This Light Node missed the entire two-block history. It cannot
        // derive the target from the same peer; use the retained test receipt.
        let root = BlackChpokPinTestDir::blackchpok_new();
        let anchor = BlackChpokPinTestDir::blackchpok_new();
        let call = |mode: &str, floor, extra: &[OsString], bytes: Option<&[u8]>|
            blackchpok_child_with_prefix(&roles.light, &["review"], mode, &roles.config,
                &roles.hash, &root.0, &anchor.0, floor, extra, bytes);
        blackchpok_success(call("initialize", None, &[], None), &blackchpok_head(initial));
        let target_args = [OsString::from(target.height.to_string()), blackchpok_hex(&target.record_digest).into()];
        let mut damaged = finalized.stdout.clone();
        *damaged.last_mut().unwrap() ^= 1;
        blackchpok_failure(call("catch-up-stdin", Some(prior), &target_args, Some(&damaged)), 4);
        let mut damaged_envelope=received.clone();*damaged_envelope.last_mut().unwrap()^=1;
        blackchpok_failure(call("history-catch-up-stdin",Some(prior),&target_args,Some(&damaged_envelope)),3);
        let mut trailing=received.clone();trailing.push(0);
        blackchpok_failure(call("history-catch-up-stdin",Some(prior),&target_args,Some(&trailing)),3);
        blackchpok_success(call("head", Some(prior), &[], None), &blackchpok_head(initial));
        blackchpok_success(call("history-catch-up-stdin", Some(prior), &target_args, Some(&received)),
            &blackchpok_head(accepted));
        blackchpok_failure(call("history-catch-up-stdin", Some(prior), &target_args, Some(&received)), 4);
        blackchpok_failure(call("head", Some(prior), &[], None), 4);
        blackchpok_success(call("head", Some(target), &[], None), &blackchpok_head(accepted));
        // The independent Light Node is also the Explorer authority for
        // this exact retained history. No TLS freshness claim or signer.
        let snapshot = call("explorer-snapshot", Some(target), &[], None);
        assert!(snapshot.status.success() && snapshot.stderr.is_empty() && snapshot.stdout.len() <= 1024);
        let snapshot = std::str::from_utf8(&snapshot.stdout).unwrap();
        assert!(snapshot.starts_with("{\"schema\":\"blackchpok-explorer-review-v1\",\"freshness\":\"retained-only\",\"live\":false,"));
        assert!(snapshot.contains(&format!("\"record_sha384\":\"{}\"", blackchpok_hex(&accepted.record_digest))));
        assert!(snapshot.contains(&format!("\"height\":{},", target.height)));
        blackchpok_failure(call("explorer-snapshot", Some(prior), &[], None), 4);
        // Exercise the same native consumer and Explorer over an owned
        // persistent pipe, retaining the one-shot regression above.
        let persistent_root=BlackChpokPinTestDir::blackchpok_new();
        let persistent_anchor=BlackChpokPinTestDir::blackchpok_new();
        let persistent_call=|mode,floor|blackchpok_child_with_prefix(&roles.light,&["review"],mode,
            &roles.config,&roles.hash,&persistent_root.0,&persistent_anchor.0,floor,&[],None);
        blackchpok_success(persistent_call("initialize",None),&blackchpok_head(initial));
        let prior_args=[OsString::from(prior.height.to_string()),blackchpok_hex(&prior.record_digest).into()];
        let mut consumer=BlackChpokRoleChild::blackchpok_spawn_mode(&roles.light,"history-session",
            &roles.config,&roles.hash,&persistent_root.0,&persistent_anchor.0,&prior_args);
        assert_eq!(consumer.blackchpok_receive().unwrap(),blackchpok_head(initial).into_bytes());
        let mut payload=target.height.to_be_bytes().to_vec();
        payload.extend_from_slice(&target.record_digest);
        payload.extend_from_slice(&received);
        assert_eq!(consumer.blackchpok_request(BLACKCHPOK_ROLE_HISTORY,initial,&payload).unwrap(),blackchpok_head(accepted).into_bytes());
        for _ in 0..2{
            assert_eq!(consumer.blackchpok_request(BLACKCHPOK_ROLE_EXPLORER,accepted,&[]).unwrap(),snapshot.as_bytes());
        }
        assert_eq!(consumer.blackchpok_request(BLACKCHPOK_ROLE_HISTORY,initial,&payload),None);
        consumer.blackchpok_exit(4);
        blackchpok_success(persistent_call("head",Some(target)),&blackchpok_head(accepted));
        for (account, amount) in [([1;32], 70u128), ([2;32], 30u128)] {
            let args = [OsString::from(format!("{}:0", blackchpok_hex(&[1;32]))),
                blackchpok_hex(&account).into()];
            let expected = blackchpok_head(accepted)
                + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n");
            blackchpok_success(call("balance", Some(target), &args, None), &expected);
        }
    }

    fn blackchpok_test_peer_mesh(lose_peer: bool, reconnect: bool, protected: bool) {
        let _scenario = BLACKCHPOK_PROCESS_SCENARIO_GATE.lock().unwrap_or_else(|error| error.into_inner());
        assert!(!(lose_peer && reconnect));
        use aws_lc_rs::{digest::{digest, SHA384}, signature::KeyPair};
        use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokOperation, BlackChpokSupplyPolicy};
        use blackchpok_crypto::{BLACKCHPOK_ML_DSA_PUBLIC_BYTES, blackchpok_public_archive::BlackChpokPublicObserver};
        use super::blackchpok_validator_scenario::BlackChpokValidatorHarness;
        use super::blackchpok_archive_child::{blackchpok_child, blackchpok_failure,
            blackchpok_head, blackchpok_hex, blackchpok_success};
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor;
        let mut nodes: Vec<_> = (0..3).map(|index| BlackChpokTlsValidatorChild::blackchpok_spawn_mode(index, true)).collect();
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let device = protected.then(|| PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap());
        let mut directory = Vec::new();
        let mut public: Vec<[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES]> = Vec::new();
        for node in &mut nodes {
            let hello = node.blackchpok_receive();
            assert_eq!(hello.len(), 6 + BLACKCHPOK_ML_DSA_PUBLIC_BYTES);
            let pin = blackchpok_review_pin(&node.root.0.join("child.spki"));
            directory.extend_from_slice(&hello[..6]);
            directory.extend_from_slice(&(pin.len() as u16).to_be_bytes());
            directory.extend_from_slice(&pin);
            public.push(hello[6..].try_into().unwrap());
        }
        let offline = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        public.push(offline.public_key().as_ref().try_into().unwrap());
        drop(offline);
        let config = super::blackchpok_validator_scenario::blackchpok_scenario_config(
            &actor, device.as_ref(), &public);
        let hash: [u8; 48] = digest(&SHA384, &config).as_ref().try_into().unwrap();
        let mut init = hash.to_vec();
        init.extend_from_slice(&config);
        for node in &mut nodes {
            let control = node.channel.as_mut().unwrap();
            blackchpok_mesh_write(control, &init);
            blackchpok_mesh_write(control, &directory);
        }
        let archive = BlackChpokPinTestDir::blackchpok_new();
        let anchor = BlackChpokPinTestDir::blackchpok_new();
        let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&archive.0, &anchor.0,
            super::blackchpok_review_bootstrap::blackchpok_genesis(&config, hash, None).unwrap()).unwrap();
        // Exercise the existing independently built public archive process
        // with evidence produced by the real direct mesh, not synthesized
        // certificates. It receives no signer keys or mutable node paths.
        let executable = std::env::var_os("BLACKCHPOK_ARCHIVE_REVIEW_EXE").map(std::path::PathBuf::from);
        if reconnect && std::env::var_os("GITHUB_ACTIONS").is_some() {
            assert!(executable.is_some(), "CI must supply the native archive child");
        }
        let consumer = if reconnect {
            executable.as_ref().map(|exe| {
                assert!(exe.is_absolute() && exe.is_file());
                let root = BlackChpokPinTestDir::blackchpok_new();
                let anchor = BlackChpokPinTestDir::blackchpok_new();
                let provision = BlackChpokPinTestDir::blackchpok_new();
                let config_path = provision.0.join("blackchpok_public_genesis.bin");
                std::fs::write(&config_path, &config).unwrap();
                let digest = blackchpok_hex(&hash);
                blackchpok_success(blackchpok_child(exe, "initialize", &config_path, &digest,
                    &root.0, &anchor.0, None, &[], None),
                    &blackchpok_head(observer.blackchpok_identity().unwrap()));
                (root, anchor, provision, config_path, digest)
            })
        } else { None };
        let roles = if reconnect {
            BlackChpokMeshRolePair::blackchpok_new(&config, &hash, observer.blackchpok_identity().unwrap())
        } else { None };
        // Retain the final export and prior receipt for the offline
        // catch-up step, after every validator process has exited.
        let mut deferred = None;
        let initial_identity = observer.blackchpok_identity().unwrap();
        let acknowledge = |nodes: &mut [BlackChpokTlsValidatorChild]| {
            for node in nodes {
                let floor = node.blackchpok_receive();
                node.blackchpok_retain(floor.clone());
                blackchpok_mesh_write(node.channel.as_mut().unwrap(), &floor);
            }
        };
        acknowledge(&mut nodes);
        let asset = BlackChpokAssetId::Issued { creator: [1; 32], nonce: 0 };
        let frames = [
            super::blackchpok_validator_scenario::blackchpok_scenario_frame(&actor, device.as_ref(), hash,
                0, BlackChpokOperation::CreateAsset {
                    symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed }),
            super::blackchpok_validator_scenario::blackchpok_scenario_frame(&actor, device.as_ref(), hash,
                1, BlackChpokOperation::Transfer { asset, recipient: [2; 32], amount: 30 }),
        ];
        for (height, frame) in frames.iter().enumerate() {
            if reconnect && height == 1 {
                // Barrier prevents any new handshake before every old
                // data-plane connection is gone. The control plane retains
                // its original absolute deadline and no keys are rotated.
                let floors: Vec<_> = nodes.iter().map(|node| node.floor.clone()).collect();
                for node in &mut nodes { blackchpok_mesh_write(node.channel.as_mut().unwrap(), &[8]); }
                for node in &mut nodes { assert_eq!(node.blackchpok_receive(), [8]); }
                for node in &mut nodes { blackchpok_mesh_write(node.channel.as_mut().unwrap(), &[9]); }
                for node in &mut nodes { assert_eq!(node.blackchpok_receive(), [9]); }
                assert!(nodes.iter().zip(&floors).all(|(node, floor)| &node.floor == floor));
            }
            if lose_peer && height == 1 {
                blackchpok_mesh_write(nodes[2].channel.as_mut().unwrap(), &[7]);
                assert_eq!(nodes[2].blackchpok_receive(), [7]);
                blackchpok_mesh_wait_exit(&mut nodes[2]);
                for (index, node) in nodes[..2].iter_mut().enumerate() {
                    blackchpok_mesh_write(node.channel.as_mut().unwrap(),
                        if index == height { frame.as_slice() } else { &[1] });
                }
                acknowledge(&mut nodes[..2]);
                // Two validators may reserve and sign prevotes but cannot
                // form a three-member quorum or advance the archive.
                for node in &mut nodes[..2] {
                    assert_eq!(node.blackchpok_receive(), [0]);
                    blackchpok_mesh_wait_exit(node);
                }
                let retained = observer.blackchpok_identity().unwrap();
                assert_eq!(retained.head.height, 1);
                for node in &nodes {
                    let recovered=blackchpok_mesh_reopen_segment(node,
                        super::blackchpok_review_bootstrap::blackchpok_genesis(&config,hash,None).unwrap(),retained);
                    let ledger=recovered.blackchpok_blocks().unwrap().blackchpok_ledger();
                    assert!(ledger.blackchpok_asset(asset).is_some());
                    assert_eq!(ledger.blackchpok_balance(asset,[1;32]),100);
                    assert_eq!(ledger.blackchpok_balance(asset,[2;32]),0);
                    let prior=recovered.blackchpok_floor_at(0).unwrap();
                    assert_eq!(recovered.blackchpok_export_range(prior,1).unwrap(),
                        observer.blackchpok_export_range(prior,1).unwrap());
                }
                return;
            }
            for (index, node) in nodes.iter_mut().enumerate() {
                blackchpok_mesh_write(node.channel.as_mut().unwrap(), if index == height { frame.as_slice() } else { &[1] });
            }
            // Only durable floor receipts and acknowledgments travel on the
            // control plane while consensus data flows directly between peers.
            for _ in 0..3 { acknowledge(&mut nodes); }
            blackchpok_mesh_retain_segments(&mut nodes);
            let bundles: Vec<_> = nodes.iter_mut().map(|node| node.blackchpok_receive()).collect();
            assert!(bundles.iter().all(|bundle| bundle == &bundles[0]));
            let previous = observer.blackchpok_identity().unwrap();
            let accepted = observer.blackchpok_ingest(&bundles[0]).unwrap();
            if let (Some(exe), Some((root, anchor, _, config_path, digest))) = (&executable, &consumer) {
                let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(previous);
                let current = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
                let mut invalid = bundles[0].clone();
                *invalid.last_mut().unwrap() ^= 1;
                blackchpok_failure(blackchpok_child(exe, "ingest-stdin", config_path, digest,
                    &root.0, &anchor.0, Some(prior), &[], Some(&invalid)), 4);
                blackchpok_success(blackchpok_child(exe, "ingest-stdin", config_path, digest,
                    &root.0, &anchor.0, Some(prior), &[], Some(&bundles[0])), &blackchpok_head(accepted));
                blackchpok_failure(blackchpok_child(exe, "ingest-stdin", config_path, digest,
                    &root.0, &anchor.0, Some(current), &[], Some(&bundles[1])), 4);
            }
            if let Some(roles) = &roles {
                let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(previous);
                let next = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
                let mut damaged = bundles[0].clone();
                *damaged.last_mut().unwrap() ^= 1;
                blackchpok_failure(roles.blackchpok_call(true, "ingest-stdin", Some(prior),
                    &[], Some(&damaged)), 4);
                blackchpok_success(roles.blackchpok_call(true, "ingest-stdin", Some(prior),
                    &[], Some(&bundles[0])), &blackchpok_head(accepted));
                blackchpok_failure(roles.blackchpok_call(true, "export", Some(prior), &[], None), 4);
                let export = roles.blackchpok_call(true, "export", Some(next), &[], None);
                assert!(export.status.success() && export.stderr.is_empty());
                assert_eq!(export.stdout, bundles[0]);
                blackchpok_failure(roles.blackchpok_call(false, "export", Some(prior), &[], None), 2);
                if height == 0 {
                    blackchpok_failure(roles.blackchpok_call(false, "ingest-stdin", Some(prior),
                        &[], Some(&damaged)), 4);
                    blackchpok_success(roles.blackchpok_call(false, "ingest-stdin", Some(prior),
                        &[], Some(&export.stdout)), &blackchpok_head(accepted));
                    blackchpok_failure(roles.blackchpok_call(false, "ingest-stdin", Some(next),
                        &[], Some(&export.stdout)), 4);
                } else {
                    // Light Node deliberately misses block 2. It must
                    // reject a floor it has never retained, rather than
                    // reporting Chain's latest head without verification.
                    blackchpok_failure(roles.blackchpok_call(false, "head", Some(next), &[], None), 4);
                    blackchpok_success(roles.blackchpok_call(false, "head", Some(prior), &[], None),
                        &blackchpok_head(previous));
                    deferred = Some((export.stdout, previous, accepted));
                }
            }
            assert_eq!(accepted.head.height, height as u64 + 1);
            let mut identity = accepted.head.height.to_be_bytes().to_vec();
            identity.extend_from_slice(&accepted.head.block);
            identity.extend_from_slice(&accepted.head.state);
            identity.extend_from_slice(&accepted.record_digest);
            for node in &nodes { assert_eq!(&node.floor[8..8 + identity.len()], identity.as_slice()); }
        }
        assert_eq!(observer.blackchpok_balance(asset, [1; 32]).unwrap().unwrap().amount, 70);
        assert_eq!(observer.blackchpok_balance(asset, [2; 32]).unwrap().unwrap().amount, 30);
        if let (Some(exe), Some((root, anchor, _, config_path, digest))) = (&executable, &consumer) {
            let identity = observer.blackchpok_identity().unwrap();
            let current = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity);
            for (account, amount) in [([1; 32], 70u128), ([2; 32], 30u128)] {
                let selector = format!("{}:0", blackchpok_hex(&[1; 32]));
                let args = [std::ffi::OsString::from(selector), std::ffi::OsString::from(blackchpok_hex(&account))];
                let expected = blackchpok_head(identity)
                    + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n");
                blackchpok_success(blackchpok_child(exe, "balance", config_path, digest,
                    &root.0, &anchor.0, Some(current), &args, None), &expected);
            }
        }
        for node in &mut nodes { blackchpok_mesh_write(node.channel.as_mut().unwrap(), &[7]); }
        for node in &mut nodes {
            assert_eq!(node.blackchpok_receive(), [7]);
            blackchpok_mesh_wait_exit(node);
        }
        // Reopen the actual validator storage in the normal/reconnect
        // scenario as well, using only the supervisor's retained receipt.
        let final_identity=observer.blackchpok_identity().unwrap();
        for node in &nodes{
            let recovered=blackchpok_mesh_reopen_segment(node,
                super::blackchpok_review_bootstrap::blackchpok_genesis(&config,hash,None).unwrap(),final_identity);
            let prior=recovered.blackchpok_floor_at(0).unwrap();
            assert_eq!(recovered.blackchpok_export_range(prior,final_identity.head.height).unwrap(),
                observer.blackchpok_export_range(prior,final_identity.head.height).unwrap());
        }
        if let Some(roles) = roles {
            assert!(nodes.iter_mut().all(|node| node.child.try_wait().unwrap().is_some()));
            let (bytes, previous, accepted) = deferred.expect("Deferred final proof");
            blackchpok_mesh_history_catchup(&roles, hash, initial_identity, previous, accepted);
            blackchpok_mesh_history_processes(&roles, initial_identity, previous, accepted);
            let prior = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(previous);
            let current = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
            // Reopen Chain without any running validators, and check that
            // its independently retained export is still exactly available.
            let exported = roles.blackchpok_call(true, "export", Some(current), &[], None);
            assert!(exported.status.success() && exported.stderr.is_empty());
            assert_eq!(exported.stdout, bytes);
            let mut damaged = exported.stdout.clone();
            *damaged.last_mut().unwrap() ^= 1;
            blackchpok_failure(roles.blackchpok_call(false, "ingest-stdin", Some(prior),
                &[], Some(&damaged)), 4);
            blackchpok_success(roles.blackchpok_call(false, "head", Some(prior), &[], None),
                &blackchpok_head(previous));
            blackchpok_success(roles.blackchpok_call(false, "ingest-stdin", Some(prior),
                &[], Some(&exported.stdout)), &blackchpok_head(accepted));
            blackchpok_failure(roles.blackchpok_call(false, "ingest-stdin", Some(current),
                &[], Some(&exported.stdout)), 4);
            blackchpok_failure(roles.blackchpok_call(false, "head", Some(prior), &[], None), 4);
            blackchpok_success(roles.blackchpok_call(false, "head", Some(current), &[], None),
                &blackchpok_head(accepted));
            // The exact same std-only client module used by BlackChpok IDE
            // queries the actual native Light Node, with no ledger dependency.
            use super::blackchpok_readonly_client::{blackchpok_query, BlackChpokQueryError, BlackChpokReadonlySession};
            let query = vec![roles.light.clone().into_os_string(), roles.config.clone().into_os_string(),
                roles.hash.clone().into(), roles.light_root.0.clone().into_os_string(),
                roles.light_anchor.0.clone().into_os_string(), accepted.head.height.to_string().into(),
                blackchpok_hex(&accepted.head.block).into(), blackchpok_hex(&accepted.head.state).into(),
                blackchpok_hex(&accepted.record_digest).into()];
            assert_eq!(blackchpok_query(&query).unwrap(), blackchpok_head(accepted).into_bytes());
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut session = BlackChpokReadonlySession::blackchpok_open(&query, &cancel).unwrap();
            for _ in 0..63 {
                session.blackchpok_check_alive(&cancel).unwrap();
                assert_eq!(session.blackchpok_read(&cancel).unwrap(), blackchpok_head(accepted).into_bytes());
            }
            assert!(session.blackchpok_exhausted());
            assert_eq!(session.blackchpok_read(&cancel), Err(BlackChpokQueryError::Arguments));
            // The same real Light Node retains its lease across reads.
            assert_eq!(blackchpok_query(&query), Err(BlackChpokQueryError::Role(6)));
            session.blackchpok_stop(&cancel).unwrap();
            assert_eq!(blackchpok_query(&query).unwrap(), blackchpok_head(accepted).into_bytes());
            let mut wrong = query.clone();
            wrong[7] = "ff".repeat(48).into();
            assert_eq!(blackchpok_query(&wrong), Err(BlackChpokQueryError::Scope));
            assert!(matches!(BlackChpokReadonlySession::blackchpok_open(&wrong, &cancel),
                Err(BlackChpokQueryError::Scope)));
            wrong = query.clone();
            wrong[5] = previous.head.height.to_string().into();
            wrong[6] = blackchpok_hex(&previous.head.block).into();
            wrong[7] = blackchpok_hex(&previous.head.state).into();
            wrong[8] = blackchpok_hex(&previous.record_digest).into();
            assert_eq!(blackchpok_query(&wrong), Err(BlackChpokQueryError::Role(4)));
            for (account, amount) in [([1; 32], 70u128), ([2; 32], 30u128)] {
                let selector = format!("{}:0", blackchpok_hex(&[1; 32]));
                let args = [std::ffi::OsString::from(selector),
                    std::ffi::OsString::from(blackchpok_hex(&account))];
                let expected = blackchpok_head(accepted)
                    + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n");
                blackchpok_success(roles.blackchpok_call(false, "balance", Some(current), &args, None), &expected);
                blackchpok_failure(roles.blackchpok_call(true, "balance", Some(current), &args, None), 2);
                let mut request = query.clone();
                request.extend(args);
                assert_eq!(blackchpok_query(&request).unwrap(), expected.as_bytes());
                let mut session = BlackChpokReadonlySession::blackchpok_open(&request, &cancel).unwrap();
                assert_eq!(session.blackchpok_read(&cancel).unwrap(), expected.as_bytes());
                assert_eq!(session.blackchpok_read(&cancel).unwrap(), expected.as_bytes());
                session.blackchpok_stop(&cancel).unwrap();
            }
            let mut session = BlackChpokReadonlySession::blackchpok_open(&query, &cancel).unwrap();
            cancel.store(true, std::sync::atomic::Ordering::Release);
            assert_eq!(session.blackchpok_read(&cancel), Err(BlackChpokQueryError::Cancelled));
            drop(session);
            assert_eq!(blackchpok_query(&query).unwrap(), blackchpok_head(accepted).into_bytes());
        }
    }

    fn blackchpok_mesh_wait_exit(node: &mut BlackChpokTlsValidatorChild) {
        node.channel.take();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(status) = node.child.try_wait().unwrap() { assert!(status.success()); break; }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn blackchpok_tls_integrated_testnet_two_blocks_durable_signers_and_readonly_replay() {
        let _scenario = BLACKCHPOK_PROCESS_SCENARIO_GATE.lock().unwrap_or_else(|error| error.into_inner());
        use blackchpok_chain_core::{BlackChpokAssetId, BlackChpokOperation, BlackChpokSupplyPolicy};
        use blackchpok_crypto::{
            blackchpok_consensus_phases::BlackChpokPhaseIngress,
            blackchpok_storage_lease::{
                blackchpok_phase_block_store::{BlackChpokPhaseArchiveAuthority as A,
                    BlackChpokPhaseArchiveFloor, BlackChpokPhaseSignerAuthority as S,
                    BlackChpokPhaseScheduler as T},
                blackchpok_phase_lock::{BlackChpokPhaseAction as L, blackchpok_phase_proposal_message},
            },
        };
        use blackchpok_crypto::blackchpok_proposal_exchange::{
            BlackChpokProposalFrame, BLACKCHPOK_PROPOSAL_HEADER_BYTES, blackchpok_proposal_frame_len,
        };
        use BlackChpokVotePhase as P;
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys: Vec<_> = (0..4).map(|_| PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()).collect();
        // Each of three validators owns separate archive, archive anchor,
        // signer anchor and a new private phase root for each parent.
        // The fourth configured validator never signs in this scenario.
        let roots: Vec<Vec<_>> = (0..3).map(|_| (0..6).map(|_| BlackChpokPinTestDir::blackchpok_new()).collect()).collect();
        use blackchpok_crypto::{blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit,BlackChpokResourceLane},
            blackchpok_storage_lease::blackchpok_adaptive_archive::BLACKCHPOK_SEGMENT_WORK_BYTES};
        let gates:Vec<_>=(0..3).map(|_|Arc::new(BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:2*BLACKCHPOK_SEGMENT_WORK_BYTES,slots:2},
            BlackChpokResourceLimit{bytes:BLACKCHPOK_SEGMENT_WORK_BYTES,slots:1}).unwrap())).collect();
        let mut schedulers = Vec::new();
        let mut last_priors=Vec::new();
        let mut last_segment_priors=Vec::new();
        for i in 0..3 {
            let archive = A::blackchpok_initialize_segmented(&roots[i][0].0, &roots[i][1].0,
                blackchpok_test_genesis(&actor, &keys),32*1024*1024,1024*1024,gates[i].clone()).unwrap();
            let key = &keys[i];
            let signer = S::blackchpok_initialize(archive, i as u16, &roots[i][2].0, &roots[i][3].0,
                move |message: &[u8]| Ok(blackchpok_testnet_sign(key, message))).unwrap();
            schedulers.push(T::blackchpok_new(signer, &roots[i][3].0).unwrap());
        }
        let observer_root = BlackChpokPinTestDir::blackchpok_new();
        let observer_anchor = BlackChpokPinTestDir::blackchpok_new();
        use blackchpok_crypto::blackchpok_public_archive::{BlackChpokPublicBundle, BlackChpokPublicObserver};
        let mut observer = BlackChpokPublicObserver::blackchpok_initialize(&observer_root.0, &observer_anchor.0,
            blackchpok_test_genesis(&actor, &keys)).unwrap();
        let (mut exporter, mut consumer) = blackchpok_channel_pair();
        use super::blackchpok_archive_child::{blackchpok_child, blackchpok_config,
            blackchpok_head, blackchpok_hex, blackchpok_success, blackchpok_failure};
        // Native CI must bridge the exact received TLS proof bytes to an
        // independently built child. Local fixture runs without a child
        // retain the original in-process observer coverage.
        let executable = std::env::var_os("BLACKCHPOK_ARCHIVE_REVIEW_EXE").map(std::path::PathBuf::from);
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            assert!(executable.is_some(), "CI must supply the native archive child");
        }
        let child = executable.as_ref().map(|exe| {
            assert!(exe.is_absolute() && exe.is_file());
            let root = BlackChpokPinTestDir::blackchpok_new();
            let anchor = BlackChpokPinTestDir::blackchpok_new();
            let provision = BlackChpokPinTestDir::blackchpok_new();
            let config = provision.0.join("blackchpok_public_genesis.bin");
            let bytes = blackchpok_config(&actor, &keys);
            let hash = blackchpok_hex(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384, &bytes).as_ref());
            std::fs::write(&config, bytes).unwrap();
            blackchpok_success(blackchpok_child(exe, "initialize", &config, &hash,
                &root.0, &anchor.0, None, &[], None), &blackchpok_head(observer.blackchpok_identity().unwrap()));
            (root, anchor, provision, config, hash)
        });
        // One authenticated history connection and one native consumer
        // span both distinct finalizations. Preserve the standalone
        // archive child and raw proof corruption checks above.
        use super::blackchpok_history_exchange::{BlackChpokHistoryRequest,BlackChpokHistorySync};
        use super::blackchpok_archive_child::{blackchpok_child_with_prefix,BlackChpokRoleChild,
            blackchpok_role_protocol::{BLACKCHPOK_ROLE_HISTORY,BLACKCHPOK_ROLE_EXPLORER,
                BLACKCHPOK_ROLE_STOP,BLACKCHPOK_ROLE_STOPPED}};
        let history_config=blackchpok_config(&actor,&keys);
        let history_hash:[u8;48]=aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384,&history_config)
            .as_ref().try_into().unwrap();
        let light_exe=std::env::var_os("BLACKCHPOK_LIGHT_NODE_REVIEW_EXE").map(std::path::PathBuf::from);
        if std::env::var_os("GITHUB_ACTIONS").is_some(){
            assert!(light_exe.is_some(),"CI must supply the native Light Node");
        }
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryReceipt;
        let native_retention=BlackChpokPinTestDir::blackchpok_new();
        let profile=[91;48]; // Synthetic supervisor scope, not a production credential.
        let native_profile=[94;48]; // Separate native scope, not a clone of the supervisor.
        let receipt_line=|receipt:BlackChpokHistoryReceipt,identity|format!("BLACKCHPOK_HISTORY_RECEIPT_V1 {} {} {}\n{}",
            receipt.revision,receipt.floor.height,blackchpok_hex(&receipt.floor.record_digest),blackchpok_head(identity));
        let native_extra=|receipt:BlackChpokHistoryReceipt,cache:&std::path::Path|->Vec<std::ffi::OsString>{
            vec![receipt.floor.height.to_string().into(),blackchpok_hex(&receipt.floor.record_digest).into(),
                native_retention.0.as_os_str().to_owned(),blackchpok_hex(&native_profile).into(),
                receipt.revision.to_string().into(),cache.as_os_str().to_owned()]
        };
        let mut native_history=light_exe.map(|exe|{
            assert!(exe.is_absolute()&&exe.is_file());
            let root=BlackChpokPinTestDir::blackchpok_new();
            let anchor=BlackChpokPinTestDir::blackchpok_new();
            let provision=BlackChpokPinTestDir::blackchpok_new();
            let config=provision.0.join("blackchpok_public_genesis.bin");
            std::fs::write(&config,&history_config).unwrap();
            let hash=blackchpok_hex(&history_hash);
            let initial=observer.blackchpok_identity().unwrap();
            let provision_args=[native_retention.0.as_os_str().to_owned(),blackchpok_hex(&native_profile).into(),
                "provision-history-retention".into()];
            blackchpok_failure(blackchpok_child_with_prefix(&exe,&["review"],"history-retention-init",
                &config,&hash,&root.0,&anchor.0,None,&provision_args,None),4);
            assert!(std::fs::read_dir(&root.0).unwrap().next().is_none());
            assert!(std::fs::read_dir(&anchor.0).unwrap().next().is_none());
            assert!(std::fs::read_dir(&native_retention.0).unwrap().next().is_none());
            blackchpok_success(blackchpok_child_with_prefix(&exe,&["review"],"initialize",
                &config,&hash,&root.0,&anchor.0,None,&[],None),&blackchpok_head(initial));
            let receipt=BlackChpokHistoryReceipt{revision:0,floor:BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial)};
            blackchpok_success(blackchpok_child_with_prefix(&exe,&["review"],"history-retention-init",
                &config,&hash,&root.0,&anchor.0,None,&provision_args,None),&receipt_line(receipt,initial));
            let cache=BlackChpokPinTestDir::blackchpok_new();
            let session=BlackChpokRoleChild::blackchpok_spawn_mode(&exe,"history-retained-session",
                &config,&hash,&root.0,&anchor.0,&native_extra(receipt,&cache.0));
            assert_eq!(session.blackchpok_receive().unwrap(),receipt_line(receipt,initial).into_bytes());
            (exe,root,anchor,provision,config,hash,cache,session)
        });
        // Reconnect authenticates the same independently provisioned pins.
        // The synthetic fixture never learns or rotates trust from a peer.
        let (history_client_key,history_client_pin)=blackchpok_ephemeral_identity();
        let (history_server_key,history_server_pin)=blackchpok_ephemeral_identity();
        let (history_client,history_server,history_peer)=blackchpok_channel_pair_with_keys(
            history_client_key.clone(),history_client_pin.clone(),history_server_key.clone(),history_server_pin.clone());
        use blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryRetention;
        let history_genesis=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(observer.blackchpok_identity().unwrap());
        let retention_root=BlackChpokPinTestDir::blackchpok_new();
        let retention_archive=native_history.as_ref().map(|entry|entry.1.0.clone()).unwrap_or_else(||observer_root.0.clone());
        let retention_anchor=native_history.as_ref().map(|entry|entry.2.0.clone()).unwrap_or_else(||observer_anchor.0.clone());
        assert!(BlackChpokHistoryRetention::blackchpok_initialize(&retention_archive,&retention_archive,&retention_anchor,
            history_hash,profile,history_genesis,true).is_err());
        let mut history_retention=BlackChpokHistoryRetention::blackchpok_initialize(&retention_root.0,
            &retention_archive,&retention_anchor,history_hash,profile,history_genesis,true).unwrap();
        let mut history_receipt=history_retention.blackchpok_receipt(history_hash).unwrap();
        let mut history_prior_receipt=history_receipt;
        let mut history_sync=BlackChpokHistorySync::blackchpok_new(history_hash,history_genesis).unwrap();
        let mut history_identities=vec![observer.blackchpok_identity().unwrap()];
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(60);
        let mut history_source=BlackChpokReviewTlsIo{channel:history_server,deadline};
        let mut history_sink=BlackChpokReviewTlsIo{channel:history_client,deadline};
        // Keep the original full-ledger equality regression independently
        // of the public consumer's deliberately narrow query facade.
        let mut reference = blackchpok_test_review(&actor, &keys);
        let (mut hosts, sessions) = {
            let blocks: Vec<_> = schedulers.iter().map(|scheduler| scheduler.blackchpok_blocks().unwrap()).collect();
            blackchpok_testnet_connect(&blocks)
        };
        let origin = std::time::Instant::now();
        let mut local: Vec<_> = (0..3).map(|_| {
            let limits = BlackChpokShieldLimits { sessions: 1, frame_bytes: 65_536,
                global_burst: 32, session_burst: 16, faults: 2, fault_window_ms: 1000, cooldown_ms: 2000 };
            let mut ingress = BlackChpokPhaseIngress::blackchpok_new(limits, 0).unwrap();
            ingress.blackchpok_register([77; 32], 0).unwrap();
            ingress
        }).collect();
        let asset = BlackChpokAssetId::Issued { creator: [1; 32], nonce: 0 };
        let frames = [
            blackchpok_testnet_frame(&actor, 0, BlackChpokOperation::CreateAsset {
                symbol: "TEST".into(), decimals: 2, initial: 100, policy: BlackChpokSupplyPolicy::Fixed }),
            blackchpok_testnet_frame(&actor, 1, BlackChpokOperation::Transfer {
                asset, recipient: [2; 32], amount: 30 }),
        ];
        for (height, frame) in frames.iter().enumerate() {
            let proposal = schedulers[height].blackchpok_blocks().unwrap().blackchpok_propose(&[frame.as_slice()]).unwrap();
            let (proposer, value, message) = blackchpok_phase_proposal_message(
                schedulers[height].blackchpok_blocks().unwrap(), 0, &proposal, None).unwrap();
            assert_eq!(proposer as usize, height);
            let proposer_signature = blackchpok_testnet_sign(&keys[proposer as usize], &message);
            let encoded = BlackChpokProposalFrame { round: 0, valid_round: None,
                proposal: &proposal, proof: &[], proposer_signature: &proposer_signature }.blackchpok_encode().unwrap();
            let mut votes = Vec::new();
            for (i, scheduler) in schedulers.iter_mut().enumerate() {
                let floor = scheduler.blackchpok_floor().unwrap();
                let received = if i == proposer as usize {
                    encoded.clone()
                } else {
                    // Dedicated proof/proposal lane; vote sockets and quotas
                    // remain untouched. Ephemeral pinned identities only.
                    let (mut sender, mut receiver) = blackchpok_channel_pair();
                    let mut invalid = encoded.clone();
                    *invalid.last_mut().unwrap() ^= 1;
                    let bad = blackchpok_testnet_frame_transfer(&mut sender, &mut receiver, &invalid,
                        BLACKCHPOK_PROPOSAL_HEADER_BYTES, |header| blackchpok_proposal_frame_len(header).unwrap());
                    let bad = BlackChpokProposalFrame::blackchpok_decode(&bad).unwrap();
                    assert!(bad.blackchpok_verify(scheduler.blackchpok_blocks().unwrap(),
                        scheduler.blackchpok_state().unwrap().round).is_err());
                    assert_eq!(scheduler.blackchpok_floor().unwrap(), floor);
                    blackchpok_testnet_frame_transfer(&mut sender, &mut receiver, &encoded,
                        BLACKCHPOK_PROPOSAL_HEADER_BYTES, |header| blackchpok_proposal_frame_len(header).unwrap())
                };
                let decoded = BlackChpokProposalFrame::blackchpok_decode(&received).unwrap();
                assert_eq!(decoded.blackchpok_verify(scheduler.blackchpok_blocks().unwrap(),
                    scheduler.blackchpok_state().unwrap().round), Ok(value));
                let receipt = scheduler.blackchpok_reserve(floor, L::PrevoteBlock {
                    proposal: decoded.proposal, valid_round: decoded.valid_round, proof: decoded.proof,
                    proposer_signature: decoded.proposer_signature,
                }).unwrap();
                votes.push(scheduler.blackchpok_sign_reserved(receipt.floor).unwrap());
            }
            let prevotes = {
                let blocks: Vec<_> = schedulers.iter().map(|scheduler| scheduler.blackchpok_blocks().unwrap()).collect();
                blackchpok_testnet_exchange(&blocks, &mut hosts, &sessions, &mut local, origin, P::Prevote, value, &votes)
            };
            votes.clear();
            for (i, scheduler) in schedulers.iter_mut().enumerate() {
                let floor = scheduler.blackchpok_floor().unwrap();
                let receipt = scheduler.blackchpok_reserve(floor, L::PrecommitBlock { proof: &prevotes[i] }).unwrap();
                votes.push(scheduler.blackchpok_sign_reserved(receipt.floor).unwrap());
            }
            let precommits = {
                let blocks: Vec<_> = schedulers.iter().map(|scheduler| scheduler.blackchpok_blocks().unwrap()).collect();
                blackchpok_testnet_exchange(&blocks, &mut hosts, &sessions, &mut local, origin, P::Precommit, value, &votes)
            };
            let expected_head = reference.blackchpok_accept(&proposal, 0,
                &prevotes[0], &precommits[0]).unwrap();
            let mut retained = Vec::new();
            let mut retained_exports=Vec::new();
            last_priors.clear();
            last_segment_priors.clear();
            for (i, scheduler) in schedulers.iter_mut().enumerate() {
                let floor = scheduler.blackchpok_floor().unwrap();
                last_priors.push(floor);
                last_segment_priors.push(scheduler.blackchpok_segment_head().unwrap().unwrap());
                // A live optional lease cannot consume the priority reserve.
                gates[i].blackchpok_configure_optional(true).unwrap();
                let optional=gates[i].blackchpok_reserve(BlackChpokResourceLane::Optional,BLACKCHPOK_SEGMENT_WORK_BYTES).unwrap();
                let receipt = scheduler.blackchpok_advance(floor, &roots[i][height + 4].0,
                    &proposal, 0, &prevotes[i], &precommits[i]).unwrap();
                assert!(optional.blackchpok_check().is_err());
                drop(optional);
                assert_eq!(scheduler.blackchpok_segment_head().unwrap().unwrap().floor,
                    BlackChpokPhaseArchiveFloor::blackchpok_from_identity(receipt.floor.archive));
                assert_eq!(receipt.floor.archive.head, expected_head);
                assert_eq!(scheduler.blackchpok_blocks().unwrap().blackchpok_ledger(),
                    reference.blackchpok_blocks().blackchpok_ledger());
                // The old proposal cannot be reused under a new parent.
                assert!(BlackChpokProposalFrame::blackchpok_decode(&encoded).unwrap()
                    .blackchpok_verify(scheduler.blackchpok_blocks().unwrap(), 0).is_err());
                let prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(floor.archive);
                let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(receipt.floor.archive);
                assert!(scheduler.blackchpok_export_retained(receipt.floor,prior,target).is_err());
                gates[i].blackchpok_configure_optional(true).unwrap();
                assert!(scheduler.blackchpok_export_retained(floor,prior,target).is_err());
                let mut wrong=target;wrong.record_digest[0]^=1;
                assert!(scheduler.blackchpok_export_retained(receipt.floor,prior,wrong).is_err());
                let mut wrong=prior;wrong.record_digest[0]^=1;
                assert!(scheduler.blackchpok_export_retained(receipt.floor,wrong,target).is_err());
                let priority=gates[i].blackchpok_reserve(BlackChpokResourceLane::Priority,1).unwrap();
                assert!(scheduler.blackchpok_export_retained(receipt.floor,prior,target).is_err());
                drop(priority);
                assert!(scheduler.blackchpok_export_retained(receipt.floor,prior,target).is_err());
                gates[i].blackchpok_configure_optional(true).unwrap();
                let exported=scheduler.blackchpok_export_retained(receipt.floor,prior,target).unwrap();
                assert_eq!(exported.len(),1);
                retained_exports.push(exported.into_iter().next().unwrap());
                gates[i].blackchpok_configure_optional(false).unwrap();
                retained.push(receipt.floor.archive);
            }
            assert!(retained.iter().all(|identity| identity == &retained[0]));
            // Dedicated real mutual TLS proof stream after durable review
            // archive acceptance. Authentication is not finality: an
            // authenticated exporter may still relay bad bytes.
            let before = observer.blackchpok_identity().unwrap();
            assert_eq!(before.head.height, height as u64);
            let bundle = BlackChpokPublicBundle { round: 0, proposal: &proposal,
                prevote: &prevotes[0], precommit: &precommits[0] };
            let expected=bundle.blackchpok_encode().unwrap();
            let encoded=retained_exports.remove(0);
            assert_eq!(encoded,expected);
            for (i,exported) in retained_exports.iter().enumerate(){
                let expected=BlackChpokPublicBundle{round:0,proposal:&proposal,
                    prevote:&prevotes[i+1],precommit:&precommits[i+1]}.blackchpok_encode().unwrap();
                assert_eq!(exported,&expected);
            }
            let mut invalid = encoded.clone();
            *invalid.last_mut().unwrap() ^= 1;
            let received = blackchpok_testnet_public_transfer(&mut exporter, &mut consumer, &invalid);
            assert!(observer.blackchpok_ingest(&received).is_err());
            assert_eq!(observer.blackchpok_identity().unwrap(), before);
            if let (Some(exe), Some((root, anchor, _, config, hash))) = (&executable, &child) {
                blackchpok_failure(blackchpok_child(exe, "ingest-stdin", config, hash, &root.0, &anchor.0,
                    Some(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(before)), &[], Some(&received)), 4);
            }
            let received = blackchpok_testnet_public_transfer(&mut exporter, &mut consumer, &encoded);
            assert_eq!(received, encoded);
            let accepted = observer.blackchpok_ingest(&received).unwrap();
            history_identities.push(accepted);
            // An exact old frame must not mutate the new head.
            assert!(observer.blackchpok_ingest(&received).is_err());
            assert_eq!(observer.blackchpok_identity().unwrap(), accepted);
            assert!(retained.iter().all(|identity| *identity == accepted));
            if let (Some(exe), Some((root, anchor, _, config, hash))) = (&executable, &child) {
                blackchpok_success(blackchpok_child(exe, "ingest-stdin", config, hash, &root.0, &anchor.0,
                    Some(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(before)), &[], Some(&received)),
                    &blackchpok_head(accepted));
                blackchpok_failure(blackchpok_child(exe, "ingest-stdin", config, hash, &root.0, &anchor.0,
                    Some(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted)), &[], Some(&received)), 4);
            }
            // Request/response scope evolves only from the independently
            // retained finalized head. The same TLS connection remains
            // open across both blocks; the native Light Node verifies
            // each complete envelope before changing its retained floor.
            let prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(before);
            let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(accepted);
            let request=BlackChpokHistoryRequest::blackchpok_new(history_hash,prior,target).unwrap();
            let confirmed=schedulers[0].blackchpok_floor().unwrap();
            let segment=schedulers[0].blackchpok_segment_head().unwrap().unwrap();
            let query=request.blackchpok_query_frame().unwrap();
            let mut probe=Cursor::new(query.clone());
            assert!(request.blackchpok_serve_retained(&mut probe,&schedulers[0],&gates[0],confirmed,segment).is_err());
            assert_eq!(probe.into_inner(),query);
            gates[0].blackchpok_configure_optional(true).unwrap();
            let mut stale=segment;stale.digest[0]^=1;
            let mut probe=Cursor::new(query.clone());
            assert!(request.blackchpok_serve_retained(&mut probe,&schedulers[0],&gates[0],confirmed,stale).is_err());
            assert_eq!(probe.into_inner(),query);
            let mut probe=Cursor::new(query.clone());
            assert!(request.blackchpok_serve_retained(&mut probe,&schedulers[0],&gates[0],last_priors[0],segment).is_err());
            assert_eq!(probe.into_inner(),query);
            let mut wrong_query=query.clone();
            *wrong_query.last_mut().unwrap()^=1;
            let mut probe=Cursor::new(wrong_query.clone());
            assert!(request.blackchpok_serve_retained(&mut probe,&schedulers[0],&gates[0],confirmed,segment).is_err());
            assert_eq!(probe.into_inner(),wrong_query);
            // A different quota cannot bypass the scheduler's gate.
            assert!(request.blackchpok_prepare_retained(&schedulers[0],&gates[1],confirmed,segment).is_err());
            let revoked=request.blackchpok_prepare_retained(&schedulers[0],&gates[0],confirmed,segment).unwrap();
            assert_eq!(gates[0].blackchpok_snapshot().unwrap().optional.slots,1);
            let priority=gates[0].blackchpok_reserve(BlackChpokResourceLane::Priority,1).unwrap();
            let mut denied=Vec::new();
            assert!(request.blackchpok_write_prepared(&mut denied,&revoked).is_err());
            assert!(denied.is_empty());
            assert_eq!(gates[0].blackchpok_snapshot().unwrap().optional.slots,1);
            drop(priority);
            gates[0].blackchpok_configure_optional(true).unwrap();
            assert!(request.blackchpok_write_prepared(&mut denied,&revoked).is_err());
            drop(revoked);
            assert_eq!(gates[0].blackchpok_snapshot().unwrap().optional.slots,0);
            let mut attempts=0;
            assert_eq!(history_sync.blackchpok_retained(),Some(prior));
            history_prior_receipt=history_receipt;
            history_sync.blackchpok_advance_native(&mut history_retention,accepted,|request,attempt|{
                attempts+=1;
                if attempt!=0{
                    let (client,server,peer)=blackchpok_channel_pair_with_keys(
                        history_client_key.clone(),history_client_pin.clone(),history_server_key.clone(),history_server_pin.clone());
                    assert_eq!(peer,history_peer);
                    history_source.channel=server;history_sink.channel=client;
                }
                let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
                history_source.deadline=deadline;history_sink.deadline=deadline;
                let result=std::thread::scope(|threads|->std::io::Result<Vec<u8>>{
                    let sink=&mut history_sink;
                    let fetch=threads.spawn(move||request.blackchpok_fetch_envelope(sink));
                    let serve=(||->std::io::Result<()>{
                        request.blackchpok_read_query(&mut history_source)?;
                        if height==1&&attempt==0{
                            // A real TCP/TLS interruption after the matching
                            // response header, before complete proof receipt.
                            history_source.write_all(&request.blackchpok_query_frame()?)?;
                            history_source.flush()?;
                            history_source.channel.channel.take();
                            return Ok(());
                        }
                        let prepared=request.blackchpok_prepare_retained(&schedulers[0],&gates[0],confirmed,segment)?;
                        let scheduler=&mut schedulers[0];
                        assert_eq!(scheduler.blackchpok_floor().unwrap(),confirmed);
                        request.blackchpok_write_prepared(&mut history_source,&prepared)?;
                        Ok(())
                    })();
                    if serve.is_err(){history_source.channel.channel.take();}
                    let received=fetch.join().unwrap();
                    serve?;
                    received
                });
                // Never reuse a partial or failed stream.
                if result.is_err(){
                    history_source.channel.channel.take();
                    history_sink.channel.channel.take();
                }
                if let Ok(envelope)=&result{
                    let bundles=request.blackchpok_read_local_response(&mut envelope.as_slice())?;
                    assert_eq!(bundles,vec![encoded.clone()]);
                }
                result
            },|payload|{
                if let Some((_,_,_,_,_,_,_,session))=native_history.as_mut(){
                    session.blackchpok_request(BLACKCHPOK_ROLE_HISTORY,before,payload)
                        .ok_or(std::io::ErrorKind::UnexpectedEof.into())
                }else{
                    // Explicit local-only fallback; native CI requires the child.
                    assert_eq!(observer.blackchpok_identity().unwrap(),accepted);
                    assert_eq!(&payload[..8],&history_prior_receipt.revision.to_be_bytes());
                    Ok(receipt_line(BlackChpokHistoryReceipt{revision:history_prior_receipt.revision+2,floor:target},accepted).into_bytes())
                }
            }).unwrap();
            assert_eq!(attempts,height+1);
            assert_eq!(history_sync.blackchpok_retained(),Some(target));
            history_receipt=history_retention.blackchpok_receipt(history_hash).unwrap();
            assert_eq!(history_receipt.floor,target);
            assert_eq!(history_receipt.revision,(height as u64+1)*2);
            // Restart the independent retention authority after each block.
            // A stale external pin must not silently adopt the disk suffix.
            drop(history_retention);
            assert!(BlackChpokHistoryRetention::blackchpok_claim(&retention_root.0,&retention_archive,
                &retention_anchor,history_hash,profile,history_genesis,history_prior_receipt).is_err());
            assert!(BlackChpokHistoryRetention::blackchpok_claim(&retention_root.0,&retention_archive,
                &retention_anchor,history_hash,[92;48],history_genesis,history_receipt).is_err());
            history_retention=BlackChpokHistoryRetention::blackchpok_claim(&retention_root.0,&retention_archive,
                &retention_anchor,history_hash,profile,history_genesis,history_receipt).unwrap();
            history_sync=BlackChpokHistorySync::blackchpok_new(history_hash,history_receipt.floor).unwrap();
            gates[0].blackchpok_configure_optional(false).unwrap();
            if let Some((_,_,_,_,_,_,cache,session))=native_history.as_mut(){
                let revision=history_receipt.revision.to_be_bytes();
                let snapshot=session.blackchpok_request(BLACKCHPOK_ROLE_EXPLORER,accepted,&revision).unwrap();
                let again=session.blackchpok_request(BLACKCHPOK_ROLE_EXPLORER,accepted,&revision).unwrap();
                assert_eq!(again,snapshot);
                let cache_file=cache.0.join(format!("blackchpok_review_{:016x}.bin",target.height+2));
                assert_eq!(std::fs::read(cache_file).unwrap(),snapshot);
                let snapshot=std::str::from_utf8(&snapshot).unwrap();
                assert!(snapshot.contains("\"freshness\":\"retained-only\",\"live\":false"));
                assert!(snapshot.contains(&format!("\"height\":{},",target.height)));
                assert!(snapshot.contains(&format!("\"record_sha384\":\"{}\"",blackchpok_hex(&target.record_digest))));
                assert!(snapshot.contains(&format!("\"genesis_sha384\":\"{}\"",blackchpok_hex(&history_hash))));
            }
            for scheduler in &schedulers {
                let ledger = scheduler.blackchpok_blocks().unwrap().blackchpok_ledger();
                for account in [[1; 32], [2; 32]] {
                    let view = observer.blackchpok_balance(asset, account).unwrap().unwrap();
                    assert_eq!(view.identity, accepted);
                    assert_eq!(view.amount, ledger.blackchpok_balance(asset, account));
                    assert_eq!(&view.metadata, ledger.blackchpok_asset(asset).unwrap());
                }
            }
        }
        let final_identity = observer.blackchpok_identity().unwrap();
        assert_eq!(final_identity.head.height, 2);
        if let Some((exe,root,anchor,_,config,hash,cache,session))=native_history.as_mut(){
            let revision=history_receipt.revision.to_be_bytes();
            let snapshot=session.blackchpok_request(BLACKCHPOK_ROLE_EXPLORER,final_identity,&revision).unwrap();
            assert_eq!(session.blackchpok_request(BLACKCHPOK_ROLE_STOP,final_identity,&revision).unwrap(),BLACKCHPOK_ROLE_STOPPED);
            session.blackchpok_exit(0);
            let final_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(final_identity);
            let expected=blackchpok_hex(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384,&snapshot).as_ref());
            let cached=std::process::Command::new(&*exe).args(["review","explorer-cache-read"])
                .arg(&cache.0).arg(&*hash).arg(final_floor.height.to_string()).arg(expected).output().unwrap();
            assert!(cached.status.success()&&cached.stderr.is_empty());
            assert_eq!(cached.stdout,snapshot);
            blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"explorer-snapshot",
                config,hash,&root.0,&anchor.0,Some(final_floor),&[],None),
                std::str::from_utf8(&snapshot).unwrap());
        }
        // The actual native consumer has stopped and reopened at the
        // exact final floor above. Simulate loss of the final host CAS
        // only in this disposable test directory, leaving the intent.
        drop(history_retention);
        let final_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(final_identity);
        let completion=retention_root.0.join(format!("blackchpok_review_{:016x}.bin",history_receipt.revision+1));
        let exact=std::fs::read(&completion).unwrap();
        std::fs::remove_file(&completion).unwrap();
        assert!(BlackChpokHistoryRetention::blackchpok_claim(&retention_root.0,&retention_archive,
            &retention_anchor,history_hash,profile,history_genesis,history_prior_receipt).is_err());
        let reconcile=|target,consent|BlackChpokHistoryRetention::blackchpok_recover_verified(
            &retention_root.0,&retention_archive,&retention_anchor,history_hash,profile,
            blackchpok_test_genesis(&actor,&keys),history_prior_receipt,target,None,consent);
        assert!(reconcile(history_prior_receipt.floor,true).is_err());
        assert!(reconcile(final_floor,false).is_err());
        assert!(!completion.exists());
        let recovery_args=|root:&std::path::Path,prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor|
            ->Vec<std::ffi::OsString>{vec![root.as_os_str().to_owned(),blackchpok_hex(&profile).into(),
                prior.revision.to_string().into(),prior.floor.height.to_string().into(),
                blackchpok_hex(&prior.floor.record_digest).into(),target.height.to_string().into(),
                blackchpok_hex(&target.record_digest).into(),"reconcile-history-intent".into()]};
        if let Some((exe,root,anchor,_,config,hash,cache,_))=native_history.as_ref(){
            // The primary record and both independent pins survive;
            // simulate loss of the local archive anchor as well.
            let local_completion=anchor.0.join(format!("blackchpok_review_{:016x}.bin",final_floor.height+1));
            let local_exact=std::fs::read(&local_completion).unwrap();
            std::fs::remove_file(&local_completion).unwrap();
            let args=recovery_args(&retention_root.0,history_prior_receipt,final_floor);
            let mut wrong=args.clone();wrong[6]=blackchpok_hex(&[93;48]).into();
            blackchpok_failure(blackchpok_child_with_prefix(exe,&["review"],"history-reconcile",config,hash,
                &root.0,&anchor.0,None,&wrong,None),4);
            assert!(!completion.exists());
            assert!(!local_completion.exists());
            for _ in 0..2{
                blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"history-reconcile",config,hash,
                    &root.0,&anchor.0,None,&args,None),&receipt_line(history_receipt,final_identity));
                assert_eq!(std::fs::read(&completion).unwrap(),exact);
                assert_eq!(std::fs::read(&local_completion).unwrap(),local_exact);
            }
            let mut reopened=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                config,hash,&root.0,&anchor.0,&native_extra(history_receipt,&cache.0));
            assert_eq!(reopened.blackchpok_receive().unwrap(),receipt_line(history_receipt,final_identity).into_bytes());
            assert_eq!(reopened.blackchpok_request(BLACKCHPOK_ROLE_STOP,final_identity,&history_receipt.revision.to_be_bytes()).unwrap(),
                BLACKCHPOK_ROLE_STOPPED);
            reopened.blackchpok_exit(0);
            // Model loss of all three completion records after the actual
            // native block write. Keep the two independent intent pins.
            let native_completion=native_retention.0.join(format!("blackchpok_review_{:016x}.bin",history_receipt.revision+1));
            let native_exact=std::fs::read(&native_completion).unwrap();
            for file in [&completion,&native_completion,&local_completion]{
                std::fs::remove_file(file).unwrap();
            }
            let mut native_args=recovery_args(&native_retention.0,history_prior_receipt,final_floor);
            native_args[1]=blackchpok_hex(&native_profile).into();
            let recover_native=||->std::io::Result<Vec<u8>>{
                let output=blackchpok_child_with_prefix(exe,&["review"],"history-reconcile",config,hash,
                    &root.0,&anchor.0,None,&native_args,None);
                if !output.status.success()||!output.stderr.is_empty(){
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                Ok(output.stdout)
            };
            // Scope and consent must be validated before a native action.
            assert!(BlackChpokHistorySync::blackchpok_reconcile_native(
                &retention_root.0,&retention_root.0,&root.0,&anchor.0,history_hash,profile,
                history_genesis,history_prior_receipt,final_identity,true,
                |_|panic!("overlapping authority")).is_err());
            assert!(BlackChpokHistorySync::blackchpok_reconcile_native(
                &retention_root.0,&native_retention.0,&root.0,&anchor.0,history_hash,native_profile,
                history_genesis,history_prior_receipt,final_identity,true,
                |_|panic!("wrong supervisor scope")).is_err());
            assert!(BlackChpokHistorySync::blackchpok_reconcile_native(
                &retention_root.0,&native_retention.0,&root.0,&anchor.0,history_hash,profile,
                history_genesis,history_prior_receipt,final_identity,false,
                |_|panic!("no consent")).is_err());
            assert!(!completion.exists()&&!native_completion.exists()&&!local_completion.exists());
            // A native repair may succeed while its reply is lost or
            // corrupted. Do not complete the supervisor on that reply.
            assert!(BlackChpokHistorySync::blackchpok_reconcile_native(
                &retention_root.0,&native_retention.0,&root.0,&anchor.0,history_hash,profile,
                history_genesis,history_prior_receipt,final_identity,true,|pending|{
                    assert!(pending);
                    let mut reply=recover_native()?;
                    reply[0]^=1;
                    Ok(reply)
                }).is_err());
            assert!(!completion.exists());
            assert_eq!(std::fs::read(&native_completion).unwrap(),native_exact);
            assert_eq!(std::fs::read(&local_completion).unwrap(),local_exact);
            let (sync,retained)=BlackChpokHistorySync::blackchpok_reconcile_native(
                &retention_root.0,&native_retention.0,&root.0,&anchor.0,history_hash,profile,
                history_genesis,history_prior_receipt,final_identity,true,|pending|{
                    assert!(pending);recover_native()
                }).unwrap();
            assert_eq!(sync.blackchpok_retained(),Some(final_floor));
            assert_eq!(retained.blackchpok_receipt(history_hash).unwrap(),history_receipt);
            assert_eq!(std::fs::read(&completion).unwrap(),exact);
            drop(retained);
            // Stable reopen is a verified read of the native retained
            // session, never another repair or apply request.
            let (sync,retained)=BlackChpokHistorySync::blackchpok_reconcile_native(
                &retention_root.0,&native_retention.0,&root.0,&anchor.0,history_hash,profile,
                history_genesis,history_prior_receipt,final_identity,true,|pending|{
                    assert!(!pending);
                    let mut session=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                        config,hash,&root.0,&anchor.0,&native_extra(history_receipt,&cache.0));
                    let response=session.blackchpok_receive().ok_or(std::io::ErrorKind::UnexpectedEof)?;
                    assert_eq!(session.blackchpok_request(BLACKCHPOK_ROLE_STOP,final_identity,
                        &history_receipt.revision.to_be_bytes()).unwrap(),BLACKCHPOK_ROLE_STOPPED);
                    session.blackchpok_exit(0);
                    Ok(response)
                }).unwrap();
            assert_eq!(sync.blackchpok_retained(),Some(final_floor));
            assert_eq!(retained.blackchpok_receipt(history_hash).unwrap(),history_receipt);
            assert_eq!(std::fs::read(&completion).unwrap(),exact);
            assert_eq!(std::fs::read(&native_completion).unwrap(),native_exact);
            assert_eq!(std::fs::read(&local_completion).unwrap(),local_exact);
            drop(retained);
            // The compiled recovery lifecycle must keep the actual
            // native process and its leases, not repair in a one-shot
            // child and reopen in an unrelated session.
            use super::blackchpok_history_exchange::BlackChpokRetainedRole;
            for file in [&completion,&native_completion,&local_completion]{
                std::fs::remove_file(file).unwrap();
            }
            let recover=|consent|BlackChpokRetainedRole::blackchpok_recover(exe,config,&root.0,&anchor.0,
                &native_retention.0,Some(&cache.0),history_hash,native_profile,&retention_root.0,profile,
                history_genesis,history_prior_receipt,history_identities[1],final_identity,consent,
                |_,_|panic!("committed target must not be fetched"));
            assert!(recover(false).is_err());
            assert!(!completion.exists()&&!native_completion.exists()&&!local_completion.exists());
            for _ in 0..2{
                let (mut role,sync,retained)=recover(true).unwrap();
                assert_eq!(sync.blackchpok_retained(),Some(final_floor));
                assert_eq!(retained.blackchpok_receipt(history_hash).unwrap(),history_receipt);
                // Exclusive native role ownership is retained throughout.
                blackchpok_failure(blackchpok_child_with_prefix(exe,&["review"],"explorer-snapshot",
                    config,hash,&root.0,&anchor.0,Some(final_floor),&[],None),6);
                role.blackchpok_verify(&retained).unwrap();
                let snapshot=role.blackchpok_snapshot(&retained).unwrap();
                assert!(std::str::from_utf8(&snapshot).unwrap().contains("\"freshness\":\"retained-only\""));
                role.blackchpok_stop(&retained).unwrap();
                assert_eq!(std::fs::read(&completion).unwrap(),exact);
                assert_eq!(std::fs::read(&native_completion).unwrap(),native_exact);
                assert_eq!(std::fs::read(&local_completion).unwrap(),local_exact);
            }
            // Same retained recovery for a native service that already
            // owns the host role. No process spawn or new history write.
            for file in [&completion,&native_completion,&local_completion]{
                std::fs::remove_file(file).unwrap();
            }
            let recover_direct=|consent|BlackChpokRetainedRole::blackchpok_recover_direct(config,
                &root.0,&anchor.0,&native_retention.0,Some(&cache.0),history_hash,native_profile,
                &retention_root.0,profile,blackchpok_test_genesis(&actor,&keys),
                history_prior_receipt,final_floor,consent);
            assert!(recover_direct(false).is_err());
            assert!(!completion.exists()&&!native_completion.exists()&&!local_completion.exists());
            for _ in 0..2{
                let (mut role,sync,retained)=recover_direct(true).unwrap();
                assert_eq!(sync.blackchpok_retained(),Some(final_floor));
                assert_eq!(retained.blackchpok_receipt(history_hash).unwrap(),history_receipt);
                role.blackchpok_verify(&retained).unwrap();
                let snapshot=role.blackchpok_snapshot(&retained).unwrap();
                assert!(std::str::from_utf8(&snapshot).unwrap().contains("\"freshness\":\"retained-only\""));
                role.blackchpok_stop(&retained).unwrap();
                assert_eq!(std::fs::read(&completion).unwrap(),exact);
                assert_eq!(std::fs::read(&native_completion).unwrap(),native_exact);
                assert_eq!(std::fs::read(&local_completion).unwrap(),local_exact);
            }
            let resume_root=BlackChpokPinTestDir::blackchpok_new();
            let resume_anchor=BlackChpokPinTestDir::blackchpok_new();
            let resume_retention=BlackChpokPinTestDir::blackchpok_new();
            let initial=blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::
                BlackChpokPhaseBlockStore::blackchpok_initial(&blackchpok_test_genesis(&actor,&keys)).unwrap();
            blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"initialize",config,hash,
                &resume_root.0,&resume_anchor.0,None,&[],None),&blackchpok_head(initial));
            let mut retained=BlackChpokHistoryRetention::blackchpok_initialize(&resume_retention.0,
                &resume_root.0,&resume_anchor.0,history_hash,profile,history_genesis,true).unwrap();
            let prior=retained.blackchpok_receipt(history_hash).unwrap();
            retained.blackchpok_begin(history_hash,final_floor).unwrap();
            drop(retained);
            let args=recovery_args(&resume_retention.0,prior,final_floor);
            blackchpok_failure(blackchpok_child_with_prefix(exe,&["review"],"history-reconcile",config,hash,
                &resume_root.0,&resume_anchor.0,None,&args,None),4);
            let request=BlackChpokHistoryRequest::blackchpok_new(history_hash,history_genesis,final_floor).unwrap();
            let bundles=observer.blackchpok_export_range(history_genesis,final_floor.height).unwrap();
            let mut framed=Vec::new();
            for bundle in &bundles{
                super::blackchpok_archive_child::blackchpok_role_protocol::blackchpok_write_session_frame(
                    &mut framed,bundle,true).unwrap();
            }
            let mut envelope=Vec::new();
            request.blackchpok_write_response(&mut envelope,&framed).unwrap();
            let mut trailing=envelope.clone();trailing.push(0);
            blackchpok_failure(blackchpok_child_with_prefix(exe,&["review"],"history-resume-stdin",config,hash,
                &resume_root.0,&resume_anchor.0,None,&args,Some(&trailing)),3);
            let next=BlackChpokHistoryReceipt{revision:2,floor:final_floor};
            blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"history-resume-stdin",config,hash,
                &resume_root.0,&resume_anchor.0,None,&args,Some(&envelope)),&receipt_line(next,final_identity));
            blackchpok_failure(blackchpok_child_with_prefix(exe,&["review"],"history-resume-stdin",config,hash,
                &resume_root.0,&resume_anchor.0,None,&args,Some(&envelope)),4);
            blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"history-reconcile",config,hash,
                &resume_root.0,&resume_anchor.0,None,&args,None),&receipt_line(next,final_identity));
            // A real native retained session owns the same independent
            // intent store for both advancements and Explorer responses.
            let durable_root=BlackChpokPinTestDir::blackchpok_new();
            let durable_anchor=BlackChpokPinTestDir::blackchpok_new();
            let durable_retention=BlackChpokPinTestDir::blackchpok_new();
            let durable_cache=BlackChpokPinTestDir::blackchpok_new();
            let initial=history_identities[0];
            blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"initialize",config,hash,
                &durable_root.0,&durable_anchor.0,None,&[],None),&blackchpok_head(initial));
            let initial_receipt=BlackChpokHistoryReceipt{revision:0,floor:history_genesis};
            let provision=[durable_retention.0.as_os_str().to_owned(),blackchpok_hex(&profile).into(),
                "provision-history-retention".into()];
            blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"history-retention-init",config,hash,
                &durable_root.0,&durable_anchor.0,None,&provision,None),&receipt_line(initial_receipt,initial));
            let extra=|receipt:BlackChpokHistoryReceipt|->Vec<std::ffi::OsString>{vec![
                receipt.floor.height.to_string().into(),blackchpok_hex(&receipt.floor.record_digest).into(),
                durable_retention.0.as_os_str().to_owned(),blackchpok_hex(&profile).into(),
                receipt.revision.to_string().into(),durable_cache.0.as_os_str().to_owned()]};
            // The supervisor commits intent, then crashes before sending
            // anything to the separately provisioned native role.
            let durable_supervisor=BlackChpokPinTestDir::blackchpok_new();
            let supervisor_profile=[95;48];
            let mut host=BlackChpokHistoryRetention::blackchpok_initialize(&durable_supervisor.0,
                &durable_root.0,&durable_anchor.0,history_hash,supervisor_profile,history_genesis,true).unwrap();
            let first=history_identities[1];
            let first_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(first);
            host.blackchpok_begin(history_hash,first_floor).unwrap();
            drop(host);
            let mut session=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                config,hash,&durable_root.0,&durable_anchor.0,&extra(initial_receipt));
            let initial_reply=session.blackchpok_receive().unwrap();
            assert_eq!(initial_reply,receipt_line(initial_receipt,initial).into_bytes());
            // Reuse the authenticated connection and existing live
            // scheduler, not an in-memory synthetic envelope.
            gates[0].blackchpok_configure_optional(true).unwrap();
            let confirmed=schedulers[0].blackchpok_floor().unwrap();
            let segment=schedulers[0].blackchpok_segment_head().unwrap().unwrap();
            let service_read_faults=std::cell::Cell::new(0usize);
            let mut exchange=|request:&BlackChpokHistoryRequest,attempt:usize|->std::io::Result<Vec<u8>>{
                if attempt!=0||history_source.channel.channel.is_none()||history_sink.channel.channel.is_none(){
                    // Same independent pins, new mutual handshake, no
                    // trust learned from the failed connection.
                    let (client,server,peer)=blackchpok_channel_pair_with_keys(
                        history_client_key.clone(),history_client_pin.clone(),history_server_key.clone(),history_server_pin.clone());
                    assert_eq!(peer,history_peer);
                    history_source.channel=server;history_sink.channel=client;
                }
                let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
                history_source.deadline=deadline;history_sink.deadline=deadline;
                let interrupted=service_read_faults.get()>0;
                if interrupted{service_read_faults.set(service_read_faults.get()-1);}
                let result=std::thread::scope(|threads|{
                    let sink=&mut history_sink;
                    let fetch=threads.spawn(move||request.blackchpok_fetch_envelope(sink));
                    let serve=(||->std::io::Result<()>{
                        if interrupted{
                            request.blackchpok_read_query(&mut history_source)?;
                            history_source.write_all(&request.blackchpok_query_frame()?)?;
                            history_source.flush()?;
                            history_source.channel.channel.take();
                            return Ok(());
                        }
                        request.blackchpok_serve_retained(&mut history_source,&schedulers[0],&gates[0],confirmed,segment)
                    })();
                    if serve.is_err(){history_source.channel.channel.take();}
                    let envelope=fetch.join().unwrap();
                    serve?;
                    envelope
                });
                if result.is_err(){
                    history_source.channel.channel.take();
                    history_sink.channel.channel.take();
                }
                result
            };
            let mut wrong=initial_reply.clone();wrong[0]^=1;
            assert!(BlackChpokHistorySync::blackchpok_resume_native(&durable_supervisor.0,&durable_retention.0,
                &durable_root.0,&durable_anchor.0,history_hash,supervisor_profile,history_genesis,initial_receipt,
                initial,first,true,&wrong,|_,_|panic!("wrong prior reply fetch"),|_|panic!("wrong prior reply apply")).is_err());
            // Keep the explicit prior-resume regression for a bad
            // reply above; the actual recovery now uses the compiled
            // driver and its independently verified prior admission.
            session.blackchpok_stop(initial,&initial_receipt.revision.to_be_bytes());
            drop(session);
            let (role,mut sync,mut host)=BlackChpokRetainedRole::blackchpok_recover(exe,config,&durable_root.0,
                &durable_anchor.0,&durable_retention.0,Some(&durable_cache.0),history_hash,profile,
                &durable_supervisor.0,supervisor_profile,history_genesis,initial_receipt,initial,first,true,&mut exchange).unwrap();
            let first_receipt=host.blackchpok_receipt(history_hash).unwrap();
            role.blackchpok_stop(&host).unwrap();
            let mut session=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                config,hash,&durable_root.0,&durable_anchor.0,&extra(first_receipt));
            assert_eq!(session.blackchpok_receive().unwrap(),receipt_line(first_receipt,first).into_bytes());
            assert_eq!(first_receipt,BlackChpokHistoryReceipt{revision:2,floor:first_floor});
            // Both independent intents survived a crash before local
            // publication. Use a separate disposable consumer, and prove
            // pending admission is not a completed read authority.
            // The existing live fixture session must stop first.
            session.blackchpok_stop(first,&first_receipt.revision.to_be_bytes());
            drop(session);
            let pending_root=BlackChpokPinTestDir::blackchpok_new();
            let pending_anchor=BlackChpokPinTestDir::blackchpok_new();
            let pending_native=BlackChpokPinTestDir::blackchpok_new();
            let pending_host=BlackChpokPinTestDir::blackchpok_new();
            blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"initialize",config,hash,
                &pending_root.0,&pending_anchor.0,None,&[],None),&blackchpok_head(initial));
            for (root,scope) in [(&pending_native.0,profile),(&pending_host.0,supervisor_profile)]{
                let mut retention=BlackChpokHistoryRetention::blackchpok_initialize(root,&pending_root.0,
                    &pending_anchor.0,history_hash,scope,history_genesis,true).unwrap();
                retention.blackchpok_begin(history_hash,first_floor).unwrap();
            }
            let pending_extra:Vec<std::ffi::OsString>=vec![
                "0".into(),blackchpok_hex(&history_genesis.record_digest).into(),pending_native.0.as_os_str().to_owned(),
                blackchpok_hex(&profile).into(),"0".into(),first_floor.height.to_string().into(),
                blackchpok_hex(&first_floor.record_digest).into(),"reconcile-history-intent".into()];
            let pending_line=blackchpok_crypto::blackchpok_history_exchange::blackchpok_pending_history_line(
                initial_receipt,initial,first_floor);
            let mut pending=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-resume-session",config,hash,
                &pending_root.0,&pending_anchor.0,&pending_extra);
            assert_eq!(pending.blackchpok_receive().unwrap(),pending_line);
            assert_eq!(pending.blackchpok_request(BLACKCHPOK_ROLE_EXPLORER,initial,&0u64.to_be_bytes()),None);
            pending.blackchpok_exit(4);
            drop(pending);
            let completion=pending_native.0.join("blackchpok_review_0000000000000003.bin");
            assert!(!completion.exists());
            let fetches=std::cell::Cell::new(0);
            let (mut pending_role,pending_sync,pending_retained)=BlackChpokRetainedRole::blackchpok_recover(
                exe,config,&pending_root.0,&pending_anchor.0,&pending_native.0,None,history_hash,profile,
                &pending_host.0,supervisor_profile,history_genesis,initial_receipt,initial,first,true,|request,attempt|{
                    fetches.set(fetches.get()+1);exchange(request,attempt)
                }).unwrap();
            assert_eq!(fetches.get(),1);
            assert_eq!(pending_sync.blackchpok_retained(),Some(first_floor));
            assert_eq!(pending_retained.blackchpok_receipt(history_hash).unwrap(),first_receipt);
            assert!(completion.is_file());
            pending_role.blackchpok_verify(&pending_retained).unwrap();
            pending_role.blackchpok_stop(&pending_retained).unwrap();
            drop(pending_retained);
            // Exercise both pre-publication states with the actual
            // authenticated exchange and in-process canonical backend.
            // No new role process and no automatic retry after mutation.
            for native_pending in [false,true]{
                let resume_root=BlackChpokPinTestDir::blackchpok_new();
                let resume_anchor=BlackChpokPinTestDir::blackchpok_new();
                let resume_native=BlackChpokPinTestDir::blackchpok_new();
                let resume_host=BlackChpokPinTestDir::blackchpok_new();
                blackchpok_success(blackchpok_child_with_prefix(exe,&["review"],"initialize",config,hash,
                    &resume_root.0,&resume_anchor.0,None,&[],None),&blackchpok_head(initial));
                for (root,scope) in [(&resume_native.0,profile),(&resume_host.0,supervisor_profile)]{
                    let mut pin=BlackChpokHistoryRetention::blackchpok_initialize(root,&resume_root.0,
                        &resume_anchor.0,history_hash,scope,history_genesis,true).unwrap();
                    if scope==supervisor_profile||native_pending{pin.blackchpok_begin(history_hash,first_floor).unwrap();}
                }
                assert!(BlackChpokRetainedRole::blackchpok_resume_direct(config,&resume_root.0,&resume_anchor.0,
                    &resume_native.0,None,history_hash,profile,&resume_host.0,supervisor_profile,
                    blackchpok_test_genesis(&actor,&keys),initial_receipt,first_floor,false,
                    |_,_|panic!("no consent")).is_err());
                let fetches=std::cell::Cell::new(0);
                let (mut role,sync,pin)=BlackChpokRetainedRole::blackchpok_resume_direct(config,&resume_root.0,&resume_anchor.0,
                    &resume_native.0,None,history_hash,profile,&resume_host.0,supervisor_profile,
                    blackchpok_test_genesis(&actor,&keys),initial_receipt,first_floor,true,|request,attempt|{
                        fetches.set(fetches.get()+1);exchange(request,attempt)
                    }).unwrap();
                assert_eq!(fetches.get(),1);
                assert_eq!(sync.blackchpok_retained(),Some(first_floor));
                assert_eq!(pin.blackchpok_receipt(history_hash).unwrap(),first_receipt);
                role.blackchpok_verify(&pin).unwrap();
                role.blackchpok_stop(&pin).unwrap();
                drop(pin);
                let (role,_,pin)=BlackChpokRetainedRole::blackchpok_resume_direct(config,&resume_root.0,&resume_anchor.0,
                    &resume_native.0,None,history_hash,profile,&resume_host.0,supervisor_profile,
                    blackchpok_test_genesis(&actor,&keys),initial_receipt,first_floor,true,
                    |_,_|panic!("completed intent must not fetch")).unwrap();
                role.blackchpok_stop(&pin).unwrap();
            }
            let (role,mut service_sync,mut service_retained)=BlackChpokRetainedRole::blackchpok_recover(
                exe,config,&pending_root.0,&pending_anchor.0,&pending_native.0,None,history_hash,profile,
                &pending_host.0,supervisor_profile,history_genesis,initial_receipt,initial,first,true,
                |_,_|panic!("completed native intent must not fetch")).unwrap();
            // Switch the recovered consumer to the same in-process
            // backend used by the native service entrypoint. No child
            // role or duplicate per-host instance is needed.
            role.blackchpok_stop(&service_retained).unwrap();
            let role=BlackChpokRetainedRole::blackchpok_open_direct(config,&pending_root.0,&pending_anchor.0,
                &pending_native.0,None,history_hash,profile,blackchpok_test_genesis(&actor,&keys),
                &service_retained,true).unwrap();
            // The compiled long-lived driver begins from a recovered
            // receipt, observes idle and an independently pinned update,
            // uses the existing real authenticated connection, publishes
            // retained snapshots and acknowledges cooperative stop.
            use std::sync::atomic::{AtomicBool,Ordering};
            let stopping=AtomicBool::new(false);
            let polls=std::cell::Cell::new(0);
            let views=std::cell::Cell::new(0);
            let service_fetches=std::cell::Cell::new(0);
            // Exhaust one complete three-attempt fetch round using real
            // interrupted loopback TLS reads, then recover on a later
            // independently selected plan. No local effect is retried.
            service_read_faults.set(3);
            let ready_count=std::cell::Cell::new(0);
            let mut ready=||{
                assert_eq!(views.get(),1);
                ready_count.set(ready_count.get()+1);
                Ok(())
            };
            let control=blackchpok_crypto::blackchpok_service_control::BlackChpokServiceControl::blackchpok_from_host(
                &stopping,&mut ready);
            role.blackchpok_serve_managed(&mut service_sync,&mut service_retained,control,
                std::time::Duration::from_millis(250),1,
                |receipt,identity|{
                    assert_eq!(receipt,first_receipt);
                    assert_eq!(identity,first);
                    assert_eq!(ready_count.get(),1);
                    polls.set(polls.get()+1);
                    assert_eq!(views.get(),1,"failed reads cannot publish a new view");
                    if polls.get()==1{
                        // Priority work revokes optional history capacity.
                        // Only the trusted host may enable it again.
                        let priority=gates[0].blackchpok_reserve(BlackChpokResourceLane::Priority,1).unwrap();
                        assert!(!gates[0].blackchpok_snapshot().unwrap().optional_enabled);
                        drop(priority);
                        Ok(None)
                    }else{
                        gates[0].blackchpok_configure_optional(true).unwrap();
                        if polls.get()==3{assert_eq!(service_fetches.get(),3);}
                        Ok(Some(history_identities.clone()))
                    }
                },
                |request,attempt|{
                    service_fetches.set(service_fetches.get()+1);
                    assert_eq!(views.get(),1);
                    assert!(gates[0].blackchpok_snapshot().unwrap().optional_enabled);
                    exchange(request,attempt)
                },
                |receipt,identity,snapshot|{
                    assert!(std::str::from_utf8(snapshot).unwrap().contains("\"freshness\":\"retained-only\""));
                    views.set(views.get()+1);
                    match views.get(){
                        1=>{assert_eq!(receipt,first_receipt);assert_eq!(identity,first);}
                        2=>{assert_eq!(receipt.floor,final_floor);assert_eq!(identity,final_identity);
                            stopping.store(true,Ordering::Release);}
                        _=>panic!("idle poll must not publish")
                    }
                    Ok(())
                }).unwrap();
            assert_eq!((polls.get(),views.get(),service_fetches.get(),ready_count.get()),(3,2,4,1));
            assert_eq!(service_read_faults.get(),0);
            assert_eq!(gates[0].blackchpok_snapshot().unwrap().optional.slots,0);
            assert_eq!(service_sync.blackchpok_retained(),Some(final_floor));
            let service_receipt=service_retained.blackchpok_receipt(history_hash).unwrap();
            assert_eq!(service_receipt,BlackChpokHistoryReceipt{revision:4,floor:final_floor});
            drop(service_retained);
            let (role,_,retained)=BlackChpokRetainedRole::blackchpok_recover(
                exe,config,&pending_root.0,&pending_anchor.0,&pending_native.0,None,history_hash,profile,
                &pending_host.0,supervisor_profile,history_genesis,first_receipt,first,final_identity,true,
                |_,_|panic!("stopped service must reopen without fetch")).unwrap();
            // Failure while publishing a verified retained view must
            // return the original error only after acknowledged STOP.
            let mut retained=retained;
            let mut stopped_sync=BlackChpokHistorySync::blackchpok_new(history_hash,final_floor).unwrap();
            let stopping=AtomicBool::new(false);
            let error=role.blackchpok_serve(&mut stopped_sync,&mut retained,&stopping,
                std::time::Duration::from_millis(250),1,
                |_,_|panic!("failed initial publication must not select"),
                |_,_|panic!("failed initial publication must not fetch"),
                |receipt,identity,_|{
                    assert_eq!(receipt,service_receipt);
                    assert_eq!(identity,final_identity);
                    Err(std::io::Error::new(std::io::ErrorKind::Other,"synthetic explorer publication failure"))
                }).unwrap_err();
            assert_eq!(error.to_string(),"synthetic explorer publication failure");
            assert_eq!(retained.blackchpok_receipt(history_hash).unwrap(),service_receipt);
            assert_eq!(stopped_sync.blackchpok_retained(),Some(final_floor));
            drop(retained);
            let (role,_,retained)=BlackChpokRetainedRole::blackchpok_recover(
                exe,config,&pending_root.0,&pending_anchor.0,&pending_native.0,None,history_hash,profile,
                &pending_host.0,supervisor_profile,history_genesis,first_receipt,first,final_identity,true,
                |_,_|panic!("publication failure must not refetch")).unwrap();
            role.blackchpok_stop(&retained).unwrap();
            let mut session=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                config,hash,&durable_root.0,&durable_anchor.0,&extra(first_receipt));
            assert_eq!(session.blackchpok_receive().unwrap(),receipt_line(first_receipt,first).into_bytes());
            // A stable host does not permit another pre-delivery resume.
            drop(host);
            assert!(BlackChpokHistorySync::blackchpok_resume_native(&durable_supervisor.0,&durable_retention.0,
                &durable_root.0,&durable_anchor.0,history_hash,supervisor_profile,history_genesis,initial_receipt,
                initial,first,true,&initial_reply,|_,_|panic!("completed fetch"),|_|panic!("completed apply")).is_err());
            host=BlackChpokHistoryRetention::blackchpok_claim(&durable_supervisor.0,&durable_root.0,
                &durable_anchor.0,history_hash,supervisor_profile,history_genesis,first_receipt).unwrap();
            // Exercise the real reusable role host at its exact command
            // limit. Read-only head requests do not change the archive;
            // reserve the final slot for acknowledged stop and reopen.
            let revision=first_receipt.revision.to_be_bytes();
            while session.blackchpok_remaining()>1{
                assert_eq!(session.blackchpok_request(
                    super::blackchpok_archive_child::blackchpok_role_protocol::BLACKCHPOK_ROLE_HEAD,
                    first,&revision).unwrap(),receipt_line(first_receipt,first).into_bytes());
            }
            assert_eq!(session.blackchpok_remaining(),1);
            session.blackchpok_stop(first,&revision);
            drop(session);
            let mut session=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                config,hash,&durable_root.0,&durable_anchor.0,&extra(first_receipt));
            assert_eq!(session.blackchpok_receive().unwrap(),receipt_line(first_receipt,first).into_bytes());
            let invalid=[history_identities[0],final_identity];
            assert!(sync.blackchpok_run_native(&mut host,&invalid,2,||false,
                |_,_|panic!("invalid plan fetch"),|_,_|panic!("invalid plan apply"),|_,_|panic!("invalid plan publish")).is_err());
            assert_eq!(sync.blackchpok_run_native(&mut host,&history_identities,2,||true,
                |_,_|panic!("cancelled fetch"),|_,_|panic!("cancelled apply"),|_,_|panic!("cancelled publish")).unwrap(),0);
            // Move from the fixture's raw pipe to the compiled owned
            // lifecycle. Force automatic rollover, then fail publication
            // after the native and supervisor receipts both advance.
            session.blackchpok_stop(first,&first_receipt.revision.to_be_bytes());
            drop(session);
            let open=|consent|BlackChpokRetainedRole::blackchpok_open(exe,config,&durable_root.0,
                &durable_anchor.0,&durable_retention.0,Some(&durable_cache.0),history_hash,profile,
                &host,first,consent);
            assert!(open(false).is_err());
            let mut role=open(true).unwrap();
            for _ in 0..63{role.blackchpok_verify(&host).unwrap();}
            let published=std::cell::Cell::new(0);
            assert!(role.blackchpok_run(&mut sync,&mut host,&history_identities,2,||false,
                &mut exchange,|receipt,accepted,snapshot|{
                    published.set(published.get()+1);
                    assert_eq!(receipt.floor,final_floor);
                    assert_eq!(accepted,final_identity);
                    assert!(std::str::from_utf8(snapshot).unwrap().contains("\"freshness\":\"retained-only\""));
                    Err(std::io::ErrorKind::Other.into())
                }).is_err());
            assert_eq!(published.get(),1);
            let receipt=host.blackchpok_receipt(history_hash).unwrap();
            assert_eq!(receipt,BlackChpokHistoryReceipt{revision:4,floor:final_floor});
            assert_eq!(sync.blackchpok_retained(),Some(final_floor));
            assert_eq!(role.blackchpok_run(&mut sync,&mut host,&history_identities,2,||false,
                |_,_|panic!("completed plan fetch"),|_,_,_|panic!("completed plan publish")).unwrap(),0);
            // The transport-backed adapter shares the actual durable
            // consumer and must not dial for an already completed plan.
            let (key,_)=blackchpok_ephemeral_identity();
            let (_,pin)=blackchpok_ephemeral_identity();
            let stop=std::sync::atomic::AtomicBool::new(false);
            assert_eq!(super::blackchpok_history_transport::blackchpok_run_retained_history(
                &mut role,&mut sync,&mut host,&history_identities,2,key,pin,
                std::time::Instant::now()+std::time::Duration::from_secs(5),&stop,&||true,
                |_,_|panic!("completed plan dial"),|_,_,_|panic!("completed plan publish")).unwrap(),0);
            let snapshot=role.blackchpok_snapshot(&host).unwrap();
            assert_eq!(role.blackchpok_snapshot(&host).unwrap(),snapshot);
            role.blackchpok_stop(&host).unwrap();
            drop(exchange);
            gates[0].blackchpok_configure_optional(false).unwrap();
            let mut session=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                config,hash,&durable_root.0,&durable_anchor.0,&extra(receipt));
            assert_eq!(session.blackchpok_receive().unwrap(),receipt_line(receipt,final_identity).into_bytes());
            let stale=(receipt.revision-2).to_be_bytes();
            assert_eq!(session.blackchpok_request(BLACKCHPOK_ROLE_EXPLORER,final_identity,&stale),None);
            session.blackchpok_exit(4);
            let mut session=BlackChpokRoleChild::blackchpok_spawn_mode(exe,"history-retained-session",
                config,hash,&durable_root.0,&durable_anchor.0,&extra(receipt));
            assert_eq!(session.blackchpok_receive().unwrap(),receipt_line(receipt,final_identity).into_bytes());
            assert_eq!(session.blackchpok_request(BLACKCHPOK_ROLE_STOP,final_identity,&receipt.revision.to_be_bytes()).unwrap(),
                BLACKCHPOK_ROLE_STOPPED);
            session.blackchpok_exit(0);
        }else{
            drop(observer);
            for _ in 0..2{
                let (recovered,verified)=reconcile(final_floor,true).unwrap();
                assert_eq!(recovered.blackchpok_receipt(history_hash).unwrap(),history_receipt);
                assert_eq!(verified.blackchpok_identity().unwrap(),final_identity);
                assert_eq!(std::fs::read(&completion).unwrap(),exact);
            }
            observer=BlackChpokPublicObserver::blackchpok_claim(&observer_root.0,&observer_anchor.0,
                blackchpok_test_genesis(&actor,&keys),final_floor).unwrap();
        }
        if let (Some(exe), Some((root, anchor, _, config, hash))) = (&executable, &child) {
            for (account, amount) in [([1; 32], 70u128), ([2; 32], 30u128)] {
                let selector = format!("{}:0", blackchpok_hex(&[1; 32]));
                let args = [std::ffi::OsString::from(selector), std::ffi::OsString::from(blackchpok_hex(&account))];
                let expected = blackchpok_head(final_identity)
                    + &format!("BLACKCHPOK_REVIEW_BALANCE_V1 {amount} TEST 2 100 100 0 0\n");
                blackchpok_success(blackchpok_child(exe, "balance", config, hash, &root.0, &anchor.0,
                    Some(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(final_identity)), &args, None), &expected);
            }
            println!("BlackChpok native TLS-to-archive child verified two retained blocks");
        }
        assert_eq!(observer.blackchpok_balance(asset, [1; 32]).unwrap().unwrap().amount, 70);
        assert_eq!(observer.blackchpok_balance(asset, [2; 32]).unwrap().unwrap().amount, 30);
        assert!(observer.blackchpok_balance(BlackChpokAssetId::Issued { creator: [8; 32], nonce: 99 },
            [1; 32]).unwrap().is_none());
        drop(exporter);
        drop(consumer);
        let floors: Vec<_> = schedulers.iter().map(|scheduler| scheduler.blackchpok_floor().unwrap()).collect();
        let segment_heads:Vec<_>=schedulers.iter().map(|scheduler|scheduler.blackchpok_segment_head().unwrap().unwrap()).collect();
        for host in &mut hosts {
            let turn = host.blackchpok_stop();
            assert!(turn.stopped && turn.batch.events.len() == 2);
        }
        drop(hosts);
        drop(schedulers);
        drop(observer);
        // Floors are independently retained by the test harness, not
        // inferred from local latest filenames. No real authority backend.
        let archive_floor = BlackChpokPhaseArchiveFloor::blackchpok_from_identity(final_identity);
        let observer = BlackChpokPublicObserver::blackchpok_claim(&observer_root.0, &observer_anchor.0,
            blackchpok_test_genesis(&actor, &keys), archive_floor).unwrap();
        for i in 0..3 {
            assert_eq!(std::fs::read_dir(&roots[i][0].0).unwrap().count(),3);
            let mut stale=segment_heads[i];stale.digest[0]^=1;
            assert!(A::blackchpok_claim_segmented(&roots[i][0].0,&roots[i][1].0,
                blackchpok_test_genesis(&actor,&keys),32*1024*1024,1024*1024,stale,gates[i].clone()).is_err());
            let archive=if i==0{
                // Synthetic fault: lose only the final segment anchor CAS.
                // Both exact segment receipts were retained by the harness.
                let path=roots[i][1].0.join(format!("blackchpok_review_{:016x}.bin",segment_heads[i].revision+1));
                let exact=std::fs::read(&path).unwrap();
                std::fs::remove_file(&path).unwrap();
                let recover=|target,consent|A::blackchpok_recover_segmented(&roots[i][0].0,&roots[i][1].0,
                    blackchpok_test_genesis(&actor,&keys),32*1024*1024,1024*1024,
                    last_segment_priors[i],target,gates[i].clone(),consent);
                assert!(recover(stale,true).is_err());
                assert!(recover(segment_heads[i],false).is_err());
                assert!(!path.exists());
                let restored=recover(segment_heads[i],true).unwrap();
                assert_eq!(restored.blackchpok_segment_head().unwrap(),Some(segment_heads[i]));
                assert_eq!(std::fs::read(&path).unwrap(),exact);
                drop(restored);
                // Lost acknowledgement after a successful CAS: no second record.
                let restored=recover(segment_heads[i],true).unwrap();
                assert_eq!(std::fs::read(&path).unwrap(),exact);
                restored
            }else{
                A::blackchpok_claim_segmented(&roots[i][0].0,&roots[i][1].0,
                    blackchpok_test_genesis(&actor,&keys),32*1024*1024,1024*1024,segment_heads[i],gates[i].clone()).unwrap()
            };
            assert_eq!(archive.blackchpok_identity().unwrap(),final_identity);
            assert!(archive.blackchpok_export_range(archive.blackchpok_floor_at(0).unwrap(),2).is_err());
            gates[i].blackchpok_configure_optional(true).unwrap();
            let exported=archive.blackchpok_export_range(archive.blackchpok_floor_at(0).unwrap(),2).unwrap();
            assert_eq!(exported,observer.blackchpok_export_range(observer.blackchpok_floor_at(0).unwrap(),2).unwrap());
            if i==0{
                // Test-only fault injection: lose the final signer CAS,
                // preserving the fully verified segment and both phase logs.
                let path=roots[i][2].0.join(format!("blackchpok_review_{:016x}.bin",floors[i].revision+1));
                let exact=std::fs::read(&path).unwrap();
                std::fs::remove_file(&path).unwrap();
                let recover=|prior,segment,old_root:&std::path::Path,new_root:&std::path::Path,consent|
                    archive.blackchpok_reconcile_segmented_advance(blackchpok_test_genesis(&actor,&keys),i as u16,
                        &roots[i][2].0,old_root,new_root,prior,segment,consent);
                assert!(recover(last_priors[i],segment_heads[i],&roots[i][4].0,&roots[i][5].0,false).is_err());
                assert!(recover(last_priors[i],stale,&roots[i][4].0,&roots[i][5].0,true).is_err());
                let mut wrong=last_priors[i];wrong.phase.digest[0]^=1;
                assert!(recover(wrong,segment_heads[i],&roots[i][4].0,&roots[i][5].0,true).is_err());
                assert!(recover(last_priors[i],segment_heads[i],&roots[i][4].0,&roots[i][4].0,true).is_err());
                let missing=BlackChpokPinTestDir::blackchpok_new();
                assert!(recover(last_priors[i],segment_heads[i],&roots[i][4].0,&missing.0,true).is_err());
                assert_eq!(std::fs::read_dir(&missing.0).unwrap().count(),0);
                assert!(!path.exists());
                let recovered=recover(last_priors[i],segment_heads[i],&roots[i][4].0,&roots[i][5].0,true).unwrap();
                assert_eq!(recovered,floors[i]);
                assert_eq!(std::fs::read(&path).unwrap(),exact);
                assert_eq!(recover(last_priors[i],segment_heads[i],&roots[i][4].0,&roots[i][5].0,true).unwrap(),recovered);
                assert_eq!(std::fs::read(&path).unwrap(),exact);
                assert_eq!(archive.blackchpok_segment_head().unwrap(),Some(segment_heads[i]));
            }
            let key = &keys[i];
            let signer = S::blackchpok_claim(archive, i as u16, &roots[i][2].0, &roots[i][5].0,
                floors[i], move |message: &[u8]| Ok(blackchpok_testnet_sign(key, message))).unwrap();
            let scheduler = T::blackchpok_new(signer, &roots[i][5].0).unwrap();
            assert_eq!(scheduler.blackchpok_floor().unwrap(), floors[i]);
            let ledger = scheduler.blackchpok_blocks().unwrap().blackchpok_ledger();
            assert_eq!(ledger, reference.blackchpok_blocks().blackchpok_ledger());
            assert_eq!(ledger.blackchpok_next_nonce([1; 32]), 2);
            for account in [[1; 32], [2; 32]] {
                let view = observer.blackchpok_balance(asset, account).unwrap().unwrap();
                assert_eq!(view.identity, final_identity);
                assert_eq!(view.amount, ledger.blackchpok_balance(asset, account));
                assert_eq!(&view.metadata, ledger.blackchpok_asset(asset).unwrap());
            }
        }
        assert_eq!(observer.blackchpok_identity().unwrap(), final_identity);
    }

    #[test]
    fn blackchpok_tls_phase_transport_dual_quorums_over_tcp() {
        use BlackChpokVotePhase as P;
        use BlackChpokPhaseObservation as O;
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys: Vec<_> = (0..4).map(|_| PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()).collect();
        let mut left = blackchpok_test_review(&actor, &keys);
        let mut right = blackchpok_test_review(&actor, &keys);
        let (client, server) = blackchpok_channel_pair();
        let (mut a, mut b) = (BlackChpokTestEndpoint::blackchpok_new(client),
            BlackChpokTestEndpoint::blackchpok_new(server));
        let proposal = left.blackchpok_blocks().blackchpok_propose(&[]).unwrap();
        let value = BlackChpokPhaseValue::Block(left.blackchpok_blocks().blackchpok_validate(&proposal, 0).unwrap().block);
        let mut inbox_a = BlackChpokPhaseInbox::blackchpok_new(left.blackchpok_blocks(), 0).unwrap();
        let mut inbox_b = BlackChpokPhaseInbox::blackchpok_new(right.blackchpok_blocks(), 0).unwrap();
        // TLS identities are independent from the validator keys. The
        // channels relay real signed votes, not trust in the TLS peer alone.
        for phase in [P::Prevote, P::Precommit] {
            let context = BlackChpokPhaseContext::blackchpok_new(left.blackchpok_blocks(), 0, phase).unwrap();
            for index in 0..3 {
                let vote = blackchpok_test_vote(&context, value, index, &keys[index as usize]);
                blackchpok_exchange_vote(&mut a, &mut b, &mut inbox_a, &mut inbox_b, &context, value, &vote, O::Accepted);
                if index == 0 {
                    blackchpok_exchange_vote(&mut a, &mut b, &mut inbox_a, &mut inbox_b, &context, value, &vote, O::Duplicate);
                    assert_eq!(inbox_a.blackchpok_count(phase, value), 1);
                    assert_eq!(inbox_b.blackchpok_count(phase, value), 1);
                }
            }
            assert_eq!(inbox_a.blackchpok_count(phase, value), 3);
            assert_eq!(inbox_b.blackchpok_count(phase, value), 3);
        }
        let prevote_a = inbox_a.blackchpok_certificate(P::Prevote, value).unwrap();
        let precommit_a = inbox_a.blackchpok_certificate(P::Precommit, value).unwrap();
        let prevote_b = inbox_b.blackchpok_certificate(P::Prevote, value).unwrap();
        let precommit_b = inbox_b.blackchpok_certificate(P::Precommit, value).unwrap();
        drop(inbox_a);
        drop(inbox_b);
        let head = left.blackchpok_accept(&proposal, 0, &prevote_a, &precommit_a).unwrap();
        assert_eq!(right.blackchpok_accept(&proposal, 0, &prevote_b, &precommit_b), Ok(head));
        assert_eq!(head.height, 1);
        assert_eq!(left.blackchpok_blocks().blackchpok_ledger(), right.blackchpok_blocks().blackchpok_ledger());
        assert!(a.transport.blackchpok_close(a.session));
        assert!(a.wire.borrow().blackchpok_is_closed());
    }

    #[test]
    fn blackchpok_tls_phase_transport_rejects_invalid_signature_despite_authenticated_peer() {
        use BlackChpokVotePhase as P;
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let left = blackchpok_test_review(&actor, &keys);
        let right = blackchpok_test_review(&actor, &keys);
        let (client, server) = blackchpok_channel_pair();
        let (mut a, mut b) = (BlackChpokTestEndpoint::blackchpok_new(client),
            BlackChpokTestEndpoint::blackchpok_new(server));
        let mut inbox_a = BlackChpokPhaseInbox::blackchpok_new(left.blackchpok_blocks(), 0).unwrap();
        let mut inbox_b = BlackChpokPhaseInbox::blackchpok_new(right.blackchpok_blocks(), 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(left.blackchpok_blocks(), 0, P::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let mut vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        vote.signature[0] ^= 1;
        a.transport.blackchpok_queue_vote(a.session, &context, value, &vote).unwrap();
        let mut rejected = false;
        for _ in 0..10_000 {
            a.blackchpok_step(&mut inbox_a);
            let batch = b.blackchpok_step(&mut inbox_b);
            if let Some(event) = batch.events.first() {
                use blackchpok_crypto::blackchpok_phase_transport::BlackChpokTransportError as T;
                use blackchpok_crypto::blackchpok_consensus_phases::{BlackChpokPhaseStreamError as S,
                    BlackChpokPhaseIngressError as I, BlackChpokPhaseError as E};
                use blackchpok_crypto::blackchpok_consensus_quorum::BlackChpokQuorumError as Q;
                if event.read == Some(Err(T::Ingress(S::Ingress(I::Phase(E::Quorum(Q::SignatureRejected { index: 0 })))))) {
                    assert!(event.closed);
                    rejected = true;
                    break;
                }
            }
            std::thread::yield_now();
        }
        assert!(rejected);
        assert_eq!(inbox_b.blackchpok_count(P::Prevote, value), 0);
        assert_eq!(b.transport.blackchpok_session_count(), 0);
        assert!(b.wire.borrow().blackchpok_is_closed());
    }

    #[test]
    fn blackchpok_tls_channel_reads_when_both_writers_are_not_ready() {
        use std::io::ErrorKind as K;
        let (mut client, mut server) = blackchpok_channel_pair();
        let first_a = b"first client record";
        let first_b = b"first server record";
        let second_a = b"second client record";
        let second_b = b"second server record";
        assert_eq!(client.write(first_a).unwrap(), first_a.len());
        assert_eq!(server.write(first_b).unwrap(), first_b.len());

        // Make one genuine encrypted record available in each TCP receive
        // queue before simulating the absence of writable readiness.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        for _ in 0..10_000 {
            assert!(std::time::Instant::now() < deadline);
            client.blackchpok_service_wire(false, true).unwrap();
            server.blackchpok_service_wire(false, true).unwrap();
            if !client.blackchpok_wants_wire_write() && !server.blackchpok_wants_wire_write() { break; }
            std::thread::yield_now();
        }
        client.flush().unwrap();
        server.flush().unwrap();
        assert_eq!(client.write(second_a).unwrap(), second_a.len());
        assert_eq!(server.write(second_b).unwrap(), second_b.len());

        let mut at_client = Vec::new();
        let mut at_server = Vec::new();
        let mut scratch = [0u8; 64];
        for _ in 0..10_000 {
            assert!(std::time::Instant::now() < deadline);
            for (channel, received, limit) in [
                (&mut client, &mut at_client, first_b.len()),
                (&mut server, &mut at_server, first_a.len()),
            ] {
                assert!(channel.blackchpok_wants_wire_write());
                if received.len() == limit { continue; }
                assert!(channel.blackchpok_wants_wire_read());
                // No writable callback: the second record must remain queued.
                channel.blackchpok_service_wire(true, false).unwrap();
                match channel.read(&mut scratch) {
                    Ok(n) => { assert!(n > 0); received.extend_from_slice(&scratch[..n]); }
                    Err(error) if error.kind() == K::WouldBlock => {}
                    Err(error) => panic!("Unexpected read error: {:?}", error.kind()),
                }
                assert!(received.len() <= limit);
                assert_eq!(channel.flush().unwrap_err().kind(), K::WouldBlock);
            }
            if at_client.len() == first_b.len() && at_server.len() == first_a.len() { break; }
            std::thread::yield_now();
        }
        assert_eq!(at_client.as_slice(), first_b);
        assert_eq!(at_server.as_slice(), first_a);

        // Writable readiness resumes; no lost, overwritten or duplicate bytes.
        let expected_a = [first_a.as_slice(), second_a.as_slice()].concat();
        let expected_b = [first_b.as_slice(), second_b.as_slice()].concat();
        for _ in 0..10_000 {
            assert!(std::time::Instant::now() < deadline);
            client.blackchpok_service_wire(true, true).unwrap();
            server.blackchpok_service_wire(true, true).unwrap();
            for (channel, received, limit) in [
                (&mut client, &mut at_client, expected_b.len()),
                (&mut server, &mut at_server, expected_a.len()),
            ] {
                if received.len() == limit { continue; }
                match channel.read(&mut scratch) {
                    Ok(n) => { assert!(n > 0); received.extend_from_slice(&scratch[..n]); }
                    Err(error) if error.kind() == K::WouldBlock => {}
                    Err(error) => panic!("Unexpected read error: {:?}", error.kind()),
                }
                assert!(received.len() <= limit);
            }
            if at_client.len() == expected_b.len() && at_server.len() == expected_a.len()
                && client.flush().is_ok() && server.flush().is_ok() { break; }
            std::thread::yield_now();
        }
        assert_eq!(at_client, expected_b);
        assert_eq!(at_server, expected_a);
        client.flush().unwrap();
        server.flush().unwrap();
    }

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-CHANNEL; STATE=IMPLEMENTED_UNVERIFIED
    // Single-threaded review host. One shared Shield budget across all peers.
    // The transport owns the adapter. Never hold a wire borrow across close.
    use blackchpok_crypto::blackchpok_phase_transport::BlackChpokTransportError;

    const BLACKCHPOK_TEST_HOST_SESSIONS: usize = 2;
    const BLACKCHPOK_TEST_HOST_HANDSHAKES: usize = 2;

    #[derive(Debug, PartialEq, Eq)]
    enum BlackChpokHandshakeOutcome {
        Stopped,
        Revoked,
        Authenticated(BlackChpokShieldSession),
        Expired,
        Closed,
        Rejected(BlackChpokHandshakePoolError),
        AttachFailed(BlackChpokTransportError),
    }

    #[derive(Debug)]
    #[must_use = "Inspect the stop state, handshake outcomes, transport batch and wake notification"]
    struct BlackChpokNativeTurn {
        stopped: bool,
        batch: BlackChpokTransportBatch,
        notified: bool,
        handshakes: Vec<(u64, BlackChpokHandshakeOutcome)>,
    }

    // A fatal turn is not a successful dispatch. Preserve the root cause
    // and the known lifecycle outcomes; never imply rollback or remote receipt.
    #[derive(Debug)]
    struct BlackChpokNativeFailure {
        cause: BlackChpokTransportError,
        outcome: BlackChpokNativeTurn,
    }

    struct BlackChpokTestHost {
        stopped: bool,
        pins: Option<BlackChpokPeerPins>,
        pin_authority: Option<BlackChpokPinAuthority>,
        pin_commit_mode: BlackChpokPinCommitMode,
        handshakes: BlackChpokHandshakePool<std::net::TcpStream>,
        transport: BlackChpokPhaseTransport<BlackChpokTestTlsAdapter>,
        wires: std::collections::BTreeMap<BlackChpokShieldSession,
            (BlackChpokTestWire, std::time::Instant)>,
    }

    impl BlackChpokTestHost {
        fn blackchpok_new(frame_timeout_ms: u64) -> Self {
            let limits = BlackChpokShieldLimits { sessions: BLACKCHPOK_TEST_HOST_SESSIONS as _, frame_bytes: 65_536,
                global_burst: 32, session_burst: 16, faults: 2,
                fault_window_ms: 1000, cooldown_ms: 2000 };
            Self { stopped: false, pins: None, pin_authority: None,
                pin_commit_mode: BlackChpokPinCommitMode::Volatile,
                transport: BlackChpokPhaseTransport::blackchpok_new(limits, frame_timeout_ms).unwrap(),
                wires: Default::default(),
                handshakes: BlackChpokHandshakePool::blackchpok_new(
                    BLACKCHPOK_TEST_HOST_HANDSHAKES, 4).unwrap() }
        }

        // Scoped review owners never accept the unscoped fixture path.
        fn blackchpok_new_scoped(frame_timeout_ms: u64, network: [u8; 32]) -> Self {
            let mut host = Self::blackchpok_new(frame_timeout_ms);
            host.pins = Some(BlackChpokPeerPins::blackchpok_new(network));
            host
        }

        // The public authority and revision floor come from a separate
        // trusted provisioner. Starting at a floor restores no peer trust:
        // a strictly newer signed snapshot is needed before admission.
        // This fixture neither persists nor authenticates the floor itself.
        fn blackchpok_new_signed(frame_timeout_ms: u64, network: [u8; 32],
            policy: [u8; 32],
            public: [u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
            revision_floor: u64) -> Result<Self, BlackChpokPinError> {
            if policy == [0; 32] || public.iter().all(|&byte| byte == 0) {
                return Err(BlackChpokPinError::InvalidAuthority);
            }
            let mut host = Self::blackchpok_new_scoped(frame_timeout_ms, network);
            host.pins.as_mut().unwrap().revision = revision_floor;
            host.pin_authority = Some(BlackChpokPinAuthority { policy, public });
            Ok(host)
        }

        // Bootstrap only after independently confirming the anchor store
        // has no accepted record. The first publication must CAS from None.
        fn blackchpok_new_anchored(frame_timeout_ms: u64, network: [u8; 32],
            policy: [u8; 32], public: [u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES])
            -> Result<Self, BlackChpokPinError> {
            let mut host = Self::blackchpok_new_signed(frame_timeout_ms, network, policy, public, 0)?;
            host.pin_commit_mode = BlackChpokPinCommitMode::Anchored(None);
            Ok(host)
        }

        // Exact recovery is possible without a new network signature only
        // when an independently trusted anchor names the accepted record.
        // The file cannot supply its own expected revision or digest.
        fn blackchpok_restore_signed_pins(frame_timeout_ms: u64, network: [u8; 32],
            policy: [u8; 32], public: [u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
            expected: BlackChpokPinAnchor, file: std::fs::File)
            -> Result<Self, BlackChpokPinRecordError> {
            let mut host = Self::blackchpok_new_signed(frame_timeout_ms, network, policy, public, expected.revision)
                .map_err(BlackChpokPinRecordError::Policy)?;
            let candidate = blackchpok_read_pin_record(file, network,
                host.pin_authority.as_ref().unwrap(), expected)?;
            host.pins = Some(candidate);
            host.pin_commit_mode = BlackChpokPinCommitMode::Anchored(Some(expected));
            Ok(host)
        }

        // Exclusive owner transaction. The trusted host must hold a private
        // storage lease and supply directory durability and an independent,
        // scope-bound durable CAS. These callbacks are not network input.
        // No revision is activated before positive CAS acknowledgement.
        // A conflict, lost acknowledgement or callback unwind stops this
        // owner, including existing sockets; only exact recovery may resume.
        fn blackchpok_commit_signed_pins(&mut self, path: &std::path::Path,
            network: [u8; 32], revision: u64, entries: &[([u8; 32], Vec<u8>)],
            signature: &[u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
            sync_directory: impl FnOnce() -> std::io::Result<()>,
            publish: impl FnOnce(Option<BlackChpokPinAnchor>, BlackChpokPinAnchor)
                -> Result<(), BlackChpokPinPublishError>)
            -> Result<BlackChpokNativeTurn, BlackChpokPinCommitFailure> {
            use BlackChpokPinCommitFailure as F;
            use BlackChpokPinRecordError as E;
            let unavailable = || F::BeforeCommit(E::Policy(BlackChpokPinError::Unavailable));
            if self.stopped { return Err(unavailable()); }
            let BlackChpokPinCommitMode::Anchored(previous) = self.pin_commit_mode else {
                return Err(unavailable());
            };
            let authority = self.pin_authority.as_ref().ok_or_else(unavailable)?;
            let current = self.pins.as_ref().ok_or_else(unavailable)?;
            if current.revision != previous.map_or(0, |anchor| anchor.revision) {
                return Err(unavailable());
            }
            // A failed stage or directory barrier cannot publish an anchor.
            // The previous committed record remains authoritative.
            if network != current.network {
                return Err(F::BeforeCommit(E::Policy(BlackChpokPinError::WrongNetwork)));
            }
            let next = blackchpok_stage_pin_record(path, current.network, authority,
                current.revision, revision, entries, signature).map_err(F::BeforeCommit)?;
            sync_directory().map_err(|error| F::BeforeCommit(E::Uncertain(error.kind())))?;
            let file = std::fs::File::open(path).map_err(|error| F::BeforeCommit(E::Io(error.kind())))?;
            let candidate = blackchpok_read_pin_record(file, current.network, authority, next)
                .map_err(F::BeforeCommit)?;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| publish(previous, next)))
                .unwrap_or(Err(BlackChpokPinPublishError::Uncertain));
            if let Err(cause) = result {
                return Err(F::Unconfirmed { cause, outcome: self.blackchpok_stop() });
            }
            self.pins = Some(candidate);
            self.pin_commit_mode = BlackChpokPinCommitMode::Anchored(Some(next));
            Ok(self.blackchpok_revoke_prior_pins())
        }

        fn blackchpok_replace_signed_pins(&mut self, network: [u8; 32], revision: u64,
            entries: &[([u8; 32], Vec<u8>)],
            signature: &[u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
            -> Result<BlackChpokNativeTurn, BlackChpokPinError> {
            use BlackChpokPinError as E;
            if self.stopped || self.pin_commit_mode != BlackChpokPinCommitMode::Volatile {
                return Err(E::Unavailable);
            }
            let authority = self.pin_authority.as_ref().ok_or(E::Unavailable)?;
            let current = self.pins.as_ref().ok_or(E::Unavailable)?;
            // Validate bounds, uniqueness, network and revision before
            // encoding or verifying. No state changes on any failure.
            let mut candidate = BlackChpokPeerPins::blackchpok_new(current.network);
            candidate.revision = current.revision;
            candidate.blackchpok_replace(network, revision, entries)?;
            blackchpok_crypto::blackchpok_verify_mldsa65(&authority.public,
                &blackchpok_pin_message(authority.policy, &candidate), signature)
                .map_err(|_| E::VerificationRejected)?;
            self.pins = Some(candidate);
            Ok(self.blackchpok_revoke_prior_pins())
        }

        // Unsigned provisioning is exclusively an isolated fixture path.
        // A signed owner cannot downgrade to that path.
        // A successful full snapshot fences every old ticket immediately,
        // even unchanged peers. No socket I/O or quota refund during removal.
        fn blackchpok_replace_pins(&mut self, network: [u8; 32], revision: u64,
            entries: &[([u8; 32], Vec<u8>)]) -> Result<BlackChpokNativeTurn, BlackChpokPinError> {
            if self.stopped || self.pin_authority.is_some() {
                return Err(BlackChpokPinError::Unavailable);
            }
            self.pins.as_mut().ok_or(BlackChpokPinError::Unavailable)?
                .blackchpok_replace(network, revision, entries)?;
            Ok(self.blackchpok_revoke_prior_pins())
        }

        fn blackchpok_revoke_prior_pins(&mut self) -> BlackChpokNativeTurn {
            let handshakes = std::mem::take(&mut self.handshakes.gates).into_keys()
                .map(|handle| (handle, BlackChpokHandshakeOutcome::Revoked)).collect();
            let mut batch = BlackChpokTransportBatch { events: Vec::new(), expired: Vec::new() };
            for (session, (wire, _)) in std::mem::take(&mut self.wires) {
                self.transport.blackchpok_close(session);
                wire.borrow_mut().channel = None;
                Self::blackchpok_record_closed(&mut batch, session);
            }
            BlackChpokNativeTurn { stopped: false, notified: false, handshakes, batch }
        }

        fn blackchpok_admit_pinned_handshake(&mut self, ticket: BlackChpokPeerPin,
            factory: impl FnOnce() -> Result<BlackChpokHandshakeGate<std::net::TcpStream>, BlackChpokHandshakeError>)
            -> Result<u64, BlackChpokHandshakePoolError> {
            use BlackChpokHandshakePoolError as E;
            if self.stopped { return Err(E::Gate(BlackChpokHandshakeError::Closed)); }
            if !self.pins.as_ref().is_some_and(|pins| pins.blackchpok_is_current(&ticket)) {
                return Err(E::Gate(BlackChpokHandshakeError::Policy));
            }
            self.handshakes.blackchpok_admit(|| {
                let mut gate = factory()?;
                if gate.peer != ticket.spki { return Err(BlackChpokHandshakeError::Policy); }
                gate.pin = Some(ticket);
                Ok(gate)
            })
        }

        // A trusted caller supplies an already nonblocking connected socket
        // and pinned TLS factory. Admission limits precede TLS construction.
        // Unscoped admission remains only for the existing isolated fixtures.
        fn blackchpok_admit_handshake(&mut self,
            factory: impl FnOnce() -> Result<BlackChpokHandshakeGate<std::net::TcpStream>, BlackChpokHandshakeError>)
            -> Result<u64, BlackChpokHandshakePoolError> {
            if self.stopped {
                return Err(BlackChpokHandshakePoolError::Gate(BlackChpokHandshakeError::Closed));
            }
            if self.pins.is_some() {
                return Err(BlackChpokHandshakePoolError::Gate(BlackChpokHandshakeError::Policy));
            }
            self.handshakes.blackchpok_admit(factory)
        }

        // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-NATIVE-READINESS; STATE=IMPLEMENTED_UNVERIFIED
        // Terminal local lifecycle: drop pending and established sockets,
        // discard incomplete frames and unsent output, never reopen this owner.
        // This is transport shutdown, not rollback of accepted votes or state.
        fn blackchpok_stop(&mut self) -> BlackChpokNativeTurn {
            use blackchpok_crypto::blackchpok_phase_transport::BlackChpokTransportEvent;
            self.stopped = true;
            let handshakes = std::mem::take(&mut self.handshakes.gates).into_keys()
                .map(|handle| (handle, BlackChpokHandshakeOutcome::Stopped)).collect();
            let mut events = Vec::with_capacity(self.wires.len());
            for (session, (wire, _)) in std::mem::take(&mut self.wires) {
                self.transport.blackchpok_close(session);
                // Explicitly close even if a test-only wire clone survives.
                wire.borrow_mut().channel = None;
                events.push(BlackChpokTransportEvent { session,
                    read: None, write: None, closed: true });
            }
            BlackChpokNativeTurn { stopped: true, notified: false, handshakes,
                batch: BlackChpokTransportBatch { events, expired: Vec::new() } }
        }

        fn blackchpok_attach(&mut self, channel: BlackChpokTlsChannel)
            -> Result<BlackChpokShieldSession, BlackChpokTransportError> {
            if self.stopped || channel.blackchpok_is_closed() {
                return Err(BlackChpokTransportError::Io(std::io::ErrorKind::BrokenPipe));
            }
            if let Some(pins) = &self.pins {
                let trusted = channel.pin.as_ref().is_some_and(|ticket|
                    pins.blackchpok_is_current(ticket)
                    && channel.channel.as_ref().and_then(|(conn, _)| conn.peer_certificates())
                        .is_some_and(|certs| certs.len() == 1 && certs[0].as_ref() == ticket.spki.as_slice()));
                if !trusted {
                    return Err(BlackChpokTransportError::Io(std::io::ErrorKind::PermissionDenied));
                }
            } else if channel.pin.is_some() {
                return Err(BlackChpokTransportError::Io(std::io::ErrorKind::PermissionDenied));
            }
            let deadline = std::time::Instant::now().checked_add(std::time::Duration::from_secs(30))
                .ok_or(BlackChpokTransportError::DeadlineOverflow)?;
            let wire = Rc::new(RefCell::new(channel));
            let session = self.transport.blackchpok_attach_authenticated(
                BlackChpokTestTlsAdapter(wire.clone()))?;
            self.wires.insert(session, (wire, deadline));
            Ok(session)
        }

        // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-CHANNEL; STATE=IMPLEMENTED_UNVERIFIED
        // The host wakes at the earliest connection or frame deadline.
        fn blackchpok_wait_at(&self, now: std::time::Instant)
            -> Result<Option<std::time::Duration>, BlackChpokTransportError> {
            let connection_wait = self.wires.values()
                .map(|(_, deadline)| deadline.saturating_duration_since(now))
                .min();
            let frame_wait = self.transport.blackchpok_wait_ms()?
                .map(std::time::Duration::from_millis);
            Ok(connection_wait.into_iter().chain(frame_wait).min())
        }

        // This callback does not touch the wire. An empty readiness snapshot
        // still expires partial frames and connections at their deadlines.
        fn blackchpok_on_timer(&mut self, now: std::time::Instant)
            -> Result<Vec<BlackChpokShieldSession>, BlackChpokTransportError> {
            let mut expired = self.transport.blackchpok_expire()?;
            let transport = &mut self.transport;
            self.wires.retain(|session, (wire, deadline)| {
                if wire.borrow().blackchpok_is_closed() {
                    transport.blackchpok_close(*session);
                    return false;
                }
                if now >= *deadline {
                    transport.blackchpok_close(*session);
                    expired.push(*session);
                    return false;
                }
                true
            });
            expired.sort_unstable();
            Ok(expired)
        }

        // Keep transport-layer closures distinct from successful plaintext
        // reads/writes and known expirations. A closure may already have an
        // application event; retain that progress instead of duplicating it.
        fn blackchpok_record_closed(batch: &mut BlackChpokTransportBatch,
            session: BlackChpokShieldSession) {
            use blackchpok_crypto::blackchpok_phase_transport::BlackChpokTransportEvent;
            if let Some(event) = batch.events.iter_mut().find(|event| event.session == session) {
                event.closed = true;
            } else if !batch.expired.contains(&session) {
                batch.events.push(BlackChpokTransportEvent {
                    session, read: None, write: None, closed: true,
                });
            }
        }

        // The timer also prunes TLS channels closed outside the plaintext
        // dispatcher (wire EOF, TLS rejection, explicit transport closure).
        // Report those removals once, before building the next snapshot.
        fn blackchpok_collect_timer(&mut self, now: std::time::Instant,
            batch: &mut BlackChpokTransportBatch) -> Result<(), BlackChpokTransportError> {
            let before: Vec<_> = self.wires.keys().copied().collect();
            batch.expired.extend(self.blackchpok_on_timer(now)?);
            for session in before {
                if !self.wires.contains_key(&session) {
                    Self::blackchpok_record_closed(batch, session);
                }
            }
            Ok(())
        }

        // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-CHANNEL; STATE=IMPLEMENTED_UNVERIFIED
        // Socket interest is not readiness. A future backend must register
        // these interests, wake for local work and the earliest timer, and
        // deliver a bounded readiness snapshot using the local session IDs.
        fn blackchpok_wire_interests(&self) -> Vec<BlackChpokTransportReady> {
            self.wires.iter().filter_map(|(&session, (wire, _))| {
                let channel = wire.borrow();
                let readable = channel.blackchpok_wants_wire_read();
                let writable = channel.blackchpok_wants_wire_write();
                (readable || writable).then_some(BlackChpokTransportReady {
                    session, readable, writable,
                })
            }).collect()
        }

        fn blackchpok_has_local_work(&self) -> bool {
            self.wires.iter().any(|(&session, (wire, _))| {
                let mut channel = wire.borrow_mut();
                channel.blackchpok_is_closed() || channel.blackchpok_has_local_read()
                    || (self.transport.blackchpok_wants_write(session)
                        && !channel.blackchpok_wants_wire_write())
            })
        }

        // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-NATIVE-READINESS; STATE=IMPLEMENTED_UNVERIFIED
        // Keep a synchronous borrowed-socket snapshot. The local dispatcher
        // owns session IDs, timers and TLS; the OS backend sees no authority.
        // One entrypoint returns the complete lifecycle outcome. Do not
        // project it into a batch or a wake flag at the owner boundary.
        // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-HANDSHAKE-POOL; STATE=IMPLEMENTED_UNVERIFIED
        // Pending and authenticated handles occupy disjoint snapshot ranges.
        // Only a completed policy gate may enter the authenticated transport.
        fn blackchpok_native_turn_full(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
            caller_deadline: std::time::Instant,
            wake: Option<&mut super::blackchpok_native_readiness::BlackChpokWakeReceiver>)
            -> Result<BlackChpokNativeTurn, BlackChpokNativeFailure> {
            self.blackchpok_native_turn_with_backend(inbox, caller_deadline, wake,
                super::blackchpok_native_readiness::blackchpok_wait)
        }

        // The backend is a trusted synchronous boundary. Any fatal error
        // terminates this review owner; never retry a broken poller blindly.
        fn blackchpok_native_turn_with_backend(
            &mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
            caller_deadline: std::time::Instant,
            wake: Option<&mut super::blackchpok_native_readiness::BlackChpokWakeReceiver>,
            wait: impl FnOnce(&[super::blackchpok_native_readiness::BlackChpokSocketInterest<'_>],
                std::time::Instant) -> std::io::Result<Vec<super::blackchpok_native_readiness::BlackChpokSocketReady>>,
        ) -> Result<BlackChpokNativeTurn, BlackChpokNativeFailure> {
            let original_sessions: Vec<_> = self.wires.keys().copied().collect();
            let mut outcome = BlackChpokNativeTurn { stopped: false, notified: false,
                handshakes: Vec::new(), batch: BlackChpokTransportBatch {
                    events: Vec::new(), expired: Vec::new(),
                } };
            let result = self.blackchpok_native_turn_inner(inbox, caller_deadline, wake, wait, &mut outcome);
            if outcome.stopped || result.is_err() {
                let cleanup = self.blackchpok_stop();
                outcome.stopped = true;
                outcome.handshakes.extend(cleanup.handshakes);
                // Every original session is now terminal, even if a lower
                // layer closed it before returning an error. Keep known
                // expiry/progress; otherwise report closure without guessing
                // whether any read/write completed.
                let closed = original_sessions.into_iter()
                    .chain(cleanup.batch.events.into_iter().map(|event| event.session));
                for session in closed {
                    Self::blackchpok_record_closed(&mut outcome.batch, session);
                }
            }
            outcome.batch.expired.sort_unstable();
            outcome.batch.expired.dedup();
            match result {
                Ok(()) => Ok(outcome),
                Err(cause) => Err(BlackChpokNativeFailure { cause, outcome }),
            }
        }

        fn blackchpok_native_turn_inner(
            &mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
            caller_deadline: std::time::Instant,
            mut wake: Option<&mut super::blackchpok_native_readiness::BlackChpokWakeReceiver>,
            wait: impl FnOnce(&[super::blackchpok_native_readiness::BlackChpokSocketInterest<'_>],
                std::time::Instant) -> std::io::Result<Vec<super::blackchpok_native_readiness::BlackChpokSocketReady>>,
            outcome: &mut BlackChpokNativeTurn,
        ) -> Result<(), BlackChpokTransportError> {
            use super::blackchpok_native_readiness::BlackChpokSocketInterest;
            use std::{io::ErrorKind, time::Instant};
            use BlackChpokTransportError as E;

            let stop_requested = |wake: Option<&super::blackchpok_native_readiness::BlackChpokWakeReceiver>|
                -> Result<bool, BlackChpokTransportError> {
                match wake {
                    Some(receiver) => receiver.blackchpok_stop_requested().map_err(|error| E::Io(error.kind())),
                    None => Ok(false),
                }
            };
            if self.stopped || stop_requested(wake.as_deref())? {
                outcome.stopped = true;
                return Ok(());
            }
            self.blackchpok_collect_timer(Instant::now(), &mut outcome.batch)?;
            let now = Instant::now();
            outcome.handshakes.extend(self.handshakes.blackchpok_expire_at(now).into_iter()
                .map(|handle| (handle, BlackChpokHandshakeOutcome::Expired)));
            let mut deadline = caller_deadline;
            if let Some(next) = self.handshakes.blackchpok_next_deadline() {
                deadline = deadline.min(next);
            }
            if let Some(wait) = self.blackchpok_wait_at(now)? {
                deadline = deadline.min(now.checked_add(wait).ok_or(E::DeadlineOverflow)?);
            }
            // Already collected lifecycle outcomes must be delivered now,
            // even if another live but idle socket could block this turn.
            if !outcome.batch.expired.is_empty() || !outcome.batch.events.is_empty()
                || !outcome.handshakes.is_empty() || self.blackchpok_has_local_work()
                || (self.wires.is_empty() && self.handshakes.blackchpok_count() == 0 && wake.is_none()) {
                deadline = now.min(deadline);
            }
            let interests = self.blackchpok_wire_interests();
            let pending_interests: Vec<_> = self.handshakes.gates.iter()
                .filter_map(|(&handle, gate)| {
                    let (conn, _) = gate.channel.as_ref()?;
                    let readable = !gate.ready && conn.is_handshaking() && conn.wants_read();
                    let writable = !gate.ready && conn.wants_write();
                    (readable || writable).then_some((handle, readable, writable))
                }).collect();
            let wake_index = interests.len() + pending_interests.len();
            let result = {
                let borrowed: Vec<_> = interests.iter()
                    .map(|interest| self.wires[&interest.session].0.borrow())
                    .collect();
                let mut sockets: Vec<_> = interests.iter().zip(&borrowed)
                    .map(|(interest, channel)| {
                        let (_, stream) = channel.channel.as_ref()
                            .ok_or(E::Io(ErrorKind::BrokenPipe))?;
                        Ok(BlackChpokSocketInterest { stream, readable: interest.readable,
                            writable: interest.writable })
                    }).collect::<Result<_, E>>()?;
                for &(handle, readable, writable) in &pending_interests {
                    let (_, stream) = self.handshakes.gates[&handle].channel.as_ref()
                        .ok_or(E::Io(ErrorKind::BrokenPipe))?;
                    sockets.push(BlackChpokSocketInterest { stream, readable, writable });
                }
                if let Some(receiver) = wake.as_deref() {
                    sockets.push(BlackChpokSocketInterest { stream: receiver.blackchpok_stream(),
                        readable: true, writable: false });
                }
                wait(&sockets, deadline).and_then(|ready| {
                    // Validate the complete backend result before releasing
                    // the exact snapshot or consuming a wake token. A
                    // duplicate must never spend a second handshake budget.
                    if ready.len() > sockets.len() {
                        return Err(ErrorKind::InvalidData.into());
                    }
                    let mut seen = vec![false; sockets.len()];
                    for event in &ready {
                        let interest = sockets.get(event.index)
                            .ok_or(ErrorKind::InvalidData)?;
                        if seen[event.index]
                            || (event.readable && !interest.readable)
                            || (event.writable && !interest.writable)
                            || !(event.readable || event.writable || event.terminal)
                        {
                            return Err(ErrorKind::InvalidData.into());
                        }
                        seen[event.index] = true;
                    }
                    Ok(ready)
                })
            };
            // A stop observed after waiting takes precedence over every
            // returned socket event, including simultaneous application I/O.
            // A request during an already executing bounded turn is
            // observed at the next turn boundary.
            if stop_requested(wake.as_deref())? {
                outcome.stopped = true;
                return Ok(());
            }
            // Never retry indefinitely inside a turn. On interruption,
            // dispatch local work and timers; other backend failures are
            // reported to the owner without guessing readiness.
            let observed = match result {
                Ok(ready) => ready,
                Err(error) if error.kind() == ErrorKind::Interrupted => Vec::new(),
                Err(error) => return Err(E::Io(error.kind())),
            };
            // The snapshot's borrows have ended. Expire again before
            // accepting any returned events, even if the OS woke late.
            self.blackchpok_collect_timer(Instant::now(), &mut outcome.batch)?;
            outcome.handshakes.extend(self.handshakes.blackchpok_expire().into_iter()
                .map(|handle| (handle, BlackChpokHandshakeOutcome::Expired)));
            let mut ready = Vec::with_capacity(observed.len());
            let mut pending_ready = Vec::new();
            for event in observed {
                if event.index == wake_index {
                    let receiver = wake.as_deref_mut().ok_or(E::Io(ErrorKind::InvalidData))?;
                    if event.terminal { return Err(E::Io(ErrorKind::BrokenPipe)); }
                    if event.readable {
                        outcome.notified = receiver.blackchpok_consume().map_err(|error| E::Io(error.kind()))?;
                    }
                    continue;
                }
                if event.index >= interests.len() {
                    let &(handle, _, _) = pending_interests.get(event.index - interests.len())
                        .ok_or(E::Io(ErrorKind::InvalidData))?;
                    pending_ready.push((handle, event));
                    continue;
                }
                let interest = interests.get(event.index)
                    .ok_or(E::Io(ErrorKind::InvalidData))?;
                if !self.wires.contains_key(&interest.session) { continue; }
                if event.terminal {
                    // Conservative review policy: never dispatch buffered
                    // plaintext on a terminal socket, even if readable.
                    self.transport.blackchpok_close(interest.session);
                    Self::blackchpok_record_closed(&mut outcome.batch, interest.session);
                } else {
                    ready.push(BlackChpokTransportReady { session: interest.session,
                        readable: event.readable, writable: event.writable });
                }
            }
            self.blackchpok_step_ready_into(inbox, &ready, &mut outcome.batch)?;
            // Service established traffic first. Any newly authenticated
            // channel starts application dispatch on the next turn.
            for (handle, event) in pending_ready {
                // Established work and earlier handshakes may have consumed
                // the remaining time since the native readiness snapshot.
                outcome.handshakes.extend(self.handshakes.blackchpok_expire().into_iter()
                    .map(|id| (id, BlackChpokHandshakeOutcome::Expired)));
                if !self.handshakes.gates.contains_key(&handle) { continue; }
                if event.terminal {
                    self.handshakes.blackchpok_cancel(handle);
                    outcome.handshakes.push((handle, BlackChpokHandshakeOutcome::Closed));
                    continue;
                }
                match self.handshakes.blackchpok_step_ready(handle, event.readable, event.writable) {
                    Ok(false) => {}
                    Ok(true) => {
                        let handshake_outcome = match self.handshakes.blackchpok_take_channel(handle) {
                            Ok(channel) => match self.blackchpok_attach(channel) {
                                Ok(session) => BlackChpokHandshakeOutcome::Authenticated(session),
                                Err(error) => BlackChpokHandshakeOutcome::AttachFailed(error),
                            },
                            Err(BlackChpokHandshakePoolError::Gate(BlackChpokHandshakeError::Timeout)) =>
                                BlackChpokHandshakeOutcome::Expired,
                            Err(error) => BlackChpokHandshakeOutcome::Rejected(error),
                        };
                        outcome.handshakes.push((handle, handshake_outcome));
                    }
                    Err(BlackChpokHandshakePoolError::Gate(BlackChpokHandshakeError::Timeout)) =>
                        outcome.handshakes.push((handle, BlackChpokHandshakeOutcome::Expired)),
                    Err(error) => outcome.handshakes.push((handle, BlackChpokHandshakeOutcome::Rejected(error))),
                }
            }
            outcome.handshakes.extend(self.handshakes.blackchpok_expire().into_iter()
                .map(|handle| (handle, BlackChpokHandshakeOutcome::Expired)));
            Ok(())
        }

        // Existing loopback driver remains an explicit nonblocking probe.
        // It is not a native OS readiness backend.
        fn blackchpok_step(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>)
            -> Result<BlackChpokTransportBatch, BlackChpokTransportError> {
            let ready = self.blackchpok_wire_interests();
            self.blackchpok_step_ready(inbox, &ready)
        }

        fn blackchpok_step_ready(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
            ready: &[BlackChpokTransportReady])
            -> Result<BlackChpokTransportBatch, BlackChpokTransportError> {
            let mut batch = BlackChpokTransportBatch { expired: Vec::new(), events: Vec::new() };
            self.blackchpok_step_ready_into(inbox, ready, &mut batch)?;
            Ok(batch)
        }

        fn blackchpok_step_ready_into(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
            ready: &[BlackChpokTransportReady], batch: &mut BlackChpokTransportBatch)
            -> Result<(), BlackChpokTransportError> {
            if self.stopped {
                return Err(BlackChpokTransportError::Io(std::io::ErrorKind::BrokenPipe));
            }
            if ready.len() > 2 * BLACKCHPOK_TEST_HOST_SESSIONS {
                return Err(BlackChpokTransportError::ReadyBatchCapacity);
            }
            self.blackchpok_collect_timer(std::time::Instant::now(), batch)?;
            let mut pending = std::collections::BTreeMap::new();
            for event in ready {
                if self.wires.contains_key(&event.session) {
                    let flags = pending.entry(event.session).or_insert((false, false));
                    flags.0 |= event.readable;
                    flags.1 |= event.writable;
                }
            }
            // No wire I/O on an absent readiness notification. Merge
            // duplicate notifications before spending a per-session budget.
            for (session, (readable, writable)) in pending {
                let mut channel = self.wires[&session].0.borrow_mut();
                let _ = channel.blackchpok_service_wire(readable, writable);
            }
            self.blackchpok_collect_timer(std::time::Instant::now(), batch)?;

            // A buffered plaintext fragment or a local write/flush must
            // progress even when no new OS readiness notification arrives.
            // Conversely a queued ciphertext chunk needs writable readiness,
            // not an immediate retry loop in the application dispatcher.
            let application_ready: Vec<_> = self.wires.iter()
                .filter_map(|(&session, (wire, _))| {
                    let mut channel = wire.borrow_mut();
                    let readable = channel.blackchpok_has_local_read();
                    let writable = self.transport.blackchpok_wants_write(session)
                        && !channel.blackchpok_wants_wire_write();
                    (readable || writable).then_some(BlackChpokTransportReady {
                        session, readable, writable,
                    })
                }).collect();
            match self.transport.blackchpok_service_ready(inbox, &application_ready) {
                Ok(observed) => {
                    batch.expired.extend(observed.expired);
                    batch.events.extend(observed.events);
                }
                Err(failure) => {
                    batch.expired.extend(failure.batch.expired);
                    batch.events.extend(failure.batch.events);
                    // The native owner will close all remaining channels,
                    // preserving these actual partial results in its report.
                    return Err(failure.cause);
                }
            }
            self.blackchpok_collect_timer(std::time::Instant::now(), batch)?;
            batch.expired.sort_unstable();
            batch.expired.dedup();
            for event in &mut batch.events {
                event.closed = !self.wires.contains_key(&event.session);
            }
            Ok(())
        }
    }

    #[test]
    fn blackchpok_tls_host_bounds_capacity_and_reclaims_silent_sessions() {
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer, a) = blackchpok_channel_pair();
        let (_other, b) = blackchpok_channel_pair();
        let (_extra, c) = blackchpok_channel_pair();
        let first = host.blackchpok_attach(a).unwrap();
        let second = host.blackchpok_attach(b).unwrap();
        assert_eq!(host.blackchpok_attach(c), Err(BlackChpokTransportError::Capacity));
        assert_eq!(host.wires.len(), 2);
        let wire = host.wires[&first].0.clone();
        let deadline = host.wires[&second].1;
        assert_eq!(host.blackchpok_on_timer(deadline).unwrap(), vec![first, second]);
        assert!(wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        let (_replacement, d) = blackchpok_channel_pair();
        let next = host.blackchpok_attach(d).unwrap();
        assert!(next != first && next != second);
        assert!(!host.transport.blackchpok_close(first));
        assert_eq!(host.transport.blackchpok_session_count(), 1);
    }

    #[test]
    fn blackchpok_tls_host_preserves_signed_vote_when_another_peer_disconnects() {
        use BlackChpokVotePhase as P;
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let mut sender_inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (departing, a) = blackchpok_channel_pair();
        let (peer, b) = blackchpok_channel_pair();
        let lost = host.blackchpok_attach(a).unwrap();
        let live = host.blackchpok_attach(b).unwrap();
        let mut sender = BlackChpokTestEndpoint::blackchpok_new(peer);
        sender.transport.blackchpok_queue_vote(sender.session, &context, value, &vote).unwrap();
        drop(departing);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            sender.blackchpok_step(&mut sender_inbox);
            host.blackchpok_step(&mut inbox).unwrap();
            if !host.wires.contains_key(&lost) && inbox.blackchpok_count(P::Prevote, value) == 1 {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(inbox.blackchpok_count(P::Prevote, value), 1);
        assert_eq!(host.transport.blackchpok_session_count(), 1);
        assert_eq!(host.wires.len(), 1);
        assert!(host.wires.contains_key(&live));
    }

    #[test]
    fn blackchpok_tls_host_schedules_queued_vote_expiry_without_socket_readiness() {
        use std::time::{Duration, Instant};

        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let context = BlackChpokPhaseContext::blackchpok_new(
            review.blackchpok_blocks(), 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);

        let mut host = BlackChpokTestHost::blackchpok_new(100);
        assert_eq!(host.blackchpok_wait_at(Instant::now()).unwrap(), None);
        let (_peer, channel) = blackchpok_channel_pair();
        let session = host.blackchpok_attach(channel).unwrap();
        let wire = host.wires[&session].0.clone();
        let connection_deadline = host.wires[&session].1;
        assert_eq!(host.blackchpok_wait_at(connection_deadline - Duration::from_secs(10)).unwrap(),
            Some(Duration::from_secs(10)));

        host.transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        let wait = host.blackchpok_wait_at(Instant::now()).unwrap().unwrap();
        assert!(wait <= Duration::from_millis(100));
        let guard = Instant::now() + Duration::from_secs(5);
        loop {
            let expired = host.blackchpok_on_timer(Instant::now()).unwrap();
            if !expired.is_empty() {
                assert_eq!(expired, vec![session]);
                break;
            }
            assert!(Instant::now() < guard);
            let remaining = host.blackchpok_wait_at(Instant::now()).unwrap().unwrap();
            assert!(remaining <= Duration::from_millis(100));
            std::thread::sleep(remaining.max(Duration::from_millis(1)));
        }
        assert!(wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        assert_eq!(host.blackchpok_wait_at(Instant::now()).unwrap(), None);
    }

    #[test]
    fn blackchpok_tls_host_dispatches_buffered_vote_without_new_wire_readiness() {
        use BlackChpokVotePhase as P;
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let mut sender_inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (peer, channel) = blackchpok_channel_pair();
        let session = host.blackchpok_attach(channel).unwrap();
        let mut sender = BlackChpokTestEndpoint::blackchpok_new(peer);
        sender.transport.blackchpok_queue_vote(sender.session, &context, value, &vote).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while sender.transport.blackchpok_wants_write(sender.session) {
            assert!(std::time::Instant::now() < deadline);
            sender.blackchpok_step(&mut sender_inbox);
            assert!(host.blackchpok_step_ready(&mut inbox, &[]).unwrap().events.is_empty());
            std::thread::yield_now();
        }
        assert_eq!(inbox.blackchpok_count(P::Prevote, value), 0);
        assert!(!host.blackchpok_has_local_work());
        let read = BlackChpokTransportReady { session, readable: true, writable: false };
        assert!(host.blackchpok_wire_interests().iter()
            .any(|interest| interest.session == session && interest.readable));
        // The first application read consumes just one byte at a frame
        // boundary. The rest of that TLS record remains locally runnable.
        while !host.blackchpok_has_local_work() {
            assert!(std::time::Instant::now() < deadline);
            host.blackchpok_step_ready(&mut inbox, &[read, read]).unwrap();
            std::thread::yield_now();
        }
        let local = host.blackchpok_step_ready(&mut inbox, &[]).unwrap();
        assert_eq!(local.events.len(), 1);
        assert_eq!(local.events[0].session, session);
        assert!(matches!(local.events[0].read,
            Some(Ok(BlackChpokTransportProgress::Pending { .. }))));
        while inbox.blackchpok_count(P::Prevote, value) == 0 {
            assert!(std::time::Instant::now() < deadline);
            host.blackchpok_step_ready(&mut inbox, &[read]).unwrap();
            std::thread::yield_now();
        }
        assert_eq!(inbox.blackchpok_count(P::Prevote, value), 1);
        assert!(!host.blackchpok_has_local_work());
    }

    #[test]
    fn blackchpok_tls_host_withholds_wire_writes_and_rejects_stale_or_oversized_events() {
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(
            blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_old_peer, old_channel) = blackchpok_channel_pair();
        let stale = host.blackchpok_attach(old_channel).unwrap();
        assert!(host.transport.blackchpok_close(stale));
        host.blackchpok_on_timer(std::time::Instant::now()).unwrap();
        let (_peer, channel) = blackchpok_channel_pair();
        let session = host.blackchpok_attach(channel).unwrap();
        host.transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        assert!(host.blackchpok_has_local_work());
        let write = BlackChpokTransportReady { session, readable: false, writable: true };
        assert!(matches!(host.blackchpok_step_ready(&mut inbox, &[write; 5]),
            Err(BlackChpokTransportError::ReadyBatchCapacity)));
        assert!(!host.wires[&session].0.borrow().blackchpok_wants_wire_write());
        let local = host.blackchpok_step_ready(&mut inbox, &[]).unwrap();
        assert_eq!(local.events.len(), 1);
        assert!(local.events[0].write.is_some());
        assert!(host.wires[&session].0.borrow().blackchpok_wants_wire_write());
        assert!(!host.blackchpok_has_local_work());
        let stale_write = BlackChpokTransportReady { session: stale, ..write };
        for _ in 0..16 {
            assert!(host.blackchpok_step_ready(&mut inbox, &[stale_write, stale_write])
                .unwrap().events.is_empty());
            assert!(host.wires[&session].0.borrow().blackchpok_wants_wire_write());
        }
        assert!(host.blackchpok_wire_interests().iter()
            .any(|interest| interest.session == session && interest.writable));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while host.transport.blackchpok_wants_write(session) {
            assert!(std::time::Instant::now() < deadline);
            host.blackchpok_step_ready(&mut inbox, &[write]).unwrap();
            std::thread::yield_now();
        }
        assert!(!host.wires[&session].0.borrow().blackchpok_wants_wire_write());
        assert!(!host.blackchpok_has_local_work());
    }


    #[test]
    fn blackchpok_tls_channel_recovers_from_real_tcp_write_backpressure() {
        use std::{io::ErrorKind as K, time::{Duration, Instant}};

        // Real local TCP, not a mock or withheld writable flag. The receiver
        // deliberately does not read until the sender observes OS backpressure.
        // Fixed byte/time ceilings and constant-size scratch buffers keep this
        // regression bounded even on unusually large socket buffers.
        const BLACKCHPOK_TEST_MAX_BYTES: usize = 64 * 1024 * 1024;
        const BLACKCHPOK_TEST_TIMEOUT: Duration = Duration::from_secs(20);
        let (mut sender, mut receiver) = blackchpok_channel_pair();
        let mut scratch = [0u8; BLACKCHPOK_TLS_CHANNEL_STEP];
        let mut sent = 0usize;
        let fill_deadline = Instant::now() + BLACKCHPOK_TEST_TIMEOUT;
        loop {
            assert!(Instant::now() < fill_deadline, "TCP backpressure fill deadline");
            if !sender.blackchpok_wants_wire_write() {
                assert!(sent < BLACKCHPOK_TEST_MAX_BYTES, "TCP backpressure byte ceiling");
                let limit = scratch.len().min(BLACKCHPOK_TEST_MAX_BYTES - sent);
                for (index, byte) in scratch[..limit].iter_mut().enumerate() {
                    *byte = ((sent + index) % 251) as u8;
                }
                let count = sender.write(&scratch[..limit]).unwrap();
                assert!(count > 0 && count <= limit);
                sent += count;
            }
            if sender.blackchpok_service_wire_observed(false, true).unwrap() {
                break;
            }
        }
        assert!(sent > 0);
        assert!(sender.blackchpok_wants_wire_write());
        assert_eq!(sender.flush().unwrap_err().kind(), K::WouldBlock);

        // Reverse traffic must still make progress while the sender retains
        // the ciphertext that was actually blocked by the operating system.
        let reply = b"blackchpok-reverse-progress";
        assert_eq!(receiver.write(reply).unwrap(), reply.len());
        let mut reverse = [0u8; 64];
        let mut received = 0usize;
        let reverse_deadline = Instant::now() + BLACKCHPOK_TEST_TIMEOUT;
        while received < reply.len() {
            assert!(Instant::now() < reverse_deadline, "Reverse traffic deadline");
            receiver.blackchpok_service_wire(false, true).unwrap();
            sender.blackchpok_service_wire(true, false).unwrap();
            match sender.read(&mut reverse[received..reply.len()]) {
                Ok(n) => { assert!(n > 0); received += n; }
                Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                Err(error) => panic!("Unexpected reverse read error: {:?}", error.kind()),
            }
            assert!(sender.blackchpok_wants_wire_write());
            std::thread::yield_now();
        }
        assert_eq!(&reverse[..received], reply);
        receiver.flush().unwrap();

        // Resume receiver reads and sender writes. Verify every original
        // plaintext byte and exact total without retaining the full stream.
        let mut drained = 0usize;
        let drain_deadline = Instant::now() + BLACKCHPOK_TEST_TIMEOUT;
        while drained < sent || sender.blackchpok_wants_wire_write() {
            assert!(Instant::now() < drain_deadline, "TCP recovery drain deadline");
            sender.blackchpok_service_wire(false, true).unwrap();
            receiver.blackchpok_service_wire(true, false).unwrap();
            match receiver.read(&mut scratch) {
                Ok(n) => {
                    assert!(n > 0 && n <= sent - drained);
                    for (index, byte) in scratch[..n].iter().enumerate() {
                        assert_eq!(*byte, ((drained + index) % 251) as u8);
                    }
                    drained += n;
                }
                Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                Err(error) => panic!("Unexpected recovery read error: {:?}", error.kind()),
            }
            std::thread::yield_now();
        }
        assert_eq!(drained, sent);
        sender.flush().unwrap();
        assert_eq!(receiver.read(&mut scratch).unwrap_err().kind(), K::WouldBlock);
        assert!(!sender.blackchpok_is_closed() && !receiver.blackchpok_is_closed());
    }


    #[test]
    fn blackchpok_tls_native_turn_delivers_votes_and_isolates_disconnected_peer() {
        use BlackChpokVotePhase as P;
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let mut sender_inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, P::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (departing, a) = blackchpok_channel_pair();
        let (peer, b) = blackchpok_channel_pair();
        let lost = host.blackchpok_attach(a).unwrap();
        let live = host.blackchpok_attach(b).unwrap();
        let mut sender = BlackChpokTestEndpoint::blackchpok_new(peer);
        sender.transport.blackchpok_queue_vote(sender.session, &context, value, &vote).unwrap();
        drop(departing);
        let guard = Instant::now() + Duration::from_secs(5);
        let mut closures = 0;
        while host.wires.contains_key(&lost) || inbox.blackchpok_count(P::Prevote, value) == 0 {
            assert!(Instant::now() < guard, "Native inbound vote deadline");
            sender.blackchpok_step(&mut sender_inbox);
            let turn = host.blackchpok_native_turn_full(&mut inbox, Instant::now() + Duration::from_millis(5), None).unwrap();
            assert!(!turn.stopped && !turn.notified && turn.handshakes.is_empty());
            closures += turn.batch.events.iter().filter(|event| event.session == lost && event.closed).count();
            assert!(!turn.batch.expired.contains(&lost));
        }
        assert_eq!(closures, 1);
        assert_eq!(inbox.blackchpok_count(P::Prevote, value), 1);
        assert_eq!(host.transport.blackchpok_session_count(), 1);
        assert!(host.wires.contains_key(&live));

        host.transport.blackchpok_queue_vote(live, &context, value, &vote).unwrap();
        let guard = Instant::now() + Duration::from_secs(5);
        while host.transport.blackchpok_wants_write(live)
            || sender_inbox.blackchpok_count(P::Prevote, value) == 0 {
            assert!(Instant::now() < guard, "Native outbound vote deadline");
            let turn = host.blackchpok_native_turn_full(&mut inbox, Instant::now() + Duration::from_millis(5), None).unwrap();
            assert!(!turn.stopped && !turn.notified && turn.handshakes.is_empty());
            sender.blackchpok_step(&mut sender_inbox);
        }
        assert_eq!(sender_inbox.blackchpok_count(P::Prevote, value), 1);
        assert_eq!(host.transport.blackchpok_session_count(), 1);
    }

    #[test]
    fn blackchpok_tls_native_turn_expires_partial_frame_during_idle_socket_wait() {
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(200);
        let (mut peer, channel) = blackchpok_channel_pair();
        let session = host.blackchpok_attach(channel).unwrap();
        let wire = host.wires[&session].0.clone();
        assert_eq!(peer.write(&[0x42]).unwrap(), 1);
        let guard = Instant::now() + Duration::from_secs(5);
        while peer.blackchpok_wants_wire_write() {
            assert!(Instant::now() < guard);
            peer.blackchpok_service_wire(false, true).unwrap();
            std::thread::yield_now();
        }
        // First actual read starts a frame, then the live peer stays silent.
        loop {
            assert!(Instant::now() < guard);
            let turn = host.blackchpok_native_turn_full(&mut inbox, guard, None).unwrap();
            assert!(!turn.stopped && !turn.notified && turn.handshakes.is_empty());
            if turn.batch.events.iter().any(|event| event.session == session &&
                matches!(event.read, Some(Ok(BlackChpokTransportProgress::Pending { .. })))) {
                break;
            }
        }
        let wait = host.blackchpok_wait_at(Instant::now()).unwrap().unwrap();
        assert!(wait <= Duration::from_millis(200));
        let mut expired = Vec::new();
        while expired.is_empty() {
            assert!(Instant::now() < guard);
            // No synthetic readiness and no explicit sleep in this driver.
            let turn = host.blackchpok_native_turn_full(&mut inbox, guard, None).unwrap();
            assert!(!turn.stopped && !turn.notified && turn.handshakes.is_empty());
            expired = turn.batch.expired;
        }
        assert_eq!(expired, vec![session]);
        assert!(wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        assert!(!peer.blackchpok_is_closed());
    }


    #[test]
    fn blackchpok_tls_native_turn_wakes_without_network_traffic() {
        use super::blackchpok_native_readiness::blackchpok_wake_pair;
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (sender, mut receiver) = blackchpok_wake_pair().unwrap();
        // Both empty and idle authenticated hosts must be interruptible.
        let mut peer = None;
        for with_peer in [false, true] {
            if with_peer {
                let (remote, channel) = blackchpok_channel_pair();
                peer = Some(remote);
                host.blackchpok_attach(channel).unwrap();
            }
            let producer = sender.clone();
            let worker = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                producer.blackchpok_notify().unwrap()
            });
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut notified = false;
            while !notified && Instant::now() < deadline {
                let turn = host.blackchpok_native_turn_full(
                    &mut inbox, deadline, Some(&mut receiver)).unwrap();
                assert!(!turn.stopped && turn.handshakes.is_empty());
                assert!(turn.batch.events.is_empty() && turn.batch.expired.is_empty());
                notified = turn.notified;
            }
            assert!(worker.join().unwrap());
            assert!(notified, "Native wait did not observe local notification");
            assert_eq!(host.transport.blackchpok_session_count(), usize::from(with_peer));
        }
        assert!(peer.is_some());
    }


    fn blackchpok_sign_pin_fixture(key: &PqdsaKeyPair, policy: [u8; 32], network: [u8; 32],
        revision: u64, entries: &[([u8; 32], Vec<u8>)])
        -> [u8; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES] {
        let mut candidate = BlackChpokPeerPins::blackchpok_new(network);
        candidate.blackchpok_replace(network, revision, entries).unwrap();
        let mut signature = [0; blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES];
        assert_eq!(key.sign(&blackchpok_pin_message(policy, &candidate), &mut signature).unwrap(),
            signature.len());
        signature
    }

    #[test]
    fn blackchpok_tls_signed_pins_reject_wrong_authority_scope_and_tampering() {
        use aws_lc_rs::signature::KeyPair;
        use BlackChpokPinError as E;
        let network = [1; 32];
        let policy = [2; 32];
        let peer = [3; 32];
        let other_peer = [4; 32];
        let authority = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let wrong = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public = authority.public_key().as_ref().try_into().unwrap();
        let (_, pin) = blackchpok_ephemeral_identity();
        let (_, other_pin) = blackchpok_ephemeral_identity();
        let (server_key, _) = blackchpok_ephemeral_identity();
        let entries = [(peer, pin.clone()), (other_peer, other_pin)];
        let mut host = BlackChpokTestHost::blackchpok_new_signed(5000, network, policy, public, 0).unwrap();
        let signature = blackchpok_sign_pin_fixture(&authority, policy, network, 1, &entries);
        let reversed = [entries[1].clone(), entries[0].clone()];
        let update = host.blackchpok_replace_signed_pins(network, 1, &reversed, &signature).unwrap();
        assert!(update.batch.events.is_empty() && update.handshakes.is_empty());
        let ticket = host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).unwrap();
        let (_silent, socket) = blackchpok_loopback_pair();
        let handle = host.blackchpok_admit_pinned_handshake(ticket.clone(), || BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, pin.clone())), socket, pin.clone())).unwrap();

        let revoke = blackchpok_sign_pin_fixture(&authority, policy, network, 2, &[]);
        let wrong_sig = blackchpok_sign_pin_fixture(&wrong, policy, network, 2, &[]);
        let wrong_scope = blackchpok_sign_pin_fixture(&authority, [9; 32], network, 2, &[]);
        let wrong_network = blackchpok_sign_pin_fixture(&authority, policy, [9; 32], 2, &[]);
        let mut damaged = revoke;
        damaged[0] ^= 1;
        for rejected in [&wrong_sig, &wrong_scope, &wrong_network, &damaged] {
            assert!(matches!(host.blackchpok_replace_signed_pins(network, 2, &[], rejected),
                Err(E::VerificationRejected)));
        }
        assert!(matches!(host.blackchpok_replace_signed_pins(network, 3, &[], &revoke),
            Err(E::VerificationRejected)));
        assert!(matches!(host.blackchpok_replace_signed_pins(network, 2, &entries, &revoke),
            Err(E::VerificationRejected)));
        assert!(matches!(host.blackchpok_replace_pins(network, 2, &[]), Err(E::Unavailable)));
        assert!(matches!(host.blackchpok_replace_signed_pins(network, 1, &entries, &signature),
            Err(E::StaleRevision)));
        assert!(host.pins.as_ref().unwrap().blackchpok_is_current(&ticket));
        assert_eq!(host.handshakes.blackchpok_count(), 1);
        let update = host.blackchpok_replace_signed_pins(network, 2, &[], &revoke).unwrap();
        assert_eq!(update.handshakes, vec![(handle, BlackChpokHandshakeOutcome::Revoked)]);
        assert!(!host.pins.as_ref().unwrap().blackchpok_is_current(&ticket));
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert!(host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).is_none());
    }

    static BLACKCHPOK_PIN_TEST_SEQ: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);

    struct BlackChpokPinTestDir(std::path::PathBuf);
    impl BlackChpokPinTestDir {
        fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_PIN_TEST_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let path = base.join(format!("blackchpok_pin_test_{}_{n}", std::process::id()));
                let mut builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("Synthetic pin directory: {error}"),
                }
            }
            panic!("Synthetic pin directory exhausted")
        }
    }
    impl Drop for BlackChpokPinTestDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn blackchpok_tls_pin_record_restores_exact_accepted_snapshot() {
        use aws_lc_rs::signature::KeyPair;
        use BlackChpokPinRecordError as E;
        let root = BlackChpokPinTestDir::blackchpok_new();
        let path = root.0.join("blackchpok_revision_7.bin");
        let old_path = root.0.join("blackchpok_revision_6.bin");
        let network = [1; 32];
        let policy = [2; 32];
        let peer = [3; 32];
        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public = key.public_key().as_ref().try_into().unwrap();
        let authority = BlackChpokPinAuthority { policy, public };
        let (_, pin) = blackchpok_ephemeral_identity();
        let entries = [(peer, pin.clone())];
        let signature = blackchpok_sign_pin_fixture(&key, policy, network, 7, &entries);
        let old = blackchpok_sign_pin_fixture(&key, policy, network, 6, &entries);
        let expected = blackchpok_stage_pin_record(&path, network, &authority, 6, 7, &entries, &signature).unwrap();
        let old_anchor = blackchpok_stage_pin_record(&old_path, network, &authority, 0, 6, &entries, &old).unwrap();
        assert_eq!(expected.revision, 7);
        assert!(matches!(blackchpok_stage_pin_record(&path, network, &authority, 6, 7, &entries, &signature),
            Err(E::Io(std::io::ErrorKind::AlreadyExists))));
        assert!(matches!(blackchpok_stage_pin_record(&root.0.join("blackchpok_stale.bin"), network, &authority,
            7, 6, &entries, &old), Err(E::Policy(BlackChpokPinError::StaleRevision))));
        let restored = BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy, public,
            expected, std::fs::File::open(&path).unwrap()).unwrap();
        let ticket = restored.pins.as_ref().unwrap().blackchpok_lookup(network, peer).unwrap();
        assert_eq!(ticket.revision, 7);
        assert_eq!(ticket.spki, pin);
        assert!(matches!(BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy, public,
            expected, std::fs::File::open(&old_path).unwrap()), Err(E::AnchorMismatch)));
        assert!(matches!(BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy, public,
            old_anchor, std::fs::File::open(&path).unwrap()), Err(E::AnchorMismatch)));
        // A different valid signed snapshot at the same revision is not
        // accepted as the exact externally selected record.
        let conflict_path = root.0.join("blackchpok_conflict.bin");
        let conflict = blackchpok_sign_pin_fixture(&key, policy, network, 7, &[]);
        blackchpok_stage_pin_record(&conflict_path, network, &authority, 6, 7, &[], &conflict).unwrap();
        assert!(matches!(BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy, public,
            expected, std::fs::File::open(conflict_path).unwrap()), Err(E::AnchorMismatch)));
    }

    #[test]
    fn blackchpok_tls_pin_record_rejects_corruption_and_invalid_framing() {
        use aws_lc_rs::signature::KeyPair;
        use BlackChpokPinRecordError as E;
        let root = BlackChpokPinTestDir::blackchpok_new();
        let path = root.0.join("blackchpok_revision_1.bin");
        let network = [1; 32];
        let policy = [2; 32];
        let peer = [3; 32];
        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public = key.public_key().as_ref().try_into().unwrap();
        let authority = BlackChpokPinAuthority { policy, public };
        let (_, pin) = blackchpok_ephemeral_identity();
        let entries = [(peer, pin)];
        let signature = blackchpok_sign_pin_fixture(&key, policy, network, 1, &entries);
        let mut damaged = signature;
        damaged[0] ^= 1;
        assert!(matches!(blackchpok_stage_pin_record(&path, network, &authority, 0, 1, &entries, &damaged),
            Err(E::Policy(BlackChpokPinError::VerificationRejected))));
        assert!(!path.exists());
        let expected = blackchpok_stage_pin_record(&path, network, &authority, 0, 1, &entries, &signature).unwrap();
        let record = std::fs::read(&path).unwrap();
        for length in [0, 1, record.len() - 1] {
            assert!(blackchpok_verify_pin_record(network, &authority, expected, &record[..length]).is_err());
        }
        let mut changed = record.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(matches!(blackchpok_verify_pin_record(network, &authority, expected, &changed), Err(E::AnchorMismatch)));
        let forged_anchor = blackchpok_pin_record_anchor(1, &changed);
        assert!(matches!(blackchpok_verify_pin_record(network, &authority, forged_anchor, &changed),
            Err(E::Policy(BlackChpokPinError::VerificationRejected))));
        let mut extra = record.clone();
        extra.insert(record.len() - signature.len(), 0);
        let extra_anchor = blackchpok_pin_record_anchor(1, &extra);
        assert!(matches!(blackchpok_verify_pin_record(network, &authority, extra_anchor, &extra), Err(E::Framing)));
        let wrong = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let wrong_authority = BlackChpokPinAuthority { policy, public: wrong.public_key().as_ref().try_into().unwrap() };
        assert!(matches!(blackchpok_verify_pin_record(network, &wrong_authority, expected, &record),
            Err(E::Policy(BlackChpokPinError::VerificationRejected))));
        let oversized_path = root.0.join("blackchpok_oversized.bin");
        let oversized = std::fs::File::create(&oversized_path).unwrap();
        oversized.set_len(BLACKCHPOK_PIN_RECORD_MAX as u64 + 1).unwrap();
        drop(oversized);
        assert!(matches!(blackchpok_read_pin_record(std::fs::File::open(oversized_path).unwrap(),
            network, &authority, expected), Err(E::Framing)));
    }

    #[test]
    fn blackchpok_tls_pin_commit_orders_stage_barrier_and_anchor_before_activation() {
        use aws_lc_rs::signature::KeyPair;
        use std::cell::Cell;
        use BlackChpokPinCommitFailure as F;
        use BlackChpokPinRecordError as E;
        let root = BlackChpokPinTestDir::blackchpok_new();
        let network = [1; 32];
        let policy = [2; 32];
        let peer = [3; 32];
        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public = key.public_key().as_ref().try_into().unwrap();
        let (_, pin) = blackchpok_ephemeral_identity();
        let entries = [(peer, pin)];
        let signature = blackchpok_sign_pin_fixture(&key, policy, network, 1, &entries);
        let mut host = BlackChpokTestHost::blackchpok_new_anchored(5000, network, policy, public).unwrap();
        let path = root.0.join("blackchpok_revision_1.bin");
        let anchor = Cell::new(None);
        let barrier = Cell::new(false);
        assert!(matches!(host.blackchpok_replace_signed_pins(network, 1, &entries, &signature),
            Err(BlackChpokPinError::Unavailable)));
        assert!(matches!(host.blackchpok_commit_signed_pins(&path, [9; 32], 1, &entries, &signature,
            || panic!("Wrong scope reached directory barrier"), |_, _| panic!("Wrong scope published")),
            Err(F::BeforeCommit(E::Policy(BlackChpokPinError::WrongNetwork)))));
        assert!(!path.exists());
        let update = host.blackchpok_commit_signed_pins(&path, network, 1, &entries, &signature,
            || { assert!(path.is_file()); barrier.set(true); Ok(()) },
            |previous, next| {
                assert!(barrier.get());
                assert_eq!(previous, anchor.get());
                assert_eq!(next, blackchpok_pin_record_anchor(1, &std::fs::read(&path).unwrap()));
                anchor.set(Some(next));
                Ok(())
            }).unwrap();
        assert!(update.handshakes.is_empty() && update.batch.events.is_empty());
        assert_eq!(host.pin_commit_mode, BlackChpokPinCommitMode::Anchored(anchor.get()));
        let ticket = host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).unwrap();
        let revoke = blackchpok_sign_pin_fixture(&key, policy, network, 2, &[]);
        let orphan = root.0.join("blackchpok_orphan.bin");
        assert!(matches!(host.blackchpok_commit_signed_pins(&orphan, network, 2, &[], &revoke,
            || Err(std::io::ErrorKind::Other.into()), |_, _| panic!("Failed barrier published")),
            Err(F::BeforeCommit(E::Uncertain(std::io::ErrorKind::Other)))));
        assert!(orphan.is_file());
        assert!(!host.stopped && host.pins.as_ref().unwrap().blackchpok_is_current(&ticket));
        let accepted = anchor.get().unwrap();
        assert!(matches!(BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy,
            public, accepted, std::fs::File::open(orphan).unwrap()), Err(E::AnchorMismatch)));
        let restored = BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy, public,
            accepted, std::fs::File::open(path).unwrap()).unwrap();
        assert!(restored.pins.as_ref().unwrap().blackchpok_is_current(&ticket));
    }

    #[cfg(any(target_os="linux",target_os="macos"))]
    #[test]
    fn blackchpok_tls_pin_commit_real_retention_and_exact_recovery() {
        use aws_lc_rs::signature::KeyPair;
        use blackchpok_crypto::blackchpok_storage_lease::{
            blackchpok_recovery_anchor_store::{BlackChpokTransportPinRetention,BlackChpokAnchorStoreError},
            blackchpok_recovery_journal::BlackChpokRecoveryJournalHead,
        };
        use BlackChpokPinCommitFailure as F;
        let primary=BlackChpokPinTestDir::blackchpok_new();
        let retained=BlackChpokPinTestDir::blackchpok_new();
        let network=[1;32];let policy=[2;32];let peer=[3;32];
        let key=PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public=key.public_key().as_ref().try_into().unwrap();
        let (client_key,pin)=blackchpok_ephemeral_identity();
        let (server_key,server_pin)=blackchpok_ephemeral_identity();
        let entries=[(peer,pin.clone())];
        let first=primary.0.join("blackchpok_pin_1.bin");
        let second=primary.0.join("blackchpok_pin_2.bin");
        let convert=|p:BlackChpokPinAnchor|BlackChpokRecoveryJournalHead{revision:p.revision,digest:p.digest};
        let restore=|p:BlackChpokRecoveryJournalHead|BlackChpokPinAnchor{revision:p.revision,digest:p.digest};
        assert!(BlackChpokTransportPinRetention::blackchpok_initialize(&retained.0,&primary.0,network,policy,&public,false).is_err());
        assert!(BlackChpokTransportPinRetention::blackchpok_initialize(&primary.0,&primary.0,network,policy,&public,true).is_err());
        let mut store=BlackChpokTransportPinRetention::blackchpok_initialize(&retained.0,&primary.0,network,policy,&public,true).unwrap();
        assert_eq!(store.blackchpok_head().unwrap(),None);
        let mut host=BlackChpokTestHost::blackchpok_new_anchored(5000,network,policy,public).unwrap();
        let signed=blackchpok_sign_pin_fixture(&key,policy,network,1,&entries);
        host.blackchpok_commit_signed_pins(&first,network,1,&entries,&signed,
            ||std::fs::File::open(&primary.0)?.sync_all(),
            |prior,next|store.blackchpok_compare_and_set(prior.map(convert),convert(next))
                .map_err(|_|BlackChpokPinPublishError::Uncertain)).unwrap();
        let old=store.blackchpok_head().unwrap().unwrap();
        assert_eq!(old,convert(blackchpok_pin_record_anchor(1,&std::fs::read(&first).unwrap())));
        assert_eq!(store.blackchpok_compare_and_set(None,old),Err(BlackChpokAnchorStoreError::FloorMismatch));
        assert_eq!(store.blackchpok_compare_and_set(Some(old),BlackChpokRecoveryJournalHead{revision:3,digest:[8;48]}),
            Err(BlackChpokAnchorStoreError::Transition));
        drop(store);
        let mut store=BlackChpokTransportPinRetention::blackchpok_claim(&retained.0,&primary.0,network,policy,&public,Some(old)).unwrap();
        // Existing real authenticated channel lifecycle, now backed by
        // persistent signed pin CAS rather than an in-memory callback.
        use std::time::{Duration,Instant};
        let actor=PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys=[PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review=blackchpok_test_review(&actor,&keys);
        let blocks=review.blackchpok_blocks();
        let mut inbox=BlackChpokPhaseInbox::blackchpok_new(blocks,0).unwrap();
        let context=BlackChpokPhaseContext::blackchpok_new(blocks,0,BlackChpokVotePhase::Prevote).unwrap();
        let value=BlackChpokPhaseValue::Nil;
        let vote=blackchpok_test_vote(&context,value,0,&keys[0]);
        let ticket=host.pins.as_ref().unwrap().blackchpok_lookup(network,peer).unwrap();
        let (client_io,server_io)=blackchpok_loopback_pair();
        let mut remote=BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key),server_pin.clone(),false)),
            client_io,server_pin).unwrap();
        let handle=host.blackchpok_admit_pinned_handshake(ticket.clone(),||BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key.clone(),pin.clone())),server_io,pin.clone())).unwrap();
        let guard=Instant::now()+Duration::from_secs(5);
        let mut session=None;
        while session.is_none()||!remote.ready{
            assert!(Instant::now()<guard);
            remote.blackchpok_step().unwrap();
            let turn=host.blackchpok_native_turn_full(&mut inbox,Instant::now()+Duration::from_millis(5),None).unwrap();
            for (observed,outcome) in turn.handshakes{
                assert_eq!(observed,handle);
                match outcome{
                    BlackChpokHandshakeOutcome::Authenticated(id)=>assert!(session.replace(id).is_none()),
                    other=>panic!("Unexpected handshake outcome: {other:?}"),
                }
            }
        }
        let session=session.unwrap();
        let wire=host.wires[&session].0.clone();
        let (_silent,pending_io)=blackchpok_loopback_pair();
        let pending=host.blackchpok_admit_pinned_handshake(ticket,||BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key,pin.clone())),pending_io,pin.clone())).unwrap();
        host.transport.blackchpok_queue_vote(session,&context,value,&vote).unwrap();
        let revoke=blackchpok_sign_pin_fixture(&key,policy,network,2,&[]);
        // Real persistent CAS succeeds; acknowledgement deliberately lost.
        let failure=host.blackchpok_commit_signed_pins(&second,network,2,&[],&revoke,
            ||std::fs::File::open(&primary.0)?.sync_all(),
            |prior,next|{
                store.blackchpok_compare_and_set(prior.map(convert),convert(next)).unwrap();
                Err(BlackChpokPinPublishError::Uncertain)
            }).unwrap_err();
        match failure{
            F::Unconfirmed{cause:BlackChpokPinPublishError::Uncertain,outcome}=>{
                assert!(outcome.stopped);
                assert_eq!(outcome.handshakes,vec![(pending,BlackChpokHandshakeOutcome::Stopped)]);
                assert_eq!(outcome.batch.events.len(),1);
                let event=&outcome.batch.events[0];
                assert_eq!(event.session,session);
                assert!(event.closed&&event.read.is_none()&&event.write.is_none());
            }
            other=>panic!("Unexpected durable revocation outcome: {other:?}"),
        }
        assert!(host.stopped&&wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(),0);
        assert_eq!(host.handshakes.blackchpok_count(),0);
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote,value),0);
        let next=store.blackchpok_head().unwrap().unwrap();
        assert_eq!(next,convert(blackchpok_pin_record_anchor(2,&std::fs::read(&second).unwrap())));
        drop(store);
        assert!(BlackChpokTransportPinRetention::blackchpok_claim(&retained.0,&primary.0,network,policy,&public,Some(old)).is_err());
        assert!(BlackChpokTransportPinRetention::blackchpok_claim(&retained.0,&primary.0,network,[9;32],&public,Some(next)).is_err());
        let store=BlackChpokTransportPinRetention::blackchpok_claim(&retained.0,&primary.0,network,policy,&public,Some(next)).unwrap();
        assert!(BlackChpokTestHost::blackchpok_restore_signed_pins(5000,network,policy,public,
            restore(next),std::fs::File::open(&first).unwrap()).is_err());
        let restored=BlackChpokTestHost::blackchpok_restore_signed_pins(5000,network,policy,public,
            restore(next),std::fs::File::open(&second).unwrap()).unwrap();
        assert!(restored.pins.as_ref().unwrap().blackchpok_lookup(network,peer).is_none());
        assert_eq!(store.blackchpok_head().unwrap(),Some(next));
    }

    #[test]
    fn blackchpok_tls_pin_commit_uncertain_publication_stops_owner_and_recovers_exact_record() {
        use aws_lc_rs::signature::KeyPair;
        use std::cell::Cell;
        use BlackChpokPinCommitFailure as F;
        use BlackChpokPinRecordError as E;
        for mode in 0..3 {
            let root = BlackChpokPinTestDir::blackchpok_new();
            let network = [1; 32];
            let policy = [2; 32];
            let peer = [3; 32];
            let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
            let public = key.public_key().as_ref().try_into().unwrap();
            let (_, pin) = blackchpok_ephemeral_identity();
            let (server_key, _) = blackchpok_ephemeral_identity();
            let entries = [(peer, pin.clone())];
            let signature = blackchpok_sign_pin_fixture(&key, policy, network, 1, &entries);
            let mut host = BlackChpokTestHost::blackchpok_new_anchored(5000, network, policy, public).unwrap();
            let old_path = root.0.join("blackchpok_old.bin");
            let next_path = root.0.join("blackchpok_next.bin");
            let anchor = Cell::new(None);
            let update = host.blackchpok_commit_signed_pins(&old_path, network, 1, &entries, &signature,
                || Ok(()), |old, next| { assert_eq!(old, anchor.get()); anchor.set(Some(next)); Ok(()) }).unwrap();
            assert!(update.handshakes.is_empty());
            let old_anchor = anchor.get().unwrap();
            let ticket = host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).unwrap();
            let (_silent, socket) = blackchpok_loopback_pair();
            let handle = host.blackchpok_admit_pinned_handshake(ticket, || BlackChpokHandshakeGate::blackchpok_new(
                rustls::Connection::Server(blackchpok_server(server_key, pin.clone())), socket, pin)).unwrap();
            let revoke = blackchpok_sign_pin_fixture(&key, policy, network, 2, &[]);
            let failure = host.blackchpok_commit_signed_pins(&next_path, network, 2, &[], &revoke,
                || Ok(()), |previous, next| {
                    assert_eq!(previous, Some(old_anchor));
                    if mode == 0 { return Err(BlackChpokPinPublishError::Conflict); }
                    // Simulate a durable publication with a lost response
                    // or a panicking adapter, not a physical power failure.
                    anchor.set(Some(next));
                    if mode == 2 { panic!("Synthetic lost acknowledgement"); }
                    Err(BlackChpokPinPublishError::Uncertain)
                }).unwrap_err();
            match failure {
                F::Unconfirmed { cause, outcome } => {
                    assert_eq!(cause, if mode == 0 { BlackChpokPinPublishError::Conflict }
                        else { BlackChpokPinPublishError::Uncertain });
                    assert!(outcome.stopped);
                    assert_eq!(outcome.handshakes, vec![(handle, BlackChpokHandshakeOutcome::Stopped)]);
                }
                other => panic!("Unexpected commit failure: {other:?}"),
            }
            assert!(host.stopped && host.handshakes.blackchpok_count() == 0);
            assert!(matches!(host.blackchpok_commit_signed_pins(&next_path, network, 2, &[], &revoke,
                || panic!("Stopped owner reached barrier"), |_, _| panic!("Stopped owner published")),
                Err(F::BeforeCommit(E::Policy(BlackChpokPinError::Unavailable)))));
            let accepted = anchor.get().unwrap();
            let (correct, wrong) = if mode == 0 { (&old_path, &next_path) } else { (&next_path, &old_path) };
            assert!(matches!(BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy, public,
                accepted, std::fs::File::open(wrong).unwrap()), Err(E::AnchorMismatch)));
            let restored = BlackChpokTestHost::blackchpok_restore_signed_pins(5000, network, policy, public,
                accepted, std::fs::File::open(correct).unwrap()).unwrap();
            assert_eq!(restored.pins.as_ref().unwrap().blackchpok_lookup(network, peer).is_some(), mode == 0);
            assert_eq!(restored.pin_commit_mode, BlackChpokPinCommitMode::Anchored(Some(accepted)));
        }
    }

    #[test]
    fn blackchpok_tls_signed_pins_restart_floor_requires_newer_snapshot() {
        use aws_lc_rs::signature::KeyPair;
        use BlackChpokPinError as E;
        let network = [1; 32];
        let policy = [2; 32];
        let peer = [3; 32];
        let authority = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let public = authority.public_key().as_ref().try_into().unwrap();
        let (_, pin) = blackchpok_ephemeral_identity();
        let entries = [(peer, pin)];
        let previous = blackchpok_sign_pin_fixture(&authority, policy, network, 7, &entries);
        let newer = blackchpok_sign_pin_fixture(&authority, policy, network, 8, &entries);
        assert!(matches!(BlackChpokTestHost::blackchpok_new_signed(5000, network, [0; 32], public, 7),
            Err(E::InvalidAuthority)));
        let mut host = BlackChpokTestHost::blackchpok_new_signed(5000, network, policy, public, 7).unwrap();
        assert!(host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).is_none());
        assert!(matches!(host.blackchpok_replace_signed_pins(network, 7, &entries, &previous),
            Err(E::StaleRevision)));
        let update = host.blackchpok_replace_signed_pins(network, 8, &entries, &newer).unwrap();
        assert!(update.handshakes.is_empty() && update.batch.events.is_empty());
        assert_eq!(host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).unwrap().revision, 8);
        let stopped = host.blackchpok_stop();
        assert!(stopped.stopped);
        assert!(matches!(host.blackchpok_replace_signed_pins(network, 9, &entries, &newer),
            Err(E::Unavailable)));
    }

    #[test]
    fn blackchpok_tls_scoped_owner_revokes_pending_and_established_before_dispatch() {
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let network = [1; 32];
        let peer = [2; 32];
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let (client_io, server_io) = blackchpok_loopback_pair();
        let mut host = BlackChpokTestHost::blackchpok_new_scoped(5000, network);
        let update = host.blackchpok_replace_pins(network, 1, &[(peer, client_pin.clone())]).unwrap();
        assert!(update.batch.events.is_empty() && update.handshakes.is_empty());
        let ticket = host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).unwrap();
        let mut remote = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key.clone()), server_pin.clone(), false)),
            client_io, server_pin.clone()).unwrap();
        let handle = host.blackchpok_admit_pinned_handshake(ticket.clone(), || BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key.clone(), client_pin.clone())),
            server_io, client_pin.clone())).unwrap();
        let guard = Instant::now() + Duration::from_secs(5);
        let mut session = None;
        while session.is_none() || !remote.ready {
            assert!(Instant::now() < guard);
            remote.blackchpok_step().unwrap();
            let turn = host.blackchpok_native_turn_full(&mut inbox,
                Instant::now() + Duration::from_millis(5), None).unwrap();
            for (observed, outcome) in turn.handshakes {
                assert_eq!(observed, handle);
                match outcome {
                    BlackChpokHandshakeOutcome::Authenticated(id) => assert!(session.replace(id).is_none()),
                    other => panic!("Unexpected handshake outcome: {other:?}"),
                }
            }
        }
        let session = session.unwrap();
        let wire = host.wires[&session].0.clone();
        let (_silent, pending_io) = blackchpok_loopback_pair();
        let pending = host.blackchpok_admit_pinned_handshake(ticket.clone(), || BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            pending_io, client_pin.clone())).unwrap();
        host.transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        let credits = host.handshakes.starts.len();
        assert!(matches!(host.blackchpok_replace_pins(network, 1, &[]), Err(BlackChpokPinError::StaleRevision)));
        assert_eq!(host.handshakes.blackchpok_count(), 1);
        assert!(!wire.borrow().blackchpok_is_closed());
        // Even an unchanged pin is fenced by a new full snapshot.
        let update = host.blackchpok_replace_pins(network, 2, &[(peer, client_pin.clone())]).unwrap();
        assert!(!update.stopped && !update.notified);
        assert_eq!(update.handshakes, vec![(pending, BlackChpokHandshakeOutcome::Revoked)]);
        assert_eq!(update.batch.events.len(), 1);
        let event = &update.batch.events[0];
        assert_eq!(event.session, session);
        assert!(event.closed && event.read.is_none() && event.write.is_none());
        assert!(update.batch.expired.is_empty());
        assert!(wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert_eq!(host.handshakes.starts.len(), credits);
        assert!(matches!(host.blackchpok_admit_pinned_handshake(ticket, || panic!("Stale factory executed")),
            Err(BlackChpokHandshakePoolError::Gate(BlackChpokHandshakeError::Policy))));
        let turn = host.blackchpok_native_turn_with_backend(&mut inbox, guard, None, |interests, deadline| {
            assert!(interests.is_empty() && deadline <= Instant::now());
            Ok(Vec::new())
        }).unwrap();
        assert!(!turn.stopped && turn.handshakes.is_empty() && turn.batch.events.is_empty());
        assert_eq!(inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 0);
        let update = host.blackchpok_replace_pins(network, 3, &[]).unwrap();
        assert!(update.handshakes.is_empty() && update.batch.events.is_empty());
        assert!(host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).is_none());
    }

    #[test]
    fn blackchpok_tls_scoped_owner_rejects_unscoped_and_mismatched_admission() {
        use BlackChpokHandshakePoolError as E;
        let network = [1; 32];
        let peer = [2; 32];
        let (_, pin) = blackchpok_ephemeral_identity();
        let (wrong_key, wrong_pin) = blackchpok_ephemeral_identity();
        let mut host = BlackChpokTestHost::blackchpok_new_scoped(5000, network);
        let update = host.blackchpok_replace_pins(network, 1, &[(peer, pin)]).unwrap();
        assert!(update.handshakes.is_empty());
        let ticket = host.pins.as_ref().unwrap().blackchpok_lookup(network, peer).unwrap();
        assert_eq!(host.blackchpok_admit_handshake(|| panic!("Unscoped factory executed")),
            Err(E::Gate(BlackChpokHandshakeError::Policy)));
        let (_peer, channel) = blackchpok_channel_pair();
        assert_eq!(host.blackchpok_attach(channel),
            Err(BlackChpokTransportError::Io(std::io::ErrorKind::PermissionDenied)));
        let (_silent, socket) = blackchpok_loopback_pair();
        assert_eq!(host.blackchpok_admit_pinned_handshake(ticket, || BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(wrong_key, wrong_pin.clone())),
            socket, wrong_pin)), Err(E::Gate(BlackChpokHandshakeError::Policy)));
        assert_eq!(host.handshakes.starts.len(), 1);
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert_eq!(host.transport.blackchpok_session_count(), 0);
    }

    #[test]
    fn blackchpok_tls_native_turn_promotes_only_authenticated_handshakes() {
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut a_inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let mut b_inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let context = BlackChpokPhaseContext::blackchpok_new(
            blocks, 0, BlackChpokVotePhase::Prevote).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let (client_io, server_io) = blackchpok_loopback_pair();
        let mut a = BlackChpokTestHost::blackchpok_new(5000);
        let mut b = BlackChpokTestHost::blackchpok_new(5000);
        let client = a.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key), server_pin.clone(), false)),
            client_io, server_pin)).unwrap();
        let server = b.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            server_io, client_pin)).unwrap();
        assert_eq!(a.transport.blackchpok_session_count(), 0);
        assert_eq!(b.transport.blackchpok_session_count(), 0);
        let guard = Instant::now() + Duration::from_secs(5);
        let (mut a_session, mut b_session) = (None, None);
        while a_session.is_none() || b_session.is_none() {
            assert!(Instant::now() < guard, "Native handshake deadline");
            for (host, inbox, handle, session) in [
                (&mut a, &mut a_inbox, client, &mut a_session),
                (&mut b, &mut b_inbox, server, &mut b_session),
            ] {
                let turn = host.blackchpok_native_turn_full(inbox,
                    Instant::now() + Duration::from_millis(5), None).unwrap();
                for (observed, outcome) in turn.handshakes {
                    assert_eq!(observed, handle);
                    match outcome {
                        BlackChpokHandshakeOutcome::Authenticated(id) => {
                            assert!(session.replace(id).is_none());
                        }
                        other => panic!("Unexpected handshake outcome: {other:?}"),
                    }
                }
            }
        }
        assert_eq!(a.handshakes.blackchpok_count(), 0);
        assert_eq!(b.handshakes.blackchpok_count(), 0);
        assert_eq!(a.transport.blackchpok_session_count(), 1);
        assert_eq!(b.transport.blackchpok_session_count(), 1);
        let session = a_session.unwrap();
        a.transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        let guard = Instant::now() + Duration::from_secs(5);
        while b_inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value) == 0
            || a.transport.blackchpok_wants_write(session) {
            assert!(Instant::now() < guard);
            let a_turn = a.blackchpok_native_turn_full(&mut a_inbox, Instant::now() + Duration::from_millis(5), None).unwrap();
            let b_turn = b.blackchpok_native_turn_full(&mut b_inbox, Instant::now() + Duration::from_millis(5), None).unwrap();
            for turn in [a_turn, b_turn] {
                assert!(!turn.stopped && !turn.notified && turn.handshakes.is_empty());
            }
        }
        assert_eq!(b_inbox.blackchpok_count(BlackChpokVotePhase::Prevote, value), 1);
    }

    #[test]
    fn blackchpok_tls_native_turn_expires_silent_handshake_and_preserves_capacity() {
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer, channel) = blackchpok_channel_pair();
        let live = host.blackchpok_attach(channel).unwrap();
        let (_, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, _) = blackchpok_ephemeral_identity();
        let (_silent, socket) = blackchpok_loopback_pair();
        let handle = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            socket, client_pin)).unwrap();
        // Test-only shortened deadline; the default gate lifetime is unchanged.
        host.handshakes.gates.get_mut(&handle).unwrap().deadline =
            Instant::now() + Duration::from_millis(100);
        let guard = Instant::now() + Duration::from_secs(3);
        loop {
            assert!(Instant::now() < guard, "Silent handshake did not expire");
            let turn = host.blackchpok_native_turn_full(&mut inbox, guard, None).unwrap();
            if !turn.handshakes.is_empty() {
                assert_eq!(turn.handshakes, vec![(handle, BlackChpokHandshakeOutcome::Expired)]);
                break;
            }
        }
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert_eq!(host.transport.blackchpok_session_count(), 1);
        assert!(host.wires.contains_key(&live));
        assert_eq!(host.handshakes.starts.len(), 1);
        let (_, pin) = blackchpok_ephemeral_identity();
        let (key, _) = blackchpok_ephemeral_identity();
        let (_replacement, socket) = blackchpok_loopback_pair();
        let next = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key, pin.clone())), socket, pin)).unwrap();
        assert_ne!(handle, next);
        assert_eq!(host.handshakes.blackchpok_count(), 1);
    }


    #[test]
    fn blackchpok_tls_native_turn_rejects_wrong_pin_without_disrupting_valid_votes() {
        use std::time::{Duration, Instant};
        use BlackChpokHandshakeError as H;
        use BlackChpokHandshakePoolError as P;
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let mut peer_inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let phase = BlackChpokVotePhase::Prevote;
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (peer, channel) = blackchpok_channel_pair();
        let live = host.blackchpok_attach(channel).unwrap();
        let mut sender = BlackChpokTestEndpoint::blackchpok_new(peer);
        sender.transport.blackchpok_queue_vote(sender.session, &context, value, &vote).unwrap();

        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, _) = blackchpok_ephemeral_identity();
        let (_, wrong_pin) = blackchpok_ephemeral_identity();
        let (client_io, server_io) = blackchpok_loopback_pair();
        let pending = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key), wrong_pin.clone(), false)),
            client_io, wrong_pin)).unwrap();
        let mut remote = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            server_io, client_pin).unwrap();

        let guard = Instant::now() + Duration::from_secs(5);
        let mut rejected = false;
        while !rejected || inbox.blackchpok_count(phase, value) == 0 {
            assert!(Instant::now() < guard);
            if !rejected { assert!(!remote.blackchpok_step().unwrap()); }
            sender.blackchpok_step(&mut peer_inbox);
            let turn = host.blackchpok_native_turn_full(&mut inbox,
                Instant::now() + Duration::from_millis(5), None).unwrap();
            for (handle, outcome) in turn.handshakes {
                assert!(!rejected);
                assert_eq!(handle, pending);
                assert_eq!(outcome, BlackChpokHandshakeOutcome::Rejected(P::Gate(H::Rejected)));
                rejected = true;
            }
            assert_eq!(host.transport.blackchpok_session_count(), 1);
            assert!(host.wires.contains_key(&live));
        }
        assert!(rejected);
        assert_eq!(inbox.blackchpok_count(phase, value), 1);
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert_eq!(host.handshakes.starts.len(), 1);
        assert!(matches!(host.handshakes.blackchpok_take_channel(pending), Err(P::Unknown)));
    }

    #[test]
    fn blackchpok_tls_native_turn_closes_authenticated_overflow_without_eviction() {
        use std::{io::ErrorKind as K, time::{Duration, Instant}};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_first_peer, first) = blackchpok_channel_pair();
        let (_second_peer, second) = blackchpok_channel_pair();
        let first = host.blackchpok_attach(first).unwrap();
        let second = host.blackchpok_attach(second).unwrap();
        let (client_key, client_pin) = blackchpok_ephemeral_identity();
        let (server_key, server_pin) = blackchpok_ephemeral_identity();
        let (client_io, server_io) = blackchpok_loopback_pair();
        let pending = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(server_key, client_pin.clone())),
            server_io, client_pin)).unwrap();
        let mut remote = BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Client(blackchpok_client(Some(client_key), server_pin.clone(), false)),
            client_io, server_pin).unwrap();

        let guard = Instant::now() + Duration::from_secs(5);
        let mut rejected = false;
        while !rejected {
            assert!(Instant::now() < guard);
            remote.blackchpok_step().unwrap();
            let turn = host.blackchpok_native_turn_full(&mut inbox,
                Instant::now() + Duration::from_millis(5), None).unwrap();
            for (handle, outcome) in turn.handshakes {
                assert!(!rejected);
                assert_eq!(handle, pending);
                assert_eq!(outcome, BlackChpokHandshakeOutcome::AttachFailed(
                    BlackChpokTransportError::Capacity));
                rejected = true;
            }
            assert_eq!(host.transport.blackchpok_session_count(), 2);
            assert!(host.wires.contains_key(&first) && host.wires.contains_key(&second));
        }
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert_eq!(host.handshakes.starts.len(), 1);
        assert!(matches!(host.handshakes.blackchpok_take_channel(pending),
            Err(BlackChpokHandshakePoolError::Unknown)));
        // The valid peer finished TLS, but its unadmitted TCP socket must
        // actually close. No application session was allocated or evicted.
        let (_, mut socket) = remote.blackchpok_take_authenticated().unwrap();
        let guard = Instant::now() + Duration::from_secs(3);
        loop {
            assert!(Instant::now() < guard, "Overflow peer socket stayed open");
            match socket.read(&mut [0u8; 1]) {
                Ok(0) => break,
                Err(error) if matches!(error.kind(), K::ConnectionReset | K::ConnectionAborted) => break,
                Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {
                    std::thread::yield_now();
                }
                other => panic!("Unexpected overflow socket read: {other:?}"),
            }
        }
    }

    #[test]
    fn blackchpok_tls_native_turn_reports_already_expired_gate_without_idle_wait() {
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer, channel) = blackchpok_channel_pair();
        let live = host.blackchpok_attach(channel).unwrap();
        let (_, pin) = blackchpok_ephemeral_identity();
        let (key, _) = blackchpok_ephemeral_identity();
        let (_silent, socket) = blackchpok_loopback_pair();
        let handle = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key, pin.clone())), socket, pin)).unwrap();
        let now = Instant::now();
        host.handshakes.gates.get_mut(&handle).unwrap().deadline = now;
        let turn = host.blackchpok_native_turn_full(&mut inbox,
            now + Duration::from_secs(5), None).unwrap();
        assert_eq!(turn.handshakes, vec![(handle, BlackChpokHandshakeOutcome::Expired)]);
        // A wide guard avoids asserting scheduler precision, while still
        // detecting the prior five-second idle wait after known expiry.
        assert!(now.elapsed() < Duration::from_secs(3));
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert_eq!(host.transport.blackchpok_session_count(), 1);
        assert!(host.wires.contains_key(&live));
    }


    #[test]
    fn blackchpok_tls_native_stop_preserves_expired_and_live_lifecycle_outcomes() {
        use super::blackchpok_native_readiness::blackchpok_wake_pair;
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer_a, channel_a) = blackchpok_channel_pair();
        let (_peer_b, channel_b) = blackchpok_channel_pair();
        let expired_session = host.blackchpok_attach(channel_a).unwrap();
        let live_session = host.blackchpok_attach(channel_b).unwrap();
        let expired_wire = host.wires[&expired_session].0.clone();
        let live_wire = host.wires[&live_session].0.clone();
        let (_, pin) = blackchpok_ephemeral_identity();
        let (key_a, _) = blackchpok_ephemeral_identity();
        let (key_b, _) = blackchpok_ephemeral_identity();
        let (_silent_a, socket_a) = blackchpok_loopback_pair();
        let (_silent_b, socket_b) = blackchpok_loopback_pair();
        let expired_gate = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key_a, pin.clone())), socket_a, pin.clone())).unwrap();
        let live_gate = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key_b, pin.clone())), socket_b, pin.clone())).unwrap();
        let now = Instant::now();
        host.wires.get_mut(&expired_session).unwrap().1 = now;
        host.handshakes.gates.get_mut(&expired_gate).unwrap().deadline = now;
        let (sender, mut receiver) = blackchpok_wake_pair().unwrap();
        let turn = host.blackchpok_native_turn_with_backend(&mut inbox,
            now + Duration::from_secs(3), Some(&mut receiver), |interests, deadline| {
                // Expiration was collected before waiting. Only the live
                // session, live handshake and wake channel remain.
                assert_eq!(interests.len(), 3);
                assert!(deadline <= Instant::now());
                assert!(sender.blackchpok_request_stop().unwrap());
                Ok(Vec::new())
            }).unwrap();
        assert!(turn.stopped && !turn.notified);
        assert_eq!(turn.batch.expired, vec![expired_session]);
        assert_eq!(turn.batch.events.len(), 1);
        assert_eq!(turn.batch.events[0].session, live_session);
        assert!(turn.batch.events[0].closed);
        assert!(turn.batch.events[0].read.is_none() && turn.batch.events[0].write.is_none());
        assert_eq!(turn.handshakes.len(), 2);
        assert!(turn.handshakes.contains(&(expired_gate, BlackChpokHandshakeOutcome::Expired)));
        assert!(turn.handshakes.contains(&(live_gate, BlackChpokHandshakeOutcome::Stopped)));
        assert!(expired_wire.borrow().blackchpok_is_closed());
        assert!(live_wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        let again = host.blackchpok_native_turn_full(&mut inbox, Instant::now(), Some(&mut receiver)).unwrap();
        assert!(again.stopped && !again.notified && again.handshakes.is_empty());
        assert!(again.batch.events.is_empty() && again.batch.expired.is_empty());
    }

    #[test]
    fn blackchpok_tls_native_reports_preclosed_channel_without_idle_wait() {
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer_a, channel_a) = blackchpok_channel_pair();
        let (_peer_b, channel_b) = blackchpok_channel_pair();
        let lost = host.blackchpok_attach(channel_a).unwrap();
        let live = host.blackchpok_attach(channel_b).unwrap();
        let retained = host.wires[&lost].0.clone();
        assert!(host.transport.blackchpok_close(lost));
        assert!(retained.borrow().blackchpok_is_closed());
        let turn = host.blackchpok_native_turn_with_backend(&mut inbox,
            Instant::now() + Duration::from_secs(5), None, |interests, deadline| {
                assert_eq!(interests.len(), 1);
                assert!(deadline <= Instant::now(), "Known closure must not wait");
                Ok(Vec::new())
            }).unwrap();
        assert!(!turn.stopped && !turn.notified && turn.handshakes.is_empty());
        assert!(turn.batch.expired.is_empty());
        assert_eq!(turn.batch.events.len(), 1);
        let event = &turn.batch.events[0];
        assert_eq!(event.session, lost);
        assert!(event.closed && event.read.is_none() && event.write.is_none());
        assert_eq!(host.transport.blackchpok_session_count(), 1);
        assert!(host.wires.contains_key(&live) && !host.wires.contains_key(&lost));
        let again = host.blackchpok_native_turn_with_backend(&mut inbox,
            Instant::now(), None, |interests, _| {
                assert_eq!(interests.len(), 1);
                Ok(Vec::new())
            }).unwrap();
        assert!(!again.stopped && again.batch.events.is_empty() && again.batch.expired.is_empty());
    }

    #[test]
    fn blackchpok_tls_native_fatal_wait_preserves_expired_and_closed_outcomes() {
        use std::{io::ErrorKind as K, time::{Duration, Instant}};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer_a, channel_a) = blackchpok_channel_pair();
        let (_peer_b, channel_b) = blackchpok_channel_pair();
        let expired_session = host.blackchpok_attach(channel_a).unwrap();
        let live_session = host.blackchpok_attach(channel_b).unwrap();
        let expired_wire = host.wires[&expired_session].0.clone();
        let live_wire = host.wires[&live_session].0.clone();
        let (_, pin) = blackchpok_ephemeral_identity();
        let (key_a, _) = blackchpok_ephemeral_identity();
        let (key_b, _) = blackchpok_ephemeral_identity();
        let (_silent_a, socket_a) = blackchpok_loopback_pair();
        let (_silent_b, socket_b) = blackchpok_loopback_pair();
        let expired_gate = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key_a, pin.clone())), socket_a, pin.clone())).unwrap();
        let live_gate = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key_b, pin.clone())), socket_b, pin.clone())).unwrap();
        let now = Instant::now();
        host.wires.get_mut(&expired_session).unwrap().1 = now;
        host.handshakes.gates.get_mut(&expired_gate).unwrap().deadline = now;
        let failure = host.blackchpok_native_turn_with_backend(&mut inbox,
            now + Duration::from_secs(3), None, |interests, deadline| {
                assert_eq!(interests.len(), 2);
                assert!(deadline <= Instant::now());
                Err(K::Other.into())
            }).unwrap_err();
        assert_eq!(failure.cause, BlackChpokTransportError::Io(K::Other));
        let turn = failure.outcome;
        assert!(turn.stopped && !turn.notified);
        assert_eq!(turn.batch.expired, vec![expired_session]);
        assert_eq!(turn.batch.events.len(), 1);
        assert_eq!(turn.batch.events[0].session, live_session);
        assert!(turn.batch.events[0].closed);
        assert!(turn.batch.events[0].read.is_none() && turn.batch.events[0].write.is_none());
        assert_eq!(turn.handshakes.len(), 2);
        assert!(turn.handshakes.contains(&(expired_gate, BlackChpokHandshakeOutcome::Expired)));
        assert!(turn.handshakes.contains(&(live_gate, BlackChpokHandshakeOutcome::Stopped)));
        assert!(expired_wire.borrow().blackchpok_is_closed() && live_wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        let again = host.blackchpok_native_turn_full(&mut inbox, Instant::now(), None).unwrap();
        assert!(again.stopped && !again.notified && again.handshakes.is_empty());
        assert!(again.batch.events.is_empty() && again.batch.expired.is_empty());
    }

    #[test]
    fn blackchpok_tls_native_stop_wakes_and_closes_pending_and_established_sessions() {
        use super::blackchpok_native_readiness::blackchpok_wake_pair;
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer, channel) = blackchpok_channel_pair();
        let session = host.blackchpok_attach(channel).unwrap();
        let wire = host.wires[&session].0.clone();
        let (_, pin) = blackchpok_ephemeral_identity();
        let (key, _) = blackchpok_ephemeral_identity();
        let (_silent, socket) = blackchpok_loopback_pair();
        let pending = host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key, pin.clone())), socket, pin)).unwrap();
        let (sender, mut receiver) = blackchpok_wake_pair().unwrap();
        let producer = sender.clone();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            producer.blackchpok_request_stop().unwrap()
        });
        let guard = Instant::now() + Duration::from_secs(3);
        loop {
            assert!(Instant::now() < guard);
            let turn = host.blackchpok_native_turn_full(&mut inbox, guard, Some(&mut receiver)).unwrap();
            if turn.stopped {
                assert_eq!(turn.handshakes, vec![(pending, BlackChpokHandshakeOutcome::Stopped)]);
                assert_eq!(turn.batch.events.len(), 1);
                assert_eq!(turn.batch.events[0].session, session);
                assert!(turn.batch.events[0].closed);
                break;
            }
        }
        assert!(worker.join().unwrap());
        assert!(host.stopped);
        assert!(wire.borrow().blackchpok_is_closed());
        assert!(host.wires.is_empty());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        assert_eq!(host.handshakes.starts.len(), 1);
        let again = host.blackchpok_native_turn_full(&mut inbox, guard, Some(&mut receiver)).unwrap();
        assert!(again.stopped && again.batch.events.is_empty() && again.handshakes.is_empty());
        assert!(matches!(host.blackchpok_admit_handshake(|| panic!("Stopped owner ran factory")),
            Err(BlackChpokHandshakePoolError::Gate(BlackChpokHandshakeError::Closed))));
        let (_peer, channel) = blackchpok_channel_pair();
        assert_eq!(host.blackchpok_attach(channel),
            Err(BlackChpokTransportError::Io(std::io::ErrorKind::BrokenPipe)));
    }

    #[test]
    fn blackchpok_tls_native_stop_precedes_simultaneous_socket_readiness() {
        use super::blackchpok_native_readiness::{blackchpok_wake_pair, BlackChpokSocketReady};
        use std::time::{Duration, Instant};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
        let phase = BlackChpokVotePhase::Prevote;
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer, channel) = blackchpok_channel_pair();
        let session = host.blackchpok_attach(channel).unwrap();
        host.transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
        let wire = host.wires[&session].0.clone();
        let (sender, mut receiver) = blackchpok_wake_pair().unwrap();
        // Deterministic stop at the native wait boundary, with a simultaneous
        // readiness event. Neither the socket nor queued local write runs.
        let turn = host.blackchpok_native_turn_with_backend(&mut inbox,
            Instant::now() + Duration::from_secs(3), Some(&mut receiver),
            |interests, _| {
                assert_eq!(interests.len(), 2);
                assert!(sender.blackchpok_request_stop().unwrap());
                Ok(vec![BlackChpokSocketReady {
                    index: 0, readable: true, writable: false, terminal: false,
                }])
            }).unwrap();
        assert!(turn.stopped);
        assert_eq!(turn.batch.events.len(), 1);
        assert!(turn.batch.events[0].read.is_none() && turn.batch.events[0].write.is_none());
        assert!(wire.borrow().blackchpok_is_closed());
        assert_eq!(inbox.blackchpok_count(phase, value), 0);
        assert_eq!(host.transport.blackchpok_session_count(), 0);
    }

    #[test]
    fn blackchpok_tls_native_rejects_invalid_snapshots_before_dispatch() {
        use super::blackchpok_native_readiness::{blackchpok_wake_pair, BlackChpokSocketReady};
        use std::{io::ErrorKind as K, time::{Duration, Instant}};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let blocks = review.blackchpok_blocks();
        let phase = BlackChpokVotePhase::Prevote;
        let context = BlackChpokPhaseContext::blackchpok_new(blocks, 0, phase).unwrap();
        let value = BlackChpokPhaseValue::Nil;
        let vote = blackchpok_test_vote(&context, value, 0, &keys[0]);
        // Out of range, duplicate, empty, unrequested wake write and
        // oversized batch. Each malformed snapshot is a fatal backend error.
        for case in 0..5 {
            let mut inbox = BlackChpokPhaseInbox::blackchpok_new(blocks, 0).unwrap();
            let mut host = BlackChpokTestHost::blackchpok_new(5000);
            let (_peer, channel) = blackchpok_channel_pair();
            let session = host.blackchpok_attach(channel).unwrap();
            host.transport.blackchpok_queue_vote(session, &context, value, &vote).unwrap();
            let wire = host.wires[&session].0.clone();
            let (_, pin) = blackchpok_ephemeral_identity();
            let (key, _) = blackchpok_ephemeral_identity();
            let (_silent, socket) = blackchpok_loopback_pair();
            host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
                rustls::Connection::Server(blackchpok_server(key, pin.clone())), socket, pin)).unwrap();
            let (_sender, mut receiver) = blackchpok_wake_pair().unwrap();
            let result = host.blackchpok_native_turn_with_backend(&mut inbox,
                Instant::now() + Duration::from_secs(3), Some(&mut receiver),
                |interests, _| {
                    assert_eq!(interests.len(), 3);
                    let valid = BlackChpokSocketReady { index: 0,
                        readable: interests[0].readable, writable: interests[0].writable,
                        terminal: false };
                    let wake = BlackChpokSocketReady { index: interests.len() - 1,
                        readable: true, writable: false, terminal: false };
                    Ok(match case {
                        0 => vec![valid, BlackChpokSocketReady { index: interests.len(), ..wake }],
                        1 => vec![valid, valid],
                        2 => vec![valid, BlackChpokSocketReady { readable: false, ..wake }],
                        3 => vec![valid, BlackChpokSocketReady { writable: true, ..wake }],
                        _ => vec![valid; interests.len() + 1],
                    })
                });
            let failure = result.unwrap_err();
            assert_eq!(failure.cause, BlackChpokTransportError::Io(K::InvalidData));
            assert!(failure.outcome.stopped && !failure.outcome.notified);
            assert_eq!(failure.outcome.batch.events.len(), 1);
            assert_eq!(failure.outcome.batch.events[0].session, session);
            assert!(failure.outcome.batch.events[0].closed);
            assert!(failure.outcome.batch.events[0].read.is_none() && failure.outcome.batch.events[0].write.is_none());
            assert_eq!(failure.outcome.handshakes.len(), 1);
            assert_eq!(failure.outcome.handshakes[0].1, BlackChpokHandshakeOutcome::Stopped);
            assert!(host.stopped && host.wires.is_empty());
            assert!(wire.borrow().blackchpok_is_closed());
            assert_eq!(host.transport.blackchpok_session_count(), 0);
            assert_eq!(host.handshakes.blackchpok_count(), 0);
            assert_eq!(inbox.blackchpok_count(phase, value), 0);
            let stopped = host.blackchpok_native_turn_with_backend(&mut inbox,
                Instant::now(), None, |_, _| panic!("Stopped owner called backend")).unwrap();
            assert!(stopped.stopped && stopped.batch.events.is_empty());
        }
    }

    #[test]
    fn blackchpok_tls_native_backend_failure_terminates_owner_but_interrupt_does_not() {
        use std::{io::ErrorKind as K, time::{Duration, Instant}};
        let actor = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let keys = [PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()];
        let review = blackchpok_test_review(&actor, &keys);
        let mut inbox = BlackChpokPhaseInbox::blackchpok_new(review.blackchpok_blocks(), 0).unwrap();
        let mut host = BlackChpokTestHost::blackchpok_new(5000);
        let (_peer, channel) = blackchpok_channel_pair();
        let session = host.blackchpok_attach(channel).unwrap();
        let wire = host.wires[&session].0.clone();
        let (_, pin) = blackchpok_ephemeral_identity();
        let (key, _) = blackchpok_ephemeral_identity();
        let (_silent, socket) = blackchpok_loopback_pair();
        host.blackchpok_admit_handshake(|| BlackChpokHandshakeGate::blackchpok_new(
            rustls::Connection::Server(blackchpok_server(key, pin.clone())), socket, pin)).unwrap();
        let guard = Instant::now() + Duration::from_secs(3);
        let turn = host.blackchpok_native_turn_with_backend(&mut inbox, guard, None,
            |_, _| Err(K::Interrupted.into())).unwrap();
        assert!(!turn.stopped);
        assert_eq!(host.transport.blackchpok_session_count(), 1);
        assert_eq!(host.handshakes.blackchpok_count(), 1);
        let failure = host.blackchpok_native_turn_with_backend(&mut inbox, guard, None,
            |_, _| Err(K::Other.into())).unwrap_err();
        assert_eq!(failure.cause, BlackChpokTransportError::Io(K::Other));
        assert!(failure.outcome.stopped && !failure.outcome.notified);
        assert_eq!(failure.outcome.batch.events.len(), 1);
        assert_eq!(failure.outcome.batch.events[0].session, session);
        assert!(failure.outcome.batch.events[0].closed);
        assert_eq!(failure.outcome.handshakes.len(), 1);
        assert_eq!(failure.outcome.handshakes[0].1, BlackChpokHandshakeOutcome::Stopped);
        assert!(host.stopped && host.wires.is_empty());
        assert!(wire.borrow().blackchpok_is_closed());
        assert_eq!(host.transport.blackchpok_session_count(), 0);
        assert_eq!(host.handshakes.blackchpok_count(), 0);
        let turn = host.blackchpok_native_turn_with_backend(&mut inbox, guard, None,
            |_, _| panic!("Stopped owner called backend")).unwrap();
        assert!(turn.stopped);
    }

}

#[cfg(all(test,windows))]
mod blackchpok_product_vault_tls_tests{
    use blackchpok_crypto::{
        blackchpok_storage_lease::blackchpok_device_key_vault::blackchpok_create_device_key,
        blackchpok_tls_channel::{blackchpok_client,blackchpok_server,BlackChpokHandshakeGate,BlackChpokPinnedPeer},
        blackchpok_tls_identity::BlackChpokTlsIdentity,
    };
    use rustls::{Connection,pki_types::CertificateDer,ProtocolVersion};
    use std::{path::PathBuf,net::{Ipv4Addr,TcpListener,TcpStream},time::{Duration,Instant}};

    struct BlackChpokVaultTempRoot(PathBuf);
    impl Drop for BlackChpokVaultTempRoot{
        fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}
    }
    fn blackchpok_vault_root(label:&str)->BlackChpokVaultTempRoot{
        let path=std::env::temp_dir().join(format!("blackchpok_product_vault_{}_{}_{}",
            std::process::id(),label,
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&path).unwrap();
        BlackChpokVaultTempRoot(path)
    }

    #[test]
    fn blackchpok_product_dpapi_vault_mldsa65_mutual_tls(){
        let a=blackchpok_vault_root("client");let b=blackchpok_vault_root("server");
        let denied_provision=blackchpok_create_device_key(&a.0,false).err()
            .expect("device-key provisioning must require explicit consent");
        assert_eq!(denied_provision.kind(),std::io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_dir(&a.0).unwrap().count(),0,
            "denied provisioning must leave the vault untouched");
        blackchpok_create_device_key(&a.0,true).unwrap();
        blackchpok_create_device_key(&b.0,true).unwrap();
        let denied_open=BlackChpokTlsIdentity::blackchpok_open(&a.0,false).err()
            .expect("opening a TLS identity must require explicit host consent");
        assert_eq!(denied_open.kind(),std::io::ErrorKind::PermissionDenied);
        let client=BlackChpokTlsIdentity::blackchpok_open(&a.0,true).unwrap();
        let server=BlackChpokTlsIdentity::blackchpok_open(&b.0,true).unwrap();
        assert_ne!(client.blackchpok_pin(),server.blackchpok_pin());
        let mut wrong_spki=server.blackchpok_spki().to_vec();
        wrong_spki[0]^=1;
        let wrong_pin=BlackChpokPinnedPeer::blackchpok_new(wrong_spki);
        let actual_certificate=CertificateDer::from(server.blackchpok_spki().to_vec());
        assert!(wrong_pin.blackchpok_pin(&actual_certificate,&[]).is_err(),
            "a non-exact peer SPKI must be rejected");
        let listener=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();
        let client_io=TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server_io,_)=listener.accept().unwrap();
        client_io.set_nonblocking(true).unwrap();
        server_io.set_nonblocking(true).unwrap();
        let mut client_gate=BlackChpokHandshakeGate::blackchpok_new(
            Connection::Client(blackchpok_client(Some(client.blackchpok_certified_key()),
                server.blackchpok_spki().to_vec(),false)),
            client_io,server.blackchpok_spki().to_vec()).unwrap();
        let mut server_gate=BlackChpokHandshakeGate::blackchpok_new(
            Connection::Server(blackchpok_server(server.blackchpok_certified_key(),
                client.blackchpok_spki().to_vec())),
            server_io,client.blackchpok_spki().to_vec()).unwrap();
        let deadline=Instant::now()+Duration::from_secs(10);
        loop{
            let client_ready=client_gate.blackchpok_step_ready(true,true).unwrap();
            let server_ready=server_gate.blackchpok_step_ready(true,true).unwrap();
            if client_ready&&server_ready{break;}
            assert!(Instant::now()<deadline,"DPAPI-backed ML-DSA TLS handshake timeout");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (client_conn,_)=client_gate.blackchpok_take_authenticated().unwrap();
        let (server_conn,_)=server_gate.blackchpok_take_authenticated().unwrap();
        assert_eq!(client_conn.protocol_version(),Some(ProtocolVersion::TLSv1_3));
        assert_eq!(server_conn.protocol_version(),Some(ProtocolVersion::TLSv1_3));
        assert_eq!(client_conn.peer_certificates().unwrap()[0].as_ref(),server.blackchpok_spki());
        assert_eq!(server_conn.peer_certificates().unwrap()[0].as_ref(),client.blackchpok_spki());
    }
}


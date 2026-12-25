//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-TLS-PROBE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: isolated Rustls dependency and post-quantum mutual TLS evaluation.
//! INVARIANT: only TLS 1.3, X25519MLKEM768, AES-256-GCM and pinned ML-DSA-65
//! transport identities in the positive test; no session resumption or early data.
//! BOUNDARY: test-only ephemeral keys and in-memory ciphertext, no live endpoint,
//! production trust provisioning, wallet/validator keys or transport attachment.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

#[cfg(test)]
mod blackchpok_tests {
    use std::{io::{Cursor, Read, Write}, sync::Arc};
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

    const BLACKCHPOK_ALPN: &[u8] = b"blackchpok-phase-review/1";
    const BLACKCHPOK_WIRE_MAX: usize = 65_536;

    // No caller-controlled defaults, process-global provider installation,
    // algorithm implementation or fallback. The classical-only variant
    // exists solely to exercise a negative handshake.
    fn blackchpok_provider(classical_only: bool) -> Arc<CryptoProvider> {
        let mut selected = provider::default_provider();
        selected.kx_groups = if classical_only { vec![provider::kx_group::X25519] }
            else { vec![provider::kx_group::X25519MLKEM768] };
        selected.cipher_suites = vec![provider::cipher_suite::TLS13_AES_256_GCM_SHA384];
        Arc::new(selected)
    }

    fn blackchpok_ephemeral_identity() -> (Arc<CertifiedKey>, Vec<u8>) {
        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let der = key.to_pkcs8v1().unwrap();
        let key = blackchpok_provider(false).key_provider.load_private_key(
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der.as_ref().to_vec()))).unwrap();
        let public = key.public_key().unwrap().to_vec();
        assert!(key.choose_scheme(&[SignatureScheme::ML_DSA_65]).is_some());
        (Arc::new(CertifiedKey::new(vec![CertificateDer::from(public.clone())], key)), public)
    }

    // Pins are supplied independently by the fixture, never learned from
    // the connection. The certificate verifier only recognizes exact SPKI;
    // proof of possession still requires Rustls' real TLS transcript check.
    // No private data in Debug. Adapt the public RFC 7250 API pattern from
    // upstream openssl-tests/src/raw_key_openssl_interop.rs.
    struct BlackChpokPinnedPeer {
        spki: Vec<u8>,
        algorithms: WebPkiSupportedAlgorithms,
    }

    impl std::fmt::Debug for BlackChpokPinnedPeer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("BlackChpokPinnedPeer").finish_non_exhaustive()
        }
    }

    impl BlackChpokPinnedPeer {
        fn blackchpok_new(spki: Vec<u8>) -> Self {
            Self { spki, algorithms: provider::default_provider().signature_verification_algorithms }
        }
        fn blackchpok_pin(&self, cert: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>])
            -> Result<(), Error> {
            if !intermediates.is_empty() || cert.as_ref() != self.spki.as_slice() {
                return Err(Error::InvalidCertificate(CertificateError::UnknownIssuer));
            }
            Ok(())
        }
        fn blackchpok_signature(&self, message: &[u8], cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
            self.blackchpok_pin(cert, &[])?;
            if dss.scheme != SignatureScheme::ML_DSA_65 {
                return Err(Error::General("BlackChpok requires ML-DSA-65".into()));
            }
            crypto::verify_tls13_signature_with_raw_key(message,
                &SubjectPublicKeyInfoDer::from(cert.as_ref()), dss, &self.algorithms)
        }
    }

    impl ServerCertVerifier for BlackChpokPinnedPeer {
        fn verify_server_cert(&self, cert: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>],
            _: &ServerName<'_>, ocsp: &[u8], _: UnixTime) -> Result<ServerCertVerified, Error> {
            if !ocsp.is_empty() { return Err(Error::General("Unexpected OCSP for raw key".into())); }
            self.blackchpok_pin(cert, intermediates)?;
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct)
            -> Result<HandshakeSignatureValid, Error> {
            Err(Error::General("TLS 1.2 forbidden".into()))
        }
        fn verify_tls13_signature(&self, msg: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct)
            -> Result<HandshakeSignatureValid, Error> { self.blackchpok_signature(msg, cert, dss) }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { vec![SignatureScheme::ML_DSA_65] }
        fn requires_raw_public_keys(&self) -> bool { true }
    }

    impl ClientCertVerifier for BlackChpokPinnedPeer {
        fn root_hint_subjects(&self) -> &[DistinguishedName] { &[] }
        fn offer_client_auth(&self) -> bool { true }
        fn client_auth_mandatory(&self) -> bool { true }
        fn verify_client_cert(&self, cert: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>],
            _: UnixTime) -> Result<ClientCertVerified, Error> {
            self.blackchpok_pin(cert, intermediates)?;
            Ok(ClientCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct)
            -> Result<HandshakeSignatureValid, Error> {
            Err(Error::General("TLS 1.2 forbidden".into()))
        }
        fn verify_tls13_signature(&self, msg: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct)
            -> Result<HandshakeSignatureValid, Error> { self.blackchpok_signature(msg, cert, dss) }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { vec![SignatureScheme::ML_DSA_65] }
        fn requires_raw_public_keys(&self) -> bool { true }
    }

    fn blackchpok_client(key: Option<Arc<CertifiedKey>>, peer: Vec<u8>, classical: bool) -> ClientConnection {
        let builder = ClientConfig::builder_with_provider(blackchpok_provider(classical))
            .with_protocol_versions(&[&rustls::version::TLS13]).unwrap()
            .dangerous().with_custom_certificate_verifier(Arc::new(BlackChpokPinnedPeer::blackchpok_new(peer)));
        let mut config = match key {
            Some(key) => builder.with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(key))),
            None => builder.with_no_client_auth(),
        };
        config.resumption = Resumption::disabled();
        config.enable_early_data = false;
        config.enable_secret_extraction = false;
        config.alpn_protocols = vec![BLACKCHPOK_ALPN.to_vec()];
        ClientConnection::new(Arc::new(config), ServerName::try_from("blackchpok.invalid").unwrap()).unwrap()
    }

    fn blackchpok_server(key: Arc<CertifiedKey>, peer: Vec<u8>) -> ServerConnection {
        let mut config = ServerConfig::builder_with_provider(blackchpok_provider(false))
            .with_protocol_versions(&[&rustls::version::TLS13]).unwrap()
            .with_client_cert_verifier(Arc::new(BlackChpokPinnedPeer::blackchpok_new(peer)))
            .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(key)));
        config.session_storage = Arc::new(NoServerSessionStorage {});
        config.send_tls13_tickets = 0;
        config.max_early_data_size = 0;
        config.enable_secret_extraction = false;
        config.alpn_protocols = vec![BLACKCHPOK_ALPN.to_vec()];
        ServerConnection::new(Arc::new(config)).unwrap()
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

    // BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-HANDSHAKE-GATE; STATE=IMPLEMENTED_UNVERIFIED
    // Isolated prototype: only the strict private fixture factories above
    // may construct the connections. No production attachment or public listener.
    const BLACKCHPOK_HANDSHAKE_STEP_BYTES: usize = 1024;
    const BLACKCHPOK_HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
    const BLACKCHPOK_HANDSHAKE_PIN_MAX: usize = 4096;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum BlackChpokHandshakeError {
        Closed,
        Timeout,
        Capacity,
        Io(std::io::ErrorKind),
        Rejected,
        Policy,
    }

    struct BlackChpokHandshakeWriter<'a, W> {
        writer: &'a mut W,
        limit: usize,
    }

    impl<W: Write> Write for BlackChpokHandshakeWriter<'_, W> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let limit = self.limit.min(bytes.len());
            let count = self.writer.write(&bytes[..limit])?;
            if count > limit { return Err(std::io::ErrorKind::InvalidData.into()); }
            self.limit -= count;
            Ok(count)
        }
        fn flush(&mut self) -> std::io::Result<()> { self.writer.flush() }
    }

    // Own the candidate TLS state and underlying nonblocking I/O until
    // the complete handshake and policy gate succeed. Errors drop both,
    // including partial handshake state. No app plaintext interface here.
    struct BlackChpokHandshakeGate<R> {
        channel: Option<(rustls::Connection, R)>,
        peer: Vec<u8>,
        deadline: std::time::Instant,
        received: usize,
        sent: usize,
        wire_limit: usize,
        ready: bool,
    }

    impl<R: Read + Write> BlackChpokHandshakeGate<R> {
        fn blackchpok_new(mut conn: rustls::Connection, io: R, peer: Vec<u8>)
            -> Result<Self, BlackChpokHandshakeError> {
            use BlackChpokHandshakeError as E;
            if peer.is_empty() || peer.len() > BLACKCHPOK_HANDSHAKE_PIN_MAX || !conn.is_handshaking() {
                return Err(E::Policy);
            }
            let deadline = std::time::Instant::now().checked_add(BLACKCHPOK_HANDSHAKE_TIMEOUT)
                .ok_or(E::Timeout)?;
            // Rustls' limit controls queued plaintext/outbound TLS data,
            // not all handshake allocations. The wire counters below are
            // additional bounds, not a guarantee of total memory usage.
            conn.set_buffer_limit(Some(BLACKCHPOK_WIRE_MAX));
            Ok(Self { channel: Some((conn, io)), peer, deadline, received: 0,
                sent: 0, wire_limit: BLACKCHPOK_WIRE_MAX, ready: false })
        }

        fn blackchpok_check_deadline(&self) -> Result<(), BlackChpokHandshakeError> {
            if std::time::Instant::now() >= self.deadline { Err(BlackChpokHandshakeError::Timeout) }
            else { Ok(()) }
        }

        fn blackchpok_policy(&self, conn: &rustls::Connection) -> Result<(), BlackChpokHandshakeError> {
            use BlackChpokHandshakeError as E;
            let pins = conn.peer_certificates().ok_or(E::Policy)?;
            if conn.is_handshaking() || conn.wants_write()
                || conn.protocol_version() != Some(ProtocolVersion::TLSv1_3)
                || conn.negotiated_key_exchange_group().map(|group| group.name()) != Some(NamedGroup::X25519MLKEM768)
                || conn.negotiated_cipher_suite().map(|suite| suite.suite()) != Some(CipherSuite::TLS13_AES_256_GCM_SHA384)
                || conn.alpn_protocol() != Some(BLACKCHPOK_ALPN)
                || pins.len() != 1 || pins[0].as_ref() != self.peer.as_slice() {
                return Err(E::Policy);
            }
            Ok(())
        }

        // A single event-loop step permits at most one bounded TLS write
        // and one bounded read. The owner must schedule expiry even when
        // the socket is idle and cap the number of simultaneous handshakes.
        fn blackchpok_step(&mut self) -> Result<bool, BlackChpokHandshakeError> {
            use BlackChpokHandshakeError as E;
            let (mut conn, mut io) = self.channel.take().ok_or(E::Closed)?;
            self.blackchpok_check_deadline()?;
            if !self.ready {
                if conn.wants_write() {
                    let limit = self.wire_limit.saturating_sub(self.sent).min(BLACKCHPOK_HANDSHAKE_STEP_BYTES);
                    if limit == 0 { return Err(E::Capacity); }
                    let mut writer = BlackChpokHandshakeWriter { writer: &mut io, limit };
                    match conn.write_tls(&mut writer) {
                        Ok(0) => return Err(E::Io(std::io::ErrorKind::WriteZero)),
                        Ok(n) if n <= limit => self.sent += n,
                        Ok(_) => return Err(E::Capacity),
                        Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                        Err(error) => return Err(E::Io(error.kind())),
                    }
                    self.blackchpok_check_deadline()?;
                }
                if conn.is_handshaking() && conn.wants_read() {
                    let limit = self.wire_limit.saturating_sub(self.received).min(BLACKCHPOK_HANDSHAKE_STEP_BYTES);
                    if limit == 0 { return Err(E::Capacity); }
                    let mut reader = (&mut io).take(limit as u64);
                    match conn.read_tls(&mut reader) {
                        Ok(0) => return Err(E::Io(std::io::ErrorKind::UnexpectedEof)),
                        Ok(n) if n <= limit => {
                            self.received += n;
                            let state = conn.process_new_packets().map_err(|_| E::Rejected)?;
                            // This review lane admits no early/coalesced
                            // application data or peer close during handshake.
                            if state.plaintext_bytes_to_read() != 0 || state.peer_has_closed() {
                                return Err(E::Policy);
                            }
                        }
                        Ok(_) => return Err(E::Capacity),
                        Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                        Err(error) => return Err(E::Io(error.kind())),
                    }
                    self.blackchpok_check_deadline()?;
                }
                if !conn.is_handshaking() && !conn.wants_write() {
                    self.blackchpok_policy(&conn)?;
                    self.ready = true;
                }
            }
            self.channel = Some((conn, io));
            Ok(self.ready)
        }

        fn blackchpok_take_authenticated(mut self) -> Result<(rustls::Connection, R), BlackChpokHandshakeError> {
            use BlackChpokHandshakeError as E;
            self.blackchpok_check_deadline()?;
            if !self.ready { return Err(E::Policy); }
            let (conn, io) = self.channel.take().ok_or(E::Closed)?;
            self.blackchpok_policy(&conn)?;
            Ok((conn, io))
        }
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
}

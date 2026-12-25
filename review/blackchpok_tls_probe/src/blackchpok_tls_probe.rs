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
            use BlackChpokHandshakePoolError as E;
            let result = self.gates.get_mut(&handle).ok_or(E::Unknown)?.blackchpok_step();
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
    const BLACKCHPOK_TLS_CHANNEL_STEP: usize = 1024;
    const BLACKCHPOK_TLS_CHANNEL_BUFFER: usize = 16_384;

    struct BlackChpokTlsChannel {
        channel: Option<(rustls::Connection, std::net::TcpStream)>,
    }

    impl BlackChpokHandshakePool<std::net::TcpStream> {
        // The only constructor path uses the completed, policy-checked
        // handshake. Set a smaller outgoing buffer before application I/O.
        fn blackchpok_take_channel(&mut self, handle: u64)
            -> Result<BlackChpokTlsChannel, BlackChpokHandshakePoolError> {
            let (mut conn, io) = self.blackchpok_take_authenticated(handle)?;
            conn.set_buffer_limit(Some(BLACKCHPOK_TLS_CHANNEL_BUFFER));
            Ok(BlackChpokTlsChannel { channel: Some((conn, io)) })
        }
    }

    impl BlackChpokTlsChannel {
        fn blackchpok_wants_wire_read(&self) -> bool {
            self.channel.as_ref().is_some_and(|(conn, _)|
                conn.wants_read() && !conn.wants_write())
        }

        fn blackchpok_wants_wire_write(&self) -> bool {
            self.channel.as_ref().is_some_and(|(conn, _)| conn.wants_write())
        }

        fn blackchpok_is_closed(&self) -> bool { self.channel.is_none() }

        // Exactly one bounded encrypted write and one bounded encrypted
        // read per call. No spin, no automatic retry, no complete_io.
        // Honor wants_read to avoid accumulating received plaintext;
        // drain pending ciphertext first to bound response generation.
        // This conservative scheduling needs external frame/idle deadlines.
        fn blackchpok_service_wire(&mut self, readable: bool, writable: bool)
            -> std::io::Result<()> {
            use std::io::ErrorKind as K;
            let (mut conn, mut io) = self.channel.take().ok_or(K::BrokenPipe)?;
            if writable && conn.wants_write() {
                let mut writer = BlackChpokHandshakeWriter {
                    writer: &mut io, limit: BLACKCHPOK_TLS_CHANNEL_STEP,
                };
                match conn.write_tls(&mut writer) {
                    Ok(0) => return Err(K::WriteZero.into()),
                    Ok(n) if n <= BLACKCHPOK_TLS_CHANNEL_STEP => {}
                    Ok(_) => return Err(K::InvalidData.into()),
                    Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                    Err(error) => return Err(error),
                }
            }
            if readable && conn.wants_read() && !conn.wants_write() {
                let mut reader = (&mut io).take(BLACKCHPOK_TLS_CHANNEL_STEP as u64);
                match conn.read_tls(&mut reader) {
                    Ok(0) => return Err(K::UnexpectedEof.into()),
                    Ok(n) if n <= BLACKCHPOK_TLS_CHANNEL_STEP => {
                        let state = conn.process_new_packets().map_err(|_| K::InvalidData)?;
                        // Conservative review policy: close on peer shutdown,
                        // even if the last record coalesces with plaintext.
                        if state.peer_has_closed() { return Err(K::ConnectionAborted.into()); }
                    }
                    Ok(_) => return Err(K::InvalidData.into()),
                    Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => {}
                    Err(error) => return Err(error),
                }
            }
            if conn.is_handshaking() { return Err(K::InvalidData.into()); }
            self.channel = Some((conn, io));
            Ok(())
        }
    }

    impl Read for BlackChpokTlsChannel {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            use std::io::ErrorKind as K;
            let (conn, _) = self.channel.as_mut().ok_or(K::BrokenPipe)?;
            if out.is_empty() { return Ok(0); }
            let limit = out.len().min(BLACKCHPOK_TLS_CHANNEL_STEP);
            match conn.reader().read(&mut out[..limit]) {
                Ok(0) => { self.channel = None; Ok(0) }
                Ok(n) => Ok(n),
                Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => Err(error),
                Err(error) => { self.channel = None; Err(error) }
            }
        }
    }

    impl Write for BlackChpokTlsChannel {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            use std::io::ErrorKind as K;
            let (conn, _) = self.channel.as_mut().ok_or(K::BrokenPipe)?;
            if bytes.is_empty() { return Ok(0); }
            // Never enqueue another plaintext chunk until the preceding
            // TLS output is accepted by the local TCP writer.
            if conn.wants_write() { return Err(K::WouldBlock.into()); }
            let limit = bytes.len().min(BLACKCHPOK_TLS_CHANNEL_STEP);
            match conn.writer().write(&bytes[..limit]) {
                Ok(0) => Err(K::WouldBlock.into()),
                Ok(n) if n <= limit => Ok(n),
                Ok(_) => { self.channel = None; Err(K::InvalidData.into()) }
                Err(error) if matches!(error.kind(), K::WouldBlock | K::Interrupted) => Err(error),
                Err(error) => { self.channel = None; Err(error) }
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            use std::io::ErrorKind as K;
            let (conn, _) = self.channel.as_ref().ok_or(K::BrokenPipe)?;
            // TCP has no application-level acknowledgment here. Success
            // means Rustls has no pending ciphertext, not peer receipt.
            if conn.wants_write() { Err(K::WouldBlock.into()) } else { Ok(()) }
        }
    }

    fn blackchpok_channel_pair() -> (BlackChpokTlsChannel, BlackChpokTlsChannel) {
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
        assert!(matches!(pool.blackchpok_take_channel(client), Err(BlackChpokHandshakePoolError::NotReady)));
        for _ in 0..10_000 {
            let a = pool.blackchpok_step(client).unwrap();
            let b = pool.blackchpok_step(server).unwrap();
            if a && b {
                return (pool.blackchpok_take_channel(client).unwrap(),
                    pool.blackchpok_take_channel(server).unwrap());
            }
            std::thread::yield_now();
        }
        panic!("Loopback handshake did not complete");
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
    fn blackchpok_tls_channel_bidirectional_short_io_preserves_exact_bytes() {
        use std::io::ErrorKind as K;
        let (mut client, mut server) = blackchpok_channel_pair();
        let a: Vec<u8> = (0..8193).map(|i| (i % 251) as u8).collect();
        let b: Vec<u8> = (0..7199).map(|i| (i % 239) as u8).collect();
        let (mut sent_a, mut sent_b) = (0, 0);
        let (mut got_a, mut got_b) = (Vec::new(), Vec::new());
        let mut scratch = [0u8; 257];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        for _ in 0..10_000 {
            assert!(std::time::Instant::now() < deadline);
            for (channel, bytes, sent) in [
                (&mut client, a.as_slice(), &mut sent_a),
                (&mut server, b.as_slice(), &mut sent_b),
            ] {
                if *sent < bytes.len() {
                    match channel.write(&bytes[*sent..]) {
                        Ok(n) => { assert!(n > 0 && n <= BLACKCHPOK_TLS_CHANNEL_STEP); *sent += n; }
                        Err(error) if error.kind() == K::WouldBlock => {}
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
                    Err(error) if error.kind() == K::WouldBlock => {}
                    Err(error) => panic!("Unexpected plaintext read error: {:?}", error.kind()),
                }
                assert!(received.len() <= expected);
            }
            if got_a.len() == a.len() && got_b.len() == b.len()
                && client.flush().is_ok() && server.flush().is_ok() { break; }
            std::thread::yield_now();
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
}

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! Shared native TLS identity, bounded handshake and encrypted channel.
//! Extracted verbatim policy from the isolated reviewed test owner; no
//! production trust provisioning or external listener authorization.
#![forbid(unsafe_code)]
use std::{io::{Read,Write},sync::Arc};
use rustls::{
    client::{AlwaysResolvesClientRawPublicKeys, Resumption,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier}},
    crypto::{self, aws_lc_rs as provider, CryptoProvider, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, ServerName,
        SubjectPublicKeyInfoDer, UnixTime},
    server::{AlwaysResolvesServerRawPublicKeys, NoServerSessionStorage,
        danger::{ClientCertVerified, ClientCertVerifier}},
    sign::CertifiedKey,
    ClientConfig, ClientConnection, ServerConfig, ServerConnection,
    CertificateError, DigitallySignedStruct, DistinguishedName, Error, NamedGroup,
    ProtocolVersion, SignatureScheme, CipherSuite,
};

pub(crate) const BLACKCHPOK_ALPN: &[u8] = b"blackchpok-phase-review/1";
pub(crate) const BLACKCHPOK_WIRE_MAX: usize = 65_536;

// No caller-controlled defaults, process-global provider installation,
// algorithm implementation or fallback. The classical-only variant
// exists solely to exercise a negative handshake.
pub(crate) fn blackchpok_provider(classical_only: bool) -> Arc<CryptoProvider> {
    let mut selected = provider::default_provider();
    selected.kx_groups = if classical_only { vec![provider::kx_group::X25519] }
        else { vec![provider::kx_group::X25519MLKEM768] };
    selected.cipher_suites = vec![provider::cipher_suite::TLS13_AES_256_GCM_SHA384];
    Arc::new(selected)
}

#[derive(Clone)]
pub(crate) struct BlackChpokPeerPin {
    pub(crate) network: [u8; 32],
    pub(crate) revision: u64,
    pub(crate) peer: [u8; 32],
    pub(crate) spki: Vec<u8>,
}

// Pins are supplied independently by the fixture, never learned from
// the connection. The certificate verifier only recognizes exact SPKI;
// proof of possession still requires Rustls' real TLS transcript check.
// No private data in Debug. Adapt the public RFC 7250 API pattern from
// upstream openssl-tests/src/raw_key_openssl_interop.rs.
pub(crate) struct BlackChpokPinnedPeer {
    spki: Vec<u8>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl std::fmt::Debug for BlackChpokPinnedPeer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlackChpokPinnedPeer").finish_non_exhaustive()
    }
}

impl BlackChpokPinnedPeer {
    pub(crate) fn blackchpok_new(spki: Vec<u8>) -> Self {
        Self { spki, algorithms: provider::default_provider().signature_verification_algorithms }
    }
    pub(crate) fn blackchpok_pin(&self, cert: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>])
        -> Result<(), Error> {
        if !intermediates.is_empty() || cert.as_ref() != self.spki.as_slice() {
            return Err(Error::InvalidCertificate(CertificateError::UnknownIssuer));
        }
        Ok(())
    }
    pub(crate) fn blackchpok_signature(&self, message: &[u8], cert: &CertificateDer<'_>,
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

pub(crate) fn blackchpok_client(key: Option<Arc<CertifiedKey>>, peer: Vec<u8>, classical: bool) -> ClientConnection {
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

pub(crate) fn blackchpok_server(key: Arc<CertifiedKey>, peer: Vec<u8>) -> ServerConnection {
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

// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-TLS-HANDSHAKE-GATE; STATE=IMPLEMENTED_UNVERIFIED
// Isolated prototype: only the strict private fixture factories above
// may construct the connections. No production attachment or public listener.
pub(crate) const BLACKCHPOK_HANDSHAKE_STEP_BYTES: usize = 1024;
pub(crate) const BLACKCHPOK_HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
pub(crate) const BLACKCHPOK_HANDSHAKE_PIN_MAX: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlackChpokHandshakeError {
    Closed,
    Timeout,
    Capacity,
    Io(std::io::ErrorKind),
    Rejected,
    Policy,
}

pub(crate) struct BlackChpokHandshakeWriter<'a, W> {
    pub(crate) writer: &'a mut W,
    pub(crate) limit: usize,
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
pub(crate) struct BlackChpokHandshakeGate<R> {
    pub(crate) channel: Option<(rustls::Connection, R)>,
    pub(crate) peer: Vec<u8>,
    pub(crate) pin: Option<BlackChpokPeerPin>,
    pub(crate) deadline: std::time::Instant,
    pub(crate) received: usize,
    pub(crate) sent: usize,
    pub(crate) wire_limit: usize,
    pub(crate) ready: bool,
}

impl<R: Read + Write> BlackChpokHandshakeGate<R> {
    pub(crate) fn blackchpok_new(mut conn: rustls::Connection, io: R, peer: Vec<u8>)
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
        Ok(Self { channel: Some((conn, io)), peer, pin: None, deadline, received: 0,
            sent: 0, wire_limit: BLACKCHPOK_WIRE_MAX, ready: false })
    }

    pub(crate) fn blackchpok_check_deadline(&self) -> Result<(), BlackChpokHandshakeError> {
        if std::time::Instant::now() >= self.deadline { Err(BlackChpokHandshakeError::Timeout) }
        else { Ok(()) }
    }

    pub(crate) fn blackchpok_policy(&self, conn: &rustls::Connection) -> Result<(), BlackChpokHandshakeError> {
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
    pub(crate) fn blackchpok_step(&mut self) -> Result<bool, BlackChpokHandshakeError> {
        self.blackchpok_step_ready(true, true)
    }

    pub(crate) fn blackchpok_step_ready(&mut self, readable: bool, writable: bool)
        -> Result<bool, BlackChpokHandshakeError> {
        use BlackChpokHandshakeError as E;
        let (mut conn, mut io) = self.channel.take().ok_or(E::Closed)?;
        self.blackchpok_check_deadline()?;
        if !self.ready {
            if writable && conn.wants_write() {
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
            if readable && conn.is_handshaking() && conn.wants_read() {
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

    pub(crate) fn blackchpok_take_authenticated(mut self) -> Result<(rustls::Connection, R), BlackChpokHandshakeError> {
        use BlackChpokHandshakeError as E;
        self.blackchpok_check_deadline()?;
        if !self.ready { return Err(E::Policy); }
        let (conn, io) = self.channel.take().ok_or(E::Closed)?;
        self.blackchpok_policy(&conn)?;
        Ok((conn, io))
    }
}

pub(crate) const BLACKCHPOK_TLS_CHANNEL_STEP: usize = 1024;
pub(crate) const BLACKCHPOK_TLS_CHANNEL_BUFFER: usize = 16_384;

pub(crate) struct BlackChpokTlsChannel {
    pub(crate) channel: Option<(rustls::Connection, std::net::TcpStream)>,
    pub(crate) pin: Option<BlackChpokPeerPin>,
}

impl BlackChpokTlsChannel {
    pub(crate) fn blackchpok_wants_wire_read(&self) -> bool {
        self.channel.as_ref().is_some_and(|(conn, _)|
            conn.wants_read())
    }

    pub(crate) fn blackchpok_wants_wire_write(&self) -> bool {
        self.channel.as_ref().is_some_and(|(conn, _)| conn.wants_write())
    }

    // Inspect the Rustls plaintext buffer without copying or reading TCP.
    // A terminal reader state also needs local dispatch to close it.
    pub(crate) fn blackchpok_has_local_read(&mut self) -> bool {
        use std::io::ErrorKind as K;
        self.channel.as_mut().is_some_and(|(conn, _)|
            match conn.reader().into_first_chunk() {
                Ok(_) => true,
                Err(error) => !matches!(error.kind(), K::WouldBlock | K::Interrupted),
            })
    }

    pub(crate) fn blackchpok_is_closed(&self) -> bool { self.channel.is_none() }

    // Exactly one bounded encrypted write and one bounded encrypted
    // read per call. No spin, no automatic retry, no complete_io.
    // Honor wants_read to avoid accumulating received plaintext.
    // Do not disable reads merely because a write is pending: both
    // TCP send queues may be blocked. Bound generated TLS output after
    // processing packets; this is not a hard internal allocation limit.
    // External frame/idle deadlines and fair scheduling remain required.
    pub(crate) fn blackchpok_service_wire(&mut self, readable: bool, writable: bool)
        -> std::io::Result<()> {
        self.blackchpok_service_wire_observed(readable, writable).map(|_| ())
    }

    // The observation is true only when the real nonblocking TCP write
    // returns WouldBlock. It does not imply remote receipt, and does not
    // change the channel's readiness, lifetime or error policy.
    pub(crate) fn blackchpok_service_wire_observed(&mut self, readable: bool, writable: bool)
        -> std::io::Result<bool> {
        use std::io::ErrorKind as K;
        let (mut conn, mut io) = self.channel.take().ok_or(K::BrokenPipe)?;
        let mut write_blocked = false;
        if writable && conn.wants_write() {
            let mut writer = BlackChpokHandshakeWriter {
                writer: &mut io, limit: BLACKCHPOK_TLS_CHANNEL_STEP,
            };
            match conn.write_tls(&mut writer) {
                Ok(0) => return Err(K::WriteZero.into()),
                Ok(n) if n <= BLACKCHPOK_TLS_CHANNEL_STEP => {}
                Ok(_) => return Err(K::InvalidData.into()),
                Err(error) if error.kind() == K::WouldBlock => { write_blocked = true; }
                Err(error) if error.kind() == K::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        if readable && conn.wants_read() {
            let mut reader = (&mut io).take(BLACKCHPOK_TLS_CHANNEL_STEP as u64);
            match conn.read_tls(&mut reader) {
                Ok(0) => return Err(K::UnexpectedEof.into()),
                Ok(n) if n <= BLACKCHPOK_TLS_CHANNEL_STEP => {
                    let state = conn.process_new_packets().map_err(|_| K::InvalidData)?;
                    if state.tls_bytes_to_write() > BLACKCHPOK_TLS_CHANNEL_BUFFER {
                        return Err(K::InvalidData.into());
                    }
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
        Ok(write_blocked)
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


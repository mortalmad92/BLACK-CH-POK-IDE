//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HISTORY-EXCHANGE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded historical proof exchange on an already authenticated review channel.
//! INVARIANT: independently provisioned scope and both exact floors, no remote path,
//! mutation or trust provisioning; proof verification remains with the consumer.
//! BOUNDARY: isolated TLS review only, not public discovery or freshness authority.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::io::{self, Read, Write};
use blackchpok_crypto::{
    blackchpok_public_archive::{BlackChpokPublicBundle, BLACKCHPOK_PUBLIC_MAX_BYTES, BLACKCHPOK_CATCHUP_MAX_BLOCKS},
    blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseArchiveFloor,
};
#[path = "../../../src/blackchpok_role_wire.rs"]
mod blackchpok_role_wire;
use blackchpok_role_wire::{blackchpok_read_frame_bounded, blackchpok_write_frame_bounded};

const BLACKCHPOK_HISTORY_DOMAIN: &[u8] = b"BLACKCHPOK:HISTORY-REVIEW:v1\0";
const BLACKCHPOK_HISTORY_REQUEST_BYTES: usize = BLACKCHPOK_HISTORY_DOMAIN.len() + 48 + 2 * (8 + 48);
const BLACKCHPOK_HISTORY_DONE: &[u8] = b"BLACKCHPOK:HISTORY-END:v1\0";

pub(crate) struct BlackChpokHistoryRequest {
    bytes: Vec<u8>,
    count: usize,
}
impl BlackChpokHistoryRequest {
    pub(crate) fn blackchpok_new(config: [u8;48], prior: BlackChpokPhaseArchiveFloor,
        target: BlackChpokPhaseArchiveFloor) -> io::Result<Self> {
        let count = target.height.checked_sub(prior.height).filter(|&n|
            n > 0 && n <= BLACKCHPOK_CATCHUP_MAX_BLOCKS as u64)
            .ok_or(io::ErrorKind::InvalidInput)? as usize;
        let mut bytes = Vec::with_capacity(BLACKCHPOK_HISTORY_REQUEST_BYTES);
        bytes.extend_from_slice(BLACKCHPOK_HISTORY_DOMAIN);
        bytes.extend_from_slice(&config);
        for floor in [prior, target] {
            bytes.extend_from_slice(&floor.height.to_be_bytes());
            bytes.extend_from_slice(&floor.record_digest);
        }
        Ok(Self { bytes, count })
    }
    fn blackchpok_read_required(input: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
        blackchpok_read_frame_bounded(input, max)?.ok_or(io::ErrorKind::UnexpectedEof.into())
    }
    fn blackchpok_validate_bundle(bytes: &[u8]) -> io::Result<()> {
        BlackChpokPublicBundle::blackchpok_decode(bytes)
            .map(|_| ()).map_err(|_| io::ErrorKind::InvalidData.into())
    }
    /// One request per connection. The server only serves its independently
    /// configured range; the remote request cannot choose a filesystem path
    /// or authorize a different range. The callback returns actual local export.
    pub(crate) fn blackchpok_serve(&self, io: &mut (impl Read + Write),
        export: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<()> {
        let request = Self::blackchpok_read_required(io, BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        if request != self.bytes { return Err(io::ErrorKind::PermissionDenied.into()); }
        let bytes = export()?;
        if bytes.len() > self.count * (4 + BLACKCHPOK_PUBLIC_MAX_BYTES) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // Validate the whole bounded local response before sending anything.
        let mut input = bytes.as_slice();
        let mut bundles = Vec::with_capacity(self.count);
        for _ in 0..self.count {
            let bundle = Self::blackchpok_read_required(&mut input, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            Self::blackchpok_validate_bundle(&bundle)?;
            bundles.push(bundle);
        }
        if !input.is_empty() { return Err(io::ErrorKind::InvalidData.into()); }
        blackchpok_write_frame_bounded(io, &self.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        for bundle in bundles {
            blackchpok_write_frame_bounded(io, &bundle, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
        }
        blackchpok_write_frame_bounded(io, BLACKCHPOK_HISTORY_DONE, BLACKCHPOK_HISTORY_DONE.len())
    }
    /// Receive the complete bounded range before invoking the local verifier.
    /// A matching TLS response is not evidence of finality or freshness.
    pub(crate) fn blackchpok_fetch(&self, io: &mut (impl Read + Write)) -> io::Result<Vec<u8>> {
        blackchpok_write_frame_bounded(io, &self.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        if Self::blackchpok_read_required(io, BLACKCHPOK_HISTORY_REQUEST_BYTES)? != self.bytes {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut output = Vec::new();
        for _ in 0..self.count {
            let bundle = Self::blackchpok_read_required(io, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            Self::blackchpok_validate_bundle(&bundle)?;
            blackchpok_write_frame_bounded(&mut output, &bundle, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
        }
        if Self::blackchpok_read_required(io, BLACKCHPOK_HISTORY_DONE.len())? != BLACKCHPOK_HISTORY_DONE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(output)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    struct BlackChpokDuplex { input: std::io::Cursor<Vec<u8>>, output: Vec<u8> }
    impl Read for BlackChpokDuplex {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> { self.input.read(bytes) }
    }
    impl Write for BlackChpokDuplex {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> { self.output.write(bytes) }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
    fn blackchpok_fixture() -> (BlackChpokHistoryRequest, Vec<u8>) {
        let prior = BlackChpokPhaseArchiveFloor { height: 0, record_digest: [1;48] };
        let target = BlackChpokPhaseArchiveFloor { height: 2, record_digest: [2;48] };
        let request = BlackChpokHistoryRequest::blackchpok_new([3;48], prior, target).unwrap();
        let mut bytes = Vec::new();
        // Only framing fixtures; no claim of cryptographic validity.
        let bundle = BlackChpokPublicBundle { round: 0, proposal: b"p", prevote: b"v", precommit: b"c" }
            .blackchpok_encode().unwrap();
        for _ in 0..2 { blackchpok_write_frame_bounded(&mut bytes, &bundle, BLACKCHPOK_PUBLIC_MAX_BYTES).unwrap(); }
        (request, bytes)
    }
    #[test]
    fn blackchpok_history_scope_and_complete_response_required() {
        let (request, bytes) = blackchpok_fixture();
        let mut query = Vec::new();
        blackchpok_write_frame_bounded(&mut query, &request.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES).unwrap();
        let mut server = BlackChpokDuplex { input: std::io::Cursor::new(query.clone()), output: Vec::new() };
        request.blackchpok_serve(&mut server, || Ok(bytes.clone())).unwrap();
        let response = server.output;
        let mut client = BlackChpokDuplex { input: std::io::Cursor::new(response.clone()), output: Vec::new() };
        assert_eq!(request.blackchpok_fetch(&mut client).unwrap(), bytes);
        assert_eq!(client.output, query);
        for cut in 0..response.len() {
            let mut client = BlackChpokDuplex { input: std::io::Cursor::new(response[..cut].to_vec()), output: Vec::new() };
            assert!(request.blackchpok_fetch(&mut client).is_err());
        }
        let mut wrong = query;
        wrong[4 + BLACKCHPOK_HISTORY_DOMAIN.len()] ^= 1;
        let mut server = BlackChpokDuplex { input: std::io::Cursor::new(wrong), output: Vec::new() };
        assert_eq!(request.blackchpok_serve(&mut server, || panic!("wrong scope must not export")).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied);
        assert!(server.output.is_empty());
    }
    #[test]
    fn blackchpok_history_rejects_empty_oversize_and_extra_local_frames() {
        let (request, mut bytes) = blackchpok_fixture();
        let prior = BlackChpokPhaseArchiveFloor { height: 2, record_digest: [1;48] };
        for height in [0, 2, 7, u64::MAX] {
            assert!(BlackChpokHistoryRequest::blackchpok_new([3;48], prior,
                BlackChpokPhaseArchiveFloor { height, record_digest: [2;48] }).is_err());
        }
        bytes.push(0);
        let mut query = Vec::new();
        blackchpok_write_frame_bounded(&mut query, &request.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES).unwrap();
        let mut server = BlackChpokDuplex { input: std::io::Cursor::new(query), output: Vec::new() };
        assert!(request.blackchpok_serve(&mut server, || Ok(bytes)).is_err());
        assert!(server.output.is_empty());
    }
}

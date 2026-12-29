//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ROLE-SESSION; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: shared std-only local review frame codec and command identifiers.
//! BOUNDARY: callers enforce role, receipt, lifetime and direction-specific limits.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::io::{self, Read, Write};

pub(crate) const BLACKCHPOK_ROLE_RECEIPT_BYTES: usize = 8 + 3 * 48;
pub(crate) const BLACKCHPOK_ROLE_HEAD: u8 = 1;
pub(crate) const BLACKCHPOK_ROLE_EXPORT: u8 = 2;
pub(crate) const BLACKCHPOK_ROLE_INGEST: u8 = 3;
pub(crate) const BLACKCHPOK_ROLE_BALANCE: u8 = 4;
pub(crate) const BLACKCHPOK_ROLE_STOP: u8 = 5;
// These commands are admitted only by the explicitly scoped history sessions.
pub(crate) const BLACKCHPOK_ROLE_HISTORY: u8 = 6;
pub(crate) const BLACKCHPOK_ROLE_EXPLORER: u8 = 7;
pub(crate) const BLACKCHPOK_ROLE_STOPPED: &[u8] = b"BLACKCHPOK_REVIEW_STOP_V1\n";
pub(crate) const BLACKCHPOK_ROLE_COMMAND_LIMIT: usize = 64;

pub(crate) fn blackchpok_read_frame_bounded(input: &mut impl Read, max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0; 4];
    loop {
        match input.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(1) => break,
            Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    input.read_exact(&mut header[1..])?;
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > max { return Err(io::ErrorKind::InvalidData.into()); }
    // A length prefix is not proof that its body will arrive. Read into
    // bounded scratch first, then grow the owned buffer only for received
    // bytes. Keep geometric growth capped by the admitted frame length.
    let mut bytes = Vec::new();
    let mut scratch = [0u8; 8192];
    while bytes.len() < len {
        let count = (len - bytes.len()).min(scratch.len());
        input.read_exact(&mut scratch[..count])?;
        let needed = bytes.len() + count;
        if bytes.capacity() < needed {
            let target = bytes.capacity().saturating_mul(2).max(needed).min(len);
            bytes.try_reserve_exact(target - bytes.len())
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
        }
        bytes.extend_from_slice(&scratch[..count]);
    }
    Ok(Some(bytes))
}

pub(crate) fn blackchpok_write_frame_bounded(output: &mut impl Write, bytes: &[u8], max: usize) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > max { return Err(io::ErrorKind::InvalidData.into()); }
    let len = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    output.write_all(&len.to_be_bytes())?;
    output.write_all(bytes)?;
    output.flush()
}


#[cfg(test)]
mod blackchpok_wire_tests {
    use super::*;
    struct BlackChpokFragmented<'a> {
        remaining: &'a [u8],
        largest: usize,
        calls: usize,
    }
    impl Read for BlackChpokFragmented<'_> {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            self.largest = self.largest.max(output.len());
            self.calls += 1;
            if self.calls % 5 == 0 { return Err(io::ErrorKind::Interrupted.into()); }
            let count = output.len().min(self.remaining.len()).min(997);
            output[..count].copy_from_slice(&self.remaining[..count]);
            self.remaining = &self.remaining[count..];
            Ok(count)
        }
    }
    #[test]
    fn blackchpok_fragmented_frames_preserve_boundaries() {
        for len in [1, 8191, 8192, 8193, 32769] {
            let body: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let mut stream = Vec::new();
            blackchpok_write_frame_bounded(&mut stream, &body, len).unwrap();
            blackchpok_write_frame_bounded(&mut stream, b"next", 4).unwrap();
            let mut reader = BlackChpokFragmented { remaining: &stream, largest: 0, calls: 0 };
            assert_eq!(blackchpok_read_frame_bounded(&mut reader, len).unwrap(), Some(body));
            assert_eq!(blackchpok_read_frame_bounded(&mut reader, 4).unwrap(), Some(b"next".to_vec()));
            assert_eq!(blackchpok_read_frame_bounded(&mut reader, 4).unwrap(), None);
            assert!(reader.largest <= 8192);
        }
    }
    #[test]
    fn blackchpok_declared_length_does_not_force_full_body_allocation() {
        // An admitted but enormous declaration followed by EOF should
        // request at most one scratch chunk, not initialize a huge Vec.
        let header = u32::MAX.to_be_bytes();
        let mut reader = BlackChpokFragmented { remaining: &header, largest: 0, calls: 0 };
        assert_eq!(blackchpok_read_frame_bounded(&mut reader, u32::MAX as usize).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof);
        assert_eq!(reader.largest, 8192);
        let mut reader = BlackChpokFragmented { remaining: &header, largest: 0, calls: 0 };
        assert_eq!(blackchpok_read_frame_bounded(&mut reader, 8192).unwrap_err().kind(),
            io::ErrorKind::InvalidData);
        assert!(reader.largest <= 4);
        let mut stream = (8193u32).to_be_bytes().to_vec();
        stream.extend_from_slice(&[7; 8192]);
        let mut reader = BlackChpokFragmented { remaining: &stream, largest: 0, calls: 0 };
        assert_eq!(blackchpok_read_frame_bounded(&mut reader, 8193).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof);
    }
}

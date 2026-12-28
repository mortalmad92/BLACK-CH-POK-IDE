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
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

pub(crate) fn blackchpok_write_frame_bounded(output: &mut impl Write, bytes: &[u8], max: usize) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > max { return Err(io::ErrorKind::InvalidData.into()); }
    let len = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    output.write_all(&len.to_be_bytes())?;
    output.write_all(bytes)?;
    output.flush()
}

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-VALIDATOR-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded local fixture pipe and exact retained-floor encoding.
//! BOUNDARY: trusted supervisor only; not a public network protocol.
//! HANDOFF: docs/blackchpok_handoff.md
use std::io::{self, Read, Write};
use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseSignerFloor;

pub(crate) const BLACKCHPOK_REVIEW_FRAME_MAX: usize = 1024 * 1024 * 4;
pub(crate) const BLACKCHPOK_FLOOR_BYTES: usize = 216;
pub(crate) const BLACKCHPOK_INIT: u8 = 1;
pub(crate) const BLACKCHPOK_PROPOSE: u8 = 2;
pub(crate) const BLACKCHPOK_PREVOTE: u8 = 3;
pub(crate) const BLACKCHPOK_SIGN: u8 = 4;
pub(crate) const BLACKCHPOK_PRECOMMIT: u8 = 5;
pub(crate) const BLACKCHPOK_ADVANCE: u8 = 6;
pub(crate) const BLACKCHPOK_STOP: u8 = 7;
pub(crate) const BLACKCHPOK_REJECTED: u8 = 255;

pub(crate) fn blackchpok_floor_bytes(floor: BlackChpokPhaseSignerFloor) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(BLACKCHPOK_FLOOR_BYTES);
    bytes.extend_from_slice(&floor.revision.to_be_bytes());
    bytes.extend_from_slice(&floor.archive.head.height.to_be_bytes());
    bytes.extend_from_slice(&floor.archive.head.block);
    bytes.extend_from_slice(&floor.archive.head.state);
    bytes.extend_from_slice(&floor.archive.record_digest);
    bytes.extend_from_slice(&floor.phase.revision.to_be_bytes());
    bytes.extend_from_slice(&floor.phase.digest);
    bytes
}

pub(crate) fn blackchpok_read_frame(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > BLACKCHPOK_REVIEW_FRAME_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = vec![0; len];
    input.read_exact(&mut frame)?;
    Ok(frame)
}

pub(crate) fn blackchpok_write_frame(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > BLACKCHPOK_REVIEW_FRAME_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    output.write_all(&(bytes.len() as u32).to_be_bytes())?;
    output.write_all(bytes)?;
    output.flush()
}

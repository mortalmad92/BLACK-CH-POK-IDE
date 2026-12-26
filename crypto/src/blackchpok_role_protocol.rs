//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ROLE-SESSION; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded local review session frames and exact receipt binding.
//! BOUNDARY: trusted owned pipe, not a network protocol or independent freshness service.
//! HANDOFF: docs/blackchpok_handoff.md
use std::io::{self, Read, Write};
use blackchpok_crypto::{
    blackchpok_public_archive::BLACKCHPOK_PUBLIC_MAX_BYTES,
    blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity,
};

pub(crate) const BLACKCHPOK_ROLE_RECEIPT_BYTES: usize = 8 + 3 * 48;
pub(crate) const BLACKCHPOK_ROLE_FRAME_MAX: usize = BLACKCHPOK_PUBLIC_MAX_BYTES + 1 + BLACKCHPOK_ROLE_RECEIPT_BYTES;
pub(crate) const BLACKCHPOK_ROLE_HEAD: u8 = 1;
pub(crate) const BLACKCHPOK_ROLE_EXPORT: u8 = 2;
pub(crate) const BLACKCHPOK_ROLE_INGEST: u8 = 3;
pub(crate) const BLACKCHPOK_ROLE_BALANCE: u8 = 4;
pub(crate) const BLACKCHPOK_ROLE_STOP: u8 = 5;
pub(crate) const BLACKCHPOK_ROLE_STOPPED: &[u8] = b"BLACKCHPOK_REVIEW_STOP_V1\n";
pub(crate) const BLACKCHPOK_ROLE_COMMAND_LIMIT: usize = 64;

pub(crate) fn blackchpok_role_receipt(identity: BlackChpokPhaseBlockIdentity) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(BLACKCHPOK_ROLE_RECEIPT_BYTES);
    bytes.extend_from_slice(&identity.head.height.to_be_bytes());
    bytes.extend_from_slice(&identity.head.block);
    bytes.extend_from_slice(&identity.head.state);
    bytes.extend_from_slice(&identity.record_digest);
    bytes
}

pub(crate) fn blackchpok_read_role_frame(input: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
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
    if len == 0 || len > BLACKCHPOK_ROLE_FRAME_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

pub(crate) fn blackchpok_write_role_frame(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > BLACKCHPOK_ROLE_FRAME_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let len = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    output.write_all(&len.to_be_bytes())?;
    output.write_all(bytes)?;
    output.flush()
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_role_frames_bound_and_distinguish_clean_eof() {
        let mut bytes = Vec::new();
        blackchpok_write_role_frame(&mut bytes, b"review").unwrap();
        assert_eq!(blackchpok_read_role_frame(&mut bytes.as_slice()).unwrap(), Some(b"review".to_vec()));
        assert_eq!(blackchpok_read_role_frame(&mut &[][..]).unwrap(), None);
        for len in 1..bytes.len() {
            assert!(blackchpok_read_role_frame(&mut &bytes[..len]).is_err());
        }
        assert!(blackchpok_read_role_frame(&mut &u32::MAX.to_be_bytes()[..]).is_err());
        assert!(blackchpok_write_role_frame(&mut Vec::new(), &[]).is_err());
    }
}

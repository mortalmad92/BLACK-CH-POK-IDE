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

#[path = "../../src/blackchpok_role_wire.rs"]
mod blackchpok_role_wire;
pub(crate) use blackchpok_role_wire::*;

pub(crate) const BLACKCHPOK_ROLE_FRAME_MAX: usize = BLACKCHPOK_PUBLIC_MAX_BYTES + 1 + BLACKCHPOK_ROLE_RECEIPT_BYTES;

pub(crate) fn blackchpok_role_receipt(identity: BlackChpokPhaseBlockIdentity) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(BLACKCHPOK_ROLE_RECEIPT_BYTES);
    bytes.extend_from_slice(&identity.head.height.to_be_bytes());
    bytes.extend_from_slice(&identity.head.block);
    bytes.extend_from_slice(&identity.head.state);
    bytes.extend_from_slice(&identity.record_digest);
    bytes
}

pub(crate) fn blackchpok_read_role_frame(input: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    blackchpok_read_frame_bounded(input, BLACKCHPOK_ROLE_FRAME_MAX)
}

pub(crate) fn blackchpok_write_role_frame(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    blackchpok_write_frame_bounded(output, bytes, BLACKCHPOK_ROLE_FRAME_MAX)
}

// The ordinary IDE session retains its original single-bundle bound.
pub(crate) const BLACKCHPOK_ROLE_HISTORY_FRAME_MAX:usize =
    blackchpok_crypto::blackchpok_public_archive::BLACKCHPOK_CATCHUP_MAX_BLOCKS
    * (4+BLACKCHPOK_PUBLIC_MAX_BYTES)+512+1+BLACKCHPOK_ROLE_RECEIPT_BYTES+56;

pub(crate) fn blackchpok_read_session_frame(input:&mut impl Read,history:bool)->io::Result<Option<Vec<u8>>>{
    blackchpok_read_frame_bounded(input,if history{BLACKCHPOK_ROLE_HISTORY_FRAME_MAX}else{BLACKCHPOK_ROLE_FRAME_MAX})
}
pub(crate) fn blackchpok_write_session_frame(output:&mut impl Write,bytes:&[u8],history:bool)->io::Result<()>{
    blackchpok_write_frame_bounded(output,bytes,if history{BLACKCHPOK_ROLE_HISTORY_FRAME_MAX}else{BLACKCHPOK_ROLE_FRAME_MAX})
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

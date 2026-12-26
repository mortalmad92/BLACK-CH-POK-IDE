//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-ROLE-ENTRY; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: native LightNode entrypoint for isolated offline proof review.
//! BOUNDARY: no live network, key custody or production authority.
//! HANDOFF: docs/blackchpok_handoff.md
#![deny(unsafe_code)]
mod blackchpok_role_entry;
fn main() -> std::process::ExitCode {
    blackchpok_role_entry::blackchpok_entry(blackchpok_role_entry::BlackChpokArchiveRole::LightNode)
}

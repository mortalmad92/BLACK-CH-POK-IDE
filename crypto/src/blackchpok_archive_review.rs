//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ARCHIVE-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: independent native offline proof verifier and exact archive query.
//! INVARIANT: independently pinned public genesis and retained floor, no signer.
//! BOUNDARY: review executable only; trusted local paths and external freshness,
//! no network listener, production genesis, release, or automatic startup.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

mod blackchpok_review_bootstrap;
mod blackchpok_archive_command;
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).take(10).collect();
    blackchpok_archive_command::blackchpok_main(&args, blackchpok_archive_command::BlackChpokArchiveRole::Review)
}

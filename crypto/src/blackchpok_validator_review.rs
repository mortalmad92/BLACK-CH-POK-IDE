//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-VALIDATOR-REVIEW-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: isolated native validator with process-local ephemeral key and durable scheduler.
//! BOUNDARY: two-block synthetic review only; no raw signing, persistent key, public
//! listener, production membership, or automatic restart after uncertain state.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

mod blackchpok_review_bootstrap;
mod blackchpok_validator_protocol;
mod blackchpok_validator_session;

use std::{io::{self, Read, Write}, path::PathBuf};

struct BlackChpokLocalPipe<R, W> { input: R, output: W }
impl<R: Read, W> Read for BlackChpokLocalPipe<R, W> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> { self.input.read(bytes) }
}
impl<R, W: Write> Write for BlackChpokLocalPipe<R, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> { self.output.write(bytes) }
    fn flush(&mut self) -> io::Result<()> { self.output.flush() }
}

fn blackchpok_run() -> Result<(), ()> {
    let args: Vec<_> = std::env::args_os().skip(1).take(8).collect();
    if args.len() != 7 { return Err(()); }
    let index: u16 = args[0].to_str().ok_or(())?.parse().map_err(|_| ())?;
    let roots: Vec<_> = args[1..].iter().map(PathBuf::from).collect();
    let mut pipe = BlackChpokLocalPipe { input: io::stdin().lock(), output: io::stdout().lock() };
    blackchpok_validator_session::blackchpok_run_validator(index, &roots, &mut pipe)
}

fn main() -> std::process::ExitCode {
    match blackchpok_run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(()) => {
            eprintln!("BLACKCHPOK_VALIDATOR_REVIEW_ERROR_V1");
            std::process::ExitCode::from(1)
        }
    }
}

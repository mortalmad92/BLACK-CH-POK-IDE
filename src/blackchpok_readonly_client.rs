//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-READONLY-CLIENT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded, exact-receipt read-only client of the trusted native Light Node.
//! INVARIANT: no shell, writes, wallet authority, signing, or implicit freshness.
//! BOUNDARY: explicitly provisioned local executable and independently retained
//! expected head; OS/process integrity is trusted. Not a remote proof verifier.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{ffi::{OsStr, OsString}, io::Read, path::Path, process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant}};

const BLACKCHPOK_RESPONSE_MAX: usize = 1024;
const BLACKCHPOK_QUERY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlackChpokQueryError { Arguments, Launch, Timeout, Output, Scope, Cancelled, Role(i32) }

fn blackchpok_text(value: &OsStr) -> Result<&str, BlackChpokQueryError> {
    value.to_str().ok_or(BlackChpokQueryError::Arguments)
}
fn blackchpok_hex(value: &str, bytes: usize) -> bool {
    value.len() == bytes * 2 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn blackchpok_number(value: &str) -> Option<u128> {
    if value.is_empty() || value.len() > 39 || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0')) { return None; }
    value.parse().ok()
}

fn blackchpok_balance_selector(asset: &str, account: &str) -> bool {
    if !blackchpok_hex(account, 32) || account.bytes().all(|b| b == b'0') { return false; }
    asset == "native" || asset.split_once(':').is_some_and(|(creator, nonce)|
        blackchpok_hex(creator, 32) && creator.bytes().any(|b| b != b'0')
        && blackchpok_number(nonce).is_some_and(|v| v <= u64::MAX as u128))
}

struct BlackChpokQuery<'a> {
    executable: &'a Path,
    config: &'a Path,
    hash: &'a str,
    archive: &'a Path,
    anchor: &'a Path,
    height: &'a str,
    record: &'a str,
    head: String,
    balance: Option<(&'a str, &'a str)>,
}

impl<'a> BlackChpokQuery<'a> {
    fn blackchpok_parse(args: &'a [OsString]) -> Result<Self, BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if !matches!(args.len(), 9 | 11) { return Err(E::Arguments); }
        let executable = Path::new(&args[0]);
        let config = Path::new(&args[1]);
        let hash = blackchpok_text(&args[2])?;
        let archive = Path::new(&args[3]);
        let anchor = Path::new(&args[4]);
        let height = blackchpok_text(&args[5])?;
        let block = blackchpok_text(&args[6])?;
        let state = blackchpok_text(&args[7])?;
        let record = blackchpok_text(&args[8])?;
        let filename = if cfg!(windows) { "blackchpok_light_node.exe" } else { "blackchpok_light_node" };
        if [executable, config, archive, anchor].iter().any(|path| !path.is_absolute())
            || executable.file_name() != Some(OsStr::new(filename))
            || ![hash, block, state, record].iter().all(|v| blackchpok_hex(v, 48))
            || !blackchpok_number(height).is_some_and(|v| v <= u64::MAX as u128) {
            return Err(E::Arguments);
        }
        let balance = if args.len() == 11 {
            let asset = blackchpok_text(&args[9])?;
            let account = blackchpok_text(&args[10])?;
            if !blackchpok_balance_selector(asset, account) { return Err(E::Arguments); }
            Some((asset, account))
        } else { None };
        Ok(Self { executable, config, hash, archive, anchor, height, record,
            head: format!("BLACKCHPOK_REVIEW_HEAD_V1 {height} {block} {state} {record}\n"), balance })
    }

    fn blackchpok_validate(&self, bytes: &[u8]) -> Result<(), BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if bytes.len() > BLACKCHPOK_RESPONSE_MAX { return Err(E::Output); }
        let text = std::str::from_utf8(bytes).map_err(|_| E::Output)?;
        let rest = text.strip_prefix(&self.head).ok_or(E::Scope)?;
        let Some((asset, _)) = self.balance else {
            return if rest.is_empty() { Ok(()) } else { Err(E::Output) };
        };
        let line = rest.strip_prefix("BLACKCHPOK_REVIEW_BALANCE_V1 ")
            .and_then(|v| v.strip_suffix('\n')).ok_or(E::Output)?;
        if line == "unknown" {
            return if asset != "native" { Ok(()) } else { Err(E::Output) };
        }
        let parts: Vec<_> = line.split(' ').collect();
        let [amount, symbol, decimals, maximum, issued, burned, mintable] = parts.as_slice()
            else { return Err(E::Output); };
        let amount = blackchpok_number(amount).ok_or(E::Output)?;
        let decimals = blackchpok_number(decimals).ok_or(E::Output)?;
        let maximum = blackchpok_number(maximum).ok_or(E::Output)?;
        let issued = blackchpok_number(issued).ok_or(E::Output)?;
        let burned = blackchpok_number(burned).ok_or(E::Output)?;
        if !(2..=12).contains(&symbol.len()) || !symbol.as_bytes()[0].is_ascii_uppercase()
            || !symbol.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            || (*symbol == "CHPOK") != (asset == "native")
            || decimals > 38 || maximum == 0 || issued > maximum || burned > issued
            || amount > issued - burned || !matches!(*mintable, "0" | "1") {
            return Err(E::Output);
        }
        if asset == "native" && (*mintable != "0" ||
            10u128.checked_pow(decimals as u32).and_then(|v| v.checked_mul(777_000_000)) != Some(maximum)) {
            return Err(E::Output);
        }
        if asset != "native" && *mintable == "0" && issued != maximum { return Err(E::Output); }
        Ok(())
    }

    fn blackchpok_execute(&self, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, BlackChpokQueryError> {
        use BlackChpokQueryError as E;
        if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) { return Err(E::Cancelled); }
        // Caller must provision a trusted native executable and trusted local
        // directories. A filename or successful spawn does not authenticate it.
        let exe = self.executable.canonicalize().map_err(|_| E::Launch)?;
        if !exe.is_file() || exe.file_name() != self.executable.file_name() { return Err(E::Launch); }
        let mut command = Command::new(exe);
        command.arg("review").arg(if self.balance.is_some() { "balance" } else { "head" })
            .arg(self.config).arg(self.hash).arg(self.archive).arg(self.anchor)
            .arg(self.height).arg(self.record);
        if let Some((asset, account)) = self.balance { command.arg(asset).arg(account); }
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|_| E::Launch)?;
        let stdout = child.stdout.take().expect("owned child stdout");
        let stderr = child.stderr.take().expect("owned child stderr");
        // Both pipes are drained concurrently and capped. No raw diagnostics
        // are displayed. This trusted one-command child never spawns descendants.
        let output = std::thread::spawn(move || blackchpok_read_bounded(stdout));
        let errors = std::thread::spawn(move || blackchpok_read_bounded(stderr));
        let deadline = Instant::now() + BLACKCHPOK_QUERY_TIMEOUT;
        let status = loop {
            if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                let _ = child.kill();
                let _ = child.wait();
                break Err(E::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                result => {
                    let error = if result.is_err() { E::Launch } else { E::Timeout };
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(error);
                }
            }
        };
        let bytes = output.join().map_err(|_| E::Output);
        let diagnostics = errors.join().map_err(|_| E::Output);
        let status = status?;
        let bytes = bytes??;
        let diagnostics = diagnostics??;
        if !status.success() {
            let code = status.code().ok_or(E::Output)?;
            if !bytes.is_empty() || !(2..=7).contains(&code)
                || diagnostics != format!("BLACKCHPOK_REVIEW_ERROR_V1 {code}\n").as_bytes() {
                return Err(E::Output);
            }
            return Err(E::Role(code));
        }
        if !diagnostics.is_empty() { return Err(E::Output); }
        self.blackchpok_validate(&bytes)?;
        Ok(bytes)
    }
}

fn blackchpok_read_bounded(input: impl Read) -> Result<Vec<u8>, BlackChpokQueryError> {
    let mut bytes = Vec::new();
    input.take((BLACKCHPOK_RESPONSE_MAX + 1) as u64).read_to_end(&mut bytes)
        .map_err(|_| BlackChpokQueryError::Output)?;
    if bytes.len() > BLACKCHPOK_RESPONSE_MAX { return Err(BlackChpokQueryError::Output); }
    Ok(bytes)
}

/// Explicit review-only query. No access to mutable ledger internals.
pub(crate) fn blackchpok_query(args: &[OsString]) -> Result<Vec<u8>, BlackChpokQueryError> {
    BlackChpokQuery::blackchpok_parse(args)?.blackchpok_execute(None)
}

pub(crate) fn blackchpok_validate_query(args: &[OsString]) -> Result<(), BlackChpokQueryError> {
    BlackChpokQuery::blackchpok_parse(args).map(|_| ())
}

pub(crate) fn blackchpok_query_cancellable(args: &[OsString], cancel: &AtomicBool) -> Result<Vec<u8>, BlackChpokQueryError> {
    BlackChpokQuery::blackchpok_parse(args)?.blackchpok_execute(Some(cancel))
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    fn blackchpok_args(balance: bool) -> Vec<OsString> {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let exe = root.join(if cfg!(windows) { "blackchpok_light_node.exe" } else { "blackchpok_light_node" });
        let mut args = vec![exe.into_os_string(), root.join("config").into_os_string(), "11".repeat(48).into(),
            root.join("archive").into_os_string(), root.join("anchor").into_os_string(), "2".into(),
            "22".repeat(48).into(), "33".repeat(48).into(), "44".repeat(48).into()];
        if balance { args.extend([OsString::from(format!("{}:0", "01".repeat(32))), "02".repeat(32).into()]); }
        args
    }
    #[test]
    fn blackchpok_cancelled_query_never_launches() {
        let args = blackchpok_args(false);
        assert_eq!(blackchpok_query_cancellable(&args, &AtomicBool::new(true)), Err(BlackChpokQueryError::Cancelled));
    }
    #[test]
    fn blackchpok_query_exact_head_and_balance() {
        let args = blackchpok_args(true);
        let query = BlackChpokQuery::blackchpok_parse(&args).unwrap();
        let good = query.head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 30 TEST 2 100 100 0 0\n";
        assert_eq!(query.blackchpok_validate(good.as_bytes()), Ok(()));
        let unknown = query.head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n";
        assert_eq!(query.blackchpok_validate(unknown.as_bytes()), Ok(()));
        for bad in ["030 TEST 2 100 100 0 0", "101 TEST 2 100 100 0 0",
            "30 TEST 39 100 100 0 0", "30 TEST 2 100 101 0 0", "30 TEST 2 100 100 101 0",
            "30 TEST 2 100 100 0 2", "30 CHPOK 2 100 100 0 0", "30 TEST 2 100 99 0 0",
            "30 TEST 2 100 100 0 0 extra"] {
            let text = query.head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 " + bad + "\n";
            assert!(query.blackchpok_validate(text.as_bytes()).is_err());
        }
        let wrong = good.replacen(&"33".repeat(48), &"ff".repeat(48), 1);
        assert_eq!(query.blackchpok_validate(wrong.as_bytes()), Err(BlackChpokQueryError::Scope));
        assert!(query.blackchpok_validate(&(good.clone() + "\n").into_bytes()).is_err());
        assert!(query.blackchpok_validate(&[b'x'; BLACKCHPOK_RESPONSE_MAX + 1]).is_err());
        assert!(blackchpok_read_bounded(&[0u8; BLACKCHPOK_RESPONSE_MAX + 1][..]).is_err());
    }
    #[test]
    fn blackchpok_query_rejects_noncanonical_arguments_and_extra_output() {
        let mut args = blackchpok_args(false);
        let query = BlackChpokQuery::blackchpok_parse(&args).unwrap();
        assert_eq!(query.blackchpok_validate(query.head.as_bytes()), Ok(()));
        assert!(query.blackchpok_validate(&(query.head.clone() + "extra\n").into_bytes()).is_err());
        args[5] = "02".into();
        assert!(BlackChpokQuery::blackchpok_parse(&args).is_err());
        let mut args = blackchpok_args(true);
        args[9] = "initialize".into();
        assert!(BlackChpokQuery::blackchpok_parse(&args).is_err());
        let mut args = blackchpok_args(true);
        args[0] = "blackchpok_light_node".into();
        assert!(BlackChpokQuery::blackchpok_parse(&args).is_err());
    }
}

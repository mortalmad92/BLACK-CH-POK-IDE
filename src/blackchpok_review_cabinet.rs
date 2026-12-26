//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-REVIEW-CABINET; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: localized exact-receipt review, one cancellable query at a time.
//! INVARIANT: no wallet authority, live freshness, persistence or service startup.
//! BOUNDARY: explicitly provisioned trusted local executable and receipt.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{ffi::OsString, sync::{Arc, atomic::{AtomicBool, Ordering}}, thread::JoinHandle};
use eframe::egui;
use crate::{blackchpok_language::BlackChpokLanguage, blackchpok_readonly_client::{
    BlackChpokQueryError as E, blackchpok_validate_query, blackchpok_query_cancellable,
}};

#[derive(Debug, PartialEq, Eq)]
enum BlackChpokBalance { NotRequested, Unknown, Known(String, String) }
#[derive(Debug, PartialEq, Eq)]
struct BlackChpokSnapshot { height: String, digests: [String; 3], balance: BlackChpokBalance }

fn blackchpok_amount(raw: &str, decimals: usize) -> Result<String, E> {
    if decimals > 38 || raw.is_empty() || raw.len() > 39 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(E::Output);
    }
    if decimals == 0 { return Ok(raw.to_owned()); }
    let mut value = "0".repeat((decimals + 1).saturating_sub(raw.len()));
    value.push_str(raw);
    value.insert(value.len() - decimals, '.');
    Ok(value)
}
impl BlackChpokSnapshot {
    // Only used on a response already validated by the read-only client.
    fn blackchpok_parse(bytes: &[u8]) -> Result<Self, E> {
        let mut lines = std::str::from_utf8(bytes).map_err(|_| E::Output)?.lines();
        let head: Vec<_> = lines.next().ok_or(E::Output)?.split(' ').collect();
        let ["BLACKCHPOK_REVIEW_HEAD_V1", height, block, state, record] = head.as_slice()
            else { return Err(E::Output); };
        let balance = match lines.next() {
            None => BlackChpokBalance::NotRequested,
            Some("BLACKCHPOK_REVIEW_BALANCE_V1 unknown") => BlackChpokBalance::Unknown,
            Some(line) => {
                let fields: Vec<_> = line.split(' ').collect();
                let ["BLACKCHPOK_REVIEW_BALANCE_V1", amount, symbol, decimals, _, _, _, _] = fields.as_slice()
                    else { return Err(E::Output); };
                BlackChpokBalance::Known(blackchpok_amount(amount, decimals.parse().map_err(|_| E::Output)?)?,
                    (*symbol).to_owned())
            }
        };
        if lines.next().is_some() { return Err(E::Output); }
        Ok(Self { height: (*height).to_owned(), digests: [*block, *state, *record].map(str::to_owned), balance })
    }
}
struct BlackChpokJob {
    cancel: Arc<AtomicBool>,
    worker: JoinHandle<Result<BlackChpokSnapshot, E>>,
}

#[derive(Default)]
pub(crate) struct BlackChpokReviewCabinet {
    args: Option<Vec<OsString>>,
    result: Option<Result<BlackChpokSnapshot, E>>,
    job: Option<BlackChpokJob>,
}
impl BlackChpokReviewCabinet {
    pub(crate) fn blackchpok_new(args: Option<Vec<OsString>>) -> Result<Self, E> {
        if let Some(args) = &args { blackchpok_validate_query(args)?; }
        Ok(Self { args, result: None, job: None })
    }
    fn blackchpok_start(&mut self, ctx: &egui::Context) {
        if self.job.is_some() { return; }
        let Some(args) = self.args.clone() else { return; };
        self.result = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let ctx = ctx.clone();
        match std::thread::Builder::new().name("blackchpok_review_query".into()).spawn(move || {
            let result = blackchpok_query_cancellable(&args, &flag)
                .and_then(|bytes| BlackChpokSnapshot::blackchpok_parse(&bytes));
            ctx.request_repaint();
            result
        }) {
            Ok(worker) => self.job = Some(BlackChpokJob { cancel, worker }),
            Err(_) => self.result = Some(Err(E::Launch)),
        }
    }
    pub(crate) fn blackchpok_poll(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.job {
            if !job.worker.is_finished() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            let job = self.job.take().expect("active worker");
            self.result = Some(job.worker.join().unwrap_or(Err(E::Output)));
        }
    }
    pub(crate) fn blackchpok_show(&mut self, ui: &mut egui::Ui, language: &BlackChpokLanguage) {
        let tr = |key: &str| language.blackchpok_text(key);
        ui.label(tr("blackchpok_review_notice"));
        if self.args.is_none() { ui.label(tr("blackchpok_review_unconfigured")); return; }
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.job.is_none(), egui::Button::new(tr("blackchpok_review_refresh"))).clicked() {
                self.blackchpok_start(ui.ctx());
            }
            if let Some(job) = &self.job {
                if ui.button(tr("blackchpok_review_cancel")).clicked() { job.cancel.store(true, Ordering::Release); }
            }
        });
        ui.separator();
        if self.job.is_some() {
            ui.horizontal(|ui| { ui.spinner(); ui.label(tr("blackchpok_review_running")); });
            return;
        }
        match &self.result {
            None => { ui.label(tr("blackchpok_review_idle")); }
            Some(Err(error)) => {
                let key = match error {
                    E::Arguments | E::Output => "blackchpok_review_invalid",
                    E::Launch => "blackchpok_review_launch_failed",
                    E::Timeout => "blackchpok_review_timeout",
                    E::Scope => "blackchpok_review_scope",
                    E::Cancelled => "blackchpok_review_cancelled",
                    E::Role(6) => "blackchpok_review_busy",
                    E::Role(7) => "blackchpok_review_unavailable",
                    E::Role(_) => "blackchpok_review_refused",
                };
                ui.label(tr(key));
            }
            Some(Ok(snapshot)) => {
                ui.label(egui::RichText::new(tr("blackchpok_review_verified")).strong());
                ui.horizontal_wrapped(|ui| { ui.label(tr("blackchpok_review_height")); ui.heading(snapshot.height.as_str()); });
                for (key, digest) in ["blackchpok_review_block", "blackchpok_review_state", "blackchpok_review_record"]
                    .into_iter().zip(&snapshot.digests) {
                    ui.label(tr(key));
                    ui.label(egui::RichText::new(digest.as_str()).monospace().small());
                }
                match &snapshot.balance {
                    BlackChpokBalance::NotRequested => { ui.label(tr("blackchpok_review_no_balance")); }
                    BlackChpokBalance::Unknown => { ui.label(tr("blackchpok_review_unknown_asset")); }
                    BlackChpokBalance::Known(amount, symbol) => {
                        ui.label(tr("blackchpok_review_balance"));
                        ui.heading(format!("{amount} {symbol}"));
                    }
                }
            }
        }
    }
}
impl Drop for BlackChpokReviewCabinet {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Release);
            let _ = job.worker.join();
        }
    }
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_cabinet_exact_units_and_unknown() {
        assert_eq!(blackchpok_amount("30", 2).unwrap(), "0.30");
        assert_eq!(blackchpok_amount("0", 8).unwrap(), "0.00000000");
        assert_eq!(blackchpok_amount("100", 2).unwrap(), "1.00");
        assert!(blackchpok_amount("1", 39).is_err());
        assert!(blackchpok_amount("1e2", 2).is_err());
        let head = format!("BLACKCHPOK_REVIEW_HEAD_V1 2 {} {} {}\n", "11".repeat(48), "22".repeat(48), "33".repeat(48));
        let unknown = BlackChpokSnapshot::blackchpok_parse((head.clone() + "BLACKCHPOK_REVIEW_BALANCE_V1 unknown\n").as_bytes()).unwrap();
        assert_eq!(unknown.balance, BlackChpokBalance::Unknown);
        let exact = BlackChpokSnapshot::blackchpok_parse((head + "BLACKCHPOK_REVIEW_BALANCE_V1 70 TEST 2 100 100 0 0\n").as_bytes()).unwrap();
        assert_eq!(exact.balance, BlackChpokBalance::Known("0.70".into(), "TEST".into()));
    }
    #[test]
    fn blackchpok_cabinet_unconfigured_never_launches() {
        let mut cabinet = BlackChpokReviewCabinet::default();
        cabinet.blackchpok_start(&egui::Context::default());
        assert!(cabinet.job.is_none() && cabinet.result.is_none());
        assert!(BlackChpokReviewCabinet::blackchpok_new(Some(Vec::new())).is_err());
    }
}

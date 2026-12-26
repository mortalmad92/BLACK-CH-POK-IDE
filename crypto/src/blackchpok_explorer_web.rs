//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-EXPLORER-WEB; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: offline bilingual static preview of an independently attested snapshot.
//! INVARIANT: complete verification before rendering; no script, network or wallet.
//! BOUNDARY: trusted native renderer; rendered HTML itself is not a signed proof.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::fmt::Write as _;
use super::{BlackChpokExplorerAttestation, BlackChpokExplorerError, BlackChpokExplorerProjection};

pub const BLACKCHPOK_EXPLORER_WEB_MAX: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokExplorerLocale { English, Ukrainian }
impl BlackChpokExplorerLocale {
    fn blackchpok_code(self) -> &'static str {
        match self { Self::English => "en", Self::Ukrainian => "uk" }
    }
    fn blackchpok_pack(self) -> &'static str {
        match self {
            Self::English => include_str!("../../languages/en/blackchpok_language.txt"),
            Self::Ukrainian => include_str!("../../languages/uk/blackchpok_language.txt"),
        }
    }
    fn blackchpok_text(self, key: &str) -> Result<&'static str, BlackChpokExplorerError> {
        let mut matches = self.blackchpok_pack().lines().filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then_some(value)
        });
        let value = matches.next().ok_or(BlackChpokExplorerError::Layout)?;
        if value.is_empty() || value.len() > 512 || matches.next().is_some() {
            return Err(BlackChpokExplorerError::Layout);
        }
        Ok(value)
    }
}

fn blackchpok_escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(ch),
        }
    }
    output
}

fn blackchpok_amount(units: u128, decimals: u8) -> String {
    let digits = units.to_string();
    let decimals = usize::from(decimals);
    if decimals == 0 { return digits; }
    let mut value = "0".repeat((decimals + 1).saturating_sub(digits.len()));
    value.push_str(&digits);
    value.insert(value.len() - decimals, '.');
    value
}

impl BlackChpokExplorerAttestation {
    /// Render only after the exact bytes and full projection have been
    /// authenticated. No raw input is interpolated into HTML attributes,
    /// CSS or script. The result is a review artifact, not a signed document.
    pub fn blackchpok_render_web_preview(&self, bytes: &[u8], locale: BlackChpokExplorerLocale)
        -> Result<Vec<u8>, BlackChpokExplorerError> {
        let projection = self.blackchpok_verified_projection(bytes)?;
        blackchpok_render(projection, locale)
    }
}

fn blackchpok_render(snapshot: BlackChpokExplorerProjection<'_>, locale: BlackChpokExplorerLocale)
    -> Result<Vec<u8>, BlackChpokExplorerError> {
    let tr = |key| locale.blackchpok_text(key).map(blackchpok_escape);
    let mut out = String::with_capacity(4096);
    write!(out, r#"<!doctype html>
<html lang="{}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex,nofollow">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="no-referrer">
<title>{}</title>
<style>
:root{{color-scheme:light dark;font-family:system-ui,sans-serif;color:#e9edf4;background:#111721;line-height:1.6}}
*{{box-sizing:border-box}}body{{margin:0}}main{{max-width:70rem;margin:auto;padding:clamp(1rem,4vw,3rem)}}h1{{font-size:clamp(1.7rem,5vw,2.6rem);line-height:1.2;margin:.5rem 0}}
h2{{font-size:1.25rem;margin:1.8rem 0 .8rem}}p{{max-width:72ch}}.notice{{padding:1rem;border:1px solid #846f42;background:#2b261d;border-radius:.7rem;color:#f5dfa9}}
dl{{margin:0;display:grid;gap:.7rem;grid-template-columns:repeat(auto-fit,minmax(min(100%,16rem),1fr))}}dl div{{padding:1rem;border:1px solid #364352;background:#1b2431;border-radius:.7rem;min-width:0}}
dt{{color:#b9c7d8;font-size:.88rem}}dd{{margin:.35rem 0 0;font-weight:650;overflow-wrap:anywhere;font-variant-numeric:tabular-nums}}
code{{font-size:.84rem;overflow-wrap:anywhere;font-weight:400}}.identity{{grid-template-columns:1fr}}footer{{margin-top:2rem;color:#b9c7d8;font-size:.9rem}}
@media(prefers-color-scheme:light){{:root{{color:#182436;background:#f4f6f9}}dl div{{background:#fff;border-color:#c7d1df}}dt,footer{{color:#43536a}}.notice{{color:#60450b;background:#fff6dc;border-color:#b39a59}}}}
</style>
</head>
<body><main>
<header><h1>{}</h1><p class="notice">{}</p></header>
<section><h2>{}</h2><dl>
<div><dt>{}</dt><dd>{}</dd></div>
"#, locale.blackchpok_code(), tr("blackchpok_explorer_title")?, tr("blackchpok_explorer_title")?,
        tr("blackchpok_explorer_review_notice")?, tr("blackchpok_explorer_overview")?,
        tr("blackchpok_review_height")?, snapshot.height).expect("String write");
    for (key, units) in [
        ("blackchpok_explorer_maximum", snapshot.maximum),
        ("blackchpok_explorer_issued", snapshot.issued),
        ("blackchpok_explorer_burned", snapshot.burned),
        ("blackchpok_explorer_circulating", snapshot.circulating),
    ] {
        writeln!(out, "<div><dt>{}</dt><dd>{} CHPOK</dd></div>",
            tr(key)?, blackchpok_amount(units, snapshot.decimals)).expect("String write");
    }
    write!(out, "</dl></section><section><h2>{}</h2><dl class=\"identity\">\n",
        tr("blackchpok_explorer_identity")?).expect("String write");
    for (key, value) in [
        ("blackchpok_explorer_genesis", snapshot.genesis),
        ("blackchpok_review_block", snapshot.block),
        ("blackchpok_review_state", snapshot.state),
        ("blackchpok_review_record", snapshot.record),
    ] {
        writeln!(out, "<div><dt>{}</dt><dd><code>{}</code></dd></div>",
            tr(key)?, blackchpok_escape(value)).expect("String write");
    }
    writeln!(out, "</dl></section><footer>{}</footer></main></body></html>",
        tr("blackchpok_explorer_html_boundary")?).expect("String write");
    if out.len() > BLACKCHPOK_EXPLORER_WEB_MAX { return Err(BlackChpokExplorerError::Layout); }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_web_exact_units_and_escape() {
        assert_eq!(blackchpok_amount(0, 8), "0.00000000");
        assert_eq!(blackchpok_amount(30, 2), "0.30");
        assert_eq!(blackchpok_amount(777000000, 0), "777000000");
        assert_eq!(blackchpok_amount(u128::MAX, 38), "3.40282366920938463463374607431768211455");
        assert_eq!(blackchpok_escape("<>&\"'"), "&lt;&gt;&amp;&quot;&#39;");
        for locale in [BlackChpokExplorerLocale::English, BlackChpokExplorerLocale::Ukrainian] {
            assert!(locale.blackchpok_text("blackchpok_explorer_review_notice").is_ok());
            assert!(locale.blackchpok_text("blackchpok_explorer_missing").is_err());
        }
    }
}

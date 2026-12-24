//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-I18N; STATE=IMPLEMENTED_UNVERIFIED
//! BLACKCHPOK_AI: PURPOSE=Load bounded plain-text language maps independently of the UI backend.
//! BLACKCHPOK_AI: INVARIANT=Only known keys and valid locale codes; invalid packs never replace bundled translations.
//! BLACKCHPOK_AI: HANDOFF=docs/blackchpok_handoff.md
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const BLACKCHPOK_MAP_NAME: &str = "blackchpok_language.txt";
const BLACKCHPOK_MAX_BYTES: usize = 65_536;
const BLACKCHPOK_MAX_VALUE: usize = 2_048;
const BLACKCHPOK_MAX_PACKS: usize = 64;
const BLACKCHPOK_ENGLISH: &str = include_str!("../languages/en/blackchpok_language.txt");
const BLACKCHPOK_UKRAINIAN: &str = include_str!("../languages/uk/blackchpok_language.txt");

#[derive(Debug)]
pub(crate) struct BlackChpokLanguage {
    values: BTreeMap<String, String>,
}
impl BlackChpokLanguage {
    fn blackchpok_parse(source: &str) -> Result<Self, &'static str> {
        if source.len() > BLACKCHPOK_MAX_BYTES { return Err("Language map too large"); }
        let mut values = BTreeMap::new();
        for raw in source.trim_start_matches('\u{feff}').lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            let (key, value) = line.split_once('=').ok_or("Missing equals separator")?;
            let key = key.trim();
            let value = value.trim();
            if !key.starts_with("blackchpok_") || key.len() > 96
                || !key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                || value.is_empty() || value.len() > BLACKCHPOK_MAX_VALUE
                || value.chars().any(char::is_control) {
                return Err("Invalid language entry");
            }
            if values.insert(key.to_owned(), value.to_owned()).is_some() {
                return Err("Duplicate language key");
            }
        }
        if values.is_empty() { return Err("Empty language map"); }
        Ok(Self { values })
    }

    pub(crate) fn blackchpok_text(&self, key: &str) -> &str {
        self.values.get(key).map(String::as_str).unwrap_or("[missing translation]")
    }

    fn blackchpok_same_keys(&self, reference: &Self) -> bool {
        self.values.keys().eq(reference.values.keys())
    }
}

pub(crate) struct BlackChpokLanguages {
    packs: BTreeMap<String, Arc<BlackChpokLanguage>>,
    rejected: usize,
}

impl BlackChpokLanguages {
    pub(crate) fn blackchpok_bundled() -> Self {
        let english = BlackChpokLanguage::blackchpok_parse(BLACKCHPOK_ENGLISH)
            .expect("Invalid bundled English map");
        let ukrainian = BlackChpokLanguage::blackchpok_parse(BLACKCHPOK_UKRAINIAN)
            .expect("Invalid bundled Ukrainian map");
        assert!(english.blackchpok_same_keys(&ukrainian), "Bundled language keys differ");
        Self {
            packs: BTreeMap::from([
                ("en".to_owned(), Arc::new(english)),
                ("uk".to_owned(), Arc::new(ukrainian)),
            ]),
            rejected: 0,
        }
    }

    pub(crate) fn blackchpok_load() -> Self {
        let mut registry = Self::blackchpok_bundled();
        if let Some(root) = blackchpok_language_root() {
            registry.blackchpok_load_directory(&root);
        }
        registry
    }

    pub(crate) fn blackchpok_current(&self, code: &str) -> Arc<BlackChpokLanguage> {
        self.packs.get(code).unwrap_or(&self.packs["en"]).clone()
    }

    pub(crate) fn blackchpok_choices(&self) -> Vec<(String, String)> {
        self.packs.iter().map(|(code, map)| {
            (code.clone(), map.blackchpok_text("blackchpok_meta_name").to_owned())
        }).collect()
    }

    pub(crate) fn blackchpok_rejected(&self) -> usize { self.rejected }

    // BLACKCHPOK_AI: BOUNDARY=LOCAL_UNTRUSTED_TEXT; do not execute language content.
    fn blackchpok_load_directory(&mut self, root: &Path) {
        let Ok(entries) = fs::read_dir(root) else { return; };
        let reference = self.blackchpok_current("en");
        // Bound discovery work as well as the number and size of accepted maps.
        for entry in entries.take(BLACKCHPOK_MAX_PACKS) {
            let Ok(entry) = entry else { self.rejected += 1; continue; };
            let Ok(kind) = entry.file_type() else { self.rejected += 1; continue; };
            if !kind.is_dir() || kind.is_symlink() { continue; }
            let Ok(code) = entry.file_name().into_string() else { self.rejected += 1; continue; };
            if !blackchpok_valid_code(&code) { self.rejected += 1; continue; }
            let path = entry.path().join(BLACKCHPOK_MAP_NAME);
            match blackchpok_read_map(&path) {
                Ok(pack) if pack.blackchpok_same_keys(&reference) => {
                    self.packs.insert(code, Arc::new(pack));
                }
                _ => self.rejected += 1,
            }
        }
    }
}

pub(crate) fn blackchpok_valid_code(code: &str) -> bool {
    // Lowercase language folder codes, with optional region subtags.
    let mut parts = code.split('-');
    let first = parts.next().unwrap_or_default();
    (2..=3).contains(&first.len()) && first.bytes().all(|b| b.is_ascii_lowercase())
        && code.len() <= 24
        && parts.all(|part| (2..=8).contains(&part.len())
            && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn blackchpok_language_root() -> Option<PathBuf> {
    let installed = std::env::current_exe().ok()?.parent()?.join("languages");
    if installed.is_dir() { return Some(installed); }
    // Development only: cargo run uses the source-tree maps.
    #[cfg(debug_assertions)]
    {
        let development = Path::new(env!("CARGO_MANIFEST_DIR")).join("languages");
        if development.is_dir() { return Some(development); }
    }
    None
}

fn blackchpok_read_map(path: &Path) -> io::Result<BlackChpokLanguage> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink()
        || metadata.len() > BLACKCHPOK_MAX_BYTES as u64 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid language file"));
    }
    let mut source = String::new();
    File::open(path)?.take((BLACKCHPOK_MAX_BYTES + 1) as u64).read_to_string(&mut source)?;
    BlackChpokLanguage::blackchpok_parse(&source)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_bundled_languages_match() {
        let registry = BlackChpokLanguages::blackchpok_bundled();
        assert_eq!(registry.blackchpok_choices().len(), 2);
        assert_eq!(registry.blackchpok_current("uk").blackchpok_text("blackchpok_panel_files"), "Файли");
        assert_eq!(registry.blackchpok_current("it").blackchpok_text("blackchpok_panel_files"), "Files");
    }
    #[test]
    fn blackchpok_reject_invalid_maps() {
        for invalid in ["bad=x", "blackchpok_x=", "blackchpok_x=a\nblackchpok_x=b", "blackchpok_x",
            "blackchpok_x=a\u{0000}b"] {
            assert!(BlackChpokLanguage::blackchpok_parse(invalid).is_err());
        }
        assert!(BlackChpokLanguage::blackchpok_parse(&"a".repeat(BLACKCHPOK_MAX_BYTES + 1)).is_err());
        assert!(!blackchpok_valid_code("../it"));
        assert!(blackchpok_valid_code("it"));
        assert!(blackchpok_valid_code("pt-br"));
    }
    #[test]
    fn blackchpok_utf8_bom_and_equals() {
        let map = BlackChpokLanguage::blackchpok_parse("\u{feff}# map\r\nblackchpok_x=Привіт=world\r\n").unwrap();
        assert_eq!(map.blackchpok_text("blackchpok_x"), "Привіт=world");
        assert!(!map.blackchpok_same_keys(&BlackChpokLanguages::blackchpok_bundled().blackchpok_current("en")));
    }
}

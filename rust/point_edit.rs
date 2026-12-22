//! Legacy source-path adapter for BlackChpok Exact Edit.
//! Canonical implementation: blackchpok_exact_edit.rs. Do not duplicate it here.
#![forbid(unsafe_code)]
#[path = "blackchpok_exact_edit.rs"]
mod blackchpok_exact_edit;
pub use self::blackchpok_exact_edit::*;

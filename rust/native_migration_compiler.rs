//! Legacy source-path adapter. Canonical implementation: blackchpok_verification_compiler.rs.
#![forbid(unsafe_code)]
#[path = "blackchpok_verification_compiler.rs"]
mod blackchpok_verification_compiler;
pub use self::blackchpok_verification_compiler::*;

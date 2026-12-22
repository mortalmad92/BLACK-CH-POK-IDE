//! Legacy source-path adapter. Canonical implementation: blackchpok_context_policy.rs.
#![forbid(unsafe_code)]
#[path = "blackchpok_context_policy.rs"]
mod blackchpok_context_policy;
pub use self::blackchpok_context_policy::*;

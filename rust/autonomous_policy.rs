//! Legacy source-path adapter. Canonical implementation: blackchpok_autonomous_policy.rs.
#![forbid(unsafe_code)]
#[path = "blackchpok_autonomous_policy.rs"]
mod blackchpok_autonomous_policy;
pub use self::blackchpok_autonomous_policy::*;

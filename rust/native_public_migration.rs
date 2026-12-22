//! Legacy source-path adapter. Canonical implementation: blackchpok_public_migration.rs.
#![forbid(unsafe_code)]
#[path = "blackchpok_public_migration.rs"]
mod blackchpok_public_migration;
pub use self::blackchpok_public_migration::*;

//! Legacy source-path adapter. Canonical implementation: blackchpok_migration_drafts.rs.
#![forbid(unsafe_code)]
#[path = "blackchpok_migration_drafts.rs"]
mod blackchpok_migration_drafts;
pub use self::blackchpok_migration_drafts::*;

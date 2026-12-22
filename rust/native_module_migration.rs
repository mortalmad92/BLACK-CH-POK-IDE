//! Legacy source-path adapter. Canonical implementation: blackchpok_rust_migration_plan.rs.
#![forbid(unsafe_code)]
#[path = "blackchpok_rust_migration_plan.rs"]
mod blackchpok_rust_migration_plan;
pub use self::blackchpok_rust_migration_plan::*;

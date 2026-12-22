//! Legacy source-path adapter. Canonical implementation: blackchpok_agent_knowledge.rs.
#![forbid(unsafe_code)]
#[path = "blackchpok_agent_knowledge.rs"]
mod blackchpok_agent_knowledge;
pub use self::blackchpok_agent_knowledge::*;

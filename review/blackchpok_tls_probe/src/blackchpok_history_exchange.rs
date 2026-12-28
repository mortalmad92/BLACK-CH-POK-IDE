//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HISTORY-REVIEW-ADAPTER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: reuse the native review history codec without duplicating its implementation.
//! BOUNDARY: isolated TLS review, no live activation.
//! HANDOFF: docs/blackchpok_handoff.md
#[path = "../../../crypto/src/blackchpok_history_exchange.rs"]
mod blackchpok_shared_history;
pub(crate) use blackchpok_shared_history::{BlackChpokHistoryRequest,BlackChpokHistorySync};

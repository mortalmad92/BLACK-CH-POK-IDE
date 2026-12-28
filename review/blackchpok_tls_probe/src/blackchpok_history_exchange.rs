//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HISTORY-REVIEW-ADAPTER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: reuse the native review history codec without duplicating its implementation.
//! BOUNDARY: isolated TLS review, no live activation.
//! HANDOFF: docs/blackchpok_handoff.md
pub(crate) use blackchpok_crypto::blackchpok_history_exchange::{BlackChpokHistoryRequest,BlackChpokHistorySync,BlackChpokRetainedRole};

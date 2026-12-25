//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PHASE-TRANSPORT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded nonblocking receive adapter for authenticated vote streams.
//! INVARIANT: unique host handles, one bounded read per readiness event,
//! fixed-size frame admission before body reads, absolute partial-frame deadlines.
//! BOUNDARY: trusted nonblocking authenticated plaintext reader; no TLS,
//! handshake, listening, dialing, outbound sending or production networking.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{collections::BTreeMap, io::{self, Read}, time::Instant};
use blackchpok_chain_core::blackchpok_adaptive_shield::{
    BlackChpokShieldLimits, BlackChpokShieldSession,
};
use crate::blackchpok_consensus_phases::{
    BlackChpokPhaseInbox, BlackChpokPhaseObservation, BlackChpokPhaseStreamIngress,
    BlackChpokPhaseStreamError, BlackChpokPhaseStreamProgress,
    BLACKCHPOK_PHASE_FRAME_BYTES, BLACKCHPOK_PHASE_STREAM_MAX_PENDING,
};

const BLACKCHPOK_TRANSPORT_READ_BYTES: usize = 1024;
pub const BLACKCHPOK_TRANSPORT_MAX_SESSIONS: usize = BLACKCHPOK_PHASE_STREAM_MAX_PENDING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokTransportError {
    InvalidLimits,
    Capacity,
    HandleExhausted,
    Clock,
    UnknownSession,
    Ingress(BlackChpokPhaseStreamError),
    Io(io::ErrorKind),
    ReaderContract,
    Truncated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokTransportProgress {
    Idle,
    Pending { remaining: usize },
    Complete(BlackChpokPhaseObservation),
    Closed,
}

struct BlackChpokTransportSession<R> {
    reader: R,
    remaining: usize,
}

/// Owns only already established, independently authenticated, nonblocking
/// receive channels. R is a trusted host adapter, not an authentication
/// proof: do not pass raw Internet sockets here. It must return WouldBlock
/// promptly when no decrypted bytes are available, bound its own buffers,
/// and close its connection on drop. EOF means definitive stream closure.
/// Session handles are local non-secret identifiers, never wire identities.
/// The host event loop must service readiness and expiry fairly, and close
/// any other copies of a channel when this owner drops it.
pub struct BlackChpokPhaseTransport<R> {
    lane: BlackChpokPhaseStreamIngress,
    sessions: BTreeMap<BlackChpokShieldSession, BlackChpokTransportSession<R>>,
    limit: usize,
    next_id: u64,
    origin: Instant,
}

impl<R: Read> BlackChpokPhaseTransport<R> {
    pub fn blackchpok_new(limits: BlackChpokShieldLimits, timeout_ms: u64)
        -> Result<Self, BlackChpokTransportError> {
        use BlackChpokTransportError as E;
        let limit = limits.sessions as usize;
        if limit == 0 || limit > BLACKCHPOK_TRANSPORT_MAX_SESSIONS { return Err(E::InvalidLimits); }
        let lane = BlackChpokPhaseStreamIngress::blackchpok_new(limits, limit, timeout_ms, 0)
            .map_err(E::Ingress)?;
        Ok(Self { lane, sessions: BTreeMap::new(), limit, next_id: 1, origin: Instant::now() })
    }

    fn blackchpok_now(&self) -> Result<u64, BlackChpokTransportError> {
        let elapsed = Instant::now().checked_duration_since(self.origin)
            .ok_or(BlackChpokTransportError::Clock)?;
        u64::try_from(elapsed.as_millis()).map_err(|_| BlackChpokTransportError::Clock)
    }

    /// Only trusted post-authentication lifecycle code may attach a channel.
    /// No caller-supplied session ID; never recycle handles within an owner.
    pub fn blackchpok_attach_authenticated(&mut self, reader: R)
        -> Result<BlackChpokShieldSession, BlackChpokTransportError> {
        use BlackChpokTransportError as E;
        if self.sessions.len() >= self.limit { return Err(E::Capacity); }
        let next = self.next_id.checked_add(1).ok_or(E::HandleExhausted)?;
        let mut session = [0;32];
        session[..8].copy_from_slice(&self.next_id.to_be_bytes());
        let now = self.blackchpok_now()?;
        self.lane.blackchpok_register(session, now).map_err(E::Ingress)?;
        self.next_id = next;
        self.sessions.insert(session, BlackChpokTransportSession { reader, remaining: 0 });
        Ok(session)
    }

    pub fn blackchpok_close(&mut self, session: BlackChpokShieldSession) -> bool {
        self.lane.blackchpok_unregister(session);
        self.sessions.remove(&session).is_some()
    }

    pub fn blackchpok_session_count(&self) -> usize { self.sessions.len() }

    pub fn blackchpok_next_deadline(&self) -> Option<u64> {
        self.lane.blackchpok_next_deadline()
    }

    /// Milliseconds until the next partial-frame expiry, relative to this
    /// owner's monotonic clock. None means no partial frames, not a license
    /// to ignore readiness or upstream idle/handshake policy.
    pub fn blackchpok_wait_ms(&self) -> Result<Option<u64>, BlackChpokTransportError> {
        let now = self.blackchpok_now()?;
        Ok(self.blackchpok_next_deadline().map(|deadline| deadline.saturating_sub(now)))
    }

    pub fn blackchpok_expire(&mut self) -> Result<Vec<BlackChpokShieldSession>, BlackChpokTransportError> {
        let now = self.blackchpok_now()?;
        self.blackchpok_expire_at(now)
    }

    fn blackchpok_expire_at(&mut self, now: u64)
        -> Result<Vec<BlackChpokShieldSession>, BlackChpokTransportError> {
        let expired = self.lane.blackchpok_expire(now).map_err(BlackChpokTransportError::Ingress)?;
        for session in &expired { self.sessions.remove(session); }
        Ok(expired)
    }

    // Readiness callbacks close only the selected channel. Explicit expiry
    // returns every other expired handle to the event-loop owner.
    fn blackchpok_close_expired(&mut self, session: BlackChpokShieldSession, now: u64) -> bool {
        if self.lane.blackchpok_session_deadline(session).is_some_and(|deadline| now >= deadline) {
            self.blackchpok_close(session);
            true
        } else { false }
    }

    #[cfg(test)]
    pub(crate) fn blackchpok_test_expire_at(&mut self, now: u64)
        -> Result<Vec<BlackChpokShieldSession>, BlackChpokTransportError> {
        self.blackchpok_expire_at(now)
    }

    /// One readiness event, one bounded read. At a frame boundary read just
    /// one byte before charging Shield; do not spend quota on idle streams.
    /// Thereafter read no more than the admitted frame's remaining bytes.
    /// Never drain an entire connection in one callback or retry Interrupted
    /// in an unbounded loop. No length prefix is needed for this fixed lane.
    /// Poll expiry separately even without readiness. Errors on this session
    /// drop its reader and pending bytes, not the shared lane or global quota.
    pub fn blackchpok_read_ready(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
        session: BlackChpokShieldSession)
        -> Result<BlackChpokTransportProgress, BlackChpokTransportError> {
        use BlackChpokTransportError as E;
        use BlackChpokTransportProgress as P;
        let now = self.blackchpok_now()?;
        if self.blackchpok_close_expired(session, now) { return Ok(P::Closed); }
        let mut scratch = [0u8;BLACKCHPOK_TRANSPORT_READ_BYTES];
        let (remaining, limit, result) = {
            let state = self.sessions.get_mut(&session).ok_or(E::UnknownSession)?;
            let remaining = state.remaining;
            let limit = if remaining == 0 { 1 } else { remaining.min(scratch.len()) };
            (remaining, limit, state.reader.read(&mut scratch[..limit]))
        };
        // Read is required to be nonblocking, but recheck actual time after
        // it returns so a late final fragment cannot pass an old timestamp.
        let now = match self.blackchpok_now() {
            Ok(now) => now,
            Err(error) => { self.blackchpok_close(session); return Err(error); }
        };
        let count = match result {
            Ok(0) => {
                self.blackchpok_close(session);
                return if remaining == 0 { Ok(P::Closed) } else { Err(E::Truncated) };
            }
            Ok(count) if count <= limit => count,
            Ok(_) => { self.blackchpok_close(session); return Err(E::ReaderContract); }
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                return if self.blackchpok_close_expired(session, now) { Ok(P::Closed) } else { Ok(P::Idle) };
            }
            Err(error) => { self.blackchpok_close(session); return Err(E::Io(error.kind())); }
        };
        if remaining == 0 {
            if let Err(error) = self.lane.blackchpok_begin(session, BLACKCHPOK_PHASE_FRAME_BYTES, now) {
                self.blackchpok_close(session);
                return Err(E::Ingress(error));
            }
        }
        let result = self.lane.blackchpok_push(inbox, session, &scratch[..count], now);
        match result {
            Ok(BlackChpokPhaseStreamProgress::Pending { remaining }) => {
                self.sessions.get_mut(&session).ok_or(E::UnknownSession)?.remaining = remaining;
                Ok(P::Pending { remaining })
            }
            Ok(BlackChpokPhaseStreamProgress::Complete(observation)) => {
                self.sessions.get_mut(&session).ok_or(E::UnknownSession)?.remaining = 0;
                Ok(P::Complete(observation))
            }
            Err(error) => { self.blackchpok_close(session); Err(E::Ingress(error)) }
        }
    }
}

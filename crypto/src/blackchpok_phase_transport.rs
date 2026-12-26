//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-PHASE-TRANSPORT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded nonblocking bidirectional adapter for authenticated vote streams.
//! INVARIANT: unique host handles, one bounded read per readiness event,
//! fixed-size frame admission before body reads, absolute partial-frame deadlines.
//! BOUNDARY: trusted nonblocking authenticated plaintext reader; no TLS,
//! handshake, listening, dialing or production networking.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{collections::BTreeMap, io::{self, Read, Write}, time::Instant};
use blackchpok_chain_core::blackchpok_adaptive_shield::{
    BlackChpokShieldLimits, BlackChpokShieldSession,
};
use crate::blackchpok_consensus_phases::{
    blackchpok_phase_frame, BlackChpokPhaseContext, BlackChpokPhaseValue, BlackChpokPhaseIngressError,
    BlackChpokPhaseInbox, BlackChpokPhaseObservation, BlackChpokPhaseStreamIngress,
    BlackChpokPhaseStreamError, BlackChpokPhaseStreamProgress,
    BLACKCHPOK_PHASE_FRAME_BYTES, BLACKCHPOK_PHASE_STREAM_MAX_PENDING,
};

use crate::blackchpok_consensus_quorum::BlackChpokCommitVote;

const BLACKCHPOK_TRANSPORT_READ_BYTES: usize = 1024;
const BLACKCHPOK_TRANSPORT_WRITE_BYTES: usize = 1024;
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
    SendBusy,
    SendFrame(BlackChpokPhaseIngressError),
    DeadlineOverflow,
    WriterContract,
    ReadyBatchCapacity,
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
    outbound: Option<BlackChpokOutboundFrame>,
}

struct BlackChpokOutboundFrame {
    bytes: Vec<u8>,
    offset: usize,
    deadline_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokTransportSendProgress {
    Idle,
    Pending { remaining: usize },
    // Local writer accepted and flushed the frame, not remote receipt.
    Flushed,
    Closed,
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
    timeout_ms: u64,
}

impl<R: Read> BlackChpokPhaseTransport<R> {
    pub fn blackchpok_new(limits: BlackChpokShieldLimits, timeout_ms: u64)
        -> Result<Self, BlackChpokTransportError> {
        use BlackChpokTransportError as E;
        let limit = limits.sessions as usize;
        if limit == 0 || limit > BLACKCHPOK_TRANSPORT_MAX_SESSIONS { return Err(E::InvalidLimits); }
        let lane = BlackChpokPhaseStreamIngress::blackchpok_new(limits, limit, timeout_ms, 0)
            .map_err(E::Ingress)?;
        Ok(Self { lane, sessions: BTreeMap::new(), limit, next_id: 1, origin: Instant::now(), timeout_ms })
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
        self.sessions.insert(session, BlackChpokTransportSession { reader, remaining: 0, outbound: None });
        Ok(session)
    }

    pub fn blackchpok_close(&mut self, session: BlackChpokShieldSession) -> bool {
        self.lane.blackchpok_unregister(session);
        self.sessions.remove(&session).is_some()
    }

    pub fn blackchpok_session_count(&self) -> usize { self.sessions.len() }

    pub fn blackchpok_next_deadline(&self) -> Option<u64> {
        self.lane.blackchpok_next_deadline().into_iter()
            .chain(self.sessions.values().filter_map(|state| state.outbound.as_ref().map(|frame| frame.deadline_ms)))
            .min()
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
        let mut expired = self.lane.blackchpok_expire(now).map_err(BlackChpokTransportError::Ingress)?;
        for session in &expired { self.sessions.remove(session); }
        let outbound: Vec<_> = self.sessions.iter().filter_map(|(session, state)|
            state.outbound.as_ref().filter(|frame| now >= frame.deadline_ms).map(|_| *session)).collect();
        for session in outbound {
            self.blackchpok_close(session);
            expired.push(session);
        }
        expired.sort_unstable();
        Ok(expired)
    }

    // Readiness callbacks close only the selected channel. Explicit expiry
    // returns every other expired handle to the event-loop owner.
    fn blackchpok_close_expired(&mut self, session: BlackChpokShieldSession, now: u64) -> bool {
        let send_expired = self.sessions.get(&session).and_then(|state| state.outbound.as_ref())
            .is_some_and(|frame| now >= frame.deadline_ms);
        if send_expired || self.lane.blackchpok_session_deadline(session).is_some_and(|deadline| now >= deadline) {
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
        self.blackchpok_read_with_clock(inbox, session, Self::blackchpok_now)
    }

    #[cfg(test)]
    pub(crate) fn blackchpok_test_read_at(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
        session: BlackChpokShieldSession, before: u64, after: u64)
        -> Result<BlackChpokTransportProgress, BlackChpokTransportError> {
        let mut times = [before, after].into_iter();
        self.blackchpok_read_with_clock(inbox, session, |_| times.next().ok_or(BlackChpokTransportError::Clock))
    }

    fn blackchpok_read_with_clock(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
        session: BlackChpokShieldSession, mut clock: impl FnMut(&Self) -> Result<u64, BlackChpokTransportError>)
        -> Result<BlackChpokTransportProgress, BlackChpokTransportError> {
        use BlackChpokTransportError as E;
        use BlackChpokTransportProgress as P;
        let now = clock(self)?;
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
        let now = match clock(self) {
            Ok(now) => now,
            Err(error) => { self.blackchpok_close(session); return Err(error); }
        };
        // The opposite direction may have expired during this read too.
        // Do not dispatch a vote on a channel whose outbound deadline passed.
        if self.blackchpok_close_expired(session, now) { return Ok(P::Closed); }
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


// The trusted writer must be nonblocking, including flush, and bound any
// internal ciphertext/plaintext buffering. No raw Internet socket, signing
// authority, or network acknowledgement is supplied by this interface.
impl<R: Read + Write> BlackChpokPhaseTransport<R> {
    /// One queued fixed-size vote per session. Backpressure never overwrites
    /// a partially written frame. Only the trusted host queues signed votes.
    /// Queue age, not time of first successful write, defines the deadline.
    pub fn blackchpok_queue_vote(&mut self, session: BlackChpokShieldSession,
        context: &BlackChpokPhaseContext<'_>, value: BlackChpokPhaseValue, vote: &BlackChpokCommitVote)
        -> Result<(), BlackChpokTransportError> {
        use BlackChpokTransportError as E;
        let now = self.blackchpok_now()?;
        if self.blackchpok_close_expired(session, now) { return Err(E::UnknownSession); }
        let state = self.sessions.get_mut(&session).ok_or(E::UnknownSession)?;
        if state.outbound.is_some() { return Err(E::SendBusy); }
        let deadline_ms = now.checked_add(self.timeout_ms).ok_or(E::DeadlineOverflow)?;
        let bytes = blackchpok_phase_frame(context, value, vote).map_err(E::SendFrame)?;
        state.outbound = Some(BlackChpokOutboundFrame { bytes, offset: 0, deadline_ms });
        Ok(())
    }

    pub fn blackchpok_wants_write(&self, session: BlackChpokShieldSession) -> bool {
        self.sessions.get(&session).is_some_and(|state| state.outbound.is_some())
    }

    /// One bounded write OR flush per readiness callback. No unbounded
    /// retry loop. Once all plaintext is accepted, flush separately; a
    /// successful flush does not prove remote reception or acceptance.
    pub fn blackchpok_write_ready(&mut self, session: BlackChpokShieldSession)
        -> Result<BlackChpokTransportSendProgress, BlackChpokTransportError> {
        use BlackChpokTransportError as E;
        use BlackChpokTransportSendProgress as P;
        let now = self.blackchpok_now()?;
        if self.blackchpok_close_expired(session, now) { return Ok(P::Closed); }
        let (limit, result) = {
            let state = self.sessions.get_mut(&session).ok_or(E::UnknownSession)?;
            let Some(frame) = state.outbound.as_mut() else { return Ok(P::Idle); };
            let remaining = frame.bytes.len() - frame.offset;
            let limit = remaining.min(BLACKCHPOK_TRANSPORT_WRITE_BYTES);
            let result = if limit == 0 { state.reader.flush().map(|()| 0) }
                else { state.reader.write(&frame.bytes[frame.offset..frame.offset+limit]) };
            (limit, result)
        };
        let now = match self.blackchpok_now() {
            Ok(now) => now,
            Err(error) => { self.blackchpok_close(session); return Err(error); }
        };
        // Late success is uncertain: close the whole stream and never retry
        // a partial frame on this connection.
        if self.blackchpok_close_expired(session, now) { return Ok(P::Closed); }
        let count = match result {
            Ok(count) if count <= limit && (limit == 0 || count != 0) => count,
            Ok(0) => { self.blackchpok_close(session); return Err(E::Io(io::ErrorKind::WriteZero)); }
            Ok(_) => { self.blackchpok_close(session); return Err(E::WriterContract); }
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) =>
                return Ok(P::Idle),
            Err(error) => { self.blackchpok_close(session); return Err(E::Io(error.kind())); }
        };
        let state = self.sessions.get_mut(&session).ok_or(E::UnknownSession)?;
        if limit == 0 {
            state.outbound = None;
            return Ok(P::Flushed);
        }
        let frame = state.outbound.as_mut().ok_or(E::UnknownSession)?;
        frame.offset += count;
        Ok(P::Pending { remaining: frame.bytes.len() - frame.offset })
    }
}


// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-PHASE-DISPATCH; STATE=IMPLEMENTED_UNVERIFIED
// Bounded trusted readiness batch, not an OS poller or a TLS implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokTransportReady {
    pub session: BlackChpokShieldSession,
    pub readable: bool,
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokTransportEvent {
    pub session: BlackChpokShieldSession,
    pub read: Option<Result<BlackChpokTransportProgress, BlackChpokTransportError>>,
    pub write: Option<Result<BlackChpokTransportSendProgress, BlackChpokTransportError>>,
    pub closed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokTransportBatch {
    pub expired: Vec<BlackChpokShieldSession>,
    pub events: Vec<BlackChpokTransportEvent>,
}

/// A batch-level failure does not roll back a vote already accepted by the
/// inbox or bytes already accepted by the local writer. The owner must
/// terminate the affected transport on a fatal clock/expiry error, preserve
/// known progress and never infer remote receipt or retry the batch blindly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackChpokTransportBatchFailure {
    pub cause: BlackChpokTransportError,
    pub batch: BlackChpokTransportBatch,
}

impl<R: Read + Write> BlackChpokPhaseTransport<R> {
    /// Service one bounded snapshot of readiness. The trusted OS/backend
    /// adapter supplies at most one entry per direction per live channel,
    /// coalescing larger event sets before calling. Duplicate entries
    /// within this bound are merged; stale local handles are ignored.
    /// A read that closes a channel prevents any subsequent write on it.
    /// No internal spin, socket registration or automatic quorum action.
    /// The caller must reschedule channels with remaining work, including
    /// backend-buffered plaintext, rather than rely on edge-only readiness.
    pub fn blackchpok_service_ready(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
        ready: &[BlackChpokTransportReady])
        -> Result<BlackChpokTransportBatch, BlackChpokTransportBatchFailure> {
        self.blackchpok_service_ready_with_expiry(inbox, ready, Self::blackchpok_expire)
    }

    #[cfg(test)]
    pub(crate) fn blackchpok_test_service_ready_with_expiry(&mut self,
        inbox: &mut BlackChpokPhaseInbox<'_>, ready: &[BlackChpokTransportReady],
        expire: impl FnMut(&mut Self) -> Result<Vec<BlackChpokShieldSession>, BlackChpokTransportError>)
        -> Result<BlackChpokTransportBatch, BlackChpokTransportBatchFailure> {
        self.blackchpok_service_ready_with_expiry(inbox, ready, expire)
    }

    fn blackchpok_service_ready_with_expiry(&mut self, inbox: &mut BlackChpokPhaseInbox<'_>,
        ready: &[BlackChpokTransportReady],
        mut expire: impl FnMut(&mut Self) -> Result<Vec<BlackChpokShieldSession>, BlackChpokTransportError>)
        -> Result<BlackChpokTransportBatch, BlackChpokTransportBatchFailure> {
        use BlackChpokTransportError as E;
        let mut batch = BlackChpokTransportBatch { expired: Vec::new(), events: Vec::new() };
        if ready.len() > 2 * BLACKCHPOK_TRANSPORT_MAX_SESSIONS {
            return Err(BlackChpokTransportBatchFailure { cause: E::ReadyBatchCapacity, batch });
        }
        // Expiry runs even on an empty readiness snapshot. Before dispatch,
        // a failure has no known read/write progress to report.
        batch.expired = match expire(self) {
            Ok(expired) => expired,
            Err(cause) => return Err(BlackChpokTransportBatchFailure { cause, batch }),
        };
        let mut pending = BTreeMap::<BlackChpokShieldSession, (bool, bool)>::new();
        for event in ready {
            if !self.sessions.contains_key(&event.session) || !(event.readable || event.writable) {
                continue;
            }
            let flags = pending.entry(event.session).or_insert((false, false));
            flags.0 |= event.readable;
            flags.1 |= event.writable;
        }
        batch.events.reserve(pending.len());
        for (session, (readable, writable)) in pending {
            // At most one bounded read and one bounded write/flush per
            // live session. A failed channel cannot abort its peers.
            let read = if readable { Some(self.blackchpok_read_ready(inbox, session)) } else { None };
            let write = if writable && self.sessions.contains_key(&session) {
                Some(self.blackchpok_write_ready(session))
            } else { None };
            batch.events.push(BlackChpokTransportEvent { session, read, write,
                closed: !self.sessions.contains_key(&session) });
        }
        // Other sessions may have expired while this batch was serviced.
        // Include their handles once; do not hide event-local closures.
        let final_expiry = expire(self);
        let failure = match final_expiry {
            Ok(expired) => { batch.expired.extend(expired); None }
            Err(cause) => Some(cause),
        };
        batch.expired.sort_unstable();
        batch.expired.dedup();
        for event in &mut batch.events {
            event.closed = !self.sessions.contains_key(&event.session);
        }
        match failure {
            Some(cause) => Err(BlackChpokTransportBatchFailure { cause, batch }),
            None => Ok(batch),
        }
    }
}

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ADAPTIVE-SHIELD; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: local, bounded, dependency-free ingress protection.
//! INVARIANT: no economic or consensus authority; no per-packet identity allocation.
//! BOUNDARY: session registration and monotonic time belong to trusted host transport.
//! HANDOFF: docs/blackchpok_handoff.md

use std::collections::BTreeMap;

pub type BlackChpokShieldSession = [u8; 32];
pub const BLACKCHPOK_SHIELD_MAX_SESSIONS: u32 = 4096;
pub const BLACKCHPOK_SHIELD_MAX_FRAME: usize = 65_536;
const BLACKCHPOK_CREDIT_PER_REQUEST: u128 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokShieldLimits {
    pub sessions: u32,
    pub frame_bytes: usize,
    pub global_burst: u32,
    pub session_burst: u32,
    pub faults: u32,
    pub fault_window_ms: u64,
    pub cooldown_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokShieldError {
    InvalidLimits,
    InvalidSession,
    DuplicateSession,
    Capacity,
    UnknownSession,
    ClockRegressed,
    CoolingDown,
    SessionRate,
    GlobalRate,
    InvalidFrameSize,
}

struct BlackChpokBucket {
    credit: u128,
    burst: u32,
    last_ms: u64,
}

impl BlackChpokBucket {
    fn blackchpok_new(burst: u32, now_ms: u64) -> Self {
        Self { credit: u128::from(burst) * BLACKCHPOK_CREDIT_PER_REQUEST, burst, last_ms: now_ms }
    }

    // A full burst refills over one second; fractional credits are preserved.
    // The caller has already checked the monotonic clock.
    fn blackchpok_refill(&mut self, now_ms: u64) {
        let elapsed = now_ms - self.last_ms;
        let ceiling = u128::from(self.burst) * BLACKCHPOK_CREDIT_PER_REQUEST;
        self.credit = (self.credit + u128::from(elapsed) * u128::from(self.burst)).min(ceiling);
        self.last_ms = now_ms;
    }

    fn blackchpok_ready(&self) -> bool {
        self.credit >= BLACKCHPOK_CREDIT_PER_REQUEST
    }

    fn blackchpok_consume(&mut self) {
        self.credit -= BLACKCHPOK_CREDIT_PER_REQUEST;
    }
}

struct BlackChpokSessionState {
    bucket: BlackChpokBucket,
    fault_start_ms: u64,
    faults: u32,
    cooldown_until_ms: Option<u64>,
}

/// Local ingress policy for one traffic class. Reuse the same instance for
/// all untrusted transaction ingress; do not allocate per packet or per IP.
/// A separate, authenticated, capacity-reserved control lane is a future
/// transport requirement. This component does not establish peer identity.
pub struct BlackChpokAdaptiveShield {
    limits: BlackChpokShieldLimits,
    sessions: BTreeMap<BlackChpokShieldSession, BlackChpokSessionState>,
    global: BlackChpokBucket,
    last_ms: u64,
}

impl BlackChpokAdaptiveShield {
    /// Explicit evaluation limits, not consensus constants. No default that
    /// assumes a particular CPU or bandwidth. The trusted host sets budgets.
    pub fn blackchpok_new(limits: BlackChpokShieldLimits, now_ms: u64) -> Result<Self, BlackChpokShieldError> {
        use BlackChpokShieldError as E;
        if limits.sessions == 0 || limits.sessions > BLACKCHPOK_SHIELD_MAX_SESSIONS
            || limits.frame_bytes == 0 || limits.frame_bytes > BLACKCHPOK_SHIELD_MAX_FRAME
            || limits.global_burst == 0 || limits.session_burst == 0
            || limits.session_burst > limits.global_burst || limits.faults == 0
            || limits.fault_window_ms == 0 || limits.cooldown_ms == 0
            || limits.fault_window_ms > 60_000 || limits.cooldown_ms > 60_000 {
            return Err(E::InvalidLimits);
        }
        Ok(Self { limits, sessions: BTreeMap::new(),
            global: BlackChpokBucket::blackchpok_new(limits.global_burst, now_ms), last_ms: now_ms })
    }

    fn blackchpok_clock(&mut self, now_ms: u64) -> Result<(), BlackChpokShieldError> {
        if now_ms < self.last_ms {
            return Err(BlackChpokShieldError::ClockRegressed);
        }
        self.last_ms = now_ms;
        Ok(())
    }

    /// Host-only lifecycle operation after independently authenticated
    /// transport setup. Session IDs are opaque, unique local handles, not
    /// packet-supplied account IDs, IP addresses or Sybil-proof identities.
    pub fn blackchpok_register(&mut self, session: BlackChpokShieldSession, now_ms: u64) -> Result<(), BlackChpokShieldError> {
        use BlackChpokShieldError as E;
        self.blackchpok_clock(now_ms)?;
        if session == [0;32] { return Err(E::InvalidSession); }
        if self.sessions.contains_key(&session) { return Err(E::DuplicateSession); }
        if self.sessions.len() >= self.limits.sessions as usize { return Err(E::Capacity); }
        self.sessions.insert(session, BlackChpokSessionState {
            bucket: BlackChpokBucket::blackchpok_new(self.limits.session_burst, now_ms),
            fault_start_ms: now_ms, faults: 0, cooldown_until_ms: None,
        });
        Ok(())
    }

    /// Only the host closes its authenticated session. Reconnection never
    /// resets the shared global bucket. Cross-reconnect identity limits
    /// and handshake admission remain separate transport responsibilities.
    pub fn blackchpok_unregister(&mut self, session: BlackChpokShieldSession) -> bool {
        self.sessions.remove(&session).is_some()
    }

    pub fn blackchpok_session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Before parsing or signature verification, charge both work budgets
    /// and validate length. A host must also enforce length before reading
    /// or allocating a network body. No packet bytes are stored here.
    pub fn blackchpok_check_frame(&mut self, session: BlackChpokShieldSession, size: usize, now_ms: u64)
        -> Result<(), BlackChpokShieldError> {
        use BlackChpokShieldError as E;
        self.blackchpok_clock(now_ms)?;
        let state = self.sessions.get_mut(&session).ok_or(E::UnknownSession)?;
        if let Some(until) = state.cooldown_until_ms {
            if now_ms < until || until == u64::MAX { return Err(E::CoolingDown); }
            state.cooldown_until_ms = None;
            state.faults = 0;
            state.fault_start_ms = now_ms;
        }
        state.bucket.blackchpok_refill(now_ms);
        if !state.bucket.blackchpok_ready() { return Err(E::SessionRate); }
        self.global.blackchpok_refill(now_ms);
        if !self.global.blackchpok_ready() { return Err(E::GlobalRate); }
        state.bucket.blackchpok_consume();
        self.global.blackchpok_consume();
        if size == 0 || size > self.limits.frame_bytes {
            self.blackchpok_record_fault(session, now_ms);
            return Err(E::InvalidFrameSize);
        }
        Ok(())
    }

    /// Internal synchronous feedback only, immediately after a charged
    /// request at the same trusted monotonic time. Never report errors
    /// against the actor named in untrusted bytes; use the actual session.
    /// Cooling-down requests do not extend the cooldown. No permanent ban.
    pub(crate) fn blackchpok_record_fault(&mut self, session: BlackChpokShieldSession, now_ms: u64) {
        let Some(state) = self.sessions.get_mut(&session) else { return; };
        if now_ms != self.last_ms || state.cooldown_until_ms.is_some() { return; }
        if now_ms.saturating_sub(state.fault_start_ms) >= self.limits.fault_window_ms {
            state.faults = 0;
            state.fault_start_ms = now_ms;
        }
        state.faults = state.faults.saturating_add(1);
        if state.faults >= self.limits.faults {
            // At clock exhaustion, fail closed rather than wrap the deadline.
            state.cooldown_until_ms = Some(now_ms.saturating_add(self.limits.cooldown_ms));
        }
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use BlackChpokShieldError as E;
    const BLACKCHPOK_A: BlackChpokShieldSession = [1;32];
    const BLACKCHPOK_B: BlackChpokShieldSession = [2;32];
    const BLACKCHPOK_C: BlackChpokShieldSession = [3;32];

    fn blackchpok_limits() -> BlackChpokShieldLimits {
        BlackChpokShieldLimits { sessions: 2, frame_bytes: 4096, global_burst: 4,
            session_burst: 2, faults: 2, fault_window_ms: 1000, cooldown_ms: 2000 }
    }

    fn blackchpok_shield() -> BlackChpokAdaptiveShield {
        let mut shield = BlackChpokAdaptiveShield::blackchpok_new(blackchpok_limits(), 0).unwrap();
        shield.blackchpok_register(BLACKCHPOK_A, 0).unwrap();
        shield.blackchpok_register(BLACKCHPOK_B, 0).unwrap();
        shield
    }

    #[test]
    fn blackchpok_invalid_limits_and_sessions() {
        let limits = blackchpok_limits();
        for bad in [
            BlackChpokShieldLimits { sessions: 4097, ..limits },
            BlackChpokShieldLimits { frame_bytes: 0, ..limits },
            BlackChpokShieldLimits { frame_bytes: 65537, ..limits },
            BlackChpokShieldLimits { session_burst: 5, ..limits },
            BlackChpokShieldLimits { cooldown_ms: 60001, ..limits },
        ] {
            assert!(matches!(BlackChpokAdaptiveShield::blackchpok_new(bad, 0), Err(E::InvalidLimits)));
        }
        let mut shield = blackchpok_shield();
        assert_eq!(shield.blackchpok_register([0;32], 0), Err(E::InvalidSession));
        assert_eq!(shield.blackchpok_register(BLACKCHPOK_A, 0), Err(E::DuplicateSession));
        assert_eq!(shield.blackchpok_register(BLACKCHPOK_C, 0), Err(E::Capacity));
        assert_eq!(shield.blackchpok_session_count(), 2);
    }

    #[test]
    fn blackchpok_session_and_global_budgets() {
        let mut shield = blackchpok_shield();
        for _ in 0..2 { assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 0), Ok(())); }
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 0), Err(E::SessionRate));
        for _ in 0..2 { assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_B, 1, 0), Ok(())); }
        assert!(shield.blackchpok_unregister(BLACKCHPOK_B));
        shield.blackchpok_register(BLACKCHPOK_C, 0).unwrap();
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_C, 1, 0), Err(E::GlobalRate));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_C, 1, 249), Err(E::GlobalRate));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_C, 1, 250), Ok(()));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 499), Err(E::SessionRate));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 500), Ok(()));
    }

    #[test]
    fn blackchpok_bad_frames_cool_only_actual_session() {
        let mut shield = blackchpok_shield();
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 0, 0), Err(E::InvalidFrameSize));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 4097, 0), Err(E::InvalidFrameSize));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 1999), Err(E::CoolingDown));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_B, 4096, 1999), Ok(()));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 2000), Ok(()));
    }

    #[test]
    fn blackchpok_fault_window_expires() {
        let mut shield = blackchpok_shield();
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 0, 0), Err(E::InvalidFrameSize));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 0, 1000), Err(E::InvalidFrameSize));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 1000), Ok(()));
    }

    #[test]
    fn blackchpok_unregistered_flood_does_not_allocate() {
        let mut shield = blackchpok_shield();
        for i in 3u32..100_003 {
            let mut id = [0;32];
            id[..4].copy_from_slice(&i.to_be_bytes());
            assert_eq!(shield.blackchpok_check_frame(id, usize::MAX, 0), Err(E::UnknownSession));
        }
        assert_eq!(shield.blackchpok_session_count(), 2);
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 0), Ok(()));
    }

    #[test]
    fn blackchpok_clock_regression_and_large_elapsed_time() {
        let mut shield = blackchpok_shield();
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 1), Ok(()));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, 0), Err(E::ClockRegressed));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, u64::MAX), Ok(()));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, u64::MAX), Ok(()));
        assert_eq!(shield.blackchpok_check_frame(BLACKCHPOK_A, 1, u64::MAX), Err(E::SessionRate));
    }
}

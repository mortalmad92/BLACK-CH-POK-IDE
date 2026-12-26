//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DISCOVERY-HINT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: scoped expiring signed role hints and bounded RAM-only routing view.
//! INVARIANT: independent raw-key pin; no IP, wallet, signer or consensus authority.
//! BOUNDARY: trusted local clock and provisioner; no endpoint discovery or dial API.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use aws_lc_rs::digest::{digest, SHA384};
use crate::{blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES};

const BLACKCHPOK_DISCOVERY_DOMAIN: &[u8] = b"BLACKCHPOK:DISCOVERY:HINT:v1\0";
const BLACKCHPOK_DISCOVERY_PEER_DOMAIN: &[u8] = b"BLACKCHPOK:DISCOVERY:PEER:v1\0";
pub const BLACKCHPOK_DISCOVERY_TTL: u64 = 120;
pub const BLACKCHPOK_DISCOVERY_CAPACITY: usize = 64;
pub const BLACKCHPOK_DISCOVERY_ATTEMPTS: usize = 64;
pub const BLACKCHPOK_DISCOVERY_WINDOW: u64 = 60;
pub const BLACKCHPOK_DISCOVERY_MESSAGE_BYTES: usize = BLACKCHPOK_DISCOVERY_DOMAIN.len() + 48 + 48 + 1 + 8;
pub const BLACKCHPOK_DISCOVERY_WIRE_BYTES: usize = BLACKCHPOK_DISCOVERY_MESSAGE_BYTES + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokDiscoveryError { Layout, Scope, Authority, Signature, Clock, Expired, Replay, Capacity, Budget }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokDiscoveryRole { Chain, LightNode, Ide }

impl BlackChpokDiscoveryRole {
    fn blackchpok_code(self) -> u8 {
        match self { Self::Chain => 1, Self::LightNode => 2, Self::Ide => 3 }
    }
    fn blackchpok_decode(code: u8) -> Result<Self, BlackChpokDiscoveryError> {
        match code {
            1 => Ok(Self::Chain), 2 => Ok(Self::LightNode), 3 => Ok(Self::Ide),
            _ => Err(BlackChpokDiscoveryError::Layout),
        }
    }
}

fn blackchpok_peer_id(network: &[u8;48], pin: &[u8;48]) -> [u8;48] {
    let mut bytes = Vec::with_capacity(BLACKCHPOK_DISCOVERY_PEER_DOMAIN.len() + 96);
    bytes.extend_from_slice(BLACKCHPOK_DISCOVERY_PEER_DOMAIN);
    bytes.extend_from_slice(network);
    bytes.extend_from_slice(pin);
    digest(&SHA384, &bytes).as_ref().try_into().expect("SHA-384 length")
}

/// Canonical signing bytes only. Caller uses a separately authorized
/// discovery key, never a wallet, validator, TLS or Explorer key.
/// The scoped identifier is not a person, socket address or dial permission.
pub fn blackchpok_discovery_message(network: [u8;48], pin: [u8;48],
    role: BlackChpokDiscoveryRole, issued: u64) -> Result<Vec<u8>, BlackChpokDiscoveryError> {
    use BlackChpokDiscoveryError as E;
    if network == [0;48] || pin == [0;48] { return Err(E::Scope); }
    issued.checked_add(BLACKCHPOK_DISCOVERY_TTL).ok_or(E::Clock)?;
    let mut bytes = Vec::with_capacity(BLACKCHPOK_DISCOVERY_MESSAGE_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_DISCOVERY_DOMAIN);
    bytes.extend_from_slice(&network);
    bytes.extend_from_slice(&blackchpok_peer_id(&network, &pin));
    bytes.push(role.blackchpok_code());
    bytes.extend_from_slice(&issued.to_be_bytes());
    Ok(bytes)
}

/// Public read-only hint after authentication. Does not prove reachability,
/// operator identity, privacy mode, freshness of the chain or dial authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokDiscoveryHint {
    pub peer: [u8;48],
    pub role: BlackChpokDiscoveryRole,
    pub issued: u64,
    pub expires: u64,
}

/// One table per independently configured network/profile. Memory only.
/// Caller supplies a trusted nondecreasing local time in seconds, never
/// a peer timestamp as the clock. A backwards clock fails closed.
/// The global work window limits signature attempts, including failures;
/// it is not a fairness or Sybil-resistance guarantee.
pub struct BlackChpokDiscoveryTable {
    network: [u8;48],
    limit: usize,
    now: u64,
    window: u64,
    attempts: usize,
    hints: BTreeMap<[u8;48], BlackChpokDiscoveryHint>,
}
impl BlackChpokDiscoveryTable {
    pub fn blackchpok_new(network: [u8;48], limit: usize, now: u64) -> Result<Self, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if network == [0;48] { return Err(E::Scope); }
        if limit == 0 || limit > BLACKCHPOK_DISCOVERY_CAPACITY { return Err(E::Capacity); }
        Ok(Self { network, limit, now, window: now, attempts: 0, hints: BTreeMap::new() })
    }

    fn blackchpok_advance(&mut self, now: u64) -> Result<(), BlackChpokDiscoveryError> {
        if now < self.now { return Err(BlackChpokDiscoveryError::Clock); }
        self.now = now;
        if now - self.window >= BLACKCHPOK_DISCOVERY_WINDOW {
            self.window = now;
            self.attempts = 0;
        }
        self.hints.retain(|_, hint| hint.expires > now);
        Ok(())
    }

    /// expected_pin is supplied by the independent local trust boundary,
    /// never extracted from the hint or accepted from the same untrusted source.
    /// Each active identity occupies one slot; no attacker-driven eviction.
    pub fn blackchpok_admit(&mut self, now: u64, expected_pin: [u8;48],
        public: &[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES], wire: &[u8])
        -> Result<BlackChpokDiscoveryHint, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        self.blackchpok_advance(now)?;
        if self.attempts >= BLACKCHPOK_DISCOVERY_ATTEMPTS { return Err(E::Budget); }
        self.attempts += 1;
        if wire.len() != BLACKCHPOK_DISCOVERY_WIRE_BYTES || !wire.starts_with(BLACKCHPOK_DISCOVERY_DOMAIN) {
            return Err(E::Layout);
        }
        let offset = BLACKCHPOK_DISCOVERY_DOMAIN.len();
        if wire[offset..offset+48] != self.network { return Err(E::Scope); }
        if expected_pin == [0;48] || digest(&SHA384, public).as_ref() != expected_pin.as_slice() {
            return Err(E::Authority);
        }
        let peer = blackchpok_peer_id(&self.network, &expected_pin);
        if wire[offset+48..offset+96] != peer { return Err(E::Authority); }
        let role = BlackChpokDiscoveryRole::blackchpok_decode(wire[offset+96])?;
        let issued = u64::from_be_bytes(wire[offset+97..BLACKCHPOK_DISCOVERY_MESSAGE_BYTES]
            .try_into().map_err(|_| E::Layout)?);
        let expires = issued.checked_add(BLACKCHPOK_DISCOVERY_TTL).ok_or(E::Clock)?;
        if issued > now || expires <= now { return Err(E::Expired); }
        if let Some(previous) = self.hints.get(&peer) {
            if issued <= previous.issued { return Err(E::Replay); }
            // Role changes require independent reprovisioning, not an update
            // from a peer hint while this identity remains in the table.
            if role != previous.role { return Err(E::Scope); }
        } else if self.hints.len() >= self.limit {
            return Err(E::Capacity);
        }
        let signature = wire[BLACKCHPOK_DISCOVERY_MESSAGE_BYTES..].try_into().map_err(|_| E::Layout)?;
        blackchpok_verify_mldsa65(public, &wire[..BLACKCHPOK_DISCOVERY_MESSAGE_BYTES], signature)
            .map_err(|_| E::Signature)?;
        let hint = BlackChpokDiscoveryHint { peer, role, issued, expires };
        self.hints.insert(peer, hint);
        Ok(hint)
    }

    /// Return only unexpired verified hints of the requested role.
    /// These are candidates for a separately authorized authenticated lookup,
    /// never an endpoint list. No I/O, storage, global census or automatic dial.
    pub fn blackchpok_candidates(&mut self, now: u64, role: BlackChpokDiscoveryRole)
        -> Result<Vec<BlackChpokDiscoveryHint>, BlackChpokDiscoveryError> {
        self.blackchpok_advance(now)?;
        Ok(self.hints.values().filter(|hint| hint.role == role).copied().collect())
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use crate::blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign};
    use aws_lc_rs::signature::PqdsaKeyPair;
    fn blackchpok_pin(key: &PqdsaKeyPair) -> [u8;48] {
        digest(&SHA384, &blackchpok_public(key)).as_ref().try_into().unwrap()
    }
    fn blackchpok_wire(key: &PqdsaKeyPair, network: [u8;48], role: BlackChpokDiscoveryRole,
        issued: u64) -> Vec<u8> {
        let mut bytes = blackchpok_discovery_message(network, blackchpok_pin(key), role, issued).unwrap();
        let signature = blackchpok_sign(key, &bytes);
        bytes.extend_from_slice(&signature);
        bytes
    }

    #[test]
    fn blackchpok_discovery_exact_scope_pin_and_expiry() {
        use BlackChpokDiscoveryError as E;
        use BlackChpokDiscoveryRole as R;
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let pin = blackchpok_pin(&key);
        let mut table = BlackChpokDiscoveryTable::blackchpok_new([1;48], 2, 100).unwrap();
        let good = blackchpok_wire(&key, [1;48], R::Chain, 100);
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(table.blackchpok_admit(100, pin, &public, &bad), Err(E::Signature));
        assert_eq!(table.blackchpok_admit(100, [9;48], &public, &good), Err(E::Authority));
        let wrong = blackchpok_wire(&key, [2;48], R::Chain, 100);
        assert_eq!(table.blackchpok_admit(100, pin, &public, &wrong), Err(E::Scope));
        let future = blackchpok_wire(&key, [1;48], R::Chain, 101);
        assert_eq!(table.blackchpok_admit(100, pin, &public, &future), Err(E::Expired));
        let hint = table.blackchpok_admit(100, pin, &public, &good).unwrap();
        assert_ne!(hint.peer, pin);
        assert_eq!(hint.expires, 220);
        assert_eq!(table.blackchpok_admit(100, pin, &public, &good), Err(E::Replay));
        assert_eq!(table.blackchpok_candidates(100, R::Chain).unwrap(), vec![hint]);
        assert!(table.blackchpok_candidates(100, R::Ide).unwrap().is_empty());
        assert_eq!(table.blackchpok_candidates(99, R::Chain), Err(E::Clock));
        assert!(table.blackchpok_candidates(220, R::Chain).unwrap().is_empty());
        assert_eq!(table.blackchpok_admit(220, pin, &public, &good), Err(E::Expired));
        assert!(table.blackchpok_candidates(219, R::Chain).is_err());
    }

    #[test]
    fn blackchpok_discovery_bounded_admission_and_no_eviction() {
        use BlackChpokDiscoveryError as E;
        use BlackChpokDiscoveryRole as R;
        let a = blackchpok_key();
        let b = blackchpok_key();
        let mut table = BlackChpokDiscoveryTable::blackchpok_new([1;48], 1, 100).unwrap();
        let first = blackchpok_wire(&a, [1;48], R::LightNode, 100);
        let next = blackchpok_wire(&a, [1;48], R::LightNode, 101);
        let other = blackchpok_wire(&b, [1;48], R::LightNode, 101);
        let hint = table.blackchpok_admit(100, blackchpok_pin(&a), &blackchpok_public(&a), &first).unwrap();
        assert_eq!(table.blackchpok_admit(101, blackchpok_pin(&b), &blackchpok_public(&b), &other), Err(E::Capacity));
        assert_eq!(table.blackchpok_candidates(101, R::LightNode).unwrap(), vec![hint]);
        let updated = table.blackchpok_admit(101, blackchpok_pin(&a), &blackchpok_public(&a), &next).unwrap();
        assert_eq!(table.blackchpok_admit(101, blackchpok_pin(&a), &blackchpok_public(&a), &first), Err(E::Replay));
        let role_change = blackchpok_wire(&a, [1;48], R::Ide, 102);
        assert_eq!(table.blackchpok_admit(102, blackchpok_pin(&a), &blackchpok_public(&a), &role_change), Err(E::Scope));
        assert_eq!(table.blackchpok_candidates(220, R::LightNode).unwrap(), vec![updated]);
        assert!(table.blackchpok_candidates(221, R::LightNode).unwrap().is_empty());

        let mut table = BlackChpokDiscoveryTable::blackchpok_new([1;48], 1, 100).unwrap();
        for _ in 0..BLACKCHPOK_DISCOVERY_ATTEMPTS {
            assert_eq!(table.blackchpok_admit(100, blackchpok_pin(&a), &blackchpok_public(&a), &[]), Err(E::Layout));
        }
        assert_eq!(table.blackchpok_admit(159, blackchpok_pin(&a), &blackchpok_public(&a), &first), Err(E::Budget));
        assert!(table.blackchpok_admit(160, blackchpok_pin(&a), &blackchpok_public(&a), &first).is_ok());
        assert!(BlackChpokDiscoveryTable::blackchpok_new([1;48], 65, 0).is_err());
        assert!(blackchpok_discovery_message([1;48], [2;48], R::Chain, u64::MAX).is_err());
    }
}

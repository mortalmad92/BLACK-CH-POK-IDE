//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-MESH-DISCLOSURE-STORE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: consume an exact signed disclosure attempt before any outbound bytes.
//! INVARIANT: immutable records, consecutive attempts, unique sessions, exact independent floor.
//! BOUNDARY: trusted private host and independently retained floor; not a job/result
//! journal, confidential execution engine, hardware rollback counter or settlement authority.
//! HANDOFF: docs/blackchpok_handoff.md

use std::{collections::BTreeSet, io, path::Path};
use aws_lc_rs::digest::{Context, SHA384};
use blackchpok_chain_core::blackchpok_checkpoint_store::{
    blackchpok_read_candidate_bounded, blackchpok_store_candidate,
    BlackChpokCheckpointError, BlackChpokCheckpointSync,
};
use super::{BlackChpokStorageLease, BlackChpokRevisionError, blackchpok_candidate_count};
use crate::{
    blackchpok_verify_mldsa65, BLACKCHPOK_ML_DSA_PUBLIC_BYTES, BLACKCHPOK_ML_DSA_SIGNATURE_BYTES,
    blackchpok_code_mesh::{BlackChpokDisclosure, BlackChpokMeshError, BlackChpokMeshRequest,
        blackchpok_mesh_write_authorized},
};

const BLACKCHPOK_MAX_ATTEMPTS: u64 = 8;
const BLACKCHPOK_INITIAL_DOMAIN: &[u8] = b"BLACKCHPOK:CODE-MESH:DISCLOSURE-FLOOR:INITIAL:v1\0";
const BLACKCHPOK_LINK_DOMAIN: &[u8] = b"BLACKCHPOK:CODE-MESH:DISCLOSURE-FLOOR:LINK:v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokMeshDisclosureHead {
    pub revision: u64,
    pub digest: [u8; 48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokMeshDisclosureReceipt {
    pub head: BlackChpokMeshDisclosureHead,
    pub sync: BlackChpokCheckpointSync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokMeshDisclosureError {
    Io(io::ErrorKind),
    Directory(BlackChpokRevisionError),
    Storage(BlackChpokCheckpointError),
    Mesh(BlackChpokMeshError),
    Scope,
    FloorMismatch,
    Transition,
    Integrity,
    RetentionUncertain,
    Poisoned,
}

pub struct BlackChpokMeshDisclosureStore {
    lease: BlackChpokStorageLease,
    initial: BlackChpokMeshRequest,
    signer: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    head: BlackChpokMeshDisclosureHead,
    latest: Option<BlackChpokMeshRequest>,
    sessions: BTreeSet<[u8; 48]>,
    last_now: u64,
    poisoned: bool,
}

fn blackchpok_hash(domain: &[u8], first: &[u8], second: &[u8]) -> [u8; 48] {
    let mut context = Context::new(&SHA384);
    context.update(domain);
    context.update(first);
    context.update(second);
    let mut output = [0; 48];
    output.copy_from_slice(context.finish().as_ref());
    output
}

impl BlackChpokMeshDisclosureStore {
    /// Initial request and local consent signer come from trusted provisioning,
    /// never the directory or a peer. Zero revision requires explicit fresh-job authorization.
    pub fn blackchpok_initial(initial: BlackChpokMeshRequest,
        signer: &[u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES])
        -> Result<BlackChpokMeshDisclosureHead, BlackChpokMeshDisclosureError> {
        use BlackChpokMeshDisclosureError as E;
        if initial.attempt != 1 || signer.iter().all(|&byte| byte == 0) {
            return Err(E::Scope);
        }
        let message = initial.blackchpok_message().map_err(E::Mesh)?;
        Ok(BlackChpokMeshDisclosureHead { revision: 0,
            digest: blackchpok_hash(BLACKCHPOK_INITIAL_DOMAIN, &message, signer) })
    }

    /// Require the exact externally retained floor. Never adopt an unconfirmed
    /// suffix, select the newest local record or restore a consumed grant.
    pub fn blackchpok_open(root: &Path, initial: BlackChpokMeshRequest,
        signer: [u8; BLACKCHPOK_ML_DSA_PUBLIC_BYTES], expected: BlackChpokMeshDisclosureHead)
        -> Result<Self, BlackChpokMeshDisclosureError> {
        use BlackChpokMeshDisclosureError as E;
        if expected.revision > BLACKCHPOK_MAX_ATTEMPTS { return Err(E::FloorMismatch); }
        let head = Self::blackchpok_initial(initial, &signer)?;
        let lease = BlackChpokStorageLease::blackchpok_claim(root).map_err(|e| E::Io(e.kind()))?;
        let count = blackchpok_candidate_count(&lease.root, BLACKCHPOK_MAX_ATTEMPTS).map_err(E::Directory)?;
        if count != expected.revision { return Err(E::FloorMismatch); }
        let template = initial.blackchpok_message().map_err(E::Mesh)?;
        // Request v1 has five 48-byte fields and 28 bytes of integer fields.
        let prefix = template.len() - 268;
        let maximum = template.len() + 8 + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
        let mut store = Self { lease, initial, signer, head, latest: None,
            sessions: BTreeSet::new(), last_now: 0, poisoned: false };
        for revision in 1..=count {
            let record = blackchpok_read_candidate_bounded(&store.lease.root, revision, maximum)
                .map_err(E::Storage)?;
            if record.len() != maximum { return Err(E::Integrity); }
            let fields = &record[prefix..template.len()];
            // Only retry fields can vary; re-encode and compare every byte below.
            let request = BlackChpokMeshRequest {
                recipient: fields[96..144].try_into().map_err(|_| E::Integrity)?,
                session: fields[144..192].try_into().map_err(|_| E::Integrity)?,
                attempt: u32::from_be_bytes(fields[244..248].try_into().map_err(|_| E::Integrity)?),
                expires: u64::from_be_bytes(fields[256..264].try_into().map_err(|_| E::Integrity)?),
                ..initial
            };
            let now = u64::from_be_bytes(record[template.len()..template.len()+8]
                .try_into().map_err(|_| E::Integrity)?);
            let signature = record[template.len()+8..].try_into().map_err(|_| E::Integrity)?;
            if store.blackchpok_record(request, now, signature)? != record {
                return Err(E::Integrity);
            }
            store.blackchpok_advance(request, now, &record);
        }
        if store.head != expected { return Err(E::FloorMismatch); }
        Ok(store)
    }

    pub fn blackchpok_head(&self) -> Result<BlackChpokMeshDisclosureHead, BlackChpokMeshDisclosureError> {
        if self.poisoned { Err(BlackChpokMeshDisclosureError::Poisoned) } else { Ok(self.head) }
    }

    /// A retained attempt is consumed even when its transport outcome is
    /// unknown. This is not evidence of execution, failure or result acceptance.
    pub fn blackchpok_latest(&self) -> Result<Option<BlackChpokMeshRequest>, BlackChpokMeshDisclosureError> {
        self.blackchpok_head()?;
        Ok(self.latest)
    }

    fn blackchpok_record(&self, request: BlackChpokMeshRequest, now: u64,
        signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
        -> Result<Vec<u8>, BlackChpokMeshDisclosureError> {
        use BlackChpokMeshDisclosureError as E;
        self.blackchpok_head()?;
        if self.head.revision >= BLACKCHPOK_MAX_ATTEMPTS
            || u64::from(request.attempt) != self.head.revision + 1
            || now < self.last_now || now >= request.expires
            || self.sessions.contains(&request.session) {
            return Err(E::Transition);
        }
        match self.latest {
            None if request != self.initial => return Err(E::Scope),
            Some(previous) if now >= previous.expires || request.expires > previous.expires
                || request != (BlackChpokMeshRequest { recipient: request.recipient,
                    session: request.session, attempt: request.attempt, expires: request.expires,
                    ..previous }) => return Err(E::Transition),
            _ => (),
        }
        let mut message = request.blackchpok_message().map_err(E::Mesh)?;
        blackchpok_verify_mldsa65(&self.signer, &message, signature).map_err(|_| E::Integrity)?;
        message.extend_from_slice(&now.to_be_bytes());
        message.extend_from_slice(signature);
        Ok(message)
    }

    fn blackchpok_advance(&mut self, request: BlackChpokMeshRequest, now: u64, record: &[u8]) {
        self.head = BlackChpokMeshDisclosureHead { revision: self.head.revision + 1,
            digest: blackchpok_hash(BLACKCHPOK_LINK_DOMAIN, &self.head.digest, record) };
        self.latest = Some(request);
        self.sessions.insert(request.session);
        self.last_now = now;
    }

    /// Trusted local coordinator must independently decide whether to retry.
    /// Require a fresh exact consent gate and authenticated peer/session.
    /// Sync immutable metadata, then retain its new floor independently,
    /// before writing even one byte. No body, result, key secret or OTP on disk.
    /// On retention/write uncertainty never reuse an old grant or session.
    /// The retention callback must durably store the exact head in a separate
    /// trust/failure domain and return success only after checking that write.
    /// This API does not implement or certify that external service.
    pub fn blackchpok_send(&mut self, io: &mut impl io::Write, gate: &mut BlackChpokDisclosure,
        request: BlackChpokMeshRequest, peer: [u8; 48], session: [u8; 48], body: &[u8], now: u64,
        signature: &[u8; BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        retain: impl FnOnce(BlackChpokMeshDisclosureReceipt) -> Result<(), ()>)
        -> Result<(), BlackChpokMeshDisclosureError> {
        use BlackChpokMeshDisclosureError as E;
        let record = self.blackchpok_record(request, now, signature)?;
        gate.blackchpok_authorize(&request, peer, session, body, now, signature).map_err(E::Mesh)?;
        let sync = match blackchpok_store_candidate(&self.lease.root, self.head.revision + 1, &record) {
            Ok(sync) => sync,
            Err(error) => { self.poisoned = true; return Err(E::Storage(error)); }
        };
        self.blackchpok_advance(request, now, &record);
        if retain(BlackChpokMeshDisclosureReceipt { head: self.head, sync }).is_err() {
            self.poisoned = true;
            return Err(E::RetentionUncertain);
        }
        blackchpok_mesh_write_authorized(io, &request, body, signature).map_err(E::Mesh)
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::{fs, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};
    use aws_lc_rs::digest::digest;
    use crate::{blackchpok_code_mesh::BlackChpokClassification,
        blackchpok_tests::{blackchpok_key, blackchpok_public, blackchpok_sign}};
    static BLACKCHPOK_TEST_SEQ: AtomicUsize = AtomicUsize::new(0);
    struct BlackChpokRoot(PathBuf);
    impl BlackChpokRoot {
        fn blackchpok_new() -> Self {
            let base = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..128 {
                let n = BLACKCHPOK_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = base.join(format!("blackchpok_mesh_floor_{}_{n}", std::process::id()));
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)] {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("synthetic directory: {e}"),
                }
            }
            panic!("synthetic root exhausted");
        }
    }
    impl Drop for BlackChpokRoot {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn blackchpok_request(body: &[u8]) -> BlackChpokMeshRequest {
        BlackChpokMeshRequest { network: [1;48], job: [2;48], recipient: [3;48], session: [4;48],
            artifact: digest(&SHA384, body).as_ref().try_into().unwrap(), piece: 1, attempt: 1,
            revision: 1, expires: 20, bytes: body.len() as u32 }
    }

    #[test]
    fn blackchpok_mesh_floor_reopen_replay_and_session_reuse() {
        use BlackChpokMeshDisclosureError as E;
        let root = BlackChpokRoot::blackchpok_new();
        let body = b"synthetic fixture";
        let first = blackchpok_request(body);
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let empty = BlackChpokMeshDisclosureStore::blackchpok_initial(first, &public).unwrap();
        let mut store = BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, empty).unwrap();
        assert!(BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, empty).is_err());
        let signature = blackchpok_sign(&key, &first.blackchpok_message().unwrap());
        let mut gate = BlackChpokDisclosure::blackchpok_new(first, BlackChpokClassification::Synthetic, 1, public).unwrap();
        let mut wire = Vec::new();
        let mut retained = empty;
        store.blackchpok_send(&mut wire, &mut gate, first, first.recipient, first.session, body, 2,
            &signature, |receipt| { retained = receipt.head; Ok(()) }).unwrap();
        assert_eq!(retained.revision, 1);
        assert!(wire.ends_with(body));
        drop(store);
        assert!(BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, empty).is_err());
        let mut store = BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, retained).unwrap();
        assert_eq!(store.blackchpok_latest().unwrap(), Some(first));
        let mut gate = BlackChpokDisclosure::blackchpok_new(first, BlackChpokClassification::Synthetic, 3, public).unwrap();
        wire.clear();
        assert_eq!(store.blackchpok_send(&mut wire, &mut gate, first, first.recipient, first.session, body, 3,
            &signature, |_| panic!("replayed attempt retained")), Err(E::Transition));
        assert!(wire.is_empty());
        let second = BlackChpokMeshRequest { attempt: 2, session: [5;48], recipient: [6;48], ..first };
        let mut gate = BlackChpokDisclosure::blackchpok_new(second, BlackChpokClassification::Public, 3, public).unwrap();
        let signature = blackchpok_sign(&key, &second.blackchpok_message().unwrap());
        store.blackchpok_send(&mut wire, &mut gate, second, second.recipient, second.session, body, 3,
            &signature, |receipt| { retained = receipt.head; Ok(()) }).unwrap();
        let third = BlackChpokMeshRequest { attempt: 3, session: first.session, ..second };
        let mut gate = BlackChpokDisclosure::blackchpok_new(third, BlackChpokClassification::Public, 4, public).unwrap();
        let signature = blackchpok_sign(&key, &third.blackchpok_message().unwrap());
        wire.clear();
        assert_eq!(store.blackchpok_send(&mut wire, &mut gate, third, third.recipient, third.session, body, 4,
            &signature, |_| panic!("reused session retained")), Err(E::Transition));
        assert!(wire.is_empty());
        drop(store);
        let store = BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, retained).unwrap();
        assert_eq!(store.blackchpok_latest().unwrap(), Some(second));
        drop(store);
        let path = root.0.join("blackchpok_review_0000000000000001.bin");
        let mut bytes = fs::read(&path).unwrap();
        bytes[0] ^= 1;
        fs::write(path, bytes).unwrap();
        assert!(BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, retained).is_err());
    }

    #[test]
    fn blackchpok_mesh_floor_retention_failure_never_sends() {
        use BlackChpokMeshDisclosureError as E;
        let root = BlackChpokRoot::blackchpok_new();
        let body = b"synthetic fixture";
        let first = blackchpok_request(body);
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let empty = BlackChpokMeshDisclosureStore::blackchpok_initial(first, &public).unwrap();
        let mut store = BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, empty).unwrap();
        let signature = blackchpok_sign(&key, &first.blackchpok_message().unwrap());
        let mut gate = BlackChpokDisclosure::blackchpok_new(first, BlackChpokClassification::Public, 1, public).unwrap();
        let mut wire = Vec::new();
        assert_eq!(store.blackchpok_send(&mut wire, &mut gate, first, first.recipient, first.session,
            b"wrong", 2, &signature, |_| panic!("invalid body retained")), Err(E::Mesh(BlackChpokMeshError::Integrity)));
        assert_eq!(store.blackchpok_head().unwrap(), empty);
        assert_eq!(store.blackchpok_send(&mut wire, &mut gate, first, first.recipient, first.session,
            body, 2, &signature, |_| Err(())), Err(E::RetentionUncertain));
        assert!(wire.is_empty());
        assert_eq!(store.blackchpok_head(), Err(E::Poisoned));
        drop(store);
        assert!(BlackChpokMeshDisclosureStore::blackchpok_open(&root.0, first, public, empty).is_err());
    }
}

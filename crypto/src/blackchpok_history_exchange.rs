//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-HISTORY-EXCHANGE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded historical proof exchange on an already authenticated review channel.
//! INVARIANT: independently provisioned scope and both exact floors, no remote path,
//! mutation or trust provisioning; proof verification remains with the consumer.
//! BOUNDARY: shared supervised native review and isolated TLS adapter; not freshness authority.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use std::{io::{self, Read, Write},path::Path,ffi::OsString};
use blackchpok_crypto::blackchpok_role_process::BlackChpokRoleProcess;
use crate::{blackchpok_explorer_cache,blackchpok_review_block::BlackChpokReviewBlocks};
use blackchpok_crypto::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockStore;
use blackchpok_crypto::{
    blackchpok_public_archive::{BlackChpokPublicBundle, BlackChpokPublicObserver, BlackChpokSyncPlan, BLACKCHPOK_PUBLIC_MAX_BYTES, BLACKCHPOK_CATCHUP_MAX_BLOCKS},
    blackchpok_storage_lease::{
        blackchpok_phase_block_store::{BlackChpokPhaseArchiveFloor,BlackChpokPhaseBlockIdentity,BlackChpokPhaseScheduler,BlackChpokPhaseSignerFloor},
        blackchpok_recovery_anchor_store::{BlackChpokHistoryReceipt,BlackChpokHistoryRetention},
        blackchpok_adaptive_archive::{BlackChpokAdaptiveHead,BlackChpokPreparedHistory,BlackChpokVerifiedSegmentSource}},
    blackchpok_resource_gate::BlackChpokResourceGate,
};
#[path = "../../src/blackchpok_role_wire.rs"]
mod blackchpok_role_wire;
use blackchpok_role_wire::{blackchpok_read_frame_bounded, blackchpok_write_frame_bounded,
    BLACKCHPOK_ROLE_HEAD,BLACKCHPOK_ROLE_HISTORY,BLACKCHPOK_ROLE_EXPLORER};

const BLACKCHPOK_HISTORY_DOMAIN: &[u8] = b"BLACKCHPOK:HISTORY-REVIEW:v1\0";
const BLACKCHPOK_HISTORY_REQUEST_BYTES: usize = BLACKCHPOK_HISTORY_DOMAIN.len() + 48 + 2 * (8 + 48);
const BLACKCHPOK_HISTORY_DONE: &[u8] = b"BLACKCHPOK:HISTORY-END:v1\0";

pub fn blackchpok_hex_string(bytes: &[u8]) -> String {
    const BLACKCHPOK_HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(BLACKCHPOK_HEX[(byte >> 4) as usize] as char);
        out.push(BLACKCHPOK_HEX[(byte & 15) as usize] as char);
    }
    out
}

pub fn blackchpok_head_line(identity: BlackChpokPhaseBlockIdentity) -> String {
    format!("BLACKCHPOK_REVIEW_HEAD_V1 {} {} {} {}\n", identity.head.height,
        blackchpok_hex_string(&identity.head.block), blackchpok_hex_string(&identity.head.state),
        blackchpok_hex_string(&identity.record_digest))
}

pub fn blackchpok_history_receipt_line(
    receipt:BlackChpokHistoryReceipt,
    identity:BlackChpokPhaseBlockIdentity)->Vec<u8>{
    format!("BLACKCHPOK_HISTORY_RECEIPT_V1 {} {} {}\n{}",receipt.revision,receipt.floor.height,
        blackchpok_hex_string(&receipt.floor.record_digest),blackchpok_head_line(identity)).into_bytes()
}

/// Distinct initial admission reply: an exact prior is verified but the
/// native intent is still pending. Never treat it as a stable receipt.
pub fn blackchpok_pending_history_line(prior:BlackChpokHistoryReceipt,identity:BlackChpokPhaseBlockIdentity,
    target:BlackChpokPhaseArchiveFloor)->Vec<u8>{
    let mut bytes=format!("BLACKCHPOK_HISTORY_PENDING_V1 {} {}\n",target.height,
        blackchpok_hex_string(&target.record_digest)).into_bytes();
    bytes.extend_from_slice(&blackchpok_history_receipt_line(prior,identity));
    bytes
}



pub struct BlackChpokHistoryRequest {
    bytes: Vec<u8>,
    count: usize,
    prior: BlackChpokPhaseArchiveFloor,
    target: BlackChpokPhaseArchiveFloor,
}
impl BlackChpokHistoryRequest {
    pub fn blackchpok_new(config: [u8;48], prior: BlackChpokPhaseArchiveFloor,
        target: BlackChpokPhaseArchiveFloor) -> io::Result<Self> {
        if config==[0;48]||prior.record_digest==[0;48]||target.record_digest==[0;48]
            ||target.record_digest==prior.record_digest{return Err(io::ErrorKind::InvalidInput.into());}
        let count = target.height.checked_sub(prior.height).filter(|&n|
            n > 0 && n <= BLACKCHPOK_CATCHUP_MAX_BLOCKS as u64)
            .ok_or(io::ErrorKind::InvalidInput)? as usize;
        let mut bytes = Vec::with_capacity(BLACKCHPOK_HISTORY_REQUEST_BYTES);
        bytes.extend_from_slice(BLACKCHPOK_HISTORY_DOMAIN);
        bytes.extend_from_slice(&config);
        for floor in [prior, target] {
            bytes.extend_from_slice(&floor.height.to_be_bytes());
            bytes.extend_from_slice(&floor.record_digest);
        }
        Ok(Self { bytes, count, prior, target })
    }
    fn blackchpok_read_required(input: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
        blackchpok_read_frame_bounded(input, max)?.ok_or(io::ErrorKind::UnexpectedEof.into())
    }
    fn blackchpok_validate_bundle(bytes: &[u8]) -> io::Result<()> {
        BlackChpokPublicBundle::blackchpok_decode(bytes)
            .map(|_| ()).map_err(|_| io::ErrorKind::InvalidData.into())
    }
    /// One request per connection. The server only serves its independently
    /// configured range; the remote request cannot choose a filesystem path
    /// or authorize a different range. The callback returns actual local export.
    pub fn blackchpok_serve(&self, io: &mut (impl Read + Write),
        export: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<()> {
        self.blackchpok_read_query(io)?;
        self.blackchpok_write_response(io,&export()?)
    }
    /// Serve one supervisor-selected range directly from the existing
    /// running scheduler. Reuse this operation for successive retained
    /// floors on one authenticated connection; no new protocol, signing
    /// authority, secondary archive or remote-selected floor.
    pub fn blackchpok_serve_retained<S>(&self,io:&mut (impl Read+Write),
        scheduler:&BlackChpokPhaseScheduler<S>,gate:&BlackChpokResourceGate,
        confirmed:BlackChpokPhaseSignerFloor,segment:BlackChpokAdaptiveHead)->io::Result<()>
    where S:FnMut(&[u8])->Result<[u8;blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],()>{
        self.blackchpok_read_query(io)?;
        let prepared=self.blackchpok_prepare_retained(scheduler,gate,confirmed,segment)?;
        self.blackchpok_write_prepared(io,&prepared)
    }

    pub fn blackchpok_prepare_retained<'a,S>(&self,scheduler:&BlackChpokPhaseScheduler<S>,
        gate:&'a BlackChpokResourceGate,confirmed:BlackChpokPhaseSignerFloor,segment:BlackChpokAdaptiveHead)
        ->io::Result<BlackChpokPreparedHistory<'a>>
    where S:FnMut(&[u8])->Result<[u8;blackchpok_crypto::BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],()>{
        scheduler.blackchpok_prepare_history(gate,confirmed,segment,self.prior,self.target)
            .map_err(|_|io::ErrorKind::PermissionDenied.into())
    }

    /// No scheduler reference is used by this transport phase. Validate
    /// all bundles before the first byte, then check the same live
    /// reservation at every bounded write and flush. Already buffered or
    /// disclosed bytes cannot be recalled; the host closes on revocation.
    pub fn blackchpok_write_prepared(&self,output:&mut impl Write,
        prepared:&BlackChpokPreparedHistory<'_>)->io::Result<()>{
        if prepared.blackchpok_floors()!=(self.prior,self.target){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let bundles=prepared.blackchpok_bundles().map_err(|_|io::ErrorKind::PermissionDenied)?;
        if bundles.len()!=self.count{return Err(io::ErrorKind::InvalidData.into());}
        for bundle in bundles{Self::blackchpok_validate_bundle(bundle)?;}
        self.blackchpok_write_checked_bundles(output,bundles,||prepared.blackchpok_check().map_err(|_|io::ErrorKind::PermissionDenied.into()))
    }

    /// Validate a preselected exact range against the leased source.
    /// The caller independently provisions the network/configuration pin.
    pub fn blackchpok_check_segmented_scope(&self,source:&BlackChpokVerifiedSegmentSource<'_>)->io::Result<()>{
        let denied=|_|io::Error::from(io::ErrorKind::PermissionDenied);
        if source.blackchpok_floor_at(self.prior.height).map_err(denied)?!=self.prior
            ||source.blackchpok_floor_at(self.target.height).map_err(denied)?!=self.target{
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    /// Select only an independently provisioned exact request. A peer
    /// can choose an allowed range, but cannot introduce new floors,
    /// change network configuration or ask for arbitrary local data.
    pub fn blackchpok_read_allowed_query<'a>(input:&mut impl Read,
        allowed:&'a [Self])->io::Result<&'a Self>{
        if allowed.is_empty()||allowed.len()>64{return Err(io::ErrorKind::InvalidInput.into());}
        let bytes=Self::blackchpok_read_required(input,BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        let mut matches=allowed.iter().filter(|r|r.bytes==bytes);
        let request=matches.next().ok_or(io::ErrorKind::PermissionDenied)?;
        if matches.next().is_some(){return Err(io::ErrorKind::InvalidInput.into());}
        Ok(request)
    }

    /// Direct serving from the leased segmented Chain source. Check both
    /// exact floors and retained tail before disclosure; keep the original
    /// optional reservation charged and revocable until the final flush.
    pub fn blackchpok_write_segmented(&self,output:&mut impl Write,
        source:&BlackChpokVerifiedSegmentSource<'_>)->io::Result<()>{
        let denied=|_|io::Error::from(io::ErrorKind::PermissionDenied);
        source.blackchpok_verify_retained_tail().map_err(denied)?;
        self.blackchpok_check_segmented_scope(source)?;
        let bundles=source.blackchpok_export_range(self.prior,self.target.height).map_err(denied)?;
        source.blackchpok_verify_retained_tail().map_err(denied)?;
        self.blackchpok_write_checked_bundles(output,&bundles,||source.blackchpok_check_disclosure().map_err(denied))
    }
    fn blackchpok_write_checked_bundles(&self,output:&mut impl Write,bundles:&[Vec<u8>],
        check:impl Fn()->io::Result<()>)->io::Result<()>{
        check()?;
        if bundles.len()!=self.count{return Err(io::ErrorKind::InvalidData.into());}
        for bundle in bundles{Self::blackchpok_validate_bundle(bundle)?;}
        let mut writer=BlackChpokHistoryWriter{output,check:&check};
        blackchpok_write_frame_bounded(&mut writer,&self.bytes,BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        for bundle in bundles{
            blackchpok_write_frame_bounded(&mut writer,bundle,BLACKCHPOK_PUBLIC_MAX_BYTES)?;
        }
        blackchpok_write_frame_bounded(&mut writer,BLACKCHPOK_HISTORY_DONE,BLACKCHPOK_HISTORY_DONE.len())
    }

    pub fn blackchpok_read_query(&self,input:&mut impl Read)->io::Result<()>{
        if Self::blackchpok_read_required(input,BLACKCHPOK_HISTORY_REQUEST_BYTES)?!=self.bytes{
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    fn blackchpok_eof(input:&mut impl Read)->io::Result<()>{
        let mut extra=[0;1];
        loop{match input.read(&mut extra){
            Ok(0)=>return Ok(()),
            Err(e) if e.kind()==io::ErrorKind::Interrupted=>continue,
            _=>return Err(io::ErrorKind::InvalidData.into()),
        }}
    }
    pub fn blackchpok_read_local_query(&self,input:&mut impl Read)->io::Result<()>{
        self.blackchpok_read_query(input)?;
        Self::blackchpok_eof(input)
    }
    pub fn blackchpok_query_frame(&self)->io::Result<Vec<u8>>{
        let mut output=Vec::new();
        blackchpok_write_frame_bounded(&mut output,&self.bytes,BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        Ok(output)
    }
    pub fn blackchpok_write_response(&self,io:&mut impl Write,bytes:&[u8])->io::Result<()>{
        if bytes.len() > self.count * (4 + BLACKCHPOK_PUBLIC_MAX_BYTES) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // Validate the whole bounded local response before sending anything.
        let mut input = bytes;
        let mut bundles = Vec::with_capacity(self.count);
        for _ in 0..self.count {
            let bundle = Self::blackchpok_read_required(&mut input, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            Self::blackchpok_validate_bundle(&bundle)?;
            bundles.push(bundle);
        }
        if !input.is_empty() { return Err(io::ErrorKind::InvalidData.into()); }
        blackchpok_write_frame_bounded(io, &self.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        for bundle in bundles {
            blackchpok_write_frame_bounded(io, &bundle, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
        }
        blackchpok_write_frame_bounded(io, BLACKCHPOK_HISTORY_DONE, BLACKCHPOK_HISTORY_DONE.len())
    }
    /// Receive the complete bounded range before invoking the local verifier.
    /// A matching TLS response is not evidence of finality or freshness.
    pub fn blackchpok_fetch(&self, io: &mut (impl Read + Write)) -> io::Result<Vec<u8>> {
        blackchpok_write_frame_bounded(io, &self.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES)?;
        self.blackchpok_read_response(io)
    }
    fn blackchpok_read_response(&self,io:&mut impl Read)->io::Result<Vec<u8>>{
        if Self::blackchpok_read_required(io, BLACKCHPOK_HISTORY_REQUEST_BYTES)? != self.bytes {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut output = Vec::new();
        for _ in 0..self.count {
            let bundle = Self::blackchpok_read_required(io, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
            Self::blackchpok_validate_bundle(&bundle)?;
            blackchpok_write_frame_bounded(&mut output, &bundle, BLACKCHPOK_PUBLIC_MAX_BYTES)?;
        }
        if Self::blackchpok_read_required(io, BLACKCHPOK_HISTORY_DONE.len())? != BLACKCHPOK_HISTORY_DONE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(output)
    }
    /// Preserve the canonical envelope through a supervised pipe.
    /// The child still verifies proofs against its own retained floor.
    pub fn blackchpok_fetch_envelope(&self,io:&mut (impl Read+Write))->io::Result<Vec<u8>>{
        let bundles=self.blackchpok_fetch(io)?;
        let mut response=Vec::new();
        self.blackchpok_write_response(&mut response,&bundles)?;
        Ok(response)
    }
    pub fn blackchpok_read_local_response(&self,input:&mut impl Read)->io::Result<Vec<Vec<u8>>>{
        let bytes=self.blackchpok_read_response(input)?;
        Self::blackchpok_eof(input)?;
        let mut bytes=bytes.as_slice();
        let mut bundles=Vec::with_capacity(self.count);
        for _ in 0..self.count{
            bundles.push(Self::blackchpok_read_required(&mut bytes,BLACKCHPOK_PUBLIC_MAX_BYTES)?);
        }
        if !bytes.is_empty(){return Err(io::ErrorKind::InvalidData.into());}
        Ok(bundles)
    }
    /// Shared local Secure API payload for the supervised Light Node.
    /// The target comes from independent retention, never from an envelope.
    pub fn blackchpok_apply_payload(&self,envelope:&[u8])->io::Result<Vec<u8>>{
        self.blackchpok_read_local_response(&mut &envelope[..])?;
        let mut payload=Vec::with_capacity(56+envelope.len());
        payload.extend_from_slice(&self.target.height.to_be_bytes());
        payload.extend_from_slice(&self.target.record_digest);
        payload.extend_from_slice(envelope);
        Ok(payload)
    }
    pub fn blackchpok_decode_apply(config:[u8;48],prior:BlackChpokPhaseArchiveFloor,payload:&[u8])
        ->io::Result<(BlackChpokPhaseArchiveFloor,Vec<Vec<u8>>)>{
        if payload.len()<=56{return Err(io::ErrorKind::InvalidData.into());}
        let target=BlackChpokPhaseArchiveFloor{
            height:u64::from_be_bytes(payload[..8].try_into().map_err(|_|io::ErrorKind::InvalidData)?),
            record_digest:payload[8..56].try_into().map_err(|_|io::ErrorKind::InvalidData)?};
        let request=Self::blackchpok_new(config,prior,target)?;
        let bundles=request.blackchpok_read_local_response(&mut &payload[56..])?;
        Ok((target,bundles))
    }
    /// TLS adapter delegates the exact request to the native Chain role.
    /// Reject wrong scope before launching a child; verify its bounded
    /// response before forwarding any bytes. No trust is derived from IPC.
    pub fn blackchpok_relay(&self,io:&mut (impl Read+Write),
        serve:impl FnOnce(&[u8])->io::Result<Vec<u8>>)->io::Result<()>{
        self.blackchpok_read_query(io)?;
        let response=serve(&self.blackchpok_query_frame()?)?;
        let mut input=response.as_slice();
        self.blackchpok_read_local_response(&mut input)?;
        io.write_all(&response)?;
        io.flush()
    }
}

// Only pre-mutation transport failures are eligible for bounded reconnect.
// Authentication, malformed data, quota revocation and local storage errors
// must not be converted into a retry or a change of trust.
const BLACKCHPOK_HISTORY_FETCH_ATTEMPTS:usize=3;
fn blackchpok_history_retryable(kind:io::ErrorKind)->bool{
    use io::ErrorKind as K;
    matches!(kind,K::UnexpectedEof|K::BrokenPipe|K::ConnectionReset|K::ConnectionAborted
        |K::NotConnected|K::ConnectionRefused|K::TimedOut|K::WriteZero)
}

// Service-only retry pacing. The existing per-request coordinator
// allows three authenticated fetch attempts; a service can survive a
// bounded number of exhausted read-only rounds, never uncertain effects.
const BLACKCHPOK_SERVICE_READ_FAILURE_LIMIT:usize=4;
fn blackchpok_service_wait(stop:&std::sync::atomic::AtomicBool,delay:std::time::Duration)->bool{
    use std::{sync::atomic::Ordering,time::{Duration,Instant}};
    let deadline=Instant::now()+delay;
    loop{
        if stop.load(Ordering::Acquire){return false;}
        let Some(remaining)=deadline.checked_duration_since(Instant::now())else{return true;};
        std::thread::park_timeout(remaining.min(Duration::from_millis(250)));
    }
}
fn blackchpok_service_backoff(poll:std::time::Duration,failures:usize)->std::time::Duration{
    poll.saturating_mul(1u32<<failures.min(6)).min(std::time::Duration::from_secs(60))
}

/// One host-owned synchronization cursor; the host supplies independent
/// target receipts, pinned authenticated reconnects and durable retention.
/// None means that local application or external retention is uncertain.
/// Reopening then requires independent reconciliation, never an automatic
/// replay of a possibly committed command. This is not a freshness oracle.
pub struct BlackChpokHistorySync{
    config:[u8;48],
    retained:Option<BlackChpokPhaseArchiveFloor>,
}
impl BlackChpokHistorySync{
    pub fn blackchpok_new(config:[u8;48],retained:BlackChpokPhaseArchiveFloor)->io::Result<Self>{
        if config==[0;48]||retained.record_digest==[0;48]{return Err(io::ErrorKind::InvalidInput.into());}
        Ok(Self{config,retained:Some(retained)})
    }
    pub fn blackchpok_retained(&self)->Option<BlackChpokPhaseArchiveFloor>{self.retained}
    /// Durable host integration. The existing retry coordinator validates
    /// the entire envelope first; intent is retained before the local
    /// mutation, completion after the exact local acknowledgement.
    pub fn blackchpok_advance_durable(&mut self,
        retention:&mut blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::BlackChpokHistoryRetention,
        target:BlackChpokPhaseArchiveFloor,
        exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        apply:impl FnOnce(&[u8])->io::Result<BlackChpokPhaseArchiveFloor>)->io::Result<()>{
        let config=self.config;
        let receipt=retention.blackchpok_receipt(config).map_err(|_|io::ErrorKind::PermissionDenied)?;
        if Some(receipt.floor)!=self.retained{return Err(io::ErrorKind::PermissionDenied.into());}
        self.blackchpok_advance(target,exchange,|payload|{
            retention.blackchpok_begin(config,target).map_err(|_|io::ErrorKind::Other)?;
            let observed=apply(payload)?;
            retention.blackchpok_complete(observed).map_err(|_|io::ErrorKind::Other)?;
            Ok(observed)
        },|_|Ok(()))
    }

    /// Bridge an independently retained supervisor to a native retained
    /// Light Node. The two retention authorities must be separately
    /// provisioned; the host owns their configuration and process handle.
    /// Only the authenticated read is retried. Before issuing the native
    /// command, the host records its own exact intent. The native reply
    /// must match the expected revision AND full independently verified
    /// identity, byte for byte, before the host completes its CAS.
    pub fn blackchpok_advance_native(&mut self,retention:&mut BlackChpokHistoryRetention,
        expected:BlackChpokPhaseBlockIdentity,
        exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        apply:impl FnOnce(&[u8])->io::Result<Vec<u8>>)->io::Result<()>{
        let prior=retention.blackchpok_receipt(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?;
        let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected);
        if Some(prior.floor)!=self.retained||prior.floor.height.checked_add(1)!=Some(target.height){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.blackchpok_advance_durable(retention,target,exchange,|payload|
            Self::blackchpok_native_apply(prior,expected,payload,apply))
    }

    fn blackchpok_native_apply(prior:BlackChpokHistoryReceipt,expected:BlackChpokPhaseBlockIdentity,
        payload:&[u8],apply:impl FnOnce(&[u8])->io::Result<Vec<u8>>)
        ->io::Result<BlackChpokPhaseArchiveFloor>{
        let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected);
        let next=BlackChpokHistoryReceipt{revision:prior.revision.checked_add(2)
            .ok_or(io::ErrorKind::InvalidInput)?,floor:target};
        let mut command=Vec::with_capacity(8+payload.len());
        command.extend_from_slice(&prior.revision.to_be_bytes());
        command.extend_from_slice(payload);
        if apply(&command)?!=blackchpok_history_receipt_line(next,expected){
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(target)
    }

    /// Run an independently pinned contiguous native synchronization plan.
    /// Validate the whole plan before any effects. Each advance uses the
    /// existing durable one-block path. Cancellation is checked between
    /// blocks, never by interrupting a committing local mutation. An
    /// Explorer failure stops this cycle after the verified commit, not
    /// before it, and must not cause another application of that block.
    pub fn blackchpok_run_native(&mut self,retention:&mut BlackChpokHistoryRetention,
        identities:&[BlackChpokPhaseBlockIdentity],max_steps:usize,
        mut stop:impl FnMut()->bool,
        mut exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        mut apply:impl FnMut(BlackChpokPhaseBlockIdentity,&[u8])->io::Result<Vec<u8>>,
        mut published:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)->io::Result<()>)
        ->io::Result<usize>{
        let floors:Vec<_>=identities.iter().copied().map(BlackChpokPhaseArchiveFloor::blackchpok_from_identity).collect();
        let plan=BlackChpokSyncPlan::blackchpok_new(&floors).map_err(|_|io::ErrorKind::InvalidInput)?;
        if max_steps==0||floors.iter().any(|f|f.record_digest==[0;48])
            ||floors.windows(2).any(|p|p[0].height.checked_add(1)!=Some(p[1].height)){
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut floor=self.retained.ok_or(io::ErrorKind::PermissionDenied)?;
        if retention.blackchpok_receipt(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?.floor!=floor{
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // Bound the admitted work before allocating or applying. The
        // host can supply a larger verified plan, but one cycle is capped.
        if max_steps>64{return Err(io::ErrorKind::InvalidInput.into());}
        let mut steps=0;
        while let Some(range)=plan.blackchpok_next(floor).map_err(|_|io::ErrorKind::PermissionDenied)?{
            if steps>=max_steps||stop(){break;}
            let index=floors.binary_search_by_key(&floor.height,|f|f.height).map_err(|_|io::ErrorKind::InvalidData)?;
            let prior=identities[index];
            let expected=identities[index+1];
            self.blackchpok_advance_native(retention,expected,|r,a|exchange(r,a),|payload|apply(prior,payload))?;
            let receipt=retention.blackchpok_receipt(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?;
            plan.blackchpok_confirm(range,receipt.floor).map_err(|_|io::ErrorKind::InvalidData)?;
            floor=receipt.floor;
            steps+=1;
            published(receipt,expected)?;
        }
        Ok(steps)
    }

    /// Resume a supervisor intent created before the native command was
    /// delivered. The caller owns one exclusively leased native session
    /// reopened at the exact prior receipt; its initial reply is checked
    /// before any fetch/apply. Never resume if the supervisor is complete
    /// or the native state is uncertain. Existing reconciliation handles
    /// already committed native state instead.
    pub fn blackchpok_resume_native(root:&std::path::Path,native_root:&std::path::Path,
        archive:&std::path::Path,anchor:&std::path::Path,config:[u8;48],profile:[u8;48],
        genesis:BlackChpokPhaseArchiveFloor,prior:BlackChpokHistoryReceipt,
        prior_identity:BlackChpokPhaseBlockIdentity,expected:BlackChpokPhaseBlockIdentity,
        consent:bool,prior_reply:&[u8],
        exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        apply:impl FnOnce(&[u8])->io::Result<Vec<u8>>)
        ->io::Result<(Self,BlackChpokHistoryRetention)>{
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(prior_identity)!=prior.floor{
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected);
        let retention=BlackChpokHistoryRetention::blackchpok_recover_supervised(
            root,native_root,archive,anchor,config,profile,genesis,prior,target,consent,
            |_,pending|{
                if !pending||prior_reply!=blackchpok_history_receipt_line(prior,prior_identity).as_slice(){
                    return Err(());
                }
                let mut sync=Self::blackchpok_new(config,prior.floor).map_err(|_|())?;
                sync.blackchpok_advance(target,exchange,|payload|
                    Self::blackchpok_native_apply(prior,expected,payload,apply),|_|Ok(())).map_err(|_|())
            }).map_err(|_|io::ErrorKind::PermissionDenied)?;
        Ok((Self::blackchpok_new(config,target)?,retention))
    }

    /// Reconcile the supervisor only after the owned native role verifies
    /// the exact independently selected identity and its separate receipt.
    /// The callback receives whether native repair is permitted; a stable
    /// supervisor must use an exact read-only verification instead.
    pub fn blackchpok_reconcile_native(root:&std::path::Path,native_root:&std::path::Path,
        archive:&std::path::Path,anchor:&std::path::Path,config:[u8;48],profile:[u8;48],
        genesis:BlackChpokPhaseArchiveFloor,prior:BlackChpokHistoryReceipt,
        expected:BlackChpokPhaseBlockIdentity,consent:bool,
        verify:impl FnOnce(bool)->io::Result<Vec<u8>>)
        ->io::Result<(Self,BlackChpokHistoryRetention)>{
        let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected);
        let retention=BlackChpokHistoryRetention::blackchpok_recover_supervised(
            root,native_root,archive,anchor,config,profile,genesis,prior,target,consent,
            |next,pending|{
                let observed=verify(pending).map_err(|_|())?;
                if observed!=blackchpok_history_receipt_line(next,expected){return Err(());}
                Ok(())
            }).map_err(|_|io::ErrorKind::PermissionDenied)?;
        Ok((Self::blackchpok_new(config,target)?,retention))
    }

    /// Exchange receives attempt 0 for the existing connection, then at
    /// most two replacements. The authenticated transport owner must drop
    /// a failed stream, keep the original trust pins and enforce deadlines.
    /// No retry may reach the local mutation or retention callbacks.
    pub fn blackchpok_advance(&mut self,target:BlackChpokPhaseArchiveFloor,
        mut exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        apply:impl FnOnce(&[u8])->io::Result<BlackChpokPhaseArchiveFloor>,
        retain:impl FnOnce(BlackChpokPhaseArchiveFloor)->io::Result<()>)->io::Result<()>{
        let prior=self.retained.ok_or(io::ErrorKind::PermissionDenied)?;
        if target.record_digest==[0;48]{return Err(io::ErrorKind::InvalidInput.into());}
        let request=BlackChpokHistoryRequest::blackchpok_new(self.config,prior,target)?;
        let mut attempt=0;
        let envelope=loop{
            match exchange(&request,attempt){
                Ok(bytes)=>break bytes,
                Err(error) if blackchpok_history_retryable(error.kind())&&attempt+1<BLACKCHPOK_HISTORY_FETCH_ATTEMPTS=>{
                    attempt+=1;
                }
                Err(error)=>return Err(error),
            }
        };
        // Reject a malformed local response without calling mutation.
        let payload=request.blackchpok_apply_payload(&envelope)?;
        // The caller may have committed even when its reply is lost.
        self.retained=None;
        let observed=apply(&payload)?;
        if observed!=target{return Err(io::ErrorKind::InvalidData.into());}
        retain(observed)?;
        self.retained=Some(observed);
        Ok(())
    }
}

/// Trusted, explicitly configured retained Light Node lifecycle. This
/// uses the existing native pipe protocol and durable synchronization
/// coordinator; no network endpoint or signing authority is exposed.
pub fn blackchpok_explorer_snapshot(observer: &BlackChpokPublicObserver, config_digest: &[u8;48])
    -> io::Result<Vec<u8>> {
    use io::ErrorKind as E;
    let identity = observer.blackchpok_identity().map_err(|_|E::InvalidData)?;
    let native = observer.blackchpok_native_asset().map_err(|_|E::InvalidData)?.ok_or(E::InvalidData)?;
    let circulating = native.blackchpok_circulating().map_err(|_| E::InvalidData)?;
    if native.symbol != "CHPOK" || native.mintable || native.issuer.is_some()
        || blackchpok_chain_core::blackchpok_native_cap(native.decimals).ok() != Some(native.maximum_issuance)
        || native.lifetime_issued > native.maximum_issuance {
        return Err(E::InvalidData.into());
    }
    // No escaping ambiguity: all dynamic fields are validated integer
    // values or lowercase hex; symbol/schema/freshness are literals.
    let json = format!(concat!(
        "{{\"schema\":\"blackchpok-explorer-review-v1\",",
        "\"freshness\":\"retained-only\",\"live\":false,",
        "\"genesis_sha384\":\"{}\",\"height\":{},",
        "\"block_sha384\":\"{}\",\"state_sha384\":\"{}\",\"record_sha384\":\"{}\",",
        "\"native\":{{\"symbol\":\"CHPOK\",\"decimals\":{},\"maximum_units\":\"{}\",",
        "\"issued_units\":\"{}\",\"burned_units\":\"{}\",\"circulating_units\":\"{}\",",
        "\"mintable\":false}}}}\n"),
        blackchpok_hex_string(config_digest), identity.head.height,
        blackchpok_hex_string(&identity.head.block), blackchpok_hex_string(&identity.head.state),
        blackchpok_hex_string(&identity.record_digest), native.decimals, native.maximum_issuance,
        native.lifetime_issued, native.burned, circulating);
    if json.len() > blackchpok_explorer_cache::BLACKCHPOK_EXPLORER_CACHE_MAX { return Err(E::InvalidData.into()); }
    Ok(json.into_bytes())
}

/// The single retained mutation boundary used by native IPC and direct
/// in-process services. Full certificate validation stays in the
/// canonical observer. Intent is written only after range precheck.
pub fn blackchpok_apply_retained(observer:&mut BlackChpokPublicObserver,retention:&mut BlackChpokHistoryRetention,
    config:[u8;48],target:BlackChpokPhaseArchiveFloor,bundles:&[Vec<u8>],
    pending:Option<BlackChpokPhaseArchiveFloor>)
    ->io::Result<(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)>{
    use io::ErrorKind as E;
    let prior=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(
        observer.blackchpok_identity().map_err(|_|E::InvalidData)?);
    if bundles.len()!=1||prior.height.checked_add(1)!=Some(target.height){
        return Err(E::InvalidInput.into());
    }
    retention.blackchpok_check_apply(config,prior,target,pending.is_some()).map_err(|_|E::PermissionDenied)?;
    observer.blackchpok_check_history_range(target,bundles).map_err(|_|E::InvalidData)?;
    if let Some(pinned)=pending{
        if pinned!=target{return Err(E::PermissionDenied.into());}
    }else{
        retention.blackchpok_begin(config,target).map_err(|_|E::PermissionDenied)?;
    }
    let identity=observer.blackchpok_catch_up(target,bundles).map_err(|_|E::InvalidData)?;
    let receipt=retention.blackchpok_complete(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity))
        .map_err(|_|E::InvalidData)?;
    Ok((receipt,identity))
}

struct BlackChpokDirectRetained{
    observer:BlackChpokPublicObserver,
    retention:BlackChpokHistoryRetention,
    cached:Option<BlackChpokPhaseBlockIdentity>,
}

pub struct BlackChpokRetainedRole<'a>{
    exe:Option<&'a Path>,config_path:&'a Path,archive:&'a Path,anchor:&'a Path,
    native_root:&'a Path,cache:Option<&'a Path>,config:[u8;48],profile:[u8;48],
    current:Option<(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)>,
    process:Option<BlackChpokRoleProcess>,
    direct:Option<BlackChpokDirectRetained>,
}
impl<'a> BlackChpokRetainedRole<'a>{
    pub fn blackchpok_open(exe:&'a Path,config_path:&'a Path,archive:&'a Path,anchor:&'a Path,
        native_root:&'a Path,cache:Option<&'a Path>,config:[u8;48],profile:[u8;48],
        retention:&BlackChpokHistoryRetention,identity:BlackChpokPhaseBlockIdentity,consent:bool)->io::Result<Self>{
        if !consent||config==[0;48]||profile==[0;48]||!native_root.is_absolute()
            ||cache.is_some_and(|p|!p.is_absolute()){return Err(io::ErrorKind::PermissionDenied.into());}
        let receipt=retention.blackchpok_receipt(config).map_err(|_|io::ErrorKind::PermissionDenied)?;
        if receipt.floor!=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut role=Self{exe:Some(exe),config_path,archive,anchor,native_root,cache,config,profile,
            current:Some((receipt,identity)),process:None,direct:None};
        role.blackchpok_capacity(1)?;
        Ok(role)
    }
    /// In-process admission for the actual native Light Node service.
    /// The entrypoint already owns the per-host role lease. Never spawn
    /// another instance of the same role. Both independently retained
    /// completed receipts and the canonical observer must agree exactly.
    /// No disk-selected floor or implicit repair/provisioning.
    pub fn blackchpok_open_direct(config_path:&'a Path,archive:&'a Path,anchor:&'a Path,
        native_root:&'a Path,cache:Option<&'a Path>,config:[u8;48],profile:[u8;48],
        genesis:BlackChpokReviewBlocks,retention:&BlackChpokHistoryRetention,consent:bool)
        ->io::Result<Self>{
        use io::ErrorKind as E;
        if !consent||config==[0;48]||profile==[0;48]{return Err(E::PermissionDenied.into());}
        blackchpok_explorer_cache::blackchpok_check_paths(native_root,archive,anchor,config_path)?;
        retention.blackchpok_check_peer_root(native_root)?;
        if let Some(cache)=cache{
            blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,config_path)?;
            blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,native_root)?;
            retention.blackchpok_check_peer_root(cache)?;
        }
        let receipt=retention.blackchpok_receipt(config).map_err(|_|E::PermissionDenied)?;
        let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::InvalidData)?;
        let native=BlackChpokHistoryRetention::blackchpok_claim(native_root,archive,anchor,config,profile,
            BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial),receipt).map_err(|_|E::PermissionDenied)?;
        let observer=BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,genesis,receipt.floor)
            .map_err(|_|E::InvalidData)?;
        let identity=observer.blackchpok_identity().map_err(|_|E::InvalidData)?;
        if BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity)!=receipt.floor{
            return Err(E::InvalidData.into());
        }
        Ok(Self{exe:None,config_path,archive,anchor,native_root,cache,config,profile,
            current:Some((receipt,identity)),process:None,
            direct:Some(BlackChpokDirectRetained{observer,retention:native,cached:None})})
    }
    /// Direct service recovery of an independently pinned, already
    /// published successor. Repair only the exact missing completions
    /// while retaining the same archive and authority leases. This is
    /// not a fetch/resume operation: an absent or partial block stays
    /// fenced, and no child of the same native role is spawned.
    pub fn blackchpok_recover_direct(config_path:&'a Path,archive:&'a Path,anchor:&'a Path,
        native_root:&'a Path,cache:Option<&'a Path>,config:[u8;48],native_profile:[u8;48],
        supervisor_root:&Path,supervisor_profile:[u8;48],genesis:BlackChpokReviewBlocks,
        prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor,consent:bool)
        ->io::Result<(Self,BlackChpokHistorySync,BlackChpokHistoryRetention)>{
        Self::blackchpok_recover_direct_inner(config_path,archive,anchor,native_root,cache,config,native_profile,
            supervisor_root,supervisor_profile,genesis,prior,target,consent,None)
    }

    /// Explicit pre-publication resume on an already authenticated
    /// exchange supplied by the authorized host. The exact pinned
    /// predecessor must replay; no disk-selected head, no retry of a
    /// failed mutation, no implicit transition to target repair.
    pub fn blackchpok_resume_direct(config_path:&'a Path,archive:&'a Path,anchor:&'a Path,
        native_root:&'a Path,cache:Option<&'a Path>,config:[u8;48],native_profile:[u8;48],
        supervisor_root:&Path,supervisor_profile:[u8;48],genesis:BlackChpokReviewBlocks,
        prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor,consent:bool,
        mut exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>)
        ->io::Result<(Self,BlackChpokHistorySync,BlackChpokHistoryRetention)>{
        Self::blackchpok_recover_direct_inner(config_path,archive,anchor,native_root,cache,config,native_profile,
            supervisor_root,supervisor_profile,genesis,prior,target,consent,Some(&mut exchange))
    }

    fn blackchpok_recover_direct_inner(config_path:&'a Path,archive:&'a Path,anchor:&'a Path,
        native_root:&'a Path,cache:Option<&'a Path>,config:[u8;48],native_profile:[u8;48],
        supervisor_root:&Path,supervisor_profile:[u8;48],genesis:BlackChpokReviewBlocks,
        prior:BlackChpokHistoryReceipt,target:BlackChpokPhaseArchiveFloor,consent:bool,
        resume:Option<&mut dyn FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>>)
        ->io::Result<(Self,BlackChpokHistorySync,BlackChpokHistoryRetention)>{
        use io::ErrorKind as E;
        if !consent||config==[0;48]||native_profile==[0;48]||supervisor_profile==[0;48]
            ||native_profile==supervisor_profile||prior.floor.height.checked_add(1)!=Some(target.height){
            return Err(E::PermissionDenied.into());
        }
        blackchpok_explorer_cache::blackchpok_check_paths(supervisor_root,archive,anchor,config_path)?;
        blackchpok_explorer_cache::blackchpok_check_paths(native_root,archive,anchor,config_path)?;
        blackchpok_explorer_cache::blackchpok_check_paths(native_root,archive,anchor,supervisor_root)?;
        if let Some(cache)=cache{
            blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,config_path)?;
            blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,native_root)?;
            blackchpok_explorer_cache::blackchpok_check_paths(cache,archive,anchor,supervisor_root)?;
        }
        let initial=BlackChpokPhaseBlockStore::blackchpok_initial(&genesis).map_err(|_|E::InvalidData)?;
        let genesis_floor=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(initial);
        let mut direct=None;
        let mut current=None;
        let retention=BlackChpokHistoryRetention::blackchpok_recover_supervised(
            supervisor_root,native_root,archive,anchor,config,supervisor_profile,
            genesis_floor,prior,target,consent,|next,pending|{
                let pair=if pending{
                    if let Some(exchange)=resume{
                        let (mut native,mut observer,resume_state)=BlackChpokHistoryRetention::blackchpok_claim_resume_transition(
                            native_root,archive,anchor,config,native_profile,genesis,prior,target).map_err(|_|())?;
                        if let blackchpok_crypto::blackchpok_storage_lease::blackchpok_recovery_anchor_store::
                            BlackChpokHistoryResume::Fetch{native_pending}=resume_state{
                            let mut sync=BlackChpokHistorySync::blackchpok_new(config,prior.floor).map_err(|_|())?;
                            sync.blackchpok_advance(target,exchange,|payload|{
                                let (pinned,bundles)=BlackChpokHistoryRequest::blackchpok_decode_apply(config,prior.floor,payload)?;
                                if pinned!=target{return Err(E::PermissionDenied.into());}
                                let (_,identity)=blackchpok_apply_retained(&mut observer,&mut native,
                                    config,pinned,&bundles,native_pending.then_some(target))?;
                                Ok(BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity))
                            },|_|Ok(())).map_err(|_|())?;
                        }
                        (native,observer)
                    }else{
                        BlackChpokHistoryRetention::blackchpok_recover_verified(native_root,archive,anchor,
                            config,native_profile,genesis,prior,target,None,true).map_err(|_|())?
                    }
                }else{
                    // A completed supervisor cannot authorize repair.
                    let native=BlackChpokHistoryRetention::blackchpok_claim(native_root,archive,anchor,
                        config,native_profile,genesis_floor,next).map_err(|_|())?;
                    let observer=BlackChpokPublicObserver::blackchpok_claim_existing(archive,anchor,
                        genesis,next.floor).map_err(|_|())?;
                    (native,observer)
                };
                let (native,observer)=pair;
                let identity=observer.blackchpok_identity().map_err(|_|())?;
                if native.blackchpok_receipt(config).map_err(|_|())?!=next
                    ||BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity)!=target
                    ||observer.blackchpok_floor_at(prior.floor.height).map_err(|_|())?!=prior.floor{
                    return Err(());
                }
                current=Some((next,identity));
                direct=Some(BlackChpokDirectRetained{observer,retention:native,cached:None});
                Ok(())
            }).map_err(|_|E::PermissionDenied)?;
        let (receipt,identity)=current.ok_or(E::InvalidData)?;
        if retention.blackchpok_receipt(config).map_err(|_|E::PermissionDenied)?!=receipt{
            return Err(E::InvalidData.into());
        }
        let role=Self{exe:None,config_path,archive,anchor,native_root,cache,config,profile:native_profile,
            current:Some((receipt,identity)),process:None,direct};
        Ok((role,BlackChpokHistorySync::blackchpok_new(config,target)?,retention))
    }

    fn blackchpok_current(&self)->io::Result<(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)>{
        self.current.ok_or(io::ErrorKind::PermissionDenied.into())
    }
    fn blackchpok_match(&self,retention:&BlackChpokHistoryRetention)
        ->io::Result<(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)>{
        let (receipt,identity)=self.blackchpok_current()?;
        if retention.blackchpok_receipt(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?!=receipt{
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if let Some(direct)=&self.direct{
            if direct.retention.blackchpok_receipt(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?!=receipt
                ||direct.observer.blackchpok_identity().map_err(|_|io::ErrorKind::InvalidData)?!=identity{
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok((receipt,identity))
    }
    /// One-shot preflight of the exact already opened direct retained
    /// role. No cache publication, replay mutation, peer calls or service
    /// readiness signal. This is not authority to start a live service.
    pub fn blackchpok_verify_direct_readiness(&self,retention:&BlackChpokHistoryRetention)->io::Result<()>{
        if self.direct.is_none(){return Err(io::ErrorKind::PermissionDenied.into());}
        self.blackchpok_verify_live_tail(retention)
    }
    fn blackchpok_verify_live_tail(&self,retention:&BlackChpokHistoryRetention)->io::Result<()>{
        let (_,identity)=self.blackchpok_match(retention)?;
        retention.blackchpok_verify_retained_tail(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?;
        if let Some(direct)=&self.direct{
            direct.retention.blackchpok_verify_retained_tail(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?;
            if identity.head.height>0{direct.observer.blackchpok_export_latest().map_err(|_|io::ErrorKind::InvalidData)?;}
            // A previously published retained view is part of the
            // operational service contract. Recompute from the verified
            // observer, not from the cache or a peer-supplied digest.
            // Before initial publication or after an unpublished advance,
            // the existing publication path owns the cache transition.
            if let Some(root)=self.cache.filter(|_|direct.cached==Some(identity)){
                let bytes=blackchpok_explorer_snapshot(&direct.observer,&self.config)?;
                blackchpok_explorer_cache::blackchpok_verify_published(root,self.config,identity.head.height,&bytes)?;
            }
        }
        Ok(())
    }
    fn blackchpok_spawn_at(&self,receipt:BlackChpokHistoryReceipt,recover:Option<BlackChpokPhaseArchiveFloor>,resume:bool)
        ->io::Result<BlackChpokRoleProcess>{
        let mut extra:Vec<OsString>=vec![receipt.floor.height.to_string().into(),
            blackchpok_hex_string(&receipt.floor.record_digest).into(),self.native_root.as_os_str().to_owned(),
            blackchpok_hex_string(&self.profile).into(),receipt.revision.to_string().into()];
        let mode=if let Some(target)=recover{
            extra.extend([target.height.to_string().into(),blackchpok_hex_string(&target.record_digest).into(),
                "reconcile-history-intent".into()]);
            if resume{"history-resume-session"}else{"history-recovery-session"}
        }else{"history-retained-session"};
        if let Some(cache)=self.cache{extra.push(cache.as_os_str().to_owned());}
        BlackChpokRoleProcess::blackchpok_spawn(self.exe.ok_or(io::ErrorKind::NotConnected)?,mode,self.config_path,
            &blackchpok_hex_string(&self.config),self.archive,self.anchor,&extra)
    }
    fn blackchpok_capacity(&mut self,commands:usize)->io::Result<()>{
        let (receipt,identity)=self.blackchpok_current()?;
        if self.direct.is_some(){return Ok(());}
        // Reserve STOP. No rollover after an uncertain local mutation.
        if self.process.as_ref().is_some_and(|p|p.blackchpok_remaining()>commands){return Ok(());}
        if let Some(mut process)=self.process.take(){
            process.blackchpok_stop(identity,&receipt.revision.to_be_bytes())?;
        }
        let mut process=self.blackchpok_spawn_at(receipt,None,false)?;
        process.blackchpok_expect_initial(&blackchpok_history_receipt_line(receipt,identity))?;
        self.process=Some(process);
        Ok(())
    }

    /// Recover into the actual owned native session while its exclusive
    /// archive/anchor/retention leases remain held. A completed host
    /// requires ordinary exact native admission; no repair is permitted.
    /// A pending host first tries exact target recovery. Only an observed
    /// native archive rejection (exit 4, no initial reply) permits trying
    /// exact prior admission. That second admission must independently
    /// replay the unchanged prior, with either a stable native receipt
    /// or the exact matching pending native intent. Never retry a native
    /// mutation after an ambiguous response.
    pub fn blackchpok_recover(exe:&'a Path,config_path:&'a Path,archive:&'a Path,anchor:&'a Path,
        native_root:&'a Path,cache:Option<&'a Path>,config:[u8;48],native_profile:[u8;48],
        supervisor_root:&Path,supervisor_profile:[u8;48],genesis:BlackChpokPhaseArchiveFloor,
        prior:BlackChpokHistoryReceipt,prior_identity:BlackChpokPhaseBlockIdentity,
        expected:BlackChpokPhaseBlockIdentity,consent:bool,
        mut exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>)
        ->io::Result<(Self,BlackChpokHistorySync,BlackChpokHistoryRetention)>{
        if !consent||native_profile==[0;48]||config==[0;48]||!native_root.is_absolute()
            ||cache.is_some_and(|p|!p.is_absolute())
            ||BlackChpokPhaseArchiveFloor::blackchpok_from_identity(prior_identity)!=prior.floor{
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected);
        let mut role=Self{exe:Some(exe),config_path,archive,anchor,native_root,cache,config,profile:native_profile,
            current:None,process:None,direct:None};
        let retention=BlackChpokHistoryRetention::blackchpok_recover_supervised(
            supervisor_root,native_root,archive,anchor,config,supervisor_profile,genesis,prior,target,consent,
            |next,pending|{
                let result=(||->io::Result<()>{
                    if !pending{
                        let mut process=role.blackchpok_spawn_at(next,None,false)?;
                        process.blackchpok_expect_initial(&blackchpok_history_receipt_line(next,expected))?;
                        role.current=Some((next,expected));role.process=Some(process);
                        return Ok(());
                    }
                    let mut process=role.blackchpok_spawn_at(prior,Some(target),false)?;
                    match process.blackchpok_initial()?{
                        Some(reply)=>{
                            if reply!=blackchpok_history_receipt_line(next,expected){
                                return Err(io::ErrorKind::InvalidData.into());
                            }
                            role.current=Some((next,expected));role.process=Some(process);
                            Ok(())
                        }
                        None=>{
                            // Only a definite rejection can enter the
                            // exact prior admission path. No fallback on
                            // timeout, corrupt output, wrong scope or
                            // other exit status without native replay.
                            process.blackchpok_exit(4)?;
                            drop(process);
                            let mut process=role.blackchpok_spawn_at(prior,None,false)?;
                            match process.blackchpok_initial()?{
                                Some(reply)=>{
                                    if reply!=blackchpok_history_receipt_line(prior,prior_identity){
                                        return Err(io::ErrorKind::InvalidData.into());
                                    }
                                }
                                None=>{
                                    // An exact pending native intent may
                                    // exist without any local block write.
                                    // Verify it and replay both prior stores
                                    // under the same leases before fetching.
                                    process.blackchpok_exit(4)?;
                                    drop(process);
                                    process=role.blackchpok_spawn_at(prior,Some(target),true)?;
                                    process.blackchpok_expect_initial(&blackchpok_pending_history_line(prior,prior_identity,target))?;
                                }
                            }
                            role.current=Some((prior,prior_identity));role.process=Some(process);
                            let mut sync=BlackChpokHistorySync::blackchpok_new(config,prior.floor)?;
                            sync.blackchpok_advance(target,&mut exchange,|payload|
                                BlackChpokHistorySync::blackchpok_native_apply(prior,expected,payload,|command|
                                    role.blackchpok_apply(prior_identity,expected,command)),|_|Ok(()))
                        }
                    }
                })();
                result.map_err(|_|())
            }).map_err(|_|io::ErrorKind::PermissionDenied)?;
        let receipt=retention.blackchpok_receipt(config).map_err(|_|io::ErrorKind::PermissionDenied)?;
        if role.blackchpok_current()? !=(receipt,expected){return Err(io::ErrorKind::InvalidData.into());}
        Ok((role,BlackChpokHistorySync::blackchpok_new(config,target)?,retention))
    }
    fn blackchpok_command(&mut self,command:u8,identity:BlackChpokPhaseBlockIdentity,payload:&[u8])->io::Result<Vec<u8>>{
        if let Some(direct)=self.direct.as_mut(){
            use io::ErrorKind as E;
            let result=(||->io::Result<Vec<u8>>{
                let receipt=direct.retention.blackchpok_receipt(self.config).map_err(|_|E::PermissionDenied)?;
                if direct.observer.blackchpok_identity().map_err(|_|E::InvalidData)?!=identity
                    ||receipt.floor!=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(identity)
                    ||payload.get(..8)!=Some(receipt.revision.to_be_bytes().as_slice()){
                    return Err(E::PermissionDenied.into());
                }
                let payload=&payload[8..];
                match command{
                    BLACKCHPOK_ROLE_HEAD if payload.is_empty()=>Ok(blackchpok_history_receipt_line(receipt,identity)),
                    BLACKCHPOK_ROLE_HISTORY=>{
                        let (target,bundles)=BlackChpokHistoryRequest::blackchpok_decode_apply(self.config,receipt.floor,payload)?;
                        let (receipt,identity)=blackchpok_apply_retained(&mut direct.observer,&mut direct.retention,
                            self.config,target,&bundles,None)?;
                        Ok(blackchpok_history_receipt_line(receipt,identity))
                    }
                    BLACKCHPOK_ROLE_EXPLORER if payload.is_empty()=>{
                        let bytes=blackchpok_explorer_snapshot(&direct.observer,&self.config)?;
                        if let Some(root)=self.cache{
                            let expected:[u8;48]=aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384,&bytes)
                                .as_ref().try_into().map_err(|_|E::InvalidData)?;
                            if direct.cached==Some(identity){
                                if blackchpok_explorer_cache::blackchpok_read(root,self.config,identity.head.height,expected)?!=bytes{
                                    return Err(E::InvalidData.into());
                                }
                            }else{
                                blackchpok_explorer_cache::blackchpok_publish(root,self.archive,self.anchor,self.config_path,
                                    &self.config,identity.head.height,&bytes)?;
                                direct.cached=Some(identity);
                            }
                        }
                        Ok(bytes)
                    }
                    _=>Err(E::InvalidInput.into())
                }
            })();
            if result.is_err(){self.direct.take();}
            return result;
        }
        let result=self.process.as_mut().ok_or(io::ErrorKind::NotConnected)?
            .blackchpok_request(command,identity,payload).and_then(|v|v.ok_or(io::ErrorKind::UnexpectedEof.into()));
        if result.is_err(){self.process.take();}
        result
    }
    pub fn blackchpok_verify(&mut self,retention:&BlackChpokHistoryRetention)->io::Result<()>{
        let (receipt,identity)=self.blackchpok_match(retention)?;
        self.blackchpok_capacity(1)?;
        if self.blackchpok_command(BLACKCHPOK_ROLE_HEAD,identity,&receipt.revision.to_be_bytes())?
            !=blackchpok_history_receipt_line(receipt,identity){
            self.current=None;self.process.take();self.direct.take();return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }
    pub fn blackchpok_snapshot(&mut self,retention:&BlackChpokHistoryRetention)->io::Result<Vec<u8>>{
        let (receipt,identity)=self.blackchpok_match(retention)?;
        self.blackchpok_snapshot_exact(receipt,identity)
    }
    fn blackchpok_snapshot_exact(&mut self,receipt:BlackChpokHistoryReceipt,identity:BlackChpokPhaseBlockIdentity)->io::Result<Vec<u8>>{
        if self.blackchpok_current()? != (receipt,identity){return Err(io::ErrorKind::PermissionDenied.into());}
        self.blackchpok_capacity(1)?;
        let bytes=self.blackchpok_command(BLACKCHPOK_ROLE_EXPLORER,identity,&receipt.revision.to_be_bytes())?;
        let prefix=format!(concat!("{{\"schema\":\"blackchpok-explorer-review-v1\",",
            "\"freshness\":\"retained-only\",\"live\":false,",
            "\"genesis_sha384\":\"{}\",\"height\":{},",
            "\"block_sha384\":\"{}\",\"state_sha384\":\"{}\",\"record_sha384\":\"{}\","),
            blackchpok_hex_string(&self.config),identity.head.height,blackchpok_hex_string(&identity.head.block),
            blackchpok_hex_string(&identity.head.state),blackchpok_hex_string(&identity.record_digest));
        if bytes.len()>4096||!bytes.starts_with(prefix.as_bytes())||!bytes.ends_with(b"}}\n"){
            self.process.take();return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(bytes)
    }
    fn blackchpok_apply(&mut self,before:BlackChpokPhaseBlockIdentity,expected:BlackChpokPhaseBlockIdentity,
        payload:&[u8])->io::Result<Vec<u8>>{
        let (receipt,identity)=self.blackchpok_current()?;
        let target=BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected);
        if identity!=before||receipt.floor.height.checked_add(1)!=Some(target.height)
            ||payload.get(..8)!=Some(receipt.revision.to_be_bytes().as_slice()){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let next=BlackChpokHistoryReceipt{revision:receipt.revision.checked_add(2).ok_or(io::ErrorKind::InvalidInput)?,floor:target};
        self.blackchpok_capacity(2)?;
        // Before sending any mutating command fence this local cursor.
        // Only the exact native reply may restore it. The supervisor's
        // independent receipt must ALSO advance before any next cycle.
        self.current=None;
        let reply=self.blackchpok_command(BLACKCHPOK_ROLE_HISTORY,before,payload)?;
        if reply!=blackchpok_history_receipt_line(next,expected){
            self.process.take();self.direct.take();return Err(io::ErrorKind::InvalidData.into());
        }
        self.current=Some((next,expected));
        Ok(reply)
    }
    /// Run the existing bounded plan, using this owned process rather
    /// than externally supplied mutation or Explorer IPC callbacks.
    /// The host supplies the already authenticated read exchange and
    /// independently verified identity plan. Publication is after both
    /// durable receipts; its error never replays a committed block.
    pub fn blackchpok_run(&mut self,sync:&mut BlackChpokHistorySync,retention:&mut BlackChpokHistoryRetention,
        identities:&[BlackChpokPhaseBlockIdentity],max_steps:usize,stop:impl FnMut()->bool,
        exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        mut publish:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>)
        ->io::Result<usize>{
        let (receipt,identity)=self.blackchpok_match(retention)?;
        if sync.config!=self.config||sync.blackchpok_retained()!=Some(receipt.floor)
            ||!identities.contains(&identity){return Err(io::ErrorKind::PermissionDenied.into());}
        let role=std::cell::RefCell::new(self);
        sync.blackchpok_run_native(retention,identities,max_steps,stop,exchange,
            |before,payload|{
                let index=identities.binary_search_by_key(&before.head.height,|i|i.head.height)
                    .map_err(|_|io::ErrorKind::InvalidInput)?;
                let expected=*identities.get(index+1).ok_or(io::ErrorKind::InvalidInput)?;
                role.borrow_mut().blackchpok_apply(before,expected,payload)
            },|receipt,identity|{
                let snapshot=role.borrow_mut().blackchpok_snapshot_exact(receipt,identity)?;
                publish(receipt,identity,&snapshot)
            })
    }
    /// Controlled, long-lived synchronization host. Native OS service
    /// adapters may drive this loop only after their own admission and
    /// transport approval. No service registration or listener here.
    /// The plan source supplies independently verified identities, not
    /// a peer's asserted latest height. A poll returning None is idle,
    /// not authority to invent a target or reinitialize the archive.
    /// The host must bound the latency of select/exchange/publish.
    /// Stop is cooperative between verified commits; cancellation never
    /// interrupts a local mutation. No outer retry of a failed mutation.
    pub fn blackchpok_serve(self,sync:&mut BlackChpokHistorySync,retention:&mut BlackChpokHistoryRetention,
        stop:&std::sync::atomic::AtomicBool,poll:std::time::Duration,max_steps:usize,
        select:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)
            ->io::Result<Option<Vec<BlackChpokPhaseBlockIdentity>>>,
        exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        publish:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>)
        ->io::Result<()>{
        self.blackchpok_serve_managed(sync,retention,
            crate::blackchpok_service_control::BlackChpokServiceControl::blackchpok_from_host(stop,&mut ||Ok(())),
            poll,max_steps,select,exchange,publish)
    }

    /// Same service loop, with native service-manager stop/readiness.
    /// Readiness is published only after the exact retained snapshot and
    /// initial publication succeeded. No separate service implementation.
    pub fn blackchpok_serve_managed(mut self,sync:&mut BlackChpokHistorySync,retention:&mut BlackChpokHistoryRetention,
        control:crate::blackchpok_service_control::BlackChpokServiceControl<'_>,
        poll:std::time::Duration,max_steps:usize,
        mut select:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity)
            ->io::Result<Option<Vec<BlackChpokPhaseBlockIdentity>>>,
        mut exchange:impl FnMut(&BlackChpokHistoryRequest,usize)->io::Result<Vec<u8>>,
        mut publish:impl FnMut(BlackChpokHistoryReceipt,BlackChpokPhaseBlockIdentity,&[u8])->io::Result<()>)
        ->io::Result<()>{
        use std::{sync::atomic::Ordering,time::{Duration,Instant}};
        let stop=control.stop;
        let ready=control.ready;
        if !(Duration::from_millis(250)..=Duration::from_secs(60)).contains(&poll)
            ||!(1..=64).contains(&max_steps){return Err(io::ErrorKind::InvalidInput.into());}
        let (receipt,identity)=self.blackchpok_match(retention)?;
        if sync.config!=self.config||sync.blackchpok_retained()!=Some(receipt.floor){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let outcome=(||->io::Result<()>{
            self.blackchpok_verify_live_tail(retention)?;
            let mut next_check=Instant::now()+Duration::from_secs(30);
            let mut read_failures=0usize;
            if !stop.load(Ordering::Acquire){
                // Republish the retained view once after restart, even if
                // the previous process stopped after commit but before view
                // publication. Idle polling does not rewrite the cache.
                let snapshot=self.blackchpok_snapshot(retention)?;
                publish(receipt,identity,&snapshot)?;
                if !stop.load(Ordering::Acquire){ready()?;}
            }
            while !stop.load(Ordering::Acquire){
                let (receipt,identity)=self.blackchpok_match(retention)?;
                if sync.blackchpok_retained()!=Some(receipt.floor){
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                if Instant::now()>=next_check{
                    self.blackchpok_verify_live_tail(retention)?;
                    next_check=Instant::now()+Duration::from_secs(30);
                }
                if let Some(plan)=select(receipt,identity)?{
                    // Track the origin of failures, not just the io error
                    // kind. A failed publish, CAS or native application
                    // must never become a transport retry.
                    let fetch_error=std::cell::Cell::new(None);
                    let result=self.blackchpok_run(sync,retention,&plan,max_steps,||stop.load(Ordering::Acquire),
                        |request,attempt|{
                            fetch_error.set(None);
                            if stop.load(Ordering::Acquire)||(attempt>0&&!blackchpok_service_wait(stop,
                                Duration::from_millis(250u64<<attempt.saturating_sub(1).min(2)))){
                                fetch_error.set(Some(io::ErrorKind::Interrupted));
                                return Err(io::ErrorKind::Interrupted.into());
                            }
                            match exchange(request,attempt){
                                Ok(bytes)=>{
                                    // A stop during a fetch must not begin
                                    // a new durable intent after delivery.
                                    if stop.load(Ordering::Acquire){
                                        fetch_error.set(Some(io::ErrorKind::Interrupted));
                                        return Err(io::ErrorKind::Interrupted.into());
                                    }
                                    Ok(bytes)
                                }
                                Err(error)=>{fetch_error.set(Some(error.kind()));Err(error)}
                            }
                        },&mut publish);
                    match result{
                        Ok(_)=>read_failures=0,
                        Err(error)=>{
                            if fetch_error.get()!=Some(error.kind()){
                                return Err(error);
                            }
                            // All three independent authorities must
                            // still agree before even a read-only retry.
                            self.blackchpok_verify_live_tail(retention)?;
                            let (stable,_)=self.blackchpok_match(retention)?;
                            if sync.blackchpok_retained()!=Some(stable.floor){return Err(error);}
                            if stop.load(Ordering::Acquire){break;}
                            if !blackchpok_history_retryable(error.kind()){return Err(error);}
                            read_failures+=1;
                            if read_failures>=BLACKCHPOK_SERVICE_READ_FAILURE_LIMIT{return Err(error);}
                            // Next poll must obtain an independently
                            // selected plan again. Never reuse peer hints
                            // or a pending local command as authority.
                        }
                    }
                }
                // No busy loop after an idle/completed plan or a failed
                // read-only round. Stop remains cooperative and monotone.
                if !blackchpok_service_wait(stop,blackchpok_service_backoff(poll,read_failures)){break;}
            }
            self.blackchpok_verify_live_tail(retention)?;
            Ok(())
        })();
        match outcome{
            Ok(())=>self.blackchpok_stop(retention),
            Err(error)=>{
                // A read, plan or publication failure can leave all
                // three receipts in agreement. In that case request an
                // acknowledged clean stop instead of killing the child.
                // A pending/uncertain commit must never issue STOP with
                // a guessed receipt. Drop fences that owned process.
                let stable=self.blackchpok_verify_live_tail(retention).is_ok()
                    &&self.blackchpok_match(retention).ok().is_some_and(|(receipt,_)|
                        sync.blackchpok_retained()==Some(receipt.floor));
                if stable&&(self.process.is_some()||self.direct.is_some()){
                    self.blackchpok_stop(retention).map_err(|stop_error|io::Error::new(
                        stop_error.kind(),"retained service failed and clean stop was not acknowledged"))?;
                }
                Err(error)
            }
        }
    }

    pub fn blackchpok_stop(mut self,retention:&BlackChpokHistoryRetention)->io::Result<()>{
        let (receipt,identity)=self.blackchpok_match(retention)?;
        if let Some(direct)=self.direct.take(){
            if direct.retention.blackchpok_receipt(self.config).map_err(|_|io::ErrorKind::PermissionDenied)?!=receipt
                ||direct.observer.blackchpok_identity().map_err(|_|io::ErrorKind::InvalidData)?!=identity{
                return Err(io::ErrorKind::InvalidData.into());
            }
        }else if let Some(mut process)=self.process.take(){
            process.blackchpok_stop(identity,&receipt.revision.to_be_bytes())?;
        }else if self.exe.is_none(){return Err(io::ErrorKind::NotConnected.into());}
        Ok(())
    }
}

/// Cooperative transport fence, not a new wire protocol.
struct BlackChpokHistoryWriter<'a,W>{
    output:&'a mut W,
    check:&'a dyn Fn()->io::Result<()>,
}
impl<W:Write> Write for BlackChpokHistoryWriter<'_,W>{
    fn write(&mut self,bytes:&[u8])->io::Result<usize>{
        (self.check)()?;
        self.output.write(&bytes[..bytes.len().min(16*1024)])
    }
    fn flush(&mut self)->io::Result<()>{
        (self.check)()?;
        self.output.flush()?;
        (self.check)()
    }
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    struct BlackChpokDuplex { input: std::io::Cursor<Vec<u8>>, output: Vec<u8> }
    impl Read for BlackChpokDuplex {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> { self.input.read(bytes) }
    }
    impl Write for BlackChpokDuplex {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> { self.output.write(bytes) }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
    #[test]
    fn blackchpok_allowed_history_query_cannot_expand_trust(){
        let (request,_)=blackchpok_fixture();
        let bytes=request.blackchpok_query_frame().unwrap();
        let other=BlackChpokHistoryRequest::blackchpok_new([9;48],request.prior,request.target).unwrap();
        let unknown=other.blackchpok_query_frame().unwrap();
        let allowed=[request];
        assert!(BlackChpokHistoryRequest::blackchpok_read_allowed_query(&mut bytes.as_slice(),&allowed).is_ok());
        assert_eq!(BlackChpokHistoryRequest::blackchpok_read_allowed_query(&mut unknown.as_slice(),&allowed)
            .err().unwrap().kind(),io::ErrorKind::PermissionDenied);
        assert!(BlackChpokHistoryRequest::blackchpok_read_allowed_query(&mut bytes.as_slice(),&[]).is_err());
        let duplicate=BlackChpokHistoryRequest::blackchpok_new([3;48],allowed[0].prior,allowed[0].target).unwrap();
        assert!(BlackChpokHistoryRequest::blackchpok_read_allowed_query(&mut bytes.as_slice(),
            &[duplicate,BlackChpokHistoryRequest::blackchpok_new([3;48],allowed[0].prior,allowed[0].target).unwrap()]).is_err());
    }
    #[test]
    fn blackchpok_checked_history_writer_fences_revoked_disclosure(){
        use std::cell::Cell;
        let allowed=Cell::new(true);
        struct BlackChpokRevokingWriter<'a>{allowed:&'a Cell<bool>,bytes:Vec<u8>}
        impl Write for BlackChpokRevokingWriter<'_>{
            fn write(&mut self,bytes:&[u8])->io::Result<usize>{
                self.bytes.extend_from_slice(bytes);self.allowed.set(false);Ok(bytes.len())
            }
            fn flush(&mut self)->io::Result<()>{Ok(())}
        }
        let (request,framed)=blackchpok_fixture();
        let mut input=framed.as_slice();
        let mut bundles=Vec::new();
        for _ in 0..request.count{
            bundles.push(BlackChpokHistoryRequest::blackchpok_read_required(&mut input,BLACKCHPOK_PUBLIC_MAX_BYTES).unwrap());
        }
        let mut out=BlackChpokRevokingWriter{allowed:&allowed,bytes:Vec::new()};
        let result=request.blackchpok_write_checked_bundles(&mut out,&bundles,
            ||if allowed.get(){Ok(())}else{Err(io::ErrorKind::PermissionDenied.into())});
        assert_eq!(result.unwrap_err().kind(),io::ErrorKind::PermissionDenied);
        assert_eq!(out.bytes.len(),4); // frame length only; no proof disclosed
    }
    fn blackchpok_fixture() -> (BlackChpokHistoryRequest, Vec<u8>) {
        let prior = BlackChpokPhaseArchiveFloor { height: 0, record_digest: [1;48] };
        let target = BlackChpokPhaseArchiveFloor { height: 2, record_digest: [2;48] };
        let request = BlackChpokHistoryRequest::blackchpok_new([3;48], prior, target).unwrap();
        let mut bytes = Vec::new();
        // Only framing fixtures; no claim of cryptographic validity.
        let bundle = BlackChpokPublicBundle { round: 0, proposal: b"p", prevote: b"v", precommit: b"c" }
            .blackchpok_encode().unwrap();
        for _ in 0..2 { blackchpok_write_frame_bounded(&mut bytes, &bundle, BLACKCHPOK_PUBLIC_MAX_BYTES).unwrap(); }
        (request, bytes)
    }
    #[test]
    fn blackchpok_history_rejects_zero_or_unchanged_scope_before_transport(){
        let (request,_)=blackchpok_fixture();
        let mut target=request.target;
        assert!(BlackChpokHistoryRequest::blackchpok_new([0;48],request.prior,target).is_err());
        target.record_digest=[0;48];
        assert!(BlackChpokHistoryRequest::blackchpok_new([3;48],request.prior,target).is_err());
        target.record_digest=request.prior.record_digest;
        assert!(BlackChpokHistoryRequest::blackchpok_new([3;48],request.prior,target).is_err());
        let mut prior=request.prior;prior.record_digest=[0;48];
        assert!(BlackChpokHistoryRequest::blackchpok_new([3;48],prior,request.target).is_err());
    }
    #[test]
    fn blackchpok_history_scope_and_complete_response_required() {
        let (request, bytes) = blackchpok_fixture();
        let mut query = Vec::new();
        blackchpok_write_frame_bounded(&mut query, &request.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES).unwrap();
        let mut server = BlackChpokDuplex { input: std::io::Cursor::new(query.clone()), output: Vec::new() };
        request.blackchpok_serve(&mut server, || Ok(bytes.clone())).unwrap();
        let response = server.output;
        let mut client = BlackChpokDuplex { input: std::io::Cursor::new(response.clone()), output: Vec::new() };
        assert_eq!(request.blackchpok_fetch(&mut client).unwrap(), bytes);
        assert_eq!(client.output, query);
        for cut in 0..response.len() {
            let mut client = BlackChpokDuplex { input: std::io::Cursor::new(response[..cut].to_vec()), output: Vec::new() };
            assert!(request.blackchpok_fetch(&mut client).is_err());
        }
        let mut wrong = query;
        wrong[4 + BLACKCHPOK_HISTORY_DOMAIN.len()] ^= 1;
        let mut server = BlackChpokDuplex { input: std::io::Cursor::new(wrong), output: Vec::new() };
        assert_eq!(request.blackchpok_serve(&mut server, || panic!("wrong scope must not export")).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied);
        assert!(server.output.is_empty());
    }
    #[test]
    fn blackchpok_history_native_pipe_preserves_exact_envelope() {
        let (request,bytes)=blackchpok_fixture();
        let query=request.blackchpok_query_frame().unwrap();
        let mut response=Vec::new();
        request.blackchpok_write_response(&mut response,&bytes).unwrap();
        let mut server=BlackChpokDuplex{input:std::io::Cursor::new(query.clone()),output:Vec::new()};
        request.blackchpok_relay(&mut server,|input|{
            request.blackchpok_read_local_query(&mut &input[..])?;
            Ok(response.clone())
        }).unwrap();
        assert_eq!(server.output,response);
        let mut client=BlackChpokDuplex{input:std::io::Cursor::new(response.clone()),output:Vec::new()};
        assert_eq!(request.blackchpok_fetch_envelope(&mut client).unwrap(),response);
        assert_eq!(client.output,query);
        assert_eq!(request.blackchpok_read_local_response(&mut response.as_slice()).unwrap().len(),2);
        let mut extra=query.clone();extra.push(0);
        assert!(request.blackchpok_read_local_query(&mut extra.as_slice()).is_err());
        let mut extra=response.clone();extra.push(0);
        assert!(request.blackchpok_read_local_response(&mut extra.as_slice()).is_err());
        let mut server=BlackChpokDuplex{input:std::io::Cursor::new(query),output:Vec::new()};
        assert!(request.blackchpok_relay(&mut server,|_|Ok(extra)).is_err());
        assert!(server.output.is_empty());
    }
    #[test]
    fn blackchpok_service_backoff_is_bounded_and_stop_is_sticky(){
        use std::{sync::atomic::AtomicBool,time::Duration};
        let poll=Duration::from_millis(250);
        assert_eq!(blackchpok_service_backoff(poll,0),poll);
        assert_eq!(blackchpok_service_backoff(poll,1),Duration::from_millis(500));
        assert_eq!(blackchpok_service_backoff(poll,3),Duration::from_secs(2));
        assert_eq!(blackchpok_service_backoff(Duration::from_secs(30),usize::MAX),Duration::from_secs(60));
        assert!(!blackchpok_service_wait(&AtomicBool::new(true),Duration::from_secs(60)));
    }

    #[test]
    fn blackchpok_history_sync_retries_only_before_mutation_and_fences_uncertainty(){
        use std::cell::Cell;
        let (request,bytes)=blackchpok_fixture();
        let mut envelope=Vec::new();
        request.blackchpok_write_response(&mut envelope,&bytes).unwrap();
        let prior=request.prior;let target=request.target;
        let mut sync=BlackChpokHistorySync::blackchpok_new([3;48],prior).unwrap();
        let calls=Cell::new(0);let applied=Cell::new(0);let retained=Cell::new(0);
        sync.blackchpok_advance(target,|next,attempt|{
            calls.set(calls.get()+1);
            assert_eq!(next.blackchpok_query_frame().unwrap(),request.blackchpok_query_frame().unwrap());
            if attempt<2{Err(io::ErrorKind::ConnectionReset.into())}else{Ok(envelope.clone())}
        },|payload|{
            applied.set(applied.get()+1);
            let (floor,bundles)=BlackChpokHistoryRequest::blackchpok_decode_apply([3;48],prior,payload)?;
            assert_eq!(floor,target);assert_eq!(bundles.len(),2);Ok(floor)
        },|floor|{
            retained.set(retained.get()+1);assert_eq!(floor,target);Ok(())
        }).unwrap();
        assert_eq!((calls.get(),applied.get(),retained.get()),(3,1,1));
        assert_eq!(sync.blackchpok_retained(),Some(target));
        assert!(sync.blackchpok_advance(target,|_,_|panic!("duplicate fetch"),|_|panic!("duplicate apply"),|_|panic!("duplicate retain")).is_err());

        for kind in [io::ErrorKind::PermissionDenied,io::ErrorKind::InvalidData,io::ErrorKind::TimedOut]{
            let mut sync=BlackChpokHistorySync::blackchpok_new([3;48],prior).unwrap();
            let calls=Cell::new(0);
            assert!(sync.blackchpok_advance(target,|_,_|{calls.set(calls.get()+1);Err(kind.into())},
                |_|panic!("transport error must not apply"),|_|panic!("transport error must not retain")).is_err());
            assert_eq!(calls.get(),if kind==io::ErrorKind::TimedOut{3}else{1});
            assert_eq!(sync.blackchpok_retained(),Some(prior));
        }
        let mut sync=BlackChpokHistorySync::blackchpok_new([3;48],prior).unwrap();
        let mut bad=envelope.clone();bad.push(0);
        assert!(sync.blackchpok_advance(target,|_,_|Ok(bad.clone()),|_|panic!("trailing data"),|_|panic!("trailing data")).is_err());
        assert_eq!(sync.blackchpok_retained(),Some(prior));
        for mode in 0..3{
            let mut sync=BlackChpokHistorySync::blackchpok_new([3;48],prior).unwrap();
            let calls=Cell::new(0);
            assert!(sync.blackchpok_advance(target,|_,_|Ok(envelope.clone()),|_|{
                calls.set(calls.get()+1);
                match mode{0=>Err(io::ErrorKind::BrokenPipe.into()),1=>Ok(prior),_=>Ok(target)}
            },|_|{
                assert_eq!(mode,2);
                Err(io::ErrorKind::Other.into())
            }).is_err());
            assert_eq!(calls.get(),1);
            assert_eq!(sync.blackchpok_retained(),None);
            assert!(sync.blackchpok_advance(target,|_,_|panic!("uncertain fetch"),|_|panic!("uncertain apply"),|_|panic!("uncertain retain")).is_err());
        }
    }
    #[test]
    fn blackchpok_history_native_receipt_requires_exact_full_identity(){
        let expected=BlackChpokPhaseBlockIdentity{
            head:blackchpok_crypto::blackchpok_review_block::BlackChpokBlockHead{
                height:2,block:[4;48],state:[5;48]},
            record_digest:[2;48]};
        let receipt=BlackChpokHistoryReceipt{revision:2,floor:BlackChpokPhaseArchiveFloor::blackchpok_from_identity(expected)};
        let bytes=blackchpok_history_receipt_line(receipt,expected);
        let mut wrong=expected;wrong.head.state[0]^=1;
        assert_ne!(bytes,blackchpok_history_receipt_line(receipt,wrong));
        let mut wrong=receipt;wrong.revision+=2;
        assert_ne!(bytes,blackchpok_history_receipt_line(wrong,expected));
        assert!(bytes.starts_with(b"BLACKCHPOK_HISTORY_RECEIPT_V1 2 2 "));
    }
    #[test]
    fn blackchpok_history_rejects_empty_oversize_and_extra_local_frames() {
        let (request, mut bytes) = blackchpok_fixture();
        let prior = BlackChpokPhaseArchiveFloor { height: 2, record_digest: [1;48] };
        for height in [0, 2, 7, u64::MAX] {
            assert!(BlackChpokHistoryRequest::blackchpok_new([3;48], prior,
                BlackChpokPhaseArchiveFloor { height, record_digest: [2;48] }).is_err());
        }
        bytes.push(0);
        let mut query = Vec::new();
        blackchpok_write_frame_bounded(&mut query, &request.bytes, BLACKCHPOK_HISTORY_REQUEST_BYTES).unwrap();
        let mut server = BlackChpokDuplex { input: std::io::Cursor::new(query), output: Vec::new() };
        assert!(request.blackchpok_serve(&mut server, || Ok(bytes)).is_err());
        assert!(server.output.is_empty());
    }
}

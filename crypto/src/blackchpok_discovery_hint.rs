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

/// Independently pinned offline proof review. This intentionally does
/// not simulate an authenticated source, insert into a live role cache,
/// approve an endpoint, or claim that the publisher is reachable.
pub fn blackchpok_verify_offline_hint(network:[u8;48],publisher:[u8;48],
    role:BlackChpokDiscoveryRole,now:u64,issued:u64,proof:&[u8])
    ->Result<BlackChpokDiscoveryHint,BlackChpokDiscoveryError>{
    use BlackChpokDiscoveryError as E;
    if proof.len()!=BLACKCHPOK_ML_DSA_PUBLIC_BYTES+BLACKCHPOK_DISCOVERY_WIRE_BYTES{return Err(E::Layout);}
    let (public,wire)=proof.split_at(BLACKCHPOK_ML_DSA_PUBLIC_BYTES);
    let mut table=BlackChpokDiscoveryTable::blackchpok_new(network,1,now)?;
    let hint=table.blackchpok_admit(now,publisher,public.try_into().map_err(|_|E::Layout)?,wire)?;
    if hint.role!=role||hint.issued!=issued{return Err(E::Scope);}
    Ok(hint)
}

// BLACKCHPOK_AI: MODULE=BLACKCHPOK-DISCOVERY-EXCHANGE; STATE=IMPLEMENTED_UNVERIFIED
// BOUNDARY: authenticated source identity from the local transport adapter,
// immutable independently provisioned source and target pins. No endpoint data.
const BLACKCHPOK_EXCHANGE_DOMAIN: &[u8] = b"BLACKCHPOK:DISCOVERY:EXCHANGE:v1\0";
pub const BLACKCHPOK_EXCHANGE_SOURCE_MAX: usize = 8;
pub const BLACKCHPOK_EXCHANGE_RECORD_MAX: usize = 4;
pub const BLACKCHPOK_EXCHANGE_BATCHES_PER_WINDOW: usize = 2;
const BLACKCHPOK_EXCHANGE_HEADER: usize = BLACKCHPOK_EXCHANGE_DOMAIN.len() + 48 + 1;
const BLACKCHPOK_EXCHANGE_RECORD_BYTES: usize = BLACKCHPOK_ML_DSA_PUBLIC_BYTES + BLACKCHPOK_DISCOVERY_WIRE_BYTES;
pub const BLACKCHPOK_EXCHANGE_MAX_BYTES: usize =
    BLACKCHPOK_EXCHANGE_HEADER + BLACKCHPOK_EXCHANGE_RECORD_MAX * BLACKCHPOK_EXCHANGE_RECORD_BYTES;

const BLACKCHPOK_LOOKUP_DOMAIN:&[u8]=b"BLACKCHPOK:DISCOVERY:LOOKUP:v1\0";
pub const BLACKCHPOK_LOOKUP_BYTES:usize=BLACKCHPOK_LOOKUP_DOMAIN.len()+97;
pub const BLACKCHPOK_RELAY_CACHE_MAX_BYTES:usize=BLACKCHPOK_DISCOVERY_CAPACITY*BLACKCHPOK_EXCHANGE_RECORD_BYTES;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokDiscoveryLookup{network:[u8;48],target:[u8;48],role:BlackChpokDiscoveryRole}
impl BlackChpokDiscoveryLookup{
    pub fn blackchpok_new(network:[u8;48],target:[u8;48],role:BlackChpokDiscoveryRole)->Result<Self,BlackChpokDiscoveryError>{
        if network==[0;48]||target==[0;48]{return Err(BlackChpokDiscoveryError::Scope);}
        Ok(Self{network,target,role})
    }
    pub fn blackchpok_for_pin(network:[u8;48],pin:[u8;48],role:BlackChpokDiscoveryRole)->Result<Self,BlackChpokDiscoveryError>{
        if pin==[0;48]{return Err(BlackChpokDiscoveryError::Authority);}
        Self::blackchpok_new(network,blackchpok_peer_id(&network,&pin),role)
    }
    pub fn blackchpok_encode(&self)->Vec<u8>{
        let mut bytes=Vec::with_capacity(BLACKCHPOK_LOOKUP_BYTES);
        bytes.extend_from_slice(BLACKCHPOK_LOOKUP_DOMAIN);
        bytes.extend_from_slice(&self.network);bytes.extend_from_slice(&self.target);
        bytes.push(self.role.blackchpok_code());bytes
    }
    pub fn blackchpok_decode(bytes:&[u8])->Result<Self,BlackChpokDiscoveryError>{
        use BlackChpokDiscoveryError as E;
        if bytes.len()!=BLACKCHPOK_LOOKUP_BYTES||!bytes.starts_with(BLACKCHPOK_LOOKUP_DOMAIN){return Err(E::Layout);}
        let n=BLACKCHPOK_LOOKUP_DOMAIN.len();
        Self::blackchpok_new(bytes[n..n+48].try_into().map_err(|_|E::Layout)?,
            bytes[n+48..n+96].try_into().map_err(|_|E::Layout)?,BlackChpokDiscoveryRole::blackchpok_decode(bytes[n+96])?)
    }
}
fn blackchpok_distance(target:&[u8;48],peer:&[u8;48])->[u8;48]{std::array::from_fn(|i|target[i]^peer[i])}

// Review transport response framing. Explicit empty response is distinct
// from EOF, a truncated read or a legacy unframed response. The caller
// must use an independently authenticated stream with bounded deadlines.
const BLACKCHPOK_LOOKUP_RESPONSE_DOMAIN:&[u8]=b"BLACKCHPOK:DISCOVERY:RESPONSE:v1\0";
fn blackchpok_lookup_response_size(len:usize)->bool{
    len==0||(len>=BLACKCHPOK_EXCHANGE_HEADER+BLACKCHPOK_EXCHANGE_RECORD_BYTES
        &&len<=BLACKCHPOK_EXCHANGE_MAX_BYTES
        &&(len-BLACKCHPOK_EXCHANGE_HEADER)%BLACKCHPOK_EXCHANGE_RECORD_BYTES==0)
}
pub fn blackchpok_write_lookup_response(io:&mut impl std::io::Write,body:Option<&[u8]>)->std::io::Result<()>{
    let body=body.unwrap_or(&[]);
    if !blackchpok_lookup_response_size(body.len()){return Err(std::io::ErrorKind::InvalidData.into());}
    io.write_all(BLACKCHPOK_LOOKUP_RESPONSE_DOMAIN)?;
    io.write_all(&(body.len() as u32).to_be_bytes())?;
    io.write_all(body)?;
    io.flush()
}
pub fn blackchpok_read_lookup_response(io:&mut impl std::io::Read,buffer:&mut [u8])->std::io::Result<usize>{
    use std::io::ErrorKind as E;
    let mut prefix=[0u8;BLACKCHPOK_LOOKUP_RESPONSE_DOMAIN.len()+4];
    io.read_exact(&mut prefix)?;
    if !prefix.starts_with(BLACKCHPOK_LOOKUP_RESPONSE_DOMAIN){return Err(E::InvalidData.into());}
    let len=u32::from_be_bytes(prefix[BLACKCHPOK_LOOKUP_RESPONSE_DOMAIN.len()..].try_into().map_err(|_|E::InvalidData)?) as usize;
    if !blackchpok_lookup_response_size(len)||len>buffer.len(){return Err(E::InvalidData.into());}
    io.read_exact(&mut buffer[..len])?;
    Ok(len)
}

// The carrier's public transport key pin is separate from a target's raw
// discovery-key pin. The local provisioner authorizes both independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokDiscoveryTarget {
    pub pin: [u8;48],
    pub role: BlackChpokDiscoveryRole,
}

pub fn blackchpok_exchange_encode(network: [u8;48],
    records: &[(&[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES], &[u8])])
    -> Result<Vec<u8>, BlackChpokDiscoveryError> {
    use BlackChpokDiscoveryError as E;
    if network == [0;48] { return Err(E::Scope); }
    if records.is_empty() || records.len() > BLACKCHPOK_EXCHANGE_RECORD_MAX
        || records.iter().any(|(_, wire)| wire.len() != BLACKCHPOK_DISCOVERY_WIRE_BYTES) {
        return Err(E::Layout);
    }
    let mut bytes = Vec::with_capacity(BLACKCHPOK_EXCHANGE_HEADER + records.len() * BLACKCHPOK_EXCHANGE_RECORD_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_EXCHANGE_DOMAIN);
    bytes.extend_from_slice(&network);
    bytes.push(records.len() as u8);
    for (public, wire) in records {
        bytes.extend_from_slice(*public);
        bytes.extend_from_slice(wire);
    }
    Ok(bytes)
}

/// Source-isolated peer exchange over already authenticated private channels.
/// No network input can change trust or source membership. Do not expose
/// the inner table's admission method alongside this gate for the same profile.
/// Two batches of at most four hints per source per shared 60s window,
/// at most eight sources: no single configured source can spend the global
/// 64-attempt budget. This bounds authenticated input, not pre-auth traffic.
pub struct BlackChpokDiscoveryExchange {
    table: BlackChpokDiscoveryTable,
    sources: Vec<([u8;48], usize)>,
    targets: BTreeMap<[u8;48], BlackChpokDiscoveryRole>,
    cursor: usize,
    cooldowns: Vec<(u64,u32)>,
    records:BTreeMap<[u8;48],Vec<u8>>,
    relay_requests:usize,
}

#[derive(Debug,PartialEq,Eq)]
pub enum BlackChpokDiscoveryPollError {
    Discovery(BlackChpokDiscoveryError),
    Resource(crate::blackchpok_resource_gate::BlackChpokResourceError),
    Transport(std::io::ErrorKind),
}

/// One bounded lookup sweep; no hint is a dial grant or a liveness proof.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokDiscoverySearch{
    pub exact:Option<BlackChpokDiscoveryHint>,
    pub attempted:usize,
    pub failed:usize,
    pub deferred:usize,
}

impl BlackChpokDiscoveryExchange {
    pub fn blackchpok_new(network: [u8;48], sources: &[[u8;48]],
        targets: &[BlackChpokDiscoveryTarget], now: u64) -> Result<Self, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if sources.is_empty() || sources.len() > BLACKCHPOK_EXCHANGE_SOURCE_MAX
            || targets.is_empty() || targets.len() > BLACKCHPOK_DISCOVERY_CAPACITY {
            return Err(E::Capacity);
        }
        let mut approved_sources = Vec::with_capacity(sources.len());
        for pin in sources {
            if *pin == [0;48] || approved_sources.iter().any(|(known, _)| known == pin) {
                return Err(E::Authority);
            }
            approved_sources.push((*pin, 0));
        }
        let mut approved_targets = BTreeMap::new();
        for target in targets {
            if target.pin == [0;48] || approved_sources.iter().any(|(pin, _)| *pin == target.pin)
                || approved_targets.insert(target.pin, target.role).is_some() {
                return Err(E::Authority);
            }
        }
        Ok(Self {
            table: BlackChpokDiscoveryTable::blackchpok_new(network, targets.len(), now)?,
            sources: approved_sources, targets: approved_targets, cursor: 0,
            cooldowns: vec![(0,0);sources.len()],
            records:BTreeMap::new(),relay_requests:0,
        })
    }

    fn blackchpok_advance(&mut self, now: u64) -> Result<(), BlackChpokDiscoveryError> {
        let previous = self.table.window;
        self.table.blackchpok_advance(now)?;
        if self.table.window != previous {
            for (_, batches) in &mut self.sources { *batches = 0; }
            self.relay_requests=0;
        }
        self.records.retain(|peer,_|self.table.hints.contains_key(peer));
        Ok(())
    }

    /// Round-robin selection among independently provisioned sources whose
    /// budgets are not exhausted. This is an identity selector, not a dial
    /// instruction, liveness check or assertion of independent operators.
    pub fn blackchpok_next_source(&mut self, now: u64)
        -> Result<Option<[u8;48]>, BlackChpokDiscoveryError> {
        self.blackchpok_advance(now)?;
        for _ in 0..self.sources.len() {
            let index = self.cursor;
            self.cursor = (self.cursor + 1) % self.sources.len();
            let (pin, batches) = self.sources[index];
            if batches < BLACKCHPOK_EXCHANGE_BATCHES_PER_WINDOW && now>=self.cooldowns[index].0 {
                return Ok(Some(pin));
            }
        }
        Ok(None)
    }

    /// Source pin MUST come from the completed authenticated transport's
    /// independently configured identity, never a field of this packet.
    /// All malformed batches from known sources consume one batch credit.
    /// Framing is checked before any admission; individual records have
    /// independent typed outcomes and may be accepted/rejected separately.
    pub fn blackchpok_receive(&mut self, now: u64, authenticated_source: [u8;48], bytes: &[u8])
        -> Result<Vec<Result<BlackChpokDiscoveryHint, BlackChpokDiscoveryError>>, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        let index = self.sources.iter().position(|(pin, _)| *pin == authenticated_source)
            .ok_or(E::Authority)?;
        self.blackchpok_advance(now)?;
        if self.sources[index].1 >= BLACKCHPOK_EXCHANGE_BATCHES_PER_WINDOW { return Err(E::Budget); }
        self.sources[index].1 += 1;
        self.blackchpok_receive_reserved(now,bytes)
    }

    /// Managed local poll: spend a source credit before any transport
    /// operation and reserve optional work before allocating. The callback
    /// is the independently admitted transport owner; it must enforce
    /// its deadline and report the actual authenticated pin.
    /// No dialing, new trust, address persistence or public DHT here.
    pub fn blackchpok_poll_source(&mut self,mut clock:impl FnMut()->u64,
        gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
        fetch:impl FnOnce([u8;48],&mut [u8])->std::io::Result<([u8;48],usize)>)
        ->Result<Option<Vec<Result<BlackChpokDiscoveryHint,BlackChpokDiscoveryError>>>,BlackChpokDiscoveryPollError>{
        self.blackchpok_poll_selected(&mut clock,gate,|this,now|this.blackchpok_next_source(now),false,fetch)
    }

    fn blackchpok_poll_selected(&mut self,clock:&mut impl FnMut()->u64,
        gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
        select:impl FnOnce(&mut Self,u64)->Result<Option<[u8;48]>,BlackChpokDiscoveryError>,
        allow_empty:bool,fetch:impl FnOnce([u8;48],&mut [u8])->std::io::Result<([u8;48],usize)>)
        ->Result<Option<Vec<Result<BlackChpokDiscoveryHint,BlackChpokDiscoveryError>>>,BlackChpokDiscoveryPollError>{
        use BlackChpokDiscoveryPollError as P;
        use BlackChpokDiscoveryError as E;
        use crate::blackchpok_resource_gate::BlackChpokResourceLane;
        let now=clock();
        // No dispatch while optional admission is disabled. Priority
        // can revoke this cooperative lease during the read.
        let lease=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,
            BLACKCHPOK_EXCHANGE_MAX_BYTES*2).map_err(P::Resource)?;
        let Some(pin)=select(self,now).map_err(P::Discovery)? else{return Ok(None);};
        let index=self.sources.iter().position(|(known,_)|*known==pin).ok_or(P::Discovery(E::Authority))?;
        let window=self.table.window;
        self.sources[index].1+=1;
        lease.blackchpok_check().map_err(P::Resource)?;
        let mut buffer=vec![0u8;BLACKCHPOK_EXCHANGE_MAX_BYTES];
        lease.blackchpok_check().map_err(P::Resource)?;
        let response=fetch(pin,&mut buffer);
        let finished=clock();
        self.blackchpok_advance(finished).map_err(P::Discovery)?;
        // Preserve cooperative cancellation even if the work window
        // changed or priority revoked the optional lease during I/O.
        if response.as_ref().is_err_and(|error|error.kind()==std::io::ErrorKind::Interrupted){
            return Err(P::Transport(std::io::ErrorKind::Interrupted));
        }
        // A late response cannot borrow the next window's signature budget.
        if self.table.window!=window{return Err(P::Discovery(E::Expired));}
        lease.blackchpok_check().map_err(P::Resource)?;
        let result=match response{
            Ok((peer,0)) if peer==pin&&allow_empty=>Ok(Vec::new()),
            Ok((peer,len)) if peer==pin&&len<=buffer.len()=>
                self.blackchpok_receive_reserved(finished,&buffer[..len]).map_err(P::Discovery),
            Ok((peer,_)) if peer!=pin=>Err(P::Discovery(E::Authority)),
            Ok(_)=>Err(P::Discovery(E::Layout)),
            Err(error)=>Err(P::Transport(error.kind())),
        };
        if result.as_ref().is_ok_and(|items|items.iter().any(Result::is_ok)){
            self.cooldowns[index]=(0,0);
        }else{
            let failures=self.cooldowns[index].1.saturating_add(1);
            let delay=(15u64<<failures.saturating_sub(1).min(3)).min(120);
            self.cooldowns[index]=(finished.saturating_add(delay),failures);
        }
        result.map(Some)
    }

    /// Iterative lookup over the locally approved source set only. One
    /// dispatch per source per sweep, shared window credits and cooldowns.
    /// Prefer close scoped source identities; never turn returned publisher
    /// records into transport routes. An exact cached hint is sufficient
    /// for discovery only. A subsequent endpoint challenge is mandatory.
    pub fn blackchpok_lookup(&mut self,lookup:BlackChpokDiscoveryLookup,
        mut clock:impl FnMut()->u64,gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
        mut fetch:impl FnMut([u8;48],&[u8],&mut [u8])->std::io::Result<([u8;48],usize)>)
        ->Result<BlackChpokDiscoverySearch,BlackChpokDiscoveryPollError>{
        use BlackChpokDiscoveryPollError as P;
        use BlackChpokDiscoveryError as E;
        if lookup.network!=self.table.network{return Err(P::Discovery(E::Scope));}
        if !self.targets.iter().any(|(pin,role)|*role==lookup.role
            &&blackchpok_peer_id(&lookup.network,pin)==lookup.target){return Err(P::Discovery(E::Authority));}
        self.blackchpok_advance(clock()).map_err(P::Discovery)?;
        let mut report=BlackChpokDiscoverySearch{exact:None,attempted:0,failed:0,deferred:0};
        let mut visited=[false;BLACKCHPOK_EXCHANGE_SOURCE_MAX];
        let query=lookup.blackchpok_encode();
        loop{
            self.blackchpok_advance(clock()).map_err(P::Discovery)?;
            report.exact=self.table.hints.get(&lookup.target).copied().filter(|hint|hint.role==lookup.role);
            if report.exact.is_some(){return Ok(report);}
            // Do not consume a new window's credits for an already visited
            // source, even if the clock advances during this sweep.
            let result=self.blackchpok_poll_selected(&mut clock,gate,|this,now|{
                this.blackchpok_advance(now)?;
                let chosen=this.sources.iter().enumerate().filter(|(i,(_,credits))|
                    !visited[*i]&&*credits<BLACKCHPOK_EXCHANGE_BATCHES_PER_WINDOW&&now>=this.cooldowns[*i].0)
                    .min_by_key(|(i,(pin,_))|(this.cooldowns[*i].1,
                        blackchpok_distance(&lookup.target,&blackchpok_peer_id(&lookup.network,pin))))
                    .map(|(i,(pin,_))|(i,*pin));
                if let Some((i,pin))=chosen{visited[i]=true;Ok(Some(pin))}else{Ok(None)}
            },true,|pin,out|{report.attempted+=1;fetch(pin,&query,out)});
            match result{
                Ok(Some(items))=>{
                    if !items.iter().any(Result::is_ok){report.failed+=1;}
                }
                Ok(None)=>{
                    report.deferred=visited[..self.sources.len()].iter().filter(|seen|!**seen).count();
                    return Ok(report);
                }
                // A cooperative stop is not another failed route to try.
                Err(P::Transport(std::io::ErrorKind::Interrupted))=>return Err(P::Transport(std::io::ErrorKind::Interrupted)),
                Err(P::Transport(_))|Err(P::Discovery(E::Authority|E::Layout|E::Scope|E::Expired))=>report.failed+=1,
                Err(error)=>return Err(error),
            }
            if visited[..self.sources.len()].iter().all(|seen|*seen){
                self.blackchpok_advance(clock()).map_err(P::Discovery)?;
                report.exact=self.table.hints.get(&lookup.target).copied().filter(|hint|hint.role==lookup.role);
                return Ok(report);
            }
        }
    }

    fn blackchpok_receive_reserved(&mut self,now:u64,bytes:&[u8])
        ->Result<Vec<Result<BlackChpokDiscoveryHint,BlackChpokDiscoveryError>>,BlackChpokDiscoveryError>{
        use BlackChpokDiscoveryError as E;
        if bytes.len() < BLACKCHPOK_EXCHANGE_HEADER || bytes.len() > BLACKCHPOK_EXCHANGE_MAX_BYTES
            || !bytes.starts_with(BLACKCHPOK_EXCHANGE_DOMAIN) { return Err(E::Layout); }
        let offset = BLACKCHPOK_EXCHANGE_DOMAIN.len();
        if bytes[offset..offset+48] != self.table.network { return Err(E::Scope); }
        let count = usize::from(bytes[offset+48]);
        if count == 0 || count > BLACKCHPOK_EXCHANGE_RECORD_MAX
            || bytes.len() != BLACKCHPOK_EXCHANGE_HEADER + count * BLACKCHPOK_EXCHANGE_RECORD_BYTES {
            return Err(E::Layout);
        }
        let mut results = Vec::with_capacity(count);
        for record in bytes[BLACKCHPOK_EXCHANGE_HEADER..].chunks_exact(BLACKCHPOK_EXCHANGE_RECORD_BYTES) {
            let public: &[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES] =
                record[..BLACKCHPOK_ML_DSA_PUBLIC_BYTES].try_into().map_err(|_| E::Layout)?;
            let wire = &record[BLACKCHPOK_ML_DSA_PUBLIC_BYTES..];
            let pin: [u8;48] = digest(&SHA384, public).as_ref().try_into().expect("SHA-384 length");
            let Some(role) = self.targets.get(&pin) else { results.push(Err(E::Authority)); continue; };
            // Exact approved role remains enforced even after expiry, unlike
            // the lower-level live hint table's temporary role fence.
            let role_offset = BLACKCHPOK_DISCOVERY_DOMAIN.len() + 96;
            if wire[role_offset] != role.blackchpok_code() {
                results.push(Err(E::Scope));
                continue;
            }
            let admitted=self.table.blackchpok_admit(now,pin,public,wire);
            if let Ok(hint)=admitted{self.records.insert(hint.peer,record.to_vec());}
            results.push(admitted);
        }
        Ok(results)
    }

    /// Only independently approved authenticated recipients. Return the
    /// original publisher signatures; no endpoint, enrollment or renewal.
    /// The transport owner must bound I/O and retain its own send lease.
    pub fn blackchpok_relay_nearest(&mut self,now:u64,approved_recipient:[u8;48],
        authenticated_recipient:[u8;48],query:&[u8],
        gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate)
        ->Result<Option<Vec<u8>>,BlackChpokDiscoveryPollError>{
        let mut output=None;
        self.blackchpok_serve_lookup(now,approved_recipient,authenticated_recipient,query,gate,|body|{
            output=body.map(<[u8]>::to_vec);Ok(())
        })?;
        Ok(output)
    }

    /// Managed send keeps the reservation alive through the transport
    /// callback, including an explicit empty response. The transport must
    /// enforce its own deadline and stop on error; no effect retry here.
    pub fn blackchpok_serve_lookup(&mut self,now:u64,approved_recipient:[u8;48],
        authenticated_recipient:[u8;48],query:&[u8],
        gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
        send:impl FnOnce(Option<&[u8]>)->std::io::Result<()>)
        ->Result<(),BlackChpokDiscoveryPollError>{
        use BlackChpokDiscoveryPollError as P;
        use BlackChpokDiscoveryError as E;
        use crate::blackchpok_resource_gate::BlackChpokResourceLane;
        self.blackchpok_advance(now).map_err(P::Discovery)?;
        if approved_recipient==[0;48]||approved_recipient!=authenticated_recipient{return Err(P::Discovery(E::Authority));}
        if self.relay_requests>=BLACKCHPOK_DISCOVERY_ATTEMPTS{return Err(P::Discovery(E::Budget));}
        let lease=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,
            BLACKCHPOK_EXCHANGE_MAX_BYTES*2).map_err(P::Resource)?;
        self.relay_requests+=1;
        let lookup=BlackChpokDiscoveryLookup::blackchpok_decode(query).map_err(P::Discovery)?;
        if lookup.network!=self.table.network{return Err(P::Discovery(E::Scope));}
        lease.blackchpok_check().map_err(P::Resource)?;
        let mut nearest=self.table.hints.values().filter(|hint|hint.role==lookup.role).collect::<Vec<_>>();
        nearest.sort_unstable_by_key(|hint|blackchpok_distance(&lookup.target,&hint.peer));
        nearest.truncate(BLACKCHPOK_EXCHANGE_RECORD_MAX);
        if nearest.is_empty(){
            lease.blackchpok_check().map_err(P::Resource)?;
            send(None).map_err(|e|P::Transport(e.kind()))?;
            return lease.blackchpok_check().map_err(P::Resource);
        }
        let mut response=Vec::with_capacity(BLACKCHPOK_EXCHANGE_HEADER+nearest.len()*BLACKCHPOK_EXCHANGE_RECORD_BYTES);
        response.extend_from_slice(BLACKCHPOK_EXCHANGE_DOMAIN);response.extend_from_slice(&self.table.network);
        response.push(nearest.len() as u8);
        for hint in nearest{
            lease.blackchpok_check().map_err(P::Resource)?;
            response.extend_from_slice(self.records.get(&hint.peer).ok_or(P::Discovery(E::Layout))?);
        }
        lease.blackchpok_check().map_err(P::Resource)?;
        send(Some(&response)).map_err(|e|P::Transport(e.kind()))?;
        lease.blackchpok_check().map_err(P::Resource)
    }

    pub fn blackchpok_candidates(&mut self, now: u64, role: BlackChpokDiscoveryRole)
        -> Result<Vec<BlackChpokDiscoveryHint>, BlackChpokDiscoveryError> {
        self.blackchpok_advance(now)?;
        self.table.blackchpok_candidates(now, role)
    }
}

/// Shared role scheduler for an independently admitted transport host.
/// No sockets, keys, persistence, site, background thread or authority
/// creation. Product entrypoints must not start it without transport review.
pub struct BlackChpokRoleDiscovery{
    local_role:BlackChpokDiscoveryRole,
    stopped:bool,
    exchange:BlackChpokDiscoveryExchange,
    schedule:Vec<(BlackChpokDiscoveryLookup,u64,u32)>,
    cursor:usize,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokRoleDiscoveryTick{
    pub local_role:BlackChpokDiscoveryRole,
    pub target_role:BlackChpokDiscoveryRole,
    pub report:BlackChpokDiscoverySearch,
}
impl BlackChpokRoleDiscovery{
    pub fn blackchpok_new(network:[u8;48],local_role:BlackChpokDiscoveryRole,
        local_transport:[u8;48],local_discovery:[u8;48],sources:&[[u8;48]],
        targets:&[BlackChpokDiscoveryTarget],now:u64)->Result<Self,BlackChpokDiscoveryError>{
        use BlackChpokDiscoveryError as E;
        if local_transport==[0;48]||local_discovery==[0;48]||local_transport==local_discovery
            ||sources.iter().any(|pin|*pin==local_transport||*pin==local_discovery)
            ||targets.iter().any(|target|target.pin==local_discovery||target.pin==local_transport){
            return Err(E::Authority);
        }
        let exchange=BlackChpokDiscoveryExchange::blackchpok_new(network,sources,targets,now)?;
        let schedule=targets.iter().map(|target|Ok((BlackChpokDiscoveryLookup::blackchpok_for_pin(
            network,target.pin,target.role)?,now,0))).collect::<Result<Vec<_>,BlackChpokDiscoveryError>>()?;
        Ok(Self{local_role,stopped:false,exchange,schedule,cursor:0})
    }
    /// Sticky role shutdown. A new role instance requires fresh host
    /// admission; resetting a caller's signal cannot revive this session.
    fn blackchpok_observe_stop(&mut self,stop:&std::sync::atomic::AtomicBool)->bool{
        self.stopped|=stop.load(std::sync::atomic::Ordering::Acquire);
        self.stopped
    }
    /// Bootstrap an already authenticated source using the same cache,
    /// source credits and resource gate as subsequent target sweeps.
    pub fn blackchpok_bootstrap(&mut self,clock:impl FnMut()->u64,
        stop:&std::sync::atomic::AtomicBool,gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
        fetch:impl FnOnce([u8;48],&mut [u8])->std::io::Result<([u8;48],usize)>)
        ->Result<Option<Vec<Result<BlackChpokDiscoveryHint,BlackChpokDiscoveryError>>>,BlackChpokDiscoveryPollError>{
        use std::sync::atomic::Ordering;
        if self.blackchpok_observe_stop(stop){return Ok(None);}
        let result=self.exchange.blackchpok_poll_source(clock,gate,|pin,out|{
            if stop.load(Ordering::Acquire){return Err(std::io::ErrorKind::Interrupted.into());}
            let response=fetch(pin,out);
            if stop.load(Ordering::Acquire){return Err(std::io::ErrorKind::Interrupted.into());}
            response
        });
        if self.blackchpok_observe_stop(stop){return Ok(None);}
        result
    }
    /// Serve original signed records from this role's own verified cache.
    /// The host separately approves the recipient and supplies the actual
    /// authenticated pin. Shutdown prevents another send, not rollback of
    /// bytes already transmitted by an admitted callback.
    pub fn blackchpok_serve_lookup(&mut self,now:u64,
        stop:&std::sync::atomic::AtomicBool,approved_recipient:[u8;48],authenticated_recipient:[u8;48],
        query:&[u8],gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
        send:impl FnOnce(Option<&[u8]>)->std::io::Result<()>)
        ->Result<(),BlackChpokDiscoveryPollError>{
        use std::{io::ErrorKind as E,sync::atomic::Ordering};
        use BlackChpokDiscoveryPollError as P;
        if self.blackchpok_observe_stop(stop){return Err(P::Transport(E::Interrupted));}
        let result=self.exchange.blackchpok_serve_lookup(now,approved_recipient,authenticated_recipient,query,gate,|body|{
            if stop.load(Ordering::Acquire){return Err(E::Interrupted.into());}
            send(body)?;
            if stop.load(Ordering::Acquire){return Err(E::Interrupted.into());}
            Ok(())
        });
        if self.blackchpok_observe_stop(stop){return Err(P::Transport(E::Interrupted));}
        result
    }
    /// One due target per tick; all roles share the same admission,
    /// work credits and signed cache. A cached hint is not reachability.
    /// Only the host owns the clock, cancellation and transport.
    pub fn blackchpok_tick(&mut self,mut clock:impl FnMut()->u64,
        stop:&std::sync::atomic::AtomicBool,gate:&crate::blackchpok_resource_gate::BlackChpokResourceGate,
        mut fetch:impl FnMut([u8;48],&[u8],&mut [u8])->std::io::Result<([u8;48],usize)>)
        ->Result<Option<BlackChpokRoleDiscoveryTick>,BlackChpokDiscoveryPollError>{
        use BlackChpokDiscoveryPollError as P;
        use std::{io::ErrorKind as E,sync::atomic::Ordering};
        if self.blackchpok_observe_stop(stop){return Ok(None);}
        let now=clock();
        self.exchange.blackchpok_advance(now).map_err(P::Discovery)?;
        let mut selected=None;
        for _ in 0..self.schedule.len(){
            let i=self.cursor;
            self.cursor=(i+1)%self.schedule.len();
            if self.schedule[i].1<=now{selected=Some(i);break;}
        }
        let Some(i)=selected else{return Ok(None);};
        let (lookup,_,failures)=self.schedule[i];
        // Install a due-time fence before dispatch, including denied or
        // cancelled work. One external wake cannot create a busy loop.
        self.schedule[i].1=now.saturating_add(15);
        let result=self.exchange.blackchpok_lookup(lookup,&mut clock,gate,|pin,query,out|{
            if stop.load(Ordering::Acquire){return Err(E::Interrupted.into());}
            let response=fetch(pin,query,out);
            if stop.load(Ordering::Acquire){return Err(E::Interrupted.into());}
            response
        });
        let finished=clock();
        self.exchange.blackchpok_advance(finished).map_err(P::Discovery)?;
        if self.blackchpok_observe_stop(stop){return Ok(None);}
        let mut report=result?;
        // Check expiration again after the last transport/clock read.
        report.exact=report.exact.filter(|hint|hint.expires>finished);
        let (due,failures)=if let Some(hint)=report.exact{(hint.expires,0)}else{
            let failures=failures.saturating_add(1);
            (finished.saturating_add((15u64<<failures.saturating_sub(1).min(3)).min(120)),failures)
        };
        self.schedule[i]=(lookup,due,failures);
        Ok(Some(BlackChpokRoleDiscoveryTick{local_role:self.local_role,target_role:lookup.role,report}))
    }
    pub fn blackchpok_candidates(&mut self,now:u64,role:BlackChpokDiscoveryRole)
        ->Result<Vec<BlackChpokDiscoveryHint>,BlackChpokDiscoveryError>{
        if self.stopped{return Ok(Vec::new());}
        self.exchange.blackchpok_candidates(now,role)
    }
}

// BLACKCHPOK_AI: MODULE=BLACKCHPOK-ENDPOINT-OFFER; STATE=IMPLEMENTED_UNVERIFIED
// Recipient-specific, direct authenticated channel only. Never publish or
// relay this plaintext to a directory. Literal loopback review scope only.
const BLACKCHPOK_ENDPOINT_DOMAIN: &[u8] = b"BLACKCHPOK:DISCOVERY:ENDPOINT:v1\0";
pub const BLACKCHPOK_ENDPOINT_TTL: u64 = 30;
const BLACKCHPOK_ENDPOINT_MESSAGE_BYTES: usize = BLACKCHPOK_ENDPOINT_DOMAIN.len() + 4 * 48 + 1 + 32 + 8 + 19;
pub const BLACKCHPOK_ENDPOINT_WIRE_BYTES: usize = BLACKCHPOK_ENDPOINT_MESSAGE_BYTES + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

#[derive(Clone, Copy)]
pub struct BlackChpokEndpointScope {
    pub network: [u8;48],
    pub recipient: [u8;48],
    pub transport: [u8;48],
    pub publisher: [u8;48],
    pub role: BlackChpokDiscoveryRole,
    pub challenge: [u8;32],
}
impl BlackChpokEndpointScope {
    fn blackchpok_prefix(&self) -> Result<Vec<u8>, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if [self.network, self.recipient, self.transport, self.publisher].contains(&[0;48])
            || self.recipient == self.transport || self.publisher == self.transport
            || self.publisher == self.recipient || self.challenge == [0;32] { return Err(E::Scope); }
        let mut bytes = BLACKCHPOK_ENDPOINT_DOMAIN.to_vec();
        for value in [self.network, self.recipient, self.transport, self.publisher] {
            bytes.extend_from_slice(&value);
        }
        bytes.push(self.role.blackchpok_code());
        bytes.extend_from_slice(&self.challenge);
        Ok(bytes)
    }
}

fn blackchpok_endpoint_bytes(endpoint: std::net::SocketAddr) -> Result<[u8;19], BlackChpokDiscoveryError> {
    use std::net::SocketAddr;
    use BlackChpokDiscoveryError as E;
    if endpoint.port() == 0 || !endpoint.ip().is_loopback() { return Err(E::Scope); }
    let mut bytes = [0;19];
    match endpoint {
        SocketAddr::V4(addr) => {
            bytes[0] = 4;
            bytes[1..5].copy_from_slice(&addr.ip().octets());
        }
        SocketAddr::V6(addr) => {
            if addr.flowinfo() != 0 || addr.scope_id() != 0 { return Err(E::Layout); }
            bytes[0] = 6;
            bytes[1..17].copy_from_slice(&addr.ip().octets());
        }
    }
    bytes[17..].copy_from_slice(&endpoint.port().to_be_bytes());
    Ok(bytes)
}

fn blackchpok_decode_endpoint(bytes: &[u8]) -> Result<std::net::SocketAddr, BlackChpokDiscoveryError> {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    use BlackChpokDiscoveryError as E;
    if bytes.len() != 19 { return Err(E::Layout); }
    let port = u16::from_be_bytes(bytes[17..].try_into().map_err(|_| E::Layout)?);
    let addr = match bytes[0] {
        4 if bytes[5..17] == [0;12] => SocketAddr::from((Ipv4Addr::from(<[u8;4]>::try_from(&bytes[1..5]).map_err(|_| E::Layout)?), port)),
        6 => SocketAddr::from((Ipv6Addr::from(<[u8;16]>::try_from(&bytes[1..17]).map_err(|_| E::Layout)?), port)),
        _ => return Err(E::Layout),
    };
    if blackchpok_endpoint_bytes(addr)?.as_slice() != bytes { return Err(E::Layout); }
    Ok(addr)
}

/// Signing input for an independently approved discovery publisher.
/// The receiver's fresh challenge and exact recipient/target transport pins
/// are mandatory. Confidentiality comes from direct mutually pinned TLS,
/// not the signature. This API must not be used as a public DHT record.
pub fn blackchpok_endpoint_message(scope: BlackChpokEndpointScope, issued: u64,
    endpoint: std::net::SocketAddr) -> Result<Vec<u8>, BlackChpokDiscoveryError> {
    let mut bytes = scope.blackchpok_prefix()?;
    issued.checked_add(BLACKCHPOK_ENDPOINT_TTL).ok_or(BlackChpokDiscoveryError::Clock)?;
    bytes.extend_from_slice(&issued.to_be_bytes());
    bytes.extend_from_slice(&blackchpok_endpoint_bytes(endpoint)?);
    Ok(bytes)
}

/// One outstanding challenge; not Clone. The caller generates the challenge
/// using the approved CSPRNG and supplies its own trusted clock. Consumed on
/// success OR failure; no retry of untrusted data with the same challenge.
pub struct BlackChpokEndpointChallenge {
    scope: BlackChpokEndpointScope,
    created: u64,
}
impl BlackChpokEndpointChallenge {
    pub fn blackchpok_new(scope: BlackChpokEndpointScope, now: u64) -> Result<Self, BlackChpokDiscoveryError> {
        scope.blackchpok_prefix()?;
        now.checked_add(BLACKCHPOK_ENDPOINT_TTL).ok_or(BlackChpokDiscoveryError::Clock)?;
        Ok(Self { scope, created: now })
    }
    pub fn blackchpok_accept(self, now: u64, public: &[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
        wire: &[u8]) -> Result<BlackChpokEndpointGrant, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if now < self.created { return Err(E::Clock); }
        if now - self.created >= BLACKCHPOK_ENDPOINT_TTL { return Err(E::Expired); }
        if wire.len() != BLACKCHPOK_ENDPOINT_WIRE_BYTES { return Err(E::Layout); }
        let prefix = self.scope.blackchpok_prefix()?;
        if !wire.starts_with(&prefix) { return Err(E::Scope); }
        if digest(&SHA384, public).as_ref() != self.scope.publisher.as_slice() { return Err(E::Authority); }
        let offset = prefix.len();
        let issued = u64::from_be_bytes(wire[offset..offset+8].try_into().map_err(|_| E::Layout)?);
        if issued < self.created || issued > now { return Err(E::Expired); }
        let endpoint = blackchpok_decode_endpoint(&wire[offset+8..BLACKCHPOK_ENDPOINT_MESSAGE_BYTES])?;
        let signature = wire[BLACKCHPOK_ENDPOINT_MESSAGE_BYTES..].try_into().map_err(|_| E::Layout)?;
        blackchpok_verify_mldsa65(public, &wire[..BLACKCHPOK_ENDPOINT_MESSAGE_BYTES], signature)
            .map_err(|_| E::Signature)?;
        Ok(BlackChpokEndpointGrant { endpoint, network: self.scope.network, publisher: self.scope.publisher,
            role: self.scope.role, transport: self.scope.transport,
            accepted: now, expires: self.created + BLACKCHPOK_ENDPOINT_TTL })
    }
}

// BLACKCHPOK_AI: MODULE=BLACKCHPOK-OWNER-ROUTE-APPROVAL; STATE=IMPLEMENTED_UNVERIFIED
// Administrative route authorization only. No validator, wallet or finality power.
const BLACKCHPOK_OWNER_ROUTE_DOMAIN: &[u8] = b"BLACKCHPOK:OWNER:ROUTE-APPROVAL:v1\0";

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BlackChpokOwnerRoute {
    pub network: [u8;48],
    pub transport: [u8;48],
    pub publisher: [u8;48],
    pub role: BlackChpokDiscoveryRole,
    pub endpoint: std::net::SocketAddr,
    pub revision: u64,
}

/// Both independently enrolled credentials sign these exact bytes. The
/// revision is supplied from independent retained policy, never the offer.
/// This local review format must not be broadcast or stored in plaintext.
pub fn blackchpok_owner_route_message(route: BlackChpokOwnerRoute) -> Result<Vec<u8>, BlackChpokDiscoveryError> {
    use BlackChpokDiscoveryError as E;
    if [route.network, route.transport, route.publisher].contains(&[0;48])
        || route.transport == route.publisher || route.revision == 0 { return Err(E::Scope); }
    let mut bytes = BLACKCHPOK_OWNER_ROUTE_DOMAIN.to_vec();
    for pin in [route.network, route.transport, route.publisher] { bytes.extend_from_slice(&pin); }
    bytes.push(route.role.blackchpok_code());
    bytes.extend_from_slice(&blackchpok_endpoint_bytes(route.endpoint)?);
    bytes.extend_from_slice(&route.revision.to_be_bytes());
    Ok(bytes)
}

pub struct BlackChpokOwnerRouteApproval {
    route: BlackChpokOwnerRoute,
    owner_pin: [u8;48],
    device_pin: [u8;48],
}
impl BlackChpokOwnerRouteApproval {
    /// Both key pins and the current policy revision MUST be supplied from
    /// independent trusted local provisioning. No enrollment from packets.
    /// Standard TOTP is a separate local cabinet step-up, not this signature.
    pub fn blackchpok_verify(route: BlackChpokOwnerRoute, revision: u64,
        owner: &[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES], owner_pin: [u8;48],
        device: &[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES], device_pin: [u8;48],
        owner_signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES],
        device_signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES])
        -> Result<Self, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if revision != route.revision { return Err(E::Replay); }
        if owner_pin == device_pin || owner_pin == [0;48] || device_pin == [0;48]
            || [route.transport, route.publisher].contains(&owner_pin)
            || [route.transport, route.publisher].contains(&device_pin)
            || digest(&SHA384, owner).as_ref() != owner_pin.as_slice()
            || digest(&SHA384, device).as_ref() != device_pin.as_slice() { return Err(E::Authority); }
        let message = blackchpok_owner_route_message(route)?;
        blackchpok_verify_mldsa65(owner, &message, owner_signature).map_err(|_| E::Signature)?;
        blackchpok_verify_mldsa65(device, &message, device_signature).map_err(|_| E::Signature)?;
        Ok(Self { route, owner_pin, device_pin })
    }
}

// BLACKCHPOK_AI: MODULE=BLACKCHPOK-OWNER-POLICY; STATE=IMPLEMENTED_UNVERIFIED
// Exact independently retained full allowlist, not a discovery/finality oracle.
const BLACKCHPOK_OWNER_POLICY_DOMAIN: &[u8] = b"BLACKCHPOK:OWNER:ROUTE-POLICY:v1\0";
pub const BLACKCHPOK_OWNER_POLICY_MAX_REVISION: u64 = 4096;
const BLACKCHPOK_OWNER_POLICY_MAX_ROUTES: usize = 64;
const BLACKCHPOK_OWNER_POLICY_HEADER: usize = BLACKCHPOK_OWNER_POLICY_DOMAIN.len() + 3*48 + 8 + 48 + 1;
pub const BLACKCHPOK_OWNER_POLICY_MAX_BYTES: usize = BLACKCHPOK_OWNER_POLICY_HEADER +
    48*BLACKCHPOK_OWNER_POLICY_MAX_ROUTES + 2*BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokOwnerPolicyFloor {
    pub revision: u64,
    pub digest: [u8;48],
}

/// Trust is supplied independently of the policy bytes or any remote source.
pub struct BlackChpokOwnerPolicyTrust<'a> {
    pub network: [u8;48],
    pub owner: &'a [u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    pub owner_pin: [u8;48],
    pub device: &'a [u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],
    pub device_pin: [u8;48],
}
impl BlackChpokOwnerPolicyTrust<'_> {
    fn blackchpok_check(&self) -> Result<(), BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if [self.network, self.owner_pin, self.device_pin].contains(&[0;48])
            || self.owner_pin == self.device_pin
            || digest(&SHA384, self.owner).as_ref() != self.owner_pin.as_slice()
            || digest(&SHA384, self.device).as_ref() != self.device_pin.as_slice() { return Err(E::Authority); }
        Ok(())
    }
}

fn blackchpok_policy_header(trust: &BlackChpokOwnerPolicyTrust<'_>, revision: u64,
    prior: [u8;48], count: usize) -> Result<Vec<u8>, BlackChpokDiscoveryError> {
    use BlackChpokDiscoveryError as E;
    trust.blackchpok_check()?;
    if revision == 0 || revision > BLACKCHPOK_OWNER_POLICY_MAX_REVISION
        || (revision == 1) != (prior == [0;48]) || count > BLACKCHPOK_OWNER_POLICY_MAX_ROUTES {
        return Err(E::Layout);
    }
    let mut bytes = BLACKCHPOK_OWNER_POLICY_DOMAIN.to_vec();
    for pin in [trust.network, trust.owner_pin, trust.device_pin] { bytes.extend_from_slice(&pin); }
    bytes.extend_from_slice(&revision.to_be_bytes());
    bytes.extend_from_slice(&prior);
    bytes.push(count as u8);
    Ok(bytes)
}

fn blackchpok_route_commitment(route: BlackChpokOwnerRoute) -> Result<[u8;48], BlackChpokDiscoveryError> {
    Ok(digest(&SHA384, &blackchpok_owner_route_message(route)?).as_ref().try_into().expect("SHA-384 length"))
}

/// Full replacement allowlist; removing a route revokes it at the next
/// independently accepted floor. Empty is valid. Only commitments are
/// serialized, not literal addresses. These are NOT anonymity guarantees.
pub fn blackchpok_owner_policy_message(trust: &BlackChpokOwnerPolicyTrust<'_>, revision: u64,
    prior: [u8;48], routes: &[BlackChpokOwnerRoute]) -> Result<Vec<u8>, BlackChpokDiscoveryError> {
    use BlackChpokDiscoveryError as E;
    let mut bytes = blackchpok_policy_header(trust, revision, prior, routes.len())?;
    let mut commitments = Vec::with_capacity(routes.len());
    for route in routes {
        if route.network != trust.network || route.revision != revision
            || [route.transport, route.publisher].contains(&trust.owner_pin)
            || [route.transport, route.publisher].contains(&trust.device_pin) { return Err(E::Scope); }
        commitments.push(blackchpok_route_commitment(*route)?);
    }
    commitments.sort_unstable();
    if commitments.windows(2).any(|pair| pair[0] == pair[1]) { return Err(E::Layout); }
    for item in commitments { bytes.extend_from_slice(&item); }
    Ok(bytes)
}

/// A verified policy at an exact independently pinned signed-record digest.
pub struct BlackChpokOwnerPolicy {
    floor: BlackChpokOwnerPolicyFloor,
    prior: [u8;48],
    network: [u8;48],
    owner_pin: [u8;48],
    device_pin: [u8;48],
    commitments: Vec<[u8;48]>,
}
impl BlackChpokOwnerPolicy {
    pub fn blackchpok_verify(trust: &BlackChpokOwnerPolicyTrust<'_>, floor: BlackChpokOwnerPolicyFloor,
        bytes: &[u8]) -> Result<Self, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if bytes.len() < BLACKCHPOK_OWNER_POLICY_HEADER + 2*BLACKCHPOK_ML_DSA_SIGNATURE_BYTES
            || bytes.len() > BLACKCHPOK_OWNER_POLICY_MAX_BYTES { return Err(E::Layout); }
        let offset = BLACKCHPOK_OWNER_POLICY_DOMAIN.len() + 3*48 + 8;
        let prior = bytes[offset..offset+48].try_into().map_err(|_| E::Layout)?;
        let count = usize::from(bytes[offset+48]);
        let header = blackchpok_policy_header(trust, floor.revision, prior, count)?;
        let end = header.len() + count*48;
        if bytes.len() != end + 2*BLACKCHPOK_ML_DSA_SIGNATURE_BYTES || !bytes.starts_with(&header) {
            return Err(E::Scope);
        }
        if floor.digest == [0;48] || digest(&SHA384, bytes).as_ref() != floor.digest.as_slice() {
            return Err(E::Replay);
        }
        let commitments: Vec<[u8;48]> = bytes[header.len()..end].chunks_exact(48)
            .map(|chunk| chunk.try_into().expect("fixed chunk")).collect();
        if commitments.contains(&[0;48]) || commitments.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(E::Layout);
        }
        let mid = end + BLACKCHPOK_ML_DSA_SIGNATURE_BYTES;
        blackchpok_verify_mldsa65(trust.owner, &bytes[..end], bytes[end..mid].try_into().map_err(|_| E::Layout)?)
            .map_err(|_| E::Signature)?;
        blackchpok_verify_mldsa65(trust.device, &bytes[..end], bytes[mid..].try_into().map_err(|_| E::Layout)?)
            .map_err(|_| E::Signature)?;
        Ok(Self { floor, prior, network: trust.network, owner_pin: trust.owner_pin,
            device_pin: trust.device_pin, commitments })
    }
    pub fn blackchpok_floor(&self) -> BlackChpokOwnerPolicyFloor { self.floor }
    pub fn blackchpok_prior(&self) -> [u8;48] { self.prior }
    pub fn blackchpok_route_count(&self) -> usize { self.commitments.len() }

    fn blackchpok_authorize(&self, floor: BlackChpokOwnerPolicyFloor, approval: &BlackChpokOwnerRouteApproval)
        -> Result<(), BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if self.floor != floor || approval.route.revision != floor.revision { return Err(E::Replay); }
        if approval.route.network != self.network || approval.owner_pin != self.owner_pin
            || approval.device_pin != self.device_pin
            || self.commitments.binary_search(&blackchpok_route_commitment(approval.route)?).is_err() {
            return Err(E::Authority);
        }
        Ok(())
    }
}

/// A one-use local dial capability, not a TLS authentication result.
/// No Debug/Clone implementation, serialization or persistent address list.
pub struct BlackChpokEndpointGrant {
    endpoint: std::net::SocketAddr,
    network: [u8;48],
    publisher: [u8;48],
    role: BlackChpokDiscoveryRole,
    transport: [u8;48],
    accepted: u64,
    expires: u64,
}
impl BlackChpokEndpointGrant {
    pub fn blackchpok_take(self, now: u64, transport: [u8;48], floor: BlackChpokOwnerPolicyFloor,
        approval: &BlackChpokOwnerRouteApproval, policy: &BlackChpokOwnerPolicy)
        -> Result<std::net::SocketAddr, BlackChpokDiscoveryError> {
        use BlackChpokDiscoveryError as E;
        if now < self.accepted { return Err(E::Clock); }
        if now >= self.expires { return Err(E::Expired); }
        if transport != self.transport { return Err(E::Authority); }
        policy.blackchpok_authorize(floor, approval)?;
        if approval.route != (BlackChpokOwnerRoute { network: self.network, transport,
            publisher: self.publisher, role: self.role, endpoint: self.endpoint, revision: floor.revision }) {
            return Err(E::Authority);
        }
        Ok(self.endpoint)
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

    #[test]
    fn blackchpok_exchange_isolates_sources_and_pins_roles() {
        use BlackChpokDiscoveryError as E;
        use BlackChpokDiscoveryRole as R;
        let a = blackchpok_key();
        let b = blackchpok_key();
        let unapproved = blackchpok_key();
        let network = [1;48];
        let sources = [[8;48], [9;48]];
        let targets = [BlackChpokDiscoveryTarget { pin: blackchpok_pin(&a), role: R::Chain },
            BlackChpokDiscoveryTarget { pin: blackchpok_pin(&b), role: R::LightNode }];
        let mut exchange = BlackChpokDiscoveryExchange::blackchpok_new(network, &sources, &targets, 100).unwrap();
        let pa = blackchpok_public(&a);
        let pb = blackchpok_public(&b);
        let pu = blackchpok_public(&unapproved);
        let wa = blackchpok_wire(&a, network, R::Chain, 100);
        let wb = blackchpok_wire(&b, network, R::LightNode, 100);
        let wu = blackchpok_wire(&unapproved, network, R::Chain, 100);
        let wrong_role = blackchpok_wire(&a, network, R::Ide, 100);
        let batch = blackchpok_exchange_encode(network, &[(&pa, &wa), (&pu, &wu),
            (&pa, &wrong_role)]).unwrap();
        assert_eq!(exchange.blackchpok_next_source(100), Ok(Some(sources[0])));
        assert_eq!(exchange.blackchpok_next_source(100), Ok(Some(sources[1])));
        assert_eq!(exchange.blackchpok_receive(100, [7;48], &batch), Err(E::Authority));
        assert_eq!(exchange.blackchpok_receive(100, sources[0], &batch[..batch.len()-1]), Err(E::Layout));
        assert!(exchange.blackchpok_candidates(100, R::Chain).unwrap().is_empty());
        let results = exchange.blackchpok_receive(100, sources[0], &batch).unwrap();
        assert!(results[0].is_ok());
        assert_eq!(results[1], Err(E::Authority));
        assert_eq!(results[2], Err(E::Scope));
        assert_eq!(exchange.blackchpok_receive(100, sources[0], &batch), Err(E::Budget));
        assert_eq!(exchange.blackchpok_next_source(100), Ok(Some(sources[1])));
        let batch = blackchpok_exchange_encode(network, &[(&pb, &wb)]).unwrap();
        assert!(exchange.blackchpok_receive(100, sources[1], &batch).unwrap()[0].is_ok());
        assert_eq!(exchange.blackchpok_receive(100, sources[1], &batch).unwrap(), vec![Err(E::Replay)]);
        assert_eq!(exchange.blackchpok_next_source(159), Ok(None));
        assert_eq!(exchange.blackchpok_next_source(160), Ok(Some(sources[0])));
        assert_eq!(exchange.blackchpok_candidates(220, R::Chain).unwrap(), vec![]);
        let wrong_role = blackchpok_wire(&a, network, R::Ide, 220);
        let wrong = blackchpok_exchange_encode(network, &[(&pa, &wrong_role)]).unwrap();
        assert_eq!(exchange.blackchpok_receive(220, sources[0], &wrong).unwrap(), vec![Err(E::Scope)]);
        assert!(exchange.blackchpok_candidates(220, R::Ide).unwrap().is_empty());
        assert_eq!(exchange.blackchpok_next_source(219), Err(E::Clock));
    }

    #[test]
    fn blackchpok_managed_discovery_charges_failed_reads_and_respects_priority(){
        use crate::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit,BlackChpokResourceLane};
        use BlackChpokDiscoveryRole as R;
        use BlackChpokDiscoveryPollError as P;
        use BlackChpokDiscoveryError as E;
        let key=blackchpok_key();
        let network=[1;48];let sources=[[8;48],[9;48]];
        let target=BlackChpokDiscoveryTarget{pin:blackchpok_pin(&key),role:R::Chain};
        let mut exchange=BlackChpokDiscoveryExchange::blackchpok_new(network,&sources,&[target],100).unwrap();
        let gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        assert!(matches!(exchange.blackchpok_poll_source(||100,&gate,|_,_|panic!("disabled must not fetch")),Err(P::Resource(_))));
        gate.blackchpok_configure_optional(true).unwrap();
        assert_eq!(exchange.blackchpok_poll_source(||100,&gate,|pin,_|{
            assert_eq!(pin,sources[0]);Err(std::io::ErrorKind::TimedOut.into())
        }),Err(P::Transport(std::io::ErrorKind::TimedOut)));
        let wire=blackchpok_wire(&key,network,R::Chain,100);
        let batch=blackchpok_exchange_encode(network,&[(&blackchpok_public(&key),&wire)]).unwrap();
        assert_eq!(exchange.blackchpok_poll_source(||100,&gate,|pin,out|{
            assert_eq!(pin,sources[1]);out[..batch.len()].copy_from_slice(&batch);
            Ok((sources[0],batch.len()))
        }),Err(P::Discovery(E::Authority)));
        assert!(exchange.blackchpok_poll_source(||114,&gate,|_,_|panic!("cooldown")).unwrap().is_none());
        assert!(matches!(exchange.blackchpok_poll_source(||115,&gate,|pin,out|{
            assert_eq!(pin,sources[0]);
            let priority=gate.blackchpok_reserve(BlackChpokResourceLane::Priority,1).unwrap();
            drop(priority);
            out[..batch.len()].copy_from_slice(&batch);Ok((pin,batch.len()))
        }),Err(P::Resource(_))));
        assert!(exchange.blackchpok_candidates(115,R::Chain).unwrap().is_empty());
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,0);
        gate.blackchpok_configure_optional(true).unwrap();
        let outcomes=exchange.blackchpok_poll_source(||115,&gate,|pin,out|{
            assert_eq!(pin,sources[1]);out[..batch.len()].copy_from_slice(&batch);Ok((pin,batch.len()))
        }).unwrap().unwrap();
        assert!(outcomes[0].is_ok());
        assert!(exchange.blackchpok_poll_source(||159,&gate,|_,_|panic!("all credits spent")).unwrap().is_none());
        let mut late=BlackChpokDiscoveryExchange::blackchpok_new(network,&sources,&[target],100).unwrap();
        let clock=std::cell::Cell::new(159);
        assert_eq!(late.blackchpok_poll_source(||clock.get(),&gate,|pin,out|{
            out[..batch.len()].copy_from_slice(&batch);clock.set(160);Ok((pin,batch.len()))
        }),Err(P::Discovery(E::Expired)));
        assert!(late.blackchpok_candidates(160,R::Chain).unwrap().is_empty());
        assert_eq!(exchange.blackchpok_poll_source(||160,&gate,|pin,out|{
            out[..batch.len()].copy_from_slice(&batch);Ok((pin,batch.len()))
        }).unwrap().unwrap(),vec![Err(E::Replay)]);
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,0);
    }

    #[test]
    fn blackchpok_distributed_lookup_preserves_original_signatures_and_expiry(){
        use crate::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit};
        use BlackChpokDiscoveryRole as R;
        use BlackChpokDiscoveryError as E;
        use BlackChpokDiscoveryPollError as P;
        let network=[1;48];
        let keys=(0..6).map(|_|blackchpok_key()).collect::<Vec<_>>();
        let targets=keys.iter().map(|key|BlackChpokDiscoveryTarget{pin:blackchpok_pin(key),role:R::Chain}).collect::<Vec<_>>();
        let gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        let query=BlackChpokDiscoveryLookup::blackchpok_for_pin(network,targets[5].pin,R::Chain).unwrap();
        let request=query.blackchpok_encode();
        assert_eq!(BlackChpokDiscoveryLookup::blackchpok_decode(&request),Ok(query));
        for n in 0..request.len(){assert!(BlackChpokDiscoveryLookup::blackchpok_decode(&request[..n]).is_err());}
        let mut first=BlackChpokDiscoveryExchange::blackchpok_new(network,&[[8;48]],&targets,100).unwrap();
        for group in keys.chunks(3){
            let records=group.iter().map(|key|(blackchpok_public(key),blackchpok_wire(key,network,R::Chain,100))).collect::<Vec<_>>();
            let refs=records.iter().map(|(public,wire)|(public,wire.as_slice())).collect::<Vec<_>>();
            let batch=blackchpok_exchange_encode(network,&refs).unwrap();
            assert!(first.blackchpok_receive(100,[8;48],&batch).unwrap().iter().all(Result::is_ok));
        }
        assert_eq!(first.records.len(),6);
        assert!(first.records.values().map(Vec::len).sum::<usize>()<=BLACKCHPOK_RELAY_CACHE_MAX_BYTES);
        assert!(matches!(first.blackchpok_relay_nearest(100,[9;48],[9;48],&request,&gate),Err(P::Resource(_))));
        gate.blackchpok_configure_optional(true).unwrap();
        assert_eq!(first.blackchpok_relay_nearest(100,[9;48],[7;48],&request,&gate),Err(P::Discovery(E::Authority)));
        let wrong=BlackChpokDiscoveryLookup::blackchpok_new([2;48],query.target,R::Chain).unwrap().blackchpok_encode();
        assert_eq!(first.blackchpok_relay_nearest(100,[9;48],[9;48],&wrong,&gate),Err(P::Discovery(E::Scope)));
        let batch=first.blackchpok_relay_nearest(100,[9;48],[9;48],&request,&gate).unwrap().unwrap();
        assert_eq!(batch.len(),BLACKCHPOK_EXCHANGE_MAX_BYTES);
        let mut second=BlackChpokDiscoveryExchange::blackchpok_new(network,&[[9;48]],&targets,100).unwrap();
        let accepted=second.blackchpok_receive(100,[9;48],&batch).unwrap();
        assert_eq!(accepted[0].unwrap().peer,query.target);
        assert!(accepted.iter().all(Result::is_ok));
        let forwarded=second.blackchpok_relay_nearest(101,[10;48],[10;48],&request,&gate).unwrap().unwrap();
        assert_eq!(forwarded,batch);
        let mut last=BlackChpokDiscoveryExchange::blackchpok_new(network,&[[10;48]],&targets[5..],101).unwrap();
        let accepted=last.blackchpok_receive(101,[10;48],&forwarded).unwrap();
        assert_eq!(accepted[0].unwrap().peer,query.target);
        assert!(accepted[1..].iter().all(|item|*item==Err(E::Authority)));
        assert_eq!(last.records.len(),1);
        assert_eq!(last.blackchpok_receive(102,[10;48],&forwarded).unwrap()[0],Err(E::Replay));
        assert!(second.blackchpok_relay_nearest(220,[10;48],[10;48],&request,&gate).unwrap().is_none());
        assert!(second.records.is_empty());
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,0);
    }

    #[test]
    fn blackchpok_iterative_lookup_falls_back_without_enrolling_sources(){
        use crate::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit,BlackChpokResourceLane};
        use BlackChpokDiscoveryRole as R;
        use BlackChpokDiscoveryPollError as P;
        use BlackChpokDiscoveryError as E;
        let network=[1;48];let key=blackchpok_key();let public=blackchpok_public(&key);
        let target=BlackChpokDiscoveryTarget{pin:blackchpok_pin(&key),role:R::Chain};
        let query=BlackChpokDiscoveryLookup::blackchpok_for_pin(network,target.pin,R::Chain).unwrap();
        let sources=[[2;48],[3;48],[4;48]];
        let mut client=BlackChpokDiscoveryExchange::blackchpok_new(network,&sources,&[target],100).unwrap();
        let gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        let wire=blackchpok_wire(&key,network,R::Chain,100);
        let batch=blackchpok_exchange_encode(network,&[(&public,&wire)]).unwrap();
        let mut contacted=Vec::new();
        assert!(matches!(client.blackchpok_lookup(query,||100,&gate,|_,_,_|panic!("disabled")),Err(P::Resource(_))));
        gate.blackchpok_configure_optional(true).unwrap();
        let result=client.blackchpok_lookup(query,||100,&gate,|pin,request,out|{
            assert!(sources.contains(&pin)&&!contacted.contains(&pin));
            assert_eq!(BlackChpokDiscoveryLookup::blackchpok_decode(request),Ok(query));
            contacted.push(pin);
            match contacted.len(){
                1=>Err(std::io::ErrorKind::ConnectionReset.into()),
                2=>Ok((pin,0)),
                _=>{out[..batch.len()].copy_from_slice(&batch);Ok((pin,batch.len()))}
            }
        }).unwrap();
        assert_eq!((result.attempted,result.failed),(3,2));
        assert_eq!(result.exact.unwrap().peer,query.target);
        assert_eq!(client.blackchpok_lookup(query,||101,&gate,|_,_,_|panic!("cached")).unwrap().attempted,0);
        let unknown=BlackChpokDiscoveryLookup::blackchpok_new(network,[9;48],R::Chain).unwrap();
        assert_eq!(client.blackchpok_lookup(unknown,||101,&gate,|_,_,_|panic!("unknown target")),Err(P::Discovery(E::Authority)));
        // Expired cache, source loss: no false exact result and no unbounded retry.
        let result=client.blackchpok_lookup(query,||220,&gate,|pin,_,_|Ok((pin,0))).unwrap();
        assert_eq!((result.exact,result.attempted,result.failed),(None,3,3));
        let result=client.blackchpok_lookup(query,||221,&gate,|_,_,_|panic!("cooldown")).unwrap();
        assert_eq!((result.attempted,result.deferred),(0,3));
        // A live serving reservation persists through the callback.
        let mut relay=BlackChpokDiscoveryExchange::blackchpok_new(network,&[[8;48]],&[target],100).unwrap();
        relay.blackchpok_receive(100,[8;48],&batch).unwrap();
        let request=query.blackchpok_encode();
        let error=relay.blackchpok_serve_lookup(100,[5;48],[5;48],&request,&gate,|body|{
            assert_eq!(body,Some(batch.as_slice()));
            assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,1);
            let priority=gate.blackchpok_reserve(BlackChpokResourceLane::Priority,1).unwrap();
            drop(priority);Ok(())
        });
        assert!(matches!(error,Err(P::Resource(_))));
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,0);
    }

    #[test]
    fn blackchpok_lookup_response_framing_bounds_and_distinguishes_empty(){
        use std::io::{Cursor,ErrorKind};
        let mut empty=Vec::new();
        blackchpok_write_lookup_response(&mut empty,None).unwrap();
        let mut buffer=vec![0;BLACKCHPOK_EXCHANGE_MAX_BYTES];
        assert_eq!(blackchpok_read_lookup_response(&mut empty.as_slice(),&mut buffer).unwrap(),0);
        assert_eq!(blackchpok_read_lookup_response(&mut &b""[..],&mut buffer).unwrap_err().kind(),ErrorKind::UnexpectedEof);
        let body=vec![7;BLACKCHPOK_EXCHANGE_MAX_BYTES];
        let mut wire=Vec::new();
        blackchpok_write_lookup_response(&mut wire,Some(&body)).unwrap();
        wire.extend_from_slice(b"next");
        let mut stream=Cursor::new(wire);
        assert_eq!(blackchpok_read_lookup_response(&mut stream,&mut buffer).unwrap(),body.len());
        assert_eq!(buffer,body);
        assert_eq!(&stream.get_ref()[stream.position() as usize..],b"next");
        for len in [1,BLACKCHPOK_EXCHANGE_MAX_BYTES+1,usize::MAX.min(u32::MAX as usize)]{
            let mut bad=BLACKCHPOK_LOOKUP_RESPONSE_DOMAIN.to_vec();
            bad.extend_from_slice(&(len as u32).to_be_bytes());
            assert_eq!(blackchpok_read_lookup_response(&mut bad.as_slice(),&mut buffer).unwrap_err().kind(),ErrorKind::InvalidData);
        }
    }

    #[test]
    fn blackchpok_role_scheduler_fairness_expiry_and_stop(){
        use crate::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit};
        use BlackChpokDiscoveryRole as R;
        use std::sync::atomic::{AtomicBool,Ordering};
        let network=[1;48];let roles=[R::Chain,R::LightNode,R::Ide];
        let keys=roles.iter().map(|_|blackchpok_key()).collect::<Vec<_>>();
        let targets=keys.iter().zip(roles).map(|(key,role)|BlackChpokDiscoveryTarget{pin:blackchpok_pin(key),role}).collect::<Vec<_>>();
        let gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        gate.blackchpok_configure_optional(true).unwrap();
        for local in roles{
            let mut session=BlackChpokRoleDiscovery::blackchpok_new(network,local,[6;48],[7;48],
                &[[8;48],[9;48]],&targets,100).unwrap();
            let stop=AtomicBool::new(false);
            // All targets share two credits per source. Fairly visit
            // each target without creating separate budget pools.
            for (i,role) in roles.into_iter().enumerate(){
                let public=blackchpok_public(&keys[i]);
                let wire=blackchpok_wire(&keys[i],network,role,100);
                let batch=blackchpok_exchange_encode(network,&[(&public,&wire)]).unwrap();
                let result=session.blackchpok_tick(||100,&stop,&gate,|pin,query,out|{
                    assert_eq!(BlackChpokDiscoveryLookup::blackchpok_decode(query).unwrap().role,role);
                    out[..batch.len()].copy_from_slice(&batch);Ok((pin,batch.len()))
                }).unwrap().unwrap();
                assert_eq!(result.local_role,local);
                assert_eq!(result.target_role,role);
                assert!(result.report.exact.is_some());
            }
            assert!(session.blackchpok_tick(||101,&stop,&gate,|_,_,_|panic!("not due")).unwrap().is_none());
            let mut calls=0;
            assert!(session.blackchpok_tick(||220,&stop,&gate,|_,_,_|{
                calls+=1;stop.store(true,Ordering::Release);Err(std::io::ErrorKind::ConnectionReset.into())
            }).unwrap().is_none());
            assert_eq!(calls,1);
            assert!(session.blackchpok_candidates(220,R::Chain).unwrap().is_empty());
            assert!(session.blackchpok_tick(||221,&stop,&gate,|_,_,_|panic!("stopped")).unwrap().is_none());
            assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,0);
        }
        assert!(BlackChpokRoleDiscovery::blackchpok_new(network,R::Ide,[8;48],[7;48],
            &[[8;48]],&targets,100).is_err());
    }

    #[test]
    fn blackchpok_role_bootstrap_relay_shutdown_and_fresh_admission(){
        use crate::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit};
        use BlackChpokDiscoveryRole as R;
        use BlackChpokDiscoveryPollError as P;
        use std::sync::atomic::{AtomicBool,Ordering};
        let network=[1;48];let key=blackchpok_key();let public=blackchpok_public(&key);
        let target=BlackChpokDiscoveryTarget{pin:blackchpok_pin(&key),role:R::Chain};
        let query=BlackChpokDiscoveryLookup::blackchpok_for_pin(network,target.pin,R::Chain).unwrap().blackchpok_encode();
        let wire=blackchpok_wire(&key,network,R::Chain,100);
        let batch=blackchpok_exchange_encode(network,&[(&public,&wire)]).unwrap();
        let gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        gate.blackchpok_configure_optional(true).unwrap();
        let stop=AtomicBool::new(false);
        let mut relay=BlackChpokRoleDiscovery::blackchpok_new(network,R::LightNode,[6;48],[7;48],&[[8;48]],&[target],100).unwrap();
        assert!(relay.blackchpok_bootstrap(||100,&stop,&gate,|pin,out|{
            out[..batch.len()].copy_from_slice(&batch);Ok((pin,batch.len()))
        }).unwrap().unwrap()[0].is_ok());
        relay.blackchpok_serve_lookup(100,&stop,[9;48],[9;48],&query,&gate,|body|{
            assert_eq!(body,Some(batch.as_slice()));
            assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,1);
            Ok(())
        }).unwrap();
        let error=relay.blackchpok_serve_lookup(101,&stop,[9;48],[9;48],&query,&gate,|_|{
            stop.store(true,Ordering::Release);Ok(())
        });
        assert_eq!(error,Err(P::Transport(std::io::ErrorKind::Interrupted)));
        stop.store(false,Ordering::Release);
        assert!(relay.blackchpok_candidates(101,R::Chain).unwrap().is_empty());
        assert!(relay.blackchpok_tick(||101,&stop,&gate,|_,_,_|panic!("stopped")).unwrap().is_none());
        assert!(relay.blackchpok_bootstrap(||101,&stop,&gate,|_,_|panic!("stopped")).unwrap().is_none());
        assert!(relay.blackchpok_serve_lookup(101,&stop,[9;48],[9;48],&query,&gate,|_|panic!("stopped")).is_err());
        let mut fresh=BlackChpokRoleDiscovery::blackchpok_new(network,R::Ide,[6;48],[7;48],&[[8;48]],&[target],101).unwrap();
        assert!(fresh.blackchpok_candidates(101,R::Chain).unwrap().is_empty());
        let clock=std::cell::Cell::new(159);
        let mut calls=0;
        assert!(fresh.blackchpok_tick(||clock.get(),&stop,&gate,|_,_,_|{
            calls+=1;clock.set(160);stop.store(true,Ordering::Release);
            Err(std::io::ErrorKind::Interrupted.into())
        }).unwrap().is_none());
        assert_eq!(calls,1);
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,0);
    }

    #[test]
    fn blackchpok_lookup_serving_budget_is_bounded(){
        use crate::blackchpok_resource_gate::{BlackChpokResourceGate,BlackChpokResourceLimit};
        use BlackChpokDiscoveryRole as R;
        use BlackChpokDiscoveryError as E;
        use BlackChpokDiscoveryPollError as P;
        let mut exchange=BlackChpokDiscoveryExchange::blackchpok_new([1;48],&[[2;48]],
            &[BlackChpokDiscoveryTarget{pin:[3;48],role:R::Chain}],100).unwrap();
        let gate=BlackChpokResourceGate::blackchpok_new(
            BlackChpokResourceLimit{bytes:BLACKCHPOK_EXCHANGE_MAX_BYTES*2+1,slots:2},
            BlackChpokResourceLimit{bytes:1,slots:1}).unwrap();
        gate.blackchpok_configure_optional(true).unwrap();
        for _ in 0..BLACKCHPOK_DISCOVERY_ATTEMPTS{
            assert_eq!(exchange.blackchpok_relay_nearest(100,[4;48],[4;48],&[],&gate),Err(P::Discovery(E::Layout)));
        }
        let query=BlackChpokDiscoveryLookup::blackchpok_new([1;48],[5;48],R::Chain).unwrap().blackchpok_encode();
        assert_eq!(exchange.blackchpok_relay_nearest(159,[4;48],[4;48],&query,&gate),Err(P::Discovery(E::Budget)));
        assert!(exchange.blackchpok_relay_nearest(160,[4;48],[4;48],&query,&gate).unwrap().is_none());
    }

    #[test]
    fn blackchpok_exchange_bounds_and_global_budget_reservation() {
        use BlackChpokDiscoveryError as E;
        use BlackChpokDiscoveryRole as R;
        assert_eq!(BLACKCHPOK_EXCHANGE_SOURCE_MAX * BLACKCHPOK_EXCHANGE_BATCHES_PER_WINDOW
            * BLACKCHPOK_EXCHANGE_RECORD_MAX, BLACKCHPOK_DISCOVERY_ATTEMPTS);
        let sources: Vec<_> = (1..=8).map(|n| [n;48]).collect();
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let pin = blackchpok_pin(&key);
        let targets = [BlackChpokDiscoveryTarget { pin, role: R::Chain }];
        let network = [99;48];
        assert!(BlackChpokDiscoveryExchange::blackchpok_new(network, &[], &targets, 0).is_err());
        assert!(BlackChpokDiscoveryExchange::blackchpok_new(network, &[sources[0];2], &targets, 0).is_err());
        assert!(BlackChpokDiscoveryExchange::blackchpok_new(network, &sources, &[targets[0];2], 0).is_err());
        assert!(BlackChpokDiscoveryExchange::blackchpok_new(network, &[pin], &targets, 0).is_err());
        let mut exchange = BlackChpokDiscoveryExchange::blackchpok_new(network, &sources, &targets, 0).unwrap();
        let wire = blackchpok_wire(&key, network, R::Chain, 0);
        let record = (&public, wire.as_slice());
        assert!(blackchpok_exchange_encode(network, &[]).is_err());
        assert!(blackchpok_exchange_encode(network, &[record;5]).is_err());
        let batch = blackchpok_exchange_encode(network, &[record;4]).unwrap();
        assert_eq!(batch.len(), BLACKCHPOK_EXCHANGE_MAX_BYTES);
        // 64 bounded attempts across eight distinct local source identities.
        for source in &sources {
            for _ in 0..2 {
                let results = exchange.blackchpok_receive(0, *source, &batch).unwrap();
                assert_eq!(results.len(), 4);
                assert!(results.iter().all(|r| r.is_ok() || *r == Err(E::Replay)));
            }
            assert_eq!(exchange.blackchpok_receive(0, *source, &batch), Err(E::Budget));
        }
        assert_eq!(exchange.blackchpok_next_source(59), Ok(None));
        assert!(exchange.blackchpok_next_source(60).unwrap().is_some());
        let wrong = blackchpok_exchange_encode([98;48], &[record]).unwrap();
        assert_eq!(exchange.blackchpok_receive(60, sources[0], &wrong), Err(E::Scope));
        let mut extra = batch;
        extra.push(0);
        assert_eq!(exchange.blackchpok_receive(60, sources[0], &extra), Err(E::Layout));
        assert_eq!(exchange.blackchpok_receive(60, sources[0], &extra), Err(E::Budget));
    }

    fn blackchpok_test_route_approval(scope: BlackChpokEndpointScope, endpoint: std::net::SocketAddr)
        -> (BlackChpokOwnerRouteApproval, BlackChpokOwnerPolicy) {
        let owner = blackchpok_key();
        let device = blackchpok_key();
        let route = BlackChpokOwnerRoute { network: scope.network, transport: scope.transport,
            publisher: scope.publisher, role: scope.role, endpoint, revision: 1 };
        let message = blackchpok_owner_route_message(route).unwrap();
        let op = blackchpok_public(&owner);
        let dp = blackchpok_public(&device);
        let trust = BlackChpokOwnerPolicyTrust { network: scope.network, owner: &op, owner_pin: blackchpok_pin(&owner), device: &dp, device_pin: blackchpok_pin(&device) };
        let approval = BlackChpokOwnerRouteApproval::blackchpok_verify(route, 1, &op,
            trust.owner_pin, &dp, trust.device_pin, &blackchpok_sign(&owner, &message), &blackchpok_sign(&device, &message)).unwrap();
        let mut bytes = blackchpok_owner_policy_message(&trust, 1, [0;48], &[route]).unwrap();
        let os = blackchpok_sign(&owner, &bytes);
        let ds = blackchpok_sign(&device, &bytes);
        bytes.extend_from_slice(&os);
        bytes.extend_from_slice(&ds);
        let floor = BlackChpokOwnerPolicyFloor { revision: 1, digest: digest(&SHA384, &bytes).as_ref().try_into().unwrap() };
        (approval, BlackChpokOwnerPolicy::blackchpok_verify(&trust, floor, &bytes).unwrap())
    }

    #[test]
    fn blackchpok_owner_route_requires_two_exact_independent_signatures() {
        use BlackChpokDiscoveryError as E;
        let owner = blackchpok_key();
        let device = blackchpok_key();
        let route = BlackChpokOwnerRoute { network: [1;48], transport: [2;48], publisher: [3;48],
            role: BlackChpokDiscoveryRole::Chain, endpoint: "127.0.0.1:1234".parse().unwrap(), revision: 7 };
        let message = blackchpok_owner_route_message(route).unwrap();
        let os = blackchpok_sign(&owner, &message);
        let ds = blackchpok_sign(&device, &message);
        let verify = |route, revision, signature: &[u8;BLACKCHPOK_ML_DSA_SIGNATURE_BYTES]|
            BlackChpokOwnerRouteApproval::blackchpok_verify(route, revision, &blackchpok_public(&owner),
                blackchpok_pin(&owner), &blackchpok_public(&device), blackchpok_pin(&device), &os, signature);
        assert!(verify(route, 7, &ds).is_ok());
        assert!(matches!(verify(route, 8, &ds), Err(E::Replay)));
        assert!(matches!(verify(route, 7, &os), Err(E::Signature)));
        assert!(matches!(verify(BlackChpokOwnerRoute { endpoint: "127.0.0.1:1235".parse().unwrap(),
            ..route }, 7, &ds), Err(E::Signature)));
        assert!(matches!(verify(BlackChpokOwnerRoute { network: [9;48], ..route }, 7, &ds), Err(E::Signature)));
        assert!(matches!(verify(BlackChpokOwnerRoute { transport: [9;48], ..route }, 7, &ds), Err(E::Signature)));
        assert!(matches!(verify(BlackChpokOwnerRoute { publisher: [9;48], ..route }, 7, &ds), Err(E::Signature)));
        assert!(matches!(verify(BlackChpokOwnerRoute { role: BlackChpokDiscoveryRole::LightNode, ..route }, 7, &ds), Err(E::Signature)));
        assert!(matches!(verify(BlackChpokOwnerRoute { revision: 8, ..route }, 8, &ds), Err(E::Signature)));
        assert!(matches!(BlackChpokOwnerRouteApproval::blackchpok_verify(route, 7, &blackchpok_public(&owner),
            blackchpok_pin(&owner), &blackchpok_public(&device), [8;48], &os, &ds), Err(E::Authority)));
        assert!(matches!(BlackChpokOwnerRouteApproval::blackchpok_verify(route, 7, &blackchpok_public(&owner),
            blackchpok_pin(&owner), &blackchpok_public(&owner), blackchpok_pin(&owner), &os, &os), Err(E::Authority)));
    }

    #[test]
    fn blackchpok_owner_policy_revocation_and_exact_floor() {
        use BlackChpokDiscoveryError as E;
        let owner = blackchpok_key();
        let device = blackchpok_key();
        let op = blackchpok_public(&owner);
        let dp = blackchpok_public(&device);
        let trust = BlackChpokOwnerPolicyTrust { network: [1;48], owner: &op, owner_pin: blackchpok_pin(&owner),
            device: &dp, device_pin: blackchpok_pin(&device) };
        let route = BlackChpokOwnerRoute { network: trust.network, transport: [2;48], publisher: [3;48],
            role: BlackChpokDiscoveryRole::Chain, endpoint: "127.0.0.1:1234".parse().unwrap(), revision: 1 };
        let sign_policy = |revision, prior, routes: &[BlackChpokOwnerRoute]| {
            let mut bytes = blackchpok_owner_policy_message(&trust, revision, prior, routes).unwrap();
            let os = blackchpok_sign(&owner, &bytes);
            let ds = blackchpok_sign(&device, &bytes);
            bytes.extend_from_slice(&os);
            bytes.extend_from_slice(&ds);
            let floor = BlackChpokOwnerPolicyFloor { revision, digest: digest(&SHA384, &bytes).as_ref().try_into().unwrap() };
            (floor, bytes)
        };
        let sign_route = |route: BlackChpokOwnerRoute| {
            let message = blackchpok_owner_route_message(route).unwrap();
            BlackChpokOwnerRouteApproval::blackchpok_verify(route, route.revision, &op, trust.owner_pin, &dp,
                trust.device_pin, &blackchpok_sign(&owner, &message), &blackchpok_sign(&device, &message)).unwrap()
        };
        let (first, bytes) = sign_policy(1, [0;48], &[route]);
        let initial = BlackChpokOwnerPolicy::blackchpok_verify(&trust, first, &bytes).unwrap();
        let approval = sign_route(route);
        assert_eq!(initial.blackchpok_authorize(first, &approval), Ok(()));
        assert!(blackchpok_owner_policy_message(&trust, 1, [0;48], &[route, route]).is_err());
        let (second, revoked) = sign_policy(2, first.digest, &[]);
        let current = BlackChpokOwnerPolicy::blackchpok_verify(&trust, second, &revoked).unwrap();
        assert_eq!(current.blackchpok_route_count(), 0);
        assert_eq!(current.blackchpok_prior(), first.digest);
        assert_eq!(initial.blackchpok_authorize(second, &approval), Err(E::Replay));
        assert_eq!(current.blackchpok_authorize(second, &approval), Err(E::Replay));
        // Even a newly signed standalone address cannot bypass the allowlist.
        assert_eq!(current.blackchpok_authorize(second, &sign_route(BlackChpokOwnerRoute { revision: 2, ..route })), Err(E::Authority));
        assert!(BlackChpokOwnerPolicy::blackchpok_verify(&trust, second, &bytes).is_err());
        let mut forged = revoked.clone();
        *forged.last_mut().unwrap() ^= 1;
        let bad = BlackChpokOwnerPolicyFloor { revision: 2, digest: digest(&SHA384, &forged).as_ref().try_into().unwrap() };
        assert!(matches!(BlackChpokOwnerPolicy::blackchpok_verify(&trust, bad, &forged), Err(E::Signature)));
        for len in 0..revoked.len() {
            assert!(BlackChpokOwnerPolicy::blackchpok_verify(&trust, second, &revoked[..len]).is_err());
        }
    }

    #[test]
    fn blackchpok_endpoint_exact_recipient_challenge_and_transport() {
        use BlackChpokDiscoveryError as E;
        let key = blackchpok_key();
        let public = blackchpok_public(&key);
        let scope = BlackChpokEndpointScope { network: [1;48], recipient: [2;48], transport: [3;48],
            publisher: blackchpok_pin(&key), role: BlackChpokDiscoveryRole::LightNode, challenge: [4;32] };
        for endpoint in ["127.0.0.1:1234", "[::1]:1234"] {
            let endpoint = endpoint.parse().unwrap();
            let (approval, policy) = blackchpok_test_route_approval(scope, endpoint);
            let floor = policy.blackchpok_floor();
            let mut wire = blackchpok_endpoint_message(scope, 101, endpoint).unwrap();
            let signature = blackchpok_sign(&key, &wire);
            wire.extend_from_slice(&signature);
            let accept = |scope, now, bytes: &[u8]| BlackChpokEndpointChallenge::blackchpok_new(scope, 100)
                .unwrap().blackchpok_accept(now, &public, bytes);
            assert_eq!(accept(scope, 101, &wire).unwrap().blackchpok_take(102, scope.transport, floor, &approval, &policy), Ok(endpoint));
            assert_eq!(accept(scope, 101, &wire).unwrap().blackchpok_take(130, scope.transport, floor, &approval, &policy), Err(E::Expired));
            assert_eq!(accept(scope, 101, &wire).unwrap().blackchpok_take(102, [9;48], floor, &approval, &policy), Err(E::Authority));
            assert_eq!(accept(scope, 101, &wire).unwrap().blackchpok_take(100, scope.transport, floor, &approval, &policy), Err(E::Clock));
            assert_eq!(accept(scope, 101, &wire).unwrap().blackchpok_take(102, scope.transport, BlackChpokOwnerPolicyFloor { revision: 2, ..floor }, &approval, &policy), Err(E::Replay));
            let (other, _) = blackchpok_test_route_approval(scope, "127.0.0.1:4321".parse().unwrap());
            assert_eq!(accept(scope, 101, &wire).unwrap().blackchpok_take(102, scope.transport, floor, &other, &policy), Err(E::Authority));
            for changed in [
                BlackChpokEndpointScope { recipient: [9;48], ..scope },
                BlackChpokEndpointScope { challenge: [9;32], ..scope },
                BlackChpokEndpointScope { network: [9;48], ..scope },
                BlackChpokEndpointScope { transport: [9;48], ..scope },
                BlackChpokEndpointScope { role: BlackChpokDiscoveryRole::Chain, ..scope },
            ] { assert!(matches!(accept(changed, 101, &wire), Err(E::Scope))); }
            assert!(matches!(accept(scope, 99, &wire), Err(E::Clock)));
            assert!(matches!(accept(scope, 100, &wire), Err(E::Expired)));
            assert!(matches!(accept(scope, 130, &wire), Err(E::Expired)));
            assert!(matches!(accept(scope, 101, &wire[..wire.len()-1]), Err(E::Layout)));
            *wire.last_mut().unwrap() ^= 1;
            assert!(matches!(accept(scope, 101, &wire), Err(E::Signature)));
        }
    }

    #[test]
    fn blackchpok_endpoint_rejects_nonreview_routes_and_wrong_key() {
        let key = blackchpok_key();
        let wrong = blackchpok_public(&blackchpok_key());
        let scope = BlackChpokEndpointScope { network: [1;48], recipient: [2;48], transport: [3;48],
            publisher: blackchpok_pin(&key), role: BlackChpokDiscoveryRole::Chain, challenge: [4;32] };
        for address in ["0.0.0.0:1", "192.0.2.1:1", "127.0.0.1:0", "[::]:1", "[::ffff:127.0.0.1]:1"] {
            assert!(blackchpok_endpoint_message(scope, 100, address.parse().unwrap()).is_err());
        }
        let mut wire = blackchpok_endpoint_message(scope, 100, "127.0.0.1:1234".parse().unwrap()).unwrap();
        let signature = blackchpok_sign(&key, &wire);
        wire.extend_from_slice(&signature);
        assert!(matches!(BlackChpokEndpointChallenge::blackchpok_new(scope, 100).unwrap()
            .blackchpok_accept(100, &wrong, &wire), Err(BlackChpokDiscoveryError::Authority)));
        assert!(BlackChpokEndpointChallenge::blackchpok_new(scope, u64::MAX).is_err());
        assert!(BlackChpokEndpointChallenge::blackchpok_new(BlackChpokEndpointScope { challenge: [0;32], ..scope }, 100).is_err());
        let mut invalid = blackchpok_endpoint_bytes("127.0.0.1:1234".parse().unwrap()).unwrap();
        invalid[5] = 1;
        assert!(blackchpok_decode_endpoint(&invalid).is_err());
    }
}

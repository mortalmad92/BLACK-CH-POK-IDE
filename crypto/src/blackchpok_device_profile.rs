//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-DEVICE-PROFILE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: explicit create-only provisioning of a pinned Device Service profile.
//! INVARIANT: retain exact public authority and random binding before initialization.
//! BOUNDARY: trusted local provisioner and independently protected roots, no automatic
//! key creation, real USB admission, wallet authority or live Chain activation.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use super::*;
use super::blackchpok_device_service::{BlackChpokDeviceService,BlackChpokDeviceStatus};
use crate::BLACKCHPOK_ML_DSA_PUBLIC_BYTES;
use aws_lc_rs::rand::{SecureRandom,SystemRandom};
use BlackChpokDeviceError as E;

pub(super) const BLACKCHPOK_PROFILE_DOMAIN:&[u8]=b"BLACKCHPOK:DEVICE:HOST-PROFILE:v1\0";
pub const BLACKCHPOK_PROFILE_BYTES:usize=BLACKCHPOK_PROFILE_DOMAIN.len()+48+48+32+8+48
    +BLACKCHPOK_ML_DSA_PUBLIC_BYTES+8+48+8+48;

pub(super) fn blackchpok_profile_initial(binding:&BlackChpokDeviceBinding)->Result<BlackChpokDeviceStatus,E>{
    let bytes=blackchpok_registry_record(binding.blackchpok_digest()?,false,[0;48]);
    Ok(BlackChpokDeviceStatus{registry:blackchpok_registry_head(1,&bytes),progress:binding.genesis})
}
pub(super) fn blackchpok_profile_encode(binding:&BlackChpokDeviceBinding,authority:&[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES])
    ->Result<Vec<u8>,E>{
    if *authority==[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]{return Err(E::Denied);}
    let initial=blackchpok_profile_initial(binding)?;
    let mut bytes=BLACKCHPOK_PROFILE_DOMAIN.to_vec();
    bytes.extend_from_slice(&binding.id);bytes.extend_from_slice(&binding.genesis.record_digest);
    bytes.extend_from_slice(&binding.account);bytes.extend_from_slice(&binding.budget.to_be_bytes());
    bytes.extend_from_slice(&binding.salt);bytes.extend_from_slice(authority);
    bytes.extend_from_slice(&initial.registry.revision.to_be_bytes());
    bytes.extend_from_slice(&initial.registry.digest);
    bytes.extend_from_slice(&initial.progress.height.to_be_bytes());
    bytes.extend_from_slice(&initial.progress.record_digest);
    Ok(bytes)
}
/// The returned digest is the independently retained initial floor.
/// An existing generation is never silently selected or replaced.
pub struct BlackChpokProfileReceipt{
    pub digest:[u8;48],pub status:BlackChpokDeviceStatus,
}
/// Read-only preflight before native credential creation or recovery.
    /// No marker or key is created. A separate trusted host provisions ACLs.
pub fn blackchpok_preflight_device_profile(profile:&Path,roots:[&Path;3],vault:&Path,
    genesis:BlackChpokPhaseArchiveFloor,account:BlackChpokAccountId,budget:u64)->Result<(),E>{
    // Fixed nonsecret placeholders validate the same scope and budget
    // invariants before consuming randomness or invoking a credential store.
    BlackChpokDeviceBinding{id:[1;48],genesis,account,budget,salt:[2;48]}.blackchpok_digest()?;
    let paths=[profile,roots[0],roots[1],roots[2],vault];
    let canonical=paths.map(|path|blackchpok_checked_root(path).map_err(|e|E::Io(e.kind())));
    let [a,b,c,d,v]=canonical;let paths=[a?,b?,c?,d?,v?];
    for i in 0..paths.len(){for j in i+1..paths.len(){
        if paths[i].starts_with(&paths[j])||paths[j].starts_with(&paths[i]){return Err(E::Scope);}
    }}
    for path in &paths[..4]{
        if fs::read_dir(path).map_err(|e|E::Io(e.kind()))?.next().is_some(){return Err(E::Conflict);}
    }
    Ok(())
}
/// Explicit one-time trusted setup, no OS credential access. Profile root
/// and all three authority roots must already exist and be private and
/// empty. First write the immutable profile, then initialize the service.
/// On interruption, preserve every file; exact existing service may be
/// opened with the independently retained profile pin. Partial authority
/// provisioning is not repaired by this function.
pub fn blackchpok_provision_device_profile(profile:&Path,roots:[&Path;3],
    genesis:BlackChpokPhaseArchiveFloor,account:BlackChpokAccountId,budget:u64,
    authority:[u8;BLACKCHPOK_ML_DSA_PUBLIC_BYTES],consent:bool)
    ->Result<BlackChpokProfileReceipt,E>{
    if !consent{return Err(E::Denied);}
    let mut paths=Vec::with_capacity(4);
    for path in [profile,roots[0],roots[1],roots[2]]{
        paths.push(blackchpok_checked_root(path).map_err(|e|E::Io(e.kind()))?);
    }
    for i in 0..paths.len(){for j in i+1..paths.len(){
        if paths[i].starts_with(&paths[j])||paths[j].starts_with(&paths[i]){return Err(E::Scope);}
    }}
    // OS provisioning must independently protect these directories and
    // exclude removable storage. Empty paths are not hardware attestation.
    for path in &paths{
        if fs::read_dir(path).map_err(|e|E::Io(e.kind()))?.next().is_some(){return Err(E::Conflict);}
    }
    let mut binding=BlackChpokDeviceBinding{id:[0;48],genesis,account,budget,salt:[0;48]};
    let rng=SystemRandom::new();
    rng.fill(&mut binding.id).map_err(|_|E::Denied)?;
    rng.fill(&mut binding.salt).map_err(|_|E::Denied)?;
    let bytes=blackchpok_profile_encode(&binding,&authority)?;
    let expected=blackchpok_profile_initial(&binding)?;
    let pin=digest(&SHA384,&bytes).as_ref().try_into().expect("SHA-384 width");
    let lease=BlackChpokStorageLease::blackchpok_claim(&paths[0]).map_err(|e|E::Io(e.kind()))?;
    if blackchpok_candidate_count(&lease.root,1).map_err(E::Directory)?!=0{return Err(E::Conflict);}
    blackchpok_store_candidate(&lease.root,1,&bytes).map_err(E::Storage)?;
    blackchpok_resync_candidate(&lease.root,1,&bytes).map_err(E::Storage)?;
    let service=BlackChpokDeviceService::blackchpok_initialize(
        [paths[1].as_path(),paths[2].as_path(),paths[3].as_path()],binding,authority,true)?;
    let status=service.blackchpok_status()?;
    if status!=expected{return Err(E::Conflict);}
    Ok(BlackChpokProfileReceipt{digest:pin,status})
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_profile_encoding_binds_initial_registry(){
        let binding=BlackChpokDeviceBinding{id:[1;48],genesis:BlackChpokPhaseArchiveFloor{height:0,record_digest:[2;48]},
            account:[3;32],budget:1024,salt:[4;48]};
        let authority=[5;BLACKCHPOK_ML_DSA_PUBLIC_BYTES];
        let bytes=blackchpok_profile_encode(&binding,&authority).unwrap();
        assert_eq!(bytes.len(),BLACKCHPOK_PROFILE_BYTES);
        let expected=blackchpok_profile_initial(&binding).unwrap();
        assert_eq!(&bytes[bytes.len()-104..bytes.len()-56],&expected.registry.digest);
        assert!(blackchpok_profile_encode(&binding,&[0;BLACKCHPOK_ML_DSA_PUBLIC_BYTES]).is_err());
        assert!(blackchpok_provision_device_profile(Path::new("unused"),[Path::new("unused");3],
            binding.genesis,binding.account,binding.budget,authority,false).is_err());
    }
}

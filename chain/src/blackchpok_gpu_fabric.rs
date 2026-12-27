//! First-party BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-GPU-FABRIC; STATE=IMPLEMENTED_UNVERIFIED
//! Pure placement preview; no allocation, execution, network or spending.
use std::collections::BTreeSet;
pub const BLACKCHPOK_GPU_MAX_LAYERS: usize = 512;
pub const BLACKCHPOK_GPU_MAX_DEVICES: usize = 16;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokGpuError { Invalid, Overflow, Capacity, Budget }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokGpuLayer { pub weights:u64, pub kv_per_token:u64 }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokGpuDevice {
    pub identity:[u8;48], pub model:[u8;48], pub backend:[u8;48],
    pub free:u64, pub owner_reserve:u64, pub scratch:u64, pub max_context:u32,
    pub observed:u64, pub valid_until:u64, pub admitted:bool, pub local:bool,
    pub max_ms:u64, pub rate_per_second:u128,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokGpuStage { pub device:[u8;48], pub start:usize, pub end:usize,
    pub bytes:u64, pub maximum_charge:u128 }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BlackChpokGpuPreview { pub stages:Vec<BlackChpokGpuStage>, pub maximum_charge:u128 }
/// Trusted host supplies exact artifact/backend commitments and independently
/// observed roster in topology order. Fixed-order maximal-prefix placement
/// inherited from STABLE; no latency optimality or physical identity claim.
pub fn blackchpok_plan_layers(model:[u8;48], backend:[u8;48], layers:&[BlackChpokGpuLayer],
    devices:&[BlackChpokGpuDevice], context:u32, max_context:u32, now:u64,
    allow_local:bool, budget:u128, decimals:u8) -> Result<BlackChpokGpuPreview,BlackChpokGpuError> {
    use BlackChpokGpuError as E;
    let cap=super::blackchpok_native_cap(decimals).map_err(|_| E::Invalid)?;
    if model==[0;48] || backend==[0;48] || context==0 || context>max_context
        || layers.is_empty() || layers.len()>BLACKCHPOK_GPU_MAX_LAYERS
        || devices.is_empty() || devices.len()>BLACKCHPOK_GPU_MAX_DEVICES || budget>cap {return Err(E::Invalid);}
    let mut ids=BTreeSet::new();
    for d in devices {
        if d.identity==[0;48] || !ids.insert(d.identity) || d.max_ms==0 || d.max_ms>86_400_000
            || d.rate_per_second>cap || (d.local && d.rate_per_second!=0)
            || d.valid_until<=d.observed {return Err(E::Invalid);}
    }
    let mut sizes=Vec::with_capacity(layers.len());
    for l in layers {
        if l.weights==0 {return Err(E::Invalid);}
        sizes.push(l.weights.checked_add(l.kv_per_token.checked_mul(u64::from(context)).ok_or(E::Overflow)?).ok_or(E::Overflow)?);
    }
    let mut stages=Vec::new(); let mut cursor=0; let mut total=0u128;
    for d in devices {
        if !d.admitted || d.model!=model || d.backend!=backend || d.max_context<context
            || now<d.observed || now>=d.valid_until || (d.local && !allow_local) {continue;}
        let usable=d.free.saturating_sub(d.owner_reserve).saturating_sub(d.scratch);
        let start=cursor; let mut used=0u64;
        while cursor<sizes.len() && sizes[cursor]<=usable-used {used+=sizes[cursor];cursor+=1;}
        if start==cursor {continue;}
        let charge=d.rate_per_second.checked_mul(u128::from(d.max_ms)).ok_or(E::Overflow)?.div_ceil(1000);
        total=total.checked_add(charge).ok_or(E::Overflow)?;
        if total>budget {return Err(E::Budget);}
        stages.push(BlackChpokGpuStage {device:d.identity,start,end:cursor,bytes:used.checked_add(d.scratch).ok_or(E::Overflow)?,maximum_charge:charge});
        if cursor==sizes.len() {return Ok(BlackChpokGpuPreview {stages,maximum_charge:total});}
    }
    Err(E::Capacity)
}
#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    const BLACKCHPOK_MIB:u64=1024*1024;
    fn blackchpok_device(id:u8,free:u64)->BlackChpokGpuDevice {
        BlackChpokGpuDevice {identity:[id;48],model:[1;48],backend:[2;48],free:free*BLACKCHPOK_MIB,
            owner_reserve:20*BLACKCHPOK_MIB,scratch:20*BLACKCHPOK_MIB,max_context:4096,
            observed:1,valid_until:10,admitted:true,local:false,max_ms:1500,rate_per_second:101}
    }
    #[test]
    fn blackchpok_inherited_fit_and_budget() {
        let layers=[BlackChpokGpuLayer {weights:100*BLACKCHPOK_MIB,kv_per_token:1024};6];
        let devices=[blackchpok_device(1,250),blackchpok_device(2,460)];
        let plan=blackchpok_plan_layers([1;48],[2;48],&layers,&devices,1024,4096,2,false,304,8).unwrap();
        assert_eq!(plan.stages.iter().map(|s|(s.start,s.end)).collect::<Vec<_>>(),vec![(0,2),(2,6)]);
        assert_eq!(plan.maximum_charge,304);
        assert_eq!(blackchpok_plan_layers([1;48],[2;48],&layers,&devices,1024,4096,2,false,303,8),Err(BlackChpokGpuError::Budget));
        assert_eq!(blackchpok_plan_layers([1;48],[2;48],&layers,&devices,1024,4096,10,false,304,8),Err(BlackChpokGpuError::Capacity));
    }
    #[test]
    fn blackchpok_inherited_local_kv_duplicate_and_overflow() {
        let layers=[BlackChpokGpuLayer {weights:100*BLACKCHPOK_MIB,kv_per_token:1024};6];
        let a=BlackChpokGpuDevice {local:true,rate_per_second:0,..blackchpok_device(1,250)};
        let b=blackchpok_device(2,460);
        let plan=|d:&[BlackChpokGpuDevice],ctx,local| blackchpok_plan_layers([1;48],[2;48],&layers,d,ctx,4096,2,local,1000,8);
        assert!(plan(&[a,b],1024,false).is_err()); assert!(plan(&[a,b],1024,true).is_ok());
        assert_eq!(plan(&[b,b],1,false),Err(BlackChpokGpuError::Invalid));
        assert!(plan(&[blackchpok_device(1,244),blackchpok_device(2,448)],1,false).is_ok());
        assert!(plan(&[blackchpok_device(1,244),blackchpok_device(2,448)],4096,false).is_err());
        assert!(plan(&[BlackChpokGpuDevice {backend:[3;48],..b}],1,false).is_err());
        assert_eq!(blackchpok_plan_layers([1;48],[2;48],&[BlackChpokGpuLayer {weights:u64::MAX,kv_per_token:1}],&[b],1,1,2,false,1000,8),Err(BlackChpokGpuError::Overflow));
    }
}

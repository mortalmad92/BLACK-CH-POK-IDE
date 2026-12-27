//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-RESOURCE-GATE; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: shared in-process RAM and concurrent work admission with reserved priority capacity.
//! INVARIANT: optional work cannot borrow priority reserve; cancellation never frees live leases.
//! BOUNDARY: cooperative callers use one trusted host gate; no OS hard limit, cross-process,
//! persistent disk quota, bandwidth shaping, GPU cancellation or physical resource measurement.
//! HANDOFF: docs/blackchpok_handoff.md

use std::sync::Mutex;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokResourceLane { Priority, Optional }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackChpokResourceError { Invalid, Capacity, Disabled, Stopped, Poisoned }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokResourceLimit { pub bytes:usize,pub slots:usize }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BlackChpokResourceSnapshot {
    pub priority:BlackChpokResourceLimit,pub optional:BlackChpokResourceLimit,
    pub optional_enabled:bool,
}
struct BlackChpokResourceState {
    priority:BlackChpokResourceLimit, optional:BlackChpokResourceLimit,
    enabled:bool, generation:u64,
}
pub struct BlackChpokResourceGate {
    priority_limit:BlackChpokResourceLimit, optional_limit:BlackChpokResourceLimit,
    state:Mutex<BlackChpokResourceState>,
}
pub struct BlackChpokResourceLease<'a> {
    gate:&'a BlackChpokResourceGate,lane:BlackChpokResourceLane,bytes:usize,generation:u64,
}
impl BlackChpokResourceGate {
    pub fn blackchpok_new(total:BlackChpokResourceLimit,priority:BlackChpokResourceLimit)
        ->Result<Self,BlackChpokResourceError>{
        use BlackChpokResourceError as E;
        if priority.bytes==0||priority.slots==0||priority.bytes>total.bytes||priority.slots>total.slots{
            return Err(E::Invalid);
        }
        let zero=BlackChpokResourceLimit{bytes:0,slots:0};
        Ok(Self{priority_limit:priority,optional_limit:BlackChpokResourceLimit{
            bytes:total.bytes-priority.bytes,slots:total.slots-priority.slots},
            state:Mutex::new(BlackChpokResourceState{priority:zero,optional:zero,enabled:false,generation:0})})
    }
    /// Trusted local policy only. Revocation is cooperative and never
    /// credits memory/slots before the actual work owner drops its lease.
    pub fn blackchpok_configure_optional(&self,enabled:bool)->Result<(),BlackChpokResourceError>{
        use BlackChpokResourceError as E;
        let mut s=self.state.lock().map_err(|_|E::Poisoned)?;
        if enabled && s.priority.slots!=0{return Err(E::Disabled);}
        if s.enabled!=enabled {
            s.enabled=false;
            s.generation=s.generation.checked_add(1).ok_or(E::Poisoned)?;
            s.enabled=enabled;
        }
        Ok(())
    }
    /// Called before allocation or work dispatch. Independent priority reserve
    /// ensures saturation of optional work cannot block this admission.
    /// Priority demand invalidates optional leases even if admission fails.
    pub fn blackchpok_reserve(&self,lane:BlackChpokResourceLane,bytes:usize)
        ->Result<BlackChpokResourceLease<'_>,BlackChpokResourceError>{
        use BlackChpokResourceError as E;
        if bytes==0{return Err(E::Invalid);}
        let mut s=self.state.lock().map_err(|_|E::Poisoned)?;
        let limit=match lane {
            BlackChpokResourceLane::Priority=>{
                // Disable optional admission until a fresh local policy
                // decision following priority demand, not merely release.
                s.enabled=false;
                s.generation=s.generation.checked_add(1).ok_or(E::Poisoned)?;
                self.priority_limit
            }
            BlackChpokResourceLane::Optional=>{
                if !s.enabled||s.priority.slots!=0{return Err(E::Disabled);}
                self.optional_limit
            }
        };
        let generation=s.generation;
        let used=match lane {BlackChpokResourceLane::Priority=>&mut s.priority,
            BlackChpokResourceLane::Optional=>&mut s.optional};
        let next=used.bytes.checked_add(bytes).ok_or(E::Capacity)?;
        let slots=used.slots.checked_add(1).ok_or(E::Capacity)?;
        if next>limit.bytes||slots>limit.slots{return Err(E::Capacity);}
        *used=BlackChpokResourceLimit{bytes:next,slots};
        Ok(BlackChpokResourceLease{gate:self,lane,bytes,generation})
    }
    pub fn blackchpok_snapshot(&self)->Result<BlackChpokResourceSnapshot,BlackChpokResourceError>{
        let s=self.state.lock().map_err(|_|BlackChpokResourceError::Poisoned)?;
        Ok(BlackChpokResourceSnapshot{priority:s.priority,optional:s.optional,optional_enabled:s.enabled})
    }
}
impl BlackChpokResourceLease<'_>{
    /// Check before every bounded operation, and again before exposing output.
    /// No physical interruption or rollback of already disclosed bytes.
    pub fn blackchpok_check(&self)->Result<(),BlackChpokResourceError>{
        use BlackChpokResourceError as E;
        let s=self.gate.state.lock().map_err(|_|E::Poisoned)?;
        if self.lane==BlackChpokResourceLane::Optional
            &&(!s.enabled||s.priority.slots!=0||s.generation!=self.generation){return Err(E::Stopped);}
        Ok(())
    }
}
impl Drop for BlackChpokResourceLease<'_>{
    fn drop(&mut self){
        // Poison is fail closed: no further admissions or work checks.
        if let Ok(mut s)=self.gate.state.lock(){
            let used=match self.lane{BlackChpokResourceLane::Priority=>&mut s.priority,
                BlackChpokResourceLane::Optional=>&mut s.optional};
            used.bytes-=self.bytes;used.slots-=1;
        }
    }
}

#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_priority_reserve_survives_optional_saturation_and_revocation(){
        use BlackChpokResourceError as E;
        use BlackChpokResourceLane as L;
        let gate=BlackChpokResourceGate::blackchpok_new(BlackChpokResourceLimit{bytes:100,slots:3},
            BlackChpokResourceLimit{bytes:40,slots:1}).unwrap();
        assert!(matches!(gate.blackchpok_reserve(L::Optional,1),Err(E::Disabled)));
        gate.blackchpok_configure_optional(true).unwrap();
        let a=gate.blackchpok_reserve(L::Optional,30).unwrap();
        let b=gate.blackchpok_reserve(L::Optional,30).unwrap();
        assert!(matches!(gate.blackchpok_reserve(L::Optional,1),Err(E::Capacity)));
        let priority=gate.blackchpok_reserve(L::Priority,40).unwrap();
        assert_eq!(a.blackchpok_check(),Err(E::Stopped));
        assert_eq!(b.blackchpok_check(),Err(E::Stopped));
        assert!(priority.blackchpok_check().is_ok());
        assert_eq!(gate.blackchpok_configure_optional(true),Err(E::Disabled));
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.bytes,60);
        drop(priority);
        assert!(matches!(gate.blackchpok_reserve(L::Optional,1),Err(E::Disabled)));
        gate.blackchpok_configure_optional(true).unwrap();
        assert!(matches!(gate.blackchpok_reserve(L::Optional,1),Err(E::Capacity)));
        drop(a);
        let fresh=gate.blackchpok_reserve(L::Optional,30).unwrap();
        assert!(fresh.blackchpok_check().is_ok());
        assert_eq!(b.blackchpok_check(),Err(E::Stopped));
        drop(b);drop(fresh);
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional,BlackChpokResourceLimit{bytes:0,slots:0});
    }
    #[test]
    fn blackchpok_concurrent_quota_is_atomic(){
        let gate=BlackChpokResourceGate::blackchpok_new(BlackChpokResourceLimit{bytes:8,slots:2},
            BlackChpokResourceLimit{bytes:4,slots:1}).unwrap();
        gate.blackchpok_configure_optional(true).unwrap();
        let barrier=std::sync::Barrier::new(8);
        let hold=std::sync::Barrier::new(8);
        std::thread::scope(|scope|{
            let mut threads=Vec::new();
            for _ in 0..8{
                let gate=&gate;let barrier=&barrier;let hold=&hold;
                threads.push(scope.spawn(move||{
                    barrier.wait();
                    let lease=gate.blackchpok_reserve(BlackChpokResourceLane::Optional,4);
                    hold.wait();
                    lease.is_ok()
                }));
            }
            assert_eq!(threads.into_iter().map(|t|usize::from(t.join().unwrap())).sum::<usize>(),1);
        });
        assert_eq!(gate.blackchpok_snapshot().unwrap().optional.slots,0);
    }
}

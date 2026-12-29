//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-AUTONOMOUS-POLICY; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Pure scoped task scheduling and dependency/recovery fences.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_autonomous_policy.rs.
//! Pure shared scheduling decisions; never executes tasks or touches files.
#![forbid(unsafe_code)]
pub const BLACKCHPOK_MAX_ORDER: usize = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokPhase { Off, Running, Stopping }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BlackChpokDecision { Off, StopWait, StopFinish, Wait, Run, RecoveryFence, Seed }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlackChpokFacts {
    pub phase: BlackChpokPhase,
    pub busy: bool,
    pub recovery_blocked: bool,
    pub has_recovery: bool,
    pub has_pending: bool,
    pub idle: bool,
}

pub fn blackchpok_decide(f: BlackChpokFacts) -> BlackChpokDecision {
    use BlackChpokDecision::*;
    match (f.phase, f.busy, f.recovery_blocked, f.has_recovery, f.has_pending, f.idle) {
        (BlackChpokPhase::Off, ..) => Off,
        (BlackChpokPhase::Stopping, true, ..) => StopWait,
        (BlackChpokPhase::Stopping, ..) => StopFinish,
        (_, true, ..) => Wait,
        (_, _, true, false, ..) => RecoveryFence,
        (_, _, true, true, ..) | (_, _, _, _, true, _) => Run,
        (_, _, _, _, _, true) => Wait,
        _ => Seed,
    }
}

pub fn blackchpok_decision(flags: &[u8]) -> Result<u8, &'static str> {
    if flags.len() != 6 || flags[0] > 2 || flags[1..].iter().any(|&v| v > 1) {
        return Err("Invalid autonomous flags");
    }
    let phase = match flags[0] { 0 => BlackChpokPhase::Off, 1 => BlackChpokPhase::Running, _ => BlackChpokPhase::Stopping };
    Ok(blackchpok_decide(BlackChpokFacts { phase, busy: flags[1] != 0, recovery_blocked: flags[2] != 0,
        has_recovery: flags[3] != 0, has_pending: flags[4] != 0, idle: flags[5] != 0 }) as u8)
}

pub fn blackchpok_migration_order(repairs: usize, pending: usize) -> Result<Vec<u8>, &'static str> {
    let size = repairs.checked_add(pending).filter(|&n| n <= BLACKCHPOK_MAX_ORDER)
        .ok_or("Migration order exceeds bound")?;
    let mut out = Vec::with_capacity(size);
    for i in 0..repairs.max(pending) {
        if i < repairs { out.push(0); }
        if i < pending { out.push(1); }
    }
    Ok(out)
}

pub const BLACKCHPOK_GRAPH_NODES: usize = 8192;
pub const BLACKCHPOK_GRAPH_EDGES: usize = 262144;
pub const BLACKCHPOK_GRAPH_WIRE: usize = 4 * (2 + BLACKCHPOK_GRAPH_NODES + BLACKCHPOK_GRAPH_EDGES);

/// Migration advisory mode never authorizes execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokGraphMode { Strict, MigrationAdvisory }

/// Direct Rust entry point; original index determines scheduling priority.
pub fn blackchpok_order_indices(rows: &[Vec<usize>], mode: BlackChpokGraphMode) -> Result<Vec<usize>, &'static str> {
    use std::collections::BTreeSet;
    let n = rows.len();
    if n > BLACKCHPOK_GRAPH_NODES { return Err("Graph bounds"); }
    let mut deps = Vec::with_capacity(n);
    let mut reverse = vec![Vec::new(); n];
    let mut edges = 0usize;
    for (node, row) in rows.iter().enumerate() {
        edges = edges.checked_add(row.len()).ok_or("Graph bounds")?;
        if edges > BLACKCHPOK_GRAPH_EDGES || row.len() > n { return Err("Graph bounds"); }
        let mut set = BTreeSet::new();
        for &dep in row {
            if dep >= n || !set.insert(dep) { return Err("Invalid graph edge"); }
            reverse[dep].push(node);
        }
        deps.push(set);
    }
    let mut remaining: BTreeSet<usize> = (0..n).collect();
    let mut ready: BTreeSet<usize> = (0..n).filter(|&i| deps[i].is_empty()).collect();
    let mut ordered = Vec::with_capacity(n);
    let mut positions = vec![usize::MAX; n];
    let mut chain = Vec::new();
    while let Some(&first) = remaining.first() {
        let node = if let Some(node) = ready.pop_first() {
            node
        } else {
            if mode == BlackChpokGraphMode::Strict { return Err("Cyclic blackchpok_task graph"); }
            let mut current = first;
            chain.clear();
            while positions[current] == usize::MAX {
                positions[current] = chain.len();
                chain.push(current);
                current = *deps[current].first().ok_or("Invalid graph state")?;
            }
            let node = *chain[positions[current]..].iter().min().ok_or("Invalid graph cycle")?;
            for &i in &chain { positions[i] = usize::MAX; }
            node
        };
        remaining.remove(&node);
        ordered.push(node);
        for &consumer in &reverse[node] {
            if remaining.contains(&consumer) {
                deps[consumer].remove(&node);
                if deps[consumer].is_empty() { ready.insert(consumer); }
            }
        }
    }
    Ok(ordered)
}

/// Existing blackchpok_wire ABI delegates to the same graph algorithm.
pub fn blackchpok_dependency_order(raw: &[u8]) -> Result<Vec<u8>, &'static str> {
    if raw.len() > BLACKCHPOK_GRAPH_WIRE || raw.len() % 4 != 0 { return Err("Invalid graph blackchpok_wire"); }
    let mut words = raw.chunks_exact(4).map(|v| u32::from_le_bytes(v.try_into().unwrap()) as usize);
    let n = words.next().ok_or("Missing graph count")?;
    let mode = match words.next().ok_or("Missing graph mode")? {
        0 => BlackChpokGraphMode::Strict, 1 => BlackChpokGraphMode::MigrationAdvisory, _ => return Err("Graph bounds"),
    };
    if n > BLACKCHPOK_GRAPH_NODES { return Err("Graph bounds"); }
    let mut rows = Vec::with_capacity(n);
    let mut edges = 0usize;
    for _ in 0..n {
        let count = words.next().ok_or("Missing edge count")?;
        edges = edges.checked_add(count).ok_or("Graph bounds")?;
        if edges > BLACKCHPOK_GRAPH_EDGES || count > n { return Err("Graph bounds"); }
        let mut row = Vec::with_capacity(count);
        for _ in 0..count { row.push(words.next().ok_or("Missing edge")?); }
        rows.push(row);
    }
    if words.next().is_some() { return Err("Trailing graph data"); }
    Ok(blackchpok_order_indices(&rows, mode)?.into_iter().flat_map(|n| (n as u32).to_le_bytes()).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokTaskStatus { Pending, Active, Done, Failed, Paused, Cancelled }

#[derive(Clone, Copy, Debug)]
pub struct BlackChpokQueueTask<'a> {
    pub id: &'a str,
    pub chat_id: &'a str,
    pub status: BlackChpokTaskStatus,
    pub from_user: bool,
    pub recovery_required: bool,
    pub dependencies: &'a [&'a str],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BlackChpokQueueGate {
    pub paused: bool,
    pub running: bool,
    pub storage_fault: bool,
    pub recovery_blocked: bool,
}

/// Normal work only. No permission to execute: caller must recheck and
/// durably reserve under the queue writer lock. Recovery has its own admission
/// path; an empty chat scope is not authority to dispatch orphan work.
pub fn blackchpok_next_ready(tasks: &[BlackChpokQueueTask<'_>], chat_id: &str, gate: BlackChpokQueueGate)
    -> Result<Option<usize>, &'static str>
{
    blackchpok_next_ready_bounded(tasks,chat_id,gate,16384)
}
// Only the native paged queue invokes this after validating its complete
// committed graph. Keep the original public bounded scheduling contract.
pub(crate) fn blackchpok_next_ready_paged(tasks:&[BlackChpokQueueTask<'_>],chat_id:&str,gate:BlackChpokQueueGate)
    ->Result<Option<usize>,&'static str>{
    blackchpok_next_ready_bounded(tasks,chat_id,gate,131072)
}
fn blackchpok_next_ready_bounded(tasks:&[BlackChpokQueueTask<'_>],chat_id:&str,gate:BlackChpokQueueGate,max:usize)
    ->Result<Option<usize>,&'static str>{
    use std::collections::HashMap;
    if chat_id.is_empty() { return Err("Missing dispatch chat scope"); }
    if gate.paused || gate.running || gate.storage_fault || gate.recovery_blocked { return Ok(None); }
    if tasks.len()>max{return Err("Queue bounds");}
    let mut by_id = HashMap::with_capacity(tasks.len());
    for blackchpok_task in tasks {
        if blackchpok_task.id.is_empty() || by_id.insert(blackchpok_task.id, blackchpok_task).is_some() {
            return Err("Invalid blackchpok_task identity");
        }
    }
    if tasks.iter().any(|t| t.status == BlackChpokTaskStatus::Active) { return Ok(None); }
    let mut first_agent = None;
    for (index, blackchpok_task) in tasks.iter().enumerate() {
        if blackchpok_task.chat_id != chat_id || blackchpok_task.status != BlackChpokTaskStatus::Pending || blackchpok_task.recovery_required {
            continue;
        }
        let ready = blackchpok_task.dependencies.iter().all(|dep| {
            *dep != blackchpok_task.id && by_id.get(*dep).is_some_and(|other|
                other.chat_id == blackchpok_task.chat_id && other.status == BlackChpokTaskStatus::Done
                && !other.recovery_required)
        });
        if ready {
            if blackchpok_task.from_user { return Ok(Some(index)); }
            if first_agent.is_none() { first_agent = Some(index); }
        }
    }
    Ok(first_agent)
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    #[test]
    fn blackchpok_scheduling_priorities_and_fences() {
        assert_eq!(blackchpok_decision(&[0,1,1,1,1,1]), Ok(0));
        assert_eq!(blackchpok_decision(&[2,1,1,1,1,1]), Ok(1));
        assert_eq!(blackchpok_decision(&[2,0,1,1,1,1]), Ok(2));
        assert_eq!(blackchpok_decision(&[1,0,1,0,1,0]), Ok(5));
        assert_eq!(blackchpok_decision(&[1,0,1,1,0,1]), Ok(4));
        assert_eq!(blackchpok_decision(&[1,0,0,0,0,1]), Ok(3));
        assert_eq!(blackchpok_decision(&[1,0,0,0,0,0]), Ok(6));
        assert!(blackchpok_decision(&[1,2,0,0,0,0]).is_err());
    }
    #[test]
    fn blackchpok_graph_order_and_strict_cycle_fence() {
        fn blackchpok_wire(words: &[u32]) -> Vec<u8> {
            words.iter().flat_map(|v| v.to_le_bytes()).collect()
        }
        let dag = blackchpok_wire(&[3,0,1,2,0,0]);
        assert_eq!(blackchpok_dependency_order(&dag).unwrap(), blackchpok_wire(&[1,2,0]));
        let cycle = blackchpok_wire(&[3,0,1,1,1,0,1,1]);
        assert_eq!(blackchpok_dependency_order(&cycle), Err("Cyclic blackchpok_task graph"));
        let mut advisory = cycle.clone();
        advisory[4] = 1;
        assert_eq!(blackchpok_dependency_order(&advisory).unwrap(), blackchpok_wire(&[0,1,2]));
        assert!(blackchpok_dependency_order(&blackchpok_wire(&[1,0,1,2])).is_err());
        assert!(blackchpok_dependency_order(&blackchpok_wire(&[1,0,0,0])).is_err());
        assert!(blackchpok_dependency_order(&blackchpok_wire(&[8193,0])).is_err());
        assert!(blackchpok_dependency_order(&blackchpok_wire(&[2,0,2,1,1,0])).is_err());
    }
    #[test]
    fn blackchpok_fair_migration_order_and_bounds() {
        assert_eq!(blackchpok_migration_order(3,1).unwrap(), [0,1,0,0]);
        assert_eq!(blackchpok_migration_order(1,3).unwrap(), [0,1,1,1]);
        assert_eq!(blackchpok_migration_order(0,0).unwrap(), []);
        assert!(blackchpok_migration_order(BLACKCHPOK_MAX_ORDER,1).is_err());
    }
}

#[cfg(test)]
mod blackchpok_native_tests {
    use super::*;
    #[test]
    fn blackchpok_typed_decision_matches_legacy_precedence() {
        for phase in 0..3 {
            for mask in 0..32u8 {
                let b = [0,1,2,3,4].map(|n| mask >> n & 1);
                let f = BlackChpokFacts {
                    phase: [BlackChpokPhase::Off,BlackChpokPhase::Running,BlackChpokPhase::Stopping][phase as usize],
                    busy: b[0]!=0, recovery_blocked: b[1]!=0, has_recovery: b[2]!=0,
                    has_pending: b[3]!=0, idle: b[4]!=0,
                };
                let expected = if phase==0 {0} else if phase==2 {if f.busy {1} else {2}}
                    else if f.busy {3} else if f.recovery_blocked {if f.has_recovery {4} else {5}}
                    else if f.has_pending {4} else if f.idle {3} else {6};
                assert_eq!(blackchpok_decide(f) as u8, expected);
                assert_eq!(blackchpok_decision(&[phase,b[0],b[1],b[2],b[3],b[4]]), Ok(expected));
            }
        }
    }

    #[test]
    fn blackchpok_graph_direct_contract() {
        assert_eq!(blackchpok_order_indices(&[vec![2],vec![],vec![]],BlackChpokGraphMode::Strict), Ok(vec![1,2,0]));
        assert!(blackchpok_order_indices(&[vec![0]],BlackChpokGraphMode::Strict).is_err());
        assert!(blackchpok_order_indices(&[vec![1]],BlackChpokGraphMode::Strict).is_err());
        assert!(blackchpok_order_indices(&[vec![1,1],vec![]],BlackChpokGraphMode::Strict).is_err());
        assert_eq!(blackchpok_order_indices(&[vec![1],vec![0]],BlackChpokGraphMode::MigrationAdvisory),Ok(vec![0,1]));
    }
    fn blackchpok_task<'a>(id: &'a str, chat_id: &'a str, status: BlackChpokTaskStatus,
                from_user: bool, dependencies: &'a [&'a str]) -> BlackChpokQueueTask<'a> {
        BlackChpokQueueTask {id,chat_id,status,from_user,dependencies,recovery_required:false}
    }
    #[test]
    fn blackchpok_ready_priority_scope_and_recovery() {
        use BlackChpokTaskStatus::*;
        let mut tasks = [
            blackchpok_task("a","chat",Pending,false,&[]), blackchpok_task("b","other",Done,true,&[]),
            blackchpok_task("c","chat",Pending,true,&["b"]), blackchpok_task("d","chat",Pending,true,&["missing"]),
            blackchpok_task("e","chat",Done,false,&[]), blackchpok_task("f","chat",Pending,true,&["e"]),
            blackchpok_task("g","chat",Pending,true,&[]),
        ];
        let gate=BlackChpokQueueGate::default();
        assert_eq!(blackchpok_next_ready(&tasks,"chat",gate),Ok(Some(5)));
        tasks[4].recovery_required=true;
        assert_eq!(blackchpok_next_ready(&tasks,"chat",gate),Ok(Some(6)));
        tasks[6].recovery_required=true;
        assert_eq!(blackchpok_next_ready(&tasks,"chat",gate),Ok(Some(0)));
        tasks[0].status=Active;
        assert_eq!(blackchpok_next_ready(&tasks,"chat",gate),Ok(None));
        assert!(blackchpok_next_ready(&tasks,"",gate).is_err());
    }
    #[test]
    fn blackchpok_queue_fences_and_duplicate_identity() {
        let t=blackchpok_task("x","chat",BlackChpokTaskStatus::Pending,true,&[]);
        for gate in [
            BlackChpokQueueGate{paused:true,..BlackChpokQueueGate::default()},
            BlackChpokQueueGate{running:true,..BlackChpokQueueGate::default()},
            BlackChpokQueueGate{storage_fault:true,..BlackChpokQueueGate::default()},
            BlackChpokQueueGate{recovery_blocked:true,..BlackChpokQueueGate::default()},
        ] { assert_eq!(blackchpok_next_ready(&[t],"chat",gate),Ok(None)); }
        assert!(blackchpok_next_ready(&[t,t],"chat",BlackChpokQueueGate::default()).is_err());
        assert_eq!(blackchpok_next_ready(&[],"chat",BlackChpokQueueGate::default()),Ok(None));
        let cycle=[blackchpok_task("x","chat",BlackChpokTaskStatus::Pending,true,&["y"]),
                   blackchpok_task("y","chat",BlackChpokTaskStatus::Pending,true,&["x"])];
        assert_eq!(blackchpok_next_ready(&cycle,"chat",BlackChpokQueueGate::default()),Ok(None));
    }
}

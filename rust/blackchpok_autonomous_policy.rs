//! Pure shared scheduling decisions; never executes tasks or touches files.
#![forbid(unsafe_code)]
pub const MAX_ORDER: usize = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Off, Running, Stopping }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Decision { Off, StopWait, StopFinish, Wait, Run, RecoveryFence, Seed }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub phase: Phase,
    pub busy: bool,
    pub recovery_blocked: bool,
    pub has_recovery: bool,
    pub has_pending: bool,
    pub idle: bool,
}

pub fn decide(f: Facts) -> Decision {
    use Decision::*;
    match (f.phase, f.busy, f.recovery_blocked, f.has_recovery, f.has_pending, f.idle) {
        (Phase::Off, ..) => Off,
        (Phase::Stopping, true, ..) => StopWait,
        (Phase::Stopping, ..) => StopFinish,
        (_, true, ..) => Wait,
        (_, _, true, false, ..) => RecoveryFence,
        (_, _, true, true, ..) | (_, _, _, _, true, _) => Run,
        (_, _, _, _, _, true) => Wait,
        _ => Seed,
    }
}

pub fn decision(flags: &[u8]) -> Result<u8, &'static str> {
    if flags.len() != 6 || flags[0] > 2 || flags[1..].iter().any(|&v| v > 1) {
        return Err("Invalid autonomous flags");
    }
    let phase = match flags[0] { 0 => Phase::Off, 1 => Phase::Running, _ => Phase::Stopping };
    Ok(decide(Facts { phase, busy: flags[1] != 0, recovery_blocked: flags[2] != 0,
        has_recovery: flags[3] != 0, has_pending: flags[4] != 0, idle: flags[5] != 0 }) as u8)
}

pub fn migration_order(repairs: usize, pending: usize) -> Result<Vec<u8>, &'static str> {
    let size = repairs.checked_add(pending).filter(|&n| n <= MAX_ORDER)
        .ok_or("Migration order exceeds bound")?;
    let mut out = Vec::with_capacity(size);
    for i in 0..repairs.max(pending) {
        if i < repairs { out.push(0); }
        if i < pending { out.push(1); }
    }
    Ok(out)
}

pub const GRAPH_NODES: usize = 8192;
pub const GRAPH_EDGES: usize = 262144;
pub const GRAPH_WIRE: usize = 4 * (2 + GRAPH_NODES + GRAPH_EDGES);

/// Migration advisory mode never authorizes execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphMode { Strict, MigrationAdvisory }

/// Direct Rust entry point; original index determines scheduling priority.
pub fn order_indices(rows: &[Vec<usize>], mode: GraphMode) -> Result<Vec<usize>, &'static str> {
    use std::collections::BTreeSet;
    let n = rows.len();
    if n > GRAPH_NODES { return Err("Graph bounds"); }
    let mut deps = Vec::with_capacity(n);
    let mut reverse = vec![Vec::new(); n];
    let mut edges = 0usize;
    for (node, row) in rows.iter().enumerate() {
        edges = edges.checked_add(row.len()).ok_or("Graph bounds")?;
        if edges > GRAPH_EDGES || row.len() > n { return Err("Graph bounds"); }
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
            if mode == GraphMode::Strict { return Err("Cyclic task graph"); }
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

/// Existing wire ABI delegates to the same graph algorithm.
pub fn dependency_order(raw: &[u8]) -> Result<Vec<u8>, &'static str> {
    if raw.len() > GRAPH_WIRE || raw.len() % 4 != 0 { return Err("Invalid graph wire"); }
    let mut words = raw.chunks_exact(4).map(|v| u32::from_le_bytes(v.try_into().unwrap()) as usize);
    let n = words.next().ok_or("Missing graph count")?;
    let mode = match words.next().ok_or("Missing graph mode")? {
        0 => GraphMode::Strict, 1 => GraphMode::MigrationAdvisory, _ => return Err("Graph bounds"),
    };
    if n > GRAPH_NODES { return Err("Graph bounds"); }
    let mut rows = Vec::with_capacity(n);
    let mut edges = 0usize;
    for _ in 0..n {
        let count = words.next().ok_or("Missing edge count")?;
        edges = edges.checked_add(count).ok_or("Graph bounds")?;
        if edges > GRAPH_EDGES || count > n { return Err("Graph bounds"); }
        let mut row = Vec::with_capacity(count);
        for _ in 0..count { row.push(words.next().ok_or("Missing edge")?); }
        rows.push(row);
    }
    if words.next().is_some() { return Err("Trailing graph data"); }
    Ok(order_indices(&rows, mode)?.into_iter().flat_map(|n| (n as u32).to_le_bytes()).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus { Pending, Active, Done, Failed, Paused, Cancelled }

#[derive(Clone, Copy, Debug)]
pub struct QueueTask<'a> {
    pub id: &'a str,
    pub chat_id: &'a str,
    pub status: TaskStatus,
    pub from_user: bool,
    pub recovery_required: bool,
    pub dependencies: &'a [&'a str],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct QueueGate {
    pub paused: bool,
    pub running: bool,
    pub storage_fault: bool,
    pub recovery_blocked: bool,
}

/// Normal work only. No permission to execute: caller must recheck and
/// durably reserve under the queue writer lock. Recovery has its own admission
/// path; an empty chat scope is not authority to dispatch orphan work.
pub fn next_ready(tasks: &[QueueTask<'_>], chat_id: &str, gate: QueueGate)
    -> Result<Option<usize>, &'static str>
{
    use std::collections::HashMap;
    if chat_id.is_empty() { return Err("Missing dispatch chat scope"); }
    if gate.paused || gate.running || gate.storage_fault || gate.recovery_blocked { return Ok(None); }
    if tasks.len() > 16384 { return Err("Queue bounds"); }
    let mut by_id = HashMap::with_capacity(tasks.len());
    for task in tasks {
        if task.id.is_empty() || by_id.insert(task.id, task).is_some() {
            return Err("Invalid task identity");
        }
    }
    if tasks.iter().any(|t| t.status == TaskStatus::Active) { return Ok(None); }
    let mut first_agent = None;
    for (index, task) in tasks.iter().enumerate() {
        if task.chat_id != chat_id || task.status != TaskStatus::Pending || task.recovery_required {
            continue;
        }
        let ready = task.dependencies.iter().all(|dep| {
            *dep != task.id && by_id.get(*dep).is_some_and(|other|
                other.chat_id == task.chat_id && other.status == TaskStatus::Done
                && !other.recovery_required)
        });
        if ready {
            if task.from_user { return Ok(Some(index)); }
            if first_agent.is_none() { first_agent = Some(index); }
        }
    }
    Ok(first_agent)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scheduling_priorities_and_fences() {
        assert_eq!(decision(&[0,1,1,1,1,1]), Ok(0));
        assert_eq!(decision(&[2,1,1,1,1,1]), Ok(1));
        assert_eq!(decision(&[2,0,1,1,1,1]), Ok(2));
        assert_eq!(decision(&[1,0,1,0,1,0]), Ok(5));
        assert_eq!(decision(&[1,0,1,1,0,1]), Ok(4));
        assert_eq!(decision(&[1,0,0,0,0,1]), Ok(3));
        assert_eq!(decision(&[1,0,0,0,0,0]), Ok(6));
        assert!(decision(&[1,2,0,0,0,0]).is_err());
    }
    #[test]
    fn graph_order_and_strict_cycle_fence() {
        fn wire(words: &[u32]) -> Vec<u8> {
            words.iter().flat_map(|v| v.to_le_bytes()).collect()
        }
        let dag = wire(&[3,0,1,2,0,0]);
        assert_eq!(dependency_order(&dag).unwrap(), wire(&[1,2,0]));
        let cycle = wire(&[3,0,1,1,1,0,1,1]);
        assert_eq!(dependency_order(&cycle), Err("Cyclic task graph"));
        let mut advisory = cycle.clone();
        advisory[4] = 1;
        assert_eq!(dependency_order(&advisory).unwrap(), wire(&[0,1,2]));
        assert!(dependency_order(&wire(&[1,0,1,2])).is_err());
        assert!(dependency_order(&wire(&[1,0,0,0])).is_err());
        assert!(dependency_order(&wire(&[8193,0])).is_err());
        assert!(dependency_order(&wire(&[2,0,2,1,1,0])).is_err());
    }
    #[test]
    fn fair_migration_order_and_bounds() {
        assert_eq!(migration_order(3,1).unwrap(), [0,1,0,0]);
        assert_eq!(migration_order(1,3).unwrap(), [0,1,1,1]);
        assert_eq!(migration_order(0,0).unwrap(), []);
        assert!(migration_order(MAX_ORDER,1).is_err());
    }
}

#[cfg(test)]
mod native_tests {
    use super::*;
    #[test]
    fn typed_decision_matches_legacy_precedence() {
        for phase in 0..3 {
            for mask in 0..32u8 {
                let b = [0,1,2,3,4].map(|n| mask >> n & 1);
                let f = Facts {
                    phase: [Phase::Off,Phase::Running,Phase::Stopping][phase as usize],
                    busy: b[0]!=0, recovery_blocked: b[1]!=0, has_recovery: b[2]!=0,
                    has_pending: b[3]!=0, idle: b[4]!=0,
                };
                let expected = if phase==0 {0} else if phase==2 {if f.busy {1} else {2}}
                    else if f.busy {3} else if f.recovery_blocked {if f.has_recovery {4} else {5}}
                    else if f.has_pending {4} else if f.idle {3} else {6};
                assert_eq!(decide(f) as u8, expected);
                assert_eq!(decision(&[phase,b[0],b[1],b[2],b[3],b[4]]), Ok(expected));
            }
        }
    }

    #[test]
    fn graph_direct_contract() {
        assert_eq!(order_indices(&[vec![2],vec![],vec![]],GraphMode::Strict), Ok(vec![1,2,0]));
        assert!(order_indices(&[vec![0]],GraphMode::Strict).is_err());
        assert!(order_indices(&[vec![1]],GraphMode::Strict).is_err());
        assert!(order_indices(&[vec![1,1],vec![]],GraphMode::Strict).is_err());
        assert_eq!(order_indices(&[vec![1],vec![0]],GraphMode::MigrationAdvisory),Ok(vec![0,1]));
    }
    fn task<'a>(id: &'a str, chat_id: &'a str, status: TaskStatus,
                from_user: bool, dependencies: &'a [&'a str]) -> QueueTask<'a> {
        QueueTask {id,chat_id,status,from_user,dependencies,recovery_required:false}
    }
    #[test]
    fn ready_priority_scope_and_recovery() {
        use TaskStatus::*;
        let mut tasks = [
            task("a","chat",Pending,false,&[]), task("b","other",Done,true,&[]),
            task("c","chat",Pending,true,&["b"]), task("d","chat",Pending,true,&["missing"]),
            task("e","chat",Done,false,&[]), task("f","chat",Pending,true,&["e"]),
            task("g","chat",Pending,true,&[]),
        ];
        let gate=QueueGate::default();
        assert_eq!(next_ready(&tasks,"chat",gate),Ok(Some(5)));
        tasks[4].recovery_required=true;
        assert_eq!(next_ready(&tasks,"chat",gate),Ok(Some(6)));
        tasks[6].recovery_required=true;
        assert_eq!(next_ready(&tasks,"chat",gate),Ok(Some(0)));
        tasks[0].status=Active;
        assert_eq!(next_ready(&tasks,"chat",gate),Ok(None));
        assert!(next_ready(&tasks,"",gate).is_err());
    }
    #[test]
    fn queue_fences_and_duplicate_identity() {
        let t=task("x","chat",TaskStatus::Pending,true,&[]);
        for gate in [
            QueueGate{paused:true,..QueueGate::default()},
            QueueGate{running:true,..QueueGate::default()},
            QueueGate{storage_fault:true,..QueueGate::default()},
            QueueGate{recovery_blocked:true,..QueueGate::default()},
        ] { assert_eq!(next_ready(&[t],"chat",gate),Ok(None)); }
        assert!(next_ready(&[t,t],"chat",QueueGate::default()).is_err());
        assert_eq!(next_ready(&[],"chat",QueueGate::default()),Ok(None));
        let cycle=[task("x","chat",TaskStatus::Pending,true,&["y"]),
                   task("y","chat",TaskStatus::Pending,true,&["x"])];
        assert_eq!(next_ready(&cycle,"chat",QueueGate::default()),Ok(None));
    }
}

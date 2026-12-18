//! Pure shared scheduling decisions; never executes tasks or touches files.
#![forbid(unsafe_code)]
pub const MAX_ORDER: usize = 65536;

pub fn decision(flags: &[u8]) -> Result<u8, &'static str> {
    if flags.len() != 6 || flags[0] > 2 || flags[1..].iter().any(|&v| v > 1) {
        return Err("Invalid autonomous flags");
    }
    let [phase, busy, blocked, recovery, pending, idle] = <[u8; 6]>::try_from(flags).unwrap();
    Ok(match (phase, busy, blocked, recovery, pending, idle) {
        (0, ..) => 0, // off
        (2, 1, ..) => 1, // stop_wait
        (2, ..) => 2, // stop_finish
        (_, 1, ..) => 3, // wait
        (_, _, 1, 0, ..) => 5, // recovery fence
        (_, _, 1, 1, ..) | (_, _, _, _, 1, _) => 4, // run
        (_, _, _, _, _, 1) => 3,
        _ => 6, // seed
    })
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

/// Priority is the original zero-based index. The strict task-queue policy
/// never breaks cycles. Static migration imports may break actual cycles,
/// but only for scheduling advice, never for authorizing task execution.
pub fn dependency_order(raw: &[u8]) -> Result<Vec<u8>, &'static str> {
    use std::collections::BTreeSet;
    if raw.len() > GRAPH_WIRE || raw.len() % 4 != 0 {
        return Err("Invalid graph wire");
    }
    let mut words = raw.chunks_exact(4).map(|v| u32::from_le_bytes(v.try_into().unwrap()) as usize);
    let n = words.next().ok_or("Missing graph count")?;
    let mode = words.next().ok_or("Missing graph mode")?;
    if n > GRAPH_NODES || mode > 1 { return Err("Graph bounds"); }
    let mut deps = Vec::with_capacity(n);
    let mut reverse = vec![Vec::new(); n];
    let mut edges = 0usize;
    for node in 0..n {
        let count = words.next().ok_or("Missing edge count")?;
        edges = edges.checked_add(count).ok_or("Graph bounds")?;
        if edges > GRAPH_EDGES || count > n { return Err("Graph bounds"); }
        let mut row = BTreeSet::new();
        for _ in 0..count {
            let dep = words.next().ok_or("Missing edge")?;
            if dep >= n || !row.insert(dep) { return Err("Invalid graph edge"); }
            reverse[dep].push(node);
        }
        deps.push(row);
    }
    if words.next().is_some() { return Err("Trailing graph data"); }
    let mut remaining: BTreeSet<usize> = (0..n).collect();
    let mut ready: BTreeSet<usize> = (0..n).filter(|&i| deps[i].is_empty()).collect();
    let mut ordered = Vec::with_capacity(n * 4);
    let mut positions = vec![usize::MAX; n];
    let mut chain = Vec::new();
    while let Some(&first) = remaining.first() {
        let node = if let Some(node) = ready.pop_first() {
            node
        } else {
            if mode == 0 { return Err("Cyclic task graph"); }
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
        ordered.extend_from_slice(&(node as u32).to_le_bytes());
        for &consumer in &reverse[node] {
            if remaining.contains(&consumer) {
                deps[consumer].remove(&node);
                if deps[consumer].is_empty() { ready.insert(consumer); }
            }
        }
    }
    Ok(ordered)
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

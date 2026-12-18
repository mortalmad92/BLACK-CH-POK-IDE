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
    fn fair_migration_order_and_bounds() {
        assert_eq!(migration_order(3,1).unwrap(), [0,1,0,0]);
        assert_eq!(migration_order(1,3).unwrap(), [0,1,1,1]);
        assert_eq!(migration_order(0,0).unwrap(), []);
        assert!(migration_order(MAX_ORDER,1).is_err());
    }
}

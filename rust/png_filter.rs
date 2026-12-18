//! Pure PNG scanline reconstruction. Input/output lengths are bounded by the host ABI.
#![forbid(unsafe_code)]
#[path = "generated_paeth.rs"]
mod generated_paeth;

pub fn unfilter(row: &[u8], previous: &[u8], channels: usize, filter: u8) -> Result<Vec<u8>, &'static str> {
    if !matches!(channels, 3 | 4) || row.len() != previous.len()
        || row.len() % channels != 0 || !matches!(filter, 1..=4) {
        return Err("Invalid PNG scanline");
    }
    let mut out = row.to_vec();
    for i in 0..out.len() {
        let left = if i >= channels { out[i - channels] } else { 0 };
        let up = previous[i];
        let up_left = if i >= channels { previous[i - channels] } else { 0 };
        let predictor = match filter {
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            4 => generated_paeth::pypriv_paeth(i64::from(left), i64::from(up), i64::from(up_left)) as u8,
            _ => unreachable!(),
        };
        out[i] = out[i].wrapping_add(predictor);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters() {
        let row = [10, 20, 30, 2, 3, 4];
        let prev = [1, 2, 3, 4, 5, 6];
        assert_eq!(unfilter(&row, &prev, 3, 1).unwrap(), [10,20,30,12,23,34]);
        assert_eq!(unfilter(&row, &prev, 3, 2).unwrap(), [11,22,33,6,8,10]);
        assert_eq!(unfilter(&row, &prev, 3, 3).unwrap(), [10,21,31,9,16,22]);
        assert_eq!(unfilter(&row, &prev, 3, 4).unwrap(), [11,22,33,13,25,37]);
        assert!(unfilter(&row, &prev, 0, 4).is_err());
    }
}

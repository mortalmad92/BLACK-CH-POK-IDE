// Generated from verified local integer expressions. No model text is executed.
#[export_name = "chpok_clamp_v1"]
pub extern "C" fn blackchpok_clamp_v1(value: i64, low: i64, high: i64) -> i64 {
    let result = if high >= low { i128::max(i128::from(low), i128::min(i128::from(value), i128::from(high))) } else { i128::max(i128::from(low), i128::from(low)) };
    i64::try_from(result).unwrap_or(0)
}
#[export_name = "chpok_snap_up_v1"]
pub extern "C" fn blackchpok_snap_up_v1(target: i64, step: i64) -> i64 {
    if step <= 0 { return 0; }
    let result = i128::max(i128::from(step), ((((i128::max(0, i128::from(target)) + i128::from(step)) - 1) / i128::from(step)) * i128::from(step)));
    i64::try_from(result).unwrap_or(0)
}

pub use self::blackchpok_clamp_v1 as chpok_clamp_v1;
pub use self::blackchpok_snap_up_v1 as chpok_snap_up_v1;

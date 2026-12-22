// Generated candidate by rust_migration_engine.py; review before integration.
pub fn blackchpok_pypriv_paeth(py_a: i64, py_b: i64, py_c: i64) -> i64 {
    let py_p = ((py_a).checked_add(py_b).expect("candidate integer overflow")).checked_sub(py_c).expect("candidate integer overflow");
    let (py_pa, py_pb, py_pc) = (((py_p).checked_sub(py_a).expect("candidate integer overflow")).checked_abs().expect("candidate integer overflow"), ((py_p).checked_sub(py_b).expect("candidate integer overflow")).checked_abs().expect("candidate integer overflow"), ((py_p).checked_sub(py_c).expect("candidate integer overflow")).checked_abs().expect("candidate integer overflow"));
    if (py_pa <= py_pb) && (py_pa <= py_pc) {
        return py_a;
    }
    return if py_pb <= py_pc { py_b } else { py_c };
}

pub use self::blackchpok_pypriv_paeth as pypriv_paeth;

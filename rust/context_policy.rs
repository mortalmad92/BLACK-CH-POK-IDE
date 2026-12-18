//! Reviewed adaptation of the local context_policy.py draft. The caller
//! maps strings to closed categories; no chat data crosses the ABI.
#![forbid(unsafe_code)]

const SHALLOW: u32 = 1;
const MEDIUM: u32 = 2;
const DEEP: u32 = 3;

pub fn retention(mode: u32, intent: u32, steps: i32, flags: u32) -> u32 {
    if mode > 2 || intent > 2 || flags > 15 {
        return 0;
    }
    match mode {
        1 => return SHALLOW,
        2 => return DEEP,
        _ => {}
    }
    let continuing = flags & 1 != 0;
    let unfinished = flags & 2 != 0;
    let has_files = flags & 4 != 0;
    let semantic_known = flags & 8 != 0;
    if steps < 0 || continuing || unfinished || steps >= 6 {
        return DEEP;
    }
    if has_files || !semantic_known || intent == 2 {
        return MEDIUM;
    }
    SHALLOW
}

#[test]
fn precedence_and_invalid_wire() {
    use self::retention as chpok_retention_v1;
    assert_eq!(chpok_retention_v1(1, 2, -1, 15), SHALLOW);
    assert_eq!(chpok_retention_v1(2, 0, 0, 8), DEEP);
    assert_eq!(chpok_retention_v1(0, 0, 5, 8), SHALLOW);
    assert_eq!(chpok_retention_v1(0, 2, 5, 8), MEDIUM);
    assert_eq!(chpok_retention_v1(0, 0, 6, 8), DEEP);
    assert_eq!(chpok_retention_v1(0, 0, 6, 16), 0);
}

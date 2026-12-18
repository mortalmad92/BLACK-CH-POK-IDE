//! Experimental, dependency-free Point Edit ABI. Never performs file edits.
//! The caller owns both input buffers and output storage for the call.
#[path = "point_edit.rs"]
mod point_edit;
pub use point_edit::*;

use std::panic::{catch_unwind, AssertUnwindSafe};

const MAX_WIRE: usize = MAX_FILE + 256 * 12 + 16;
const MAX_OUTPUT: usize = MAX_WIRE + 1;

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        if n > self.rest.len() {
            return Err("Invalid Point Edit request");
        }
        let (value, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(value)
    }
    fn number(&mut self) -> Result<usize, &'static str> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn bytes(&mut self) -> Result<&'a [u8], &'static str> {
        let n = self.number()?;
        if n > MAX_REPLACEMENT {
            return Err("Invalid bounded text bytes");
        }
        self.take(n)
    }
    fn text(&mut self) -> Result<&'a str, &'static str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| "Invalid bounded text bytes")
    }
    fn done(&self) -> Result<(), &'static str> {
        if self.rest.is_empty() { Ok(()) } else { Err("Invalid Point Edit request") }
    }
}

fn number(out: &mut Vec<u8>, n: usize) {
    // All offsets and lengths are bounded by MAX_WIRE before reaching here.
    out.extend_from_slice(&(n as u32).to_le_bytes());
}

fn change(out: &mut Vec<u8>, c: &Change) {
    number(out, c.start);
    number(out, c.end);
    number(out, c.replacement.len());
    out.extend_from_slice(&c.replacement);
}

fn dispatch(op: u32, base: &[u8], payload: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut r = Reader { rest: payload };
    let mut out = Vec::new(); // payload only; the ABI writes its tag separately
    match op {
        1 => {
            let (a, b) = (r.number()?, r.number()?);
            r.done()?;
            let (a, b) = line_span(base, a, b)?;
            number(&mut out, a);
            number(&mut out, b);
        }
        2 => {
            let (a, b) = (r.number()?, r.number()?);
            let value = r.text()?;
            r.done()?;
            change(&mut out, &line_change(base, a, b, value)?);
        }
        3 => {
            let all = match r.take(1)?[0] {
                0 => false,
                1 => true,
                _ => return Err("Invalid Point Edit request"),
            };
            let old = r.text()?;
            let new = r.text()?;
            r.done()?;
            let changes = exact_changes(base, old, new, all)?;
            number(&mut out, changes.len());
            for c in &changes {
                change(&mut out, c);
            }
        }
        4 => {
            let value = r.text()?;
            r.done()?;
            out = append_text(base, value)?;
        }
        5 => {
            let count = r.number()?;
            if !(1..=256).contains(&count) {
                return Err("Invalid edit count");
            }
            let mut changes = Vec::with_capacity(count);
            for _ in 0..count {
                let start = r.number()?;
                let end = r.number()?;
                let replacement = r.bytes()?.to_vec();
                changes.push(Change { start, end, replacement });
            }
            r.done()?;
            out = apply_changes(base, &changes)?;
        }
        _ => return Err("Unknown Point Edit operation"),
    }
    if out.len() >= MAX_OUTPUT {
        return Err("Point Edit response exceeds limit");
    }
    Ok(out)
}

#[no_mangle]
pub extern "C" fn chpok_point_edit_abi() -> u32 {
    1
}

/// Return response length; negative values indicate ABI-level failure.
/// Response tag 0 = success, 1 = bounded UTF-8 operation error.
///
/// # Safety
/// The caller must supply live, readable input regions of the stated lengths
/// and a writable, non-overlapping output region of output_capacity bytes.
/// Regions must remain valid for the whole call. No pointer is retained.
/// Null is accepted for zero-length input only. No foreign pointer is freed.
#[no_mangle]
pub unsafe extern "C" fn chpok_point_edit_v1(
    op: u32,
    base: *const u8,
    base_len: usize,
    payload: *const u8,
    payload_len: usize,
    output: *mut u8,
    output_capacity: usize,
) -> isize {
    if base_len > MAX_FILE || payload_len > MAX_WIRE
        || output_capacity == 0 || output_capacity > MAX_OUTPUT
        || output.is_null()
        || (base_len != 0 && base.is_null())
        || (payload_len != 0 && payload.is_null())
    {
        return -1;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the exported ABI requires the caller-owned valid regions
        // described above; lengths are bounded and zero-length null is handled.
        let base = if base_len == 0 { &[] } else {
            unsafe { std::slice::from_raw_parts(base, base_len) }
        };
        let payload = if payload_len == 0 { &[] } else {
            unsafe { std::slice::from_raw_parts(payload, payload_len) }
        };
        dispatch(op, base, payload)
    }));
    let result = match result {
        Ok(value) => value,
        Err(_) => return -2,
    };
    let (tag, payload): (u8, &[u8]) = match &result {
        Ok(value) => (0, value.as_slice()),
        Err(message) => (1, message.as_bytes()),
    };
    let size = payload.len() + 1;
    if size > output_capacity {
        return -3;
    }
    // SAFETY: the caller guarantees a writable non-overlapping output region.
    // Capacity includes the tag; the payload is owned Rust data or static
    // error text, not an alias into the output buffer.
    unsafe {
        output.write(tag);
        if !payload.is_empty() {
            std::ptr::copy_nonoverlapping(payload.as_ptr(), output.add(1), payload.len());
        }
    }
    size as isize
}

#[cfg(test)]
mod abi_tests {
    use super::*;

    #[test]
    fn rejects_malformed_frames() {
        for (op, payload) in [(0, vec![]), (1, vec![0]), (4, vec![255; 4]), (5, vec![0; 4])] {
            assert!(dispatch(op, b"x", &payload).is_err());
        }
        assert!(dispatch(1, b"x", &[1, 0, 0, 0, 1, 0, 0, 0, 0]).is_err());
        let mut out = [0; 16];
        let result = unsafe {
            chpok_point_edit_v1(1, std::ptr::null(), 1, std::ptr::null(), 0, out.as_mut_ptr(), out.len())
        };
        assert_eq!(result, -1);
    }

    #[test]
    fn valid_span_and_small_output() {
        let payload = [1, 0, 0, 0, 1, 0, 0, 0];
        assert_eq!(dispatch(1, b"x", &payload).unwrap(), vec![0, 0, 0, 0, 1, 0, 0, 0]);
        let mut complete = [255; 9];
        let result = unsafe {
            chpok_point_edit_v1(1, b"x".as_ptr(), 1, payload.as_ptr(), payload.len(), complete.as_mut_ptr(), complete.len())
        };
        assert_eq!(result, 9);
        assert_eq!(complete, [0, 0, 0, 0, 0, 1, 0, 0, 0]);
        let mut out = [0; 1];
        let result = unsafe {
            chpok_point_edit_v1(1, b"x".as_ptr(), 1, payload.as_ptr(), payload.len(), out.as_mut_ptr(), out.len())
        };
        assert_eq!(result, -3);
        assert_eq!(out, [0]);
    }
}

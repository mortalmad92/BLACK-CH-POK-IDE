//! Experimental, dependency-free Point Edit ABI. Never performs file edits.
//! The caller owns both input buffers and output storage for the call.
// Preserve the original module/type/test identity while loading the canonical file.
#[path = "blackchpok_exact_edit.rs"]
pub mod point_edit;
pub use point_edit::*;
/// Canonical product-facing access; the same module, not a second implementation.
pub use point_edit as blackchpok_exact_edit;
pub use blackchpok_exact_edit as exact_edit;
#[path = "blackchpok_png_filter.rs"]
mod png_filter;
use png_filter as blackchpok_png_filter;
#[path = "blackchpok_rgb_transform.rs"]
mod rgb_transform;
use rgb_transform as blackchpok_rgb_transform;
#[path = "blackchpok_vector_rank.rs"]
pub mod vector_rank;
pub use vector_rank as blackchpok_vector_rank;
#[path = "blackchpok_autonomous_policy.rs"]
pub mod autonomous_policy;
/// Prefixed access to the byte-pinned SR-09 implementation; preserve the legacy module identity.
pub mod blackchpok_autonomous_policy {
    pub use super::autonomous_policy::*;
    pub use super::autonomous_policy::decide as blackchpok_decide;
    pub use super::autonomous_policy::decision as blackchpok_decision;
    pub use super::autonomous_policy::migration_order as blackchpok_migration_order;
    pub use super::autonomous_policy::order_indices as blackchpok_order_indices;
    pub use super::autonomous_policy::dependency_order as blackchpok_dependency_order;
    pub use super::autonomous_policy::next_ready as blackchpok_next_ready;
}
#[path = "blackchpok_queue.rs"]
pub mod native_queue;
pub use native_queue as blackchpok_queue;
#[path = "blackchpok_verification.rs"]
pub mod native_guardian;
/// Original name for the existing workspace security and verification API.
pub use native_guardian as verification;
pub use native_guardian as blackchpok_verification;
#[path = "blackchpok_agent.rs"]
pub mod native_agent;
pub use native_agent as blackchpok_agent;
#[path = "blackchpok_rag.rs"]
pub mod native_rag;
pub use native_rag as blackchpok_rag;
#[path = "blackchpok_migration.rs"]
pub mod native_migration;
pub use native_migration as blackchpok_migration;
#[path = "blackchpok_discovery.rs"]
pub mod native_discovery;
pub use native_discovery as blackchpok_discovery;
#[path = "blackchpok_discovery_state.rs"]
pub mod native_discovery_state;
pub use native_discovery_state as blackchpok_discovery_state;
#[path = "blackchpok_process.rs"]
pub mod native_process;
pub use native_process as blackchpok_process;
#[path = "blackchpok_embedded_runtime.rs"]
pub mod native_embedded;
pub use native_embedded as blackchpok_embedded_runtime;
#[path = "blackchpok_local_model.rs"]
pub mod native_local_model;
pub use native_local_model as blackchpok_local_model;
#[path = "blackchpok_resources.rs"]
pub mod native_resources;
pub use native_resources as blackchpok_resources;
#[path = "blackchpok_gguf.rs"]
pub mod native_gguf;
pub use native_gguf as blackchpok_gguf;
#[path = "blackchpok_runtime_profile.rs"]
pub mod native_runtime_profile;
pub use native_runtime_profile as blackchpok_runtime_profile;
#[path = "blackchpok_migration_drafts.rs"]
pub mod native_migration_drafts;
pub use native_migration_drafts as blackchpok_migration_drafts;
#[path = "blackchpok_verification_compiler.rs"]
pub mod native_migration_compiler;
/// The isolated compiler/receipt adapter of BlackChpok Verification.
pub use native_migration_compiler as verification_compiler;
pub use native_migration_compiler as blackchpok_verification_compiler;
#[path = "blackchpok_migration_pipeline.rs"]
pub mod native_migration_pipeline;
pub use native_migration_pipeline as blackchpok_migration_pipeline;
#[path = "blackchpok_migration_point.rs"]
pub mod native_migration_point;
pub use native_migration_point as blackchpok_migration_point;
#[path = "blackchpok_migration_contract.rs"]
pub mod native_migration_contract;
pub use native_migration_contract as blackchpok_migration_contract;
#[path = "blackchpok_migration_parts.rs"]
pub mod native_migration_parts;
pub use native_migration_parts as blackchpok_migration_parts;
#[path = "blackchpok_rust_migration_plan.rs"]
pub mod native_module_migration;
pub use native_module_migration as rust_migration_plan;
pub use native_module_migration as blackchpok_rust_migration_plan;
#[path = "blackchpok_agent_knowledge.rs"]
pub mod native_migration_knowledge;
/// Reviewed migration and agent knowledge; existing versioned storage is unchanged.
pub use native_migration_knowledge as agent_knowledge;
pub use native_migration_knowledge as blackchpok_agent_knowledge;
#[path = "blackchpok_public_migration.rs"]
pub mod native_public_migration;
pub use native_public_migration as blackchpok_public_migration;
#[path = "blackchpok_durable.rs"]
pub(crate) mod native_durable;
pub(crate) use native_durable as blackchpok_durable;
#[cfg(feature = "local-formulas")]
#[allow(unused_parens)]
// Canonical verified generator publication contract.
#[path = "blackchpok_generated_local.rs"]
mod blackchpok_generated_local;
#[path = "blackchpok_context_policy.rs"]
pub mod context_policy;
/// Prefixed access to the byte-pinned SR-09 implementation; preserve the legacy module identity.
pub mod blackchpok_context_policy {
    pub use super::context_policy::*;
    pub use super::context_policy::select_retention as blackchpok_select_retention;
    pub use super::context_policy::retention as blackchpok_retention;
    pub use super::context_policy::working_window as blackchpok_working_window;
    pub use super::context_policy::plan as blackchpok_plan;
    pub use super::context_policy::optional_knowledge_fits as blackchpok_optional_knowledge_fits;
    pub use super::context_policy::bounded_output_tokens as blackchpok_bounded_output_tokens;
    pub use super::context_policy::estimate_kv as blackchpok_estimate_kv;
}
#[path = "blackchpok_chain_client.rs"]
pub mod native_chain;
pub use native_chain as blackchpok_chain_client;
#[path = "blackchpok_public_feed.rs"]
pub mod blackchpok_public_feed;

#[cfg(feature = "local-formulas")]
#[no_mangle]
pub extern "C" fn chpok_retention_v1(mode: u32, intent: u32, steps: i32, flags: u32) -> u32 {
    context_policy::retention(mode, intent, steps, flags)
}

use std::panic::{catch_unwind, AssertUnwindSafe};

const MAX_WIRE: usize = MAX_FILE + 256 * 12 + 16;
const MAX_OUTPUT: usize = MAX_WIRE + 1;
// Image operations have an independent bounded budget. Text edits retain
// their original 8 MiB input limit and original wire/output limits.
pub const MAX_IMAGE: usize = 32 * 1024 * 1024;

fn image_operation(op: u32) -> bool { matches!(op, 6..=13) }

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
        6 => {
            let channels = r.take(1)?[0] as usize;
            let filter = r.take(1)?[0];
            let previous = r.take(base.len())?;
            r.done()?;
            out = blackchpok_png_filter::blackchpok_unfilter(base, previous, channels, filter)?;
        }
        7 => {
            let (w, h) = (r.number()?, r.number()?);
            let (x0, y0, x1, y1) = (r.number()?, r.number()?, r.number()?, r.number()?);
            r.done()?;
            out = blackchpok_rgb_transform::blackchpok_crop(base, w, h, x0, y0, x1, y1)?;
        }
        8 => {
            let (w, h, tw, th) = (r.number()?, r.number()?, r.number()?, r.number()?);
            r.done()?;
            out = blackchpok_rgb_transform::blackchpok_resize(base, w, h, tw, th)?;
        }
        9 => {
            let (w, h, channels) = (r.number()?, r.number()?, r.number()?);
            r.done()?;
            out = blackchpok_png_filter::blackchpok_decode(base, w, h, channels)?;
        }
        10 => {
            let (w, h) = (r.number()?, r.number()?);
            r.done()?;
            out = blackchpok_png_filter::blackchpok_pack_rgb(base, w, h)?;
        }
        11 => {
            let (w, h) = (r.number()?, r.number()?);
            r.done()?;
            out = blackchpok_png_filter::blackchpok_pack_bgra(base, w, h)?;
        }
        12 => {
            let (w, h, channels) = (r.number()?, r.number()?, r.number()?);
            r.done()?;
            out = blackchpok_png_filter::blackchpok_decode_bgra(base, w, h, channels)?;
        }
        13 => {
            let (w, h, step) = (r.number()?, r.number()?, r.number()?);
            r.done()?;
            out = blackchpok_rgb_transform::blackchpok_shrink_bgra(base, w, h, step)?;
        }
        14 => {
            let count = r.number()?;
            let matrix = r.rest;
            out = blackchpok_vector_rank::blackchpok_cosine_batch(base, matrix, count)?;
        }
        15 => {
            r.done()?;
            out = vec![autonomous_policy::decision(base)?];
        }
        16 => {
            if !base.is_empty() { return Err("Invalid migration order base"); }
            let (repairs, pending) = (r.number()?, r.number()?);
            r.done()?;
            out = autonomous_policy::migration_order(repairs, pending)?;
        }
        17 => {
            r.done()?;
            out = autonomous_policy::dependency_order(base)?;
        }
        _ => return Err("Unknown Point Edit operation"),
    }
    let output_limit = if image_operation(op) { MAX_IMAGE + 1 } else { MAX_OUTPUT };
    if out.len() >= output_limit {
        return Err("Point Edit response exceeds limit");
    }
    Ok(out)
}

/// Write large results directly into caller storage, avoiding a full Rust
/// allocation and an additional complete file copy. Validate every request
/// before writing; reserve byte zero for the status tag.
fn dispatch_into(op: u32, base: &[u8], payload: &[u8], capacity: usize, mut copy: impl FnMut(usize, &[u8]))
    -> Result<Option<usize>, &'static str>
{
    let mut r = Reader { rest: payload };
    match op {
        4 => {
            let value = r.text()?;
            r.done()?;
            blackchpok_exact_edit::blackchpok_append_into(base, value, capacity, copy)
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
            blackchpok_exact_edit::blackchpok_apply_into(base, &changes, capacity, copy)
        }
        _ => {
            let data = dispatch(op, base, payload)?;
            if capacity < data.len() {
                return Ok(None);
            }
            copy(0, &data);
            Ok(Some(data.len()))
        }
    }
}

/// Safe exact-size output for language bindings which own their allocation.
/// The same wire parser, limits, UTF-8 and preimage checks as operation 5 apply.
/// On error the caller must discard the output; no bytes are returned as valid.
pub fn point_edit_apply_exact(base: &[u8], payload: &[u8], output: &mut [u8])
    -> Result<(), &'static str>
{
    if base.len() > MAX_FILE || payload.len() > MAX_WIRE || output.len() > MAX_FILE {
        return Err("Invalid bounded Point Edit request");
    }
    let size = output.len();
    let result = dispatch_into(5, base, payload, size, |offset, bytes| {
        output[offset..offset + bytes.len()].copy_from_slice(bytes);
    })?;
    if result != Some(size) {
        return Err("Native edit size mismatch");
    }
    Ok(())
}

#[no_mangle]
pub extern "C" fn chpok_png_filter_abi() -> u32 { 1 }

#[no_mangle]
pub extern "C" fn chpok_png_frame_abi() -> u32 { 1 }

#[no_mangle]
pub extern "C" fn chpok_rgb_transform_abi() -> u32 { 1 }

#[no_mangle]
pub extern "C" fn chpok_image_capacity_v1() -> u32 { MAX_IMAGE as u32 }

#[no_mangle]
pub extern "C" fn chpok_png_pack_abi() -> u32 { 1 }

#[no_mangle]
pub extern "C" fn chpok_screenshot_abi() -> u32 { 1 }

#[no_mangle]
pub extern "C" fn chpok_rag_cosine_abi() -> u32 { 1 }

#[no_mangle]
pub extern "C" fn chpok_autonomous_abi() -> u32 { 1 }

#[no_mangle]
pub extern "C" fn chpok_dependency_graph_abi() -> u32 { 1 }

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
    let (base_limit, payload_limit, output_limit) = if image_operation(op) {
        (MAX_IMAGE, if op == 6 { MAX_IMAGE + 2 } else { 24 }, MAX_IMAGE + 1)
    } else if op == 14 {
        (vector_rank::MAX_DIM * 8, 4 + vector_rank::MAX_DIM * vector_rank::MAX_ROWS * 8,
         vector_rank::MAX_ROWS * 8 + 1)
    } else if op == 15 {
        (6, 0, 2)
    } else if op == 16 {
        (0, 8, autonomous_policy::MAX_ORDER + 1)
    } else if op == 17 {
        (autonomous_policy::GRAPH_WIRE, 0, autonomous_policy::GRAPH_NODES * 4 + 1)
    } else {
        (MAX_FILE, MAX_WIRE, MAX_OUTPUT)
    };
    if base_len > base_limit || payload_len > payload_limit
        || output_capacity == 0 || output_capacity > output_limit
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
        // A C caller may provide uninitialized writable memory. Do not
        // construct a Rust reference to that memory; copy initialized input
        // slices only after the complete operation and capacity are validated.
        let capacity = output_capacity - 1;
        let copy = |offset: usize, bytes: &[u8]| {
            assert!(offset <= capacity && bytes.len() <= capacity - offset);
            if !bytes.is_empty() {
                // SAFETY: validated capacity, initialized source slice and
                // caller-guaranteed non-overlap, including tag at offset zero.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), output.add(offset + 1), bytes.len()) };
            }
        };
        match dispatch_into(op, base, payload, capacity, copy) {
            Ok(Some(n)) => {
                unsafe { output.write(0) };
                (n + 1) as isize
            }
            Ok(None) => -3,
            Err(message) => {
                let bytes = message.as_bytes();
                if bytes.len() > capacity {
                    return -3;
                }
                copy(0, bytes);
                unsafe { output.write(1) };
                (bytes.len() + 1) as isize
            }
        }
    }));
    match result {
        Ok(value) => value,
        Err(_) => -2,
    }
}

#[cfg(test)]
mod abi_tests {
    use super::*;

    fn dispatch_slice(op: u32, base: &[u8], payload: &[u8], out: &mut [u8])
        -> Result<Option<usize>, &'static str>
    {
        dispatch_into(op, base, payload, out.len(), |offset, bytes| {
            out[offset..offset + bytes.len()].copy_from_slice(bytes);
        })
    }

    #[test]
    fn large_image_budget_does_not_raise_text_limit() {
        let (w, h) = (3440usize, 1440usize);
        let base = vec![37u8; w*h*3];
        let mut request = Vec::new();
        number(&mut request, w);
        number(&mut request, h);
        let mut output = vec![0xa5; (w*3+1)*h+1];
        let size = unsafe {
            chpok_point_edit_v1(10, base.as_ptr(), base.len(), request.as_ptr(),
                request.len(), output.as_mut_ptr(), output.len())
        };
        assert_eq!(size as usize, output.len());
        assert_eq!(output[0], 0);
        assert!(output[1..].chunks_exact(w*3+1).all(|row|
            row[0] == 0 && row[1..].iter().all(|&v| v == 37)));
        let rejected = unsafe {
            chpok_point_edit_v1(1, base.as_ptr(), base.len(), request.as_ptr(),
                request.len(), output.as_mut_ptr(), output.len())
        };
        assert_eq!(rejected, -1);
        // Reject excessive declared length before any pointer is read.
        let rejected = unsafe {
            chpok_point_edit_v1(10, base.as_ptr(), MAX_IMAGE + 1, request.as_ptr(),
                request.len(), output.as_mut_ptr(), output.len())
        };
        assert_eq!(rejected, -1);
        assert!(dispatch(10, &base[..3], &request).is_err());
        let mut small = [0xa5; 3];
        assert_eq!(dispatch_slice(10, &base, &request, &mut small), Ok(None));
        assert_eq!(small, [0xa5; 3]);
    }

    #[test]
    fn rejects_malformed_frames() {
        for (op, payload) in [(0, vec![]), (1, vec![0]), (4, vec![255; 4]), (5, vec![0; 4])] {
            assert!(dispatch_slice(op, b"x", &payload, &mut [0; 32]).is_err());
        }
        assert!(dispatch(1, b"x", &[1, 0, 0, 0, 1, 0, 0, 0, 0]).is_err());
        let mut out = [0; 16];
        let result = unsafe {
            chpok_point_edit_v1(1, std::ptr::null(), 1, std::ptr::null(), 0, out.as_mut_ptr(), out.len())
        };
        assert_eq!(result, -1);
    }

    #[test]
    fn direct_large_output_matches_core_and_preserves_short_buffer() {
        let base = "ї\r\nx\r\n".as_bytes();
        let mut append_request = Vec::new();
        number(&mut append_request, 3);
        append_request.extend_from_slice(b"a\nb");
        let expected = append_text(base, "a\nb").unwrap();
        let mut result = vec![0xa5; expected.len()];
        assert_eq!(dispatch_slice(4, base, &append_request, &mut result), Ok(Some(expected.len())));
        assert_eq!(result, expected);
        let mut short = [0xa5; 2];
        assert_eq!(dispatch_slice(4, base, &append_request, &mut short), Ok(None));
        assert_eq!(short, [0xa5; 2]);

        let edits = vec![Change { start: 4, end: 5, replacement: b"hello".to_vec() }];
        let mut request = Vec::new();
        number(&mut request, edits.len());
        change(&mut request, &edits[0]);
        let expected = apply_changes(base, &edits).unwrap();
        let mut result = vec![0xa5; expected.len() + 5];
        assert_eq!(dispatch_slice(5, base, &request, &mut result), Ok(Some(expected.len())));
        assert_eq!(&result[..expected.len()], expected.as_slice());
        assert_eq!(&result[expected.len()..], &[0xa5; 5]);
        assert_eq!(dispatch_slice(5, base, &request, &mut short), Ok(None));
        assert_eq!(short, [0xa5; 2]);
        request.push(0);
        assert!(dispatch_slice(5, base, &request, &mut result).is_err());
    }

    #[test]
    fn exact_binding_output_checks_size_and_wire_errors() {
        let mut request = Vec::new();
        number(&mut request, 1);
        change(&mut request, &Change { start: 0, end: 1, replacement: b"yz".to_vec() });
        let mut exact = [0; 2];
        assert_eq!(point_edit_apply_exact(b"x", &request, &mut exact), Ok(()));
        assert_eq!(&exact, b"yz");
        assert!(point_edit_apply_exact(b"x", &request, &mut [0; 1]).is_err());
        assert!(point_edit_apply_exact(b"x", &request, &mut [0; 3]).is_err());
        assert!(point_edit_apply_exact(b"\xff", &request, &mut exact).is_err());
        request.push(0);
        assert!(point_edit_apply_exact(b"x", &request, &mut exact).is_err());
        let mut delete = Vec::new();
        number(&mut delete, 1);
        change(&mut delete, &Change { start: 0, end: 1, replacement: vec![] });
        assert_eq!(point_edit_apply_exact(b"x", &delete, &mut []), Ok(()));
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

#[cfg(test)]
mod original_name_compatibility_tests {
    use super::*;

    #[test]
    fn exact_edit_new_and_legacy_exports_share_implementation() {
        let prefixed = blackchpok_exact_edit::blackchpok_exact_changes(b"alpha beta", "beta", "gamma", false).unwrap();
        assert_eq!(prefixed, exact_changes(b"alpha beta", "beta", "gamma", false).unwrap());
        assert_eq!(blackchpok_exact_edit::blackchpok_apply_changes(b"alpha beta", &prefixed).unwrap(), b"alpha gamma");
        let old: fn(&[u8], &str, &str, bool) -> Result<Vec<Change>, &'static str> = exact_changes;
        let new: fn(&[u8], &str, &str, bool) -> Result<Vec<Change>, &'static str> = blackchpok_exact_edit::blackchpok_exact_changes;
        // Compare behavior, not function addresses: codegen can duplicate or merge addresses.
        assert_eq!(old(b"alpha beta", "beta", "gamma", false), new(b"alpha beta", "beta", "gamma", false));
        assert_eq!(old(b"alpha", "missing", "gamma", false), new(b"alpha", "missing", "gamma", false));
        let old = exact_changes(b"alpha beta", "beta", "gamma", false).unwrap();
        let new = exact_edit::exact_changes(b"alpha beta", "beta", "gamma", false).unwrap();
        assert_eq!(old, new);
        assert_eq!(exact_edit::apply_changes(b"alpha beta", &old).unwrap(), b"alpha gamma");
        assert_eq!(exact_edit::BOM, BOM);
        assert_eq!(exact_edit::MAX_FILE, MAX_FILE);
        assert!(exact_edit::exact_changes(b"alpha", "missing", "gamma", false).is_err());
    }

    #[test]
    fn verification_and_knowledge_aliases_preserve_type_and_version_identity() {
        let row = [1u8, 2, 3, 4, 5, 6];
        let previous = [0u8; 6];
        assert_eq!(blackchpok_png_filter::blackchpok_unfilter(&row, &previous, 3, 1), png_filter::unfilter(&row, &previous, 3, 1));
        assert_eq!(blackchpok_rgb_transform::blackchpok_crop(&row, 2, 1, 0, 0, 1, 1), rgb_transform::crop(&row, 2, 1, 0, 0, 1, 1));
        assert_eq!(blackchpok_vector_rank::blackchpok_cosine_scores(&[1.0, 0.0], &[&[1.0, 0.0]]), vector_rank::cosine_scores(&[1.0, 0.0], &[&[1.0, 0.0]]));
        assert!(blackchpok_vector_rank::blackchpok_cosine_scores(&[], &[]).is_err());
        let _: fn() -> Result<native_chain::Health, native_chain::Error> = blackchpok_chain_client::blackchpok_read_health;
        assert_eq!(blackchpok_chain_client::PORT, native_chain::PORT);
        assert_eq!(blackchpok_chain_client::blackchpok_supports_control(), native_chain::supports_control());
        assert!(blackchpok_chain_client::blackchpok_owner_development_grant().is_none());
        assert_eq!(blackchpok_migration::blackchpok_model_id("fixture"), native_migration::model_id("fixture"));
        assert_eq!(blackchpok_migration::blackchpok_model_id(""), native_migration::model_id(""));
        assert_eq!(blackchpok_migration::blackchpok_plan_order(&[vec![], vec![0]]), native_migration::plan_order(&[vec![], vec![0]]));
        assert_eq!(blackchpok_migration_parts::blackchpok_function_parts("def f():\n    return 1\n"), native_migration_parts::function_parts("def f():\n    return 1\n"));
        assert_eq!(blackchpok_migration_contract::blackchpok_cases(native_migration_contract::PATH, native_migration_contract::BLOB), Some(native_migration_contract::CASES));
        assert_eq!(blackchpok_migration_contract::blackchpok_cases("unknown.py", ""), None);
        assert!(blackchpok_gguf::blackchpok_read_metadata(&b"bad"[..], 3).is_err());
        let _: fn(blackchpok_migration::Source) -> native_migration::Source = |v| v;
        let _: fn(blackchpok_migration_point::GenerationStrategy) -> native_migration_point::GenerationStrategy = |v| v;
        #[cfg(windows)]
        let _: fn(blackchpok_process::blackchpok_process_job::Job) -> native_process::process_job::Job = |v| v;
        // Verify the exact reviewed SR-09 source pins after the physical move.
        let ctx = include_str!("blackchpok_context_policy.rs").replace("\r\n", "\n");
        let auto = include_str!("blackchpok_autonomous_policy.rs").replace("\r\n", "\n");
        assert_eq!(blackchpok_verification_compiler::blackchpok_sha256(ctx.as_bytes()), blackchpok_rust_migration_plan::BLACKCHPOK_REVIEWED_CONTEXT_SHA256);
        assert_eq!(blackchpok_verification_compiler::blackchpok_sha256(auto.as_bytes()), "2bd034419d90255450f809fa06d7cd77ed0f66bad3b025501778f01c0d96fcdf");
        assert_eq!(blackchpok_context_policy::blackchpok_retention(0, 0, 0, 0), context_policy::retention(0, 0, 0, 0));
        assert_eq!(blackchpok_autonomous_policy::blackchpok_decision(&[0; 6]), autonomous_policy::decision(&[0; 6]));
        assert_eq!(blackchpok_public_migration::blackchpok_git_blob(b"fixture"), native_public_migration::git_blob(b"fixture"));
        let _: fn(&std::path::Path, &str, &[native_migration::Source], &str)->std::io::Result<usize> = blackchpok_migration_drafts::blackchpok_verify_handoff;
        assert_eq!(blackchpok_queue::blackchpok_checksum(b"fixture"), native_queue::checksum(b"fixture"));
        let _: fn(blackchpok_queue::NativeQueue) -> native_queue::NativeQueue = |value| value;
        let _: fn(blackchpok_rag::Index) -> native_rag::Index = |value| value;
        let _: fn(&std::path::Path)->std::io::Result<()> = blackchpok_durable::blackchpok_sync_directory;
        let _: fn(&std::path::Path,&std::path::Path,bool)->std::io::Result<()> = blackchpok_durable::blackchpok_publish_staged;
        let mut a=0; let mut b=0;
        for progress in [false,false,true,false] { assert_eq!(blackchpok_migration_pipeline::blackchpok_next_round_wait(&mut a,progress),native_migration_pipeline::next_round_wait(&mut b,progress)); assert_eq!(a,b); }
        let manifest = b"https://example.org/v1\tanonymous\t1\t31000\n";
        assert_eq!(blackchpok_discovery::blackchpok_parse_manifest(manifest), native_discovery::parse_manifest(manifest));
        assert!(blackchpok_discovery::blackchpok_parse_manifest(b"invalid").is_err());
        let endpoint = native_migration::Endpoint::parse("https://example.org/v1").unwrap();
        assert_eq!(blackchpok_discovery::blackchpok_free_rule(&endpoint), None);
        assert_eq!(blackchpok_discovery::blackchpok_free_access(&endpoint), native_discovery::FreeAccess::Unverified);
        assert_eq!(blackchpok_resources::blackchpok_storage_below_reserve(None, 1024), native_resources::storage_below_reserve(None, 1024));
        assert_eq!(blackchpok_resources::blackchpok_parse_nvidia_sample(b"invalid"), native_resources::parse_nvidia_sample(b"invalid"));
        let _: fn(blackchpok_discovery_state::History) -> native_discovery_state::History = |value| value;
        let _: fn(blackchpok_runtime_profile::Candidate) -> native_runtime_profile::Candidate = |value| value;
        let _: fn(blackchpok_agent::Agent) -> native_agent::Agent = |value| value;
        let _: fn(blackchpok_local_model::Client) -> native_local_model::Client = |value| value;
        assert_eq!(blackchpok_embedded_runtime::ADDRESS, native_embedded::ADDRESS);
        let history = vec![(String::from("user"), String::from("answer"))];
        assert_eq!(blackchpok_local_model::blackchpok_recent_turns(&history), native_local_model::recent_turns(&history));
        assert_eq!(blackchpok_local_model::blackchpok_quote("a\"b"), native_local_model::quote("a\"b"));
        assert_eq!(blackchpok_verification_compiler::blackchpok_sha256(b"fixture"), native_migration_compiler::sha256(b"fixture"));
        let receipt = native_migration_compiler::Receipt { sha256: blackchpok_verification_compiler::blackchpok_sha256(b"fixture"), image: format!("sha256:{}", "a".repeat(64)), state: native_migration_compiler::State::Failed, codes: vec!["E0432".into()], locations: vec![], suggestions: vec![] };
        assert!(blackchpok_verification_compiler::blackchpok_needs_dependency_trial(&receipt));
        assert_eq!(blackchpok_verification_compiler::blackchpok_needs_dependency_trial(&receipt), native_migration_compiler::needs_dependency_trial(&receipt));
        assert_eq!(blackchpok_rust_migration_plan::blackchpok_model_route_hint("# unknown fixture", None), native_module_migration::model_route_hint("# unknown fixture", None));
        assert!(blackchpok_rust_migration_plan::blackchpok_model_route_hint("# unknown fixture", None).is_empty());
        assert_eq!(blackchpok_agent_knowledge::blackchpok_score_quality("BABABBBBBB"), native_migration_knowledge::score_quality("BABABBBBBB"));
        assert_eq!(blackchpok_agent_knowledge::blackchpok_score_quality("invalid"), None);
        assert_eq!(blackchpok_agent_knowledge::blackchpok_cloud_advice(), native_migration_knowledge::cloud_advice());
        assert_eq!(blackchpok_agent_knowledge::blackchpok_visual_parity_advice("widget.grid()"), native_migration_knowledge::visual_parity_advice("widget.grid()"));
        let old: native_guardian::PermissionMode = verification::PermissionMode::ReadOnly;
        assert_eq!(old, native_guardian::PermissionMode::ReadOnly);
        let state: native_migration_compiler::State = blackchpok_verification_compiler::State::Compiled;
        let _: verification::PermissionMode = blackchpok_verification::PermissionMode::ReadOnly;
        let _: fn(blackchpok_rust_migration_plan::Plan) -> rust_migration_plan::Plan = |value| value;
        assert_eq!(blackchpok_agent_knowledge::VERSION, agent_knowledge::VERSION);
        assert_eq!(state, native_migration_compiler::State::Compiled);
        assert_eq!(verification_compiler::sha256(b"fixture"), native_migration_compiler::sha256(b"fixture"));
        let score: native_migration_knowledge::KnowledgeScore = agent_knowledge::KnowledgeScore { passed: 10, total: 10, missed: 0 };
        assert_eq!(score.passed, 10);
        assert_eq!(agent_knowledge::VERSION, native_migration_knowledge::VERSION);
        assert_eq!(agent_knowledge::QUALITY_VERSION, native_migration_knowledge::QUALITY_VERSION);
        fn same_plan(value: rust_migration_plan::Plan) -> native_module_migration::Plan { value }
        let _identity: fn(rust_migration_plan::Plan) -> native_module_migration::Plan = same_plan;
    }
}

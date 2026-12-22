//! Optional PyO3 bridge to the same bounded native ABI as ctypes.
//! It owns every buffer, executes no file or network operations.
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyBytesMethods};
use blackchpok_point_edit::{chpok_point_edit_abi, chpok_point_edit_v1, point_edit_apply_exact, append_suffix, MAX_FILE, MAX_IMAGE};

const MAX_WIRE: usize = MAX_FILE + 256 * 12 + 16;

#[pyfunction]
fn abi_version() -> u32 {
    chpok_point_edit_abi()
}

// Advertise exactly the same optional image operations as the root ABI.
#[pyfunction]
fn chpok_png_filter_abi() -> u32 { blackchpok_point_edit::chpok_png_filter_abi() }

#[pyfunction]
fn chpok_png_frame_abi() -> u32 { blackchpok_point_edit::chpok_png_frame_abi() }

#[pyfunction]
fn chpok_rgb_transform_abi() -> u32 { blackchpok_point_edit::chpok_rgb_transform_abi() }

#[pyfunction]
fn chpok_png_pack_abi() -> u32 { blackchpok_point_edit::chpok_png_pack_abi() }

#[pyfunction]
fn chpok_screenshot_abi() -> u32 { blackchpok_point_edit::chpok_screenshot_abi() }

#[pyfunction]
fn chpok_rag_cosine_abi() -> u32 { blackchpok_point_edit::chpok_rag_cosine_abi() }

#[pyfunction]
fn chpok_autonomous_abi() -> u32 { blackchpok_point_edit::chpok_autonomous_abi() }

#[pyfunction]
fn chpok_dependency_graph_abi() -> u32 { blackchpok_point_edit::chpok_dependency_graph_abi() }

#[pyfunction]
fn chpok_image_capacity_v1() -> u32 { blackchpok_point_edit::chpok_image_capacity_v1() }

#[pyfunction]
fn dispatch<'py>(
    py: Python<'py>, op: u32, base: &Bound<'py, PyBytes>,
    payload: &Bound<'py, PyBytes>, capacity: usize,
) -> PyResult<Bound<'py, PyBytes>> {
    let base = base.as_bytes();
    let payload = payload.as_bytes();
    let (base_limit, payload_limit, output_limit) = match op {
        1..=5 => (MAX_FILE, MAX_WIRE, MAX_WIRE + 1),
        6 => (MAX_IMAGE, MAX_IMAGE + 2, MAX_IMAGE + 1),
        7..=13 => (MAX_IMAGE, 24, MAX_IMAGE + 1),
        14 => (8192 * 8, 4 + 8192 * 64 * 8, 64 * 8 + 1),
        15 => (6, 0, 2),
        16 => (0, 8, 65537),
        17 => (4 * (2 + 8192 + 262144), 0, 8192 * 4 + 1),
        _ => return Err(PyValueError::new_err("Unknown native operation")),
    };
    if base.len() > base_limit || payload.len() > payload_limit
        || capacity == 0 || capacity > output_limit {
        return Err(PyValueError::new_err("Invalid bounded Point Edit request"));
    }
    let mut output = vec![0u8; capacity];
    // SAFETY: borrowed Python bytes remain alive and immutable during the call.
    // The owned output has the validated capacity and cannot overlap inputs.
    // The existing Rust ABI catches panics and does not retain pointers.
    let size = unsafe {
        chpok_point_edit_v1(op, base.as_ptr(), base.len(), payload.as_ptr(),
                            payload.len(), output.as_mut_ptr(), output.len())
    };
    if size < 1 || size as usize > capacity {
        return Err(PyRuntimeError::new_err("Point Edit native ABI failure"));
    }
    Ok(PyBytes::new(py, &output[..size as usize]))
}

/// Fill the final Python bytes allocation directly. No intermediate Vec,
/// tagged response or Python slice of the full edited file is needed.
#[pyfunction]
fn apply_exact<'py>(
    py: Python<'py>, base: &Bound<'py, PyBytes>,
    payload: &Bound<'py, PyBytes>, size: usize,
) -> PyResult<Bound<'py, PyBytes>> {
    let base = base.as_bytes();
    let payload = payload.as_bytes();
    if base.len() > MAX_FILE || payload.len() > MAX_WIRE || size > MAX_FILE {
        return Err(PyValueError::new_err("Invalid bounded Point Edit request"));
    }
    PyBytes::new_with(py, size, |output| {
        point_edit_apply_exact(base, payload, output).map_err(PyValueError::new_err)
    })
}

/// The core validates all bytes and computes only the bounded suffix.
/// Python owns the final allocation; neither a full Rust result nor a
/// tagged response is needed for this operation.
#[pyfunction]
fn append_direct<'py>(
    py: Python<'py>, base: &Bound<'py, PyBytes>, value: &Bound<'py, PyBytes>,
) -> PyResult<Bound<'py, PyBytes>> {
    let base = base.as_bytes();
    let value = std::str::from_utf8(value.as_bytes())
        .map_err(|_| PyValueError::new_err("Invalid bounded text bytes"))?;
    let suffix = append_suffix(base, value).map_err(PyValueError::new_err)?;
    PyBytes::new_with(py, base.len() + suffix.len(), |output| {
        let (prefix, tail) = output.split_at_mut(base.len());
        prefix.copy_from_slice(base);
        tail.copy_from_slice(&suffix);
        Ok(())
    })
}

#[pymodule]
fn _blackchpok_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(dispatch, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_png_filter_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_png_frame_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_rgb_transform_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_png_pack_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_screenshot_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_rag_cosine_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_autonomous_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_dependency_graph_abi, m)?)?;
    m.add_function(wrap_pyfunction!(chpok_image_capacity_v1, m)?)?;
    m.add_function(wrap_pyfunction!(apply_exact, m)?)?;
    m.add_function(wrap_pyfunction!(append_direct, m)?)?;
    Ok(())
}

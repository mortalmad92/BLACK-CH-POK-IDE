//! Bounded RGB screenshot kernels; no filesystem, GPU, or unsafe code.
#![forbid(unsafe_code)]
use crate::MAX_IMAGE;

fn rgb_len(w: usize, h: usize) -> Result<usize, &'static str> {
    if w == 0 || h == 0 {
        return Err("Invalid RGB dimensions");
    }
    w.checked_mul(h).and_then(|n| n.checked_mul(3))
        .filter(|&n| n <= MAX_IMAGE).ok_or("RGB buffer exceeds limit")
}

pub fn blackchpok_crop(rgb: &[u8], w: usize, h: usize, x0: usize, y0: usize,
            x1: usize, y1: usize) -> Result<Vec<u8>, &'static str> {
    if rgb_len(w, h)? != rgb.len() || !(x0 < x1 && x1 <= w && y0 < y1 && y1 <= h) {
        return Err("Invalid RGB crop");
    }
    let mut out = Vec::with_capacity(rgb_len(x1 - x0, y1 - y0)?);
    for y in y0..y1 {
        out.extend_from_slice(&rgb[(y * w + x0) * 3..(y * w + x1) * 3]);
    }
    Ok(out)
}

/// Match Python's floating point box boundaries, integer average and
/// zero-filled cells if an individual target axis is enlarged.
pub fn blackchpok_resize(rgb: &[u8], w: usize, h: usize, tw: usize, th: usize)
    -> Result<Vec<u8>, &'static str>
{
    if rgb_len(w, h)? != rgb.len() {
        return Err("Invalid RGB input length");
    }
    let size = rgb_len(tw, th)?;
    if tw >= w && th >= h {
        return Err("No-op resize must be handled by host");
    }
    let mut out = vec![0; size];
    let xr = w as f64 / tw as f64;
    let yr = h as f64 / th as f64;
    for ty in 0..th {
        let y0 = (ty as f64 * yr) as usize;
        let y1 = (y0 + 1).max(((ty + 1) as f64 * yr) as usize).min(h);
        for tx in 0..tw {
            let x0 = (tx as f64 * xr) as usize;
            let x1 = (x0 + 1).max(((tx + 1) as f64 * xr) as usize).min(w);
            let (mut r, mut g, mut b, mut count) = (0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = (sy * w + sx) * 3;
                    r += u64::from(rgb[i]);
                    g += u64::from(rgb[i + 1]);
                    b += u64::from(rgb[i + 2]);
                    count += 1;
                }
            }
            if count != 0 {
                let i = (ty * tw + tx) * 3;
                out[i] = (r / count) as u8;
                out[i + 1] = (g / count) as u8;
                out[i + 2] = (b / count) as u8;
            }
        }
    }
    Ok(out)
}

/// Match screenshot.shrink_png: average complete integer blocks and discard edges.
pub fn blackchpok_shrink_bgra(bgra: &[u8], w: usize, h: usize, step: usize) -> Result<Vec<u8>, &'static str> {
    const BAD: &str = "Invalid BGRA shrink";
    if w < 4 || h < 4 || step < 2 || step > w.min(h)
        || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(bgra.len())
        || bgra.len() > MAX_IMAGE {
        return Err(BAD);
    }
    let (ow, oh) = (w / step, h / step);
    let mut out = Vec::with_capacity(ow * oh * 4);
    let area = (step * step) as u64;
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = [0u64; 4];
            for dy in 0..step {
                let start = ((y * step + dy) * w + x * step) * 4;
                for pixel in bgra[start..start + step * 4].chunks_exact(4) {
                    for c in 0..4 { sum[c] += u64::from(pixel[c]); }
                }
            }
            out.extend(sum.map(|v| (v / area) as u8));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bgra_integer_blocks_discard_edges() {
        let pixels: Vec<u8> = (0..5*5).flat_map(|i| [i, i+1, i+2, 255]).collect();
        assert_eq!(shrink_bgra(&pixels, 5, 5, 2).unwrap(),
                   [3,4,5,255,5,6,7,255,13,14,15,255,15,16,17,255]);
        assert!(shrink_bgra(&pixels, 5, 5, 6).is_err());
        assert!(shrink_bgra(&[], usize::MAX, 5, 2).is_err());
    }

    #[test]
    fn crop_and_average() {
        let rgb = [10,20,30, 30,40,50, 50,60,70, 70,80,90];
        assert_eq!(crop(&rgb, 2, 2, 1, 0, 2, 2).unwrap(), [30,40,50,70,80,90]);
        assert_eq!(resize(&rgb, 2, 2, 1, 1).unwrap(), [40,50,60]);
        assert_eq!(resize(&rgb, 2, 2, 3, 1).unwrap(), [30,40,50,30,40,50,50,60,70]);
        assert!(crop(&rgb, 2, 2, 0, 0, 3, 2).is_err());
        assert!(resize(&rgb, usize::MAX, 2, 1, 1).is_err());
    }
}

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_crop as crop;
pub use self::blackchpok_resize as resize;
pub use self::blackchpok_shrink_bgra as shrink_bgra;

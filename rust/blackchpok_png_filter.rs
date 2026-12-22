//! Pure PNG scanline reconstruction. Input/output lengths are bounded by the host ABI.
#![forbid(unsafe_code)]
#[path = "blackchpok_generated_paeth.rs"]
mod blackchpok_generated_paeth;

pub fn blackchpok_unfilter(row: &[u8], previous: &[u8], channels: usize, filter: u8) -> Result<Vec<u8>, &'static str> {
    if !matches!(channels, 3 | 4) || row.len() != previous.len()
        || row.len() % channels != 0 || !matches!(filter, 1..=4) {
        return Err("Invalid PNG scanline");
    }
    let mut out = row.to_vec();
    reconstruct(&mut out, previous, channels, filter);
    Ok(out)
}

fn reconstruct(out: &mut [u8], previous: &[u8], channels: usize, filter: u8) {
    for i in 0..out.len() {
        let left = if i >= channels { out[i - channels] } else { 0 };
        let up = previous[i];
        let up_left = if i >= channels { previous[i - channels] } else { 0 };
        let predictor = match filter {
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            4 => blackchpok_generated_paeth::blackchpok_pypriv_paeth(i64::from(left), i64::from(up), i64::from(up_left)) as u8,
            _ => unreachable!(),
        };
        out[i] = out[i].wrapping_add(predictor);
    }
}

/// Decode the complete inflated frame in one ABI call. Keep the previous
/// unfiltered row (including alpha) until the next predictor has used it.
pub fn blackchpok_decode(raw: &[u8], width: usize, height: usize, channels: usize) -> Result<Vec<u8>, &'static str> {
    decode_frame(raw, width, height, channels, false)
}

pub fn blackchpok_decode_bgra(raw: &[u8], width: usize, height: usize, channels: usize) -> Result<Vec<u8>, &'static str> {
    decode_frame(raw, width, height, channels, true)
}

fn decode_frame(raw: &[u8], width: usize, height: usize, channels: usize, bgra: bool) -> Result<Vec<u8>, &'static str> {
    const BAD: &str = "Invalid PNG frame";
    if !matches!(channels, 3 | 4) || width == 0 || height == 0 || raw.len() > super::MAX_IMAGE {
        return Err(BAD);
    }
    let stride = width.checked_mul(channels).ok_or(BAD)?;
    let size = stride.checked_add(1).ok_or(BAD)?;
    if size.checked_mul(height) != Some(raw.len()) {
        return Err(BAD);
    }
    let output_size = width.checked_mul(height).and_then(|n| n.checked_mul(if bgra { 4 } else { 3 }))
        .filter(|&n| n <= super::MAX_IMAGE).ok_or(BAD)?;
    let mut rgb = Vec::with_capacity(output_size);
    let mut previous = vec![0; stride];
    let mut line = vec![0; stride];
    for row in raw.chunks_exact(size) {
        line.copy_from_slice(&row[1..]);
        match row[0] {
            0 => (),
            kind @ 1..=4 => reconstruct(&mut line, &previous, channels, kind),
            _ => return Err(BAD),
        }
        if bgra {
            for pixel in line.chunks_exact(channels) {
                rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0],
                    if channels == 4 { pixel[3] } else { 255 }]);
            }
        } else if channels == 3 {
            rgb.extend_from_slice(&line);
        } else {
            for pixel in line.chunks_exact(4) {
                rgb.extend_from_slice(&pixel[..3]);
            }
        }
        std::mem::swap(&mut previous, &mut line);
    }
    Ok(rgb)
}

/// Encode the filter-none scanlines consumed by the existing Python zlib
/// encoder. No compression, filesystem access or change to PNG format.
pub fn blackchpok_pack_rgb(rgb: &[u8], width: usize, height: usize) -> Result<Vec<u8>, &'static str> {
    pack_frame(rgb, width, height, false)
}

pub fn blackchpok_pack_bgra(bgra: &[u8], width: usize, height: usize) -> Result<Vec<u8>, &'static str> {
    pack_frame(bgra, width, height, true)
}

fn pack_frame(rgb: &[u8], width: usize, height: usize, bgra: bool) -> Result<Vec<u8>, &'static str> {
    const BAD: &str = "Invalid RGB frame";
    if width == 0 || height == 0 || rgb.len() > super::MAX_IMAGE {
        return Err(BAD);
    }
    let stride = width.checked_mul(if bgra { 4 } else { 3 }).ok_or(BAD)?;
    if stride.checked_mul(height) != Some(rgb.len()) {
        return Err(BAD);
    }
    let size = width.checked_mul(3).and_then(|n| n.checked_add(1)).and_then(|n| n.checked_mul(height))
        .filter(|&n| n <= super::MAX_IMAGE).ok_or(BAD)?;
    let mut raw = Vec::with_capacity(size);
    for row in rgb.chunks_exact(stride) {
        raw.push(0);
        if bgra {
            for pixel in row.chunks_exact(4) {
                raw.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
        } else {
            raw.extend_from_slice(row);
        }
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pack_roundtrip_and_invalid_frames() {
        let rgb = [1,2,3,4,5,6,7,8,9,10,11,12];
        let raw = pack_rgb(&rgb, 2, 2).unwrap();
        assert_eq!(raw, [0,1,2,3,4,5,6,0,7,8,9,10,11,12]);
        assert_eq!(decode(&raw, 2, 2, 3).unwrap(), rgb);
        assert!(pack_rgb(&rgb, 1, 1).is_err());
        assert!(pack_rgb(&[], 0, 1).is_err());
        assert!(pack_rgb(&[], usize::MAX, 1).is_err());
        assert!(pack_rgb(&[], 1, usize::MAX).is_err());
    }

    #[test]
    fn bgra_alpha_and_channel_order() {
        assert_eq!(pack_bgra(&[3,2,1,7,6,5,4,8], 2, 1).unwrap(), [0,1,2,3,4,5,6]);
        assert_eq!(decode_bgra(&[0,1,2,3,7], 1, 1, 4).unwrap(), [3,2,1,7]);
        assert_eq!(decode_bgra(&[0,1,2,3], 1, 1, 3).unwrap(), [3,2,1,255]);
        assert!(decode_bgra(&[5,1,2,3], 1, 1, 3).is_err());
        assert!(pack_bgra(&[1,2,3], 1, 1).is_err());
    }

    #[test]
    fn frames() {
        assert_eq!(decode(&[0, 1, 2, 3, 255, 2, 4, 5, 6, 1], 1, 2, 4).unwrap(), [1,2,3,5,7,9]);
        assert_eq!(decode(&[1, 1, 2, 3, 4, 5, 6], 2, 1, 3).unwrap(), [1,2,3,5,7,9]);
        assert!(decode(&[5,0,0,0], 1, 1, 3).is_err());
        assert!(decode(&[0; 3], 1, 1, 3).is_err());
        assert!(decode(&[], usize::MAX, 1, 4).is_err());
        assert!(decode(&[], 0, 1, 3).is_err());
    }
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

// Legacy Rust API names refer to the same function items.
pub use self::blackchpok_unfilter as unfilter;
pub use self::blackchpok_decode as decode;
pub use self::blackchpok_decode_bgra as decode_bgra;
pub use self::blackchpok_pack_rgb as pack_rgb;
pub use self::blackchpok_pack_bgra as pack_bgra;

//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-EXACT-EDIT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: byte-preserving localized edits and bounded previews.
//! INVARIANT: validated preimages, UTF-8 and CRLF boundaries, no filesystem effects.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_exact_edit.rs.
//! Original Python reference remains a test-only oracle.
#![forbid(unsafe_code)]

pub const BLACKCHPOK_MAX_FILE: usize = 8 * 1024 * 1024;
pub const BLACKCHPOK_MAX_REPLACEMENT: usize = 256 * 1024;
pub const BLACKCHPOK_BOM: &[u8] = b"\xef\xbb\xbf";
type BlackChpokEditResult<T> = Result<T, &'static str>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlackChpokChange {
    pub start: usize,
    pub end: usize,
    pub replacement: Vec<u8>,
}

fn blackchpok_validate(data: &[u8], limit: usize) -> BlackChpokEditResult<()> {
    if data.len() > limit || data.contains(&0) {
        return Err("Invalid bounded text bytes");
    }
    std::str::from_utf8(data).map_err(|_| "Invalid bounded text bytes")?;
    Ok(())
}

fn blackchpok_first_eol(data: &[u8]) -> Option<(usize, usize)> {
    let i = data.iter().position(|&b| b == b'\r' || b == b'\n')?;
    let n = if data[i] == b'\r' && data.get(i + 1) == Some(&b'\n') {
        2
    } else {
        1
    };
    Some((i, i + n))
}

fn blackchpok_range(base: &[u8], start: usize, end: usize) -> BlackChpokEditResult<(usize, usize, usize)> {
    if start == 0 || start > end {
        return Err("Invalid line range");
    }
    blackchpok_validate(base, BLACKCHPOK_MAX_FILE)?;
    let mut cursor = if base.starts_with(BLACKCHPOK_BOM) { BLACKCHPOK_BOM.len() } else { 0 };
    let mut number = 1;
    let mut left = 0;
    while cursor < base.len() {
        let (body, right) = match blackchpok_first_eol(&base[cursor..]) {
            Some((a, b)) => (cursor + a, cursor + b),
            None => (base.len(), base.len()),
        };
        if number == start {
            left = cursor;
        }
        if number == end {
            return Ok((left, body, right));
        }
        cursor = right;
        number += 1;
    }
    Err("Line range outside current revision")
}

pub fn blackchpok_line_span(base: &[u8], start: usize, end: usize) -> BlackChpokEditResult<(usize, usize)> {
    let (left, _, right) = blackchpok_range(base, start, end)?;
    Ok((left, right))
}

fn blackchpok_line_style(base: &[u8], left: usize, right: usize) -> &[u8] {
    if let Some((a, b)) = blackchpok_first_eol(&base[left..right]) {
        return &base[left + a..left + b];
    }
    if let Some((a, b)) = blackchpok_first_eol(&base[right..]) {
        return &base[right + a..right + b];
    }
    match base[..left].iter().rposition(|&b| b == b'\n' || b == b'\r') {
        Some(i) if base[i] == b'\n' && i > 0 && base[i - 1] == b'\r' => &base[i - 1..i + 1],
        Some(i) => &base[i..i + 1],
        None => b"\n",
    }
}

fn blackchpok_normalize(data: &[u8], style: &[u8]) -> Vec<u8> {
    // Callers bound the input; the largest possible expansion is 2x.
    let mut result = Vec::with_capacity(data.len());
    let mut cursor = 0;
    while let Some((a, b)) = blackchpok_first_eol(&data[cursor..]) {
        result.extend_from_slice(&data[cursor..cursor + a]);
        result.extend_from_slice(style);
        cursor += b;
    }
    result.extend_from_slice(&data[cursor..]);
    result
}

fn blackchpok_check_size(size: usize) -> BlackChpokEditResult<()> {
    if size > BLACKCHPOK_MAX_FILE {
        Err("Edited file exceeds size limit")
    } else {
        Ok(())
    }
}

pub fn blackchpok_line_change(base: &[u8], start: usize, end: usize, value: &str) -> BlackChpokEditResult<BlackChpokChange> {
    let (left, body, right) = blackchpok_range(base, start, end)?;
    blackchpok_validate(value.as_bytes(), BLACKCHPOK_MAX_REPLACEMENT)?;
    let style = blackchpok_line_style(base, left, right);
    let mut replacement = blackchpok_normalize(value.as_bytes(), style);
    if !replacement.is_empty() {
        if replacement.ends_with(style) {
            replacement.truncate(replacement.len() - style.len());
        }
        replacement.extend_from_slice(&base[body..right]);
    }
    blackchpok_validate(&replacement, BLACKCHPOK_MAX_REPLACEMENT)?;
    blackchpok_check_size(base.len() - (right - left) + replacement.len())?;
    Ok(BlackChpokChange { start: left, end: right, replacement })
}

fn blackchpok_append_parts<'a>(base: &'a [u8], value: &str) -> BlackChpokEditResult<(&'a [u8], Vec<u8>, &'a [u8], usize)> {
    blackchpok_validate(base, BLACKCHPOK_MAX_FILE)?;
    blackchpok_validate(value.as_bytes(), BLACKCHPOK_MAX_REPLACEMENT)?;
    if value.as_bytes().iter().all(|&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 11 | 12)) {
        return Err("Empty append");
    }
    let style = blackchpok_line_style(base, base.len(), base.len());
    let raw = blackchpok_normalize(value.as_bytes(), style);
    blackchpok_validate(&raw, BLACKCHPOK_MAX_REPLACEMENT)?;
    let separator = if !base.is_empty() && base != BLACKCHPOK_BOM && !base.ends_with(b"\r") && !base.ends_with(b"\n") {
        style
    } else {
        b""
    };
    let tail = if raw.ends_with(style) { b"" } else { style };
    let size = base.len() + separator.len() + raw.len() + tail.len();
    blackchpok_check_size(size)?;
    Ok((separator, raw, tail, size))
}

/// Produce only the appended suffix after checking the complete file and
/// projected length. Bindings can allocate the final object once and copy
/// the unchanged prefix directly, without a full-sized intermediate Vec.
pub fn blackchpok_append_suffix(base: &[u8], value: &str) -> BlackChpokEditResult<Vec<u8>> {
    let (separator, raw, tail, size) = blackchpok_append_parts(base, value)?;
    let mut suffix = Vec::with_capacity(size - base.len());
    suffix.extend_from_slice(separator);
    suffix.extend_from_slice(&raw);
    suffix.extend_from_slice(tail);
    Ok(suffix)
}

pub fn blackchpok_append_text(base: &[u8], value: &str) -> BlackChpokEditResult<Vec<u8>> {
    let (separator, raw, tail, size) = blackchpok_append_parts(base, value)?;
    let mut result = Vec::with_capacity(size);
    for part in [base, separator, raw.as_slice(), tail] {
        result.extend_from_slice(part);
    }
    Ok(result)
}

/// Validate before touching caller storage. A short buffer is not an edit error.
pub(crate) fn blackchpok_append_into(base: &[u8], value: &str, capacity: usize, mut copy: impl FnMut(usize, &[u8])) -> BlackChpokEditResult<Option<usize>> {
    let (separator, raw, tail, size) = blackchpok_append_parts(base, value)?;
    if capacity < size {
        return Ok(None);
    }
    let mut cursor = 0;
    for part in [base, separator, raw.as_slice(), tail] {
        copy(cursor, part);
        cursor += part.len();
    }
    Ok(Some(size))
}

/// Streaming KMP on canonical newlines. The ring stores source byte offsets
/// only for the bounded preimage, not a second copy of the whole file.
pub fn blackchpok_exact_changes(base: &[u8], old: &str, new: &str, replace_all: bool) -> BlackChpokEditResult<Vec<BlackChpokChange>> {
    blackchpok_validate(base, BLACKCHPOK_MAX_FILE)?;
    blackchpok_validate(old.as_bytes(), BLACKCHPOK_MAX_REPLACEMENT)?;
    blackchpok_validate(new.as_bytes(), BLACKCHPOK_MAX_REPLACEMENT)?;
    if old.is_empty() {
        return Err("A nonempty exact preimage is required");
    }
    let needle = blackchpok_normalize(old.as_bytes(), b"\n");
    let n = needle.len();
    let mut prefix = vec![0usize; n];
    let mut matched = 0;
    for i in 1..n {
        while matched > 0 && needle[i] != needle[matched] {
            matched = prefix[matched - 1];
        }
        if needle[i] == needle[matched] {
            matched += 1;
        }
        prefix[i] = matched;
    }
    let mut ring = vec![0usize; n];
    let mut cursor = if base.starts_with(BLACKCHPOK_BOM) { BLACKCHPOK_BOM.len() } else { 0 };
    let mut slot = 0usize;
    matched = 0;
    let mut spans = Vec::new();
    while cursor < base.len() {
        // When no prefix is pending, skip bytes that cannot start a match.
        // CR and LF are equivalent starts only for a canonical newline.
        // A non-newline UTF-8 needle starts on a non-continuation byte.
        if matched == 0 {
            let first = needle[0];
            let next = if first == b'\n' {
                base[cursor..].iter().position(|&b| b == b'\r' || b == b'\n')
            } else {
                base[cursor..].iter().position(|&b| b == first)
            };
            match next {
                Some(offset) => cursor += offset,
                None => break,
            }
        }
        let start = cursor;
        let b = match base[cursor] {
            b'\r' => {
                cursor += if base.get(cursor + 1) == Some(&b'\n') { 2 } else { 1 };
                b'\n'
            }
            b => {
                cursor += 1;
                b
            }
        };
        ring[slot] = start;
        slot += 1;
        if slot == n {
            slot = 0;
        }
        while matched > 0 && b != needle[matched] {
            matched = prefix[matched - 1];
        }
        if b == needle[matched] {
            matched += 1;
        }
        if matched == n {
            // A full match consumed the last n canonical bytes, so the
            // next ring slot holds the first source offset of this match.
            spans.push((ring[slot], cursor));
            if spans.len() > 256 || (spans.len() > 1 && !replace_all) {
                return Err("Ambiguous or excessive matches; narrow the fragment");
            }
            matched = 0; // same nonoverlapping semantics as Python finditer
        }
    }
    if spans.is_empty() {
        return Err("Exact preimage not found; read the current fragment");
    }
    let mut changes = Vec::with_capacity(spans.len());
    let mut size = base.len();
    for (start, end) in spans {
        let replacement = if blackchpok_first_eol(new.as_bytes()).is_some() {
            blackchpok_normalize(new.as_bytes(), blackchpok_line_style(base, start, end))
        } else {
            new.as_bytes().to_vec()
        };
        blackchpok_validate(&replacement, BLACKCHPOK_MAX_REPLACEMENT)?;
        size = size - (end - start) + replacement.len();
        blackchpok_check_size(size)?;
        changes.push(BlackChpokChange { start, end, replacement });
    }
    Ok(changes)
}

fn blackchpok_apply_size(base: &[u8], changes: &[BlackChpokChange]) -> BlackChpokEditResult<usize> {
    blackchpok_validate(base, BLACKCHPOK_MAX_FILE)?;
    if changes.is_empty() || changes.len() > 256 {
        return Err("Invalid edit count");
    }
    let mut cursor = 0;
    let mut size = base.len();
    for change in changes {
        let (start, end) = (change.start, change.end);
        if !(cursor <= start && start < end && end <= base.len()) {
            return Err("Invalid or overlapping edit");
        }
        if base.starts_with(BLACKCHPOK_BOM) && start < BLACKCHPOK_BOM.len() {
            return Err("Cannot change the file BLACKCHPOK_BOM");
        }
        for offset in [start, end] {
            if offset < base.len() && base[offset] & 0xc0 == 0x80 {
                return Err("Edit splits UTF-8 character");
            }
            if offset > 0 && offset < base.len() && &base[offset - 1..offset + 1] == b"\r\n" {
                return Err("Edit splits CRLF terminator");
            }
        }
        blackchpok_validate(&change.replacement, BLACKCHPOK_MAX_REPLACEMENT)?;
        size = size - (end - start) + change.replacement.len();
        cursor = end;
    }
    blackchpok_check_size(size)?;
    Ok(size)
}

pub fn blackchpok_apply_changes(base: &[u8], changes: &[BlackChpokChange]) -> BlackChpokEditResult<Vec<u8>> {
    let size = blackchpok_apply_size(base, changes)?;
    let mut result = Vec::with_capacity(size);
    let mut cursor = 0;
    for change in changes {
        result.extend_from_slice(&base[cursor..change.start]);
        result.extend_from_slice(&change.replacement);
        cursor = change.end;
    }
    result.extend_from_slice(&base[cursor..]);
    // A concatenation of valid UTF-8 boundary-aligned slices is valid UTF-8.
    Ok(result)
}

pub(crate) fn blackchpok_apply_into(base: &[u8], changes: &[BlackChpokChange], capacity: usize, mut copy: impl FnMut(usize, &[u8])) -> BlackChpokEditResult<Option<usize>> {
    let size = blackchpok_apply_size(base, changes)?;
    if capacity < size {
        return Ok(None);
    }
    let (mut src, mut dst) = (0, 0);
    for change in changes {
        let prefix = &base[src..change.start];
        copy(dst, prefix);
        dst += prefix.len();
        let replacement = &change.replacement;
        copy(dst, replacement);
        dst += replacement.len();
        src = change.end;
    }
    copy(dst, &base[src..]);
    Ok(Some(size))
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;

    #[test]
    fn blackchpok_append_suffix_matches_full_append_and_validates_entire_base() {
        for base in [b"".as_slice(), BLACKCHPOK_BOM, b"x\r\n", b"x\r", b"x\nlast", "ї\r\nx".as_bytes()] {
            for value in ["x", "ї\nlast", "x\r\n"] {
                let suffix = blackchpok_append_suffix(base, value).unwrap();
                let mut result = base.to_vec();
                result.extend_from_slice(&suffix);
                assert_eq!(result, blackchpok_append_text(base, value).unwrap());
            }
        }
        assert!(blackchpok_append_suffix(b"\xff", "x").is_err());
        assert!(blackchpok_append_suffix(b"x\0", "x").is_err());
        assert!(blackchpok_append_suffix(b"x", " \t").is_err());
        assert!(blackchpok_append_suffix(&vec![b'x'; BLACKCHPOK_MAX_FILE], "x").is_err());
    }

    #[test]
    fn blackchpok_mixed_eol_bom_and_unicode() {
        let base = b"\xef\xbb\xbfa\r\n\xd1\x97\nz";
        assert_eq!(blackchpok_line_span(base, 2, 2), Ok((6, 9)));
        let change = blackchpok_line_change(base, 2, 3, "new\nlast\n").unwrap();
        assert_eq!(blackchpok_apply_changes(base, &[change]).unwrap(), b"\xef\xbb\xbfa\r\nnew\nlast");
        assert_eq!(blackchpok_append_text(base, "d\ne").unwrap(), b"\xef\xbb\xbfa\r\n\xd1\x97\nz\nd\ne\n");
    }

    #[test]
    fn blackchpok_exact_nonoverlapping_and_newline_boundaries() {
        let changes = blackchpok_exact_changes(b"aaaaa", "aa", "x", true).unwrap();
        assert_eq!(blackchpok_apply_changes(b"aaaaa", &changes).unwrap(), b"xxa");
        assert!(blackchpok_exact_changes(b"a\r\nb", "\n\n", "x", false).is_err());
        assert!(blackchpok_exact_changes(b"aaaaa", "aa", "x", false).is_err());
        assert!(blackchpok_exact_changes(&vec![b'x'; 257], "x", "y", true).is_err());
    }

    #[test]
    fn blackchpok_exact_prefix_skip_and_ring_wrap() {
        let base = b"zzzzabababac\r\nskip\rababac\n";
        let changes = blackchpok_exact_changes(base, "ababac\n", "X", true).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(blackchpok_apply_changes(base, &changes).unwrap(), b"zzzzabXskip\rX");
        let base = b"skip\r\nmiss\r\n\r\nend";
        let changes = blackchpok_exact_changes(base, "\n\n", "X", false).unwrap();
        assert_eq!(blackchpok_apply_changes(base, &changes).unwrap(), b"skip\r\nmissXend");
        let base = "їїskipї\r\n".as_bytes();
        let changes = blackchpok_exact_changes(base, "ї\n", "Y", false).unwrap();
        assert_eq!(blackchpok_apply_changes(base, &changes).unwrap(), "їїskipY".as_bytes());
        assert!(blackchpok_exact_changes(b"zzzz", "ab", "x", false).is_err());
    }

    #[test]
    fn blackchpok_limits_and_invalid_offsets() {
        assert!(blackchpok_line_span(b"\xff", 1, 1).is_err());
        assert!(blackchpok_line_span(BLACKCHPOK_BOM, 1, 1).is_err());
        assert!(blackchpok_line_change(b"x\r\n", 1, 1, &"x\n".repeat(BLACKCHPOK_MAX_REPLACEMENT / 2)).is_err());
        assert!(blackchpok_append_text(b"x\r\n", &"x\n".repeat(BLACKCHPOK_MAX_REPLACEMENT / 2)).is_err());
        let base = vec![b'x'; BLACKCHPOK_MAX_FILE - 3];
        assert_eq!(blackchpok_append_text(&base, "y").unwrap().len(), BLACKCHPOK_MAX_FILE);
        assert!(blackchpok_append_text(&base, "yy").is_err());
        assert!(blackchpok_apply_changes(b"a\r\nb", &[BlackChpokChange { start: 2, end: 3, replacement: vec![] }]).is_err());
        assert!(blackchpok_apply_changes("ї".as_bytes(), &[BlackChpokChange { start: 1, end: 2, replacement: vec![] }]).is_err());
        assert!(blackchpok_apply_changes(BLACKCHPOK_BOM, &[BlackChpokChange { start: 0, end: 3, replacement: vec![] }]).is_err());
    }

    fn blackchpok_hex(data: &[u8]) -> String {
        data.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join("")
    }

    fn blackchpok_unhex(data: &str) -> Vec<u8> {
        assert_eq!(data.len() % 2, 0);
        (0..data.len()).step_by(2)
            .map(|i| u8::from_str_radix(&data[i..i + 2], 16).unwrap()).collect()
    }

    fn blackchpok_encoded(changes: &[BlackChpokChange]) -> String {
        changes.iter().map(|c| format!("{}:{}:{}", c.start, c.end, blackchpok_hex(&c.replacement)))
            .collect::<Vec<_>>().join(",")
    }

    #[test]
    fn blackchpok_copy_into_preserves_capacity_and_bytes() {
        let base=b"one\r\ntwo\r\n";
        let changes=blackchpok_exact_changes(base,"two","three",false).unwrap();
        let expected=blackchpok_apply_changes(base,&changes).unwrap();
        let mut dest=vec![0;expected.len()];
        assert_eq!(blackchpok_apply_into(base,&changes,expected.len()-1,|_,_|panic!("short capacity must not copy")).unwrap(),None);
        assert_eq!(blackchpok_apply_into(base,&changes,expected.len(),|at,part|dest[at..at+part.len()].copy_from_slice(part)).unwrap(),Some(expected.len()));
        assert_eq!(dest,expected);
        let expected=blackchpok_append_text(base,"three").unwrap();
        let mut dest=vec![0;expected.len()];
        assert_eq!(blackchpok_append_into(base,"three",expected.len()-1,|_,_|panic!("short capacity must not copy")).unwrap(),None);
        assert_eq!(blackchpok_append_into(base,"three",expected.len(),|at,part|dest[at..at+part.len()].copy_from_slice(part)).unwrap(),Some(expected.len()));
        assert_eq!(dest,expected);
    }

    #[test]
    fn blackchpok_python_differential() {
        let path = match std::env::var_os("POINT_EDIT_FIXTURES") {
            Some(path) => path,
            None => {
                assert!(std::env::var_os("CI").is_none(), "CI requires Python oracle fixtures");
                eprintln!("No oracle fixture supplied; run the differential workflow");
                return;
            }
        };
        let fixtures = std::fs::read_to_string(path).unwrap();
        let mut count = 0usize;
        for line in fixtures.lines() {
            let f: Vec<_> = line.split('\t').collect();
            let base = blackchpok_unhex(f[1]);
            let value = |i: usize| String::from_utf8(blackchpok_unhex(f[i])).unwrap();
            let number = |i: usize| f[i].parse::<usize>().unwrap();
            let result = match f[0] {
                "span" => blackchpok_line_span(&base, number(2), number(3)).map(|(a,b)| format!("{a}:{b}")),
                "line" => blackchpok_line_change(&base, number(2), number(3), &value(4)).map(|c| blackchpok_encoded(&[c])),
                "append" => blackchpok_append_text(&base, &value(2)).map(|b| blackchpok_hex(&b)),
                "exact" => blackchpok_exact_changes(&base, &value(2), &value(3), f[4] == "1").map(|c| blackchpok_encoded(&c)),
                "apply" => {
                    let changes = if f[2].is_empty() { vec![] } else {
                        f[2].split(',').map(|part| {
                            let p: Vec<_> = part.split(':').collect();
                            BlackChpokChange { start: p[0].parse().unwrap(), end: p[1].parse().unwrap(), replacement: blackchpok_unhex(p[2]) }
                        }).collect()
                    };
                    blackchpok_apply_changes(&base, &changes).map(|b| blackchpok_hex(&b))
                }
                _ => panic!("Unknown fixture operation"),
            };
            let observed = result.unwrap_or_else(|_| "!".to_owned());
            assert_eq!(observed, f[f.len() - 1], "fixture {}", count + 1);
            count += 1;
        }
        assert!(count >= 1000, "insufficient differential coverage: {count}");
        println!("Python/Rust differential cases: {count}");
    }
}

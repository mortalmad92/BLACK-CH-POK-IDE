//! Native Argon2id provider candidate for existing vault V2 and PIN input.
//! No filesystem, credential store, network, or login authority.
#![forbid(unsafe_code)]

use argon2::{Algorithm, Argon2, Block, Params, Version};
use std::sync::Mutex;
use zeroize::Zeroize;
use subtle::ConstantTimeEq;

const BLACKCHPOK_MEMORY_KIB: u32 = 65_536;
const BLACKCHPOK_ITERATIONS: u32 = 3;
const BLACKCHPOK_LANES: u32 = 4;
const BLACKCHPOK_MAX_INPUT: usize = 16 * 1024;
static BLACKCHPOK_DERIVATION_SLOT: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackchpokKdfError {
    InvalidInput,
    Busy,
    Unavailable,
    DerivationFailed,
}

// No Debug, Clone, serialization or automatic string conversion.
pub struct BlackchpokDerivedKey([u8; 32]);
impl BlackchpokDerivedKey {
    pub fn blackchpok_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}
impl Drop for BlackchpokDerivedKey {
    fn drop(&mut self) { self.0.zeroize(); }
}
struct BlackchpokKdfMemory(Vec<Block>);
impl Drop for BlackchpokKdfMemory {
    fn drop(&mut self) {
        for block in &mut self.0 { block.zeroize(); }
    }
}

/// Exact Python KDF: raw UTF-8 passphrase or already serialized Python
/// password/PIN JSON bytes. No trimming, normalization or fallback.
/// Call from a dedicated worker. The bounded input and single concurrent
/// derivation slot are candidate limits pending full integration parity.
pub fn blackchpok_derive_vault_key(
    input: &[u8], salt: &[u8; 16],
) -> Result<BlackchpokDerivedKey, BlackchpokKdfError> {
    if input.is_empty() || input.len() > BLACKCHPOK_MAX_INPUT {
        return Err(BlackchpokKdfError::InvalidInput);
    }
    let _slot = match BLACKCHPOK_DERIVATION_SLOT.try_lock() {
        Ok(slot) => slot,
        Err(std::sync::TryLockError::WouldBlock) => return Err(BlackchpokKdfError::Busy),
        Err(std::sync::TryLockError::Poisoned(_)) => return Err(BlackchpokKdfError::Unavailable),
    };
    let params = Params::new(BLACKCHPOK_MEMORY_KIB, BLACKCHPOK_ITERATIONS,
        BLACKCHPOK_LANES, Some(32)).map_err(|_| BlackchpokKdfError::Unavailable)?;
    let mut memory = BlackchpokKdfMemory(Vec::new());
    memory.0.try_reserve_exact(BLACKCHPOK_MEMORY_KIB as usize)
        .map_err(|_| BlackchpokKdfError::Unavailable)?;
    memory.0.resize(BLACKCHPOK_MEMORY_KIB as usize, Block::new());
    let mut key = BlackchpokDerivedKey([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(input, salt, &mut key.0, memory.0.as_mut_slice())
        .map_err(|_| BlackchpokKdfError::DerivationFailed)?;
    Ok(key)
}

// Python str.strip() includes four ASCII information separators that
// Rust char::is_whitespace() excludes. Use the exact Python whitespace set.
fn blackchpok_python_whitespace(c: char) -> bool {
    matches!(c, '\u{0009}'..='\u{000D}' | '\u{001C}'..='\u{0020}' |
        '\u{0085}' | '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' |
        '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

// No Debug or Clone. A fixed-size allocation avoids moving populated
// credential bytes during growth. Wipe every initialized byte on Drop.
struct BlackchpokCredentialInput {
    bytes: Vec<u8>,
    used: usize,
}
impl BlackchpokCredentialInput {
    fn blackchpok_new() -> Result<Self, BlackchpokKdfError> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(BLACKCHPOK_MAX_INPUT)
            .map_err(|_| BlackchpokKdfError::Unavailable)?;
        bytes.resize(BLACKCHPOK_MAX_INPUT, 0);
        Ok(Self { bytes, used: 0 })
    }
    fn blackchpok_push(&mut self, bytes: &[u8]) -> Result<(), BlackchpokKdfError> {
        let end = self.used.checked_add(bytes.len())
            .filter(|end| *end <= self.bytes.len())
            .ok_or(BlackchpokKdfError::InvalidInput)?;
        self.bytes[self.used..end].copy_from_slice(bytes);
        self.used = end;
        Ok(())
    }
    fn blackchpok_json_string(&mut self, input: &str) -> Result<(), BlackchpokKdfError> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        self.blackchpok_push(b"\"")?;
        for &byte in input.trim_matches(blackchpok_python_whitespace).as_bytes() {
            match byte {
                b'"' => self.blackchpok_push(b"\\\"")?,
                b'\\' => self.blackchpok_push(b"\\\\")?,
                8 => self.blackchpok_push(b"\\b")?,
                9 => self.blackchpok_push(b"\\t")?,
                10 => self.blackchpok_push(b"\\n")?,
                12 => self.blackchpok_push(b"\\f")?,
                13 => self.blackchpok_push(b"\\r")?,
                0..=31 => self.blackchpok_push(&[b'\\', b'u', b'0', b'0',
                    HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]])?,
                _ => self.blackchpok_push(&[byte])?,
            }
        }
        self.blackchpok_push(b"\"")
    }
    fn blackchpok_as_bytes(&self) -> &[u8] {
        &self.bytes[..self.used]
    }
}
impl Drop for BlackchpokCredentialInput {
    fn drop(&mut self) { self.bytes.as_mut_slice().zeroize(); }
}

fn blackchpok_password_pin_input(
    password: &str, pin: &str,
) -> Result<BlackchpokCredentialInput, BlackchpokKdfError> {
    if password.len().saturating_add(pin.len()) > BLACKCHPOK_MAX_INPUT {
        return Err(BlackchpokKdfError::InvalidInput);
    }
    let mut input = BlackchpokCredentialInput::blackchpok_new()?;
    input.blackchpok_push(b"[")?;
    input.blackchpok_json_string(password)?;
    input.blackchpok_push(b", ")?;
    input.blackchpok_json_string(pin)?;
    input.blackchpok_push(b"]")?;
    Ok(input)
}

fn blackchpok_decode_lower_hex<const N: usize>(text: &str) -> Result<[u8; N], BlackchpokKdfError> {
    fn blackchpok_nibble(byte: u8) -> Result<u8, BlackchpokKdfError> {
        match byte {
            b'0'..=b'9' => Ok(byte - b'0'),
            b'a'..=b'f' => Ok(byte - b'a' + 10),
            _ => Err(BlackchpokKdfError::InvalidInput),
        }
    }
    if text.len() != N * 2 { return Err(BlackchpokKdfError::InvalidInput); }
    let mut output = [0u8; N];
    for (i, pair) in text.as_bytes().chunks_exact(2).enumerate() {
        output[i] = (blackchpok_nibble(pair[0])? << 4) | blackchpok_nibble(pair[1])?;
    }
    Ok(output)
}

/// Check only the existing argon2id-v1 credential factor, after the
/// caller has authenticated wallet metadata. No missing-verifier bypass,
/// legacy fallback, enrollment, lockout changes or session authority.
/// Python's legacy PBKDF2 and unbound states remain on the existing path.
pub fn blackchpok_verify_password_pin(
    password: &str, pin: &str, salt_hex: &str, verifier_hex: &str, scheme: &str,
) -> Result<bool, BlackchpokKdfError> {
    if scheme != "argon2id-v1" { return Err(BlackchpokKdfError::InvalidInput); }
    let salt = blackchpok_decode_lower_hex::<16>(salt_hex)?;
    let expected = BlackchpokDerivedKey(blackchpok_decode_lower_hex::<32>(verifier_hex)?);
    let input = blackchpok_password_pin_input(password, pin)?;
    let derived = blackchpok_derive_vault_key(input.blackchpok_as_bytes(), &salt)?;
    Ok(bool::from(derived.blackchpok_bytes().as_slice().ct_eq(expected.blackchpok_bytes().as_slice())))
}

/// Windows-only candidate composition: derive each envelope key using its
/// own salt, authenticate the pinned manifest and ciphertext via existing CNG.
/// This deliberately cannot issue login or OWNER rights.
#[cfg(windows)]
pub fn blackchpok_authenticate_revision_candidate(
    pin:&blackchpok_point_edit::blackchpok_chain_client::BlackchpokRevisionPin,
    manifest:&[u8],cipher:&[u8],passphrase:&str,
)->Result<(),blackchpok_point_edit::blackchpok_chain_client::Error>{
    use blackchpok_point_edit::blackchpok_chain_client::blackchpok_authenticate_revision_envelopes;
    blackchpok_authenticate_revision_envelopes(pin,manifest,cipher,|salt,output|
        blackchpok_derive_into(passphrase.as_bytes(),salt,output))
}

/// Current revision composition, isolated from the product login.
#[cfg(windows)]
pub fn blackchpok_authenticate_current_revision_candidate(
    role:blackchpok_point_edit::blackchpok_chain_client::BlackchpokRevisionRole,
    passphrase:&str,
)->Result<(),blackchpok_point_edit::blackchpok_chain_client::Error>{
    use blackchpok_point_edit::blackchpok_chain_client::blackchpok_authenticate_current_revision_envelopes;
    blackchpok_authenticate_current_revision_envelopes(role,|salt,output|
        blackchpok_derive_into(passphrase.as_bytes(),salt,output))
}

#[cfg(windows)]
fn blackchpok_derive_into(phrase:&[u8],salt:&[u8;16],output:&mut [u8;32])
    ->Result<(),blackchpok_point_edit::blackchpok_chain_client::Error>{
    use blackchpok_point_edit::blackchpok_chain_client::Error;
    let key=blackchpok_derive_vault_key(phrase,salt).map_err(|_|Error::ControlUnavailable)?;
    output.copy_from_slice(key.blackchpok_bytes());
    Ok(())
}

/// Authenticate the independently pinned OWNER/MEMBER envelopes using a
/// local numbered TXT, never a UI string or a Python bridge. This remains
/// an isolated provider candidate: no wallet identity or login grant.
#[cfg(windows)]
pub fn blackchpok_authenticate_current_revision_txt_candidate(
    path:&std::path::Path,
    role:blackchpok_point_edit::blackchpok_chain_client::BlackchpokRevisionRole,
)->Result<(),blackchpok_point_edit::blackchpok_chain_client::Error>{
    use blackchpok_point_edit::blackchpok_chain_client::blackchpok_recovery_phrase::blackchpok_authenticate_current_revision_from_txt;
    blackchpok_authenticate_current_revision_from_txt(path,role,blackchpok_derive_into)
}

/// Isolated historical backup inspection using the existing KDF.
/// The caller must provide the independently admitted strict signature
/// verifier. Passphrase is supplied locally, not through arguments or logs.
#[cfg(windows)]
pub fn blackchpok_check_encrypted_history_candidate(
    network:&str,expected_genesis:&str,phrase:&str,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<blackchpok_point_edit::blackchpok_public_feed::BlackchpokHistoricalCounts,
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    use blackchpok_point_edit::blackchpok_chain_client::{Error,blackchpok_check_native_encrypted_history_candidate};
    if !(16..=1024).contains(&phrase.chars().count()){return Err(Error::InvalidResponse);}
    blackchpok_check_native_encrypted_history_candidate(network,expected_genesis,
        |salt,output|blackchpok_derive_into(phrase.as_bytes(),salt,output),verify)
}

/// Explicit offline inspection does not select a native recovery pin.
#[cfg(windows)]
pub fn blackchpok_inspect_selected_history_candidate(
    path:&std::path::Path,phrase:&str,
    verify:impl FnMut(&[u8;32],&[u8],&[u8;64])->bool,
)->Result<blackchpok_point_edit::blackchpok_chain_client::BlackchpokHistoryInspection,
    blackchpok_point_edit::blackchpok_chain_client::Error>{
    use blackchpok_point_edit::blackchpok_chain_client::{Error,blackchpok_inspect_selected_encrypted_history_candidate};
    if !(16..=1024).contains(&phrase.chars().count()){return Err(Error::InvalidResponse);}
    blackchpok_inspect_selected_encrypted_history_candidate(path,
        |salt,output|blackchpok_derive_into(phrase.as_bytes(),salt,output),verify)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn blackchpok_txt_candidate_refuses_nonlocal_path_before_native_pin_access(){
        use blackchpok_point_edit::blackchpok_chain_client::{BlackchpokRevisionRole as R,Error};
        for path in ["relative.txt",r"\\server\share\recovery.txt",r"\\.\C:\Vault\recovery.txt"]{
            for role in [R::Member,R::Owner]{
                assert_eq!(blackchpok_authenticate_current_revision_txt_candidate(std::path::Path::new(path),role),
                    Err(Error::ControlUnavailable));
            }
        }
    }

    #[cfg(windows)]
    fn blackchpok_check_composed_revision_fixtures(){
        use blackchpok_point_edit::blackchpok_chain_client::{BlackchpokRevisionPin,BlackchpokRevisionRole as Role};
        // Python Argon2id/AESGCM synthetic wrappers, NOT usable wallet/OWNER keys.
        const MEMBER_KEY:&[u8]=b"eyJ2IjogMiwgInNhbHQiOiAiQUFFQ0F3UUZCZ2NJQ1FvTERBME9Edz09IiwgIm5vbmNlIjogIklDRWlJeVFsSmljb0tTb3IiLCAiY2lwaGVyIjogInhEb1loS1pVakMvZkRMMEF2dUVPbWg3WGhGZjFrM0tVQXJQYUh2SEF4ZTNubEliZ3BjVmFwcTRVbEltMk5GK0haUWtiamFpcWZLL0V1eXRwdkxmOFFkdVo5ZVJEMDlSbVpnSWdqbFBacTVscGNQbk5HRStJRDQ0c2ZXR1MzMWthaTRyOGt3PT0ifQ==";
        const MEMBER_MANIFEST:&[u8]=b"eyJ2IjogMiwgInNhbHQiOiAiRUJFU0V4UVZGaGNZR1JvYkhCMGVIdz09IiwgIm5vbmNlIjogIk1ERXlNelExTmpjNE9UbzciLCAiY2lwaGVyIjogIjZuTkRnR2FvK09xR0N3dUVweXFiSWNEUWNXcG5YbDIvMWxQVXd4aFNldFVEd0dUY2lFVldVek16alBrWEJ2NjFqN1gzbUs3VW53eWppYWxNU0pXbll5QWdIQ05kUk9VRjVheWpvUmtlb2JldStvZTBnWlJZK2ZnclJRSEtRYlMzbWJMbTFXdytETVk3N1kxY1k5Y1Q4MWpBbVFJdUJxcm41b0lXN0RmSHVMSzVYQ1dCMk0ydzVidzZtZ1gvdEJ4TVg0TkVlekdCMUZieHN5ZnZ3Und2TkhzelFSYzRyeWhza3NtbVRQc3BFMG80bmxPcXBTZjZ5QytsUjk0PSJ9";
        const OWNER_KEY:&[u8]=b"eyJ2IjogMiwgInNhbHQiOiAiUUVGQ1EwUkZSa2RJU1VwTFRFMU9Udz09IiwgIm5vbmNlIjogIllHRmlZMlJsWm1kb2FXcHIiLCAiY2lwaGVyIjogIjc3RU9TL0lOMGkwZG9wMERXSkpRSDVXc3RrQnZRcTNwWXRTVUNMZUhXeEtQdmNwdXlJZy9mZVdPcU5XRXROSWhYOGh2QlRsYmtGWDlObi9tWkVvTGV0RmxRQTM0cC95Q1U0d3ozWEVKWXZVMVliQUhxNUNyRGgzbnQwWmZDY21LNXJhaSJ9";
        const OWNER_MANIFEST:&[u8]=b"eyJ2IjogMiwgInNhbHQiOiAiVUZGU1UxUlZWbGRZV1ZwYlhGMWVYdz09IiwgIm5vbmNlIjogImNIRnljM1IxZG5kNGVYcDciLCAiY2lwaGVyIjogImNlbkJ1N1Q1VWhibmVzT21VWGNrWmRRN3hjV3FVVnRzdGJEN01NeVBVVEFwU3JGREdmQnNxV2hObDRWZDYxeVB3djBkMjJmd3JHNjhSWFBTSWJFRDFyS1hvRCt0S0F0VlltZTNwcjlOS3E0TDRwRktpMTFLUWZvWEVMSDlYZWdSLzVmTWg4NG1PQ0UwNFAyeUdaMDZFcHd3a3F0TW4xNEwyNHo1MWp4elVOZktXNndkOHl1cElqaWRwQ21aQnM1VG8zdXhjaTh2U3NITXNlb2RxOUFKdDFieHZIaXFteUxoaVNndTVFMGIrODRFOUo5RXdzUUVSdW1kb0VWR0JkS3E5Rk05alNKclM4Y0ZSaU5YaEJMcldvSTRya0d3VVNzQXRZYTJucERRdmVVNjgzeWthR3hiZjc0SDR6T2VXRUs1Q1JnK0lmamFsWFVjWjlLKzNndUo2Q3JadC9tQngzZlhyak5lNzlpS2VYST0ifQ==";
        let member=BlackchpokRevisionPin::blackchpok_new(Role::Member,&"a".repeat(32),
            "69fb810f2be0eccece6e9a8fe58f3d0e54d2f019fcc4465f72f8b3e6d9078723",None).unwrap();
        let owner=BlackchpokRevisionPin::blackchpok_new(Role::Owner,&"b".repeat(32),
            "5c9b9691cca7e6cc79613f309e9da30cb1f7f1d0ea2b84b7bca5a56ec6989b44",
            Some("36f8957db6ff34de4c34d85290bc77caadb2df8f84acfee4ae06d9670e5bed57")).unwrap();
        let phrase="blackchpok synthetic test phrase";
        let owner_phrase="blackchpok synthetic owner phrase";
        assert_eq!(blackchpok_authenticate_revision_candidate(&member,MEMBER_MANIFEST,MEMBER_KEY,phrase),Ok(()));
        assert_eq!(blackchpok_authenticate_revision_candidate(&owner,OWNER_MANIFEST,OWNER_KEY,owner_phrase),Ok(()));
        assert!(blackchpok_authenticate_revision_candidate(&member,MEMBER_MANIFEST,MEMBER_KEY,"wrong synthetic phrase").is_err());
        assert!(blackchpok_authenticate_revision_candidate(&owner,OWNER_MANIFEST,OWNER_KEY,phrase).is_err());
        assert!(blackchpok_authenticate_revision_candidate(&member,MEMBER_MANIFEST,OWNER_KEY,phrase).is_err());
        assert!(blackchpok_authenticate_revision_candidate(&owner,OWNER_MANIFEST,MEMBER_KEY,owner_phrase).is_err());
        let mut corrupt=MEMBER_MANIFEST.to_vec();corrupt[0]^=1;
        assert!(blackchpok_authenticate_revision_candidate(&member,&corrupt,MEMBER_KEY,phrase).is_err());
    }

    fn blackchpok_fixture_hex(input: &str) -> [u8; 32] {
        assert_eq!(input.len(), 64);
        std::array::from_fn(|i| u8::from_str_radix(&input[i * 2..i * 2 + 2], 16).unwrap())
    }

    #[test]
    fn blackchpok_exact_python_vault_and_pin_vectors() {
        let salt = std::array::from_fn(|i| i as u8);
        // Independently generated Python argon2-cffi synthetic fixtures.
        let vectors = [
            ("blackchpok synthetic test phrase",
             "8a42f10f0e33fa1601ebee9b46fe25b4c6207f34aee14167325be9c5f4d072f2"),
            (r#"["old synthetic password", "1234"]"#,
             "c8d9e9078ada52f8c62969d1a596a88b99042147fa31d1ab84b206d31e6078b2"),
            (r#"["old synthetic password", "5678"]"#,
             "d76fcb6a1280ee7f84ae9632507356122d62173a791e8ed30841517e3a4b667e"),
            (r#"["synthetic password Д!\"\\\nnext", "1234"]"#,
             "7294fa6961de0a84d237fee81d5b45c27c05877cfdb9d39601de0c2073815ed1"),
        ];
        for (input, expected) in vectors {
            let key = blackchpok_derive_vault_key(input.as_bytes(), &salt).unwrap();
            assert_eq!(key.blackchpok_bytes(), &blackchpok_fixture_hex(expected));
        }
        assert!(matches!(blackchpok_derive_vault_key(b"", &salt), Err(BlackchpokKdfError::InvalidInput)));
        assert!(matches!(blackchpok_derive_vault_key(&vec![b'x'; BLACKCHPOK_MAX_INPUT + 1], &salt),
            Err(BlackchpokKdfError::InvalidInput)));
        let salt_hex = "000102030405060708090a0b0c0d0e0f";
        let verifier = vectors[1].1;
        let scheme = "argon2id-v1";
        assert_eq!(blackchpok_verify_password_pin("old synthetic password", "1234", salt_hex, verifier, scheme), Ok(true));
        assert_eq!(blackchpok_verify_password_pin("old synthetic password", "5678", salt_hex, verifier, scheme), Ok(false));
        assert_eq!(blackchpok_verify_password_pin("\u{001c}\u{00a0}synthetic password Д!\"\\\nnext\u{3000}",
            "\u{001f}1234\u{001e}", salt_hex, vectors[3].1, scheme), Ok(true));
        assert_eq!(blackchpok_verify_password_pin("a\0\u{0008}\u{000c}\t\r\n\u{001f}z😀", " 0042 ", salt_hex,
            "6d3dffe0ab5035ea02e856b9257dee93bc6c952d8e0997fafa11711519e5c6af", scheme), Ok(true));
        assert_eq!(blackchpok_verify_password_pin("\u{0085}\u{2000}", "\t", salt_hex,
            "2e06043a95775ceb7c1e1c5409c743741e4734faebe436b57f0fb3d07f6f9484", scheme), Ok(true));
        for (s, v, k) in [("", verifier, scheme), (salt_hex, "", scheme),
            (salt_hex, verifier, ""), (salt_hex, verifier, "pbkdf2"),
            ("000102030405060708090A0b0c0d0e0f", verifier, scheme)] {
            assert_eq!(blackchpok_verify_password_pin("fixture", "1234", s, v, k),
                Err(BlackchpokKdfError::InvalidInput));
        }
        assert!(matches!(blackchpok_password_pin_input(&"\0".repeat(3000), "1234"),
            Err(BlackchpokKdfError::InvalidInput)));
        #[cfg(windows)]
        blackchpok_check_composed_revision_fixtures();
        let _busy = BLACKCHPOK_DERIVATION_SLOT.lock().unwrap();
        assert!(matches!(blackchpok_derive_vault_key(b"synthetic", &salt), Err(BlackchpokKdfError::Busy)));
    }
}

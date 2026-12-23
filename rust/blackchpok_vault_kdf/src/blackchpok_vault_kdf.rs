//! Native Argon2id provider candidate for existing vault V2 and PIN input.
//! No filesystem, credential store, network, or login authority.
#![forbid(unsafe_code)]

use argon2::{Algorithm, Argon2, Block, Params, Version};
use std::sync::Mutex;
use zeroize::Zeroize;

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

#[cfg(test)]
mod tests {
    use super::*;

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
        let _busy = BLACKCHPOK_DERIVATION_SLOT.lock().unwrap();
        assert!(matches!(blackchpok_derive_vault_key(b"synthetic", &salt), Err(BlackchpokKdfError::Busy)));
    }
}

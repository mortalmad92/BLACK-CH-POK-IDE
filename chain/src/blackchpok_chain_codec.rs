//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-CHAIN-CODEC; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: bounded canonical binary representation of unsigned review operations.
//! INVARIANT: accepted bytes have exactly one encoding; unknown tags fail closed.
//! BOUNDARY: decoding is not authentication, execution admission or finality.
//! HANDOFF: docs/blackchpok_handoff.md

use super::{
    blackchpok_valid_symbol, BlackChpokAssetId, BlackChpokExecutionRequest,
    BlackChpokOperation, BlackChpokSupplyPolicy,
};

pub const BLACKCHPOK_REVIEW_DOMAIN: &[u8; 37] = b"BLACKCHPOK:CHAIN:EXECUTION:REVIEW:v1\0";
pub const BLACKCHPOK_REVIEW_MAX_BYTES: usize = BLACKCHPOK_REVIEW_DOMAIN.len() + 32 + 32 + 8 + 1 + 41 + 32 + 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokCodecError {
    TooLarge,
    Truncated,
    WrongDomain,
    UnknownOperation,
    UnknownAssetTag,
    UnknownSupplyPolicy,
    InvalidSymbol,
    TrailingBytes,
}

fn blackchpok_write_asset(bytes: &mut Vec<u8>, asset: BlackChpokAssetId) {
    match asset {
        BlackChpokAssetId::Native => bytes.push(0),
        BlackChpokAssetId::Issued { creator, nonce } => {
            bytes.push(1);
            bytes.extend_from_slice(&creator);
            bytes.extend_from_slice(&nonce.to_be_bytes());
        }
    }
}

/// Encode a review request, not a live signature preimage.
/// Only representation constraints are enforced here; ledger semantics are
/// separate. In particular, decoding zero amounts or a wrong network does
/// not make them valid operations.
pub fn blackchpok_encode_review(request: &BlackChpokExecutionRequest) -> Result<Vec<u8>, BlackChpokCodecError> {
    use BlackChpokOperation as O;
    let mut bytes = Vec::with_capacity(BLACKCHPOK_REVIEW_MAX_BYTES);
    bytes.extend_from_slice(BLACKCHPOK_REVIEW_DOMAIN);
    bytes.extend_from_slice(&request.network);
    bytes.extend_from_slice(&request.actor);
    bytes.extend_from_slice(&request.nonce.to_be_bytes());
    match &request.operation {
        O::CreateAsset { symbol, decimals, initial, policy } => {
            if !blackchpok_valid_symbol(symbol) {
                return Err(BlackChpokCodecError::InvalidSymbol);
            }
            bytes.push(1);
            // The shared symbol validator bounds this length to 2..=12.
            bytes.push(symbol.len() as u8);
            bytes.extend_from_slice(symbol.as_bytes());
            bytes.push(*decimals);
            bytes.extend_from_slice(&initial.to_be_bytes());
            match policy {
                BlackChpokSupplyPolicy::Fixed => bytes.push(0),
                BlackChpokSupplyPolicy::Capped { maximum } => {
                    bytes.push(1);
                    bytes.extend_from_slice(&maximum.to_be_bytes());
                }
            }
        }
        O::Transfer { asset, recipient, amount } | O::Mint { asset, recipient, amount } => {
            bytes.push(if matches!(&request.operation, O::Transfer { .. }) { 2 } else { 3 });
            blackchpok_write_asset(&mut bytes, *asset);
            bytes.extend_from_slice(recipient);
            bytes.extend_from_slice(&amount.to_be_bytes());
        }
        O::Burn { asset, amount } => {
            bytes.push(4);
            blackchpok_write_asset(&mut bytes, *asset);
            bytes.extend_from_slice(&amount.to_be_bytes());
        }
    }
    if bytes.len() > BLACKCHPOK_REVIEW_MAX_BYTES {
        return Err(BlackChpokCodecError::TooLarge);
    }
    Ok(bytes)
}

struct BlackChpokReader<'a> {
    remaining: &'a [u8],
}

impl<'a> BlackChpokReader<'a> {
    fn blackchpok_take(&mut self, count: usize) -> Result<&'a [u8], BlackChpokCodecError> {
        if count > self.remaining.len() {
            return Err(BlackChpokCodecError::Truncated);
        }
        let (head, tail) = self.remaining.split_at(count);
        self.remaining = tail;
        Ok(head)
    }

    fn blackchpok_array<const N: usize>(&mut self) -> Result<[u8; N], BlackChpokCodecError> {
        self.blackchpok_take(N)?.try_into().map_err(|_| BlackChpokCodecError::Truncated)
    }

    fn blackchpok_byte(&mut self) -> Result<u8, BlackChpokCodecError> {
        Ok(self.blackchpok_array::<1>()?[0])
    }

    fn blackchpok_u64(&mut self) -> Result<u64, BlackChpokCodecError> {
        Ok(u64::from_be_bytes(self.blackchpok_array()?))
    }

    fn blackchpok_u128(&mut self) -> Result<u128, BlackChpokCodecError> {
        Ok(u128::from_be_bytes(self.blackchpok_array()?))
    }

    fn blackchpok_asset(&mut self) -> Result<BlackChpokAssetId, BlackChpokCodecError> {
        match self.blackchpok_byte()? {
            0 => Ok(BlackChpokAssetId::Native),
            1 => Ok(BlackChpokAssetId::Issued {
                creator: self.blackchpok_array()?,
                nonce: self.blackchpok_u64()?,
            }),
            _ => Err(BlackChpokCodecError::UnknownAssetTag),
        }
    }
}

/// Strict, bounded decoder. No signature checking, network I/O or mutation.
pub fn blackchpok_decode_review(bytes: &[u8]) -> Result<BlackChpokExecutionRequest, BlackChpokCodecError> {
    use BlackChpokCodecError as E;
    use BlackChpokOperation as O;
    if bytes.len() > BLACKCHPOK_REVIEW_MAX_BYTES {
        return Err(E::TooLarge);
    }
    let mut reader = BlackChpokReader { remaining: bytes };
    if reader.blackchpok_take(BLACKCHPOK_REVIEW_DOMAIN.len())? != BLACKCHPOK_REVIEW_DOMAIN.as_slice() {
        return Err(E::WrongDomain);
    }
    let network = reader.blackchpok_array()?;
    let actor = reader.blackchpok_array()?;
    let nonce = reader.blackchpok_u64()?;
    let operation = match reader.blackchpok_byte()? {
        1 => {
            let count = usize::from(reader.blackchpok_byte()?);
            if !(2..=12).contains(&count) {
                return Err(E::InvalidSymbol);
            }
            let symbol = std::str::from_utf8(reader.blackchpok_take(count)?).map_err(|_| E::InvalidSymbol)?;
            if !blackchpok_valid_symbol(symbol) {
                return Err(E::InvalidSymbol);
            }
            let decimals = reader.blackchpok_byte()?;
            let initial = reader.blackchpok_u128()?;
            let policy = match reader.blackchpok_byte()? {
                0 => BlackChpokSupplyPolicy::Fixed,
                1 => BlackChpokSupplyPolicy::Capped { maximum: reader.blackchpok_u128()? },
                _ => return Err(E::UnknownSupplyPolicy),
            };
            O::CreateAsset { symbol: symbol.to_owned(), decimals, initial, policy }
        }
        tag @ (2 | 3) => {
            let asset = reader.blackchpok_asset()?;
            let recipient = reader.blackchpok_array()?;
            let amount = reader.blackchpok_u128()?;
            if tag == 2 { O::Transfer { asset, recipient, amount } } else { O::Mint { asset, recipient, amount } }
        }
        4 => O::Burn { asset: reader.blackchpok_asset()?, amount: reader.blackchpok_u128()? },
        _ => return Err(E::UnknownOperation),
    };
    if !reader.remaining.is_empty() {
        return Err(E::TrailingBytes);
    }
    Ok(BlackChpokExecutionRequest { network, actor, nonce, operation })
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use BlackChpokCodecError as E;
    use BlackChpokOperation as O;
    const BLACKCHPOK_OP_OFFSET: usize = BLACKCHPOK_REVIEW_DOMAIN.len() + 72;

    fn blackchpok_request(operation: O) -> BlackChpokExecutionRequest {
        BlackChpokExecutionRequest { network: [9;32], actor: [1;32], nonce: 7, operation }
    }

    fn blackchpok_examples() -> Vec<BlackChpokExecutionRequest> {
        let issued = BlackChpokAssetId::Issued { creator: [2;32], nonce: 4 };
        let mut examples = vec![
            blackchpok_request(O::CreateAsset { symbol: "TEST".into(), decimals: 2, initial: 10, policy: BlackChpokSupplyPolicy::Fixed }),
            blackchpok_request(O::CreateAsset { symbol: "TEST".into(), decimals: 2, initial: 10, policy: BlackChpokSupplyPolicy::Capped { maximum: 100 } }),
        ];
        for asset in [BlackChpokAssetId::Native, issued] {
            examples.push(blackchpok_request(O::Transfer { asset, recipient: [3;32], amount: 258 }));
            examples.push(blackchpok_request(O::Mint { asset, recipient: [3;32], amount: u128::MAX }));
            examples.push(blackchpok_request(O::Burn { asset, amount: 258 }));
        }
        examples
    }

    fn blackchpok_hex(bytes: &[u8]) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for byte in bytes {
            write!(&mut out, "{byte:02x}").unwrap();
        }
        out
    }

    #[test]
    fn blackchpok_independent_binary_vectors() {
        // Independent integer-to-big-endian vectors, generated outside Rust.
        let examples = blackchpok_examples();
        let cases = [
            (&examples[1], "424c41434b4348504f4b3a434841494e3a455845435554494f4e3a5245564945573a763100090909090909090909090909090909090909090909090909090909090909090901010101010101010101010101010101010101010101010101010101010101010000000000000007010454455354020000000000000000000000000000000a0100000000000000000000000000000064"),
            (&examples[4], "424c41434b4348504f4b3a434841494e3a455845435554494f4e3a5245564945573a763100090909090909090909090909090909090909090909090909090909090909090901010101010101010101010101010101010101010101010101010101010101010000000000000007040000000000000000000000000000000102"),
            (&examples[5], "424c41434b4348504f4b3a434841494e3a455845435554494f4e3a5245564945573a763100090909090909090909090909090909090909090909090909090909090909090901010101010101010101010101010101010101010101010101010101010101010000000000000007020102020202020202020202020202020202020202020202020202020202020202020000000000000004030303030303030303030303030303030303030303030303030303030303030300000000000000000000000000000102"),
        ];
        for (request, expected) in cases {
            assert_eq!(blackchpok_hex(&blackchpok_encode_review(request).unwrap()), expected);
        }
    }

    #[test]
    fn blackchpok_all_variants_round_trip() {
        for request in blackchpok_examples() {
            let encoded = blackchpok_encode_review(&request).unwrap();
            assert_eq!(blackchpok_decode_review(&encoded), Ok(request.clone()));
            assert_eq!(blackchpok_encode_review(&blackchpok_decode_review(&encoded).unwrap()), Ok(encoded));
        }
        assert_eq!(BLACKCHPOK_REVIEW_MAX_BYTES, 199);
        assert_eq!(blackchpok_encode_review(&blackchpok_examples()[5]).unwrap().len(), 199);
    }

    #[test]
    fn blackchpok_every_truncated_prefix_is_rejected() {
        for request in blackchpok_examples() {
            let encoded = blackchpok_encode_review(&request).unwrap();
            for cut in 0..encoded.len() {
                assert!(blackchpok_decode_review(&encoded[..cut]).is_err());
            }
        }
    }

    #[test]
    fn blackchpok_trailing_and_oversized_bytes_rejected() {
        for request in blackchpok_examples() {
            let mut encoded = blackchpok_encode_review(&request).unwrap();
            encoded.push(0);
            let error = if encoded.len() > BLACKCHPOK_REVIEW_MAX_BYTES { E::TooLarge } else { E::TrailingBytes };
            assert_eq!(blackchpok_decode_review(&encoded), Err(error));
        }
        assert_eq!(blackchpok_decode_review(&[0; 200]), Err(E::TooLarge));
    }

    #[test]
    fn blackchpok_domain_and_tags_rejected() {
        let base = blackchpok_encode_review(&blackchpok_examples()[1]).unwrap();
        let mut bad = base.clone();
        bad[0] ^= 1;
        assert_eq!(blackchpok_decode_review(&bad), Err(E::WrongDomain));
        for tag in [0, 5, 255] {
            let mut bad = base.clone();
            bad[BLACKCHPOK_OP_OFFSET] = tag;
            assert_eq!(blackchpok_decode_review(&bad), Err(E::UnknownOperation));
        }
        let mut bad = blackchpok_encode_review(&blackchpok_examples()[5]).unwrap();
        bad[BLACKCHPOK_OP_OFFSET + 1] = 255;
        assert_eq!(blackchpok_decode_review(&bad), Err(E::UnknownAssetTag));
        let mut bad = base;
        bad[BLACKCHPOK_OP_OFFSET + 1 + 1 + 4 + 1 + 16] = 255;
        assert_eq!(blackchpok_decode_review(&bad), Err(E::UnknownSupplyPolicy));
    }

    #[test]
    fn blackchpok_symbols_are_bounded_and_canonical() {
        for symbol in ["", "A", "CHPOK", "test", "ÄB", "ABCDEFGHIJKLM"] {
            let request = blackchpok_request(O::CreateAsset { symbol: symbol.into(), decimals: 0, initial: 1, policy: BlackChpokSupplyPolicy::Fixed });
            assert_eq!(blackchpok_encode_review(&request), Err(E::InvalidSymbol));
        }
        let base = blackchpok_encode_review(&blackchpok_examples()[0]).unwrap();
        for count in [0, 1, 13, 255] {
            let mut bad = base.clone();
            bad[BLACKCHPOK_OP_OFFSET + 1] = count;
            assert_eq!(blackchpok_decode_review(&bad), Err(E::InvalidSymbol));
        }
        let mut bad = base;
        bad[BLACKCHPOK_OP_OFFSET + 2] = 255;
        assert_eq!(blackchpok_decode_review(&bad), Err(E::InvalidSymbol));
    }

    #[test]
    fn blackchpok_scope_actor_nonce_and_amount_change_encoding() {
        let original = blackchpok_examples()[4].clone();
        let bytes = blackchpok_encode_review(&original).unwrap();
        let mut other = original.clone();
        other.network[0] ^= 1;
        assert_ne!(blackchpok_encode_review(&other).unwrap(), bytes);
        other = original.clone();
        other.actor[0] ^= 1;
        assert_ne!(blackchpok_encode_review(&other).unwrap(), bytes);
        other = original.clone();
        other.nonce += 1;
        assert_ne!(blackchpok_encode_review(&other).unwrap(), bytes);
        other.operation = O::Burn { asset: BlackChpokAssetId::Native, amount: 259 };
        other.nonce = original.nonce;
        assert_ne!(blackchpok_encode_review(&other).unwrap(), bytes);
    }

    #[test]
    fn blackchpok_decode_is_not_ledger_authority() {
        use super::super::{BlackChpokLedger, BlackChpokLedgerError, BlackChpokLedgerLimits};
        let mut ledger = BlackChpokLedger::blackchpok_new([9;32], 8, BlackChpokLedgerLimits { assets: 2, balances: 2, actors: 2 }).unwrap();
        let mut request = blackchpok_request(O::Mint { asset: BlackChpokAssetId::Native, recipient: [1;32], amount: 1 });
        request.nonce = 0;
        let decoded = blackchpok_decode_review(&blackchpok_encode_review(&request).unwrap()).unwrap();
        assert_eq!(ledger.blackchpok_apply(&decoded), Err(BlackChpokLedgerError::NativeSupplyLocked));
        assert_eq!(ledger.blackchpok_next_nonce([1;32]), 0);
        ledger.blackchpok_audit().unwrap();
    }

    #[test]
    fn blackchpok_mutated_inputs_are_canonical_or_rejected() {
        for request in blackchpok_examples() {
            let base = blackchpok_encode_review(&request).unwrap();
            for offset in 0..base.len() {
                for mask in [1u8, 0x80, 0xff] {
                    let mut mutated = base.clone();
                    mutated[offset] ^= mask;
                    if let Ok(decoded) = blackchpok_decode_review(&mutated) {
                        assert_eq!(blackchpok_encode_review(&decoded).unwrap(), mutated);
                    }
                }
            }
        }
    }
}

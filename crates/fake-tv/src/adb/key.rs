//! The public keys of the simulated ADB device: Android's RSA public key structure read from
//! the form of `adb_keys`, and the verification of a token's signature (design D3, D4 of the
//! change adb-protocol).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Written from AOSP's description of the structure, not from the client's code. Every field is
//! checked, also `n0inv` and `rr`, which current daemons ignore and the verifier of old Android
//! versions calculated with: a client that writes them wrong is told here.

use rsa::traits::PublicKeyParts as _;
use rsa::{BoxedUint, Pkcs1v15Sign, PublicKey};
use sha1::Sha1;

/// The bytes of the modulus of a key of 2048 bits.
const MODULUS_LEN: usize = 256;

/// The bytes of the structure: the size in words, `n0inv`, the modulus, `rr`, the exponent.
const STRUCTURE_LEN: usize = 4 + 4 + MODULUS_LEN + MODULUS_LEN + 4;

/// The public exponent the structure holds.
const EXPONENT: u32 = 65_537;

/// Why a text is not a public key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyProblem {
    Base64,
    Length,
    Words,
    N0inv,
    Rr,
    Exponent,
    Rsa,
}

/// The public key of a line of `adb_keys`: the Base64 text of the structure, optionally
/// followed by a space and a name.
pub(super) fn public_key(form: &str) -> Result<PublicKey, KeyProblem> {
    let text = form.split(' ').next().unwrap_or_default();
    let bytes = base64_decode(text).ok_or(KeyProblem::Base64)?;
    if bytes.len() != STRUCTURE_LEN {
        return Err(KeyProblem::Length);
    }
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    if word(0) != 64 {
        return Err(KeyProblem::Words);
    }
    let modulus = &bytes[8..8 + MODULUS_LEN];
    let rr = &bytes[8 + MODULUS_LEN..8 + 2 * MODULUS_LEN];
    if word(STRUCTURE_LEN - 4) != EXPONENT {
        return Err(KeyProblem::Exponent);
    }
    // n0inv · n ≡ −1 (mod 2³²).
    let n0 = word(8);
    if n0.wrapping_mul(word(4)) != u32::MAX {
        return Err(KeyProblem::N0inv);
    }
    let n = BoxedUint::from_le_slice(modulus, 2048).map_err(|_| KeyProblem::Rsa)?;
    let key = PublicKey::new(n, BoxedUint::from(EXPONENT)).map_err(|_| KeyProblem::Rsa)?;
    // rr = 2⁴⁰⁹⁶ mod n, here as the square of 2²⁰⁴⁸ mod n.
    let n = key.n();
    let mut r = BoxedUint::one_with_precision(n.bits_precision());
    for _ in 0..2048 {
        r = r.double_mod(n);
    }
    let expected = r.mul_mod(&r, n);
    let given = BoxedUint::from_le_slice(rr, n.bits_precision()).map_err(|_| KeyProblem::Rr)?;
    if expected != given {
        return Err(KeyProblem::Rr);
    }
    Ok(key)
}

/// Whether `signature` is the signature of `token` with `key`: RSA PKCS#1 v1.5 with the
/// `DigestInfo` of SHA-1, the token taken as the digest.
pub(super) fn verifies(key: &PublicKey, token: &[u8], signature: &[u8]) -> bool {
    key.verify(Pkcs1v15Sign::new::<Sha1>(), token, signature)
        .is_ok()
}

/// Standard Base64 with padding; `None` for anything else.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let value = |c: u8| -> Option<u32> {
        Some(u32::from(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        }))
    };
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let groups = bytes.len() / 4;
    for (i, group) in bytes.chunks(4).enumerate() {
        let padding = group.iter().rev().take_while(|&&c| c == b'=').count();
        if padding > 2 || (padding > 0 && i + 1 != groups) {
            return None;
        }
        let mut word = 0u32;
        for &c in &group[..4 - padding] {
            word = word << 6 | value(c)?;
        }
        word <<= 6 * padding;
        let [_, a, b, c] = word.to_be_bytes();
        out.extend_from_slice(&[a, b, c][..3 - padding]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_decoded_with_its_padding() {
        assert_eq!(base64_decode("").as_deref(), Some(&b""[..]));
        assert_eq!(base64_decode("TWFu").as_deref(), Some(&b"Man"[..]));
        assert_eq!(base64_decode("TWE=").as_deref(), Some(&b"Ma"[..]));
        assert_eq!(base64_decode("TQ==").as_deref(), Some(&b"M"[..]));
        assert_eq!(
            base64_decode("+/+/").as_deref(),
            Some(&[0xfb, 0xff, 0xbf][..])
        );
        assert_eq!(base64_decode("TQ"), None);
        assert_eq!(base64_decode("TQ==TWFu"), None);
        assert_eq!(base64_decode("T===").as_deref(), None);
        assert_eq!(base64_decode("TW-u"), None);
    }

    #[test]
    fn a_text_that_is_not_a_structure_is_not_a_key() {
        assert_eq!(public_key("not base64!").err(), Some(KeyProblem::Base64));
        assert_eq!(public_key("TWFu name").err(), Some(KeyProblem::Length));
    }
}

//! The public form of the client's key, as a TV stores it (design D3 of the change adb-protocol).
//!
//! A TV keeps the keys it allows in its file `adb_keys`, one per line: the Base64 text of
//! Android's RSA public key structure, a space, and a name. The `adb` program writes the same
//! line to its `adbkey.pub`. The structure holds the modulus with two values that are calculated
//! from it for the TV's Montgomery arithmetic, all little-endian:
//!
//! | Field | Size | Content |
//! |---|---|---|
//! | modulus size | `u32` | 64 (words of 32 bits) |
//! | `n0inv` | `u32` | −1/n mod 2³² |
//! | modulus | 256 bytes | n |
//! | `rr` | 256 bytes | 2⁴⁰⁹⁶ mod n |
//! | exponent | `u32` | 65537 |
//!
//! Nothing here is secret.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use rsa::BoxedUint;
use rsa::traits::PublicKeyParts;

use super::{KEY_BITS, Key};
use crate::error::{Error, NameError};

/// The most characters of the name in the public form of a key (design D3).
pub const NAME_MAX_LEN: usize = 64;

/// The bytes of the modulus.
const MODULUS_LEN: usize = KEY_BITS / 8;

/// The words of 32 bits of the modulus, the first field of the structure.
const MODULUS_WORDS: u32 = 64;
const _: () = assert!(MODULUS_WORDS as usize * 4 == MODULUS_LEN);

/// The public exponent, the last field of the structure. Every [`Key`] has it.
const PUBLIC_EXPONENT: u32 = 65_537;

/// The bytes of Android's RSA public key structure: 524.
const STRUCTURE_LEN: usize = 4 + 4 + MODULUS_LEN + MODULUS_LEN + 4;

/// The characters of Base64, by their value.
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

impl Key {
    /// The public key in the form a TV stores in its `adb_keys` and the `adb` program writes to
    /// its `adbkey.pub`: the Base64 text of Android's RSA public key structure, a space, and
    /// `name`. Not secret.
    ///
    /// The name tells the keys of a TV apart for a person who reads that file; the TV recognises
    /// the client by the key alone. It is 1 to [`NAME_MAX_LEN`] characters of printable ASCII
    /// without spaces, for example `remote@unfolded-circle`.
    ///
    /// The text ends with the name. The zero byte that closes it in the `AUTH` message is added
    /// where the key is sent (design D4).
    ///
    /// # Errors
    ///
    /// [`Error::Name`] if the name is empty, too long, or holds another character. Nothing is
    /// calculated then.
    pub fn public_form(&self, name: &str) -> Result<String, Error> {
        check_name(name)?;
        let structure = structure(self.rsa());
        let mut form = String::with_capacity(structure.len().div_ceil(3) * 4 + 1 + name.len());
        base64(&structure, &mut form);
        form.push(' ');
        form.push_str(name);
        Ok(form)
    }
}

/// Checks the name of a public form: 1 to [`NAME_MAX_LEN`] characters of printable ASCII without
/// spaces.
fn check_name(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    // The characters first: after it, bytes are characters.
    if !name.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(NameError::NotAllowed);
    }
    if name.len() > NAME_MAX_LEN {
        return Err(NameError::TooLong {
            len: name.len(),
            limit: NAME_MAX_LEN,
        });
    }
    Ok(())
}

/// Android's RSA public key structure of a key of [`KEY_BITS`] bits with the exponent 65537.
fn structure(key: &impl PublicKeyParts) -> Vec<u8> {
    let n = key.n();
    let modulus = le_bytes(n);
    let n0 = u32::from_le_bytes([modulus[0], modulus[1], modulus[2], modulus[3]]);

    // 2⁴⁰⁹⁶ mod n: 1, doubled 4096 times and reduced after every doubling. It runs once for a
    // public form, on a public value.
    let mut rr = BoxedUint::one_with_precision(n.bits_precision());
    for _ in 0..2 * KEY_BITS {
        rr = rr.double_mod(n);
    }

    let mut out = Vec::with_capacity(STRUCTURE_LEN);
    out.extend_from_slice(&MODULUS_WORDS.to_le_bytes());
    out.extend_from_slice(&n0inv(n0).to_le_bytes());
    out.extend_from_slice(&modulus);
    out.extend_from_slice(&le_bytes(&rr));
    out.extend_from_slice(&PUBLIC_EXPONENT.to_le_bytes());
    out
}

/// −1/n mod 2³² from the lowest word of 32 bits of an odd modulus.
fn n0inv(n0: u32) -> u32 {
    // Newton's iteration for the inverse modulo a power of two: every step doubles the number of
    // low bits that are right. An odd number is its own inverse modulo 8, so the start has 3
    // right bits and four steps give 48.
    let mut inverse = n0;
    for _ in 0..4 {
        inverse = inverse.wrapping_mul(2_u32.wrapping_sub(n0.wrapping_mul(inverse)));
    }
    inverse.wrapping_neg()
}

/// A number below 2²⁰⁴⁸ as [`MODULUS_LEN`] little-endian bytes.
fn le_bytes(value: &BoxedUint) -> [u8; MODULUS_LEN] {
    let mut out = [0; MODULUS_LEN];
    // The integer's storage is a whole number of machine words: for these numbers as long as the
    // array, and what a longer storage held above it would be zeros.
    for (to, from) in out.iter_mut().zip(value.to_le_bytes().iter()) {
        *to = *from;
    }
    out
}

/// Appends standard Base64 with padding.
fn base64(data: &[u8], out: &mut String) {
    for chunk in data.chunks(3) {
        let group = chunk
            .iter()
            .chain(std::iter::repeat(&0))
            .take(3)
            .fold(0_usize, |group, &byte| group << 8 | usize::from(byte));
        // One byte gives two characters, two give three, three give four.
        for position in 0..4 {
            if position <= chunk.len() {
                let value = (group >> (18 - 6 * position)) & 0x3f;
                out.push(char::from(BASE64[value]));
            } else {
                out.push('=');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rsa::pkcs1::EncodeRsaPrivateKey as _;
    use rsa::pkcs8::LineEnding;

    use super::super::tests::generated;
    use super::*;
    use crate::error::ErrorKind;

    /// The encoded RSA key of 2048 bits of AOSP's `android_pubkey_test.cpp`; see
    /// `tests/data/README.md`.
    const AOSP_STRUCTURE: &[u8; STRUCTURE_LEN] =
        include_bytes!("../../tests/data/aosp-rsa-2048-public-key.bin");
    /// A test key of 2048 bits, PKCS#1, a form the `adb` program reads its `adbkey` in; see
    /// `tests/data/README.md`.
    const TEST_KEY: &str = include_str!("../../tests/data/rsa-2048-test-key.pem");
    /// The public form of [`TEST_KEY`], calculated outside this crate; see
    /// `tests/data/README.md`.
    const TEST_KEY_PUBLIC_FORM: &str = include_str!("../../tests/data/rsa-2048-test-key.pub");

    /// The fields of a structure.
    struct Fields<'a> {
        words: u32,
        n0inv: u32,
        modulus: &'a [u8],
        rr: &'a [u8],
        exponent: u32,
    }

    fn fields(structure: &[u8]) -> Fields<'_> {
        assert_eq!(structure.len(), STRUCTURE_LEN);
        let word =
            |at: usize| u32::from_le_bytes(structure[at..at + 4].try_into().expect("four bytes"));
        Fields {
            words: word(0),
            n0inv: word(4),
            modulus: &structure[8..8 + MODULUS_LEN],
            rr: &structure[8 + MODULUS_LEN..8 + 2 * MODULUS_LEN],
            exponent: word(8 + 2 * MODULUS_LEN),
        }
    }

    /// Standard Base64 with padding, decoded.
    fn base64_decoded(text: &str) -> Vec<u8> {
        assert_eq!(text.len() % 4, 0, "{text}");
        let mut out = Vec::new();
        for chunk in text.as_bytes().chunks(4) {
            let padding = chunk.iter().rev().take_while(|&&c| c == b'=').count();
            let group = chunk[..4 - padding].iter().fold(0_u32, |group, c| {
                let value = BASE64.iter().position(|b| b == c).expect("Base64");
                group << 6 | u32::try_from(value).expect("below 64")
            }) << (6 * padding);
            out.extend_from_slice(&group.to_be_bytes()[1..4 - padding]);
        }
        out
    }

    fn name_error(result: Result<String, Error>) -> NameError {
        match result {
            Err(Error::Name(error)) => error,
            Err(other) => panic!("not a name error: {other}"),
            Ok(form) => panic!("the name was accepted: {form}"),
        }
    }

    #[test]
    fn the_structure_of_the_aosp_test_key_has_its_exact_bytes() {
        // Only the modulus is taken from the vector; everything else is calculated.
        let n = BoxedUint::from_le_slice(fields(AOSP_STRUCTURE).modulus, 2048).expect("2048 bits");
        let key = rsa::PublicKey::new(n, BoxedUint::from(u64::from(PUBLIC_EXPONENT)))
            .expect("a public key");

        assert_eq!(structure(&key), AOSP_STRUCTURE);
    }

    #[test]
    fn the_public_form_of_a_pkcs1_key_is_the_one_calculated_outside_the_crate() {
        let key = Key::from_pem(TEST_KEY).expect("loads");

        assert_eq!(
            key.public_form("adb-client-test").expect("a public form"),
            TEST_KEY_PUBLIC_FORM.trim_end()
        );
    }

    #[test]
    fn the_public_form_of_a_generated_key_decodes_to_its_modulus_and_exponent() {
        let key = generated();
        let form = key.public_form("remote@unfolded-circle").expect("a form");

        let (encoded, name) = form.split_once(' ').expect("a space");
        assert_eq!(name, "remote@unfolded-circle");
        // 524 bytes are 700 characters, the last one padding.
        assert_eq!(encoded.len(), 700);
        assert!(encoded.ends_with('=') && !encoded.ends_with("=="));
        let structure = base64_decoded(encoded);
        let fields = fields(&structure);

        assert_eq!(fields.words, 64);
        let modulus: Vec<u8> = fields.modulus.iter().rev().copied().collect();
        assert_eq!(modulus, &*key.rsa().n_bytes());
        assert_eq!(fields.exponent, 65_537);
        assert_eq!(&fields.exponent.to_be_bytes()[1..], &*key.rsa().e_bytes());
    }

    #[test]
    fn n0inv_and_rr_of_a_generated_key_are_what_another_calculation_gives() {
        let key = generated().rsa();
        let structure = structure(key);
        let fields = fields(&structure);

        // n0inv · n ≡ −1 modulo 2³²: only the lowest word of n counts.
        let n0 = u32::from_le_bytes(fields.modulus[..4].try_into().expect("four bytes"));
        assert_eq!(fields.n0inv.wrapping_mul(n0), u32::MAX);
        // 2⁴⁰⁹⁶ in an integer wide enough for it, divided by n.
        let rr = BoxedUint::one_with_precision(4096 + 64)
            .shl(4096)
            .rem(key.n());
        assert_eq!(fields.rr, &*rr.to_le_bytes());
    }

    #[test]
    fn a_stored_key_and_a_pkcs1_key_have_the_same_public_form() {
        let key = generated();
        let form = key.public_form("name").expect("a form");

        let stored = Key::from_pem(&key.to_pkcs8_pem()).expect("loads");
        assert_eq!(stored.public_form("name").expect("a form"), form);
        let pkcs1 = key.rsa().to_pkcs1_pem(LineEnding::LF).expect("encodes");
        let converted = Key::from_pem(&pkcs1).expect("loads");
        assert_eq!(converted.public_form("name").expect("a form"), form);
    }

    #[test]
    fn the_public_form_ends_with_the_name() {
        let form = generated().public_form("a").expect("a form");
        assert_eq!(form.len(), 700 + 1 + 1);
        assert!(form.ends_with(" a"));
        assert!(
            form.bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' ')
        );
        assert_eq!(form.matches(' ').count(), 1);
    }

    #[test]
    fn a_name_of_every_printable_character_and_of_the_longest_size_is_taken() {
        let key = generated();
        let printable: String = (b'!'..=b'~').map(char::from).collect();
        assert_eq!(printable.len(), 94);
        let longest = "n".repeat(NAME_MAX_LEN);
        for name in [&printable[..47], &printable[47..], longest.as_str()] {
            let form = key.public_form(name).expect("a form");
            assert_eq!(form.split_once(' ').expect("a space").1, name);
        }
    }

    #[test]
    fn a_name_that_is_too_long_is_refused() {
        let key = generated();
        for len in [NAME_MAX_LEN + 1, 1000] {
            assert_eq!(
                name_error(key.public_form(&"n".repeat(len))),
                NameError::TooLong { len, limit: 64 }
            );
        }
    }

    #[test]
    fn an_empty_name_is_refused() {
        assert_eq!(name_error(generated().public_form("")), NameError::Empty);
    }

    #[test]
    fn a_name_with_a_space_or_another_character_is_refused() {
        let key = generated();
        let long = "é".repeat(NAME_MAX_LEN + 1);
        let names = [
            " ",
            "a b",
            " a",
            "a ",
            "a\tb",
            "a\n",
            "a\r\n",
            "a\0",
            "\x7f",
            "\x1b[0m",
            "é",
            "名前",
            long.as_str(),
        ];
        for name in names {
            assert_eq!(
                name_error(key.public_form(name)),
                NameError::NotAllowed,
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_refused_name_is_refused_locally_and_not_told() {
        let error = generated()
            .public_form("a secret name")
            .expect_err("a space");
        assert_eq!(error.kind(), ErrorKind::RefusedLocally);
        assert_eq!(
            error.to_string(),
            "the name of the key: a character that is not printable ASCII, or a space"
        );
        assert_eq!(format!("{error:?}"), "Name(NotAllowed)");
        let too_long = Error::from(NameError::TooLong { len: 65, limit: 64 });
        assert_eq!(
            too_long.to_string(),
            "the name of the key: 65 characters, more than 64"
        );
        assert_eq!(
            Error::from(NameError::Empty).to_string(),
            "the name of the key: it is empty"
        );
    }

    #[test]
    fn base64_is_the_standard_alphabet_with_padding() {
        // The test vectors of RFC 4648, section 10.
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (data, expected) in cases {
            let mut out = String::new();
            base64(data.as_bytes(), &mut out);
            assert_eq!(out, expected);
            assert_eq!(base64_decoded(expected), data.as_bytes());
        }
        // Every value of six bits, in its order, and the two last characters.
        let mut out = String::new();
        base64(
            &[0x00, 0x10, 0x83, 0x10, 0x51, 0x87, 0xfb, 0xff, 0xbf],
            &mut out,
        );
        assert_eq!(out, "ABCDEFGH+/+/");
    }

    #[test]
    fn n0inv_of_known_words() {
        // −1/1 = −1; 3 · 0x55555555 = 0xffffffff.
        assert_eq!(n0inv(1), u32::MAX);
        assert_eq!(n0inv(3), 0x5555_5555);
        assert_eq!(n0inv(u32::MAX), 1);
        // The lowest word and the `n0inv` of the AOSP test key.
        assert_eq!(n0inv(0x122d_f033), 0xd161_7505);
    }

    proptest! {
        #[test]
        fn n0inv_times_the_word_is_minus_one(word in any::<u32>()) {
            let odd = word | 1;
            prop_assert_eq!(n0inv(odd).wrapping_mul(odd), u32::MAX);
        }
    }
}

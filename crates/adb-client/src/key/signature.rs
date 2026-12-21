//! The signature of a TV's token (design D4 of the change adb-protocol).
//!
//! A TV that asks for authorisation sends a token of 20 random bytes. The client answers with
//! the RSA signature of it: PKCS#1 v1.5 with the `DigestInfo` of SHA-1, where the token takes the
//! place of the digest. Nothing is hashed. A TV that has the key in its `adb_keys` verifies the
//! signature and opens the connection.
//!
//! `aws-lc-rs` does not create this signature (ADR 0006, item 5); the crate `rsa` does.
//!
//! # Blinding
//!
//! The token is chosen by whoever answers at the TV's address, on a connection that is neither
//! encrypted nor authenticated, and that side sees how long each signature takes. The private key
//! operation is therefore blinded with fresh random numbers for every signature, as `rsa` does
//! by default: the calculation does not run on the number the other side chose, and neither the
//! exponent nor the primes are the same from one signature to the next. The random numbers are
//! those of `aws-lc-rs`. Blinding does not change the signature.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use aws_lc_rs::error::Unspecified;
use rsa::rand_core::{TryCryptoRng, TryRng};
use sha1::Sha1;

use super::Key;
use crate::error::{Error, KeyError, ProtocolError};

/// The bytes of the token a TV asks a signature for (design D4).
pub const TOKEN_LEN: usize = 20;

impl Key {
    /// Signs the token of a TV's `AUTH` message: RSA PKCS#1 v1.5 with the SHA-1 `DigestInfo`,
    /// the token taken as the digest and not hashed (design D4). The signature is as long as the
    /// modulus, 256 bytes, and the same for the same key and token.
    ///
    /// The private key operation is blinded with random numbers of `aws-lc-rs`. It takes a few
    /// milliseconds, and some tens of milliseconds on a small CPU.
    ///
    /// The signature and the token are not for the log (design D11).
    ///
    /// # Errors
    ///
    /// - [`Error::Protocol`] with [`ProtocolError::TokenLength`] if the token is not
    ///   [`TOKEN_LEN`] bytes. The token is what the TV sent, so it is the TV that broke the
    ///   protocol; nothing is signed.
    /// - [`Error::Key`] with [`KeyError::Signing`] if there are no random numbers for the
    ///   blinding, or the check of the calculation fails.
    pub fn sign_token(&self, token: &[u8]) -> Result<Vec<u8>, Error> {
        self.sign_token_blinded_by(&mut SystemRng, token)
    }

    /// [`Key::sign_token`] with the random numbers for the blinding.
    fn sign_token_blinded_by(
        &self,
        rng: &mut impl TryCryptoRng,
        token: &[u8],
    ) -> Result<Vec<u8>, Error> {
        if token.len() != TOKEN_LEN {
            return Err(ProtocolError::TokenLength { len: token.len() }.into());
        }
        // The reason is left out: nothing of the key or the token reaches an error.
        let signature = self
            .rsa()
            .pkcs1v15_sign_prehash_with_rng::<Sha1, _>(rng, token)
            .map_err(|_| KeyError::Signing)?;
        Ok(signature)
    }
}

/// The random numbers of `aws-lc-rs`, for the blinding of `rsa`.
struct SystemRng;

impl TryRng for SystemRng {
    type Error = Unspecified;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut bytes = [0; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut bytes = [0; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        aws_lc_rs::rand::fill(dst)
    }
}

impl TryCryptoRng for SystemRng {}

#[cfg(test)]
mod tests {
    use rsa::BoxedUint;
    use rsa::pkcs1::EncodeRsaPrivateKey as _;
    use rsa::pkcs8::LineEnding;
    use rsa::traits::{PrivateKeyParts as _, PublicKeyParts as _};

    use super::super::tests::generated;
    use super::*;
    use crate::error::ErrorKind;

    /// A test key of 2048 bits, PKCS#1, a form the `adb` program reads its `adbkey` in; see
    /// `tests/data/README.md`.
    const TEST_KEY: &str = include_str!("../../tests/data/rsa-2048-test-key.pem");
    /// The token the test signature was made for; see `tests/data/README.md`.
    const TEST_TOKEN: [u8; TOKEN_LEN] = [
        0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e,
        0x1f, 0x20, 0x21, 0x22, 0x23,
    ];
    /// The signature of [`TEST_TOKEN`] that OpenSSL creates with [`TEST_KEY`]; see
    /// `tests/data/README.md`.
    const TEST_SIGNATURE: &[u8; 256] =
        include_bytes!("../../tests/data/rsa-2048-test-key.token-signature.bin");

    /// The `DigestInfo` of SHA-1 up to the digest (RFC 8017, section 9.2, note 1).
    const SHA1_DIGEST_INFO: [u8; 15] = [
        0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14,
    ];

    /// Random numbers that count the bytes taken, or that there are none of.
    struct TestRng {
        taken: usize,
        fails: bool,
    }

    impl TryRng for TestRng {
        type Error = Unspecified;

        fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
            let mut bytes = [0; 4];
            self.try_fill_bytes(&mut bytes)?;
            Ok(u32::from_le_bytes(bytes))
        }

        fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
            let mut bytes = [0; 8];
            self.try_fill_bytes(&mut bytes)?;
            Ok(u64::from_le_bytes(bytes))
        }

        fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
            if self.fails {
                return Err(Unspecified);
            }
            self.taken += dst.len();
            SystemRng.try_fill_bytes(dst)
        }
    }

    impl TryCryptoRng for TestRng {}

    /// The signature by the definition, without `rsa`'s signature code: the encoded message
    /// `00 01 FF … FF 00 || DigestInfo || token` of RFC 8017, section 9.2, written out here and
    /// raised to the private exponent modulo n.
    fn textbook_signature(key: &Key, token: &[u8; TOKEN_LEN]) -> Vec<u8> {
        let mut encoded = vec![0xff; 256];
        encoded[0] = 0x00;
        encoded[1] = 0x01;
        let end = [&SHA1_DIGEST_INFO[..], token].concat();
        let at = encoded.len() - end.len();
        encoded[at - 1] = 0x00;
        encoded[at..].copy_from_slice(&end);
        // At least eight bytes of 0xff are between the two.
        assert_eq!(at - 1 - 2, 218);

        let message = BoxedUint::from_be_slice(&encoded, 2048).expect("2048 bits");
        let n = key.rsa().n().to_odd().expect("an odd modulus");
        message.pow_mod(key.rsa().d(), &n).to_be_bytes().into_vec()
    }

    #[test]
    fn the_signature_of_the_test_key_is_the_one_of_openssl() {
        let key = Key::from_pem(TEST_KEY).expect("loads");

        let signature = key.sign_token(&TEST_TOKEN).expect("signs");

        assert_eq!(signature, TEST_SIGNATURE);
    }

    #[test]
    fn the_signature_is_the_encoded_token_raised_to_the_private_exponent() {
        let test_key = Key::from_pem(TEST_KEY).expect("loads");
        assert_eq!(textbook_signature(&test_key, &TEST_TOKEN), TEST_SIGNATURE);

        let key = generated();
        for token in [[0x00; TOKEN_LEN], [0xff; TOKEN_LEN], TEST_TOKEN] {
            assert_eq!(
                key.sign_token(&token).expect("signs"),
                textbook_signature(key, &token)
            );
        }
    }

    #[test]
    fn the_signature_verifies_as_pkcs1_v15_with_the_sha1_prefix_over_the_token_as_digest() {
        let key = generated();
        let public = key.rsa().to_public_key();

        let signature = key.sign_token(&TEST_TOKEN).expect("signs");

        assert_eq!(signature.len(), 256);
        public
            .pkcs1v15_verify_prehash::<Sha1>(&TEST_TOKEN, &signature)
            .expect("verifies");
        // Not for another token, and not as a signature over the hash of the token.
        let mut other = TEST_TOKEN;
        other[19] ^= 0x01;
        public
            .pkcs1v15_verify_prehash::<Sha1>(&other, &signature)
            .expect_err("another token");
        public
            .pkcs1v15_verify::<Sha1>(&TEST_TOKEN, &signature)
            .expect_err("the token is not hashed");
    }

    #[test]
    fn the_same_key_and_token_give_the_same_signature() {
        // The blinding is new for every signature and does not show in it.
        let key = generated();
        let signature = key.sign_token(&TEST_TOKEN).expect("signs");
        assert_eq!(key.sign_token(&TEST_TOKEN).expect("signs"), signature);

        // A generated key that is stored and loaded again signs the same, from both forms.
        let stored = Key::from_pem(&key.to_pkcs8_pem()).expect("loads");
        assert_eq!(stored.sign_token(&TEST_TOKEN).expect("signs"), signature);
        let pkcs1 = key.rsa().to_pkcs1_pem(LineEnding::LF).expect("encodes");
        let converted = Key::from_pem(&pkcs1).expect("loads");
        assert_eq!(converted.sign_token(&TEST_TOKEN).expect("signs"), signature);
    }

    #[test]
    fn the_private_key_operation_is_blinded() {
        // What the decision to blind relies on: `rsa` takes random numbers for a signature when
        // it is given a source. A base below n, and 128 bits each for the exponents and the
        // primes of the two halves of the calculation.
        let key = generated();
        let mut rng = TestRng {
            taken: 0,
            fails: false,
        };

        let signature = key
            .sign_token_blinded_by(&mut rng, &TEST_TOKEN)
            .expect("signs");

        assert!(rng.taken >= 256 + 4 * 16, "{} bytes", rng.taken);
        assert_eq!(signature, key.sign_token(&TEST_TOKEN).expect("signs"));
    }

    #[test]
    fn without_random_numbers_nothing_is_signed() {
        let mut rng = TestRng {
            taken: 0,
            fails: true,
        };

        let error = generated()
            .sign_token_blinded_by(&mut rng, &TEST_TOKEN)
            .expect_err("no random numbers");

        assert_eq!(error, Error::Key(KeyError::Signing));
        assert_eq!(error.kind(), ErrorKind::RefusedLocally);
    }

    #[test]
    fn a_token_of_another_length_is_refused_as_a_protocol_error() {
        let key = generated();
        for len in [0, 1, 19, 21, 32, 256] {
            let error = key.sign_token(&vec![0xab; len]).expect_err("refused");
            assert_eq!(
                error,
                Error::Protocol(ProtocolError::TokenLength { len }),
                "{len}"
            );
            assert_eq!(error.kind(), ErrorKind::Protocol);
        }
    }

    #[test]
    fn errors_tell_nothing_of_the_token_or_the_key() {
        let error = generated().sign_token(&[0xab; 19]).expect_err("refused");
        assert_eq!(
            error.to_string(),
            "protocol error: an authorisation token of 19 bytes, not 20"
        );
        assert_eq!(format!("{error:?}"), "Protocol(TokenLength { len: 19 })");

        let error = Error::from(KeyError::Signing);
        assert_eq!(error.kind(), ErrorKind::RefusedLocally);
        assert_eq!(
            error.to_string(),
            "the client's key: a token cannot be signed"
        );
        assert_eq!(format!("{error:?}"), "Key(Signing)");
    }

    #[test]
    fn the_random_numbers_for_the_blinding_are_random() {
        let mut rng = SystemRng;
        let mut first = [0_u8; 32];
        let mut second = [0_u8; 32];
        rng.try_fill_bytes(&mut first).expect("random bytes");
        rng.try_fill_bytes(&mut second).expect("random bytes");
        assert_ne!(first, [0; 32]);
        assert_ne!(first, second);
        // 64 bits each: the same number twice is not expected in the life of the project.
        assert_ne!(
            rng.try_next_u64().expect("a number"),
            rng.try_next_u64().expect("a number")
        );
        rng.try_next_u32().expect("a number");
    }
}

//! The client's key: an RSA key of 2048 bits (design D3 of the change adb-protocol).
//!
//! A TV that has allowed the key once recognises the client by it on every later connection, so
//! the key is kept for as long as that allowance is to last. It is generated with `rcgen` on
//! `aws-lc-rs` (ADR 0006), stored as PKCS#8 PEM, and read from PKCS#8 or PKCS#1 PEM, so a user
//! can bring a key the TV already knows. The `adb` program writes its `adbkey` as PKCS#8
//! (`PEM_write_PrivateKey` in AOSP's `client/auth.cpp`) and reads PKCS#1 as well
//! (`PEM_read_RSAPrivateKey`), which is what `openssl genrsa -traditional` and other ADB
//! clients write.
//!
//! The TV gets to know the key by its public form ([`Key::public_form`]) and recognises the
//! client by the signature of a token ([`Key::sign_token`]).
//!
//! The key is a secret: its `Debug` shows nothing of it, no error carries any part of it, and
//! the only way to get it out is [`Key::to_pkcs8_pem`].
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use rcgen::{KeyPair, PKCS_RSA_SHA256, RsaKeySize};
use rsa::pkcs1::{self, RsaPrivateKeyRef};
use rsa::pkcs8::der::Decode as _;
use rsa::pkcs8::der::zeroize::Zeroizing;
use rsa::pkcs8::{EncodePrivateKey as _, LineEnding, PrivateKeyInfoRef, SecretDocument};
use rustls_pki_types::PrivateKeyDer;
use rustls_pki_types::pem::PemObject as _;

use crate::error::{Error, KeyError};

mod public_form;
mod signature;

pub use public_form::NAME_MAX_LEN;
pub use signature::TOKEN_LEN;

/// The bits of the modulus of a key: what the `adb` program generates, and what Android's public
/// key structure holds (design D3).
pub const KEY_BITS: usize = 2048;

/// The public exponent of a key, big-endian without leading zeros: 65537, the one Android's
/// public key structure is written with (design D3).
const EXPONENT: [u8; 3] = [0x01, 0x00, 0x01];

/// The PEM label of an unencrypted PKCS#8 private key.
const PKCS8_LABEL: &str = "PRIVATE KEY";

/// The client's RSA key of 2048 bits with the public exponent 65537.
///
/// Create one with [`Key::generate`], store it with [`Key::to_pkcs8_pem`] in a file only the
/// owner can read, and load it with [`Key::from_pem`]. A key is checked when it is created: every
/// `Key` has a modulus of [`KEY_BITS`] bits and the exponent 65537.
#[derive(Clone)]
pub struct Key {
    /// The key for its arithmetic: the signature and the public form.
    rsa: rsa::PrivateKey,
    /// The key as PKCS#8 DER, for a certificate made from it.
    pkcs8: SecretDocument,
    /// The key as PKCS#8 PEM, made once so giving it out cannot fail.
    pem: Zeroizing<String>,
}

impl std::fmt::Debug for Key {
    /// Never prints the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key { .. }")
    }
}

impl Key {
    /// Generates a new key with `rcgen` on `aws-lc-rs`.
    ///
    /// Generating an RSA key takes from a fraction of a second up to several seconds on a small
    /// CPU. Call it from `tokio::task::spawn_blocking` in asynchronous code.
    ///
    /// # Errors
    ///
    /// [`Error::Key`] with [`KeyError::Generation`] if the key cannot be generated.
    pub fn generate() -> Result<Self, Error> {
        let pair = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_2048)
            .map_err(|_| KeyError::Generation)?;
        Ok(Self::from_pkcs8_der(pair.serialized_der())?)
    }

    /// Loads a key from PEM: unencrypted PKCS#8 (`BEGIN PRIVATE KEY`), as
    /// [`Key::to_pkcs8_pem`] and the `adb` program write it (its `adbkey`), or PKCS#1
    /// (`BEGIN RSA PRIVATE KEY`), which the `adb` program reads as well.
    ///
    /// Text around the PEM section is ignored; the first private key in the text is taken.
    ///
    /// # Errors
    ///
    /// [`Error::Key`] with
    /// - [`KeyError::NotPem`] if the text holds no unencrypted private key in PEM,
    /// - [`KeyError::NotRsa`] if the private key is not an RSA key,
    /// - [`KeyError::WrongSize`] if the modulus is not [`KEY_BITS`] bits,
    /// - [`KeyError::WrongExponent`] if the public exponent is not 65537,
    /// - [`KeyError::Malformed`] if the key cannot be decoded or its parts do not fit together.
    pub fn from_pem(pem: &str) -> Result<Self, Error> {
        // The parser's reason is left out: nothing of the text reaches an error.
        let key = match PrivateKeyDer::from_pem_slice(pem.as_bytes()) {
            Ok(PrivateKeyDer::Pkcs8(der)) => Self::from_pkcs8_der(der.secret_pkcs8_der()),
            Ok(PrivateKeyDer::Pkcs1(der)) => Self::from_pkcs1_der(der.secret_pkcs1_der()),
            // SEC1 (`BEGIN EC PRIVATE KEY`) and any later form.
            Ok(_) => Err(KeyError::NotRsa),
            Err(_) => Err(KeyError::NotPem),
        }?;
        Ok(key)
    }

    /// The key as unencrypted PKCS#8 PEM (`BEGIN PRIVATE KEY`), for storing. Secret.
    ///
    /// A key loaded from PKCS#8 PEM gives out the same DER it was loaded from; a key loaded from
    /// PKCS#1 is converted.
    #[must_use]
    pub fn to_pkcs8_pem(&self) -> String {
        String::clone(&self.pem)
    }

    /// The key for its RSA arithmetic: the signature of a token and the public form.
    pub(crate) fn rsa(&self) -> &rsa::PrivateKey {
        &self.rsa
    }

    /// The key as PKCS#8 DER, for a TLS certificate made from it with `rcgen` (design D5).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used by the TLS of a later change (design D5)")
    )]
    pub(crate) fn pkcs8_der(&self) -> &[u8] {
        self.pkcs8.as_bytes()
    }

    /// A key from PKCS#8 DER, which is kept as it is.
    fn from_pkcs8_der(der: &[u8]) -> Result<Self, KeyError> {
        let info = PrivateKeyInfoRef::from_der(der).map_err(|_| KeyError::Malformed)?;
        if info.algorithm.oid != pkcs1::ALGORITHM_OID {
            return Err(KeyError::NotRsa);
        }
        let rsa = checked(info.private_key.as_bytes())?;
        let pkcs8 = SecretDocument::try_from(der).map_err(|_| KeyError::Malformed)?;
        Self::new(rsa, pkcs8)
    }

    /// A key from PKCS#1 DER, converted to PKCS#8.
    fn from_pkcs1_der(der: &[u8]) -> Result<Self, KeyError> {
        let rsa = checked(der)?;
        let pkcs8 = rsa.to_pkcs8_der().map_err(|_| KeyError::Malformed)?;
        Self::new(rsa, pkcs8)
    }

    fn new(rsa: rsa::PrivateKey, pkcs8: SecretDocument) -> Result<Self, KeyError> {
        let pem = pkcs8
            .to_pem(PKCS8_LABEL, LineEnding::LF)
            .map_err(|_| KeyError::Malformed)?;
        Ok(Self { rsa, pkcs8, pem })
    }
}

/// Decodes the PKCS#1 DER of an RSA private key and checks that it is a key the client can use:
/// a modulus of [`KEY_BITS`] bits, the exponent 65537, and parts that fit together.
fn checked(der: &[u8]) -> Result<rsa::PrivateKey, KeyError> {
    let parts = RsaPrivateKeyRef::try_from(der).map_err(|_| KeyError::Malformed)?;
    // The size is checked before `rsa` sees the key, so every size is told as such.
    let bits = bit_width(parts.modulus.as_bytes());
    if bits != KEY_BITS {
        return Err(KeyError::WrongSize { bits });
    }
    if parts.public_exponent.as_bytes() != EXPONENT {
        return Err(KeyError::WrongExponent);
    }
    // `rsa` checks that the parts fit together and precomputes what signing needs.
    rsa::PrivateKey::try_from(parts).map_err(|_| KeyError::Malformed)
}

/// The bits of a big-endian unsigned integer without leading zero bytes.
fn bit_width(be: &[u8]) -> usize {
    match be.first() {
        Some(&first) => (be.len() - 1) * 8 + (u8::BITS - first.leading_zeros()) as usize,
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use rcgen::PKCS_ECDSA_P256_SHA256;
    use rsa::pkcs1::{DecodeRsaPrivateKey as _, EncodeRsaPrivateKey as _};
    use rsa::traits::PublicKeyParts as _;

    use super::*;

    /// A test key of 1024 bits, PKCS#1; see `tests/data/README.md`.
    const KEY_1024: &str = include_str!("../../tests/data/rsa-1024-test-key.pem");
    /// A test key of 2048 bits with the public exponent 3, PKCS#1; see `tests/data/README.md`.
    const KEY_EXPONENT_3: &str = include_str!("../../tests/data/rsa-2048-exponent-3-test-key.pem");

    /// One generated key for the tests that only read it: generating takes a while.
    pub(super) fn generated() -> &'static Key {
        static KEY: OnceLock<Key> = OnceLock::new();
        KEY.get_or_init(|| Key::generate().expect("generates"))
    }

    fn key_error(result: Result<Key, Error>) -> KeyError {
        match result {
            Err(Error::Key(error)) => error,
            Err(other) => panic!("not a key error: {other}"),
            Ok(_) => panic!("the key was accepted"),
        }
    }

    /// The base64 lines of a PEM text.
    fn base64_lines(pem: &str) -> impl Iterator<Item = &str> {
        pem.lines().filter(|line| !line.starts_with("-----"))
    }

    #[test]
    fn a_generated_key_is_rsa_2048_with_exponent_65537() {
        let key = generated();
        assert_eq!(key.rsa().n().bit_width_vartime() as usize, KEY_BITS);
        assert_eq!(&*key.rsa().e_bytes(), EXPONENT);
        assert!(
            key.to_pkcs8_pem()
                .starts_with("-----BEGIN PRIVATE KEY-----\n")
        );
        assert!(key.to_pkcs8_pem().ends_with("-----END PRIVATE KEY-----\n"));
    }

    #[test]
    fn a_stored_key_loads_to_the_same_key() {
        let key = generated();
        let loaded = Key::from_pem(&key.to_pkcs8_pem()).expect("loads");

        assert_eq!(loaded.rsa().n(), key.rsa().n());
        assert_eq!(loaded.rsa().e(), key.rsa().e());
        assert!(loaded.rsa() == key.rsa(), "the private parts differ");
        // Stored again, it is the same text.
        assert_eq!(loaded.to_pkcs8_pem(), key.to_pkcs8_pem());
        assert_eq!(loaded.pkcs8_der(), key.pkcs8_der());
    }

    #[test]
    fn a_pkcs1_key_loads_to_the_same_key() {
        let key = generated();
        let pkcs1 = key.rsa().to_pkcs1_pem(LineEnding::LF).expect("encodes");
        assert!(pkcs1.starts_with("-----BEGIN RSA PRIVATE KEY-----\n"));

        let loaded = Key::from_pem(&pkcs1).expect("loads");

        assert_eq!(loaded.rsa().n(), key.rsa().n());
        assert_eq!(loaded.rsa().e(), key.rsa().e());
        assert!(loaded.rsa() == key.rsa(), "the private parts differ");
        // Stored, it is PKCS#8 and loads to the same key again.
        let stored = loaded.to_pkcs8_pem();
        assert!(stored.starts_with("-----BEGIN PRIVATE KEY-----\n"));
        let again = Key::from_pem(&stored).expect("loads");
        assert!(again.rsa() == key.rsa(), "the private parts differ");
    }

    #[test]
    fn a_pkcs1_key_with_windows_line_ends_and_text_around_loads() {
        let key = generated();
        let pkcs1 = key.rsa().to_pkcs1_pem(LineEnding::CRLF).expect("encodes");
        let text = format!("a key of the adb program\r\n{}\r\n", pkcs1.as_str());

        let loaded = Key::from_pem(&text).expect("loads");

        assert!(loaded.rsa() == key.rsa(), "the private parts differ");
    }

    #[test]
    fn the_stored_key_is_usable_for_a_certificate() {
        // The TLS of a later change makes a certificate from the same key with `rcgen`.
        let key = generated();
        let from_der = KeyPair::try_from(key.pkcs8_der()).expect("rcgen reads the DER");
        assert_eq!(from_der.serialized_der(), key.pkcs8_der());

        let pkcs1 = key.rsa().to_pkcs1_pem(LineEnding::LF).expect("encodes");
        let converted = Key::from_pem(&pkcs1).expect("loads");
        KeyPair::try_from(converted.pkcs8_der()).expect("rcgen reads the converted DER");
        KeyPair::from_pem(&converted.to_pkcs8_pem()).expect("rcgen reads the converted PEM");
    }

    #[test]
    fn an_ec_key_is_not_rsa() {
        let ec = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("generates");
        assert_eq!(
            key_error(Key::from_pem(&ec.serialize_pem())),
            KeyError::NotRsa
        );
    }

    #[test]
    fn a_text_without_a_private_key_is_not_pem() {
        let generated_pem = generated().to_pkcs8_pem();
        let public_only = generated_pem.replace("PRIVATE KEY", "PUBLIC KEY");
        let encrypted = generated_pem.replace("PRIVATE KEY", "ENCRYPTED PRIVATE KEY");
        for text in ["", "not a key", public_only.as_str(), encrypted.as_str()] {
            assert_eq!(key_error(Key::from_pem(text)), KeyError::NotPem, "{text}");
        }
    }

    #[test]
    fn a_key_that_cannot_be_decoded_is_malformed() {
        let texts = [
            "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n",
            "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n",
        ];
        for text in texts {
            assert_eq!(
                key_error(Key::from_pem(text)),
                KeyError::Malformed,
                "{text}"
            );
        }
    }

    #[test]
    fn a_key_whose_parts_do_not_fit_is_malformed() {
        // The key with a modulus changed in a low bit: still odd and 2048 bits, but no longer the
        // product of its primes.
        let der = generated().rsa().to_pkcs1_der().expect("encodes");
        let mut parts = RsaPrivateKeyRef::try_from(der.as_bytes()).expect("decodes");
        let mut modulus = parts.modulus.as_bytes().to_vec();
        if let Some(last) = modulus.last_mut() {
            *last ^= 0x02;
        }
        parts.modulus = pkcs1::UintRef::new(&modulus).expect("a modulus");
        let pem = SecretDocument::try_from(&parts)
            .expect("encodes")
            .to_pem("RSA PRIVATE KEY", LineEnding::LF)
            .expect("PEM");

        assert_eq!(key_error(Key::from_pem(&pem)), KeyError::Malformed);
    }

    #[test]
    fn a_key_of_1024_bits_is_refused_in_both_forms() {
        assert_eq!(
            key_error(Key::from_pem(KEY_1024)),
            KeyError::WrongSize { bits: 1024 }
        );
        let pkcs8 = rsa::PrivateKey::from_pkcs1_pem(KEY_1024)
            .expect("a test key")
            .to_pkcs8_pem(LineEnding::LF)
            .expect("encodes");
        assert_eq!(
            key_error(Key::from_pem(&pkcs8)),
            KeyError::WrongSize { bits: 1024 }
        );
    }

    #[test]
    fn a_key_of_3072_bits_is_refused() {
        let pair =
            KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_3072).expect("generates");
        assert_eq!(
            key_error(Key::from_pem(&pair.serialize_pem())),
            KeyError::WrongSize { bits: 3072 }
        );
    }

    #[test]
    fn a_key_with_another_exponent_is_refused() {
        assert_eq!(
            key_error(Key::from_pem(KEY_EXPONENT_3)),
            KeyError::WrongExponent
        );
    }

    #[test]
    fn debug_shows_nothing_of_the_key() {
        let key = generated();
        let debug = format!("{key:?}");
        assert_eq!(debug, "Key { .. }");
        let alternate = format!("{key:#?}");
        assert_eq!(alternate, "Key { .. }");

        let pkcs1 = key.rsa().to_pkcs1_pem(LineEnding::LF).expect("encodes");
        let pkcs8 = key.to_pkcs8_pem();
        for line in base64_lines(&pkcs8).chain(base64_lines(&pkcs1)) {
            assert!(!debug.contains(line));
        }
    }

    #[test]
    fn errors_tell_nothing_of_the_key() {
        let errors = [
            KeyError::NotPem,
            KeyError::NotRsa,
            KeyError::WrongSize { bits: 1024 },
            KeyError::WrongExponent,
            KeyError::Malformed,
            KeyError::Generation,
        ];
        let pem = generated().to_pkcs8_pem();
        for error in errors {
            let text = format!("{} {error:?}", Error::Key(error));
            for line in base64_lines(&pem) {
                assert!(!text.contains(line), "{text}");
            }
        }
    }

    #[test]
    fn bit_width_counts_from_the_highest_set_bit() {
        assert_eq!(bit_width(&[]), 0);
        assert_eq!(bit_width(&[0x01]), 1);
        assert_eq!(bit_width(&[0x80]), 8);
        assert_eq!(bit_width(&[0x01, 0x00, 0x01]), 17);
        let mut modulus = [0_u8; 256];
        modulus[0] = 0xc0;
        assert_eq!(bit_width(&modulus), 2048);
        modulus[0] = 0x7f;
        assert_eq!(bit_width(&modulus), 2047);
    }
}

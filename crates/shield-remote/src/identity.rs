//! The client identity the SHIELD issues at pairing, and the client identifier it is stored
//! under (design D5).
//!
//! The SHIELD creates the client's private key and certificate itself and returns both in the
//! pairing result. On later connections the certificate is the TLS client certificate, and the
//! SHIELD grants the full access level to it. The identity is a secret: its `Debug` shows
//! neither the key nor the certificate, and the crate writes no files. Store it with
//! [`Identity::private_key_pem`] and [`Identity::certificate_pem`] in files only the owner can
//! read, and load it with [`Identity::from_pem`].
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use rustls::sign::CertifiedKey;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::Error;

/// Hexadecimal digits of a client identifier from [`new_client_id`].
pub const CLIENT_ID_DIGITS: usize = 16;

/// A client certificate issued by a SHIELD, with its private key.
pub struct Identity {
    key: PrivatePkcs8KeyDer<'static>,
    certificate: CertificateDer<'static>,
}

impl Clone for Identity {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone_key(),
            certificate: self.certificate.clone(),
        }
    }
}

impl std::fmt::Debug for Identity {
    /// Never prints the key or the certificate (design D10).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Identity { .. }")
    }
}

impl Identity {
    /// An identity from the PKCS#8 DER private key and the X.509 DER certificate, as the pairing
    /// result holds them.
    ///
    /// # Errors
    ///
    /// [`Error::Identity`] if the key cannot be read or does not belong to the certificate.
    pub fn from_der(private_key: Vec<u8>, certificate: Vec<u8>) -> Result<Self, Error> {
        Self::checked(
            PrivatePkcs8KeyDer::from(private_key),
            CertificateDer::from(certificate),
        )
    }

    /// An identity from PEM: the key as `PRIVATE KEY` (PKCS#8), the certificate as
    /// `CERTIFICATE`, as [`Identity::private_key_pem`] and [`Identity::certificate_pem`] write
    /// them.
    ///
    /// # Errors
    ///
    /// [`Error::Identity`] if either cannot be read, or the key does not belong to the
    /// certificate.
    pub fn from_pem(private_key_pem: &str, certificate_pem: &str) -> Result<Self, Error> {
        // The reason is left out: it is not needed, and nothing of the key reaches an error.
        let key = PrivatePkcs8KeyDer::from_pem_slice(private_key_pem.as_bytes())
            .map_err(|_| Error::Identity("no PKCS#8 private key in the PEM".into()))?;
        let certificate = CertificateDer::from_pem_slice(certificate_pem.as_bytes())
            .map_err(|_| Error::Identity("no certificate in the PEM".into()))?;
        Self::checked(key, certificate)
    }

    fn checked(
        key: PrivatePkcs8KeyDer<'static>,
        certificate: CertificateDer<'static>,
    ) -> Result<Self, Error> {
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        CertifiedKey::from_der(
            vec![certificate.clone()],
            PrivateKeyDer::Pkcs8(key.clone_key()),
            &provider,
        )
        .map_err(|e| Error::Identity(format!("the key and certificate cannot be used: {e}")))?;
        Ok(Self { key, certificate })
    }

    /// The private key as PEM (`PRIVATE KEY`, PKCS#8). Secret.
    #[must_use]
    pub fn private_key_pem(&self) -> String {
        pem("PRIVATE KEY", self.key.secret_pkcs8_der())
    }

    /// The certificate as PEM (`CERTIFICATE`).
    #[must_use]
    pub fn certificate_pem(&self) -> String {
        pem("CERTIFICATE", &self.certificate)
    }

    /// The certificate as DER.
    #[must_use]
    pub fn certificate(&self) -> &CertificateDer<'static> {
        &self.certificate
    }

    /// The key for TLS.
    pub(crate) fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone_key())
    }
}

/// A new random client identifier: 16 hexadecimal digits.
///
/// The SHIELD stores the certificate it issues under this identifier, and a new pairing under
/// the same identifier replaces the earlier certificate. Create one per client installation,
/// store it, and use it for every pairing of that installation.
///
/// # Errors
///
/// [`Error::Identity`] if the system has no random numbers.
pub fn new_client_id() -> Result<String, Error> {
    let mut bytes = [0u8; CLIENT_ID_DIGITS / 2];
    rustls::crypto::aws_lc_rs::default_provider()
        .secure_random
        .fill(&mut bytes)
        .map_err(|_| Error::Identity("no random numbers for a client identifier".into()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// `der` as PEM with the `label`, in lines of 64 characters.
fn pem(label: &str, der: &[u8]) -> String {
    let encoded = base64(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in encoded.as_bytes().chunks(64) {
        // Only ASCII from `base64`.
        out.push_str(&String::from_utf8_lossy(line));
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

/// Standard base64 with padding. The character of each value is computed without a table
/// lookup or a branch that depends on it, since it encodes a private key too.
fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let values = [
            b[0] >> 2,
            ((b[0] & 0x03) << 4) | (b[1] >> 4),
            ((b[1] & 0x0f) << 2) | (b[2] >> 6),
            b[2] & 0x3f,
        ];
        for (i, value) in values.into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(base64_char(value)));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The base64 character of a value below 64: `A`–`Z`, `a`–`z`, `0`–`9`, `+`, `/`.
fn base64_char(value: u8) -> u8 {
    let v = i16::from(value);
    let mut c = v + i16::from(b'A');
    // Each step applies from its threshold on: an arithmetic shift of a negative difference
    // gives all ones.
    c += ((25 - v) >> 8) & 6;
    c -= ((51 - v) >> 8) & 75;
    c -= ((61 - v) >> 8) & 15;
    c += ((62 - v) >> 8) & 3;
    // In 43..=122 for every value below 64.
    u8::try_from(c).unwrap_or(b'=')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_has_the_standard_alphabet_and_padding() {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for (value, expected) in alphabet.iter().enumerate() {
            assert_eq!(
                base64_char(u8::try_from(value).expect("below 64")),
                *expected,
                "{value}"
            );
        }
        let cases: [(&[u8], &str); 5] = [
            (b"", ""),
            (b"M", "TQ=="),
            (b"Ma", "TWE="),
            (b"Man", "TWFu"),
            (b"Many hands", "TWFueSBoYW5kcw=="),
        ];
        for (data, expected) in cases {
            assert_eq!(base64(data), expected);
        }
    }

    #[test]
    fn pem_is_read_back_by_the_pem_reader() {
        let data: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
        let text = pem("CERTIFICATE", &data);
        assert!(text.starts_with("-----BEGIN CERTIFICATE-----\n"));
        assert!(text.lines().all(|line| line.len() <= 64));
        let back = CertificateDer::from_pem_slice(text.as_bytes()).expect("PEM");
        assert_eq!(back.as_ref(), data.as_slice());
    }

    #[test]
    fn a_client_id_is_16_hexadecimal_digits_and_new_each_time() {
        let first = new_client_id().expect("random");
        let second = new_client_id().expect("random");
        assert_eq!(first.len(), CLIENT_ID_DIGITS);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()), "{first}");
        assert_ne!(first, second);
    }

    #[test]
    fn invalid_der_is_refused_without_its_content() {
        let error = Identity::from_der(vec![1, 2, 3], vec![4, 5, 6]).expect_err("invalid");
        assert!(matches!(error, Error::Identity(_)), "{error:?}");
        let error = Identity::from_pem("no key", "no certificate").expect_err("invalid");
        assert!(matches!(error, Error::Identity(_)), "{error:?}");
    }
}

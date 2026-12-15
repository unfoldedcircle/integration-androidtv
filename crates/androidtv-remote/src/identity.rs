//! The client identity: a self-signed certificate with an RSA key.
//!
//! A TV trusts exactly the certificate it was paired with. The identity therefore has to be kept
//! for as long as the pairing is to last.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, KeyPair, PKCS_RSA_SHA256,
    RsaKeySize, SanType, SerialNumber,
};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use time::{Duration, OffsetDateTime};
use x509_parser::prelude::{FromDer, X509Certificate};

use crate::Error;
use crate::device_cert::{RsaPublicKey, rsa_public_key};

/// Size of a generated key. Android TV pairing is built on RSA; 2048 bits is what the reference
/// clients use and what TVs are known to accept.
const KEY_SIZE: RsaKeySize = RsaKeySize::_2048;
/// Validity of a generated certificate.
const VALIDITY: Duration = Duration::days(10 * 365);
/// Serial number of a generated certificate, as the reference clients use.
const SERIAL: u64 = 1000;

/// A client certificate with its private key.
pub struct Identity {
    certificate: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
    public_key: RsaPublicKey,
}

impl std::fmt::Debug for Identity {
    /// Never prints the private key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("public_key_bits", &self.public_key.bits())
            .finish_non_exhaustive()
    }
}

/// A newly generated identity in the form it is stored in.
pub struct GeneratedIdentity {
    /// The identity, ready to use.
    pub identity: Identity,
    /// The certificate as PEM.
    pub certificate_pem: String,
    /// The private key as unencrypted PKCS#8 PEM. Secret.
    pub key_pem: String,
}

impl Identity {
    /// Generates a new identity. `client_name` is what the TV shows while pairing.
    ///
    /// Generating an RSA key takes from a fraction of a second up to several seconds on a small
    /// CPU. Call it from `tokio::task::spawn_blocking` in asynchronous code.
    ///
    /// # Errors
    ///
    /// [`Error::Identity`] if `client_name` cannot be used in a certificate or the key cannot be
    /// generated.
    pub fn generate(client_name: &str) -> Result<GeneratedIdentity, Error> {
        let invalid =
            |what: &str, e: &dyn std::fmt::Display| Error::Identity(format!("{what}: {e}"));

        let signing_key = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, KEY_SIZE)
            .map_err(|e| invalid("key generation failed", &e))?;
        let key_pem = signing_key.serialize_pem();
        let key_der = signing_key.serialize_der();

        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, client_name);
        params.distinguished_name = name;
        params.subject_alt_names =
            vec![SanType::DnsName(client_name.try_into().map_err(|e| {
                invalid("client name cannot be a certificate name", &e)
            })?)];
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.serial_number = Some(SerialNumber::from(SERIAL));
        let now = OffsetDateTime::now_utc();
        params.not_before = now;
        params.not_after = now + VALIDITY;

        let certificate = params
            .self_signed(&signing_key)
            .map_err(|e| invalid("certificate cannot be created", &e))?;
        let certificate_pem = certificate.pem();

        let identity = Self::new(
            certificate.der().clone(),
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der)),
        )?;
        Ok(GeneratedIdentity {
            identity,
            certificate_pem,
            key_pem,
        })
    }

    /// Loads an identity from PEM, as written by [`Identity::generate`] or by the Python driver.
    ///
    /// The key may be PKCS#8 (`BEGIN PRIVATE KEY`) or PKCS#1 (`BEGIN RSA PRIVATE KEY`).
    ///
    /// # Errors
    ///
    /// [`Error::Identity`] if either part cannot be read or the certificate has no RSA key.
    pub fn from_pem(certificate_pem: &[u8], key_pem: &[u8]) -> Result<Self, Error> {
        let certificate = CertificateDer::from_pem_slice(certificate_pem)
            .map_err(|e| Error::Identity(format!("certificate cannot be read: {e}")))?;
        let key = PrivateKeyDer::from_pem_slice(key_pem)
            .map_err(|e| Error::Identity(format!("private key cannot be read: {e}")))?;
        Self::new(certificate, key)
    }

    fn new(
        certificate: CertificateDer<'static>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, Error> {
        let (_, parsed) = X509Certificate::from_der(certificate.as_ref())
            .map_err(|e| Error::Identity(format!("not an X.509 certificate: {e}")))?;
        let public_key = rsa_public_key(&parsed).map_err(|e| Error::Identity(e.to_string()))?;
        Ok(Self {
            certificate,
            key,
            public_key,
        })
    }

    /// The RSA key of the certificate, which is part of the pairing secret.
    #[must_use]
    pub fn public_key(&self) -> &RsaPublicKey {
        &self.public_key
    }

    pub(crate) fn certificate(&self) -> CertificateDer<'static> {
        self.certificate.clone()
    }

    pub(crate) fn key(&self) -> PrivateKeyDer<'static> {
        self.key.clone_key()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generated_identity_can_be_loaded_again() {
        let generated = Identity::generate("test-client").expect("generates");
        assert_eq!(generated.identity.public_key().bits(), 2048);
        assert_eq!(generated.identity.public_key().exponent, [1, 0, 1]);
        assert!(generated.key_pem.starts_with("-----BEGIN PRIVATE KEY-----"));

        let loaded = Identity::from_pem(
            generated.certificate_pem.as_bytes(),
            generated.key_pem.as_bytes(),
        )
        .expect("loads");
        assert_eq!(loaded.public_key(), generated.identity.public_key());
    }

    #[test]
    fn debug_does_not_print_the_key() {
        let generated = Identity::generate("test-client").expect("generates");
        let text = format!("{:?}", generated.identity);
        assert!(!text.contains("key:"), "{text}");
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(matches!(
            Identity::from_pem(b"nope", b"nope"),
            Err(Error::Identity(_))
        ));
    }

    #[test]
    fn a_client_name_that_is_no_dns_name_is_rejected() {
        assert!(matches!(
            Identity::generate("Fernseher \u{1F4FA}"),
            Err(Error::Identity(_))
        ));
    }
}

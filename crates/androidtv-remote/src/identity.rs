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
use rustls::InconsistentKeys;
use rustls::sign::CertifiedKey;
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

impl std::fmt::Debug for GeneratedIdentity {
    /// Never prints the private key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeneratedIdentity")
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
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
    /// [`Error::Identity`] if either part cannot be read, the certificate has no RSA key, or the
    /// key does not belong to the certificate.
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
        keys_match(&certificate, &key)?;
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

/// Checks that `key` is the private key of `certificate`: the public key derived from the private
/// key equals the one in the certificate.
///
/// A mismatch would otherwise only show in the TLS handshake, as a TV that refuses the identity,
/// and would mark the TV "needs pairing" for a fault of the stored files.
fn keys_match(
    certificate: &CertificateDer<'static>,
    key: &PrivateKeyDer<'static>,
) -> Result<(), Error> {
    // The provider is passed explicitly, as everywhere in this crate (ADR 0006).
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let signing_key = provider
        .key_provider
        .load_private_key(key.clone_key())
        .map_err(|e| Error::Identity(format!("private key cannot be used: {e}")))?;
    match CertifiedKey::new(vec![certificate.clone()], signing_key).keys_match() {
        Ok(()) => Ok(()),
        Err(rustls::Error::InconsistentKeys(InconsistentKeys::KeyMismatch)) => Err(
            Error::Identity("the private key does not belong to the certificate".to_owned()),
        ),
        Err(e) => Err(Error::Identity(format!(
            "the private key cannot be checked against the certificate: {e}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use rustls::SignatureAlgorithm;
    use rustls::SignatureScheme;
    use x509_parser::extensions::GeneralName;

    use super::*;

    /// The client name the parent's tests use.
    const CLIENT: &str = "client";

    fn der(certificate_pem: &str) -> CertificateDer<'static> {
        CertificateDer::from_pem_slice(certificate_pem.as_bytes()).expect("PEM")
    }

    fn parse<'a>(der: &'a CertificateDer<'_>) -> X509Certificate<'a> {
        X509Certificate::from_der(der).expect("X.509").1
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_certificate_generator.py::test_certificate_matches_the_hostname
    #[test]
    fn certificate_matches_the_hostname() {
        let generated = Identity::generate(CLIENT).expect("generates");
        let der = der(&generated.certificate_pem);
        let cert = parse(&der);

        let common_names: Vec<&str> = cert
            .subject()
            .iter_common_name()
            .map(|cn| cn.as_str().expect("text"))
            .collect();
        assert_eq!(common_names, [CLIENT]);
        let san = cert
            .subject_alternative_name()
            .expect("a valid extension")
            .expect("a subject alternative name");
        let dns_names: Vec<&str> = san
            .value
            .general_names
            .iter()
            .filter_map(|name| match name {
                GeneralName::DNSName(dns) => Some(*dns),
                _ => None,
            })
            .collect();
        assert_eq!(dns_names, [CLIENT]);
        assert_eq!(cert.issuer(), cert.subject());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_certificate_generator.py::test_key_is_a_usable_rsa_2048_key
    #[test]
    fn key_is_a_usable_rsa_2048_key() {
        let generated = Identity::generate(CLIENT).expect("generates");
        // Unencrypted PKCS#8.
        assert!(
            generated
                .key_pem
                .starts_with("-----BEGIN PRIVATE KEY-----\n")
        );
        let key = PrivateKeyDer::from_pem_slice(generated.key_pem.as_bytes()).expect("PEM");
        let signing_key =
            rustls::crypto::aws_lc_rs::sign::any_supported_type(&key).expect("usable");

        assert_eq!(signing_key.algorithm(), SignatureAlgorithm::RSA);
        let signer = signing_key
            .choose_scheme(&[SignatureScheme::RSA_PKCS1_SHA256])
            .expect("signs with RSA and SHA-256");
        assert!(!signer.sign(b"pairing").expect("signs").is_empty());

        let der = der(&generated.certificate_pem);
        let cert = parse(&der);
        let key_spki = signing_key.public_key().expect("a public key");
        assert_eq!(
            key_spki.as_ref(),
            cert.public_key().raw,
            "key and certificate match"
        );
        assert_eq!(rsa_public_key(&cert).expect("RSA").bits(), 2048);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_certificate_generator.py::test_certificate_is_valid_for_about_ten_years
    #[test]
    fn certificate_is_valid_for_about_ten_years() {
        let generated = Identity::generate(CLIENT).expect("generates");
        let der = der(&generated.certificate_pem);
        let cert = parse(&der);
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let validity = cert.validity();

        assert!(validity.not_before.timestamp() <= now);
        assert!(now <= validity.not_after.timestamp());
        let remaining = Duration::seconds(validity.not_after.timestamp() - now);
        assert!(remaining > Duration::days(10 * 365 - 1), "{remaining}");
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_certificate_generator.py::test_modulus_hex_has_an_even_number_of_digits
    ///
    /// The parent checks for 512 hex digits; the pairing secret is built from the modulus bytes,
    /// so here the modulus has 256 bytes without a leading zero.
    #[test]
    fn modulus_has_256_bytes() {
        let generated = Identity::generate(CLIENT).expect("generates");
        let modulus = &generated.identity.public_key().modulus;

        assert_eq!(modulus.len(), 256);
        assert_ne!(modulus[0], 0);
        let der = der(&generated.certificate_pem);
        let from_certificate = rsa_public_key(&parse(&der)).expect("RSA");
        assert_eq!(&from_certificate.modulus, modulus);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_certificate_generator.py::test_each_call_generates_a_new_key
    #[test]
    fn each_call_generates_a_new_key() {
        let first = Identity::generate(CLIENT).expect("generates");
        let second = Identity::generate(CLIENT).expect("generates");

        assert_ne!(first.certificate_pem, second.certificate_pem);
        assert_ne!(first.key_pem, second.key_pem);
        assert_ne!(first.identity.public_key(), second.identity.public_key());
    }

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
        // Any line of the PEM body would give the key away, the first one included.
        let key_line = generated
            .key_pem
            .lines()
            .nth(1)
            .expect("the PEM has a body");

        for text in [
            format!("{:?}", generated.identity),
            format!("{generated:?}"),
            format!("{generated:#?}"),
        ] {
            assert!(!text.contains("key:"), "{text}");
            assert!(!text.contains("key_pem"), "{text}");
            assert!(!text.contains("PRIVATE KEY"), "{text}");
            assert!(!text.contains(key_line), "{text}");
        }
    }

    #[test]
    fn a_key_of_another_certificate_is_rejected() {
        let first = Identity::generate(CLIENT).expect("generates");
        let second = Identity::generate(CLIENT).expect("generates");
        let error = Identity::from_pem(first.certificate_pem.as_bytes(), second.key_pem.as_bytes())
            .expect_err("the key belongs to another certificate");
        let text = error.to_string();
        assert!(matches!(error, Error::Identity(_)), "{error:?}");
        assert!(
            text.contains("does not belong to the certificate"),
            "{text}"
        );
        let key_line = second.key_pem.lines().nth(1).expect("the PEM has a body");
        assert!(!text.contains(key_line), "{text}");
    }

    #[test]
    fn the_identity_of_the_python_driver_with_a_pkcs1_key_loads() {
        let certificate = include_str!("../tests/data/python_driver_cert.pem");
        let key = include_str!("../tests/data/python_driver_key.pem");
        assert!(key.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
        Identity::from_pem(certificate.as_bytes(), key.as_bytes()).expect("loads");
    }

    #[test]
    fn a_python_certificate_with_a_generated_key_is_rejected() {
        let certificate = include_str!("../tests/data/python_driver_cert.pem");
        let other = Identity::generate(CLIENT).expect("generates");
        assert!(matches!(
            Identity::from_pem(certificate.as_bytes(), other.key_pem.as_bytes()),
            Err(Error::Identity(text)) if text.contains("does not belong")
        ));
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

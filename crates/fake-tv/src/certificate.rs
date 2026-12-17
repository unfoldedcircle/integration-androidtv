//! The TV's certificate and its TLS server configuration: which client certificates it takes and
//! with which alert it refuses the others.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::{Arc, Mutex, PoisonError};

use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_RSA_SHA256, RsaKeySize};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    AlertDescription, CertificateError, DigitallySignedStruct, DistinguishedName as TlsName,
    OtherError, ServerConfig, SignatureScheme,
};

/// Device name in the certificate of [`TvCertificate::default`].
pub const DEFAULT_NAME: &str = "Fake TV";
/// MAC address in the certificate of [`TvCertificate::default`].
pub const DEFAULT_MAC: &str = "AA:BB:CC:DD:EE:FF";

/// A TV's self-signed certificate with an RSA key, its device name and MAC address in the common
/// name as an NVIDIA SHIELD writes them: `atvremote/darcy/darcy/<name>/<mac>`.
pub struct TvCertificate {
    der: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
    name: String,
    mac: String,
}

impl std::fmt::Debug for TvCertificate {
    /// Without the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TvCertificate")
            .field("name", &self.name)
            .field("mac", &self.mac)
            .finish_non_exhaustive()
    }
}

impl TvCertificate {
    /// Generates a certificate for the device `name` with the MAC address `mac`, written as the
    /// TV writes it (`AA:BB:CC:DD:EE:FF`).
    ///
    /// # Panics
    ///
    /// If the key or the certificate cannot be generated, which does not happen with valid input.
    #[must_use]
    pub fn generate(name: &str, mac: &str) -> Self {
        let key = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_2048).expect("RSA key");
        let mut params = CertificateParams::default();
        let mut subject = DistinguishedName::new();
        subject.push(
            DnType::CommonName,
            format!("atvremote/darcy/darcy/{name}/{mac}"),
        );
        params.distinguished_name = subject;
        let der = params.self_signed(&key).expect("certificate").der().clone();
        Self {
            der,
            key: PrivatePkcs8KeyDer::from(key.serialize_der()),
            name: name.to_owned(),
            mac: mac.to_owned(),
        }
    }

    /// The certificate as the TV presents it in the handshake.
    #[must_use]
    pub fn der(&self) -> &CertificateDer<'static> {
        &self.der
    }

    /// The device name in the certificate.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The MAC address in the certificate.
    #[must_use]
    pub fn mac(&self) -> &str {
        &self.mac
    }

    /// A TLS server configuration presenting this certificate, which accepts every client
    /// certificate while `rejection` holds `None` and refuses it with that alert otherwise,
    /// unless the certificate is one of `paired` (its DER). The values are read at every
    /// handshake, so they can change while the TV runs.
    pub(crate) fn server_config(
        &self,
        rejection: Arc<Mutex<Option<Rejection>>>,
        paired: Arc<Mutex<Vec<Vec<u8>>>>,
        on_reject: Box<dyn Fn() + Send + Sync>,
    ) -> ServerConfig {
        let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let verifier = AnyClient {
            algorithms: provider.signature_verification_algorithms,
            rejection,
            paired,
            on_reject,
        };
        ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("protocol versions")
            .with_client_cert_verifier(Arc::new(verifier))
            .with_single_cert(
                vec![self.der.clone()],
                PrivateKeyDer::Pkcs8(self.key.clone_key()),
            )
            .expect("server configuration")
    }

    /// A TLS server configuration presenting this certificate that asks for no client
    /// certificate, as the Google Cast port of a TV does.
    pub(crate) fn cast_server_config(&self) -> ServerConfig {
        let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("protocol versions")
            .with_no_client_auth()
            .with_single_cert(
                vec![self.der.clone()],
                PrivateKeyDer::Pkcs8(self.key.clone_key()),
            )
            .expect("server configuration")
    }
}

impl Default for TvCertificate {
    /// A certificate for [`DEFAULT_NAME`] with [`DEFAULT_MAC`].
    fn default() -> Self {
        Self::generate(DEFAULT_NAME, DEFAULT_MAC)
    }
}

/// The alert a TV refuses a client certificate with, as a TV that does not know the identity.
///
/// The TLS library sends the alert that belongs to its verification error; these are the alerts
/// a server can send for a refused client certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rejection {
    /// `bad_certificate`.
    BadCertificate,
    /// `certificate_expired`.
    CertificateExpired,
    /// `certificate_revoked`.
    CertificateRevoked,
    /// `certificate_unknown`.
    CertificateUnknown,
    /// `unknown_ca`.
    UnknownCa,
    /// `unsupported_certificate`.
    UnsupportedCertificate,
    /// `access_denied`.
    AccessDenied,
    /// `handshake_failure`.
    HandshakeFailure,
}

impl Rejection {
    /// Every rejection.
    pub const ALL: [Self; 8] = [
        Self::BadCertificate,
        Self::CertificateExpired,
        Self::CertificateRevoked,
        Self::CertificateUnknown,
        Self::UnknownCa,
        Self::UnsupportedCertificate,
        Self::AccessDenied,
        Self::HandshakeFailure,
    ];

    /// The alert the client receives.
    #[must_use]
    pub fn alert(self) -> AlertDescription {
        match self {
            Self::BadCertificate => AlertDescription::BadCertificate,
            Self::CertificateExpired => AlertDescription::CertificateExpired,
            Self::CertificateRevoked => AlertDescription::CertificateRevoked,
            Self::CertificateUnknown => AlertDescription::CertificateUnknown,
            Self::UnknownCa => AlertDescription::UnknownCA,
            Self::UnsupportedCertificate => AlertDescription::UnsupportedCertificate,
            Self::AccessDenied => AlertDescription::AccessDenied,
            Self::HandshakeFailure => AlertDescription::HandshakeFailure,
        }
    }

    /// The verification error the TLS library answers with [`Rejection::alert`].
    fn error(self) -> rustls::Error {
        let certificate = |error| rustls::Error::InvalidCertificate(error);
        match self {
            Self::BadCertificate => certificate(CertificateError::BadEncoding),
            Self::CertificateExpired => certificate(CertificateError::Expired),
            Self::CertificateRevoked => certificate(CertificateError::Revoked),
            Self::CertificateUnknown => certificate(CertificateError::Other(OtherError(Arc::new(
                std::io::Error::other("the TV does not know the client"),
            )))),
            Self::UnknownCa => certificate(CertificateError::UnknownIssuer),
            Self::UnsupportedCertificate => certificate(CertificateError::InvalidPurpose),
            Self::AccessDenied => certificate(CertificateError::ApplicationVerificationFailure),
            Self::HandshakeFailure => {
                rustls::Error::General("the TV does not know the client".into())
            }
        }
    }
}

/// Accepts every client certificate, as a TV does on its pairing port, unless a rejection is set.
struct AnyClient {
    algorithms: WebPkiSupportedAlgorithms,
    rejection: Arc<Mutex<Option<Rejection>>>,
    /// The client certificates paired with the TV, which are accepted also while `rejection`
    /// holds an alert.
    paired: Arc<Mutex<Vec<Vec<u8>>>>,
    /// Called for every refused client certificate.
    on_reject: Box<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for AnyClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnyClient")
            .field("rejection", &self.rejection)
            .finish_non_exhaustive()
    }
}

impl ClientCertVerifier for AnyClient {
    fn root_hint_subjects(&self) -> &[TlsName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        let rejection = *self
            .rejection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let paired = self
            .paired
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|der| der.as_slice() == end_entity.as_ref());
        match rejection {
            Some(_) if paired => Ok(ClientCertVerified::assertion()),
            Some(rejection) => {
                (self.on_reject)();
                Err(rejection.error())
            }
            None => Ok(ClientCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

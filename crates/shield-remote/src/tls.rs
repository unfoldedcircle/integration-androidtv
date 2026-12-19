//! The TLS connection to a SHIELD (design D5).
//!
//! The SHIELD presents a self-signed certificate, created at its first start and replaced by a
//! factory reset, so there is no chain to validate. The handshake signature is still verified,
//! which proves that the SHIELD holds the key of the certificate it presents, and the
//! certificate's SHA-256 [`Fingerprint`] is reported: an owner can store it at pairing and
//! compare it later. The SHIELD asks for a client certificate without requiring one; the client
//! presents the [`Identity`] the SHIELD issued, if it has one.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::{Error, Identity};

/// An established TLS connection with what was negotiated.
#[derive(Debug)]
pub struct Connection {
    /// The encrypted stream.
    pub stream: TlsStream<TcpStream>,
    /// What the handshake negotiated.
    pub info: TlsInfo,
}

/// The outcome of a TLS handshake with a SHIELD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsInfo {
    /// Negotiated protocol version, for example `TLSv1_3`.
    pub protocol: String,
    /// Negotiated cipher suite.
    pub cipher_suite: String,
    /// The SHA-256 fingerprint of the certificate the SHIELD presented.
    pub fingerprint: Fingerprint,
    /// Whether the client presented its identity.
    pub client_certificate: bool,
}

/// The SHA-256 fingerprint of a certificate. Shown and parsed as 64 lowercase hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// The fingerprint of a certificate in DER.
    #[must_use]
    pub fn of(certificate: &[u8]) -> Self {
        Self(Sha256::digest(certificate).into())
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

/// The error of a text that is not 64 hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a fingerprint is 64 hexadecimal digits")]
pub struct InvalidFingerprint;

impl FromStr for Fingerprint {
    type Err = InvalidFingerprint;

    /// Takes upper and lower case, and ignores colons between the bytes.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits: Vec<u8> = text.bytes().filter(|&b| b != b':').collect();
        if digits.len() != 64 {
            return Err(InvalidFingerprint);
        }
        let mut bytes = [0u8; 32];
        for (byte, pair) in bytes.iter_mut().zip(digits.chunks(2)) {
            let pair = std::str::from_utf8(pair).map_err(|_| InvalidFingerprint)?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| InvalidFingerprint)?;
        }
        Ok(Self(bytes))
    }
}

/// Accepts every server certificate, but verifies the handshake signature made with its key.
#[derive(Debug)]
struct AnyCertificate {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// The client configuration: `aws-lc-rs` passed explicitly and not installed for the process
/// (ADR 0006), TLS 1.2 and 1.3, any server certificate with the handshake signature verified,
/// and the identity as client certificate if there is one.
///
/// # Errors
///
/// [`Error::Identity`] if the identity cannot be used for TLS; [`Error::Tls`] if the provider
/// offers none of the protocol versions, which does not happen with `aws-lc-rs`.
pub fn client_config(identity: Option<&Identity>) -> Result<ClientConfig, Error> {
    let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = AnyCertificate {
        algorithms: provider.signature_verification_algorithms,
    };
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(Error::Tls)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier));
    match identity {
        Some(identity) => builder
            .with_client_auth_cert(vec![identity.certificate().clone()], identity.key())
            .map_err(|e| Error::Identity(format!("cannot be used for TLS: {e}"))),
        None => Ok(builder.with_no_client_auth()),
    }
}

/// Connects to `host:port` and performs the TLS handshake, presenting `identity` if given.
///
/// `timeout` covers the TCP connection and the handshake together.
///
/// # Errors
///
/// - [`Error::Timeout`] if the SHIELD does not answer in time.
/// - [`Error::Io`] if the TCP connection fails.
/// - [`Error::Tls`] if the handshake fails.
/// - [`Error::Identity`] if the identity cannot be used for TLS.
pub async fn connect(
    host: &str,
    port: u16,
    identity: Option<&Identity>,
    timeout: Duration,
) -> Result<Connection, Error> {
    let config = client_config(identity)?;
    let server_name = ServerName::try_from(host.to_owned()).map_err(|e| {
        Error::Io(Arc::new(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            e,
        )))
    })?;

    let handshake = async {
        let io = |e| Error::Io(Arc::new(e));
        let tcp = TcpStream::connect((host, port)).await.map_err(io)?;
        tcp.set_nodelay(true).map_err(io)?;
        TlsConnector::from(Arc::new(config))
            .connect(server_name, tcp)
            .await
            .map_err(Error::from_io)
    };
    let stream = tokio::time::timeout(timeout, handshake)
        .await
        .map_err(|_| Error::Timeout(timeout, "connecting"))??;

    let (_, session) = stream.get_ref();
    let certificate = session
        .peer_certificates()
        .and_then(<[_]>::first)
        .ok_or_else(|| Error::Protocol("the SHIELD presented no certificate".into()))?;
    let info = TlsInfo {
        protocol: session
            .protocol_version()
            .map(|v| format!("{v:?}"))
            .unwrap_or_default(),
        cipher_suite: session
            .negotiated_cipher_suite()
            .map(|s| format!("{:?}", s.suite()))
            .unwrap_or_default(),
        fingerprint: Fingerprint::of(certificate),
        client_certificate: identity.is_some(),
    };
    Ok(Connection { stream, info })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_shown_and_read_as_64_hexadecimal_digits() {
        let fingerprint = Fingerprint::of(b"certificate");
        let text = fingerprint.to_string();
        assert_eq!(text.len(), 64);
        assert_eq!(text.parse::<Fingerprint>(), Ok(fingerprint));
        let with_colons: String = text
            .to_uppercase()
            .as_bytes()
            .chunks(2)
            .map(|pair| String::from_utf8_lossy(pair).into_owned())
            .collect::<Vec<_>>()
            .join(":");
        assert_eq!(with_colons.parse::<Fingerprint>(), Ok(fingerprint));
        assert_eq!("abc".parse::<Fingerprint>(), Err(InvalidFingerprint));
        assert_eq!(
            "zz".repeat(32).parse::<Fingerprint>(),
            Err(InvalidFingerprint)
        );
    }

    #[test]
    fn a_configuration_without_an_identity_presents_no_certificate() {
        let config = client_config(None).expect("configuration");
        assert!(!config.client_auth_cert_resolver.has_certs());
    }
}

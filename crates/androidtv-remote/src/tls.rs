//! TLS connections to an Android TV.
//!
//! A TV presents a self-signed certificate, so there is no chain to validate: the pairing code
//! is what proves that the client talks to the TV the user stands in front of, and the TV
//! authenticates the client by its certificate. The handshake signature is still verified, which
//! proves that the TV holds the key of the certificate it presents.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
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

/// The outcome of a TLS handshake with a TV.
#[derive(Debug, Clone)]
pub struct TlsInfo {
    /// Negotiated protocol version, for example `TLSv1_3`.
    pub protocol: String,
    /// Negotiated cipher suite.
    pub cipher_suite: String,
    /// The certificate the TV presented.
    pub certificate: CertificateDer<'static>,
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

/// The configuration both kinds of connection share: the provider, the protocol versions and the
/// verifier that accepts any certificate but checks the handshake signature.
fn builder() -> Result<rustls::ConfigBuilder<ClientConfig, rustls::client::WantsClientCert>, Error>
{
    // The provider is passed explicitly: a library must not depend on, or install, the
    // process-wide default.
    let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = AnyCertificate {
        algorithms: provider.signature_verification_algorithms,
    };
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(Error::Tls)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier)))
}

fn client_config(identity: &Identity) -> Result<ClientConfig, Error> {
    builder()?
        .with_client_auth_cert(vec![identity.certificate()], identity.key())
        .map_err(|e| Error::Identity(format!("certificate and key cannot be used for TLS: {e}")))
}

/// The TLS configuration of this crate without a client certificate, for a client of another
/// service of the same TV, such as Google Cast on port 8009 (crate `google-cast`).
///
/// It is the configuration of [`connect`] in everything else: `aws-lc-rs` as provider, passed
/// explicitly and not installed for the process (ADR 0006); TLS 1.2 and 1.3; any server
/// certificate accepted, as TVs present self-signed ones, with the handshake signature verified.
///
/// # Errors
///
/// [`Error::Tls`] if the provider offers none of the protocol versions, which does not happen with
/// `aws-lc-rs`.
pub fn config_without_identity() -> Result<ClientConfig, Error> {
    Ok(builder()?.with_no_client_auth())
}

/// Connects to `host:port` and performs the TLS handshake with the client `identity`.
///
/// `timeout` covers the TCP connection and the handshake together.
///
/// # Errors
///
/// - [`Error::Timeout`] if the TV does not answer in time.
/// - [`Error::Io`] if the TCP connection fails.
/// - [`Error::Unauthorized`] if the TV rejects the client certificate during the handshake.
///   With TLS 1.3 a rejection only shows on the first read after the handshake.
/// - [`Error::Tls`] for every other handshake failure, for example when the TV offers no
///   protocol version or cipher suite this client supports.
pub async fn connect(
    host: &str,
    port: u16,
    identity: &Identity,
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
        .cloned()
        .ok_or_else(|| Error::DeviceCertificate("the TV presented no certificate".into()))?;
    let info = TlsInfo {
        protocol: session
            .protocol_version()
            .map(|v| format!("{v:?}"))
            .unwrap_or_default(),
        cipher_suite: session
            .negotiated_cipher_suite()
            .map(|s| format!("{:?}", s.suite()))
            .unwrap_or_default(),
        certificate,
    };
    Ok(Connection { stream, info })
}

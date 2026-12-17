//! The TLS configuration without a client certificate, for the Cast client (design D5 of the
//! change `cast-client`): a server that offers client authentication gets no certificate, and the
//! handshake with a self-signed server certificate succeeds over TLS 1.2 and TLS 1.3.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;

use rcgen::{CertificateParams, KeyPair};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

/// Asks for a client certificate but does not require one, so a sent certificate would show.
#[derive(Debug)]
struct OptionalClient {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for OptionalClient {
    fn offer_client_auth(&self) -> bool {
        true
    }
    fn client_auth_mandatory(&self) -> bool {
        false
    }
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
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

/// A server with a self-signed certificate that offers only `version`.
fn server(version: &'static rustls::SupportedProtocolVersion) -> TlsAcceptor {
    let key = KeyPair::generate().expect("key");
    let certificate = CertificateParams::new(vec!["receiver".to_owned()])
        .expect("params")
        .self_signed(&key)
        .expect("certificate")
        .der()
        .clone();
    let provider: Arc<CryptoProvider> = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = OptionalClient {
        algorithms: provider.signature_verification_algorithms,
    };
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[version])
        .expect("version")
        .with_client_cert_verifier(Arc::new(verifier))
        .with_single_cert(
            vec![certificate],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .expect("server config");
    TlsAcceptor::from(Arc::new(config))
}

async fn handshake(version: &'static rustls::SupportedProtocolVersion) {
    let acceptor = server(version);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let serve = async {
        let (tcp, _) = listener.accept().await.expect("accept");
        let mut stream = acceptor.accept(tcp).await.expect("server handshake");
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).await.expect("read");
        let (_, session) = stream.get_ref();
        assert!(
            session.peer_certificates().is_none(),
            "the client sent a certificate"
        );
        byte[0]
    };
    let connect = async {
        let config = androidtv_remote::tls::config_without_identity().expect("config");
        let tcp = TcpStream::connect(address).await.expect("connect");
        let mut stream = TlsConnector::from(Arc::new(config))
            .connect(ServerName::IpAddress(address.ip().into()), tcp)
            .await
            .expect("client handshake");
        stream.write_all(&[7]).await.expect("write");
        stream.flush().await.expect("flush");
        let (_, session) = stream.get_ref();
        session.protocol_version()
    };
    let (byte, negotiated) = tokio::join!(serve, connect);
    assert_eq!(byte, 7);
    assert_eq!(negotiated, Some(version.version));
}

#[tokio::test]
async fn tls_1_3_without_a_client_certificate() {
    handshake(&rustls::version::TLS13).await;
}

#[tokio::test]
async fn tls_1_2_without_a_client_certificate() {
    handshake(&rustls::version::TLS12).await;
}

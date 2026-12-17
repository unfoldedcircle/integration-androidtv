//! A TV port the test drives step by step.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::{Arc, Mutex};

use rustls::pki_types::CertificateDer;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::{Rejection, TvCertificate};

/// One TLS port of a TV on the loopback interface. The test accepts each connection and plays
/// the TV's side itself, for example over a [`Wire`](crate::Wire).
pub struct FakeTv {
    listener: TcpListener,
    acceptor: TlsAcceptor,
    certificate: TvCertificate,
}

impl std::fmt::Debug for FakeTv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeTv")
            .field("listener", &self.listener)
            .field("certificate", &self.certificate)
            .finish_non_exhaustive()
    }
}

impl FakeTv {
    /// A TV with the default certificate that accepts every client certificate.
    pub async fn start() -> Self {
        Self::start_with(TvCertificate::default(), None).await
    }

    /// A TV that refuses every client certificate with the `unknown_ca` alert.
    pub async fn start_rejecting() -> Self {
        Self::start_with(TvCertificate::default(), Some(Rejection::UnknownCa)).await
    }

    /// A TV with `certificate` that accepts every client certificate, or refuses each with the
    /// alert of `rejection`.
    ///
    /// # Panics
    ///
    /// If no loopback port can be bound.
    pub async fn start_with(certificate: TvCertificate, rejection: Option<Rejection>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        Self::on(listener, certificate, rejection)
    }

    /// A TV whose connections take only a few kilobytes before the client's writes stall.
    ///
    /// # Panics
    ///
    /// If no loopback port can be bound.
    pub async fn start_with_small_buffers() -> Self {
        let socket = tokio::net::TcpSocket::new_v4().expect("socket");
        socket.set_recv_buffer_size(4096).expect("buffer size");
        socket
            .bind("127.0.0.1:0".parse().expect("address"))
            .expect("bind");
        let listener = socket.listen(1).expect("listen");
        Self::on(listener, TvCertificate::default(), None)
    }

    fn on(listener: TcpListener, certificate: TvCertificate, rejection: Option<Rejection>) -> Self {
        let config = certificate.server_config(
            Arc::new(Mutex::new(rejection)),
            Arc::default(),
            Box::new(|| {}),
        );
        Self {
            listener,
            acceptor: TlsAcceptor::from(Arc::new(config)),
            certificate,
        }
    }

    /// The port the TV listens on, at `127.0.0.1`.
    ///
    /// # Panics
    ///
    /// If the listener has no local address, which does not happen.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.listener.local_addr().expect("address").port()
    }

    /// The certificate the TV presents.
    #[must_use]
    pub fn certificate(&self) -> &CertificateDer<'static> {
        self.certificate.der()
    }

    /// Accepts one connection and runs the handshake; its result, for a TV that may refuse it.
    ///
    /// # Errors
    ///
    /// The error of the handshake, among them the refusal of the client certificate.
    ///
    /// # Panics
    ///
    /// If accepting the TCP connection fails.
    pub async fn accept_any(&self) -> Result<TlsStream<TcpStream>, std::io::Error> {
        let (tcp, _) = self.listener.accept().await.expect("accept");
        self.acceptor.accept(tcp).await
    }

    /// Accepts one connection and runs the handshake.
    ///
    /// # Panics
    ///
    /// If accepting or the handshake fails.
    pub async fn accept(&self) -> TlsStream<TcpStream> {
        self.accept_any().await.expect("TLS handshake")
    }
}

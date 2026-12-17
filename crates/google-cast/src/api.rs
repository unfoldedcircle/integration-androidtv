//! What the driver depends on (design D13, ADR 0004 item 1): a connector that opens a session,
//! and the session with its state and commands.
//!
//! The device task of the driver is generic over [`CastConnector`], so its tests use a fake
//! connector and no trait object is needed. A later swap to another crate implements these two
//! traits in an adapter.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::future::Future;
use std::net::IpAddr;
use std::sync::Arc;

use rustls::ClientConfig;
use tokio::sync::watch;

pub use crate::client::Client;
pub use crate::core::{CastState, Media, Options};
pub use crate::status::{
    App, ControlType, MediaStatus, Metadata, MetadataType, PlayerState, ReceiverStatus, Volume,
};
pub use crate::{Error, ErrorKind};

/// Opens Cast sessions.
pub trait CastConnector: Send + Sync + 'static {
    /// The session it opens.
    type Session: CastSession;

    /// Connects to the Cast receiver at `address` and returns when it has sent its first status.
    fn connect(&self, address: IpAddr)
    -> impl Future<Output = Result<Self::Session, Error>> + Send;
}

/// One open Cast session: one connection, which does not reconnect (ADR 0003).
pub trait CastSession: Send + Sync + 'static {
    /// The receiver and media status, as the latest snapshot.
    fn state(&self) -> watch::Receiver<CastState>;
    /// Seeks the followed app to `position` seconds; the playback state stays as it is.
    fn seek(&self, position: f64) -> impl Future<Output = Result<(), Error>> + Send;
    /// Sets the volume of the receiver to `level`, from 0 to 1.
    fn set_volume(&self, level: f64) -> impl Future<Output = Result<(), Error>> + Send;
    /// Mutes or unmutes the receiver.
    fn set_muted(&self, muted: bool) -> impl Future<Output = Result<(), Error>> + Send;
    /// Asks the receiver and the followed app for their status again.
    fn refresh(&self) -> impl Future<Output = Result<(), Error>> + Send;
    /// Waits until the session has ended, and returns why.
    fn closed(&self) -> impl Future<Output = Error> + Send;
    /// Closes the session.
    fn close(self) -> impl Future<Output = ()> + Send;
}

/// The connector of the real client: TLS with the caller's configuration (design D5).
#[derive(Debug, Clone)]
pub struct TlsConnector {
    /// The TLS configuration; the driver passes
    /// `androidtv_remote::tls::config_without_identity()`.
    pub tls: Arc<ClientConfig>,
    /// The port of the Cast channel, [`crate::PORT`] normally.
    pub port: u16,
    /// How the client connects.
    pub options: Options,
}

impl TlsConnector {
    /// A connector to the Cast port with the default options.
    #[must_use]
    pub fn new(tls: Arc<ClientConfig>) -> Self {
        Self {
            tls,
            port: crate::PORT,
            options: Options::default(),
        }
    }
}

impl CastConnector for TlsConnector {
    type Session = Client;

    fn connect(&self, address: IpAddr) -> impl Future<Output = Result<Client, Error>> + Send {
        Client::connect(address, self.port, self.tls.clone(), self.options.clone())
    }
}

impl CastSession for Client {
    fn state(&self) -> watch::Receiver<CastState> {
        Client::state(self)
    }
    fn seek(&self, position: f64) -> impl Future<Output = Result<(), Error>> + Send {
        Client::seek(self, position)
    }
    fn set_volume(&self, level: f64) -> impl Future<Output = Result<(), Error>> + Send {
        Client::set_volume(self, level)
    }
    fn set_muted(&self, muted: bool) -> impl Future<Output = Result<(), Error>> + Send {
        Client::set_muted(self, muted)
    }
    fn refresh(&self) -> impl Future<Output = Result<(), Error>> + Send {
        Client::refresh(self)
    }
    fn closed(&self) -> impl Future<Output = Error> + Send {
        Client::closed(self)
    }
    fn close(self) -> impl Future<Output = ()> + Send {
        Client::close(self)
    }
}

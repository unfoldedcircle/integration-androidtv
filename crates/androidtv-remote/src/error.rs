//! Errors of the protocol client.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use rustls::AlertDescription;

/// What can go wrong when talking to an Android TV.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The TCP connection could not be established or broke.
    #[error("connection failed: {0}")]
    Io(#[source] std::io::Error),

    /// The TLS handshake failed for a reason other than the TV rejecting the identity.
    #[error("TLS failed: {0}")]
    Tls(#[source] rustls::Error),

    /// The TV rejected the client identity with a TLS alert: it has to be paired (again).
    #[error("the TV does not accept the client certificate (TLS alert {0:?}); pairing is required")]
    Unauthorized(AlertDescription),

    /// The TV did not answer in time.
    #[error("no answer from the TV within {0:?} while {1}")]
    Timeout(Duration, &'static str),

    /// The TV closed the connection.
    #[error("the TV closed the connection")]
    ConnectionClosed,

    /// No message was exchanged for too long; the connection is considered dead.
    #[error("no message from the TV for {0:?}")]
    Idle(Duration),

    /// The TV sent something the protocol does not allow at this point.
    #[error("protocol error: {0}")]
    Protocol(String),

    /// The TV answered a pairing message with an error status.
    #[error("the TV rejected pairing with status {0}")]
    PairingRejected(i32),

    /// The pairing code is not six hexadecimal characters, or does not belong to this pairing.
    #[error("invalid pairing code: {0}")]
    InvalidCode(&'static str),

    /// The client certificate or key cannot be used.
    #[error("invalid identity: {0}")]
    Identity(String),

    /// The certificate of the TV cannot be read.
    #[error("unexpected TV certificate: {0}")]
    DeviceCertificate(String),

    /// A key code name or number the protocol does not know.
    #[error("unknown key code: {0}")]
    UnknownKeyCode(String),
}

impl Error {
    /// Maps an I/O error of a TLS stream to the error it stands for.
    ///
    /// rustls reports its own errors, including alerts sent by the TV, wrapped in an
    /// [`std::io::Error`].
    pub(crate) fn from_io(err: std::io::Error) -> Self {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            return Self::ConnectionClosed;
        }
        match err.downcast::<rustls::Error>() {
            Ok(tls) => Self::from_tls(tls),
            Err(err) => Self::Io(err),
        }
    }

    pub(crate) fn from_tls(err: rustls::Error) -> Self {
        match err {
            rustls::Error::AlertReceived(alert) if is_identity_rejection(alert) => {
                Self::Unauthorized(alert)
            }
            other => Self::Tls(other),
        }
    }
}

/// Lets the error be used by the codec; an I/O error of a TLS stream may carry a TLS error.
impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::from_io(err)
    }
}

/// Alerts with which a TLS server refuses a client certificate.
fn is_identity_rejection(alert: AlertDescription) -> bool {
    matches!(
        alert,
        AlertDescription::BadCertificate
            | AlertDescription::UnsupportedCertificate
            | AlertDescription::CertificateRevoked
            | AlertDescription::CertificateExpired
            | AlertDescription::CertificateUnknown
            | AlertDescription::UnknownCA
            | AlertDescription::AccessDenied
            | AlertDescription::CertificateRequired
    )
}

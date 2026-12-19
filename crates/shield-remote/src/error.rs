//! Errors of the SHIELD client, classified by what the owner of the connection does with them
//! (design D9).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// What can go wrong when talking to a SHIELD.
///
/// The same type is the reason a connection ended. It is `Clone`, so that
/// [`Client::closed`](crate::Client::closed) can hand the reason out on every call; the I/O error
/// is shared for that. No variant carries a pairing code, a client identifier, a key or a
/// certificate (design D10).
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The TCP connection could not be established or broke.
    #[error("connection failed: {0}")]
    Io(#[source] Arc<std::io::Error>),

    /// The TLS handshake failed.
    #[error("TLS failed: {0}")]
    Tls(#[source] rustls::Error),

    /// Connecting, the TLS handshake or the answer to the greeting took too long.
    #[error("no answer from the SHIELD within {0:?} while {1}")]
    Timeout(Duration, &'static str),

    /// The SHIELD closed the connection before it answered the greeting.
    #[error("the SHIELD closed the connection")]
    ConnectionClosed,

    /// The client greeted with an identity and the SHIELD answered with the access level "none":
    /// it does not know the identity any more (a factory reset, a new pairing under the same
    /// client identifier, an unpair). Pair again.
    #[error("the SHIELD does not know the client identity; pairing is required")]
    NotPaired,

    /// A connection that had been established ended; the error inside says why.
    #[error("the connection to the SHIELD was lost: {0}")]
    Lost(Box<Error>),

    /// Nothing was received for too long; the connection is considered dead.
    #[error("nothing received from the SHIELD for {0:?}")]
    Idle(Duration),

    /// The SHIELD did not take a write within the limit; the connection is considered dead.
    #[error("the SHIELD did not take a write within {0:?}")]
    WriteStalled(Duration),

    /// The SHIELD sent something that cannot be split into messages or breaks the sequence.
    #[error("protocol error: {0}")]
    Protocol(String),

    /// The request needs a full access level, and the connection does not have it: pair first.
    /// Nothing was sent; the SHIELD would close the connection.
    #[error("the connection is not authorised for this request; pair first")]
    NotAuthorized,

    /// The SHIELD does not offer the service the request needs. Nothing was sent; the SHIELD
    /// would close the connection.
    #[error("the SHIELD does not offer the {0} service")]
    ServiceNotOffered(&'static str),

    /// A request of the same kind waits for its answer, or the request queue is full.
    #[error("busy: {0}")]
    Busy(&'static str),

    /// Unpair needs a connection opened with an identity. Nothing was sent.
    #[error("unpair needs a connection opened with an identity")]
    NoIdentity,

    /// A request that cannot be sent as it is, for example a code that is not six digits.
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),

    /// The SHIELD did not answer a request in time; the connection stays open.
    #[error("no answer from the SHIELD within {0:?} to {1}")]
    NoAnswer(Duration, &'static str),

    /// The pairing did not succeed; see [`PairingFailure::can_retry`].
    #[error("pairing failed: {0}")]
    Pairing(PairingFailure),

    /// A client identity that cannot be used: its key or certificate cannot be read, or they do
    /// not belong together.
    #[error("invalid identity: {0}")]
    Identity(String),
}

/// Why a pairing did not succeed (design D5).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PairingFailure {
    /// The code was wrong. The SHIELD closed its code screen; ask for a new code.
    WrongCode,
    /// The code was shown too long without an answer. Ask for a new code.
    Expired,
    /// Another client asked the SHIELD for a code, which replaced this one. Ask for a new code.
    Replaced,
    /// The SHIELD could not create the client's key and certificate, with its message.
    IdentityNotCreated(String),
    /// Another result of the SHIELD, with its number and message.
    Failed(i32, String),
    /// The SHIELD did not answer a pairing step within the limit; the connection was closed.
    NoAnswer(Duration),
}

impl PairingFailure {
    /// Whether a new code request on the same connection may succeed: after a wrong, expired or
    /// replaced code.
    #[must_use]
    pub fn can_retry(&self) -> bool {
        matches!(self, Self::WrongCode | Self::Expired | Self::Replaced)
    }
}

impl fmt::Display for PairingFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongCode => f.write_str("wrong code"),
            Self::Expired => f.write_str("the code expired"),
            Self::Replaced => f.write_str("another client asked for a code"),
            Self::IdentityNotCreated(message) => {
                write!(f, "the SHIELD could not create the identity ({message:?})")
            }
            Self::Failed(result, message) => write!(f, "result {result} ({message:?})"),
            Self::NoAnswer(limit) => write!(f, "no answer within {limit:?}"),
        }
    }
}

/// What the owner of a connection does with an error (design D9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// TCP, TLS or the greeting failed: retry later.
    ConnectionFailed,
    /// The SHIELD does not know the identity: stop, ask the user to pair again.
    NotPaired,
    /// An established connection ended: reconnect.
    Lost,
    /// The SHIELD broke the protocol.
    Protocol,
    /// The request was refused without being sent: not authorised, a service not offered, busy,
    /// unpair without an identity, an invalid request or identity.
    RefusedLocally,
    /// The SHIELD did not answer a request in time; the connection stays open. Treat the answer
    /// as unknown.
    NoAnswer,
    /// The pairing did not succeed.
    PairingFailed,
}

impl Error {
    /// What the owner of the connection does with this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Io(_) | Self::Tls(_) | Self::Timeout(..) | Self::ConnectionClosed => {
                ErrorKind::ConnectionFailed
            }
            Self::NotPaired => ErrorKind::NotPaired,
            Self::Lost(_) | Self::Idle(_) | Self::WriteStalled(_) => ErrorKind::Lost,
            Self::Protocol(_) => ErrorKind::Protocol,
            Self::NotAuthorized
            | Self::ServiceNotOffered(_)
            | Self::Busy(_)
            | Self::NoIdentity
            | Self::InvalidRequest(_)
            | Self::Identity(_) => ErrorKind::RefusedLocally,
            Self::NoAnswer(..) => ErrorKind::NoAnswer,
            Self::Pairing(_) => ErrorKind::PairingFailed,
        }
    }

    /// Maps an I/O error of a TLS stream to the error it stands for: an end of the stream is a
    /// closed connection, a TLS error inside is [`Error::Tls`].
    #[must_use]
    pub fn from_io(err: std::io::Error) -> Self {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            return Self::ConnectionClosed;
        }
        match err.downcast::<rustls::Error>() {
            Ok(tls) => Self::Tls(tls),
            Err(err) => Self::Io(Arc::new(err)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, ErrorKind, PairingFailure};
    use std::time::Duration;

    #[test]
    fn each_error_has_the_kind_of_the_design() {
        let cases = [
            (Error::ConnectionClosed, ErrorKind::ConnectionFailed),
            (
                Error::Timeout(Duration::from_secs(10), "connecting"),
                ErrorKind::ConnectionFailed,
            ),
            (
                Error::Tls(rustls::Error::HandshakeNotComplete),
                ErrorKind::ConnectionFailed,
            ),
            (
                Error::Io(std::sync::Arc::new(std::io::Error::other("refused"))),
                ErrorKind::ConnectionFailed,
            ),
            (Error::NotPaired, ErrorKind::NotPaired),
            (
                Error::Lost(Box::new(Error::ConnectionClosed)),
                ErrorKind::Lost,
            ),
            (Error::Idle(Duration::from_secs(16)), ErrorKind::Lost),
            (
                Error::WriteStalled(Duration::from_secs(10)),
                ErrorKind::Lost,
            ),
            (Error::Protocol("x".into()), ErrorKind::Protocol),
            (Error::NotAuthorized, ErrorKind::RefusedLocally),
            (Error::ServiceNotOffered("apps"), ErrorKind::RefusedLocally),
            (Error::Busy("a launch waits"), ErrorKind::RefusedLocally),
            (Error::NoIdentity, ErrorKind::RefusedLocally),
            (Error::InvalidRequest("x"), ErrorKind::RefusedLocally),
            (Error::Identity("x".into()), ErrorKind::RefusedLocally),
            (
                Error::NoAnswer(Duration::from_secs(10), "the app list request"),
                ErrorKind::NoAnswer,
            ),
            (
                Error::Pairing(PairingFailure::WrongCode),
                ErrorKind::PairingFailed,
            ),
        ];
        for (error, kind) in cases {
            assert_eq!(error.kind(), kind, "{error}");
        }
    }

    #[test]
    fn only_wrong_expired_and_replaced_codes_can_be_retried() {
        let cases = [
            (PairingFailure::WrongCode, true),
            (PairingFailure::Expired, true),
            (PairingFailure::Replaced, true),
            (PairingFailure::IdentityNotCreated("x".into()), false),
            (PairingFailure::Failed(1000, "x".into()), false),
            (PairingFailure::NoAnswer(Duration::from_secs(10)), false),
        ];
        for (failure, retry) in cases {
            assert_eq!(failure.can_retry(), retry, "{failure}");
        }
    }

    #[test]
    fn an_end_of_stream_is_a_closed_connection() {
        let error = Error::from_io(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        assert!(matches!(error, Error::ConnectionClosed), "{error:?}");
        let error = Error::from_io(std::io::Error::other(rustls::Error::DecryptError));
        assert!(matches!(error, Error::Tls(_)), "{error:?}");
    }
}

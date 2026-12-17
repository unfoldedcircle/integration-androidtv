//! Errors and end reasons of the Cast client (design D12).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

/// What can go wrong with a Cast connection or a request.
///
/// The same type is the reason a connection ended. It is `Clone`, so every pending request and
/// every caller of `closed()` gets the reason. No text holds anything of a payload: the type and
/// reason of a refusal are protocol codes, cut to [`Error::MAX_CODE`] characters.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The TCP connection could not be established or broke.
    #[error("connection to the Cast receiver failed: {0}")]
    Io(#[source] Arc<std::io::Error>),

    /// The TLS handshake or the TLS stream failed.
    #[error("TLS with the Cast receiver failed: {0}")]
    Tls(#[source] rustls::Error),

    /// The receiver sent no status within the connect limit.
    #[error("no status from the Cast receiver within {0:?}")]
    ConnectTimeout(Duration),

    /// The receiver closed the connection before it was ready.
    #[error("the Cast receiver closed the connection")]
    ConnectionClosed,

    /// A connection that was ready ended; the error inside says why.
    #[error("the connection to the Cast receiver was lost: {0}")]
    Lost(Box<Error>),

    /// No PONG arrived for this long.
    #[error("no heartbeat from the Cast receiver for {0:?}")]
    NoHeartbeat(Duration),

    /// The receiver did not take a write within the limit.
    #[error("the Cast receiver did not take a write within {0:?}")]
    WriteStalled(Duration),

    /// A frame announced a length outside 1 to [`crate::MAX_FRAME`] bytes.
    #[error("a Cast frame of {0} bytes is outside the accepted 1 to 65536")]
    FrameSize(usize),

    /// The caller closed the connection.
    #[error("the connection was closed")]
    Closed,

    /// The receiver answered a request with an error type.
    #[error("the Cast receiver refused the request: {kind}{}", reason.as_deref().map(|r| format!(" ({r})")).unwrap_or_default())]
    Refused {
        /// The message type of the answer, for example `INVALID_REQUEST`.
        kind: String,
        /// The `reason` of the answer, if it had one.
        reason: Option<String>,
    },

    /// The receiver did not answer a request in time; the connection stays.
    #[error("no answer from the Cast receiver within {0:?}")]
    Timeout(Duration),

    /// A seek was asked for while no media session is followed.
    #[error("nothing plays on the Cast receiver that could be sought")]
    NoMediaSession,

    /// The caller passed a value that cannot be sent.
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),
}

/// What the owner of a connection does with an error (design D12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// Before ready: refused, unreachable, a failed TCP or TLS, no receiver status in time.
    Unreachable,
    /// After ready: closed by the receiver, no heartbeat, a stalled write, an I/O error.
    Lost,
    /// The receiver sent a frame outside the bounds.
    Protocol,
    /// The caller closed the connection.
    Closed,
    /// A request was answered with an error type.
    Refused,
    /// A request was not answered in time.
    Timeout,
    /// A seek without a media session.
    NoMediaSession,
    /// The caller passed a value that cannot be sent.
    InvalidRequest,
}

impl Error {
    /// The most characters of a refusal's type or reason that are kept.
    pub const MAX_CODE: usize = 64;

    /// What the owner does with this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Io(_) | Self::Tls(_) | Self::ConnectTimeout(_) | Self::ConnectionClosed => {
                ErrorKind::Unreachable
            }
            Self::Lost(_) | Self::NoHeartbeat(_) | Self::WriteStalled(_) => ErrorKind::Lost,
            Self::FrameSize(_) => ErrorKind::Protocol,
            Self::Closed => ErrorKind::Closed,
            Self::Refused { .. } => ErrorKind::Refused,
            Self::Timeout(_) => ErrorKind::Timeout,
            Self::NoMediaSession => ErrorKind::NoMediaSession,
            Self::InvalidRequest(_) => ErrorKind::InvalidRequest,
        }
    }

    /// A refusal with its type and reason cut to [`Error::MAX_CODE`] characters.
    #[must_use]
    pub fn refused(kind: &str, reason: Option<&str>) -> Self {
        let cut = |s: &str| s.chars().take(Self::MAX_CODE).collect::<String>();
        Self::Refused {
            kind: cut(kind),
            reason: reason.map(cut),
        }
    }

    /// Wraps an error that ended a connection after it was ready, unless it says so already.
    ///
    /// The frame size and the caller's close keep their kind: they say more than "lost".
    #[must_use]
    pub fn after_ready(self) -> Self {
        match self.kind() {
            ErrorKind::Unreachable => Self::Lost(Box::new(self)),
            _ => self,
        }
    }

    /// Maps an I/O error of a TLS stream to the error it stands for.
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
    use super::{Error, ErrorKind};
    use std::sync::Arc;
    use std::time::Duration;

    fn io() -> Error {
        Error::Io(Arc::new(std::io::Error::from(
            std::io::ErrorKind::ConnectionRefused,
        )))
    }

    #[test]
    fn every_error_has_the_kind_of_design_d12() {
        let s = Duration::from_secs(10);
        for (error, kind) in [
            (io(), ErrorKind::Unreachable),
            (
                Error::Tls(rustls::Error::HandshakeNotComplete),
                ErrorKind::Unreachable,
            ),
            (Error::ConnectTimeout(s), ErrorKind::Unreachable),
            (Error::ConnectionClosed, ErrorKind::Unreachable),
            (Error::Lost(Box::new(io())), ErrorKind::Lost),
            (Error::NoHeartbeat(s), ErrorKind::Lost),
            (Error::WriteStalled(s), ErrorKind::Lost),
            (Error::FrameSize(0), ErrorKind::Protocol),
            (Error::Closed, ErrorKind::Closed),
            (Error::refused("INVALID_REQUEST", None), ErrorKind::Refused),
            (Error::Timeout(s), ErrorKind::Timeout),
            (Error::NoMediaSession, ErrorKind::NoMediaSession),
            (Error::InvalidRequest("level"), ErrorKind::InvalidRequest),
        ] {
            assert_eq!(error.kind(), kind, "{error:?}");
        }
    }

    #[test]
    fn an_end_after_ready_is_lost_unless_it_says_more() {
        assert_eq!(io().after_ready().kind(), ErrorKind::Lost);
        assert_eq!(
            Error::ConnectionClosed.after_ready().kind(),
            ErrorKind::Lost
        );
        assert_eq!(
            Error::FrameSize(70_000).after_ready().kind(),
            ErrorKind::Protocol
        );
        assert_eq!(Error::Closed.after_ready().kind(), ErrorKind::Closed);
        assert_eq!(
            Error::NoHeartbeat(Duration::from_secs(20))
                .after_ready()
                .kind(),
            ErrorKind::Lost
        );
    }

    #[test]
    fn a_refusal_keeps_its_codes_short() {
        let long = "X".repeat(1000);
        let error = Error::refused(&long, Some(&long));
        let text = error.to_string();
        assert!(text.len() < 200, "{text}");
        assert!(text.starts_with("the Cast receiver refused the request: XXX"));
        assert_eq!(
            Error::refused("LOAD_FAILED", Some("BAD")).to_string(),
            "the Cast receiver refused the request: LOAD_FAILED (BAD)"
        );
    }

    #[test]
    fn an_end_of_stream_is_a_close_and_a_tls_error_stays_one() {
        let eof = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
        assert!(matches!(Error::from_io(eof), Error::ConnectionClosed));
        let tls = std::io::Error::new(std::io::ErrorKind::InvalidData, rustls::Error::DecryptError);
        assert!(matches!(Error::from_io(tls), Error::Tls(_)));
    }

    #[test]
    fn the_error_is_cloned_for_every_waiting_caller() {
        let error = Error::Lost(Box::new(io()));
        let copy = error.clone();
        assert_eq!(copy.to_string(), error.to_string());
    }
}

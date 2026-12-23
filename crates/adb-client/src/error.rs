//! Errors of the ADB client, classified by what the owner of the connection does with them
//! (design D10 of the change adb-protocol).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::Duration;

use crate::core::message::Command;

/// What can go wrong when talking to a TV's ADB service.
///
/// The same type is the reason a connection ended, the answer to a request that failed and the
/// end of a stream; [`Error::kind`] tells the owner of the connection what to do. It is `Clone`
/// and `Eq`, so a reason can be handed out more than once and compared in a test; an I/O error is
/// kept as its [`std::io::ErrorKind`] for that.
///
/// No variant carries a key, a signature, a token, or the input or output of a command (design
/// D11).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The TCP connection could not be made, or it broke.
    #[error("connection failed: {0}")]
    Io(std::io::ErrorKind),

    /// Connecting, the TV's first answer or its answer to the signature took too long.
    #[error("no answer from the TV within {0:?} while {1}")]
    Timeout(Duration, &'static str),

    /// The TV closed the connection before it was open.
    #[error("the TV closed the connection")]
    ConnectionClosed,

    /// The attempt to connect ended before the connection was open, for a reason that is not
    /// the TV's: the error inside says why, for example a signature that could not be made.
    #[error("the connection attempt failed: {0}")]
    AttemptFailed(Box<Error>),

    /// The TV rejected the signature, so it does not know the client's key, and the caller did
    /// not ask to offer the key on this connection. Nothing appeared on the TV. The key has to
    /// be offered and allowed on the TV (again).
    #[error("the TV does not know the client's key")]
    NotAuthorised,

    /// The key was offered and the TV did not open the connection within the caller's wait: the
    /// dialog on the TV was not confirmed.
    #[error("the dialog on the TV was not confirmed within {0:?}")]
    NotConfirmed(Duration),

    /// The TV asked for TLS: it offers wireless debugging with pairing only, which the client
    /// does not support (design D5). Nothing more was sent.
    #[error("the TV asks for TLS (wireless debugging with pairing), which is not supported")]
    TlsRequired,

    /// A connection that was open ended; the error inside says why.
    #[error("the connection to the TV was lost: {0}")]
    Lost(Box<Error>),

    /// Nothing was received for too long; the connection is considered dead (design D9).
    #[error("nothing received from the TV for {0:?}")]
    Idle(Duration),

    /// The TV did not take a write within the limit; the connection is considered dead (design
    /// D9).
    #[error("the TV did not take a write within {0:?}")]
    WriteStalled(Duration),

    /// The TV sent something that breaks the protocol. The stream cannot be resynchronised; the
    /// connection ends.
    #[error("protocol error: {0}")]
    Protocol(ProtocolError),

    /// A message whose body is longer than the connection allows. Nothing was sent.
    #[error("a message body of {len} bytes, more than the {limit} the connection allows")]
    BodyTooLong {
        /// The length of the body.
        len: usize,
        /// The largest body of the connection.
        limit: usize,
    },

    /// The client's key cannot be created or used (design D3, D4).
    #[error("the client's key: {0}")]
    Key(KeyError),

    /// The name for the public form of the key is not allowed (design D3).
    #[error("the name of the key: {0}")]
    Name(NameError),

    /// The caller closed the connection ([`Input::Shutdown`]). Every stream and every request
    /// that waited ends with it. Not a failure: the owner asked for it.
    ///
    /// [`Input::Shutdown`]: crate::core::connection::Input::Shutdown
    #[error("the connection was closed by the caller")]
    Closed,

    /// The caller cancelled the request ([`Request::Cancel`]). Its stream is closed; what the TV
    /// did of the request until then is not known. The connection stays open.
    ///
    /// [`Request::Cancel`]: crate::core::connection::Request::Cancel
    #[error("the request was cancelled by the caller")]
    Cancelled,

    /// A request before the connection is open. Nothing was sent.
    #[error("the connection is not open yet")]
    NotReady,

    /// A limit of the client is reached: the open streams of the connection, or the data queued
    /// for a stream. Nothing was sent; the connection stays open.
    #[error("busy: {0}")]
    Busy(&'static str),

    /// A request that cannot be sent as it is. Nothing was sent.
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),

    /// The TV answered the request to open a stream by closing it: it does not have the
    /// destination, or does not allow it. The connection stays open.
    #[error("the TV refused to open the stream")]
    StreamRefused,

    /// The stream is not open (any more): the TV or the caller closed it. A write that was not
    /// acknowledged in full ends with this; how much of it the TV took is not known. The
    /// connection stays open.
    #[error("the stream is closed")]
    StreamClosed,

    /// The TV did not answer in time; the connection stays open. Treat the answer as unknown.
    #[error("no answer from the TV within {0:?} to {1}")]
    NoAnswer(Duration, &'static str),

    /// The TV or the stream lacks what the request needs, for example `shell_v2` for writing a
    /// file or for closing a command's standard input (design D7, D8). Nothing was sent; the
    /// connection stays open.
    #[error("not supported: {0}")]
    NotSupported(&'static str),

    /// The TV did not confirm a file: the command that writes it ended with another exit code
    /// than 0, or without one. The path holds the earlier file or none (design D8). The
    /// connection stays open.
    #[error("the TV did not write the file (exit code {exit_code:?})")]
    FileNotWritten {
        /// The exit code of the command that writes the file; `None` if the TV closed its stream
        /// without one.
        exit_code: Option<u8>,
    },
}

/// Why the client's key cannot be created or used (design D3, D4).
///
/// No variant carries any part of the key; the size of the modulus is the only number told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyError {
    /// No unencrypted private key in the PEM text.
    NotPem,
    /// A private key, but not an RSA key (for example an EC key).
    NotRsa,
    /// An RSA key whose modulus is not 2048 bits.
    WrongSize {
        /// The bits of the key's modulus.
        bits: usize,
    },
    /// An RSA key whose public exponent is not 65537, the only one Android's public key structure
    /// is written with.
    WrongExponent,
    /// An RSA key that cannot be decoded, or whose parts do not fit together.
    Malformed,
    /// Generating a key failed.
    Generation,
    /// Signing a token failed: no random numbers for the blinding, or a fault in the calculation.
    Signing,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPem => f.write_str("no unencrypted private key in the PEM"),
            Self::NotRsa => f.write_str("not an RSA private key"),
            Self::WrongSize { bits } => write!(f, "an RSA key of {bits} bits, not 2048"),
            Self::WrongExponent => f.write_str("an RSA key whose public exponent is not 65537"),
            Self::Malformed => f.write_str("an RSA private key that cannot be read"),
            Self::Generation => f.write_str("a key cannot be generated"),
            Self::Signing => f.write_str("a token cannot be signed"),
        }
    }
}

/// Why a name for the public form of the key is refused (design D3).
///
/// No variant carries the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameError {
    /// No name.
    Empty,
    /// A character that is not printable ASCII, or a space.
    NotAllowed,
    /// More characters than a name may have.
    TooLong {
        /// The characters of the name.
        len: usize,
        /// The most characters of a name.
        limit: usize,
    },
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("it is empty"),
            Self::NotAllowed => f.write_str("a character that is not printable ASCII, or a space"),
            Self::TooLong { len, limit } => write!(f, "{len} characters, more than {limit}"),
        }
    }
}

/// How the TV broke the protocol (design D2).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProtocolError {
    /// The `magic` of a header is not its command with all bits inverted.
    BadMagic {
        /// The command field of the header.
        command: u32,
        /// The magic field of the header.
        magic: u32,
    },
    /// A header announces a body longer than the limit; the body is not read.
    BodyTooLong {
        /// The length the header announces.
        len: u32,
        /// The largest body the decoder takes.
        limit: usize,
    },
    /// A body whose bytes do not add up to the checksum of its header.
    BadChecksum {
        /// The command of the message.
        command: u32,
    },
    /// The TV announced a largest body below the minimum.
    PeerBodyTooSmall {
        /// What the TV announced.
        announced: u32,
        /// The least a TV must announce.
        minimum: usize,
    },
    /// The TV asked for authorisation with a token that is not 20 bytes; it is not signed.
    TokenLength {
        /// The length of the token.
        len: usize,
    },
    /// A message that cannot come in the state of the connection: a stream message before the
    /// connection is open, an `AUTH` that is not a token or comes while the first token is being
    /// signed, or a `CNXN`, `AUTH` or `STLS` on an open connection.
    Unexpected {
        /// The command of the message.
        command: Command,
        /// The state of the connection, for a person.
        state: &'static str,
    },
    /// The TV sent more data on a stream than the client holds, before the data it sent before
    /// was acknowledged (design D6): [`STREAM_HELD_MAX`](crate::core::stream::STREAM_HELD_MAX).
    UnacknowledgedData {
        /// The client's number of the stream.
        stream: u32,
    },
    /// The TV sent an exit packet of `shell_v2` without the exit code (design D7).
    EmptyExit {
        /// The client's number of the stream.
        stream: u32,
    },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic { command, magic } => {
                write!(
                    f,
                    "a header with command {command:#010x} and magic {magic:#010x}"
                )
            }
            Self::BodyTooLong { len, limit } => {
                write!(f, "a header announces {len} bytes, more than {limit}")
            }
            Self::BadChecksum { command } => {
                write!(
                    f,
                    "a body of command {command:#010x} that does not fit its checksum"
                )
            }
            Self::PeerBodyTooSmall { announced, minimum } => {
                write!(
                    f,
                    "the TV announced a largest body of {announced} bytes, less than {minimum}"
                )
            }
            Self::TokenLength { len } => {
                write!(f, "an authorisation token of {len} bytes, not 20")
            }
            Self::Unexpected { command, state } => {
                write!(f, "{command} while {state}")
            }
            Self::UnacknowledgedData { stream } => {
                write!(
                    f,
                    "too much data on stream {stream} before the data sent before was acknowledged"
                )
            }
            Self::EmptyExit { stream } => {
                write!(f, "an exit packet without its code on stream {stream}")
            }
        }
    }
}

/// What the owner of a connection does with an error (design D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// TCP was refused or did not answer, the TV did not answer the connection message or the
    /// signature in time, it closed the connection before it was open, or the attempt ended for
    /// a reason of the client (a signature that could not be made): retry with backoff;
    /// debugging may be off.
    ConnectionFailed,
    /// The TV does not know the key and it was not offered: stop and ask the user.
    NotAuthorised,
    /// The key was offered and the dialog on the TV was not confirmed in the caller's wait: let
    /// the user try again.
    NotConfirmed,
    /// The TV asks for TLS: stop; wireless debugging is not supported.
    TlsRequired,
    /// An open connection ended: closed by the TV, silence, a stalled write. Reconnect.
    Lost,
    /// The TV broke the protocol: reconnect with backoff, and log it.
    Protocol,
    /// The caller closed the connection: nothing to do, the owner asked for it. Not one of the
    /// ends the client makes by itself.
    Closed,
    /// The request was refused without being sent (busy, not allowed, not supported by the TV,
    /// the connection not open yet), the caller cancelled it, or the client's key cannot be
    /// created or used, or the name for its public form is not allowed. The connection stays
    /// open. No connection ends with this kind.
    RefusedLocally,
    /// The TV refused to open a stream, the stream of the request is closed, or the TV did not
    /// confirm a file. The connection stays open.
    Refused,
    /// The TV did not answer a request in time. The connection stays open; treat the answer as
    /// unknown.
    NoAnswer,
}

impl ErrorKind {
    /// Whether a connection or an attempt can end with this kind: the six of design D10, and
    /// closed by the caller. The other kinds are those of a single request; the connection
    /// stays open.
    #[must_use]
    pub const fn ends_connection(self) -> bool {
        match self {
            Self::ConnectionFailed
            | Self::NotAuthorised
            | Self::NotConfirmed
            | Self::TlsRequired
            | Self::Lost
            | Self::Protocol
            | Self::Closed => true,
            Self::RefusedLocally | Self::Refused | Self::NoAnswer => false,
        }
    }
}

impl Error {
    /// What the owner of the connection does with this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Io(_) | Self::Timeout(..) | Self::ConnectionClosed | Self::AttemptFailed(_) => {
                ErrorKind::ConnectionFailed
            }
            Self::NotAuthorised => ErrorKind::NotAuthorised,
            Self::NotConfirmed(_) => ErrorKind::NotConfirmed,
            Self::TlsRequired => ErrorKind::TlsRequired,
            Self::Lost(_) | Self::Idle(_) | Self::WriteStalled(_) => ErrorKind::Lost,
            Self::Protocol(_) => ErrorKind::Protocol,
            Self::Closed => ErrorKind::Closed,
            Self::Cancelled
            | Self::BodyTooLong { .. }
            | Self::Key(_)
            | Self::Name(_)
            | Self::NotReady
            | Self::Busy(_)
            | Self::InvalidRequest(_)
            | Self::NotSupported(_) => ErrorKind::RefusedLocally,
            Self::StreamRefused | Self::StreamClosed | Self::FileNotWritten { .. } => {
                ErrorKind::Refused
            }
            Self::NoAnswer(..) => ErrorKind::NoAnswer,
        }
    }
}

impl From<ProtocolError> for Error {
    fn from(error: ProtocolError) -> Self {
        Self::Protocol(error)
    }
}

impl From<KeyError> for Error {
    fn from(error: KeyError) -> Self {
        Self::Key(error)
    }
}

impl From<NameError> for Error {
    fn from(error: NameError) -> Self {
        Self::Name(error)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::Duration;

    use super::{Error, ErrorKind, KeyError, NameError, ProtocolError};
    use crate::core::message::Command;

    const LIMIT: Duration = Duration::from_secs(10);

    #[test]
    fn each_error_has_the_kind_of_the_design() {
        let cases = [
            (
                Error::Io(std::io::ErrorKind::ConnectionRefused),
                ErrorKind::ConnectionFailed,
            ),
            (
                Error::Timeout(LIMIT, "connecting"),
                ErrorKind::ConnectionFailed,
            ),
            (Error::ConnectionClosed, ErrorKind::ConnectionFailed),
            (
                Error::AttemptFailed(Box::new(Error::Key(KeyError::Signing))),
                ErrorKind::ConnectionFailed,
            ),
            (Error::Closed, ErrorKind::Closed),
            (Error::Cancelled, ErrorKind::RefusedLocally),
            (Error::NotAuthorised, ErrorKind::NotAuthorised),
            (
                Error::NotConfirmed(Duration::from_secs(60)),
                ErrorKind::NotConfirmed,
            ),
            (Error::TlsRequired, ErrorKind::TlsRequired),
            (
                Error::Lost(Box::new(Error::ConnectionClosed)),
                ErrorKind::Lost,
            ),
            (Error::Idle(Duration::from_secs(25)), ErrorKind::Lost),
            (Error::WriteStalled(LIMIT), ErrorKind::Lost),
            (
                Error::Protocol(ProtocolError::Unexpected {
                    command: Command::Okay,
                    state: "connecting",
                }),
                ErrorKind::Protocol,
            ),
            (
                Error::Protocol(ProtocolError::UnacknowledgedData { stream: 1 }),
                ErrorKind::Protocol,
            ),
            (Error::NotReady, ErrorKind::RefusedLocally),
            (
                Error::Busy("the most streams are open"),
                ErrorKind::RefusedLocally,
            ),
            (Error::InvalidRequest("x"), ErrorKind::RefusedLocally),
            (Error::StreamRefused, ErrorKind::Refused),
            (Error::StreamClosed, ErrorKind::Refused),
            (
                Error::FileNotWritten { exit_code: Some(1) },
                ErrorKind::Refused,
            ),
            (Error::NotSupported("x"), ErrorKind::RefusedLocally),
            (
                Error::Protocol(ProtocolError::EmptyExit { stream: 1 }),
                ErrorKind::Protocol,
            ),
            (
                Error::NoAnswer(LIMIT, "the request to open a stream"),
                ErrorKind::NoAnswer,
            ),
            (
                Error::Protocol(ProtocolError::BadMagic {
                    command: 1,
                    magic: 1,
                }),
                ErrorKind::Protocol,
            ),
            (
                Error::Protocol(ProtocolError::BodyTooLong {
                    len: 300_000,
                    limit: 262_144,
                }),
                ErrorKind::Protocol,
            ),
            (
                Error::Protocol(ProtocolError::BadChecksum { command: 1 }),
                ErrorKind::Protocol,
            ),
            (
                Error::Protocol(ProtocolError::PeerBodyTooSmall {
                    announced: 100,
                    minimum: 4096,
                }),
                ErrorKind::Protocol,
            ),
            (
                Error::Protocol(ProtocolError::TokenLength { len: 19 }),
                ErrorKind::Protocol,
            ),
            (
                Error::BodyTooLong {
                    len: 5000,
                    limit: 4096,
                },
                ErrorKind::RefusedLocally,
            ),
            (Error::Key(KeyError::NotPem), ErrorKind::RefusedLocally),
            (Error::Key(KeyError::NotRsa), ErrorKind::RefusedLocally),
            (
                Error::Key(KeyError::WrongSize { bits: 1024 }),
                ErrorKind::RefusedLocally,
            ),
            (
                Error::Key(KeyError::WrongExponent),
                ErrorKind::RefusedLocally,
            ),
            (Error::Key(KeyError::Malformed), ErrorKind::RefusedLocally),
            (Error::Key(KeyError::Generation), ErrorKind::RefusedLocally),
            (Error::Key(KeyError::Signing), ErrorKind::RefusedLocally),
            (Error::Name(NameError::Empty), ErrorKind::RefusedLocally),
            (
                Error::Name(NameError::NotAllowed),
                ErrorKind::RefusedLocally,
            ),
            (
                Error::Name(NameError::TooLong { len: 65, limit: 64 }),
                ErrorKind::RefusedLocally,
            ),
        ];
        for (error, kind) in cases {
            assert_eq!(error.kind(), kind, "{error}");
        }
    }

    #[test]
    fn every_kind_of_the_design_has_an_error() {
        // The rows of design D10, and what ends a connection or only a request.
        let ends_the_connection = [
            (Error::Closed, ErrorKind::Closed),
            (Error::ConnectionClosed, ErrorKind::ConnectionFailed),
            (Error::NotAuthorised, ErrorKind::NotAuthorised),
            (Error::NotConfirmed(LIMIT), ErrorKind::NotConfirmed),
            (Error::TlsRequired, ErrorKind::TlsRequired),
            (Error::Idle(LIMIT), ErrorKind::Lost),
            (
                Error::Protocol(ProtocolError::BadChecksum { command: 1 }),
                ErrorKind::Protocol,
            ),
        ];
        let the_connection_stays = [
            (Error::Busy("x"), ErrorKind::RefusedLocally),
            (Error::StreamRefused, ErrorKind::Refused),
            (Error::NoAnswer(LIMIT, "x"), ErrorKind::NoAnswer),
        ];
        for (error, kind) in &ends_the_connection {
            assert!(kind.ends_connection(), "{error}");
        }
        for (error, kind) in &the_connection_stays {
            assert!(!kind.ends_connection(), "{error}");
        }
        let kinds: HashSet<ErrorKind> = ends_the_connection
            .iter()
            .chain(&the_connection_stays)
            .map(|(error, kind)| {
                assert_eq!(error.kind(), *kind, "{error}");
                *kind
            })
            .collect();
        // The six ends of the spec, closed by the caller, and the three of a single request.
        assert_eq!(kinds.len(), 10);
    }

    #[test]
    fn a_failed_attempt_tells_why() {
        let error = Error::AttemptFailed(Box::new(Error::Key(KeyError::Signing)));
        assert_eq!(
            error.to_string(),
            "the connection attempt failed: the client's key: a token cannot be signed"
        );
        assert_eq!(error.kind(), ErrorKind::ConnectionFailed);
    }

    #[test]
    fn a_lost_connection_tells_why() {
        let error = Error::Lost(Box::new(Error::Io(std::io::ErrorKind::ConnectionReset)));
        assert_eq!(
            error.to_string(),
            "the connection to the TV was lost: connection failed: connection reset"
        );
        assert_eq!(error.kind(), ErrorKind::Lost);
        let error = Error::Protocol(ProtocolError::Unexpected {
            command: Command::Wrte,
            state: "waiting for the TV's first answer",
        });
        assert_eq!(
            error.to_string(),
            "protocol error: WRTE while waiting for the TV's first answer"
        );
    }
}

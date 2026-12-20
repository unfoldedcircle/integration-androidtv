//! Errors of the ADB client, classified by what the owner of the connection does with them
//! (design D10 of the change adb-protocol).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;

/// What can go wrong when talking to a TV's ADB service.
///
/// No variant carries a key, a signature, a token, or the input or output of a command (design
/// D11).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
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
        }
    }
}

/// What the owner of a connection does with an error (design D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The TV broke the protocol: reconnect with backoff, and log it.
    Protocol,
    /// The request was refused without being sent, or the client's key cannot be created or
    /// used, or the name for its public form is not allowed.
    RefusedLocally,
}

impl Error {
    /// What the owner of the connection does with this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Protocol(_) => ErrorKind::Protocol,
            Self::BodyTooLong { .. } | Self::Key(_) | Self::Name(_) => ErrorKind::RefusedLocally,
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
    use super::{Error, ErrorKind, KeyError, NameError, ProtocolError};

    #[test]
    fn each_error_has_the_kind_of_the_design() {
        let cases = [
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
}

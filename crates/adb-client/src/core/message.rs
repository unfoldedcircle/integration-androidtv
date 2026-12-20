//! The messages of ADB and how they are found in the byte stream (design D2 of the change
//! adb-protocol).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Every message is a header of [`HEADER_LEN`] bytes, six little-endian `u32`, and a body:
//!
//! | Field | Meaning |
//! |---|---|
//! | `command` | four ASCII letters ([`Command`]) |
//! | `arg0`, `arg1` | per command |
//! | `length` | of the body |
//! | `checksum` | the sum of the body's bytes; 0 from protocol version [`VERSION`] on |
//! | `magic` | `command` with all bits inverted |
//!
//! **Sending.** [`Message::encode`] writes a message and refuses a body longer than the
//! connection allows, so the client never sends more than the TV announced.
//!
//! **Receiving.** The [`Decoder`] does not depend on how reads are cut: it buffers what it is
//! given and yields complete messages. A header whose `magic` does not fit, or whose `length` is
//! over the limit, is a protocol error: the stream cannot be resynchronised. The checksum is
//! verified for a TV of version [`VERSION_WITH_CHECKSUM`]. A message with an unknown command and
//! a valid header is skipped with its body.

use std::fmt;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use tracing::debug;

use crate::{Error, ProtocolError};

/// The length of a message header: six `u32`.
pub const HEADER_LEN: usize = 24;

/// The protocol version the client announces. From this version on, a body carries no checksum.
pub const VERSION: u32 = 0x0100_0001;

/// The protocol version of TVs before [`VERSION`]: both sides send and verify the checksum.
pub const VERSION_WITH_CHECKSUM: u32 = 0x0100_0000;

/// The largest body the client announces and takes: 256 KiB.
pub const MAX_BODY: usize = 256 * 1024;

/// The least largest body a TV must announce: 4096 bytes. Less is a protocol error.
pub const MIN_PEER_BODY: usize = 4096;

/// `arg0` of [`Command::Auth`]: the TV sends a token to sign.
pub const AUTH_TOKEN: u32 = 1;

/// `arg0` of [`Command::Auth`]: the client sends the signature of the token.
pub const AUTH_SIGNATURE: u32 = 2;

/// `arg0` of [`Command::Auth`]: the client offers its public key.
pub const AUTH_PUBLIC_KEY: u32 = 3;

/// The commands of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    /// `CNXN`: version, largest body, the system description.
    Cnxn,
    /// `AUTH`: type ([`AUTH_TOKEN`], [`AUTH_SIGNATURE`], [`AUTH_PUBLIC_KEY`]), 0, the data.
    Auth,
    /// `STLS`: version, 0; a request for TLS (design D5).
    Stls,
    /// `OPEN`: the sender's stream number, 0, the destination with a closing zero byte.
    Open,
    /// `OKAY`: the sender's stream number, the receiver's stream number.
    Okay,
    /// `WRTE`: the sender's stream number, the receiver's stream number, with data.
    Wrte,
    /// `CLSE`: the sender's stream number, the receiver's stream number; the stream is closed.
    Clse,
}

impl Command {
    /// All commands.
    pub const ALL: [Self; 7] = [
        Self::Cnxn,
        Self::Auth,
        Self::Stls,
        Self::Open,
        Self::Okay,
        Self::Wrte,
        Self::Clse,
    ];

    /// The value of the `command` field: the four letters, little-endian.
    #[must_use]
    pub const fn value(self) -> u32 {
        match self {
            Self::Cnxn => 0x4e58_4e43,
            Self::Auth => 0x4854_5541,
            Self::Stls => 0x534c_5453,
            Self::Open => 0x4e45_504f,
            Self::Okay => 0x5941_4b4f,
            Self::Wrte => 0x4554_5257,
            Self::Clse => 0x4553_4c43,
        }
    }

    /// The command of a `command` field, or `None` for one the client does not know.
    #[must_use]
    pub fn from_value(value: u32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|command| command.value() == value)
    }

    /// The four letters.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cnxn => "CNXN",
            Self::Auth => "AUTH",
            Self::Stls => "STLS",
            Self::Open => "OPEN",
            Self::Okay => "OKAY",
            Self::Wrte => "WRTE",
            Self::Clse => "CLSE",
        }
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Whether a TV of protocol `version` sends and verifies the checksum of a body.
#[must_use]
pub const fn checksum_required(version: u32) -> bool {
    version < VERSION
}

/// The checksum of a body: the sum of its bytes.
#[must_use]
pub fn checksum(body: &[u8]) -> u32 {
    body.iter()
        .fold(0u32, |sum, &byte| sum.wrapping_add(u32::from(byte)))
}

/// The largest body of a connection: the smaller of [`MAX_BODY`] and what the TV announced in
/// its `CNXN`.
///
/// # Errors
///
/// [`ProtocolError::PeerBodyTooSmall`] if the TV announced less than [`MIN_PEER_BODY`].
pub fn connection_max_body(announced: u32) -> Result<usize, Error> {
    let too_small = ProtocolError::PeerBodyTooSmall {
        announced,
        minimum: MIN_PEER_BODY,
    };
    match usize::try_from(announced) {
        Ok(announced) if announced >= MIN_PEER_BODY => Ok(announced.min(MAX_BODY)),
        _ => Err(too_small.into()),
    }
}

/// One message.
///
/// Its `Debug` output never shows the body: it may hold a token, a signature or the output of a
/// command (design D11).
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// The command.
    pub command: Command,
    /// The first argument.
    pub arg0: u32,
    /// The second argument.
    pub arg1: u32,
    /// The body.
    pub body: Bytes,
}

impl Message {
    /// A message of `command` with its arguments and body.
    pub fn new(command: Command, arg0: u32, arg1: u32, body: impl Into<Bytes>) -> Self {
        Self {
            command,
            arg0,
            arg1,
            body: body.into(),
        }
    }

    /// The bytes of the message: the header and the body. The header carries the checksum of
    /// the body if `with_checksum`, else 0 (see [`checksum_required`]).
    ///
    /// # Errors
    ///
    /// [`Error::BodyTooLong`] if the body is longer than `max_body`, the largest body of the
    /// connection. Nothing is written.
    pub fn encode(&self, max_body: usize, with_checksum: bool) -> Result<Vec<u8>, Error> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.body.len());
        self.encode_into(&mut out, max_body, with_checksum)?;
        Ok(out)
    }

    /// Appends the bytes of the message to `out`; see [`Message::encode`].
    ///
    /// # Errors
    ///
    /// Those of [`Message::encode`]; `out` is unchanged then.
    pub fn encode_into(
        &self,
        out: &mut Vec<u8>,
        max_body: usize,
        with_checksum: bool,
    ) -> Result<(), Error> {
        let len = self.body.len();
        let length =
            u32::try_from(len)
                .ok()
                .filter(|_| len <= max_body)
                .ok_or(Error::BodyTooLong {
                    len,
                    limit: max_body,
                })?;
        let command = self.command.value();
        let sum = if with_checksum {
            checksum(&self.body)
        } else {
            0
        };
        out.reserve(HEADER_LEN + len);
        for word in [command, self.arg0, self.arg1, length, sum, !command] {
            out.put_u32_le(word);
        }
        out.extend_from_slice(&self.body);
        Ok(())
    }
}

/// Never prints the body (design D11).
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Message({}, {:#x}, {:#x}, {} bytes)",
            self.command,
            self.arg0,
            self.arg1,
            self.body.len()
        )
    }
}

/// When the decoder verifies the checksum of a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChecksumRule {
    /// The TV's version is not known yet: a checksum that is not 0 is verified.
    Unknown,
    /// A TV of [`VERSION_WITH_CHECKSUM`]: every checksum is verified.
    Verify,
    /// A TV of [`VERSION`] or later: the checksum is ignored.
    Skip,
}

/// The six fields of a header.
struct Header {
    command: u32,
    arg0: u32,
    arg1: u32,
    length: u32,
    checksum: u32,
}

/// Finds the messages in the bytes received, however the reads are cut.
///
/// [`Decoder::push`] takes the bytes of a read; [`Decoder::next_message`] yields the complete
/// messages one by one, so the caller can change the limit or the version between two messages.
/// When the caller takes every message after each read, the decoder holds at most one incomplete
/// message (a header and a body of the limit) and the bytes of one read.
///
/// After an error the decoder is of no use: the stream cannot be resynchronised.
pub struct Decoder {
    /// Received bytes that are not part of a message taken yet.
    buf: BytesMut,
    /// The largest body taken.
    max_body: usize,
    /// When a checksum is verified.
    checksum: ChecksumRule,
}

/// Never prints the bytes it holds: they may be a token or the output of a command (design D11).
impl fmt::Debug for Decoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Decoder")
            .field("buffered", &self.buf.len())
            .field("max_body", &self.max_body)
            .field("checksum", &self.checksum)
            .finish()
    }
}

impl Decoder {
    /// A decoder that takes bodies of at most `max_body` bytes, for a TV whose version is not
    /// known yet. Before the TV's `CNXN`, a checksum that is not 0 is verified: a TV of
    /// [`VERSION_WITH_CHECKSUM`] sends one, a later TV sends 0.
    #[must_use]
    pub fn new(max_body: usize) -> Self {
        Self {
            buf: BytesMut::new(),
            max_body,
            checksum: ChecksumRule::Unknown,
        }
    }

    /// The largest body the decoder takes.
    #[must_use]
    pub fn max_body(&self) -> usize {
        self.max_body
    }

    /// Takes bodies of at most `max_body` bytes from the next message on, for example the
    /// largest body of the connection once it is known.
    pub fn set_max_body(&mut self, max_body: usize) {
        self.max_body = max_body;
    }

    /// The TV's protocol version, from its `CNXN`: the checksum is verified from the next message
    /// on if the version requires one ([`checksum_required`]), and ignored otherwise.
    pub fn set_version(&mut self, version: u32) {
        self.checksum = if checksum_required(version) {
            ChecksumRule::Verify
        } else {
            ChecksumRule::Skip
        };
    }

    /// Takes the bytes of one read. Call [`Decoder::next_message`] until it returns `None`.
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// The next complete message, or `None` if more bytes are needed. A message with an unknown
    /// command is skipped with its body.
    ///
    /// # Errors
    ///
    /// [`Error::Protocol`] with [`ProtocolError::BadMagic`] or [`ProtocolError::BodyTooLong`] as
    /// soon as the header is complete, and with [`ProtocolError::BadChecksum`] when the body is.
    pub fn next_message(&mut self) -> Result<Option<Message>, Error> {
        loop {
            let Some(header) = self.header()? else {
                return Ok(None);
            };
            let len = usize::try_from(header.length)
                .ok()
                .filter(|&len| len <= self.max_body)
                .ok_or(ProtocolError::BodyTooLong {
                    len: header.length,
                    limit: self.max_body,
                })?;
            if self.buf.len() < HEADER_LEN + len {
                return Ok(None);
            }
            self.buf.advance(HEADER_LEN);
            let body = self.buf.split_to(len).freeze();
            let Some(command) = Command::from_value(header.command) else {
                debug!(
                    command = format_args!("{:#010x}", header.command),
                    len, "skipped a message with an unknown command"
                );
                continue;
            };
            let verify = match self.checksum {
                ChecksumRule::Unknown => header.checksum != 0,
                ChecksumRule::Verify => true,
                ChecksumRule::Skip => false,
            };
            if verify && checksum(&body) != header.checksum {
                return Err(ProtocolError::BadChecksum {
                    command: header.command,
                }
                .into());
            }
            return Ok(Some(Message {
                command,
                arg0: header.arg0,
                arg1: header.arg1,
                body,
            }));
        }
    }

    /// Bytes held that are not part of a message taken yet.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// The header at the start of the buffer, once it is complete, with its `magic` checked.
    fn header(&self) -> Result<Option<Header>, Error> {
        let Some(mut bytes) = self.buf.get(..HEADER_LEN) else {
            return Ok(None);
        };
        let header = Header {
            command: bytes.get_u32_le(),
            arg0: bytes.get_u32_le(),
            arg1: bytes.get_u32_le(),
            length: bytes.get_u32_le(),
            checksum: bytes.get_u32_le(),
        };
        let magic = bytes.get_u32_le();
        if magic != !header.command {
            return Err(ProtocolError::BadMagic {
                command: header.command,
                magic,
            }
            .into());
        }
        Ok(Some(header))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A header written field by field, for what [`Message::encode`] never writes.
    fn raw(command: u32, length: u32, checksum: u32, magic: u32) -> Vec<u8> {
        [command, 1, 2, length, checksum, magic]
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect()
    }

    /// Everything the decoder yields for `bytes`, or its error.
    fn decode(decoder: &mut Decoder, bytes: &[u8]) -> Result<Vec<Message>, Error> {
        decoder.push(bytes);
        let mut messages = Vec::new();
        while let Some(message) = decoder.next_message()? {
            messages.push(message);
        }
        Ok(messages)
    }

    fn protocol_error(result: Result<Vec<Message>, Error>) -> ProtocolError {
        match result {
            Err(Error::Protocol(error)) => error,
            other => panic!("expected a protocol error, got {other:?}"),
        }
    }

    // --- Commands (task 1.2) ---

    #[test]
    fn the_commands_have_the_values_of_their_letters() {
        for command in Command::ALL {
            assert_eq!(
                command.value().to_le_bytes(),
                command.name().as_bytes(),
                "{command}"
            );
            assert_eq!(Command::from_value(command.value()), Some(command));
        }
        assert_eq!(Command::Cnxn.value(), 0x4e58_4e43);
        assert_eq!(Command::Auth.value(), 0x4854_5541);
        assert_eq!(Command::Stls.value(), 0x534c_5453);
        assert_eq!(Command::Open.value(), 0x4e45_504f);
        assert_eq!(Command::Okay.value(), 0x5941_4b4f);
        assert_eq!(Command::Wrte.value(), 0x4554_5257);
        assert_eq!(Command::Clse.value(), 0x4553_4c43);
        // `SYNC` of the old protocol, and `LIVE`, are not known.
        assert_eq!(Command::from_value(0x434e_5953), None);
        assert_eq!(Command::from_value(u32::from_le_bytes(*b"LIVE")), None);
    }

    #[test]
    fn each_command_has_its_exact_bytes() {
        // (message, with checksum, header in hex), written from the protocol description.
        let cases = [
            (
                Message::new(
                    Command::Cnxn,
                    VERSION,
                    262_144,
                    &b"host::features=shell_v2,cmd"[..],
                ),
                false,
                "434e584e01000001000004001b00000000000000bcb1a7b1",
            ),
            (
                Message::new(
                    Command::Cnxn,
                    VERSION,
                    262_144,
                    &b"host::features=shell_v2,cmd"[..],
                ),
                true,
                "434e584e01000001000004001b0000004d0a0000bcb1a7b1",
            ),
            (
                Message::new(Command::Auth, AUTH_SIGNATURE, 0, vec![1, 2, 3, 4]),
                true,
                "415554480200000000000000040000000a000000beaaabb7",
            ),
            (
                Message::new(Command::Stls, VERSION_WITH_CHECKSUM, 0, Bytes::new()),
                false,
                "53544c5300000001000000000000000000000000acabb3ac",
            ),
            (
                Message::new(Command::Open, 1, 0, &b"shell,v2,raw:echo hi\0"[..]),
                false,
                "4f50454e01000000000000001500000000000000b0afbab1",
            ),
            (
                Message::new(Command::Okay, 1, 7, Bytes::new()),
                false,
                "4f4b415901000000070000000000000000000000b0b4bea6",
            ),
            (
                Message::new(Command::Wrte, 1, 7, &b"ok\n"[..]),
                true,
                "57525445010000000700000003000000e4000000a8adabba",
            ),
            (
                Message::new(Command::Wrte, 1, 7, &b"ok\n"[..]),
                false,
                "5752544501000000070000000300000000000000a8adabba",
            ),
            (
                Message::new(Command::Clse, 1, 7, Bytes::new()),
                false,
                "434c534501000000070000000000000000000000bcb3acba",
            ),
        ];
        for (message, with_checksum, header) in cases {
            let bytes = message.encode(MAX_BODY, with_checksum).expect("encodes");
            assert_eq!(hex(&bytes[..HEADER_LEN]), header, "{message:?}");
            assert_eq!(&bytes[HEADER_LEN..], &message.body[..], "{message:?}");
            // And back, with the checksum verified where it was sent.
            let mut decoder = Decoder::new(MAX_BODY);
            decoder.set_version(if with_checksum {
                VERSION_WITH_CHECKSUM
            } else {
                VERSION
            });
            assert_eq!(decode(&mut decoder, &bytes).expect("decodes"), [message]);
            assert_eq!(decoder.buffered(), 0);
        }
    }

    #[test]
    fn a_body_longer_than_the_connection_allows_is_not_encoded() {
        let message = Message::new(Command::Wrte, 1, 2, vec![0u8; 4097]);
        let mut out = vec![0xaa];
        let error = message
            .encode_into(&mut out, 4096, false)
            .expect_err("too long");
        assert_eq!(
            error,
            Error::BodyTooLong {
                len: 4097,
                limit: 4096
            }
        );
        assert_eq!(error.kind(), crate::ErrorKind::RefusedLocally);
        assert_eq!(out, [0xaa]);
        let message = Message::new(Command::Wrte, 1, 2, vec![0u8; 4096]);
        assert_eq!(
            message.encode(4096, false).expect("fits").len(),
            HEADER_LEN + 4096
        );
    }

    #[test]
    fn the_debug_output_shows_no_body() {
        let message = Message::new(Command::Auth, AUTH_TOKEN, 0, &b"secret-token-bytes!!"[..]);
        let text = format!("{message:?}");
        assert_eq!(text, "Message(AUTH, 0x1, 0x0, 20 bytes)");
        assert!(!text.contains("secret"));
        // Nor does the decoder show what it holds of a message that is not complete.
        let bytes = message.encode(MAX_BODY, false).expect("encodes");
        let mut decoder = Decoder::new(MAX_BODY);
        decoder.push(&bytes[..bytes.len() - 1]);
        let text = format!("{decoder:?}");
        assert_eq!(
            text,
            "Decoder { buffered: 43, max_body: 262144, checksum: Unknown }"
        );
    }

    // --- The checks of the decoder (task 1.2) ---

    #[test]
    fn a_header_whose_magic_does_not_fit_ends_the_connection() {
        let command = Command::Okay.value();
        let cases = [
            ("the command itself", command),
            ("0", 0),
            ("one bit off", !command ^ 1),
        ];
        for (case, magic) in cases {
            let error = protocol_error(decode(
                &mut Decoder::new(MAX_BODY),
                &raw(command, 0, 0, magic),
            ));
            assert_eq!(error, ProtocolError::BadMagic { command, magic }, "{case}");
        }
    }

    #[test]
    fn a_body_longer_than_the_limit_ends_the_connection_before_it_is_read() {
        let command = Command::Wrte.value();
        let header = raw(command, 262_145, 0, !command);
        // Only the header has arrived: the error does not wait for the body.
        let error = protocol_error(decode(&mut Decoder::new(MAX_BODY), &header));
        assert_eq!(
            error,
            ProtocolError::BodyTooLong {
                len: 262_145,
                limit: MAX_BODY
            }
        );
        let header = raw(command, u32::MAX, 0, !command);
        let error = protocol_error(decode(&mut Decoder::new(MAX_BODY), &header));
        assert!(
            matches!(error, ProtocolError::BodyTooLong { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn a_body_of_exactly_the_limit_is_taken() {
        let message = Message::new(Command::Wrte, 1, 2, vec![7u8; MAX_BODY]);
        let bytes = message.encode(MAX_BODY, false).expect("fits");
        let mut decoder = Decoder::new(MAX_BODY);
        assert_eq!(decode(&mut decoder, &bytes).expect("decodes"), [message]);
    }

    #[test]
    fn the_decoder_takes_the_limit_of_the_connection() {
        let message = Message::new(Command::Wrte, 1, 2, vec![7u8; 5000]);
        let bytes = message.encode(MAX_BODY, false).expect("fits");
        let mut decoder = Decoder::new(MAX_BODY);
        decoder.set_max_body(4096);
        assert_eq!(decoder.max_body(), 4096);
        let error = protocol_error(decode(&mut decoder, &bytes));
        assert_eq!(
            error,
            ProtocolError::BodyTooLong {
                len: 5000,
                limit: 4096
            }
        );
    }

    #[test]
    fn a_tv_of_version_0x01000000_has_its_checksum_verified() {
        let message = Message::new(Command::Wrte, 1, 2, &b"ok\n"[..]);
        let right = message.encode(MAX_BODY, true).expect("encodes");
        let mut decoder = Decoder::new(MAX_BODY);
        decoder.set_version(VERSION_WITH_CHECKSUM);
        assert_eq!(decode(&mut decoder, &right).expect("decodes"), [message]);

        let command = Command::Wrte.value();
        for (case, sum) in [("a wrong sum", 0xe5), ("no sum", 0)] {
            let mut wrong = raw(command, 3, sum, !command);
            wrong.extend_from_slice(b"ok\n");
            let mut decoder = Decoder::new(MAX_BODY);
            decoder.set_version(VERSION_WITH_CHECKSUM);
            let error = protocol_error(decode(&mut decoder, &wrong));
            assert_eq!(error, ProtocolError::BadChecksum { command }, "{case}");
        }
    }

    #[test]
    fn a_tv_of_version_0x01000001_has_its_checksum_ignored() {
        let command = Command::Wrte.value();
        let mut bytes = raw(command, 3, 0x1234, !command);
        bytes.extend_from_slice(b"ok\n");
        let mut decoder = Decoder::new(MAX_BODY);
        decoder.set_version(VERSION);
        let messages = decode(&mut decoder, &bytes).expect("decodes");
        assert_eq!(messages[0].body, &b"ok\n"[..]);
        // A later version as well.
        let mut decoder = Decoder::new(MAX_BODY);
        decoder.set_version(0x0100_0002);
        assert_eq!(decode(&mut decoder, &bytes).expect("decodes").len(), 1);
    }

    #[test]
    fn before_the_version_is_known_a_checksum_that_is_not_0_is_verified() {
        let command = Command::Auth.value();
        let token = [9u8; 20];
        // (case, checksum, accepted)
        let cases = [
            ("0, as a later TV sends it", 0, true),
            ("the sum, as a TV of 0x01000000 sends it", 180, true),
            ("a wrong sum", 181, false),
        ];
        for (case, sum, accepted) in cases {
            let mut bytes = raw(command, 20, sum, !command);
            bytes.extend_from_slice(&token);
            let result = decode(&mut Decoder::new(MAX_BODY), &bytes);
            assert_eq!(result.is_ok(), accepted, "{case}: {result:?}");
        }
    }

    #[test]
    fn checksums_are_required_before_version_0x01000001() {
        assert!(checksum_required(VERSION_WITH_CHECKSUM));
        assert!(!checksum_required(VERSION));
        assert!(!checksum_required(0x0100_0002));
        assert_eq!(checksum(b""), 0);
        assert_eq!(checksum(&[0xff; 3]), 765);
    }

    #[test]
    fn an_unknown_command_is_skipped_with_its_body() {
        let unknown = u32::from_le_bytes(*b"SYNC");
        let mut bytes = raw(unknown, 5, 0, !unknown);
        bytes.extend_from_slice(b"hello");
        let next = Message::new(Command::Okay, 3, 4, Bytes::new());
        bytes.extend(next.encode(MAX_BODY, false).expect("encodes"));
        // Byte by byte, so the skip waits for its body.
        let mut decoder = Decoder::new(MAX_BODY);
        let mut messages = Vec::new();
        for byte in &bytes {
            messages.extend(decode(&mut decoder, &[*byte]).expect("decodes"));
        }
        assert_eq!(messages, [next]);
        assert_eq!(decoder.buffered(), 0);
    }

    #[test]
    fn an_unknown_command_with_a_bad_header_ends_the_connection() {
        let unknown = u32::from_le_bytes(*b"SYNC");
        let error = protocol_error(decode(
            &mut Decoder::new(MAX_BODY),
            &raw(unknown, 5, 0, unknown),
        ));
        assert!(matches!(error, ProtocolError::BadMagic { .. }), "{error:?}");
        let error = protocol_error(decode(
            &mut Decoder::new(MAX_BODY),
            &raw(unknown, 262_145, 0, !unknown),
        ));
        assert!(
            matches!(error, ProtocolError::BodyTooLong { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn messages_in_pieces_and_two_in_one_read() {
        let first = Message::new(Command::Wrte, 1, 2, vec![0x5a; 300]);
        let second = Message::new(Command::Clse, 1, 2, Bytes::new());
        let mut bytes = first.encode(MAX_BODY, false).expect("encodes");
        bytes.extend(second.encode(MAX_BODY, false).expect("encodes"));
        let both = decode(&mut Decoder::new(MAX_BODY), &bytes).expect("decodes");
        assert_eq!(both, [first.clone(), second.clone()]);
        let mut decoder = Decoder::new(MAX_BODY);
        let mut messages = Vec::new();
        for chunk in bytes.chunks(7) {
            messages.extend(decode(&mut decoder, chunk).expect("decodes"));
        }
        assert_eq!(messages, [first, second]);
    }

    #[test]
    fn the_largest_body_of_the_connection_is_the_smaller_announcement() {
        assert_eq!(connection_max_body(4096), Ok(4096));
        assert_eq!(connection_max_body(4096 * 1024), Ok(MAX_BODY));
        assert_eq!(connection_max_body(262_144), Ok(MAX_BODY));
        for announced in [0, 4095] {
            assert_eq!(
                connection_max_body(announced),
                Err(Error::Protocol(ProtocolError::PeerBodyTooSmall {
                    announced,
                    minimum: MIN_PEER_BODY
                }))
            );
        }
    }

    // --- Property (task 1.4) ---

    fn any_message() -> impl Strategy<Value = Message> {
        (
            prop::sample::select(Command::ALL.to_vec()),
            any::<u32>(),
            any::<u32>(),
            prop::collection::vec(any::<u8>(), 0..3000),
        )
            .prop_map(|(command, arg0, arg1, body)| Message::new(command, arg0, arg1, body))
    }

    /// The points at which a stream of `len` bytes is cut, both ends included.
    fn points(cuts: &[prop::sample::Index], len: usize) -> Vec<usize> {
        let mut points: Vec<usize> = cuts.iter().map(|i| i.index(len + 1)).collect();
        points.push(0);
        points.push(len);
        points.sort_unstable();
        points
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        #[test]
        fn any_sequence_split_at_any_points_decodes_to_the_same_sequence(
            messages in prop::collection::vec(any_message(), 1..12),
            with_checksum in any::<bool>(),
            cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..20),
        ) {
            let mut stream = Vec::new();
            for message in &messages {
                message.encode_into(&mut stream, MAX_BODY, with_checksum).expect("encodes");
            }
            let mut decoder = Decoder::new(MAX_BODY);
            decoder.set_version(if with_checksum { VERSION_WITH_CHECKSUM } else { VERSION });
            let mut decoded = Vec::new();
            for pair in points(&cuts, stream.len()).windows(2) {
                decoded.extend(decode(&mut decoder, &stream[pair[0]..pair[1]]).expect("decodes"));
            }
            prop_assert_eq!(decoder.buffered(), 0);
            prop_assert_eq!(decoded, messages);
        }

        #[test]
        fn unknown_commands_anywhere_in_a_split_sequence_are_skipped(
            messages in prop::collection::vec(any_message(), 1..8),
            unknown in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..500), 0..8),
            cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..20),
        ) {
            let other = u32::from_le_bytes(*b"SYNC");
            let mut stream = Vec::new();
            for (i, message) in messages.iter().enumerate() {
                if let Some(body) = unknown.get(i) {
                    let len = u32::try_from(body.len()).expect("small");
                    stream.extend(raw(other, len, 0, !other));
                    stream.extend(body);
                }
                message.encode_into(&mut stream, MAX_BODY, false).expect("encodes");
            }
            let mut decoder = Decoder::new(MAX_BODY);
            let mut decoded = Vec::new();
            for pair in points(&cuts, stream.len()).windows(2) {
                decoded.extend(decode(&mut decoder, &stream[pair[0]..pair[1]]).expect("decodes"));
            }
            prop_assert_eq!(decoder.buffered(), 0);
            prop_assert_eq!(decoded, messages);
        }
    }
}

//! The packets of the separated shell protocol `shell_v2` (design D7 of the change
//! adb-protocol), and the quoting of an argument for the TV's shell, without I/O.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! A stream to `shell,v2,raw:<command>` carries packets in both directions: one byte for the
//! kind, the length of the data as a little-endian `u32`, the data.
//!
//! | Kind | Value | Direction | Data |
//! |---|---|---|---|
//! | standard input | 0 | to the TV | bytes for the command |
//! | standard output | 1 | from the TV | bytes of the command |
//! | standard error | 2 | from the TV | bytes of the command |
//! | exit | 3 | from the TV | one byte, the exit code |
//! | close standard input | 4 | to the TV | none |
//! | window size | 5 | to the TV | the size of a terminal; never sent, ignored if received |
//!
//! The packets do not follow the bodies of the `WRTE` messages that carry them: a packet may be
//! cut across bodies, and a body may hold several. [`PacketDecoder`] finds them regardless.
//!
//! **No packet is held whole.** The data of an output packet is handed out in the pieces it
//! arrives in, as parts of the received body without a copy; only the five bytes of a header are
//! kept across bodies. So the length of a packet needs no bound of its own: what the TV can send
//! at once is bounded by the connection's largest body and the flow control of the stream
//! (design D6), and what a command may write in total by its caller. AOSP's own reader of the
//! packets does the same: a packet longer than its buffer is read in parts.

use bytes::{BufMut, Bytes, BytesMut};

/// The length of a packet's header: the kind and the length of the data.
pub const PACKET_HEADER_LEN: usize = 5;

/// The kind of a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PacketKind {
    /// Standard input of the command, to the TV.
    Stdin = 0,
    /// Standard output of the command, from the TV.
    Stdout = 1,
    /// Standard error of the command, from the TV.
    Stderr = 2,
    /// The command ended, from the TV; the data is the exit code.
    Exit = 3,
    /// Standard input is closed, to the TV; no data.
    CloseStdin = 4,
    /// The size of a terminal, to the TV. The client never sends it, and ignores it if received.
    WindowSize = 5,
}

impl PacketKind {
    /// The kind of the byte, if it is one.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::Stdin,
            1 => Self::Stdout,
            2 => Self::Stderr,
            3 => Self::Exit,
            4 => Self::CloseStdin,
            5 => Self::WindowSize,
            _ => return None,
        })
    }
}

/// The channel of a command's output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Standard output; on a TV without `shell_v2` the combined output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// What the TV's packets say, piece by piece.
#[derive(Clone, PartialEq, Eq)]
pub enum Piece {
    /// A piece of output, never empty. One packet can come as several pieces.
    Output(Channel, Bytes),
    /// The command ended with this exit code.
    Exit(u8),
}

/// Never prints the output (design D11).
impl std::fmt::Debug for Piece {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Output(channel, data) => write!(f, "Output({channel:?}, {} bytes)", data.len()),
            Self::Exit(code) => write!(f, "Exit({code})"),
        }
    }
}

/// A packet the TV must not send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketError {
    /// An exit packet without its code.
    EmptyExit,
}

/// The packet whose data is being read.
#[derive(Debug, Clone, Copy)]
struct Current {
    /// The kind byte; an unknown kind is skipped.
    kind: u8,
    /// The bytes of the data still to come.
    left: u32,
    /// Whether none of the data has come yet.
    first: bool,
}

/// Finds the packets of the TV in the bodies of a stream, however they are cut.
///
/// Output comes as [`Piece::Output`], a part of the body without a copy; the exit code as
/// [`Piece::Exit`], taken from the first byte of its packet (AOSP sends one). Packets of
/// another kind, the window size among them, are skipped with their data.
#[derive(Default)]
pub struct PacketDecoder {
    /// The bytes of a header that is not complete.
    header: [u8; PACKET_HEADER_LEN],
    header_len: usize,
    current: Option<Current>,
}

/// Never prints the bytes of a header it holds: they are bytes of the command's stream (design
/// D11).
impl std::fmt::Debug for PacketDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PacketDecoder")
            .field("header_len", &self.header_len)
            .field("current", &self.current)
            .finish()
    }
}

impl PacketDecoder {
    /// A decoder at the start of a stream.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the next body of the stream and adds what it holds to `out`, in order.
    ///
    /// # Errors
    ///
    /// [`PacketError::EmptyExit`] for an exit packet without data. The packets that came
    /// before it in the body are in `out`.
    pub fn push(&mut self, mut data: Bytes, out: &mut Vec<Piece>) -> Result<(), PacketError> {
        while !data.is_empty() {
            let Some(current) = &mut self.current else {
                let n = (PACKET_HEADER_LEN - self.header_len).min(data.len());
                self.header[self.header_len..self.header_len + n].copy_from_slice(&data[..n]);
                self.header_len += n;
                data = data.slice(n..);
                if self.header_len == PACKET_HEADER_LEN {
                    self.header_len = 0;
                    self.start()?;
                }
                continue;
            };
            let n = current
                .left
                .min(u32::try_from(data.len()).unwrap_or(u32::MAX));
            let piece = data.split_to(n as usize);
            let first = current.first;
            current.first = false;
            current.left -= n;
            let kind = current.kind;
            if current.left == 0 {
                self.current = None;
            }
            match PacketKind::from_byte(kind) {
                Some(PacketKind::Stdout) => out.push(Piece::Output(Channel::Stdout, piece)),
                Some(PacketKind::Stderr) => out.push(Piece::Output(Channel::Stderr, piece)),
                Some(PacketKind::Exit) if first => out.push(Piece::Exit(piece[0])),
                _ => {}
            }
        }
        Ok(())
    }

    /// A header is complete: the packet starts.
    fn start(&mut self) -> Result<(), PacketError> {
        let [kind, length @ ..] = self.header;
        let left = u32::from_le_bytes(length);
        if left == 0 {
            if kind == PacketKind::Exit as u8 {
                return Err(PacketError::EmptyExit);
            }
            // Nothing to read; an empty output packet gives no piece.
            return Ok(());
        }
        self.current = Some(Current {
            kind,
            left,
            first: true,
        });
        Ok(())
    }
}

/// Adds one packet of `kind` with `data` to `out`. Data over 4 GiB, which no connection carries,
/// is cut to what the length can say.
pub fn encode_packet(kind: PacketKind, data: &[u8], out: &mut BytesMut) {
    let len = u32::try_from(data.len()).unwrap_or(u32::MAX);
    out.reserve(PACKET_HEADER_LEN + data.len());
    out.put_u8(kind as u8);
    out.put_u32_le(len);
    out.put_slice(&data[..len as usize]);
}

/// Standard input `data` as packets whose data is at most `max_data` bytes each, followed by
/// the close of standard input if `close` is set. No data and no close is no bytes.
#[must_use]
pub fn stdin_packets(data: &[u8], max_data: usize, close: bool) -> Bytes {
    let max_data = max_data.max(1);
    let packets = data.len().div_ceil(max_data) + usize::from(close);
    let mut out = BytesMut::with_capacity(data.len() + packets * PACKET_HEADER_LEN);
    for chunk in data.chunks(max_data) {
        encode_packet(PacketKind::Stdin, chunk, &mut out);
    }
    if close {
        encode_packet(PacketKind::CloseStdin, &[], &mut out);
    }
    out.freeze()
}

/// Quotes one argument for the TV's shell: in single quotes, with every `'` as `'\''`, so the
/// shell takes the text as one word, as it is. An empty text gives `''`.
///
/// ```
/// use adb_client::core::shell::quote;
///
/// assert_eq!(quote("it's here"), r"'it'\''s here'");
/// let command = format!("ls -l {}", quote("/sdcard/My Movies"));
/// assert_eq!(command, "ls -l '/sdcard/My Movies'");
/// ```
#[must_use]
pub fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if c == '\'' {
            quoted.push_str(r"'\''");
        } else {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

/// The program of a command, for the log: its first word, if it looks like the name or path of a
/// program; empty otherwise, for example for `KEY=value command` (design D11). A command's
/// arguments are never logged.
#[must_use]
pub fn program_of(command: &str) -> &str {
    let word = command.split_ascii_whitespace().next().unwrap_or("");
    let plain = word
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b'+'));
    if plain && word.len() <= 64 { word } else { "" }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn packet(kind: u8, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![kind];
        bytes.extend_from_slice(&u32::try_from(data.len()).expect("small").to_le_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    fn decode(bodies: &[&[u8]]) -> Result<Vec<Piece>, PacketError> {
        let mut decoder = PacketDecoder::new();
        let mut out = Vec::new();
        for body in bodies {
            decoder.push(Bytes::copy_from_slice(body), &mut out)?;
        }
        Ok(out)
    }

    fn stdout(data: &'static [u8]) -> Piece {
        Piece::Output(Channel::Stdout, Bytes::from_static(data))
    }

    fn stderr(data: &'static [u8]) -> Piece {
        Piece::Output(Channel::Stderr, Bytes::from_static(data))
    }

    #[test]
    fn the_kinds_have_the_values_of_aosp() {
        let kinds = [
            PacketKind::Stdin,
            PacketKind::Stdout,
            PacketKind::Stderr,
            PacketKind::Exit,
            PacketKind::CloseStdin,
            PacketKind::WindowSize,
        ];
        for (value, kind) in kinds.into_iter().enumerate() {
            let byte = u8::try_from(value).expect("small");
            assert_eq!(kind as u8, byte);
            assert_eq!(PacketKind::from_byte(byte), Some(kind));
        }
        assert_eq!(PacketKind::from_byte(6), None);
        assert_eq!(PacketKind::from_byte(255), None);
    }

    #[test]
    fn a_packet_is_its_kind_its_length_and_its_data() {
        let mut out = BytesMut::new();
        encode_packet(PacketKind::Stdin, b"hello", &mut out);
        assert_eq!(&out[..], b"\x00\x05\x00\x00\x00hello");
        out.clear();
        encode_packet(PacketKind::CloseStdin, b"", &mut out);
        assert_eq!(&out[..], b"\x04\x00\x00\x00\x00");
    }

    #[test]
    fn standard_input_is_cut_into_packets_and_closed() {
        let bytes = stdin_packets(b"abcdefg", 3, true);
        let mut expected = packet(0, b"abc");
        expected.extend(packet(0, b"def"));
        expected.extend(packet(0, b"g"));
        expected.extend(packet(4, b""));
        assert_eq!(&bytes[..], &expected[..]);
        assert_eq!(&stdin_packets(b"", 3, true)[..], &packet(4, b"")[..]);
        assert!(stdin_packets(b"", 3, false).is_empty());
        assert_eq!(&stdin_packets(b"ab", 3, false)[..], &packet(0, b"ab")[..]);
    }

    #[test]
    fn output_error_text_and_exit_are_told_apart() {
        let mut body = packet(1, b"hello\n");
        body.extend(packet(2, b"warning\n"));
        body.extend(packet(3, &[7]));
        assert_eq!(
            decode(&[&body]),
            Ok(vec![
                stdout(b"hello\n"),
                stderr(b"warning\n"),
                Piece::Exit(7)
            ])
        );
    }

    #[test]
    fn a_packet_cut_across_bodies_comes_in_pieces() {
        let body = packet(1, b"abcdef");
        // In the header, and in the data.
        let pieces = decode(&[&body[..2], &body[2..7], &body[7..]]).expect("decodes");
        assert_eq!(pieces, [stdout(b"ab"), stdout(b"cdef")]);
        let exit = packet(3, &[0]);
        assert_eq!(
            decode(&[&exit[..4], &exit[4..5], &exit[5..]]),
            Ok(vec![Piece::Exit(0)])
        );
    }

    #[test]
    fn other_kinds_and_empty_packets_are_skipped() {
        let mut body = packet(5, b"\x00\x18\x00\x50\x00\x00\x00\x00");
        body.extend(packet(0, b"echoed input"));
        body.extend(packet(4, b""));
        body.extend(packet(1, b""));
        body.extend(packet(200, b"from a later version"));
        body.extend(packet(1, b"after"));
        assert_eq!(decode(&[&body]), Ok(vec![stdout(b"after")]));
    }

    #[test]
    fn an_exit_packet_gives_its_first_byte() {
        let body = packet(3, &[3, 9, 9]);
        assert_eq!(decode(&[&body[..6], &body[6..]]), Ok(vec![Piece::Exit(3)]));
    }

    #[test]
    fn an_exit_packet_without_its_code_is_an_error() {
        let mut body = packet(1, b"out");
        body.extend(packet(3, b""));
        let mut decoder = PacketDecoder::new();
        let mut out = Vec::new();
        assert_eq!(
            decoder.push(Bytes::from(body), &mut out),
            Err(PacketError::EmptyExit)
        );
        assert_eq!(out, [stdout(b"out")]);
    }

    #[test]
    fn the_debug_output_of_the_decoder_shows_no_bytes_of_the_stream() {
        let mut decoder = PacketDecoder::new();
        let mut out = Vec::new();
        // Three bytes of a header are held: on a stream that is not in step, they are output.
        decoder
            .push(Bytes::from_static(&[201, 202, 203]), &mut out)
            .expect("decodes");
        let text = format!("{decoder:?}");
        assert!(!text.contains("20"), "{text}");
        assert!(text.contains("header_len: 3"), "{text}");
    }

    #[test]
    fn a_long_packet_is_not_held_whole() {
        // The length announces 4 GiB less one; the pieces come as they arrive.
        let mut decoder = PacketDecoder::new();
        let mut out = Vec::new();
        let header = [1u8, 0xff, 0xff, 0xff, 0xff];
        decoder
            .push(Bytes::copy_from_slice(&header), &mut out)
            .expect("decodes");
        for _ in 0..3 {
            decoder
                .push(Bytes::from(vec![b'x'; 1000]), &mut out)
                .expect("decodes");
        }
        assert_eq!(out.len(), 3);
        assert!(
            out.iter()
                .all(|p| matches!(p, Piece::Output(Channel::Stdout, d) if d.len() == 1000))
        );
    }

    #[test]
    fn quoting_keeps_any_text_one_word() {
        assert_eq!(quote(""), "''");
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote("two words"), "'two words'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("''"), r"''\'''\'''");
        assert_eq!(quote("a\nb\r\n"), "'a\nb\r\n'");
        assert_eq!(
            quote("$HOME `id` \"x\" \\ ; & |"),
            "'$HOME `id` \"x\" \\ ; & |'"
        );
        assert_eq!(quote("Grüße"), "'Grüße'");
    }

    #[test]
    fn the_log_gets_the_program_of_a_command_only() {
        assert_eq!(program_of("dumpsys media_session"), "dumpsys");
        assert_eq!(program_of("  /system/bin/sh -c x"), "/system/bin/sh");
        assert_eq!(program_of("cat > '/data/local/tmp/x.tmp' && rm"), "cat");
        assert_eq!(program_of("TOKEN=secret am start"), "");
        assert_eq!(program_of("'quoted program' x"), "");
        assert_eq!(program_of(""), "");
        assert_eq!(program_of(&"a".repeat(65)), "");
    }

    /// One packet of the TV for the property test.
    fn any_packet() -> impl Strategy<Value = (u8, Vec<u8>)> {
        prop_oneof![
            (1u8..=2, proptest::collection::vec(any::<u8>(), 0..300)),
            (Just(3u8), proptest::collection::vec(any::<u8>(), 1..3)),
            (
                prop_oneof![Just(0u8), Just(4u8), Just(5u8), 6u8..=255],
                proptest::collection::vec(any::<u8>(), 0..20)
            ),
        ]
    }

    /// The pieces with adjacent output of one channel joined: how they are cut does not matter.
    fn joined(pieces: Vec<Piece>) -> Vec<Piece> {
        let mut out: Vec<Piece> = Vec::new();
        for piece in pieces {
            if let (Some(Piece::Output(last, data)), Piece::Output(channel, more)) =
                (out.last_mut(), &piece)
                && last == channel
            {
                let mut both = data.to_vec();
                both.extend_from_slice(more);
                *data = Bytes::from(both);
                continue;
            }
            out.push(piece);
        }
        out
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(300))]

        #[test]
        fn packets_are_found_however_the_bodies_are_cut(
            packets in proptest::collection::vec(any_packet(), 0..12),
            cuts in proptest::collection::vec(any::<prop::sample::Index>(), 0..10),
        ) {
            let mut stream = Vec::new();
            let mut expected = Vec::new();
            for (kind, data) in &packets {
                stream.extend(packet(*kind, data));
                match kind {
                    1 if !data.is_empty() => {
                        expected.push(Piece::Output(Channel::Stdout, Bytes::from(data.clone())));
                    }
                    2 if !data.is_empty() => {
                        expected.push(Piece::Output(Channel::Stderr, Bytes::from(data.clone())));
                    }
                    3 => expected.push(Piece::Exit(data[0])),
                    _ => {}
                }
            }
            let mut points: Vec<usize> = cuts.iter().map(|i| i.index(stream.len() + 1)).collect();
            points.push(0);
            points.push(stream.len());
            points.sort_unstable();
            let bodies: Vec<&[u8]> = points.windows(2).map(|w| &stream[w[0]..w[1]]).collect();
            let pieces = decode(&bodies).expect("decodes");
            prop_assert!(pieces.iter().all(|p| !matches!(p, Piece::Output(_, d) if d.is_empty())));
            prop_assert_eq!(joined(pieces), joined(expected));
        }
    }
}

//! The lines of the helper program (design D10 of the change adb-helper): lines from bytes
//! however they are cut, the words of a line, the encoding of a value, and Base64. Without I/O.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! One line is one message:
//!
//! ```text
//! <n> app package=com.example.video activity=com.example.video.MainActivity label=Example%20Video banner=1
//! - foreground package=com.example.video activity=com.example.video.MainActivity interactive=1
//! <n> data iVBORw0KGgo=
//! ```
//!
//! - A line is printable ASCII (the bytes `0x20` to `0x7E`) and ends with a line feed. With its
//!   end it is at most [`LINE_MAX`] bytes.
//! - Its words are separated by one space. The first is the number of the request it belongs to,
//!   or `-` for what the helper says by itself; the second is its kind; the others are
//!   `key=value`, a key at most once. The one exception is the third word of a `data` line, which
//!   is Base64.
//! - A value is text in UTF-8 with every byte other than ASCII letters, digits and `- . _ ~ / : ,`
//!   written as `%XX`.
//!
//! What a helper writes is not trusted: nothing here panics for any bytes, and nothing keeps
//! more than one line.

use std::collections::HashSet;
use std::fmt::{self, Write as _};

/// The most bytes of a line with its line feed: 16 KiB. A helper that writes more without a line
/// end has broken the protocol.
pub const LINE_MAX: usize = 16 * 1024;

/// The most bytes of an image in one `data` line: 6144, which are 8192 characters of Base64.
pub const DATA_MAX: usize = 6144;

/// The largest number of a request.
pub const REQUEST_MAX: u32 = u32::MAX;

/// Why the bytes of the helper are not lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineError {
    /// More than [`LINE_MAX`] bytes without a line end.
    TooLong,
    /// A byte that is not printable ASCII.
    NotPrintable,
}

/// Finds the lines in the bytes of the helper's output, however they are cut. It keeps the part
/// of one line at most, so never more than [`LINE_MAX`] bytes.
#[derive(Debug, Default)]
pub struct LineReader {
    /// The line being read, without its end.
    line: Vec<u8>,
    /// The bytes cannot be read as lines any more.
    broken: Option<LineError>,
}

impl LineReader {
    /// A reader at the start of a line.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes bytes from the front of `input`, up to the end of the next line, and returns that
    /// line without its line feed. `None` when `input` ended inside a line: all of it was taken,
    /// and the line goes on with the next bytes.
    ///
    /// Call it again for the lines that are left in `input`.
    ///
    /// # Errors
    ///
    /// [`LineError`] for a line over [`LINE_MAX`] and for a byte that is not printable ASCII.
    /// The bytes cannot be read any further: `input` is emptied, and every later call returns
    /// the same error.
    pub fn next_line(&mut self, input: &mut &[u8]) -> Result<Option<String>, LineError> {
        if let Some(error) = self.broken {
            *input = &[];
            return Err(error);
        }
        // The bytes the line may still get: a line is at most `LINE_MAX` with its end.
        let room = LINE_MAX - 1 - self.line.len();
        for (index, &byte) in input.iter().enumerate() {
            if byte == b'\n' {
                self.line.extend_from_slice(&input[..index]);
                *input = &input[index + 1..];
                let line = std::mem::take(&mut self.line);
                // Every byte was checked to be ASCII.
                return Ok(Some(String::from_utf8(line).unwrap_or_default()));
            }
            let error = if !matches!(byte, b' '..=b'~') {
                LineError::NotPrintable
            } else if index >= room {
                LineError::TooLong
            } else {
                continue;
            };
            self.line = Vec::new();
            self.broken = Some(error);
            *input = &[];
            return Err(error);
        }
        self.line.extend_from_slice(input);
        *input = &[];
        Ok(None)
    }

    /// The bytes of the line being read: less than [`LINE_MAX`].
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.line.len()
    }
}

/// Whom a line belongs to: its first word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// `-`: the helper says it by itself.
    Helper,
    /// The request with this number, 1 to [`REQUEST_MAX`].
    Request(u32),
}

/// A line in its words. Its `Debug` output shows the sizes of the kind and of what follows it,
/// and nothing of the line (design D17).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Words<'a> {
    /// The first word.
    pub origin: Origin,
    /// The second word: `[a-z][a-z0-9-]*`.
    pub kind: &'a str,
    /// What follows the space after the kind; empty if the line ends with its kind.
    pub rest: &'a str,
}

/// Splits a line without its end into its first two words and the rest. `None` for a line that
/// does not start with `-` or a request number and a kind.
#[must_use]
pub fn words(line: &str) -> Option<Words<'_>> {
    let (first, after) = line.split_once(' ')?;
    let origin = if first == "-" {
        Origin::Helper
    } else {
        Origin::Request(request_number(first)?)
    };
    let (kind, rest) = match after.split_once(' ') {
        // A space is followed by a word.
        Some((_, "")) => return None,
        Some((kind, rest)) => (kind, rest),
        None => (after, ""),
    };
    is_kind(kind).then_some(Words { origin, kind, rest })
}

/// A request number as it is written: decimal, 1 to [`REQUEST_MAX`], no sign, no leading zero.
fn request_number(word: &str) -> Option<u32> {
    let number = unsigned(word)?;
    u32::try_from(number).ok().filter(|&number| number >= 1)
}

fn is_kind(word: &str) -> bool {
    let mut bytes = word.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_key(word: &str) -> bool {
    let mut bytes = word.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// A whole number without a sign as it is written: decimal digits, no leading zero. `None` for
/// anything else, and for a number over `u64`.
#[must_use]
pub fn unsigned(word: &str) -> Option<u64> {
    let plain = !word.is_empty()
        && word.len() <= 20
        && word.bytes().all(|b| b.is_ascii_digit())
        && (word.len() == 1 || !word.starts_with('0'));
    if !plain {
        return None;
    }
    word.parse().ok()
}

/// A whole number as it is written: [`unsigned`], or `-` and one that is not 0. `None` for
/// anything else, and for a number outside `i64`.
#[must_use]
pub fn signed(word: &str) -> Option<i64> {
    match word.strip_prefix('-') {
        Some(digits) => {
            let number = unsigned(digits).filter(|&number| number > 0)?;
            0_i64.checked_sub_unsigned(number)
        }
        None => i64::try_from(unsigned(word)?).ok(),
    }
}

impl fmt::Debug for Words<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Words {{ origin: {:?}, kind: {} bytes, rest: {} bytes }}",
            self.origin,
            self.kind.len(),
            self.rest.len()
        )
    }
}

/// The `key=value` words of a line, as they are written. Its `Debug` output shows how many
/// there are and their size, and no key and no value (design D17).
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Fields<'a> {
    fields: Vec<(&'a str, &'a str)>,
}

impl fmt::Debug for Fields<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes: usize = self
            .fields
            .iter()
            .map(|(key, value)| key.len() + value.len())
            .sum();
        write!(f, "Fields({} of {bytes} bytes)", self.fields.len())
    }
}

impl<'a> Fields<'a> {
    /// Reads the words after the kind of a line ([`Words::rest`]). `None` if a word is not
    /// `key=value` with a key of `[a-z][a-z0-9_]*`, if a key comes twice, or if two spaces
    /// follow each other.
    #[must_use]
    pub fn parse(rest: &'a str) -> Option<Self> {
        let mut fields = Vec::new();
        if rest.is_empty() {
            return Some(Self { fields });
        }
        let mut seen = HashSet::new();
        for word in rest.split(' ') {
            let (key, value) = word.split_once('=')?;
            if !is_key(key) || !seen.insert(key) {
                return None;
            }
            fields.push((key, value));
        }
        Some(Self { fields })
    }

    /// The value of `key` as it is written, still encoded; `None` if the line does not have the
    /// key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.fields
            .iter()
            .find_map(|(name, value)| (*name == key).then_some(*value))
    }

    /// The number of words.
    #[must_use]
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// Whether the line has no `key=value` word.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

/// Whether a byte of a value is written as it is.
fn is_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':' | b',')
}

/// Appends `value` to `out` as the value of a key: every byte other than ASCII letters, digits
/// and `- . _ ~ / : ,` as `%XX` with upper-case digits.
pub fn encode(value: &str, out: &mut String) {
    for byte in value.bytes() {
        if is_plain(byte) {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` does not fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

/// Reads the value of a key. `%XX` is read with digits of either case, also where the byte could
/// stand as it is. Bytes that are not UTF-8 become the replacement character.
///
/// `None` for a value with a byte that has to be written as `%XX`, and for a `%` without its two
/// digits.
#[must_use]
pub fn decode(raw: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(raw.len());
    let mut rest = raw.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        if byte == b'%' {
            let (digits, after) = after.split_first_chunk::<2>()?;
            bytes.push(hex_digit(digits[0])? << 4 | hex_digit(digits[1])?);
            rest = after;
        } else if is_plain(byte) {
            bytes.push(byte);
            rest = after;
        } else {
            return None;
        }
    }
    Some(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    })
}

/// The value of a hexadecimal digit of either case.
#[must_use]
pub fn hex_digit(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

/// The value of a character of the standard Base64 alphabet.
fn base64_value(character: u8) -> Option<u8> {
    match character {
        b'A'..=b'Z' => Some(character - b'A'),
        b'a'..=b'z' => Some(character - b'a' + 26),
        b'0'..=b'9' => Some(character - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes standard Base64 with padding, as one `data` line holds it, into at most `max` bytes.
///
/// `None` for text that is not a whole number of groups of four characters, for a character
/// outside the alphabet, for padding anywhere but at the end, for a last group whose unused bits
/// are not zero, and for more than `max` bytes. Nothing is allocated for a text that is too long.
#[must_use]
pub fn base64_decode(text: &str, max: usize) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let padding = text.iter().rev().take_while(|&&c| c == b'=').count();
    if padding > 2 {
        return None;
    }
    let len = (text.len() / 4 * 3).checked_sub(padding)?;
    if len > max {
        return None;
    }
    let mut bytes = Vec::with_capacity(len);
    let (full, last) = text.split_at(text.len() - if padding > 0 { 4 } else { 0 });
    for group in full.as_chunks::<4>().0 {
        let bits = group_bits(group)?;
        bytes.extend_from_slice(&[(bits >> 16) as u8, (bits >> 8) as u8, bits as u8]);
    }
    if let Some(data) = last.get(..4 - padding).filter(|data| !data.is_empty()) {
        let bits = group_bits(data)? << (6 * padding);
        // One character of padding leaves 2 bits unused, two leave 4: they are zero.
        let unused = if padding == 1 { 0xff } else { 0xffff };
        if bits & unused != 0 {
            return None;
        }
        bytes.push((bits >> 16) as u8);
        if padding == 1 {
            bytes.push((bits >> 8) as u8);
        }
    }
    Some(bytes)
}

/// The bits of up to four characters of the alphabet, six each, the first highest.
fn group_bits(characters: &[u8]) -> Option<u32> {
    characters.iter().try_fold(0_u32, |bits, &character| {
        Some(bits << 6 | u32::from(base64_value(character)?))
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// Review finding M1.
    #[test]
    fn the_debug_output_of_a_line_in_its_words_shows_no_text() {
        let words = words("7 app package=com.example.qx7secret label=qx7secret").expect("words");
        let fields = Fields::parse(words.rest).expect("fields");
        let text = format!("{words:?} {fields:?}");
        assert!(!text.contains("qx7") && !text.contains("label"), "{text}");
        assert_eq!(
            text,
            "Words { origin: Request(7), kind: 3 bytes, rest: 45 bytes } Fields(2 of 42 bytes)"
        );
    }

    /// Every line of `input`, and how the reading ended.
    fn lines_of(reader: &mut LineReader, mut input: &[u8]) -> (Vec<String>, Option<LineError>) {
        let mut lines = Vec::new();
        loop {
            match reader.next_line(&mut input) {
                Ok(Some(line)) => lines.push(line),
                Ok(None) => {
                    assert!(
                        input.is_empty(),
                        "all of a part without a line end is taken"
                    );
                    return (lines, None);
                }
                Err(error) => {
                    assert!(input.is_empty());
                    return (lines, Some(error));
                }
            }
        }
    }

    /// Standard Base64 with padding, for the tests of the decoder.
    fn base64(data: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let group = chunk
                .iter()
                .chain(std::iter::repeat(&0))
                .take(3)
                .fold(0_usize, |group, &byte| group << 8 | usize::from(byte));
            for position in 0..4 {
                if position <= chunk.len() {
                    out.push(char::from(ALPHABET[(group >> (18 - 6 * position)) & 0x3f]));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[test]
    fn lines_are_found_in_one_piece_of_bytes() {
        let mut reader = LineReader::new();
        let (lines, error) = lines_of(&mut reader, b"- hello v=1\n1 ok\n\n2 ok count=0\n3 da");
        assert_eq!(lines, ["- hello v=1", "1 ok", "", "2 ok count=0"]);
        assert_eq!(error, None);
        assert_eq!(reader.buffered(), 4);
        let (lines, _) = lines_of(&mut reader, b"ta AA==\n");
        assert_eq!(lines, ["3 data AA=="]);
        assert_eq!(reader.buffered(), 0);
    }

    #[test]
    fn a_line_is_taken_one_at_a_time() {
        let mut reader = LineReader::new();
        let mut input: &[u8] = b"1 ok\n2 ok\n3";
        assert_eq!(reader.next_line(&mut input), Ok(Some("1 ok".to_owned())));
        assert_eq!(input, b"2 ok\n3");
        assert_eq!(reader.next_line(&mut input), Ok(Some("2 ok".to_owned())));
        assert_eq!(reader.next_line(&mut input), Ok(None));
        assert!(input.is_empty());
        assert_eq!(reader.next_line(&mut input), Ok(None));
    }

    #[test]
    fn a_line_of_the_limit_is_read_and_one_byte_more_is_not() {
        // 16 KiB with its end.
        let mut longest = vec![b'a'; LINE_MAX - 1];
        longest.push(b'\n');
        let mut reader = LineReader::new();
        let (lines, error) = lines_of(&mut reader, &longest);
        assert_eq!((lines.len(), error), (1, None));
        assert_eq!(lines[0].len(), LINE_MAX - 1);

        let mut longer = vec![b'a'; LINE_MAX];
        longer.push(b'\n');
        let mut reader = LineReader::new();
        let (lines, error) = lines_of(&mut reader, &longer);
        assert_eq!((lines.len(), error), (0, Some(LineError::TooLong)));
    }

    #[test]
    fn a_line_that_does_not_end_is_refused_at_the_limit_whatever_the_pieces() {
        for piece in [1, 7, 4096, LINE_MAX - 1, LINE_MAX, 3 * LINE_MAX] {
            let mut reader = LineReader::new();
            let mut taken = 0;
            let error = loop {
                let bytes = vec![b'x'; piece];
                let mut input = &bytes[..];
                match reader.next_line(&mut input) {
                    Ok(None) => taken += piece,
                    Ok(Some(line)) => panic!("a line of {} bytes", line.len()),
                    Err(error) => break error,
                }
                assert!(reader.buffered() < LINE_MAX);
            };
            assert_eq!(error, LineError::TooLong, "pieces of {piece}");
            // Refused with the piece that holds the first byte over the limit.
            assert!(taken < LINE_MAX, "pieces of {piece}: {taken} taken");
            assert_eq!(reader.buffered(), 0, "nothing is kept of a refused line");
        }
    }

    #[test]
    fn a_byte_that_is_not_printable_ascii_is_refused() {
        for byte in [0x00, 0x09, 0x0d, 0x1f, 0x7f, 0x80, 0xc3, 0xff] {
            let mut reader = LineReader::new();
            let input = [b'1', b' ', b'o', byte, b'k', b'\n', b'2', b'\n'];
            let (lines, error) = lines_of(&mut reader, &input);
            assert!(lines.is_empty(), "{byte:#04x}");
            assert_eq!(error, Some(LineError::NotPrintable), "{byte:#04x}");
        }
        // The lines before it are read.
        let mut reader = LineReader::new();
        let (lines, error) = lines_of(&mut reader, b"1 ok\n2 \r\n3 ok\n");
        assert_eq!(lines, ["1 ok"]);
        assert_eq!(error, Some(LineError::NotPrintable));
    }

    #[test]
    fn a_broken_reader_stays_broken() {
        let mut reader = LineReader::new();
        let mut input: &[u8] = b"\x01";
        assert_eq!(reader.next_line(&mut input), Err(LineError::NotPrintable));
        let mut input: &[u8] = b"1 ok\n";
        assert_eq!(reader.next_line(&mut input), Err(LineError::NotPrintable));
        assert!(input.is_empty());
    }

    #[test]
    fn a_line_has_an_origin_a_kind_and_the_rest() {
        let read = |line| words(line).map(|w| (w.origin, w.kind, w.rest));
        assert_eq!(read("1 ok"), Some((Origin::Request(1), "ok", "")));
        assert_eq!(
            read("4294967295 ok count=3"),
            Some((Origin::Request(u32::MAX), "ok", "count=3"))
        );
        assert_eq!(
            read("- media-gone id=2 reason=x"),
            Some((Origin::Helper, "media-gone", "id=2 reason=x"))
        );
        assert_eq!(
            read("7 data AA=="),
            Some((Origin::Request(7), "data", "AA=="))
        );
        for line in [
            "",
            "-",
            "1",
            " 1 ok",
            "1  ok",
            "1 ok ",
            "0 ok",
            "01 ok",
            "+1 ok",
            "-1 ok",
            "4294967296 ok",
            "99999999999999999999999 ok",
            "x ok",
            "1 Ok",
            "1 9ok",
            "1 o_k",
            "1 -ok",
            "-- ok",
        ] {
            assert_eq!(read(line), None, "{line:?}");
        }
    }

    #[test]
    fn the_words_after_the_kind_are_keys_with_values() {
        let fields =
            Fields::parse("package=a.b label= art_uri=https://x/y%3Fz%3D1 k2=v=w").expect("fields");
        assert_eq!(fields.len(), 4);
        assert_eq!(fields.get("package"), Some("a.b"));
        assert_eq!(fields.get("label"), Some(""));
        assert_eq!(fields.get("art_uri"), Some("https://x/y%3Fz%3D1"));
        // The first `=` ends the key.
        assert_eq!(fields.get("k2"), Some("v=w"));
        assert_eq!(fields.get("activity"), None);
        assert!(Fields::parse("").expect("no fields").is_empty());
        for rest in [
            " ",
            "a=1 ",
            " a=1",
            "a=1  b=2",
            "a",
            "=1",
            "A=1",
            "1a=1",
            "a-b=1",
            "a=1 a=2",
            "a=1 b=2 a=1",
        ] {
            assert_eq!(Fields::parse(rest), None, "{rest:?}");
        }
    }

    #[test]
    fn whole_numbers_are_read_as_they_are_written() {
        assert_eq!(unsigned("0"), Some(0));
        assert_eq!(unsigned("18446744073709551615"), Some(u64::MAX));
        assert_eq!(signed("0"), Some(0));
        assert_eq!(signed("-1"), Some(-1));
        assert_eq!(signed("9223372036854775807"), Some(i64::MAX));
        assert_eq!(signed("-9223372036854775808"), Some(i64::MIN));
        for word in [
            "", "-", "+1", "00", "01", "1.0", "1e3", " 1", "1 ", "0x10", "١",
        ] {
            assert_eq!(unsigned(word), None, "{word:?}");
            assert_eq!(signed(word), None, "{word:?}");
        }
        assert_eq!(unsigned("-1"), None);
        assert_eq!(unsigned("18446744073709551616"), None);
        assert_eq!(signed("-0"), None);
        assert_eq!(signed("--1"), None);
        assert_eq!(signed("-01"), None);
        assert_eq!(signed("9223372036854775808"), None);
        assert_eq!(signed("-9223372036854775809"), None);
    }

    #[test]
    fn a_value_is_written_with_upper_case_escapes() {
        let encoded = |value: &str| {
            let mut out = String::new();
            encode(value, &mut out);
            out
        };
        assert_eq!(encoded("com.example.tv/.Main"), "com.example.tv/.Main");
        assert_eq!(encoded("A-Z_a~z:0,9"), "A-Z_a~z:0,9");
        assert_eq!(encoded("50% Off = Deals"), "50%25%20Off%20%3D%20Deals");
        assert_eq!(encoded("Café Zürich"), "Caf%C3%A9%20Z%C3%BCrich");
        assert_eq!(encoded("Music 🎵"), "Music%20%F0%9F%8E%B5");
        assert_eq!(encoded("Two\nLines\ttab"), "Two%0ALines%09tab");
        assert_eq!(encoded("a$b"), "a%24b");
        assert_eq!(encoded(""), "");
    }

    #[test]
    fn a_value_is_read_with_escapes_of_either_case() {
        assert_eq!(decode("Caf%C3%A9").as_deref(), Some("Café"));
        assert_eq!(decode("Caf%c3%a9").as_deref(), Some("Café"));
        // More is escaped than has to be.
        assert_eq!(
            decode("com%2eexample%2Evideo").as_deref(),
            Some("com.example.video")
        );
        assert_eq!(decode("").as_deref(), Some(""));
        assert_eq!(decode("%00").as_deref(), Some("\0"));
        for raw in [
            "%", "%4", "a%", "a%4", "%G0", "%0G", "%%41", "a b", "a=b", "a+b", "é", "a\"b", "a$b",
        ] {
            assert_eq!(decode(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn bytes_that_are_not_utf_8_become_the_replacement_character() {
        assert_eq!(decode("A%FFB").as_deref(), Some("A\u{fffd}B"));
        // The first byte of a character without the rest.
        assert_eq!(decode("%C3").as_deref(), Some("\u{fffd}"));
    }

    #[test]
    fn base64_decodes_the_vectors_of_rfc_4648() {
        for (text, bytes) in [
            ("", &b""[..]),
            ("Zg==", b"f"),
            ("Zm8=", b"fo"),
            ("Zm9v", b"foo"),
            ("Zm9vYg==", b"foob"),
            ("Zm9vYmE=", b"fooba"),
            ("Zm9vYmFy", b"foobar"),
            ("AA==", &[0]),
            ("//4=", &[0xff, 0xfe]),
            ("+/+/", &[0xfb, 0xff, 0xbf]),
        ] {
            assert_eq!(
                base64_decode(text, DATA_MAX).as_deref(),
                Some(bytes),
                "{text}"
            );
        }
    }

    #[test]
    fn base64_that_is_not_as_it_is_written_is_refused() {
        for text in [
            "Z", "Zg", "Zg=", "Zm9", "Zg===", "====", "Z===", "=Zg=", "Zg==Zg==", "Zm8=Zm8=",
            "Zm 9", "Zm9v\n", "Zm-_", "Zm9é", // Unused bits that are not zero.
            "Zh==", "Zm9=", "//5=",
        ] {
            assert_eq!(base64_decode(text, DATA_MAX), None, "{text:?}");
        }
    }

    #[test]
    fn base64_over_the_limit_is_refused() {
        let most = base64(&[0xa5; DATA_MAX]);
        assert_eq!(most.len(), 8192);
        assert_eq!(
            base64_decode(&most, DATA_MAX).map(|bytes| bytes.len()),
            Some(DATA_MAX)
        );
        assert_eq!(
            base64_decode(&base64(&[0xa5; DATA_MAX + 1]), DATA_MAX),
            None
        );
        assert_eq!(base64_decode("Zm9v", 2), None);
        assert_eq!(base64_decode("Zm8=", 2).as_deref(), Some(&b"fo"[..]));
    }

    /// Bytes that are mostly lines: printable text with line ends, and now and then another
    /// byte.
    fn mostly_lines() -> impl Strategy<Value = Vec<u8>> {
        let byte = prop_oneof![
            20 => b' '..=b'~',
            3 => Just(b'\n'),
            1 => any::<u8>(),
        ];
        prop::collection::vec(byte, 0..600)
    }

    /// Reads `bytes` cut into pieces at `cuts`.
    fn read_in_pieces(bytes: &[u8], cuts: &[usize]) -> (Vec<String>, Option<LineError>, usize) {
        let mut reader = LineReader::new();
        let mut lines = Vec::new();
        let mut start = 0;
        let mut ends: Vec<usize> = cuts.iter().map(|cut| cut % (bytes.len() + 1)).collect();
        ends.push(bytes.len());
        ends.sort_unstable();
        for end in ends {
            let (more, error) = lines_of(&mut reader, &bytes[start..end]);
            lines.extend(more);
            if error.is_some() {
                return (lines, error, reader.buffered());
            }
            start = end;
        }
        (lines, None, reader.buffered())
    }

    proptest! {
        #[test]
        fn the_lines_are_the_same_however_the_bytes_are_cut(
            bytes in mostly_lines(),
            cuts in prop::collection::vec(any::<usize>(), 0..12),
        ) {
            let whole = read_in_pieces(&bytes, &[]);
            let pieces = read_in_pieces(&bytes, &cuts);
            prop_assert_eq!(&whole, &pieces);
            // What was read is what was written, up to the first byte that is no line.
            let expected: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
            for (line, expected) in whole.0.iter().zip(&expected) {
                prop_assert_eq!(line.as_bytes(), *expected);
            }
            if whole.1.is_none() {
                prop_assert_eq!(whole.0.len(), expected.len() - 1);
                prop_assert_eq!(whole.2, expected.last().map_or(0, |rest| rest.len()));
            }
        }

        #[test]
        fn no_bytes_break_the_reader_or_its_bound(
            pieces in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..300), 0..20),
            long in 0..3 * LINE_MAX,
        ) {
            let mut reader = LineReader::new();
            let filler = vec![b'z'; long];
            for piece in pieces.iter().map(Vec::as_slice).chain([&filler[..]]) {
                let mut input = piece;
                while let Ok(Some(line)) = reader.next_line(&mut input) {
                    prop_assert!(line.len() < LINE_MAX);
                }
                prop_assert!(input.is_empty());
                prop_assert!(reader.buffered() < LINE_MAX);
            }
        }

        #[test]
        fn every_value_survives_encoding_and_decoding(value in any::<String>()) {
            let mut encoded = String::new();
            encode(&value, &mut encoded);
            prop_assert!(encoded.bytes().all(|b| b.is_ascii_graphic() && b != b'='));
            prop_assert_eq!(decode(&encoded), Some(value));
        }

        #[test]
        fn every_value_is_one_word_of_a_line(key in "[a-z][a-z0-9_]{0,8}", value in any::<String>()) {
            let mut line = format!("- kind {key}=");
            encode(&value, &mut line);
            line.push_str(" other=1");
            let words = words(&line).expect("a line");
            let fields = Fields::parse(words.rest).expect("fields");
            prop_assert_eq!(fields.get(&key).and_then(decode), Some(value));
        }

        #[test]
        fn no_text_breaks_the_readers_of_a_line(line in any::<String>(), max in 0..10_000_usize) {
            if let Some(words) = words(&line) {
                prop_assert!(!words.kind.is_empty());
                let _ = Fields::parse(words.rest);
            }
            let _ = Fields::parse(&line);
            let _ = decode(&line);
            let _ = signed(&line);
            if let Some(bytes) = base64_decode(&line, max) {
                prop_assert!(bytes.len() <= max);
            }
        }

        #[test]
        fn no_mix_of_the_alphabet_breaks_the_base64_decoder(
            text in "[A-Za-z0-9+/=]{0,64}",
            max in 0..64_usize,
        ) {
            if let Some(bytes) = base64_decode(&text, max) {
                prop_assert!(bytes.len() <= max);
                // Only what an encoder writes is read.
                prop_assert_eq!(base64(&bytes), text);
            }
        }

        #[test]
        fn every_bytes_survive_base64(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            prop_assert_eq!(base64_decode(&base64(&bytes), 400), Some(bytes));
        }
    }
}

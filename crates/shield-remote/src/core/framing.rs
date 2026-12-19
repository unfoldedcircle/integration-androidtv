//! Framing (design D3): how messages are written to the TLS stream and found in it again.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The service has no length prefix and no delimiter. The SHIELD takes each chunk it reads as
//! one message, unless an [`Envelope`] with only `size` announced the next message; then it
//! collects exactly that many bytes.
//!
//! **Sending.** [`encode`] returns the writes of one message: the message itself, preceded by
//! its announcement when it is longer than [`ANNOUNCE_ABOVE`] bytes. The layer passes each write
//! to TLS on its own and flushes it before the next.
//!
//! **Receiving.** The client cannot rely on how its reads are cut: a read may hold part of a
//! message or several. The [`Decoder`] reads the protobuf fields one by one. A message ends at
//! the first of:
//! - its field 3, 4 or 5: the SHIELD writes the fields in ascending order, 3 is the last field
//!   of its messages, and 4 and 5 always come alone;
//! - a field whose number is not greater than the one before, which starts the next message;
//! - [`QUIET_TIME`] without new bytes, if the buffer holds complete fields.
//!
//! After an announcement, exactly the announced number of bytes is one message. A field that is
//! not complete waits for more bytes. A wire type the definition cannot hold (a group) or field
//! number 0 is a protocol error: the stream cannot be split into messages any more.

use std::time::{Duration, Instant};

use prost::Message;

use crate::Error;
use crate::proto::shield::Envelope;

/// A message longer than this many bytes is announced first (design D3).
pub const ANNOUNCE_ABOVE: usize = 2048;

/// The longest announced message the decoder takes: 1 MiB.
pub const MAX_ANNOUNCED: usize = 1024 * 1024;

/// The most bytes the decoder holds without a complete message, unless they were announced:
/// 64 KiB.
pub const MAX_UNANNOUNCED: usize = 64 * 1024;

/// Without new bytes for this long, the complete fields in the buffer are one message.
pub const QUIET_TIME: Duration = Duration::from_millis(100);

/// The longest varint of protobuf.
const MAX_VARINT: usize = 10;

/// The highest field number of protobuf.
const MAX_FIELD_NUMBER: u64 = (1 << 29) - 1;

/// The writes of one message: its announcement when it is longer than [`ANNOUNCE_ABOVE`] bytes,
/// then the message. Each element is passed to TLS with one write.
#[must_use]
pub fn encode(envelope: &Envelope) -> Vec<Vec<u8>> {
    let message = envelope.encode_to_vec();
    if message.len() > ANNOUNCE_ABOVE {
        vec![announcement(message.len()), message]
    } else {
        vec![message]
    }
}

/// The message that announces a message of `len` bytes: an [`Envelope`] with only `size`.
#[must_use]
pub fn announcement(len: usize) -> Vec<u8> {
    Envelope {
        size: i32::try_from(len).unwrap_or(i32::MAX),
        ..Envelope::default()
    }
    .encode_to_vec()
}

/// One message found by the [`Decoder`].
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    /// The serialized [`Envelope`].
    pub bytes: Vec<u8>,
    /// Whether an announcement preceded it.
    pub announced: bool,
}

/// Never prints the content (design D10).
impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({} bytes", self.bytes.len())?;
        if self.announced {
            f.write_str(", announced")?;
        }
        f.write_str(")")
    }
}

/// Finds the messages in the bytes received, however the reads are cut. See the module
/// documentation for the rules.
#[derive(Debug, Default)]
pub struct Decoder {
    /// Received bytes that are not part of a message found yet.
    buf: Vec<u8>,
    /// End of the complete fields of the message being read.
    fields_end: usize,
    /// Complete fields of the message being read.
    fields: usize,
    /// Number of the last complete field of the message being read.
    last_field: u64,
    /// The length of the announced message being collected.
    announced: Option<usize>,
    /// When bytes arrived last.
    last_received: Option<Instant>,
}

/// A field read from the start of a buffer.
enum Field {
    /// More bytes are needed.
    Incomplete,
    /// A complete field.
    Complete {
        /// Its number.
        number: u64,
        /// Its length in bytes, tag included.
        len: usize,
    },
}

impl Decoder {
    /// A decoder that has received nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the bytes of one read at `now` and returns the messages they complete, in order.
    ///
    /// # Errors
    ///
    /// [`Error::Protocol`] if the stream cannot be split into messages: a group or field number
    /// 0, a varint longer than ten bytes, an announcement of more than [`MAX_ANNOUNCED`] bytes or
    /// of none, or more than [`MAX_UNANNOUNCED`] bytes without a complete message. The decoder is
    /// of no use afterwards.
    pub fn push(&mut self, data: &[u8], now: Instant) -> Result<Vec<Frame>, Error> {
        if !data.is_empty() {
            self.buf.extend_from_slice(data);
            self.last_received = Some(now);
        }
        let mut frames = Vec::new();
        self.scan(&mut frames)?;
        Ok(frames)
    }

    /// Ends the message being read if nothing arrived for [`QUIET_TIME`] and the buffer holds
    /// complete fields, and returns what that completes.
    ///
    /// # Errors
    ///
    /// Those of [`Decoder::push`], for the bytes after the message that ended.
    pub fn poll(&mut self, now: Instant) -> Result<Vec<Frame>, Error> {
        let mut frames = Vec::new();
        while self.deadline().is_some_and(|deadline| now >= deadline) {
            self.take(&mut frames);
            self.scan(&mut frames)?;
        }
        Ok(frames)
    }

    /// When [`Decoder::poll`] ends the message being read, if nothing arrives before.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        if self.announced.is_some() || self.fields == 0 {
            return None;
        }
        self.last_received.map(|at| at + QUIET_TIME)
    }

    /// Bytes held that are not part of a message found yet.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// Finds the messages the buffer completes.
    fn scan(&mut self, frames: &mut Vec<Frame>) -> Result<(), Error> {
        loop {
            if let Some(size) = self.announced {
                if self.buf.len() < size {
                    return Ok(());
                }
                frames.push(Frame {
                    bytes: self.buf.drain(..size).collect(),
                    announced: true,
                });
                self.announced = None;
                continue;
            }
            match read_field(&self.buf[self.fields_end..])? {
                Field::Incomplete => break,
                Field::Complete { number, len } => {
                    if self.fields > 0 && number <= self.last_field {
                        // The field starts the next message.
                        self.take(frames);
                        continue;
                    }
                    self.fields_end += len;
                    self.fields += 1;
                    self.last_field = number;
                    if number == 4 && self.fields == 1 {
                        self.announce()?;
                    } else if matches!(number, 3..=5) {
                        self.take(frames);
                    }
                }
            }
        }
        if self.buf.len() > MAX_UNANNOUNCED {
            return Err(Error::Protocol(format!(
                "more than {MAX_UNANNOUNCED} bytes without a complete message"
            )));
        }
        Ok(())
    }

    /// Takes the complete fields as one message.
    fn take(&mut self, frames: &mut Vec<Frame>) {
        frames.push(Frame {
            bytes: self.buf.drain(..self.fields_end).collect(),
            announced: false,
        });
        self.reset();
    }

    /// The complete fields are an announcement: drops it and collects the announced bytes.
    fn announce(&mut self) -> Result<(), Error> {
        let size = Envelope::decode(&self.buf[..self.fields_end])
            .map_err(|_| Error::Protocol("an announcement that does not decode".into()))?
            .size;
        let size = usize::try_from(size)
            .ok()
            .filter(|&size| size > 0 && size <= MAX_ANNOUNCED)
            .ok_or_else(|| {
                Error::Protocol(format!(
                    "an announcement of {size} bytes, outside 1 to {MAX_ANNOUNCED}"
                ))
            })?;
        self.buf.drain(..self.fields_end);
        self.reset();
        self.announced = Some(size);
        Ok(())
    }

    fn reset(&mut self) {
        self.fields_end = 0;
        self.fields = 0;
        self.last_field = 0;
    }
}

/// Reads one field from the start of `buf`.
fn read_field(buf: &[u8]) -> Result<Field, Error> {
    let Some((tag, mut pos)) = read_varint(buf)? else {
        return Ok(Field::Incomplete);
    };
    let number = tag >> 3;
    if number == 0 || number > MAX_FIELD_NUMBER {
        return Err(Error::Protocol(format!("field number {number}")));
    }
    let value_len = match tag & 7 {
        0 => match read_varint(&buf[pos..])? {
            Some((_, len)) => len,
            None => return Ok(Field::Incomplete),
        },
        1 => 8,
        2 => {
            let Some((len, len_len)) = read_varint(&buf[pos..])? else {
                return Ok(Field::Incomplete);
            };
            pos += len_len;
            usize::try_from(len)
                .ok()
                .filter(|&len| len <= MAX_UNANNOUNCED)
                .ok_or_else(|| {
                    Error::Protocol(format!(
                        "a field of {len} bytes without an announcement, more than {MAX_UNANNOUNCED}"
                    ))
                })?
        }
        5 => 4,
        3 | 4 => {
            return Err(Error::Protocol(format!(
                "a group in field {number}, which no message has"
            )));
        }
        other => return Err(Error::Protocol(format!("wire type {other}"))),
    };
    if buf.len() - pos < value_len {
        return Ok(Field::Incomplete);
    }
    Ok(Field::Complete {
        number,
        len: pos + value_len,
    })
}

/// Reads a varint from the start of `buf`: its value and length, or `None` if it is not complete.
fn read_varint(buf: &[u8]) -> Result<Option<(u64, usize)>, Error> {
    let mut value: u64 = 0;
    for (i, &byte) in buf.iter().enumerate().take(MAX_VARINT) {
        value |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok(Some((value, i + 1)));
        }
    }
    if buf.len() >= MAX_VARINT {
        return Err(Error::Protocol("a varint longer than ten bytes".into()));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn envelope(service: i32, payload_len: usize) -> Envelope {
        Envelope {
            service,
            payload: vec![0x5a; payload_len],
            service_number: service,
            ..Envelope::default()
        }
    }

    fn round_trip(timestamp: u64) -> Envelope {
        Envelope {
            timestamp,
            ..Envelope::default()
        }
    }

    fn decode_all(frames: &[Frame]) -> Vec<Envelope> {
        frames
            .iter()
            .map(|frame| Envelope::decode(frame.bytes.as_slice()).expect("an envelope"))
            .collect()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    // --- Sending (task 2.1) ---

    #[test]
    fn a_message_of_40_bytes_is_one_write() {
        let message = envelope(1009, 32);
        assert_eq!(message.encoded_len(), 40);
        let writes = encode(&message);
        assert_eq!(writes, vec![message.encode_to_vec()]);
    }

    #[test]
    fn a_message_of_3000_bytes_is_announced_in_a_write_of_its_own() {
        let message = envelope(1009, 2991);
        assert_eq!(message.encoded_len(), 3000);
        let writes = encode(&message);
        assert_eq!(writes.len(), 2);
        // Field 4, 3000 as a varint.
        assert_eq!(hex(&writes[0]), "20b817");
        assert_eq!(writes[1], message.encode_to_vec());
    }

    #[test]
    fn a_message_of_exactly_2048_bytes_is_not_announced() {
        let message = envelope(1009, 2039);
        assert_eq!(message.encoded_len(), 2048);
        assert_eq!(encode(&message).len(), 1);
        let message = envelope(1009, 2040);
        assert_eq!(message.encoded_len(), 2049);
        assert_eq!(encode(&message).len(), 2);
    }

    #[test]
    fn the_announcement_of_30000_bytes_has_the_bytes_of_the_test_vector() {
        assert_eq!(hex(&announcement(30_000)), "20b0ea01");
    }

    // --- Receiving (task 2.2) ---

    #[test]
    fn each_end_rule_ends_a_message() {
        let now = Instant::now();
        // (case, bytes, messages found at once)
        let cases: [(&str, Vec<u8>, usize); 5] = [
            ("field 3", envelope(10, 4).encode_to_vec(), 1),
            (
                "field 4 alone is an announcement, not a message",
                announcement(5),
                0,
            ),
            ("field 5", round_trip(7).encode_to_vec(), 1),
            (
                "a field number not greater than the one before",
                // Fields 1 and 2, then field 1 of the next message.
                vec![0x08, 0x01, 0x12, 0x00, 0x08, 0x02],
                1,
            ),
            (
                "fields 1 and 2 only: wait for the quiet time",
                vec![0x08, 0x01, 0x12, 0x01, 0xff],
                0,
            ),
        ];
        for (case, bytes, found) in cases {
            let mut decoder = Decoder::new();
            let frames = decoder.push(&bytes, now).expect(case);
            assert_eq!(frames.len(), found, "{case}");
        }
    }

    #[test]
    fn the_quiet_time_ends_a_message_without_field_3() {
        let now = Instant::now();
        let mut decoder = Decoder::new();
        // Field 1 and 2, as a client that writes only field 1 sends them.
        let bytes = [0x08, 0x0a, 0x12, 0x03, 0x08, 0xcd, 0x08];
        assert!(decoder.push(&bytes, now).expect("valid").is_empty());
        assert_eq!(decoder.deadline(), Some(now + QUIET_TIME));
        assert!(
            decoder
                .poll(now + QUIET_TIME - Duration::from_millis(1))
                .expect("valid")
                .is_empty()
        );
        let frames = decoder.poll(now + QUIET_TIME).expect("valid");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].bytes, bytes);
        assert_eq!(decoder.deadline(), None);
        assert_eq!(decoder.buffered(), 0);
    }

    #[test]
    fn new_bytes_move_the_quiet_time() {
        let now = Instant::now();
        let mut decoder = Decoder::new();
        decoder.push(&[0x08, 0x0a], now).expect("valid");
        let later = now + Duration::from_millis(60);
        decoder.push(&[0x12, 0x00], later).expect("valid");
        assert!(decoder.poll(now + QUIET_TIME).expect("valid").is_empty());
        assert_eq!(decoder.poll(later + QUIET_TIME).expect("valid").len(), 1);
    }

    #[test]
    fn the_quiet_time_waits_for_a_complete_field() {
        let now = Instant::now();
        let mut decoder = Decoder::new();
        // Field 2 announces 5 bytes and has 1.
        decoder.push(&[0x12, 0x05, 0x01], now).expect("valid");
        assert_eq!(decoder.deadline(), None);
        assert!(
            decoder
                .poll(now + QUIET_TIME * 10)
                .expect("valid")
                .is_empty()
        );
    }

    #[test]
    fn two_messages_in_one_chunk() {
        let now = Instant::now();
        let first = envelope(10, 20);
        let second = envelope(1008, 6);
        let mut bytes = first.encode_to_vec();
        bytes.extend(second.encode_to_vec());
        let frames = Decoder::new().push(&bytes, now).expect("valid");
        assert_eq!(decode_all(&frames), vec![first, second]);
    }

    #[test]
    fn a_message_across_chunks() {
        let now = Instant::now();
        let message = envelope(1009, 300);
        let bytes = message.encode_to_vec();
        let mut decoder = Decoder::new();
        let mut frames = Vec::new();
        for chunk in bytes.chunks(7) {
            frames.extend(decoder.push(chunk, now).expect("valid"));
        }
        assert_eq!(decode_all(&frames), vec![message]);
    }

    #[test]
    fn a_round_trip_message_between_two_messages() {
        let now = Instant::now();
        let messages = vec![
            envelope(10, 3),
            round_trip(1_766_072_400_000),
            envelope(11, 9),
        ];
        let bytes: Vec<u8> = messages.iter().flat_map(Message::encode_to_vec).collect();
        let frames = Decoder::new().push(&bytes, now).expect("valid");
        assert_eq!(decode_all(&frames), messages);
    }

    #[test]
    fn an_announcement_and_its_message_in_one_chunk() {
        let now = Instant::now();
        let message = envelope(1009, 3000);
        let bytes: Vec<u8> = encode(&message).concat();
        let frames = Decoder::new().push(&bytes, now).expect("valid");
        assert_eq!(frames.len(), 1);
        assert!(frames[0].announced);
        assert_eq!(decode_all(&frames), vec![message]);
    }

    #[test]
    fn an_announced_list_of_30000_bytes_in_four_reads() {
        let now = Instant::now();
        let message = envelope(1009, 29_990);
        assert_eq!(message.encoded_len(), 30_000);
        let writes = encode(&message);
        assert_eq!(hex(&writes[0]), "20b0ea01");
        let mut decoder = Decoder::new();
        assert!(decoder.push(&writes[0], now).expect("valid").is_empty());
        let mut frames = Vec::new();
        for chunk in writes[1].chunks(7500) {
            frames.extend(decoder.push(chunk, now).expect("valid"));
        }
        assert_eq!(frames.len(), 1);
        assert_eq!(decode_all(&frames), vec![message]);
    }

    #[test]
    fn announced_bytes_are_taken_whatever_their_fields() {
        let now = Instant::now();
        // Announced: 3 bytes that are not an envelope; then a round-trip message.
        let mut bytes = announcement(3);
        bytes.extend([0x28, 0x01, 0x08]);
        bytes.extend(round_trip(9).encode_to_vec());
        let frames = Decoder::new().push(&bytes, now).expect("valid");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].bytes, [0x28, 0x01, 0x08]);
        assert!(frames[0].announced);
        assert!(!frames[1].announced);
    }

    #[test]
    fn the_bounds_end_the_connection() {
        let now = Instant::now();
        let over = MAX_ANNOUNCED + 1;
        let cases: [(&str, Vec<u8>); 4] = [
            ("an announcement of 1 MiB and one byte", announcement(over)),
            ("an announcement of 2 MiB", announcement(2 * MAX_ANNOUNCED)),
            (
                "a negative announcement",
                Envelope {
                    size: -5,
                    ..Envelope::default()
                }
                .encode_to_vec(),
            ),
            (
                "a field longer than 64 KiB without an announcement",
                // Field 2 of 64 KiB and one byte.
                vec![0x12, 0x81, 0x80, 0x04],
            ),
        ];
        for (case, bytes) in cases {
            let error = Decoder::new().push(&bytes, now).expect_err(case);
            assert!(matches!(error, Error::Protocol(_)), "{case}: {error:?}");
        }
    }

    #[test]
    fn an_announcement_of_exactly_1_mib_is_taken() {
        let now = Instant::now();
        let mut decoder = Decoder::new();
        assert!(
            decoder
                .push(&announcement(MAX_ANNOUNCED), now)
                .expect("valid")
                .is_empty()
        );
        let frames = decoder.push(&vec![0u8; MAX_ANNOUNCED], now).expect("valid");
        assert_eq!(frames.len(), 1);
    }

    #[test]
    fn more_than_64_kib_without_a_complete_message_ends_the_connection() {
        let now = Instant::now();
        let mut decoder = Decoder::new();
        // Field 1, field 2 of 60000 bytes, and field 3 of 10000 bytes that has not arrived yet.
        let mut bytes = vec![0x08, 0x01, 0x12, 0xe0, 0xd4, 0x03];
        bytes.extend(vec![0u8; 60_000]);
        bytes.extend([0x1a, 0x90, 0x4e]);
        decoder.push(&bytes, now).expect("within the bound");
        let error = decoder
            .push(&[0u8; 6000], now)
            .expect_err("beyond the bound");
        assert!(matches!(error, Error::Protocol(_)), "{error:?}");
    }

    #[test]
    fn field_number_0_and_groups_end_the_connection() {
        let now = Instant::now();
        let cases: [(&str, &[u8]); 5] = [
            ("field number 0", &[0x00, 0x01]),
            ("start group", &[0x0b]),
            ("end group", &[0x0c]),
            ("wire type 6", &[0x0e]),
            (
                "a varint of eleven bytes",
                &[
                    0x08, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01,
                ],
            ),
        ];
        for (case, bytes) in cases {
            let error = Decoder::new().push(bytes, now).expect_err(case);
            assert!(matches!(error, Error::Protocol(_)), "{case}: {error:?}");
        }
    }

    #[test]
    fn a_field_with_the_number_before_starts_the_next_message_also_across_chunks() {
        let now = Instant::now();
        let mut decoder = Decoder::new();
        assert!(decoder.push(&[0x08, 0x01], now).expect("valid").is_empty());
        let frames = decoder.push(&[0x08, 0x02], now).expect("valid");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].bytes, [0x08, 0x01]);
    }

    // --- Property (task 2.3) ---

    /// A message as the SHIELD writes it: a service with a payload, both service fields set, or
    /// a round-trip message.
    fn shield_message() -> impl Strategy<Value = Envelope> {
        prop_oneof![
            (1..3000i32, prop::collection::vec(any::<u8>(), 0..5000)).prop_map(
                |(service, payload)| Envelope {
                    service,
                    payload,
                    service_number: service,
                    ..Envelope::default()
                }
            ),
            (1..u64::MAX).prop_map(round_trip),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        #[test]
        fn any_sequence_split_at_any_points_decodes_to_the_same_sequence(
            messages in prop::collection::vec(shield_message(), 1..12),
            cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..20),
        ) {
            let now = Instant::now();
            let stream: Vec<u8> = messages.iter().flat_map(|m| encode(m).concat()).collect();
            let mut points: Vec<usize> = cuts.iter().map(|i| i.index(stream.len() + 1)).collect();
            points.push(0);
            points.push(stream.len());
            points.sort_unstable();
            let mut decoder = Decoder::new();
            let mut frames = Vec::new();
            for pair in points.windows(2) {
                frames.extend(decoder.push(&stream[pair[0]..pair[1]], now).expect("valid"));
            }
            frames.extend(decoder.poll(now + QUIET_TIME).expect("valid"));
            prop_assert_eq!(decoder.buffered(), 0);
            prop_assert_eq!(decode_all(&frames), messages.clone());
            let announced: Vec<bool> = messages.iter().map(|m| m.encoded_len() > ANNOUNCE_ABOVE).collect();
            prop_assert_eq!(frames.iter().map(|f| f.announced).collect::<Vec<_>>(), announced);
        }
    }
}

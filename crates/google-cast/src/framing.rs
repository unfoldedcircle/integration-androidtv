//! Message framing: every `CastMessage` is prefixed with its length, four bytes big-endian
//! (design D3).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use bytes::{Buf, BufMut, Bytes, BytesMut};
use prost::Message;

use crate::proto::cast_channel::CastMessage;
use crate::{Error, MAX_FRAME};

/// The length prefix: four bytes, big-endian.
const PREFIX: usize = 4;

/// Splits the bytes read from a connection into frames: the bytes of one `CastMessage` each,
/// without the length prefix.
///
/// The decoder checks the length before it buffers any byte of the body, and takes from a read
/// only the bytes of the frame it completes, so it never holds more than one frame. The body is
/// decoded by [`crate::message::read`]; a body that does not decode is a message to ignore, not
/// an error of the stream.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    /// The length prefix and the part of the body received so far.
    buf: BytesMut,
}

impl FrameDecoder {
    /// A decoder with nothing buffered.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the bytes of one read and returns every frame they complete, in order.
    ///
    /// # Errors
    ///
    /// [`Error::FrameSize`] when a length prefix announces 0 or more than [`MAX_FRAME`] bytes.
    /// No byte of that body is buffered. The stream cannot be read any further; the connection
    /// has to be closed, and every later call fails the same way.
    pub fn decode(&mut self, mut data: &[u8]) -> Result<Vec<Bytes>, Error> {
        let mut frames = Vec::new();
        while !data.is_empty() {
            if self.buf.len() < PREFIX {
                let n = (PREFIX - self.buf.len()).min(data.len());
                self.buf.extend_from_slice(&data[..n]);
                data = &data[n..];
                if self.buf.len() < PREFIX {
                    break;
                }
            }
            let len = self.body_len()?;
            let n = (PREFIX + len - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..n]);
            data = &data[n..];
            if self.buf.len() == PREFIX + len {
                self.buf.advance(PREFIX);
                frames.push(self.buf.split_to(len).freeze());
            }
        }
        if self.buf.len() >= PREFIX {
            // An empty read after a refused length fails as well.
            self.body_len()?;
        }
        Ok(frames)
    }

    /// How many bytes are buffered: the start of a frame that is not complete yet.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// The body length announced by the buffered prefix, checked against the bounds.
    fn body_len(&self) -> Result<usize, Error> {
        let prefix: [u8; PREFIX] = self.buf[..PREFIX]
            .try_into()
            .unwrap_or_else(|_| unreachable!("the prefix is buffered"));
        let len = u32::from_be_bytes(prefix) as usize;
        if (1..=MAX_FRAME).contains(&len) {
            Ok(len)
        } else {
            Err(Error::FrameSize(len))
        }
    }
}

/// Encodes a message with its length prefix, ready to be written.
///
/// # Errors
///
/// [`Error::FrameSize`] when the encoded message is empty or larger than [`MAX_FRAME`] bytes; it
/// is not sent.
pub fn encode(msg: &CastMessage) -> Result<Bytes, Error> {
    let len = msg.encoded_len();
    if !(1..=MAX_FRAME).contains(&len) {
        return Err(Error::FrameSize(len));
    }
    let mut buf = BytesMut::with_capacity(PREFIX + len);
    // `len` fits: it is at most MAX_FRAME.
    buf.put_u32(len as u32);
    // Writing into a buffer with enough capacity cannot fail.
    msg.encode(&mut buf)
        .unwrap_or_else(|_| unreachable!("the buffer has the capacity of the message"));
    Ok(buf.freeze())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::cast_channel::cast_message::{PayloadType, ProtocolVersion};
    use crate::{RECEIVER, SENDER};

    /// A message from the receiver on a test namespace, as the parent's tests build it.
    fn message(payload: &str) -> CastMessage {
        CastMessage {
            protocol_version: ProtocolVersion::Castv210 as i32,
            source_id: RECEIVER.into(),
            destination_id: SENDER.into(),
            namespace: "urn:x-cast:test".into(),
            payload_type: PayloadType::String as i32,
            payload_utf8: Some(payload.into()),
            payload_binary: None,
        }
    }

    /// The body with its length prefix, as it travels on the wire.
    fn frame(body: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(body.len())
            .expect("a test body fits")
            .to_be_bytes()
            .to_vec();
        out.extend_from_slice(body);
        out
    }

    fn decoded(frames: Vec<Bytes>) -> Vec<CastMessage> {
        frames
            .into_iter()
            .map(|f| CastMessage::decode(f).expect("decodes"))
            .collect()
    }

    fn feed(decoder: &mut FrameDecoder, data: &[u8]) -> Vec<Bytes> {
        decoder.decode(data).expect("valid stream")
    }

    /// Ported from PyChromecast 14.1.1, tests/test_socket_client.py::test_read_partial_message
    #[test]
    fn read_partial_message() {
        let msg = message(r#"{"type": "TEST"}"#);
        let data = encode(&msg).expect("encodes");
        let mut decoder = FrameDecoder::new();

        // Only part of the length prefix.
        assert!(feed(&mut decoder, &data[..2]).is_empty());
        // The length prefix and part of the payload.
        assert!(feed(&mut decoder, &data[2..10]).is_empty());
        // The rest of the message, split over two reads.
        assert!(feed(&mut decoder, &data[10..15]).is_empty());
        assert_eq!(decoded(feed(&mut decoder, &data[15..])), vec![msg]);
        assert_eq!(decoder.buffered(), 0);
    }

    /// Ported from PyChromecast 14.1.1, tests/test_socket_client.py::test_read_several_messages
    #[test]
    fn read_several_messages() {
        let msgs: Vec<CastMessage> = (0..3)
            .map(|n| message(&format!(r#"{{"n": {n}}}"#)))
            .collect();
        let data: Vec<u8> = msgs
            .iter()
            .flat_map(|m| encode(m).expect("encodes").to_vec())
            .collect();
        let mut decoder = FrameDecoder::new();

        // Two and a half messages, then the rest.
        let split = data.len() - 3;
        assert_eq!(decoded(feed(&mut decoder, &data[..split])), msgs[..2]);
        assert_eq!(decoded(feed(&mut decoder, &data[split..])), msgs[2..]);
    }

    #[test]
    fn the_largest_frame_is_accepted() {
        let body = vec![0x5a; MAX_FRAME];
        let frames = feed(&mut FrameDecoder::new(), &frame(&body));
        assert_eq!(frames, vec![Bytes::from(body)]);
    }

    #[test]
    fn an_empty_frame_is_refused_before_anything_follows() {
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.decode(&[0, 0, 0, 0]),
            Err(Error::FrameSize(0))
        ));
    }

    #[test]
    fn a_frame_over_the_limit_is_refused_before_its_body_is_buffered() {
        let prefix = u32::try_from(MAX_FRAME + 1).expect("fits").to_be_bytes();
        let mut decoder = FrameDecoder::new();
        assert!(feed(&mut decoder, &prefix[..3]).is_empty());
        let mut rest = prefix[3..].to_vec();
        rest.extend_from_slice(&[0x5a; 100]);
        assert!(matches!(
            decoder.decode(&rest),
            Err(Error::FrameSize(n)) if n == MAX_FRAME + 1
        ));
        assert_eq!(
            decoder.buffered(),
            PREFIX,
            "no byte of the body is buffered"
        );
        // The stream stays unreadable.
        assert!(matches!(decoder.decode(&[0]), Err(Error::FrameSize(_))));
    }

    #[test]
    fn a_frame_after_a_complete_one_is_checked_in_the_same_read() {
        let mut data = frame(b"ok");
        data.extend_from_slice(&[0, 0, 0, 0]);
        assert!(matches!(
            FrameDecoder::new().decode(&data),
            Err(Error::FrameSize(0))
        ));
    }

    /// A message whose encoding has `len` bytes.
    fn message_of(len: usize) -> CastMessage {
        let mut msg = message("");
        let empty = msg.encoded_len();
        // The length of the payload field grows by one byte at 128 and 16384 bytes.
        for extra in [0, 1, 2] {
            let size = len - empty - extra;
            msg.payload_utf8 = Some("x".repeat(size));
            if msg.encoded_len() == len {
                return msg;
            }
        }
        unreachable!("no payload size gives {len} bytes")
    }

    #[test]
    fn the_encoder_refuses_a_message_over_the_limit() {
        let largest = message_of(MAX_FRAME);
        let written = encode(&largest).expect("the largest message is sent");
        assert_eq!(written.len(), PREFIX + MAX_FRAME);
        assert_eq!(&written[..PREFIX], &[0, 1, 0, 0]);
        assert!(matches!(
            encode(&message_of(MAX_FRAME + 1)),
            Err(Error::FrameSize(n)) if n == MAX_FRAME + 1
        ));
    }

    #[test]
    fn encode_writes_a_big_endian_length_and_round_trips() {
        let msgs = vec![message("{}"), message(&"y".repeat(300)), message("[]")];
        let mut written = Vec::new();
        for msg in &msgs {
            let bytes = encode(msg).expect("encodes");
            let len = u32::from_be_bytes(bytes[..PREFIX].try_into().expect("four bytes"));
            assert_eq!(len as usize, msg.encoded_len());
            written.extend_from_slice(&bytes);
        }
        assert_eq!(decoded(feed(&mut FrameDecoder::new(), &written)), msgs);
    }

    mod properties {
        use super::{PREFIX, frame};
        use crate::MAX_FRAME;
        use crate::framing::FrameDecoder;
        use proptest::prelude::*;

        proptest! {
            /// Any split of a valid stream, also inside a length, yields the same frames.
            #[test]
            fn framing_any_split_yields_the_same_frames(
                bodies in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..400), 0..8),
                cuts in prop::collection::vec(1usize..64, 1..32),
            ) {
                let data: Vec<u8> = bodies.iter().flat_map(|b| frame(b)).collect();
                let mut decoder = FrameDecoder::new();
                let mut frames = Vec::new();
                let mut rest = &data[..];
                let mut cut = cuts.iter().cycle();
                while !rest.is_empty() {
                    let n = (*cut.next().unwrap_or(&1)).min(rest.len());
                    frames.extend(decoder.decode(&rest[..n]).expect("valid stream"));
                    rest = &rest[n..];
                }
                let frames: Vec<Vec<u8>> = frames.into_iter().map(|f| f.to_vec()).collect();
                prop_assert_eq!(frames, bodies);
                prop_assert_eq!(decoder.buffered(), 0);
            }

            /// Arbitrary bytes never panic, and the decoder never holds more than one frame.
            #[test]
            fn framing_arbitrary_bytes_never_panic_or_overbuffer(
                reads in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..8192), 0..16),
            ) {
                let mut decoder = FrameDecoder::new();
                for read in reads {
                    let result = decoder.decode(&read);
                    prop_assert!(decoder.buffered() < PREFIX + MAX_FRAME);
                    if result.is_err() {
                        break;
                    }
                }
            }

            /// Small lengths in the prefix, so that arbitrary bodies complete frames as well.
            #[test]
            fn framing_short_frames_of_arbitrary_bytes_never_overbuffer(
                reads in prop::collection::vec(
                    prop::collection::vec(prop_oneof![Just(0u8), any::<u8>()], 0..64),
                    0..64,
                ),
            ) {
                let mut decoder = FrameDecoder::new();
                for read in reads {
                    match decoder.decode(&read) {
                        Ok(frames) => {
                            for f in frames {
                                prop_assert!((1..=MAX_FRAME).contains(&f.len()));
                            }
                            prop_assert!(decoder.buffered() < PREFIX + MAX_FRAME);
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    }
}

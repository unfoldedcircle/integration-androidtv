//! Message framing: every protobuf message is prefixed with its length as a varint.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::marker::PhantomData;

use bytes::{Buf, Bytes, BytesMut};
use prost::Message;
use tokio_util::codec::{Decoder, Encoder};

use crate::Error;

/// Largest message accepted from the TV.
///
/// The messages a TV sends are small (state updates, text field contents). The bound keeps a
/// corrupt length prefix from making the client buffer without limit.
pub const MAX_MESSAGE_LEN: usize = 256 * 1024;

/// A varint of a 32-bit length takes at most five bytes.
const MAX_LENGTH_PREFIX: usize = 5;

/// Splits the bytes read from a connection into frames: the bytes of one message each, without
/// the length prefix (design D3 of the change protocol-crate).
///
/// The decoder checks the length prefix before it buffers a body, so it holds at most one frame
/// and the bytes of one read. The body is decoded by the protocol core, which knows what an
/// undecodable message means.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: BytesMut,
}

impl FrameDecoder {
    /// A decoder with nothing buffered.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends the bytes of one read and returns every frame they complete, in order.
    ///
    /// # Errors
    ///
    /// [`Error::Protocol`] when a length prefix is not a varint of at most five bytes or
    /// announces more than [`MAX_MESSAGE_LEN`] bytes. The stream cannot be read any further; the
    /// connection has to be closed.
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<Bytes>, Error> {
        self.buf.extend_from_slice(data);
        let mut frames = Vec::new();
        while let Some((len, prefix)) = length_prefix(&self.buf)? {
            if len > MAX_MESSAGE_LEN {
                return Err(Error::Protocol(format!(
                    "message of {len} bytes exceeds the limit of {MAX_MESSAGE_LEN}"
                )));
            }
            if self.buf.len() < prefix + len {
                break;
            }
            self.buf.advance(prefix);
            frames.push(self.buf.split_to(len).freeze());
        }
        Ok(frames)
    }

    /// How many bytes are buffered: the start of a frame that is not complete yet.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }
}

/// Encodes a message with its length prefix, ready to be written.
#[must_use]
pub fn encode<M: Message>(msg: &M) -> Bytes {
    let mut buf = BytesMut::with_capacity(msg.encoded_len() + MAX_LENGTH_PREFIX);
    // Writing into a buffer with enough capacity cannot fail.
    msg.encode_length_delimited(&mut buf)
        .unwrap_or_else(|_| unreachable!("the buffer has the capacity of the message"));
    buf.freeze()
}

/// Codec for length-prefixed protobuf messages: decodes `In`, encodes `Out`.
#[derive(Debug)]
pub struct ProtobufCodec<In, Out = In> {
    _marker: PhantomData<fn(Out) -> In>,
}

impl<In, Out> Default for ProtobufCodec<In, Out> {
    fn default() -> Self {
        Self {
            _marker: PhantomData,
        }
    }
}

/// Reads the length prefix at the start of `buf`.
///
/// Returns the message length and the size of the prefix, or `None` when the prefix is not
/// complete yet.
fn length_prefix(buf: &[u8]) -> Result<Option<(usize, usize)>, Error> {
    let mut len: usize = 0;
    for (i, byte) in buf.iter().take(MAX_LENGTH_PREFIX).enumerate() {
        len |= usize::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok(Some((len, i + 1)));
        }
    }
    if buf.len() < MAX_LENGTH_PREFIX {
        Ok(None)
    } else {
        Err(Error::Protocol(
            "message length prefix is not a valid varint".into(),
        ))
    }
}

impl<In: Message + Default, Out> Decoder for ProtobufCodec<In, Out> {
    type Item = In;
    type Error = Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<In>, Error> {
        let Some((len, prefix)) = length_prefix(src)? else {
            return Ok(None);
        };
        if len > MAX_MESSAGE_LEN {
            return Err(Error::Protocol(format!(
                "message of {len} bytes exceeds the limit of {MAX_MESSAGE_LEN}"
            )));
        }
        if src.len() < prefix + len {
            src.reserve(prefix + len - src.len());
            return Ok(None);
        }
        src.advance(prefix);
        let body = src.split_to(len);
        In::decode(body)
            .map(Some)
            .map_err(|e| Error::Protocol(format!("invalid message: {e}")))
    }
}

impl<In, Out: Message> Encoder<Out> for ProtobufCodec<In, Out> {
    type Error = Error;

    fn encode(&mut self, item: Out, dst: &mut BytesMut) -> Result<(), Error> {
        item.encode_length_delimited(dst)
            .map_err(|e| Error::Protocol(format!("message cannot be encoded: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::remote::{RemoteMessage, RemotePingRequest};

    fn ping(val1: i32) -> RemoteMessage {
        RemoteMessage {
            remote_ping_request: Some(RemotePingRequest { val1, val2: 0 }),
            ..Default::default()
        }
    }

    fn encoded(msg: &RemoteMessage) -> BytesMut {
        let mut buf = BytesMut::new();
        ProtobufCodec::<RemoteMessage>::default()
            .encode(msg.clone(), &mut buf)
            .expect("encodes");
        buf
    }

    #[test]
    fn decodes_what_it_encodes() {
        let mut buf = encoded(&ping(7));
        let mut codec = ProtobufCodec::<RemoteMessage>::default();
        assert_eq!(codec.decode(&mut buf).expect("decodes"), Some(ping(7)));
        assert!(buf.is_empty());
    }

    #[test]
    fn a_message_split_at_any_byte_is_decoded_once_complete() {
        // 300 makes the varint of the inner value two bytes, a long payload a two-byte prefix.
        let msg = RemoteMessage {
            remote_app_link_launch_request: Some(
                crate::proto::remote::RemoteAppLinkLaunchRequest {
                    app_link: "x".repeat(300),
                },
            ),
            ..Default::default()
        };
        let bytes = encoded(&msg);
        assert!(bytes[0] & 0x80 != 0, "the length prefix has two bytes");
        for split in 0..bytes.len() {
            let mut codec = ProtobufCodec::<RemoteMessage>::default();
            let mut buf = BytesMut::from(&bytes[..split]);
            assert_eq!(
                codec.decode(&mut buf).expect("no error"),
                None,
                "split at {split}"
            );
            buf.extend_from_slice(&bytes[split..]);
            assert_eq!(codec.decode(&mut buf).expect("decodes"), Some(msg.clone()));
        }
    }

    #[test]
    fn several_messages_in_one_read_are_decoded_one_by_one() {
        let mut buf = encoded(&ping(1));
        buf.extend_from_slice(&encoded(&ping(2)));
        let mut codec = ProtobufCodec::<RemoteMessage>::default();
        assert_eq!(codec.decode(&mut buf).expect("decodes"), Some(ping(1)));
        assert_eq!(codec.decode(&mut buf).expect("decodes"), Some(ping(2)));
        assert_eq!(codec.decode(&mut buf).expect("decodes"), None);
    }

    #[test]
    fn a_length_over_the_limit_is_an_error() {
        // Varint of 1 MiB.
        let mut buf = BytesMut::from(&[0x80, 0x80, 0x40][..]);
        let mut codec = ProtobufCodec::<RemoteMessage>::default();
        assert!(matches!(codec.decode(&mut buf), Err(Error::Protocol(_))));
    }

    #[test]
    fn a_prefix_that_never_ends_is_an_error() {
        let mut buf = BytesMut::from(&[0xff; 6][..]);
        let mut codec = ProtobufCodec::<RemoteMessage>::default();
        assert!(matches!(codec.decode(&mut buf), Err(Error::Protocol(_))));
    }

    #[test]
    fn an_empty_message_is_valid() {
        let mut buf = BytesMut::from(&[0x00][..]);
        let mut codec = ProtobufCodec::<RemoteMessage>::default();
        assert_eq!(
            codec.decode(&mut buf).expect("decodes"),
            Some(RemoteMessage::default())
        );
    }

    // Ported tests: the framing of androidtvremote2's ProtobufProtocol, against the decoder.

    /// A message body large enough to need a length varint of more than one byte.
    fn big(size: usize) -> Bytes {
        let msg = RemoteMessage {
            remote_ime_key_inject: Some(crate::proto::remote::RemoteImeKeyInject {
                app_info: Some(crate::proto::remote::RemoteAppInfo {
                    app_package: "a".repeat(size),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        Bytes::from(msg.encode_to_vec())
    }

    /// The body with its length prefix, as it travels on the wire.
    fn frame(body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        prost::encoding::encode_varint(body.len() as u64, &mut out);
        out.extend_from_slice(body);
        out
    }

    fn feed(decoder: &mut FrameDecoder, data: &[u8]) -> Vec<Bytes> {
        decoder.decode(data).expect("valid stream")
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_single_message
    #[test]
    fn single_message() {
        let body = big(200);
        assert_eq!(feed(&mut FrameDecoder::new(), &frame(&body)), vec![body]);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_multiple_messages_in_one_read
    #[test]
    fn multiple_messages_in_one_read() {
        let bodies = vec![big(200), big(10), big(300)];
        let data: Vec<u8> = bodies.iter().flat_map(|b| frame(b)).collect();
        assert_eq!(feed(&mut FrameDecoder::new(), &data), bodies);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_message_split_in_body
    #[test]
    fn message_split_in_body() {
        let body = big(200);
        let data = frame(&body);
        let mut decoder = FrameDecoder::new();
        assert!(feed(&mut decoder, &data[..50]).is_empty());
        assert_eq!(feed(&mut decoder, &data[50..]), vec![body]);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_message_split_inside_length_varint
    #[test]
    fn message_split_inside_length_varint() {
        let body = big(200);
        let data = frame(&body);
        assert!(
            data[0] & 0x80 != 0,
            "the test needs a length varint of two bytes"
        );
        let mut decoder = FrameDecoder::new();
        assert!(feed(&mut decoder, &data[..1]).is_empty());
        assert_eq!(feed(&mut decoder, &data[1..]), vec![body]);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_complete_message_followed_by_partial_varint
    #[test]
    fn complete_message_followed_by_partial_varint() {
        let body = big(200);
        let data = frame(&body);
        let mut decoder = FrameDecoder::new();
        let mut first = data.clone();
        first.push(data[0]);
        assert_eq!(feed(&mut decoder, &first), vec![body.clone()]);
        assert_eq!(feed(&mut decoder, &data[1..]), vec![body]);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_byte_by_byte_and_arbitrary_splits
    #[test]
    fn byte_by_byte_and_arbitrary_splits() {
        let bodies = vec![big(200), big(1), big(20000)];
        let data: Vec<u8> = bodies.iter().flat_map(|b| frame(b)).collect();
        for size in [1, 2, 3, 5, 17, 128, 199, 201] {
            let mut decoder = FrameDecoder::new();
            let frames: Vec<Bytes> = data
                .chunks(size)
                .flat_map(|c| feed(&mut decoder, c))
                .collect();
            assert_eq!(frames, bodies, "pieces of {size} bytes");
        }
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_one_byte_at_a_time
    #[test]
    fn one_byte_at_a_time() {
        let bodies = vec![big(300), big(2)];
        let data: Vec<u8> = bodies.iter().flat_map(|b| frame(b)).collect();
        let mut decoder = FrameDecoder::new();
        let frames: Vec<Bytes> = data
            .iter()
            .flat_map(|byte| feed(&mut decoder, &[*byte]))
            .collect();
        assert_eq!(frames, bodies);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_empty_data_is_ignored
    #[test]
    fn empty_data_is_ignored() {
        let body = big(200);
        let data = frame(&body);
        let mut decoder = FrameDecoder::new();
        assert!(feed(&mut decoder, &data[..50]).is_empty());
        assert!(feed(&mut decoder, &[]).is_empty());
        assert_eq!(feed(&mut decoder, &data[50..]), vec![body]);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_corrupt_length_varint_closes_the_connection
    #[test]
    fn corrupt_length_varint_closes_the_connection() {
        // Eleven continuation bytes: more than any length prefix the protocol allows.
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.decode(&[0xff; 11]),
            Err(Error::Protocol(_))
        ));
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_send_message_writes_length_prefixed_bytes
    #[test]
    fn send_message_writes_length_prefixed_bytes() {
        let msg = ping(7);
        let written = encode(&msg);
        let frames = feed(&mut FrameDecoder::new(), &written);
        assert_eq!(frames.len(), 1);
        assert_eq!(
            RemoteMessage::decode(frames[0].clone()).expect("decodes"),
            msg
        );
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_base.py::test_round_trip_through_both_sides
    #[test]
    fn round_trip_through_both_sides() {
        let messages = vec![ping(1), ping(2), ping(300_000)];
        let written: Vec<u8> = messages.iter().flat_map(|m| encode(m).to_vec()).collect();
        let decoded: Vec<RemoteMessage> = feed(&mut FrameDecoder::new(), &written)
            .into_iter()
            .map(|f| RemoteMessage::decode(f).expect("decodes"))
            .collect();
        assert_eq!(decoded, messages);
    }

    #[test]
    fn a_length_over_the_limit_is_refused_before_the_body_is_buffered() {
        let mut decoder = FrameDecoder::new();
        // Varint of 1 MiB, followed by nothing.
        assert!(matches!(
            decoder.decode(&[0x80, 0x80, 0x40]),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn a_prefix_of_six_bytes_is_refused() {
        assert!(matches!(
            FrameDecoder::new().decode(&[0xff; 6]),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn an_empty_frame_is_a_frame() {
        assert_eq!(feed(&mut FrameDecoder::new(), &[0x00]), vec![Bytes::new()]);
    }

    mod properties {
        use super::super::{FrameDecoder, MAX_MESSAGE_LEN};
        use proptest::prelude::*;

        fn framed(bodies: &[Vec<u8>]) -> Vec<u8> {
            let mut out = Vec::new();
            for body in bodies {
                prost::encoding::encode_varint(body.len() as u64, &mut out);
                out.extend_from_slice(body);
            }
            out
        }

        proptest! {
            /// Any split of a valid stream yields the same frames.
            #[test]
            fn any_split_yields_the_same_frames(
                bodies in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..400), 0..8),
                cuts in prop::collection::vec(1usize..64, 1..32),
            ) {
                let data = framed(&bodies);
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

            /// Arbitrary bytes never panic, and the decoder never holds more than one frame and
            /// the bytes of one read.
            #[test]
            fn arbitrary_bytes_never_panic_or_overbuffer(
                reads in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..8192), 0..16),
            ) {
                let mut decoder = FrameDecoder::new();
                for read in reads {
                    match decoder.decode(&read) {
                        Ok(_) => prop_assert!(decoder.buffered() <= MAX_MESSAGE_LEN + 5 + read.len()),
                        Err(_) => break,
                    }
                }
            }
        }
    }
}

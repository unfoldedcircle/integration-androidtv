//! Message framing: every protobuf message is prefixed with its length as a varint.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::marker::PhantomData;

use bytes::{Buf, BytesMut};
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
}

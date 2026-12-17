//! Cast messages with a JSON payload: built to be sent, and read when received (design D1).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Nothing here prints a payload: the `Debug` of [`CastMessage`] and of [`Inbound`] show the
//! addresses, the namespace, the type, the request number and the size only (design D14).

use std::fmt;

use prost::Message;
use serde_json::{Map, Value};

use crate::SENDER;
use crate::proto::cast_channel::CastMessage;
use crate::proto::cast_channel::cast_message::{PayloadType, ProtocolVersion};

/// The key of the message type in a payload.
const TYPE: &str = "type";
/// The key of the request number in a payload.
const REQUEST_ID: &str = "requestId";

/// A message from this client ([`SENDER`]) to `destination` on `namespace`, with `payload` as
/// its JSON text.
#[must_use]
pub fn json(destination: &str, namespace: &str, payload: &Value) -> CastMessage {
    CastMessage {
        protocol_version: ProtocolVersion::Castv210 as i32,
        source_id: SENDER.to_owned(),
        destination_id: destination.to_owned(),
        namespace: namespace.to_owned(),
        payload_type: PayloadType::String as i32,
        payload_utf8: Some(payload.to_string()),
        payload_binary: None,
    }
}

/// A received message the client can read: a JSON object with a message type.
#[derive(Clone, PartialEq)]
pub struct Inbound {
    /// Who sent it: `receiver-0` or the transport of an app.
    pub source: String,
    /// Whom it is for: [`SENDER`], or `*` for every sender.
    pub destination: String,
    /// The namespace it was sent on.
    pub namespace: String,
    /// The message type, the `type` of the payload, for example `RECEIVER_STATUS`.
    pub kind: String,
    /// The request number it answers, the `requestId` of the payload; 0 for a broadcast, and
    /// when the number is absent or not one a request of this client can have (not an integer
    /// from 0 to 2^32 − 1).
    pub request_id: u32,
    /// The whole payload, the type and the request number included.
    pub payload: Map<String, Value>,
}

/// Why a received message is ignored (spec "A message the client cannot read is ignored").
///
/// It names the kind only: nothing of the message is kept, so it can be logged as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Ignored {
    /// The frame is not a `CastMessage`.
    #[error("the frame is not a Cast message")]
    Undecodable,
    /// The payload is binary, not text.
    #[error("the payload is binary")]
    Binary,
    /// The payload is not JSON, or JSON other than an object.
    #[error("the payload is not a JSON object")]
    NotAnObject,
    /// The payload has no message type, or one that is not text.
    #[error("the payload has no message type")]
    NoType,
}

/// Reads a received frame, the body without its length prefix, into a message.
///
/// # Errors
///
/// [`Ignored`] with the reason when the frame is not a message the client can read. The
/// connection stays up: the caller drops the message.
pub fn read(frame: &[u8]) -> Result<Inbound, Ignored> {
    let msg = CastMessage::decode(frame).map_err(|_| Ignored::Undecodable)?;
    if msg.payload_type != PayloadType::String as i32 {
        return Err(Ignored::Binary);
    }
    let text = msg.payload_utf8.as_deref().ok_or(Ignored::NotAnObject)?;
    let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(text) else {
        return Err(Ignored::NotAnObject);
    };
    let kind = match payload.get(TYPE) {
        Some(Value::String(kind)) => kind.clone(),
        _ => return Err(Ignored::NoType),
    };
    let request_id = payload
        .get(REQUEST_ID)
        .and_then(Value::as_u64)
        .and_then(|id| u32::try_from(id).ok())
        .unwrap_or(0);
    Ok(Inbound {
        source: msg.source_id,
        destination: msg.destination_id,
        namespace: msg.namespace,
        kind,
        request_id,
        payload,
    })
}

impl fmt::Debug for Inbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inbound")
            .field("source", &self.source)
            .field("destination", &self.destination)
            .field("namespace", &self.namespace)
            .field("kind", &self.kind)
            .field("request_id", &self.request_id)
            .field("payload_fields", &self.payload.len())
            .finish()
    }
}

/// Without the payload, which can hold access tokens (design D14).
impl fmt::Debug for CastMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let size = self.payload_utf8.as_ref().map_or(0, String::len)
            + self.payload_binary.as_ref().map_or(0, Vec::len);
        f.debug_struct("CastMessage")
            .field("protocol_version", &self.protocol_version)
            .field("source_id", &self.source_id)
            .field("destination_id", &self.destination_id)
            .field("namespace", &self.namespace)
            .field("payload_type", &self.payload_type)
            .field("payload_size", &size)
            .finish()
    }
}

impl fmt::Debug for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str_name())
    }
}

impl fmt::Debug for PayloadType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str_name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NS_MEDIA, NS_RECEIVER, RECEIVER};
    use serde_json::json;

    /// A message of the receiver to this client with `payload` as its text.
    fn from_receiver(namespace: &str, payload: &str) -> CastMessage {
        CastMessage {
            protocol_version: ProtocolVersion::Castv210 as i32,
            source_id: RECEIVER.into(),
            destination_id: SENDER.into(),
            namespace: namespace.into(),
            payload_type: PayloadType::String as i32,
            payload_utf8: Some(payload.into()),
            payload_binary: None,
        }
    }

    fn read_msg(msg: &CastMessage) -> Result<Inbound, Ignored> {
        read(&msg.encode_to_vec())
    }

    #[test]
    fn a_built_message_comes_from_the_sender_with_its_json() {
        let msg = json(
            "t1",
            NS_MEDIA,
            &json!({"type": "GET_STATUS", "requestId": 3}),
        );
        assert_eq!(msg.protocol_version, ProtocolVersion::Castv210 as i32);
        assert_eq!(msg.source_id, SENDER);
        assert_eq!(msg.destination_id, "t1");
        assert_eq!(msg.namespace, NS_MEDIA);
        assert_eq!(msg.payload_type, PayloadType::String as i32);
        assert_eq!(msg.payload_binary, None);
        let text = msg.payload_utf8.as_deref().expect("a text payload");
        assert_eq!(
            serde_json::from_str::<Value>(text).expect("JSON"),
            json!({"type": "GET_STATUS", "requestId": 3})
        );
    }

    #[test]
    fn every_field_survives_a_round_trip_through_prost() {
        let msg = CastMessage {
            protocol_version: ProtocolVersion::Castv210 as i32,
            source_id: "source".into(),
            destination_id: "destination".into(),
            namespace: "urn:x-cast:test".into(),
            payload_type: PayloadType::Binary as i32,
            payload_utf8: Some("text".into()),
            payload_binary: Some(vec![0, 1, 2, 255]),
        };
        let back = CastMessage::decode(msg.encode_to_vec().as_slice()).expect("decodes");
        assert_eq!(back, msg);
    }

    #[test]
    fn a_received_message_is_read_with_its_type_and_number() {
        let msg = from_receiver(
            NS_RECEIVER,
            r#"{"type": "RECEIVER_STATUS", "requestId": 7, "status": {}}"#,
        );
        let inbound = read_msg(&msg).expect("readable");
        assert_eq!(inbound.source, RECEIVER);
        assert_eq!(inbound.destination, SENDER);
        assert_eq!(inbound.namespace, NS_RECEIVER);
        assert_eq!(inbound.kind, "RECEIVER_STATUS");
        assert_eq!(inbound.request_id, 7);
        assert_eq!(inbound.payload.get("status"), Some(&json!({})));
    }

    #[test]
    fn a_request_number_that_no_request_has_is_a_broadcast() {
        for id in [
            "",
            r#", "requestId": 0"#,
            r#", "requestId": -1"#,
            r#", "requestId": 4294967296"#,
            r#", "requestId": 1.5"#,
            r#", "requestId": "7""#,
            r#", "requestId": null"#,
        ] {
            let msg = from_receiver(NS_MEDIA, &format!(r#"{{"type": "MEDIA_STATUS"{id}}}"#));
            assert_eq!(read_msg(&msg).expect("readable").request_id, 0, "{id}");
        }
        let msg = from_receiver(
            NS_MEDIA,
            r#"{"type": "MEDIA_STATUS", "requestId": 4294967295}"#,
        );
        assert_eq!(read_msg(&msg).expect("readable").request_id, u32::MAX);
    }

    #[test]
    fn a_frame_that_does_not_decode_is_ignored() {
        // A field of tag 2 that announces 100 bytes and ends after one.
        assert_eq!(read(&[0x12, 100, b'x']), Err(Ignored::Undecodable));
    }

    #[test]
    fn a_binary_payload_is_ignored() {
        let mut msg = from_receiver(NS_MEDIA, r#"{"type": "MEDIA_STATUS"}"#);
        msg.payload_type = PayloadType::Binary as i32;
        msg.payload_binary = Some(b"{}".to_vec());
        assert_eq!(read_msg(&msg), Err(Ignored::Binary));
        msg.payload_type = 7;
        assert_eq!(read_msg(&msg), Err(Ignored::Binary));
    }

    #[test]
    fn a_payload_that_is_not_a_json_object_is_ignored() {
        for text in [
            "",
            "not json",
            "[1, 2]",
            "\"type\"",
            "null",
            r#"{"type": "X""#,
        ] {
            let msg = from_receiver(NS_MEDIA, text);
            assert_eq!(read_msg(&msg), Err(Ignored::NotAnObject), "{text}");
        }
        let mut msg = from_receiver(NS_MEDIA, "{}");
        msg.payload_utf8 = None;
        assert_eq!(read_msg(&msg), Err(Ignored::NotAnObject));
    }

    #[test]
    fn a_payload_without_a_type_is_ignored() {
        for text in [
            "{}",
            r#"{"type": 3}"#,
            r#"{"type": null}"#,
            r#"{"responseType": "X"}"#,
        ] {
            let msg = from_receiver(NS_MEDIA, text);
            assert_eq!(read_msg(&msg), Err(Ignored::NoType), "{text}");
        }
    }

    /// Ported from PyChromecast 14.1.1, tests/test_receiver.py::test_response_without_type_is_not_handled
    #[test]
    fn response_without_type_is_not_handled() {
        // The parent's reply to GET_APP_AVAILABILITY: a response type, no type.
        let payload = json!({
            "availability": {"CC1AD845": "APP_AVAILABLE", "233637DE": "APP_UNAVAILABLE"},
            "requestId": 7,
            "responseType": "GET_APP_AVAILABILITY",
        });
        let msg = from_receiver(NS_RECEIVER, &payload.to_string());
        // Not read, so it is neither taken as a receiver status nor as an answer to request 7.
        assert_eq!(read_msg(&msg), Err(Ignored::NoType));
    }

    #[test]
    fn debug_shows_no_payload() {
        let secret = "X-Plex-Token=secret";
        let msg = from_receiver(
            NS_MEDIA,
            &json!({"type": "MEDIA_STATUS", "requestId": 1, "token": secret}).to_string(),
        );
        let text = format!("{msg:?}");
        assert!(!text.contains("secret"), "{text}");
        assert!(
            text.contains(NS_MEDIA) && text.contains("payload_size"),
            "{text}"
        );

        let inbound = read_msg(&msg).expect("readable");
        let text = format!("{inbound:?}");
        assert!(!text.contains("secret"), "{text}");
        assert!(text.contains("MEDIA_STATUS"), "{text}");
    }
}

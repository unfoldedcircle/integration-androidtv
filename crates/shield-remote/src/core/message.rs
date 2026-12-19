//! The messages the client sends, each as the [`Envelope`] that carries it (design D2).
//!
//! The client sets `service` and `service_number` to the same number, and never sends a
//! service it does not define.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use prost::Message;

use crate::proto::shield::{
    AppsCommand, AppsMessage, AuthCommand, AuthMessage, Envelope, Hello, HelloCommand,
    HostInfoCommand, HostInfoMessage, Launch, PairingCode, Platform, Service,
};

/// An envelope for a message of `service`.
#[must_use]
pub fn envelope(service: Service, payload: Vec<u8>) -> Envelope {
    Envelope {
        service: service as i32,
        payload,
        service_number: service as i32,
        ..Envelope::default()
    }
}

/// The greeting: the client's name, shown on the TV while pairing, and the capability bits of
/// the services it supports.
#[must_use]
pub fn hello(client_name: &str, capabilities: i32) -> Envelope {
    let hello = Hello {
        command: HelloCommand::Hello as i32,
        client_name: client_name.to_owned(),
        platform: Platform::Android as i32,
        capabilities,
    };
    envelope(Service::Hello, hello.encode_to_vec())
}

fn auth(command: AuthCommand, body: Vec<u8>) -> Envelope {
    let message = AuthMessage {
        command: command as i32,
        body,
    };
    envelope(Service::Auth, message.encode_to_vec())
}

/// Asks the SHIELD to show a pairing code.
#[must_use]
pub fn code_request() -> Envelope {
    auth(AuthCommand::CodeRequest, Vec::new())
}

/// The code the user read, with the client identifier. Holds both secrets: never log it.
#[must_use]
pub fn code(code: &str, client_id: &str) -> Envelope {
    let body = PairingCode {
        code: code.to_owned(),
        client_id: client_id.to_owned(),
    };
    auth(AuthCommand::Code, body.encode_to_vec())
}

/// Asks the SHIELD to forget the certificate of this connection.
#[must_use]
pub fn unpair() -> Envelope {
    auth(AuthCommand::Unpair, Vec::new())
}

/// Asks for host information.
#[must_use]
pub fn host_info_request() -> Envelope {
    let message = HostInfoMessage {
        command: HostInfoCommand::Request as i32,
        body: Vec::new(),
    };
    envelope(Service::HostInfo, message.encode_to_vec())
}

/// Asks for the list of installed apps. The command is 0, so the payload is empty.
#[must_use]
pub fn app_list_request() -> Envelope {
    let message = AppsMessage {
        command: AppsCommand::ListRequest as i32,
        body: Vec::new(),
    };
    envelope(Service::Apps, message.encode_to_vec())
}

/// Asks the SHIELD to start the app with `package`.
#[must_use]
pub fn launch(package: &str) -> Envelope {
    let body = Launch {
        package: package.to_owned(),
    };
    let message = AppsMessage {
        command: AppsCommand::Launch as i32,
        body: body.encode_to_vec(),
    };
    envelope(Service::Apps, message.encode_to_vec())
}

/// A round-trip message with `timestamp`, which the SHIELD sends back unchanged.
#[must_use]
pub fn round_trip(timestamp: u64) -> Envelope {
    Envelope {
        timestamp,
        ..Envelope::default()
    }
}

/// The service an envelope belongs to: `service_number`, or `service` when that is 0, as the
/// SHIELD reads it.
#[must_use]
pub fn service_of(envelope: &Envelope) -> i32 {
    if envelope.service_number != 0 {
        envelope.service_number
    } else {
        envelope.service
    }
}

/// Whether an envelope is a round-trip message: only a timestamp.
#[must_use]
pub fn is_round_trip(envelope: &Envelope) -> bool {
    envelope.timestamp != 0 && service_of(envelope) == 0 && envelope.payload.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::framing::encode;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn written(envelope: &Envelope) -> String {
        hex(&encode(envelope).concat())
    }

    /// The test vectors of the crate's own encoding: each message as written to TLS.
    #[test]
    fn each_message_has_the_bytes_of_its_test_vector() {
        let cases = [
            (
                "greeting",
                hello("My remote", 14_051),
                "0801121208011209 4d792072656d6f7465 180128e36d 1801",
            ),
            ("code request", code_request(), "080a120308cd08 180a"),
            (
                "code",
                code("123456", "my-remote-0001"),
                "080a121d08d10812180a06313233343536120e6d792d72656d6f74652d30303031 180a",
            ),
            ("app list request", app_list_request(), "08f107 18f107"),
            (
                "launch",
                launch("com.netflix.ninja"),
                "08f107121708021213 0a11636f6d2e6e6574666c69782e6e696e6a61 18f107",
            ),
            (
                "round trip",
                round_trip(1_766_072_400_000),
                "2880f1f890b333",
            ),
            (
                "host information request",
                host_info_request(),
                "080b120308cd08 180b",
            ),
            ("unpair", unpair(), "080a120308981118 0a"),
        ];
        for (case, envelope, expected) in cases {
            assert_eq!(written(&envelope), expected.replace(' ', ""), "{case}");
        }
    }

    #[test]
    fn the_service_falls_back_to_field_1() {
        let only_field_1 = Envelope {
            service: 1009,
            ..Envelope::default()
        };
        assert_eq!(service_of(&only_field_1), 1009);
        let both = Envelope {
            service: 1,
            service_number: 10,
            ..Envelope::default()
        };
        assert_eq!(service_of(&both), 10);
        assert!(is_round_trip(&round_trip(5)));
        assert!(!is_round_trip(&app_list_request()));
    }
}

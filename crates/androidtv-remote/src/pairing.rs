//! Pairing with an Android TV.
//!
//! Pairing has two steps with the user in between:
//!
//! 1. [`Pairing::start`] connects to the pairing service and negotiates a six-character
//!    hexadecimal code. The TV now shows the code.
//! 2. [`Pairing::finish`] sends a secret derived from the code and from the keys of both
//!    certificates. The TV then trusts the client identity.
//!
//! The connection has to stay open between the two steps. Dropping the [`Pairing`] cancels it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_util::codec::Framed;

use crate::device_cert::RsaPublicKey;
use crate::framing::ProtobufCodec;
use crate::proto::polo::options::{Encoding, RoleType, encoding::EncodingType};
use crate::proto::polo::outer_message::Status;
use crate::proto::polo::{Configuration, Options, OuterMessage, PairingRequest, Secret};
use crate::tls::TlsInfo;
use crate::{DeviceCertificate, Error, Identity, tls};

/// How long the TV may take to answer one pairing message. Every step is answered by the TV
/// itself; none waits for the user.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// Name of the service the client asks to be paired with.
const SERVICE_NAME: &str = "atvremote";
/// Length of the code the TV shows.
const CODE_LEN: usize = 6;
const PROTOCOL_VERSION: u32 = 2;

/// A pairing in progress: the TV shows the code and waits for [`Pairing::finish`].
#[derive(Debug)]
pub struct Pairing {
    framed: Framed<TlsStream<TcpStream>, ProtobufCodec<OuterMessage>>,
    client_key: RsaPublicKey,
    device: DeviceCertificate,
    tls: TlsInfo,
}

impl Pairing {
    /// Starts pairing with the TV at `host`. On success the TV shows the pairing code.
    ///
    /// `port` is [`PAIRING_PORT`](crate::PAIRING_PORT) on a real TV. `client_name` is shown on
    /// the TV. `timeout` limits connecting; each protocol step has [`STEP_TIMEOUT`].
    ///
    /// # Errors
    ///
    /// The errors of [`tls::connect`], [`Error::Timeout`] if the TV stops answering,
    /// [`Error::PairingRejected`] if it answers with an error status, and [`Error::Protocol`] if
    /// it answers with something else than the protocol expects.
    pub async fn start(
        host: &str,
        port: u16,
        identity: &Identity,
        client_name: &str,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let connection = tls::connect(host, port, identity, timeout).await?;
        let device = DeviceCertificate::parse(&connection.info.certificate)?;
        let mut pairing = Self {
            framed: Framed::new(connection.stream, ProtobufCodec::default()),
            client_key: identity.public_key().clone(),
            device,
            tls: connection.info,
        };

        let hexadecimal = Encoding {
            r#type: EncodingType::Hexadecimal as i32,
            symbol_length: CODE_LEN as u32,
        };

        pairing
            .send(OuterMessage {
                pairing_request: Some(PairingRequest {
                    service_name: SERVICE_NAME.to_owned(),
                    client_name: Some(client_name.to_owned()),
                }),
                ..message()
            })
            .await?;
        pairing
            .expect("the pairing request", |m| m.pairing_request_ack.is_some())
            .await?;

        pairing
            .send(OuterMessage {
                options: Some(Options {
                    input_encodings: vec![hexadecimal],
                    output_encodings: Vec::new(),
                    preferred_role: Some(RoleType::Input as i32),
                }),
                ..message()
            })
            .await?;
        pairing
            .expect("the pairing options", |m| m.options.is_some())
            .await?;

        pairing
            .send(OuterMessage {
                configuration: Some(Configuration {
                    encoding: hexadecimal,
                    client_role: RoleType::Input as i32,
                }),
                ..message()
            })
            .await?;
        pairing
            .expect("the pairing configuration", |m| {
                m.configuration_ack.is_some()
            })
            .await?;

        Ok(pairing)
    }

    /// The TV being paired, as its certificate describes it.
    #[must_use]
    pub fn device(&self) -> &DeviceCertificate {
        &self.device
    }

    /// What the TLS handshake of the pairing connection negotiated.
    #[must_use]
    pub fn tls(&self) -> &TlsInfo {
        &self.tls
    }

    /// Finishes pairing with the `code` the TV shows.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCode`] if the code is not six hexadecimal characters or was mistyped (its
    /// first two characters are a checksum; nothing is sent to the TV in this case, so the user
    /// can be asked again with [`Pairing::check_code`] beforehand). [`Error::PairingRejected`] if
    /// the TV refuses the secret.
    pub async fn finish(mut self, code: &str) -> Result<DeviceCertificate, Error> {
        let secret = pairing_secret(&self.client_key, &self.device.public_key, code)?;
        self.send(OuterMessage {
            secret: Some(Secret {
                secret: secret.to_vec(),
            }),
            ..message()
        })
        .await?;
        self.expect("the pairing secret", |m| m.secret_ack.is_some())
            .await?;
        Ok(self.device)
    }

    /// Checks a code without sending anything: its format, and its checksum against the keys of
    /// this pairing.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCode`] with the reason.
    pub fn check_code(&self, code: &str) -> Result<(), Error> {
        pairing_secret(&self.client_key, &self.device.public_key, code).map(|_| ())
    }

    async fn send(&mut self, msg: OuterMessage) -> Result<(), Error> {
        self.framed.send(msg).await
    }

    /// Waits for the answer to `what` and checks that it is the expected kind of message.
    async fn expect(
        &mut self,
        what: &'static str,
        is_expected: impl Fn(&OuterMessage) -> bool,
    ) -> Result<(), Error> {
        let msg = tokio::time::timeout(STEP_TIMEOUT, self.framed.next())
            .await
            .map_err(|_| Error::Timeout(STEP_TIMEOUT, what))?
            .ok_or(Error::ConnectionClosed)??;
        if msg.status != Status::Ok as i32 {
            return Err(Error::PairingRejected(msg.status));
        }
        if is_expected(&msg) {
            Ok(())
        } else {
            Err(Error::Protocol(format!("unexpected answer to {what}")))
        }
    }
}

fn message() -> OuterMessage {
    OuterMessage {
        protocol_version: PROTOCOL_VERSION,
        status: Status::Ok as i32,
        ..Default::default()
    }
}

/// Computes the secret that proves knowledge of the pairing code.
///
/// The secret is the SHA-256 over the modulus and exponent of the client key, the modulus and
/// exponent of the TV key, and the code without its first two characters. Those two characters
/// are the first byte of the secret, which lets a mistyped code be detected locally.
fn pairing_secret(
    client: &RsaPublicKey,
    device: &RsaPublicKey,
    code: &str,
) -> Result<[u8; 32], Error> {
    if code.len() != CODE_LEN || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::InvalidCode(
            "the code has six characters, each 0-9 or A-F",
        ));
    }
    let byte = |i: usize| {
        u8::from_str_radix(&code[i..i + 2], 16).map_err(|_| Error::InvalidCode("not hexadecimal"))
    };
    let (checksum, nonce) = (byte(0)?, [byte(2)?, byte(4)?]);

    let secret: [u8; 32] = Sha256::new()
        .chain_update(&client.modulus)
        .chain_update(&client.exponent)
        .chain_update(&device.modulus)
        .chain_update(&device.exponent)
        .chain_update(nonce)
        .finalize()
        .into();

    if secret[0] == checksum {
        Ok(secret)
    } else {
        Err(Error::InvalidCode(
            "the code does not match; it was mistyped or belongs to another pairing",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> (RsaPublicKey, RsaPublicKey) {
        (
            RsaPublicKey {
                modulus: vec![0xC1, 0x02, 0x03],
                exponent: vec![1, 0, 1],
            },
            RsaPublicKey {
                modulus: vec![0xD4, 0x05, 0x06, 0x07],
                exponent: vec![1, 0, 1],
            },
        )
    }

    // The expected values are computed with Python's hashlib, as androidtvremote2 does:
    // sha256(c1 02 03 | 01 00 01 | d4 05 06 07 | 01 00 01 | ab cd)
    const CODE: &str = "02ABCD";
    const SECRET_HEX: &str = "0296017f5d64f2e2d6ae241d2b8c71759e6ed24d6fa4e3594c3dbcf30ce40ff4";

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn secret_matches_the_reference_implementation() {
        let (client, device) = keys();
        assert_eq!(
            hex(&pairing_secret(&client, &device, CODE).expect("valid code")),
            SECRET_HEX
        );
    }

    #[test]
    fn the_code_is_not_case_sensitive() {
        let (client, device) = keys();
        assert_eq!(
            pairing_secret(&client, &device, &CODE.to_lowercase()).expect("valid code"),
            pairing_secret(&client, &device, CODE).expect("valid code")
        );
    }

    #[test]
    fn a_mistyped_code_is_detected_by_its_checksum() {
        let (client, device) = keys();
        let mut mistyped = CODE.to_owned();
        mistyped.replace_range(5..6, if CODE.ends_with('0') { "1" } else { "0" });
        assert!(matches!(
            pairing_secret(&client, &device, &mistyped),
            Err(Error::InvalidCode(_))
        ));
    }

    #[test]
    fn a_code_of_another_key_is_detected() {
        let (client, mut device) = keys();
        device.modulus[0] ^= 1;
        assert!(matches!(
            pairing_secret(&client, &device, CODE),
            Err(Error::InvalidCode(_))
        ));
    }

    #[test]
    fn malformed_codes_are_rejected() {
        let (client, device) = keys();
        for code in ["", "12345", "1234567", "12G456", "12 456", "ＡＢＣ"] {
            assert!(
                matches!(
                    pairing_secret(&client, &device, code),
                    Err(Error::InvalidCode(_))
                ),
                "{code:?}"
            );
        }
    }
}

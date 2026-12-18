//! The pairing part of the protocol core (design D4 of the change protocol-crate).
//!
//! A [`Machine`] runs the fixed exchange of the pairing service: pairing request, options and
//! configuration, then the code the TV shows, then the secret. It owns no connection and reads no
//! clock. The caller feeds it what happens as an [`Input`] with the current time and executes the
//! returned [`Output`]s in order; [`Machine::deadline`] says when it wants a [`Input::Tick`].
//!
//! - Every step the TV owes an answer to has [`STEP_TIMEOUT`]. While the code is shown there is
//!   no deadline: the user types, and the TV decides how long it waits.
//! - A code is checked locally. A wrong one is refused with [`Error::InvalidCode`], nothing is
//!   sent and the code stays shown, so the next code can be submitted.
//! - A status other than OK, a message the step does not expect, an undecodable message, a step
//!   deadline and the end of the connection end the pairing with [`Output::Failed`]. A repeated
//!   answer to a step that is already done is ignored, as the parent library does.
//!
//! Neither the code nor the secret is kept, logged or put into an error (design D11).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::{Duration, Instant};

use bytes::Bytes;
use prost::Message;
use sha2::{Digest, Sha256};

use crate::Error;
use crate::device_cert::RsaPublicKey;
use crate::framing;
use crate::proto::polo::options::{Encoding, RoleType, encoding::EncodingType};
use crate::proto::polo::outer_message::{Payload, Status};
use crate::proto::polo::{Configuration, Options, OuterMessage, PairingRequest, Secret};

/// How long the TV may take to answer one pairing message. Every step is answered by the TV
/// itself; none waits for the user.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// Name of the service the client asks to be paired with.
pub const SERVICE_NAME: &str = "atvremote";

/// Protocol version every pairing message carries.
pub const PROTOCOL_VERSION: i32 = 2;

/// Length of the code the TV shows.
const CODE_LEN: usize = 6;

const CODE_LENGTH: &str = "the code has six characters";
const CODE_HEX: &str = "the code is hexadecimal: each character is 0-9 or A-F";
const CODE_MISMATCH: &str =
    "the code does not match; it was mistyped or belongs to another pairing";
const CODE_NOT_EXPECTED: &str = "the pairing does not wait for a code at this step";

/// Where the pairing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The pairing request was sent; the TV acknowledges it next.
    WaitingForRequestAck,
    /// The options were sent; the TV answers with its options next.
    WaitingForOptions,
    /// The configuration was sent; the TV acknowledges it next and then shows the code.
    WaitingForConfigurationAck,
    /// The TV shows the code and waits for the user; [`Input::Code`] goes on.
    CodeShown,
    /// The secret was sent; the TV acknowledges it next.
    WaitingForSecretAck,
    /// The TV accepted the secret. Nothing follows; the connection can be closed.
    Paired,
    /// The pairing ended with an error. Nothing follows; the connection is to be closed.
    Failed,
}

/// What happened, for [`Machine::handle`].
pub enum Input {
    /// The body of one message received from the TV, without its length prefix, as
    /// [`framing::FrameDecoder`] returns it.
    Frame(Bytes),
    /// The code the user typed. Its `Debug` output does not show it.
    Code(String),
    /// The time passed; sent at [`Machine::deadline`] or later.
    Tick,
    /// The connection ended.
    Closed,
}

/// What to do, returned by [`Machine::handle`] in the order it is to be done.
pub enum Output {
    /// Write `bytes`: one message with its length prefix. `kind` names the message for the log;
    /// the bytes may hold the secret and are not to be logged. The `Debug` output shows the kind
    /// and the length only.
    Send {
        /// What the message is: `pairing request`, `options`, `configuration` or `secret`.
        kind: &'static str,
        /// The encoded message with its length prefix.
        bytes: Bytes,
    },
    /// The TV shows the code now; ask the user for it.
    CodeShown,
    /// The submitted code was refused and nothing was sent. With [`Error::InvalidCode`] the
    /// pairing stays where it was and another code can be submitted; with
    /// [`Error::ConnectionClosed`] the pairing is already over.
    CodeRejected(Error),
    /// The TV accepted the secret: the client identity is paired.
    Paired,
    /// The pairing ended with this error; close the connection.
    Failed(Error),
}

/// An answer of the TV, in the order the exchange expects them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Answer {
    RequestAck,
    Options,
    ConfigurationAck,
    SecretAck,
}

/// Checks a code against the keys of a pairing without sending anything: its form, and its first
/// two characters against the secret.
///
/// # Errors
///
/// [`Error::InvalidCode`] with the reason.
pub fn check_code(
    client_key: &RsaPublicKey,
    tv_key: &RsaPublicKey,
    code: &str,
) -> Result<(), Error> {
    pairing_secret(client_key, tv_key, code).map(|_| ())
}

/// The pairing state machine. See the [module documentation](self).
#[derive(Debug)]
pub struct Machine {
    client_key: RsaPublicKey,
    tv_key: RsaPublicKey,
    state: State,
    deadline: Option<Instant>,
}

impl Machine {
    /// Starts a pairing on a connection to the pairing service that was just opened.
    ///
    /// `client_name` is shown on the TV. `client_key` is the key of the client identity,
    /// `tv_key` the key of the certificate the TV presented on this connection; the secret is
    /// computed from both. Returns the machine and the pairing request to send.
    #[must_use]
    pub fn new(
        client_name: &str,
        client_key: RsaPublicKey,
        tv_key: RsaPublicKey,
        now: Instant,
    ) -> (Self, Vec<Output>) {
        let machine = Self {
            client_key,
            tv_key,
            state: State::WaitingForRequestAck,
            deadline: Some(now + STEP_TIMEOUT),
        };
        let request = send(
            "pairing request",
            OuterMessage {
                payload: Some(Payload::PairingRequest(PairingRequest {
                    service_name: SERVICE_NAME.to_owned(),
                    client_name: Some(client_name.to_owned()),
                })),
                ..message()
            },
        );
        (machine, vec![request])
    }

    /// Where the pairing is.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    /// When the machine wants an [`Input::Tick`]: [`STEP_TIMEOUT`] after a message the TV has to
    /// answer was sent. `None` while the code is shown and after the end.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Checks a code without changing anything: its form, and its check characters against the
    /// keys of this pairing.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCode`] with the reason, which never contains the code.
    pub fn check_code(&self, code: &str) -> Result<(), Error> {
        check_code(&self.client_key, &self.tv_key, code)
    }

    /// Feeds what happened at `now` and returns what to do, in order.
    pub fn handle(&mut self, input: Input, now: Instant) -> Vec<Output> {
        if matches!(self.state, State::Paired | State::Failed) {
            // The pairing is over; only a code still gets an answer.
            return match input {
                Input::Code(_) => vec![Output::CodeRejected(Error::ConnectionClosed)],
                Input::Frame(_) | Input::Tick | Input::Closed => Vec::new(),
            };
        }
        match input {
            Input::Frame(body) => self.on_frame(body, now),
            Input::Code(code) => self.on_code(&code, now),
            Input::Tick => match self.deadline {
                Some(deadline) if now >= deadline => {
                    let waiting_for = self.waiting_for();
                    self.fail(Error::Timeout(STEP_TIMEOUT, waiting_for))
                }
                _ => Vec::new(),
            },
            Input::Closed => self.fail(Error::ConnectionClosed),
        }
    }

    fn on_frame(&mut self, body: Bytes, now: Instant) -> Vec<Output> {
        let msg = match OuterMessage::decode(body) {
            Ok(msg) => msg,
            Err(e) => return self.fail(Error::Protocol(format!("invalid pairing message: {e}"))),
        };
        if msg.status != Status::Ok as i32 {
            return self.fail(Error::PairingRejected(msg.status));
        }
        let Some(answer) = answer(&msg) else {
            return self.fail(Error::Protocol(format!(
                "a pairing message that is no answer to the client, while {}",
                self.waiting_for()
            )));
        };

        // The answer the TV owes next, and whether it may come now: the secret has to be sent
        // before it can be acknowledged.
        let (next, open) = match self.state {
            State::WaitingForRequestAck => (Answer::RequestAck, true),
            State::WaitingForOptions => (Answer::Options, true),
            State::WaitingForConfigurationAck => (Answer::ConfigurationAck, true),
            State::CodeShown => (Answer::SecretAck, false),
            State::WaitingForSecretAck => (Answer::SecretAck, true),
            State::Paired | State::Failed => return Vec::new(),
        };
        if answer < next {
            // The same answer again, to a step that is done.
            return Vec::new();
        }
        if answer > next || !open {
            return self.fail(Error::Protocol(format!(
                "an answer out of order ({answer:?}), while {}",
                self.waiting_for()
            )));
        }

        match answer {
            Answer::RequestAck => self.wait(State::WaitingForOptions, now, options()),
            Answer::Options => self.wait(State::WaitingForConfigurationAck, now, configuration()),
            Answer::ConfigurationAck => {
                self.state = State::CodeShown;
                self.deadline = None;
                vec![Output::CodeShown]
            }
            Answer::SecretAck => {
                self.state = State::Paired;
                self.deadline = None;
                vec![Output::Paired]
            }
        }
    }

    fn on_code(&mut self, code: &str, now: Instant) -> Vec<Output> {
        if self.state != State::CodeShown {
            return vec![Output::CodeRejected(Error::InvalidCode(CODE_NOT_EXPECTED))];
        }
        match pairing_secret(&self.client_key, &self.tv_key, code) {
            Ok(secret) => self.wait(
                State::WaitingForSecretAck,
                now,
                send(
                    "secret",
                    OuterMessage {
                        payload: Some(Payload::Secret(Secret {
                            secret: secret.to_vec(),
                        })),
                        ..message()
                    },
                ),
            ),
            Err(e) => vec![Output::CodeRejected(e)],
        }
    }

    /// Sends a message the TV has to answer within [`STEP_TIMEOUT`].
    fn wait(&mut self, state: State, now: Instant, msg: Output) -> Vec<Output> {
        self.state = state;
        self.deadline = Some(now + STEP_TIMEOUT);
        vec![msg]
    }

    fn fail(&mut self, error: Error) -> Vec<Output> {
        self.state = State::Failed;
        self.deadline = None;
        vec![Output::Failed(error)]
    }

    /// What the client waits for, for the error texts.
    fn waiting_for(&self) -> &'static str {
        match self.state {
            State::WaitingForRequestAck => "waiting for the TV to acknowledge the pairing request",
            State::WaitingForOptions => "waiting for the pairing options of the TV",
            State::WaitingForConfigurationAck => {
                "waiting for the TV to acknowledge the pairing configuration"
            }
            State::CodeShown => "the code is shown",
            State::WaitingForSecretAck => "waiting for the TV to acknowledge the pairing secret",
            State::Paired | State::Failed => "the pairing is over",
        }
    }
}

/// Which answer of the TV a message is; `None` for a message the TV does not send.
fn answer(msg: &OuterMessage) -> Option<Answer> {
    match msg.payload.as_ref()? {
        Payload::PairingRequestAck(_) => Some(Answer::RequestAck),
        Payload::Options(_) => Some(Answer::Options),
        Payload::ConfigurationAck(_) => Some(Answer::ConfigurationAck),
        Payload::SecretAck(_) => Some(Answer::SecretAck),
        Payload::PairingRequest(_) | Payload::Configuration(_) | Payload::Secret(_) => None,
    }
}

/// A message with the protocol version and status every pairing message carries.
fn message() -> OuterMessage {
    OuterMessage {
        protocol_version: PROTOCOL_VERSION,
        status: Status::Ok as i32,
        ..Default::default()
    }
}

/// The encoding the client offers: hexadecimal with six symbols.
fn hexadecimal() -> Encoding {
    Encoding {
        r#type: EncodingType::Hexadecimal as i32,
        symbol_length: CODE_LEN as u32,
    }
}

fn options() -> Output {
    send(
        "options",
        OuterMessage {
            payload: Some(Payload::Options(Options {
                input_encodings: vec![hexadecimal()],
                output_encodings: Vec::new(),
                preferred_role: Some(RoleType::Input as i32),
            })),
            ..message()
        },
    )
}

fn configuration() -> Output {
    send(
        "configuration",
        OuterMessage {
            payload: Some(Payload::Configuration(Configuration {
                encoding: hexadecimal(),
                client_role: RoleType::Input as i32,
            })),
            ..message()
        },
    )
}

fn send(kind: &'static str, msg: OuterMessage) -> Output {
    Output::Send {
        kind,
        bytes: framing::encode(&msg),
    }
}

/// Computes the secret that proves knowledge of the pairing code.
///
/// The secret is the SHA-256 over the modulus and exponent of the client key, the modulus and
/// exponent of the TV key (each big-endian without leading zeros), and the last four characters
/// of the code as two bytes. The first two characters are the first byte of the secret, which
/// lets a mistyped code be found before it is sent.
fn pairing_secret(client: &RsaPublicKey, tv: &RsaPublicKey, code: &str) -> Result<[u8; 32], Error> {
    if code.len() != CODE_LEN {
        return Err(Error::InvalidCode(CODE_LENGTH));
    }
    if !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::InvalidCode(CODE_HEX));
    }
    // Six ASCII characters: every slice falls on a character boundary.
    let byte = |i: usize| {
        u8::from_str_radix(&code[i..i + 2], 16).map_err(|_| Error::InvalidCode(CODE_HEX))
    };
    let (check, nonce) = (byte(0)?, [byte(2)?, byte(4)?]);

    let secret: [u8; 32] = Sha256::new()
        .chain_update(&client.modulus)
        .chain_update(&client.exponent)
        .chain_update(&tv.modulus)
        .chain_update(&tv.exponent)
        .chain_update(nonce)
        .finalize()
        .into();

    if secret[0] == check {
        Ok(secret)
    } else {
        Err(Error::InvalidCode(CODE_MISMATCH))
    }
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame(body) => write!(f, "Frame({} bytes)", body.len()),
            Self::Code(_) => f.write_str("Code(..)"),
            Self::Tick => f.write_str("Tick"),
            Self::Closed => f.write_str("Closed"),
        }
    }
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send { kind, bytes } => write!(f, "Send({kind}, {} bytes)", bytes.len()),
            Self::CodeShown => f.write_str("CodeShown"),
            Self::CodeRejected(e) => f.debug_tuple("CodeRejected").field(e).finish(),
            Self::Paired => f.write_str("Paired"),
            Self::Failed(e) => f.debug_tuple("Failed").field(e).finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;
    use crate::framing::FrameDecoder;
    use crate::proto::polo::{ConfigurationAck, PairingRequestAck, SecretAck};

    /// The client's messages of the pairing, by the payload the test expects.
    trait Sent {
        fn pairing_request(self) -> PairingRequest;
        fn options(self) -> Options;
        fn configuration(self) -> Configuration;
        fn secret(self) -> Secret;
    }

    impl Sent for OuterMessage {
        fn pairing_request(self) -> PairingRequest {
            match self.payload {
                Some(Payload::PairingRequest(request)) => request,
                other => panic!("a pairing request, not {other:?}"),
            }
        }

        fn options(self) -> Options {
            match self.payload {
                Some(Payload::Options(options)) => options,
                other => panic!("options, not {other:?}"),
            }
        }

        fn configuration(self) -> Configuration {
            match self.payload {
                Some(Payload::Configuration(configuration)) => configuration,
                other => panic!("a configuration, not {other:?}"),
            }
        }

        fn secret(self) -> Secret {
            match self.payload {
                Some(Payload::Secret(secret)) => secret,
                other => panic!("a secret, not {other:?}"),
            }
        }
    }

    /// The instant the tests count from. Tests may read the clock; the code of the core may not.
    fn t0() -> Instant {
        Instant::now()
    }

    fn at(t0: Instant, millis: u64) -> Instant {
        t0 + Duration::from_millis(millis)
    }

    /// A key of 2048 bits whose bytes follow from `seed`, as a TV or a client would have.
    fn key(seed: u8) -> RsaPublicKey {
        RsaPublicKey {
            modulus: std::iter::once(0xC0 | seed)
                .chain((1..=255u8).map(|i| i.wrapping_mul(seed | 1).wrapping_add(seed)))
                .collect(),
            exponent: vec![1, 0, 1],
        }
    }

    fn client_key() -> RsaPublicKey {
        key(7)
    }

    fn tv_key() -> RsaPublicKey {
        key(42)
    }

    /// The code a TV would show for these keys and the random part `nonce`, with the secret;
    /// computed here without the code of the core.
    fn code_for(client: &RsaPublicKey, tv: &RsaPublicKey, nonce: [u8; 2]) -> (String, Vec<u8>) {
        let secret = Sha256::new()
            .chain_update(&client.modulus)
            .chain_update(&client.exponent)
            .chain_update(&tv.modulus)
            .chain_update(&tv.exponent)
            .chain_update(nonce)
            .finalize();
        (
            format!("{:02X}{:02X}{:02X}", secret[0], nonce[0], nonce[1]),
            secret.to_vec(),
        )
    }

    /// The right code for the test keys.
    fn right_code() -> String {
        code_for(&client_key(), &tv_key(), [0xAB, 0xCD]).0
    }

    /// The right code with wrong check characters.
    fn mistyped(code: &str) -> String {
        let check = u8::from_str_radix(&code[..2], 16).expect("hex");
        format!("{:02X}{}", check.wrapping_add(1), &code[2..])
    }

    /// A message of the TV, with version 2 and status OK, as the body of a frame.
    fn tv(msg: OuterMessage) -> Input {
        Input::Frame(Bytes::from(msg.encode_to_vec()))
    }

    fn request_ack() -> Input {
        tv(OuterMessage {
            payload: Some(Payload::PairingRequestAck(PairingRequestAck {
                server_name: Some("Living room".to_owned()),
            })),
            ..message()
        })
    }

    fn tv_options() -> Input {
        tv(OuterMessage {
            payload: Some(Payload::Options(Options {
                input_encodings: vec![hexadecimal()],
                output_encodings: Vec::new(),
                preferred_role: Some(RoleType::Input as i32),
            })),
            ..message()
        })
    }

    fn configuration_ack() -> Input {
        tv(OuterMessage {
            payload: Some(Payload::ConfigurationAck(ConfigurationAck {})),
            ..message()
        })
    }

    fn secret_ack() -> Input {
        tv(OuterMessage {
            payload: Some(Payload::SecretAck(SecretAck {
                secret: vec![0; 32],
            })),
            ..message()
        })
    }

    /// The messages in the outputs, decoded as the TV reads them.
    fn sent(outputs: &[Output]) -> Vec<OuterMessage> {
        let mut decoder = FrameDecoder::new();
        outputs
            .iter()
            .filter_map(|o| match o {
                Output::Send { bytes, .. } => Some(bytes),
                _ => None,
            })
            .flat_map(|bytes| decoder.decode(bytes).expect("one whole frame"))
            .map(|frame| OuterMessage::decode(frame).expect("decodes"))
            .collect()
    }

    /// A short name of an output, for tables.
    fn label(output: &Output) -> String {
        match output {
            Output::Send { kind, .. } => format!("send {kind}"),
            Output::CodeShown => "code shown".to_owned(),
            Output::CodeRejected(e) => format!("code rejected: {:?}", e.kind()),
            Output::Paired => "paired".to_owned(),
            Output::Failed(e) => format!("failed: {:?}", e.kind()),
        }
    }

    fn labels(outputs: &[Output]) -> Vec<String> {
        outputs.iter().map(label).collect()
    }

    fn start(t0: Instant) -> (Machine, Vec<Output>) {
        Machine::new("pytest", client_key(), tv_key(), t0)
    }

    /// A machine that shows the code, with everything it sent on the way.
    fn code_shown(t0: Instant) -> (Machine, Vec<Output>) {
        let (mut machine, mut outputs) = start(t0);
        for input in [request_ack(), tv_options(), configuration_ack()] {
            outputs.extend(machine.handle(input, t0));
        }
        assert_eq!(machine.state(), State::CodeShown);
        (machine, outputs)
    }

    /// A machine that sent the secret.
    fn secret_sent(t0: Instant) -> Machine {
        let (mut machine, _) = code_shown(t0);
        machine.handle(Input::Code(right_code()), t0);
        assert_eq!(machine.state(), State::WaitingForSecretAck);
        machine
    }

    /// The inputs that bring a new machine to each state, all at the start time.
    fn ways_to(state: State) -> Vec<Input> {
        match state {
            State::WaitingForRequestAck => vec![],
            State::WaitingForOptions => vec![request_ack()],
            State::WaitingForConfigurationAck => vec![request_ack(), tv_options()],
            State::CodeShown => vec![request_ack(), tv_options(), configuration_ack()],
            State::WaitingForSecretAck => vec![
                request_ack(),
                tv_options(),
                configuration_ack(),
                Input::Code(right_code()),
            ],
            State::Paired => vec![
                request_ack(),
                tv_options(),
                configuration_ack(),
                Input::Code(right_code()),
                secret_ack(),
            ],
            State::Failed => vec![Input::Closed],
        }
    }

    fn machine_in(state: State, t0: Instant) -> Machine {
        let (mut machine, _) = start(t0);
        for input in ways_to(state) {
            machine.handle(input, t0);
        }
        assert_eq!(machine.state(), state);
        machine
    }

    const ALL_STATES: [State; 7] = [
        State::WaitingForRequestAck,
        State::WaitingForOptions,
        State::WaitingForConfigurationAck,
        State::CodeShown,
        State::WaitingForSecretAck,
        State::Paired,
        State::Failed,
    ];

    // Tables of inputs and times (task 3.1).

    #[test]
    fn the_exchange_step_by_step() {
        let t0 = t0();
        let (mut machine, outputs) = start(t0);
        assert_eq!(labels(&outputs), ["send pairing request"]);
        assert_eq!(machine.deadline(), Some(at(t0, 10_000)));

        // Input, time in ms, outputs, state afterwards, deadline afterwards in ms.
        type Row = (Input, u64, &'static [&'static str], State, Option<u64>);
        let table: Vec<Row> = vec![
            (
                Input::Tick,
                9_999,
                &[],
                State::WaitingForRequestAck,
                Some(10_000),
            ),
            (
                request_ack(),
                1_000,
                &["send options"],
                State::WaitingForOptions,
                Some(11_000),
            ),
            (
                request_ack(),
                2_000,
                &[],
                State::WaitingForOptions,
                Some(11_000),
            ),
            (
                Input::Tick,
                10_999,
                &[],
                State::WaitingForOptions,
                Some(11_000),
            ),
            (
                tv_options(),
                3_000,
                &["send configuration"],
                State::WaitingForConfigurationAck,
                Some(13_000),
            ),
            (
                configuration_ack(),
                4_000,
                &["code shown"],
                State::CodeShown,
                None,
            ),
            (configuration_ack(), 5_000, &[], State::CodeShown, None),
            (Input::Tick, 600_000, &[], State::CodeShown, None),
            (
                Input::Code("12".to_owned()),
                601_000,
                &["code rejected: InvalidCode"],
                State::CodeShown,
                None,
            ),
            (
                Input::Code(mistyped(&right_code())),
                602_000,
                &["code rejected: InvalidCode"],
                State::CodeShown,
                None,
            ),
            (
                Input::Code(right_code()),
                603_000,
                &["send secret"],
                State::WaitingForSecretAck,
                Some(613_000),
            ),
            (
                Input::Tick,
                612_999,
                &[],
                State::WaitingForSecretAck,
                Some(613_000),
            ),
            (secret_ack(), 612_999, &["paired"], State::Paired, None),
            (secret_ack(), 613_000, &[], State::Paired, None),
            (Input::Tick, 700_000, &[], State::Paired, None),
            (Input::Closed, 700_000, &[], State::Paired, None),
        ];
        for (number, (input, time, outputs, state, deadline)) in table.into_iter().enumerate() {
            let what = format!("row {number}: {input:?} at {time} ms");
            assert_eq!(
                labels(&machine.handle(input, at(t0, time))),
                outputs,
                "{what}"
            );
            assert_eq!(machine.state(), state, "{what}");
            assert_eq!(machine.deadline(), deadline.map(|ms| at(t0, ms)), "{what}");
        }
    }

    #[test]
    fn each_step_the_tv_owes_times_out_after_ten_seconds() {
        let t0 = t0();
        let mut reasons = Vec::new();
        for state in [
            State::WaitingForRequestAck,
            State::WaitingForOptions,
            State::WaitingForConfigurationAck,
            State::WaitingForSecretAck,
        ] {
            let mut machine = machine_in(state, t0);
            assert_eq!(machine.deadline(), Some(at(t0, 10_000)), "{state:?}");
            assert!(
                machine.handle(Input::Tick, at(t0, 9_999)).is_empty(),
                "{state:?}"
            );
            let outputs = machine.handle(Input::Tick, at(t0, 10_000));
            match outputs.as_slice() {
                [Output::Failed(Error::Timeout(limit, waiting_for))] => {
                    assert_eq!(*limit, STEP_TIMEOUT, "{state:?}");
                    reasons.push(*waiting_for);
                }
                other => panic!("{state:?}: {other:?}"),
            }
            assert_eq!(machine.state(), State::Failed);
            assert_eq!(machine.deadline(), None);
        }
        reasons.dedup();
        assert_eq!(reasons.len(), 4, "each step names what it waits for");
    }

    #[test]
    fn the_code_has_no_deadline() {
        let t0 = t0();
        let mut machine = machine_in(State::CodeShown, t0);
        assert_eq!(machine.deadline(), None);
        assert!(machine.handle(Input::Tick, at(t0, 3_600_000)).is_empty());
        assert_eq!(machine.state(), State::CodeShown);
    }

    #[test]
    fn the_end_of_the_connection_ends_every_open_step() {
        let t0 = t0();
        for state in ALL_STATES {
            let mut machine = machine_in(state, t0);
            let outputs = labels(&machine.handle(Input::Closed, t0));
            let expected: &[&str] = match state {
                State::Paired | State::Failed => &[],
                _ => &["failed: Unreachable"],
            };
            assert_eq!(outputs, expected, "{state:?}");
            assert!(matches!(machine.state(), State::Paired | State::Failed));
        }
        let mut machine = machine_in(State::CodeShown, t0);
        assert!(matches!(
            machine.handle(Input::Closed, t0).as_slice(),
            [Output::Failed(Error::ConnectionClosed)]
        ));
    }

    #[test]
    fn a_code_is_only_taken_while_it_is_shown() {
        let t0 = t0();
        for state in ALL_STATES {
            if state == State::CodeShown {
                continue;
            }
            let mut machine = machine_in(state, t0);
            let deadline = machine.deadline();
            let outputs = machine.handle(Input::Code(right_code()), t0);
            let expected = match state {
                State::Paired | State::Failed => "code rejected: Unreachable",
                _ => "code rejected: InvalidCode",
            };
            assert_eq!(labels(&outputs), [expected], "{state:?}");
            assert_eq!(machine.state(), state, "{state:?}");
            assert_eq!(machine.deadline(), deadline, "{state:?}");
        }
    }

    #[test]
    fn nothing_follows_the_end() {
        let t0 = t0();
        for state in [State::Paired, State::Failed] {
            let mut machine = machine_in(state, t0);
            for input in [
                request_ack(),
                tv_options(),
                configuration_ack(),
                secret_ack(),
                Input::Frame(Bytes::from_static(&[0xff, 0xff, 0xff])),
                Input::Tick,
                Input::Closed,
            ] {
                assert!(
                    machine.handle(input, at(t0, 60_000)).is_empty(),
                    "{state:?}"
                );
            }
            assert_eq!(machine.state(), state);
        }
    }

    #[test]
    fn answers_out_of_order_end_the_pairing() {
        let t0 = t0();
        // State, an answer that comes too early.
        let table = [
            (State::WaitingForRequestAck, tv_options()),
            (State::WaitingForRequestAck, configuration_ack()),
            (State::WaitingForRequestAck, secret_ack()),
            (State::WaitingForOptions, configuration_ack()),
            (State::WaitingForConfigurationAck, secret_ack()),
            (State::CodeShown, secret_ack()),
        ];
        for (state, input) in table {
            let mut machine = machine_in(state, t0);
            let outputs = machine.handle(input, t0);
            assert_eq!(labels(&outputs), ["failed: Protocol"], "{state:?}");
            assert_eq!(machine.state(), State::Failed);
        }
    }

    #[test]
    fn every_status_but_ok_rejects_the_pairing() {
        let t0 = t0();
        for state in [
            State::WaitingForOptions,
            State::CodeShown,
            State::WaitingForSecretAck,
        ] {
            for status in [
                Status::Error as i32,
                Status::BadConfiguration as i32,
                Status::BadSecret as i32,
                0,
            ] {
                let mut machine = machine_in(state, t0);
                let outputs = machine.handle(
                    tv(OuterMessage {
                        status,
                        payload: Some(Payload::SecretAck(SecretAck { secret: Vec::new() })),
                        ..message()
                    }),
                    t0,
                );
                assert!(
                    matches!(outputs.as_slice(), [Output::Failed(Error::PairingRejected(s))] if *s == status),
                    "{state:?} {status}: {outputs:?}"
                );
            }
        }
    }

    #[test]
    fn every_message_sent_carries_version_two_and_status_ok() {
        let t0 = t0();
        let (mut machine, mut outputs) = code_shown(t0);
        outputs.extend(machine.handle(Input::Code(right_code()), t0));
        let messages = sent(&outputs);
        assert_eq!(messages.len(), 4);
        for msg in messages {
            assert_eq!(msg.protocol_version, 2);
            assert_eq!(msg.status, Status::Ok as i32);
        }
    }

    #[test]
    fn check_code_changes_nothing() {
        let t0 = t0();
        let machine = machine_in(State::CodeShown, t0);
        assert!(machine.check_code(&right_code()).is_ok());
        assert!(machine.check_code(&right_code().to_lowercase()).is_ok());
        assert!(matches!(
            machine.check_code(&mistyped(&right_code())),
            Err(Error::InvalidCode(CODE_MISMATCH))
        ));
        assert_eq!(machine.state(), State::CodeShown);
    }

    #[test]
    fn debug_output_shows_neither_the_code_nor_the_secret() {
        let t0 = t0();
        let code = right_code();
        let (_, secret) = code_for(&client_key(), &tv_key(), [0xAB, 0xCD]);
        let input = Input::Code(code.clone());
        assert!(!format!("{input:?}").contains(&code));

        let (mut machine, _) = code_shown(t0);
        let outputs = machine.handle(input, t0);
        let debug = format!("{outputs:?} {machine:?}");
        assert!(debug.contains("secret"), "{debug}");
        assert!(!debug.contains(&code), "{debug}");
        let hex: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        assert!(!debug.to_lowercase().contains(&hex), "{debug}");
        let bytes = format!("{:?}", &secret[..8]);
        assert!(!debug.contains(&bytes[1..bytes.len() - 1]), "{debug}");
    }

    // The secret, against the reference implementation.

    fn small_keys() -> (RsaPublicKey, RsaPublicKey) {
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

    // Computed with Python's hashlib, as androidtvremote2 does:
    // sha256(c1 02 03 | 01 00 01 | d4 05 06 07 | 01 00 01 | ab cd)
    const REFERENCE_CODE: &str = "02ABCD";
    const REFERENCE_SECRET: &str =
        "0296017f5d64f2e2d6ae241d2b8c71759e6ed24d6fa4e3594c3dbcf30ce40ff4";

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn secret_matches_the_reference_implementation() {
        let (client, tv) = small_keys();
        let secret = pairing_secret(&client, &tv, REFERENCE_CODE).expect("valid code");
        assert_eq!(hex(&secret), REFERENCE_SECRET);
    }

    #[test]
    fn the_code_is_not_case_sensitive() {
        let (client, tv) = small_keys();
        assert_eq!(
            pairing_secret(&client, &tv, &REFERENCE_CODE.to_lowercase()).expect("valid code"),
            pairing_secret(&client, &tv, REFERENCE_CODE).expect("valid code")
        );
    }

    #[test]
    fn a_code_of_another_key_is_detected() {
        let (client, mut tv) = small_keys();
        tv.modulus[0] ^= 1;
        assert!(matches!(
            pairing_secret(&client, &tv, REFERENCE_CODE),
            Err(Error::InvalidCode(CODE_MISMATCH))
        ));
    }

    #[test]
    fn malformed_codes_are_rejected() {
        let (client, tv) = small_keys();
        for (code, reason) in [
            ("", CODE_LENGTH),
            ("12345", CODE_LENGTH),
            ("1234567", CODE_LENGTH),
            ("ＡＢ", CODE_HEX),
            ("12G456", CODE_HEX),
            ("12 456", CODE_HEX),
            ("+12345", CODE_HEX),
        ] {
            assert!(
                matches!(pairing_secret(&client, &tv, code), Err(Error::InvalidCode(r)) if r == reason),
                "{code:?}"
            );
        }
    }

    // Ported tests (task 3.2).

    /// The bytes of the client's messages, length prefix included, are those of the protocol:
    /// the definition's `oneof` and the signed protocol version change no byte.
    #[test]
    fn the_client_messages_have_the_bytes_of_the_protocol() {
        let t0 = t0();
        let (mut machine, mut outputs) = Machine::new("My Remote", client_key(), tv_key(), t0);
        for input in [request_ack(), tv_options()] {
            outputs.extend(machine.handle(input, t0));
        }
        let bytes: Vec<Vec<u8>> = outputs
            .iter()
            .filter_map(|o| match o {
                Output::Send { bytes, .. } => Some(bytes.to_vec()),
                _ => None,
            })
            .collect();
        let pairing_request: &[u8] = &[
            0x1d, 0x08, 0x02, 0x10, 0xc8, 0x01, 0x52, 0x16, 0x0a, 0x09, b'a', b't', b'v', b'r',
            b'e', b'm', b'o', b't', b'e', 0x12, 0x09, b'M', b'y', b' ', b'R', b'e', b'm', b'o',
            b't', b'e',
        ];
        let options: &[u8] = &[
            0x10, 0x08, 0x02, 0x10, 0xc8, 0x01, 0xa2, 0x01, 0x08, 0x0a, 0x04, 0x08, 0x03, 0x10,
            0x06, 0x18, 0x01,
        ];
        let configuration: &[u8] = &[
            0x10, 0x08, 0x02, 0x10, 0xc8, 0x01, 0xf2, 0x01, 0x08, 0x0a, 0x04, 0x08, 0x03, 0x10,
            0x06, 0x10, 0x01,
        ];
        assert_eq!(bytes, [pairing_request, options, configuration]);

        let (code, secret) = code_for(&client_key(), &tv_key(), [0xAB, 0xCD]);
        let outputs = machine.handle(configuration_ack(), t0);
        assert!(matches!(outputs.as_slice(), [Output::CodeShown]));
        let outputs = machine.handle(Input::Code(code), t0);
        let [Output::Send { bytes, .. }] = outputs.as_slice() else {
            panic!("one message: {outputs:?}");
        };
        let mut expected = vec![
            0x2a, 0x08, 0x02, 0x10, 0xc8, 0x01, 0xc2, 0x02, 0x22, 0x0a, 0x20,
        ];
        expected.extend_from_slice(&secret);
        assert_eq!(bytes.to_vec(), expected);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_start_pairing_completes_the_handshake
    #[test]
    fn start_pairing_completes_the_handshake() {
        let t0 = t0();
        let (machine, outputs) = code_shown(t0);
        assert!(matches!(outputs.last(), Some(Output::CodeShown)));
        assert_eq!(machine.deadline(), None);

        let [request, options, configuration] = sent(&outputs).try_into().expect("three messages");
        assert_eq!(request.protocol_version, 2);
        assert_eq!(request.status, Status::Ok as i32);
        let request_body = request.pairing_request();
        assert_eq!(request_body.client_name.as_deref(), Some("pytest"));
        assert_eq!(request_body.service_name, "atvremote");

        let options = options.options();
        assert_eq!(options.preferred_role, Some(RoleType::Input as i32));
        assert_eq!(
            options.input_encodings[0].r#type,
            EncodingType::Hexadecimal as i32
        );
        assert_eq!(options.input_encodings[0].symbol_length, 6);

        let configuration = configuration.configuration();
        assert_eq!(configuration.client_role, RoleType::Input as i32);
        assert_eq!(
            configuration.encoding.r#type,
            EncodingType::Hexadecimal as i32
        );
        assert_eq!(configuration.encoding.symbol_length, 6);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_finish_pairing_sends_the_secret
    #[test]
    fn finish_pairing_sends_the_secret() {
        let t0 = t0();
        let (mut machine, _) = code_shown(t0);
        let (code, expected) = code_for(&client_key(), &tv_key(), [0xAB, 0xCD]);

        let outputs = machine.handle(Input::Code(code.clone()), t0);
        let [secret] = sent(&outputs).try_into().expect("one message");
        let secret = secret.secret().secret;
        assert_eq!(secret.len(), 32);
        assert_eq!(secret[0], u8::from_str_radix(&code[..2], 16).expect("hex"));
        assert_eq!(secret, expected);

        assert!(matches!(
            machine.handle(secret_ack(), t0).as_slice(),
            [Output::Paired]
        ));
        assert_eq!(machine.state(), State::Paired);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_finish_pairing_handles_odd_hex_length_modulus_and_even_hex_exponent
    #[test]
    fn finish_pairing_handles_odd_hex_length_modulus_and_even_hex_exponent() {
        // 0xABC has three hex digits and is the two bytes 0A BC; 0x11 is the one byte 11.
        let odd = RsaPublicKey {
            modulus: vec![0x0A, 0xBC],
            exponent: vec![0x11],
        };
        let digest = Sha256::digest([0x0A, 0xBC, 0x11, 0x0A, 0xBC, 0x11, 0xAB, 0xCD]);
        let code = format!("{:02X}ABCD", digest[0]);

        let t0 = t0();
        let (mut machine, _) = Machine::new("pytest", odd.clone(), odd, t0);
        for input in [request_ack(), tv_options(), configuration_ack()] {
            machine.handle(input, t0);
        }
        let [secret] = sent(&machine.handle(Input::Code(code), t0))
            .try_into()
            .expect("one message");
        assert_eq!(secret.secret().secret, digest.to_vec());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_duplicate_acks_do_not_raise
    #[test]
    fn duplicate_acks_do_not_raise() {
        let t0 = t0();
        let (mut machine, _) = start(t0);
        machine.handle(request_ack(), t0);
        machine.handle(tv_options(), t0);
        assert!(matches!(
            machine.handle(configuration_ack(), t0).as_slice(),
            [Output::CodeShown]
        ));
        assert!(machine.handle(configuration_ack(), t0).is_empty());
        // A late duplicate is fine too.
        assert!(
            machine
                .handle(configuration_ack(), at(t0, 30_000))
                .is_empty()
        );
        assert_eq!(machine.state(), State::CodeShown);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_pairing_code_must_be_six_characters
    #[test]
    fn pairing_code_must_be_six_characters() {
        let t0 = t0();
        for code in ["", "12345", "1234567"] {
            let (mut machine, _) = code_shown(t0);
            let outputs = machine.handle(Input::Code(code.to_owned()), t0);
            assert!(
                matches!(
                    outputs.as_slice(),
                    [Output::CodeRejected(Error::InvalidCode(CODE_LENGTH))]
                ),
                "{code:?}: {outputs:?}"
            );
            assert!(sent(&outputs).is_empty());
        }
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_pairing_code_must_be_hex
    #[test]
    fn pairing_code_must_be_hex() {
        let t0 = t0();
        let (mut machine, _) = code_shown(t0);
        let outputs = machine.handle(Input::Code("ABCDEZ".to_owned()), t0);
        assert!(
            matches!(
                outputs.as_slice(),
                [Output::CodeRejected(Error::InvalidCode(CODE_HEX))]
            ),
            "{outputs:?}"
        );
        assert!(sent(&outputs).is_empty());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_wrong_pairing_code_is_rejected_locally
    #[test]
    fn wrong_pairing_code_is_rejected_locally() {
        let t0 = t0();
        let (mut machine, _) = code_shown(t0);
        let outputs = machine.handle(Input::Code(mistyped(&right_code())), t0);
        assert!(
            matches!(
                outputs.as_slice(),
                [Output::CodeRejected(Error::InvalidCode(CODE_MISMATCH))]
            ),
            "{outputs:?}"
        );
        assert!(sent(&outputs).is_empty());
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_start_pairing_times_out
    #[test]
    fn start_pairing_times_out() {
        let t0 = t0();
        let (mut machine, _) = start(t0);
        assert_eq!(machine.deadline(), Some(t0 + STEP_TIMEOUT));
        let outputs = machine.handle(Input::Tick, t0 + STEP_TIMEOUT);
        match outputs.as_slice() {
            [Output::Failed(error @ Error::Timeout(limit, _))] => {
                assert_eq!(*limit, Duration::from_secs(10));
                assert!(error.to_string().contains("10s"), "{error}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(machine.state(), State::Failed);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_error_status_aborts_pairing
    #[test]
    fn error_status_aborts_pairing() {
        let t0 = t0();
        let (mut machine, _) = start(t0);
        let outputs = machine.handle(
            tv(OuterMessage {
                protocol_version: 2,
                status: Status::BadConfiguration as i32,
                ..Default::default()
            }),
            t0,
        );
        assert!(
            matches!(
                outputs.as_slice(),
                [Output::Failed(Error::PairingRejected(401))]
            ),
            "{outputs:?}"
        );
        assert_eq!(machine.state(), State::Failed);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_unhandled_message_aborts_pairing
    #[test]
    fn unhandled_message_aborts_pairing() {
        let t0 = t0();
        let (mut machine, _) = start(t0);
        let outputs = machine.handle(
            tv(OuterMessage {
                payload: Some(Payload::PairingRequest(PairingRequest {
                    service_name: "atvremote".to_owned(),
                    client_name: None,
                })),
                ..message()
            }),
            t0,
        );
        assert!(
            matches!(outputs.as_slice(), [Output::Failed(Error::Protocol(_))]),
            "{outputs:?}"
        );
        assert_eq!(machine.state(), State::Failed);
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_pairing.py::test_undecodable_message_aborts_pairing
    #[test]
    fn undecodable_message_aborts_pairing() {
        let t0 = t0();
        let (mut machine, _) = start(t0);
        let outputs = machine.handle(Input::Frame(Bytes::from_static(&[0xff, 0xff, 0xff])), t0);
        assert!(
            matches!(outputs.as_slice(), [Output::Failed(Error::Protocol(_))]),
            "{outputs:?}"
        );
        assert_eq!(machine.state(), State::Failed);
    }

    // The spec's mistyped code (task 3.3).

    #[test]
    fn a_mistyped_code_keeps_the_code_shown_and_the_right_code_then_pairs() {
        let t0 = t0();
        let (mut machine, _) = code_shown(t0);

        for wrong in [
            mistyped(&right_code()),
            "12345".to_owned(),
            "ZZZZZZ".to_owned(),
        ] {
            let outputs = machine.handle(Input::Code(wrong), at(t0, 20_000));
            assert!(
                matches!(outputs.as_slice(), [Output::CodeRejected(e)] if e.kind() == ErrorKind::InvalidCode),
                "{outputs:?}"
            );
            assert!(sent(&outputs).is_empty(), "nothing is sent");
            assert_eq!(machine.state(), State::CodeShown);
            assert_eq!(machine.deadline(), None);
        }

        let outputs = machine.handle(Input::Code(right_code()), at(t0, 30_000));
        assert_eq!(labels(&outputs), ["send secret"]);
        assert_eq!(machine.deadline(), Some(at(t0, 40_000)));
        assert_eq!(
            labels(&machine.handle(secret_ack(), at(t0, 31_000))),
            ["paired"]
        );
    }

    #[test]
    fn a_code_while_the_secret_is_pending_is_refused() {
        let t0 = t0();
        let mut machine = secret_sent(t0);
        let outputs = machine.handle(Input::Code(right_code()), t0);
        assert_eq!(labels(&outputs), ["code rejected: InvalidCode"]);
        assert_eq!(labels(&machine.handle(secret_ack(), t0)), ["paired"]);
    }

    // Properties (task 3.4).

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// Something that can happen to a pairing, with the milliseconds that passed before.
        #[derive(Debug, Clone)]
        enum Event {
            RequestAck,
            Options,
            ConfigurationAck,
            SecretAck,
            Status(i32),
            PairingRequest,
            Empty,
            Garbage(Vec<u8>),
            RightCode,
            WrongCode,
            Code(String),
            Tick,
            Closed,
        }

        fn event() -> impl Strategy<Value = Event> {
            prop_oneof![
                4 => Just(Event::RequestAck),
                4 => Just(Event::Options),
                4 => Just(Event::ConfigurationAck),
                4 => Just(Event::SecretAck),
                1 => prop_oneof![Just(400), Just(401), Just(402), any::<i32>()].prop_map(Event::Status),
                1 => Just(Event::PairingRequest),
                1 => Just(Event::Empty),
                1 => prop::collection::vec(any::<u8>(), 0..40).prop_map(Event::Garbage),
                4 => Just(Event::RightCode),
                3 => Just(Event::WrongCode),
                2 => "[0-9a-fA-FxZ ]{0,8}".prop_map(Event::Code),
                3 => Just(Event::Tick),
                1 => Just(Event::Closed),
            ]
        }

        fn input(event: &Event) -> (Input, bool) {
            let code = |c: String| (Input::Code(c), false);
            match event {
                Event::RequestAck => (request_ack(), false),
                Event::Options => (tv_options(), false),
                Event::ConfigurationAck => (configuration_ack(), false),
                Event::SecretAck => (secret_ack(), false),
                Event::Status(status) => (
                    tv(OuterMessage {
                        status: *status,
                        ..message()
                    }),
                    false,
                ),
                Event::PairingRequest => (
                    tv(OuterMessage {
                        payload: Some(Payload::PairingRequest(PairingRequest::default())),
                        ..message()
                    }),
                    false,
                ),
                Event::Empty => (Input::Frame(Bytes::new()), false),
                Event::Garbage(bytes) => (Input::Frame(Bytes::from(bytes.clone())), false),
                Event::RightCode => (Input::Code(right_code()), true),
                Event::WrongCode => code(mistyped(&right_code())),
                Event::Code(c) => {
                    let valid = pairing_secret(&client_key(), &tv_key(), c).is_ok();
                    (Input::Code(c.clone()), valid)
                }
                Event::Tick => (Input::Tick, false),
                Event::Closed => (Input::Closed, false),
            }
        }

        proptest! {
            /// Any sequence of frames, codes and ticks ends paired or failed or waits (with a
            /// deadline unless the code is shown), never panics, ends at most once, and sends the
            /// secret only for a code that passed the check.
            #[test]
            fn any_sequence_ends_or_waits_and_keeps_the_secret_back(
                events in prop::collection::vec((event(), 0u64..12_000), 0..40),
            ) {
                let t0 = t0();
                let (mut machine, _) = start(t0);
                let mut now = t0;
                let mut ends = 0;
                for (event, millis) in events {
                    now += Duration::from_millis(millis);
                    let before = machine.state();
                    let (input, valid_code) = input(&event);
                    let outputs = machine.handle(input, now);

                    for output in &outputs {
                        match output {
                            Output::Send { kind: "secret", .. } => {
                                prop_assert!(valid_code, "secret sent for {event:?}");
                                prop_assert_eq!(before, State::CodeShown);
                            }
                            Output::Paired | Output::Failed(_) => ends += 1,
                            Output::CodeRejected(e) => {
                                prop_assert!(matches!(e.kind(), ErrorKind::InvalidCode | ErrorKind::Unreachable));
                                prop_assert_eq!(machine.state(), before, "a refused code changes nothing");
                            }
                            Output::Send { .. } | Output::CodeShown => {}
                        }
                    }
                    if matches!(before, State::Paired | State::Failed) {
                        prop_assert!(outputs.iter().all(|o| matches!(o, Output::CodeRejected(_))));
                    }
                    if matches!(machine.state(), State::Paired) {
                        prop_assert!(matches!(before, State::WaitingForSecretAck | State::Paired));
                    }
                    match machine.state() {
                        State::CodeShown | State::Paired | State::Failed => {
                            prop_assert_eq!(machine.deadline(), None);
                        }
                        _ => {
                            let deadline = machine.deadline();
                            prop_assert!(deadline.is_some_and(|d| d <= now + STEP_TIMEOUT));
                        }
                    }
                }
                prop_assert!(ends <= 1);
                prop_assert_eq!(ends == 1, matches!(machine.state(), State::Paired | State::Failed));
            }

            /// The exchange answered in order, with duplicates and ticks before each deadline in
            /// between, always pairs.
            #[test]
            fn answers_in_order_always_pair(
                duplicates in prop::collection::vec(0usize..3, 4),
                waits in prop::collection::vec(0u64..10_000, 4),
            ) {
                let t0 = t0();
                let (mut machine, _) = start(t0);
                let mut now = t0;
                let answers: [fn() -> Input; 3] = [request_ack, tv_options, configuration_ack];
                for (step, answer) in answers.iter().enumerate() {
                    now += Duration::from_millis(waits[step]);
                    machine.handle(Input::Tick, now);
                    for _ in 0..=duplicates[step] {
                        machine.handle(answer(), now);
                    }
                }
                prop_assert_eq!(machine.state(), State::CodeShown);
                machine.handle(Input::Code(right_code()), now);
                now += Duration::from_millis(waits[3]);
                machine.handle(Input::Tick, now);
                for _ in 0..=duplicates[3] {
                    machine.handle(secret_ack(), now);
                }
                prop_assert_eq!(machine.state(), State::Paired);
            }
        }
    }
}

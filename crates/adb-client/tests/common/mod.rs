//! What the tests of the core share: a machine with its time, and readers of its outputs.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

// Each test file uses a part of it.
#![allow(dead_code)]

use std::time::{Duration, Instant};

use adb_client::core::connection::{
    AdbMachine, Event, Input, Options, Output, Reply, Request, Token,
};
use adb_client::core::message::{AUTH_TOKEN, MAX_BODY, VERSION, VERSION_WITH_CHECKSUM};
use adb_client::{Command, Decoder, Error, Key, KeyOffer, Message, ProtocolError, StreamId};
use bytes::Bytes;

/// The test key; see `tests/data/README.md`.
pub const KEY: &str = include_str!("../data/rsa-2048-test-key.pem");
pub const NAME: &str = "remote@test";
pub const TOKEN: Token = [
    10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29,
];
pub const OTHER_TOKEN: Token = [0xa5; 20];
/// The description of a TV with Android 11.
pub const DEVICE: &[u8] = b"device::ro.product.name=sabrina;ro.product.model=Chromecast;\
ro.product.device=sabrina;features=shell_v2,cmd,stat_v2";
/// The description of a TV with Fire OS 5: no `shell_v2`.
pub const DEVICE_WITHOUT_SHELL_V2: &[u8] =
    b"device::ro.product.name=full_ford;ro.product.model=KFFOWI;ro.product.device=ford;\0";
pub const WAIT: Duration = Duration::from_secs(60);
pub const MS: Duration = Duration::from_millis(1);
/// The TV's number of the stream with the client's number `n`.
pub const fn remote(n: u32) -> u32 {
    n + 100
}

pub fn key() -> Key {
    Key::from_pem(KEY).expect("the test key")
}

pub fn offer() -> Options {
    Options {
        offer: Some(KeyOffer::new(&key(), NAME, WAIT).expect("a name that is allowed")),
    }
}

pub struct Core {
    pub machine: AdbMachine,
    pub now: Instant,
    /// Whether the TV sends checksums.
    pub tv_checksum: bool,
    pub next_request: u64,
}

impl Core {
    /// A machine that has sent its connection message; returns the outputs of the first tick
    /// too.
    pub fn new(options: Options) -> (Self, Vec<Output>) {
        let now = Instant::now();
        let mut machine = AdbMachine::new(options, now);
        let out = machine.handle(Input::Tick, now);
        let core = Self {
            machine,
            now,
            tv_checksum: false,
            next_request: 1,
        };
        (core, out)
    }

    /// A connection a TV of `version` with the largest body `max_body` opened without
    /// authorisation.
    pub fn open_with(version: u32, max_body: u32) -> Self {
        Self::open_as(version, max_body, DEVICE)
    }

    /// A connection a TV with `description` opened without authorisation.
    pub fn open_as(version: u32, max_body: u32, description: &[u8]) -> Self {
        let (mut core, _) = Self::new(Options::default());
        core.tv_checksum = version == VERSION_WITH_CHECKSUM;
        let out = core.tv(Command::Cnxn, version, max_body, description);
        assert!(matches!(out[..], [Output::Ready(_)]), "{out:?}");
        core
    }

    pub fn open() -> Self {
        Self::open_with(VERSION, 1024 * 1024)
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Vec<Output> {
        self.machine.handle(Input::Received(bytes), self.now)
    }

    /// A message of the TV.
    pub fn tv(&mut self, command: Command, arg0: u32, arg1: u32, body: &[u8]) -> Vec<Output> {
        let bytes = Message::new(command, arg0, arg1, body.to_vec())
            .encode(MAX_BODY, self.tv_checksum)
            .expect("encodes");
        self.receive(&bytes)
    }

    pub fn token(&mut self, token: Token) -> Vec<Output> {
        self.tv(Command::Auth, AUTH_TOKEN, 0, &token)
    }

    /// The layer's part: signs the token of [`Output::Sign`] and gives the signature back.
    pub fn sign(&mut self, out: &[Output]) -> Vec<Output> {
        let token = out
            .iter()
            .find_map(|o| match o {
                Output::Sign(token) => Some(*token),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no token to sign in {out:?}"));
        let signature = key().sign_token(&token);
        self.machine.handle(Input::Signature(signature), self.now)
    }

    /// Up to the signature sent for [`TOKEN`].
    pub fn signature_sent(options: Options) -> Self {
        let (mut core, _) = Self::new(options);
        let out = core.token(TOKEN);
        let out = core.sign(&out);
        assert_eq!(commands(&out), [Command::Auth], "{out:?}");
        core
    }

    pub fn request(&mut self, request: Request) -> (u64, Vec<Output>) {
        let id = self.next_request;
        self.next_request += 1;
        let out = self.machine.handle(Input::Request(id, request), self.now);
        (id, out)
    }

    pub fn request_open(&mut self, destination: &str) -> (u64, Vec<Output>) {
        self.request(Request::Open {
            destination: destination.into(),
        })
    }

    /// Opens a stream the TV accepts under the number [`remote`].
    pub fn stream(&mut self) -> StreamId {
        let (id, out) = self.request_open("shell:ls");
        let number = sent(&out)[0].arg0;
        let out = self.tv(Command::Okay, remote(number), number, b"");
        match result(&out, id) {
            Some(Ok(Reply::Opened(stream))) => *stream,
            other => panic!("not opened: {other:?} in {out:?}"),
        }
    }

    pub fn write(&mut self, stream: StreamId, data: impl Into<Bytes>) -> (u64, Vec<Output>) {
        self.request(Request::Write {
            stream,
            data: data.into(),
        })
    }

    /// The TV acknowledges the data sent on `stream`.
    pub fn okay(&mut self, stream: StreamId) -> Vec<Output> {
        let n = stream.number();
        self.tv(Command::Okay, remote(n), n, b"")
    }

    /// The TV sends data on `stream`.
    pub fn data(&mut self, stream: StreamId, data: &[u8]) -> Vec<Output> {
        let n = stream.number();
        self.tv(Command::Wrte, remote(n), n, data)
    }

    pub fn taken(&mut self, stream: StreamId) -> Vec<Output> {
        self.machine.handle(Input::DataTaken(stream), self.now)
    }

    pub fn after(&mut self, elapsed: Duration) -> Vec<Output> {
        self.now += elapsed;
        self.machine.handle(Input::Tick, self.now)
    }
}

/// The messages written, decoded again.
pub fn sent(out: &[Output]) -> Vec<Message> {
    out.iter()
        .filter_map(|o| match o {
            Output::Send { kind, bytes } => {
                let mut decoder = Decoder::new(MAX_BODY);
                decoder.push(bytes);
                let message = decoder.next_message().expect("decodes").expect("complete");
                assert_eq!(decoder.buffered(), 0, "one message per write");
                assert_eq!(*kind, message.command.name());
                Some(message)
            }
            _ => None,
        })
        .collect()
}

pub fn commands(out: &[Output]) -> Vec<Command> {
    sent(out).iter().map(|message| message.command).collect()
}

/// The checksum field of the header of each message written.
pub fn checksums(out: &[Output]) -> Vec<u32> {
    out.iter()
        .filter_map(|o| match o {
            Output::Send { bytes, .. } => {
                let field: [u8; 4] = bytes[16..20].try_into().expect("a header");
                Some(u32::from_le_bytes(field))
            }
            _ => None,
        })
        .collect()
}

pub fn result(out: &[Output], id: u64) -> Option<&Result<Reply, Error>> {
    out.iter().find_map(|o| match o {
        Output::Result(rid, result) if *rid == id => Some(result),
        _ => None,
    })
}

pub fn error(out: &[Output], id: u64) -> &Error {
    match result(out, id) {
        Some(Err(error)) => error,
        other => panic!("no error for {id}: {other:?} in {out:?}"),
    }
}

/// The reason of the close, which has to be the last output.
pub fn closed(out: &[Output]) -> &Error {
    match out.last() {
        Some(Output::Close(reason)) => reason,
        other => panic!("not closed: {other:?} in {out:?}"),
    }
}

pub fn ready(out: &[Output]) -> &adb_client::ConnectionInfo {
    match out {
        [Output::Ready(info)] => info,
        other => panic!("not ready: {other:?}"),
    }
}

pub fn events(out: &[Output]) -> Vec<&Event> {
    out.iter()
        .filter_map(|o| match o {
            Output::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

pub fn unexpected(command: Command, state: &'static str) -> Error {
    Error::Protocol(ProtocolError::Unexpected { command, state })
}

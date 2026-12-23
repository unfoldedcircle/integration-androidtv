//! Tests of the simulated ADB device's own message handling, with a client written out in each
//! test from the messages of `adb-client`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::OnceLock;
use std::time::Duration;

use adb_client::core::file::command_line;
use adb_client::core::message::{
    AUTH_PUBLIC_KEY, AUTH_SIGNATURE, AUTH_TOKEN, MAX_BODY, VERSION, VERSION_WITH_CHECKSUM,
};
use adb_client::{Command, Decoder, Key, Message};
use bytes::BytesMut;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::command::{CLOSE_STDIN, EXIT, STDERR, STDIN, STDOUT, packet};
use super::*;

/// Limit for each step of a test.
const STEP: Duration = Duration::from_secs(10);
const NAME: &str = "fake-tv@test";
const HELLO: &[u8] = b"host::features=shell_v2,cmd";

/// Two keys, generated once for all tests.
fn keys() -> &'static (Key, Key) {
    static KEYS: OnceLock<(Key, Key)> = OnceLock::new();
    KEYS.get_or_init(|| {
        (
            Key::generate().expect("a key"),
            Key::generate().expect("a key"),
        )
    })
}

fn form(key: &Key) -> String {
    key.public_form(NAME).expect("a public form")
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(STEP, future).await.expect("in time")
}

/// The client's side, message by message.
struct Raw {
    stream: TcpStream,
    decoder: Decoder,
    checksum: bool,
}

impl Raw {
    async fn connect(adb: &SimulatedAdb) -> Self {
        let stream = within(TcpStream::connect((adb.address(), adb.port())))
            .await
            .expect("connects");
        let mut decoder = Decoder::new(MAX_BODY);
        decoder.set_version(VERSION);
        Self {
            stream,
            decoder,
            checksum: true,
        }
    }

    async fn send(&mut self, command: Command, arg0: u32, arg1: u32, body: &[u8]) {
        let bytes = Message::new(command, arg0, arg1, body.to_vec())
            .encode(MAX_BODY, self.checksum)
            .expect("encodes");
        self.stream.write_all(&bytes).await.expect("writes");
    }

    async fn read(&mut self) -> Message {
        let mut buf = [0u8; 4096];
        loop {
            if let Some(message) = self.decoder.next_message().expect("a message") {
                return message;
            }
            let n = within(self.stream.read(&mut buf)).await.expect("reads");
            assert_ne!(n, 0, "the device closed the connection");
            self.decoder.push(&buf[..n]);
        }
    }

    /// The device closed the connection.
    async fn closed(&mut self) {
        let mut buf = [0u8; 4096];
        loop {
            match within(self.stream.read(&mut buf)).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
        }
    }

    /// Sends the client's `CNXN` and returns the answer.
    async fn hello(&mut self) -> Message {
        self.send(Command::Cnxn, VERSION, MAX_BODY as u32, HELLO)
            .await;
        let answer = self.read().await;
        if answer.command == Command::Cnxn {
            self.checksum = answer.arg0 < VERSION;
        }
        answer
    }

    /// Opens a stream with the client's number `local`; returns the device's number.
    async fn open(&mut self, local: u32, destination: &str) -> u32 {
        let mut body = destination.as_bytes().to_vec();
        body.push(0);
        self.send(Command::Open, local, 0, &body).await;
        let okay = self.read().await;
        assert_eq!(
            (okay.command, okay.arg1),
            (Command::Okay, local),
            "{okay:?}"
        );
        okay.arg0
    }

    /// The next message, which has to be `command` from the device's `remote` to `local`.
    async fn expect(&mut self, command: Command, remote: u32, local: u32) -> Message {
        let message = self.read().await;
        assert_eq!(
            (message.command, message.arg0, message.arg1),
            (command, remote, local),
            "{message:?}"
        );
        message
    }
}

fn packets(parts: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = BytesMut::new();
    for (kind, data) in parts {
        packet(*kind, data, &mut out);
    }
    out.to_vec()
}

// --- Connecting and authorisation ---

#[tokio::test]
async fn a_device_without_authorisation_answers_with_its_description() {
    let adb = SimulatedAdb::start(AdbConfig::default()).await;
    let mut raw = Raw::connect(&adb).await;
    let answer = raw.hello().await;
    assert_eq!(answer.command, Command::Cnxn);
    assert_eq!((answer.arg0, answer.arg1), (VERSION, ADB_MAX_BODY));
    let description = SystemDescription::parse(&answer.body);
    assert_eq!(description.model.as_deref(), Some("Chromecast"));
    assert!(description.has_feature("shell_v2"));
    let record = adb.record();
    assert_eq!((record.connections, record.open, record.tokens), (1, 1, 0));
    assert_eq!(record.received[0].message.body, HELLO);
}

#[tokio::test]
async fn a_known_key_opens_the_connection_and_another_gets_a_new_token() {
    let (known, other) = keys();
    let config = AdbConfig::default().with_keys(KeyAuth::allowing(vec![form(known)]));
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    let first = raw.hello().await;
    assert_eq!((first.command, first.arg0), (Command::Auth, AUTH_TOKEN));
    assert_eq!(first.body.len(), 20);
    let signature = other.sign_token(&first.body).expect("a signature");
    raw.send(Command::Auth, AUTH_SIGNATURE, 0, &signature).await;
    let second = raw.read().await;
    assert_eq!((second.command, second.arg0), (Command::Auth, AUTH_TOKEN));
    assert_ne!(second.body, first.body, "a new token");
    // A signature of the first token is no good any more.
    let stale = known.sign_token(&first.body).expect("a signature");
    raw.send(Command::Auth, AUTH_SIGNATURE, 0, &stale).await;
    let third = raw.read().await;
    assert_eq!(third.command, Command::Auth);
    let signature = known.sign_token(&third.body).expect("a signature");
    raw.send(Command::Auth, AUTH_SIGNATURE, 0, &signature).await;
    assert_eq!(raw.read().await.command, Command::Cnxn);
    let record = adb.record();
    assert_eq!(
        (
            record.tokens,
            record.signatures_rejected,
            record.signatures_accepted
        ),
        (3, 2, 1)
    );
    assert_eq!(record.dialogs, 0);
}

/// Offers the public key of `key` after a rejected signature; returns the answer to it.
async fn offer(raw: &mut Raw, key: &Key) -> Message {
    let token = raw.hello().await;
    let signature = key.sign_token(&token.body).expect("a signature");
    raw.send(Command::Auth, AUTH_SIGNATURE, 0, &signature).await;
    assert_eq!(raw.read().await.arg0, AUTH_TOKEN);
    let mut body = form(key).into_bytes();
    body.push(0);
    raw.send(Command::Auth, AUTH_PUBLIC_KEY, 0, &body).await;
    raw.read().await
}

#[tokio::test]
async fn a_public_key_shows_the_dialog_and_always_allow_stores_it() {
    let (key, _) = keys();
    let dialog = Dialog::Allow {
        after: Duration::from_millis(20),
        always: true,
    };
    let config = AdbConfig::default().with_keys(KeyAuth::allowing(Vec::new()).answering(dialog));
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    assert_eq!(offer(&mut raw, key).await.command, Command::Cnxn);
    let record = adb.record();
    assert_eq!(record.public_keys, [form(key)]);
    assert_eq!(record.dialogs, 1);
    assert_eq!(adb.allowed_keys(), [form(key)]);
    // The next connection is authorised by the signature.
    let mut raw = Raw::connect(&adb).await;
    let token = raw.hello().await;
    let signature = key.sign_token(&token.body).expect("a signature");
    raw.send(Command::Auth, AUTH_SIGNATURE, 0, &signature).await;
    assert_eq!(raw.read().await.command, Command::Cnxn);
    assert_eq!(adb.record().dialogs, 1);
}

#[tokio::test]
async fn the_next_dialog_can_be_answered_in_another_way() {
    let (key, _) = keys();
    let adb = SimulatedAdb::start(AdbConfig::default().with_keys(KeyAuth::allowing(vec![]))).await;
    let mut unanswered = Raw::connect(&adb).await;
    unanswered.hello().await;
    let mut body = form(key).into_bytes();
    body.push(0);
    unanswered
        .send(Command::Auth, AUTH_PUBLIC_KEY, 0, &body)
        .await;
    adb.wait_for(|record| record.dialogs == 1).await;
    adb.set_dialog(Dialog::Allow {
        after: Duration::ZERO,
        always: true,
    });
    let mut raw = Raw::connect(&adb).await;
    assert_eq!(offer(&mut raw, key).await.command, Command::Cnxn);
    assert_eq!(adb.record().dialogs, 2);
    assert_eq!(adb.allowed_keys(), [form(key)]);
}

#[tokio::test]
async fn the_daemon_of_android_5_to_10_asks_again_after_the_first_public_key() {
    let (key, _) = keys();
    let dialog = Dialog::Allow {
        after: Duration::ZERO,
        always: false,
    };
    let mut auth = KeyAuth::allowing(Vec::new()).answering(dialog);
    auth.retry_token = true;
    let adb = SimulatedAdb::start(AdbConfig::default().with_keys(auth)).await;
    let mut raw = Raw::connect(&adb).await;
    let retry = offer(&mut raw, key).await;
    assert_eq!((retry.command, retry.arg0), (Command::Auth, AUTH_TOKEN));
    assert_eq!(adb.record().dialogs, 0);
    let mut body = form(key).into_bytes();
    body.push(0);
    raw.send(Command::Auth, AUTH_PUBLIC_KEY, 0, &body).await;
    assert_eq!(raw.read().await.command, Command::Cnxn);
    let record = adb.record();
    assert_eq!((record.public_keys.len(), record.dialogs), (2, 1));
    // Without "always allow" the key is not stored.
    assert!(adb.allowed_keys().is_empty());
}

#[tokio::test]
async fn a_denied_dialog_sends_nothing() {
    let (key, _) = keys();
    let dialog = Dialog::Deny {
        after: Duration::from_millis(10),
    };
    let config = AdbConfig::default().with_keys(KeyAuth::allowing(Vec::new()).answering(dialog));
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    let token = raw.hello().await;
    let signature = key.sign_token(&token.body).expect("a signature");
    raw.send(Command::Auth, AUTH_SIGNATURE, 0, &signature).await;
    raw.read().await;
    let mut body = form(key).into_bytes();
    body.push(0);
    raw.send(Command::Auth, AUTH_PUBLIC_KEY, 0, &body).await;
    let record = within(adb.wait_for(|r| r.denials == 1)).await;
    let sent: Vec<Command> = record.sent.iter().map(|sent| sent.command).collect();
    assert_eq!(sent, [Command::Auth, Command::Auth]);
    assert_eq!(record.dialogs, 1);
}

#[tokio::test]
async fn a_public_key_that_is_not_one_shows_no_dialog() {
    let config = AdbConfig::default().with_keys(KeyAuth::allowing(Vec::new()));
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    raw.send(Command::Auth, AUTH_PUBLIC_KEY, 0, b"QUJD name\0")
        .await;
    let record = within(adb.wait_for(|r| !r.violations.is_empty())).await;
    assert_eq!(record.dialogs, 0);
    assert_eq!(record.public_keys, ["QUJD name"]);
}

#[test]
fn the_public_form_of_a_key_is_read_and_its_signature_verified() {
    let (key, other) = keys();
    let public = key::public_key(&form(key)).expect("a key");
    let token = [3u8; 20];
    assert!(key::verifies(
        &public,
        &token,
        &key.sign_token(&token).expect("signs")
    ));
    assert!(!key::verifies(
        &public,
        &token,
        &other.sign_token(&token).expect("signs")
    ));
    assert!(!key::verifies(
        &public,
        &[4u8; 20],
        &key.sign_token(&token).expect("signs")
    ));
}

#[tokio::test]
async fn a_device_that_asks_for_tls_sends_stls_and_nothing_more() {
    let config = AdbConfig {
        authorisation: AdbAuth::Tls,
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    let answer = raw.hello().await;
    assert_eq!((answer.command, answer.arg0), (Command::Stls, 0x0100_0000));
    raw.send(Command::Open, 1, 0, b"shell:id\0").await;
    drop(raw);
    let record = within(adb.wait_for(|r| r.open == 0)).await;
    assert_eq!(record.sent.len(), 1);
    assert!(record.streams.is_empty());
}

// --- Messages ---

#[tokio::test]
async fn an_old_version_sends_and_verifies_checksums() {
    let config = AdbConfig {
        version: VERSION_WITH_CHECKSUM,
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    raw.decoder.set_version(VERSION_WITH_CHECKSUM);
    let answer = raw.hello().await;
    assert_eq!(answer.arg0, VERSION_WITH_CHECKSUM);
    assert!(raw.checksum);
    // Its checksums verify: the decoder of the client checks them.
    let stream = raw.open(1, "shell,v2,raw:echo hi").await;
    let data = raw.expect(Command::Wrte, stream, 1).await;
    assert_eq!(&data.body[..], packets(&[(STDOUT, b"hi\n"), (EXIT, &[0])]));
    // A body whose checksum does not fit ends the connection.
    let mut bytes = Message::new(Command::Okay, 1, stream, Vec::from(*b"x"))
        .encode(MAX_BODY, true)
        .expect("encodes");
    bytes[16] ^= 1;
    raw.stream.write_all(&bytes).await.expect("writes");
    raw.closed().await;
    let record = within(adb.wait_for(|r| r.open == 0)).await;
    assert_eq!(record.violations.len(), 1, "{:?}", record.violations);
}

#[tokio::test]
async fn a_header_that_does_not_decode_closes_the_connection() {
    let adb = SimulatedAdb::start(AdbConfig::default()).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    let mut bytes = Message::new(Command::Okay, 1, 2, Vec::new())
        .encode(MAX_BODY, false)
        .expect("encodes");
    bytes[20] ^= 1;
    raw.stream.write_all(&bytes).await.expect("writes");
    raw.closed().await;
    let record = within(adb.wait_for(|r| r.open == 0)).await;
    assert_eq!(record.violations.len(), 1);
}

// --- Streams ---

#[tokio::test]
async fn an_unknown_service_is_closed_with_0_and_streams_are_numbered() {
    let config = AdbConfig {
        commands: vec![("sleep 1".to_owned(), Script::Endless)],
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    raw.send(Command::Open, 1, 0, b"ping:\0").await;
    raw.expect(Command::Clse, 0, 1).await;
    let first = raw.open(2, "shell,v2,raw:sleep 1").await;
    let second = raw.open(3, "shell,v2,raw:sleep 1").await;
    assert_eq!((first, second), (1, 2));
    let record = adb.record();
    assert_eq!(record.refused, ["ping:"]);
    assert_eq!(record.streams.len(), 2);
    assert_eq!(record.streams[1].local, 2);
    assert_eq!(record.streams[1].remote, 3);
}

#[tokio::test]
async fn one_write_waits_for_the_okay_of_the_one_before() {
    let config = AdbConfig {
        max_body: 4096,
        commands: vec![("big".to_owned(), Script::output(vec![7u8; 10_000]))],
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    let stream = raw.open(1, "shell,v2,raw:big").await;
    let first = raw.expect(Command::Wrte, stream, 1).await;
    assert_eq!(first.body.len(), 4096);
    // Another stream is answered meanwhile, and the first sends nothing more.
    raw.send(Command::Open, 2, 0, b"ping:\0").await;
    raw.expect(Command::Clse, 0, 2).await;
    assert_eq!(adb.record().writes_on(stream).count(), 1);
    let mut received = first.body.to_vec();
    loop {
        raw.send(Command::Okay, 1, stream, b"").await;
        let message = raw.read().await;
        if message.command == Command::Clse {
            break;
        }
        assert!(message.body.len() <= 4096);
        received.extend_from_slice(&message.body);
    }
    let mut expected = BytesMut::new();
    super::command::output_packets(STDOUT, &[7u8; 10_000], &mut expected);
    packet(EXIT, &[0], &mut expected);
    assert_eq!(received, expected.to_vec());
    let record = adb.record();
    assert_eq!(record.streams[0].closed_by, Some(ClosedBy::Tv));
    assert_eq!(record.streams[0].exit_code, Some(0));
}

#[tokio::test]
async fn the_echo_copies_its_input_until_it_is_closed() {
    let config = AdbConfig {
        commands: vec![("cat".to_owned(), Script::Echo)],
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    let stream = raw.open(1, "shell,v2,raw:cat").await;
    // A packet cut across two bodies.
    let input = packets(&[(STDIN, b"a line\n")]);
    raw.send(Command::Wrte, 1, stream, &input[..3]).await;
    raw.expect(Command::Okay, stream, 1).await;
    raw.send(Command::Wrte, 1, stream, &input[3..]).await;
    let mut messages = [raw.read().await, raw.read().await];
    messages.sort_by_key(|message| message.command == Command::Wrte);
    assert_eq!(messages[0].command, Command::Okay);
    assert_eq!(&messages[1].body[..], packets(&[(STDOUT, b"a line\n")]));
    raw.send(Command::Okay, 1, stream, b"").await;
    raw.send(Command::Wrte, 1, stream, &packets(&[(CLOSE_STDIN, b"")]))
        .await;
    raw.expect(Command::Okay, stream, 1).await;
    let exit = raw.expect(Command::Wrte, stream, 1).await;
    assert_eq!(&exit.body[..], packets(&[(EXIT, &[0])]));
    raw.send(Command::Okay, 1, stream, b"").await;
    raw.expect(Command::Clse, stream, 1).await;
    let record = adb.record();
    assert_eq!(record.streams[0].stdin, b"a line\n");
    assert!(record.streams[0].stdin_closed);
}

#[tokio::test]
async fn a_second_write_before_the_okay_is_a_violation() {
    let config = AdbConfig {
        commands: vec![("sleep".to_owned(), Script::Endless)],
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    adb.set_acknowledge_writes(false);
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    let stream = raw.open(1, "shell,v2,raw:sleep").await;
    let input = packets(&[(STDIN, b"x")]);
    raw.send(Command::Wrte, 1, stream, &input).await;
    raw.send(Command::Wrte, 1, stream, &input).await;
    let record = within(adb.wait_for(|r| !r.violations.is_empty())).await;
    assert_eq!(record.streams[0].stdin, b"xx");
    // The only OKAY is the one that opened the stream.
    let okays = record
        .sent
        .iter()
        .filter(|sent| sent.command == Command::Okay);
    assert_eq!(okays.count(), 1);
}

#[tokio::test]
async fn without_shell_v2_a_command_runs_as_a_terminal() {
    let adb = SimulatedAdb::start(AdbConfig::default().without_shell_v2()).await;
    let mut raw = Raw::connect(&adb).await;
    let answer = raw.hello().await;
    assert!(!SystemDescription::parse(&answer.body).has_feature("shell_v2"));
    raw.send(Command::Open, 1, 0, b"shell,v2,raw:echo hi\0")
        .await;
    raw.expect(Command::Clse, 0, 1).await;
    let stream = raw.open(2, "shell:echo hi").await;
    let data = raw.expect(Command::Wrte, stream, 2).await;
    assert_eq!(&data.body[..], b"hi\r\n");
    raw.send(Command::Okay, 2, stream, b"").await;
    raw.expect(Command::Clse, stream, 2).await;
    // An unknown command writes its error to the same terminal.
    let stream = raw.open(3, "shell:nothing --at all").await;
    let data = raw.expect(Command::Wrte, stream, 3).await;
    assert_eq!(
        &data.body[..],
        b"/system/bin/sh: nothing: inaccessible or not found\r\n"
    );
}

/// Runs the file command for `path` with `size` and writes `content` as standard input, then
/// closes it; returns the exit code.
async fn write_file(raw: &mut Raw, local: u32, path: &str, size: usize, content: &[u8]) -> u8 {
    let destination = format!("shell,v2,raw:{}", command_line(path, 0o755, size));
    let stream = raw.open(local, &destination).await;
    let input = packets(&[(STDIN, content), (CLOSE_STDIN, b"")]);
    raw.send(Command::Wrte, local, stream, &input).await;
    raw.expect(Command::Okay, stream, local).await;
    let exit = raw.expect(Command::Wrte, stream, local).await;
    assert_eq!(exit.body[0], EXIT);
    exit.body[5]
}

#[tokio::test]
async fn the_file_store_takes_a_whole_file_and_drops_a_short_one() {
    let adb = SimulatedAdb::start(AdbConfig::default()).await;
    adb.put_file("/data/local/tmp/old", b"earlier".to_vec(), 0o600);
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    let content: Vec<u8> = (0..=255).collect();
    let code = write_file(&mut raw, 1, "/data/local/tmp/new", 256, &content).await;
    assert_eq!(code, 0);
    let file = adb.file("/data/local/tmp/new").expect("written");
    assert_eq!((file.content, file.mode), (content.clone(), 0o755));
    // Short of the size: the earlier file stays, and no temporary file.
    let code = write_file(&mut raw, 2, "/data/local/tmp/old", 256, &content[..100]).await;
    assert_eq!(code, 1);
    let file = adb.file("/data/local/tmp/old").expect("the earlier file");
    assert_eq!((file.content, file.mode), (b"earlier".to_vec(), 0o600));
    assert_eq!(
        adb.files().keys().collect::<Vec<_>>(),
        ["/data/local/tmp/new", "/data/local/tmp/old"]
    );
}

#[tokio::test]
async fn a_scripted_answer_has_its_output_error_text_and_code() {
    let config = AdbConfig {
        commands: vec![(
            "ls /nothing".to_owned(),
            Script::answer("total 0\n", "ls: /nothing: No such file\n", 3),
        )],
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    let stream = raw.open(1, "shell,v2,raw:ls /nothing").await;
    let data = raw.expect(Command::Wrte, stream, 1).await;
    assert_eq!(
        &data.body[..],
        packets(&[
            (STDOUT, b"total 0\n"),
            (STDERR, b"ls: /nothing: No such file\n"),
            (EXIT, &[3])
        ])
    );
    // The client closes at the exit code; the device does not answer the close.
    raw.send(Command::Clse, 1, stream, b"").await;
    let record = within(adb.wait_for(|r| r.streams[0].closed_by.is_some())).await;
    assert_eq!(record.streams[0].closed_by, Some(ClosedBy::Client));
    assert_eq!(record.streams[0].exit_code, Some(3));
}

// --- Faults ---

#[tokio::test]
async fn faults_are_written_as_asked() {
    let adb = SimulatedAdb::start(AdbConfig::default()).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    let header = |bytes: &[u8]| -> [u32; 6] {
        let mut words = [0u32; 6];
        for (word, chunk) in words.iter_mut().zip(bytes.chunks(4)) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    };
    let okay = Command::Okay.value();
    let wrte = Command::Wrte.value();
    let sync = u32::from_le_bytes(*b"SYNC");
    for (fault, words, body) in [
        (Fault::BadMagic, [okay, 0, 0, 0, 0, okay], &b""[..]),
        (Fault::BadChecksum, [wrte, 0, 0, 1, 121, !wrte], b"x"),
        (Fault::UnknownCommand, [sync, 0, 0, 5, 0, !sync], b"hello"),
        (Fault::OversizedLength, [wrte, 0, 0, 262_145, 0, !wrte], b""),
    ] {
        adb.inject(fault);
        let mut bytes = vec![0u8; 24 + body.len()];
        within(raw.stream.read_exact(&mut bytes))
            .await
            .expect("reads");
        assert_eq!(header(&bytes), words, "{fault:?}");
        assert_eq!(&bytes[24..], body, "{fault:?}");
    }
}

#[tokio::test]
async fn a_closed_connection_kills_its_commands() {
    let config = AdbConfig {
        commands: vec![("sleep".to_owned(), Script::Endless)],
        ..AdbConfig::default()
    };
    let adb = SimulatedAdb::start(config).await;
    let mut raw = Raw::connect(&adb).await;
    raw.hello().await;
    raw.open(1, "shell,v2,raw:sleep").await;
    adb.close_connections();
    raw.closed().await;
    let record = within(adb.wait_for(|r| r.open == 0)).await;
    assert_eq!(record.streams[0].closed_by, Some(ClosedBy::Connection));
}

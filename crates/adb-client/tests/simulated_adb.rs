//! End-to-end tests of the client against the simulated ADB device of `fake-tv` (task 5.3 of the
//! change adb-protocol): every scenario of the spec delta. Each module is a requirement, named
//! in its doc comment, and each test in it a scenario of that requirement; a few tests add what
//! the requirement says beyond its scenarios.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Time: the tests run on the real clock, since the bytes of a socket do not follow a paused
//! one. Where a limit has to pass, [`skip`] pauses the clock, advances it by the limit and
//! resumes it; the simulator's timers run on the same clock. Before a skip, a test waits until
//! the simulator saw the request whose limit is to pass, so the client has set its deadline.
//!
//! The simulated "Requirement: Nothing secret is logged" is task 5.4 (`tests/log.rs`).

use std::time::Duration;

use adb_client::client::STREAM_WRITE_TIMEOUT;
use adb_client::core::file::command_line;
use adb_client::core::liveness::{IDLE_LIMIT, ROUND_TRIP_AFTER};
use adb_client::core::message::{AUTH_PUBLIC_KEY, AUTH_SIGNATURE, MAX_BODY, VERSION};
use adb_client::{
    Authorisation, Channel, Client, Command, CommandEvent, CommandLimits, CommandStream,
    ConnectionEvent, Error, ErrorKind, Key, Options, ProtocolError,
};
use fake_tv::adb::{
    AdbAuth, AdbConfig, AdbRecord, ClosedBy, Dialog, Fault, KeyAuth, Script, SimulatedAdb,
    WriteMode,
};

/// The test key; see `tests/data/README.md`.
const KEY: &str = include_str!("data/rsa-2048-test-key.pem");
/// Its public form as a TV stores it, with the name `adb-client-test`.
const KEY_PUB: &str = include_str!("data/rsa-2048-test-key.pub");
const NAME: &str = "remote@test";
/// More than every time a test skips, so a test that hangs fails instead.
const TEST_LIMIT: Duration = Duration::from_secs(120);

fn key() -> Key {
    Key::from_pem(KEY).expect("the test key")
}

fn options() -> Options {
    Options::new(key())
}

fn public_form() -> String {
    key().public_form(NAME).expect("a public form")
}

fn limits() -> CommandLimits {
    CommandLimits::default()
}

/// The future's output, or the failure of a test that hangs.
async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_LIMIT, future)
        .await
        .expect("done in time")
}

/// Lets `time` pass at once.
async fn skip(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

/// A device that knows the test key.
fn knowing_the_key() -> AdbConfig {
    AdbConfig::default().with_keys(KeyAuth::allowing(vec![public_form()]))
}

/// A device with `commands`.
fn with_commands(commands: &[(&str, Script)]) -> AdbConfig {
    AdbConfig {
        commands: commands
            .iter()
            .map(|(command, script)| ((*command).to_owned(), script.clone()))
            .collect(),
        ..AdbConfig::default()
    }
}

async fn connect(adb: &SimulatedAdb, options: Options) -> Result<Client, Error> {
    within(Client::connect(adb.address(), adb.port(), options)).await
}

/// A simulated device of `config` and a connection to it.
async fn connected(config: AdbConfig) -> (SimulatedAdb, Client) {
    let adb = SimulatedAdb::start(config).await;
    let client = connect(&adb, options()).await.expect("connects");
    (adb, client)
}

/// The connection still works: a short command runs.
async fn still_open(client: &Client) {
    let output = within(client.shell("echo hello", limits()))
        .await
        .expect("an output");
    assert_eq!(output.stdout, b"hello\n");
}

/// Waits until the simulator's record satisfies `condition`.
async fn seen(adb: &SimulatedAdb, condition: impl FnMut(&AdbRecord) -> bool) -> AdbRecord {
    within(adb.wait_for(condition)).await
}

/// Waits until the simulator started `command`; returns its number of the stream.
async fn started_on_tv(adb: &SimulatedAdb, command: &str) -> u32 {
    let record = seen(adb, |r| r.stream_of(command).is_some()).await;
    record.stream_of(command).expect("started").local
}

/// Waits until the stream of `command` ended at the simulator; returns who ended it.
async fn ended_on_tv(adb: &SimulatedAdb, command: &str) -> ClosedBy {
    let record = seen(adb, |r| {
        r.stream_of(command)
            .is_some_and(|stream| stream.closed_by.is_some())
    })
    .await;
    record
        .stream_of(command)
        .and_then(|stream| stream.closed_by)
        .expect("ended")
}

/// Everything a command writes to standard output, to its end; and its exit code.
async fn read_to_end(command: &mut CommandStream) -> (Vec<u8>, Option<u8>) {
    let mut stdout = Vec::new();
    let mut exit = None;
    while let Some(event) = within(command.recv()).await.expect("an event") {
        match event {
            CommandEvent::Output {
                channel: Channel::Stdout,
                data,
            } => stdout.extend_from_slice(&data),
            CommandEvent::Output { .. } => {}
            CommandEvent::Exit(code) => exit = Some(code),
        }
    }
    (stdout, exit)
}

fn stdout(data: &[u8]) -> CommandEvent {
    CommandEvent::Output {
        channel: Channel::Stdout,
        data: data.to_vec().into(),
    }
}

/// Content with every byte value.
fn content(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 % 256) as u8).collect()
}

/// Requirement: The TV's ADB service is reached over TCP.
mod reached_over_tcp {
    use super::*;

    #[tokio::test]
    async fn a_tv_without_authorisation() {
        let (adb, client) = connected(AdbConfig::default()).await;
        let info = client.info();
        assert_eq!(info.authorisation, Authorisation::NotAsked);
        assert_eq!(info.version, VERSION);
        // The smaller of both announcements.
        assert_eq!(info.max_body, MAX_BODY);
        assert_eq!(info.description.model.as_deref(), Some("Chromecast"));
        assert_eq!(info.description.product_name.as_deref(), Some("sabrina"));
        assert!(info.description.has_feature("shell_v2"));
        // The client's connection message.
        let record = adb.record();
        let hello = &record.received[0].message;
        assert_eq!(hello.command, Command::Cnxn);
        assert_eq!((hello.arg0, hello.arg1 as usize), (VERSION, MAX_BODY));
        assert_eq!(&hello.body[..], b"host::features=shell_v2,cmd");
        assert_eq!(record.tokens, 0);
        still_open(&client).await;
    }

    #[tokio::test]
    async fn nothing_listens() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binds");
        let port = listener.local_addr().expect("an address").port();
        drop(listener);
        let error = within(Client::connect("127.0.0.1", port, options()))
            .await
            .expect_err("refused");
        assert_eq!(error.kind(), ErrorKind::ConnectionFailed, "{error:?}");
    }
}

/// Requirement: Messages are checked and bounded.
mod messages_are_checked_and_bounded {
    use super::*;

    #[tokio::test]
    async fn a_body_longer_than_announced() {
        let (adb, client) = connected(with_commands(&[("logcat", Script::Endless)])).await;
        let mut command = within(client.start("logcat")).await.expect("starts");
        adb.inject(Fault::OversizedLength);
        // Only the header was sent: the client does not wait for the body.
        let reason = within(client.closed()).await;
        let too_long = Error::Protocol(ProtocolError::BodyTooLong {
            len: MAX_BODY as u32 + 1,
            limit: MAX_BODY,
        });
        assert_eq!(reason, too_long);
        assert_eq!(reason.kind(), ErrorKind::Protocol);
        assert_eq!(within(command.recv()).await, Err(too_long));
    }

    #[tokio::test]
    async fn a_header_whose_magic_does_not_fit() {
        let (adb, client) = connected(AdbConfig::default()).await;
        adb.inject(Fault::BadMagic);
        let reason = within(client.closed()).await;
        let okay = Command::Okay.value();
        let bad_magic = ProtocolError::BadMagic {
            command: okay,
            magic: okay,
        };
        assert_eq!(reason, Error::Protocol(bad_magic));
    }

    #[tokio::test]
    async fn a_message_with_an_unknown_command_is_ignored() {
        let (adb, client) = connected(AdbConfig::default()).await;
        adb.inject(Fault::UnknownCommand);
        still_open(&client).await;
        assert!(adb.record().violations.is_empty());
    }

    #[tokio::test]
    async fn messages_in_pieces() {
        for mode in [WriteMode::Split(5), WriteMode::Joined] {
            let config = AdbConfig {
                commands: vec![("cat".to_owned(), Script::Echo)],
                ..knowing_the_key()
            };
            let adb = SimulatedAdb::start(config).await;
            adb.set_write_mode(mode);
            let client = connect(&adb, options()).await.expect("connects");
            assert_eq!(client.info().authorisation, Authorisation::KnownKey);
            assert_eq!(
                client.info().description.model.as_deref(),
                Some("Chromecast")
            );
            still_open(&client).await;
            let mut command = within(client.start("cat")).await.expect("starts");
            within(command.write("a line\n")).await.expect("written");
            assert_eq!(
                within(command.recv()).await,
                Ok(Some(stdout(b"a line\n"))),
                "{mode:?}"
            );
            within(command.close_input()).await.expect("closed");
            assert_eq!(read_to_end(&mut command).await, (Vec::new(), Some(0)));
            let data = content(6000);
            within(client.write_file("/data/local/tmp/x", 0o644, data.clone()))
                .await
                .expect("written");
            assert_eq!(adb.file("/data/local/tmp/x").expect("a file").content, data);
            assert!(adb.record().violations.is_empty());
        }
    }

    #[tokio::test]
    async fn an_old_tv() {
        // A later TV ignores the checksum: a message with a wrong one is taken.
        let (adb, client) = connected(AdbConfig::default()).await;
        adb.inject(Fault::BadChecksum);
        still_open(&client).await;

        // A TV of 0x01000000 verifies every checksum the client sends, from its first message,
        // and sends its own.
        let config = AdbConfig {
            version: 0x0100_0000,
            ..knowing_the_key()
        };
        let (adb, client) = connected(config).await;
        assert_eq!(client.info().version, 0x0100_0000);
        still_open(&client).await;
        within(client.write_file("/data/local/tmp/x", 0o600, content(6000)))
            .await
            .expect("written");
        assert!(adb.record().violations.is_empty(), "{:?}", adb.record());
        // The client verifies the TV's.
        adb.inject(Fault::BadChecksum);
        let reason = within(client.closed()).await;
        let bad = ProtocolError::BadChecksum {
            command: Command::Wrte.value(),
        };
        assert_eq!(reason, Error::Protocol(bad));
    }

    #[tokio::test]
    async fn the_client_never_sends_a_body_longer_than_the_tv_announced() {
        let config = AdbConfig {
            max_body: 4096,
            ..knowing_the_key()
        };
        let (adb, client) = connected(config).await;
        assert_eq!(client.info().max_body, 4096);
        let data = content(20_000);
        within(client.write_file("/data/local/tmp/x", 0o644, data.clone()))
            .await
            .expect("written");
        assert_eq!(adb.file("/data/local/tmp/x").expect("a file").content, data);
        let record = adb.record();
        assert!(record.violations.is_empty());
        assert!(record.received.iter().all(|r| r.message.body.len() <= 4096));
        let writes = record
            .received
            .iter()
            .filter(|r| r.message.command == Command::Wrte);
        assert!(writes.count() >= 5);
    }
}

/// Requirement: A key the TV knows is authorised by its signature.
mod a_known_key_is_authorised_by_its_signature {
    use super::*;

    #[tokio::test]
    async fn a_known_key() {
        let (adb, client) = connected(knowing_the_key()).await;
        assert_eq!(client.info().authorisation, Authorisation::KnownKey);
        let record = adb.record();
        assert_eq!((record.tokens, record.signatures_accepted), (1, 1));
        assert_eq!(record.signatures_rejected, 0);
        // The public key is not sent.
        assert!(record.public_keys.is_empty());
        let auth: Vec<u32> = record
            .received
            .iter()
            .filter(|r| r.message.command == Command::Auth)
            .map(|r| r.message.arg0)
            .collect();
        assert_eq!(auth, [AUTH_SIGNATURE]);
        assert_eq!(record.dialogs, 0);
        still_open(&client).await;
    }
}

/// Requirement: A new key is offered only on request.
mod a_new_key_is_offered_only_on_request {
    use super::*;

    const WAIT: Duration = Duration::from_secs(30);

    fn device(dialog: Dialog) -> AdbConfig {
        AdbConfig::default().with_keys(KeyAuth::allowing(Vec::new()).answering(dialog))
    }

    fn offering() -> Options {
        options().offer_key(NAME, WAIT).expect("an offer")
    }

    #[tokio::test]
    async fn a_check_without_a_dialog() {
        let adb = SimulatedAdb::start(device(Dialog::Unanswered)).await;
        let error = connect(&adb, options()).await.expect_err("not authorised");
        assert_eq!(error, Error::NotAuthorised);
        assert_eq!(error.kind(), ErrorKind::NotAuthorised);
        let record = seen(&adb, |r| r.open == 0).await;
        assert_eq!(record.signatures_rejected, 1);
        // No public key, so no dialog on the TV.
        assert!(record.public_keys.is_empty());
        assert_eq!(record.dialogs, 0);
    }

    #[tokio::test]
    async fn the_user_allows_the_key() {
        let dialog = Dialog::Allow {
            after: Duration::from_millis(100),
            always: true,
        };
        let adb = SimulatedAdb::start(device(dialog)).await;
        let client = connect(&adb, offering()).await.expect("connects");
        assert_eq!(client.info().authorisation, Authorisation::KeyConfirmed);
        let record = adb.record();
        assert_eq!(record.public_keys, [public_form()]);
        assert_eq!(record.dialogs, 1);
        still_open(&client).await;
        // "Always allow": the next connection is authorised by the signature.
        let client = connect(&adb, options()).await.expect("connects");
        assert_eq!(client.info().authorisation, Authorisation::KnownKey);
        assert_eq!(adb.record().dialogs, 1);
    }

    /// The daemon of Android 5 to 10 answers the first public key with a further token when the
    /// part of Android that shows the dialog was not ready: the client offers the key again.
    #[tokio::test]
    async fn the_user_allows_the_key_after_a_further_token() {
        let dialog = Dialog::Allow {
            after: Duration::ZERO,
            always: false,
        };
        let mut auth = KeyAuth::allowing(Vec::new()).answering(dialog);
        auth.retry_token = true;
        let adb = SimulatedAdb::start(AdbConfig::default().with_keys(auth)).await;
        let client = connect(&adb, offering()).await.expect("connects");
        assert_eq!(client.info().authorisation, Authorisation::KeyConfirmed);
        let record = adb.record();
        assert_eq!(record.public_keys, [public_form(), public_form()]);
        assert_eq!((record.tokens, record.dialogs), (3, 1));
    }

    #[tokio::test]
    async fn the_user_does_not_answer() {
        let adb = SimulatedAdb::start(device(Dialog::Unanswered)).await;
        let (result, ()) = tokio::join!(connect(&adb, offering()), async {
            seen(&adb, |r| r.dialogs == 1).await;
            skip(WAIT).await;
        });
        let error = result.expect_err("not confirmed");
        assert_eq!(error, Error::NotConfirmed(WAIT));
        assert_eq!(error.kind(), ErrorKind::NotConfirmed);
        assert_ne!(error.kind(), ErrorKind::NotAuthorised);
    }

    /// A TV sends nothing when the user denies the key: the same end as no answer.
    #[tokio::test]
    async fn the_user_denies_the_key() {
        let adb = SimulatedAdb::start(device(Dialog::Deny {
            after: Duration::ZERO,
        }))
        .await;
        let (result, ()) = tokio::join!(connect(&adb, offering()), async {
            seen(&adb, |r| r.denials == 1).await;
            skip(WAIT).await;
        });
        assert_eq!(
            result.expect_err("not confirmed"),
            Error::NotConfirmed(WAIT)
        );
    }
}

/// Requirement: The client's key is an RSA key in two forms.
mod the_key_is_an_rsa_key_in_two_forms {
    use super::*;

    #[tokio::test]
    async fn a_generated_key_is_loaded_again() {
        let generated = tokio::task::spawn_blocking(Key::generate)
            .await
            .expect("joins")
            .expect("a key");
        let loaded = Key::from_pem(&generated.to_pkcs8_pem()).expect("loads");
        let form = loaded.public_form(NAME).expect("a public form");
        assert_eq!(form, generated.public_form(NAME).expect("a public form"));
        // The TV that knows the generated key takes the signature of the loaded one.
        let config = AdbConfig::default().with_keys(KeyAuth::allowing(vec![form]));
        let adb = SimulatedAdb::start(config).await;
        let client = connect(&adb, Options::new(loaded)).await.expect("connects");
        assert_eq!(client.info().authorisation, Authorisation::KnownKey);
    }

    #[tokio::test]
    async fn a_key_of_the_adb_program() {
        let line = KEY_PUB.trim();
        assert_eq!(
            key().public_form("adb-client-test").expect("a public form"),
            line
        );
        // A TV with that line in its `adb_keys` knows the key.
        let config = AdbConfig::default().with_keys(KeyAuth::allowing(vec![line.to_owned()]));
        let adb = SimulatedAdb::start(config).await;
        let client = connect(&adb, options()).await.expect("connects");
        assert_eq!(client.info().authorisation, Authorisation::KnownKey);
    }
}

/// Requirement: A TV that requires TLS is told apart.
mod a_tv_that_requires_tls_is_told_apart {
    use super::*;

    #[tokio::test]
    async fn a_tv_with_wireless_debugging_only() {
        let config = AdbConfig {
            authorisation: AdbAuth::Tls,
            ..AdbConfig::default()
        };
        let adb = SimulatedAdb::start(config).await;
        let offering = options()
            .offer_key(NAME, Duration::from_secs(30))
            .expect("an offer");
        let error = connect(&adb, offering).await.expect_err("TLS");
        assert_eq!(error, Error::TlsRequired);
        assert_eq!(error.kind(), ErrorKind::TlsRequired);
        // Nothing but the connection message: no signature, no public key.
        let record = seen(&adb, |r| r.open == 0).await;
        let commands: Vec<Command> = record.received_on(1).map(|m| m.command).collect();
        assert_eq!(commands, [Command::Cnxn]);
    }
}

/// Requirement: A command returns its output and exit code.
mod a_command_returns_its_output_and_exit_code {
    use super::*;

    #[tokio::test]
    async fn a_command_that_succeeds() {
        let (adb, client) = connected(AdbConfig::default()).await;
        let output = within(client.shell("echo hello", limits()))
            .await
            .expect("an output");
        assert_eq!(output.stdout, b"hello\n");
        assert!(output.stderr.is_empty());
        assert_eq!(output.exit_code, Some(0));
        assert!(output.separated && !output.cut);
        assert_eq!(
            adb.record().streams[0].destination,
            "shell,v2,raw:echo hello"
        );
        // The command got the end of its standard input.
        seen(&adb, |r| r.streams[0].stdin_closed).await;
    }

    #[tokio::test]
    async fn a_command_that_fails() {
        let error_text = "ls: /nothing: No such file or directory\n";
        let script = Script::answer("", error_text, 3);
        let (_adb, client) = connected(with_commands(&[("ls /nothing", script)])).await;
        let output = within(client.shell("ls /nothing", limits()))
            .await
            .expect("an output");
        assert_eq!(output.exit_code, Some(3));
        assert_eq!(output.stderr, error_text.as_bytes());
        assert!(output.stdout.is_empty());
        // An unknown command, as the TV's shell reports it.
        let output = within(client.shell("nothing", limits()))
            .await
            .expect("an output");
        assert_eq!(output.exit_code, Some(127));
        assert_eq!(
            output.stderr,
            b"/system/bin/sh: nothing: inaccessible or not found\n"
        );
    }

    #[tokio::test]
    async fn too_much_output() {
        let script = Script::output(content(1024 * 1024));
        let (adb, client) = connected(with_commands(&[("cat big", script)])).await;
        let limits = CommandLimits {
            output: 64 * 1024,
            ..limits()
        };
        let output = within(client.shell("cat big", limits))
            .await
            .expect("an output");
        assert!(output.cut);
        assert_eq!(output.stdout, content(1024 * 1024)[..64 * 1024]);
        assert_eq!(output.exit_code, None);
        // The command's stream is closed; the connection stays.
        assert_eq!(ended_on_tv(&adb, "cat big").await, ClosedBy::Client);
        still_open(&client).await;
    }

    #[tokio::test]
    async fn a_command_that_does_not_end() {
        let (adb, client) = connected(with_commands(&[("sleep 60", Script::Endless)])).await;
        let limits = CommandLimits {
            time: Duration::from_secs(3),
            ..limits()
        };
        let (result, ()) = tokio::join!(within(client.shell("sleep 60", limits)), async {
            started_on_tv(&adb, "sleep 60").await;
            skip(limits.time).await;
        });
        assert_eq!(result, Err(Error::NoAnswer(limits.time, "a command")));
        assert_eq!(ended_on_tv(&adb, "sleep 60").await, ClosedBy::Client);
        still_open(&client).await;
    }

    /// Without `shell_v2` the output is combined, as the TV's terminal writes it, and there is
    /// no exit code.
    #[tokio::test]
    async fn a_tv_without_separated_output() {
        let (adb, client) = connected(AdbConfig::default().without_shell_v2()).await;
        assert!(!client.info().description.has_feature("shell_v2"));
        let output = within(client.shell("echo hello", limits()))
            .await
            .expect("an output");
        assert_eq!(output.stdout, b"hello\r\n");
        assert_eq!(output.exit_code, None);
        assert!(!output.separated);
        assert_eq!(adb.record().streams[0].destination, "shell:echo hello");
    }
}

/// Requirement: A long-running command is a stream in both directions.
mod a_long_running_command_is_a_stream_in_both_directions {
    use super::*;

    #[tokio::test]
    async fn lines_from_a_running_command() {
        let pause = Duration::from_secs(8);
        let script = Script::lines(&["line 1\n", "line 2\n", "line 3\n"], pause);
        let (adb, client) = connected(with_commands(&[("logcat", script)])).await;
        let mut command = within(client.start("logcat")).await.expect("starts");
        assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"line 1\n"))));
        // Delivered while the command runs: the next line is not written yet.
        assert_eq!(adb.record().streams[0].exit_code, None);
        skip(pause).await;
        assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"line 2\n"))));
        assert_eq!(adb.record().streams[0].exit_code, None);
        skip(pause).await;
        assert_eq!(
            read_to_end(&mut command).await,
            (b"line 3\n".to_vec(), Some(0))
        );
        assert_eq!(ended_on_tv(&adb, "logcat").await, ClosedBy::Tv);
    }

    #[tokio::test]
    async fn input_to_a_running_command() {
        let (adb, client) = connected(with_commands(&[("cat", Script::Echo)])).await;
        let mut command = within(client.start("cat")).await.expect("starts");
        assert!(command.separated());
        within(command.write("a line\n")).await.expect("written");
        assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"a line\n"))));
        assert_eq!(adb.record().streams[0].stdin, b"a line\n");
        within(command.close_input()).await.expect("closed");
        assert_eq!(read_to_end(&mut command).await, (Vec::new(), Some(0)));
        assert!(adb.record().streams[0].stdin_closed);
    }

    #[tokio::test]
    async fn the_caller_stops_reading() {
        let output = content(1024 * 1024);
        let script = Script::output(output.clone());
        let (adb, client) = connected(with_commands(&[("cat big", script)])).await;
        let mut command = within(client.start("cat big")).await.expect("starts");
        let stream = started_on_tv(&adb, "cat big").await;
        seen(&adb, |r| r.writes_on(stream).count() == 1).await;
        // The caller does not read; another stream runs to its end meanwhile.
        still_open(&client).await;
        still_open(&client).await;
        // The TV still waits for the acknowledgement of its first message on the stream.
        assert_eq!(adb.record().writes_on(stream).count(), 1);
        // Read, and the rest comes.
        assert_eq!(read_to_end(&mut command).await, (output, Some(0)));
        assert!(adb.record().writes_on(stream).count() > 4);
    }

    /// Android's daemon does not wait for the client once the command ended (#292).
    #[tokio::test]
    async fn the_command_ends_while_the_caller_does_not_read() {
        let output = content(100 * 1024);
        let config = AdbConfig {
            max_body: 4096,
            ..with_commands(&[("cat big", Script::output(output.clone()))])
        };
        let (adb, client) = connected(config).await;
        adb.set_sends_the_rest_at_once(true);
        let mut command = within(client.start("cat big")).await.expect("starts");
        // All of it is sent and the stream is closed, and the caller has read nothing.
        assert_eq!(ended_on_tv(&adb, "cat big").await, ClosedBy::Tv);
        still_open(&client).await;
        assert_eq!(read_to_end(&mut command).await, (output, Some(0)));
        still_open(&client).await;
        let violations = adb.record().violations;
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[tokio::test]
    async fn closing_the_stream_ends_the_command_on_the_tv() {
        let (adb, client) = connected(with_commands(&[("logcat", Script::Endless)])).await;
        let command = within(client.start("logcat")).await.expect("starts");
        command.close();
        assert_eq!(ended_on_tv(&adb, "logcat").await, ClosedBy::Client);
        still_open(&client).await;
    }
}

/// Requirement: Several streams run at once, within a limit.
mod several_streams_run_at_once_within_a_limit {
    use super::*;

    #[tokio::test]
    async fn a_short_command_next_to_a_long_running_one() {
        let (_adb, client) = connected(with_commands(&[("cat", Script::Echo)])).await;
        let mut command = within(client.start("cat")).await.expect("starts");
        still_open(&client).await;
        // The long-running one stays open.
        within(command.write("still here\n"))
            .await
            .expect("written");
        assert_eq!(
            within(command.recv()).await,
            Ok(Some(stdout(b"still here\n")))
        );
    }

    #[tokio::test]
    async fn too_many_streams() {
        let (adb, client) = connected(with_commands(&[("logcat", Script::Endless)])).await;
        let mut commands = Vec::new();
        for _ in 0..8 {
            commands.push(within(client.start("logcat")).await.expect("starts"));
        }
        let error = within(client.start("logcat")).await.expect_err("busy");
        assert!(matches!(error, Error::Busy(_)), "{error:?}");
        assert_eq!(error.kind(), ErrorKind::RefusedLocally);
        let error = within(client.shell("echo hello", limits()))
            .await
            .expect_err("busy");
        assert!(matches!(error, Error::Busy(_)), "{error:?}");
        // With one closed, the next request runs.
        commands.pop();
        seen(&adb, |r| r.streams.iter().any(|s| s.closed_by.is_some())).await;
        still_open(&client).await;
        // Nothing was sent for the requests that were refused.
        let opens: Vec<String> = adb
            .record()
            .received
            .iter()
            .filter(|r| r.message.command == Command::Open && &r.message.body[..] != b"ping:\0")
            .map(|r| String::from_utf8_lossy(&r.message.body).into_owned())
            .collect();
        let mut expected = vec!["shell,v2,raw:logcat\0".to_owned(); 8];
        expected.push("shell,v2,raw:echo hello\0".to_owned());
        assert_eq!(opens, expected);
    }

    #[tokio::test]
    async fn a_service_the_tv_does_not_have() {
        let (adb, client) = connected(with_commands(&[("cat", Script::Echo)])).await;
        let mut command = within(client.start("cat")).await.expect("starts");
        let error = within(client.open("nothing:")).await.expect_err("refused");
        assert_eq!(error, Error::StreamRefused);
        assert_eq!(error.kind(), ErrorKind::Refused);
        assert_eq!(adb.record().refused, ["nothing:"]);
        // The other stream is not affected.
        within(command.write("x\n")).await.expect("written");
        assert_eq!(within(command.recv()).await, Ok(Some(stdout(b"x\n"))));
        still_open(&client).await;
    }

    /// Data goes on a stream only after the TV acknowledged the data before; a write the TV does
    /// not acknowledge ends its stream, and the connection stays.
    #[tokio::test]
    async fn data_waits_for_the_acknowledgement_of_the_data_before() {
        let config = AdbConfig {
            max_body: 4096,
            ..with_commands(&[("cat", Script::Echo), ("sleep 600", Script::Endless)])
        };
        let (adb, client) = connected(config).await;
        // Acknowledged, a long write goes in several messages, one at a time.
        let mut command = within(client.start("cat")).await.expect("starts");
        let data = content(20_000);
        let writer = command.writer();
        let (written, echoed) = tokio::join!(within(writer.write(data.clone())), async {
            let mut echoed = Vec::new();
            while echoed.len() < data.len() {
                match within(command.recv()).await {
                    Ok(Some(CommandEvent::Output { data, .. })) => echoed.extend_from_slice(&data),
                    other => panic!("{other:?}"),
                }
            }
            echoed
        });
        written.expect("written");
        assert_eq!(echoed, data);
        let record = adb.record();
        assert!(record.violations.is_empty(), "{:?}", record.violations);
        assert_eq!(record.streams[0].stdin, data);

        // Not acknowledged, the next message on the stream is not sent.
        adb.set_acknowledge_writes(false);
        let mut sleeping = within(client.start("sleep 600")).await.expect("starts");
        let (written, ()) = tokio::join!(within(sleeping.write(content(10_000))), async {
            seen(&adb, |r| {
                r.stream_of("sleep 600")
                    .is_some_and(|stream| !stream.stdin.is_empty())
            })
            .await;
            // The TV answers the round trips meanwhile, so the connection is not lost before.
            let mut events = client.events();
            for _ in 1..STREAM_WRITE_TIMEOUT.as_secs() / ROUND_TRIP_AFTER.as_secs() {
                skip(ROUND_TRIP_AFTER).await;
                let event = within(events.recv()).await;
                assert!(
                    matches!(event, Ok(ConnectionEvent::RoundTrip(_))),
                    "{event:?}"
                );
            }
            skip(ROUND_TRIP_AFTER).await;
        });
        let no_answer = Error::NoAnswer(STREAM_WRITE_TIMEOUT, "a write on a stream");
        assert_eq!(written, Err(no_answer.clone()));
        assert_eq!(within(sleeping.recv()).await, Err(no_answer));
        assert_eq!(ended_on_tv(&adb, "sleep 600").await, ClosedBy::Client);
        let record = adb.record();
        assert!(record.violations.is_empty(), "{:?}", record.violations);
        let local = record.stream_of("sleep 600").expect("started").local;
        let writes = record
            .received
            .iter()
            .filter(|r| r.message.command == Command::Wrte && r.message.arg1 == local);
        assert_eq!(writes.count(), 1);
        adb.set_acknowledge_writes(true);
        still_open(&client).await;
    }
}

/// Requirement: A small file is written to the TV.
mod a_small_file_is_written_to_the_tv {
    use super::*;

    const PATH: &str = "/data/local/tmp/helper.dex";

    #[tokio::test]
    async fn a_file_is_written() {
        let (adb, client) = connected(AdbConfig::default()).await;
        let data = content(6000);
        within(client.write_file(PATH, 0o644, data.clone()))
            .await
            .expect("written");
        let file = adb.file(PATH).expect("a file");
        assert_eq!(file.content, data);
        assert_eq!(file.mode, 0o644);
        // A file written again is replaced, with its new permission bits; no temporary file.
        let data = content(100);
        within(client.write_file(PATH, 0o755, data.clone()))
            .await
            .expect("written");
        let file = adb.file(PATH).expect("a file");
        assert_eq!((file.content, file.mode), (data, 0o755));
        assert_eq!(adb.files().keys().collect::<Vec<_>>(), [PATH]);
    }

    #[tokio::test]
    async fn the_connection_is_lost_during_the_write() {
        // Bodies of 4096 bytes: the file goes in two messages, and the TV closes the
        // connection after the first.
        let config = AdbConfig {
            max_body: 4096,
            ..AdbConfig::default()
        };
        let adb = SimulatedAdb::start(config).await;
        adb.put_file(PATH, b"earlier".to_vec(), 0o644);
        adb.set_close_after_input(Some(4000));
        let other = "/data/local/tmp/new.dex";
        for path in [PATH, other] {
            let client = connect(&adb, options()).await.expect("connects");
            let error = within(client.write_file(path, 0o644, content(6000)))
                .await
                .expect_err("lost");
            assert_eq!(error.kind(), ErrorKind::Lost, "{error:?}");
        }
        // The earlier file, or none; never a part of the new content.
        let file = adb.file(PATH).expect("the earlier file");
        assert_eq!((file.content, file.mode), (b"earlier".to_vec(), 0o644));
        assert_eq!(adb.file(other), None);
    }

    /// The size check of the command line (design D8): content shorter than announced is not
    /// moved into place.
    #[tokio::test]
    async fn a_short_write_is_not_moved_into_place() {
        let (adb, client) = connected(AdbConfig::default()).await;
        let mut command = within(client.start(&command_line(PATH, 0o644, 10)))
            .await
            .expect("starts");
        within(command.write("short")).await.expect("written");
        within(command.close_input()).await.expect("closed");
        assert_eq!(read_to_end(&mut command).await, (Vec::new(), Some(1)));
        assert!(adb.files().is_empty());
    }
}

/// Requirement: A silent connection counts as lost.
mod a_silent_connection_counts_as_lost {
    use super::*;

    #[tokio::test]
    async fn the_tv_goes_away_without_closing() {
        let (adb, client) = connected(AdbConfig::default()).await;
        adb.set_silent(true);
        // Round trips after 10 s and 20 s, unanswered.
        skip(ROUND_TRIP_AFTER).await;
        seen(&adb, |r| r.refused.len() == 1).await;
        skip(ROUND_TRIP_AFTER).await;
        seen(&adb, |r| r.refused.len() == 2).await;
        skip(IDLE_LIMIT - 2 * ROUND_TRIP_AFTER).await;
        let reason = within(client.closed()).await;
        assert_eq!(reason, Error::Idle(IDLE_LIMIT));
        assert_eq!(reason.kind(), ErrorKind::Lost);
        assert_eq!(adb.record().refused, ["ping:", "ping:"]);
    }

    #[tokio::test]
    async fn a_quiet_tv_that_answers() {
        let (adb, client) = connected(AdbConfig::default()).await;
        let mut events = client.events();
        // Five minutes without a command.
        for _ in 0..30 {
            skip(ROUND_TRIP_AFTER).await;
            let event = within(events.recv()).await.expect("an event");
            assert!(matches!(event, ConnectionEvent::RoundTrip(_)), "{event:?}");
        }
        let record = adb.record();
        assert_eq!(record.refused.len(), 30);
        assert!(
            record
                .refused
                .iter()
                .all(|destination| destination == "ping:")
        );
        // No command was started for them.
        assert!(record.streams.is_empty());
        still_open(&client).await;
    }
}

/// Requirement: The end of a connection says what to do next.
mod the_end_of_a_connection_says_what_to_do_next {
    use super::*;

    const COMMANDS: [(&str, Script); 2] =
        [("logcat", Script::Endless), ("sleep 60", Script::Endless)];

    #[tokio::test]
    async fn the_owner_closes_the_connection() {
        let (adb, client) = connected(with_commands(&COMMANDS)).await;
        let requests = client.requests();
        let mut command = within(client.start("logcat")).await.expect("starts");
        let short = tokio::spawn({
            let requests = requests.clone();
            async move { requests.shell("sleep 60", CommandLimits::default()).await }
        });
        started_on_tv(&adb, "sleep 60").await;
        within(client.close()).await;
        assert_eq!(within(command.recv()).await, Err(Error::Closed));
        assert_eq!(within(short).await.expect("joins"), Err(Error::Closed));
        assert_eq!(Error::Closed.kind(), ErrorKind::Closed);
        assert_eq!(
            within(requests.shell("id", limits())).await,
            Err(Error::Closed)
        );
        // The TV ends the commands when the socket closes.
        let record = seen(&adb, |r| r.open == 0).await;
        assert!(
            record
                .streams
                .iter()
                .all(|stream| stream.closed_by == Some(ClosedBy::Connection))
        );
    }

    #[tokio::test]
    async fn the_tv_forgot_the_key() {
        let adb = SimulatedAdb::start(knowing_the_key()).await;
        let client = connect(&adb, options()).await.expect("connects");
        assert_eq!(client.info().authorisation, Authorisation::KnownKey);
        within(client.close()).await;
        adb.forget_keys();
        let error = connect(&adb, options()).await.expect_err("not authorised");
        assert_eq!(error, Error::NotAuthorised);
        assert_eq!(error.kind(), ErrorKind::NotAuthorised);
        let record = seen(&adb, |r| r.open == 0).await;
        assert_eq!(record.dialogs, 0);
        assert!(
            record
                .received
                .iter()
                .all(|r| r.message.command != Command::Auth || r.message.arg0 != AUTH_PUBLIC_KEY)
        );
    }

    #[tokio::test]
    async fn the_tv_closes_the_connection() {
        let (adb, client) = connected(with_commands(&COMMANDS)).await;
        let mut command = within(client.start("logcat")).await.expect("starts");
        let requests = client.requests();
        let short =
            tokio::spawn(async move { requests.shell("sleep 60", CommandLimits::default()).await });
        started_on_tv(&adb, "sleep 60").await;
        adb.close_connections();
        let reason = within(client.closed()).await;
        assert_eq!(reason.kind(), ErrorKind::Lost, "{reason:?}");
        // Every open stream ends with it.
        let error = within(command.recv()).await.expect_err("ended");
        assert_eq!(error.kind(), ErrorKind::Lost, "{error:?}");
        let error = within(short).await.expect("joins").expect_err("ended");
        assert_eq!(error.kind(), ErrorKind::Lost, "{error:?}");
        assert_eq!(ended_on_tv(&adb, "logcat").await, ClosedBy::Connection);
    }
}

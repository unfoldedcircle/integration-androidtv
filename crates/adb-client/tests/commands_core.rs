//! Commands, the file write and liveness in the core without I/O (tasks 3.5 to 3.9 of the change
//! adb-protocol): inputs, outputs and time passed in.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use adb_client::core::command::{CommandLimits, CommandOutput, MAX_OUTPUT_LIMIT};
use adb_client::core::connection::{Event, Input, Output, Reply, Request};
use adb_client::core::file::{FILE_MAX, FILE_TIME, command_line};
use adb_client::core::liveness::{IDLE_LIMIT, ROUND_TRIP_AFTER};
use adb_client::core::message::VERSION;
use adb_client::core::stream::{MAX_STREAMS, OPEN_TIMEOUT};
use adb_client::{Channel, Command, Error, ErrorKind, Message, ProtocolError, StreamId};
use bytes::Bytes;

mod common;
use common::*;

// --- Helpers ---

/// A packet of `shell_v2`.
fn packet(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend_from_slice(&u32::try_from(data.len()).expect("small").to_le_bytes());
    bytes.extend_from_slice(data);
    bytes
}

fn packets(list: &[(u8, &[u8])]) -> Vec<u8> {
    list.iter()
        .flat_map(|(kind, data)| packet(*kind, data))
        .collect()
}

const STDOUT: u8 = 1;
const STDERR: u8 = 2;
const EXIT: u8 = 3;

/// The TV writes `body` on the stream with the client's number `n`.
fn wrte(core: &mut Core, n: u32, body: &[u8]) -> Vec<Output> {
    core.tv(Command::Wrte, remote(n), n, body)
}

/// The TV opens the stream with the client's number `n`.
fn accept(core: &mut Core, n: u32) -> Vec<Output> {
    core.tv(Command::Okay, remote(n), n, b"")
}

/// The TV acknowledges data on the stream with the client's number `n`.
fn okay(core: &mut Core, n: u32) -> Vec<Output> {
    core.tv(Command::Okay, remote(n), n, b"")
}

/// The TV closes the stream with the client's number `n`.
fn clse(core: &mut Core, n: u32) -> Vec<Output> {
    core.tv(Command::Clse, remote(n), n, b"")
}

/// Runs a short command; returns the request and the client's number of its stream, opened by
/// the TV.
fn run(core: &mut Core, command: &str, limits: CommandLimits) -> (u64, u32) {
    let (id, out) = core.request(Request::Command {
        command: command.into(),
        limits,
    });
    let open = sent(&out);
    assert_eq!(open.len(), 1, "{out:?}");
    assert_eq!(open[0].command, Command::Open);
    let n = open[0].arg0;
    assert!(
        accept(core, n).is_empty(),
        "the result waits for the command"
    );
    (id, n)
}

fn output(out: &[Output], id: u64) -> &CommandOutput {
    match result(out, id) {
        Some(Ok(Reply::CommandOutput(output))) => output,
        other => panic!("no output for {id}: {other:?} in {out:?}"),
    }
}

/// Starts a long-running command the TV accepts.
fn start(core: &mut Core, command: &str) -> (StreamId, bool) {
    let (id, out) = core.request(Request::StartCommand {
        command: command.into(),
    });
    let n = sent(&out)[0].arg0;
    let out = accept(core, n);
    match result(&out, id) {
        Some(Ok(Reply::CommandStarted { stream, separated })) => (*stream, *separated),
        other => panic!("not started: {other:?} in {out:?}"),
    }
}

fn the_body_of_the_open(out: &[Output]) -> Vec<u8> {
    let messages = sent(out);
    assert_eq!(messages[0].command, Command::Open, "{out:?}");
    messages[0].body.to_vec()
}

fn without_shell_v2() -> Core {
    Core::open_as(VERSION, 1024 * 1024, DEVICE_WITHOUT_SHELL_V2)
}

// --- A short command (task 3.6) ---

#[test]
fn a_command_that_succeeds() {
    let mut core = Core::open();
    let (id, out) = core.request(Request::Command {
        command: "echo hello".into(),
        limits: CommandLimits::default(),
    });
    assert_eq!(the_body_of_the_open(&out), b"shell,v2,raw:echo hello\0");
    let n = sent(&out)[0].arg0;
    accept(&mut core, n);
    let out = wrte(
        &mut core,
        n,
        &packets(&[(STDOUT, b"hello\n"), (EXIT, &[0])]),
    );
    assert_eq!(
        output(&out, id),
        &CommandOutput {
            stdout: b"hello\n".to_vec(),
            stderr: Vec::new(),
            exit_code: Some(0),
            cut: false,
            separated: true,
        }
    );
    // The core closes the stream; the TV's own close is not answered.
    assert_eq!(
        sent(&out),
        [Message::new(Command::Clse, n, remote(n), Bytes::new())]
    );
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(clse(&mut core, n).is_empty());
    assert!(core.machine.is_open());
}

#[test]
fn a_command_that_fails() {
    let mut core = Core::open();
    let (id, n) = run(&mut core, "ls /nothing", CommandLimits::default());
    // The packets come cut across bodies; the core acknowledges each body itself.
    let body = packets(&[
        (STDOUT, b"partial "),
        (STDERR, b"ls: /nothing: No such file or directory\n"),
        (EXIT, &[3]),
    ]);
    let out = wrte(&mut core, n, &body[..10]);
    assert_eq!(
        sent(&out),
        [Message::new(Command::Okay, n, remote(n), Bytes::new())]
    );
    assert_eq!(out.len(), 1, "no event for the caller: {out:?}");
    let out = wrte(&mut core, n, &body[10..body.len() - 3]);
    assert_eq!(commands(&out), [Command::Okay]);
    let out = wrte(&mut core, n, &body[body.len() - 3..]);
    let output = output(&out, id);
    assert_eq!(output.exit_code, Some(3));
    assert_eq!(output.stdout, b"partial ");
    assert_eq!(output.stderr, b"ls: /nothing: No such file or directory\n");
    assert_eq!(commands(&out), [Command::Clse]);
}

#[test]
fn too_much_output_is_cut_and_the_connection_stays() {
    let mut core = Core::open();
    let limits = CommandLimits {
        output: 10,
        ..CommandLimits::default()
    };
    let (id, n) = run(&mut core, "cat /big", limits);
    let out = wrte(&mut core, n, &packet(STDOUT, b"0123456"));
    assert_eq!(commands(&out), [Command::Okay]);
    let out = wrte(&mut core, n, &packet(STDERR, b"789abcdef"));
    let cut = output(&out, id);
    assert!(cut.cut);
    assert_eq!(cut.exit_code, None);
    assert_eq!(cut.stdout, b"0123456");
    assert_eq!(cut.stderr, b"789");
    // The stream is closed; the TV's data that was on its way gets a close.
    assert_eq!(commands(&out), [Command::Clse]);
    let out = wrte(&mut core, n, &packet(STDOUT, b"more"));
    assert_eq!(commands(&out), [Command::Clse]);
    assert_eq!(out.len(), 1);
    // The connection stays, and the next command runs.
    assert!(core.machine.is_open());
    let (id, n) = run(&mut core, "true", CommandLimits::default());
    let out = wrte(&mut core, n, &packet(EXIT, &[0]));
    assert_eq!(output(&out, id).exit_code, Some(0));
}

#[test]
fn the_default_limits_are_256_kib_and_10_seconds_and_at_most_4_mib() {
    let limits = CommandLimits::default();
    assert_eq!(
        (limits.output, limits.time),
        (256 * 1024, Duration::from_secs(10))
    );
    assert_eq!(MAX_OUTPUT_LIMIT, 4 * 1024 * 1024);
    let mut core = Core::open();
    let (id, out) = core.request(Request::Command {
        command: "cat /big".into(),
        limits: CommandLimits {
            output: MAX_OUTPUT_LIMIT + 1,
            ..limits
        },
    });
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::InvalidRequest("an output limit over 4 MiB"))
        )]
    );
    assert_eq!(error(&out, id).kind(), ErrorKind::RefusedLocally);
}

#[test]
fn a_command_that_does_not_end_gets_no_answer_and_the_connection_stays() {
    let mut core = Core::open();
    let limits = CommandLimits {
        time: Duration::from_secs(3),
        ..CommandLimits::default()
    };
    let (id, n) = run(&mut core, "sleep 100", limits);
    assert_eq!(
        core.machine.deadline(),
        Some(core.now + Duration::from_secs(3))
    );
    assert!(core.after(Duration::from_secs(3) - MS).is_empty());
    let out = core.after(MS);
    assert_eq!(
        out,
        [
            Output::Send {
                kind: "CLSE",
                bytes: Message::new(Command::Clse, n, remote(n), Bytes::new())
                    .encode(1024 * 1024, false)
                    .expect("encodes"),
            },
            Output::Result(
                id,
                Err(Error::NoAnswer(Duration::from_secs(3), "a command"))
            ),
        ]
    );
    assert_eq!(error(&out, id).kind(), ErrorKind::NoAnswer);
    assert!(core.machine.is_open());
}

#[test]
fn the_time_of_a_command_counts_from_the_request() {
    let mut core = Core::open();
    let limits = CommandLimits {
        time: Duration::from_secs(2),
        ..CommandLimits::default()
    };
    let (id, out) = core.request(Request::Command {
        command: "slow".into(),
        limits,
    });
    let n = sent(&out)[0].arg0;
    // The TV does not open the stream in time: nothing to close yet.
    let out = core.after(Duration::from_secs(2));
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::NoAnswer(Duration::from_secs(2), "a command"))
        )]
    );
    // Its late answer is closed.
    let out = accept(&mut core, n);
    assert_eq!(commands(&out), [Command::Clse]);
    assert_eq!(out.len(), 1);
}

#[test]
fn without_shell_v2_the_output_is_combined_and_has_no_exit_code() {
    let mut core = without_shell_v2();
    let (id, out) = core.request(Request::Command {
        command: "echo hello".into(),
        limits: CommandLimits::default(),
    });
    assert_eq!(the_body_of_the_open(&out), b"shell:echo hello\0");
    let n = sent(&out)[0].arg0;
    accept(&mut core, n);
    // Bytes that look like a packet are output as they are.
    let out = wrte(&mut core, n, b"\x01hello\r\n");
    assert_eq!(commands(&out), [Command::Okay]);
    let out = wrte(&mut core, n, b"error text\r\n");
    assert_eq!(commands(&out), [Command::Okay]);
    // The end of the command is the TV's close.
    let out = clse(&mut core, n);
    assert_eq!(
        out,
        [Output::Result(
            id,
            Ok(Reply::CommandOutput(CommandOutput {
                stdout: b"\x01hello\r\nerror text\r\n".to_vec(),
                stderr: Vec::new(),
                exit_code: None,
                cut: false,
                separated: false,
            }))
        )]
    );
}

#[test]
fn a_tv_that_closes_without_an_exit_code_gives_the_output_without_one() {
    let mut core = Core::open();
    let (id, n) = run(&mut core, "killed", CommandLimits::default());
    wrte(&mut core, n, &packet(STDOUT, b"so far"));
    let out = clse(&mut core, n);
    let output = output(&out, id);
    assert_eq!(
        (output.stdout.as_slice(), output.exit_code),
        (&b"so far"[..], None)
    );
    assert!(output.separated && !output.cut);
    assert!(sent(&out).is_empty());
}

#[test]
fn a_command_the_tv_refuses_is_refused_and_the_connection_stays() {
    let mut core = Core::open();
    let (id, out) = core.request(Request::Command {
        command: "x".into(),
        limits: CommandLimits::default(),
    });
    let n = sent(&out)[0].arg0;
    let out = core.tv(Command::Clse, 0, n, b"");
    assert_eq!(out, [Output::Result(id, Err(Error::StreamRefused))]);
    assert!(core.machine.is_open());
}

#[test]
fn a_command_longer_than_a_body_allows_is_refused_locally() {
    let mut core = Core::open_with(VERSION, 4096);
    // `shell,v2,raw:`, the command and the closing zero byte in 4096 bytes.
    let longest = "x".repeat(4096 - 13 - 1);
    let (id, out) = core.request(Request::Command {
        command: format!("{longest}x"),
        limits: CommandLimits::default(),
    });
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::BodyTooLong {
                len: 4097,
                limit: 4096
            })
        )]
    );
    assert_eq!(error(&out, id).kind(), ErrorKind::RefusedLocally);
    let (_, out) = core.request(Request::Command {
        command: longest,
        limits: CommandLimits::default(),
    });
    assert_eq!(sent(&out)[0].body.len(), 4096);
}

#[test]
fn the_caller_has_no_say_on_the_stream_of_a_short_command() {
    let mut core = Core::open();
    let (id, n) = run(&mut core, "cat", CommandLimits::default());
    wrte(&mut core, n, &packet(STDOUT, b"x"));
    // A close from the caller, a write or a data-taken for that number do nothing to it.
    let out = core.machine.handle(Input::DataTaken(guess(n)), core.now);
    assert!(out.is_empty(), "{out:?}");
    let (close, out) = core.request(Request::Close { stream: guess(n) });
    assert_eq!(out, [Output::Result(close, Ok(Reply::Closed))]);
    let (write, out) = core.request(Request::Write {
        stream: guess(n),
        data: Bytes::from_static(b"x"),
    });
    assert_eq!(out, [Output::Result(write, Err(Error::StreamClosed))]);
    let out = wrte(&mut core, n, &packet(EXIT, &[0]));
    assert_eq!(output(&out, id).exit_code, Some(0));
}

/// The id of the stream with the client's number `n`, from a raw stream the TV opens: the only
/// way to come to a [`StreamId`] outside the crate.
fn guess(n: u32) -> StreamId {
    let mut core = Core::open();
    for _ in 1..n {
        let (_, out) = core.request_open("x:");
        let m = sent(&out)[0].arg0;
        core.tv(Command::Clse, 0, m, b"");
    }
    let stream = core.stream();
    assert_eq!(stream.number(), n);
    stream
}

#[test]
fn an_exit_packet_without_its_code_ends_the_connection() {
    let mut core = Core::open();
    let (id, n) = run(&mut core, "x", CommandLimits::default());
    let out = wrte(&mut core, n, &packet(EXIT, b""));
    let reason = Error::Protocol(ProtocolError::EmptyExit { stream: n });
    assert_eq!(closed(&out), &reason);
    assert_eq!(result(&out, id), Some(&Err(reason)));
}

// --- A long-running command (task 3.7) ---

#[test]
fn lines_from_a_running_command_come_as_they_arrive() {
    let mut core = Core::open();
    let (id, out) = core.request(Request::StartCommand {
        command: "logcat -v brief".into(),
    });
    assert_eq!(
        the_body_of_the_open(&out),
        b"shell,v2,raw:logcat -v brief\0"
    );
    assert_eq!(out.len(), 1);
    let n = sent(&out)[0].arg0;
    let out = accept(&mut core, n);
    let stream = match &out[..] {
        [
            Output::Result(
                rid,
                Ok(Reply::CommandStarted {
                    stream,
                    separated: true,
                }),
            ),
        ] if *rid == id => *stream,
        other => panic!("not started: {other:?}"),
    };
    for line in [&b"line 1\n"[..], b"line 2\n"] {
        let out = wrte(&mut core, n, &packet(STDOUT, line));
        assert_eq!(
            out,
            [Output::Event(Event::Output {
                stream,
                channel: Channel::Stdout,
                data: Bytes::copy_from_slice(line),
            })]
        );
        // The TV waits for the caller.
        assert!(core.after(Duration::from_secs(1)).is_empty());
        let out = core.machine.handle(Input::DataTaken(stream), core.now);
        assert_eq!(
            sent(&out),
            [Message::new(Command::Okay, n, remote(n), Bytes::new())]
        );
    }
}

#[test]
fn the_output_of_one_body_is_taken_once() {
    let mut core = Core::open();
    let (stream, _) = start(&mut core, "x");
    let n = stream.number();
    let out = wrte(
        &mut core,
        n,
        &packets(&[(STDOUT, b"out"), (STDERR, b"err"), (STDOUT, b"more")]),
    );
    assert_eq!(
        events(&out),
        [
            &Event::Output {
                stream,
                channel: Channel::Stdout,
                data: Bytes::from_static(b"out")
            },
            &Event::Output {
                stream,
                channel: Channel::Stderr,
                data: Bytes::from_static(b"err")
            },
            &Event::Output {
                stream,
                channel: Channel::Stdout,
                data: Bytes::from_static(b"more")
            },
        ]
    );
    assert!(sent(&out).is_empty());
    assert_eq!(commands(&core.taken(stream)), [Command::Okay]);
    assert!(core.taken(stream).is_empty());
}

#[test]
fn input_to_a_running_command_and_its_close() {
    let mut core = Core::open_with(VERSION, 4096);
    let (stream, separated) = start(&mut core, "cat");
    assert!(separated);
    let n = stream.number();
    let (write, out) = core.write(stream, &b"hello\n"[..]);
    assert_eq!(
        sent(&out),
        [Message::new(
            Command::Wrte,
            n,
            remote(n),
            packet(0, b"hello\n")
        )]
    );
    // Standard input larger than a body is cut into packets that fit.
    let big = vec![7u8; 5000];
    let (big_write, _) = core.write(stream, big.clone());
    let (close, out) = core.request(Request::CloseInput { stream });
    assert!(out.is_empty(), "behind the writes: {out:?}");
    let out = okay(&mut core, n);
    assert_eq!(result(&out, write), Some(&Ok(Reply::Written)));
    let mut bytes = sent(&out)[0].body.to_vec();
    let out = okay(&mut core, n);
    bytes.extend_from_slice(&sent(&out)[0].body);
    let out = okay(&mut core, n);
    assert_eq!(result(&out, big_write), Some(&Ok(Reply::Written)));
    assert_eq!(
        sent(&out),
        [Message::new(Command::Wrte, n, remote(n), packet(4, b""))]
    );
    assert_eq!(bytes, packets(&[(0, &big[..4091]), (0, &big[4091..])]));
    let out = okay(&mut core, n);
    assert_eq!(out, [Output::Result(close, Ok(Reply::Written))]);
}

#[test]
fn the_end_of_a_running_command_with_its_exit_code() {
    let mut core = Core::open();
    let (stream, _) = start(&mut core, "x");
    let n = stream.number();
    // An exit without output is acknowledged by the core.
    let out = wrte(&mut core, n, &packet(EXIT, &[2]));
    assert_eq!(out[0], Output::Event(Event::Exit { stream, code: 2 }));
    assert_eq!(commands(&out), [Command::Okay]);
    let (write, _) = core.write(stream, &b"late"[..]);
    let out = clse(&mut core, n);
    assert_eq!(
        out,
        [
            Output::Result(write, Err(Error::StreamClosed)),
            Output::Event(Event::Closed {
                stream,
                error: None
            })
        ]
    );
}

#[test]
fn output_and_exit_in_one_body_wait_for_the_caller() {
    let mut core = Core::open();
    let (stream, _) = start(&mut core, "x");
    let out = wrte(
        &mut core,
        stream.number(),
        &packets(&[(STDOUT, b"bye\n"), (EXIT, &[0])]),
    );
    assert_eq!(events(&out).len(), 2);
    assert_eq!(out[1], Output::Event(Event::Exit { stream, code: 0 }));
    assert!(sent(&out).is_empty());
    assert_eq!(commands(&core.taken(stream)), [Command::Okay]);
}

#[test]
fn the_caller_closes_a_running_command() {
    let mut core = Core::open();
    let (stream, _) = start(&mut core, "logcat");
    let n = stream.number();
    let (id, out) = core.request(Request::Close { stream });
    assert_eq!(
        sent(&out),
        [Message::new(Command::Clse, n, remote(n), Bytes::new())]
    );
    assert_eq!(result(&out, id), Some(&Ok(Reply::Closed)));
    // No event for it; the TV's data on its way gets a close.
    let out = wrte(&mut core, n, &packet(STDOUT, b"x"));
    assert_eq!(commands(&out), [Command::Clse]);
    assert!(events(&out).is_empty());
}

#[test]
fn a_caller_that_stops_reading_stops_its_command_only() {
    let mut core = Core::open();
    let (stopped, _) = start(&mut core, "logcat");
    let (other, _) = start(&mut core, "top");
    wrte(&mut core, stopped.number(), &packet(STDOUT, b"not read"));
    for _ in 0..3 {
        let out = wrte(&mut core, other.number(), &packet(STDOUT, b"read"));
        assert_eq!(events(&out).len(), 1);
        assert_eq!(commands(&core.taken(other)), [Command::Okay]);
    }
    // A short command next to them returns its result.
    let (id, n) = run(&mut core, "echo hi", CommandLimits::default());
    let out = wrte(&mut core, n, &packets(&[(STDOUT, b"hi\n"), (EXIT, &[0])]));
    assert_eq!(output(&out, id).stdout, b"hi\n");
}

#[test]
fn without_shell_v2_a_running_command_is_a_raw_stream() {
    let mut core = without_shell_v2();
    let (id, out) = core.request(Request::StartCommand {
        command: "logcat".into(),
    });
    assert_eq!(the_body_of_the_open(&out), b"shell:logcat\0");
    let n = sent(&out)[0].arg0;
    let out = accept(&mut core, n);
    let Some(Ok(Reply::CommandStarted {
        stream,
        separated: false,
    })) = result(&out, id)
    else {
        panic!("not started: {out:?}");
    };
    let stream = *stream;
    let out = wrte(&mut core, n, b"\x02text\r\n");
    assert_eq!(
        out,
        [Output::Event(Event::Output {
            stream,
            channel: Channel::Stdout,
            data: Bytes::from_static(b"\x02text\r\n"),
        })]
    );
    // Input goes as it is; it cannot be closed.
    let (_, out) = core.write(stream, &b"q\n"[..]);
    assert_eq!(
        sent(&out),
        [Message::new(Command::Wrte, n, remote(n), &b"q\n"[..])]
    );
    let (close, out) = core.request(Request::CloseInput { stream });
    assert_eq!(
        out,
        [Output::Result(
            close,
            Err(Error::NotSupported(
                "closing standard input on a TV without shell_v2"
            ))
        )]
    );
    assert_eq!(error(&out, close).kind(), ErrorKind::RefusedLocally);
}

#[test]
fn running_and_starting_commands_end_with_the_connection() {
    let mut core = Core::open();
    let (running, _) = start(&mut core, "logcat");
    let (starting, _) = core.request(Request::StartCommand {
        command: "top".into(),
    });
    let (short, _) = core.request(Request::Command {
        command: "ls".into(),
        limits: CommandLimits::default(),
    });
    let ended = Input::ConnectionEnded(Error::ConnectionClosed);
    let out = core.machine.handle(ended, core.now);
    let lost = Error::Lost(Box::new(Error::ConnectionClosed));
    assert_eq!(
        out,
        [
            Output::Event(Event::Closed {
                stream: running,
                error: Some(lost.clone())
            }),
            Output::Result(starting, Err(lost.clone())),
            Output::Result(short, Err(lost.clone())),
            Output::Close(lost),
        ]
    );
}

// --- Writing a file (task 3.8) ---

/// The stdin packets of the bodies the client wrote: the data, and whether it ended with the
/// close of standard input.
fn stdin_of(bodies: &[u8]) -> (Vec<u8>, bool) {
    let (mut data, mut closed, mut rest) = (Vec::new(), false, bodies);
    while !rest.is_empty() {
        assert!(!closed, "nothing after the close");
        let len = u32::from_le_bytes(rest[1..5].try_into().expect("a header")) as usize;
        match rest[0] {
            0 => data.extend_from_slice(&rest[5..5 + len]),
            4 => closed = true,
            kind => panic!("a packet of kind {kind}"),
        }
        rest = &rest[5 + len..];
    }
    (data, closed)
}

#[test]
fn a_file_is_written() {
    let mut core = Core::open_with(VERSION, 4096);
    let content: Vec<u8> = (0..6000u32).map(|i| (i * 7 % 256) as u8).collect();
    let path = "/data/local/tmp/helper.dex";
    let (id, out) = core.request(Request::WriteFile {
        path: path.into(),
        mode: 0o644,
        content: Bytes::from(content.clone()),
    });
    let mut destination = format!("shell,v2,raw:{}", command_line(path, 0o644, 6000)).into_bytes();
    destination.push(0);
    assert_eq!(the_body_of_the_open(&out), destination);
    let n = sent(&out)[0].arg0;
    // When the TV opened the stream, the content goes to standard input, then its close.
    let out = accept(&mut core, n);
    let mut bodies = sent(&out)[0].body.to_vec();
    assert_eq!(bodies.len(), 4096);
    let out = okay(&mut core, n);
    bodies.extend_from_slice(&sent(&out)[0].body);
    assert!(okay(&mut core, n).is_empty(), "the core waits for the exit");
    assert_eq!(stdin_of(&bodies), (content, true));
    // Exit code 0 is the confirmation.
    let out = wrte(&mut core, n, &packet(EXIT, &[0]));
    assert_eq!(result(&out, id), Some(&Ok(Reply::FileWritten)));
    assert_eq!(commands(&out), [Command::Clse]);
}

#[test]
fn a_file_the_tv_does_not_confirm_is_not_written() {
    let mut core = Core::open();
    let (id, out) = core.request(Request::WriteFile {
        path: "/system/x".into(),
        mode: 0o755,
        content: Bytes::from_static(b"#!/bin/sh\n"),
    });
    let n = sent(&out)[0].arg0;
    accept(&mut core, n);
    okay(&mut core, n);
    // Error text is read and not kept.
    let out = wrte(
        &mut core,
        n,
        &packet(STDERR, b"/system/x.tmp: Read-only file system\n"),
    );
    assert_eq!(out.len(), 1);
    assert_eq!(commands(&out), [Command::Okay]);
    let out = wrte(&mut core, n, &packet(EXIT, &[1]));
    let error = error(&out, id);
    assert_eq!(error, &Error::FileNotWritten { exit_code: Some(1) });
    assert_eq!(error.kind(), ErrorKind::Refused);
    // Without an exit code.
    let (id, out) = core.request(Request::WriteFile {
        path: "/data/local/tmp/x".into(),
        mode: 0o644,
        content: Bytes::from_static(b"x"),
    });
    let n = sent(&out)[0].arg0;
    accept(&mut core, n);
    let out = clse(&mut core, n);
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::FileNotWritten { exit_code: None })
        )]
    );
}

#[test]
fn a_file_is_refused_before_anything_is_sent() {
    let mut core = Core::open();
    let cases = [
        (
            "/tmp/a b",
            0o644,
            1,
            Error::InvalidRequest("a path other than letters, digits, '.', '_', '-' and '/'"),
        ),
        (
            "/tmp/$(reboot)",
            0o644,
            1,
            Error::InvalidRequest("a path other than letters, digits, '.', '_', '-' and '/'"),
        ),
        (
            "/tmp/x",
            0o644,
            FILE_MAX + 1,
            Error::InvalidRequest("a file over 1 MiB"),
        ),
        (
            "/tmp/x",
            0o20000,
            1,
            Error::InvalidRequest("permission bits over 0o7777"),
        ),
    ];
    for (path, mode, size, expected) in cases {
        let (id, out) = core.request(Request::WriteFile {
            path: path.into(),
            mode,
            content: Bytes::from(vec![0u8; size]),
        });
        assert_eq!(out, [Output::Result(id, Err(expected))], "{path}");
        assert_eq!(error(&out, id).kind(), ErrorKind::RefusedLocally);
    }
    // The largest file is taken.
    let (_, out) = core.request(Request::WriteFile {
        path: "/tmp/x".into(),
        mode: 0o644,
        content: Bytes::from(vec![0u8; FILE_MAX]),
    });
    assert_eq!(commands(&out), [Command::Open]);
}

#[test]
fn a_file_is_not_supported_without_shell_v2() {
    let mut core = without_shell_v2();
    let (id, out) = core.request(Request::WriteFile {
        path: "/data/local/tmp/x".into(),
        mode: 0o644,
        content: Bytes::from_static(b"x"),
    });
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::NotSupported(
                "writing a file on a TV without shell_v2"
            ))
        )]
    );
}

#[test]
fn a_file_that_is_not_confirmed_in_30_seconds_gets_no_answer() {
    let mut core = Core::open();
    assert_eq!(FILE_TIME, Duration::from_secs(30));
    let (id, out) = core.request(Request::WriteFile {
        path: "/data/local/tmp/x".into(),
        mode: 0o644,
        content: Bytes::from_static(b"x"),
    });
    let n = sent(&out)[0].arg0;
    accept(&mut core, n);
    okay(&mut core, n);
    // The TV answers the round trips, so the connection stays.
    let mut waited = Duration::ZERO;
    let out = loop {
        let out = core.after(ROUND_TRIP_AFTER);
        waited += ROUND_TRIP_AFTER;
        if let Some(open) = sent(&out).iter().find(|m| m.body.starts_with(b"ping:")) {
            let m = open.arg0;
            core.tv(Command::Clse, 0, m, b"");
        }
        if waited >= FILE_TIME {
            break out;
        }
    };
    assert_eq!(
        result(&out, id),
        Some(&Err(Error::NoAnswer(FILE_TIME, "writing a file")))
    );
    assert_eq!(sent(&out)[0].command, Command::Clse);
    assert!(core.machine.is_open());
}

#[test]
fn a_file_write_ends_with_the_connection() {
    let mut core = Core::open_with(VERSION, 4096);
    let (id, out) = core.request(Request::WriteFile {
        path: "/data/local/tmp/x".into(),
        mode: 0o644,
        content: Bytes::from(vec![1u8; 6000]),
    });
    let n = sent(&out)[0].arg0;
    accept(&mut core, n);
    let out = core
        .machine
        .handle(Input::ConnectionEnded(Error::ConnectionClosed), core.now);
    let lost = Error::Lost(Box::new(Error::ConnectionClosed));
    // The request fails once; the core's own write is not reported.
    assert_eq!(
        out,
        [Output::Result(id, Err(lost.clone())), Output::Close(lost)]
    );
}

// --- Liveness (task 3.9) ---

/// The client's number of the round trip in `out`, if one was sent.
fn round_trip(out: &[Output]) -> Option<u32> {
    sent(out)
        .iter()
        .find(|m| m.command == Command::Open && m.body[..] == b"ping:\0"[..])
        .map(|m| m.arg0)
}

#[test]
fn a_round_trip_follows_10_seconds_of_silence() {
    let mut core = Core::open();
    assert_eq!(ROUND_TRIP_AFTER, Duration::from_secs(10));
    assert!(core.after(ROUND_TRIP_AFTER - MS).is_empty());
    let out = core.after(MS);
    assert_eq!(
        sent(&out),
        [Message::new(Command::Open, 1, 0, &b"ping:\0"[..])]
    );
    assert_eq!(out.len(), 1);
    // The TV has no such service: its close is the answer, with the time it took.
    core.now += Duration::from_millis(40);
    let out = core.tv(Command::Clse, 0, 1, b"");
    assert_eq!(
        out,
        [Output::Event(Event::RoundTrip(Duration::from_millis(40)))]
    );
    // The next one 10 s after the answer.
    assert_eq!(core.machine.deadline(), Some(core.now + ROUND_TRIP_AFTER));
}

#[test]
fn a_tv_that_opens_the_round_trip_answers_too() {
    let mut core = Core::open();
    let n = round_trip(&core.after(ROUND_TRIP_AFTER)).expect("a round trip");
    core.now += Duration::from_millis(5);
    let out = accept(&mut core, n);
    // Closed at once, and its time told.
    assert_eq!(
        out,
        [
            Output::Send {
                kind: "CLSE",
                bytes: Message::new(Command::Clse, n, remote(n), Bytes::new())
                    .encode(1024 * 1024, false)
                    .expect("encodes"),
            },
            Output::Event(Event::RoundTrip(Duration::from_millis(5))),
        ]
    );
    assert!(clse(&mut core, n).is_empty());
}

#[test]
fn the_tv_goes_away_without_closing() {
    let mut core = Core::open();
    let (stream, _) = start(&mut core, "logcat");
    assert_eq!(IDLE_LIMIT, Duration::from_secs(25));
    assert!(round_trip(&core.after(ROUND_TRIP_AFTER)).is_some());
    // The round trip is not answered: given up with the opening of streams, and sent again.
    assert!(round_trip(&core.after(OPEN_TIMEOUT)).is_some());
    assert_eq!(
        core.machine.deadline(),
        Some(core.now + Duration::from_secs(5))
    );
    assert!(core.after(Duration::from_secs(5) - MS).is_empty());
    let out = core.after(MS);
    let reason = Error::Idle(IDLE_LIMIT);
    assert_eq!(
        out,
        [
            Output::Event(Event::Closed {
                stream,
                error: Some(reason.clone())
            }),
            Output::Close(reason.clone()),
        ]
    );
    assert_eq!(reason.kind(), ErrorKind::Lost);
}

#[test]
fn a_quiet_tv_that_answers_stays_connected() {
    let mut core = Core::open();
    // Ten minutes without a command.
    for _ in 0..60 {
        let out = core.after(ROUND_TRIP_AFTER);
        let n = round_trip(&out).expect("a round trip");
        core.now += Duration::from_millis(30);
        let out = core.tv(Command::Clse, 0, n, b"");
        assert_eq!(
            out,
            [Output::Event(Event::RoundTrip(Duration::from_millis(30)))]
        );
    }
    assert!(core.machine.is_open());
}

#[test]
fn bytes_on_any_stream_postpone_the_round_trip() {
    let mut core = Core::open();
    let (stream, _) = start(&mut core, "logcat");
    core.after(Duration::from_secs(8));
    wrte(&mut core, stream.number(), &packet(STDOUT, b"line"));
    core.taken(stream);
    assert!(core.after(Duration::from_secs(9)).is_empty());
    assert!(round_trip(&core.after(Duration::from_secs(1))).is_some());
}

#[test]
fn the_round_trip_has_a_slot_of_its_own() {
    let mut core = Core::open();
    assert_eq!(MAX_STREAMS, 8);
    let streams: Vec<StreamId> = (0..MAX_STREAMS).map(|_| start(&mut core, "x").0).collect();
    // Eight quiet commands: the TV is still asked.
    let out = core.after(ROUND_TRIP_AFTER);
    let n = round_trip(&out).expect("a round trip");
    assert_eq!(n, 9);
    // A ninth stream of the caller is busy, the round trip or not.
    let (id, out) = core.request_open("shell:x");
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::Busy("the most streams of a connection are open"))
        )]
    );
    // With a place free, the round trip does not take it.
    core.request(Request::Close { stream: streams[0] });
    let (_, out) = core.request_open("shell:x");
    assert_eq!(commands(&out), [Command::Open]);
}

#[test]
fn the_caller_has_no_say_on_the_round_trip() {
    let mut core = Core::open();
    let n = round_trip(&core.after(ROUND_TRIP_AFTER)).expect("a round trip");
    let stream = guess(n);
    let (close, out) = core.request(Request::Close { stream });
    assert_eq!(out, [Output::Result(close, Ok(Reply::Closed))]);
    let (write, out) = core.write(stream, &b"x"[..]);
    assert_eq!(out, [Output::Result(write, Err(Error::StreamClosed))]);
    // It is still awaited.
    let out = core.tv(Command::Clse, 0, n, b"");
    assert!(matches!(out[..], [Output::Event(Event::RoundTrip(_))]));
}

// --- Nothing secret in a debug print (design D11) ---

#[test]
fn the_debug_output_shows_no_command_input_output_or_file_content() {
    let requests = [
        Request::Command {
            command: "cat /sdcard/private-file".into(),
            limits: CommandLimits::default(),
        },
        Request::StartCommand {
            command: "am start -d private-uri".into(),
        },
        Request::WriteFile {
            path: "/data/local/tmp/x".into(),
            mode: 0o644,
            content: Bytes::from_static(b"private-content"),
        },
    ];
    let text = format!("{requests:?}");
    assert!(!text.contains("private"), "{text}");
    assert!(
        text.contains("\"cat\"") && text.contains("\"am\""),
        "{text}"
    );
    assert!(
        text.contains("15 bytes") && text.contains("0o644"),
        "{text}"
    );
    let mut core = Core::open();
    let (stream, _) = start(&mut core, "x");
    let out = wrte(
        &mut core,
        stream.number(),
        &packet(STDOUT, b"private-output"),
    );
    let (id, n) = run(&mut core, "x", CommandLimits::default());
    let mut out2 = wrte(
        &mut core,
        n,
        &packets(&[
            (STDOUT, b"private-out"),
            (STDERR, b"private-err"),
            (EXIT, &[0]),
        ]),
    );
    assert!(result(&out2, id).is_some());
    out2.extend(out);
    let text = format!("{out2:?} {:?}", core.machine);
    assert!(!text.contains("private"), "{text}");
    assert!(
        text.contains("14 bytes") && text.contains("11 bytes"),
        "{text}"
    );
}

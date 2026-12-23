//! The core of a connection without I/O (tasks 3.1 to 3.4 of the change adb-protocol): inputs,
//! outputs and time passed in. Commands, files and liveness are in `commands_core.rs`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::{Duration, Instant};

use adb_client::core::connection::{
    ANSWER_TIMEOUT, AdbMachine, Event, Input, KEY_OFFER_REPEATS, MAX_OFFER_WAIT, Options, Output,
    Reply, Request,
};
use adb_client::core::liveness::{IDLE_LIMIT, ROUND_TRIP_AFTER};
use adb_client::core::message::{
    AUTH_PUBLIC_KEY, AUTH_SIGNATURE, AUTH_TOKEN, MAX_BODY, VERSION, VERSION_WITH_CHECKSUM, checksum,
};
use adb_client::core::stream::{MAX_STREAMS, OPEN_TIMEOUT, STREAM_HELD_MAX, STREAM_QUEUE_MAX};
use adb_client::{
    Authorisation, Command, Error, ErrorKind, KeyError, KeyOffer, Message, ProtocolError, StreamId,
};
use bytes::Bytes;

mod common;
use common::*;

// --- Connecting (task 3.2) ---

#[test]
fn the_first_input_sends_the_connection_message() {
    let (core, out) = Core::new(Options::default());
    let messages = sent(&out);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(
        messages,
        [Message::new(
            Command::Cnxn,
            0x0100_0001,
            256 * 1024,
            &b"host::features=shell_v2,cmd"[..]
        )]
    );
    // The TV's version is not known yet: the body carries its checksum.
    assert_eq!(checksums(&out), [checksum(b"host::features=shell_v2,cmd")]);
    assert_eq!(core.machine.deadline(), Some(core.now + ANSWER_TIMEOUT));
    assert!(!core.machine.is_open());
}

#[test]
fn a_new_machine_wants_its_first_tick_at_once() {
    let now = Instant::now();
    let machine = AdbMachine::new(Options::default(), now);
    assert_eq!(machine.deadline(), Some(now));
    assert_eq!(machine.last_received(), now);
}

#[test]
fn a_tv_without_authorisation_is_open_after_its_connection_message() {
    let (mut core, _) = Core::new(Options::default());
    let out = core.tv(Command::Cnxn, VERSION, 1024 * 1024, DEVICE);
    let info = ready(&out);
    assert_eq!(info.version, VERSION);
    assert_eq!(info.max_body, MAX_BODY);
    assert_eq!(info.authorisation, Authorisation::NotAsked);
    assert_eq!(info.description.model.as_deref(), Some("Chromecast"));
    assert_eq!(info.description.product_name.as_deref(), Some("sabrina"));
    assert!(info.description.has_feature("shell_v2"));
    assert_eq!(core.machine.info(), Some(info));
    assert!(core.machine.is_open());
    // On an open connection without streams only liveness waits: the round trip after silence.
    assert_eq!(
        core.machine.deadline(),
        Some(core.now + Duration::from_secs(10))
    );
}

#[test]
fn the_connection_message_of_the_tv_is_taken_in_pieces() {
    let (mut core, _) = Core::new(Options::default());
    let bytes = Message::new(Command::Cnxn, VERSION, 4096, DEVICE)
        .encode(MAX_BODY, false)
        .expect("encodes");
    let (last, first) = bytes.split_last().expect("not empty");
    for byte in first {
        assert!(core.receive(&[*byte]).is_empty());
    }
    let out = core.receive(&[*last]);
    assert_eq!(ready(&out).max_body, 4096);
}

#[test]
fn a_known_key_is_authorised_by_its_signature() {
    let (mut core, _) = Core::new(offer());
    let out = core.token(TOKEN);
    // The token goes to the layer to be signed; nothing is sent meanwhile.
    assert_eq!(out, [Output::Sign(TOKEN)]);
    let out = core.sign(&out);
    let expected = key().sign_token(&TOKEN).expect("signs");
    assert_eq!(
        sent(&out),
        [Message::new(Command::Auth, AUTH_SIGNATURE, 0, expected)]
    );
    assert_eq!(out.len(), 1, "{out:?}");
    assert_ne!(
        checksums(&out),
        [0],
        "a checksum until the version is known"
    );
    assert_eq!(core.machine.deadline(), Some(core.now + ANSWER_TIMEOUT));
    // The TV knows the key: open, and the public key was never sent.
    let out = core.tv(Command::Cnxn, VERSION, 1024 * 1024, DEVICE);
    assert_eq!(ready(&out).authorisation, Authorisation::KnownKey);
}

#[test]
fn a_rejected_signature_without_the_offer_ends_as_not_authorised() {
    let mut core = Core::signature_sent(Options::default());
    let out = core.token(OTHER_TOKEN);
    // No public key, no second signature: nothing appears on the TV.
    assert_eq!(out, [Output::Close(Error::NotAuthorised)]);
    assert_eq!(closed(&out).kind(), ErrorKind::NotAuthorised);
    assert!(core.machine.has_ended());
    assert_eq!(core.machine.deadline(), None);
}

#[test]
fn a_rejected_signature_with_the_offer_sends_the_public_key() {
    let mut core = Core::signature_sent(offer());
    let out = core.token(OTHER_TOKEN);
    let mut body = key().public_form(NAME).expect("a public form").into_bytes();
    assert!(body.ends_with(b" remote@test"));
    body.push(0);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(
        sent(&out),
        [Message::new(Command::Auth, AUTH_PUBLIC_KEY, 0, body)]
    );
    assert_ne!(checksums(&out), [0]);
    assert_eq!(core.machine.deadline(), Some(core.now + WAIT));
    // The user allows the key on the TV, after a while.
    assert!(core.after(Duration::from_secs(30)).is_empty());
    let out = core.tv(Command::Cnxn, VERSION, 1024 * 1024, DEVICE);
    assert_eq!(ready(&out).authorisation, Authorisation::KeyConfirmed);
}

#[test]
fn a_dialog_that_is_not_answered_ends_as_not_confirmed() {
    let mut core = Core::signature_sent(offer());
    core.after(Duration::from_secs(3));
    core.token(OTHER_TOKEN);
    // The wait is the caller's, counted from the offer, and longer than the other limits.
    assert!(core.after(WAIT - MS).is_empty());
    let out = core.after(MS);
    assert_eq!(out, [Output::Close(Error::NotConfirmed(WAIT))]);
    assert_eq!(closed(&out).kind(), ErrorKind::NotConfirmed);
}

/// The daemon of Android 5 to 10 sends a new token when the part of the TV that shows the dialog
/// connects to it after the key was offered (`adbd_auth.cpp`: `needs_retry`,
/// `send_auth_request`); it shows the dialog for the answer to that token.
#[test]
fn a_further_token_while_the_dialog_is_awaited_is_answered_with_the_public_key_again() {
    let mut core = Core::signature_sent(offer());
    let first = core.token(OTHER_TOKEN);
    let offered = sent(&first);
    assert_eq!(offered[0].arg0, AUTH_PUBLIC_KEY);
    let deadline = core.machine.deadline();
    core.after(Duration::from_secs(5));
    // The public key again, as it was; never a second signature, and the wait goes on unchanged.
    let out = core.token(TOKEN);
    assert_eq!(sent(&out), offered);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(core.machine.deadline(), deadline);
    // The user allows the key in the dialog that shows now.
    core.after(Duration::from_secs(10));
    let out = core.tv(Command::Cnxn, VERSION, 1024 * 1024, DEVICE);
    assert_eq!(ready(&out).authorisation, Authorisation::KeyConfirmed);
}

#[test]
fn the_public_key_is_sent_again_3_times_at_most() {
    let mut core = Core::signature_sent(offer());
    core.token(OTHER_TOKEN);
    let deadline = core.machine.deadline();
    assert_eq!(KEY_OFFER_REPEATS, 3);
    for _ in 0..KEY_OFFER_REPEATS {
        core.after(Duration::from_secs(1));
        let out = core.token(TOKEN);
        assert_eq!(sent(&out)[0].arg0, AUTH_PUBLIC_KEY, "{out:?}");
    }
    // A TV that keeps asking is not answered any more; the attempt ends with the offer's wait.
    assert!(core.token(TOKEN).is_empty());
    assert!(core.token(OTHER_TOKEN).is_empty());
    assert!(!core.machine.has_ended());
    assert_eq!(core.machine.deadline(), deadline);
    let out = core.after(WAIT - Duration::from_secs(3));
    assert_eq!(out, [Output::Close(Error::NotConfirmed(WAIT))]);
}

#[test]
fn the_wait_for_the_dialog_is_at_most_an_hour() {
    assert_eq!(MAX_OFFER_WAIT, Duration::from_secs(3600));
    for wait in [MAX_OFFER_WAIT + Duration::from_nanos(1), Duration::MAX] {
        let refused = KeyOffer::new(&key(), NAME, wait);
        assert_eq!(
            refused,
            Err(Error::InvalidRequest("a wait for the dialog over 1 h"))
        );
        assert_eq!(
            refused.expect_err("refused").kind(),
            ErrorKind::RefusedLocally
        );
    }
    // The longest wait is taken, and its deadline can be calculated.
    let offer = KeyOffer::new(&key(), NAME, MAX_OFFER_WAIT).expect("the longest wait");
    let mut core = Core::signature_sent(Options { offer: Some(offer) });
    core.token(OTHER_TOKEN);
    assert_eq!(core.machine.deadline(), Some(core.now + MAX_OFFER_WAIT));
    assert!(core.after(MAX_OFFER_WAIT - MS).is_empty());
    let out = core.after(MS);
    assert_eq!(out, [Output::Close(Error::NotConfirmed(MAX_OFFER_WAIT))]);
}

#[test]
fn a_token_is_signed_once_on_a_connection() {
    for options in [Options::default(), offer()] {
        let (mut core, _) = Core::new(options);
        let mut all = core.token(TOKEN);
        all.extend(core.sign(&all.clone()));
        all.extend(core.token(OTHER_TOKEN));
        all.extend(core.token(TOKEN));
        let asked = all.iter().filter(|o| matches!(o, Output::Sign(_))).count();
        let signatures = sent(&all)
            .iter()
            .filter(|m| m.command == Command::Auth && m.arg0 == AUTH_SIGNATURE)
            .count();
        assert_eq!((asked, signatures), (1, 1), "{all:?}");
    }
}

#[test]
fn a_signature_nobody_asked_for_is_ignored() {
    let signature = || Input::Signature(Ok(vec![1; 256]));
    // Before a token, after the signature was sent, and on an open connection.
    let (mut core, _) = Core::new(Options::default());
    assert!(core.machine.handle(signature(), core.now).is_empty());
    let mut core = Core::signature_sent(Options::default());
    assert!(core.machine.handle(signature(), core.now).is_empty());
    let mut core = Core::open();
    assert!(core.machine.handle(signature(), core.now).is_empty());
    assert!(core.machine.is_open());
}

#[test]
fn a_signature_that_cannot_be_made_ends_the_attempt() {
    let (mut core, _) = Core::new(Options::default());
    core.token(TOKEN);
    let failed = Input::Signature(Err(Error::Key(KeyError::Signing)));
    let out = core.machine.handle(failed, core.now);
    // The key's error has the kind of a request; the end carries it as a failed connection.
    let reason = Error::AttemptFailed(Box::new(Error::Key(KeyError::Signing)));
    assert_eq!(out, [Output::Close(reason)]);
    assert_eq!(closed(&out).kind(), ErrorKind::ConnectionFailed);
}

#[test]
fn a_signature_the_tv_cannot_take_ends_the_attempt_and_is_not_sent() {
    let (mut core, _) = Core::new(Options::default());
    core.token(TOKEN);
    // More than the 4096 bytes every TV takes before it announced its largest body.
    let long = Input::Signature(Ok(vec![1; 4097]));
    let out = core.machine.handle(long, core.now);
    let cause = Error::BodyTooLong {
        len: 4097,
        limit: 4096,
    };
    assert_eq!(cause.kind(), ErrorKind::RefusedLocally);
    assert_eq!(out, [Output::Close(Error::AttemptFailed(Box::new(cause)))]);
    assert_eq!(closed(&out).kind(), ErrorKind::ConnectionFailed);
}

/// The kinds a connection or an attempt ends with are those of design D10, whatever ends it.
#[test]
fn every_end_has_a_kind_of_an_end() {
    let ends: Vec<(Vec<Output>, ErrorKind)> = vec![
        (
            Core::new(Options::default()).0.after(ANSWER_TIMEOUT),
            ErrorKind::ConnectionFailed,
        ),
        (
            Core::signature_sent(Options::default()).token(OTHER_TOKEN),
            ErrorKind::NotAuthorised,
        ),
        (
            {
                let mut core = Core::signature_sent(offer());
                core.token(OTHER_TOKEN);
                core.after(WAIT)
            },
            ErrorKind::NotConfirmed,
        ),
        (
            Core::new(Options::default())
                .0
                .tv(Command::Stls, VERSION, 0, b""),
            ErrorKind::TlsRequired,
        ),
        (Core::open().after(IDLE_LIMIT), ErrorKind::Lost),
        (
            Core::open().tv(Command::Cnxn, VERSION, 4096, DEVICE),
            ErrorKind::Protocol,
        ),
        (
            {
                let mut core = Core::open();
                core.machine.handle(Input::Shutdown, core.now)
            },
            ErrorKind::Closed,
        ),
        // Errors of the layer that have the kind of a request, or of an open connection.
        (
            {
                let (mut core, _) = Core::new(Options::default());
                core.token(TOKEN);
                let failed = Input::Signature(Err(Error::Busy("no thread to sign on")));
                core.machine.handle(failed, core.now)
            },
            ErrorKind::ConnectionFailed,
        ),
        (
            {
                let (mut core, _) = Core::new(Options::default());
                let stalled = Error::WriteStalled(Duration::from_secs(10));
                assert_eq!(stalled.kind(), ErrorKind::Lost);
                core.machine
                    .handle(Input::ConnectionEnded(stalled), core.now)
            },
            ErrorKind::ConnectionFailed,
        ),
        (
            {
                let mut core = Core::open();
                let ended = Input::ConnectionEnded(Error::InvalidRequest("x"));
                core.machine.handle(ended, core.now)
            },
            ErrorKind::Lost,
        ),
    ];
    for (out, kind) in ends {
        let reason = closed(&out);
        assert_eq!(reason.kind(), kind, "{reason:?}");
        assert!(reason.kind().ends_connection(), "{reason:?}");
    }
}

#[test]
fn an_error_of_the_layer_before_the_connection_is_open_is_carried_by_a_failed_attempt() {
    let (mut core, _) = Core::new(Options::default());
    let stalled = Error::WriteStalled(Duration::from_secs(10));
    let ended = Input::ConnectionEnded(stalled.clone());
    let out = core.machine.handle(ended, core.now);
    assert_eq!(
        out,
        [Output::Close(Error::AttemptFailed(Box::new(stalled)))]
    );
}

#[test]
fn a_token_that_is_not_20_bytes_is_not_signed() {
    for len in [0, 19, 21, 256] {
        let (mut core, _) = Core::new(Options::default());
        let out = core.tv(Command::Auth, AUTH_TOKEN, 0, &vec![7; len]);
        assert_eq!(
            out,
            [Output::Close(Error::Protocol(ProtocolError::TokenLength {
                len
            }))]
        );
        assert_eq!(closed(&out).kind(), ErrorKind::Protocol);
    }
}

#[test]
fn no_first_answer_within_10_seconds_is_a_failed_connection() {
    let (mut core, _) = Core::new(Options::default());
    assert_eq!(ANSWER_TIMEOUT, Duration::from_secs(10));
    assert!(core.after(ANSWER_TIMEOUT - MS).is_empty());
    let out = core.after(MS);
    let reason = closed(&out);
    assert!(
        matches!(reason, Error::Timeout(limit, _) if *limit == ANSWER_TIMEOUT),
        "{reason:?}"
    );
    assert_eq!(reason.kind(), ErrorKind::ConnectionFailed);
    assert_eq!(out.len(), 1);
}

#[test]
fn the_limit_for_the_first_answer_counts_from_the_connection_message() {
    // The machine is created when TCP is connected; the layer may tick a little later.
    let created = Instant::now();
    let mut machine = AdbMachine::new(Options::default(), created);
    let first = created + Duration::from_secs(2);
    machine.handle(Input::Tick, first);
    assert_eq!(machine.deadline(), Some(first + ANSWER_TIMEOUT));
}

#[test]
fn no_answer_to_the_signature_within_10_seconds_is_a_failed_connection() {
    let (mut core, _) = Core::new(offer());
    // The first answer came late, but in time: the limits are counted separately.
    core.after(Duration::from_secs(9));
    let out = core.token(TOKEN);
    core.after(Duration::from_secs(1));
    core.sign(&out);
    assert!(core.after(ANSWER_TIMEOUT - MS).is_empty());
    let out = core.after(MS);
    let reason = closed(&out);
    assert_eq!(
        reason,
        &Error::Timeout(ANSWER_TIMEOUT, "waiting for the answer to the signature")
    );
    assert_eq!(reason.kind(), ErrorKind::ConnectionFailed);
}

#[test]
fn a_signature_that_does_not_come_ends_the_attempt() {
    let (mut core, _) = Core::new(Options::default());
    core.token(TOKEN);
    assert_eq!(core.machine.deadline(), Some(core.now + ANSWER_TIMEOUT));
    let out = core.after(ANSWER_TIMEOUT);
    assert_eq!(closed(&out).kind(), ErrorKind::ConnectionFailed);
    // The late signature is not sent.
    let late = Input::Signature(key().sign_token(&TOKEN));
    assert!(core.machine.handle(late, core.now).is_empty());
}

#[test]
fn a_deadline_that_has_passed_acts_before_the_input() {
    let (mut core, _) = Core::new(Options::default());
    core.now += ANSWER_TIMEOUT;
    let out = core.tv(Command::Cnxn, VERSION, 4096, DEVICE);
    assert!(
        matches!(out[..], [Output::Close(Error::Timeout(..))]),
        "{out:?}"
    );
}

#[test]
fn the_tv_s_version_and_largest_body_are_applied() {
    // A TV of version 0x01000000 with the smallest body.
    let mut old = Core::open_with(VERSION_WITH_CHECKSUM, 4096);
    let info = old.machine.info().expect("open");
    assert_eq!((info.version, info.max_body), (VERSION_WITH_CHECKSUM, 4096));
    let (_, out) = old.request_open("shell:ls");
    assert_eq!(checksums(&out), [checksum(b"shell:ls\0")]);
    // A later TV: no checksum from its connection message on.
    let mut new = Core::open_with(VERSION, 4096);
    let (_, out) = new.request_open("shell:ls");
    assert_eq!(checksums(&out), [0]);
}

#[test]
fn an_old_tv_has_its_checksums_verified() {
    let mut core = Core::open_with(VERSION_WITH_CHECKSUM, 4096);
    let stream = core.stream();
    // The right sum is taken.
    let out = core.data(stream, b"ok\n");
    assert_eq!(events(&out).len(), 1, "{out:?}");
    core.taken(stream);
    // No sum is a protocol error for this TV.
    core.tv_checksum = false;
    let out = core.data(stream, b"ok\n");
    let reason = closed(&out);
    assert!(
        matches!(reason, Error::Protocol(ProtocolError::BadChecksum { .. })),
        "{reason:?}"
    );
}

#[test]
fn a_body_longer_than_the_connection_allows_is_a_protocol_error() {
    let mut core = Core::open_with(VERSION, 4096);
    let stream = core.stream();
    let out = core.data(stream, &[0; 4097]);
    assert_eq!(
        closed(&out),
        &Error::Protocol(ProtocolError::BodyTooLong {
            len: 4097,
            limit: 4096
        })
    );
}

#[test]
fn a_tv_that_announces_less_than_4096_is_a_protocol_error() {
    let (mut core, _) = Core::new(Options::default());
    let out = core.tv(Command::Cnxn, VERSION, 4095, DEVICE);
    assert_eq!(
        out,
        [Output::Close(Error::Protocol(
            ProtocolError::PeerBodyTooSmall {
                announced: 4095,
                minimum: 4096
            }
        ))]
    );
}

#[test]
fn a_header_that_cannot_be_ends_the_connection() {
    let (mut core, _) = Core::new(Options::default());
    let mut bytes = Message::new(Command::Cnxn, VERSION, 4096, DEVICE)
        .encode(MAX_BODY, false)
        .expect("encodes");
    bytes[20] ^= 1;
    let out = core.receive(&bytes);
    assert_eq!(closed(&out).kind(), ErrorKind::Protocol);
    // What follows in the same read or later is not looked at.
    assert!(core.tv(Command::Cnxn, VERSION, 4096, DEVICE).is_empty());
}

#[test]
fn a_message_that_cannot_come_in_a_phase_is_a_protocol_error() {
    let first = "waiting for the TV's first answer";
    // A stream message before the connection is open.
    for command in [Command::Open, Command::Okay, Command::Wrte, Command::Clse] {
        let (mut core, _) = Core::new(Options::default());
        let out = core.tv(command, 1, 1, b"");
        assert_eq!(out, [Output::Close(unexpected(command, first))]);
    }
    // An `AUTH` that is not a token.
    for kind in [AUTH_SIGNATURE, AUTH_PUBLIC_KEY, 0, 4] {
        let (mut core, _) = Core::new(Options::default());
        let out = core.tv(Command::Auth, kind, 0, &TOKEN);
        assert_eq!(out, [Output::Close(unexpected(Command::Auth, first))]);
    }
    // A second token, or the connection message, while the first token is being signed.
    let signing = "the TV's token is being signed";
    let (mut core, _) = Core::new(Options::default());
    core.token(TOKEN);
    let out = core.token(OTHER_TOKEN);
    assert_eq!(out, [Output::Close(unexpected(Command::Auth, signing))]);
    let (mut core, _) = Core::new(Options::default());
    core.token(TOKEN);
    let out = core.tv(Command::Cnxn, VERSION, 4096, DEVICE);
    assert_eq!(out, [Output::Close(unexpected(Command::Cnxn, signing))]);
    // The messages of connecting on an open connection.
    for command in [Command::Cnxn, Command::Auth, Command::Stls] {
        let mut core = Core::open();
        let out = core.tv(command, 1, 0, &TOKEN);
        assert_eq!(
            out,
            [Output::Close(unexpected(command, "the connection is open"))]
        );
        assert_eq!(closed(&out).kind(), ErrorKind::Protocol);
    }
}

#[test]
fn the_end_of_the_connection_before_it_is_open_is_a_failed_connection() {
    let attempts: [fn() -> Core; 3] = [
        || Core::new(Options::default()).0,
        || Core::signature_sent(Options::default()),
        || {
            let mut core = Core::signature_sent(offer());
            core.token(OTHER_TOKEN);
            core
        },
    ];
    for attempt in attempts {
        let mut core = attempt();
        let ended = Input::ConnectionEnded(Error::ConnectionClosed);
        let out = core.machine.handle(ended, core.now);
        assert_eq!(out, [Output::Close(Error::ConnectionClosed)]);
        assert_eq!(closed(&out).kind(), ErrorKind::ConnectionFailed);
    }
}

#[test]
fn the_end_of_an_open_connection_is_a_lost_connection() {
    let mut core = Core::open();
    let ended = Input::ConnectionEnded(Error::Io(std::io::ErrorKind::ConnectionReset));
    let out = core.machine.handle(ended, core.now);
    let reason = closed(&out);
    assert_eq!(
        reason,
        &Error::Lost(Box::new(Error::Io(std::io::ErrorKind::ConnectionReset)))
    );
    assert_eq!(reason.kind(), ErrorKind::Lost);
}

// --- Closed by the caller ---

#[test]
fn the_caller_closes_an_open_connection() {
    let mut core = Core::open();
    let idle = core.stream();
    let writing = core.stream();
    let (write, _) = core.write(writing, vec![0u8; MAX_BODY + 1]);
    let (opening, _) = core.request_open("shell:slow");
    let out = core.machine.handle(Input::Shutdown, core.now);
    // Nothing is sent. Every stream and request ends as closed by the caller, not as lost.
    assert_eq!(
        out,
        [
            Output::Event(Event::Closed {
                stream: idle,
                error: Some(Error::Closed)
            }),
            Output::Result(write, Err(Error::Closed)),
            Output::Event(Event::Closed {
                stream: writing,
                error: Some(Error::Closed)
            }),
            Output::Result(opening, Err(Error::Closed)),
            Output::Close(Error::Closed),
        ]
    );
    let reason = closed(&out);
    assert_eq!(reason.kind(), ErrorKind::Closed);
    assert_ne!(reason.kind(), ErrorKind::Lost);
    assert!(core.machine.has_ended());
    assert_eq!(core.machine.deadline(), None);
    // Once: a second one, the end of the socket that follows and time do nothing more.
    assert!(core.machine.handle(Input::Shutdown, core.now).is_empty());
    let ended = Input::ConnectionEnded(Error::ConnectionClosed);
    assert!(core.machine.handle(ended, core.now).is_empty());
    assert!(core.after(IDLE_LIMIT).is_empty());
    let (id, out) = core.request_open("shell:ls");
    assert_eq!(out, [Output::Result(id, Err(Error::Closed))]);
}

#[test]
fn the_caller_gives_up_an_attempt() {
    // Before anything was sent: nothing is sent.
    let now = Instant::now();
    let mut machine = AdbMachine::new(Options::default(), now);
    let out = machine.handle(Input::Shutdown, now);
    assert_eq!(out, [Output::Close(Error::Closed)]);
    // While connecting, signing and waiting for the dialog.
    let attempts: [fn() -> Core; 3] = [
        || Core::new(Options::default()).0,
        || {
            let (mut core, _) = Core::new(Options::default());
            core.token(TOKEN);
            core
        },
        || {
            let mut core = Core::signature_sent(offer());
            core.token(OTHER_TOKEN);
            core
        },
    ];
    for attempt in attempts {
        let mut core = attempt();
        // Even with a limit that has passed: the caller's close is the reason.
        core.now += Duration::from_secs(4000);
        let out = core.machine.handle(Input::Shutdown, core.now);
        assert_eq!(out, [Output::Close(Error::Closed)]);
    }
}

// --- The order of the outputs of an end ---

#[test]
fn the_close_is_the_last_output_also_for_a_request_that_comes_too_late() {
    let mut core = Core::open();
    let stream = core.stream();
    core.now += IDLE_LIMIT;
    let (id, out) = core.request_open("shell:ls");
    let reason = Error::Idle(IDLE_LIMIT);
    assert_eq!(
        out,
        [
            Output::Event(Event::Closed {
                stream,
                error: Some(reason.clone())
            }),
            Output::Result(id, Err(reason.clone())),
            Output::Close(reason),
        ]
    );
}

// --- Bytes handled late (design D9) ---

#[test]
fn bytes_the_layer_hands_in_late_are_a_sign_of_life() {
    let mut core = Core::open();
    let stream = core.stream();
    // The layer was busy for longer than the silence limit; the TV's bytes waited in the
    // socket. They are taken, and the connection goes on from them.
    core.now += IDLE_LIMIT + Duration::from_secs(5);
    let out = core.data(stream, b"still here");
    assert_eq!(
        out,
        [Output::Event(Event::Data {
            stream,
            data: Bytes::from_static(b"still here")
        })]
    );
    assert!(core.machine.is_open());
    assert_eq!(core.machine.last_received(), core.now);
    assert_eq!(core.machine.deadline(), Some(core.now + ROUND_TRIP_AFTER));
    // A part of a message counts as well.
    core.now += IDLE_LIMIT;
    assert!(core.receive(&[0x4f]).is_empty());
    assert!(core.machine.is_open());
    // Without bytes, the silence ends the connection as before: a tick, a request, an empty
    // read.
    for late in [Input::Tick, Input::DataTaken(stream), Input::Received(&[])] {
        let mut core = Core::open();
        core.now += IDLE_LIMIT;
        let out = core.machine.handle(late, core.now);
        assert_eq!(closed(&out), &Error::Idle(IDLE_LIMIT));
    }
}

#[test]
fn late_bytes_do_not_save_a_request_whose_time_has_passed() {
    let mut core = Core::open();
    let (id, _) = core.request_open("shell:slow");
    core.now += OPEN_TIMEOUT;
    // The answer is in the bytes, but the limit of the request acts first, as every limit but
    // the silence does.
    let out = core.tv(Command::Okay, 50, 1, b"");
    assert_eq!(
        out[0],
        Output::Result(
            id,
            Err(Error::NoAnswer(
                OPEN_TIMEOUT,
                "the request to open a stream"
            ))
        )
    );
    assert_eq!(
        sent(&out),
        [Message::new(Command::Clse, 1, 50, Bytes::new())]
    );
    assert!(core.machine.is_open());
}

#[test]
fn a_request_before_the_connection_is_open_is_refused() {
    let (mut core, _) = Core::new(Options::default());
    let (id, out) = core.request_open("shell:ls");
    assert_eq!(out, [Output::Result(id, Err(Error::NotReady))]);
    assert_eq!(error(&out, id).kind(), ErrorKind::RefusedLocally);
}

#[test]
fn after_the_end_requests_get_the_reason_and_nothing_else_happens() {
    let mut core = Core::signature_sent(Options::default());
    core.token(OTHER_TOKEN);
    let (id, out) = core.request_open("shell:ls");
    assert_eq!(out, [Output::Result(id, Err(Error::NotAuthorised))]);
    assert!(core.tv(Command::Cnxn, VERSION, 4096, DEVICE).is_empty());
    assert!(core.after(Duration::from_secs(100)).is_empty());
    let ended = Input::ConnectionEnded(Error::ConnectionClosed);
    assert!(core.machine.handle(ended, core.now).is_empty());
    assert_eq!(core.machine.deadline(), None);
}

#[test]
fn bytes_of_the_tv_are_the_last_time_it_was_heard() {
    let mut core = Core::open();
    let opened = core.now;
    assert_eq!(core.machine.last_received(), opened);
    // Time alone, a request and an empty read do not count.
    core.after(Duration::from_secs(3));
    core.request_open("shell:ls");
    core.receive(&[]);
    assert_eq!(core.machine.last_received(), opened);
    // A part of a message does.
    core.receive(&[0x4f]);
    assert_eq!(
        core.machine.last_received(),
        opened + Duration::from_secs(3)
    );
}

// --- TLS (task 3.3) ---

#[test]
fn a_request_for_tls_ends_the_attempt_and_nothing_more_is_sent() {
    let (mut core, _) = Core::new(offer());
    let out = core.tv(Command::Stls, VERSION, 0, b"");
    // No `STLS` back, no signature, no public key.
    assert_eq!(out, [Output::Close(Error::TlsRequired)]);
    assert_eq!(closed(&out).kind(), ErrorKind::TlsRequired);
    // Whatever the TV sends after it is not answered.
    assert!(core.token(TOKEN).is_empty());
    assert!(core.tv(Command::Cnxn, VERSION, 4096, DEVICE).is_empty());
    assert!(core.after(ANSWER_TIMEOUT).is_empty());
}

#[test]
fn a_request_for_tls_after_a_token_ends_the_attempt_too() {
    let (mut core, _) = Core::new(offer());
    let out = core.token(TOKEN);
    assert_eq!(
        core.tv(Command::Stls, VERSION, 0, b""),
        [Output::Close(Error::TlsRequired)]
    );
    // The signature the layer made meanwhile is not sent.
    assert!(core.sign(&out).is_empty());
}

// --- Streams (task 3.4) ---

#[test]
fn a_stream_is_opened_with_the_client_s_number_and_the_tv_s_answer() {
    let mut core = Core::open();
    let (id, out) = core.request_open("shell,v2,raw:echo hi");
    assert_eq!(out.len(), 1, "the result waits for the TV: {out:?}");
    assert_eq!(
        sent(&out),
        [Message::new(
            Command::Open,
            1,
            0,
            &b"shell,v2,raw:echo hi\0"[..]
        )]
    );
    let out = core.tv(Command::Okay, 33, 1, b"");
    let Some(Ok(Reply::Opened(stream))) = result(&out, id) else {
        panic!("not opened: {out:?}");
    };
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(stream.number(), 1);
    // What is written goes to the TV's number.
    let (_, out) = core.write(*stream, &b"x"[..]);
    assert_eq!(sent(&out), [Message::new(Command::Wrte, 1, 33, &b"x"[..])]);
}

#[test]
fn a_stream_the_tv_refuses_is_reported_and_the_connection_stays() {
    let mut core = Core::open();
    let (id, _) = core.request_open("ping:");
    let out = core.tv(Command::Clse, 0, 1, b"");
    assert_eq!(out, [Output::Result(id, Err(Error::StreamRefused))]);
    assert_eq!(error(&out, id).kind(), ErrorKind::Refused);
    assert!(core.machine.is_open());
    // A TV that puts a number of its own into the refusal.
    let (id, _) = core.request_open("ping:");
    let out = core.tv(Command::Clse, 9, 2, b"");
    assert_eq!(out, [Output::Result(id, Err(Error::StreamRefused))]);
    // Other streams are not affected.
    let stream = core.stream();
    assert_eq!(stream.number(), 3);
}

#[test]
fn stream_numbers_count_from_1_and_are_never_used_again() {
    let mut core = Core::open();
    let first = core.stream();
    assert_eq!(first.number(), 1);
    // Closed by the caller, refused, timed out, the round trip after the silence, closed by the
    // TV: each number is gone.
    core.request(Request::Close { stream: first });
    core.request_open("nothing:");
    core.tv(Command::Clse, 0, 2, b"");
    core.request_open("silent:");
    let out = core.after(OPEN_TIMEOUT);
    assert_eq!(sent(&out)[0].arg0, 4, "the round trip: {out:?}");
    let fifth = core.stream();
    assert_eq!(fifth.number(), 5);
    core.tv(Command::Clse, remote(5), 5, b"");
    let (_, out) = core.request_open("shell:ls");
    assert_eq!(sent(&out)[0].arg0, 6);
}

#[test]
fn one_write_is_on_its_way_at_a_time_and_bodies_respect_the_largest_body() {
    let mut core = Core::open_with(VERSION, 4096);
    let stream = core.stream();
    let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let (first, out) = core.write(stream, data.clone());
    // The first body at once; the rest of the write waits for the TV.
    let messages = sent(&out);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(messages[0].body, &data[..4096]);
    assert_eq!((messages[0].arg0, messages[0].arg1), (1, remote(1)));
    // A second write queues behind it.
    let (second, out) = core.write(stream, &b"second"[..]);
    assert!(out.is_empty(), "{out:?}");
    assert!(core.after(Duration::from_secs(5)).is_empty());
    // Each `OKAY` releases one body, in order.
    let out = core.okay(stream);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(sent(&out)[0].body, &data[4096..8192]);
    let out = core.okay(stream);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(sent(&out)[0].body, &data[8192..]);
    // The write is done when the TV acknowledged all of it; then the next one starts.
    let out = core.okay(stream);
    assert_eq!(result(&out, first), Some(&Ok(Reply::Written)));
    assert_eq!(sent(&out)[0].body, &b"second"[..]);
    assert_eq!(out.len(), 2, "{out:?}");
    let out = core.okay(stream);
    assert_eq!(out, [Output::Result(second, Ok(Reply::Written))]);
    // An `OKAY` without data on its way changes nothing.
    assert!(core.okay(stream).is_empty());
}

#[test]
fn a_write_without_data_is_done_in_its_turn_and_sends_nothing() {
    let mut core = Core::open();
    let stream = core.stream();
    let (id, out) = core.write(stream, Bytes::new());
    assert_eq!(out, [Output::Result(id, Ok(Reply::Written))]);
    // Behind a write that waits, it is done after it.
    let (first, _) = core.write(stream, &b"data"[..]);
    let (empty, out) = core.write(stream, Bytes::new());
    assert!(out.is_empty(), "{out:?}");
    let out = core.okay(stream);
    assert_eq!(
        out,
        [
            Output::Result(first, Ok(Reply::Written)),
            Output::Result(empty, Ok(Reply::Written))
        ]
    );
}

#[test]
fn the_queue_of_a_stream_is_bounded() {
    let mut core = Core::open();
    let stream = core.stream();
    let other = core.stream();
    assert_eq!(STREAM_QUEUE_MAX, 1024 * 1024);
    // One body is on its way; exactly the bound waits behind it.
    let (first, out) = core.write(stream, vec![1u8; MAX_BODY + STREAM_QUEUE_MAX]);
    assert_eq!(sent(&out)[0].body.len(), MAX_BODY);
    // One byte more is refused as busy, and nothing is sent for it.
    let (id, out) = core.write(stream, &b"x"[..]);
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::Busy("too much data waits for the stream"))
        )]
    );
    assert_eq!(error(&out, id).kind(), ErrorKind::RefusedLocally);
    // The bound is per stream.
    let (_, out) = core.write(other, vec![2u8; MAX_BODY]);
    assert_eq!(commands(&out), [Command::Wrte]);
    // When the TV took a body, there is room again; the refused write left no trace.
    let out = core.okay(stream);
    assert_eq!(sent(&out)[0].body.len(), MAX_BODY);
    let (_, out) = core.write(stream, vec![3u8; MAX_BODY]);
    assert!(out.is_empty(), "{out:?}");
    let (id, out) = core.write(stream, &b"x"[..]);
    assert_eq!(error(&out, id).kind(), ErrorKind::RefusedLocally);
    // Everything that was accepted arrives, in order.
    let mut bodies = Vec::new();
    loop {
        let out = core.okay(stream);
        if result(&out, first).is_some() {
            bodies.extend(sent(&out));
            break;
        }
        bodies.extend(sent(&out));
    }
    let ones: usize = bodies
        .iter()
        .filter(|m| m.body.iter().all(|&b| b == 1))
        .map(|m| m.body.len())
        .sum();
    assert_eq!(ones, STREAM_QUEUE_MAX - MAX_BODY);
    assert_eq!(bodies.last().expect("the next write").body[0], 3);
}

#[test]
fn a_write_larger_than_the_bound_is_refused_whole() {
    let mut core = Core::open_with(VERSION, 4096);
    let stream = core.stream();
    let (id, out) = core.write(stream, vec![0u8; 4096 + STREAM_QUEUE_MAX + 1]);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(matches!(error(&out, id), Error::Busy(_)));
    let (_, out) = core.write(stream, vec![0u8; 4096 + STREAM_QUEUE_MAX]);
    assert_eq!(commands(&out), [Command::Wrte]);
}

#[test]
fn data_of_the_tv_is_acknowledged_when_the_caller_has_taken_it() {
    let mut core = Core::open();
    let stream = core.stream();
    let out = core.data(stream, b"hello\n");
    // The data is handed out, and the TV is not told to send more.
    assert_eq!(
        out,
        [Output::Event(Event::Data {
            stream,
            data: Bytes::from_static(b"hello\n")
        })]
    );
    assert!(core.after(Duration::from_secs(9)).is_empty());
    // The caller took it: now the TV may go on.
    let out = core.taken(stream);
    assert_eq!(
        sent(&out),
        [Message::new(Command::Okay, 1, remote(1), Bytes::new())]
    );
    assert_eq!(out.len(), 1);
    // Once per body.
    assert!(core.taken(stream).is_empty());
    let out = core.data(stream, b"more\n");
    assert_eq!(events(&out).len(), 1);
}

#[test]
fn a_caller_that_does_not_read_stops_its_stream_only() {
    let mut core = Core::open();
    let stopped = core.stream();
    let other = core.stream();
    core.data(stopped, b"not read");
    for round in 0..3 {
        let out = core.data(other, b"line\n");
        assert_eq!(events(&out).len(), 1, "round {round}: {out:?}");
        assert_eq!(commands(&core.taken(other)), [Command::Okay]);
    }
    // Writing on the stopped stream goes on as well.
    let (_, out) = core.write(stopped, &b"input"[..]);
    assert_eq!(commands(&out), [Command::Wrte]);
}

/// Android's daemon sends what is left of a command that ended without waiting for the client,
/// and closes the stream (AOSP `fdevent_poll.cpp`, `sockets.cpp`).
#[test]
fn data_that_comes_without_waiting_is_handed_out_as_the_caller_takes_it() {
    let mut core = Core::open();
    let stream = core.stream();
    assert_eq!(events(&core.data(stream, b"first")).len(), 1);
    // Held: nothing is told, and nothing sent.
    assert!(core.data(stream, b"second").is_empty());
    assert!(core.data(stream, b"third").is_empty());
    let data = |data: &'static [u8]| Event::Data {
        stream,
        data: Bytes::from_static(data),
    };
    for next in [&b"second"[..], b"third"] {
        let out = core.taken(stream);
        // Each body has its own `OKAY`.
        assert_eq!(commands(&out), [Command::Okay]);
        assert_eq!(events(&out), [&data(next)]);
    }
    let out = core.taken(stream);
    assert_eq!((commands(&out), out.len()), (vec![Command::Okay], 1));
    assert!(core.taken(stream).is_empty());
    // The flow control goes on as before.
    assert_eq!(events(&core.data(stream, b"more")).len(), 1);
    assert_eq!(commands(&core.taken(stream)), [Command::Okay]);
}

#[test]
fn the_end_of_a_stream_is_told_with_the_last_data_it_brought() {
    let mut core = Core::open();
    let stream = core.stream();
    let (write, _) = core.write(stream, &b"not acknowledged"[..]);
    core.data(stream, b"first");
    core.data(stream, b"second");
    core.data(stream, b"third");
    // The write cannot be done any more and does not wait for the reader.
    let out = core.tv(Command::Clse, remote(1), stream.number(), b"");
    assert_eq!(out, [Output::Result(write, Err(Error::StreamClosed))]);
    let (late, out) = core.write(stream, &b"too late"[..]);
    assert_eq!(out, [Output::Result(late, Err(Error::StreamClosed))]);
    // Nothing is acknowledged on a stream the TV closed.
    let data = |data: &'static [u8]| Event::Data {
        stream,
        data: Bytes::from_static(data),
    };
    let out = core.taken(stream);
    assert_eq!(out, [Output::Event(data(b"second"))]);
    let out = core.taken(stream);
    let closed = Event::Closed {
        stream,
        error: None,
    };
    assert_eq!(out, [Output::Event(data(b"third")), Output::Event(closed)]);
    assert!(core.taken(stream).is_empty());
}

#[test]
fn a_caller_that_closes_a_stream_gives_up_what_is_held() {
    let mut core = Core::open();
    let stream = core.stream();
    core.data(stream, b"first");
    core.data(stream, b"second");
    core.tv(Command::Clse, remote(1), stream.number(), b"");
    let (id, out) = core.request(Request::Close { stream });
    // The TV closed it already: there is nothing to tell it.
    assert_eq!(out, [Output::Result(id, Ok(Reply::Closed))]);
    assert!(core.taken(stream).is_empty());
}

#[test]
fn a_tv_that_ignores_the_flow_control_ends_the_connection() {
    // By its bytes, and by the number of its messages.
    const LARGE: usize = 64 * 1024;
    for (body, fit) in [
        (vec![b'x'; LARGE], STREAM_HELD_MAX / LARGE),
        (vec![b'x'], 256),
    ] {
        let mut core = Core::open();
        let stream = core.stream();
        core.data(stream, b"first");
        for _ in 0..fit {
            assert!(core.data(stream, &body).is_empty());
        }
        let out = core.data(stream, &body);
        assert_eq!(
            closed(&out),
            &Error::Protocol(ProtocolError::UnacknowledgedData { stream: 1 })
        );
        assert!(
            events(&out)
                .iter()
                .all(|e| matches!(e, Event::Closed { .. }))
        );
    }
}

#[test]
fn data_without_bytes_is_acknowledged_at_once() {
    let mut core = Core::open();
    let stream = core.stream();
    let out = core.data(stream, b"");
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(commands(&out), [Command::Okay]);
}

#[test]
fn the_caller_closes_a_stream() {
    let mut core = Core::open();
    let stream = core.stream();
    let (write, _) = core.write(stream, &b"not acknowledged"[..]);
    let (id, out) = core.request(Request::Close { stream });
    assert_eq!(
        out,
        [
            Output::Send {
                kind: "CLSE",
                bytes: Message::new(Command::Clse, 1, remote(1), Bytes::new())
                    .encode(MAX_BODY, false)
                    .expect("encodes"),
            },
            Output::Result(write, Err(Error::StreamClosed)),
            Output::Result(id, Ok(Reply::Closed)),
        ]
    );
    // The stream is gone: a write is refused, the TV's late data is answered with `CLSE`, its
    // own `CLSE` is not answered, and closing again is not an error.
    let (id, out) = core.write(stream, &b"late"[..]);
    assert_eq!(out, [Output::Result(id, Err(Error::StreamClosed))]);
    assert_eq!(error(&out, id).kind(), ErrorKind::Refused);
    let out = core.data(stream, b"late output");
    assert_eq!(
        sent(&out),
        [Message::new(Command::Clse, 1, remote(1), Bytes::new())]
    );
    assert_eq!(out.len(), 1);
    assert!(core.tv(Command::Clse, remote(1), 1, b"").is_empty());
    assert!(core.taken(stream).is_empty());
    let (id, out) = core.request(Request::Close { stream });
    assert_eq!(out, [Output::Result(id, Ok(Reply::Closed))]);
}

#[test]
fn the_tv_closes_a_stream() {
    let mut core = Core::open();
    let stream = core.stream();
    let other = core.stream();
    let (first, _) = core.write(stream, vec![0u8; MAX_BODY + 1]);
    let (second, _) = core.write(stream, &b"queued"[..]);
    let out = core.data(stream, b"last words");
    assert_eq!(events(&out).len(), 1);
    let out = core.tv(Command::Clse, remote(1), 1, b"");
    // Nothing is sent back; the writes that were not acknowledged end, then the stream.
    assert_eq!(
        out,
        [
            Output::Result(first, Err(Error::StreamClosed)),
            Output::Result(second, Err(Error::StreamClosed)),
            Output::Event(Event::Closed {
                stream,
                error: None
            }),
        ]
    );
    // Taking the last data sends nothing for a closed stream.
    assert!(core.taken(stream).is_empty());
    let (id, out) = core.write(stream, &b"late"[..]);
    assert_eq!(error(&out, id), &Error::StreamClosed);
    // The other stream is as it was.
    let (_, out) = core.write(other, &b"x"[..]);
    assert_eq!(commands(&out), [Command::Wrte]);
}

#[test]
fn an_old_tv_closes_a_stream_with_0_as_its_number() {
    let mut core = Core::open();
    let stream = core.stream();
    let out = core.tv(Command::Clse, 0, 1, b"");
    assert_eq!(
        out,
        [Output::Event(Event::Closed {
            stream,
            error: None
        })]
    );
}

#[test]
fn a_close_with_another_number_of_the_tv_is_not_for_the_stream() {
    let mut core = Core::open();
    let stream = core.stream();
    assert!(core.tv(Command::Clse, 77, 1, b"").is_empty());
    let (_, out) = core.write(stream, &b"x"[..]);
    assert_eq!(commands(&out), [Command::Wrte]);
}

#[test]
fn a_message_for_a_stream_that_is_not_open_is_answered_with_a_close() {
    let mut core = Core::open();
    let stream = core.stream();
    let clse = |local, remote| vec![Message::new(Command::Clse, local, remote, Bytes::new())];
    // A stream that never was.
    assert_eq!(sent(&core.tv(Command::Okay, 9, 5, b"")), clse(5, 9));
    assert_eq!(sent(&core.tv(Command::Wrte, 9, 5, b"data")), clse(5, 9));
    // An open stream, but another stream of the TV.
    assert_eq!(sent(&core.tv(Command::Okay, 9, 1, b"")), clse(1, 9));
    assert_eq!(sent(&core.tv(Command::Wrte, 9, 1, b"data")), clse(1, 9));
    // A stream that is still opening has no data yet.
    core.request_open("shell:ls");
    assert_eq!(sent(&core.tv(Command::Wrte, 9, 2, b"data")), clse(2, 9));
    // A `CLSE` is never answered.
    assert!(core.tv(Command::Clse, 9, 5, b"").is_empty());
    // Without a number of the TV there is nothing to close.
    assert!(core.tv(Command::Okay, 0, 5, b"").is_empty());
    assert!(core.tv(Command::Wrte, 0, 5, b"data").is_empty());
    // The TV asks to open a stream to the client: refused, from stream 0.
    assert_eq!(
        sent(&core.tv(Command::Open, 12, 0, b"tcp:80\0")),
        clse(0, 12)
    );
    // None of it reaches the caller or disturbs the open stream.
    let out = core.data(stream, b"still open");
    assert_eq!(events(&out).len(), 1);
    assert!(core.machine.is_open());
}

#[test]
fn at_most_8_streams_are_open() {
    let mut core = Core::open();
    assert_eq!(MAX_STREAMS, 8);
    let mut streams: Vec<StreamId> = (0..6).map(|_| core.stream()).collect();
    // Streams that are still opening count.
    core.request_open("shell:a");
    core.request_open("shell:b");
    let (id, out) = core.request_open("shell:c");
    // Refused as busy, and nothing is sent to the TV.
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::Busy("the most streams of a connection are open"))
        )]
    );
    assert_eq!(error(&out, id).kind(), ErrorKind::RefusedLocally);
    // The refused request used no number, and a closed stream makes room.
    let stream = streams.pop().expect("six");
    core.request(Request::Close { stream });
    let (_, out) = core.request_open("shell:c");
    assert_eq!(sent(&out)[0].arg0, 9);
    let (id, out) = core.request_open("shell:d");
    assert!(matches!(error(&out, id), Error::Busy(_)));
}

#[test]
fn opening_a_stream_times_out_after_10_seconds() {
    let mut core = Core::open();
    assert_eq!(OPEN_TIMEOUT, Duration::from_secs(10));
    let (first, _) = core.request_open("shell:slow");
    core.after(Duration::from_secs(4));
    let (second, _) = core.request_open("shell:slower");
    assert_eq!(
        core.machine.deadline(),
        Some(core.now + Duration::from_secs(6))
    );
    assert!(core.after(Duration::from_secs(6) - MS).is_empty());
    let out = core.after(MS);
    // No answer; nothing is sent for it, there is no number of the TV to close. Nothing was
    // received for 10 s either, so the round trip of liveness goes out at the same time.
    assert_eq!(
        out[0],
        Output::Result(
            first,
            Err(Error::NoAnswer(
                OPEN_TIMEOUT,
                "the request to open a stream"
            ))
        )
    );
    assert_eq!(
        sent(&out),
        [Message::new(Command::Open, 3, 0, &b"ping:\0"[..])]
    );
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(error(&out, first).kind(), ErrorKind::NoAnswer);
    assert_eq!(
        core.machine.deadline(),
        Some(core.now + Duration::from_secs(4))
    );
    // The stream is closed: the TV's late answer is answered with `CLSE`.
    let out = core.tv(Command::Okay, 50, 1, b"");
    assert_eq!(
        sent(&out),
        [Message::new(Command::Clse, 1, 50, Bytes::new())]
    );
    assert_eq!(out.len(), 1);
    // The connection stays, and so does the other request.
    let out = core.tv(Command::Okay, 51, 2, b"");
    assert!(matches!(result(&out, second), Some(Ok(Reply::Opened(_)))));
    // Only the round trip is awaited now.
    assert_eq!(core.machine.deadline(), Some(core.now + OPEN_TIMEOUT));
}

#[test]
fn a_destination_the_tv_cannot_take_is_refused_locally() {
    let mut core = Core::open_with(VERSION, 4096);
    let (id, out) = core.request_open("shell:echo a\0b");
    assert_eq!(
        out,
        [Output::Result(
            id,
            Err(Error::InvalidRequest("a destination with a zero byte"))
        )]
    );
    // With its closing zero byte the destination has to fit into one body.
    let (id, out) = core.request_open(&"x".repeat(4096));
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
    let (_, out) = core.request_open(&"x".repeat(4095));
    assert_eq!(sent(&out)[0].body.len(), 4096);
    // Neither refused request used a number.
    assert_eq!(sent(&out)[0].arg0, 1);
}

#[test]
fn every_stream_ends_with_the_connection_s_error() {
    let mut core = Core::open();
    let idle = core.stream();
    let writing = core.stream();
    let (write, _) = core.write(writing, vec![0u8; MAX_BODY + 1]);
    let (opening, _) = core.request_open("shell:slow");
    let ended = Input::ConnectionEnded(Error::ConnectionClosed);
    let out = core.machine.handle(ended, core.now);
    let lost = Error::Lost(Box::new(Error::ConnectionClosed));
    assert_eq!(
        out,
        [
            Output::Event(Event::Closed {
                stream: idle,
                error: Some(lost.clone())
            }),
            Output::Result(write, Err(lost.clone())),
            Output::Event(Event::Closed {
                stream: writing,
                error: Some(lost.clone())
            }),
            Output::Result(opening, Err(lost.clone())),
            Output::Close(lost.clone()),
        ]
    );
    // Nothing is sent for them, and later requests get the same reason.
    let (id, out) = core.write(idle, &b"x"[..]);
    assert_eq!(out, [Output::Result(id, Err(lost))]);
}

#[test]
fn a_protocol_error_ends_the_streams_too() {
    let mut core = Core::open();
    let stream = core.stream();
    let mut bytes = Message::new(Command::Okay, remote(1), 1, Bytes::new())
        .encode(MAX_BODY, false)
        .expect("encodes");
    bytes[20] ^= 0xff;
    let out = core.receive(&bytes);
    let reason = closed(&out).clone();
    assert_eq!(reason.kind(), ErrorKind::Protocol);
    assert_eq!(
        out[0],
        Output::Event(Event::Closed {
            stream,
            error: Some(reason)
        })
    );
}

#[test]
fn several_messages_of_one_read_are_handled_in_order() {
    let mut core = Core::open();
    let (id, _) = core.request_open("shell:echo hi");
    let mut bytes = Vec::new();
    for message in [
        Message::new(Command::Okay, 40, 1, Bytes::new()),
        Message::new(Command::Wrte, 40, 1, &b"hi\n"[..]),
        Message::new(Command::Clse, 40, 1, Bytes::new()),
    ] {
        message
            .encode_into(&mut bytes, MAX_BODY, false)
            .expect("encodes");
    }
    let out = core.receive(&bytes);
    let Some(Ok(Reply::Opened(stream))) = result(&out, id) else {
        panic!("not opened: {out:?}");
    };
    assert_eq!(
        out[1..],
        [
            Output::Event(Event::Data {
                stream: *stream,
                data: Bytes::from_static(b"hi\n")
            }),
            Output::Event(Event::Closed {
                stream: *stream,
                error: None
            }),
        ]
    );
}

// --- Nothing secret in a debug print (design D11) ---

#[test]
fn the_debug_output_of_the_core_shows_no_token_signature_or_data() {
    let mut core = Core::signature_sent(offer());
    let mut text = format!("{:?}", core.token(OTHER_TOKEN));
    let out = core.tv(Command::Cnxn, VERSION, 4096, DEVICE);
    let stream = core.stream();
    let secret = b"private-bytes";
    text += &format!("{out:?} {:?}", core.data(stream, secret));
    text += &format!("{:?}", core.write(stream, &secret[..]));
    text += &format!("{:?}", core.machine);
    let inputs = [
        Input::Received(secret),
        Input::Signature(Ok(secret.to_vec())),
        Input::Request(
            1,
            Request::Open {
                destination: "shell,v2,raw:private-bytes --private-bytes".into(),
            },
        ),
        Input::Request(
            2,
            Request::Write {
                stream,
                data: Bytes::from_static(secret),
            },
        ),
        Input::DataTaken(stream),
        Input::Request(3, Request::Cancel { request: 2 }),
        Input::Shutdown,
    ];
    text += &format!("{inputs:?} {:?}", Output::Sign(*b"private-bytes-token!"));
    assert!(!text.contains("private"), "{text}");
    // 112 is the first byte of the secret, as a debug print of bytes would show it.
    assert!(!text.contains("[112, "), "{text}");
    assert!(text.contains("Open(\"shell,v2,raw\", 42 bytes)"), "{text}");
    assert!(text.contains("Received(13 bytes)"), "{text}");
    assert!(
        text.contains("Cancel(2)") && text.contains("Shutdown"),
        "{text}"
    );
    assert!(text.contains("Sign"), "{text}");
}

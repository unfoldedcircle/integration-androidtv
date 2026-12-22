//! The machine of the ADB helper's client (task 4.4 of the change adb-helper, design D15, D16),
//! driven with lines and times and without a TV: the greeting and its limit, the version check,
//! requests in flight and "busy", lists and their limits, images with size and hash, events, the
//! `ping`, a request without an answer, the exit of the process, and every protocol error.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::{Duration, Instant};

use adb_client::core::helper::line::{DATA_MAX, LINE_MAX};
use adb_client::core::helper::machine::{
    ANSWER_TIME, CLOSE_TIME, ERROR_TEXT_MAX, Ended, Event, GREETING_TIME, HelperError,
    HelperErrorKind, Input, Machine, Output, PING_AFTER, REQUESTS_MAX, Reply, RequestError,
    Unavailable, Violation,
};
use adb_client::core::helper::message::{
    APPS_MAX, AppImage, Capability, IMAGE_MAX, INPUTS_MAX, ImageFormat, ImageHash, ImageKind,
    Missing, Request, SessionId,
};
use adb_client::{Error, ErrorKind, ProtocolError};
use proptest::prelude::*;

const SECOND: Duration = Duration::from_secs(1);
const MS: Duration = Duration::from_millis(1);

/// The greeting of a helper that can do everything.
const GREETING: &str = "- hello v=1 helper=0.1.0 sdk=34 \
    caps=apps,images,inputs,foreground,media,artwork nocaps=\n";

const FOREGROUND: &str =
    "- foreground package=com.example.tv activity=com.example.tv.Main interactive=1\n";
const MEDIA: &str = "- media id=2 rank=0 package=com.example.music state=3 position=1000 \
    updated=5000 now=6000 speed=1 title=A%20Title\n";

/// A machine with its time and the numbers of the caller's requests.
struct Helper {
    machine: Machine,
    now: Instant,
    next: u64,
}

impl Helper {
    /// A helper whose command was just started.
    fn started() -> Self {
        let now = Instant::now();
        Self {
            machine: Machine::new(now),
            now,
            next: 100,
        }
    }

    /// A helper that greeted with `greeting`.
    fn greeted_with(greeting: &str) -> Self {
        let mut helper = Self::started();
        let out = helper.says(greeting);
        assert!(matches!(out[..], [Output::Ready(_)]), "{out:?}");
        helper
    }

    /// A helper that can do everything.
    fn greeted() -> Self {
        Self::greeted_with(GREETING)
    }

    /// The helper writes `text` to its standard output. Everything the machine gives for it.
    fn says(&mut self, text: &str) -> Vec<Output> {
        self.writes(text.as_bytes())
    }

    fn writes(&mut self, mut bytes: &[u8]) -> Vec<Output> {
        let mut out = self.machine.receive(&mut bytes, self.now);
        // The machine stops after an event; the layer passes it on and gives the rest again.
        while !bytes.is_empty() {
            let before = bytes.len();
            out.extend(self.machine.receive(&mut bytes, self.now));
            assert!(bytes.len() < before, "nothing taken of {before} bytes");
        }
        out
    }

    fn handle(&mut self, input: Input<'_>) -> Vec<Output> {
        self.machine.handle(input, self.now)
    }

    /// A request of the caller: its number for the caller, and what the machine gives.
    fn request(&mut self, request: Request) -> (u64, Vec<Output>) {
        let id = self.next;
        self.next += 1;
        (id, self.handle(Input::Request(id, request)))
    }

    /// A request that is written: the caller's number and the number on the wire.
    fn asks(&mut self, request: Request) -> (u64, u32) {
        let kind = request.kind();
        let (id, out) = self.request(request);
        let [Output::Write(line)] = &out[..] else {
            panic!("the request {kind} was not written: {out:?}");
        };
        assert!(line.ends_with('\n'));
        let mut words = line.trim_end().split(' ');
        let number = words.next().and_then(|n| n.parse().ok()).expect("a number");
        assert_eq!(words.next(), Some(kind));
        (id, number)
    }

    /// The time passes, and the machine is told.
    fn after(&mut self, time: Duration) -> Vec<Output> {
        self.now += time;
        self.handle(Input::Tick)
    }

    /// The time passes up to the machine's deadline, and the machine is told.
    fn at_the_deadline(&mut self) -> Vec<Output> {
        self.now = self.machine.deadline().expect("a deadline");
        self.handle(Input::Tick)
    }
}

fn image_request(kind: AppImage) -> Request {
    Request::Image {
        package: "com.example.tv".to_owned(),
        activity: None,
        kind,
    }
}

fn watch(media: bool, foreground: bool) -> Request {
    Request::Watch { media, foreground }
}

fn session(number: u32) -> SessionId {
    SessionId::new(number).expect("a session")
}

/// The lines the machine wants written.
fn written(out: &[Output]) -> Vec<&str> {
    out.iter()
        .filter_map(|output| match output {
            Output::Write(line) => Some(line.as_str()),
            _ => None,
        })
        .collect()
}

fn events(out: &[Output]) -> Vec<&Event> {
    out.iter()
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

fn answer(out: &[Output], id: u64) -> &Result<Reply, HelperError> {
    let mut answers = out.iter().filter_map(|output| match output {
        Output::Answer(answered, result) if *answered == id => Some(result),
        _ => None,
    });
    let answer = answers.next();
    assert!(answers.next().is_none(), "two answers for {id}: {out:?}");
    answer.unwrap_or_else(|| panic!("no answer for {id}: {out:?}"))
}

fn failure(out: &[Output], id: u64) -> &HelperError {
    match answer(out, id) {
        Err(error) => error,
        Ok(reply) => panic!("an answer for {id}: {reply:?}"),
    }
}

/// The reason of the end, which has to be the last output and the only end.
fn ended(out: &[Output]) -> &HelperError {
    let ends = out.iter().filter(|o| matches!(o, Output::End(_))).count();
    match out.last() {
        Some(Output::End(reason)) if ends == 1 => reason,
        other => panic!("not ended: {other:?} in {out:?}"),
    }
}

fn violation(out: &[Output]) -> Violation {
    match ended(out) {
        HelperError::Ended(Ended::Protocol(violation)) => *violation,
        other => panic!("no protocol error: {other:?}"),
    }
}

/// Standard Base64 with padding.
fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let group = chunk
            .iter()
            .chain(std::iter::repeat(&0))
            .take(3)
            .fold(0_usize, |group, &byte| group << 8 | usize::from(byte));
        for position in 0..4 {
            if position <= chunk.len() {
                out.push(char::from(ALPHABET[(group >> (18 - 6 * position)) & 0x3f]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Bytes of an invented image.
fn picture(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 % 251) as u8).collect()
}

/// The line that announces `bytes` as an image of `kind`.
fn announcement(number: u32, kind: &str, bytes: &[u8]) -> String {
    let (format, width, height) = match kind {
        "banner" => ("png", 320, 180),
        "icon" => ("png", 192, 192),
        _ => ("jpeg", 480, 270),
    };
    format!(
        "{number} image kind={kind} format={format} width={width} height={height} size={} hash={}\n",
        bytes.len(),
        ImageHash::of(bytes)
    )
}

/// The `data` lines of `bytes`, as the helper cuts them.
fn data_lines(number: u32, bytes: &[u8]) -> String {
    bytes
        .chunks(DATA_MAX)
        .map(|chunk| format!("{number} data {}\n", base64(chunk)))
        .collect()
}

/// The whole answer with an image.
fn image_answer(number: u32, kind: &str, bytes: &[u8]) -> String {
    format!(
        "{}{}{number} ok\n",
        announcement(number, kind, bytes),
        data_lines(number, bytes)
    )
}

fn app_line(number: u32, index: usize) -> String {
    format!(
        "{number} app package=com.example.a{index} activity=com.example.a{index}.Main \
         label=App%20{index} banner=1\n"
    )
}

fn input_line(number: u32, index: usize) -> String {
    format!(
        "{number} input id=com.example.tvinput/.Hdmi/HW{index} type=1007 state=0 \
         label=HDMI%20{index} passthrough=1\n"
    )
}

/// The greeting and its limit, and the version check.
mod greeting {
    use super::*;

    #[test]
    fn the_helper_greets() {
        let mut helper = Helper::started();
        assert_eq!(helper.machine.deadline(), Some(helper.now + GREETING_TIME));
        assert!(helper.machine.awaits_answer());
        assert_eq!(helper.machine.info(), None);

        let out = helper.says(
            "- hello v=1 helper=0.1.0 sdk=30 caps=apps,images,inputs,foreground \
             nocaps=media:no-permission,artwork:no-permission\n",
        );
        let [Output::Ready(info)] = &out[..] else {
            panic!("not ready: {out:?}");
        };
        assert_eq!(
            (info.protocol, info.helper.as_str(), info.sdk),
            (1, "0.1.0", 30)
        );
        assert!(info.has(Capability::Apps) && !info.has(Capability::Media));
        assert_eq!(
            info.missing(Capability::Artwork),
            Some(Missing::NoPermission)
        );
        assert_eq!(helper.machine.info(), Some(info));
        assert!(!helper.machine.awaits_answer());
        assert!(!helper.machine.has_ended());
        // Nothing is written by itself, and the next thing due is the ping.
        assert_eq!(helper.machine.deadline(), Some(helper.now + PING_AFTER));
    }

    #[test]
    fn the_greeting_may_take_20_seconds() {
        assert_eq!(GREETING_TIME, Duration::from_secs(20));
        let mut helper = Helper::started();
        assert!(helper.after(GREETING_TIME - MS).is_empty());
        let out = helper.says(GREETING);
        assert!(matches!(out[..], [Output::Ready(_)]), "{out:?}");
    }

    #[test]
    fn no_greeting_within_the_limit_is_unavailable() {
        let mut helper = Helper::started();
        assert!(helper.after(GREETING_TIME - MS).is_empty());
        let out = helper.after(MS);
        let reason = ended(&out);
        assert_eq!(
            reason,
            &HelperError::Unavailable(Unavailable::NoGreeting(GREETING_TIME))
        );
        assert_eq!(reason.kind(), HelperErrorKind::Unavailable);
        assert!(helper.machine.has_ended());
        assert_eq!(helper.machine.deadline(), None);
    }

    /// Half a greeting is none.
    #[test]
    fn a_greeting_without_its_line_end_is_none() {
        let mut helper = Helper::started();
        assert!(helper.says(GREETING.trim_end()).is_empty());
        let out = helper.after(GREETING_TIME);
        assert_eq!(ended(&out).kind(), HelperErrorKind::Unavailable);
    }

    #[test]
    fn another_protocol_version_is_unavailable() {
        let mut helper = Helper::started();
        let out = helper.says("- hello v=2 helper=0.9.0 sdk=34 caps=apps,keys nocaps=\n");
        let reason = ended(&out);
        assert_eq!(
            reason,
            &HelperError::Unavailable(Unavailable::OtherVersion { helper: 2 })
        );
        assert_eq!(
            reason.to_string(),
            "the helper cannot run on this TV: it speaks version 2 of the protocol, not 1"
        );
    }

    #[test]
    fn a_first_line_that_is_not_the_greeting_is_a_protocol_error() {
        for (line, kind) in [
            ("1 ok\n", "ok"),
            (FOREGROUND, "foreground"),
            (MEDIA, "media"),
            ("- media-gone id=1\n", "media-gone"),
        ] {
            let mut helper = Helper::started();
            let out = helper.says(line);
            assert_eq!(violation(&out), Violation::NotGreeted(kind), "{line}");
            assert_eq!(ended(&out).kind(), HelperErrorKind::Ended);
        }
        for line in ["Error: no such class\n", "\n", "- hello\n", "- hello v=1\n"] {
            let mut helper = Helper::started();
            let out = helper.says(line);
            assert!(matches!(violation(&out), Violation::Malformed(_)), "{line}");
        }
    }

    #[test]
    fn a_second_greeting_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let out = helper.says(GREETING);
        assert_eq!(violation(&out), Violation::SecondGreeting);
        let mut helper = Helper::greeted();
        let out = helper.says("- hello v=3\n");
        assert_eq!(violation(&out), Violation::SecondGreeting);
    }

    #[test]
    fn a_request_before_the_greeting_is_not_written() {
        let mut helper = Helper::started();
        let (id, out) = helper.request(Request::Apps);
        assert!(written(&out).is_empty());
        assert!(matches!(
            failure(&out, id),
            HelperError::Request(RequestError::NotAllowed(_))
        ));
        assert!(!helper.machine.has_ended());
    }
}

/// The process ends: before its greeting it cannot run, after it it ended.
mod the_exit_of_the_process {
    use super::*;

    #[test]
    fn an_exit_before_the_greeting_is_unavailable_with_code_and_error_text() {
        let mut helper = Helper::started();
        let text = b"uc-adb-helper: no context as the shell user: java.lang.SecurityException\n";
        assert!(helper.handle(Input::ErrorText(text)).is_empty());
        let out = helper.handle(Input::Exit(71));
        let reason = ended(&out);
        assert_eq!(reason.kind(), HelperErrorKind::Unavailable);
        assert_eq!(reason.exit_code(), Some(71));
        let kept = reason.error_text().expect("the error text");
        assert_eq!(kept.as_bytes(), text);
        assert_eq!(kept.total(), text.len());
        assert!(kept.text().contains("SecurityException"));
        // The text for a log names the kind and the exit code, and nothing the helper wrote.
        assert_eq!(
            reason.to_string(),
            "the helper cannot run on this TV: its process ended before its greeting \
             (exit code Some(71))"
        );
        let debug = format!("{reason:?}");
        assert!(
            !debug.contains("Security") && debug.contains("ErrorText(73 bytes)"),
            "{debug}"
        );
    }

    #[test]
    fn a_stream_closed_before_the_greeting_without_an_exit_code_is_unavailable() {
        let mut helper = Helper::started();
        let out = helper.handle(Input::StreamEnded(None));
        let reason = ended(&out);
        assert!(matches!(
            reason,
            HelperError::Unavailable(Unavailable::Exited { exit_code: None, error_text })
                if error_text.is_empty()
        ));
    }

    #[test]
    fn the_first_kibibyte_of_the_error_text_is_kept_and_the_rest_counted() {
        assert_eq!(ERROR_TEXT_MAX, 1024);
        let mut helper = Helper::started();
        helper.handle(Input::ErrorText(&[b'a'; 1000]));
        helper.handle(Input::ErrorText(&[b'b'; 100]));
        helper.handle(Input::ErrorText(&[b'c'; 100_000]));
        let out = helper.handle(Input::Exit(70));
        let text = ended(&out).error_text().expect("the error text").clone();
        assert_eq!(text.as_bytes().len(), ERROR_TEXT_MAX);
        assert_eq!(&text.as_bytes()[998..1002], b"aabb");
        assert_eq!(text.as_bytes()[1023], b'b');
        assert_eq!(text.total(), 101_100);
        assert_eq!(format!("{text:?}"), "ErrorText(101100 bytes)");
    }

    #[test]
    fn error_text_that_is_not_utf_8_is_kept_as_bytes() {
        let mut helper = Helper::started();
        helper.handle(Input::ErrorText(b"caf\xe9 \xff"));
        let out = helper.handle(Input::Exit(1));
        let text = ended(&out).error_text().expect("the error text");
        assert_eq!(text.as_bytes(), b"caf\xe9 \xff");
        assert_eq!(text.text(), "caf\u{fffd} \u{fffd}");
    }

    #[test]
    fn an_exit_while_it_runs_ends_every_request_and_the_helper() {
        for code in [Some(0), Some(70), Some(137), None] {
            let mut helper = Helper::greeted();
            let (apps, _) = helper.asks(Request::Apps);
            let (image, _) = helper.asks(image_request(AppImage::Icon));
            helper.handle(Input::ErrorText(
                b"uc-adb-helper: java.lang.IllegalStateException\n",
            ));
            let out = match code {
                Some(code) => helper.handle(Input::Exit(code)),
                None => helper.handle(Input::StreamEnded(None)),
            };
            let reason = ended(&out).clone();
            assert_eq!(reason.kind(), HelperErrorKind::Ended, "{code:?}");
            assert_eq!(reason.exit_code(), code);
            assert_eq!(reason.error_text().map(|text| text.total()), Some(47));
            assert_eq!(failure(&out, apps), &reason);
            assert_eq!(failure(&out, image), &reason);
            assert_eq!(out.len(), 3, "{out:?}");
            assert!(
                reason
                    .to_string()
                    .starts_with("the helper ended: its process ended")
            );
            assert!(!reason.to_string().contains("IllegalState"));
        }
    }

    #[test]
    fn nothing_comes_after_the_end() {
        let mut helper = Helper::greeted();
        let out = helper.handle(Input::Exit(0));
        let reason = ended(&out).clone();
        assert!(helper.says(FOREGROUND).is_empty());
        assert!(helper.handle(Input::StreamEnded(None)).is_empty());
        assert!(helper.handle(Input::Exit(1)).is_empty());
        assert!(helper.handle(Input::ErrorText(b"late")).is_empty());
        assert!(helper.handle(Input::Close).is_empty());
        assert!(helper.handle(Input::Shutdown).is_empty());
        assert!(helper.after(Duration::from_secs(3600)).is_empty());
        assert_eq!(helper.machine.deadline(), None);
        // A request is answered with the reason the helper ended for, and nothing is written.
        let (id, out) = helper.request(Request::Apps);
        assert_eq!(out.len(), 1);
        assert_eq!(failure(&out, id), &reason);
    }
}

/// Requests: written with a number, answered, at most 4 at once.
mod requests {
    use super::*;

    #[test]
    fn every_request_is_written_with_a_number_of_its_own() {
        let mut helper = Helper::greeted();
        let artwork = Request::Artwork {
            session: session(2),
            hash: ImageHash::parse("4c47cebb68883e35").expect("a hash"),
        };
        let image = Request::Image {
            package: "com.example.tv".to_owned(),
            activity: Some("com.example.tv.Main$Tv".to_owned()),
            kind: AppImage::Banner,
        };
        let cases = [
            (Request::Apps, "1 apps\n", "1 ok count=0\n"),
            (
                image,
                "2 image package=com.example.tv activity=com.example.tv.Main%24Tv kind=banner\n",
                "2 error code=not-found\n",
            ),
            (Request::Inputs, "3 inputs\n", "3 ok count=0\n"),
            (
                Request::Foreground,
                "4 foreground\n",
                "4 ok package= activity= interactive=0\n",
            ),
            (
                watch(true, false),
                "5 watch media=1 foreground=0\n",
                "5 ok\n",
            ),
            (
                artwork,
                "6 artwork id=2 hash=4c47cebb68883e35\n",
                "6 error code=gone\n",
            ),
            (Request::Ping, "7 ping\n", "7 ok\n"),
        ];
        for (request, line, reply) in cases {
            let (id, out) = helper.request(request);
            assert_eq!(written(&out), [line]);
            assert_eq!(out.len(), 1);
            let out = helper.says(reply);
            assert!(
                matches!(out[..], [Output::Answer(answered, _)] if answered == id),
                "{out:?}"
            );
        }
        assert_eq!(helper.machine.in_flight(), 0);
    }

    #[test]
    fn a_request_is_answered_with_its_value() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Foreground);
        let out = helper.says(&format!(
            "{n} ok package=com.example.tv activity=com.example.tv.Main interactive=1\n"
        ));
        let Ok(Reply::Foreground(foreground)) = answer(&out, id) else {
            panic!("no foreground: {out:?}");
        };
        let activity = foreground.activity.as_ref().expect("an activity");
        assert_eq!(activity.to_string(), "com.example.tv/com.example.tv.Main");
        assert!(foreground.in_use);

        let (id, n) = helper.asks(watch(true, true));
        let out = helper.says(&format!("{n} ok\n"));
        assert_eq!(answer(&out, id), &Ok(Reply::Done));
    }

    #[test]
    fn answers_come_in_any_order_and_in_pieces() {
        let mut helper = Helper::greeted();
        let (apps, a) = helper.asks(Request::Apps);
        let (inputs, i) = helper.asks(Request::Inputs);
        let (front, f) = helper.asks(Request::Foreground);
        let text = format!(
            "{}{}{f} ok package= activity= interactive=1\n{}{i} ok count=1\n{}{a} ok count=3\n",
            app_line(a, 1),
            input_line(i, 1),
            app_line(a, 2),
            app_line(a, 3),
        );
        // In one piece, and cut at every byte.
        let whole = helper.says(&text);
        assert_eq!(whole.len(), 3);
        assert!(matches!(answer(&whole, front), Ok(Reply::Foreground(_))));
        assert!(matches!(answer(&whole, inputs), Ok(Reply::Inputs(list)) if list.len() == 1));
        assert!(matches!(answer(&whole, apps), Ok(Reply::Apps(list)) if list.len() == 3));

        for cut in 1..text.len() {
            let mut helper = Helper::greeted();
            helper.asks(Request::Apps);
            helper.asks(Request::Inputs);
            helper.asks(Request::Foreground);
            let mut out = helper.says(&text[..cut]);
            out.extend(helper.says(&text[cut..]));
            assert_eq!(out, whole, "cut at {cut}");
        }
    }

    #[test]
    fn at_most_4_requests_wait_and_a_further_one_is_busy() {
        assert_eq!(REQUESTS_MAX, 4);
        let mut helper = Helper::greeted();
        let open: Vec<(u64, u32)> = (0..REQUESTS_MAX)
            .map(|_| helper.asks(Request::Apps))
            .collect();
        assert_eq!(helper.machine.in_flight(), 4);
        assert!(helper.machine.awaits_answer());

        let (id, out) = helper.request(Request::Inputs);
        assert_eq!(out.len(), 1, "nothing is written: {out:?}");
        assert_eq!(failure(&out, id), &HelperError::Request(RequestError::Busy));
        assert_eq!(failure(&out, id).kind(), HelperErrorKind::Request);
        assert_eq!(helper.machine.in_flight(), 4);

        // An answer frees a place.
        let out = helper.says(&format!("{} ok count=0\n", open[1].1));
        assert!(answer(&out, open[1].0).is_ok());
        let (_, number) = helper.asks(Request::Inputs);
        assert_eq!(number, 5, "a number is not used twice");
        assert_eq!(helper.machine.in_flight(), 4);
    }

    #[test]
    fn a_request_the_helper_fails_leaves_the_helper() {
        let mut helper = Helper::greeted();
        for (code, error) in [
            ("unknown", RequestError::Rejected),
            ("bad-request", RequestError::Rejected),
            ("unsupported", RequestError::Unsupported),
            ("not-found", RequestError::NotFound),
            ("too-large", RequestError::TooLarge),
            ("gone", RequestError::Gone),
            ("failed", RequestError::Failed),
        ] {
            let (id, n) = helper.asks(image_request(AppImage::Banner));
            let out = helper.says(&format!("{n} error code={code}\n"));
            assert_eq!(out.len(), 1);
            assert_eq!(failure(&out, id), &HelperError::Request(error), "{code}");
            assert!(!failure(&out, id).kind().ends_helper());
        }
        assert!(!helper.machine.has_ended());
        assert_eq!(helper.machine.in_flight(), 0);
    }

    /// The helper may fail a request after it began to answer it: Android threw meanwhile.
    #[test]
    fn a_failure_in_the_middle_of_an_answer_ends_the_request_alone() {
        let mut helper = Helper::greeted();
        let bytes = picture(10_000);
        let (id, n) = helper.asks(image_request(AppImage::Banner));
        let text = format!(
            "{}{n} data {}\n{n} error code=failed\n",
            announcement(n, "banner", &bytes),
            base64(&bytes[..DATA_MAX])
        );
        let out = helper.says(&text);
        assert_eq!(
            failure(&out, id),
            &HelperError::Request(RequestError::Failed)
        );
        assert!(!helper.machine.has_ended());
    }

    #[test]
    fn an_argument_that_is_not_allowed_is_not_written() {
        let mut helper = Helper::greeted();
        for (package, activity) in [
            ("", None),
            ("a b", None),
            ("a.b", Some("a/b")),
            ("a.b", Some("")),
        ] {
            let request = Request::Image {
                package: package.to_owned(),
                activity: activity.map(str::to_owned),
                kind: AppImage::Icon,
            };
            let (id, out) = helper.request(request);
            assert_eq!(out.len(), 1, "{out:?}");
            assert!(matches!(
                failure(&out, id),
                HelperError::Request(RequestError::NotAllowed(_))
            ));
        }
        // The helper is asked to exit by closing it.
        let (id, out) = helper.request(Request::Bye);
        assert!(matches!(
            failure(&out, id),
            HelperError::Request(RequestError::NotAllowed(_))
        ));
        assert_eq!(helper.machine.in_flight(), 0);
    }
}

/// What the greeting lists as missing is not asked for.
mod capabilities {
    use super::*;

    const WITHOUT_MEDIA: &str = "- hello v=1 helper=0.1.0 sdk=30 caps=apps,images,inputs,foreground \
        nocaps=media:no-permission,artwork:no-permission\n";
    const NOTHING: &str = "- hello v=1 helper=0.1.0 sdk=31 caps= nocaps=apps:error,images:error,\
        inputs:no-service,foreground:no-permission,media:no-api,artwork:no-api\n";

    fn unsupported(helper: &mut Helper, request: Request) {
        let kind = request.kind();
        let (id, out) = helper.request(request);
        assert_eq!(out.len(), 1, "{kind}: nothing is written: {out:?}");
        assert_eq!(
            failure(&out, id),
            &HelperError::Request(RequestError::Unsupported),
            "{kind}"
        );
    }

    #[test]
    fn a_request_for_a_missing_capability_is_unsupported_and_the_others_work() {
        let mut helper = Helper::greeted_with(WITHOUT_MEDIA);
        unsupported(&mut helper, watch(true, false));
        unsupported(&mut helper, watch(true, true));
        let artwork = Request::Artwork {
            session: session(1),
            hash: ImageHash::of(b"x"),
        };
        unsupported(&mut helper, artwork);
        // The others work, and the helper stays.
        helper.asks(Request::Apps);
        helper.asks(image_request(AppImage::Banner));
        helper.asks(Request::Inputs);
        helper.asks(watch(false, true));
        assert!(!helper.machine.has_ended());
    }

    #[test]
    fn a_helper_that_can_do_nothing_still_runs() {
        let mut helper = Helper::greeted_with(NOTHING);
        unsupported(&mut helper, Request::Apps);
        unsupported(&mut helper, image_request(AppImage::Icon));
        unsupported(&mut helper, Request::Inputs);
        unsupported(&mut helper, Request::Foreground);
        unsupported(&mut helper, watch(false, true));
        // To watch nothing needs nothing.
        helper.asks(watch(false, false));
        assert_eq!(helper.machine.in_flight(), 1);
    }

    /// The helper answers so for a capability it lost; the greeting did not say it.
    #[test]
    fn the_helpers_own_unsupported_is_the_same_error() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Inputs);
        let out = helper.says(&format!("{n} error code=unsupported\n"));
        assert_eq!(
            failure(&out, id),
            &HelperError::Request(RequestError::Unsupported)
        );
    }
}

/// Lists and their limits.
mod lists {
    use super::*;

    #[test]
    fn a_list_of_25_apps() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Apps);
        let mut text: String = (0..25).map(|index| app_line(n, index)).collect();
        text.push_str(&format!("{n} ok count=25\n"));
        let out = helper.says(&text);
        let Ok(Reply::Apps(apps)) = answer(&out, id) else {
            panic!("no apps: {out:?}");
        };
        assert_eq!(apps.len(), 25);
        assert_eq!(apps[7].component.package(), "com.example.a7");
        assert_eq!(apps[7].label, "App 7");
    }

    #[test]
    fn the_most_apps_and_inputs_are_taken() {
        assert_eq!((APPS_MAX, INPUTS_MAX), (512, 64));
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Apps);
        let mut text: String = (0..APPS_MAX).map(|index| app_line(n, index)).collect();
        text.push_str(&format!("{n} ok count={APPS_MAX}\n"));
        let out = helper.says(&text);
        assert!(matches!(answer(&out, id), Ok(Reply::Apps(apps)) if apps.len() == APPS_MAX));

        let (id, n) = helper.asks(Request::Inputs);
        let mut text: String = (0..INPUTS_MAX).map(|index| input_line(n, index)).collect();
        text.push_str(&format!("{n} ok count={INPUTS_MAX}\n"));
        let out = helper.says(&text);
        assert!(
            matches!(answer(&out, id), Ok(Reply::Inputs(inputs)) if inputs.len() == INPUTS_MAX)
        );
    }

    #[test]
    fn one_entry_more_than_a_list_may_have_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Apps);
        let text: String = (0..APPS_MAX).map(|index| app_line(n, index)).collect();
        assert!(helper.says(&text).is_empty());
        let out = helper.says(&app_line(n, APPS_MAX));
        let limit = APPS_MAX;
        assert_eq!(
            violation(&out),
            Violation::TooManyEntries {
                request: "apps",
                limit
            }
        );
        assert_eq!(failure(&out, id), ended(&out));

        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Inputs);
        let text: String = (0..=INPUTS_MAX).map(|index| input_line(n, index)).collect();
        let out = helper.says(&text);
        let limit = INPUTS_MAX;
        assert_eq!(
            violation(&out),
            Violation::TooManyEntries {
                request: "inputs",
                limit
            }
        );
    }

    #[test]
    fn a_list_that_ends_with_another_number_than_it_has_is_a_protocol_error() {
        for end in ["ok count=3", "ok count=1", "ok", "ok count=4294967295"] {
            let mut helper = Helper::greeted();
            let (_, n) = helper.asks(Request::Apps);
            let out = helper.says(&format!("{}{}{n} {end}\n", app_line(n, 1), app_line(n, 2)));
            assert_eq!(
                violation(&out),
                Violation::Count { request: "apps" },
                "{end}"
            );
        }
        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Inputs);
        let out = helper.says(&format!("{n} ok count=1\n"));
        assert_eq!(violation(&out), Violation::Count { request: "inputs" });
    }

    #[test]
    fn an_entry_of_another_list_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Apps);
        let out = helper.says(&input_line(n, 1));
        let unexpected = Violation::Unexpected {
            line: "input",
            request: "apps",
        };
        assert_eq!(violation(&out), unexpected);

        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Inputs);
        let out = helper.says(&app_line(n, 1));
        let unexpected = Violation::Unexpected {
            line: "app",
            request: "inputs",
        };
        assert_eq!(violation(&out), unexpected);
    }
}

/// What Android or an app says in a name is no reason to end the helper: the entry or the event
/// is left out and counted (review finding I1 of the change).
mod names_that_cannot_be_read {
    use super::*;

    /// An `app` line the helper wrote before the review for an odd app: a space in the package,
    /// a `/` or a control character in the activity.
    fn odd_app_line(number: u32, index: usize) -> String {
        let odd = [
            ("com.example%20a", "com.example.Main"),
            ("com.example.a", "com.example/Main"),
            ("com.example.a", "com.example.Main%0A"),
        ];
        let (package, activity) = odd[index % odd.len()];
        format!("{number} app package={package} activity={activity} label=Odd banner=0\n")
    }

    fn odd_input_line(number: u32) -> String {
        format!(
            "{number} input id=com.example/.S/HW1%1B%5B2J type=1007 state=0 label=x passthrough=1\n"
        )
    }

    #[test]
    fn an_app_with_a_name_that_cannot_be_read_is_left_out_of_its_list() {
        let mut helper = Helper::greeted();
        assert_eq!(helper.machine.unread(), 0);
        let (id, n) = helper.asks(Request::Apps);
        let text = format!(
            "{}{}{}{}{}{n} ok count=5\n",
            app_line(n, 1),
            odd_app_line(n, 0),
            odd_app_line(n, 1),
            app_line(n, 2),
            odd_app_line(n, 2),
        );
        let out = helper.says(&text);
        let Ok(Reply::Apps(apps)) = answer(&out, id) else {
            panic!("no apps: {out:?}");
        };
        let packages: Vec<_> = apps.iter().map(|app| app.component.package()).collect();
        assert_eq!(packages, ["com.example.a1", "com.example.a2"]);
        assert_eq!(helper.machine.unread(), 3);
        assert!(!helper.machine.has_ended());
        // The helper goes on.
        let (id, n) = helper.asks(Request::Apps);
        let out = helper.says(&format!("{n} ok count=0\n"));
        assert_eq!(answer(&out, id), &Ok(Reply::Apps(Vec::new())));
    }

    #[test]
    fn an_input_with_an_identifier_that_cannot_be_read_is_left_out_of_its_list() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Inputs);
        let text = format!("{}{}{n} ok count=2\n", odd_input_line(n), input_line(n, 2));
        let out = helper.says(&text);
        let Ok(Reply::Inputs(inputs)) = answer(&out, id) else {
            panic!("no inputs: {out:?}");
        };
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].id, "com.example.tvinput/.Hdmi/HW2");
        assert_eq!(helper.machine.unread(), 1);
    }

    /// The helper counts the lines it wrote: the end of the list names them all.
    #[test]
    fn the_end_of_a_list_counts_the_entries_that_were_left_out() {
        for end in ["ok count=1", "ok count=3", "ok"] {
            let mut helper = Helper::greeted();
            let (_, n) = helper.asks(Request::Apps);
            let text = format!("{}{}{n} {end}\n", app_line(n, 1), odd_app_line(n, 0));
            let out = helper.says(&text);
            assert_eq!(
                violation(&out),
                Violation::Count { request: "apps" },
                "{end}"
            );
        }
    }

    #[test]
    fn an_entry_that_is_left_out_counts_for_the_most_entries_of_a_list() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Apps);
        let mut text: String = (0..APPS_MAX).map(|index| odd_app_line(n, index)).collect();
        text.push_str(&format!("{n} ok count={APPS_MAX}\n"));
        let out = helper.says(&text);
        assert_eq!(answer(&out, id), &Ok(Reply::Apps(Vec::new())));
        assert_eq!(helper.machine.unread(), APPS_MAX as u64);

        for last in [odd_app_line, app_line] {
            let mut helper = Helper::greeted();
            let (_, n) = helper.asks(Request::Apps);
            let text: String = (0..APPS_MAX).map(|index| odd_app_line(n, index)).collect();
            assert!(helper.says(&text).is_empty());
            let out = helper.says(&last(n, APPS_MAX));
            let limit = APPS_MAX;
            assert_eq!(
                violation(&out),
                Violation::TooManyEntries {
                    request: "apps",
                    limit
                }
            );
        }

        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Inputs);
        let text: String = (0..=INPUTS_MAX).map(|_| odd_input_line(n)).collect();
        let limit = INPUTS_MAX;
        assert_eq!(
            violation(&helper.says(&text)),
            Violation::TooManyEntries {
                request: "inputs",
                limit
            }
        );
    }

    #[test]
    fn a_session_with_a_package_that_cannot_be_read_is_not_told() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(watch(true, false));
        let odd = "- media id=3 rank=0 package=com.example%0A.music state=3 position=0 \
                   updated=0 now=1 speed=1 title=Odd\n";
        let out = helper.says(&format!("{n} ok\n{odd}{MEDIA}{odd}- media-gone id=3\n"));
        assert_eq!(answer(&out, id), &Ok(Reply::Done));
        let events = events(&out);
        // The session that was left out is still told as gone: a caller does not know it.
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(events[0], Event::Media(media) if media.id == session(2)));
        assert_eq!(events[1], &Event::MediaGone(session(3)));
        assert_eq!(helper.machine.unread(), 2);
        assert!(!helper.machine.has_ended());
    }

    #[test]
    fn an_app_in_front_without_an_activity_is_none() {
        let mut helper = Helper::greeted();
        let out = helper.says("- foreground package=com.example.tv activity= interactive=1\n");
        assert!(
            matches!(events(&out)[..], [Event::Foreground(front)] if front.activity.is_none() && front.in_use),
            "{out:?}"
        );
        let (id, n) = helper.asks(Request::Foreground);
        let out = helper.says(&format!(
            "{n} ok package=com.example.tv activity= interactive=1\n"
        ));
        assert!(
            matches!(answer(&out, id), Ok(Reply::Foreground(front)) if front.activity.is_none() && front.in_use),
            "{out:?}"
        );
        // None of the two is an entry or an event that was left out.
        assert_eq!(helper.machine.unread(), 0);
        assert!(!helper.machine.has_ended());
    }

    /// The form of a line still ends the helper, whatever its names are.
    #[test]
    fn an_entry_that_is_left_out_has_to_belong_to_its_list() {
        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Inputs);
        let unexpected = Violation::Unexpected {
            line: "app",
            request: "inputs",
        };
        assert_eq!(violation(&helper.says(&odd_app_line(n, 0))), unexpected);

        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Apps);
        let unexpected = Violation::Unexpected {
            line: "input",
            request: "apps",
        };
        assert_eq!(violation(&helper.says(&odd_input_line(n))), unexpected);

        let mut helper = Helper::greeted();
        let out = helper.says(&odd_app_line(9, 0));
        assert_eq!(violation(&out), Violation::NotOpen("app"));

        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Apps);
        let out = helper.says(&format!("{n} app package=a%20b activity=a.b.C label=x\n"));
        assert_eq!(violation(&out), Violation::Malformed("app"));
    }
}

/// Images: their bytes in `data` lines, checked against the announced size and hash.
mod images {
    use super::*;

    #[test]
    fn an_image_in_several_data_lines() {
        let mut helper = Helper::greeted();
        let bytes = picture(3 * DATA_MAX + 17);
        let (id, n) = helper.asks(image_request(AppImage::Banner));
        let out = helper.says(&image_answer(n, "banner", &bytes));
        let Ok(Reply::Image(image)) = answer(&out, id) else {
            panic!("no image: {out:?}");
        };
        assert_eq!(image.kind, ImageKind::Banner);
        assert_eq!(image.format, ImageFormat::Png);
        assert_eq!((image.width, image.height), (320, 180));
        assert_eq!(image.bytes, bytes);
        assert_eq!(image.hash, ImageHash::of(&bytes));
    }

    #[test]
    fn the_largest_image_is_taken() {
        assert_eq!(IMAGE_MAX, 128 * 1024);
        let mut helper = Helper::greeted();
        let bytes = picture(IMAGE_MAX);
        let (id, n) = helper.asks(image_request(AppImage::Icon));
        let out = helper.says(&image_answer(n, "icon", &bytes));
        assert!(
            matches!(answer(&out, id), Ok(Reply::Image(image)) if image.bytes.len() == IMAGE_MAX)
        );
    }

    #[test]
    fn artwork_is_the_image_of_the_hash_that_was_asked_for() {
        let mut helper = Helper::greeted();
        let bytes = picture(6149);
        let hash = ImageHash::of(&bytes);
        let (id, n) = helper.asks(Request::Artwork {
            session: session(2),
            hash,
        });
        let out = helper.says(&image_answer(n, "artwork", &bytes));
        assert!(matches!(
            answer(&out, id),
            Ok(Reply::Image(image)) if image.kind == ImageKind::Artwork && image.hash == hash
        ));

        // Another image than the one asked for.
        let other = picture(100);
        let (_, n) = helper.asks(Request::Artwork {
            session: session(2),
            hash,
        });
        let out = helper.says(&announcement(n, "artwork", &other));
        assert_eq!(
            violation(&out),
            Violation::Image("another hash than was asked for")
        );
    }

    #[test]
    fn an_image_announced_over_the_limit_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(image_request(AppImage::Banner));
        let out = helper.says(&format!(
            "{n} image kind=banner format=png width=320 height=180 size={} hash=4c47cebb68883e35\n",
            IMAGE_MAX + 1
        ));
        assert_eq!(violation(&out), Violation::Malformed("image"));
        assert_eq!(failure(&out, id), ended(&out));
    }

    #[test]
    fn more_bytes_than_announced_are_a_protocol_error() {
        let mut helper = Helper::greeted();
        let bytes = picture(DATA_MAX + 10);
        let (_, n) = helper.asks(image_request(AppImage::Banner));
        // Announced with ten bytes less than are sent.
        let announced = announcement(n, "banner", &bytes[..DATA_MAX]);
        assert!(helper.says(&announced).is_empty());
        let first = format!("{n} data {}\n", base64(&bytes[..DATA_MAX]));
        assert!(helper.says(&first).is_empty());
        let out = helper.says(&format!("{n} data {}\n", base64(&bytes[DATA_MAX..])));
        assert_eq!(
            violation(&out),
            Violation::Image("more bytes than announced")
        );
    }

    #[test]
    fn fewer_bytes_than_announced_are_a_protocol_error() {
        let mut helper = Helper::greeted();
        let bytes = picture(1000);
        let (_, n) = helper.asks(image_request(AppImage::Banner));
        let text = format!(
            "{}{n} data {}\n{n} ok\n",
            announcement(n, "banner", &bytes),
            base64(&bytes[..999])
        );
        let out = helper.says(&text);
        assert_eq!(
            violation(&out),
            Violation::Image("fewer bytes than announced")
        );
    }

    #[test]
    fn bytes_with_another_hash_than_announced_are_a_protocol_error() {
        let mut helper = Helper::greeted();
        let bytes = picture(1000);
        let mut changed = bytes.clone();
        changed[500] ^= 1;
        let (id, n) = helper.asks(image_request(AppImage::Banner));
        let text = format!(
            "{}{}{n} ok\n",
            announcement(n, "banner", &bytes),
            data_lines(n, &changed)
        );
        let out = helper.says(&text);
        assert_eq!(
            violation(&out),
            Violation::Image("bytes that do not have the announced hash")
        );
        assert_eq!(failure(&out, id), ended(&out));
    }

    #[test]
    fn an_image_that_is_not_the_answer_to_its_request_is_a_protocol_error() {
        let bytes = picture(100);
        let cases: [(Request, String, Violation); 6] = [
            (
                image_request(AppImage::Banner),
                announcement(1, "icon", &bytes),
                Violation::Image("another kind than was asked for"),
            ),
            (
                image_request(AppImage::Icon),
                announcement(1, "artwork", &bytes),
                Violation::Image("another kind than was asked for"),
            ),
            (
                image_request(AppImage::Banner),
                format!("{0}{0}", announcement(1, "banner", &bytes)),
                Violation::Image("a second announcement"),
            ),
            (
                image_request(AppImage::Banner),
                data_lines(1, &bytes),
                Violation::Image("bytes before its announcement"),
            ),
            (
                image_request(AppImage::Banner),
                "1 ok\n".to_owned(),
                Violation::Image("no announcement before the end"),
            ),
            (
                Request::Apps,
                announcement(1, "banner", &bytes),
                Violation::Unexpected {
                    line: "image",
                    request: "apps",
                },
            ),
        ];
        for (request, text, expected) in cases {
            let mut helper = Helper::greeted();
            let (_, n) = helper.asks(request);
            assert_eq!(n, 1);
            let out = helper.says(&text);
            assert_eq!(violation(&out), expected);
        }
    }

    #[test]
    fn an_image_nobody_asked_for_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let out = helper.says(&announcement(9, "banner", &picture(10)));
        assert_eq!(violation(&out), Violation::NotOpen("image"));
    }
}

/// What the helper says by itself.
mod events {
    use super::*;

    #[test]
    fn events_come_out_in_their_order() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(watch(true, true));
        let text = format!("{n} ok\n{FOREGROUND}{MEDIA}- media-gone id=2\n");
        let out = helper.says(&text);
        assert_eq!(answer(&out, id), &Ok(Reply::Done));
        let events = events(&out);
        assert_eq!(events.len(), 3);
        assert!(matches!(events[0], Event::Foreground(front) if front.in_use));
        let Event::Media(media) = events[1] else {
            panic!("no media: {events:?}");
        };
        assert_eq!(media.id, session(2));
        assert_eq!(media.title.as_deref(), Some("A Title"));
        assert_eq!(media.position_now(), Some(Duration::from_millis(2000)));
        assert_eq!(events[2], &Event::MediaGone(session(2)));
    }

    /// The layer holds one event at a time: the machine stops after each.
    #[test]
    fn the_machine_stops_after_an_event_and_leaves_the_rest() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Apps);
        let text = format!(
            "{}{FOREGROUND}{}{MEDIA}{n} ok count=2\n",
            app_line(n, 1),
            app_line(n, 2)
        );
        let mut bytes = text.as_bytes();
        let now = helper.now;

        let out = helper.machine.receive(&mut bytes, now);
        assert!(
            matches!(out[..], [Output::Event(Event::Foreground(_))]),
            "{out:?}"
        );
        assert!(bytes.starts_with(app_line(n, 2).as_bytes()));

        let out = helper.machine.receive(&mut bytes, now);
        assert!(
            matches!(out[..], [Output::Event(Event::Media(_))]),
            "{out:?}"
        );
        assert_eq!(bytes, format!("{n} ok count=2\n").as_bytes());

        let out = helper.machine.receive(&mut bytes, now);
        assert!(bytes.is_empty());
        assert!(matches!(answer(&out, id), Ok(Reply::Apps(apps)) if apps.len() == 2));
    }

    #[test]
    fn events_do_not_keep_a_request_waiting() {
        let mut helper = Helper::greeted();
        assert!(!helper.machine.awaits_answer());
        assert_eq!(events(&helper.says(MEDIA)).len(), 1);
        assert!(!helper.machine.awaits_answer());
        let (_, n) = helper.asks(Request::Foreground);
        assert!(helper.machine.awaits_answer());
        helper.says(&format!("{n} ok package= activity= interactive=0\n"));
        assert!(!helper.machine.awaits_answer());
    }

    #[test]
    fn an_event_that_cannot_be_read_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let out = helper.says("- media id=1 rank=0 package=a.b state=3\n");
        assert_eq!(violation(&out), Violation::Malformed("media"));
        let mut helper = Helper::greeted();
        let out = helper.says("- volume level=3\n");
        assert_eq!(
            violation(&out),
            Violation::Malformed("a line of an unknown kind")
        );
    }
}

/// The client's sign of life, and a helper that does not answer.
mod liveness {
    use super::*;

    #[test]
    fn a_ping_is_written_after_30_seconds_without_a_line() {
        assert_eq!(PING_AFTER, Duration::from_secs(30));
        let mut helper = Helper::greeted();
        assert!(helper.after(PING_AFTER - MS).is_empty());
        let out = helper.after(MS);
        assert_eq!(written(&out), ["1 ping\n"]);
        assert_eq!(out.len(), 1);
        // It is not one of the caller's requests, but its answer is awaited.
        assert_eq!(helper.machine.in_flight(), 0);
        assert!(helper.machine.awaits_answer());
        assert_eq!(helper.machine.deadline(), Some(helper.now + ANSWER_TIME));

        assert!(helper.says("1 ok\n").is_empty());
        assert!(!helper.machine.awaits_answer());
        assert_eq!(helper.machine.deadline(), Some(helper.now + PING_AFTER));
    }

    /// A quiet helper: no request for five minutes, and a line at least every 30 seconds.
    #[test]
    fn a_quiet_helper_is_kept_by_the_pings() {
        let mut helper = Helper::greeted();
        let start = helper.now;
        let mut pings = 0;
        while helper.now < start + Duration::from_secs(300) {
            let before = helper.now;
            let out = helper.at_the_deadline();
            assert!(helper.now - before <= PING_AFTER);
            let [Output::Write(line)] = &out[..] else {
                panic!("no ping: {out:?}");
            };
            pings += 1;
            assert_eq!(line, &format!("{pings} ping\n"));
            // The helper answers after a moment.
            helper.now += 20 * MS;
            assert!(helper.says(&format!("{pings} ok\n")).is_empty());
        }
        assert_eq!(pings, 10);
        assert!(!helper.machine.has_ended());
    }

    #[test]
    fn a_line_written_puts_the_ping_off() {
        let mut helper = Helper::greeted();
        helper.now += 20 * SECOND;
        let (_, n) = helper.asks(Request::Foreground);
        helper.now += SECOND;
        helper.says(&format!("{n} ok package= activity= interactive=1\n"));
        // 30 s after the request, not after the greeting or the answer.
        assert_eq!(
            helper.machine.deadline(),
            Some(helper.now + PING_AFTER - SECOND)
        );
        assert!(helper.after(PING_AFTER - SECOND - MS).is_empty());
        assert_eq!(written(&helper.after(MS)), ["2 ping\n"]);
    }

    /// The ping does not take a place of the caller's requests.
    #[test]
    fn four_requests_are_taken_while_the_ping_waits() {
        let mut helper = Helper::greeted();
        assert_eq!(written(&helper.after(PING_AFTER)).len(), 1);
        for _ in 0..REQUESTS_MAX {
            helper.asks(Request::Apps);
        }
        let (id, out) = helper.request(Request::Apps);
        assert_eq!(failure(&out, id), &HelperError::Request(RequestError::Busy));
    }

    #[test]
    fn a_ping_without_an_answer_in_15_seconds_ends_the_helper() {
        assert_eq!(ANSWER_TIME, Duration::from_secs(15));
        let mut helper = Helper::greeted();
        helper.after(PING_AFTER);
        assert!(helper.after(ANSWER_TIME - MS).is_empty());
        let out = helper.after(MS);
        let reason = ended(&out);
        let expected = Ended::NoAnswer {
            request: "ping",
            limit: ANSWER_TIME,
        };
        assert_eq!(reason, &HelperError::Ended(expected));
        assert_eq!(reason.kind(), HelperErrorKind::Ended);
        assert_eq!(
            reason.to_string(),
            "the helper ended: no answer to \"ping\" within 15s"
        );
    }

    #[test]
    fn a_ping_the_helper_fails_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        helper.after(PING_AFTER);
        let out = helper.says("1 error code=failed\n");
        let unexpected = Violation::Unexpected {
            line: "error",
            request: "ping",
        };
        assert_eq!(violation(&out), unexpected);
    }

    #[test]
    fn a_request_without_an_answer_in_15_seconds_ends_the_helper() {
        let mut helper = Helper::greeted();
        let (apps, n) = helper.asks(Request::Apps);
        helper.now += 10 * SECOND;
        let (inputs, _) = helper.asks(Request::Inputs);
        // Entries alone do not answer it.
        assert!(helper.says(&app_line(n, 1)).is_empty());
        assert_eq!(helper.machine.deadline(), Some(helper.now + 5 * SECOND));
        assert!(helper.after(5 * SECOND - MS).is_empty());
        let out = helper.after(MS);
        let reason = ended(&out).clone();
        let expected = Ended::NoAnswer {
            request: "apps",
            limit: ANSWER_TIME,
        };
        assert_eq!(reason, HelperError::Ended(expected));
        // Every request that waits ends with it.
        assert_eq!(failure(&out, apps), &reason);
        assert_eq!(failure(&out, inputs), &reason);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn an_answer_in_time_takes_its_limit_away() {
        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Apps);
        helper.now += ANSWER_TIME - MS;
        helper.says(&format!("{n} ok count=0\n"));
        assert!(helper.after(MS).is_empty());
        // The next thing due is the ping, 30 s after the request was written.
        assert!(helper.after(ANSWER_TIME - MS).is_empty());
        assert_eq!(written(&helper.after(MS)), ["2 ping\n"]);
        assert!(!helper.machine.has_ended());
    }
}

/// Every way a line can break the protocol ends the helper, and the connection is not touched.
mod protocol_errors {
    use super::*;

    #[test]
    fn a_line_that_does_not_end_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let (id, _) = helper.asks(Request::Apps);
        assert!(helper.writes(&vec![b'a'; LINE_MAX - 1]).is_empty());
        let out = helper.writes(b"a");
        assert_eq!(violation(&out), Violation::LineTooLong);
        assert_eq!(failure(&out, id), ended(&out));
        assert_eq!(ended(&out).kind(), HelperErrorKind::Ended);
        assert_eq!(
            ended(&out).to_string(),
            "the helper ended: protocol error: a line over 16 KiB"
        );
    }

    #[test]
    fn a_byte_that_is_not_printable_ascii_is_a_protocol_error() {
        for bytes in [
            &b"- media-gone id=1\r\n"[..],
            b"1 ok\0\n",
            b"\xff",
            b"- foreground \xc3\xa9\n",
        ] {
            let mut helper = Helper::greeted();
            let out = helper.writes(bytes);
            assert_eq!(violation(&out), Violation::NotPrintable, "{bytes:?}");
        }
    }

    #[test]
    fn a_line_that_cannot_be_read_is_a_protocol_error() {
        for (line, kind) in [
            ("\n", "no line of the protocol"),
            ("ok\n", "no line of the protocol"),
            ("1  ok\n", "no line of the protocol"),
            ("1 pong\n", "a line of an unknown kind"),
            ("1 ok count=x\n", "ok"),
            ("1 error code=busy\n", "error"),
            ("1 app package=a.b\n", "app"),
            ("1 data ====\n", "data"),
        ] {
            let mut helper = Helper::greeted();
            helper.asks(Request::Apps);
            let out = helper.says(line);
            assert_eq!(violation(&out), Violation::Malformed(kind), "{line:?}");
        }
    }

    #[test]
    fn an_answer_to_a_request_that_is_not_open_is_a_protocol_error() {
        // Never asked, and asked and answered already.
        let mut helper = Helper::greeted();
        let out = helper.says("1 ok\n");
        assert_eq!(violation(&out), Violation::NotOpen("ok"));

        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Apps);
        helper.says(&format!("{n} ok count=0\n"));
        let out = helper.says(&format!("{n} ok count=0\n"));
        assert_eq!(violation(&out), Violation::NotOpen("ok"));

        let mut helper = Helper::greeted();
        helper.asks(Request::Apps);
        let out = helper.says(&app_line(2, 1));
        assert_eq!(violation(&out), Violation::NotOpen("app"));
        let mut helper = Helper::greeted();
        let out = helper.says("7 error code=failed\n");
        assert_eq!(violation(&out), Violation::NotOpen("error"));
    }

    #[test]
    fn an_end_without_what_the_request_asked_for_is_a_protocol_error() {
        let mut helper = Helper::greeted();
        let (_, n) = helper.asks(Request::Foreground);
        let out = helper.says(&format!("{n} ok\n"));
        assert_eq!(
            violation(&out),
            Violation::Incomplete {
                request: "foreground"
            }
        );
    }

    #[test]
    fn lines_before_the_broken_one_are_taken() {
        let mut helper = Helper::greeted();
        let (id, n) = helper.asks(Request::Foreground);
        let out = helper.says(&format!(
            "{n} ok package= activity= interactive=1\n{FOREGROUND}garbage\n{MEDIA}"
        ));
        assert!(answer(&out, id).is_ok());
        assert_eq!(
            events(&out).len(),
            1,
            "nothing is read after the broken line"
        );
        assert_eq!(
            violation(&out),
            Violation::Malformed("no line of the protocol")
        );
    }
}

/// The stream of the command ends for a reason of the client.
mod the_end_of_the_stream {
    use super::*;

    #[test]
    fn the_end_of_the_connection_is_the_connections_error() {
        let lost = Error::Lost(Box::new(Error::ConnectionClosed));
        let protocol = Error::Protocol(ProtocolError::EmptyExit { stream: 3 });
        for error in [lost, Error::Idle(25 * SECOND), protocol, Error::Closed] {
            for greeted in [false, true] {
                let mut helper = if greeted {
                    Helper::greeted()
                } else {
                    Helper::started()
                };
                let out = helper.handle(Input::StreamEnded(Some(error.clone())));
                let reason = ended(&out);
                assert_eq!(reason, &HelperError::Connection(error.clone()));
                assert_eq!(reason.kind(), HelperErrorKind::Connection);
            }
        }
        // The connection's own kind is inside.
        let reason = HelperError::Connection(Error::Idle(25 * SECOND));
        assert!(
            matches!(&reason, HelperError::Connection(error) if error.kind() == ErrorKind::Lost)
        );
        assert_eq!(
            reason.to_string(),
            "the ADB connection ended: nothing received from the TV for 25s"
        );
    }

    /// A line the TV did not take in time closes the stream, not the connection.
    #[test]
    fn the_end_of_the_stream_alone_is_an_ended_helper() {
        let no_answer = Error::NoAnswer(10 * SECOND, "a write on a stream");
        for error in [no_answer, Error::StreamClosed, Error::Cancelled] {
            let mut helper = Helper::greeted();
            let (id, _) = helper.asks(Request::Apps);
            let out = helper.handle(Input::StreamEnded(Some(error.clone())));
            let reason = ended(&out);
            assert_eq!(reason, &HelperError::Ended(Ended::Stream(error)));
            assert_eq!(reason.kind(), HelperErrorKind::Ended);
            assert_eq!(failure(&out, id), reason);
        }
    }
}

/// The caller closes or drops the helper.
mod closing {
    use super::*;

    #[test]
    fn a_close_asks_the_helper_to_exit_and_ends_the_requests_as_closed() {
        let mut helper = Helper::greeted();
        let (apps, _) = helper.asks(Request::Apps);
        let (image, _) = helper.asks(image_request(AppImage::Icon));
        let out = helper.handle(Input::Close);
        assert_eq!(failure(&out, apps), &HelperError::Closed);
        assert_eq!(failure(&out, image), &HelperError::Closed);
        assert_eq!(failure(&out, apps).kind(), HelperErrorKind::Closed);
        assert_eq!(written(&out), ["3 bye\n"]);
        assert_eq!(out.len(), 3);
        assert!(!helper.machine.has_ended());
        assert!(helper.machine.awaits_answer());
        assert_eq!(helper.machine.deadline(), Some(helper.now + CLOSE_TIME));

        // What it still writes is dropped, the answers to the requests that were open too.
        assert!(
            helper
                .says(&format!("1 ok count=0\n{FOREGROUND}3 ok\n"))
                .is_empty()
        );
        let out = helper.handle(Input::Exit(0));
        assert_eq!(out, [Output::End(HelperError::Closed)]);
    }

    #[test]
    fn a_helper_that_does_not_exit_is_closed_after_2_seconds() {
        assert_eq!(CLOSE_TIME, Duration::from_secs(2));
        let mut helper = Helper::greeted();
        helper.handle(Input::Close);
        assert!(helper.after(CLOSE_TIME - MS).is_empty());
        assert_eq!(helper.after(MS), [Output::End(HelperError::Closed)]);
    }

    #[test]
    fn whatever_happens_after_a_close_the_helper_ends_as_closed() {
        let ends: [fn(&mut Helper) -> Vec<Output>; 6] = [
            |helper| helper.handle(Input::Exit(70)),
            |helper| helper.handle(Input::StreamEnded(None)),
            |helper| helper.handle(Input::StreamEnded(Some(Error::StreamClosed))),
            |helper| helper.handle(Input::StreamEnded(Some(Error::Idle(SECOND)))),
            |helper| helper.writes(b"\xff\n"),
            |helper| helper.handle(Input::Shutdown),
        ];
        for end in ends {
            let mut helper = Helper::greeted();
            helper.handle(Input::Close);
            assert_eq!(end(&mut helper), [Output::End(HelperError::Closed)]);
        }
    }

    #[test]
    fn a_request_after_a_close_is_closed() {
        let mut helper = Helper::greeted();
        helper.handle(Input::Close);
        let (id, out) = helper.request(Request::Apps);
        assert_eq!(out.len(), 1);
        assert_eq!(failure(&out, id), &HelperError::Closed);
        // A second close changes nothing.
        assert!(helper.handle(Input::Close).is_empty());
    }

    #[test]
    fn a_close_before_the_greeting_ends_the_helper_at_once() {
        let mut helper = Helper::started();
        assert_eq!(
            helper.handle(Input::Close),
            [Output::End(HelperError::Closed)]
        );
    }

    #[test]
    fn a_dropped_helper_ends_at_once_and_nothing_is_written() {
        let mut helper = Helper::greeted();
        let (id, _) = helper.asks(Request::Inputs);
        let out = helper.handle(Input::Shutdown);
        assert_eq!(failure(&out, id), &HelperError::Closed);
        assert_eq!(ended(&out), &HelperError::Closed);
        assert!(written(&out).is_empty());
        assert!(HelperErrorKind::Closed.ends_helper());
    }
}

/// The kinds of design D16.
#[test]
fn every_error_has_the_kind_of_the_design() {
    let cases = [
        (
            HelperError::Connection(Error::ConnectionClosed),
            HelperErrorKind::Connection,
        ),
        (
            HelperError::Unavailable(Unavailable::NotSupported),
            HelperErrorKind::Unavailable,
        ),
        (
            HelperError::Unavailable(Unavailable::Install(Error::FileNotWritten {
                exit_code: Some(1),
            })),
            HelperErrorKind::Unavailable,
        ),
        (
            HelperError::Unavailable(Unavailable::Start(Error::StreamRefused)),
            HelperErrorKind::Unavailable,
        ),
        (
            HelperError::Unavailable(Unavailable::NoGreeting(GREETING_TIME)),
            HelperErrorKind::Unavailable,
        ),
        (
            HelperError::Unavailable(Unavailable::OtherVersion { helper: 2 }),
            HelperErrorKind::Unavailable,
        ),
        (
            HelperError::Ended(Ended::Protocol(Violation::LineTooLong)),
            HelperErrorKind::Ended,
        ),
        (
            HelperError::Ended(Ended::Stream(Error::StreamClosed)),
            HelperErrorKind::Ended,
        ),
        (
            HelperError::Request(RequestError::Busy),
            HelperErrorKind::Request,
        ),
        (
            HelperError::Request(RequestError::Gone),
            HelperErrorKind::Request,
        ),
        (HelperError::Closed, HelperErrorKind::Closed),
    ];
    for (error, kind) in cases {
        assert_eq!(error.kind(), kind, "{error}");
        assert_eq!(kind.ends_helper(), kind != HelperErrorKind::Request);
        assert_eq!(error.exit_code(), None);
        assert!(error.error_text().is_none());
    }
    assert_eq!(
        HelperError::Unavailable(Unavailable::NotSupported).to_string(),
        "the helper cannot run on this TV: the TV has no separated command output (shell_v2)"
    );
    assert_eq!(
        HelperError::Request(RequestError::NotFound).to_string(),
        "the request failed: not found"
    );
    assert_eq!(
        HelperError::Closed.to_string(),
        "the helper was closed by the caller"
    );
}

/// The debug output of the machine holds nothing a helper sent.
#[test]
fn the_debug_output_of_the_machine_shows_no_line() {
    let mut helper = Helper::greeted();
    helper.asks(Request::Apps);
    helper.says("1 app package=a.b activity=a.b.C label=qx7secret banner=1\n- media id=1 qx7");
    helper.handle(Input::ErrorText(b"qx7secret"));
    let text = format!("{:?}", helper.machine);
    assert!(!text.contains("qx7"), "{text}");
    assert!(
        text.contains("running") && text.contains("ErrorText(9 bytes)"),
        "{text}"
    );
}

/// Android's system process is gone before the helper greeted: an end that passes, and not a
/// TV that cannot run the helper.
#[test]
fn an_exit_before_the_greeting_because_the_system_process_is_gone_is_an_end() {
    for (exit_code, unavailable) in [(69, false), (70, true), (71, true), (1, true)] {
        let mut helper = Helper::started();
        helper.handle(Input::ErrorText(b"uc-adb-helper: a reason\n"));
        let out = helper.handle(Input::Exit(exit_code));
        let [Output::End(reason)] = &out[..] else {
            panic!("no end: {out:?}");
        };
        let kind = if unavailable {
            HelperErrorKind::Unavailable
        } else {
            HelperErrorKind::Ended
        };
        assert_eq!(reason.kind(), kind, "{exit_code}");
        assert_eq!(reason.exit_code(), Some(exit_code));
        assert!(reason.error_text().is_some());
    }
}

/// Review finding M1: what the machine is given and what it asks to write showed the helper's
/// error text and the line; a caller that prints them at a fault would log them.
#[test]
fn the_debug_output_of_an_input_and_an_output_shows_no_text() {
    let input = format!("{:?}", Input::ErrorText(b"qx7secret"));
    assert_eq!(input, "ErrorText(9 bytes)");
    let mut helper = Helper::greeted();
    let out = helper.handle(Input::Request(
        7,
        Request::Image {
            package: "com.example.qx7secret".to_owned(),
            activity: None,
            kind: AppImage::Banner,
        },
    ));
    let text = format!("{out:?}");
    assert_eq!(text, "[Write(image, 50 bytes)]");
    assert_eq!(format!("{:?}", Input::Tick), "Tick");
    assert_eq!(format!("{:?}", Input::Exit(70)), "Exit(70)");
}

/// What a helper does in a property test.
#[derive(Debug, Clone)]
enum Step {
    /// It writes these bytes.
    Says(Vec<u8>),
    ErrorText(Vec<u8>),
    Request(u8),
    Tick(u16),
    Exit(u8),
    StreamEnded,
    Close,
}

/// Lines a helper may write for the requests 1 to 6, valid ones and ones that are nearly.
fn a_line() -> impl Strategy<Value = Vec<u8>> {
    let number = 1..7_u32;
    let image = picture(40);
    let announcement = move |n: u32, kind: &str| announcement(n, kind, &image);
    prop_oneof![
        Just(GREETING.to_owned()),
        Just(FOREGROUND.to_owned()),
        Just(MEDIA.to_owned()),
        Just("- media-gone id=2\n".to_owned()),
        number.clone().prop_map(|n| format!("{n} ok\n")),
        (number.clone(), 0..3_u32).prop_map(|(n, count)| format!("{n} ok count={count}\n")),
        number
            .clone()
            .prop_map(|n| format!("{n} ok package= activity= interactive=1\n")),
        number
            .clone()
            .prop_map(|n| format!("{n} error code=failed\n")),
        number.clone().prop_map(|n| app_line(n, 1)),
        number.clone().prop_map(|n| input_line(n, 1)),
        // Names the crate does not take: left out, and no end of the helper.
        number.clone().prop_map(|n| format!(
            "{n} app package=com.example%20a activity=a.Main%0A label=x banner=0\n"
        )),
        number.clone().prop_map(|n| format!(
            "{n} input id=a/.S/HW1%1B type=1007 state=0 label=x passthrough=1\n"
        )),
        Just(
            "- media id=3 rank=0 package= state=0 position=-1 updated=0 now=1 speed=0\n".to_owned()
        ),
        Just("- foreground package=com.example.tv activity= interactive=1\n".to_owned()),
        (
            number.clone(),
            prop::sample::select(vec!["banner", "icon", "artwork"])
        )
            .prop_map(move |(n, kind)| announcement(n, kind)),
        number.clone().prop_map(|n| data_lines(n, &picture(40))),
        number.clone().prop_map(|n| data_lines(n, &picture(13))),
        "[ -~]{0,40}\n",
    ]
    .prop_map(String::into_bytes)
}

fn a_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        12 => a_line().prop_map(Step::Says),
        2 => prop::collection::vec(any::<u8>(), 0..60).prop_map(Step::Says),
        1 => prop::collection::vec(any::<u8>(), 0..3000).prop_map(Step::ErrorText),
        8 => any::<u8>().prop_map(Step::Request),
        3 => any::<u16>().prop_map(Step::Tick),
        1 => any::<u8>().prop_map(Step::Exit),
        1 => Just(Step::StreamEnded),
        1 => Just(Step::Close),
    ]
}

fn a_request(choice: u8) -> Request {
    match choice % 8 {
        0 => Request::Apps,
        1 => Request::Inputs,
        2 => Request::Foreground,
        3 => image_request(AppImage::Banner),
        4 => image_request(AppImage::Icon),
        5 => watch(choice & 8 != 0, choice & 16 != 0),
        6 => Request::Artwork {
            session: session(2),
            hash: ImageHash::of(&picture(40)),
        },
        _ => Request::Ping,
    }
}

proptest! {
    /// Whatever a helper writes and whenever: the machine does not panic, keeps its bounds,
    /// answers every request once at most, and ends once.
    #[test]
    fn no_helper_breaks_the_machine_or_its_bounds(
        greeted in any::<bool>(),
        steps in prop::collection::vec(a_step(), 0..60),
    ) {
        let mut helper = if greeted { Helper::greeted() } else { Helper::started() };
        let mut asked: Vec<u64> = Vec::new();
        let mut answered: Vec<u64> = Vec::new();
        let mut ended = false;
        for step in steps {
            let out = match step {
                Step::Says(bytes) => helper.writes(&bytes),
                Step::ErrorText(bytes) => helper.handle(Input::ErrorText(&bytes)),
                Step::Request(choice) => {
                    let (id, out) = helper.request(a_request(choice));
                    asked.push(id);
                    out
                }
                Step::Tick(ms) => helper.after(Duration::from_millis(u64::from(ms))),
                Step::Exit(code) => helper.handle(Input::Exit(code)),
                Step::StreamEnded => helper.handle(Input::StreamEnded(None)),
                Step::Close => helper.handle(Input::Close),
            };
            for (index, output) in out.iter().enumerate() {
                match output {
                    Output::Answer(id, result) => {
                        prop_assert!(asked.contains(id), "an answer nobody asked for");
                        prop_assert!(!answered.contains(id), "a second answer");
                        answered.push(*id);
                        match result {
                            Ok(Reply::Apps(apps)) => prop_assert!(apps.len() <= APPS_MAX),
                            Ok(Reply::Inputs(inputs)) => prop_assert!(inputs.len() <= INPUTS_MAX),
                            Ok(Reply::Image(image)) => {
                                prop_assert!(image.bytes.len() <= IMAGE_MAX);
                                prop_assert_eq!(ImageHash::of(&image.bytes), image.hash);
                            }
                            _ => {}
                        }
                    }
                    Output::End(_) => {
                        prop_assert!(!ended, "a second end");
                        prop_assert_eq!(index, out.len() - 1, "the end is the last output");
                        ended = true;
                    }
                    Output::Ready(_) => prop_assert!(!greeted, "a second greeting taken"),
                    Output::Write(line) => {
                        prop_assert!(!ended);
                        prop_assert!(line.ends_with('\n') && line.len() < 2048);
                    }
                    Output::Event(_) => prop_assert!(!ended),
                }
            }
            prop_assert!(helper.machine.in_flight() <= REQUESTS_MAX);
            prop_assert_eq!(helper.machine.has_ended(), ended);
            prop_assert_eq!(helper.machine.deadline().is_none(), ended);
            if ended {
                prop_assert!(!helper.machine.awaits_answer());
            }
        }
        // Once it has ended, every request has its answer.
        if ended {
            asked.sort_unstable();
            answered.sort_unstable();
            prop_assert_eq!(asked, answered);
        }
    }

    /// The outputs do not depend on how the TV cut the bytes.
    #[test]
    fn the_outputs_are_the_same_however_the_bytes_are_cut(
        lines in prop::collection::vec(a_line(), 0..12),
        cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..8),
    ) {
        let bytes: Vec<u8> = lines.concat();
        let run = |cuts: &[usize]| {
            let mut helper = Helper::greeted();
            for choice in [0, 1, 2, 3] {
                helper.asks(a_request(choice));
            }
            let mut out = Vec::new();
            let mut start = 0;
            for &end in cuts.iter().chain([&bytes.len()]) {
                out.extend(helper.writes(&bytes[start..end]));
                start = end;
            }
            out
        };
        let mut ends: Vec<usize> = cuts.iter().map(|cut| cut.index(bytes.len() + 1)).collect();
        ends.sort_unstable();
        prop_assert_eq!(run(&ends), run(&[]));
    }
}

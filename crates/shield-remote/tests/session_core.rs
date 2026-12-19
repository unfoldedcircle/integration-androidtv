//! The session core without I/O (tasks 3.1 to 3.7 and 3.9 of the change shield-protocol): inputs,
//! outputs and time passed in.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::{Duration, Instant};

use fake_tv::shield::issue_identity;
use prost::Message;
use shield_remote::core::framing::encode;
use shield_remote::core::message;
use shield_remote::core::session::{
    ANSWER_TIMEOUT, CONNECT_TIMEOUT, IDLE_TIMEOUT, Input, MAX_APPS, Options, Output,
    ROUND_TRIP_INTERVAL, Reply, Request, STEP_TIMEOUT, ShieldMachine,
};
use shield_remote::proto::shield::{
    self, AppsCommand, AppsMessage, AuthCommand, AuthMessage, Envelope, HostInfoCommand,
    HostInfoMessage, PairingResult,
};
use shield_remote::{
    AccessLevel, AppCategory, Error, ErrorKind, Event, LaunchResult, PairingFailure, Services,
};

const NAME: &str = "Test remote";
const UNIX_MILLIS: u64 = 1_766_072_400_000;
const SHIELD_SERVICES: i32 = 81_623;
const FULL: i32 = 1000;
const NONE: i32 = 1;

// --- Helpers ---

struct Core {
    machine: ShieldMachine,
    now: Instant,
}

impl Core {
    /// A machine that has sent its greeting; returns the outputs of the first tick too.
    fn new(has_identity: bool) -> (Self, Vec<Output>) {
        let now = Instant::now();
        let options = Options {
            has_identity,
            ..Options::new(NAME)
        };
        let mut machine = ShieldMachine::new(options, now, UNIX_MILLIS);
        let out = machine.handle(Input::Tick, now);
        (Self { machine, now }, out)
    }

    /// A machine the SHIELD answered with `level` and `services`.
    fn ready(level: i32, services: i32, has_identity: bool) -> Self {
        let (mut core, _) = Self::new(has_identity);
        let out = core.receive(&access_level(level, "SHIELD", services));
        assert!(out.iter().any(|o| matches!(o, Output::Ready(_))), "{out:?}");
        core
    }

    fn paired() -> Self {
        Self::ready(FULL, SHIELD_SERVICES, true)
    }

    fn receive(&mut self, bytes: &[u8]) -> Vec<Output> {
        self.machine
            .handle(Input::Received(bytes.to_vec()), self.now)
    }

    fn request(&mut self, id: u64, request: Request) -> Vec<Output> {
        self.machine.handle(Input::Request(id, request), self.now)
    }

    fn after(&mut self, elapsed: Duration) -> Vec<Output> {
        self.now += elapsed;
        self.machine.handle(Input::Tick, self.now)
    }

    /// Shows a code: the request and the SHIELD's "code shown".
    fn show_code(&mut self, id: u64) {
        self.request(id, Request::RequestCode);
        let out = self.receive(&auth(AuthCommand::CodeShown, Vec::new()));
        assert!(
            matches!(result(&out, id), Some(Ok(Reply::CodeShown))),
            "{out:?}"
        );
    }

    fn send_code(&mut self, id: u64) -> Vec<Output> {
        self.request(
            id,
            Request::SendCode {
                code: "012345".into(),
                client_id: "client-0001".into(),
            },
        )
    }
}

/// A message as the SHIELD writes it.
fn from_shield(service: i32, payload: Vec<u8>) -> Vec<u8> {
    encode(&Envelope {
        service,
        payload,
        service_number: service,
        ..Envelope::default()
    })
    .concat()
}

fn access_level(level: i32, name: &str, services: i32) -> Vec<u8> {
    let body = shield::AccessLevel {
        level,
        device_name: name.into(),
        capabilities: services,
    };
    auth(AuthCommand::AccessLevel, body.encode_to_vec())
}

fn auth(command: AuthCommand, body: Vec<u8>) -> Vec<u8> {
    let message = AuthMessage {
        command: command as i32,
        body,
    };
    from_shield(10, message.encode_to_vec())
}

fn pairing_result(status: i32, text: &str, identity: Option<(Vec<u8>, Vec<u8>)>) -> Vec<u8> {
    let (private_key, certificate) = identity.unwrap_or_default();
    let body = PairingResult {
        result: status,
        message: text.into(),
        private_key,
        certificate,
    };
    auth(AuthCommand::PairingResult, body.encode_to_vec())
}

fn apps_message(command: AppsCommand, body: Vec<u8>) -> Vec<u8> {
    let message = AppsMessage {
        command: command as i32,
        body,
    };
    from_shield(1009, message.encode_to_vec())
}

fn app(package: &str, name: &str) -> shield::App {
    shield::App {
        package: package.into(),
        name: name.into(),
        category: 8,
        banner_url: format!("http://192.168.1.20:40123/{package}"),
        enabled: true,
        tv_app: true,
    }
}

fn app_list(apps: Vec<shield::App>) -> Vec<u8> {
    apps_message(AppsCommand::List, shield::AppList { apps }.encode_to_vec())
}

fn host_info() -> Vec<u8> {
    let info = shield::HostInfo {
        device_name: "SHIELD".into(),
        address: "192.168.1.20".into(),
        port: 8987,
        device_id: "0123456789abcdef".into(),
        abis: vec!["arm64-v8a".into(), "armeabi-v7a".into()],
    };
    let message = HostInfoMessage {
        command: HostInfoCommand::HostInfo as i32,
        body: info.encode_to_vec(),
    };
    from_shield(11, message.encode_to_vec())
}

fn sent(out: &[Output]) -> Vec<(&'static str, Vec<u8>)> {
    out.iter()
        .filter_map(|o| match o {
            Output::Send { kind, bytes } => Some((*kind, bytes.clone())),
            _ => None,
        })
        .collect()
}

fn kinds(out: &[Output]) -> Vec<&'static str> {
    sent(out).into_iter().map(|(kind, _)| kind).collect()
}

fn result(out: &[Output], id: u64) -> Option<&Result<Reply, Error>> {
    out.iter().find_map(|o| match o {
        Output::Result(rid, result) if *rid == id => Some(result),
        _ => None,
    })
}

fn error(out: &[Output], id: u64) -> &Error {
    match result(out, id) {
        Some(Err(error)) => error,
        other => panic!("no error for {id}: {other:?} in {out:?}"),
    }
}

fn events(out: &[Output]) -> Vec<Event> {
    out.iter()
        .filter_map(|o| match o {
            Output::Event(event) => Some(event.clone()),
            _ => None,
        })
        .collect()
}

fn closed(out: &[Output]) -> Option<&Error> {
    out.iter().find_map(|o| match o {
        Output::Close(reason) => Some(reason),
        _ => None,
    })
}

// --- 3.1 Inputs and outputs ---

#[test]
fn every_way_a_connection_ends_has_its_kind() {
    type Start = fn() -> Core;
    type End = fn(&mut Core) -> Vec<Output>;
    let greeted: Start = || Core::new(false).0;
    let greeted_with_identity: Start = || Core::new(true).0;
    let ready: Start = || Core::ready(FULL, SHIELD_SERVICES, false);
    let ended: End = |core| {
        core.machine
            .handle(Input::ConnectionEnded(Error::ConnectionClosed), core.now)
    };
    // (case, start, end, kind)
    let cases: [(&str, Start, End, ErrorKind); 6] = [
        (
            "no answer to the greeting",
            greeted,
            |core| core.after(CONNECT_TIMEOUT),
            ErrorKind::ConnectionFailed,
        ),
        (
            "closed before the answer",
            greeted,
            ended,
            ErrorKind::ConnectionFailed,
        ),
        (
            "an identity the SHIELD does not know",
            greeted_with_identity,
            |core| core.receive(&access_level(NONE, "SHIELD", SHIELD_SERVICES)),
            ErrorKind::NotPaired,
        ),
        ("closed after the answer", ready, ended, ErrorKind::Lost),
        (
            "silence",
            ready,
            |core| core.after(IDLE_TIMEOUT),
            ErrorKind::Lost,
        ),
        (
            "a stream that cannot be split",
            ready,
            |core| core.receive(&[0x0b]),
            ErrorKind::Protocol,
        ),
    ];
    for (case, start, end, kind) in cases {
        let mut core = start();
        let out = end(&mut core);
        let reason = closed(&out).unwrap_or_else(|| panic!("{case}: not closed: {out:?}"));
        assert_eq!(reason.kind(), kind, "{case}: {reason}");
        assert!(
            matches!(out.last(), Some(Output::Close(_))),
            "{case}: Close is last"
        );
    }
}

#[test]
fn after_the_end_every_request_gets_the_reason_and_nothing_is_sent() {
    let mut core = Core::paired();
    core.machine
        .handle(Input::ConnectionEnded(Error::ConnectionClosed), core.now);
    assert!(core.machine.has_ended());
    assert_eq!(core.machine.deadline(), None);
    let out = core.request(1, Request::Apps);
    assert!(sent(&out).is_empty());
    assert_eq!(error(&out, 1).kind(), ErrorKind::Lost);
}

#[test]
fn waiting_requests_get_the_reason_when_the_connection_ends() {
    let mut core = Core::paired();
    core.request(1, Request::Apps);
    core.request(2, Request::Launch("com.netflix.ninja".into()));
    core.request(3, Request::HostInfo);
    core.request(4, Request::RequestCode);
    let out = core
        .machine
        .handle(Input::ConnectionEnded(Error::ConnectionClosed), core.now);
    for id in 1..=4 {
        assert_eq!(error(&out, id).kind(), ErrorKind::Lost, "{id}");
    }
}

// --- 3.2 Session start ---

#[test]
fn the_greeting_comes_first_with_the_name_and_the_client_capabilities() {
    let (_, out) = Core::new(false);
    assert_eq!(
        sent(&out),
        vec![(
            "hello",
            encode(&message::hello(NAME, Services::CLIENT.bits())).concat()
        )]
    );
    assert_eq!(Services::CLIENT.bits(), 64 | 128 | 512 | 1024 | 8192);
}

#[test]
fn the_access_level_answer_is_reported() {
    // (has identity, level, expected level or "not paired")
    let cases = [
        (false, FULL, Some(AccessLevel::Full)),
        (true, FULL, Some(AccessLevel::Full)),
        (false, NONE, Some(AccessLevel::None)),
        (true, NONE, None),
    ];
    for (has_identity, level, expected) in cases {
        let (mut core, _) = Core::new(has_identity);
        let out = core.receive(&access_level(level, "Living room", SHIELD_SERVICES));
        match expected {
            Some(expected) => {
                let access = out
                    .iter()
                    .find_map(|o| match o {
                        Output::Ready(access) => Some(access.clone()),
                        _ => None,
                    })
                    .expect("ready");
                assert_eq!(access.level, expected);
                assert_eq!(access.device_name, "Living room");
                assert_eq!(access.services, Services::from_bits(SHIELD_SERVICES));
            }
            None => assert!(
                matches!(closed(&out), Some(Error::NotPaired)),
                "{has_identity} {level}: {out:?}"
            ),
        }
    }
}

#[test]
fn the_access_level_of_the_test_vector_is_none_for_shield_with_its_services() {
    let bytes = hex("080a121308e807120e08011206534849454c4418d7fd04180a");
    let (mut core, _) = Core::new(false);
    let out = core.receive(&bytes);
    let Some(Output::Ready(access)) = out.first() else {
        panic!("{out:?}");
    };
    assert_eq!(access.level, AccessLevel::None);
    assert_eq!(access.device_name, "SHIELD");
    assert_eq!(access.services.bits(), 81_623);
}

#[test]
fn the_access_level_and_a_volume_report_in_one_read_are_two_messages() {
    let (mut core, _) = Core::new(false);
    let mut bytes = access_level(FULL, "SHIELD", SHIELD_SERVICES);
    bytes.extend(from_shield(1008, vec![0x08, 0x01, 0x10, 0x19]));
    let out = core.receive(&bytes);
    assert!(matches!(out.as_slice(), [Output::Ready(_)]), "{out:?}");
    assert!(!core.machine.has_ended());
}

#[test]
fn requests_are_refused_locally_without_sending_anything() {
    let no_apps = SHIELD_SERVICES & !8192;
    let no_host_info = SHIELD_SERVICES & !64;
    // (case, level, services, has identity, request, expected)
    let cases: [(&str, i32, i32, bool, Request, Error); 9] = [
        (
            "apps before authorisation",
            NONE,
            SHIELD_SERVICES,
            false,
            Request::Apps,
            Error::NotAuthorized,
        ),
        (
            "launch before authorisation",
            NONE,
            SHIELD_SERVICES,
            false,
            Request::Launch("com.netflix.ninja".into()),
            Error::NotAuthorized,
        ),
        (
            "apps not offered",
            FULL,
            no_apps,
            true,
            Request::Apps,
            Error::ServiceNotOffered("apps"),
        ),
        (
            "launch not offered",
            FULL,
            no_apps,
            true,
            Request::Launch("com.netflix.ninja".into()),
            Error::ServiceNotOffered("apps"),
        ),
        (
            "host information not offered",
            NONE,
            no_host_info,
            false,
            Request::HostInfo,
            Error::ServiceNotOffered("host information"),
        ),
        (
            "unpair without an identity",
            FULL,
            SHIELD_SERVICES,
            false,
            Request::Unpair,
            Error::NoIdentity,
        ),
        (
            "an empty package",
            FULL,
            SHIELD_SERVICES,
            true,
            Request::Launch(String::new()),
            Error::InvalidRequest("the package is empty"),
        ),
        (
            "a code without a code shown",
            NONE,
            SHIELD_SERVICES,
            false,
            Request::SendCode {
                code: "123456".into(),
                client_id: "client".into(),
            },
            Error::InvalidRequest("no code is shown; request one first"),
        ),
        (
            "a code of five digits",
            NONE,
            SHIELD_SERVICES,
            false,
            Request::SendCode {
                code: "12345".into(),
                client_id: "client".into(),
            },
            Error::InvalidRequest("the code is not six digits"),
        ),
    ];
    for (case, level, services, has_identity, request, expected) in cases {
        let mut core = Core::ready(level, services, has_identity);
        let out = core.request(1, request);
        assert!(sent(&out).is_empty(), "{case}: sent {:?}", kinds(&out));
        let error = error(&out, 1);
        assert_eq!(error.to_string(), expected.to_string(), "{case}");
        assert_eq!(error.kind(), ErrorKind::RefusedLocally, "{case}");
        assert!(!core.machine.has_ended(), "{case}");
    }
}

#[test]
fn a_request_before_the_answer_to_the_greeting_is_refused() {
    let (mut core, _) = Core::new(false);
    let out = core.request(1, Request::HostInfo);
    assert!(sent(&out).is_empty());
    assert!(matches!(error(&out, 1), Error::NotAuthorized));
}

#[test]
fn host_information_and_pairing_are_allowed_before_authorisation() {
    let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
    assert_eq!(
        kinds(&core.request(1, Request::HostInfo)),
        ["host_info_request"]
    );
    assert_eq!(
        kinds(&core.request(2, Request::RequestCode)),
        ["code_request"]
    );
}

// --- 3.3 Pairing ---

#[test]
fn a_successful_pairing_returns_the_identity_and_authorises_the_connection() {
    let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
    let out = core.request(1, Request::RequestCode);
    assert_eq!(
        sent(&out),
        vec![("code_request", hex("080a120308cd08180a"))]
    );
    core.receive(&auth(AuthCommand::CodeShown, Vec::new()));

    let out = core.send_code(2);
    assert_eq!(
        sent(&out),
        vec![(
            "code",
            encode(&message::code("012345", "client-0001")).concat()
        )]
    );
    let issued = issue_identity();
    let out = core.receive(&pairing_result(
        1,
        "Success",
        Some((issued.private_key, issued.certificate.clone())),
    ));
    let Some(Ok(Reply::Paired(identity))) = result(&out, 2) else {
        panic!("{out:?}");
    };
    assert_eq!(
        identity.certificate().as_ref(),
        issued.certificate.as_slice()
    );
    assert!(
        events(&out)
            .iter()
            .any(|e| matches!(e, Event::AccessLevel(a) if a.level == AccessLevel::Full))
    );
    assert!(core.machine.access().is_authorised());
    // Authorised without a reconnect.
    assert_eq!(kinds(&core.request(3, Request::Apps)), ["app_list_request"]);
}

#[test]
fn each_failed_result_is_reported_and_the_retryable_ones_allow_a_new_code() {
    // (result, text, expected failure)
    let cases = [
        (2, "Wrong PIN", PairingFailure::WrongCode),
        (4, "Time out", PairingFailure::Expired),
        (5, "Replaced", PairingFailure::Replaced),
        (
            3,
            "Key generation failed",
            PairingFailure::IdentityNotCreated("Key generation failed".into()),
        ),
        (
            1000,
            "Unknown",
            PairingFailure::Failed(1000, "Unknown".into()),
        ),
    ];
    for (status, text, expected) in cases {
        let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
        core.show_code(1);
        core.send_code(2);
        let out = core.receive(&pairing_result(status, text, None));
        match error(&out, 2) {
            Error::Pairing(failure) => assert_eq!(*failure, expected, "{status}"),
            other => panic!("{status}: {other:?}"),
        }
        assert!(!core.machine.has_ended(), "{status}");
        assert!(!core.machine.access().is_authorised());
        // A new code request goes out on the same connection.
        assert_eq!(
            kinds(&core.request(3, Request::RequestCode)),
            ["code_request"]
        );
    }
}

#[test]
fn a_second_code_request_after_a_wrong_code_shows_a_new_code() {
    let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
    core.show_code(1);
    core.send_code(2);
    // The SHIELD's answer to a wrong code, with the bytes the openHAB binding logs as unknown.
    let out = core.receive(&hex("080a121208b510120d0802120957726f6e672050494e180a"));
    assert!(matches!(
        error(&out, 2),
        Error::Pairing(PairingFailure::WrongCode)
    ));
    core.show_code(3);
    let out = core.send_code(4);
    assert_eq!(kinds(&out), ["code"]);
}

#[test]
fn a_code_that_ends_while_shown_is_an_event() {
    let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
    core.show_code(1);
    // The openHAB binding's ShieldTVConstants.TIMEOUT: pairing result 4, "Time out".
    let out = core.receive(&hex("080a121108b510120c0804120854696d65206f7574180a"));
    assert_eq!(
        events(&out),
        vec![Event::PairingEnded(PairingFailure::Expired)]
    );
    // The code is gone: sending one is refused until a new one is shown.
    let out = core.send_code(2);
    assert!(sent(&out).is_empty());
    assert!(matches!(error(&out, 2), Error::InvalidRequest(_)));
}

#[test]
fn a_pairing_step_waits_10_seconds_then_the_connection_ends() {
    for step in ["code shown", "result"] {
        let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
        let id = if step == "code shown" {
            core.request(1, Request::RequestCode);
            1
        } else {
            core.show_code(1);
            core.send_code(2);
            2
        };
        // Busy meanwhile.
        let out = core.request(9, Request::RequestCode);
        assert!(matches!(error(&out, 9), Error::Busy(_)), "{step}");
        let out = core.after(STEP_TIMEOUT - Duration::from_millis(1));
        assert!(result(&out, id).is_none(), "{step}: {out:?}");
        let out = core.after(Duration::from_millis(1));
        assert!(
            matches!(error(&out, id), Error::Pairing(PairingFailure::NoAnswer(_))),
            "{step}: {out:?}"
        );
        assert_eq!(
            closed(&out).map(Error::kind),
            Some(ErrorKind::PairingFailed),
            "{step}"
        );
    }
}

#[test]
fn an_issued_identity_that_cannot_be_used_is_a_protocol_error() {
    let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
    core.show_code(1);
    core.send_code(2);
    let out = core.receive(&pairing_result(
        1,
        "Success",
        Some((vec![1, 2], vec![3, 4])),
    ));
    assert_eq!(error(&out, 2).kind(), ErrorKind::Protocol);
    // The SHIELD authorised the connection all the same.
    assert!(core.machine.access().is_authorised());
}

#[test]
fn codes_of_the_wrong_form_are_refused() {
    for code in ["12345", "1234567", "12a456", "", " 12345", "١٢٣٤٥٦"] {
        let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
        core.show_code(1);
        let out = core.request(
            2,
            Request::SendCode {
                code: code.into(),
                client_id: "client".into(),
            },
        );
        assert!(sent(&out).is_empty(), "{code}");
        assert!(matches!(error(&out, 2), Error::InvalidRequest(_)), "{code}");
    }
    let mut core = Core::ready(NONE, SHIELD_SERVICES, false);
    core.show_code(1);
    let out = core.request(
        2,
        Request::SendCode {
            code: "000000".into(),
            client_id: String::new(),
        },
    );
    assert!(matches!(error(&out, 2), Error::InvalidRequest(_)));
}

#[test]
fn a_request_never_prints_the_code_or_the_client_identifier() {
    let request = Request::SendCode {
        code: "424242".into(),
        client_id: "secret-client".into(),
    };
    let text = format!("{request:?}");
    assert!(
        !text.contains("424242") && !text.contains("secret-client"),
        "{text}"
    );
}

// --- 3.5 Host information ---

#[test]
fn host_information_is_reported_before_and_after_authorisation() {
    for (level, has_identity) in [(NONE, false), (FULL, true)] {
        let mut core = Core::ready(level, SHIELD_SERVICES, has_identity);
        let out = core.request(1, Request::HostInfo);
        assert_eq!(
            sent(&out),
            vec![("host_info_request", hex("080b120308cd08180b"))]
        );
        let out = core.receive(&host_info());
        let Some(Ok(Reply::HostInfo(info))) = result(&out, 1) else {
            panic!("{out:?}");
        };
        assert_eq!(info.device_name, "SHIELD");
        assert_eq!(info.address, "192.168.1.20");
        assert_eq!(info.port, 8987);
        assert_eq!(info.device_id, "0123456789abcdef");
        assert_eq!(info.abis, ["arm64-v8a", "armeabi-v7a"]);
    }
}

#[test]
fn two_host_information_requests_share_one_message_and_its_answer() {
    let mut core = Core::paired();
    assert_eq!(
        kinds(&core.request(1, Request::HostInfo)),
        ["host_info_request"]
    );
    assert!(sent(&core.request(2, Request::HostInfo)).is_empty());
    let out = core.receive(&host_info());
    assert!(matches!(result(&out, 1), Some(Ok(Reply::HostInfo(_)))));
    assert!(matches!(result(&out, 2), Some(Ok(Reply::HostInfo(_)))));
}

#[test]
fn host_information_without_an_answer_is_no_answer_and_the_connection_stays() {
    let mut core = Core::paired();
    core.request(1, Request::HostInfo);
    core.receive(&message::round_trip(1).encode_to_vec());
    let out = core.after(ANSWER_TIMEOUT);
    assert_eq!(error(&out, 1).kind(), ErrorKind::NoAnswer);
    assert!(!core.machine.has_ended());
}

// --- 3.6 Apps ---

#[test]
fn the_list_is_deduplicated_keeping_the_first_entry() {
    let mut core = Core::paired();
    let out = core.request(1, Request::Apps);
    assert_eq!(sent(&out), vec![("app_list_request", hex("08f10718f107"))]);
    let mut second_youtube = app("com.google.android.youtube.tv", "YouTube (2)");
    second_youtube.tv_app = false;
    let out = core.receive(&app_list(vec![
        app("com.google.android.youtube.tv", "YouTube"),
        app("com.netflix.ninja", "Netflix"),
        second_youtube,
    ]));
    let Some(Ok(Reply::Apps(list))) = result(&out, 1) else {
        panic!("{out:?}");
    };
    assert_eq!(list.received, 3);
    assert!(!list.announced);
    let names: Vec<&str> = list.apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["YouTube", "Netflix"]);
    let youtube = &list.apps[0];
    assert_eq!(youtube.package, "com.google.android.youtube.tv");
    assert_eq!(youtube.category, AppCategory::Video);
    assert_eq!(
        youtube.banner_url,
        "http://192.168.1.20:40123/com.google.android.youtube.tv"
    );
    assert!(youtube.enabled && youtube.tv_app);
}

#[test]
fn a_long_list_is_announced_and_cut_at_1000_apps() {
    let mut core = Core::paired();
    core.request(1, Request::Apps);
    let apps: Vec<shield::App> = (0..MAX_APPS + 5)
        .map(|i| app(&format!("com.example.app{i}"), &format!("App {i}")))
        .collect();
    let bytes = app_list(apps);
    // Announced, as the SHIELD writes it.
    assert_eq!(bytes[0], 0x20);
    let mut out = Vec::new();
    for chunk in bytes.chunks(10_000) {
        out.extend(core.receive(chunk));
    }
    let Some(Ok(Reply::Apps(list))) = result(&out, 1) else {
        panic!("{out:?}");
    };
    assert_eq!(list.received, MAX_APPS + 5);
    assert_eq!(list.apps.len(), MAX_APPS);
    assert!(list.announced);
    assert_eq!(list.apps[999].package, "com.example.app999");
}

#[test]
fn no_list_within_10_seconds_is_no_answer_and_the_connection_stays() {
    let mut core = Core::paired();
    core.request(1, Request::Apps);
    assert!(result(&core.after(ANSWER_TIMEOUT - Duration::from_millis(1)), 1).is_none());
    core.receive(&message::round_trip(1).encode_to_vec());
    let out = core.after(Duration::from_millis(1));
    assert!(matches!(error(&out, 1), Error::NoAnswer(_, _)), "{out:?}");
    assert!(closed(&out).is_none());
    // A new request goes out again.
    assert_eq!(kinds(&core.request(2, Request::Apps)), ["app_list_request"]);
}

#[test]
fn an_apps_message_whose_body_does_not_decode_is_ignored() {
    let mut core = Core::paired();
    core.request(1, Request::Apps);
    let out = core.receive(&apps_message(AppsCommand::List, vec![0x0a, 0x05, 0x01]));
    assert!(out.is_empty(), "{out:?}");
    assert!(!core.machine.has_ended());
    let out = core.receive(&app_list(vec![app("com.netflix.ninja", "Netflix")]));
    assert!(matches!(result(&out, 1), Some(Ok(Reply::Apps(_)))));
}

#[test]
fn a_launch_reports_started_or_no_such_app() {
    // The openHAB binding's ShieldTVConstants.APP_START_SUCCESS and APP_START_FAILED.
    let cases = [
        ("08f1071202080318f107", LaunchResult::Started),
        ("08f107120608031202080118f107", LaunchResult::NoSuchApp),
    ];
    for (answer, expected) in cases {
        let mut core = Core::paired();
        let out = core.request(1, Request::Launch("com.netflix.ninja".into()));
        assert_eq!(
            sent(&out),
            vec![(
                "launch",
                hex("08f1071217080212130a11636f6d2e6e6574666c69782e6e696e6a6118f107")
            )]
        );
        let out = core.receive(&hex(answer));
        assert!(
            matches!(result(&out, 1), Some(Ok(Reply::Launch(r))) if *r == expected),
            "{answer}: {out:?}"
        );
    }
}

#[test]
fn one_launch_waits_at_a_time_and_a_late_answer_is_dropped() {
    let mut core = Core::paired();
    core.request(1, Request::Launch("com.netflix.ninja".into()));
    let out = core.request(2, Request::Launch("org.xbmc.kodi".into()));
    assert!(sent(&out).is_empty());
    assert!(matches!(error(&out, 2), Error::Busy(_)));

    core.receive(&message::round_trip(1).encode_to_vec());
    let out = core.after(ANSWER_TIMEOUT);
    assert_eq!(error(&out, 1).kind(), ErrorKind::NoAnswer);
    assert!(closed(&out).is_none());
    // The late answer goes nowhere.
    let out = core.receive(&hex("08f1071202080318f107"));
    assert!(out.is_empty(), "{out:?}");
    // The next launch goes out.
    assert_eq!(
        kinds(&core.request(3, Request::Launch("org.xbmc.kodi".into()))),
        ["launch"]
    );
}

#[test]
fn a_long_launch_is_announced_in_a_write_of_its_own() {
    let mut core = Core::paired();
    let package = "x".repeat(3000);
    let out = core.request(1, Request::Launch(package));
    let writes = sent(&out);
    assert_eq!(writes.len(), 2);
    let announcement = Envelope::decode(writes[0].1.as_slice()).expect("an envelope");
    assert_eq!(
        usize::try_from(announcement.size).expect("positive"),
        writes[1].1.len()
    );
}

#[test]
fn installed_updated_and_removed_apps_are_events() {
    let mut core = Core::paired();
    let mut out = core.receive(&apps_message(
        AppsCommand::AppAdded,
        app("com.example.new", "New").encode_to_vec(),
    ));
    out.extend(core.receive(&apps_message(
        AppsCommand::AppUpdated,
        app("com.example.new", "New 2").encode_to_vec(),
    )));
    let removed = shield::App {
        package: "com.example.new".into(),
        ..shield::App::default()
    };
    out.extend(core.receive(&apps_message(
        AppsCommand::AppRemoved,
        removed.encode_to_vec(),
    )));
    let events = events(&out);
    assert!(
        matches!(&events[0], Event::AppAdded(a) if a.name == "New"),
        "{events:?}"
    );
    assert!(
        matches!(&events[1], Event::AppUpdated(a) if a.name == "New 2"),
        "{events:?}"
    );
    assert_eq!(events[2], Event::AppRemoved("com.example.new".into()));
}

#[test]
fn messages_of_services_the_client_does_not_use_are_ignored() {
    let mut core = Core::paired();
    let out = core.receive(&from_shield(1008, vec![0x08, 0x01]));
    assert!(out.is_empty());
    let out = core.receive(&from_shield(1009, vec![0xff, 0xff]));
    assert!(out.is_empty());
    assert!(!core.machine.has_ended());
}

// --- 3.7 Liveness ---

#[test]
fn a_round_trip_message_goes_every_5_seconds_and_its_echo_gives_the_time() {
    let mut core = Core::paired();
    assert!(sent(&core.after(ROUND_TRIP_INTERVAL - Duration::from_millis(1))).is_empty());
    let out = core.after(Duration::from_millis(1));
    let writes = sent(&out);
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, "round_trip");
    let sent_message = Envelope::decode(writes[0].1.as_slice()).expect("an envelope");
    assert_eq!(sent_message, message::round_trip(UNIX_MILLIS + 5000));

    core.now += Duration::from_millis(40);
    let out = core.receive(&writes[0].1);
    assert_eq!(
        events(&out),
        vec![Event::RoundTrip(Duration::from_millis(40))]
    );
    // An echo of nothing sent is ignored.
    assert!(
        core.receive(&message::round_trip(7).encode_to_vec())
            .is_empty()
    );
    // The next one 5 seconds after the first.
    let out = core.after(ROUND_TRIP_INTERVAL - Duration::from_millis(40));
    assert_eq!(kinds(&out), ["round_trip"]);
}

#[test]
fn sixteen_seconds_without_bytes_end_the_connection_as_lost() {
    let mut core = Core::paired();
    for _ in 0..3 {
        core.after(ROUND_TRIP_INTERVAL);
    }
    // Bytes at 15 s keep it.
    core.receive(&from_shield(1008, vec![0x08, 0x01]));
    let out = core.after(IDLE_TIMEOUT - Duration::from_millis(1));
    assert!(closed(&out).is_none(), "{out:?}");
    let out = core.after(Duration::from_millis(1));
    assert!(matches!(closed(&out), Some(Error::Idle(_))), "{out:?}");
    assert_eq!(closed(&out).map(Error::kind), Some(ErrorKind::Lost));
}

#[test]
fn the_deadline_is_the_earliest_timer() {
    let (core, _) = Core::new(false);
    assert_eq!(core.machine.deadline(), Some(core.now + CONNECT_TIMEOUT));
    let mut core = Core::paired();
    let start = core.now;
    assert_eq!(core.machine.deadline(), Some(start + ROUND_TRIP_INTERVAL));
    core.now += Duration::from_secs(1);
    core.request(1, Request::Apps);
    core.receive(&[0x08, 0x01]);
    // The quiet time of a message without field 3 comes first.
    assert_eq!(
        core.machine.deadline(),
        Some(core.now + Duration::from_millis(100))
    );
}

// --- 3.9 Unpair ---

#[test]
fn unpair_is_sent_only_on_a_connection_with_an_identity() {
    let mut core = Core::paired();
    let out = core.request(1, Request::Unpair);
    assert_eq!(sent(&out), vec![("unpair", hex("080a120308981118 0a"))]);
    assert!(matches!(result(&out, 1), Some(Ok(Reply::Sent))));
    // No answer comes, and the connection keeps its level.
    assert!(core.machine.access().is_authorised());

    let mut core = Core::ready(FULL, SHIELD_SERVICES, false);
    let out = core.request(1, Request::Unpair);
    assert!(sent(&out).is_empty());
    assert!(matches!(error(&out, 1), Error::NoIdentity));
}

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

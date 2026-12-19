//! Wire tests against the byte strings of the openHAB `androidtv` binding (task 3.8 of the change
//! shield-protocol).
//!
//! The binding (`bundles/org.openhab.binding.androidtv` of openhab-addons at commit `c4b5f93e`,
//! EPL-2.0, package `internal/protocol/shieldtv`) exchanges fixed byte strings with a SHIELD.
//! It writes only field 1 of the envelope, where the crate writes fields 1 and 3, and in places
//! writes a zero value explicitly, so its bytes are not always the crate's. Each test therefore
//! checks that the binding's bytes decode with the crate's definitions to the same message the
//! crate builds, and that the SHIELD's answers the binding matches decode to the expected result.
//! Each names the binding's file and method or constant; none of its code is copied.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt::Debug;
use std::time::Instant;

use prost::Message;
use shield_remote::core::framing::encode;
use shield_remote::core::message::{self, service_of};
use shield_remote::core::session::{Input, Options, Output, Reply, Request, ShieldMachine};
use shield_remote::proto::shield::{AppsMessage, AuthMessage, Envelope, Hello, HostInfoMessage};
use shield_remote::{AccessLevel, Error, Event, LaunchResult, PairingFailure};

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

/// The binding's bytes and the crate's envelope are the same message: the same service as the
/// SHIELD reads it, and the same `M` in the payload.
fn same_message<M: Message + Default + PartialEq + Debug>(binding: &[u8], ours: &Envelope) {
    let theirs = Envelope::decode(binding).expect("the binding's bytes decode");
    assert_eq!(service_of(&theirs), service_of(ours), "service");
    assert_eq!(
        M::decode(theirs.payload.as_slice()).expect("the binding's payload decodes"),
        M::decode(ours.payload.as_slice()).expect("the crate's payload decodes"),
    );
    assert_eq!(theirs.timestamp, ours.timestamp);
    assert_eq!(theirs.size, ours.size);
}

/// Where the binding writes no zero value, the crate's bytes are the binding's followed by
/// field 3.
fn binding_bytes_and_field_3(binding: &[u8], ours: &Envelope) {
    let mut expected = binding.to_vec();
    expected.extend(
        Envelope {
            service_number: ours.service_number,
            ..Envelope::default()
        }
        .encode_to_vec(),
    );
    assert_eq!(encode(ours).concat(), expected);
}

/// `ShieldTVRequest.loginRequest`: the greeting of "samsung SM-G998U" with capabilities 81915.
#[test]
fn login_request_is_the_crates_greeting() {
    let binding = hex("0801121a0801121073616d73756e6720534d2d4739393855180128fbff04");
    let ours = message::hello("samsung SM-G998U", 81_915);
    same_message::<Hello>(&binding, &ours);
    binding_bytes_and_field_3(&binding, &ours);
}

/// `ShieldTVRequest.pinRequest`, first message: the code request.
#[test]
fn pin_request_asks_for_a_code_as_the_crate_does() {
    let binding = hex("080a120308cd08");
    let ours = message::code_request();
    same_message::<AuthMessage>(&binding, &ours);
    binding_bytes_and_field_3(&binding, &ours);
}

/// `ShieldTVRequest.pinRequest`, second message: the code with a client identifier of 16
/// characters.
#[test]
fn pin_request_sends_the_code_as_the_crate_does() {
    let (code, client_id) = ("987654", "0123456789abcdef");
    let mut binding = hex("080a121f08d108121a0a06");
    binding.extend(code.as_bytes());
    binding.extend(hex("1210"));
    binding.extend(client_id.as_bytes());
    let ours = message::code(code, client_id);
    same_message::<AuthMessage>(&binding, &ours);
    binding_bytes_and_field_3(&binding, &ours);
}

/// `ShieldTVConnectionManager`: the host information request after login.
#[test]
fn the_host_information_request_is_the_crates() {
    let binding = hex("080b120308cd08");
    let ours = message::host_info_request();
    same_message::<HostInfoMessage>(&binding, &ours);
    binding_bytes_and_field_3(&binding, &ours);
}

/// `ShieldTVConnectionManager`: the app list request. The binding writes command 0 explicitly;
/// the crate leaves the zero out, as protobuf does, so the payload is empty.
#[test]
fn the_app_list_request_is_the_crates() {
    let binding = hex("08f10712020800");
    let ours = message::app_list_request();
    same_message::<AppsMessage>(&binding, &ours);
    assert!(ours.payload.is_empty());
}

/// `ShieldTVRequest.startApp`: the launch of a package.
#[test]
fn start_app_is_the_crates_launch() {
    let package = "com.netflix.ninja";
    let len = |n: usize| u8::try_from(n).expect("short");
    let mut binding = hex("08f10712");
    binding.push(len(package.len() + 6));
    binding.extend(hex("080212"));
    binding.push(len(package.len() + 2));
    binding.push(0x0a);
    binding.push(len(package.len()));
    binding.extend(package.as_bytes());
    let ours = message::launch(package);
    same_message::<AppsMessage>(&binding, &ours);
    binding_bytes_and_field_3(&binding, &ours);
}

/// `ShieldTVRequest.keepAlive`: a round-trip message. The binding writes field 1 = 0 explicitly.
#[test]
fn keep_alive_is_the_crates_round_trip_message() {
    let binding = hex("080028fae0a6c0d130");
    let theirs = Envelope::decode(binding.as_slice()).expect("decodes");
    assert!(message::is_round_trip(&theirs));
    assert_eq!(theirs, message::round_trip(theirs.timestamp));
}

// --- The SHIELD's answers the binding matches ---

fn ready_machine() -> (ShieldMachine, Instant) {
    let now = Instant::now();
    let mut machine = ShieldMachine::new(Options::new("test"), now, 0);
    machine.handle(Input::Tick, now);
    // The access level the binding logs as the host name.
    let out = machine.handle(
        Input::Received(hex("080a121308e807120e08011206534849454c4418d7fd04180a")),
        now,
    );
    match out.as_slice() {
        [Output::Ready(access)] => {
            assert_eq!(access.level, AccessLevel::None);
            assert_eq!(access.device_name, "SHIELD");
            assert_eq!(access.services.bits(), 81_623);
        }
        other => panic!("{other:?}"),
    }
    (machine, now)
}

fn result(out: &[Output], id: u64) -> Option<&Result<Reply, Error>> {
    out.iter().find_map(|o| match o {
        Output::Result(rid, result) if *rid == id => Some(result),
        _ => None,
    })
}

/// `ShieldTVConstants.APP_START_SUCCESS` and `ShieldTVConstants.APP_START_FAILED`.
#[test]
fn app_start_success_and_failed_are_the_launch_results() {
    let cases = [
        ("08f1071202080318f107", LaunchResult::Started),
        ("08f107120608031202080118f107", LaunchResult::NoSuchApp),
    ];
    for (bytes, expected) in cases {
        let (mut machine, now) = ready_machine();
        // Authorised, as after a pairing.
        let level = hex("080a121408e807120f08e8071206534849454c4418d7fd04180a");
        machine.handle(Input::Received(level), now);
        machine.handle(
            Input::Request(1, Request::Launch("com.netflix.ninja".into())),
            now,
        );
        let out = machine.handle(Input::Received(hex(bytes)), now);
        assert!(
            matches!(result(&out, 1), Some(Ok(Reply::Launch(r))) if *r == expected),
            "{bytes}: {out:?}"
        );
    }
}

/// `ShieldTVConstants.TIMEOUT`: the code expired.
#[test]
fn timeout_is_an_expired_code() {
    let (mut machine, now) = ready_machine();
    machine.handle(Input::Request(1, Request::RequestCode), now);
    machine.handle(Input::Received(hex("080a120308cf08180a")), now);
    let out = machine.handle(
        Input::Received(hex("080a121108b510120c0804120854696d65206f7574180a")),
        now,
    );
    assert!(
        matches!(
            out.as_slice(),
            [Output::Event(Event::PairingEnded(PairingFailure::Expired))]
        ),
        "{out:?}"
    );
}

/// The wrong-code answer, which `ShieldTVMessageParser` logs as an unknown payload.
#[test]
fn the_wrong_code_answer_is_a_wrong_code() {
    let (mut machine, now) = ready_machine();
    machine.handle(Input::Request(1, Request::RequestCode), now);
    machine.handle(Input::Received(hex("080a120308cf08180a")), now);
    machine.handle(
        Input::Request(
            2,
            Request::SendCode {
                code: "123456".into(),
                client_id: "0123456789abcdef".into(),
            },
        ),
        now,
    );
    let out = machine.handle(
        Input::Received(hex("080a121208b510120d0802120957726f6e672050494e180a")),
        now,
    );
    assert!(
        matches!(
            result(&out, 2),
            Some(Err(Error::Pairing(PairingFailure::WrongCode)))
        ),
        "{out:?}"
    );
}

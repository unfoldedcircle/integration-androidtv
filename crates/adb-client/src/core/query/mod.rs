//! The queries of the TV's shell: the command texts and the parsers of their output, without I/O
//! (design D2 to D6 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Each [`Query`] is one fixed command that only reads; nothing of a caller or a user is put into
//! it. Its parser takes the output as text ([`decode`]) and returns the value, or `None` when the
//! output holds no line it knows: another print form, or a TV without the service.
//!
//! What all parsers share (design D2):
//!
//! - Line ends are `\n` or `\r\n`, as a terminal of a TV without `shell_v2` writes them, and
//!   lines are indented differently on the same TV, so they are trimmed.
//! - A line that is not known is skipped. A value that cannot be read is unknown. No input makes
//!   a parser fail or panic.
//! - What is kept is bounded: the number of entries, [`TEXT_MAX`] characters of a text and
//!   [`IDENTIFIER_MAX`] bytes of an identifier. A longer text is cut, an entry with a longer
//!   identifier or beyond the number is dropped, and the result says `truncated`.

use std::borrow::Cow;
use std::time::Duration;

use super::command::{CommandLimits, DEFAULT_COMMAND_TIME, DEFAULT_OUTPUT_LIMIT};
use super::model::{Component, IDENTIFIER_MAX, TEXT_MAX};

pub mod apps;
pub mod foreground;
pub mod input_labels;
pub mod inputs;
pub mod media;
pub mod product;

/// The time of each query: 10 s, the crate's default for a short command.
pub const QUERY_TIME: Duration = DEFAULT_COMMAND_TIME;

/// The most output of the query `foreground`: 16 KiB.
pub const FOREGROUND_OUTPUT_LIMIT: usize = 16 * 1024;

/// The most output of each other query: 256 KiB. The largest seen is 19 KiB.
pub const QUERY_OUTPUT_LIMIT: usize = DEFAULT_OUTPUT_LIMIT;

/// A fixed command of the TV's shell that reads one thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query {
    /// Its name, for the log and for a person.
    pub name: &'static str,
    /// The command, as it is given to the TV's shell.
    pub command: &'static str,
    /// The most bytes of output. Output that reaches it fails the query.
    pub output: usize,
}

impl Query {
    /// The limits of its command.
    #[must_use]
    pub fn limits(&self) -> CommandLimits {
        CommandLimits {
            output: self.output,
            time: QUERY_TIME,
        }
    }
}

/// The output of a command as text. A byte that is not UTF-8 becomes the replacement character.
#[must_use]
pub fn decode(output: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(output)
}

/// A text of the TV within its bound; `None` for an empty one and for the word `null`, which
/// Android prints for "none". A control character becomes a space, so a text is one line and
/// cannot steer a terminal it is printed on. Sets `truncated` when it is cut.
fn text(raw: &str, truncated: &mut bool) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "null" {
        return None;
    }
    let mut chars = raw.chars();
    let kept = chars
        .by_ref()
        .take(TEXT_MAX)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    *truncated |= chars.next().is_some();
    Some(kept)
}

/// An identifier of the TV; `None` for an empty one, and for one over its bound or with a control
/// character, which sets `truncated`: its entry is dropped. An identifier is kept as it is or
/// not at all, since a caller gives it back to the TV; one with a control character is none of
/// Android's, and is not for a log or a terminal (design D17).
fn identifier(raw: &str, truncated: &mut bool) -> Option<String> {
    if raw.len() > IDENTIFIER_MAX || raw.contains(char::is_control) {
        *truncated = true;
        return None;
    }
    (!raw.is_empty()).then(|| raw.to_owned())
}

/// An activity in the form `<package>/<activity>`; `None` for another form, and for one with a
/// name over its bound, which sets `truncated`.
fn component(raw: &str, truncated: &mut bool) -> Option<Component> {
    let component = Component::parse(raw);
    // A component that is refused for its length is longer than one identifier in any case.
    *truncated |= component.is_none() && raw.contains('/') && raw.len() > IDENTIFIER_MAX;
    component
}

/// The fixtures of the parsers' tests; `tests/data/query/README.md` names the device and the
/// state each comes from.
#[cfg(test)]
macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/query/",
            $name,
            ".txt"
        ))
    };
}
#[cfg(test)]
use fixture;

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// A fixture of each print form.
    const FIXTURES: [&str; 15] = [
        fixture!("foreground-shield-home"),
        fixture!("foreground-hisense-input"),
        fixture!("media-shield-lines"),
        fixture!("media-philips-live"),
        fixture!("media-sony-playing"),
        fixture!("media-hisense-app"),
        fixture!("media-onn-paused"),
        fixture!("inputs-sony-input"),
        fixture!("inputs-philips-app"),
        fixture!("inputs-hisense-input"),
        fixture!("inputs-shield-home"),
        fixture!("apps-philips"),
        fixture!("apps-sony"),
        fixture!("apps-onn"),
        fixture!("input-labels"),
    ];

    fn is_text(text: Option<&String>) -> bool {
        text.is_none_or(|text| {
            text.chars().count() <= TEXT_MAX && !text.is_empty() && !text.contains(char::is_control)
        })
    }

    fn is_identifier(id: &str) -> bool {
        !id.is_empty() && id.len() <= IDENTIFIER_MAX && !id.contains(char::is_control)
    }

    fn is_component(component: &Component) -> bool {
        is_identifier(component.package()) && is_identifier(component.activity())
    }

    /// Gives `output` to every parser, whatever query it is of, and checks the bounds of what
    /// each returns.
    fn check(output: &str) {
        if let Some(foreground) = foreground::parse(output) {
            assert!(foreground.activity.iter().all(is_component));
        }
        if let Some(media) = media::parse(output) {
            assert!(media.sessions.len() <= media::SESSIONS_MAX);
            for session in &media.sessions {
                assert!(is_identifier(&session.package) && is_identifier(&session.tag));
                assert!(is_text(session.title.as_ref()) && is_text(session.subtitle.as_ref()));
                let day = super::super::model::POSITION_MAX;
                assert!(
                    session
                        .position
                        .is_none_or(|position| position.as_set() <= day)
                );
                assert!(
                    session
                        .position_at(media.clock)
                        .is_none_or(|position| position <= day)
                );
            }
        }
        if let Some(inputs) = inputs::parse(output) {
            assert!(inputs.inputs.len() <= inputs::INPUTS_MAX);
            assert!(inputs.shown.as_deref().is_none_or(is_identifier));
            for input in &inputs.inputs {
                assert!(is_identifier(&input.id) && is_identifier(&input.package));
                assert!(is_text(input.device.as_ref()));
            }
        }
        if let Some(apps) = apps::parse(output) {
            assert!(apps.activities.len() <= apps::APPS_MAX);
            assert!(apps.activities.iter().all(is_component));
        }
        if let Some(product) = product::parse(output) {
            assert!(is_text(product.manufacturer.as_ref()) && is_text(product.model.as_ref()));
        }
        if let Some(value) = input_labels::parse(output) {
            assert!(value.labels.len() <= input_labels::LABELS_MAX);
            assert!(value.hidden.len() <= input_labels::LABELS_MAX);
            assert!(value.hidden.iter().all(|id| is_identifier(id)));
            for entry in &value.labels {
                assert!(is_identifier(&entry.id) && is_text(Some(&entry.label)));
            }
        }
    }

    /// Pieces of the known lines, so that random outputs get past the first check of a line.
    const PIECES: [&str; 54] = [
        "ResumedActivity: ",
        "topResumedActivity=",
        "ActivityRecord{a1 u0 ",
        "com.example.tv/.Main",
        " t1}",
        "mWakefulness=",
        "Awake",
        "uptime ",
        "1e300",
        "Media button session is ",
        "Sessions Stack - have 3 sessions:",
        "tag com.example.tv/tag (userId=0)",
        "com.example.tv/tag (userId=0)",
        "(userId=0)",
        "package=",
        "active=true",
        "state=PlaybackState {state=",
        "PLAYING(3)",
        ", position=",
        ", speed=",
        ", updated=",
        ", actions=",
        "metadata: size=1, description=",
        "null",
        "queueTitle=",
        "inputMap: inputId -> TvInputState",
        "a/b/HW1: info: TvInputInfo{id=a/b/HW1, pkg=a, service=b}; state: ",
        "a/b/HDMI300004: info: TvInputInfo{",
        "mHardwareList:",
        "TvInputHardwareInfo {id=1, type=9, hdmi_port=",
        "mHdmiDeviceList:",
        "CEC: logical_address: 0x04 display_name: ",
        " power_status: 0 physical_address: 0x3000 port_id: 3",
        "mHardwareInputIdMap: deviceId -> inputId",
        "1: a/b/HW1",
        "sessionStateMap: a -> b",
        "a@1: b",
        "inputId: ",
        "mainSessionToken: a@1",
        "2 activities found:",
        "manufacturer ",
        "model ",
        "labels\n",
        "\nhidden\n",
        "a%2Fb%2FHW1",
        "a/b/HW2,",
        "Games%20console",
        "%C3",
        ",",
        ":",
        "/",
        "\n",
        "\r\n",
        " ",
    ];

    fn output_of_pieces() -> impl Strategy<Value = String> {
        let piece = prop_oneof![
            6 => prop::sample::select(&PIECES[..]).prop_map(str::to_owned),
            3 => Just("\n".to_owned()),
            1 => any::<i64>().prop_map(|n| n.to_string()),
            1 => any::<f32>().prop_map(|n| n.to_string()),
            1 => any::<String>(),
            1 => "[a-z]{200,400}",
        ];
        prop::collection::vec(piece, 0..120).prop_map(|pieces| pieces.concat())
    }

    /// A fixture with a part taken out, repeated or replaced.
    fn damaged_fixture() -> impl Strategy<Value = Vec<u8>> {
        (
            prop::sample::select(&FIXTURES[..]),
            any::<prop::sample::Index>(),
            0..400_usize,
            prop::collection::vec(any::<u8>(), 0..40),
            0..30_usize,
        )
            .prop_map(|(fixture, at, len, insert, repeat)| {
                let bytes = fixture.as_bytes();
                let start = at.index(bytes.len());
                let end = (start + len).min(bytes.len());
                let mut output = bytes[..start].to_vec();
                output.extend(insert);
                output.extend(bytes[start..end].repeat(repeat));
                output.extend(&bytes[end..]);
                output
            })
    }

    proptest! {
        #[test]
        fn no_text_breaks_a_parser_or_its_bounds(output in any::<String>()) {
            check(&output);
        }

        #[test]
        fn no_bytes_break_a_parser(output in prop::collection::vec(any::<u8>(), 0..2000)) {
            check(&decode(&output));
        }

        #[test]
        fn no_mix_of_known_lines_breaks_a_parser_or_its_bounds(output in output_of_pieces()) {
            check(&output);
        }

        #[test]
        fn no_damaged_output_breaks_a_parser_or_its_bounds(output in damaged_fixture()) {
            check(&decode(&output));
        }
    }

    #[test]
    fn line_ends_of_a_terminal_make_no_difference() {
        for fixture in FIXTURES {
            let terminal = fixture.replace('\n', "\r\n");
            assert_eq!(foreground::parse(&terminal), foreground::parse(fixture));
            assert_eq!(media::parse(&terminal), media::parse(fixture));
            assert_eq!(inputs::parse(&terminal), inputs::parse(fixture));
            assert_eq!(apps::parse(&terminal), apps::parse(fixture));
            assert_eq!(input_labels::parse(&terminal), input_labels::parse(fixture));
        }
    }

    #[test]
    fn bytes_that_are_not_utf_8_become_the_replacement_character() {
        let output = b"Sessions Stack - have 1 sessions:\ntag a/tag (userId=0)\n\
                       metadata: size=1, description=A \xff title, null, null\n";
        let media = media::parse(&decode(output)).expect("recognised");
        assert_eq!(media.sessions[0].title.as_deref(), Some("A \u{fffd} title"));
    }

    #[test]
    fn an_output_without_a_known_line_is_told_from_an_empty_one() {
        let unknown = "Something else\n  value=1\n";
        assert_eq!(foreground::parse(unknown), None);
        assert_eq!(media::parse(unknown), None);
        assert_eq!(inputs::parse(unknown), None);
        assert_eq!(apps::parse(unknown), None);
        assert_eq!(input_labels::parse(unknown), None);
        assert_eq!(product::parse(unknown), None);

        let foreground = foreground::parse("ResumedActivity: null\n").expect("recognised");
        assert_eq!(foreground.activity, None);
        let media = media::parse("Sessions Stack - have 0 sessions:\n").expect("recognised");
        assert!(media.sessions.is_empty());
        let inputs = inputs::parse("inputMap: inputId -> TvInputState\n").expect("recognised");
        assert!(inputs.inputs.is_empty());
        let apps = apps::parse("0 activities found:\n").expect("recognised");
        assert!(apps.activities.is_empty());
        let labels = input_labels::parse("labels\nnull\nhidden\nnull\n").expect("recognised");
        assert!(labels.labels.is_empty() && labels.hidden.is_empty());
    }

    #[test]
    fn a_text_is_cut_and_told() {
        let mut truncated = false;
        let longest = "é".repeat(TEXT_MAX);
        assert_eq!(text(&longest, &mut truncated).as_ref(), Some(&longest));
        assert!(!truncated);
        assert_eq!(text(&format!("{longest}x"), &mut truncated), Some(longest));
        assert!(truncated);

        let mut truncated = false;
        assert_eq!(
            text(" a\u{1b}[2J\tb ", &mut truncated).as_deref(),
            Some("a [2J b")
        );
        assert_eq!(text("null", &mut truncated), None);
        assert_eq!(text("  ", &mut truncated), None);
        assert!(!truncated);
    }

    #[test]
    fn an_identifier_over_its_bound_is_dropped_and_told() {
        let mut truncated = false;
        let longest = "é".repeat(127) + "x";
        assert_eq!(
            identifier(&longest, &mut truncated).as_ref(),
            Some(&longest)
        );
        assert_eq!(identifier("", &mut truncated), None);
        assert!(!truncated);
        assert_eq!(identifier(&format!("{longest}x"), &mut truncated), None);
        assert!(truncated);

        let mut truncated = false;
        assert_eq!(component("no component", &mut truncated), None);
        assert!(!truncated);
        assert_eq!(
            component(&format!("{longest}x/.Main"), &mut truncated),
            None
        );
        assert!(truncated);
    }

    #[test]
    fn the_limits_are_those_of_the_design() {
        for query in [
            foreground::QUERY,
            media::QUERY,
            inputs::QUERY,
            apps::QUERY,
            input_labels::QUERY,
            product::QUERY,
        ] {
            assert_eq!(query.limits().time, Duration::from_secs(10));
            assert_eq!(query.limits().output, query.output);
        }
    }
}

//! The labels the user gave the TV's inputs, and the inputs the user hid (task 1.8 of the change
//! adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The TV keeps both in secure settings, which its shell can read and the helper cannot. The
//! query prints each after a line with its name:
//!
//! ```text
//! labels
//! com.example.1%2F.HdmiService%2FHW4,Games%20console:com.example.1%2F.HdmiService%2FHW2,Radio
//! hidden
//! com.example.1%2F.HdmiService%2FHW3
//! ```
//!
//! AOSP's `TvInputInfo.TvInputSettings` writes the settings: the entries are joined by `:`, an
//! identifier and its label by `,`, and both are encoded by `Uri.encode`, so neither separator is
//! in them. A setting that was never written is `null`. Two Sony TVs with Android 12 keep them in
//! this form (device check 8.9); no other TV was checked, and a vendor's settings app may keep the
//! labels elsewhere.

use std::fmt;

use super::{QUERY_OUTPUT_LIMIT, Query, identifier, text};
use crate::core::helper::line::hex_digit;

/// Asks for the user's labels of the inputs and the inputs the user hid, of the user account the
/// TV shows.
pub const QUERY: Query = Query {
    name: "input-labels",
    command: "echo labels; settings get secure tv_input_custom_labels; \
              echo hidden; settings get secure tv_input_hidden_inputs",
    output: QUERY_OUTPUT_LIMIT,
};

/// The most labels, and the most hidden inputs, kept: as many as inputs.
pub const LABELS_MAX: usize = super::inputs::INPUTS_MAX;

/// What the user set for the TV's inputs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct InputLabels {
    /// The labels the user gave, at most [`LABELS_MAX`], in the order of the setting, which has
    /// no meaning. An input the user did not rename is not among them.
    pub labels: Vec<InputLabel>,
    /// The identifiers of the inputs the user hid, at most [`LABELS_MAX`].
    pub hidden: Vec<String>,
    /// Whether an entry was dropped or a label was cut.
    pub truncated: bool,
}

impl InputLabels {
    /// The label the user gave the input with the identifier `id`, if any.
    #[must_use]
    pub fn label(&self, id: &str) -> Option<&str> {
        let entry = self.labels.iter().find(|entry| entry.id == id)?;
        Some(&entry.label)
    }

    /// Whether the user hid the input with the identifier `id`.
    #[must_use]
    pub fn is_hidden(&self, id: &str) -> bool {
        self.hidden.iter().any(|hidden| hidden == id)
    }
}

/// The label the user gave an input.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InputLabel {
    /// The identifier of the input, as [`TvInput::id`](super::inputs::TvInput::id).
    pub id: String,
    /// The user's label.
    pub label: String,
}

/// Never prints the label (design D17).
impl fmt::Debug for InputLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = self.label.chars().count();
        f.debug_struct("InputLabel")
            .field("id", &self.id)
            .field("label", &format_args!("{length} characters"))
            .finish()
    }
}

/// Reads the output of [`QUERY`]. `None` unless it holds the value of both settings in the known
/// form: a setting that could not be read is not told as one without entries.
#[must_use]
pub fn parse(output: &str) -> Option<InputLabels> {
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    // The value is the line after the name. Without one the next name follows, or the end.
    let value = |name: &str| {
        let at = lines.iter().position(|line| *line == name)?;
        lines.get(at + 1).copied().filter(|line| *line != "hidden")
    };
    let mut truncated = false;
    let labels = entries(value("labels")?, &mut truncated, |entry, truncated| {
        let (id, label) = entry.split_once(',')?;
        let id = input_id(id)?;
        let label = text(&decode_uri(label), truncated);
        Some(identifier(&id, truncated).zip(label))
    })?;
    let hidden = entries(value("hidden")?, &mut truncated, |entry, truncated| {
        Some(identifier(&input_id(entry)?, truncated))
    })?;
    Some(InputLabels {
        labels: labels
            .into_iter()
            .map(|(id, label)| InputLabel { id, label })
            .collect(),
        hidden,
        truncated,
    })
}

/// Reads the entries of a setting with `read`, which returns `None` for an entry of another form
/// and `Some(None)` for one that is dropped. `None` if the setting has entries and all are of
/// another form.
fn entries<T>(
    setting: &str,
    truncated: &mut bool,
    read: impl Fn(&str, &mut bool) -> Option<Option<T>>,
) -> Option<Vec<T>> {
    let mut kept = Vec::new();
    if setting.is_empty() || setting == "null" {
        return Some(kept);
    }
    let mut known = false;
    for entry in setting.split(':') {
        let Some(entry) = read(entry, truncated) else {
            continue;
        };
        known = true;
        if kept.len() == LABELS_MAX {
            *truncated = true;
            break;
        }
        kept.extend(entry);
    }
    known.then_some(kept)
}

/// The identifier of an input from its encoded form; `None` for a text that cannot be one. An
/// identifier begins with its service, `<package>/<class>`, which tells it from an error text.
fn input_id(raw: &str) -> Option<String> {
    let id = decode_uri(raw);
    let service = id.find('/').is_some_and(|at| at > 0);
    let other = |c: char| c.is_whitespace() || c.is_control() || c == char::REPLACEMENT_CHARACTER;
    (service && !id.contains(other)).then_some(id)
}

/// Decodes what Android's `Uri.encode` wrote. As Android's `Uri.decode` it takes a character that
/// should have been encoded as it is; an escape that is none, and bytes that are not UTF-8,
/// become the replacement character.
fn decode_uri(raw: &str) -> String {
    let mut bytes = Vec::with_capacity(raw.len());
    let mut rest = raw.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let escape = after.split_first_chunk::<2>().and_then(|(digits, after)| {
            let byte = hex_digit(digits[0])? << 4 | hex_digit(digits[1])?;
            Some((byte, after))
        });
        if let Some((byte, after)) = escape {
            bytes.push(byte);
            rest = after;
        } else {
            bytes.extend_from_slice("\u{fffd}".as_bytes());
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::super::fixture;
    use super::*;
    use crate::core::model::{IDENTIFIER_MAX, TEXT_MAX};

    const SERVICE: &str = "com.sony.dtv.tvinput.external/.ExternalTvInputService";

    /// The output for the values of the two settings.
    fn output(labels: &str, hidden: &str) -> String {
        format!("labels\n{labels}\nhidden\n{hidden}\n")
    }

    #[test]
    fn the_command_reads_the_two_settings() {
        assert_eq!(
            QUERY.command,
            "echo labels; settings get secure tv_input_custom_labels; \
             echo hidden; settings get secure tv_input_hidden_inputs"
        );
        assert_eq!(QUERY.output, 256 * 1024);
    }

    #[test]
    fn an_input_the_user_named() {
        let value = parse(fixture!("input-labels")).expect("recognised");
        assert_eq!(value.labels.len(), 3);
        assert_eq!(
            value.label(&format!("{SERVICE}/HW4")),
            Some("Games console")
        );
        assert_eq!(value.label(&format!("{SERVICE}/HW5")), None);
        assert!(!value.truncated);
    }

    #[test]
    fn a_label_with_the_separators_of_the_setting() {
        let value = parse(fixture!("input-labels")).expect("recognised");
        assert_eq!(
            value.label(&format!("{SERVICE}/HW2")),
            Some("Küche: Radio, 映画 & 100 %")
        );
        // What `Uri.encode` leaves as it is.
        assert_eq!(
            value.label(&format!("{SERVICE}/HW3")),
            Some("Bob's_box-(old)!~*.")
        );
    }

    #[test]
    fn an_input_the_user_hid() {
        let value = parse(fixture!("input-labels")).expect("recognised");
        assert_eq!(
            value.hidden,
            [
                format!("{SERVICE}/HW6"),
                "com.sony.dtv.tvinput.tuner/.DvbOpv1InputService/HW0".to_owned()
            ]
        );
        assert!(value.is_hidden(&format!("{SERVICE}/HW6")));
        assert!(!value.is_hidden(&format!("{SERVICE}/HW4")));
    }

    #[test]
    fn the_user_set_nothing() {
        // A setting never written, and one whose last entry was taken away.
        for output in [output("null", "null"), output("", ""), output("null", "")] {
            assert_eq!(parse(&output), Some(InputLabels::default()), "{output:?}");
        }
        let hidden = parse(&output("null", "a%2Fb")).expect("recognised");
        assert_eq!((hidden.labels.len(), hidden.hidden.len()), (0, 1));
    }

    #[test]
    fn a_setting_that_cannot_be_read_is_not_an_empty_one() {
        for output in [
            "",
            "labels\nhidden\n",
            "labels\nnull\n",
            "labels\nnull\nhidden\n",
            "hidden\nnull\n",
            // A TV without `shell_v2` prints the error text among the output.
            "labels\r\n/system/bin/sh: settings: not found\r\nhidden\r\n\
             /system/bin/sh: settings: not found\r\n",
            "labels\ncmd: Can't find service: settings\nhidden\nnull\n",
            "labels\nnull\nhidden\ncmd: Can't find service: settings\n",
            // Another form.
            "labels\n{\"HW4\":\"Games\"}\nhidden\nnull\n",
        ] {
            assert_eq!(parse(output), None, "{output:?}");
        }
    }

    #[test]
    fn an_entry_of_another_form_is_skipped() {
        let value = parse(&output(
            "a%2Fb,One:nothing:,No id:%zz%2Fb,Damaged:a%2Fc,:a%2Fd,Two",
            "a%2Fb:%ff%2Fb:no service:",
        ))
        .expect("recognised");
        let labels: Vec<_> = value.labels.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["One", "Two"]);
        assert_eq!(value.hidden, ["a/b"]);
        assert!(!value.truncated);
    }

    #[test]
    fn a_label_that_is_not_encoded_as_android_does() {
        // Lower-case digits, a character left as it is, a damaged escape and bytes that are no
        // UTF-8; a control character becomes a space.
        let value = parse(&output(
            "a/b/HW1,K%c3%bcche oben:a/b/HW2,50% off%ff%0aend",
            "null",
        ))
        .expect("recognised");
        assert_eq!(value.label("a/b/HW1"), Some("Küche oben"));
        assert_eq!(value.label("a/b/HW2"), Some("50\u{fffd} off\u{fffd} end"));
    }

    #[test]
    fn what_is_over_a_bound_is_cut_or_dropped_and_told() {
        let long = "L".repeat(TEXT_MAX + 1);
        let value = parse(&output(&format!("a/b,{long}"), "null")).expect("recognised");
        assert_eq!(value.label("a/b"), Some(&long[..TEXT_MAX]));
        assert!(value.truncated);

        let long = format!("a/{}", "b".repeat(IDENTIFIER_MAX));
        let value = parse(&output(&format!("{long},One:a/b,Two"), &long)).expect("recognised");
        assert_eq!((value.labels.len(), value.hidden.len()), (1, 0));
        assert!(value.truncated);

        let ids = |count: usize| {
            let ids: Vec<String> = (0..count).map(|n| format!("a%2Fb%2FHW{n}")).collect();
            ids.join(":")
        };
        let value = parse(&output("null", &ids(LABELS_MAX))).expect("recognised");
        assert_eq!((value.hidden.len(), value.truncated), (64, false));
        let value = parse(&output("null", &ids(LABELS_MAX + 1))).expect("recognised");
        assert_eq!((value.hidden.len(), value.truncated), (64, true));
    }

    #[test]
    fn debug_hides_the_label() {
        let value = parse(fixture!("input-labels")).expect("recognised");
        let debug = format!("{value:?}");
        assert!(debug.contains("13 characters"), "{debug}");
        assert!(!debug.contains("Games"), "{debug}");
    }
}

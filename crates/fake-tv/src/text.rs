//! The text field of the simulated TV: what it reports and how it applies the client's edits, as
//! design D19 of the change protocol-crate describes remote service 7.1.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use androidtv_remote::proto::remote::remote_ime_edit::Edit;
use androidtv_remote::proto::remote::{
    RemoteEditorInfo, RemoteExtractedText, RemoteImeBatchEdit, RemoteKeyCode,
};
use androidtv_remote::session::{TextField, text_len};

/// A "batch edit" of the client, as it was sent, and whether the TV applied it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchEdit {
    /// The editor it names; 0 when left out.
    pub editor_id: i32,
    /// The text id it names; 0 when left out.
    pub text_id: i32,
    /// Its edits, in order.
    pub edits: Vec<TextEdit>,
    /// Whether the TV applied it: a field had the focus, the editor matched, and the text id was
    /// the latest or the client had made the last edit. Otherwise it was ignored, as a TV does.
    pub applied: bool,
}

/// One edit of a [`BatchEdit`]. Positions count UTF-16 code units; 0 is a field left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEdit {
    /// "Replace text": the text from `start` to `end` replaced by `text`.
    Replace {
        /// Start of the replaced part.
        start: i32,
        /// End of the replaced part.
        end: i32,
        /// The new text.
        text: String,
    },
    /// "Set selection".
    Selection {
        /// Start of the selection.
        start: i32,
        /// End of the selection.
        end: i32,
    },
    /// "Editor action" with the action.
    Action(i32),
    /// An edit without any of them.
    Empty,
}

impl BatchEdit {
    /// The record of `batch`, not applied.
    pub(crate) fn of(batch: &RemoteImeBatchEdit) -> Self {
        Self {
            editor_id: batch.editor_info_id(),
            text_id: batch.extracted_text_id(),
            edits: batch
                .edits
                .iter()
                .map(|edit| edit.edit.as_ref().map_or(TextEdit::Empty, TextEdit::from))
                .collect(),
            applied: false,
        }
    }
}

impl From<&Edit> for TextEdit {
    fn from(edit: &Edit) -> Self {
        match edit {
            Edit::ReplaceText(replace) => Self::Replace {
                start: replace.start(),
                end: replace.end(),
                text: replace.text().to_owned(),
            },
            Edit::SetSelection(selection) => Self::Selection {
                start: selection.start(),
                end: selection.end(),
            },
            Edit::EditorAction(action) => Self::Action(action.action()),
        }
    }
}

/// The text field that has the focus on the simulated TV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Field {
    /// What "start input" tells about the field; its `text` is not used.
    pub(crate) info: TextField,
    pub(crate) text: String,
    pub(crate) text_id: i32,
    /// The cursor or selection, in UTF-16 positions.
    pub(crate) selection: (i32, i32),
    /// The session whose edit made the text; `None` for a change on the TV.
    pub(crate) edited_by: Option<u64>,
}

impl Field {
    /// A field with the text of `info` (empty with id 1 without one), the cursor at its end.
    pub(crate) fn new(info: TextField) -> Self {
        let (text, text_id) = info
            .text
            .as_ref()
            .map_or((String::new(), 1), |t| (t.text.clone(), t.id));
        let end = position(&text);
        Self {
            info: TextField { text: None, ..info },
            text,
            text_id,
            selection: (end, end),
            edited_by: None,
        }
    }

    /// The editor information of "start input".
    pub(crate) fn editor_info(&self) -> RemoteEditorInfo {
        let info = &self.info;
        RemoteEditorInfo {
            id: Some(info.editor_id),
            input_type: Some(info.input_type),
            ime_options: Some(info.ime_options),
            action_label: Some(info.action_label.clone()).filter(|l| !l.is_empty()),
            action_id: Some(info.action_id),
            hint_text: Some(info.hint.clone()),
            label: Some(info.label.clone()),
            package_name: Some(info.package.clone()),
            field_id: Some(info.field_id),
            field_name: Some(info.field_name.clone()),
            ..Default::default()
        }
    }

    /// The text as the TV sends it.
    pub(crate) fn extracted_text(&self) -> RemoteExtractedText {
        RemoteExtractedText {
            id: Some(self.text_id),
            text: Some(self.text.clone()),
            selection_start: Some(self.selection.0),
            selection_end: Some(self.selection.1),
            ..Default::default()
        }
    }

    /// Applies the batch edit of `session`, as a TV does: only with edits, only for this field's
    /// editor, and only with the latest text id unless `session` made the last edit. An edit with positions
    /// outside the text, or inside a character, is skipped. A changed text gets a new id and
    /// counts as the session's. Returns the record of the batch and the actions it ran.
    pub(crate) fn apply(
        &mut self,
        session: u64,
        batch: &RemoteImeBatchEdit,
    ) -> (BatchEdit, Vec<i32>) {
        let mut record = BatchEdit::of(batch);
        let current = record.text_id == self.text_id || self.edited_by == Some(session);
        if record.edits.is_empty() || record.editor_id != self.info.editor_id || !current {
            return (record, Vec::new());
        }
        record.applied = true;
        let mut actions = Vec::new();
        let before = self.text.clone();
        for edit in &record.edits {
            match edit {
                TextEdit::Replace { start, end, text } => self.replace(*start, *end, text),
                TextEdit::Selection { start, end } => self.selection = (*start, *end),
                TextEdit::Action(action) => actions.push(*action),
                TextEdit::Empty => {}
            }
        }
        if self.text != before {
            self.text_id += 1;
            self.edited_by = Some(session);
        }
        (record, actions)
    }

    /// Replaces the UTF-16 range `[start, end)`; puts the cursor after the new text.
    fn replace(&mut self, start: i32, end: i32, text: &str) {
        let (Some(from), Some(to)) = (byte_index(&self.text, start), byte_index(&self.text, end))
        else {
            return;
        };
        if from > to {
            return;
        }
        self.text.replace_range(from..to, text);
        let cursor = start + position(text);
        self.selection = (cursor, cursor);
    }

    /// Applies a key that came through the input method: a letter (lower case, no Shift comes
    /// with it), a digit or the space is typed at the end, `DEL` deletes the last character.
    /// Not marked as an edit of the client. Returns whether the text changed.
    pub(crate) fn type_key(&mut self, key_code: i32) -> bool {
        let letter = |first: RemoteKeyCode, base: char| {
            let offset = u32::try_from(key_code - first as i32).ok()?;
            char::from_u32(u32::from(base) + offset)
        };
        let typed = match key_code {
            c if (RemoteKeyCode::KeycodeA as i32..=RemoteKeyCode::KeycodeZ as i32).contains(&c) => {
                letter(RemoteKeyCode::KeycodeA, 'a')
            }
            c if (RemoteKeyCode::Keycode0 as i32..=RemoteKeyCode::Keycode9 as i32).contains(&c) => {
                letter(RemoteKeyCode::Keycode0, '0')
            }
            c if c == RemoteKeyCode::KeycodeSpace as i32 => Some(' '),
            c if c == RemoteKeyCode::KeycodeDel as i32 => {
                if self.text.pop().is_none() {
                    return false;
                }
                None
            }
            _ => return false,
        };
        if let Some(c) = typed {
            self.text.push(c);
        }
        self.changed_on_tv();
        true
    }

    /// Types a batch for no known field into this field ([`type_blind`]), as key events: a new
    /// id, not the client's edit. Returns whether the text changed.
    pub(crate) fn type_blind(&mut self, batch: &RemoteImeBatchEdit) -> bool {
        let changed = type_blind(&mut self.text, batch);
        if changed {
            self.changed_on_tv();
        }
        changed
    }

    /// Sets the text as typed on the TV: a new id, not the client's edit.
    pub(crate) fn set_text(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.changed_on_tv();
    }

    fn changed_on_tv(&mut self) {
        let end = position(&self.text);
        self.selection = (end, end);
        self.text_id += 1;
        self.edited_by = None;
    }
}

/// Types a batch for no known field (the editor 0) into `text` as the TV does: for each "replace
/// text", `end - start` deletions, then its text, as key events; selections and actions are
/// ignored. Returns whether `text` changed.
pub(crate) fn type_blind(text: &mut String, batch: &RemoteImeBatchEdit) -> bool {
    let before = text.clone();
    for edit in &batch.edits {
        if let Some(Edit::ReplaceText(replace)) = &edit.edit {
            for _ in 0..(replace.end() - replace.start()).max(0) {
                text.pop();
            }
            text.push_str(replace.text());
        }
    }
    *text != before
}

/// The length of `text` as a protocol position.
fn position(text: &str) -> i32 {
    i32::try_from(text_len(text)).unwrap_or(i32::MAX)
}

/// The byte index of the UTF-16 position `position` of `text`; `None` outside the text or
/// inside a character.
fn byte_index(text: &str, position: i32) -> Option<usize> {
    let mut units = usize::try_from(position).ok()?;
    for (index, c) in text.char_indices() {
        if units == 0 {
            return Some(index);
        }
        units = units.checked_sub(c.len_utf16())?;
    }
    (units == 0).then_some(text.len())
}

#[cfg(test)]
mod tests {
    use androidtv_remote::proto::remote::{RemoteImeEdit, RemoteImeReplaceText};

    use super::*;

    fn field(text: &str) -> Field {
        Field::new(TextField {
            editor_id: 7,
            text: Some(androidtv_remote::session::FieldText {
                id: 3,
                text: text.to_owned(),
                ..Default::default()
            }),
            ..TextField::default()
        })
    }

    fn replace(editor: i32, text_id: i32, start: i32, end: i32, text: &str) -> RemoteImeBatchEdit {
        RemoteImeBatchEdit {
            editor_info_id: Some(editor),
            extracted_text_id: Some(text_id),
            edits: vec![RemoteImeEdit {
                edit: Some(Edit::ReplaceText(RemoteImeReplaceText {
                    start: Some(start),
                    end: Some(end),
                    text: Some(text.to_owned()),
                })),
            }],
        }
    }

    #[test]
    fn positions_are_utf16_code_units() {
        for (text, position, index) in [
            ("", 0, Some(0)),
            ("abc", 3, Some(3)),
            ("abc", 4, None),
            ("é", 1, Some(2)),
            ("😀a", 2, Some(4)),
            // Inside the emoji.
            ("😀a", 1, None),
            ("a", -1, None),
        ] {
            assert_eq!(byte_index(text, position), index, "{text} {position}");
        }
    }

    #[test]
    fn a_replace_with_matching_ids_is_applied_and_counts_as_the_client_s() {
        let mut f = field("a😀");
        let (record, actions) = f.apply(1, &replace(7, 3, 0, 3, "é😀b"));
        assert!(record.applied);
        assert!(actions.is_empty());
        assert_eq!(
            (f.text.as_str(), f.text_id, f.edited_by),
            ("é😀b", 4, Some(1))
        );
        assert_eq!(f.selection, (4, 4));
        // The same client may edit with the old id; another may not.
        assert!(f.apply(1, &replace(7, 3, 0, 4, "x")).0.applied);
        assert_eq!(f.text, "x");
        assert!(!f.apply(2, &replace(7, 3, 0, 1, "y")).0.applied);
        assert!(!f.apply(1, &replace(8, 5, 0, 1, "y")).0.applied);
        assert_eq!(f.text, "x");
    }

    #[test]
    fn a_batch_without_edits_is_dropped() {
        let mut f = field("ab");
        let empty = RemoteImeBatchEdit {
            editor_info_id: Some(7),
            extracted_text_id: Some(3),
            edits: Vec::new(),
        };
        assert!(!f.apply(1, &empty).0.applied);
    }

    #[test]
    fn typing_blind_deletes_then_types_and_ignores_the_rest() {
        let mut text = "abc".to_owned();
        let mut batch = replace(0, 0, 1, 3, "xy");
        batch.edits.push(RemoteImeEdit {
            edit: Some(Edit::EditorAction(
                androidtv_remote::proto::remote::RemoteImeEditorAction { action: Some(3) },
            )),
        });
        assert!(type_blind(&mut text, &batch));
        assert_eq!(text, "axy");
        let mut f = field("ab");
        assert!(f.type_blind(&replace(0, 0, 0, 0, "c")));
        assert_eq!((f.text.as_str(), f.text_id, f.edited_by), ("abc", 4, None));
    }

    #[test]
    fn an_edit_outside_the_text_is_skipped() {
        let mut f = field("ab");
        let (record, _) = f.apply(1, &replace(7, 3, 0, 5, "x"));
        assert!(record.applied);
        assert_eq!((f.text.as_str(), f.text_id), ("ab", 3));
    }

    #[test]
    fn input_method_keys_type_at_the_end() {
        let mut f = field("");
        for key in [
            RemoteKeyCode::KeycodeH,
            RemoteKeyCode::KeycodeI,
            RemoteKeyCode::KeycodeSpace,
            RemoteKeyCode::Keycode7,
            RemoteKeyCode::KeycodeDel,
        ] {
            assert!(f.type_key(key as i32), "{key:?}");
        }
        assert_eq!((f.text.as_str(), f.edited_by), ("hi ", None));
        assert!(!f.type_key(RemoteKeyCode::KeycodeHome as i32));
    }
}

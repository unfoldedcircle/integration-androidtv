//! Text input through the TV's input method: the text command, which waits for a focused text
//! field, sets its text and runs its action, and the lines both it and `keys` print for what the
//! TV reports about its text field.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::time::Duration;

use androidtv_remote::session::{FieldText, Session, TextField, TextInput};
use tokio::time::Instant;

use crate::Error;

/// How long the TV may take to confirm an edit or to report what an action did.
pub(crate) const CONFIRM_WAIT: Duration = Duration::from_secs(3);

/// Android's `InputType.TYPE_MASK_CLASS`.
const TYPE_MASK_CLASS: i32 = 0x0f;
/// Android's `InputType.TYPE_TEXT_FLAG_MULTI_LINE`.
const TYPE_TEXT_FLAG_MULTI_LINE: i32 = 0x2_0000;

/// The name of Android's `EditorInfo.IME_ACTION_*` `action`, for example `search`.
pub(crate) fn action_name(action: i32) -> String {
    let name = match action {
        0 => "unspecified",
        1 => "none",
        2 => "go",
        3 => "search",
        4 => "send",
        5 => "next",
        6 => "done",
        7 => "previous",
        _ => return format!("custom {action}"),
    };
    name.to_owned()
}

/// What Android's `InputType` `input_type` says, for example `text, password`.
pub(crate) fn input_type_name(input_type: i32) -> String {
    let class = input_type & TYPE_MASK_CLASS;
    let mut name = match class {
        0 => "none".to_owned(),
        1 => "text".to_owned(),
        2 => "number".to_owned(),
        3 => "phone".to_owned(),
        4 => "date and time".to_owned(),
        other => format!("class {other}"),
    };
    if is_password(input_type) {
        name.push_str(", password");
    }
    if class == 1 && input_type & TYPE_TEXT_FLAG_MULTI_LINE != 0 {
        name.push_str(", multi-line");
    }
    name
}

/// Whether a field of `input_type` takes a password ([`TextField::is_password`]).
fn is_password(input_type: i32) -> bool {
    TextField {
        input_type,
        ..TextField::default()
    }
    .is_password()
}

/// `text` as printed for `field`: quoted, or a dot for each character of a password, so that a
/// report pasted into an issue shows none. The TV's text of a password field is not reliable.
pub(crate) fn shown(text: &str, field: Option<&TextField>) -> String {
    if field.is_some_and(TextField::is_password) {
        format!("{:?} (password)", "•".repeat(text.chars().count()))
    } else {
        format!("{text:?}")
    }
}

/// The line for a field that got the focus.
pub(crate) fn field_line(field: &TextField) -> String {
    let mut line = String::from("← text field:");
    let mut parts = Vec::new();
    if !field.hint.is_empty() {
        parts.push(format!("hint {:?}", field.hint));
    }
    if !field.label.is_empty() {
        parts.push(format!("label {:?}", field.label));
    }
    parts.push(format!(
        "input type {:#x} ({})",
        field.input_type,
        input_type_name(field.input_type)
    ));
    let label = if field.action_label.is_empty() {
        String::new()
    } else {
        format!(" {:?}", field.action_label)
    };
    parts.push(match field.action() {
        Some(action) => format!("enter action {action} ({}){label}", action_name(action)),
        None => format!("no enter action{label}"),
    });
    parts.push(match &field.text {
        Some(text) => format!("text {}", shown(&text.text, Some(field))),
        None => "text not reported".to_owned(),
    });
    if !field.package.is_empty() {
        parts.push(format!("app {}", field.package));
    }
    line.push(' ');
    line.push_str(&parts.join(", "));
    line
}

/// The line for running the action of `field`: the editor action, or the enter key for a field
/// without an action.
pub(crate) fn action_line(field: &TextField) -> String {
    match field.action() {
        Some(action) => format!("→ editor action {action} ({})", action_name(action)),
        None => "→ ENTER (the field has no action)".to_owned(),
    }
}

/// Whether two fields are the same field, whatever their text.
fn same_field(a: &TextField, b: &TextField) -> bool {
    TextField {
        text: None,
        ..a.clone()
    } == TextField {
        text: None,
        ..b.clone()
    }
}

/// What changed in the TV's text input between `before` and `now`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TextNews {
    /// The lines to print.
    pub(crate) lines: Vec<String>,
    /// The text to take over: `Some(None)` when no field has the focus any more, `Some(text)`
    /// when a field got the focus or the TV changed its text; `None` when the change was the
    /// probe's own edit, whose text the probe already has (and may be ahead of).
    pub(crate) text: Option<Option<String>>,
}

/// The lines and the text to take over for a change of the TV's text input.
pub(crate) fn text_news(before: &TextInput, now: &TextInput) -> TextNews {
    let mut news = TextNews {
        lines: Vec::new(),
        text: None,
    };
    match (&before.field, &now.field) {
        (Some(_), None) => {
            news.lines.push("← no text field".to_owned());
            news.text = Some(None);
        }
        (Some(old), Some(field)) if same_field(old, field) => {
            if let Some(line) = text_line(old.text.as_ref(), field) {
                news.lines.push(line);
            }
            if let Some(text) = field.text.as_ref().filter(|text| {
                !text.predicted && old.text.as_ref().map(|t| &t.text) != Some(&text.text)
            }) {
                news.text = Some(Some(text.text.clone()));
            }
        }
        (_, Some(field)) => {
            news.lines.push(field_line(field));
            news.text = Some(Some(
                field
                    .text
                    .as_ref()
                    .map(|text| text.text.clone())
                    .unwrap_or_default(),
            ));
        }
        (None, None) => {}
    }
    if before.keyboard != now.keyboard {
        news.lines.push(format!(
            "← keyboard {}",
            if now.keyboard { "shown" } else { "hidden" }
        ));
    }
    news
}

/// The line for a change of the text of `field`, or of its selection only.
fn text_line(before: Option<&FieldText>, field: &TextField) -> Option<String> {
    let text = field.text.as_ref()?;
    if before.map(|b| (&b.text, b.id)) == Some((&text.text, text.id)) {
        let moved = before.map(|b| (b.selection_start, b.selection_end))
            != Some((text.selection_start, text.selection_end));
        return moved.then(|| {
            format!(
                "← selection {} to {}",
                text.selection_start, text.selection_end
            )
        });
    }
    let whose = if text.predicted {
        "this client's edit"
    } else {
        "changed on the TV"
    };
    Some(format!(
        "← text {} ({whose})",
        shown(&text.text, Some(field))
    ))
}

/// What the text command does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The text to set.
    pub(crate) text: String,
    /// Whether the field's action is run afterwards.
    pub(crate) submit: bool,
    /// How long to wait for a focused field.
    pub(crate) wait: Duration,
    /// How long the TV may take to confirm the edit or report what the action did
    /// ([`CONFIRM_WAIT`]).
    pub(crate) confirm_wait: Duration,
}

fn line(out: &mut impl Write, text: &str) {
    // A report that cannot be written has no one to tell.
    let _ = writeln!(out, "{text}");
}

/// Waits for a focused text field, sets its text, prints what the TV confirms, and with
/// `submit` runs the field's action and prints what the TV reports afterwards.
pub(crate) async fn run(session: &Session, plan: &Plan, mut out: impl Write) -> Result<(), Error> {
    let mut input = session.text_input();
    let focused = tokio::time::timeout(plan.wait, input.wait_for(|t| t.field.is_some()))
        .await
        .map(|seen| seen.map(|input| input.field.clone()));
    let field = match focused {
        Ok(Ok(field)) => field,
        Ok(Err(_)) => return Err(session.closed().await.into()),
        Err(_) => None,
    };
    let Some(field) = field else {
        return Err(Error::Input(format!(
            "no text field got the focus within {} s: open a search field on the TV first (for \
             example the search of an app) and run the command again",
            plan.wait.as_secs()
        )));
    };
    line(&mut out, &field_line(&field));
    session.set_text(&plan.text).await?;
    line(
        &mut out,
        &format!("→ set text {}", shown(&plan.text, Some(&field))),
    );
    let confirmed = tokio::time::timeout(
        plan.confirm_wait,
        input.wait_for(|t| {
            t.field
                .as_ref()
                .and_then(|f| f.text.as_ref())
                .is_some_and(|text| text.text == plan.text)
        }),
    )
    .await
    .map(|seen| seen.map(drop));
    let now = input.borrow_and_update().clone();
    match confirmed {
        Ok(Ok(_)) => {
            let text = now.field.as_ref().and_then(|f| f.text.as_ref());
            let whose = if text.is_some_and(|t| t.predicted) {
                "this client's edit"
            } else {
                "not marked as this client's edit"
            };
            line(
                &mut out,
                &format!("← text {} ({whose})", shown(&plan.text, now.field.as_ref())),
            );
        }
        Ok(Err(_)) => return Err(session.closed().await.into()),
        Err(_) => {
            let text = now
                .field
                .as_ref()
                .and_then(|f| f.text.as_ref())
                .map_or_else(
                    || "no text".to_owned(),
                    |t| shown(&t.text, now.field.as_ref()),
                );
            line(
                &mut out,
                &format!(
                    "no confirmation within {} s: the TV reports {text}; it may have ignored the edit",
                    plan.confirm_wait.as_secs()
                ),
            );
        }
    }
    if plan.submit {
        session.editor_action().await?;
        line(&mut out, &action_line(&field));
        let mut last = now;
        let until = Instant::now() + plan.confirm_wait;
        while let Ok(changed) = tokio::time::timeout_at(until, input.changed()).await {
            if changed.is_err() {
                return Err(session.closed().await.into());
            }
            let current = input.borrow_and_update().clone();
            for text in text_news(&last, &current).lines {
                line(&mut out, &text);
            }
            last = current;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use androidtv_remote::session::Options;
    use fake_tv::{SimulatedTv, TextEdit, TvConfig};

    use super::*;

    fn field(text: Option<&str>) -> TextField {
        TextField {
            editor_id: 7,
            input_type: 0x1,
            ime_options: 3,
            hint: "Search".to_owned(),
            package: "com.example.app".to_owned(),
            text: text.map(|text| FieldText {
                id: 5,
                text: text.to_owned(),
                ..FieldText::default()
            }),
            ..TextField::default()
        }
    }

    fn with_text(field: &TextField, text: &str, id: i32, predicted: bool) -> TextField {
        TextField {
            text: Some(FieldText {
                id,
                text: text.to_owned(),
                predicted,
                ..FieldText::default()
            }),
            ..field.clone()
        }
    }

    fn input(field: Option<TextField>, keyboard: bool) -> TextInput {
        TextInput { field, keyboard }
    }

    #[test]
    fn actions_and_input_types_are_named_as_android_names_them() {
        for (action, name) in [
            (0, "unspecified"),
            (1, "none"),
            (2, "go"),
            (3, "search"),
            (6, "done"),
            (7, "previous"),
            (42, "custom 42"),
        ] {
            assert_eq!(action_name(action), name);
        }
        for (input_type, name, password) in [
            (0x1, "text", false),
            (0x81, "text, password", true),
            (0x91, "text, password", true),
            (0xe1, "text, password", true),
            (0x21, "text", false),
            (0x2_0001, "text, multi-line", false),
            (0x2, "number", false),
            (0x12, "number, password", true),
            (0x3, "phone", false),
            (0x0, "none", false),
        ] {
            assert_eq!(input_type_name(input_type), name, "{input_type:#x}");
            assert_eq!(is_password(input_type), password, "{input_type:#x}");
        }
    }

    #[test]
    fn a_password_is_never_printed() {
        let password = TextField {
            input_type: 0x81,
            ..field(Some("hunter2"))
        };
        assert_eq!(shown("hunter2", Some(&password)), "\"•••••••\" (password)");
        let line = field_line(&password);
        assert!(!line.contains("hunter2"), "{line}");
        assert_eq!(shown("é😀", Some(&field(None))), "\"é😀\"");
    }

    #[test]
    fn a_focused_field_is_one_line() {
        assert_eq!(
            field_line(&field(Some("ab"))),
            "← text field: hint \"Search\", input type 0x1 (text), enter action 3 (search), \
             text \"ab\", app com.example.app"
        );
        let custom = TextField {
            action_label: "Find".to_owned(),
            action_id: 42,
            ..field(None)
        };
        assert!(
            field_line(&custom).contains("enter action 42 (custom 42) \"Find\", text not reported"),
            "{}",
            field_line(&custom)
        );
        let multi_line = TextField {
            ime_options: 0x4000_0000,
            input_type: 0x2_0001,
            ..field(None)
        };
        assert!(
            field_line(&multi_line).contains("(text, multi-line), no enter action,"),
            "{}",
            field_line(&multi_line)
        );
        assert_eq!(
            action_line(&multi_line),
            "→ ENTER (the field has no action)"
        );
        assert_eq!(action_line(&field(None)), "→ editor action 3 (search)");
    }

    #[test]
    fn the_probe_takes_over_the_tv_s_text_but_not_its_own_edit() {
        let search = field(Some("ab"));
        let none = input(None, false);
        let focused = input(Some(search.clone()), true);
        // A field got the focus: its text.
        let news = text_news(&none, &focused);
        assert_eq!(news.text, Some(Some("ab".to_owned())));
        assert_eq!(news.lines.len(), 2, "{news:?}");
        assert_eq!(news.lines[1], "← keyboard shown");
        // The probe's own edit is confirmed: printed, its text kept.
        let own = input(Some(with_text(&search, "abc", 6, true)), true);
        let news = text_news(&focused, &own);
        assert_eq!(news.lines, ["← text \"abc\" (this client's edit)"]);
        assert_eq!(news.text, None);
        // Typed on the TV: taken over.
        let tv = input(Some(with_text(&search, "abcd", 7, false)), true);
        let news = text_news(&own, &tv);
        assert_eq!(news.lines, ["← text \"abcd\" (changed on the TV)"]);
        assert_eq!(news.text, Some(Some("abcd".to_owned())));
        // Another field.
        let other = TextField {
            editor_id: 8,
            ..search.clone()
        };
        let news = text_news(&tv, &input(Some(other), true));
        assert_eq!(news.text, Some(Some("ab".to_owned())));
        assert!(news.lines[0].starts_with("← text field:"), "{news:?}");
        // The focus is gone.
        let news = text_news(&tv, &none);
        assert_eq!(news.lines, ["← no text field", "← keyboard hidden"]);
        assert_eq!(news.text, Some(None));
        assert_eq!(text_news(&none, &none).lines, Vec::<String>::new());
    }

    #[test]
    fn a_moved_cursor_is_a_selection_line() {
        let search = field(Some("abc"));
        let mut moved = search.clone();
        if let Some(text) = moved.text.as_mut() {
            text.selection_start = 0;
            text.selection_end = 3;
        }
        let news = text_news(&input(Some(search), true), &input(Some(moved), true));
        assert_eq!(news.lines, ["← selection 0 to 3"]);
        assert_eq!(news.text, None);
    }

    async fn session(tv: &SimulatedTv) -> Session {
        let identity = androidtv_remote::Identity::generate("atv-probe-test")
            .expect("an identity")
            .identity;
        let options = Options {
            timeout: Duration::from_secs(5),
            ..Options::default()
        };
        Session::connect(tv.address(), tv.remote_port(), &identity, options)
            .await
            .expect("connects")
    }

    fn plan(text: &str, submit: bool) -> Plan {
        Plan {
            text: text.to_owned(),
            submit,
            wait: Duration::from_secs(2),
            confirm_wait: Duration::from_millis(500),
        }
    }

    #[tokio::test]
    async fn the_text_is_set_confirmed_and_submitted() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let session = session(&tv).await;
        let mut out = Vec::new();
        let focus = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            tv.focus_field(field(Some("old")));
        };
        let plan = plan("Café 😀", true);
        let (result, ()) = tokio::join!(run(&session, &plan, &mut out), focus);
        result.expect("done");
        session.close().await;
        let text = String::from_utf8(out).expect("text");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            [
                "← text field: hint \"Search\", input type 0x1 (text), enter action 3 (search), \
                 text \"old\", app com.example.app",
                "→ set text \"Café 😀\"",
                "← text \"Café 😀\" (this client's edit)",
                "→ editor action 3 (search)",
            ]
        );
        let record = tv.record();
        assert_eq!(
            record.batch_edits[0].edits,
            [TextEdit::Replace {
                start: 0,
                end: 3,
                text: "Café 😀".to_owned()
            }]
        );
        assert_eq!(record.editor_actions, [3]);
    }

    #[tokio::test]
    async fn without_a_focused_field_the_command_says_what_to_do() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let session = session(&tv).await;
        let plan = Plan {
            wait: Duration::from_millis(200),
            ..plan("abc", false)
        };
        let error = run(&session, &plan, Vec::new())
            .await
            .expect_err("no field");
        assert!(
            error
                .to_string()
                .contains("open a search field on the TV first"),
            "{error}"
        );
        assert!(tv.record().batch_edits.is_empty());
    }
}

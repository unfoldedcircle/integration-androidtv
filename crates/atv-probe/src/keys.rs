//! The keys command: sends every key typed on the keyboard to the TV as a key press, until Ctrl+C
//! or Ctrl+D, and prints what the TV reports meanwhile. In a focused text field of the TV, or
//! while its keyboard is shown, typed characters go through the input method as the [`ImeMode`]
//! says.
//!
//! The mapping from a key of the terminal to the TV's key codes is [`map`], and what a key does
//! with text input is [`step`], both pure functions; the terminal part ([`Terminal`]: raw mode
//! and a thread that reads the keyboard) and the loop ([`run`]) stay thin.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use androidtv_remote::ErrorKind;
use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::proto::remote::RemoteKeyCode as K;
use androidtv_remote::session::{Event as TvEvent, Session, State, TextField, Volume};
use clap::ValueEnum;
use crossterm::event::{Event, KeyCode as Key, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::{broadcast, mpsc};

use crate::Error;
use crate::text::{action_line, field_line, shown, text_news};

/// What a key of the terminal does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    /// A short press of `key`; with `shift`, `SHIFT_LEFT` is held around it.
    Press { key: K, shift: bool },
    /// Ends the command: Ctrl+C or Ctrl+D.
    Quit,
    /// A key the table does not map: nothing is sent.
    NotMapped,
    /// The release of a key, which only some terminals report: nothing is sent.
    Ignored,
}

/// The short legend printed at the start; the README has the whole table.
pub(crate) const LEGEND: &str = "\
keys: arrows DPAD, Enter DPAD_CENTER, Esc BACK, Backspace DEL, Delete FORWARD_DEL, Tab TAB,
      Home HOME, End MENU, Insert CAPTIONS, Page Up/Down CHANNEL_UP/DOWN
      a-z, 0-9, space and punctuation as typed; upper case and shifted characters with SHIFT_LEFT held
      F1 SETTINGS, F2 INFO, F3 GUIDE, F4 SEARCH, F5 ASSIST, F6 TV_INPUT,
      F7 MEDIA_PREVIOUS, F8 MEDIA_PLAY_PAUSE, F9 MEDIA_NEXT, F10 VOLUME_MUTE, F11 VOLUME_DOWN, F12 VOLUME_UP
      Shift+F1 to F4 PROG_RED, PROG_GREEN, PROG_YELLOW, PROG_BLUE,
      Shift+F7 MEDIA_REWIND, Shift+F8 MEDIA_STOP, Shift+F9 MEDIA_FAST_FORWARD
Text input (--ime-mode, Ctrl+T switches): in a focused text field `text` types into the field,
      Backspace deletes, Enter runs the field's action; with the keyboard shown and no field known
      it types blind; `type` always types blind, `key` sends input-method keys, `off` key presses.
Ctrl+C or Ctrl+D ends.";

/// How typed characters reach the TV's text input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ImeMode {
    /// In a focused field the probe keeps the field's text and sets the whole text after each
    /// key; Backspace deletes, Enter runs the field's action. With the keyboard shown and no
    /// field known, as `type`. Otherwise key presses.
    Text,
    /// Always types blind: each character as text for no known field, which the TV types as key
    /// events; Backspace as the input-method key `DEL`.
    Type,
    /// In a focused field or with the keyboard shown, each character, Backspace and Enter as a key
    /// through the input method.
    Key,
    /// Key presses of the input device, as outside a field.
    Off,
}

impl ImeMode {
    /// The mode Ctrl+T switches to.
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Text => Self::Type,
            Self::Type => Self::Key,
            Self::Key => Self::Off,
            Self::Off => Self::Text,
        }
    }

    /// The line that tells the mode.
    pub(crate) fn line(self) -> &'static str {
        match self {
            Self::Text => {
                "ime mode text: characters set the text of a focused field, or type blind while \
                 the keyboard is shown (Ctrl+T switches)"
            }
            Self::Type => {
                "ime mode type: characters are typed blind, without a field (Ctrl+T switches)"
            }
            Self::Key => {
                "ime mode key: characters are input-method keys in a field or while the keyboard \
                 is shown (Ctrl+T switches)"
            }
            Self::Off => "ime mode off: characters are key presses (Ctrl+T switches)",
        }
    }
}

/// Where typed text can go, as the TV reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target<'a> {
    /// A text field has the focus; the text the probe keeps for it.
    Field(&'a str),
    /// No field is known, but the keyboard is shown.
    Keyboard,
    /// Neither.
    Nothing,
}

/// What a key does, with the text input the TV reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    /// A key press as [`map`] says.
    Key(KeyAction),
    /// Sets the focused field's whole text to this.
    SetText(String),
    /// Types this blind, for no known field.
    TypeText(String),
    /// Runs the focused field's action.
    Action,
    /// The key through the input method.
    ImeKey(K),
    /// Ctrl+T: switches to the next mode.
    NextMode,
    /// Backspace in an empty text: nothing is sent.
    Nothing,
}

/// What `event` does in `mode` with `target`. In the mode off, and without a field or keyboard
/// in the modes text and key, every key is a key press as [`map`] says. Ctrl+C and Ctrl+D end in
/// every mode; arrows, Esc and the function keys are always key presses.
pub(crate) fn step(event: &KeyEvent, mode: ImeMode, target: Target<'_>) -> Step {
    if event.kind == KeyEventKind::Release {
        return Step::Key(KeyAction::Ignored);
    }
    let modifiers = event.modifiers;
    if modifiers.contains(KeyModifiers::CONTROL)
        && !modifiers.contains(KeyModifiers::ALT)
        && matches!(event.code, Key::Char('t' | 'T'))
    {
        return Step::NextMode;
    }
    let action = map(event);
    if action == KeyAction::Quit {
        return Step::Key(action);
    }
    let field = matches!(target, Target::Field(_));
    let typed = |c: char| typed(event) && !c.is_control();
    match (mode, target, event.code) {
        (ImeMode::Off, ..) | (ImeMode::Text | ImeMode::Key, Target::Nothing, _) => {
            Step::Key(action)
        }
        (ImeMode::Text, Target::Field(_), Key::Enter) => Step::Action,
        (ImeMode::Text, Target::Field(text), Key::Backspace) => {
            let mut text = text.to_owned();
            if text.pop().is_some() {
                Step::SetText(text)
            } else {
                Step::Nothing
            }
        }
        (ImeMode::Text, Target::Field(text), Key::Char(c)) if typed(c) => {
            Step::SetText(format!("{text}{c}"))
        }
        (ImeMode::Text, Target::Field(_), _) => Step::Key(action),
        // Blind: the text mode while only the keyboard is shown, and the type mode.
        (ImeMode::Text | ImeMode::Type, _, Key::Enter) if field => Step::Action,
        (ImeMode::Text | ImeMode::Type, _, Key::Backspace) => Step::ImeKey(K::KeycodeDel),
        (ImeMode::Text | ImeMode::Type, _, Key::Char(c)) if typed(c) => {
            Step::TypeText(c.to_string())
        }
        (ImeMode::Key, _, Key::Enter) => Step::ImeKey(K::KeycodeEnter),
        (ImeMode::Key, _, Key::Backspace) => Step::ImeKey(K::KeycodeDel),
        // The input-method key has no Shift: upper case and shifted characters are not mapped.
        (ImeMode::Key, _, Key::Char(_)) => match action {
            KeyAction::Press { key, shift: false } => Step::ImeKey(key),
            _ => Step::Key(KeyAction::NotMapped),
        },
        _ => Step::Key(action),
    }
}

/// Whether `event` types its character: no Ctrl or Alt, except both together as AltGr, and no
/// other modifier but Shift.
fn typed(event: &KeyEvent) -> bool {
    let modifiers = event.modifiers;
    let ctrl = modifiers.contains(KeyModifiers::CONTROL);
    let alt = modifiers.contains(KeyModifiers::ALT);
    let other = KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META;
    ctrl == alt && !modifiers.intersects(other)
}

/// The TV's key codes for a key of the terminal.
pub(crate) fn map(event: &KeyEvent) -> KeyAction {
    if event.kind == KeyEventKind::Release {
        return KeyAction::Ignored;
    }
    let modifiers = event.modifiers;
    let ctrl = modifiers.contains(KeyModifiers::CONTROL);
    let alt = modifiers.contains(KeyModifiers::ALT);
    if ctrl && !alt && matches!(event.code, Key::Char('c' | 'C' | 'd' | 'D')) {
        return KeyAction::Quit;
    }
    // AltGr arrives as Ctrl+Alt with the character it makes, for example `@` on a German
    // keyboard on Windows: the character counts.
    let alt_gr = ctrl && alt && matches!(event.code, Key::Char(_));
    let other = KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META;
    if ((ctrl || alt) && !alt_gr) || modifiers.intersects(other) {
        return KeyAction::NotMapped;
    }
    let shift = modifiers.contains(KeyModifiers::SHIFT);
    let press = |key| KeyAction::Press { key, shift: false };
    match event.code {
        Key::Up => press(K::KeycodeDpadUp),
        Key::Down => press(K::KeycodeDpadDown),
        Key::Left => press(K::KeycodeDpadLeft),
        Key::Right => press(K::KeycodeDpadRight),
        Key::Enter => press(K::KeycodeDpadCenter),
        Key::Esc => press(K::KeycodeBack),
        Key::Backspace => press(K::KeycodeDel),
        Key::Delete => press(K::KeycodeForwardDel),
        Key::Tab => press(K::KeycodeTab),
        Key::BackTab => KeyAction::Press {
            key: K::KeycodeTab,
            shift: true,
        },
        Key::Home => press(K::KeycodeHome),
        Key::End => press(K::KeycodeMenu),
        Key::Insert => press(K::KeycodeCaptions),
        Key::PageUp => press(K::KeycodeChannelUp),
        Key::PageDown => press(K::KeycodeChannelDown),
        Key::F(number) => function_key(number, shift).map_or(KeyAction::NotMapped, press),
        Key::Char(c) => character(c),
        _ => KeyAction::NotMapped,
    }
}

/// The remote's buttons on the function keys, in the order of a laptop's media row (F4 search
/// and F5 dictation on a Mac); with Shift the colour keys and the other media keys.
fn function_key(number: u8, shift: bool) -> Option<K> {
    let key = match (number, shift) {
        (1, false) => K::KeycodeSettings,
        (2, false) => K::KeycodeInfo,
        (3, false) => K::KeycodeGuide,
        (4, false) => K::KeycodeSearch,
        (5, false) => K::KeycodeAssist,
        (6, false) => K::KeycodeTvInput,
        (7, false) => K::KeycodeMediaPrevious,
        (8, false) => K::KeycodeMediaPlayPause,
        (9, false) => K::KeycodeMediaNext,
        (10, false) => K::KeycodeVolumeMute,
        (11, false) => K::KeycodeVolumeDown,
        (12, false) => K::KeycodeVolumeUp,
        (1, true) => K::KeycodeProgRed,
        (2, true) => K::KeycodeProgGreen,
        (3, true) => K::KeycodeProgYellow,
        (4, true) => K::KeycodeProgBlue,
        (7, true) => K::KeycodeMediaRewind,
        (8, true) => K::KeycodeMediaStop,
        (9, true) => K::KeycodeMediaFastForward,
        _ => return None,
    };
    Some(key)
}

/// A typed character: the key with its own code, or the key that makes it with Shift on the
/// TV's keyboard layout (Android's generic layout, as a US keyboard).
fn character(c: char) -> KeyAction {
    let plain = |key| KeyAction::Press { key, shift: false };
    let shifted = |key| KeyAction::Press { key, shift: true };
    // The letters and digits are consecutive codes: A is 29, 0 is 7.
    let offset = |first: char| i32::try_from(u32::from(c) - u32::from(first)).ok();
    let code = |first: char, base: i32| {
        offset(first)
            .and_then(|offset| K::try_from(base + offset).ok())
            .map_or(KeyAction::NotMapped, plain)
    };
    match c {
        'a'..='z' => code('a', K::KeycodeA as i32),
        'A'..='Z' => match code('A', K::KeycodeA as i32) {
            KeyAction::Press { key, .. } => shifted(key),
            other => other,
        },
        '0'..='9' => code('0', K::Keycode0 as i32),
        ' ' => plain(K::KeycodeSpace),
        ',' => plain(K::KeycodeComma),
        '.' => plain(K::KeycodePeriod),
        '-' => plain(K::KeycodeMinus),
        '=' => plain(K::KeycodeEquals),
        '/' => plain(K::KeycodeSlash),
        '\\' => plain(K::KeycodeBackslash),
        ';' => plain(K::KeycodeSemicolon),
        '\'' => plain(K::KeycodeApostrophe),
        '`' => plain(K::KeycodeGrave),
        '[' => plain(K::KeycodeLeftBracket),
        ']' => plain(K::KeycodeRightBracket),
        '*' => plain(K::KeycodeStar),
        '+' => plain(K::KeycodePlus),
        '#' => plain(K::KeycodePound),
        '@' => plain(K::KeycodeAt),
        '!' => shifted(K::Keycode1),
        '$' => shifted(K::Keycode4),
        '%' => shifted(K::Keycode5),
        '^' => shifted(K::Keycode6),
        '&' => shifted(K::Keycode7),
        '(' => shifted(K::Keycode9),
        ')' => shifted(K::Keycode0),
        '_' => shifted(K::KeycodeMinus),
        ':' => shifted(K::KeycodeSemicolon),
        '"' => shifted(K::KeycodeApostrophe),
        '<' => shifted(K::KeycodeComma),
        '>' => shifted(K::KeycodePeriod),
        '?' => shifted(K::KeycodeSlash),
        '{' => shifted(K::KeycodeLeftBracket),
        '}' => shifted(K::KeycodeRightBracket),
        '|' => shifted(K::KeycodeBackslash),
        '~' => shifted(K::KeycodeGrave),
        _ => KeyAction::NotMapped,
    }
}

/// The key as the user pressed it, for "not mapped", for example `Ctrl+Alt+X` or `F13`.
fn key_name(event: &KeyEvent) -> String {
    let mut name = String::new();
    for (modifier, text) in [
        (KeyModifiers::CONTROL, "Ctrl+"),
        (KeyModifiers::ALT, "Alt+"),
        (KeyModifiers::SUPER, "Super+"),
        (KeyModifiers::HYPER, "Hyper+"),
        (KeyModifiers::META, "Meta+"),
        (KeyModifiers::SHIFT, "Shift+"),
    ] {
        if event.modifiers.contains(modifier) {
            name.push_str(text);
        }
    }
    match event.code {
        Key::Char(c) => name.extend(c.to_uppercase()),
        Key::F(number) => name.push_str(&format!("F{number}")),
        other => name.push_str(&format!("{other:?}")),
    }
    name
}

/// A key code without the `KEYCODE_` prefix.
fn short_name(key: K) -> &'static str {
    let name = key.as_str_name();
    name.strip_prefix("KEYCODE_").unwrap_or(name)
}

/// Sends `key` as a short press, with `SHIFT_LEFT` held around it when `shift`, and returns the line
/// to echo.
async fn send(session: &Session, key: K, shift: bool) -> Result<String, Error> {
    let code = KeyCode::from(key);
    if !shift {
        session.key(code, Direction::Short).await?;
        return Ok(format!("→ {}", short_name(key)));
    }
    let shift_key = KeyCode::from(K::KeycodeShiftLeft);
    session.key(shift_key, Direction::StartLong).await?;
    let pressed = session.key(code, Direction::Short).await;
    // Shift is let go also when the key failed, as far as the session still takes it.
    let released = session.key(shift_key, Direction::EndLong).await;
    pressed?;
    released?;
    Ok(format!("→ {} with SHIFT_LEFT held", short_name(key)))
}

/// Writes one line in raw mode, where a line break does not return the cursor.
fn line(out: &mut impl Write, text: &str) {
    // A report that cannot be written has no one to tell.
    let _ = write!(out, "{text}\r\n");
    let _ = out.flush();
}

/// The lines for what changed between two states of the TV.
fn changes(before: &State, now: &State) -> Vec<String> {
    let mut lines = Vec::new();
    if before.is_on != now.is_on {
        lines.push(format!("← power {}", if now.is_on { "on" } else { "off" }));
    }
    if before.current_app != now.current_app {
        lines.push(format!("← app {}", now.current_app));
    }
    if before.volume != now.volume
        && let Some(volume) = &now.volume
    {
        lines.push(format!("← {}", volume_text(volume)));
    }
    lines
}

/// The volume in one line; the TV sends no level, range or mute state for an output device
/// without a variable volume.
fn volume_text(volume: &Volume) -> String {
    let muted = if volume.muted == Some(true) {
        ", muted"
    } else {
        ""
    };
    match (volume.level, volume.min, volume.max) {
        (Some(level), Some(min), Some(max)) => {
            format!("volume {level} (range {min} to {max}){muted}")
        }
        _ => format!("volume not reported ({} control){muted}", volume.control),
    }
}

/// What the loop keeps about the TV's text input.
struct Typing {
    mode: ImeMode,
    /// The focused field as the TV reported it last.
    field: Option<TextField>,
    /// Whether the TV's keyboard is shown.
    keyboard: bool,
    /// The text the probe keeps for the focused field: the TV's, then the probe's own edits.
    text: Option<String>,
}

impl Typing {
    fn target(&self) -> Target<'_> {
        match (&self.text, self.keyboard) {
            (Some(text), _) => Target::Field(text),
            (None, true) => Target::Keyboard,
            (None, false) => Target::Nothing,
        }
    }
}

/// Executes `step` on the session and writes what was sent. A text request the session refuses
/// (for example, the field lost the focus meanwhile) is printed and the command goes on.
/// Returns `false` to end.
async fn execute(
    session: &Session,
    typing: &mut Typing,
    step: Step,
    event: &KeyEvent,
    out: &mut impl Write,
) -> Result<bool, Error> {
    let field = typing.field.as_ref();
    let (sent, echo) = match step {
        Step::Key(KeyAction::Quit) => return Ok(false),
        Step::Key(KeyAction::Ignored) | Step::Nothing => return Ok(true),
        Step::Key(KeyAction::NotMapped) => {
            line(out, &format!("not mapped: {}", key_name(event)));
            return Ok(true);
        }
        Step::Key(KeyAction::Press { key, shift }) => {
            let echo = send(session, key, shift).await?;
            line(out, &echo);
            return Ok(true);
        }
        Step::NextMode => {
            typing.mode = typing.mode.next();
            line(out, typing.mode.line());
            return Ok(true);
        }
        Step::SetText(text) => {
            let echo = format!("→ set text {}", shown(&text, field));
            let sent = session.set_text(&text).await;
            if sent.is_ok() {
                typing.text = Some(text);
            }
            (sent, echo)
        }
        Step::TypeText(text) => {
            let echo = format!("→ type {}", shown(&text, field));
            (session.type_text(&text).await, echo)
        }
        Step::Action => {
            let echo = field.map_or_else(|| "→ editor action".to_owned(), action_line);
            (session.editor_action().await, echo)
        }
        Step::ImeKey(key) => (
            session.ime_key(KeyCode::from(key)).await,
            format!("→ input-method key {}", short_name(key)),
        ),
    };
    match sent {
        Ok(()) => {
            line(out, &echo);
            Ok(true)
        }
        Err(error) if error.kind() == ErrorKind::InvalidRequest => {
            line(out, &format!("refused: {error}"));
            Ok(true)
        }
        Err(error) => Err(error.into()),
    }
}

/// Sends the keys that arrive from `input` until Ctrl+C, Ctrl+D or the end of the input, and
/// writes each key sent and what the TV reports to `out`. Characters go to the TV's text input
/// as `mode` says, until Ctrl+T switches it. Ends with the session's end reason when the session
/// ends first.
pub(crate) async fn run(
    session: &Session,
    mut input: mpsc::Receiver<std::io::Result<Event>>,
    out: &mut impl Write,
    mode: ImeMode,
) -> Result<(), Error> {
    let mut state = session.state();
    let mut last = state.borrow_and_update().clone();
    let mut text_input = session.text_input();
    let mut last_text = text_input.borrow_and_update().clone();
    let mut typing = Typing {
        mode,
        text: last_text
            .field
            .as_ref()
            .map(|f| f.text.as_ref().map(|t| t.text.clone()).unwrap_or_default()),
        field: last_text.field.clone(),
        keyboard: last_text.keyboard,
    };
    if let Some(field) = &typing.field {
        line(out, &field_line(field));
    }
    let mut events = session.events();
    loop {
        tokio::select! {
            event = input.recv() => match event {
                None => return Ok(()),
                Some(Err(error)) => {
                    return Err(Error::Input(format!("cannot read the keyboard: {error}")));
                }
                Some(Ok(Event::Key(key))) => {
                    let step = step(&key, typing.mode, typing.target());
                    if !execute(session, &mut typing, step, &key, out).await? {
                        return Ok(());
                    }
                }
                Some(Ok(_)) => {}
            },
            changed = text_input.changed() => {
                if changed.is_err() {
                    return Err(session.closed().await.into());
                }
                let now = text_input.borrow_and_update().clone();
                let news = text_news(&last_text, &now);
                for text in &news.lines {
                    line(out, text);
                }
                if let Some(text) = news.text {
                    typing.text = text;
                }
                typing.field.clone_from(&now.field);
                typing.keyboard = now.keyboard;
                last_text = now;
            },
            changed = state.changed() => {
                if changed.is_err() {
                    return Err(session.closed().await.into());
                }
                let now = state.borrow_and_update().clone();
                for text in changes(&last, &now) {
                    line(out, &text);
                }
                last = now;
            },
            event = events.recv() => match event {
                Ok(TvEvent::TvError(error)) => line(out, &format!("← TV error {error}")),
                Ok(TvEvent::ExternalKey) => line(
                    out,
                    "← a key came from elsewhere: the text on the TV may have changed",
                ),
                Ok(TvEvent::Voice(voice)) => line(out, &format!("← voice {voice:?}")),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => {
                    return Err(session.closed().await.into());
                }
            },
            reason = session.closed() => return Err(reason.into()),
        }
    }
}

/// How often the keyboard thread looks whether it should stop.
const POLL: Duration = Duration::from_millis(100);

/// The terminal in raw mode, with a thread that reads its keys. Dropping it stops the thread and
/// restores the terminal; a panic restores it too, before its message is printed.
pub(crate) struct Terminal {
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl Terminal {
    /// Switches the terminal to raw mode and starts reading its keys into the returned receiver.
    pub(crate) fn start() -> Result<(Self, mpsc::Receiver<std::io::Result<Event>>), Error> {
        crossterm::terminal::enable_raw_mode().map_err(|e| {
            Error::Input(format!("keys needs a terminal for its keyboard input: {e}"))
        })?;
        restore_on_panic();
        let stop = Arc::new(AtomicBool::new(false));
        let (keys, input) = mpsc::channel(64);
        let stopped = Arc::clone(&stop);
        let reader = std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let event = match crossterm::event::poll(POLL) {
                    Ok(false) => continue,
                    Ok(true) => crossterm::event::read(),
                    Err(error) => Err(error),
                };
                let failed = event.is_err();
                if keys.blocking_send(event).is_err() || failed {
                    break;
                }
            }
        });
        let terminal = Self {
            stop,
            reader: Some(reader),
        };
        Ok((terminal, input))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = crossterm::terminal::disable_raw_mode();
        if let Some(reader) = self.reader.take() {
            // Ends within one poll; it is not waited for after a panic of its own.
            let _ = reader.join();
        }
    }
}

/// Makes a panic restore the terminal before its message is printed. Kept for the rest of the
/// process, which ends with the command.
fn restore_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = crossterm::terminal::disable_raw_mode();
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use androidtv_remote::session::{Options, VolumeControl};
    use fake_tv::{KeyPress, SimulatedTv, TvConfig};

    use super::*;

    fn key(code: Key) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn with(code: Key, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn press(key: K) -> KeyAction {
        KeyAction::Press { key, shift: false }
    }

    fn shifted(key: K) -> KeyAction {
        KeyAction::Press { key, shift: true }
    }

    #[test]
    fn navigation_keys_are_the_remote_s_buttons() {
        for (code, expected) in [
            (Key::Up, K::KeycodeDpadUp),
            (Key::Down, K::KeycodeDpadDown),
            (Key::Left, K::KeycodeDpadLeft),
            (Key::Right, K::KeycodeDpadRight),
            (Key::Enter, K::KeycodeDpadCenter),
            (Key::Esc, K::KeycodeBack),
            (Key::Backspace, K::KeycodeDel),
            (Key::Delete, K::KeycodeForwardDel),
            (Key::Tab, K::KeycodeTab),
            (Key::Home, K::KeycodeHome),
            (Key::End, K::KeycodeMenu),
            (Key::Insert, K::KeycodeCaptions),
            (Key::PageUp, K::KeycodeChannelUp),
            (Key::PageDown, K::KeycodeChannelDown),
        ] {
            assert_eq!(map(&key(code)), press(expected), "{code:?}");
        }
        assert_eq!(
            map(&with(Key::BackTab, KeyModifiers::SHIFT)),
            shifted(K::KeycodeTab)
        );
        // Shift does not change a navigation key.
        assert_eq!(
            map(&with(Key::Up, KeyModifiers::SHIFT)),
            press(K::KeycodeDpadUp)
        );
    }

    #[test]
    fn letters_and_digits_are_one_to_one_and_upper_case_holds_shift() {
        let letters = ('a'..='z').zip([
            'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q',
            'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
        ]);
        for (lower, upper) in letters {
            let KeyAction::Press { key, shift: false } = map(&key(Key::Char(lower))) else {
                panic!("{lower} is mapped");
            };
            assert_eq!(short_name(key), upper.to_string(), "{lower}");
            // Terminals report Shift with an upper-case letter, or not.
            for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
                assert_eq!(
                    map(&with(Key::Char(upper), modifiers)),
                    shifted(key),
                    "{upper}"
                );
            }
        }
        for digit in '0'..='9' {
            let KeyAction::Press { key, shift: false } = map(&key(Key::Char(digit))) else {
                panic!("{digit} is mapped");
            };
            assert_eq!(short_name(key), digit.to_string());
        }
    }

    #[test]
    fn punctuation_with_a_code_of_its_own_is_one_to_one() {
        for (c, expected) in [
            (' ', K::KeycodeSpace),
            (',', K::KeycodeComma),
            ('.', K::KeycodePeriod),
            ('-', K::KeycodeMinus),
            ('=', K::KeycodeEquals),
            ('/', K::KeycodeSlash),
            ('\\', K::KeycodeBackslash),
            (';', K::KeycodeSemicolon),
            ('\'', K::KeycodeApostrophe),
            ('`', K::KeycodeGrave),
            ('[', K::KeycodeLeftBracket),
            (']', K::KeycodeRightBracket),
            ('*', K::KeycodeStar),
            ('+', K::KeycodePlus),
            ('#', K::KeycodePound),
            ('@', K::KeycodeAt),
        ] {
            assert_eq!(map(&key(Key::Char(c))), press(expected), "{c}");
        }
    }

    #[test]
    fn other_shifted_characters_hold_shift_on_the_key_that_makes_them() {
        for (c, expected) in [
            ('!', K::Keycode1),
            ('$', K::Keycode4),
            ('%', K::Keycode5),
            ('^', K::Keycode6),
            ('&', K::Keycode7),
            ('(', K::Keycode9),
            (')', K::Keycode0),
            ('_', K::KeycodeMinus),
            (':', K::KeycodeSemicolon),
            ('"', K::KeycodeApostrophe),
            ('<', K::KeycodeComma),
            ('>', K::KeycodePeriod),
            ('?', K::KeycodeSlash),
            ('{', K::KeycodeLeftBracket),
            ('}', K::KeycodeRightBracket),
            ('|', K::KeycodeBackslash),
            ('~', K::KeycodeGrave),
        ] {
            assert_eq!(
                map(&with(Key::Char(c), KeyModifiers::SHIFT)),
                shifted(expected),
                "{c}"
            );
        }
    }

    #[test]
    fn function_keys_are_the_remote_s_other_buttons() {
        let plain = [
            K::KeycodeSettings,
            K::KeycodeInfo,
            K::KeycodeGuide,
            K::KeycodeSearch,
            K::KeycodeAssist,
            K::KeycodeTvInput,
            K::KeycodeMediaPrevious,
            K::KeycodeMediaPlayPause,
            K::KeycodeMediaNext,
            K::KeycodeVolumeMute,
            K::KeycodeVolumeDown,
            K::KeycodeVolumeUp,
        ];
        for (number, expected) in (1..=12).zip(plain) {
            assert_eq!(map(&key(Key::F(number))), press(expected), "F{number}");
            // The legend names each.
            assert!(
                LEGEND.contains(&format!("F{number} {}", short_name(expected))),
                "F{number}"
            );
        }
        for (number, expected) in [
            (1, K::KeycodeProgRed),
            (2, K::KeycodeProgGreen),
            (3, K::KeycodeProgYellow),
            (4, K::KeycodeProgBlue),
            (7, K::KeycodeMediaRewind),
            (8, K::KeycodeMediaStop),
            (9, K::KeycodeMediaFastForward),
        ] {
            assert_eq!(
                map(&with(Key::F(number), KeyModifiers::SHIFT)),
                press(expected),
                "Shift+F{number}"
            );
        }
        for unmapped in [
            key(Key::F(13)),
            with(Key::F(5), KeyModifiers::SHIFT),
            with(Key::F(12), KeyModifiers::SHIFT),
        ] {
            assert_eq!(map(&unmapped), KeyAction::NotMapped, "{unmapped:?}");
        }
    }

    #[test]
    fn ctrl_c_and_ctrl_d_end_and_q_is_a_letter() {
        for c in ['c', 'd', 'C', 'D'] {
            assert_eq!(
                map(&with(Key::Char(c), KeyModifiers::CONTROL)),
                KeyAction::Quit
            );
        }
        assert_eq!(map(&key(Key::Char('q'))), press(K::KeycodeQ));
    }

    #[test]
    fn other_combinations_and_keys_are_not_mapped_and_releases_are_ignored() {
        for event in [
            with(Key::Char('x'), KeyModifiers::CONTROL),
            with(Key::Char('x'), KeyModifiers::ALT),
            with(Key::Up, KeyModifiers::CONTROL),
            with(Key::Char('a'), KeyModifiers::SUPER),
            key(Key::Char('ä')),
            key(Key::Char('€')),
            key(Key::CapsLock),
            key(Key::Null),
        ] {
            assert_eq!(map(&event), KeyAction::NotMapped, "{event:?}");
        }
        let release =
            KeyEvent::new_with_kind(Key::Char('a'), KeyModifiers::NONE, KeyEventKind::Release);
        assert_eq!(map(&release), KeyAction::Ignored);
        // A held key repeats: each repeat is a short press.
        let repeat = KeyEvent::new_with_kind(Key::Down, KeyModifiers::NONE, KeyEventKind::Repeat);
        assert_eq!(map(&repeat), press(K::KeycodeDpadDown));
        // AltGr makes a character on some keyboards: the character counts.
        assert_eq!(
            map(&with(
                Key::Char('@'),
                KeyModifiers::CONTROL | KeyModifiers::ALT
            )),
            press(K::KeycodeAt)
        );
    }

    #[test]
    fn a_key_is_named_with_its_modifiers() {
        assert_eq!(
            key_name(&with(
                Key::Char('x'),
                KeyModifiers::CONTROL | KeyModifiers::ALT
            )),
            "Ctrl+Alt+X"
        );
        assert_eq!(key_name(&key(Key::F(13))), "F13");
        assert_eq!(key_name(&key(Key::CapsLock)), "CapsLock");
        assert_eq!(key_name(&key(Key::Char('ä'))), "Ä");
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

    fn short(code: K) -> KeyPress {
        KeyPress {
            key_code: code as i32,
            direction: Direction::Short as i32,
        }
    }

    #[tokio::test]
    async fn typed_keys_reach_the_tv_in_order_until_ctrl_c() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let session = session(&tv).await;
        let (keys, input) = mpsc::channel(16);
        let release = KeyEvent::new_with_kind(Key::Up, KeyModifiers::NONE, KeyEventKind::Release);
        for event in [
            key(Key::Up),
            release,
            key(Key::Char('a')),
            with(Key::Char('A'), KeyModifiers::SHIFT),
            key(Key::Char('ä')),
            key(Key::F(12)),
            with(Key::Char('c'), KeyModifiers::CONTROL),
            // After Ctrl+C nothing is sent.
            key(Key::Down),
        ] {
            keys.send(Ok(Event::Key(event))).await.expect("queued");
        }
        let mut out = Vec::new();
        run(&session, input, &mut out, ImeMode::Text)
            .await
            .expect("ends with Ctrl+C");
        session.close().await;
        let text = String::from_utf8(out).expect("text");
        println!("{text}");
        assert_eq!(
            text,
            "→ DPAD_UP\r\n→ A\r\n→ A with SHIFT_LEFT held\r\nnot mapped: Ä\r\n→ VOLUME_UP\r\n"
        );
        let shift = K::KeycodeShiftLeft as i32;
        assert_eq!(
            tv.record().keys,
            [
                short(K::KeycodeDpadUp),
                short(K::KeycodeA),
                KeyPress {
                    key_code: shift,
                    direction: Direction::StartLong as i32
                },
                short(K::KeycodeA),
                KeyPress {
                    key_code: shift,
                    direction: Direction::EndLong as i32
                },
                short(K::KeycodeVolumeUp),
            ]
        );
    }

    #[tokio::test]
    async fn what_the_tv_reports_is_printed_while_waiting_for_keys() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let session = session(&tv).await;
        let (keys, input) = mpsc::channel(16);
        let mut out = Vec::new();
        let act = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            tv.set_app("com.example.app");
            tokio::time::sleep(Duration::from_millis(100)).await;
            tv.set_power(false);
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(keys);
        };
        let (result, ()) = tokio::join!(run(&session, input, &mut out, ImeMode::Text), act);
        result.expect("ends with the input");
        let text = String::from_utf8(out).expect("text");
        assert!(text.contains("← app com.example.app\r\n"), "{text}");
        assert!(text.contains("← power off\r\n"), "{text}");
    }

    #[tokio::test]
    async fn a_lost_connection_ends_the_command_with_the_reason() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let session = session(&tv).await;
        let (_keys, input) = mpsc::channel(16);
        tv.close_sessions();
        let mut out = Vec::new();
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            run(&session, input, &mut out, ImeMode::Text),
        )
        .await
        .expect("ends in time");
        assert!(
            matches!(&result, Err(Error::Protocol(e)) if e.kind() == androidtv_remote::ErrorKind::Lost),
            "{result:?}"
        );
    }

    #[test]
    fn a_volume_change_is_one_line() {
        let before = State::default();
        let now = State {
            volume: Some(Volume {
                level: Some(3),
                min: Some(0),
                max: Some(15),
                muted: Some(true),
                ..Volume::default()
            }),
            ..State::default()
        };
        assert_eq!(
            changes(&before, &now),
            ["← volume 3 (range 0 to 15), muted"]
        );
        assert!(changes(&now, &now).is_empty());
        let receiver = State {
            volume: Some(Volume {
                control: VolumeControl::Incremental,
                ..Volume::default()
            }),
            ..State::default()
        };
        assert_eq!(
            changes(&before, &receiver),
            ["← volume not reported (incremental control)"]
        );
    }
}

#[cfg(test)]
mod text_input {
    use androidtv_remote::session::{FieldText, Options};
    use fake_tv::{SimulatedTv, TextEdit, TvConfig};

    use super::*;

    fn key(code: Key) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn with(code: Key, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn press(key: K) -> Step {
        Step::Key(KeyAction::Press { key, shift: false })
    }

    fn set(text: &str) -> Step {
        Step::SetText(text.to_owned())
    }

    #[test]
    fn ctrl_t_switches_through_the_modes_everywhere() {
        let ctrl_t = with(Key::Char('t'), KeyModifiers::CONTROL);
        for mode in [ImeMode::Text, ImeMode::Type, ImeMode::Key, ImeMode::Off] {
            for target in [Target::Field("ab"), Target::Keyboard, Target::Nothing] {
                assert_eq!(step(&ctrl_t, mode, target), Step::NextMode, "{mode:?}");
            }
        }
        let mut mode = ImeMode::Text;
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(mode);
            mode = mode.next();
        }
        assert_eq!(mode, ImeMode::Text);
        assert_eq!(
            seen,
            [ImeMode::Text, ImeMode::Type, ImeMode::Key, ImeMode::Off]
        );
    }

    #[test]
    fn in_text_mode_a_focused_field_gets_its_whole_text() {
        let field = Target::Field("ab");
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        for (event, expected) in [
            (key(Key::Char('c')), set("abc")),
            (with(Key::Char('C'), KeyModifiers::SHIFT), set("abC")),
            (key(Key::Char('é')), set("abé")),
            (key(Key::Char('😀')), set("ab😀")),
            (key(Key::Char(' ')), set("ab ")),
            (with(Key::Char('@'), altgr), set("ab@")),
            (key(Key::Backspace), set("a")),
            (key(Key::Enter), Step::Action),
            (key(Key::Up), press(K::KeycodeDpadUp)),
            (key(Key::Esc), press(K::KeycodeBack)),
            (key(Key::F(4)), press(K::KeycodeSearch)),
            (
                with(Key::Char('c'), KeyModifiers::CONTROL),
                Step::Key(KeyAction::Quit),
            ),
            (
                with(Key::Char('x'), KeyModifiers::CONTROL),
                Step::Key(KeyAction::NotMapped),
            ),
            (
                KeyEvent::new_with_kind(Key::Char('a'), KeyModifiers::NONE, KeyEventKind::Release),
                Step::Key(KeyAction::Ignored),
            ),
        ] {
            assert_eq!(step(&event, ImeMode::Text, field), expected, "{event:?}");
        }
        // Backspace deletes a character, not a UTF-16 unit or a byte.
        assert_eq!(
            step(&key(Key::Backspace), ImeMode::Text, Target::Field("a😀")),
            set("a")
        );
        assert_eq!(
            step(&key(Key::Backspace), ImeMode::Text, Target::Field("")),
            Step::Nothing
        );
    }

    #[test]
    fn blind_typing_is_for_the_keyboard_without_a_field_and_the_type_mode() {
        let typed = |text: &str| Step::TypeText(text.to_owned());
        for (event, mode, target, expected) in [
            (
                key(Key::Char('a')),
                ImeMode::Text,
                Target::Keyboard,
                typed("a"),
            ),
            (
                key(Key::Char('ä')),
                ImeMode::Text,
                Target::Keyboard,
                typed("ä"),
            ),
            (
                key(Key::Backspace),
                ImeMode::Text,
                Target::Keyboard,
                Step::ImeKey(K::KeycodeDel),
            ),
            (
                key(Key::Enter),
                ImeMode::Text,
                Target::Keyboard,
                press(K::KeycodeDpadCenter),
            ),
            (
                key(Key::Char('a')),
                ImeMode::Type,
                Target::Nothing,
                typed("a"),
            ),
            (
                key(Key::Char('a')),
                ImeMode::Type,
                Target::Field("x"),
                typed("a"),
            ),
            (
                key(Key::Enter),
                ImeMode::Type,
                Target::Field("x"),
                Step::Action,
            ),
            (
                key(Key::Backspace),
                ImeMode::Type,
                Target::Nothing,
                Step::ImeKey(K::KeycodeDel),
            ),
            (
                key(Key::Down),
                ImeMode::Type,
                Target::Keyboard,
                press(K::KeycodeDpadDown),
            ),
        ] {
            assert_eq!(
                step(&event, mode, target),
                expected,
                "{event:?} {mode:?} {target:?}"
            );
        }
    }

    #[test]
    fn key_mode_sends_input_method_keys_and_off_and_no_target_key_presses() {
        for target in [Target::Field("x"), Target::Keyboard] {
            for (event, expected) in [
                (key(Key::Char('a')), Step::ImeKey(K::KeycodeA)),
                (key(Key::Char('-')), Step::ImeKey(K::KeycodeMinus)),
                (key(Key::Enter), Step::ImeKey(K::KeycodeEnter)),
                (key(Key::Backspace), Step::ImeKey(K::KeycodeDel)),
                // No Shift through the input method.
                (
                    with(Key::Char('A'), KeyModifiers::SHIFT),
                    Step::Key(KeyAction::NotMapped),
                ),
                (key(Key::Char('ä')), Step::Key(KeyAction::NotMapped)),
                (key(Key::Left), press(K::KeycodeDpadLeft)),
            ] {
                assert_eq!(step(&event, ImeMode::Key, target), expected, "{event:?}");
            }
        }
        for (mode, target) in [
            (ImeMode::Off, Target::Field("x")),
            (ImeMode::Off, Target::Keyboard),
            (ImeMode::Text, Target::Nothing),
            (ImeMode::Key, Target::Nothing),
        ] {
            assert_eq!(step(&key(Key::Char('a')), mode, target), press(K::KeycodeA));
            assert_eq!(
                step(&key(Key::Enter), mode, target),
                press(K::KeycodeDpadCenter)
            );
            assert_eq!(
                step(&key(Key::Backspace), mode, target),
                press(K::KeycodeDel)
            );
        }
    }

    #[tokio::test]
    async fn typed_text_reaches_a_focused_field_in_each_mode() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        tv.focus_field(androidtv_remote::session::TextField {
            editor_id: 7,
            input_type: 0x1,
            ime_options: 3,
            hint: "Search".to_owned(),
            text: Some(FieldText {
                id: 5,
                text: "x".to_owned(),
                ..FieldText::default()
            }),
            ..Default::default()
        });
        let identity = androidtv_remote::Identity::generate("atv-probe-test")
            .expect("an identity")
            .identity;
        let options = Options {
            timeout: Duration::from_secs(5),
            ..Options::default()
        };
        let session = Session::connect(tv.address(), tv.remote_port(), &identity, options)
            .await
            .expect("connects");
        let ctrl = |c| with(Key::Char(c), KeyModifiers::CONTROL);
        let (keys, input) = mpsc::channel(32);
        let mut out = Vec::new();
        let typing = async {
            for event in [
                key(Key::Char('a')),
                key(Key::Char('b')),
                key(Key::Backspace),
                key(Key::Enter),
                ctrl('t'),
                key(Key::Char('c')),
                ctrl('t'),
                key(Key::Char('d')),
            ] {
                keys.send(Ok(Event::Key(event))).await.expect("queued");
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            tokio::time::timeout(
                Duration::from_secs(5),
                tv.wait_for(|r| !r.ime_keys.is_empty()),
            )
            .await
            .expect("in time");
            keys.send(Ok(Event::Key(ctrl('c')))).await.expect("queued");
        };
        let (result, ()) = tokio::join!(run(&session, input, &mut out, ImeMode::Text), typing);
        result.expect("ends with Ctrl+C");
        session.close().await;
        let text = String::from_utf8(out).expect("text");
        for expected in [
            "← text field: hint \"Search\"",
            "→ set text \"xa\"\r\n",
            "→ set text \"xab\"\r\n",
            "→ editor action 3 (search)\r\n",
            "ime mode type",
            "→ type \"c\"\r\n",
            "ime mode key",
            "→ input-method key D\r\n",
        ] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
        let record = tv.record();
        let edits: Vec<(i32, Vec<TextEdit>)> = record
            .batch_edits
            .iter()
            .map(|b| (b.editor_id, b.edits.clone()))
            .collect();
        let replace = |end, text: &str| {
            vec![TextEdit::Replace {
                start: 0,
                end,
                text: text.to_owned(),
            }]
        };
        assert_eq!(
            edits,
            [
                (7, replace(1, "xa")),
                (7, replace(2, "xab")),
                (7, replace(3, "xa")),
                (7, vec![TextEdit::Action(3)]),
                (0, replace(0, "c")),
            ]
        );
        assert_eq!(record.editor_actions, [3]);
        assert_eq!(record.ime_keys, [K::KeycodeD as i32]);
        assert_eq!(tv.field_text().as_deref(), Some("xacd"));
    }
}

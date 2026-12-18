//! The keys command: sends every key typed on the keyboard to the TV as a key press, until Ctrl+C
//! or Ctrl+D, and prints what the TV reports meanwhile.
//!
//! The mapping from a key of the terminal to the TV's key codes is [`map`], a pure function; the
//! terminal part ([`Terminal`]: raw mode and a thread that reads the keyboard) and the loop
//! ([`run`]) stay thin.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::proto::remote::RemoteKeyCode as K;
use androidtv_remote::session::{Event as TvEvent, Session, State, Volume};
use crossterm::event::{Event, KeyCode as Key, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::{broadcast, mpsc};

use crate::Error;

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
Ctrl+C or Ctrl+D ends.";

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

/// Sends the keys that arrive from `input` until Ctrl+C, Ctrl+D or the end of the input, and
/// writes each key sent and what the TV reports to `out`. Ends with the session's end reason
/// when the session ends first.
pub(crate) async fn run(
    session: &Session,
    mut input: mpsc::Receiver<std::io::Result<Event>>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let mut state = session.state();
    let mut last = state.borrow_and_update().clone();
    let mut events = session.events();
    loop {
        tokio::select! {
            event = input.recv() => match event {
                None => return Ok(()),
                Some(Err(error)) => {
                    return Err(Error::Input(format!("cannot read the keyboard: {error}")));
                }
                Some(Ok(Event::Key(key))) => match map(&key) {
                    KeyAction::Quit => return Ok(()),
                    KeyAction::Ignored => {}
                    KeyAction::NotMapped => line(out, &format!("not mapped: {}", key_name(&key))),
                    KeyAction::Press { key, shift } => {
                        let echo = send(session, key, shift).await?;
                        line(out, &echo);
                    }
                },
                Some(Ok(_)) => {}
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
        run(&session, input, &mut out)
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
        let (result, ()) = tokio::join!(run(&session, input, &mut out), act);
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
        let result = tokio::time::timeout(Duration::from_secs(5), run(&session, input, &mut out))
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

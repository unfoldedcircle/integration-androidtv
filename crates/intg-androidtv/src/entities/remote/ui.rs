//! The simple commands, the button mapping and the pages the remote entity proposes
//! (`remote-entity`; design D5, D10, D11 of the change remote-entity). The Remote applies the
//! mapping and the pages once, when the user configures the entity; the user changes them there.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use ucr_integration::entity::ui::{
    ButtonMapping, Item, Page, PhysicalButton, UiCommand, UserInterface,
};

use crate::entities::resolve::BUILT_IN_NAMES;
use crate::profiles::Profile;

/// The media-player commands that are commands of the entity itself, not simple commands.
const ENTITY_COMMANDS: [&str; 3] = ["on", "off", "toggle"];

/// The long presses users ask for, and those of the button mapping.
const LONG_NAMES: [&str; 3] = ["CURSOR_ENTER_LONG", "HOME_LONG", "BACK_LONG"];

/// The simple commands of the remote entity of a TV with `profile`: the names of the built-in
/// mapping in upper case without `ON`, `OFF` and `TOGGLE` (with `DIGIT_0` to `DIGIT_9`), the long
/// presses `CURSOR_ENTER_LONG`, `HOME_LONG` and `BACK_LONG`, then the simple commands of the
/// profile, without duplicates. A command that the profile runs over ADB is offered only for a TV
/// with ADB, as `adb` says.
#[must_use]
pub fn simple_commands(profile: &Profile, adb: bool) -> Vec<String> {
    let built_in = BUILT_IN_NAMES
        .iter()
        .filter(|name| !ENTITY_COMMANDS.contains(name))
        .map(|name| name.to_ascii_uppercase());
    let long = LONG_NAMES.iter().map(|name| (*name).to_owned());
    let of_profile = profile.simple_commands().iter().cloned();
    let mut commands: Vec<String> = Vec::new();
    for name in built_in.chain(long).chain(of_profile) {
        let offered = adb || profile.adb_command(&name).is_none();
        if offered && !commands.contains(&name) {
            commands.push(name);
        }
    }
    commands
}

/// The proposed button mapping (the table of the spec). The voice button is not mapped: the
/// voice-assistant entity takes it.
#[must_use]
pub fn button_mapping() -> Vec<ButtonMapping> {
    use PhysicalButton as B;
    let short = |button, command: &str| ButtonMapping::new(button).short_press(command);
    let both = |button, command: &str, long: &str| short(button, command).long_press(long);
    vec![
        short(B::Back, "BACK"),
        both(B::Home, "HOME", "HOME_LONG"),
        short(B::DpadUp, "CURSOR_UP"),
        short(B::DpadDown, "CURSOR_DOWN"),
        short(B::DpadLeft, "CURSOR_LEFT"),
        short(B::DpadRight, "CURSOR_RIGHT"),
        both(B::DpadMiddle, "CURSOR_ENTER", "CURSOR_ENTER_LONG"),
        short(B::VolumeUp, "VOLUME_UP"),
        short(B::VolumeDown, "VOLUME_DOWN"),
        short(B::Mute, "MUTE_TOGGLE"),
        short(B::ChannelUp, "CHANNEL_UP"),
        short(B::ChannelDown, "CHANNEL_DOWN"),
        both(B::Prev, "PREVIOUS", "REWIND"),
        short(B::Play, "PLAY_PAUSE"),
        both(B::Next, "NEXT", "FAST_FORWARD"),
        short(B::Stop, "STOP"),
        short(B::Record, "RECORD"),
        short(B::Menu, "CONTEXT_MENU"),
        short(B::Red, "FUNCTION_RED"),
        short(B::Green, "FUNCTION_GREEN"),
        short(B::Yellow, "FUNCTION_YELLOW"),
        short(B::Blue, "FUNCTION_BLUE"),
        ButtonMapping::new(B::Power).short_press(UiCommand::toggle()),
    ]
}

/// The commands without a physical button on the first page, each with the icon of the Remote's
/// icon set that shows it, in the order of the page.
pub const ICONS: [(&str, &str); 8] = [
    ("SETTINGS", "uc:gear"),
    ("SEARCH", "uc:magnifying-glass"),
    ("INFO", "uc:circle-info"),
    ("GUIDE", "uc:table-list"),
    ("SUBTITLE", "uc:closed-captioning"),
    ("AUDIO_TRACK", "uc:language"),
    ("LIVE", "uc:tv"),
    ("MY_RECORDINGS", "uc:video"),
];

/// The width of the grid of the first page.
const ICON_COLUMNS: u32 = 4;

/// The proposed pages, without words (design D11): the commands of [`ICONS`] as icon buttons on
/// a 4 × 6 grid named after the product, and the digits laid out as a phone keypad on a 3 × 4
/// grid named `123`.
#[must_use]
pub fn user_interface() -> UserInterface {
    let mut functions = Page::new("android_tv", "Android TV").grid(ICON_COLUMNS, 6);
    let cells = (0..).map(|cell| (cell % ICON_COLUMNS, cell / ICON_COLUMNS));
    for ((command, icon), (x, y)) in ICONS.into_iter().zip(cells) {
        functions = functions.item(Item::icon(icon).command(command).at(x, y));
    }
    let digit = |digit: u32, x: u32, y: u32| {
        Item::text(digit.to_string())
            .command(format!("DIGIT_{digit}"))
            .at(x, y)
    };
    let mut numbers = Page::new("numbers", "123").grid(3, 4);
    for n in 1..=9 {
        numbers = numbers.item(digit(n, (n - 1) % 3, (n - 1) / 3));
    }
    numbers = numbers.item(digit(0, 1, 3));
    UserInterface::new().page(functions).page(numbers)
}

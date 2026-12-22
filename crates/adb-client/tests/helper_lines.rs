//! The examples of the lines of the ADB helper, `tools/adb-helper/testdata/lines.txt` (tasks 4.2
//! and 4.4 of the change adb-helper, design D10, D14): every line from the helper is read into
//! the values next to it, every line to the helper is written exactly from its values, and the
//! whole answers of the file are taken by the client's machine.
//!
//! The helper's own tests write and read the same file, so the two sides cannot drift apart. The
//! file is read when the test runs; its format is described at its top. Nothing of it is copied
//! here: a line that is added to it is tested, and a name this test does not know fails it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use adb_client::core::helper::line::Origin;
use adb_client::core::helper::machine::{Input, Machine, Output, Reply};
use adb_client::core::helper::message::{
    App, AppImage, Artwork, Capability, Done, Failure, Foreground, ImageFormat, ImageHash,
    ImageHeader, ImageKind, MediaSession, Message, Missing, Request, SessionId, TvInput, parse,
};
use adb_client::{Component, InputKind, InputState, PlaybackState, Position};

/// A value of an example, as the file writes it.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Number(i64),
    Decimal(f32),
    Flag(bool),
    Word(String),
    Text(String),
    List(Vec<String>),
    Bytes(Vec<u8>),
}

/// One example: its mark, the line as it is on the wire, and its values in their order.
#[derive(Debug)]
struct Example {
    mark: String,
    wire: String,
    values: Vec<(String, Value)>,
}

impl Example {
    fn find(&self, name: &str) -> Option<&Value> {
        self.values
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value))
    }

    fn fail(&self, what: &str, name: &str) -> ! {
        panic!("{what} `{name}` in the example `{}`", self.short())
    }

    /// The start of the line, to name the example in a failure.
    fn short(&self) -> String {
        self.wire.chars().take(60).collect()
    }

    fn number(&self, name: &str) -> i64 {
        match self.find(name) {
            Some(Value::Number(number)) => *number,
            _ => self.fail("no number", name),
        }
    }

    fn optional_number(&self, name: &str) -> Option<i64> {
        self.find(name).map(|_| self.number(name))
    }

    fn unsigned(&self, name: &str) -> u32 {
        u32::try_from(self.number(name)).unwrap_or_else(|_| self.fail("no number of 32 bits", name))
    }

    fn flag(&self, name: &str) -> bool {
        match self.find(name) {
            Some(Value::Flag(flag)) => *flag,
            _ => self.fail("no true or false", name),
        }
    }

    fn optional_flag(&self, name: &str) -> Option<bool> {
        self.find(name).map(|_| self.flag(name))
    }

    fn word(&self, name: &str) -> &str {
        match self.find(name) {
            Some(Value::Word(word)) => word,
            _ => self.fail("no word", name),
        }
    }

    fn text(&self, name: &str) -> String {
        match self.find(name) {
            Some(Value::Text(text)) => text.clone(),
            _ => self.fail("no text", name),
        }
    }

    fn optional_text(&self, name: &str) -> Option<String> {
        self.find(name).map(|_| self.text(name))
    }

    /// A text of the TV as a client reads it: a control character in it is a space. The file
    /// holds it as the helper writes it. Written apart from the crate's own rule.
    fn shown(&self, name: &str) -> String {
        let clean = |c: char| if c.is_control() { ' ' } else { c };
        self.text(name).chars().map(clean).collect()
    }

    fn optional_shown(&self, name: &str) -> Option<String> {
        self.find(name).map(|_| self.shown(name))
    }

    /// Whether a client leaves the entry or the event of the line out.
    fn left_out(&self) -> bool {
        self.find("left_out").is_some_and(|_| self.flag("left_out"))
    }

    fn list(&self, name: &str) -> &[String] {
        match self.find(name) {
            Some(Value::List(list)) => list,
            _ => self.fail("no list", name),
        }
    }

    /// The key `speed`: a decimal number, which the file writes without a point when it is whole.
    fn speed(&self) -> f32 {
        match self.find("speed") {
            Some(Value::Decimal(speed)) => *speed,
            Some(Value::Number(speed)) => *speed as f32,
            _ => self.fail("no decimal number", "speed"),
        }
    }

    fn request(&self) -> u32 {
        self.unsigned("request")
    }

    fn hash(&self, name: &str) -> ImageHash {
        ImageHash::parse(&self.text(name)).unwrap_or_else(|| self.fail("no hash", name))
    }

    /// Fails for a value this test does not read: a name that was added to the file.
    fn only(&self, names: &[&str]) {
        for (name, _) in &self.values {
            assert!(
                names.contains(&name.as_str()),
                "the value `{name}` of the example `{}` is not known to this test",
                self.short()
            );
        }
    }
}

/// Reads a text in double quotes with the escapes of the file.
fn unescape(quoted: &str) -> String {
    let inner = quoted
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or_else(|| panic!("a text without its quotes: {quoted}"));
    let mut text = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => text.push('\\'),
            Some('"') => text.push('"'),
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some('t') => text.push('\t'),
            Some('u') => {
                assert_eq!(chars.next(), Some('{'), "an escape of {quoted}");
                let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                let code = u32::from_str_radix(&hex, 16).expect("hexadecimal digits");
                text.push(char::from_u32(code).expect("a character"));
            }
            other => panic!("the escape {other:?} in {quoted}"),
        }
    }
    text
}

fn value(raw: &str) -> Value {
    if raw.starts_with('"') {
        return Value::Text(unescape(raw));
    }
    if let Some(list) = raw
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return Value::List(list.split_whitespace().map(str::to_owned).collect());
    }
    if let Some(hex) = raw.strip_prefix("hex:") {
        let digits = hex.as_bytes();
        assert!(digits.len().is_multiple_of(2), "half a byte in {raw}");
        let byte = |pair: &[u8]| {
            let pair = std::str::from_utf8(pair).expect("ASCII");
            u8::from_str_radix(pair, 16).expect("hexadecimal digits")
        };
        return Value::Bytes(digits.chunks(2).map(byte).collect());
    }
    match raw {
        "true" => return Value::Flag(true),
        "false" => return Value::Flag(false),
        _ => {}
    }
    if let Ok(number) = raw.parse::<i64>() {
        return Value::Number(number);
    }
    let is_decimal = raw
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.'));
    match raw.parse::<f32>() {
        Ok(decimal) if is_decimal => Value::Decimal(decimal),
        _ => Value::Word(raw.to_owned()),
    }
}

/// The examples of the file, in its order.
fn examples() -> Vec<Example> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/adb-helper/testdata/lines.txt");
    let file = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut examples: Vec<Example> = Vec::new();
    let mut open = false;
    for line in file.lines() {
        if line.starts_with('#') {
            continue;
        }
        if line.is_empty() {
            open = false;
            continue;
        }
        if let Some(pair) = line.strip_prefix("  ") {
            assert!(open, "a value without its example: {line}");
            let (name, raw) = pair
                .split_once(" = ")
                .unwrap_or_else(|| panic!("no value: {line}"));
            let example = examples.last_mut().expect("an example is open");
            example.values.push((name.to_owned(), value(raw)));
            continue;
        }
        let (mark, wire) = line
            .split_once(' ')
            .unwrap_or_else(|| panic!("no example: {line}"));
        assert!(
            [">", "<", ">~", "<~"].contains(&mark),
            "the mark {mark:?} of the file is not known to this test"
        );
        examples.push(Example {
            mark: mark.to_owned(),
            wire: wire.to_owned(),
            values: Vec::new(),
        });
        open = true;
    }
    assert!(!examples.is_empty(), "no example in {}", path.display());
    examples
}

/// The activity of `package` and `activity`; none if both are empty.
fn component(example: &Example) -> Option<Component> {
    let (package, activity) = (example.text("package"), example.text("activity"));
    if package.is_empty() && activity.is_empty() {
        return None;
    }
    Some(Component::new(&package, &activity).unwrap_or_else(|| example.fail("no", "activity")))
}

fn foreground(example: &Example) -> Foreground {
    Foreground {
        activity: component(example),
        in_use: example.flag("interactive"),
    }
}

fn word_of<T: Copy>(example: &Example, name: &str, all: &[(T, &str)]) -> T {
    let word = example.word(name);
    all.iter()
        .find_map(|(value, text)| (*text == word).then_some(*value))
        .unwrap_or_else(|| example.fail("an unknown word for", name))
}

fn image_kind(example: &Example) -> ImageKind {
    let all = [ImageKind::Banner, ImageKind::Icon, ImageKind::Artwork].map(|k| (k, k.word()));
    word_of(example, "image", &all)
}

/// The kind of an input, worked out from Android's type as design D5 and D15 name them. Written
/// apart from the crate's own rule.
fn input_kind(type_number: i64, id: &str, has_parent: bool) -> InputKind {
    let hardware = id
        .rfind("/HW")
        .is_some_and(|at| id[at + 3..].parse::<u32>().is_ok());
    match (type_number, hardware, has_parent) {
        (0, true, _) => InputKind::Tuner,
        (0, false, _) => InputKind::App,
        (1001, ..) => InputKind::Composite,
        (1002, ..) => InputKind::SVideo,
        (1003, ..) => InputKind::Scart,
        (1004, ..) => InputKind::Component,
        (1005, ..) => InputKind::Vga,
        (1006, ..) => InputKind::Dvi,
        (1007, _, true) => InputKind::HdmiDevice,
        (1007, _, false) => InputKind::Hdmi,
        (1008, ..) => InputKind::DisplayPort,
        _ => InputKind::OtherHardware,
    }
}

/// The message the values of an example from the helper stand for. `None` for the greeting,
/// which is compared by [`assert_greeting`].
fn expected(example: &Example) -> Option<Message> {
    if example.left_out() {
        example.only(&["request", "kind", "left_out"]);
        let origin = match example.find("request") {
            Some(_) => Origin::Request(example.request()),
            None => Origin::Helper,
        };
        let kind = ["app", "input", "media"]
            .into_iter()
            .find(|kind| *kind == example.word("kind"))
            .unwrap_or_else(|| example.fail("a line that is never left out:", "kind"));
        return Some(Message::Unread(origin, kind));
    }
    let message = match example.word("kind") {
        "hello" => return None,
        "ok" => {
            example.only(&[
                "request",
                "kind",
                "count",
                "package",
                "activity",
                "interactive",
            ]);
            let done = Done {
                count: example.find("count").map(|_| example.unsigned("count")),
                foreground: example.find("package").map(|_| foreground(example)),
            };
            Message::Ok(example.request(), done)
        }
        "error" => {
            example.only(&["request", "kind", "code"]);
            let all = [
                Failure::Unknown,
                Failure::BadRequest,
                Failure::Unsupported,
                Failure::NotFound,
                Failure::TooLarge,
                Failure::Gone,
                Failure::Failed,
            ]
            .map(|failure| (failure, failure.word()));
            Message::Failed(example.request(), word_of(example, "code", &all))
        }
        "app" => {
            example.only(&["request", "kind", "package", "activity", "label", "banner"]);
            let app = App {
                component: component(example).unwrap_or_else(|| example.fail("no", "package")),
                label: example.shown("label"),
                banner: example.flag("banner"),
            };
            Message::App(example.request(), app)
        }
        "input" => {
            example.only(&[
                "request",
                "kind",
                "id",
                "type",
                "state",
                "label",
                "custom",
                "parent",
                "passthrough",
                "hidden",
            ]);
            let id = example.text("id");
            let type_number = example.number("type");
            let parent = example.optional_text("parent");
            let input = TvInput {
                kind: input_kind(type_number, &id, parent.is_some()),
                type_number: i32::try_from(type_number).expect("a type of 32 bits"),
                state: InputState::from_number(example.unsigned("state")),
                label: example.shown("label"),
                custom_label: example.optional_shown("custom"),
                parent,
                passthrough: example.flag("passthrough"),
                hidden: example.optional_flag("hidden"),
                id,
            };
            Message::Input(example.request(), input)
        }
        "image" => {
            example.only(&[
                "request", "kind", "image", "format", "width", "height", "size", "hash",
            ]);
            let formats = [ImageFormat::Png, ImageFormat::Jpeg].map(|f| (f, f.word()));
            let header = ImageHeader {
                kind: image_kind(example),
                format: word_of(example, "format", &formats),
                width: example.unsigned("width"),
                height: example.unsigned("height"),
                size: example.unsigned("size") as usize,
                hash: example.hash("hash"),
            };
            Message::Image(example.request(), header)
        }
        "data" => {
            example.only(&["request", "kind", "bytes"]);
            let Some(Value::Bytes(bytes)) = example.find("bytes") else {
                example.fail("no bytes", "bytes");
            };
            Message::Data(example.request(), bytes.clone())
        }
        "foreground" => {
            example.only(&["kind", "package", "activity", "interactive"]);
            Message::Foreground(foreground(example))
        }
        "media" => Message::Media(media(example)),
        "media-gone" => {
            example.only(&["kind", "id"]);
            Message::MediaGone(session(example))
        }
        other => panic!("the kind `{other}` of the file is not known to this test"),
    };
    Some(message)
}

fn session(example: &Example) -> SessionId {
    SessionId::new(example.unsigned("id")).unwrap_or_else(|| example.fail("no session", "id"))
}

fn media(example: &Example) -> MediaSession {
    example.only(&[
        "kind", "id", "rank", "button", "package", "state", "position", "updated", "now", "speed",
        "duration", "title", "artist", "album", "subtitle", "art", "art_size", "art_uri",
    ]);
    let millis = |name: &str| {
        let number = example.optional_number(name)?;
        Some(Duration::from_millis(
            u64::try_from(number).expect("not negative"),
        ))
    };
    let duration = millis("duration");
    MediaSession {
        id: session(example),
        rank: example.unsigned("rank"),
        button: example.optional_flag("button").unwrap_or(false),
        package: example.text("package"),
        state: PlaybackState::from_number(example.unsigned("state")),
        // The rule of design D4 and D12, which the crate applies when it reads the line.
        position: Position::from_millis(
            example.number("position"),
            example.number("updated"),
            example.speed(),
            duration,
        ),
        clock: millis("now").unwrap_or_else(|| example.fail("no", "now")),
        duration,
        title: example.optional_shown("title"),
        artist: example.optional_shown("artist"),
        album: example.optional_shown("album"),
        subtitle: example.optional_shown("subtitle"),
        artwork: example.find("art").map(|_| Artwork {
            hash: example.hash("art"),
            size: example.unsigned("art_size") as usize,
        }),
        artwork_address: example.optional_text("art_uri"),
    }
}

/// Compares a greeting with its values, capability by capability.
fn assert_greeting(example: &Example, message: &Message) {
    example.only(&["kind", "v", "helper", "sdk", "caps", "nocaps"]);
    let Message::Hello(info) = message else {
        panic!("no greeting: {message:?} for `{}`", example.short());
    };
    assert_eq!(info.protocol, example.unsigned("v"));
    assert_eq!(info.helper, example.text("helper"));
    assert_eq!(info.sdk, example.unsigned("sdk"));
    let (caps, nocaps) = (example.list("caps"), example.list("nocaps"));
    assert_eq!(caps.len() + nocaps.len(), Capability::ALL.len());
    for &capability in Capability::ALL {
        let reason = [
            Missing::NoPermission,
            Missing::NoService,
            Missing::NoApi,
            Missing::Error,
        ]
        .into_iter()
        .find(|reason| nocaps.contains(&format!("{}:{}", capability.word(), reason.word())));
        let listed = caps.iter().any(|word| word == capability.word());
        assert_eq!(info.has(capability), listed, "{capability:?}");
        assert_eq!(info.missing(capability), reason, "{capability:?}");
        assert_ne!(listed, reason.is_some(), "{capability:?} is in one list");
    }
}

/// The request the values of an example to the helper stand for, and its number.
fn request(example: &Example) -> (u32, Request) {
    let request = match example.word("kind") {
        "ping" => Request::Ping,
        "apps" => Request::Apps,
        "inputs" => Request::Inputs,
        "foreground" => Request::Foreground,
        "bye" => Request::Bye,
        "image" => {
            let kinds = [(AppImage::Banner, "banner"), (AppImage::Icon, "icon")];
            Request::Image {
                package: example.text("package"),
                activity: example.optional_text("activity"),
                kind: word_of(example, "image", &kinds),
            }
        }
        "watch" => Request::Watch {
            media: example.flag("media"),
            foreground: example.flag("foreground"),
        },
        "artwork" => Request::Artwork {
            session: session(example),
            hash: example.hash("hash"),
        },
        other => panic!("the request `{other}` of the file is not known to this test"),
    };
    assert_eq!(example.word("kind"), request.kind());
    (example.request(), request)
}

#[test]
fn every_line_from_the_helper_is_read_into_its_values() {
    let mut kinds = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let examples = examples();
    for example in examples.iter().filter(|e| e.mark.starts_with('<')) {
        let message = parse(&example.wire)
            .unwrap_or_else(|error| panic!("{error:?} for `{}`", example.short()));
        assert_eq!(message.kind(), example.word("kind"));
        match expected(example) {
            Some(expected) => {
                assert_eq!(message, expected, "the example `{}`", example.short());
            }
            None => assert_greeting(example, &message),
        }
        kinds.insert(message.kind());
        seen.insert((example.mark.as_str(), example.left_out()));
    }
    // The file holds what a client reads and this helper does not write, with and without an
    // entry that is left out.
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [("<", false), ("<~", false), ("<~", true)]
    );
    // The file holds an example of every kind of line.
    let all = [
        "app",
        "data",
        "error",
        "foreground",
        "hello",
        "image",
        "input",
        "media",
        "media-gone",
        "ok",
    ];
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), all);
}

#[test]
fn every_line_to_the_helper_is_written_from_its_values() {
    let mut kinds = BTreeSet::new();
    for example in examples().iter().filter(|e| e.mark == ">") {
        let (number, request) = request(example);
        assert_eq!(request.check(), Ok(()), "the example `{}`", example.short());
        assert_eq!(request.line(number), format!("{}\n", example.wire));
        kinds.insert(request.kind());
    }
    let all = [
        "apps",
        "artwork",
        "bye",
        "foreground",
        "image",
        "inputs",
        "ping",
        "watch",
    ];
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), all);
}

/// The lines marked `>~` stand for a request the client writes in another way: with no key the
/// helper does not know, and with nothing written as `%XX` that can stand as it is.
#[test]
fn a_line_only_the_helper_reads_is_not_what_the_client_writes() {
    let mut seen = 0;
    for example in examples().iter().filter(|e| e.mark == ">~") {
        let (number, request) = request(example);
        let line = request.line(number);
        assert_ne!(line, format!("{}\n", example.wire));
        // The same words, but for the keys the values do not name.
        let written: Vec<&str> = line.trim_end().split(' ').collect();
        assert_eq!(
            written[..2],
            example.wire.split(' ').collect::<Vec<_>>()[..2]
        );
        seen += 1;
    }
    assert!(seen > 0, "no example with the mark >~");
}

/// A machine that was greeted with every capability.
fn greeted(now: Instant) -> Machine {
    let mut machine = Machine::new(now);
    let mut greeting: &[u8] = b"- hello v=1 helper=0.1.0 sdk=34 \
        caps=apps,images,inputs,foreground,media,artwork nocaps=\n";
    let outputs = machine.receive(&mut greeting, now);
    assert!(matches!(outputs[..], [Output::Ready(_)]), "{outputs:?}");
    machine
}

/// Gives the machine a request and the lines of the file that answer it, with the request's
/// number of the file replaced by the one the machine chose. Returns the answer.
fn answer(request: Request, lines: &[&Example]) -> Reply {
    let now = Instant::now();
    let mut machine = greeted(now);
    let outputs = machine.handle(Input::Request(7, request), now);
    let [Output::Write(line)] = &outputs[..] else {
        panic!("no line written: {outputs:?}");
    };
    let number = line.split(' ').next().expect("a number");
    let mut last = Vec::new();
    for example in lines {
        let (_, rest) = example.wire.split_once(' ').expect("a number and a kind");
        let wire = format!("{number} {rest}\n");
        let mut bytes = wire.as_bytes();
        last = machine.receive(&mut bytes, now);
        assert!(bytes.is_empty());
    }
    match last.pop() {
        Some(Output::Answer(7, Ok(reply))) => reply,
        other => panic!("no answer: {other:?}"),
    }
}

/// The lines of the file that are the whole answer to the request with the number `request`:
/// from the first line of `first` to the `ok` that follows it.
fn whole_answer<'a>(examples: &'a [Example], request: u32, first: &str) -> Vec<&'a Example> {
    let of_request = |example: &&Example| {
        example.mark == "<" && example.find("request") == Some(&Value::Number(request.into()))
    };
    let mut lines: Vec<&Example> = examples
        .iter()
        .filter(of_request)
        .skip_while(|example| example.word("kind") != first)
        .collect();
    let end = lines
        .iter()
        .position(|example| example.word("kind") == "ok")
        .unwrap_or_else(|| panic!("no end of the answer to request {request}"));
    lines.truncate(end + 1);
    lines
}

/// The file says that the lines of the requests 2, 3, 4, 6 and 12 are whole answers.
#[test]
fn the_whole_answers_of_the_file_are_taken_by_the_machine() {
    let examples = examples();

    let lines = whole_answer(&examples, 2, "app");
    let Reply::Apps(apps) = answer(Request::Apps, &lines) else {
        panic!("no apps");
    };
    assert_eq!(apps.len(), lines.len() - 1);
    for (app, example) in apps.iter().zip(&lines) {
        assert_eq!(Some(Message::App(2, app.clone())), expected(example));
    }

    let lines = whole_answer(&examples, 6, "input");
    let Reply::Inputs(inputs) = answer(Request::Inputs, &lines) else {
        panic!("no inputs");
    };
    assert_eq!(inputs.len(), lines.len() - 1);
    for (input, example) in inputs.iter().zip(&lines) {
        assert_eq!(Some(Message::Input(6, input.clone())), expected(example));
    }

    // The images: their bytes are those of the `data` lines, and their hash is the announced one.
    let package = "com.example.video".to_owned();
    let banner = Request::Image {
        package: package.clone(),
        activity: None,
        kind: AppImage::Banner,
    };
    let icon = Request::Image {
        package,
        activity: None,
        kind: AppImage::Icon,
    };
    let artwork = |example: &Example| Request::Artwork {
        session: SessionId::new(2).expect("a session"),
        hash: example.hash("hash"),
    };
    for (number, kind) in [
        (3, ImageKind::Banner),
        (4, ImageKind::Icon),
        (12, ImageKind::Artwork),
    ] {
        let lines = whole_answer(&examples, number, "image");
        let header = lines[0];
        let request = match kind {
            ImageKind::Banner => banner.clone(),
            ImageKind::Icon => icon.clone(),
            ImageKind::Artwork => artwork(header),
            kind => panic!("no example of the kind {kind:?}"),
        };
        let Reply::Image(image) = answer(request, &lines) else {
            panic!("no image");
        };
        let bytes: Vec<u8> = lines
            .iter()
            .filter_map(|example| match example.find("bytes") {
                Some(Value::Bytes(bytes)) => Some(bytes.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(image.kind, kind);
        assert_eq!(image.bytes, bytes);
        assert_eq!(image.bytes.len(), header.unsigned("size") as usize);
        assert_eq!(image.hash, header.hash("hash"));
        assert_eq!(ImageHash::of(&bytes), image.hash);
        assert_eq!(
            (image.width, image.height),
            (header.unsigned("width"), header.unsigned("height"))
        );
    }
}

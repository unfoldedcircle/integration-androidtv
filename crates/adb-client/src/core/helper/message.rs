//! The messages of the helper program (design D10 to D13 of the change adb-helper): the requests
//! as they are written, and the lines of the helper read into typed values. Without I/O.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! | To the helper | Its answer |
//! |---|---|
//! | `<n> ping` | `ok` |
//! | `<n> apps` | `app` lines, `ok count=` |
//! | `<n> image package= [activity=] kind=<banner\|icon>` | `image`, `data` lines, `ok` |
//! | `<n> inputs` | `input` lines, `ok count=` |
//! | `<n> foreground` | `ok package= activity= interactive=` |
//! | `<n> watch media=<0\|1> foreground=<0\|1>` | `ok`, then `foreground`, `media` and `media-gone` lines by itself |
//! | `<n> artwork id= hash=` | `image`, `data` lines, `ok` |
//! | `<n> bye` | `ok`, then the helper exits |
//!
//! Each request can also be answered with `<n> error code=<word>` ([`Failure`]). The helper's
//! first line is `- hello`, its greeting ([`HelperInfo`]). The examples of every line, with the
//! values they stand for, are `tools/adb-helper/testdata/lines.txt`; both sides are tested with
//! that file.
//!
//! **The form of a line is read strictly.** The helper is the one this crate installs, so a line
//! that is not as the protocol says is a fault and not a later version: [`parse`] refuses a kind
//! it does not know, a key that is missing or there twice, a value that is not encoded as a value
//! is, and everything the helper writes of its own: a number, a flag, a hash, a word of the
//! protocol, the size of an image. The machine ends the helper for such a line.
//!
//! **What the helper passes on from the TV is not a reason to end it.** A package, an activity,
//! the identifier of an input, a label, a title and an address are what Android or an app says,
//! and one odd app must not cost the helper:
//! - a text over [`TEXT_MAX`] characters is cut (the helper cuts it already), and a control
//!   character in it becomes a space, as in the texts of the shell's queries: a text is one line
//!   and cannot steer a terminal it is printed on;
//! - an `app`, an `input` or a `media` line whose package, activity or identifier cannot be read
//!   (empty, over [`IDENTIFIER_MAX`] bytes, a control character; for a package and an activity
//!   also white space or a `/`) is [`Message::Unread`]: its entry or its event is left out and
//!   counted;
//! - the app in front is none when its package and its activity are not both names;
//! - an address of artwork that is none (another scheme, over [`ADDRESS_MAX`] bytes, a control
//!   character) is left out of its session.
//!
//! Also read leniently: a key the crate does not know is skipped, and what Android itself defines
//! and may extend is kept as it is (a playback state, the type and the state of an input).
//!
//! No title, label, name or image byte is in the `Debug` output of a value (design D17).

use std::fmt;
use std::time::Duration;

use aws_lc_rs::digest;
use bytes::Bytes;

use super::line::{self, DATA_MAX, Fields, Origin};
use crate::core::model::{
    Component, IDENTIFIER_MAX, InputKind, InputState, PlaybackState, Position, TEXT_MAX,
};

/// The version of the protocol this crate speaks, and the one of the helper it installs. A helper
/// that greets with another one is not used.
pub const PROTOCOL_VERSION: u32 = 1;

/// The most apps in one answer.
pub const APPS_MAX: usize = 512;

/// The most inputs in one answer.
pub const INPUTS_MAX: usize = 64;

/// The most bytes of an image: 128 KiB.
pub const IMAGE_MAX: usize = 128 * 1024;

/// The most bytes of an internet address of artwork.
pub const ADDRESS_MAX: usize = 2048;

/// The largest number of a media session.
pub const SESSION_MAX: u32 = i32::MAX as u32;

/// The most characters of the helper's own version in its greeting.
pub const VERSION_MAX: usize = 32;

/// What the helper can do on a TV, as its greeting tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Capability {
    /// The list of the launcher's apps with their names.
    Apps,
    /// The banner and the icon of an app.
    Images,
    /// The list of the TV's inputs with their labels.
    Inputs,
    /// The app in front, asked for and pushed.
    Foreground,
    /// The media sessions, pushed.
    Media,
    /// The artwork of a media session.
    Artwork,
}

impl Capability {
    /// Every capability, in the order of the greeting. A slice: a later version of the crate
    /// may know more of them.
    pub const ALL: &'static [Self] = &[
        Self::Apps,
        Self::Images,
        Self::Inputs,
        Self::Foreground,
        Self::Media,
        Self::Artwork,
    ];

    /// The word of the protocol.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Images => "images",
            Self::Inputs => "inputs",
            Self::Foreground => "foreground",
            Self::Media => "media",
            Self::Artwork => "artwork",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.word() == word)
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Why the helper cannot do something on a TV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Missing {
    /// The TV refuses it to the shell user.
    NoPermission,
    /// The TV does not have the service.
    NoService,
    /// The TV's Android does not have the class or the member.
    NoApi,
    /// It failed for another reason.
    Error,
}

impl Missing {
    /// The word of the protocol.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::NoPermission => "no-permission",
            Self::NoService => "no-service",
            Self::NoApi => "no-api",
            Self::Error => "error",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [
            Self::NoPermission,
            Self::NoService,
            Self::NoApi,
            Self::Error,
        ]
        .into_iter()
        .find(|reason| reason.word() == word)
    }
}

/// The capabilities of a helper: each one works, or is missing for a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities([Option<Missing>; 6]);

impl Capabilities {
    /// Whether the helper can do it on this TV.
    #[must_use]
    pub fn has(&self, capability: Capability) -> bool {
        self.missing(capability).is_none()
    }

    /// Why the helper cannot do it on this TV; `None` if it can.
    #[must_use]
    pub fn missing(&self, capability: Capability) -> Option<Missing> {
        self.0[capability.index()]
    }

    /// Reads the lists `caps` and `nocaps` of the greeting. Each capability is in one of them,
    /// once.
    fn parse(caps: &str, nocaps: &str) -> Option<Self> {
        let mut told: [Option<Option<Missing>>; 6] = [None; 6];
        let mut tell = |capability: Capability, missing: Option<Missing>| {
            told[capability.index()].replace(missing).is_none()
        };
        for word in caps.split(',').filter(|_| !caps.is_empty()) {
            if !tell(Capability::from_word(word)?, None) {
                return None;
            }
        }
        for word in nocaps.split(',').filter(|_| !nocaps.is_empty()) {
            let (capability, reason) = word.split_once(':')?;
            let reason = Missing::from_word(reason)?;
            if !tell(Capability::from_word(capability)?, Some(reason)) {
                return None;
            }
        }
        let mut capabilities = [None; 6];
        for (capability, told) in capabilities.iter_mut().zip(told) {
            *capability = told?;
        }
        Some(Self(capabilities))
    }
}

/// What the helper said in its greeting.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct HelperInfo {
    /// The version of the protocol: [`PROTOCOL_VERSION`].
    pub protocol: u32,
    /// The helper's own version, for example `0.1.0`: at most [`VERSION_MAX`] letters, digits,
    /// `.`, `-`, `+` and `_`.
    pub helper: String,
    /// The API level of the TV's Android, for example 30 for Android 11.
    pub sdk: u32,
    /// What the helper can do on this TV.
    pub capabilities: Capabilities,
}

impl HelperInfo {
    /// Whether the helper can do it on this TV. If not, the query of the TV's shell is the
    /// fallback, where there is one ([`query`](crate::query)).
    #[must_use]
    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities.has(capability)
    }

    /// Why the helper cannot do it on this TV; `None` if it can.
    #[must_use]
    pub fn missing(&self, capability: Capability) -> Option<Missing> {
        self.capabilities.missing(capability)
    }
}

/// An app of the TV's launcher.
#[derive(Clone, PartialEq, Eq)]
pub struct App {
    /// The activity the launcher starts.
    pub component: Component,
    /// The name of the app as the TV shows it, in the TV's language; empty if it has none.
    pub label: String,
    /// Whether the app has a banner. An app without one has an icon.
    pub banner: bool,
}

/// Never prints the name (design D17).
impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("component", &self.component)
            .field("label", &Length(Some(&self.label)))
            .field("banner", &self.banner)
            .finish()
    }
}

/// An input of the TV, as the helper lists it.
#[derive(Clone, PartialEq, Eq)]
pub struct TvInput {
    /// The identifier of the input, which shows it
    /// ([`launch::show_input`](crate::launch::show_input)).
    pub id: String,
    /// What the input is, worked out from [`TvInput::type_number`]: an input of the type HDMI
    /// with a [parent](TvInput::parent) is a device connected by HDMI-CEC, and one of the type
    /// tuner whose identifier does not end in `/HW<n>` is an input of an app.
    pub kind: InputKind,
    /// The type as Android's `TvInputInfo` numbers it: 0 a tuner, 1000 another one, 1001
    /// composite, 1002 S-Video, 1003 SCART, 1004 component, 1005 VGA, 1006 DVI, 1007 HDMI, 1008
    /// DisplayPort.
    pub type_number: i32,
    /// The connection state; `None` for a number the crate does not know.
    pub state: Option<InputState>,
    /// The label the TV gives the input; empty if it has none.
    pub label: String,
    /// The label the user gave the input; `None` if the user gave none, or the TV does not let
    /// the helper read it.
    pub custom_label: Option<String>,
    /// The input this one belongs to: the HDMI port of a device connected by HDMI-CEC.
    pub parent: Option<String>,
    /// Whether the TV shows the input's signal as it is, without channels.
    pub passthrough: bool,
    /// Whether the user hid the input; `None` if the TV does not let the helper read it.
    pub hidden: Option<bool>,
}

/// Never prints the labels (design D17).
impl fmt::Debug for TvInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TvInput")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("type_number", &self.type_number)
            .field("state", &self.state)
            .field("label", &Length(Some(&self.label)))
            .field("custom_label", &Length(self.custom_label.as_deref()))
            .field("parent", &self.parent)
            .field("passthrough", &self.passthrough)
            .field("hidden", &self.hidden)
            .finish()
    }
}

/// The app in front and whether the TV is in use, as the helper tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreground {
    /// The activity in front; `None` if the TV names none.
    pub activity: Option<Component>,
    /// Whether the TV is in use: awake or showing its screensaver, as
    /// [`Wakefulness::in_use`](crate::Wakefulness::in_use) of the shell's query. A TV in standby
    /// still names the last app: show an app only while this is true.
    pub in_use: bool,
}

/// The number the helper gives a media session for as long as it is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(u32);

impl SessionId {
    /// The session with the number `number`; `None` over [`SESSION_MAX`].
    #[must_use]
    pub fn new(number: u32) -> Option<Self> {
        (number <= SESSION_MAX).then_some(Self(number))
    }

    /// The number.
    #[must_use]
    pub fn number(self) -> u32 {
        self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The name of an image: the first 8 bytes of the SHA-256 of its bytes, written as 16
/// hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageHash([u8; 8]);

impl ImageHash {
    /// The hash of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        let digest = digest::digest(&digest::SHA256, bytes);
        let mut hash = [0; 8];
        // A SHA-256 has 32 bytes.
        for (to, from) in hash.iter_mut().zip(digest.as_ref()) {
            *to = *from;
        }
        Self(hash)
    }

    /// Reads 16 hexadecimal digits of either case; `None` for anything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits: &[u8; 16] = text.as_bytes().try_into().ok()?;
        let mut hash = [0; 8];
        for (byte, pair) in hash.iter_mut().zip(digits.as_chunks::<2>().0) {
            *byte = line::hex_digit(pair[0])? << 4 | line::hex_digit(pair[1])?;
        }
        Some(Self(hash))
    }

    /// The 8 bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 8] {
        &self.0
    }
}

/// 16 hexadecimal digits in lower case, as the protocol writes it.
impl fmt::Display for ImageHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for ImageHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImageHash({self})")
    }
}

/// The artwork of a media session, as its line names it. The image is asked for with the session
/// and this hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Artwork {
    /// The hash of the image: a caller that has an image of this hash asks for nothing.
    pub hash: ImageHash,
    /// The bytes of the image, 1 to [`IMAGE_MAX`].
    pub size: usize,
}

/// An active media session of the TV, as the helper pushes it: its whole state.
#[derive(Clone, PartialEq)]
pub struct MediaSession {
    /// The number of the session for as long as it is active.
    pub id: SessionId,
    /// Its place in the TV's order, 0 first.
    pub rank: u32,
    /// Whether the TV sends its media keys to this session. Told on Android 13 and later only.
    pub button: bool,
    /// The package of the app the session belongs to.
    pub package: String,
    /// The playback state. A session that has none is [`PlaybackState::Idle`] without a
    /// position.
    pub state: PlaybackState,
    /// The position as the app set it; `None` if it is unknown or out of its bounds
    /// ([`Position::from_millis`]): negative, over 24 hours, or beyond a known duration.
    pub position: Option<Position>,
    /// The TV's time since its start when the helper wrote the line.
    pub clock: Duration,
    /// The length of what plays, if the app tells it.
    pub duration: Option<Duration>,
    /// The title, if the app gives one.
    pub title: Option<String>,
    /// The artist, if the app gives one.
    pub artist: Option<String>,
    /// The album, if the app gives one.
    pub album: Option<String>,
    /// The subtitle the app wants shown, if it gives one.
    pub subtitle: Option<String>,
    /// The artwork the helper holds for the session, if the app gave an image.
    pub artwork: Option<Artwork>,
    /// The address of the artwork in the internet (`http:` or `https:`), if the app gave one.
    /// It is the app's text and was not fetched.
    pub artwork_address: Option<String>,
}

impl MediaSession {
    /// The position when the helper wrote the line: advanced from when the app set it to the
    /// TV's clock of the line while the session plays ([`Position::at`]). A caller counts on
    /// with its own clock from the moment the line arrived, which the layer that reads the
    /// helper's output tells with the event (`Events::recv_with_time` of the crate's `helper`
    /// module).
    ///
    /// `None` for an unknown position, and for one that advanced beyond 24 hours.
    #[must_use]
    pub fn position_now(&self) -> Option<Duration> {
        self.position?.at(self.state, self.clock)
    }
}

/// Never prints the title, the artist, the album, the subtitle and the address (design D17).
impl fmt::Debug for MediaSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaSession")
            .field("id", &self.id)
            .field("rank", &self.rank)
            .field("button", &self.button)
            .field("package", &self.package)
            .field("state", &self.state)
            .field("position", &self.position)
            .field("clock", &self.clock)
            .field("duration", &self.duration)
            .field("title", &Length(self.title.as_deref()))
            .field("artist", &Length(self.artist.as_deref()))
            .field("album", &Length(self.album.as_deref()))
            .field("subtitle", &Length(self.subtitle.as_deref()))
            .field("artwork", &self.artwork)
            .field("artwork_address", &Length(self.artwork_address.as_deref()))
            .finish()
    }
}

/// What an image shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageKind {
    /// The banner of an app: at most 320 × 180 pixels.
    Banner,
    /// The icon of an app: at most 192 × 192 pixels.
    Icon,
    /// The artwork of a media session: at most 480 × 480 pixels.
    Artwork,
}

impl ImageKind {
    /// The word of the protocol.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Banner => "banner",
            Self::Icon => "icon",
            Self::Artwork => "artwork",
        }
    }

    /// The format the helper encodes such an image in: an image of an app as PNG, which keeps
    /// its transparency, and artwork as JPEG.
    #[must_use]
    pub fn format(self) -> ImageFormat {
        match self {
            Self::Banner | Self::Icon => ImageFormat::Png,
            Self::Artwork => ImageFormat::Jpeg,
        }
    }

    /// The most pixels of such an image, width and height. The helper scales an image down to
    /// fit and never enlarges one.
    #[must_use]
    pub fn pixels_max(self) -> (u32, u32) {
        match self {
            Self::Banner => (320, 180),
            Self::Icon => (192, 192),
            Self::Artwork => (480, 480),
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [Self::Banner, Self::Icon, Self::Artwork]
            .into_iter()
            .find(|kind| kind.word() == word)
    }
}

/// The image of an app that is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppImage {
    /// The banner, as the launcher of a TV shows it. Not every app has one.
    Banner,
    /// The icon.
    Icon,
}

impl From<AppImage> for ImageKind {
    fn from(image: AppImage) -> Self {
        match image {
            AppImage::Banner => Self::Banner,
            AppImage::Icon => Self::Icon,
        }
    }
}

/// How the bytes of an image are encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageFormat {
    /// PNG: a banner or an icon.
    Png,
    /// JPEG: artwork.
    Jpeg,
}

impl ImageFormat {
    /// The word of the protocol.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [Self::Png, Self::Jpeg]
            .into_iter()
            .find(|format| format.word() == word)
    }
}

/// The line before the bytes of an image: what follows in the `data` lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageHeader {
    /// What the image shows.
    pub kind: ImageKind,
    /// How it is encoded.
    pub format: ImageFormat,
    /// Its width in pixels, within [`ImageKind::pixels_max`].
    pub width: u32,
    /// Its height in pixels, within [`ImageKind::pixels_max`].
    pub height: u32,
    /// The bytes that follow: 1 to [`IMAGE_MAX`].
    pub size: usize,
    /// The hash of those bytes.
    pub hash: ImageHash,
}

/// An image of the TV, whole and checked against its announced size and hash.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    /// What the image shows.
    pub kind: ImageKind,
    /// How [`Image::bytes`] are encoded. They are the TV's and are not decoded here.
    pub format: ImageFormat,
    /// The width in pixels, as the helper tells it.
    pub width: u32,
    /// The height in pixels, as the helper tells it.
    pub height: u32,
    /// The hash of the bytes.
    pub hash: ImageHash,
    /// The image file: 1 to [`IMAGE_MAX`] bytes.
    pub bytes: Bytes,
}

/// Never prints the bytes (design D17).
impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image")
            .field("kind", &self.kind)
            .field("format", &self.format)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("hash", &self.hash)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// Why the helper did not do a request, as its `error` line says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Failure {
    /// It does not know the kind of the request.
    Unknown,
    /// The request is not as the protocol says.
    BadRequest,
    /// It lacks the capability on this TV.
    Unsupported,
    /// The app is not there, or has no image of the kind.
    NotFound,
    /// The image stays over [`IMAGE_MAX`] also at half its size.
    TooLarge,
    /// The session is not reported, or shows another image by now.
    Gone,
    /// Android failed the request.
    Failed,
}

impl Failure {
    /// The word of the protocol.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::BadRequest => "bad-request",
            Self::Unsupported => "unsupported",
            Self::NotFound => "not-found",
            Self::TooLarge => "too-large",
            Self::Gone => "gone",
            Self::Failed => "failed",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [
            Self::Unknown,
            Self::BadRequest,
            Self::Unsupported,
            Self::NotFound,
            Self::TooLarge,
            Self::Gone,
            Self::Failed,
        ]
        .into_iter()
        .find(|failure| failure.word() == word)
    }
}

/// What an `ok` line holds beyond the end of its request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    /// The number of entries before it, at the end of a list.
    pub count: Option<u32>,
    /// The app in front, in the answer to `foreground`.
    pub foreground: Option<Foreground>,
}

/// A line of the helper.
#[derive(Clone, PartialEq)]
pub enum Message {
    /// `- hello` with [`PROTOCOL_VERSION`]: the greeting.
    Hello(HelperInfo),
    /// `- hello` with another version of the protocol. Nothing else of the line was read.
    OtherVersion(u32),
    /// `<n> ok`: the request is done.
    Ok(u32, Done),
    /// `<n> error`: the request failed.
    Failed(u32, Failure),
    /// `<n> app`: an entry of the answer to `apps`.
    App(u32, App),
    /// `<n> input`: an entry of the answer to `inputs`.
    Input(u32, TvInput),
    /// `<n> image`: an image follows in `data` lines.
    Image(u32, ImageHeader),
    /// `<n> data`: the next 1 to [`DATA_MAX`] bytes of the image.
    Data(u32, Vec<u8>),
    /// `- foreground`: the app in front or the use of the TV changed.
    Foreground(Foreground),
    /// `- media`: a media session is new or changed.
    Media(MediaSession),
    /// `- media-gone`: a media session is no longer active.
    MediaGone(SessionId),
    /// A line of the kind in it (`app`, `input` or `media`) whose form is as the protocol says,
    /// and whose package, activity or identifier is none the crate takes: what the TV says of
    /// one odd app or input. Its entry or its event is left out; the helper stays.
    Unread(Origin, &'static str),
}

impl Message {
    /// The kind of the line, as the protocol names it.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Hello(_) | Self::OtherVersion(_) => "hello",
            Self::Ok(..) => "ok",
            Self::Failed(..) => "error",
            Self::App(..) => "app",
            Self::Input(..) => "input",
            Self::Image(..) => "image",
            Self::Data(..) => "data",
            Self::Foreground(_) => "foreground",
            Self::Media(_) => "media",
            Self::MediaGone(_) => "media-gone",
            Self::Unread(_, kind) => kind,
        }
    }
}

/// Never prints the bytes of an image; the values hide their texts themselves (design D17).
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hello(info) => write!(f, "Hello({info:?})"),
            Self::OtherVersion(version) => write!(f, "OtherVersion({version})"),
            Self::Ok(request, done) => write!(f, "Ok({request}, {done:?})"),
            Self::Failed(request, failure) => write!(f, "Failed({request}, {failure:?})"),
            Self::App(request, app) => write!(f, "App({request}, {app:?})"),
            Self::Input(request, input) => write!(f, "Input({request}, {input:?})"),
            Self::Image(request, header) => write!(f, "Image({request}, {header:?})"),
            Self::Data(request, bytes) => write!(f, "Data({request}, {} bytes)", bytes.len()),
            Self::Foreground(foreground) => write!(f, "Foreground({foreground:?})"),
            Self::Media(session) => write!(f, "Media({session:?})"),
            Self::MediaGone(session) => write!(f, "MediaGone({session})"),
            Self::Unread(origin, kind) => write!(f, "Unread({origin:?}, {kind})"),
        }
    }
}

/// A line of the helper that is not as the protocol says: the kind of the line, where it has one
/// the crate knows. Nothing of the line itself is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

/// The kinds of the lines of the helper.
const KINDS: [&str; 10] = [
    "hello",
    "ok",
    "error",
    "app",
    "input",
    "image",
    "data",
    "foreground",
    "media",
    "media-gone",
];

/// Reads a line of the helper, without its line end. A line whose form is right and whose
/// package, activity or identifier is none the crate takes is [`Message::Unread`]; see the
/// [module](self) for what is the form and what is a value of the TV.
///
/// # Errors
///
/// [`Malformed`] for a line that is not as the protocol says: one that is not words separated by
/// one space, a kind the crate does not know or that does not go with the line's first word, a
/// key twice or without its `=`, a key that is missing, a value that is not encoded as a value
/// is, and a number, a flag, a hash or a word of the protocol that is not what its key takes or
/// is outside its bounds.
pub fn parse(line: &str) -> Result<Message, Malformed> {
    let words = line::words(line).ok_or(Malformed("no line of the protocol"))?;
    let Some(kind) = KINDS.into_iter().find(|kind| *kind == words.kind) else {
        return Err(Malformed("a line of an unknown kind"));
    };
    let message = match (words.origin, kind) {
        // Its third word is Base64, which has no key.
        (Origin::Request(request), "data") => {
            data(words.rest).map(|bytes| Message::Data(request, bytes))
        }
        (origin, _) => Fields::parse(words.rest).and_then(|fields| match (origin, kind) {
            (Origin::Helper, "hello") => hello(&fields),
            (Origin::Helper, "foreground") => foreground(&fields).map(Message::Foreground),
            (Origin::Helper, "media") => media(&fields).map(|session| match session {
                Taken::Value(session) => Message::Media(session),
                Taken::Unread => Message::Unread(origin, kind),
            }),
            (Origin::Helper, "media-gone") => session(fields.get("id")?).map(Message::MediaGone),
            (Origin::Request(request), "ok") => {
                done(&fields).map(|done| Message::Ok(request, done))
            }
            (Origin::Request(request), "error") => {
                let failure = Failure::from_word(&line::decode(fields.get("code")?)?)?;
                Some(Message::Failed(request, failure))
            }
            (Origin::Request(request), "app") => app(&fields).map(|app| match app {
                Taken::Value(app) => Message::App(request, app),
                Taken::Unread => Message::Unread(origin, kind),
            }),
            (Origin::Request(request), "input") => input(&fields).map(|input| match input {
                Taken::Value(input) => Message::Input(request, input),
                Taken::Unread => Message::Unread(origin, kind),
            }),
            (Origin::Request(request), "image") => {
                image(&fields).map(|header| Message::Image(request, header))
            }
            // A kind of an answer said by the helper itself, or the other way round.
            _ => None,
        }),
    };
    message.ok_or(Malformed(kind))
}

/// The bytes of a `data` line: one word of Base64 for 1 to [`DATA_MAX`] bytes.
fn data(rest: &str) -> Option<Vec<u8>> {
    line::base64_decode(rest, DATA_MAX).filter(|bytes| !bytes.is_empty())
}

fn hello(fields: &Fields<'_>) -> Option<Message> {
    let protocol = number(fields.get("v")?)?;
    if protocol != PROTOCOL_VERSION {
        // Another version may write the rest of its greeting in another way.
        return Some(Message::OtherVersion(protocol));
    }
    let helper = line::decode(fields.get("helper")?)?;
    let is_version = !helper.is_empty()
        && helper.len() <= VERSION_MAX
        && helper
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'));
    let sdk = number(fields.get("sdk")?)?;
    let caps = line::decode(fields.get("caps")?)?;
    let nocaps = line::decode(fields.get("nocaps")?)?;
    let capabilities = Capabilities::parse(&caps, &nocaps)?;
    is_version.then_some(Message::Hello(HelperInfo {
        protocol,
        helper,
        sdk,
        capabilities,
    }))
}

fn done(fields: &Fields<'_>) -> Option<Done> {
    let count = optional(fields.get("count"), number)?;
    let front = ["package", "activity", "interactive"];
    let foreground = if front.into_iter().any(|key| fields.get(key).is_some()) {
        Some(foreground(fields)?)
    } else {
        None
    };
    Some(Done { count, foreground })
}

/// The app in front. A package and an activity that are not both names are none: the helper
/// writes both empty for none, and what Android says of an odd app is no reason to end it.
fn foreground(fields: &Fields<'_>) -> Option<Foreground> {
    let package = line::decode(fields.get("package")?)?;
    let activity = line::decode(fields.get("activity")?)?;
    let in_use = flag(fields.get("interactive")?)?;
    Some(Foreground {
        activity: Component::new(&package, &activity),
        in_use,
    })
}

fn app(fields: &Fields<'_>) -> Option<Taken<App>> {
    let package = line::decode(fields.get("package")?)?;
    let activity = line::decode(fields.get("activity")?)?;
    let label = text(fields.get("label")?)?;
    let banner = flag(fields.get("banner")?)?;
    Some(match Component::new(&package, &activity) {
        Some(component) => Taken::Value(App {
            component,
            label,
            banner,
        }),
        None => Taken::Unread,
    })
}

fn input(fields: &Fields<'_>) -> Option<Taken<TvInput>> {
    let id = identifier(fields.get("id")?)?;
    let type_number = android_number(fields.get("type")?)?;
    let state = android_number(fields.get("state")?)?;
    let parent = optional(fields.get("parent"), identifier)?;
    let label = text(fields.get("label")?)?;
    let custom_label = optional(fields.get("custom"), text)?.filter(|label| !label.is_empty());
    let passthrough = flag(fields.get("passthrough")?)?;
    let hidden = optional(fields.get("hidden"), flag)?;
    // The form is right from here on; what is left is what the TV calls the input.
    let Taken::Value(id) = id else {
        return Some(Taken::Unread);
    };
    let parent = match parent {
        Some(Taken::Value(parent)) => Some(parent),
        Some(Taken::Unread) => return Some(Taken::Unread),
        None => None,
    };
    Some(Taken::Value(TvInput {
        kind: input_kind(type_number, &id, parent.is_some()),
        type_number,
        state: u32::try_from(state).ok().and_then(InputState::from_number),
        label,
        custom_label,
        parent,
        passthrough,
        hidden,
        id,
    }))
}

/// What an input is, from the type Android's `TvInputInfo` gives it. A number the crate does not
/// know is [`InputKind::OtherHardware`].
fn input_kind(type_number: i32, id: &str, has_parent: bool) -> InputKind {
    // Android builds the identifier of an input of the TV's hardware as `<service>/HW<device>`.
    let hardware = id.rsplit_once("/HW").is_some_and(|(_, device)| {
        !device.is_empty() && device.bytes().all(|b| b.is_ascii_digit())
    });
    match type_number {
        // Also the type of an input that is no connector: the channels of an app.
        0 if hardware => InputKind::Tuner,
        0 => InputKind::App,
        1001 => InputKind::Composite,
        1002 => InputKind::SVideo,
        1003 => InputKind::Scart,
        1004 => InputKind::Component,
        1005 => InputKind::Vga,
        1006 => InputKind::Dvi,
        1007 if has_parent => InputKind::HdmiDevice,
        1007 => InputKind::Hdmi,
        1008 => InputKind::DisplayPort,
        _ => InputKind::OtherHardware,
    }
}

fn image(fields: &Fields<'_>) -> Option<ImageHeader> {
    let kind = ImageKind::from_word(&line::decode(fields.get("kind")?)?)?;
    let format = ImageFormat::from_word(&line::decode(fields.get("format")?)?)?;
    let width = number(fields.get("width")?)?;
    let height = number(fields.get("height")?)?;
    let (width_max, height_max) = kind.pixels_max();
    let pixels = (1..=width_max).contains(&width) && (1..=height_max).contains(&height);
    // A format that is not the one of its kind is none the helper writes.
    let pixels = pixels && format == kind.format();
    let header = ImageHeader {
        kind,
        format,
        width,
        height,
        size: image_size(fields.get("size")?)?,
        hash: ImageHash::parse(&line::decode(fields.get("hash")?)?)?,
    };
    pixels.then_some(header)
}

fn media(fields: &Fields<'_>) -> Option<Taken<MediaSession>> {
    let state = android_number(fields.get("state")?)?;
    let position = line::signed(fields.get("position")?)?;
    let updated = line::signed(fields.get("updated")?)?;
    let clock = line::unsigned(fields.get("now")?)?;
    let speed = speed(fields.get("speed")?)?;
    // The helper leaves out a duration that is not over 0.
    let duration = optional(fields.get("duration"), line::signed)?
        .and_then(|duration| u64::try_from(duration).ok())
        .filter(|&duration| duration > 0)
        .map(Duration::from_millis);
    let artwork = match (fields.get("art"), fields.get("art_size")) {
        (Some(hash), Some(size)) => Some(Artwork {
            hash: ImageHash::parse(&line::decode(hash)?)?,
            size: image_size(size)?,
        }),
        (None, None) => None,
        _ => return None,
    };
    let read = MediaSession {
        id: session(fields.get("id")?)?,
        rank: number(fields.get("rank")?)?,
        button: optional(fields.get("button"), flag)?.unwrap_or(false),
        package: String::new(),
        // A number below 0 is none of Android's: kept as one the crate does not know.
        state: PlaybackState::from_number(u32::try_from(state).unwrap_or(u32::MAX)),
        position: Position::from_millis(position, updated, speed, duration),
        clock: Duration::from_millis(clock),
        duration,
        title: optional_text(fields.get("title"))?,
        artist: optional_text(fields.get("artist"))?,
        album: optional_text(fields.get("album"))?,
        subtitle: optional_text(fields.get("subtitle"))?,
        artwork,
        // An address that is none is left out: it is the app's text.
        artwork_address: optional(fields.get("art_uri"), address)?.flatten(),
    };
    Some(match identifier(fields.get("package")?)? {
        Taken::Value(package) => Taken::Value(MediaSession { package, ..read }),
        Taken::Unread => Taken::Unread,
    })
}

/// The value of a key the line may leave out: `Some(None)` without the key, `None` for a value
/// that `read` refuses.
fn optional<T>(raw: Option<&str>, read: impl FnOnce(&str) -> Option<T>) -> Option<Option<T>> {
    match raw {
        Some(raw) => read(raw).map(Some),
        None => Some(None),
    }
}

/// A whole number of 0 to `u32::MAX`.
fn number(raw: &str) -> Option<u32> {
    u32::try_from(line::unsigned(raw)?).ok()
}

/// A number Android defines, as Java writes an `int`.
fn android_number(raw: &str) -> Option<i32> {
    i32::try_from(line::signed(raw)?).ok()
}

fn session(raw: &str) -> Option<SessionId> {
    SessionId::new(number(raw)?)
}

/// The bytes of an image: 1 to [`IMAGE_MAX`].
fn image_size(raw: &str) -> Option<usize> {
    let size = usize::try_from(line::unsigned(raw)?).ok()?;
    (1..=IMAGE_MAX).contains(&size).then_some(size)
}

fn flag(raw: &str) -> Option<bool> {
    match raw {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// A playback speed as the helper writes it: a decimal number with at most three digits after
/// its point, without an exponent, within -1000 to 1000.
fn speed(raw: &str) -> Option<f32> {
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let is_digits = |text: &str, most| {
        (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
    };
    if !is_digits(whole, 4) || fraction.is_some_and(|fraction| !is_digits(fraction, 3)) {
        return None;
    }
    raw.parse::<f32>()
        .ok()
        .filter(|speed| (-1000.0..=1000.0).contains(speed))
}

/// A value the helper passes on from the TV, read from a line whose form is right.
enum Taken<T> {
    Value(T),
    /// None the crate takes: the entry or the event of its line is left out.
    Unread,
}

/// A text of the TV: cut to [`TEXT_MAX`] characters, and a control character in it becomes a
/// space, as in the texts of the shell's queries.
fn text(raw: &str) -> Option<String> {
    let text = line::decode(raw)?;
    let cleaned = text
        .chars()
        .take(TEXT_MAX)
        .map(|c| if c.is_control() { ' ' } else { c });
    Some(cleaned.collect())
}

/// A text the line leaves out when there is none: an empty one is none as well.
fn optional_text(raw: Option<&str>) -> Option<Option<String>> {
    Some(optional(raw, text)?.filter(|text| !text.is_empty()))
}

/// An identifier of the TV: 1 to [`IDENTIFIER_MAX`] bytes without a control character. `None`
/// for a value that is not encoded as a value is.
fn identifier(raw: &str) -> Option<Taken<String>> {
    let id = line::decode(raw)?;
    let is_identifier =
        !id.is_empty() && id.len() <= IDENTIFIER_MAX && !id.contains(char::is_control);
    Some(if is_identifier {
        Taken::Value(id)
    } else {
        Taken::Unread
    })
}

/// An internet address of artwork: `http:` or `https:`, at most [`ADDRESS_MAX`] bytes, without a
/// control character. `Some(None)` for another text; `None` for a value that is not encoded as a
/// value is.
fn address(raw: &str) -> Option<Option<String>> {
    let address = line::decode(raw)?;
    let scheme = |scheme: &str| {
        address
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    let is_address = (scheme("http://") || scheme("https://"))
        && address.len() <= ADDRESS_MAX
        && !address.contains(char::is_control);
    Some(is_address.then_some(address))
}

/// A text in a debug print: only its length (design D17).
struct Length<'a>(Option<&'a str>);

impl fmt::Debug for Length<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(text) => write!(f, "{} characters", text.chars().count()),
            None => f.write_str("None"),
        }
    }
}

/// An argument of a request that the crate does not send; the text says which, for a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAllowed(pub &'static str);

/// A request to the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Asks for an answer and nothing else: the client's sign of life.
    Ping,
    /// Asks for the launcher's apps.
    Apps,
    /// Asks for an image of an app.
    Image {
        /// The package of the app.
        package: String,
        /// The activity, as [`App::component`] names it; without one, the image of the
        /// application.
        activity: Option<String>,
        /// Which image.
        kind: AppImage,
    },
    /// Asks for the TV's inputs.
    Inputs,
    /// Asks for the app in front.
    Foreground,
    /// Says what the helper pushes from now on. It answers, then writes the current state of
    /// what is watched, then every change.
    Watch {
        /// The media sessions.
        media: bool,
        /// The app in front and the use of the TV.
        foreground: bool,
    },
    /// Asks for the artwork a media line named.
    Artwork {
        /// The session of the line.
        session: SessionId,
        /// The hash of the line ([`Artwork::hash`]).
        hash: ImageHash,
    },
    /// Asks the helper to exit.
    Bye,
}

impl Request {
    /// The kind of the request, as the protocol names it.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Ping => "ping",
            Self::Apps => "apps",
            Self::Image { .. } => "image",
            Self::Inputs => "inputs",
            Self::Foreground => "foreground",
            Self::Watch { .. } => "watch",
            Self::Artwork { .. } => "artwork",
            Self::Bye => "bye",
        }
    }

    /// What the helper needs to be able to do for the request.
    #[must_use]
    pub fn capabilities(&self) -> Vec<Capability> {
        match self {
            Self::Ping | Self::Bye => Vec::new(),
            Self::Apps => vec![Capability::Apps],
            Self::Image { .. } => vec![Capability::Images],
            Self::Inputs => vec![Capability::Inputs],
            Self::Foreground => vec![Capability::Foreground],
            Self::Watch { media, foreground } => [
                media.then_some(Capability::Media),
                foreground.then_some(Capability::Foreground),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Self::Artwork { .. } => vec![Capability::Artwork],
        }
    }

    /// Checks the arguments of the request, before anything is written.
    ///
    /// # Errors
    ///
    /// [`NotAllowed`] for a package or an activity that is empty, longer than
    /// [`IDENTIFIER_MAX`] bytes, or holds white space, a control character or a `/`.
    pub fn check(&self) -> Result<(), NotAllowed> {
        let is_name = |name: &str| {
            !name.is_empty()
                && name.len() <= IDENTIFIER_MAX
                && !name
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || c == '/')
        };
        match self {
            Self::Image { package, .. } if !is_name(package) => Err(NotAllowed(
                "a package that is empty, over 255 bytes or holds a space or a '/'",
            )),
            Self::Image {
                activity: Some(activity),
                ..
            } if !is_name(activity) => Err(NotAllowed(
                "an activity that is empty, over 255 bytes or holds a space or a '/'",
            )),
            _ => Ok(()),
        }
    }

    /// The line of the request with the number `number`, with its line end.
    ///
    /// ```
    /// use adb_client::core::helper::message::{AppImage, Request};
    ///
    /// let request = Request::Image {
    ///     package: "com.example.tv".to_owned(),
    ///     activity: Some("com.example.tv.Main$Leanback".to_owned()),
    ///     kind: AppImage::Banner,
    /// };
    /// assert_eq!(
    ///     request.line(5),
    ///     "5 image package=com.example.tv activity=com.example.tv.Main%24Leanback kind=banner\n"
    /// );
    /// ```
    #[must_use]
    pub fn line(&self, number: u32) -> String {
        let mut line = format!("{number} {}", self.kind());
        let mut value = |key: &str, value: &str| {
            line.push(' ');
            line.push_str(key);
            line.push('=');
            line::encode(value, &mut line);
        };
        let flag = |on: bool| if on { "1" } else { "0" };
        match self {
            Self::Ping | Self::Apps | Self::Inputs | Self::Foreground | Self::Bye => {}
            Self::Image {
                package,
                activity,
                kind,
            } => {
                value("package", package);
                if let Some(activity) = activity {
                    value("activity", activity);
                }
                value("kind", ImageKind::from(*kind).word());
            }
            Self::Watch { media, foreground } => {
                value("media", flag(*media));
                value("foreground", flag(*foreground));
            }
            Self::Artwork { session, hash } => {
                value("id", &session.to_string());
                value("hash", &hash.to_string());
            }
        }
        line.push('\n');
        line
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const HASH: &str = "4c47cebb68883e35";

    fn hash() -> ImageHash {
        ImageHash::parse(HASH).expect("a hash")
    }

    fn component(package: &str, activity: &str) -> Component {
        Component::new(package, activity).expect("a component")
    }

    fn media_of(line: &str) -> MediaSession {
        match parse(line) {
            Ok(Message::Media(session)) => session,
            other => panic!("no media line: {other:?}"),
        }
    }

    /// The shortest `media` line, with `more` at its end.
    fn media_line(more: &str) -> String {
        format!(
            "- media id=1 rank=0 package=com.example.music state=3 position=1000 updated=5000 \
             now=6000 speed=1{more}"
        )
    }

    #[test]
    fn the_greeting_tells_the_versions_and_the_capabilities() {
        let line = "- hello v=1 helper=0.1.0 sdk=30 caps=apps,images,inputs,foreground \
                    nocaps=media:no-permission,artwork:no-api";
        let Ok(Message::Hello(info)) = parse(line) else {
            panic!("no greeting");
        };
        assert_eq!(
            (info.protocol, info.helper.as_str(), info.sdk),
            (1, "0.1.0", 30)
        );
        for capability in [
            Capability::Apps,
            Capability::Images,
            Capability::Inputs,
            Capability::Foreground,
        ] {
            assert!(info.has(capability), "{capability:?}");
            assert_eq!(info.missing(capability), None);
        }
        assert!(!info.has(Capability::Media));
        assert_eq!(info.missing(Capability::Media), Some(Missing::NoPermission));
        assert_eq!(info.missing(Capability::Artwork), Some(Missing::NoApi));
    }

    #[test]
    fn a_greeting_of_another_version_is_told_whatever_else_it_says() {
        assert_eq!(
            parse("- hello v=2 caps=apps,more"),
            Ok(Message::OtherVersion(2))
        );
        assert_eq!(parse("- hello v=0"), Ok(Message::OtherVersion(0)));
        // Not a version at all.
        for line in ["- hello", "- hello v=", "- hello v=one", "- hello v=-1"] {
            assert_eq!(parse(line), Err(Malformed("hello")), "{line}");
        }
    }

    #[test]
    fn a_greeting_names_each_capability_once() {
        let greeting = |caps: &str, nocaps: &str| {
            parse(&format!(
                "- hello v=1 helper=0.1.0 sdk=34 caps={caps} nocaps={nocaps}"
            ))
        };
        let all = "apps,images,inputs,foreground,media,artwork";
        assert!(greeting(all, "").is_ok());
        // In any order.
        assert!(
            greeting(
                "artwork,apps",
                "media:error,inputs:no-service,foreground:no-api,images:error"
            )
            .is_ok()
        );
        for (caps, nocaps) in [
            // One is not told.
            ("apps,images,inputs,foreground,media", ""),
            ("", ""),
            // One is told twice.
            ("apps,images,inputs,foreground,media,artwork,apps", ""),
            (all, "media:error"),
            (
                "apps,images,inputs,foreground",
                "media:error,artwork:error,media:error",
            ),
            // Words the crate does not know.
            ("apps,images,inputs,foreground,media,artwork,keys", ""),
            ("apps,images,inputs,foreground,media", "artwork:asleep"),
            ("apps,images,inputs,foreground,media", "artwork"),
            ("apps,images,inputs,foreground,media,", "artwork:error"),
        ] {
            assert_eq!(
                greeting(caps, nocaps),
                Err(Malformed("hello")),
                "{caps} / {nocaps}"
            );
        }
    }

    #[test]
    fn a_greeting_with_a_version_that_is_no_version_is_refused() {
        let greeting = |helper: &str| {
            parse(&format!(
                "- hello v=1 helper={helper} sdk=34 \
                 caps=apps,images,inputs,foreground,media,artwork nocaps="
            ))
        };
        assert!(greeting("1.2.3-beta.1%2Bbuild_7").is_ok());
        assert!(greeting(&"1".repeat(VERSION_MAX)).is_ok());
        for helper in [
            "",
            "0.1%200",
            "0.1%0A",
            "caf%C3%A9",
            &"1".repeat(VERSION_MAX + 1),
        ] {
            assert_eq!(greeting(helper), Err(Malformed("hello")), "{helper}");
        }
    }

    #[test]
    fn the_end_of_a_request_holds_what_its_request_asked_for() {
        assert_eq!(parse("1 ok"), Ok(Message::Ok(1, Done::default())));
        let count = |count| Done {
            count: Some(count),
            foreground: None,
        };
        assert_eq!(parse("2 ok count=0"), Ok(Message::Ok(2, count(0))));
        assert_eq!(parse("2 ok count=512"), Ok(Message::Ok(2, count(512))));
        let front = Done {
            count: None,
            foreground: Some(Foreground {
                activity: Some(component("com.example.tv", "com.example.tv.Main")),
                in_use: true,
            }),
        };
        assert_eq!(
            parse("7 ok package=com.example.tv activity=com.example.tv.Main interactive=1"),
            Ok(Message::Ok(7, front))
        );
        for line in [
            "2 ok count=",
            "2 ok count=-1",
            "2 ok count=4294967296",
            "7 ok package=com.example.tv",
            "7 ok interactive=1",
            "7 ok package=com.example.tv activity=com.example.tv.Main interactive=2",
            "- ok",
        ] {
            assert_eq!(parse(line), Err(Malformed("ok")), "{line}");
        }
    }

    #[test]
    fn the_app_in_front_is_an_activity_or_none() {
        let front = |line: &str| match parse(line) {
            Ok(Message::Foreground(foreground)) => Some(foreground),
            _ => None,
        };
        assert_eq!(
            front("- foreground package= activity= interactive=0"),
            Some(Foreground {
                activity: None,
                in_use: false,
            })
        );
        assert_eq!(
            front("- foreground package=a.b activity=a.b.C interactive=1")
                .and_then(|foreground| foreground.activity),
            Some(component("a.b", "a.b.C"))
        );
        for line in [
            "- foreground package=a.b activity=a.b.C",
            "- foreground package=a.b activity=a.b.C interactive=2",
            "- foreground package=a.b activity=%ZZ interactive=1",
            "- foreground package=a.b interactive=1",
            "1 foreground package=a.b activity=a.b.C interactive=1",
        ] {
            assert_eq!(parse(line), Err(Malformed("foreground")), "{line}");
        }
    }

    /// The helper before the review of the change wrote the package alone when Android named an
    /// activity that is no identifier; and Android may name a package no app can have.
    #[test]
    fn an_app_in_front_that_is_no_pair_of_names_is_none_and_no_fault() {
        let long = "p".repeat(IDENTIFIER_MAX + 1);
        for (package, activity) in [
            ("com.example.tv", ""),
            ("", "a.b.C"),
            ("a%20b", "a.b.C"),
            ("a.b", "a/b"),
            ("a.b", "a.b.C%0A"),
            ("a%1B.b", "a.b.C"),
            (long.as_str(), "a.b.C"),
            ("a.b", long.as_str()),
        ] {
            let told = Foreground {
                activity: None,
                in_use: true,
            };
            let event = format!("- foreground package={package} activity={activity} interactive=1");
            assert_eq!(
                parse(&event),
                Ok(Message::Foreground(told.clone())),
                "{event}"
            );
            let answer = format!("7 ok package={package} activity={activity} interactive=1");
            let done = Done {
                count: None,
                foreground: Some(told),
            };
            assert_eq!(parse(&answer), Ok(Message::Ok(7, done)), "{answer}");
        }
    }

    #[test]
    fn an_app_has_an_activity_a_name_and_whether_it_has_a_banner() {
        assert_eq!(
            parse("2 app package=a.b activity=a.b.C label=Caf%C3%A9%20Z%C3%BCrich banner=1"),
            Ok(Message::App(
                2,
                App {
                    component: component("a.b", "a.b.C"),
                    label: "Café Zürich".to_owned(),
                    banner: true,
                }
            ))
        );
        for line in [
            "2 app package=a.b activity=a.b.C label=x",
            "2 app package=a.b activity=a.b.C banner=1",
            "2 app package=a.b label=x banner=1",
            "2 app package=a.b activity=a.b.C label=x banner=yes",
            "2 app package=a.b activity=a.b.C label=a%2 banner=1",
            "2 app package=a.b activity=a.b.C label=x banner=1 banner=1",
            "2 app package=a.b  activity=a.b.C label=x banner=1",
            "- app package=a.b activity=a.b.C label=x banner=1",
            // Its form is wrong, whatever its package is.
            "2 app package=a%20b activity=a.b.C label=x",
            "2 app package= activity=a.b.C label=x banner=2",
            "2 app package=a.b activity=a/b label=%ZZ banner=1",
        ] {
            assert_eq!(parse(line), Err(Malformed("app")), "{line}");
        }
    }

    #[test]
    fn an_entry_or_an_event_with_a_name_that_cannot_be_read_is_left_out_and_no_fault() {
        let long = "x".repeat(IDENTIFIER_MAX + 1);
        let unread = |line: &str, origin: Origin, kind: &'static str| {
            assert_eq!(parse(line), Ok(Message::Unread(origin, kind)), "{line}");
        };
        for (package, activity) in [
            ("", "a.b.C"),
            ("a.b", ""),
            ("a%20b", "a.b.C"),
            ("a.b", "a.b%20C"),
            ("a/b", "a.b.C"),
            ("a.b", "a/b.C"),
            ("a%0Ab", "a.b.C"),
            ("a.b", "a.b.C%1B%5B2J"),
            ("a.b", "a.b.C%C2%85"),
            (long.as_str(), "a.b.C"),
            ("a.b", long.as_str()),
        ] {
            let line = format!("2 app package={package} activity={activity} label=x banner=1");
            unread(&line, Origin::Request(2), "app");
        }
        for (id, parent) in [
            ("", ""),
            ("a/.S/HW4%0A", ""),
            ("a/.S/%1BHW4", ""),
            ("a/.S/HW4%7F", ""),
            (long.as_str(), ""),
            ("a/.S/HDMI100004", " parent="),
            ("a/.S/HDMI100004", " parent=a/.S/HW4%0D"),
            ("a/.S/HDMI100004", &format!(" parent={long}")),
        ] {
            let line = format!("6 input id={id} type=1007 state=0 label=x{parent} passthrough=1");
            unread(&line, Origin::Request(6), "input");
        }
        // An identifier of an input may hold a space and a `/`: only a name of a class may not.
        assert!(matches!(
            parse("6 input id=a%20b/.S/HW4 type=1007 state=0 label=x passthrough=1"),
            Ok(Message::Input(6, input)) if input.id == "a b/.S/HW4"
        ));
        for package in ["", "a.b%0A", "a%1B.b", "a.b%00", long.as_str()] {
            let line = format!(
                "- media id=1 rank=0 package={package} state=3 position=0 updated=0 now=1 speed=1"
            );
            unread(&line, Origin::Helper, "media");
        }
        assert_eq!(Message::Unread(Origin::Helper, "media").kind(), "media");
        assert_eq!(
            format!("{:?}", Message::Unread(Origin::Request(2), "app")),
            "Unread(Request(2), app)"
        );
    }

    #[test]
    fn a_control_character_in_a_text_becomes_a_space() {
        let Ok(Message::App(_, app)) = parse(
            "2 app package=a.b activity=a.b.C label=Two%0ALines%1B%5B2J%09tab%7F%C2%9Bend banner=0",
        ) else {
            panic!("no app");
        };
        assert_eq!(app.label, "Two Lines [2J tab  end");
        let Ok(Message::Input(_, input)) = parse(
            "6 input id=a/.S/HW4 type=1007 state=0 label=HDMI%0D%0A1 custom=My%00Box passthrough=1",
        ) else {
            panic!("no input");
        };
        assert_eq!(input.label, "HDMI  1");
        assert_eq!(input.custom_label.as_deref(), Some("My Box"));
        let session = media_of(&media_line(
            " title=A%1B%5D0%3Bx%07 artist=B%0A album=%0B subtitle=%E2%80%A8D",
        ));
        assert_eq!(session.title.as_deref(), Some("A ]0;x "));
        assert_eq!(session.artist.as_deref(), Some("B "));
        assert_eq!(session.album.as_deref(), Some(" "));
        // A line separator is no control character: it stays, as in the texts of the shell.
        assert_eq!(session.subtitle.as_deref(), Some("\u{2028}D"));
    }

    #[test]
    fn a_text_over_its_bound_is_cut() {
        let long = "%C3%A9".repeat(TEXT_MAX + 5);
        let line = format!("2 app package=a.b activity=a.b.C label={long} banner=0");
        let Ok(Message::App(_, app)) = parse(&line) else {
            panic!("no app");
        };
        assert_eq!(app.label, "é".repeat(TEXT_MAX));
        let session = media_of(&media_line(&format!(" title={long} artist=x")));
        assert_eq!(session.title, Some("é".repeat(TEXT_MAX)));
        assert_eq!(session.artist.as_deref(), Some("x"));
    }

    #[test]
    fn the_kind_of_an_input_follows_from_its_type() {
        let kind = |type_number: i32, id: &str, parent: bool| {
            let parent = if parent { " parent=a/.S/HW4" } else { "" };
            let line =
                format!("6 input id={id} type={type_number} state=0 label=x{parent} passthrough=1");
            match parse(&line) {
                Ok(Message::Input(6, input)) => {
                    assert_eq!(input.type_number, type_number);
                    input.kind
                }
                other => panic!("no input: {other:?}"),
            }
        };
        for (type_number, expected) in [
            (1000, InputKind::OtherHardware),
            (1001, InputKind::Composite),
            (1002, InputKind::SVideo),
            (1003, InputKind::Scart),
            (1004, InputKind::Component),
            (1005, InputKind::Vga),
            (1006, InputKind::Dvi),
            (1007, InputKind::Hdmi),
            (1008, InputKind::DisplayPort),
            (1009, InputKind::OtherHardware),
            (-1, InputKind::OtherHardware),
            (i32::MAX, InputKind::OtherHardware),
        ] {
            assert_eq!(
                kind(type_number, "a/.S/HW4", false),
                expected,
                "{type_number}"
            );
        }
        assert_eq!(kind(0, "a/.Tuner/HW0", false), InputKind::Tuner);
        assert_eq!(kind(0, "a/.Tuner/HW12", false), InputKind::Tuner);
        // The channels of an app are of the type tuner too.
        assert_eq!(kind(0, "a/.ChannelService", false), InputKind::App);
        assert_eq!(kind(0, "a/.ChannelService/HW", false), InputKind::App);
        assert_eq!(kind(0, "a/.ChannelService/HWx", false), InputKind::App);
        assert_eq!(kind(1007, "a/.S/HDMI100004", true), InputKind::HdmiDevice);
    }

    #[test]
    fn an_input_tells_what_the_tv_lets_the_helper_read() {
        let input = |more: &str| match parse(&format!(
            "6 input id=a/.S/HW4 type=1007 state=1 label=HDMI%201{more}"
        )) {
            Ok(Message::Input(_, input)) => Some(input),
            _ => None,
        };
        let plain = input(" passthrough=1").expect("an input");
        assert_eq!(plain.state, Some(InputState::Standby));
        assert_eq!(plain.label, "HDMI 1");
        assert_eq!(
            (plain.custom_label, plain.parent, plain.hidden),
            (None, None, None)
        );
        assert!(plain.passthrough);
        let full =
            input(" custom=Console parent=a/.S/HW1 passthrough=0 hidden=1").expect("an input");
        assert_eq!(full.custom_label.as_deref(), Some("Console"));
        assert_eq!(full.parent.as_deref(), Some("a/.S/HW1"));
        assert_eq!(full.hidden, Some(true));
        assert!(!full.passthrough);
        // An empty label of the user is none.
        assert_eq!(
            input(" custom= passthrough=1")
                .expect("an input")
                .custom_label,
            None
        );
        for more in [
            "",
            " passthrough=2",
            " passthrough=1 hidden=",
            " passthrough=1 parent=%",
            " passthrough=1 custom=%",
        ] {
            let line = format!("6 input id=a/.S/HW4 type=1007 state=1 label=HDMI%201{more}");
            assert_eq!(parse(&line), Err(Malformed("input")), "{more}");
        }
        // A state Android may add is kept as unknown.
        let line = "6 input id=a/.S/HW4 type=1007 state=7 label=x passthrough=1";
        assert!(matches!(parse(line), Ok(Message::Input(_, input)) if input.state.is_none()));
        for line in [
            "6 input type=1007 state=0 label=x passthrough=1",
            "6 input id= type=hdmi state=0 label=x passthrough=1",
            "6 input id=a type=hdmi state=0 label=x passthrough=1",
            "6 input id=a type=2147483648 state=0 label=x passthrough=1",
            "6 input id=a type=1007 state= label=x passthrough=1",
            "6 input id=a type=1007 state=0 passthrough=1",
        ] {
            assert_eq!(parse(line), Err(Malformed("input")), "{line}");
        }
    }

    #[test]
    fn an_image_is_announced_within_its_bounds() {
        let header = |kind: &str, format: &str, width: u32, height: u32, size: usize| {
            parse(&format!(
                "3 image kind={kind} format={format} width={width} height={height} size={size} \
                 hash={HASH}"
            ))
        };
        assert_eq!(
            header("banner", "png", 320, 180, IMAGE_MAX),
            Ok(Message::Image(
                3,
                ImageHeader {
                    kind: ImageKind::Banner,
                    format: ImageFormat::Png,
                    width: 320,
                    height: 180,
                    size: IMAGE_MAX,
                    hash: hash(),
                }
            ))
        );
        assert!(header("icon", "png", 192, 192, 1).is_ok());
        assert!(header("artwork", "jpeg", 480, 480, 70_000).is_ok());
        assert!(header("artwork", "jpeg", 1, 1, 70_000).is_ok());
        for (kind, format, width, height, size) in [
            ("banner", "png", 320, 180, IMAGE_MAX + 1),
            ("banner", "png", 320, 180, 0),
            ("banner", "png", 321, 180, 100),
            ("banner", "png", 320, 181, 100),
            ("banner", "png", 0, 180, 100),
            ("icon", "png", 193, 192, 100),
            ("icon", "png", 192, 0, 100),
            ("artwork", "jpeg", 481, 480, 100),
            ("artwork", "jpeg", 480, 4000, 100),
            ("poster", "png", 100, 100, 100),
            ("banner", "gif", 100, 100, 100),
            // Review finding M11: a format that is not the one of its kind.
            ("banner", "jpeg", 100, 100, 100),
            ("icon", "jpeg", 100, 100, 100),
            ("artwork", "png", 100, 100, 100),
        ] {
            assert_eq!(
                header(kind, format, width, height, size),
                Err(Malformed("image")),
                "{kind} {format} {width}x{height} {size}"
            );
        }
        for line in [
            "3 image kind=banner format=png width=1 height=1 size=1",
            "3 image kind=banner format=png width=1 height=1 size=1 hash=4c47",
            "3 image kind=banner format=png width=1 height=1 size=1 hash=4c47cebb68883e3g",
            "3 image kind=banner format=png width=1 height=1 size=1 hash=4c47cebb68883e350",
            "- image kind=banner format=png width=1 height=1 size=1 hash=4c47cebb68883e35",
        ] {
            assert_eq!(parse(line), Err(Malformed("image")), "{line}");
        }
    }

    #[test]
    fn a_data_line_holds_some_bytes_of_an_image() {
        assert_eq!(parse("3 data AQID"), Ok(Message::Data(3, vec![1, 2, 3])));
        assert_eq!(parse("3 data //4="), Ok(Message::Data(3, vec![0xff, 0xfe])));
        let most = "QUFB".repeat(DATA_MAX / 3);
        assert!(
            matches!(parse(&format!("3 data {most}")), Ok(Message::Data(3, bytes)) if bytes.len() == DATA_MAX)
        );
        for line in [
            "3 data".to_owned(),
            "3 data AQI".to_owned(),
            "3 data AQID AQID".to_owned(),
            "3 data bytes=AQID".to_owned(),
            "- data AQID".to_owned(),
            format!("3 data {most}QUFB"),
        ] {
            assert_eq!(parse(&line), Err(Malformed("data")), "{} bytes", line.len());
        }
    }

    #[test]
    fn a_failed_request_tells_its_code() {
        for (word, failure) in [
            ("unknown", Failure::Unknown),
            ("bad-request", Failure::BadRequest),
            ("unsupported", Failure::Unsupported),
            ("not-found", Failure::NotFound),
            ("too-large", Failure::TooLarge),
            ("gone", Failure::Gone),
            ("failed", Failure::Failed),
        ] {
            assert_eq!(
                parse(&format!("9 error code={word}")),
                Ok(Message::Failed(9, failure))
            );
            assert_eq!(failure.word(), word);
        }
        for line in [
            "9 error",
            "9 error code=",
            "9 error code=busy",
            "- error code=gone",
        ] {
            assert_eq!(parse(line), Err(Malformed("error")), "{line}");
        }
    }

    #[test]
    fn a_media_line_is_the_state_of_a_session() {
        let session = media_of(
            "- media id=2 rank=0 button=1 package=com.example.video state=3 position=754321 \
             updated=86400123 now=86400456 speed=1 duration=5400000 title=The%20Example \
             artist=Zo%C3%AB album=Hits subtitle=Episode%203 art=4c47cebb68883e35 art_size=6149 \
             art_uri=https://images.example.com/c.jpg%3Fv%3D2",
        );
        assert_eq!(session.id, SessionId::new(2).expect("an id"));
        assert_eq!((session.rank, session.button), (0, true));
        assert_eq!(session.package, "com.example.video");
        assert_eq!(session.state, PlaybackState::Playing);
        let position = session.position.expect("a position");
        assert_eq!(position.as_set(), Duration::from_millis(754_321));
        assert_eq!(position.updated(), Some(Duration::from_millis(86_400_123)));
        assert_eq!(session.clock, Duration::from_millis(86_400_456));
        // 333 ms passed between the app's update and the line.
        assert_eq!(session.position_now(), Some(Duration::from_millis(754_654)));
        assert_eq!(session.duration, Some(Duration::from_secs(5400)));
        assert_eq!(session.title.as_deref(), Some("The Example"));
        assert_eq!(session.artist.as_deref(), Some("Zoë"));
        assert_eq!(session.album.as_deref(), Some("Hits"));
        assert_eq!(session.subtitle.as_deref(), Some("Episode 3"));
        assert_eq!(
            session.artwork,
            Some(Artwork {
                hash: hash(),
                size: 6149,
            })
        );
        assert_eq!(
            session.artwork_address.as_deref(),
            Some("https://images.example.com/c.jpg?v=2")
        );
    }

    #[test]
    fn a_media_line_without_what_an_app_may_leave_out() {
        let session = media_of(
            "- media id=1 rank=1 package=com.example.music state=0 position=-1 updated=0 \
             now=86400000 speed=0",
        );
        assert_eq!(session.state, PlaybackState::Idle);
        assert!(!session.button);
        assert_eq!(session.position, None);
        assert_eq!(session.position_now(), None);
        assert_eq!(session.duration, None);
        assert_eq!(
            (
                &session.title,
                &session.artist,
                &session.album,
                &session.subtitle
            ),
            (&None, &None, &None, &None)
        );
        assert_eq!((session.artwork, &session.artwork_address), (None, &None));
        // An empty text is none.
        assert_eq!(media_of(&media_line(" title=")).title, None);
        assert_eq!(media_of(&media_line(" duration=0")).duration, None);
        assert_eq!(media_of(&media_line(" duration=-1")).duration, None);
    }

    #[test]
    fn the_position_rule_holds_for_a_media_line() {
        let position = |position: i64, duration: &str| {
            media_of(&format!(
                "- media id=1 rank=0 package=a.b state=3 position={position} updated=5000 \
                 now=6000 speed=1{duration}"
            ))
            .position
        };
        assert!(position(0, "").is_some());
        assert!(position(86_400_000, "").is_some());
        // Negative, over 24 hours (a live app's time of day), and beyond the duration.
        assert_eq!(position(-1, ""), None);
        assert_eq!(position(86_400_001, ""), None);
        assert_eq!(position(1_797_840_000_000, ""), None);
        assert!(position(60_000, " duration=60000").is_some());
        assert_eq!(position(60_001, " duration=60000"), None);
        // Paused: the position stays where the app set it.
        let paused = media_of(
            "- media id=1 rank=0 package=a.b state=2 position=1000 updated=5000 now=9000 speed=1",
        );
        assert_eq!(paused.position_now(), Some(Duration::from_millis(1000)));
        let rewinding = media_of(
            "- media id=1 rank=0 package=a.b state=5 position=9000 updated=5000 now=6000 speed=-2",
        );
        assert_eq!(rewinding.position_now(), Some(Duration::from_millis(7000)));
    }

    #[test]
    fn a_playback_state_android_does_not_define_is_kept() {
        let state = |state: i64| {
            media_of(&format!(
                "- media id=1 rank=0 package=a.b state={state} position=0 updated=0 now=1 speed=0"
            ))
            .state
        };
        assert_eq!(state(11), PlaybackState::SkippingToQueueItem);
        assert_eq!(state(12), PlaybackState::Other(12));
        assert_eq!(state(-7), PlaybackState::Other(u32::MAX));
        assert_eq!(
            state(i64::from(i32::MAX)),
            PlaybackState::Other(i32::MAX as u32)
        );
    }

    #[test]
    fn a_speed_is_a_decimal_number_within_its_bounds() {
        for (raw, expected) in [
            ("0", 0.0),
            ("1", 1.0),
            ("1.5", 1.5),
            ("-2", -2.0),
            ("0.125", 0.125),
            ("-999.999", -999.999),
            ("1000", 1000.0),
            ("-1000", -1000.0),
            ("-0", 0.0),
        ] {
            assert_eq!(speed(raw), Some(expected), "{raw}");
        }
        for raw in [
            "", "-", ".", "1.", ".5", "1.2345", "1e3", "inf", "NaN", "+1", "1000.001", "-1000.1",
            "1001", "10000", "1,5", "0x1", " 1", "--1",
        ] {
            assert_eq!(speed(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn a_media_line_that_is_not_as_the_protocol_says_is_refused() {
        for more in [
            " art=4c47cebb68883e35",
            " art_size=100",
            " art=4c47cebb68883e35 art_size=0",
            " art=4c47cebb68883e35 art_size=131073",
            " art=4c47 art_size=100",
            " button=2",
            " duration=long",
            " title=%ZZ",
            " art_uri=%ZZ",
        ] {
            assert_eq!(parse(&media_line(more)), Err(Malformed("media")), "{more}");
        }
        // An address that is none is the app's text: the session is told without it.
        let long = format!(" art_uri=https://example.com/{}", "a".repeat(ADDRESS_MAX));
        for more in [
            " art_uri=content://media/1",
            " art_uri=file:///sdcard/a.jpg",
            " art_uri=javascript:alert%281%29",
            " art_uri=",
            " art_uri=http:/x",
            " art_uri=https://example.com/a%0A.jpg",
            " art_uri=https://example.com/%1B%5B2J",
            long.as_str(),
        ] {
            let session = media_of(&media_line(&format!(" title=T{more}")));
            assert_eq!(session.artwork_address, None, "{more}");
            assert_eq!(session.title.as_deref(), Some("T"), "{more}");
        }
        let longest = format!(" art_uri=HTTPS://{}", "a".repeat(ADDRESS_MAX - 8));
        assert_eq!(
            media_of(&media_line(&longest))
                .artwork_address
                .map(|address| address.len()),
            Some(ADDRESS_MAX)
        );
        for line in [
            "- media rank=0 package=a.b state=3 position=0 updated=0 now=1 speed=1",
            "- media id=2147483648 rank=0 package=a.b state=3 position=0 updated=0 now=1 speed=1",
            "- media id=1 package=a.b state=3 position=0 updated=0 now=1 speed=1",
            "- media id=1 rank=0 state=3 position=0 updated=0 now=1 speed=1",
            "- media id=1 rank=0 package=%ZZ state=3 position=0 updated=0 now=1 speed=1",
            "- media id=1 rank=0 package= state=3 position=0 updated=0 now=1 speed=fast",
            "- media id=1 rank=0 package=a.b position=0 updated=0 now=1 speed=1",
            "- media id=1 rank=0 package=a.b state=3 updated=0 now=1 speed=1",
            "- media id=1 rank=0 package=a.b state=3 position=0 now=1 speed=1",
            "- media id=1 rank=0 package=a.b state=3 position=0 updated=0 speed=1",
            "- media id=1 rank=0 package=a.b state=3 position=0 updated=0 now=-1 speed=1",
            "- media id=1 rank=0 package=a.b state=3 position=0 updated=0 now=1",
            "- media id=1 rank=0 package=a.b state=3 position=0 updated=0 now=1 speed=fast",
            "- media id=1 rank=0 package=a.b state=3 position=1.5 updated=0 now=1 speed=1",
            "4 media id=1 rank=0 package=a.b state=3 position=0 updated=0 now=1 speed=1",
        ] {
            assert_eq!(parse(line), Err(Malformed("media")), "{line}");
        }
        for line in [
            "- media-gone",
            "- media-gone id=",
            "- media-gone id=x",
            "3 media-gone id=1",
        ] {
            assert_eq!(parse(line), Err(Malformed("media-gone")), "{line}");
        }
    }

    #[test]
    fn a_line_that_is_none_of_the_protocol_is_refused() {
        for line in [
            "", "hello", "ok", "1", "-", " 1 ok", "1  ok", "0 ok", "x ok", "1 OK",
        ] {
            assert_eq!(
                parse(line),
                Err(Malformed("no line of the protocol")),
                "{line:?}"
            );
        }
        for line in [
            "1 pong",
            "- volume level=3",
            "1 apps",
            "- bye",
            "2 media-gon id=1",
        ] {
            assert_eq!(
                parse(line),
                Err(Malformed("a line of an unknown kind")),
                "{line:?}"
            );
        }
    }

    #[test]
    fn a_key_the_crate_does_not_know_is_skipped() {
        assert_eq!(
            parse("2 ok count=2 later=x%20y"),
            Ok(Message::Ok(
                2,
                Done {
                    count: Some(2),
                    foreground: None,
                }
            ))
        );
        // Its value is never read.
        assert!(parse("- media-gone id=3 reason=%ZZ").is_ok());
        assert!(parse(&media_line(" queue=4 rating=%")).is_ok());
    }

    #[test]
    fn a_hash_is_16_hexadecimal_digits() {
        assert_eq!(hash().to_string(), HASH);
        assert_eq!(
            ImageHash::parse("4C47CEBB68883E35").map(|hash| hash.to_string()),
            Some(HASH.to_owned())
        );
        assert_eq!(format!("{:?}", hash()), "ImageHash(4c47cebb68883e35)");
        assert_eq!(
            hash().as_bytes(),
            &[0x4c, 0x47, 0xce, 0xbb, 0x68, 0x88, 0x3e, 0x35]
        );
        for text in [
            "",
            "4c47cebb68883e3",
            "4c47cebb68883e350",
            "4c47cebb68883e3x",
            "4c47cebb 8883e35",
        ] {
            assert_eq!(ImageHash::parse(text), None, "{text:?}");
        }
        // The SHA-256 of nothing and of "abc" start with these bytes (FIPS 180-4).
        assert_eq!(ImageHash::of(b"").to_string(), "e3b0c44298fc1c14");
        assert_eq!(ImageHash::of(b"abc").to_string(), "ba7816bf8f01cfea");
    }

    #[test]
    fn every_request_is_written_as_the_protocol_says() {
        let image = |package: &str, activity: Option<&str>, kind| Request::Image {
            package: package.to_owned(),
            activity: activity.map(str::to_owned),
            kind,
        };
        let session = SessionId::new(2).expect("an id");
        for (request, number, line) in [
            (Request::Ping, 1, "1 ping"),
            (Request::Ping, u32::MAX, "4294967295 ping"),
            (Request::Apps, 2, "2 apps"),
            (
                image("a.b", Some("a.b.Main$Tv"), AppImage::Banner),
                3,
                "3 image package=a.b activity=a.b.Main%24Tv kind=banner",
            ),
            (
                image("a.b", None, AppImage::Icon),
                4,
                "4 image package=a.b kind=icon",
            ),
            (Request::Inputs, 6, "6 inputs"),
            (Request::Foreground, 7, "7 foreground"),
            (
                Request::Watch {
                    media: true,
                    foreground: false,
                },
                8,
                "8 watch media=1 foreground=0",
            ),
            (
                Request::Artwork {
                    session,
                    hash: hash(),
                },
                12,
                "12 artwork id=2 hash=4c47cebb68883e35",
            ),
            (Request::Bye, 13, "13 bye"),
        ] {
            assert_eq!(request.line(number), format!("{line}\n"));
            assert_eq!(request.check(), Ok(()));
            assert!(line.contains(request.kind()));
        }
    }

    #[test]
    fn a_request_names_the_capabilities_it_needs() {
        let watch = |media, foreground| Request::Watch { media, foreground }.capabilities();
        assert_eq!(
            watch(true, true),
            [Capability::Media, Capability::Foreground]
        );
        assert_eq!(watch(true, false), [Capability::Media]);
        assert_eq!(watch(false, true), [Capability::Foreground]);
        assert!(watch(false, false).is_empty());
        assert!(Request::Ping.capabilities().is_empty());
        assert!(Request::Bye.capabilities().is_empty());
        assert_eq!(Request::Apps.capabilities(), [Capability::Apps]);
        assert_eq!(Request::Inputs.capabilities(), [Capability::Inputs]);
        assert_eq!(Request::Foreground.capabilities(), [Capability::Foreground]);
    }

    #[test]
    fn a_package_or_an_activity_that_is_no_name_is_not_sent() {
        let check = |package: &str, activity: Option<&str>| {
            Request::Image {
                package: package.to_owned(),
                activity: activity.map(str::to_owned),
                kind: AppImage::Icon,
            }
            .check()
        };
        let longest = "a".repeat(IDENTIFIER_MAX);
        assert_eq!(check(&longest, Some(&longest)), Ok(()));
        let longer = "a".repeat(IDENTIFIER_MAX + 1);
        for package in ["", "a b", "a/b", "a\nb", &longer] {
            assert!(check(package, None).is_err(), "{package:?}");
            assert!(check("a.b", Some(package)).is_err(), "{package:?}");
        }
    }

    #[test]
    fn the_debug_output_shows_no_text_and_no_bytes() {
        let secret = "qx7secret";
        let lines = [
            format!("2 app package=a.b activity=a.b.C label={secret} banner=1"),
            format!(
                "6 input id=a/.S/HW4 type=1007 state=0 label={secret} custom={secret} \
                 passthrough=1"
            ),
            media_line(&format!(
                " title={secret} artist={secret} album={secret} subtitle={secret} \
                 art_uri=https://example.com/{secret}"
            )),
            // The Base64 of the text, and bytes whose numbers a debug print would show.
            "3 data cXg3c2VjcmV0".to_owned(),
        ];
        for line in lines {
            let message = parse(&line).expect("a line");
            let text = format!("{message:?}");
            assert!(!text.contains(secret), "{text}");
            assert!(!text.contains("113, 120"), "{text}");
        }
        let image = Image {
            kind: ImageKind::Banner,
            format: ImageFormat::Png,
            width: 1,
            height: 1,
            hash: hash(),
            bytes: Bytes::from_static(b"qx7secret"),
        };
        let text = format!("{image:?}");
        assert!(!text.contains("113") && text.contains("bytes: 9"), "{text}");
        let text = format!(
            "{:?}",
            parse("2 app package=a.b activity=a.b.C label=Caf%C3%A9 banner=1")
        );
        assert!(text.contains("label: 4 characters"), "{text}");
    }

    /// What a value read from a line must hold, whatever the line.
    fn check_bounds(message: &Message) {
        let is_text =
            |text: &str| text.chars().count() <= TEXT_MAX && !text.contains(char::is_control);
        let is_optional_text = |text: &Option<String>| {
            text.as_deref()
                .is_none_or(|text| is_text(text) && !text.is_empty())
        };
        let is_identifier = |id: &str| {
            !id.is_empty() && id.len() <= IDENTIFIER_MAX && !id.contains(char::is_control)
        };
        let is_component = |component: &Component| {
            is_identifier(component.package()) && is_identifier(component.activity())
        };
        let is_front =
            |foreground: &Foreground| foreground.activity.as_ref().is_none_or(is_component);
        match message {
            Message::Hello(info) => {
                assert_eq!(info.protocol, PROTOCOL_VERSION);
                assert!(!info.helper.is_empty() && info.helper.len() <= VERSION_MAX);
            }
            Message::OtherVersion(version) => assert_ne!(*version, PROTOCOL_VERSION),
            Message::Ok(request, done) => {
                assert!(*request >= 1);
                assert!(done.foreground.as_ref().is_none_or(is_front));
            }
            Message::Failed(request, _) => assert!(*request >= 1),
            Message::App(_, app) => {
                assert!(is_component(&app.component) && is_text(&app.label));
            }
            Message::Input(_, input) => {
                assert!(is_identifier(&input.id) && is_text(&input.label));
                assert!(is_optional_text(&input.custom_label));
                assert!(input.parent.as_deref().is_none_or(is_identifier));
            }
            Message::Image(_, header) => {
                assert!((1..=IMAGE_MAX).contains(&header.size));
                let (width, height) = header.kind.pixels_max();
                assert!((1..=width).contains(&header.width));
                assert!((1..=height).contains(&header.height));
            }
            Message::Data(_, bytes) => assert!((1..=DATA_MAX).contains(&bytes.len())),
            Message::Foreground(foreground) => assert!(is_front(foreground)),
            Message::Media(session) => {
                assert!(session.id.number() <= SESSION_MAX);
                assert!(is_identifier(&session.package));
                for text in [
                    &session.title,
                    &session.artist,
                    &session.album,
                    &session.subtitle,
                ] {
                    assert!(is_optional_text(text));
                }
                let day = crate::core::model::POSITION_MAX;
                assert!(
                    session
                        .position
                        .is_none_or(|position| position.as_set() <= day)
                );
                assert!(
                    session
                        .position_now()
                        .is_none_or(|position| position <= day)
                );
                assert!(session.duration.is_none_or(|duration| !duration.is_zero()));
                assert!(
                    session
                        .artwork
                        .is_none_or(|artwork| (1..=IMAGE_MAX).contains(&artwork.size))
                );
                assert!(
                    session
                        .artwork_address
                        .as_deref()
                        .is_none_or(|address| address.len() <= ADDRESS_MAX
                            && !address.contains(char::is_control))
                );
            }
            Message::MediaGone(session) => assert!(session.number() <= SESSION_MAX),
            Message::Unread(_, kind) => assert!(["app", "input", "media"].contains(kind)),
        }
    }

    /// Pieces of lines, so that random lines get past the first words.
    const PIECES: [&str; 64] = [
        " label=Two%0ALines%1B%5B2J",
        " package=com.example%0A.tv",
        " activity=com.example.tv%20Main",
        " id=com.example/.S%1B/HW4",
        " title=%07%C2%9B",
        " art_uri=https://images.example.com/%0A.png",
        "- ",
        "1 ",
        "4294967295 ",
        "hello",
        "ok",
        "error",
        "app",
        "input",
        "image",
        "data",
        "foreground",
        "media",
        "media-gone",
        " ",
        " v=1",
        " v=2",
        " helper=0.1.0",
        " sdk=34",
        " caps=apps,images,inputs,foreground,media,artwork",
        " caps=apps",
        " nocaps=",
        " nocaps=media:no-permission",
        " count=7",
        " code=gone",
        " package=com.example.tv",
        " package=",
        " activity=com.example.tv.Main",
        " activity=",
        " interactive=1",
        " label=Caf%C3%A9%20Z%C3%BCrich",
        " label=",
        " banner=1",
        " id=com.example/.S/HW4",
        " id=3",
        " type=1007",
        " state=3",
        " custom=x",
        " parent=a/b/HW1",
        " passthrough=1",
        " hidden=0",
        " kind=banner",
        " kind=artwork",
        " format=png",
        " width=320",
        " height=180",
        " size=72",
        " hash=39bea3436a9c4429",
        " AQID",
        " rank=0",
        " button=1",
        " position=754321",
        " updated=86400123",
        " now=86400456",
        " speed=1.5",
        " duration=5400000",
        " title=The%20Example",
        " art=4c47cebb68883e35 art_size=6149",
        " art_uri=https://images.example.com/a.png",
    ];

    fn line_of_pieces() -> impl Strategy<Value = String> {
        let piece = prop_oneof![
            8 => prop::sample::select(&PIECES[..]).prop_map(str::to_owned),
            1 => any::<i64>().prop_map(|n| format!(" position={n}")),
            1 => any::<i64>().prop_map(|n| format!(" state={n}")),
            1 => any::<f32>().prop_map(|n| format!(" speed={n}")),
            1 => "[ -~]{0,12}",
            1 => "%[0-9A-Fa-f]{2}",
            1 => " title=(%F0%9F%8E%B5){150,250}",
            // Control characters in what the TV says.
            1 => "( label| custom| title| artist| package| activity| id| parent| art_uri)=\
                  (https://)?[a-z./]{0,6}(%[01][0-9A-F]|%7F|%C2%8[0-9A-F]|%20){1,3}[a-z]{0,3}",
        ];
        prop::collection::vec(piece, 0..24).prop_map(|pieces| pieces.concat())
    }

    proptest! {
        #[test]
        fn no_text_breaks_the_reader_of_a_line_or_its_bounds(line in any::<String>()) {
            if let Ok(message) = parse(&line) {
                check_bounds(&message);
            }
        }

        #[test]
        fn no_printable_line_breaks_the_reader_or_its_bounds(line in "[ -~]{0,300}") {
            if let Ok(message) = parse(&line) {
                check_bounds(&message);
            }
        }

        #[test]
        fn no_mix_of_known_words_breaks_the_reader_or_its_bounds(line in line_of_pieces()) {
            if let Ok(message) = parse(&line) {
                check_bounds(&message);
                // The kind it tells is the second word of the line.
                prop_assert_eq!(line.split(' ').nth(1), Some(message.kind()));
            }
        }

        /// Whatever Android or an app says in a value: the line is none that ends the helper,
        /// and nothing with a control character is handed on.
        #[test]
        fn no_value_of_the_tv_is_a_fault_or_keeps_a_control_character(
            value in prop::collection::vec(any::<char>(), 0..300),
        ) {
            let value: String = value.into_iter().collect();
            let mut encoded = String::new();
            line::encode(&value, &mut encoded);
            let lines = [
                format!("2 app package=a.b activity=a.b.C label={encoded} banner=1"),
                format!("2 app package={encoded} activity=a.b.C label=x banner=1"),
                format!("2 app package=a.b activity={encoded} label=x banner=1"),
                format!(
                    "6 input id={encoded} type=0 state=0 label={encoded} custom={encoded} \
                     parent={encoded} passthrough=1"
                ),
                format!("6 input id=a/.S/HW1 type=0 state=0 label=x parent={encoded} passthrough=1"),
                format!("- foreground package={encoded} activity={encoded} interactive=1"),
                format!("7 ok package=a.b activity={encoded} interactive=0"),
                media_line(&format!(
                    " title={encoded} artist={encoded} album={encoded} subtitle={encoded} \
                     art_uri={encoded}"
                )),
                media_line(&format!(" art_uri=https://example.com/{encoded}")),
                media_line("").replace("com.example.music", &encoded),
            ];
            for line in lines {
                let message = parse(&line);
                prop_assert!(message.is_ok(), "{:?}", message);
                if let Ok(message) = message {
                    check_bounds(&message);
                }
            }
            // A text is what the TV said, but for its control characters and its length.
            let label: String = value
                .chars()
                .take(TEXT_MAX)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let line = format!("2 app package=a.b activity=a.b.C label={encoded} banner=1");
            prop_assert!(matches!(parse(&line), Ok(Message::App(_, app)) if app.label == label));
        }

        #[test]
        fn no_argument_makes_a_request_more_than_one_line(
            package in any::<String>(),
            activity in any::<Option<String>>(),
            number in 1..=u32::MAX,
        ) {
            let request = Request::Image { package, activity, kind: AppImage::Banner };
            let line = request.line(number);
            prop_assert!(line.ends_with('\n'));
            let line = &line[..line.len() - 1];
            prop_assert!(line.bytes().all(|b| matches!(b, b' '..=b'~')));
            let words = line::words(line).expect("a line");
            prop_assert_eq!(words.origin, Origin::Request(number));
            prop_assert!(Fields::parse(words.rest).is_some());
            // What the crate sends fits a line of the helper with room to spare.
            if request.check().is_ok() {
                prop_assert!(line.len() < 2048);
            }
        }
    }
}

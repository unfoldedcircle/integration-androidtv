//! What the SHIELD reports, in the crate's own types: the services it offers, the access level,
//! host information, apps and launch results, and the events of a connection.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;
use std::time::Duration;

use crate::PairingFailure;
use crate::proto::shield;

/// A set of services, as the capability bits of the greeting and the access level.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Services(i32);

impl Services {
    /// Media sessions. Not running on the SHIELDs known so far; named for reports only.
    pub const MEDIA: Self = Self(32);
    /// Host information (service 11).
    pub const HOST_INFO: Self = Self(64);
    /// Announcements of long messages: the SHIELD announces its messages above 2048 bytes only
    /// to a client that names this bit.
    pub const FRAMING: Self = Self(128);
    /// Reports of expired and replaced pairing codes.
    pub const CODE_EXPIRY: Self = Self(512);
    /// Round-trip messages.
    pub const ROUND_TRIP: Self = Self(1024);
    /// Installed apps (service 1009): the list, launch and reports.
    pub const APPS: Self = Self(8192);
    /// What the client announces in its greeting (design D2). Not text input, so the client
    /// never becomes the SHIELD's keyboard (design D14).
    pub const CLIENT: Self = Self(
        Self::HOST_INFO.0
            | Self::FRAMING.0
            | Self::CODE_EXPIRY.0
            | Self::ROUND_TRIP.0
            | Self::APPS.0,
    );

    const NAMES: [(Self, &'static str); 6] = [
        (Self::MEDIA, "media"),
        (Self::HOST_INFO, "host_info"),
        (Self::FRAMING, "framing"),
        (Self::CODE_EXPIRY, "code_expiry"),
        (Self::ROUND_TRIP, "round_trip"),
        (Self::APPS, "apps"),
    ];

    /// No service.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// The set the raw bits stand for, unknown bits included.
    #[must_use]
    pub const fn from_bits(bits: i32) -> Self {
        Self(bits)
    }

    /// The raw bits as exchanged with the SHIELD.
    #[must_use]
    pub const fn bits(self) -> i32 {
        self.0
    }

    /// Whether every service of `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for Services {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// The names of the known services, then the unknown bits in hexadecimal, for example
/// `host_info framing apps +0x10017`.
impl fmt::Display for Services {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = Self::NAMES
            .iter()
            .filter(|(service, _)| self.contains(*service))
            .map(|(_, name)| *name)
            .collect();
        let known = Self::NAMES
            .iter()
            .fold(0, |bits, (service, _)| bits | service.0);
        f.write_str(&names.join(" "))?;
        let unknown = self.0 & !known;
        if unknown != 0 {
            if !names.is_empty() {
                f.write_str(" ")?;
            }
            write!(f, "+{unknown:#x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Services {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Services({} = {self})", self.0)
    }
}

/// What a connection may do (design D4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessLevel {
    /// Only pairing and host information: the client certificate is not paired, or there is
    /// none.
    None,
    /// Every service the SHIELD offers: the client certificate is paired.
    Full,
    /// A value the definition does not know; treated as not authorised.
    Other(i32),
}

impl From<i32> for AccessLevel {
    fn from(value: i32) -> Self {
        match shield::Level::try_from(value) {
            Ok(shield::Level::None) => Self::None,
            Ok(shield::Level::Full) => Self::Full,
            _ => Self::Other(value),
        }
    }
}

impl fmt::Display for AccessLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("none"),
            Self::Full => f.write_str("full"),
            Self::Other(value) => write!(f, "unknown ({value})"),
        }
    }
}

/// The SHIELD's answer to the greeting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    /// What the connection may do.
    pub level: AccessLevel,
    /// The SHIELD's name.
    pub device_name: String,
    /// The services the SHIELD runs. Requests for other services are refused locally.
    pub services: Services,
}

impl Access {
    /// Whether the connection may use every service the SHIELD offers.
    #[must_use]
    pub fn is_authorised(&self) -> bool {
        self.level == AccessLevel::Full
    }
}

/// What the SHIELD tells about itself, also before pairing (design D7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostInfo {
    /// The SHIELD's name.
    pub device_name: String,
    /// Its IPv4 address; may be empty.
    pub address: String,
    /// The port of the service, 8987.
    pub port: i32,
    /// Hexadecimal; stays the same until a factory reset. The same value as the mDNS TXT record
    /// `SERVER` ([`crate::discovery`]).
    pub device_id: String,
    /// The processor ABIs, for example `arm64-v8a`.
    pub abis: Vec<String>,
}

impl From<shield::HostInfo> for HostInfo {
    fn from(info: shield::HostInfo) -> Self {
        Self {
            device_name: info.device_name,
            address: info.address,
            port: info.port,
            device_id: info.device_id,
            abis: info.abis,
        }
    }
}

/// The category of an app, as the SHIELD reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppCategory {
    /// None given.
    #[default]
    Undefined,
    /// Audio.
    Audio,
    /// Game.
    Game,
    /// Image.
    Image,
    /// Maps.
    Maps,
    /// News.
    News,
    /// Productivity.
    Productivity,
    /// Social.
    Social,
    /// Video.
    Video,
    /// A value the definition does not know.
    Other(i32),
}

impl From<i32> for AppCategory {
    fn from(value: i32) -> Self {
        use shield::AppCategory as C;
        match C::try_from(value) {
            Ok(C::Undefined) => Self::Undefined,
            Ok(C::Audio) => Self::Audio,
            Ok(C::Game) => Self::Game,
            Ok(C::Image) => Self::Image,
            Ok(C::Maps) => Self::Maps,
            Ok(C::News) => Self::News,
            Ok(C::Productivity) => Self::Productivity,
            Ok(C::Social) => Self::Social,
            Ok(C::Video) => Self::Video,
            Err(_) => Self::Other(value),
        }
    }
}

impl fmt::Display for AppCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Undefined => "undefined",
            Self::Audio => "audio",
            Self::Game => "game",
            Self::Image => "image",
            Self::Maps => "maps",
            Self::News => "news",
            Self::Productivity => "productivity",
            Self::Social => "social",
            Self::Video => "video",
            Self::Other(value) => return write!(f, "unknown ({value})"),
        };
        f.write_str(name)
    }
}

/// An installed app (design D6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    /// The Android package name, which [`Request::Launch`](crate::core::session::Request) takes.
    pub package: String,
    /// The app's name, in the SHIELD's language.
    pub name: String,
    /// The category.
    pub category: AppCategory,
    /// An HTTP address on the SHIELD that serves the app's banner, passed on as it is. Its port
    /// changes, and the server behind it stops 20 seconds after its last request; the crate loads
    /// nothing.
    pub banner_url: String,
    /// Whether the app is enabled.
    pub enabled: bool,
    /// Whether the app has a launcher entry for TV.
    pub tv_app: bool,
}

impl From<shield::App> for App {
    fn from(app: shield::App) -> Self {
        Self {
            package: app.package,
            name: app.name,
            category: AppCategory::from(app.category),
            banner_url: app.banner_url,
            enabled: app.enabled,
            tv_app: app.tv_app,
        }
    }
}

/// The installed apps, as the answer to a list request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppList {
    /// The apps in the SHIELD's order, each package once (the first entry kept), at most
    /// [`MAX_APPS`](crate::core::session::MAX_APPS).
    pub apps: Vec<App>,
    /// The number of entries the SHIELD sent, before duplicates were removed and the list was
    /// cut.
    pub received: usize,
    /// Whether the SHIELD announced the answer (design D3).
    pub announced: bool,
}

/// The SHIELD's answer to a launch (design D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchResult {
    /// The app was started.
    Started,
    /// The SHIELD has no app with that package.
    NoSuchApp,
    /// A value the definition does not know.
    Other(i32),
}

impl From<i32> for LaunchResult {
    fn from(value: i32) -> Self {
        match shield::LaunchStatus::try_from(value) {
            Ok(shield::LaunchStatus::Started) => Self::Started,
            Ok(shield::LaunchStatus::NoSuchApp) => Self::NoSuchApp,
            Err(_) => Self::Other(value),
        }
    }
}

impl fmt::Display for LaunchResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Started => f.write_str("started"),
            Self::NoSuchApp => f.write_str("no such app"),
            Self::Other(value) => write!(f, "unknown ({value})"),
        }
    }
}

/// What the SHIELD does on its own, or what the connection learns, after it was established.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// The access level changed: after a successful pairing, or when the SHIELD sent a new one.
    AccessLevel(Access),
    /// A round-trip message came back after this time (design D8).
    RoundTrip(Duration),
    /// An app was installed.
    AppAdded(App),
    /// An app was updated. An update may also come as [`Event::AppRemoved`] followed by
    /// [`Event::AppAdded`].
    AppUpdated(App),
    /// The app with this package was removed.
    AppRemoved(String),
    /// The code shown on the TV ended while nobody waited for a pairing result: it expired, or
    /// another client asked for a code. Ask for a new code.
    PairingEnded(PairingFailure),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_announces_host_info_framing_code_expiry_round_trip_and_apps() {
        assert_eq!(Services::CLIENT.bits(), 9920);
        assert_eq!(
            Services::CLIENT.to_string(),
            "host_info framing code_expiry round_trip apps"
        );
    }

    #[test]
    fn services_print_their_names_and_the_unknown_bits() {
        // The services seen on real SHIELDs.
        let seen = Services::from_bits(81_623);
        assert_eq!(
            seen.to_string(),
            "host_info framing code_expiry round_trip apps +0x11817"
        );
        assert!(seen.contains(Services::APPS));
        assert!(!seen.contains(Services::MEDIA));
        assert_eq!(Services::empty().to_string(), "");
        assert_eq!(Services::from_bits(1).to_string(), "+0x1");
    }

    #[test]
    fn values_the_definition_does_not_know_are_kept() {
        assert_eq!(AccessLevel::from(1), AccessLevel::None);
        assert_eq!(AccessLevel::from(1000), AccessLevel::Full);
        assert_eq!(AccessLevel::from(7), AccessLevel::Other(7));
        assert_eq!(AppCategory::from(8), AppCategory::Video);
        assert_eq!(AppCategory::from(99), AppCategory::Other(99));
        assert_eq!(LaunchResult::from(0), LaunchResult::Started);
        assert_eq!(LaunchResult::from(1), LaunchResult::NoSuchApp);
        assert_eq!(LaunchResult::from(2), LaunchResult::Other(2));
    }
}

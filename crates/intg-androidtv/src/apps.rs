//! The app tables (`app-launching`; design D4 of the change media-player): the sources a Remote
//! can select with their links, the names of the foreground app, home screens and screensavers,
//! and the TV inputs.
//!
//! The tables are the data file `apps.json` of the configuration directory, which the archive
//! brings in its `config/`, read once at start ([`Apps::load`]). The same file is built into the
//! program and used when the file is missing or not valid. The inputs are protocol key codes and
//! stay a table in the program; they are not part of the source list. Selection and naming are
//! pure.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::Path;

use androidtv_remote::keycode::KeyCode;
use serde::Deserialize;
use tracing::{debug, info, warn};

/// The name of the file in the configuration directory.
pub const FILE_NAME: &str = "apps.json";

/// The largest `apps.json` that is used.
pub const MAX_FILE_SIZE: usize = 256 * 1024;

/// The most entries of one table; the rest is skipped.
pub const MAX_ENTRIES: usize = 1000;

/// The copy of `config/apps.json` built into the program.
const BUILT_IN: &str = include_str!("../../../config/apps.json");

/// The TV inputs by name, with the name of their key (`app-launching` "TV inputs can be selected
/// by name").
pub const INPUTS: [(&str, &str); 14] = [
    ("HDMI 1", "KEYCODE_TV_INPUT_HDMI_1"),
    ("HDMI 2", "KEYCODE_TV_INPUT_HDMI_2"),
    ("HDMI 3", "KEYCODE_TV_INPUT_HDMI_3"),
    ("HDMI 4", "KEYCODE_TV_INPUT_HDMI_4"),
    ("Toggle Antenna / Cable", "KEYCODE_TV_ANTENNA_CABLE"),
    ("Toggle Network", "KEYCODE_TV_NETWORK"),
    ("Satellite", "KEYCODE_TV_SATELLITE"),
    ("Analog TV", "KEYCODE_TV_TERRESTRIAL_ANALOG"),
    ("Digital TV", "KEYCODE_TV_TERRESTRIAL_DIGITAL"),
    ("Composite 1", "KEYCODE_TV_INPUT_COMPOSITE_1"),
    ("Composite 2", "KEYCODE_TV_INPUT_COMPOSITE_2"),
    ("Component 1", "KEYCODE_TV_INPUT_COMPONENT_1"),
    ("Component 2", "KEYCODE_TV_INPUT_COMPONENT_2"),
    ("VGA 1", "KEYCODE_TV_INPUT_VGA_1"),
];

/// What a selected source becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Open this link or package name.
    LaunchApp(String),
    /// Press this key once: a TV input.
    Key(KeyCode),
}

/// What the foreground app is for the state of the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The home screen.
    Home,
    /// The screensaver.
    Screensaver,
    /// Any other app.
    App,
}

/// Why an `apps.json` is not used.
#[derive(Debug)]
#[non_exhaustive]
pub enum AppsError {
    /// Larger than [`MAX_FILE_SIZE`]: how large.
    TooLarge(usize),
    /// Not the form of `apps.json`.
    Invalid(serde_json::Error),
}

impl fmt::Display for AppsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppsError::TooLarge(size) => write!(f, "{size} bytes, larger than {MAX_FILE_SIZE}"),
            AppsError::Invalid(error) => write!(f, "not valid: {error}"),
        }
    }
}

impl std::error::Error for AppsError {}

/// The form of `apps.json`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    sources: Vec<Source>,
    packages: BTreeMap<String, String>,
    name_parts: Vec<NamePart>,
    home_screens: Vec<String>,
    screensavers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    name: String,
    link: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NamePart {
    part: String,
    name: String,
}

/// The app tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Apps {
    /// Name and link, in the order of the source list.
    sources: Vec<(String, String)>,
    packages: HashMap<String, String>,
    /// Part and name, in the order they are tried.
    name_parts: Vec<(String, String)>,
    home_screens: HashSet<String>,
    screensavers: HashSet<String>,
}

impl Apps {
    /// The tables built into the program.
    ///
    /// # Panics
    ///
    /// Never: a test checks that the built-in copy is valid.
    #[must_use]
    pub fn built_in() -> Self {
        Self::parse(BUILT_IN.as_bytes()).expect("the built-in apps.json is valid")
    }

    /// Reads `apps.json` of `config_dir`; the built-in copy, with a warning, when the file is
    /// missing or not valid.
    #[must_use]
    pub fn load(config_dir: &Path) -> Self {
        let path = config_dir.join(FILE_NAME);
        let too_large = std::fs::metadata(&path)
            .ok()
            .and_then(|metadata| usize::try_from(metadata.len()).ok())
            .filter(|size| *size > MAX_FILE_SIZE);
        let read = match too_large {
            Some(size) => Err(AppsError::TooLarge(size).to_string()),
            None => std::fs::read(&path)
                .map_err(|failed| failed.to_string())
                .and_then(|bytes| Self::parse(&bytes).map_err(|failed| failed.to_string())),
        };
        match read {
            Ok(apps) => {
                info!(
                    file = %path.display(),
                    sources = apps.sources.len(),
                    packages = apps.packages.len(),
                    "the app tables are loaded"
                );
                apps
            }
            Err(failed) => {
                warn!(
                    file = %path.display(),
                    error = failed,
                    "the app tables cannot be read: the built-in copy is used"
                );
                Self::built_in()
            }
        }
    }

    /// The tables of the bytes of an `apps.json`. A table over [`MAX_ENTRIES`] is cut, with a
    /// warning.
    ///
    /// # Errors
    ///
    /// When the bytes are larger than [`MAX_FILE_SIZE`] or not of the form of `apps.json`.
    pub fn parse(bytes: &[u8]) -> Result<Self, AppsError> {
        if bytes.len() > MAX_FILE_SIZE {
            return Err(AppsError::TooLarge(bytes.len()));
        }
        let file: File = serde_json::from_slice(bytes).map_err(AppsError::Invalid)?;
        let mut sources = file.sources;
        let mut name_parts = file.name_parts;
        let mut home_screens = file.home_screens;
        let mut screensavers = file.screensavers;
        cut("sources", &mut sources);
        cut("name_parts", &mut name_parts);
        cut("home_screens", &mut home_screens);
        cut("screensavers", &mut screensavers);
        let mut packages: Vec<(String, String)> = file.packages.into_iter().collect();
        cut("packages", &mut packages);
        Ok(Self {
            sources: sources.into_iter().map(|s| (s.name, s.link)).collect(),
            packages: packages.into_iter().collect(),
            name_parts: name_parts.into_iter().map(|p| (p.part, p.name)).collect(),
            home_screens: home_screens.into_iter().collect(),
            screensavers: screensavers.into_iter().collect(),
        })
    }

    /// The names of the sources, in their order: the `source_list` of the entity.
    #[must_use]
    pub fn source_list(&self) -> Vec<String> {
        self.sources.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The link of the source with this name, ignoring case; `None` for a name the table does
    /// not have (design D5 of the change shield-apps).
    #[must_use]
    pub fn source_link(&self, name: &str) -> Option<&str> {
        let wanted = name.to_lowercase();
        self.sources
            .iter()
            .find(|(source, _)| source.to_lowercase() == wanted)
            .map(|(_, link)| link.as_str())
    }

    /// What a selected source becomes (`app-launching` "A selected source is resolved in a
    /// fixed order"): the link of a source of that name, ignoring case; else the key of an input
    /// of that name, ignoring case; else the source unchanged, a link or a package name.
    #[must_use]
    pub fn select(&self, source: &str) -> Target {
        let wanted = source.to_lowercase();
        if let Some((_, link)) = self
            .sources
            .iter()
            .find(|(name, _)| name.to_lowercase() == wanted)
        {
            return Target::LaunchApp(link.clone());
        }
        let input = INPUTS
            .iter()
            .find(|(name, _)| name.to_lowercase() == wanted)
            .and_then(|(_, key)| key.parse().ok());
        match input {
            Some(key) => Target::Key(key),
            None => Target::LaunchApp(source.to_owned()),
        }
    }

    /// The name of the foreground app (`app-launching` "The foreground app is named in a fixed
    /// order"): the name of its package; else the name of the first name part the package
    /// contains; else the package itself.
    #[must_use]
    pub fn name(&self, package: &str) -> String {
        self.table_name(package)
            .unwrap_or_else(|| package.to_owned())
    }

    /// The name the tables give the package: the name of its package, else the name of the first
    /// name part it contains; `None` if they give none (design D8 of the change app-metadata).
    #[must_use]
    pub fn table_name(&self, package: &str) -> Option<String> {
        if let Some(name) = self.packages.get(package) {
            return Some(name.clone());
        }
        self.name_parts
            .iter()
            .find(|(part, _)| package.contains(part.as_str()))
            .map(|(_, name)| name.clone())
    }

    /// The name of exactly this package in the table of packages, if it has one: for a name that
    /// Google Cast reports (design D6 of the change cast-media-info).
    #[must_use]
    pub fn package_name(&self, package: &str) -> Option<&str> {
        self.packages.get(package).map(String::as_str)
    }

    /// Whether the package is the home screen, the screensaver or another app.
    #[must_use]
    pub fn kind(&self, package: &str) -> Kind {
        if self.home_screens.contains(package) {
            Kind::Home
        } else if self.screensavers.contains(package) {
            Kind::Screensaver
        } else {
            Kind::App
        }
    }
}

/// Cuts a table to [`MAX_ENTRIES`], with a warning.
fn cut<T>(table: &str, entries: &mut Vec<T>) {
    if entries.len() > MAX_ENTRIES {
        warn!(
            table,
            entries = entries.len(),
            "the app table has more than {MAX_ENTRIES} entries: the rest is skipped"
        );
        entries.truncate(MAX_ENTRIES);
    } else {
        debug!(table, entries = entries.len(), "app table");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::testing::{TestDir, capture_log};

    fn key(name: &str) -> KeyCode {
        name.parse().expect("a key")
    }

    fn link(link: &str) -> Target {
        Target::LaunchApp(link.to_owned())
    }

    /// The sources of the spec's table, in its order.
    const SOURCES: [(&str, &str); 31] = [
        ("YouTube", "https://www.youtube.com"),
        ("Prime Video", "https://app.primevideo.com"),
        ("Plex", "plex://"),
        ("Netflix", "netflix://"),
        ("HBO Max", "https://play.hbomax.com"),
        ("Max", "https://play.max.com"),
        ("Emby", "embyatv://tv.emby.embyatv/startapp"),
        ("Disney+", "https://www.disneyplus.com"),
        ("Apple TV", "https://tv.apple.com"),
        ("Spotify", "spotify://"),
        ("Ziggo", "ziggogo://"),
        ("Videoland", "videoland-v2://"),
        ("Steam Link", "steamlink://"),
        ("Waipu TV", "waipu://tv"),
        ("Magenta TV", "atv://de.telekom.magentatv"),
        ("Zattoo", "zattoo://zattoo.com"),
        ("Pluto TV", "https://pluto.tv/"),
        ("ARD Mediathek", "https://www.ardmediathek.de/"),
        ("ZDF Mediathek", "https://www.zdf.de/filme"),
        ("Kodi", "market://launch?id=org.xbmc.kodi"),
        ("1und1", "1und1tv://1und1.tv"),
        ("ARTE", "arte://display"),
        ("Google Play Store", "https://play.google.com/store/"),
        ("DVB-C/T/S", "market://launch?id=org.droidtv.playtv"),
        ("ATV Inputs", "market://launch?id=org.droidtv.channels"),
        ("ATV PlayFI", "market://launch?id=com.phorus.playfi.tv"),
        (
            "ATV Now on TV",
            "market://launch?id=org.droidtv.nettvrecommender",
        ),
        (
            "ATV Media",
            "market://launch?id=org.droidtv.contentexplorer",
        ),
        ("ATV Browser", "market://launch?id=com.vewd.core.browserui"),
        ("Quickline TV", "market://launch?id=ch.quickline.tv.uhd"),
        ("myCANAL", "market://launch?id=com.canal.android.canal"),
    ];

    /// The known package identifiers of the spec's table.
    const PACKAGES: [(&str, &str); 46] = [
        ("com.google.android.backdrop", "Backdrop Daydream"),
        ("com.google.android.apps.tv.dreamx", "Backdrop Daydream"),
        ("com.android.systemui", "Android TV"),
        ("com.google.android.tvlauncher", "Android TV"),
        ("com.google.android.apps.tv.launcherx", "Android TV"),
        ("com.google.android.katniss", "Google app"),
        ("com.google.android.gms", "Google Play services"),
        ("com.android.vending", "Google Play Store"),
        ("com.android.tv.settings", "Settings"),
        ("com.spotify.tv.android", "Spotify"),
        ("com.cbs.ca", "Paramount+"),
        ("com.apple.android.music", "Apple Music"),
        ("com.apple.atve.androidtv.appletv", "Apple TV"),
        ("net.init7.tv", "TV7"),
        ("com.zattoo.player", "Zattoo"),
        ("com.swisscom.tv2", "Swisscom blue TV"),
        ("ch.srgssr.playsuisse.tv", "Play Suisse"),
        ("ch.srf.mobile.srfplayer", "Play SRF"),
        ("com.nousguide.android.rbtv", "Red Bull TV"),
        ("tv.arte.plus7", "ARTE"),
        ("com.google.android.videos", "Google TV"),
        ("tv.wuaki", "Rakuten TV"),
        ("homedia.sky.sport", "SKY"),
        ("com.teamsmart.videomanager.tv", "SmartTube"),
        ("com.nathnetwork.supersmart", "SuperSmart"),
        ("nl.rtl.videoland.v2", "Videoland"),
        ("com.disney.disneyplus", "Disney+"),
        ("com.netflix.ninja", "Netflix"),
        ("org.jellyfin.androidtv", "Jellyfin"),
        ("com.discovery.dplay", "discovery+"),
        ("com.talpa.kijk", "KIJK"),
        ("nl.newfaithnetwork.app", "New Faith Network"),
        ("nl.uitzendinggemist", "NPO Start"),
        ("com.valvesoftware.steamlink", "Steam Link"),
        ("org.videolan.vlc", "VLC"),
        ("com.ziggo.tv", "Ziggo"),
        ("com.hbo.hbonow", "HBO Max"),
        ("com.wbd.stream", "Max"),
        ("de.swr.avp.ard.tv", "ARD Mediathek"),
        ("com.zdf.android.mediathek", "ZDF Mediathek"),
        ("de.exaring.waipu", "Waipu TV"),
        ("de.telekom.magentatv.tv", "Magenta TV"),
        ("tv.pluto.android", "Pluto TV"),
        ("com.nvidia.ota", "System upgrade"),
        ("org.droidtv.playtv", "DVB-C/T/S"),
        ("ch.quickline.tv.uhd", "Quickline TV"),
    ];

    /// The name parts of the spec's table, in its order.
    const NAME_PARTS: [(&str, &str); 9] = [
        ("youtube", "YouTube"),
        ("videomanager", "YouTube"),
        ("amazonvideo", "Prime Video"),
        ("apple", "Apple TV"),
        ("plex", "Plex"),
        ("kodi", "Kodi"),
        ("emby", "Emby"),
        ("dune", "Dune HD"),
        ("einsundeins", "1und1"),
    ];

    #[test]
    fn the_shipped_file_holds_every_row_of_the_spec() {
        let apps = Apps::built_in();
        let expected: Vec<(String, String)> = SOURCES
            .iter()
            .map(|(name, link)| ((*name).to_owned(), (*link).to_owned()))
            .collect();
        assert_eq!(apps.sources, expected);
        for (package, name) in PACKAGES {
            assert_eq!(
                apps.packages.get(package).map(String::as_str),
                Some(name),
                "{package}"
            );
        }
        assert_eq!(
            apps.packages
                .get("com.spocky.projengmenu")
                .map(String::as_str),
            Some("Projectivity Launcher")
        );
        assert_eq!(apps.packages.len(), PACKAGES.len() + 1);
        let parts: Vec<(&str, &str)> = apps
            .name_parts
            .iter()
            .map(|(part, name)| (part.as_str(), name.as_str()))
            .collect();
        assert_eq!(parts, NAME_PARTS);
        // The file in the repository is the one built in.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/apps.json");
        let file = Apps::parse(&std::fs::read(path).expect("the file")).expect("valid");
        assert_eq!(file, apps);
    }

    #[test]
    fn the_source_list_starts_with_the_spec_and_has_no_inputs() {
        let list = Apps::built_in().source_list();
        assert_eq!(list[..4], ["YouTube", "Prime Video", "Plex", "Netflix"]);
        assert_eq!(list.len(), 31);
        assert!(!list.iter().any(|source| source.starts_with("HDMI")));
    }

    #[test]
    fn every_source_and_input_is_selected() {
        let apps = Apps::built_in();
        for (name, expected) in SOURCES {
            assert_eq!(apps.select(name), link(expected), "{name}");
        }
        for (name, expected) in INPUTS {
            assert_eq!(apps.select(name), Target::Key(key(expected)), "{name}");
        }
        assert_eq!(apps.select("Disney+"), link("https://www.disneyplus.com"));
        assert_eq!(
            apps.select("HDMI 2"),
            Target::Key(key("KEYCODE_TV_INPUT_HDMI_2"))
        );
        assert_eq!(
            apps.select("Satellite"),
            Target::Key(key("KEYCODE_TV_SATELLITE"))
        );
        // Case is ignored; a button stored with the Python driver's name.
        assert_eq!(apps.select("netflix"), link("netflix://"));
        assert_eq!(apps.select("Youtube"), link("https://www.youtube.com"));
        assert_eq!(
            apps.select("hdmi 1"),
            Target::Key(key("KEYCODE_TV_INPUT_HDMI_1"))
        );
        // Anything else unchanged: a package, a deep link, an unknown link.
        for source in [
            "org.jellyfin.androidtv",
            "https://www.netflix.com/title/80057281",
            "nosuchapp://",
        ] {
            assert_eq!(apps.select(source), link(source));
        }
    }

    #[test]
    fn the_foreground_app_is_named_in_order() {
        let apps = Apps::built_in();
        for (package, name) in PACKAGES {
            assert_eq!(apps.name(package), name, "{package}");
        }
        assert_eq!(apps.name("com.netflix.ninja"), "Netflix");
        assert_eq!(apps.name("com.plexapp.android"), "Plex");
        assert_eq!(apps.name("com.teamsmart.videomanager.tv"), "SmartTube");
        assert_eq!(apps.name("com.google.android.youtube.tv"), "YouTube");
        assert_eq!(apps.name("com.google.android.youtube.tvmusic"), "YouTube");
        assert_eq!(apps.name("com.ziggo.tv"), "Ziggo");
        assert_eq!(apps.name("com.example.unknown"), "com.example.unknown");
        assert_eq!(apps.name("de.einsundeins.tv"), "1und1");
        // The first part from the top: `youtube` before `apple`.
        assert_eq!(apps.name("com.apple.youtube"), "YouTube");
    }

    #[test]
    fn home_screens_and_screensavers() {
        let apps = Apps::built_in();
        for home in [
            "com.android.systemui",
            "com.google.android.tvlauncher",
            "com.google.android.apps.tv.launcherx",
            "com.spocky.projengmenu",
        ] {
            assert_eq!(apps.kind(home), Kind::Home, "{home}");
        }
        for screensaver in [
            "com.google.android.backdrop",
            "com.google.android.apps.tv.dreamx",
        ] {
            assert_eq!(apps.kind(screensaver), Kind::Screensaver, "{screensaver}");
        }
        assert_eq!(apps.kind("com.netflix.ninja"), Kind::App);
        assert_eq!(
            apps.name("com.google.android.apps.tv.launcherx"),
            "Android TV"
        );
    }

    #[test]
    fn a_missing_or_damaged_file_uses_the_built_in_copy() {
        let dir = TestDir::new();
        let (apps, log) = capture_log(|| Apps::load(dir.path()));
        assert_eq!(apps, Apps::built_in());
        assert!(log.contains("WARN"), "{log}");
        dir.write(FILE_NAME, "{ damaged");
        let (apps, log) = capture_log(|| Apps::load(dir.path()));
        assert_eq!(apps, Apps::built_in());
        assert!(log.contains("built-in copy"), "{log}");
        dir.write(FILE_NAME, vec![b' '; MAX_FILE_SIZE + 1]);
        let (apps, log) = capture_log(|| Apps::load(dir.path()));
        assert_eq!(apps, Apps::built_in());
        assert!(log.contains("larger than"), "{log}");
    }

    #[test]
    fn a_valid_file_is_used() {
        let dir = TestDir::new();
        dir.write(
            FILE_NAME,
            r#"{"sources": [{"name": "Only", "link": "only://"}], "packages": {"a.b": "AB"},
                "name_parts": [], "home_screens": ["h"], "screensavers": []}"#,
        );
        let (apps, log) = capture_log(|| Apps::load(dir.path()));
        assert_eq!(apps.source_list(), ["Only"]);
        assert_eq!(apps.name("a.b"), "AB");
        assert_eq!(apps.kind("h"), Kind::Home);
        assert!(log.contains("INFO"), "{log}");
    }

    #[test]
    fn an_over_long_table_is_cut_at_1000() {
        let sources: Vec<String> = (0..1001)
            .map(|n| format!(r#"{{"name": "S{n}", "link": "s{n}://"}}"#))
            .collect();
        let json = format!(
            r#"{{"sources": [{}], "packages": {{}}, "name_parts": [], "home_screens": [], "screensavers": []}}"#,
            sources.join(",")
        );
        let (apps, log) = capture_log(|| Apps::parse(json.as_bytes()));
        let list = apps.expect("valid").source_list();
        assert_eq!(list.len(), MAX_ENTRIES);
        assert_eq!(list[999], "S999");
        assert!(log.contains("WARN"), "{log}");
    }
}

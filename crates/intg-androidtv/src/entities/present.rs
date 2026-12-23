//! What the media-player entity shows of the foreground app: its name and its picture, from the
//! state the device task publishes, the TV's option "app names and icons from the internet" and
//! what the lookup service found (design D8 of the change app-metadata). Pure.
//!
//! The name follows `app-launching`: the input the TV shows, as ADB tells (`adb-mode`); on a SHIELD
//! paired for its apps, the name of its source list (`shield-apps`); on a TV with ADB, the name of
//! its source list (`adb-mode`); then the tables of the driver, then the name found on the
//! internet, then the package. The picture follows one order for every state: the image of the
//! played media (Google Cast, design D11 of the change cast-media-info; or the artwork ADB gives,
//! design D8 of the change adb-features), the kept image of an app of a SHIELD's or ADB's list
//! (design D6 of the change shield-apps, D9 of the change adb-features), the app icon, the Android
//! TV image of the driver.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use super::state::{Naming, PlayerState};
use crate::adb::media::Art;
use crate::apps::Kind;
use crate::metadata::policy::{Found, Known};

/// The Android TV image of the driver (D-AM-5): the Python driver's `config/icons/androidtv.png`,
/// built in. Shown while there is no media image and no app icon, for every TV.
pub const ANDROID_TV: &[u8] = include_bytes!("../../assets/androidtv.png");

/// The picture of the entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture {
    /// The image of the played media, at the address Google Cast reports.
    Media(String),
    /// The artwork of the played media, as the bytes a TV with ADB gave.
    Artwork(Art),
    /// The kept image of the app with this package: the banner of an app of a SHIELD's list, or the
    /// banner or the icon of an app of ADB's list.
    Banner(String),
    /// The icon of the app, at the address the store's page gave.
    Icon(String),
    /// The Android TV image of the driver.
    AndroidTv,
}

/// What the entity shows of the foreground app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presented {
    /// The name of the foreground app for `source`.
    pub source: Option<String>,
    /// The title: the title of the media, else the name of the app.
    pub title: Option<String>,
    /// The first picture of the order.
    pub picture: Picture,
    /// The package of the app of a SHIELD's or ADB's list with a kept image, the next picture
    /// after a media image; `None` without one.
    pub banner: Option<String>,
    /// The icon of the app that applies, the next picture after a media image or a banner;
    /// `None` for the Android TV image.
    pub icon: Option<String>,
}

/// What the entity shows for `state`, with the TV's option `option` and what was found `known`.
/// Nothing of `known` is used without the option, and only what was found for the app in the
/// foreground now. An app of the source list of a SHIELD or of a TV with ADB is named as in that
/// list, before the tables and what was found (`app-launching` "The foreground app is named in a
/// fixed order"). An app of a SHIELD's list shows its kept banner before the icon, with and
/// without the option (`shield-apps` "A SHIELD's banners are the image of its apps"), and so does
/// an app of ADB's list with its kept image (`adb-mode` "The images of the apps come from the TV").
/// While the TV shows an input, its name is the source and the title.
#[must_use]
pub fn present(state: &PlayerState, option: bool, known: &Known) -> Presented {
    let foreground = state.foreground.as_ref();
    let found: Option<&Found> = foreground
        .filter(|_| option)
        .filter(|app| app.kind == Kind::App)
        .and_then(|app| known.found(&app.package));
    let listed = foreground
        .and_then(|app| {
            let of_the_shield = state.shield_apps().name_of(&app.package);
            of_the_shield.or_else(|| state.adb_sources().app_name(&app.package))
        })
        .map(str::to_owned);
    let found_name = foreground
        .filter(|app| app.naming == Naming::Package)
        .and(found)
        .map(|found| found.name.clone());
    let name = listed.or(found_name);
    // The input the TV shows is the source already.
    let name = name.filter(|_| state.input().is_none());
    let source = name.clone().or_else(|| state.source.clone());
    let title = match &name {
        Some(name) if state.title_by_app() => Some(name.clone()),
        _ => state.title.clone(),
    };
    let icon = found.and_then(|found| found.icon.clone());
    let banner = foreground
        .map(|app| app.package.as_str())
        .filter(|package| {
            state.shield_apps().has_banner(package) || state.adb_apps().has_banner(package)
        })
        .map(str::to_owned);
    let picture = match (&state.image, &state.artwork, &banner, &icon) {
        (Some(image), _, _, _) => Picture::Media(image.clone()),
        (None, Some(artwork), _, _) => Picture::Artwork(artwork.clone()),
        (None, None, Some(banner), _) => Picture::Banner(banner.clone()),
        (None, None, None, Some(icon)) => Picture::Icon(icon.clone()),
        (None, None, None, None) => Picture::AndroidTv,
    };
    Presented {
        source,
        title,
        picture,
        banner,
        icon,
    }
}

impl Presented {
    /// `state` with the name presented here as its source and title.
    #[must_use]
    pub fn apply(&self, state: &PlayerState) -> PlayerState {
        let mut shown = state.clone();
        shown.source.clone_from(&self.source);
        shown.title.clone_from(&self.title);
        shown
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime};

    use google_cast::api::{
        App, CastState, Media, MediaStatus, Metadata, PlayerState as Player, ReceiverStatus,
    };

    use super::*;
    use crate::adb::sources::Lists;
    use crate::apps::Apps;
    use crate::device::machine::Report;
    use crate::entities::cast::Moment;
    use crate::installed::list::InstalledApps;
    use crate::metadata::policy::{Entry, Pause};

    const HOME: &str = "com.google.android.apps.tv.launcherx";
    const SCREENSAVER: &str = "com.google.android.backdrop";
    const NETFLIX: &str = "com.netflix.ninja";
    const UNKNOWN: &str = "com.example.unknown";
    const PLEX: &str = "com.plexapp.android";
    const ICON: &str = "https://play-lh.googleusercontent.com/icon";
    const MEDIA: &str = "http://192.0.2.5/thumb.jpg";

    fn now() -> Moment {
        Moment {
            instant: Instant::now(),
            wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        }
    }

    /// A TV that is on with `package` in front; with a Google Cast session that shows an image
    /// when `media`.
    fn state(package: &str, media: bool) -> PlayerState {
        let apps = Apps::built_in();
        let mut state = PlayerState::new(apps.source_list());
        let report = Report {
            power: Some(true),
            app: Some(package.to_owned()),
            volume: None,
        };
        let at = now();
        state.report_at(&report, &apps, at);
        if media {
            state.cast(&casting(at), &apps, at);
        }
        state
    }

    fn casting(at: Moment) -> CastState {
        CastState {
            receiver: Some(ReceiverStatus {
                app: Some(App {
                    display_name: Some("Some app".to_owned()),
                    session_id: Some("s1".to_owned()),
                    transport_id: Some("t1".to_owned()),
                    ..App::default()
                }),
                ..ReceiverStatus::default()
            }),
            media: Some(Media {
                transport: "t1".to_owned(),
                session: "s1".to_owned(),
                taken: at.instant,
                status: MediaStatus {
                    player_state: Some(Player::Playing),
                    media_session_id: Some(1),
                    metadata: Some(Metadata {
                        title: Some("Video".to_owned()),
                        images: vec![MEDIA.to_owned()],
                        ..Metadata::default()
                    }),
                    ..MediaStatus::default()
                },
            }),
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Lookup {
        Nothing,
        Found,
        FoundWithoutIcon,
        Unknown,
    }

    fn known(package: &str, lookup: Lookup) -> Known {
        let mut known = Known::new();
        let found = |icon: Option<&str>| {
            Entry::found(Found {
                name: "Store name".to_owned(),
                icon: icon.map(str::to_owned),
            })
        };
        match lookup {
            Lookup::Nothing => {}
            Lookup::Found => known.set(package, found(Some(ICON))),
            Lookup::FoundWithoutIcon => known.set(package, found(None)),
            Lookup::Unknown => known.set(
                package,
                Entry {
                    found: None,
                    pause: Some(Pause::not_in_store(now())),
                },
            ),
        }
        known
    }

    /// The table of design D8 for every combination: option × naming × what was found × kind ×
    /// media image.
    #[test]
    fn the_name_and_the_picture_follow_their_order() {
        let lookups = [
            Lookup::Nothing,
            Lookup::Found,
            Lookup::FoundWithoutIcon,
            Lookup::Unknown,
        ];
        for option in [false, true] {
            for package in [NETFLIX, PLEX, UNKNOWN, HOME, SCREENSAVER] {
                for lookup in lookups {
                    for media in [false, true] {
                        let case = format!("{option} {package} {lookup:?} {media}");
                        let state = state(package, media);
                        let shown = present(&state, option, &known(package, lookup));
                        let app = !matches!(package, HOME | SCREENSAVER);
                        // Google Cast is shown only with an app in front.
                        let media = media && app;
                        let found = option
                            && app
                            && matches!(lookup, Lookup::Found | Lookup::FoundWithoutIcon);
                        let icon = option && app && matches!(lookup, Lookup::Found);
                        // The name: the table's, else the found one, else the package.
                        let name = match package {
                            NETFLIX => "Netflix",
                            PLEX => "Plex",
                            HOME => "Android TV",
                            SCREENSAVER => "Backdrop Daydream",
                            _ if found => "Store name",
                            _ => UNKNOWN,
                        };
                        assert_eq!(shown.source.as_deref(), Some(name), "{case}");
                        let title = match (media, app) {
                            (true, _) => Some("Video"),
                            (false, true) => Some(name),
                            (false, false) => None,
                        };
                        assert_eq!(shown.title.as_deref(), title, "{case}");
                        // The picture: media, else icon, else the Android TV image.
                        let picture = match (media, icon) {
                            (true, _) => Picture::Media(MEDIA.to_owned()),
                            (false, true) => Picture::Icon(ICON.to_owned()),
                            (false, false) => Picture::AndroidTv,
                        };
                        assert_eq!(shown.picture, picture, "{case}");
                        assert_eq!(shown.icon.as_deref(), icon.then_some(ICON), "{case}");
                    }
                }
            }
        }
    }

    #[test]
    fn what_was_found_for_another_app_changes_nothing() {
        let state = state(UNKNOWN, false);
        let shown = present(&state, true, &known("com.example.other", Lookup::Found));
        assert_eq!(shown.source.as_deref(), Some(UNKNOWN));
        assert_eq!(shown.title.as_deref(), Some(UNKNOWN));
        assert_eq!(shown.picture, Picture::AndroidTv);
    }

    #[test]
    fn a_cast_image_wins_over_the_icon_and_a_hidden_session_shows_the_icon() {
        let apps = Apps::built_in();
        let mut state = state(UNKNOWN, true);
        let known = known(UNKNOWN, Lookup::Found);
        let shown = present(&state, true, &known);
        assert_eq!(shown.picture, Picture::Media(MEDIA.to_owned()));
        assert_eq!(shown.icon.as_deref(), Some(ICON), "the next picture");
        state.cast_lost(&apps);
        assert_eq!(
            present(&state, true, &known).picture,
            Picture::Icon(ICON.to_owned())
        );
        assert_eq!(present(&state, false, &known).picture, Picture::AndroidTv);
    }

    #[test]
    fn the_presented_name_replaces_source_and_title() {
        let state = state(UNKNOWN, false);
        let shown = present(&state, true, &known(UNKNOWN, Lookup::Found));
        let applied = shown.apply(&state);
        assert_eq!(applied.source.as_deref(), Some("Store name"));
        assert_eq!(applied.title.as_deref(), Some("Store name"));
        assert_eq!(applied.state, state.state);
    }

    /// `state` on a SHIELD whose source list names `com.example.unknown` `Example`, Plex by a
    /// name of its own and Netflix as the tables do.
    fn on_shield(mut state: PlayerState) -> PlayerState {
        let listed = InstalledApps::of_names([
            (UNKNOWN.to_owned(), "Example".to_owned()),
            (PLEX.to_owned(), "Plex: Movies & TV".to_owned()),
            (NETFLIX.to_owned(), "Netflix".to_owned()),
        ]);
        state.set_shield_apps(Arc::new(listed), &Apps::built_in());
        state
    }

    /// Task 5.3 of the change shield-apps: the name of the SHIELD's list first, before the
    /// tables, the name found on the internet and the package, with and without the option.
    #[test]
    fn an_app_of_a_shields_list_is_named_by_the_list() {
        for option in [false, true] {
            for lookup in [Lookup::Nothing, Lookup::Found] {
                for (package, name) in [
                    (UNKNOWN, "Example"),
                    (PLEX, "Plex: Movies & TV"),
                    (NETFLIX, "Netflix"),
                ] {
                    let case = format!("{option} {lookup:?} {package}");
                    let state = on_shield(state(package, false));
                    let shown = present(&state, option, &known(package, lookup));
                    assert_eq!(shown.source.as_deref(), Some(name), "{case}");
                    assert_eq!(shown.title.as_deref(), Some(name), "{case}");
                    let applied = shown.apply(&state);
                    assert_eq!(applied.source.as_deref(), Some(name), "{case}");
                }
            }
        }
    }

    /// An app that is not in the SHIELD's list is named as on any TV; the home screen is never
    /// in it.
    #[test]
    fn an_app_outside_a_shields_list_is_named_as_on_any_tv() {
        let other = on_shield(state("com.example.other", false));
        assert_eq!(
            present(&other, true, &known("com.example.other", Lookup::Found))
                .source
                .as_deref(),
            Some("Store name")
        );
        assert_eq!(
            present(&other, false, &Known::new()).source.as_deref(),
            Some("com.example.other")
        );
        let disney = on_shield(state("com.disney.disneyplus", false));
        assert_eq!(
            present(&disney, false, &Known::new()).source.as_deref(),
            Some("Disney+")
        );
        let home = on_shield(state(HOME, false));
        let shown = present(&home, true, &Known::new());
        assert_eq!(shown.source.as_deref(), Some("Android TV"));
        assert_eq!(shown.title, None);
    }

    /// Task 4.5 of the change adb-features: an app of ADB's list has the name of the list, also the
    /// one with an addition; any other app and the home screen are named as on any TV; and on a
    /// SHIELD the SHIELD's names count.
    #[test]
    fn an_app_of_adbs_list_is_named_by_the_list_after_the_shields() {
        let lists = Lists {
            apps: InstalledApps::of_names([
                (UNKNOWN.to_owned(), "Example".to_owned()),
                (PLEX.to_owned(), "TV".to_owned()),
                ("a.b".to_owned(), "TV".to_owned()),
            ]),
            ..Lists::default()
        };
        let lists = Arc::new(lists);
        for option in [false, true] {
            for (package, name) in [
                (UNKNOWN, "Example"),
                (PLEX, "TV (com.plexapp.android)"),
                (NETFLIX, "Netflix"),
            ] {
                let mut state = state(package, false);
                state.set_adb_lists(lists.clone(), &Apps::built_in());
                let shown = present(&state, option, &known(package, Lookup::Found));
                assert_eq!(shown.source.as_deref(), Some(name));
                assert_eq!(shown.title.as_deref(), Some(name));
            }
        }
        let apps = Apps::built_in();
        let mut home = state(HOME, false);
        home.set_adb_lists(lists.clone(), &apps);
        let shown = present(&home, false, &Known::new());
        assert_eq!(shown.source.as_deref(), Some("Android TV"));
        assert_eq!(shown.title, None);
        // The title of the played media stays.
        let mut casting = state(UNKNOWN, true);
        casting.set_adb_lists(lists.clone(), &apps);
        let shown = present(&casting, false, &Known::new());
        assert_eq!(shown.source.as_deref(), Some("Example"));
        assert_eq!(shown.title.as_deref(), Some("Video"));
        let mut shield = on_shield(state(PLEX, false));
        shield.set_adb_lists(lists, &apps);
        let shown = present(&shield, false, &Known::new());
        assert_eq!(shown.source.as_deref(), Some("Plex: Movies & TV"));
    }

    /// The title of the played media stays; the source is the list's name.
    #[test]
    fn a_shield_app_with_media_keeps_the_media_title() {
        let state = on_shield(state(UNKNOWN, true));
        let shown = present(&state, false, &Known::new());
        assert_eq!(shown.source.as_deref(), Some("Example"));
        assert_eq!(shown.title.as_deref(), Some("Video"));
    }

    /// Task 5.4 of the change shield-apps: without a kept banner, a SHIELD app shows the
    /// pictures of any app: the media image, then the icon with the option, then the Android TV
    /// image.
    #[test]
    fn a_shield_app_shows_the_pictures_of_any_app() {
        let known = known(UNKNOWN, Lookup::Found);
        let casting = on_shield(state(UNKNOWN, true));
        let shown = present(&casting, true, &known);
        assert_eq!(shown.picture, Picture::Media(MEDIA.to_owned()));
        assert_eq!(shown.icon.as_deref(), Some(ICON));
        let plain = on_shield(state(UNKNOWN, false));
        assert_eq!(
            present(&plain, true, &known).picture,
            Picture::Icon(ICON.to_owned())
        );
        assert_eq!(present(&plain, false, &known).picture, Picture::AndroidTv);
    }

    /// Task 7.4 of the change shield-apps; `shield-apps` "App with a banner", "Media image
    /// first"; `app-metadata` "A SHIELD's banner first": a kept banner comes after the media
    /// image and before the icon, with and without the option; only for the app in front.
    #[test]
    fn a_kept_banner_comes_after_the_media_image_and_before_the_icon() {
        let with_banner = |state: PlayerState| {
            let mut state = on_shield(state);
            let listed = (**state.shield_apps()).clone();
            let banners = [UNKNOWN.to_owned(), "com.example.gone".to_owned()];
            let listed = listed.with_banners(&banners.into_iter().collect());
            state.set_shield_apps(Arc::new(listed), &Apps::built_in());
            state
        };
        let known = known(UNKNOWN, Lookup::Found);
        let casting = with_banner(state(UNKNOWN, true));
        let shown = present(&casting, true, &known);
        assert_eq!(shown.picture, Picture::Media(MEDIA.to_owned()));
        assert_eq!(shown.banner.as_deref(), Some(UNKNOWN));
        assert_eq!(shown.icon.as_deref(), Some(ICON));
        let plain = with_banner(state(UNKNOWN, false));
        for option in [true, false] {
            let shown = present(&plain, option, &known);
            assert_eq!(
                shown.picture,
                Picture::Banner(UNKNOWN.to_owned()),
                "{option}"
            );
            assert_eq!(shown.icon.is_some(), option);
        }
        // Another app of the list has no kept banner.
        let plex = with_banner(state(PLEX, false));
        let shown = present(&plex, false, &Known::new());
        assert_eq!(shown.picture, Picture::AndroidTv);
        assert_eq!(shown.banner, None);
    }

    #[test]
    fn the_android_tv_image_is_a_png_the_sdk_reads_within_480_by_480() {
        let image = ucr_integration::artwork::Image::from_bytes(ANDROID_TV).expect("an image");
        assert_eq!(image.format(), ucr_integration::artwork::ImageFormat::Png);
        assert!(image.size().width <= 480 && image.size().height <= 480);
    }
}

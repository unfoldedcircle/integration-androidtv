//! What the media-player entity shows of the foreground app: its name and its picture, from the
//! state the device task publishes, the TV's option "app names and icons from the internet" and
//! what the lookup service found (design D8 of the change app-metadata). Pure.
//!
//! The name follows `app-launching`: the tables of the driver, then the name found on the
//! internet, then the package. The picture follows one order for every state: the image of the
//! played media (Google Cast, design D11 of the change cast-media-info), the app icon, the Android
//! TV image of the driver.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use super::state::{Naming, PlayerState};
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
    /// The icon of the app that applies, the next picture after a media image; `None` for the
    /// Android TV image.
    pub icon: Option<String>,
}

/// What the entity shows for `state`, with the TV's option `option` and what was found `known`.
/// Nothing of `known` is used without the option, and only what was found for the app in the
/// foreground now.
#[must_use]
pub fn present(state: &PlayerState, option: bool, known: &Known) -> Presented {
    let foreground = state.foreground.as_ref();
    let found: Option<&Found> = foreground
        .filter(|_| option)
        .filter(|app| app.kind == Kind::App)
        .and_then(|app| known.found(&app.package));
    let found_name = foreground
        .filter(|app| app.naming == Naming::Package)
        .and(found)
        .map(|found| found.name.clone());
    let source = found_name.clone().or_else(|| state.source.clone());
    let title = match &found_name {
        Some(name) if state.title_by_app() => Some(name.clone()),
        _ => state.title.clone(),
    };
    let icon = found.and_then(|found| found.icon.clone());
    let picture = match (&state.image, &icon) {
        (Some(image), _) => Picture::Media(image.clone()),
        (None, Some(icon)) => Picture::Icon(icon.clone()),
        (None, None) => Picture::AndroidTv,
    };
    Presented {
        source,
        title,
        picture,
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
    use std::time::{Duration, Instant, SystemTime};

    use google_cast::api::{
        App, CastState, Media, MediaStatus, Metadata, PlayerState as Player, ReceiverStatus,
    };

    use super::*;
    use crate::apps::Apps;
    use crate::device::machine::Report;
    use crate::entities::cast::Moment;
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

    #[test]
    fn the_android_tv_image_is_a_png_the_sdk_reads_within_480_by_480() {
        let image = ucr_integration::artwork::Image::from_bytes(ANDROID_TV).expect("an image");
        assert_eq!(image.format(), ucr_integration::artwork::ImageFormat::Png);
        assert!(image.size().width <= 480 && image.size().height <= 480);
    }
}

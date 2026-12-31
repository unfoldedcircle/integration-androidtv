//! The receiver status and the media status, read from the JSON payload (design D8, D9).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Both are plain data. A value that is absent or of another JSON type than expected is no
//! value; nothing is filled in with a default. The `Debug` of the media status prints image
//! addresses without query and fragment, so a log does not carry the token an address can hold
//! (design D14).

use std::fmt;

use serde_json::{Map, Value};

use crate::NS_MEDIA;

/// What the receiver reports about itself in a `RECEIVER_STATUS` (design D9).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReceiverStatus {
    /// The running app: the first of `applications`, as in the parent; `None` when none runs.
    pub app: Option<App>,
    /// The volume of the receiver.
    pub volume: Volume,
    /// Whether the receiver's HDMI input is the active one (`isActiveInput`).
    pub active_input: Option<bool>,
    /// Whether the receiver is in standby (`isStandBy`).
    pub standby: Option<bool>,
}

/// An app that runs on the receiver.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct App {
    /// The app's id (`appId`), for example `CC1AD845`.
    pub app_id: Option<String>,
    /// The app's name (`displayName`).
    pub display_name: Option<String>,
    /// The namespaces the app talks on (the `name` of each of `namespaces`).
    pub namespaces: Vec<String>,
    /// The session of the app (`sessionId`).
    pub session_id: Option<String>,
    /// Where messages to the app go (`transportId`).
    pub transport_id: Option<String>,
    /// What the app says it does (`statusText`).
    pub status_text: Option<String>,
}

/// The volume of the receiver.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Volume {
    /// The level, from 0 to 1 of the full range (`level`). `None` when the receiver reports none,
    /// as when an audio system controls the volume.
    pub level: Option<f64>,
    /// Whether the sound is muted (`muted`).
    pub muted: Option<bool>,
    /// How the volume can be controlled (`controlType`).
    pub control_type: Option<ControlType>,
    /// The step of the receiver's own volume keys, as a fraction of the full range
    /// (`stepInterval`).
    pub step_interval: Option<f64>,
}

/// How the volume of the receiver can be controlled (`controlType`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlType {
    /// The level can be set (`attenuation`).
    Attenuation,
    /// The level cannot be changed (`fixed`).
    Fixed,
    /// The level is the system volume of the device (`master`).
    Master,
    /// A control type this crate does not know, as reported.
    Other(String),
}

/// The state of the player (`playerState`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerState {
    /// Nothing plays (`IDLE`); the idle reason says why.
    Idle,
    /// Media plays (`PLAYING`).
    Playing,
    /// Media is paused (`PAUSED`).
    Paused,
    /// Media is loading (`BUFFERING`).
    Buffering,
    /// A state this crate does not know, as reported.
    Other(String),
}

/// The kind of media (`metadataType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataType {
    /// Generic media (0).
    Generic,
    /// A movie (1).
    Movie,
    /// An episode of a series (2).
    TvShow,
    /// A music track (3).
    MusicTrack,
    /// A photo (4).
    Photo,
    /// A type this crate does not know, as reported.
    Other(i64),
}

/// What the player of the followed app reports, merged from its `MEDIA_STATUS` messages
/// (design D8).
///
/// A message holds only what changed; [`MediaStatus::merge`] keeps the rest.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaStatus {
    /// The state of the player.
    pub player_state: Option<PlayerState>,
    /// The position in seconds, at the time of the message (`currentTime`).
    pub current_time: Option<f64>,
    /// How fast the position moves on while the player plays (`playbackRate`): 1 is normal speed. An
    /// app such as YouTube plays at 0 until the video has loaded after a seek.
    pub playback_rate: Option<f64>,
    /// Why the player is idle (`idleReason`), for example `FINISHED`; only in the message that
    /// says so.
    pub idle_reason: Option<String>,
    /// The media session a seek has to name (`mediaSessionId`).
    pub media_session_id: Option<i64>,
    /// The commands the player supports, as the bit mask of the protocol
    /// (`supportedMediaCommands`).
    pub supported_media_commands: Option<u64>,
    /// The length of the media in seconds (`duration`).
    pub duration: Option<f64>,
    /// What plays.
    pub metadata: Option<Metadata>,
}

/// What plays (`metadata` of the media), replaced as a whole by a message that has it.
#[derive(Clone, PartialEq, Default)]
pub struct Metadata {
    /// The kind of media.
    pub metadata_type: Option<MetadataType>,
    /// The title.
    pub title: Option<String>,
    /// The artist.
    pub artist: Option<String>,
    /// The album (`albumName`).
    pub album_name: Option<String>,
    /// The addresses of the images (the `url` of each of `images`), in the order reported.
    pub images: Vec<String>,
}

impl ReceiverStatus {
    /// Reads the receiver status from the payload of a `RECEIVER_STATUS`.
    #[must_use]
    pub fn parse(payload: &Map<String, Value>) -> Self {
        let empty = Map::new();
        let status = object(payload, "status").unwrap_or(&empty);
        let volume = object(status, "volume").unwrap_or(&empty);
        let app = match status.get("applications") {
            Some(Value::Array(apps)) => apps.first().and_then(Value::as_object).map(App::parse),
            _ => None,
        };
        Self {
            app,
            volume: Volume {
                level: number(volume, "level"),
                muted: boolean(volume, "muted"),
                control_type: volume
                    .get("controlType")
                    .and_then(Value::as_str)
                    .map(ControlType::from),
                step_interval: number(volume, "stepInterval"),
            },
            active_input: boolean(status, "isActiveInput"),
            standby: boolean(status, "isStandBy"),
        }
    }
}

impl App {
    fn parse(app: &Map<String, Value>) -> Self {
        let namespaces = match app.get("namespaces") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| item.get("name").and_then(Value::as_str))
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        Self {
            app_id: text(app, "appId"),
            display_name: text(app, "displayName"),
            namespaces,
            session_id: text(app, "sessionId"),
            transport_id: text(app, "transportId"),
            status_text: text(app, "statusText"),
        }
    }

    /// Whether the app talks on the media namespace, so that the client can follow it.
    #[must_use]
    pub fn has_media(&self) -> bool {
        self.namespaces.iter().any(|ns| ns == NS_MEDIA)
    }
}

impl MediaStatus {
    /// Whether the player has media: it plays, is paused or loads.
    #[must_use]
    pub fn is_active(&self) -> bool {
        matches!(
            self.player_state,
            Some(PlayerState::Playing | PlayerState::Paused | PlayerState::Buffering)
        )
    }

    /// Whether the payload of a `MEDIA_STATUS` names no media session.
    pub(crate) fn is_none(payload: &Map<String, Value>) -> bool {
        let status = payload.get("status").and_then(Value::as_array);
        status.is_some_and(Vec::is_empty)
    }

    /// Whether the payload of a `MEDIA_STATUS` has a position.
    pub(crate) fn has_position(payload: &Map<String, Value>) -> bool {
        let first = payload.get("status").and_then(|status| status.get(0));
        first.is_some_and(|status| status.get("currentTime").is_some_and(Value::is_number))
    }

    /// Merges the payload of a `MEDIA_STATUS` into this status, as the parent's
    /// `MediaStatus.update` does (design D8).
    ///
    /// - Without a first entry in `status`, nothing changes.
    /// - A field that is absent, or of another JSON type, keeps its value; `null` clears it.
    /// - `idleReason` is cleared when it is absent.
    /// - The media is `media`, or `extendedStatus.media` when that is absent or empty. Its
    ///   `metadata` replaces the known one as a whole, so a value the new one does not hold is
    ///   gone; without `metadata` the known one stays.
    pub fn merge(&mut self, payload: &Map<String, Value>) {
        let Some(status) = payload
            .get("status")
            .and_then(Value::as_array)
            .and_then(|s| s.first())
            .and_then(Value::as_object)
        else {
            return;
        };
        let media =
            media_of(status).or_else(|| object(status, "extendedStatus").and_then(media_of));

        update(&mut self.player_state, status, "playerState", |v| {
            v.as_str().map(PlayerState::from)
        });
        update(&mut self.current_time, status, "currentTime", Value::as_f64);
        update(
            &mut self.playback_rate,
            status,
            "playbackRate",
            Value::as_f64,
        );
        update(
            &mut self.media_session_id,
            status,
            "mediaSessionId",
            Value::as_i64,
        );
        update(
            &mut self.supported_media_commands,
            status,
            "supportedMediaCommands",
            Value::as_u64,
        );
        self.idle_reason = text(status, "idleReason");
        if let Some(media) = media {
            update(&mut self.duration, media, "duration", Value::as_f64);
            update(&mut self.metadata, media, "metadata", |v| {
                v.as_object().map(Metadata::parse)
            });
        }
    }
}

impl Metadata {
    fn parse(metadata: &Map<String, Value>) -> Self {
        let images = match metadata.get("images") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| item.get("url").and_then(Value::as_str))
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        Self {
            metadata_type: metadata
                .get("metadataType")
                .and_then(Value::as_i64)
                .map(MetadataType::from),
            title: text(metadata, "title"),
            artist: text(metadata, "artist"),
            album_name: text(metadata, "albumName"),
            images,
        }
    }
}

/// Image addresses without userinfo, query and fragment (design D14).
impl fmt::Debug for Metadata {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let images: Vec<String> = self.images.iter().map(|url| redact(url)).collect();
        f.debug_struct("Metadata")
            .field("metadata_type", &self.metadata_type)
            .field("title", &self.title)
            .field("artist", &self.artist)
            .field("album_name", &self.album_name)
            .field("images", &images)
            .finish()
    }
}

/// An address without what can hold a secret: the userinfo, the query and the fragment.
fn redact(url: &str) -> String {
    let url = &url[..url.find(['?', '#']).unwrap_or(url.len())];
    if let Some((scheme, rest)) = url.split_once("://") {
        let authority = &rest[..rest.find('/').unwrap_or(rest.len())];
        if let Some(at) = authority.rfind('@') {
            return format!("{scheme}://{}", &rest[at + 1..]);
        }
    }
    url.to_owned()
}

impl From<&str> for ControlType {
    fn from(value: &str) -> Self {
        match value {
            "attenuation" => Self::Attenuation,
            "fixed" => Self::Fixed,
            "master" => Self::Master,
            other => Self::Other(other.to_owned()),
        }
    }
}

impl From<&str> for PlayerState {
    fn from(value: &str) -> Self {
        match value {
            "IDLE" => Self::Idle,
            "PLAYING" => Self::Playing,
            "PAUSED" => Self::Paused,
            "BUFFERING" => Self::Buffering,
            other => Self::Other(other.to_owned()),
        }
    }
}

impl From<i64> for MetadataType {
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Generic,
            1 => Self::Movie,
            2 => Self::TvShow,
            3 => Self::MusicTrack,
            4 => Self::Photo,
            other => Self::Other(other),
        }
    }
}

/// The media object of a status entry, when it is one and not empty (the parent's
/// `status.get("media") or {}`).
fn media_of(map: &Map<String, Value>) -> Option<&Map<String, Value>> {
    object(map, "media").filter(|media| !media.is_empty())
}

/// Sets `field` from `key` of `map`: kept when the key is absent or of another type, cleared on
/// `null`.
fn update<T>(
    field: &mut Option<T>,
    map: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
) {
    match map.get(key) {
        None => {}
        Some(Value::Null) => *field = None,
        Some(value) => {
            if let Some(value) = read(value) {
                *field = Some(value);
            }
        }
    }
}

fn object<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    map.get(key).and_then(Value::as_object)
}

fn text(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn number(map: &Map<String, Value>, key: &str) -> Option<f64> {
    map.get(key).and_then(Value::as_f64)
}

fn boolean(map: &Map<String, Value>, key: &str) -> Option<bool> {
    map.get(key).and_then(Value::as_bool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => panic!("the test payload is an object"),
        }
    }

    fn receiver(status: Value) -> ReceiverStatus {
        ReceiverStatus::parse(&map(json!({"type": "RECEIVER_STATUS", "status": status})))
    }

    fn media(statuses: &[Value]) -> MediaStatus {
        let mut status = MediaStatus::default();
        for payload in statuses {
            status.merge(&map(payload.clone()));
        }
        status
    }

    fn entry(entry: Value) -> Value {
        json!({"type": "MEDIA_STATUS", "status": [entry]})
    }

    /// A receiver status as an Android TV sends it, with the field names the parent reads.
    fn full_receiver() -> Value {
        json!({
            "applications": [{
                "appId": "CA5E8412",
                "displayName": "Netflix",
                "iconUrl": "https://example.com/icon.png",
                "isIdleScreen": false,
                "namespaces": [
                    {"name": "urn:x-cast:com.google.cast.debugoverlay"},
                    {"name": NS_MEDIA},
                ],
                "sessionId": "s1",
                "statusText": "Netflix",
                "transportId": "t1",
            }, {
                "appId": "E8C28D3C",
                "displayName": "Backdrop",
                "namespaces": [],
                "sessionId": "s2",
                "transportId": "t2",
            }],
            "isActiveInput": true,
            "isStandBy": false,
            "volume": {"controlType": "attenuation", "level": 0.25, "muted": false, "stepInterval": 0.05},
        })
    }

    #[test]
    fn a_receiver_status_takes_the_first_app_and_the_volume() {
        let status = receiver(full_receiver());
        let app = status.app.as_ref().expect("an app");
        assert_eq!(app.app_id.as_deref(), Some("CA5E8412"));
        assert_eq!(app.display_name.as_deref(), Some("Netflix"));
        assert_eq!(
            app.namespaces,
            vec![
                "urn:x-cast:com.google.cast.debugoverlay".to_owned(),
                NS_MEDIA.to_owned()
            ]
        );
        assert!(app.has_media());
        assert_eq!(app.session_id.as_deref(), Some("s1"));
        assert_eq!(app.transport_id.as_deref(), Some("t1"));
        assert_eq!(app.status_text.as_deref(), Some("Netflix"));
        assert_eq!(
            status.volume,
            Volume {
                level: Some(0.25),
                muted: Some(false),
                control_type: Some(ControlType::Attenuation),
                step_interval: Some(0.05),
            }
        );
        assert_eq!(status.active_input, Some(true));
        assert_eq!(status.standby, Some(false));
    }

    #[test]
    fn an_absent_or_mistyped_receiver_value_is_no_value() {
        // (status, what is expected)
        let none = ReceiverStatus::default();
        let cases = [
            // No status at all, or not an object.
            (json!(null), none.clone()),
            (json!([]), none.clone()),
            (json!({}), none.clone()),
            // Without applications, or with an empty or mistyped list: no app.
            (json!({"applications": []}), none.clone()),
            (json!({"applications": {"appId": "X"}}), none.clone()),
            (json!({"applications": ["X"]}), none.clone()),
            // A volume without level is no level, not the parent's 1.0; nor muted false.
            (json!({"volume": {}}), none.clone()),
            (
                json!({"volume": {"level": "0.5", "muted": 0, "controlType": 1, "stepInterval": "x"}}),
                none.clone(),
            ),
            // Standby and input are not filled in either (the parent assumes standby).
            (
                json!({"isStandBy": "false", "isActiveInput": null}),
                none.clone(),
            ),
            // A level of 1 as an integer is a level.
            (
                json!({"volume": {"level": 1}}),
                ReceiverStatus {
                    volume: Volume {
                        level: Some(1.0),
                        ..Volume::default()
                    },
                    ..ReceiverStatus::default()
                },
            ),
        ];
        for (status, expected) in cases {
            assert_eq!(receiver(status.clone()), expected, "{status}");
        }
        let no_status = ReceiverStatus::parse(&map(json!({"type": "RECEIVER_STATUS"})));
        assert_eq!(no_status, none);
    }

    #[test]
    fn an_app_keeps_what_it_reports_and_drops_what_is_mistyped() {
        let status = receiver(json!({"applications": [{
            "appId": 7,
            "displayName": "YouTube",
            "namespaces": [{"name": NS_MEDIA}, {"name": 3}, "x", {}],
            "transportId": null,
        }]}));
        assert_eq!(
            status.app,
            Some(App {
                display_name: Some("YouTube".to_owned()),
                namespaces: vec![NS_MEDIA.to_owned()],
                ..App::default()
            })
        );

        let status = receiver(json!({"applications": [{"appId": "E8C28D3C", "namespaces": "x"}]}));
        let app = status.app.expect("an app");
        assert!(!app.has_media(), "an app without the media namespace");
        assert!(app.namespaces.is_empty());
    }

    #[test]
    fn the_control_type_is_reported_as_it_is() {
        for (text, expected) in [
            ("attenuation", ControlType::Attenuation),
            ("fixed", ControlType::Fixed),
            ("master", ControlType::Master),
            ("other", ControlType::Other("other".to_owned())),
        ] {
            let status = receiver(json!({"volume": {"controlType": text}}));
            assert_eq!(status.volume.control_type, Some(expected));
        }
    }

    /// The status of a song, as the media namespace reports it.
    fn song() -> Value {
        entry(json!({
            "mediaSessionId": 1,
            "playerState": "PLAYING",
            "currentTime": 12.5,
            "playbackRate": 1,
            "supportedMediaCommands": 274_447,
            "media": {
                "contentId": "secret-id",
                "duration": 215.4,
                "metadata": {
                    "metadataType": 3,
                    "title": "Song",
                    "artist": "Band",
                    "albumName": "Record",
                    "images": [{"url": "https://img.example.com/a.jpg"}, {"url": 1}, {"url": "b.jpg"}],
                },
            },
        }))
    }

    fn song_status() -> MediaStatus {
        MediaStatus {
            player_state: Some(PlayerState::Playing),
            current_time: Some(12.5),
            playback_rate: Some(1.0),
            idle_reason: None,
            media_session_id: Some(1),
            supported_media_commands: Some(274_447),
            duration: Some(215.4),
            metadata: Some(Metadata {
                metadata_type: Some(MetadataType::MusicTrack),
                title: Some("Song".to_owned()),
                artist: Some("Band".to_owned()),
                album_name: Some("Record".to_owned()),
                images: vec![
                    "https://img.example.com/a.jpg".to_owned(),
                    "b.jpg".to_owned(),
                ],
            }),
        }
    }

    #[test]
    fn a_media_status_is_read_field_by_field() {
        assert_eq!(media(&[song()]), song_status());
    }

    #[test]
    fn a_status_without_an_entry_changes_nothing() {
        for payload in [
            json!({"type": "MEDIA_STATUS", "status": []}),
            json!({"type": "MEDIA_STATUS"}),
            json!({"type": "MEDIA_STATUS", "status": null}),
            json!({"type": "MEDIA_STATUS", "status": {"playerState": "PAUSED"}}),
            json!({"type": "MEDIA_STATUS", "status": ["PAUSED"]}),
        ] {
            assert_eq!(
                media(&[song(), payload.clone()]),
                song_status(),
                "{payload}"
            );
        }
    }

    /// The spec scenario "A report with the position only" of `cast-media-info`.
    #[test]
    fn a_report_with_the_position_only_keeps_the_media() {
        let status = media(&[
            song(),
            entry(json!({"currentTime": 30, "mediaSessionId": 1})),
        ]);
        assert_eq!(
            status,
            MediaStatus {
                current_time: Some(30.0),
                ..song_status()
            }
        );
    }

    /// The spec scenario "Next item without an album" of `cast-media-info`.
    #[test]
    fn the_next_item_without_an_album_has_no_album() {
        let next = entry(json!({
            "media": {"metadata": {"metadataType": 3, "title": "Next", "artist": "Band"}},
        }));
        let status = media(&[song(), next]);
        let metadata = status.metadata.expect("metadata");
        assert_eq!(metadata.title.as_deref(), Some("Next"));
        assert_eq!(metadata.album_name, None);
        assert!(
            metadata.images.is_empty(),
            "the images of the song before are gone"
        );
        assert_eq!(
            status.duration,
            Some(215.4),
            "a duration that is absent is kept"
        );
    }

    #[test]
    fn the_idle_reason_is_cleared_when_absent() {
        let status = media(&[
            song(),
            entry(json!({"playerState": "IDLE", "idleReason": "FINISHED"})),
        ]);
        assert_eq!(status.player_state, Some(PlayerState::Idle));
        assert_eq!(status.idle_reason.as_deref(), Some("FINISHED"));

        let status = media(&[
            song(),
            entry(json!({"playerState": "IDLE", "idleReason": "FINISHED"})),
            entry(json!({"playerState": "BUFFERING"})),
        ]);
        assert_eq!(status.player_state, Some(PlayerState::Buffering));
        assert_eq!(status.idle_reason, None);
    }

    #[test]
    fn the_media_of_the_extended_status_is_used_when_media_is_absent() {
        let extended = |media_field: Option<Value>| {
            let mut status = json!({
                "playerState": "BUFFERING",
                "extendedStatus": {
                    "playerState": "LOADING",
                    "media": {"duration": 60, "metadata": {"title": "Loading"}},
                },
            });
            if let Some(media) = media_field {
                status["media"] = media;
            }
            entry(status)
        };
        for media_field in [None, Some(json!({})), Some(json!(null))] {
            let status = media(&[song(), extended(media_field.clone())]);
            let metadata = status.metadata.expect("metadata");
            assert_eq!(
                metadata.title.as_deref(),
                Some("Loading"),
                "{media_field:?}"
            );
            assert_eq!(status.duration, Some(60.0));
            assert_eq!(status.player_state, Some(PlayerState::Buffering));
        }

        // The media of the entry wins over the extended status.
        let status = media(&[extended(Some(json!({"metadata": {"title": "Own"}})))]);
        assert_eq!(
            status.metadata.and_then(|m| m.title).as_deref(),
            Some("Own")
        );
        assert_eq!(status.duration, None);
    }

    #[test]
    fn an_unknown_player_state_is_kept_as_text() {
        let status = media(&[entry(json!({"playerState": "LOADING"}))]);
        assert_eq!(
            status.player_state,
            Some(PlayerState::Other("LOADING".to_owned()))
        );
        for (text, state) in [
            ("IDLE", PlayerState::Idle),
            ("PLAYING", PlayerState::Playing),
            ("PAUSED", PlayerState::Paused),
            ("BUFFERING", PlayerState::Buffering),
        ] {
            let status = media(&[entry(json!({"playerState": text}))]);
            assert_eq!(status.player_state, Some(state));
        }
    }

    #[test]
    fn a_mistyped_value_is_kept_and_null_clears_it() {
        let mistyped = entry(json!({
            "playerState": 1,
            "currentTime": "40",
            "playbackRate": "0",
            "mediaSessionId": "2",
            "supportedMediaCommands": -1,
            "media": {"duration": "1", "metadata": "Other song"},
        }));
        assert_eq!(media(&[song(), mistyped]), song_status());

        let null = entry(json!({
            "playerState": null,
            "currentTime": null,
            "playbackRate": null,
            "mediaSessionId": null,
            "supportedMediaCommands": null,
            "media": {"duration": null, "metadata": null},
        }));
        assert_eq!(media(&[song(), null]), MediaStatus::default());
    }

    #[test]
    fn the_metadata_type_is_mapped() {
        for (number, kind) in [
            (0, MetadataType::Generic),
            (1, MetadataType::Movie),
            (2, MetadataType::TvShow),
            (3, MetadataType::MusicTrack),
            (4, MetadataType::Photo),
            (9, MetadataType::Other(9)),
        ] {
            let status = media(&[entry(
                json!({"media": {"metadata": {"metadataType": number}}}),
            )]);
            assert_eq!(status.metadata.and_then(|m| m.metadata_type), Some(kind));
        }
    }

    #[test]
    fn debug_prints_image_addresses_without_secrets() {
        let payload = entry(json!({
            "media": {"metadata": {
                "title": "Movie",
                "images": [
                    {"url": "http://192.168.1.2:32400/photo/:/transcode?width=400&X-Plex-Token=SECRET1"},
                    {"url": "https://user:SECRET2@img.example.com/b.jpg#SECRET3"},
                    {"url": "https://img.example.com/c.jpg"},
                ],
            }},
        }));
        let text = format!("{:?}", media(&[payload]));
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains("X-Plex-Token"), "{text}");
        assert!(
            text.contains("http://192.168.1.2:32400/photo/:/transcode\""),
            "{text}"
        );
        assert!(text.contains("https://img.example.com/b.jpg\""), "{text}");
        assert!(text.contains("https://img.example.com/c.jpg\""), "{text}");
        assert!(text.contains("Movie"), "titles stay readable: {text}");
    }

    #[test]
    fn an_address_keeps_scheme_host_and_path() {
        for (url, expected) in [
            ("https://h/p?q=1#f", "https://h/p"),
            ("https://u:p@h:8/p/a@b", "https://h:8/p/a@b"),
            ("https://h?q", "https://h"),
            ("/relative?q", "/relative"),
            ("", ""),
        ] {
            assert_eq!(redact(url), expected, "{url}");
        }
    }

    mod properties {
        use super::super::{MediaStatus, ReceiverStatus};
        use crate::NS_MEDIA;
        use proptest::prelude::*;
        use serde_json::{Map, Number, Value};

        const KEYS: &[&str] = &[
            "status",
            "applications",
            "volume",
            "level",
            "muted",
            "controlType",
            "stepInterval",
            "isActiveInput",
            "isStandBy",
            "appId",
            "displayName",
            "namespaces",
            "name",
            "sessionId",
            "transportId",
            "statusText",
            "playerState",
            "currentTime",
            "playbackRate",
            "idleReason",
            "mediaSessionId",
            "supportedMediaCommands",
            "media",
            "extendedStatus",
            "duration",
            "metadata",
            "metadataType",
            "title",
            "artist",
            "albumName",
            "images",
            "url",
            "type",
            "requestId",
        ];
        const TEXTS: &[&str] = &[
            "",
            "PLAYING",
            "PAUSED",
            "IDLE",
            "BUFFERING",
            "LOADING",
            "FINISHED",
            "attenuation",
            "fixed",
            NS_MEDIA,
            "t1",
            "s1",
            "https://h/p?X-Plex-Token=x",
        ];

        fn object(entries: Vec<(&'static str, Value)>) -> Value {
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v))
                    .collect(),
            )
        }

        /// Any JSON value, with the keys and texts the parsers look for.
        fn any_json() -> impl Strategy<Value = Value> {
            let leaf = prop_oneof![
                Just(Value::Null),
                any::<bool>().prop_map(Value::Bool),
                any::<i64>().prop_map(Value::from),
                any::<u64>().prop_map(Value::from),
                any::<f64>().prop_filter_map("finite", |f| Number::from_f64(f).map(Value::Number)),
                prop::sample::select(TEXTS).prop_map(Value::from),
            ];
            leaf.prop_recursive(5, 64, 6, |inner| {
                prop_oneof![
                    prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                    prop::collection::vec((prop::sample::select(KEYS), inner), 0..6)
                        .prop_map(object),
                ]
            })
        }

        /// An object with some of `keys`, each with a value of `value`.
        fn fields(
            keys: &'static [&'static str],
            value: BoxedStrategy<Value>,
        ) -> BoxedStrategy<Value> {
            prop::collection::vec((prop::sample::select(keys), value), 0..keys.len() + 1)
                .prop_map(object)
                .boxed()
        }

        /// A `MEDIA_STATUS` payload: mostly well formed, with values that are absent, `null`,
        /// of the wrong type or arbitrary.
        fn media_payload() -> impl Strategy<Value = Map<String, Value>> {
            let metadata = fields(
                &["metadataType", "title", "artist", "albumName", "images"],
                any_json().boxed(),
            );
            let media = fields(
                &["duration", "metadata", "contentId"],
                prop_oneof![any_json(), metadata].boxed(),
            );
            let extended = fields(
                &["media", "playerState"],
                prop_oneof![any_json(), media.clone()].boxed(),
            );
            let entry = fields(
                &[
                    "playerState",
                    "currentTime",
                    "playbackRate",
                    "idleReason",
                    "mediaSessionId",
                    "supportedMediaCommands",
                    "media",
                    "extendedStatus",
                ],
                prop_oneof![any_json(), media, extended].boxed(),
            );
            let status = prop_oneof![
                1 => any_json(),
                4 => prop::collection::vec(prop_oneof![4 => entry, 1 => any_json()], 0..3).prop_map(Value::Array),
            ];
            status.prop_map(|status| {
                let mut payload = Map::new();
                payload.insert("type".to_owned(), Value::from("MEDIA_STATUS"));
                payload.insert("status".to_owned(), status);
                payload
            })
        }

        proptest! {
            /// Arbitrary JSON never panics the receiver status.
            #[test]
            fn status_receiver_parse_never_panics(payload in any_json()) {
                if let Value::Object(payload) = payload {
                    let _ = ReceiverStatus::parse(&payload);
                }
            }

            /// Arbitrary JSON never panics the merge.
            #[test]
            fn status_media_merge_never_panics(payload in any_json(), other in media_payload()) {
                let mut status = MediaStatus::default();
                status.merge(&other);
                if let Value::Object(payload) = payload {
                    status.merge(&payload);
                }
            }

            /// Merging a status into the status it made changes nothing.
            #[test]
            fn status_merging_a_status_twice_changes_nothing(
                before in media_payload(),
                payload in media_payload(),
            ) {
                let mut status = MediaStatus::default();
                status.merge(&before);
                status.merge(&payload);
                let once = status.clone();
                status.merge(&payload);
                prop_assert_eq!(status, once);
            }
        }
    }
}

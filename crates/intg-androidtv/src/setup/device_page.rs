//! The device page of "Configure a device" (design D7 of the change voice-by-support): what is
//! stored for a configured TV, shown read-only in every setup before the options page of the
//! advanced setup. Built from the stored TV alone, without I/O: it never connects to the TV, so
//! it shows the same whether the TV is on or off. A value that is not stored is left out.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use ucr_integration::Text;
use ucr_integration::i18n::Catalog;
use ucr_integration::setup::{Field, Form, SettingsContext};

use super::attention_key;
use super::texts::keys;
use crate::shield::setup::is_shield;
use crate::store::Tv;

/// The name of the page among the settings pages; the SDK shows it as `settings.device`.
pub const PAGE: &str = "device";

/// The ids of the fields of the device page.
pub mod field {
    /// The name of the TV.
    pub const NAME: &str = "name";
    /// The identifier of the TV, from its certificate.
    pub const IDENTIFIER: &str = "identifier";
    /// The address of the TV.
    pub const ADDRESS: &str = "address";
    /// The manufacturer.
    pub const MANUFACTURER: &str = "manufacturer";
    /// The model.
    pub const MODEL: &str = "model";
    /// The Android version.
    pub const OS_VERSION: &str = "os_version";
    /// The version of the Android TV Remote Service.
    pub const REMOTE_SERVICE_VERSION: &str = "remote_service_version";
    /// Whether the TV supports voice.
    pub const VOICE: &str = "voice";
    /// Whether the TV offers push-to-talk.
    pub const PUSH_TO_TALK: &str = "push_to_talk";
    /// The entities the driver offers for the TV.
    pub const ENTITIES: &str = "entities";
    /// Whether the apps of a SHIELD are paired.
    pub const SHIELD_APPS: &str = "shield_apps";
    /// Whether the TV knows the ADB key (design D12 of the change adb-features).
    pub const ADB: &str = "adb";
    /// Why the TV needs the user.
    pub const ATTENTION: &str = "attention";
    /// The note under the fields.
    pub const NOTE: &str = "note";
}

/// What a field of the device page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// A stored value, as it is stored: a name, an address or a version.
    Stored(String),
    /// A text of the catalog, by its key.
    Text(&'static str),
    /// Texts of the catalog, by their keys, shown as a list.
    Texts(Vec<&'static str>),
}

/// A field of the device page: its id, the key of its label and what it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The id of the field.
    pub id: &'static str,
    /// The key of its label in the catalog.
    pub label: &'static str,
    /// What it shows.
    pub shown: Shown,
}

/// The fields of the device page for `tv`, in their order (design D7 of the change
/// voice-by-support). A value that is not stored is left out, not shown empty.
#[must_use]
pub fn rows(tv: &Tv) -> Vec<Row> {
    let row = |id, label, shown| Row { id, label, shown };
    let stored = |id, label, value: &str| {
        (!value.is_empty()).then(|| row(id, label, Shown::Stored(value.to_owned())))
    };
    let mut rows = vec![
        row(
            field::NAME,
            keys::DEVICE_NAME,
            Shown::Stored(tv.name().to_owned()),
        ),
        row(
            field::IDENTIFIER,
            keys::DEVICE_IDENTIFIER,
            Shown::Stored(tv.id().to_owned()),
        ),
    ];
    rows.extend(
        [
            stored(field::ADDRESS, keys::DEVICE_ADDRESS, tv.address()),
            stored(
                field::MANUFACTURER,
                keys::DEVICE_MANUFACTURER,
                tv.manufacturer(),
            ),
            stored(field::MODEL, keys::DEVICE_MODEL, tv.model()),
            stored(field::OS_VERSION, keys::DEVICE_OS_VERSION, tv.os_version()),
            stored(
                field::REMOTE_SERVICE_VERSION,
                keys::DEVICE_REMOTE_SERVICE_VERSION,
                tv.remote_service_version(),
            ),
        ]
        .into_iter()
        .flatten(),
    );
    let supported = if tv.supports_voice() {
        keys::DEVICE_SUPPORTED
    } else {
        keys::DEVICE_NOT_SUPPORTED
    };
    rows.push(row(
        field::VOICE,
        keys::DEVICE_VOICE,
        Shown::Text(supported),
    ));
    if tv.supports_voice() {
        let offered = if tv.supports_push_to_talk() {
            keys::DEVICE_OFFERED
        } else {
            keys::DEVICE_NOT_OFFERED
        };
        rows.push(row(
            field::PUSH_TO_TALK,
            keys::DEVICE_PUSH_TO_TALK,
            Shown::Text(offered),
        ));
    }
    rows.push(row(
        field::ENTITIES,
        keys::DEVICE_ENTITIES,
        Shown::Texts(entities(tv)),
    ));
    if is_shield(tv) {
        let apps = match tv.shield() {
            Some(pairing) if pairing.needs_pairing() => keys::DEVICE_SHIELD_FORGOTTEN,
            Some(_) => keys::DEVICE_SHIELD_PAIRED,
            None => keys::DEVICE_SHIELD_NOT_PAIRED,
        };
        rows.push(row(
            field::SHIELD_APPS,
            keys::DEVICE_SHIELD_APPS,
            Shown::Text(apps),
        ));
    }
    if let Some(adb) = tv.adb() {
        let state = if adb.needs_authorisation() {
            keys::DEVICE_ADB_NOT_AUTHORISED
        } else {
            keys::DEVICE_ADB_SET_UP
        };
        rows.push(row(field::ADB, keys::DEVICE_ADB, Shown::Text(state)));
    }
    if let Some(attention) = tv.attention() {
        rows.push(row(
            field::ATTENTION,
            keys::DEVICE_ATTENTION,
            Shown::Text(attention_key(attention)),
        ));
    }
    rows
}

/// The entities the driver offers for `tv`, from its record alone (design D5 of the change
/// voice-by-support), as the keys of their names.
fn entities(tv: &Tv) -> Vec<&'static str> {
    let mut entities = vec![keys::DEVICE_ENTITY_MEDIA_PLAYER, keys::DEVICE_ENTITY_REMOTE];
    if tv.supports_voice() {
        entities.push(keys::DEVICE_ENTITY_VOICE);
    }
    entities
}

/// The form of the device page for a configured TV, in every setup; `None` after a pairing
/// ([`SettingsContext::is_new`]): the page is not shown then. Without I/O.
#[must_use]
pub fn form(texts: &Catalog, tv: &Tv, ctx: &SettingsContext) -> Option<Form> {
    if ctx.is_new() {
        return None;
    }
    let form = Form::new(texts.text(keys::DEVICE_TITLE));
    let form = rows(tv).into_iter().fold(form, |form, row| {
        let shown = match row.shown {
            Shown::Stored(value) => Text::from(value),
            Shown::Text(key) => texts.text(key),
            Shown::Texts(keys) => list(texts, &keys),
        };
        form.field(Field::label(row.id, texts.text(row.label), shown))
    });
    let title = texts.text(keys::DEVICE_TITLE);
    Some(form.field(Field::label(
        field::NOTE,
        title,
        texts.text(keys::DEVICE_NOTE),
    )))
}

/// The texts of `keys` as one list, in every language with the texts of that language, English
/// where a language lacks one.
fn list(texts: &Catalog, keys: &[&str]) -> Text {
    let items: Vec<Text> = keys.iter().map(|key| texts.text(key)).collect();
    let languages = texts.languages().into_iter().chain(["en"]);
    languages.fold(Text::default(), |list, language| {
        let joined: Vec<&str> = items
            .iter()
            .filter_map(|item| item.get(language).or_else(|| item.get("en")))
            .collect();
        list.with(language, joined.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use ucr_integration::setup::SetupScript;

    use super::*;
    use crate::setup::texts::catalog;
    use crate::store::{ShieldPairing, StoredIdentity};

    fn configured() -> SettingsContext {
        SettingsContext::new(false, false)
    }

    /// A paired TV with what the record of the spec scenario "A Chromecast with voice" holds.
    fn chromecast() -> Tv {
        let mut tv = Tv::new("0123456789ab");
        tv.set_name("Living room");
        tv.set_address("192.0.2.20");
        tv.set_manufacturer("Google");
        tv.set_model("Chromecast HD");
        tv.set_remote_service_version("7.1.1035172387");
        tv.set_os_version("12");
        tv.set_supports_voice(true);
        tv.set_supports_push_to_talk(true);
        tv.set_identity(Some(StoredIdentity::new(
            "certificate".to_owned(),
            "key".to_owned(),
        )));
        tv
    }

    fn ids(rows: &[Row]) -> Vec<&'static str> {
        rows.iter().map(|row| row.id).collect()
    }

    fn shown<'a>(rows: &'a [Row], id: &str) -> Option<&'a Shown> {
        rows.iter().find(|row| row.id == id).map(|row| &row.shown)
    }

    fn stored(value: &str) -> Shown {
        Shown::Stored(value.to_owned())
    }

    /// The spec scenario "A Chromecast with voice" of `driver-setup`.
    #[test]
    fn a_chromecast_with_voice_shows_every_field() {
        let rows = rows(&chromecast());
        assert_eq!(
            ids(&rows),
            [
                field::NAME,
                field::IDENTIFIER,
                field::ADDRESS,
                field::MANUFACTURER,
                field::MODEL,
                field::OS_VERSION,
                field::REMOTE_SERVICE_VERSION,
                field::VOICE,
                field::PUSH_TO_TALK,
                field::ENTITIES,
            ]
        );
        assert_eq!(shown(&rows, field::NAME), Some(&stored("Living room")));
        assert_eq!(
            shown(&rows, field::IDENTIFIER),
            Some(&stored("0123456789ab"))
        );
        assert_eq!(shown(&rows, field::ADDRESS), Some(&stored("192.0.2.20")));
        assert_eq!(shown(&rows, field::MANUFACTURER), Some(&stored("Google")));
        assert_eq!(shown(&rows, field::MODEL), Some(&stored("Chromecast HD")));
        assert_eq!(shown(&rows, field::OS_VERSION), Some(&stored("12")));
        assert_eq!(
            shown(&rows, field::REMOTE_SERVICE_VERSION),
            Some(&stored("7.1.1035172387"))
        );
        assert_eq!(
            shown(&rows, field::VOICE),
            Some(&Shown::Text(keys::DEVICE_SUPPORTED))
        );
        assert_eq!(
            shown(&rows, field::PUSH_TO_TALK),
            Some(&Shown::Text(keys::DEVICE_OFFERED))
        );
        assert_eq!(
            shown(&rows, field::ENTITIES),
            Some(&Shown::Texts(vec![
                keys::DEVICE_ENTITY_MEDIA_PLAYER,
                keys::DEVICE_ENTITY_REMOTE,
                keys::DEVICE_ENTITY_VOICE,
            ]))
        );
    }

    #[test]
    fn a_tv_without_voice_has_no_push_to_talk_field_and_no_voice_entity() {
        let mut tv = chromecast();
        tv.set_supports_voice(false);
        let rows = rows(&tv);
        assert_eq!(
            shown(&rows, field::VOICE),
            Some(&Shown::Text(keys::DEVICE_NOT_SUPPORTED))
        );
        assert_eq!(shown(&rows, field::PUSH_TO_TALK), None);
        assert_eq!(
            shown(&rows, field::ENTITIES),
            Some(&Shown::Texts(vec![
                keys::DEVICE_ENTITY_MEDIA_PLAYER,
                keys::DEVICE_ENTITY_REMOTE,
            ]))
        );
        // Voice without push-to-talk.
        tv.set_supports_voice(true);
        tv.set_supports_push_to_talk(false);
        assert_eq!(
            shown(&super::rows(&tv), field::PUSH_TO_TALK),
            Some(&Shown::Text(keys::DEVICE_NOT_OFFERED))
        );
    }

    /// The spec scenario "Not reported": a value that is not stored has no field, not even an
    /// empty one.
    #[test]
    fn what_is_not_stored_is_left_out() {
        let mut tv = Tv::new("0123456789ab");
        tv.set_identity(Some(StoredIdentity::new(
            "certificate".to_owned(),
            "key".to_owned(),
        )));
        let rows = rows(&tv);
        assert_eq!(
            ids(&rows),
            [
                field::NAME,
                field::IDENTIFIER,
                field::VOICE,
                field::ENTITIES
            ]
        );
        // The model known, the Android version not.
        tv.set_model("Chromecast HD");
        let rows = super::rows(&tv);
        assert_eq!(shown(&rows, field::MODEL), Some(&stored("Chromecast HD")));
        assert_eq!(shown(&rows, field::OS_VERSION), None);
        assert!(
            rows.iter()
                .all(|row| row.shown != Shown::Stored(String::new()))
        );
    }

    fn shield(needs_pairing: bool) -> ShieldPairing {
        let mut pairing = ShieldPairing::new(
            "0123456789abcdef",
            "certificate",
            "key",
            shield_remote::Fingerprint([1; 32]),
        );
        pairing.set_needs_pairing(needs_pairing);
        pairing
    }

    #[test]
    fn a_shield_shows_whether_its_apps_are_paired() {
        let mut tv = chromecast();
        tv.set_manufacturer("NVIDIA");
        tv.set_model("SHIELD Android TV");
        let apps = |tv: &Tv| shown(&rows(tv), field::SHIELD_APPS).cloned();
        assert_eq!(apps(&tv), Some(Shown::Text(keys::DEVICE_SHIELD_NOT_PAIRED)));
        tv.set_shield(Some(shield(false)));
        assert_eq!(apps(&tv), Some(Shown::Text(keys::DEVICE_SHIELD_PAIRED)));
        tv.set_shield(Some(shield(true)));
        assert_eq!(apps(&tv), Some(Shown::Text(keys::DEVICE_SHIELD_FORGOTTEN)));
        // And the forgotten pairing is the TV's reason to need the user.
        assert_eq!(
            shown(&rows(&tv), field::ATTENTION),
            Some(&Shown::Text(keys::ATTENTION_SHIELD_PAIR_AGAIN))
        );
        // Another TV has no such field.
        assert_eq!(apps(&chromecast()), None);
    }

    #[test]
    fn a_tv_with_adb_shows_whether_it_knows_the_key() {
        let mut tv = chromecast();
        assert_eq!(shown(&rows(&tv), field::ADB), None);
        tv.set_adb(Some(crate::store::Adb::new("key", 5555)));
        assert_eq!(
            shown(&rows(&tv), field::ADB),
            Some(&Shown::Text(keys::DEVICE_ADB_SET_UP))
        );
        assert_eq!(shown(&rows(&tv), field::ATTENTION), None);
        if let Some(adb) = tv.adb_mut() {
            adb.set_needs_authorisation(true);
        }
        assert_eq!(
            shown(&rows(&tv), field::ADB),
            Some(&Shown::Text(keys::DEVICE_ADB_NOT_AUTHORISED))
        );
        assert_eq!(
            shown(&rows(&tv), field::ATTENTION),
            Some(&Shown::Text(keys::ATTENTION_ADB_NOT_AUTHORISED))
        );
    }

    #[test]
    fn a_marked_tv_shows_why_it_needs_the_user() {
        let mut tv = chromecast();
        assert_eq!(shown(&rows(&tv), field::ATTENTION), None);
        tv.set_needs_pairing(true);
        assert_eq!(
            shown(&rows(&tv), field::ATTENTION),
            Some(&Shown::Text(keys::ATTENTION_PAIR_AGAIN))
        );
        tv.set_identity(None);
        assert_eq!(
            shown(&rows(&tv), field::ATTENTION),
            Some(&Shown::Text(keys::ATTENTION_NOT_PAIRED))
        );
    }

    #[test]
    fn there_is_no_page_after_a_pairing() {
        let texts = catalog().expect("a catalog");
        let after_pairing = SettingsContext::new(true, false);
        assert!(form(&texts, &chromecast(), &after_pairing).is_none());
        let after_pairing = SettingsContext::new(true, true);
        assert!(form(&texts, &chromecast(), &after_pairing).is_none());
    }

    /// In the normal and in the advanced setup, with the fields of [`rows`] and the note.
    #[tokio::test]
    async fn a_configured_tv_has_the_page_in_every_setup() {
        let texts = catalog().expect("a catalog");
        for expert in [false, true] {
            let ctx = SettingsContext::new(false, expert);
            let form = form(&texts, &chromecast(), &ctx).expect("a page");
            let script = SetupScript::new().answer("About this TV", Vec::<(String, String)>::new());
            script.ui().ask(form).await.expect("answered");
            let shown = script.shown();
            let mut expected = ids(&rows(&chromecast()));
            expected.push(field::NOTE);
            assert_eq!(shown[0].fields(), expected, "expert {expert}");
        }
        assert!(form(&texts, &chromecast(), &configured()).is_some());
    }

    #[test]
    fn the_entities_are_listed_in_each_language() {
        let texts = catalog().expect("a catalog");
        let list = list(
            &texts,
            &[
                keys::DEVICE_ENTITY_MEDIA_PLAYER,
                keys::DEVICE_ENTITY_REMOTE,
                keys::DEVICE_ENTITY_VOICE,
            ],
        );
        assert_eq!(
            list.get("en"),
            Some("media player, remote, voice assistant")
        );
        assert_eq!(
            list.get("de_DE"),
            Some("Mediaplayer, Fernbedienung, Sprachassistent")
        );
        assert_eq!(
            list.get("fr_FR"),
            Some("lecteur multimédia, télécommande, assistant vocal")
        );
    }
}

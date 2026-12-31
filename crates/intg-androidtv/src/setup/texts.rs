//! The driver's texts for the user: one catalog document per language in `locales/`, in ICU
//! MessageFormat, built into the driver (design D10 of the change setup-flow, SDK ADR 0009).
//!
//! The build script lists every document of `locales/`, so a language is added with a file and
//! without a change of the code. English (`en_US`) is the source; a text a language lacks is
//! shown in English. The keys the code uses are the constants of [`keys`].
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use ucr_integration::i18n::{Catalog, CatalogError};

/// The documents of `locales/`: `(language, JSON)`, written by the build script.
const DOCUMENTS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// The driver's catalog: every document of `locales/`. Lay it over the SDK's with
/// `DeviceSetupFlow::with_texts`; read it once at the start.
///
/// # Errors
///
/// When a document is not valid JSON or a text not valid ICU MessageFormat. A unit test reads
/// every document, so a release cannot carry one.
pub fn catalog() -> Result<Catalog, CatalogError> {
    let builder = DOCUMENTS
        .iter()
        .fold(Catalog::builder(), |builder, (language, json)| {
            builder.language(*language, *json)
        });
    builder.build()
}

/// The keys of the catalog that the code uses. Every one is in `en_US`.
pub mod keys {
    /// The title of the first page of the setup of ADB (design D11 of the change adb-features).
    pub const ADB_SETUP_TITLE: &str = "adb.setup.title";
    /// What ADB is for and what it means for the TV, the user's own commands among it: `{name}`.
    pub const ADB_SETUP_NOTE: &str = "adb.setup.note";
    /// The label of the preparation on the TV.
    pub const ADB_SETUP_PREPARE_LABEL: &str = "adb.setup.prepare_label";
    /// How network debugging is turned on.
    pub const ADB_SETUP_PREPARE: &str = "adb.setup.prepare";
    /// The label of the port.
    pub const ADB_SETUP_PORT: &str = "adb.setup.port";
    /// The title of the page while the driver connects without offering the key.
    pub const ADB_CONNECTING_TITLE: &str = "adb.connecting.title";
    /// The message of that page: `{name}`.
    pub const ADB_CONNECTING_MESSAGE: &str = "adb.connecting.message";
    /// The title of the page while the TV shows its dialog.
    pub const ADB_ALLOW_TITLE: &str = "adb.allow.title";
    /// The message of that page: `{name}`. It names the texts of Android's dialog.
    pub const ADB_ALLOW_MESSAGE: &str = "adb.allow.message";
    /// The TV allowed the key once and did not keep it; it asks again.
    pub const ADB_ALLOW_ONCE_ONLY: &str = "adb.allow.once_only";
    /// A port out of range.
    pub const ADB_PROBLEM_PORT_RANGE: &str = "adb.problem.port_range";
    /// Nothing answers as ADB at `{port}`.
    pub const ADB_PROBLEM_UNREACHABLE: &str = "adb.problem.unreachable";
    /// The TV asks for TLS at `{port}`: wireless debugging with a pairing code.
    pub const ADB_PROBLEM_TLS: &str = "adb.problem.tls";
    /// The key was not allowed on the TV.
    pub const ADB_PROBLEM_NOT_ALLOWED: &str = "adb.problem.not_allowed";
    /// The ADB connection failed in another way.
    pub const ADB_PROBLEM_FAILED: &str = "adb.problem.failed";
    /// The end after the last dialog without success.
    pub const ADB_GIVEN_UP: &str = "adb.given_up";
    /// No IP address or host name was entered. No parameter.
    pub const ADDRESS_INVALID: &str = "address.invalid";
    /// No TV answered at the entered address: `{address}`.
    pub const ADDRESS_NO_ANSWER: &str = "address.no_answer";
    /// The reason of a TV that no longer knows the ADB key on the device page (the change
    /// adb-features).
    pub const ATTENTION_ADB_NOT_AUTHORISED: &str = "attention.adb_not_authorised";
    /// The reason of a TV without a pairing on the device page.
    pub const ATTENTION_NOT_PAIRED: &str = "attention.not_paired";
    /// The reason of a TV that rejected its pairing on the device page.
    pub const ATTENTION_PAIR_AGAIN: &str = "attention.pair_again";
    /// The reason of a SHIELD that no longer knows the pairing of its apps on the device page
    /// (the change shield-apps).
    pub const ATTENTION_SHIELD_PAIR_AGAIN: &str = "attention.shield_pair_again";
    /// The name of the remote entity of a TV: `{name}` (the change remote-entity).
    pub const ENTITY_REMOTE: &str = "entity.remote";
    /// The name of the voice-assistant entity of a TV: `{name}` (the change voice-assistant).
    pub const ENTITY_VOICE: &str = "entity.voice";
    /// The user dismissed the pairing dialog on the TV.
    pub const ERROR_CANCELLED: &str = "error.cancelled";
    /// The client name cannot be in a certificate.
    pub const ERROR_CLIENT_NAME: &str = "error.client_name";
    /// Pair again did not find the TV.
    pub const ERROR_NOT_FOUND: &str = "error.not_found";
    /// Another TV answered at the address of the chosen one.
    pub const ERROR_OTHER_TV: &str = "error.other_tv";
    /// The TV chosen for "pair the apps of a SHIELD" is not a SHIELD that offers its apps:
    /// `{name}`.
    pub const ERROR_NOT_SHIELD: &str = "error.not_shield";
    /// The TV refused the pairing or the code.
    pub const ERROR_REFUSED: &str = "error.refused";
    /// The TV did not answer in time.
    pub const ERROR_TIMEOUT: &str = "error.timeout";
    /// The TV could not be reached.
    pub const ERROR_UNREACHABLE: &str = "error.unreachable";
    /// The menu entry "pair again".
    pub const MENU_PAIR_AGAIN: &str = "menu.pair_again";
    /// The menu entry "pair the apps of a SHIELD".
    pub const MENU_PAIR_SHIELD: &str = "menu.pair_shield";
    /// The menu entry "set up ADB for a TV" (design D11 of the change adb-features).
    pub const MENU_SETUP_ADB: &str = "menu.setup_adb";
    /// The label of the code field.
    pub const PAIR_CODE_LABEL: &str = "pair.code.label";
    /// The note of the code page: `{name}`.
    pub const PAIR_CODE_NOTE: &str = "pair.code.note";
    /// The title of the code page.
    pub const PAIR_CODE_TITLE: &str = "pair.code.title";
    /// Too many wrong codes.
    pub const PAIR_CODE_TOO_MANY: &str = "pair.code.too_many";
    /// A mistyped code: `{name}`.
    pub const PAIR_CODE_WRONG: &str = "pair.code.wrong";
    /// The message of the page while the pairing starts: `{name}`.
    pub const PAIR_CONNECTING_MESSAGE: &str = "pair.connecting.message";
    /// The title of the page while the pairing starts.
    pub const PAIR_CONNECTING_TITLE: &str = "pair.connecting.title";
    /// The title of the page while the identity of a new pairing is made.
    pub const PAIR_PREPARING_TITLE: &str = "pair.preparing.title";
    /// The message of the page while the TV is read after the pairing: `{name}`.
    pub const PAIR_READING_MESSAGE: &str = "pair.reading.message";
    /// The title of the page while the TV is read after the pairing.
    pub const PAIR_READING_TITLE: &str = "pair.reading.title";
    /// A backup whose ADB key does not load: `{name}`, `{id}`.
    pub const RESTORE_ADB_KEY: &str = "restore.adb_key";
    /// A backup whose pairing does not load: `{name}`, `{id}`.
    pub const RESTORE_IDENTITY: &str = "restore.identity";
    /// A TV found in the network: `{name}`, `{address}`.
    pub const SEARCH_LABEL: &str = "search.label";
    /// TVs announced that did not answer: `{count}` (plural), `{names}`.
    pub const SEARCH_NO_ANSWER: &str = "search.no_answer";
    /// The option "media information from Google Cast".
    pub const SETTINGS_CAST_MEDIA_INFO: &str = "settings.cast_media_info";
    /// The option "volume through Google Cast".
    pub const SETTINGS_CAST_VOLUME: &str = "settings.cast_volume";
    /// The option "app names and icons from the internet".
    pub const SETTINGS_INTERNET_METADATA: &str = "settings.internet_metadata";
    /// The note next to it: what the option sends to whom (the change app-metadata, design D9).
    pub const SETTINGS_INTERNET_METADATA_NOTE: &str = "settings.internet_metadata_note";
    /// The connection wait (design D6 of the change connect-wait).
    pub const SETTINGS_CONNECT_WAIT: &str = "settings.connect_wait";
    /// A connection wait out of range (design D6 of the change connect-wait).
    pub const SETTINGS_CONNECT_WAIT_RANGE: &str = "settings.connect_wait_range";
    /// The initial reconnection delay (design D6 of the change reconnect-policy).
    pub const SETTINGS_RECONNECT_INITIAL: &str = "settings.reconnect_initial";
    /// An initial reconnection delay out of range (design D6 of the change reconnect-policy).
    pub const SETTINGS_RECONNECT_INITIAL_RANGE: &str = "settings.reconnect_initial_range";
    /// The maximum reconnection delay (design D6 of the change reconnect-policy).
    pub const SETTINGS_RECONNECT_MAX: &str = "settings.reconnect_max";
    /// A maximum reconnection delay out of range or below the initial delay (design D6 of the
    /// change reconnect-policy).
    pub const SETTINGS_RECONNECT_MAX_RANGE: &str = "settings.reconnect_max_range";
    /// The growth factor of the reconnection delay (design D6 of the change reconnect-policy).
    pub const SETTINGS_RECONNECT_FACTOR: &str = "settings.reconnect_factor";
    /// A growth factor out of range or with more than one decimal (design D6 of the change
    /// reconnect-policy).
    pub const SETTINGS_RECONNECT_FACTOR_RANGE: &str = "settings.reconnect_factor_range";
    /// The long-press duration (M3d).
    pub const SETTINGS_LONG_PRESS: &str = "settings.long_press";
    /// A long-press duration out of range (M3d).
    pub const SETTINGS_LONG_PRESS_RANGE: &str = "settings.long_press_range";
    /// The note of the settings page about the options marked as preview.
    pub const SETTINGS_PREVIEW: &str = "settings.preview";
    /// The title of the settings page.
    pub const SETTINGS_TITLE: &str = "settings.title";
    /// The volume step.
    pub const SETTINGS_VOLUME_STEP: &str = "settings.volume_step";
    /// A volume step out of range.
    pub const SETTINGS_VOLUME_STEP_RANGE: &str = "settings.volume_step_range";
    /// The option "installed apps of the SHIELD" (the change shield-apps).
    pub const SETTINGS_SHIELD_APPS: &str = "settings.shield_apps";
    /// The option "open an app through the Play Store" (the change shield-apps).
    pub const SETTINGS_STORE_FALLBACK: &str = "settings.store_fallback";
    /// The option "ADB", to turn it off (design D12 of the change adb-features).
    pub const SETTINGS_ADB: &str = "settings.adb";
    /// The title of the page that offers the SHIELD's apps in the advanced setup.
    pub const SHIELD_OFFER_TITLE: &str = "shield.offer.title";
    /// The note of that page.
    pub const SHIELD_OFFER_NOTE: &str = "shield.offer.note";
    /// The label of its checkbox.
    pub const SHIELD_OFFER_LABEL: &str = "shield.offer.label";
    /// The title of the page while the SHIELD is asked for a code.
    pub const SHIELD_CONNECTING_TITLE: &str = "shield.connecting.title";
    /// The message of that page: `{name}`.
    pub const SHIELD_CONNECTING_MESSAGE: &str = "shield.connecting.message";
    /// The title of the page of the SHIELD's code.
    pub const SHIELD_CODE_TITLE: &str = "shield.code.title";
    /// The note of that page: `{name}`.
    pub const SHIELD_CODE_NOTE: &str = "shield.code.note";
    /// The label of the code field.
    pub const SHIELD_CODE_LABEL: &str = "shield.code.label";
    /// A wrong code; the SHIELD shows a new one: `{name}`.
    pub const SHIELD_CODE_WRONG: &str = "shield.code.wrong";
    /// An expired code; the SHIELD shows a new one: `{name}`.
    pub const SHIELD_CODE_EXPIRED: &str = "shield.code.expired";
    /// A code replaced by another device's request; the SHIELD shows a new one: `{name}`.
    pub const SHIELD_CODE_REPLACED: &str = "shield.code.replaced";
    /// The title of the page while the SHIELD's apps are read.
    pub const SHIELD_READING_TITLE: &str = "shield.reading.title";
    /// The message of that page: `{name}`.
    pub const SHIELD_READING_MESSAGE: &str = "shield.reading.message";
    /// The title of the page after a failed SHIELD pairing.
    pub const SHIELD_FAILED_TITLE: &str = "shield.failed.title";
    /// The message of that page: `{name}`, `{reason}` (one of the reasons below).
    pub const SHIELD_FAILED_MESSAGE: &str = "shield.failed.message";
    /// The SHIELD's service did not answer.
    pub const SHIELD_REASON_UNREACHABLE: &str = "shield.reason.unreachable";
    /// The SHIELD does not offer its apps.
    pub const SHIELD_REASON_NO_APPS: &str = "shield.reason.no_apps";
    /// The SHIELD refused the pairing.
    pub const SHIELD_REASON_REFUSED: &str = "shield.reason.refused";
    /// Too many wrong codes.
    pub const SHIELD_REASON_TOO_MANY: &str = "shield.reason.too_many";
    /// The title of the device page of "Configure a device" (design D10 of the change
    /// voice-by-support).
    pub const DEVICE_TITLE: &str = "settings.device.title";
    /// The label of the TV's name on the device page.
    pub const DEVICE_NAME: &str = "settings.device.name";
    /// The label of the TV's identifier on the device page.
    pub const DEVICE_IDENTIFIER: &str = "settings.device.identifier";
    /// The label of the TV's address on the device page.
    pub const DEVICE_ADDRESS: &str = "settings.device.address";
    /// The label of the manufacturer on the device page.
    pub const DEVICE_MANUFACTURER: &str = "settings.device.manufacturer";
    /// The label of the model on the device page.
    pub const DEVICE_MODEL: &str = "settings.device.model";
    /// The label of the Android version on the device page.
    pub const DEVICE_OS_VERSION: &str = "settings.device.os_version";
    /// The label of the version of the Android TV Remote Service on the device page.
    pub const DEVICE_REMOTE_SERVICE_VERSION: &str = "settings.device.remote_service_version";
    /// The label of the voice support on the device page.
    pub const DEVICE_VOICE: &str = "settings.device.voice";
    /// The label of the push-to-talk support on the device page.
    pub const DEVICE_PUSH_TO_TALK: &str = "settings.device.push_to_talk";
    /// The label of the TV's entities on the device page.
    pub const DEVICE_ENTITIES: &str = "settings.device.entities";
    /// The label of the pairing of a SHIELD's apps on the device page.
    pub const DEVICE_SHIELD_APPS: &str = "settings.device.shield_apps";
    /// The label of the reason the TV needs the user on the device page.
    pub const DEVICE_ATTENTION: &str = "settings.device.attention";
    /// Voice is supported.
    pub const DEVICE_SUPPORTED: &str = "settings.device.supported";
    /// Voice is not supported.
    pub const DEVICE_NOT_SUPPORTED: &str = "settings.device.not_supported";
    /// Push-to-talk is offered.
    pub const DEVICE_OFFERED: &str = "settings.device.offered";
    /// Push-to-talk is not offered.
    pub const DEVICE_NOT_OFFERED: &str = "settings.device.not_offered";
    /// The SHIELD's apps are paired.
    pub const DEVICE_SHIELD_PAIRED: &str = "settings.device.shield_paired";
    /// The SHIELD's apps are paired, but the SHIELD no longer knows the pairing.
    pub const DEVICE_SHIELD_FORGOTTEN: &str = "settings.device.shield_forgotten";
    /// The SHIELD's apps are not paired.
    pub const DEVICE_SHIELD_NOT_PAIRED: &str = "settings.device.shield_not_paired";
    /// The label of ADB on the device page (design D12 of the change adb-features).
    pub const DEVICE_ADB: &str = "settings.device.adb";
    /// ADB is set up.
    pub const DEVICE_ADB_SET_UP: &str = "settings.device.adb_set_up";
    /// ADB is set up, but the TV no longer knows the key.
    pub const DEVICE_ADB_NOT_AUTHORISED: &str = "settings.device.adb_not_authorised";
    /// The media-player entity, in the list of entities.
    pub const DEVICE_ENTITY_MEDIA_PLAYER: &str = "settings.device.entity_media_player";
    /// The remote entity, in the list of entities.
    pub const DEVICE_ENTITY_REMOTE: &str = "settings.device.entity_remote";
    /// The voice-assistant entity, in the list of entities.
    pub const DEVICE_ENTITY_VOICE: &str = "settings.device.entity_voice";
    /// The note under the fields of the device page.
    pub const DEVICE_NOTE: &str = "settings.device.note";
    /// The SDK's note of the address page, worded for Android TVs.
    pub const ADDRESS_NOTE: &str = "setup.devices.address.note";
    /// The SDK's note of the page "No device found", worded for Android TVs.
    pub const NOT_FOUND_NOTE: &str = "setup.devices.not_found.note";

    /// Every key above.
    pub const ALL: &[&str] = &[
        ADB_SETUP_TITLE,
        ADB_SETUP_NOTE,
        ADB_SETUP_PREPARE_LABEL,
        ADB_SETUP_PREPARE,
        ADB_SETUP_PORT,
        ADB_CONNECTING_TITLE,
        ADB_CONNECTING_MESSAGE,
        ADB_ALLOW_TITLE,
        ADB_ALLOW_MESSAGE,
        ADB_ALLOW_ONCE_ONLY,
        ADB_PROBLEM_PORT_RANGE,
        ADB_PROBLEM_UNREACHABLE,
        ADB_PROBLEM_TLS,
        ADB_PROBLEM_NOT_ALLOWED,
        ADB_PROBLEM_FAILED,
        ADB_GIVEN_UP,
        ADDRESS_INVALID,
        ADDRESS_NO_ANSWER,
        ATTENTION_ADB_NOT_AUTHORISED,
        ATTENTION_NOT_PAIRED,
        ATTENTION_PAIR_AGAIN,
        ATTENTION_SHIELD_PAIR_AGAIN,
        ENTITY_REMOTE,
        ENTITY_VOICE,
        ERROR_CANCELLED,
        ERROR_CLIENT_NAME,
        ERROR_NOT_FOUND,
        ERROR_OTHER_TV,
        ERROR_NOT_SHIELD,
        ERROR_REFUSED,
        ERROR_TIMEOUT,
        ERROR_UNREACHABLE,
        MENU_PAIR_AGAIN,
        MENU_PAIR_SHIELD,
        MENU_SETUP_ADB,
        PAIR_CODE_LABEL,
        PAIR_CODE_NOTE,
        PAIR_CODE_TITLE,
        PAIR_CODE_TOO_MANY,
        PAIR_CODE_WRONG,
        PAIR_CONNECTING_MESSAGE,
        PAIR_CONNECTING_TITLE,
        PAIR_PREPARING_TITLE,
        PAIR_READING_MESSAGE,
        PAIR_READING_TITLE,
        RESTORE_ADB_KEY,
        RESTORE_IDENTITY,
        SEARCH_LABEL,
        SEARCH_NO_ANSWER,
        SETTINGS_CAST_MEDIA_INFO,
        SETTINGS_CAST_VOLUME,
        SETTINGS_CONNECT_WAIT,
        SETTINGS_CONNECT_WAIT_RANGE,
        SETTINGS_INTERNET_METADATA,
        SETTINGS_INTERNET_METADATA_NOTE,
        SETTINGS_LONG_PRESS,
        SETTINGS_LONG_PRESS_RANGE,
        SETTINGS_PREVIEW,
        SETTINGS_RECONNECT_FACTOR,
        SETTINGS_RECONNECT_FACTOR_RANGE,
        SETTINGS_RECONNECT_INITIAL,
        SETTINGS_RECONNECT_INITIAL_RANGE,
        SETTINGS_RECONNECT_MAX,
        SETTINGS_RECONNECT_MAX_RANGE,
        SETTINGS_TITLE,
        SETTINGS_VOLUME_STEP,
        SETTINGS_VOLUME_STEP_RANGE,
        SETTINGS_SHIELD_APPS,
        SETTINGS_STORE_FALLBACK,
        SETTINGS_ADB,
        SHIELD_OFFER_TITLE,
        SHIELD_OFFER_NOTE,
        SHIELD_OFFER_LABEL,
        SHIELD_CONNECTING_TITLE,
        SHIELD_CONNECTING_MESSAGE,
        SHIELD_CODE_TITLE,
        SHIELD_CODE_NOTE,
        SHIELD_CODE_LABEL,
        SHIELD_CODE_WRONG,
        SHIELD_CODE_EXPIRED,
        SHIELD_CODE_REPLACED,
        SHIELD_READING_TITLE,
        SHIELD_READING_MESSAGE,
        SHIELD_FAILED_TITLE,
        SHIELD_FAILED_MESSAGE,
        SHIELD_REASON_UNREACHABLE,
        SHIELD_REASON_NO_APPS,
        SHIELD_REASON_REFUSED,
        SHIELD_REASON_TOO_MANY,
        DEVICE_TITLE,
        DEVICE_NAME,
        DEVICE_IDENTIFIER,
        DEVICE_ADDRESS,
        DEVICE_MANUFACTURER,
        DEVICE_MODEL,
        DEVICE_OS_VERSION,
        DEVICE_REMOTE_SERVICE_VERSION,
        DEVICE_VOICE,
        DEVICE_PUSH_TO_TALK,
        DEVICE_ENTITIES,
        DEVICE_SHIELD_APPS,
        DEVICE_ATTENTION,
        DEVICE_SUPPORTED,
        DEVICE_NOT_SUPPORTED,
        DEVICE_OFFERED,
        DEVICE_NOT_OFFERED,
        DEVICE_SHIELD_PAIRED,
        DEVICE_SHIELD_FORGOTTEN,
        DEVICE_SHIELD_NOT_PAIRED,
        DEVICE_ADB,
        DEVICE_ADB_SET_UP,
        DEVICE_ADB_NOT_AUTHORISED,
        DEVICE_ENTITY_MEDIA_PLAYER,
        DEVICE_ENTITY_REMOTE,
        DEVICE_ENTITY_VOICE,
        DEVICE_NOTE,
        ADDRESS_NOTE,
        NOT_FOUND_NOTE,
    ];
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::Value;
    use ucr_integration::i18n::{Args, Catalog};

    use super::super::locales;
    use super::{DOCUMENTS, catalog, keys};

    /// The values for every parameter a text of the catalog has.
    fn args() -> Args {
        Args::new()
            .with("address", "192.0.2.1")
            .with("count", 2_usize)
            .with("id", "AABBCCDDEEFF")
            .with("name", "Living room")
            .with("names", "Living room, Kitchen")
            .with("port", "5555")
            .with("reason", "The SHIELD did not answer.")
    }

    /// The keys of a document, flattened with dots.
    fn keys_of(json: &str) -> Vec<String> {
        fn flatten(prefix: &str, value: &Value, out: &mut Vec<String>) {
            if let Value::Object(object) = value {
                for (name, value) in object {
                    let key = if prefix.is_empty() {
                        name.clone()
                    } else {
                        format!("{prefix}.{name}")
                    };
                    flatten(&key, value, out);
                }
            } else {
                out.push(prefix.to_owned());
            }
        }
        let document: Value = serde_json::from_str(json).expect("JSON");
        let mut keys = Vec::new();
        flatten("", &document, &mut keys);
        keys
    }

    #[test]
    fn every_document_of_the_driver_parses() {
        // Valid JSON and valid ICU MessageFormat in every document, or the build fails.
        let texts = catalog().expect("every catalog document is valid");
        assert!(texts.languages().contains(&"en_US"));
        // Each document alone, so that the failure names it.
        for (language, json) in DOCUMENTS {
            let alone = Catalog::builder()
                .language(*language, *json)
                .fallback(*language)
                .build();
            assert!(alone.is_ok(), "{language}: {:?}", alone.err());
        }
    }

    #[test]
    fn every_text_of_every_document_can_be_made() {
        // A parameter whose name was changed by a translation parses, but cannot be made: the
        // Remote would show English. Checked per language for the keys that language has.
        let texts = catalog().expect("a catalog");
        for (language, json) in DOCUMENTS {
            for key in keys_of(json) {
                let text = texts.format(&key, &args());
                assert!(
                    text.get(language).is_some(),
                    "{key} cannot be made in {language}"
                );
            }
        }
    }

    #[test]
    fn every_key_the_code_uses_is_in_english() {
        let english = DOCUMENTS
            .iter()
            .find(|(language, _)| *language == "en_US")
            .map(|(_, json)| keys_of(json))
            .expect("the English document");
        for key in keys::ALL {
            assert!(english.iter().any(|k| k == key), "{key} is not in en_US");
        }
    }

    #[test]
    fn no_answer_is_a_plural_in_english() {
        let texts = catalog().expect("a catalog");
        let one = Args::new()
            .with("count", 1_usize)
            .with("names", "Living room");
        let one = texts.format(keys::SEARCH_NO_ANSWER, &one);
        assert!(
            one.get("en")
                .is_some_and(|text| text.starts_with("Living room was found but did not answer.")),
            "{one:?}"
        );
        let three = Args::new()
            .with("count", 3_usize)
            .with("names", "Living room, Kitchen, Bedroom");
        let three = texts.format(keys::SEARCH_NO_ANSWER, &three);
        assert!(
            three.get("en").is_some_and(|text| text
                .starts_with("Living room, Kitchen, Bedroom were found but did not answer.")),
            "{three:?}"
        );
    }

    /// A copy of `locales/` in a directory of its own, removed at the end.
    struct Copy(PathBuf);

    impl Copy {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "intg-androidtv-locales-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a directory");
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
            for (_, path) in locales::documents(&source).expect("the catalogs") {
                let name = path.file_name().expect("a name");
                std::fs::copy(&path, dir.join(name)).expect("copied");
            }
            Self(dir)
        }
    }

    impl Drop for Copy {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_document_added_to_the_directory_is_a_language_without_a_code_change() {
        let copy = Copy::new();
        std::fs::write(
            copy.0.join("en_GB.json"),
            r#"{ "settings": { "title": "TV options (GB)" } }"#,
        )
        .expect("written");
        std::fs::write(copy.0.join("notes.txt"), "not a catalog").expect("written");
        // What the build script lists, read as the driver reads the list.
        let listed = locales::documents(&copy.0).expect("listed");
        assert!(locales::table(&listed).contains("\"en_GB\""));
        let builder = listed
            .iter()
            .fold(Catalog::builder(), |builder, (language, path)| {
                let json = std::fs::read_to_string(path).expect("a document");
                builder.language(language.clone(), json)
            });
        let texts = builder.build().expect("a catalog");
        assert!(texts.languages().contains(&"en_GB"));
        assert_eq!(
            texts.text(keys::SETTINGS_TITLE).get("en_GB"),
            Some("TV options (GB)")
        );
    }

    #[test]
    fn a_broken_document_fails() {
        let broken = Catalog::builder()
            .language(
                "en_US",
                r#"{ "search": { "no_answer": "{count, plural, one {x}}" } }"#,
            )
            .build();
        assert!(broken.is_err());
        let not_json = Catalog::builder().language("en_US", "{ nope").build();
        assert!(not_json.is_err());
    }
}

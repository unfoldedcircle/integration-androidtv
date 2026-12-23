//! The settings page of a TV (design D7 of the change setup-flow): the options, only in the
//! advanced setup, and their values; for a SHIELD paired for its apps also the apps and the option
//! for the Play Store (design D8 of the change shield-apps), and for a TV with ADB the option to turn
//! it off (design D12 of the change adb-features); the reconnection settings (design D5 of the change
//! reconnect-policy). Pure: no I/O.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use ucr_integration::i18n::Catalog;
use ucr_integration::setup::{Field, Form, InputValues, SettingsContext, SetupError};

use super::texts::keys;
use crate::store::{
    CONNECT_WAIT_MS, LONG_PRESS_MS, RECONNECT_FACTOR_TENTHS, RECONNECT_INITIAL_MS,
    RECONNECT_MAX_MS, Tv, VOLUME_STEPS, tenths,
};

/// The name of the page among the settings pages; the SDK shows it as `settings.settings`.
pub const PAGE: &str = "settings";

/// The ids of the fields of the settings page.
pub mod field {
    /// The note about the options marked as preview.
    pub const PREVIEW: &str = "preview";
    /// Media information from Google Cast.
    pub const CAST_MEDIA_INFO: &str = "cast_media_info";
    /// The volume through Google Cast.
    pub const CAST_VOLUME: &str = "cast_volume";
    /// The volume step of the volume through Google Cast.
    pub const VOLUME_STEP: &str = "volume_step";
    /// App names and icons from the internet.
    pub const INTERNET_METADATA: &str = "internet_metadata";
    /// The note next to it: what the option sends to whom (the change app-metadata, design D9).
    pub const INTERNET_METADATA_NOTE: &str = "internet_metadata_note";
    /// The long-press duration in milliseconds (design D15 of the change remote-entity).
    pub const LONG_PRESS: &str = "long_press";
    /// How long a command that wakes the Remote waits for the TV's connection, in milliseconds
    /// (design D4 of the change connect-wait).
    pub const CONNECT_WAIT: &str = "connect_wait";
    /// The delay before the second attempt to connect to the TV, in milliseconds (design D5 of
    /// the change reconnect-policy).
    pub const RECONNECT_INITIAL: &str = "reconnect_initial";
    /// The longest delay between two attempts to connect to the TV, in milliseconds (design D5
    /// of the change reconnect-policy).
    pub const RECONNECT_MAX: &str = "reconnect_max";
    /// How much the delay grows after each failed attempt (design D5 of the change
    /// reconnect-policy).
    pub const RECONNECT_FACTOR: &str = "reconnect_factor";
    /// The installed apps of a SHIELD: cleared, the SHIELD pairing is removed (design D8 of the
    /// change shield-apps).
    pub const SHIELD_APPS: &str = "shield_apps";
    /// A SHIELD app opens through the Play Store while the SHIELD's app service is not connected
    /// (design D8 of the change shield-apps).
    pub const STORE_FALLBACK: &str = "store_fallback";
    /// ADB: cleared, ADB is turned off for the TV (design D12 of the change adb-features).
    pub const ADB: &str = "adb";
}

/// The value of an option on the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// A checkbox, ticked or not.
    Checkbox(bool),
    /// A whole number, from the first to the second bound.
    Number(u32, u32, u32),
    /// A number with one decimal, from the first to the second bound, each in tenths: `15` is
    /// shown as `1.5`.
    Tenths(u8, u8, u8),
}

/// An option of the settings page: the id of its field, the key of its label and its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting {
    /// The id of the field.
    pub id: &'static str,
    /// The key of its label in the catalog.
    pub label: &'static str,
    /// The value the page shows.
    pub value: Value,
}

/// The options of `tv` in the order of the page (design D7). Voice is not an option: a TV that
/// supports voice has its voice-assistant entity (design D6 of the change voice-by-support). A TV
/// paired for its SHIELD apps has two more: the apps, checked, and the option for the Play Store. A
/// TV with ADB has ADB as the last one, checked.
#[must_use]
pub fn settings(tv: &Tv) -> Vec<Setting> {
    let options = tv.options();
    let setting = |id, label, value| Setting { id, label, value };
    let mut settings = vec![
        setting(
            field::CAST_MEDIA_INFO,
            keys::SETTINGS_CAST_MEDIA_INFO,
            Value::Checkbox(options.cast_media_info),
        ),
        setting(
            field::CAST_VOLUME,
            keys::SETTINGS_CAST_VOLUME,
            Value::Checkbox(options.cast_volume),
        ),
        setting(
            field::VOLUME_STEP,
            keys::SETTINGS_VOLUME_STEP,
            Value::Number(
                options.volume_step().into(),
                (*VOLUME_STEPS.start()).into(),
                (*VOLUME_STEPS.end()).into(),
            ),
        ),
        setting(
            field::INTERNET_METADATA,
            keys::SETTINGS_INTERNET_METADATA,
            Value::Checkbox(options.internet_metadata),
        ),
    ];
    settings.push(setting(
        field::LONG_PRESS,
        keys::SETTINGS_LONG_PRESS,
        Value::Number(
            options.long_press_ms().into(),
            (*LONG_PRESS_MS.start()).into(),
            (*LONG_PRESS_MS.end()).into(),
        ),
    ));
    settings.push(setting(
        field::CONNECT_WAIT,
        keys::SETTINGS_CONNECT_WAIT,
        Value::Number(
            options.connect_wait_ms().into(),
            (*CONNECT_WAIT_MS.start()).into(),
            (*CONNECT_WAIT_MS.end()).into(),
        ),
    ));
    settings.push(setting(
        field::RECONNECT_INITIAL,
        keys::SETTINGS_RECONNECT_INITIAL,
        Value::Number(
            options.reconnect_initial_ms().into(),
            (*RECONNECT_INITIAL_MS.start()).into(),
            (*RECONNECT_INITIAL_MS.end()).into(),
        ),
    ));
    settings.push(setting(
        field::RECONNECT_MAX,
        keys::SETTINGS_RECONNECT_MAX,
        Value::Number(
            options.reconnect_max_ms(),
            *RECONNECT_MAX_MS.start(),
            *RECONNECT_MAX_MS.end(),
        ),
    ));
    settings.push(setting(
        field::RECONNECT_FACTOR,
        keys::SETTINGS_RECONNECT_FACTOR,
        Value::Tenths(
            options.reconnect_factor_tenths(),
            *RECONNECT_FACTOR_TENTHS.start(),
            *RECONNECT_FACTOR_TENTHS.end(),
        ),
    ));
    if tv.shield().is_some() {
        settings.push(setting(
            field::SHIELD_APPS,
            keys::SETTINGS_SHIELD_APPS,
            Value::Checkbox(true),
        ));
        settings.push(setting(
            field::STORE_FALLBACK,
            keys::SETTINGS_STORE_FALLBACK,
            Value::Checkbox(options.store_fallback),
        ));
    }
    if tv.adb().is_some() {
        settings.push(setting(
            field::ADB,
            keys::SETTINGS_ADB,
            Value::Checkbox(true),
        ));
    }
    settings
}

/// The form of the settings page for `tv`: only in the advanced setup
/// ([`SettingsContext::expert`]), a note about the options marked as preview, then
/// [`settings`], with the note of what the option "app names and icons from the internet"
/// sends directly after its checkbox.
#[must_use]
pub fn form(texts: &Catalog, tv: &Tv, ctx: &SettingsContext) -> Option<Form> {
    if !ctx.expert() {
        return None;
    }
    let preview = Field::label(
        field::PREVIEW,
        texts.text(keys::SETTINGS_TITLE),
        texts.text(keys::SETTINGS_PREVIEW),
    );
    let form = Form::new(texts.text(keys::SETTINGS_TITLE)).field(preview);
    let form = settings(tv).into_iter().fold(form, |form, setting| {
        let label = texts.text(setting.label);
        let form = match setting.value {
            Value::Checkbox(checked) => {
                form.field(Field::checkbox(setting.id, label.clone(), checked))
            }
            Value::Number(value, min, max) => form.field(
                Field::number(setting.id, label.clone(), value)
                    .min(min)
                    .max(max)
                    .steps(1)
                    .decimals(0),
            ),
            Value::Tenths(value, min, max) => {
                let decimal = |tenths: u8| f64::from(tenths) / 10.0;
                form.field(
                    Field::number(setting.id, label.clone(), decimal(value))
                        .min(decimal(min))
                        .max(decimal(max))
                        .steps(0.1)
                        .decimals(1),
                )
            }
        };
        if setting.id == field::INTERNET_METADATA {
            let note = texts.text(keys::SETTINGS_INTERNET_METADATA_NOTE);
            form.field(Field::label(field::INTERNET_METADATA_NOTE, label, note))
        } else {
            form
        }
    });
    Some(form)
}

/// The TV with the values of its settings page. A checkbox that is not ticked is off. The
/// long-press duration, the connection wait and each reconnection setting keep their values when
/// the page sent none. The device information, voice support included, stays as it is, and a
/// field the page does not have, such as `voice` of a page shown before this version, is ignored
/// (design D6 of the change voice-by-support). For a TV paired for its SHIELD apps, the option
/// for the Play Store is stored, and the SHIELD pairing is removed when its checkbox is cleared
/// (design D8 of the change shield-apps); the registry then removes it on the SHIELD. For a TV with
/// ADB, ADB is removed when its checkbox is cleared (design D12 of the change adb-features); the
/// registry then removes what belongs to it.
///
/// # Errors
///
/// [`SetupError`] of the kind `InvalidInput` that names the field for a volume step that is
/// missing, not a whole number, or outside 1 to 50, for a long-press duration that is not a
/// whole number or outside 500 to 3000, for a connection wait that is not a whole number or
/// outside 0 to 5000, for an initial reconnection delay that is not a whole number or outside 50
/// to 10000, for a maximum reconnection delay that is not a whole number, outside 50 to 300000
/// or less than the initial delay, and for a growth factor that is not a whole number of tenths
/// from 1.0 to 4.0 (with a decimal point or comma): the SDK shows the page again and stores
/// nothing.
pub fn apply(texts: &Catalog, mut tv: Tv, input: &InputValues) -> Result<Tv, SetupError> {
    let volume_step = volume_step(input)
        .ok_or_else(|| SetupError::invalid_input(texts.text(keys::SETTINGS_VOLUME_STEP_RANGE)))?;
    let long_press = match input.get(field::LONG_PRESS) {
        None => tv.options().long_press_ms(),
        Some(value) => millis(value, &LONG_PRESS_MS).ok_or_else(|| {
            SetupError::invalid_input(texts.text(keys::SETTINGS_LONG_PRESS_RANGE))
        })?,
    };
    let connect_wait = match input.get(field::CONNECT_WAIT) {
        None => tv.options().connect_wait_ms(),
        Some(value) => millis(value, &CONNECT_WAIT_MS).ok_or_else(|| {
            SetupError::invalid_input(texts.text(keys::SETTINGS_CONNECT_WAIT_RANGE))
        })?,
    };
    let reconnect_initial = match input.get(field::RECONNECT_INITIAL) {
        None => tv.options().reconnect_initial_ms(),
        Some(value) => millis(value, &RECONNECT_INITIAL_MS).ok_or_else(|| {
            SetupError::invalid_input(texts.text(keys::SETTINGS_RECONNECT_INITIAL_RANGE))
        })?,
    };
    let max_range = || SetupError::invalid_input(texts.text(keys::SETTINGS_RECONNECT_MAX_RANGE));
    let reconnect_max = match input.get(field::RECONNECT_MAX) {
        None => tv.options().reconnect_max_ms(),
        Some(value) => millis(value, &RECONNECT_MAX_MS).ok_or_else(max_range)?,
    };
    if reconnect_max < u32::from(reconnect_initial) {
        return Err(max_range());
    }
    let reconnect_factor = match input.get(field::RECONNECT_FACTOR) {
        None => tv.options().reconnect_factor_tenths(),
        Some(value) => factor(value).ok_or_else(|| {
            SetupError::invalid_input(texts.text(keys::SETTINGS_RECONNECT_FACTOR_RANGE))
        })?,
    };
    let options = tv.options_mut();
    options.cast_media_info = input.checked(field::CAST_MEDIA_INFO);
    options.cast_volume = input.checked(field::CAST_VOLUME);
    options.internet_metadata = input.checked(field::INTERNET_METADATA);
    options.set_volume_step(volume_step);
    options.set_long_press_ms(long_press);
    options.set_connect_wait_ms(connect_wait);
    options.set_reconnect(reconnect_initial, reconnect_max, reconnect_factor);
    if tv.shield().is_some() {
        tv.options_mut().store_fallback = input.checked(field::STORE_FALLBACK);
        if !input.checked(field::SHIELD_APPS) {
            tv.set_shield(None);
        }
    }
    // A page without the field says nothing about ADB: the key would be lost, and the TV has to ask
    // the user for another one.
    if input.get(field::ADB) == Some("false") {
        tv.set_adb(None);
    }
    Ok(tv)
}

/// A number of milliseconds of the page, such as the long-press duration, the connection wait or
/// a reconnection delay: a whole number in `range`, also written as `800.0`.
fn millis<T>(value: &str, range: &std::ops::RangeInclusive<T>) -> Option<T>
where
    T: TryFrom<u64> + PartialOrd,
{
    let value: f64 = value.trim().parse().ok()?;
    if value.fract() != 0.0 || !(0.0..=4_294_967_295.0).contains(&value) {
        return None;
    }
    // A whole number from 0 to `u32::MAX`, checked above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = value as u64;
    T::try_from(whole)
        .ok()
        .filter(|millis| range.contains(millis))
}

/// The growth factor of the page in tenths: a number from 1.0 to 4.0 with at most one decimal,
/// written with a decimal point or a decimal comma (`1.5`, `1,5`, `2`).
fn factor(value: &str) -> Option<u8> {
    let value: f64 = value.trim().replace(',', ".").parse().ok()?;
    tenths(value, &RECONNECT_FACTOR_TENTHS)
}

/// The volume step of the page: a whole number from 1 to 50, also written as `10.0`.
fn volume_step(input: &InputValues) -> Option<u8> {
    let value: f64 = input.get(field::VOLUME_STEP)?.trim().parse().ok()?;
    if value.fract() != 0.0 || !(0.0..=255.0).contains(&value) {
        return None;
    }
    // A whole number from 0 to 255, checked above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let step = value as u8;
    VOLUME_STEPS.contains(&step).then_some(step)
}

#[cfg(test)]
mod tests {
    use ucr_integration::setup::{SetupErrorKind, SetupScript};

    use super::*;
    use crate::setup::texts::catalog;

    fn values(pairs: &[(&str, &str)]) -> InputValues {
        pairs.iter().copied().collect()
    }

    fn expert() -> SettingsContext {
        SettingsContext::new(true, true)
    }

    fn value(tv: &Tv, id: &str) -> Option<Value> {
        let settings = settings(tv);
        settings.iter().find(|s| s.id == id).map(|s| s.value)
    }

    #[test]
    fn no_form_in_a_normal_setup() {
        let texts = catalog().expect("a catalog");
        let tv = Tv::new("AABBCCDDEEFF");
        assert!(form(&texts, &tv, &SettingsContext::new(true, false)).is_none());
        assert!(form(&texts, &tv, &SettingsContext::new(false, false)).is_none());
        assert!(form(&texts, &tv, &SettingsContext::new(false, true)).is_some());
    }

    #[tokio::test]
    async fn the_page_has_the_fields_in_the_order_of_the_design() {
        let texts = catalog().expect("a catalog");
        let form = form(&texts, &Tv::new("AABBCCDDEEFF"), &expert()).expect("a form");
        let script = SetupScript::new().answer("TV options", [(field::VOLUME_STEP, "10")]);
        script.ui().ask(form).await.expect("answered");
        let shown = script.shown();
        assert_eq!(
            shown[0].fields(),
            [
                field::PREVIEW,
                field::CAST_MEDIA_INFO,
                field::CAST_VOLUME,
                field::VOLUME_STEP,
                field::INTERNET_METADATA,
                field::INTERNET_METADATA_NOTE,
                field::LONG_PRESS,
                field::CONNECT_WAIT,
                field::RECONNECT_INITIAL,
                field::RECONNECT_MAX,
                field::RECONNECT_FACTOR
            ]
        );
    }

    /// `driver-setup` "The option for app names and icons says what it sends".
    #[tokio::test]
    async fn the_note_after_the_option_says_what_is_sent_to_google_in_the_language_of_the_setup() {
        let texts = catalog().expect("a catalog");
        let form = form(&texts, &Tv::new("AABBCCDDEEFF"), &expert()).expect("a form");
        let script = SetupScript::new().answer("TV options", [(field::VOLUME_STEP, "10")]);
        script.ui().ask(form).await.expect("answered");
        let shown = script.shown();
        let fields = shown[0].fields();
        let checkbox = fields.iter().position(|id| *id == field::INTERNET_METADATA);
        let note = fields
            .iter()
            .position(|id| *id == field::INTERNET_METADATA_NOTE);
        assert_eq!(note, checkbox.map(|at| at + 1), "{fields:?}");
        let text = texts.text(keys::SETTINGS_INTERNET_METADATA_NOTE);
        let english = text.get("en").expect("English");
        assert!(
            english.contains("Google receives the app's package name"),
            "{english}"
        );
        let german = text.get("de_DE").expect("German");
        assert!(
            german.contains("Google erhält den Paketnamen der App"),
            "{german}"
        );
    }

    #[test]
    fn a_new_tv_has_the_defaults() {
        let tv = Tv::new("AABBCCDDEEFF");
        for checkbox in [
            field::CAST_MEDIA_INFO,
            field::CAST_VOLUME,
            field::INTERNET_METADATA,
        ] {
            assert_eq!(
                value(&tv, checkbox),
                Some(Value::Checkbox(false)),
                "{checkbox}"
            );
        }
        assert_eq!(
            value(&tv, field::VOLUME_STEP),
            Some(Value::Number(10, 1, 50))
        );
        assert_eq!(
            value(&tv, field::LONG_PRESS),
            Some(Value::Number(800, 500, 3000))
        );
        assert_eq!(
            value(&tv, field::CONNECT_WAIT),
            Some(Value::Number(1500, 0, 5000))
        );
        assert_eq!(
            value(&tv, field::RECONNECT_INITIAL),
            Some(Value::Number(500, 50, 10_000))
        );
        assert_eq!(
            value(&tv, field::RECONNECT_MAX),
            Some(Value::Number(5000, 50, 300_000))
        );
        assert_eq!(
            value(&tv, field::RECONNECT_FACTOR),
            Some(Value::Tenths(20, 10, 40))
        );
    }

    #[test]
    fn a_configured_tv_has_its_values() {
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().cast_volume = true;
        tv.options_mut().set_volume_step(25);
        assert_eq!(value(&tv, field::CAST_VOLUME), Some(Value::Checkbox(true)));
        assert_eq!(
            value(&tv, field::VOLUME_STEP),
            Some(Value::Number(25, 1, 50))
        );
    }

    #[test]
    fn the_values_are_stored_and_unchecked_boxes_are_off() {
        let texts = catalog().expect("a catalog");
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().internet_metadata = true;
        let input = values(&[
            (field::CAST_MEDIA_INFO, "true"),
            (field::CAST_VOLUME, "false"),
            (field::VOLUME_STEP, "5"),
            (field::INTERNET_METADATA, "false"),
        ]);
        let tv = apply(&texts, tv, &input).expect("valid");
        let options = tv.options();
        assert!(options.cast_media_info);
        assert!(!options.cast_volume);
        assert!(!options.internet_metadata);
        assert_eq!(options.volume_step(), 5);
        // A decimal form of a whole number; a box without a value is off.
        let input = values(&[(field::VOLUME_STEP, "50.0")]);
        let tv = apply(&texts, tv, &input).expect("valid");
        assert_eq!(tv.options().volume_step(), 50);
        assert!(!tv.options().cast_media_info, "an unchecked box is off");
    }

    #[test]
    fn a_volume_step_out_of_range_is_refused_naming_the_field() {
        let texts = catalog().expect("a catalog");
        for step in ["70", "0", "-1", "7.5", "ten", ""] {
            let input = values(&[(field::VOLUME_STEP, step)]);
            let error = apply(&texts, Tv::new("AABBCCDDEEFF"), &input).expect_err("out of range");
            assert_eq!(error.kind(), SetupErrorKind::InvalidInput, "{step}");
            let message = error
                .message()
                .and_then(|m| m.get("en"))
                .unwrap_or_default();
            assert!(message.contains("volume step"), "{message}");
        }
    }

    #[test]
    fn the_long_press_duration_is_stored_and_refused_out_of_range() {
        let texts = catalog().expect("a catalog");
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().set_long_press_ms(1200);
        assert_eq!(
            value(&tv, field::LONG_PRESS),
            Some(Value::Number(1200, 500, 3000))
        );
        for (entered, stored) in [("1500", 1500), ("500", 500), ("3000", 3000), ("900.0", 900)] {
            let input = values(&[(field::VOLUME_STEP, "10"), (field::LONG_PRESS, entered)]);
            let tv = apply(&texts, tv.clone(), &input).expect("valid");
            assert_eq!(tv.options().long_press_ms(), stored, "{entered}");
        }
        for entered in ["4000", "499", "0", "-800", "800.5", "long", ""] {
            let input = values(&[(field::VOLUME_STEP, "10"), (field::LONG_PRESS, entered)]);
            let error = apply(&texts, tv.clone(), &input).expect_err("out of range");
            assert_eq!(error.kind(), SetupErrorKind::InvalidInput, "{entered}");
            let message = error
                .message()
                .and_then(|m| m.get("en"))
                .unwrap_or_default();
            assert!(message.contains("long-press duration"), "{message}");
        }
        // A page without the field keeps the value.
        let input = values(&[(field::VOLUME_STEP, "10")]);
        let kept = apply(&texts, tv, &input).expect("valid");
        assert_eq!(kept.options().long_press_ms(), 1200);
    }

    #[tokio::test]
    async fn the_long_press_duration_is_asked_again_out_of_range() {
        let texts = catalog().expect("a catalog");
        let tv = Tv::new("AABBCCDDEEFF");
        let form = form(&texts, &tv, &expert()).expect("a form");
        let script = SetupScript::new().answer(
            "TV options",
            [(field::VOLUME_STEP, "10"), (field::LONG_PRESS, "4000")],
        );
        let answered = script.ui().ask(form).await.expect("answered");
        let refused = apply(&texts, tv.clone(), &answered).expect_err("refused");
        assert_eq!(refused.kind(), SetupErrorKind::InvalidInput);
        let shown = script.shown();
        let field = shown[0]
            .fields()
            .iter()
            .position(|id| *id == field::LONG_PRESS);
        assert!(field.is_some(), "{:?}", shown[0].fields());
    }

    /// Design D4 of the change connect-wait.
    #[test]
    fn the_connection_wait_is_stored_and_refused_out_of_range() {
        let texts = catalog().expect("a catalog");
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().set_connect_wait_ms(2500);
        assert_eq!(
            value(&tv, field::CONNECT_WAIT),
            Some(Value::Number(2500, 0, 5000))
        );
        for (entered, stored) in [("0", 0), ("1500", 1500), ("5000", 5000), ("3000.0", 3000)] {
            let input = values(&[(field::VOLUME_STEP, "10"), (field::CONNECT_WAIT, entered)]);
            let tv = apply(&texts, tv.clone(), &input).expect("valid");
            assert_eq!(tv.options().connect_wait_ms(), stored, "{entered}");
        }
        for entered in ["5001", "-1", "abc", "1.5", ""] {
            let input = values(&[(field::VOLUME_STEP, "10"), (field::CONNECT_WAIT, entered)]);
            let error = apply(&texts, tv.clone(), &input).expect_err("out of range");
            assert_eq!(error.kind(), SetupErrorKind::InvalidInput, "{entered}");
            let message = error
                .message()
                .and_then(|m| m.get("en"))
                .unwrap_or_default();
            assert!(
                message.contains("wait for the TV's connection"),
                "{message}"
            );
        }
        assert_eq!(tv.options().connect_wait_ms(), 2500, "unchanged");
        // A page without the field keeps the value.
        let input = values(&[(field::VOLUME_STEP, "10")]);
        let kept = apply(&texts, tv, &input).expect("valid");
        assert_eq!(kept.options().connect_wait_ms(), 2500);
    }

    /// The field is a whole number from 0 to 5000, after the long-press duration and before the
    /// fields of a SHIELD (design D4 of the change connect-wait); the reconnection settings come
    /// between it and the fields of a SHIELD (design D5 of the change reconnect-policy).
    #[tokio::test]
    async fn the_connection_wait_follows_the_long_press_duration_and_precedes_the_shield() {
        let texts = catalog().expect("a catalog");
        let form = form(&texts, &shield(), &expert()).expect("a form");
        let script = SetupScript::new().answer("TV options", [(field::VOLUME_STEP, "10")]);
        script.ui().ask(form).await.expect("answered");
        let shown = script.shown();
        let fields = shown[0].fields();
        let at = |id| fields.iter().position(|field| *field == id);
        let wait = at(field::CONNECT_WAIT).expect("the field");
        assert_eq!(at(field::LONG_PRESS), Some(wait - 1), "{fields:?}");
        assert_eq!(at(field::RECONNECT_INITIAL), Some(wait + 1), "{fields:?}");
        assert_eq!(at(field::RECONNECT_MAX), Some(wait + 2), "{fields:?}");
        assert_eq!(at(field::RECONNECT_FACTOR), Some(wait + 3), "{fields:?}");
        assert_eq!(at(field::SHIELD_APPS), Some(wait + 4), "{fields:?}");
    }

    /// The values of the reconnection settings of a configured TV (design D5 of the change
    /// reconnect-policy); the bounds, steps and decimals on the wire are checked in
    /// `tests/setup_flow.rs`.
    #[test]
    fn a_configured_tv_has_its_reconnection_settings() {
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().set_reconnect(2000, 60_000, 15);
        assert_eq!(
            value(&tv, field::RECONNECT_INITIAL),
            Some(Value::Number(2000, 50, 10_000))
        );
        assert_eq!(
            value(&tv, field::RECONNECT_MAX),
            Some(Value::Number(60_000, 50, 300_000))
        );
        assert_eq!(
            value(&tv, field::RECONNECT_FACTOR),
            Some(Value::Tenths(15, 10, 40))
        );
    }

    fn reconnect(tv: &Tv) -> (u16, u32, u8) {
        let options = tv.options();
        (
            options.reconnect_initial_ms(),
            options.reconnect_max_ms(),
            options.reconnect_factor_tenths(),
        )
    }

    fn refused_with(texts: &Catalog, tv: &Tv, pairs: &[(&str, &str)], expected: &str) {
        let mut all = vec![(field::VOLUME_STEP, "10")];
        all.extend_from_slice(pairs);
        let input = values(&all);
        let error = apply(texts, tv.clone(), &input).expect_err("refused");
        assert_eq!(error.kind(), SetupErrorKind::InvalidInput, "{pairs:?}");
        let message = error
            .message()
            .and_then(|m| m.get("en"))
            .unwrap_or_default();
        assert!(message.contains(expected), "{pairs:?}: {message}");
    }

    /// Design D5 of the change reconnect-policy; spec `driver-setup` "The reconnection settings
    /// of a TV are set in the advanced setup".
    #[test]
    fn the_reconnection_settings_are_stored_and_refused_out_of_range() {
        let texts = catalog().expect("a catalog");
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().set_reconnect(2000, 60_000, 15);
        let stored = |pairs: &[(&str, &str)]| {
            let mut all = vec![(field::VOLUME_STEP, "10")];
            all.extend_from_slice(pairs);
            reconnect(&apply(&texts, tv.clone(), &values(&all)).expect("valid"))
        };
        assert_eq!(
            stored(&[(field::RECONNECT_INITIAL, "50")]),
            (50, 60_000, 15)
        );
        assert_eq!(
            stored(&[(field::RECONNECT_INITIAL, "10000")]),
            (10_000, 60_000, 15)
        );
        assert_eq!(
            stored(&[(field::RECONNECT_INITIAL, "3000.0")]),
            (3000, 60_000, 15)
        );
        assert_eq!(
            stored(&[(field::RECONNECT_MAX, "300000")]),
            (2000, 300_000, 15)
        );
        assert_eq!(
            stored(&[(field::RECONNECT_FACTOR, "1.0")]),
            (2000, 60_000, 10)
        );
        assert_eq!(
            stored(&[(field::RECONNECT_FACTOR, "4.0")]),
            (2000, 60_000, 40)
        );
        assert_eq!(
            stored(&[(field::RECONNECT_FACTOR, "2")]),
            (2000, 60_000, 20)
        );
        assert_eq!(
            stored(&[(field::RECONNECT_FACTOR, "2.3")]),
            (2000, 60_000, 23)
        );
        // A decimal comma.
        assert_eq!(
            stored(&[(field::RECONNECT_FACTOR, "1,5")]),
            (2000, 60_000, 15)
        );
        assert_eq!(
            stored(&[
                (field::RECONNECT_INITIAL, "50"),
                (field::RECONNECT_MAX, "50"),
                (field::RECONNECT_FACTOR, "1.0"),
            ]),
            (50, 50, 10)
        );
        // A page without the fields keeps the values.
        assert_eq!(stored(&[]), (2000, 60_000, 15));

        for entered in ["49", "10001", "20", "-1", "abc", "1500.5", ""] {
            refused_with(
                &texts,
                &tv,
                &[(field::RECONNECT_INITIAL, entered)],
                "initial delay",
            );
        }
        for entered in ["49", "300001", "abc", "5000.5", ""] {
            refused_with(
                &texts,
                &tv,
                &[(field::RECONNECT_MAX, entered)],
                "maximum delay",
            );
        }
        for entered in ["0.9", "4.1", "1.55", "1.25", "1,55", "abc", ""] {
            refused_with(
                &texts,
                &tv,
                &[(field::RECONNECT_FACTOR, entered)],
                "growth factor",
            );
        }
        // A maximum below the initial delay, entered or stored, is refused with the maximum's
        // text.
        refused_with(
            &texts,
            &tv,
            &[
                (field::RECONNECT_INITIAL, "3000"),
                (field::RECONNECT_MAX, "2000"),
            ],
            "not less than the initial delay",
        );
        refused_with(
            &texts,
            &tv,
            &[(field::RECONNECT_MAX, "1000")],
            "not less than the initial delay",
        );
        assert_eq!(reconnect(&tv), (2000, 60_000, 15), "unchanged");
    }

    /// Design D5 of the change reconnect-policy: no field of the reconnection settings is
    /// marked as a preview.
    #[test]
    fn the_reconnection_settings_are_not_a_preview() {
        let texts = catalog().expect("a catalog");
        for key in [
            keys::SETTINGS_RECONNECT_INITIAL,
            keys::SETTINGS_RECONNECT_MAX,
            keys::SETTINGS_RECONNECT_FACTOR,
        ] {
            let text = texts.text(key);
            let english = text.get("en").expect("English");
            assert!(!english.contains("Preview"), "{english}");
        }
    }

    /// A TV paired for its SHIELD apps; the values of the pairing do not matter here.
    fn shield() -> Tv {
        let mut tv = Tv::new("AABBCCDDEEFF");
        let fingerprint = "00".repeat(32).parse().expect("a fingerprint");
        let pairing =
            crate::store::ShieldPairing::new("0123456789abcdef", "certificate", "key", fingerprint);
        tv.set_shield(Some(pairing));
        tv
    }

    /// Design D8 of the change shield-apps: the two options only with a SHIELD pairing, at the
    /// end, the apps checked.
    #[test]
    fn a_shield_paired_for_its_apps_has_their_options_at_the_end() {
        assert_eq!(value(&Tv::new("AABBCCDDEEFF"), field::SHIELD_APPS), None);
        assert_eq!(value(&Tv::new("AABBCCDDEEFF"), field::STORE_FALLBACK), None);
        let mut tv = shield();
        let ids: Vec<&str> = settings(&tv).iter().map(|s| s.id).collect();
        assert_eq!(
            ids[ids.len() - 2..],
            [field::SHIELD_APPS, field::STORE_FALLBACK]
        );
        assert_eq!(value(&tv, field::SHIELD_APPS), Some(Value::Checkbox(true)));
        assert_eq!(
            value(&tv, field::STORE_FALLBACK),
            Some(Value::Checkbox(true)),
            "on by default"
        );
        tv.options_mut().store_fallback = false;
        assert_eq!(
            value(&tv, field::STORE_FALLBACK),
            Some(Value::Checkbox(false))
        );
    }

    #[test]
    fn the_option_for_the_play_store_is_stored_off_and_on() {
        let texts = catalog().expect("a catalog");
        let off = values(&[
            (field::VOLUME_STEP, "10"),
            (field::SHIELD_APPS, "true"),
            (field::STORE_FALLBACK, "false"),
        ]);
        let tv = apply(&texts, shield(), &off).expect("valid");
        assert!(tv.shield().is_some());
        assert!(!tv.options().store_fallback);
        let on = values(&[
            (field::VOLUME_STEP, "10"),
            (field::SHIELD_APPS, "true"),
            (field::STORE_FALLBACK, "true"),
        ]);
        let tv = apply(&texts, tv, &on).expect("valid");
        assert!(tv.options().store_fallback);
    }

    #[test]
    fn clearing_the_apps_removes_the_shield_pairing() {
        let texts = catalog().expect("a catalog");
        let cleared = values(&[
            (field::VOLUME_STEP, "10"),
            (field::SHIELD_APPS, "false"),
            (field::STORE_FALLBACK, "true"),
        ]);
        let tv = apply(&texts, shield(), &cleared).expect("valid");
        assert!(tv.shield().is_none());
        // A box without a value is cleared.
        let tv = apply(&texts, shield(), &values(&[(field::VOLUME_STEP, "10")])).expect("valid");
        assert!(tv.shield().is_none());
    }

    #[test]
    fn a_tv_without_a_shield_pairing_keeps_the_option_for_the_play_store() {
        let texts = catalog().expect("a catalog");
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().store_fallback = false;
        let input = values(&[(field::VOLUME_STEP, "10"), (field::STORE_FALLBACK, "true")]);
        let tv = apply(&texts, tv, &input).expect("valid");
        assert!(!tv.options().store_fallback);
        assert!(tv.shield().is_none());
    }

    /// Design D12 of the change adb-features: only for a TV with ADB, the last one, also while the TV
    /// does not know the key.
    #[test]
    fn a_tv_with_adb_has_the_option_to_turn_it_off() {
        let texts = catalog().expect("a catalog");
        assert_eq!(value(&shield(), field::ADB), None);
        let mut tv = shield();
        let mut adb = crate::store::Adb::new("key", 5557);
        adb.set_needs_authorisation(true);
        tv.set_adb(Some(adb.clone()));
        assert_eq!(settings(&tv).last().map(|last| last.id), Some(field::ADB));
        assert_eq!(value(&tv, field::ADB), Some(Value::Checkbox(true)));

        let kept = values(&[(field::VOLUME_STEP, "10"), (field::ADB, "true")]);
        let kept = apply(&texts, tv.clone(), &kept).expect("valid");
        assert_eq!(kept.adb(), Some(&adb));
        let without = values(&[(field::VOLUME_STEP, "10")]);
        let without = apply(&texts, tv.clone(), &without).expect("valid");
        assert_eq!(without.adb(), Some(&adb), "a page without the field");
        let cleared = values(&[
            (field::VOLUME_STEP, "10"),
            (field::ADB, "false"),
            (field::SHIELD_APPS, "true"),
        ]);
        let cleared = apply(&texts, tv.clone(), &cleared).expect("valid");
        assert_eq!(cleared.adb(), None);
        assert!(cleared.shield().is_some(), "the SHIELD's apps stay");
        // A page with another field that is refused changes nothing.
        let refused = values(&[(field::VOLUME_STEP, "70"), (field::ADB, "false")]);
        assert!(apply(&texts, tv, &refused).is_err());
    }

    /// Voice is not an option (design D6 of the change voice-by-support): no field for a TV stored
    /// with or without voice support.
    #[test]
    fn there_is_no_voice_field() {
        let mut tv = Tv::new("AABBCCDDEEFF");
        for supports in [false, true] {
            tv.set_supports_voice(supports);
            assert!(
                settings(&tv).iter().all(|setting| setting.id != "voice"),
                "supports {supports}"
            );
        }
    }

    /// A page shown before the update, answered with `voice`, changes nothing of the TV's voice
    /// support (design D6 of the change voice-by-support).
    #[test]
    fn a_page_answered_with_voice_changes_nothing() {
        let texts = catalog().expect("a catalog");
        for supports in [false, true] {
            let mut tv = Tv::new("AABBCCDDEEFF");
            tv.set_supports_voice(supports);
            for answer in ["true", "false"] {
                let input = values(&[(field::VOLUME_STEP, "10"), ("voice", answer)]);
                let applied = apply(&texts, tv.clone(), &input).expect("valid");
                assert_eq!(applied, tv, "supports {supports}, voice {answer}");
            }
        }
    }
}

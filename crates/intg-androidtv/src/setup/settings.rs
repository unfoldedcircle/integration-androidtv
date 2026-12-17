//! The settings page of a TV (design D7 of the change setup-flow): the options, only in the
//! advanced setup, and their values. Pure: no I/O.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use ucr_integration::i18n::Catalog;
use ucr_integration::setup::{Field, Form, InputValues, SettingsContext, SetupError};

use super::texts::keys;
use crate::store::{LONG_PRESS_MS, Tv, VOLUME_STEPS};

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
    /// Voice commands.
    pub const VOICE: &str = "voice";
    /// The long-press duration in milliseconds (design D15 of the change remote-entity).
    pub const LONG_PRESS: &str = "long_press";
}

/// The value of an option on the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// A checkbox, ticked or not.
    Checkbox(bool),
    /// A whole number, from the first to the second bound.
    Number(u16, u16, u16),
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

/// The options of `tv` in the order of the page (design D7). `voice_supported` is `false` for a
/// TV that reported no voice support: its voice option is left out.
#[must_use]
pub fn settings(tv: &Tv, voice_supported: bool) -> Vec<Setting> {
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
    if voice_supported {
        settings.push(setting(
            field::VOICE,
            keys::SETTINGS_VOICE,
            Value::Checkbox(options.voice),
        ));
    }
    settings.push(setting(
        field::LONG_PRESS,
        keys::SETTINGS_LONG_PRESS,
        Value::Number(
            options.long_press_ms(),
            *LONG_PRESS_MS.start(),
            *LONG_PRESS_MS.end(),
        ),
    ));
    settings
}

/// The form of the settings page for `tv`: only in the advanced setup
/// ([`SettingsContext::expert`]), a note about the options marked as preview, then
/// [`settings`], with the note of what the option "app names and icons from the internet"
/// sends directly after its checkbox.
#[must_use]
pub fn form(
    texts: &Catalog,
    tv: &Tv,
    voice_supported: bool,
    ctx: &SettingsContext,
) -> Option<Form> {
    if !ctx.expert() {
        return None;
    }
    let preview = Field::label(
        field::PREVIEW,
        texts.text(keys::SETTINGS_TITLE),
        texts.text(keys::SETTINGS_PREVIEW),
    );
    let form = Form::new(texts.text(keys::SETTINGS_TITLE)).field(preview);
    let form = settings(tv, voice_supported)
        .into_iter()
        .fold(form, |form, setting| {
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

/// The TV with the values of its settings page. A checkbox that is not ticked is off; the voice
/// option keeps its value when the page did not show it (`voice_supported` is `false`), and so
/// does the long-press duration when the page sent none.
///
/// # Errors
///
/// [`SetupError`] of the kind `InvalidInput` that names the field for a volume step that is
/// missing, not a whole number, or outside 1 to 50, and for a long-press duration that is not a
/// whole number or outside 500 to 3000: the SDK shows the page again and stores nothing.
pub fn apply(
    texts: &Catalog,
    mut tv: Tv,
    input: &InputValues,
    voice_supported: bool,
) -> Result<Tv, SetupError> {
    let volume_step = volume_step(input)
        .ok_or_else(|| SetupError::invalid_input(texts.text(keys::SETTINGS_VOLUME_STEP_RANGE)))?;
    let long_press = match input.get(field::LONG_PRESS) {
        None => tv.options().long_press_ms(),
        Some(value) => long_press_ms(value).ok_or_else(|| {
            SetupError::invalid_input(texts.text(keys::SETTINGS_LONG_PRESS_RANGE))
        })?,
    };
    let options = tv.options_mut();
    options.cast_media_info = input.checked(field::CAST_MEDIA_INFO);
    options.cast_volume = input.checked(field::CAST_VOLUME);
    options.internet_metadata = input.checked(field::INTERNET_METADATA);
    if voice_supported {
        options.voice = input.checked(field::VOICE);
    }
    options.set_volume_step(volume_step);
    options.set_long_press_ms(long_press);
    Ok(tv)
}

/// A long-press duration of the page: a whole number from 500 to 3000, also written as `800.0`.
fn long_press_ms(value: &str) -> Option<u16> {
    let value: f64 = value.trim().parse().ok()?;
    if value.fract() != 0.0 || !(0.0..=65_535.0).contains(&value) {
        return None;
    }
    // A whole number from 0 to 65535, checked above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let millis = value as u16;
    LONG_PRESS_MS.contains(&millis).then_some(millis)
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

    fn value(tv: &Tv, voice_supported: bool, id: &str) -> Option<Value> {
        let settings = settings(tv, voice_supported);
        settings.iter().find(|s| s.id == id).map(|s| s.value)
    }

    #[test]
    fn no_form_in_a_normal_setup() {
        let texts = catalog().expect("a catalog");
        let tv = Tv::new("AABBCCDDEEFF");
        assert!(form(&texts, &tv, true, &SettingsContext::new(true, false)).is_none());
        assert!(form(&texts, &tv, true, &SettingsContext::new(false, false)).is_none());
        assert!(form(&texts, &tv, true, &SettingsContext::new(false, true)).is_some());
    }

    #[tokio::test]
    async fn the_page_has_the_fields_in_the_order_of_the_design() {
        let texts = catalog().expect("a catalog");
        let form = form(&texts, &Tv::new("AABBCCDDEEFF"), true, &expert()).expect("a form");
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
                field::VOICE,
                field::LONG_PRESS
            ]
        );
    }

    /// `driver-setup` "The option for app names and icons says what it sends".
    #[tokio::test]
    async fn the_note_after_the_option_says_what_is_sent_to_google_in_the_language_of_the_setup() {
        let texts = catalog().expect("a catalog");
        let form = form(&texts, &Tv::new("AABBCCDDEEFF"), false, &expert()).expect("a form");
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
            field::VOICE,
        ] {
            assert_eq!(
                value(&tv, true, checkbox),
                Some(Value::Checkbox(false)),
                "{checkbox}"
            );
        }
        assert_eq!(
            value(&tv, true, field::VOLUME_STEP),
            Some(Value::Number(10, 1, 50))
        );
        assert_eq!(
            value(&tv, true, field::LONG_PRESS),
            Some(Value::Number(800, 500, 3000))
        );
    }

    #[test]
    fn a_configured_tv_has_its_values_and_voice_is_left_out_without_support() {
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().cast_volume = true;
        tv.options_mut().set_volume_step(25);
        tv.options_mut().voice = true;
        assert_eq!(
            value(&tv, true, field::CAST_VOLUME),
            Some(Value::Checkbox(true))
        );
        assert_eq!(
            value(&tv, true, field::VOLUME_STEP),
            Some(Value::Number(25, 1, 50))
        );
        assert_eq!(value(&tv, true, field::VOICE), Some(Value::Checkbox(true)));
        assert_eq!(value(&tv, false, field::VOICE), None);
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
            (field::VOICE, "true"),
        ]);
        let tv = apply(&texts, tv, &input, true).expect("valid");
        let options = tv.options();
        assert!(options.cast_media_info);
        assert!(!options.cast_volume);
        assert!(!options.internet_metadata);
        assert!(options.voice);
        assert_eq!(options.volume_step(), 5);
        // A decimal form of a whole number; a box without a value is off.
        let input = values(&[(field::VOLUME_STEP, "50.0")]);
        let tv = apply(&texts, tv, &input, true).expect("valid");
        assert_eq!(tv.options().volume_step(), 50);
        assert!(!tv.options().voice, "an unchecked box is off");
    }

    #[test]
    fn a_volume_step_out_of_range_is_refused_naming_the_field() {
        let texts = catalog().expect("a catalog");
        for step in ["70", "0", "-1", "7.5", "ten", ""] {
            let input = values(&[(field::VOLUME_STEP, step)]);
            let error =
                apply(&texts, Tv::new("AABBCCDDEEFF"), &input, true).expect_err("out of range");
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
            value(&tv, false, field::LONG_PRESS),
            Some(Value::Number(1200, 500, 3000))
        );
        for (entered, stored) in [("1500", 1500), ("500", 500), ("3000", 3000), ("900.0", 900)] {
            let input = values(&[(field::VOLUME_STEP, "10"), (field::LONG_PRESS, entered)]);
            let tv = apply(&texts, tv.clone(), &input, true).expect("valid");
            assert_eq!(tv.options().long_press_ms(), stored, "{entered}");
        }
        for entered in ["4000", "499", "0", "-800", "800.5", "long", ""] {
            let input = values(&[(field::VOLUME_STEP, "10"), (field::LONG_PRESS, entered)]);
            let error = apply(&texts, tv.clone(), &input, true).expect_err("out of range");
            assert_eq!(error.kind(), SetupErrorKind::InvalidInput, "{entered}");
            let message = error
                .message()
                .and_then(|m| m.get("en"))
                .unwrap_or_default();
            assert!(message.contains("long-press duration"), "{message}");
        }
        // A page without the field keeps the value.
        let input = values(&[(field::VOLUME_STEP, "10")]);
        let kept = apply(&texts, tv, &input, true).expect("valid");
        assert_eq!(kept.options().long_press_ms(), 1200);
    }

    #[tokio::test]
    async fn the_long_press_duration_is_asked_again_out_of_range() {
        let texts = catalog().expect("a catalog");
        let tv = Tv::new("AABBCCDDEEFF");
        let form = form(&texts, &tv, true, &expert()).expect("a form");
        let script = SetupScript::new().answer(
            "TV options",
            [(field::VOLUME_STEP, "10"), (field::LONG_PRESS, "4000")],
        );
        let answered = script.ui().ask(form).await.expect("answered");
        let refused = apply(&texts, tv.clone(), &answered, true).expect_err("refused");
        assert_eq!(refused.kind(), SetupErrorKind::InvalidInput);
        let shown = script.shown();
        let field = shown[0]
            .fields()
            .iter()
            .position(|id| *id == field::LONG_PRESS);
        assert!(field.is_some(), "{:?}", shown[0].fields());
    }

    #[test]
    fn voice_keeps_its_value_when_the_page_did_not_show_it() {
        let texts = catalog().expect("a catalog");
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().voice = true;
        let input = values(&[(field::VOLUME_STEP, "10")]);
        let tv = apply(&texts, tv, &input, false).expect("valid");
        assert!(tv.options().voice);
    }
}

//! The record of a configured TV and its stored form (design D3, D4, D10 and D11 of the change
//! `device-store`). Pure: no file is read or written here.
//!
//! The stored form is one JSON object per TV. Every member but `id` has a default, a member of
//! the wrong type takes its default, and members this version does not know are kept and written
//! back unchanged, so that a backup of an earlier or a later version can be restored.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::ops::RangeInclusive;

use androidtv_remote::Identity;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use ucr_integration::config::DeviceConfig;

/// The volume step of a TV that has none, or one outside [`VOLUME_STEPS`].
pub const DEFAULT_VOLUME_STEP: u8 = 10;

/// The volume steps a TV can have.
pub const VOLUME_STEPS: RangeInclusive<u8> = 1..=50;

/// The long-press duration of a TV that has none, or one outside [`LONG_PRESS_MS`], in
/// milliseconds: the 0.8 s of the Python driver (design D15 of the change remote-entity).
pub const DEFAULT_LONG_PRESS_MS: u16 = 800;

/// The long-press durations a TV can have, in milliseconds.
pub const LONG_PRESS_MS: RangeInclusive<u16> = 500..=3000;

/// Why a stored identity cannot be used: the error of the protocol crate, which names the part
/// that failed and never quotes the PEM text.
pub type IdentityError = androidtv_remote::Error;

/// The client identity a TV was paired with: certificate and private key as PEM text, as they
/// were read from the Python driver's files or generated at a pairing.
///
/// Its `Debug` prints neither of them. The text is checked only when it is
/// [loaded](Self::load): a stored identity that does not load is treated as no identity.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct StoredIdentity {
    certificate: String,
    key: String,
}

impl std::fmt::Debug for StoredIdentity {
    /// Never prints the certificate or the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StoredIdentity { .. }")
    }
}

impl StoredIdentity {
    /// The identity with the PEM text of its certificate and its private key, such as the
    /// `certificate_pem` and `key_pem` of a generated identity after a pairing.
    #[must_use]
    pub fn new(certificate_pem: String, key_pem: String) -> Self {
        Self {
            certificate: certificate_pem,
            key: key_pem,
        }
    }

    /// The identity for a connection.
    ///
    /// # Errors
    ///
    /// When the certificate or the key cannot be read, or the key does not belong to the
    /// certificate. The TV then has no usable identity and needs pairing.
    pub fn load(&self) -> Result<Identity, IdentityError> {
        Identity::from_pem(self.certificate.as_bytes(), self.key.as_bytes())
    }

    /// The identity of a member `identity`: an object with the texts `certificate` and `key`.
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let certificate = object.get("certificate")?.as_str()?;
        let key = object.get("key")?.as_str()?;
        Some(Self::new(certificate.to_owned(), key.to_owned()))
    }
}

/// The options of a TV, which the user chooses in the setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Media information from Google Cast.
    pub cast_media_info: bool,
    /// The volume through Google Cast, in steps of [`volume_step`](Self::volume_step).
    pub cast_volume: bool,
    volume_step: u8,
    /// App names and icons from the internet.
    pub internet_metadata: bool,
    /// Voice commands.
    pub voice: bool,
    long_press_ms: u16,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cast_media_info: false,
            cast_volume: false,
            volume_step: DEFAULT_VOLUME_STEP,
            internet_metadata: false,
            voice: false,
            long_press_ms: DEFAULT_LONG_PRESS_MS,
        }
    }
}

impl Options {
    /// The volume step of the volume through Google Cast, from 1 to 50.
    #[must_use]
    pub fn volume_step(&self) -> u8 {
        self.volume_step
    }

    /// Sets the volume step. A step outside 1 to 50 becomes [`DEFAULT_VOLUME_STEP`].
    pub fn set_volume_step(&mut self, step: u8) {
        self.volume_step = if VOLUME_STEPS.contains(&step) {
            step
        } else {
            DEFAULT_VOLUME_STEP
        };
    }

    /// How long a long press lasts whose length the driver decides, in milliseconds, from 500 to
    /// 3000.
    #[must_use]
    pub fn long_press_ms(&self) -> u16 {
        self.long_press_ms
    }

    /// Sets the long-press duration. One outside 500 to 3000 becomes [`DEFAULT_LONG_PRESS_MS`].
    pub fn set_long_press_ms(&mut self, millis: u16) {
        self.long_press_ms = if LONG_PRESS_MS.contains(&millis) {
            millis
        } else {
            DEFAULT_LONG_PRESS_MS
        };
    }
}

/// What changed between two versions of a TV, for the followers of the store (design D11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changed {
    /// The address, the identity or the option "voice": what a connection uses or asks the TV
    /// for (design D9 of the change voice-assistant).
    pub connection: bool,
    /// The mark "needs pairing".
    pub mark: bool,
    /// Manufacturer or model.
    pub device_info: bool,
    /// The name, an option or whether the TV offers push-to-talk: what the entities show
    /// (design D17 of the change voice-assistant).
    pub entities: bool,
}

impl Changed {
    /// Whether anything of the above changed.
    #[must_use]
    pub fn any(&self) -> bool {
        self.connection || self.mark || self.device_info || self.entities
    }
}

/// A configured TV as the driver stores it.
///
/// Its `Debug` prints neither the identity nor the values of members this version does not
/// know; the record is never logged as a whole.
#[derive(Clone, PartialEq)]
pub struct Tv {
    id: String,
    name: String,
    address: String,
    manufacturer: String,
    model: String,
    /// Whether the TV offers push-to-talk: device information, not an option (design D17 of the
    /// change voice-assistant).
    supports_push_to_talk: bool,
    needs_pairing: bool,
    options: Options,
    identity: Option<StoredIdentity>,
    python_files: Vec<String>,
    /// The members this version does not know, written back unchanged.
    unknown: Map<String, Value>,
}

impl std::fmt::Debug for Tv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tv")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("address", &self.address)
            .field("manufacturer", &self.manufacturer)
            .field("model", &self.model)
            .field("supports_push_to_talk", &self.supports_push_to_talk)
            .field("needs_pairing", &self.needs_pairing)
            .field("options", &self.options)
            .field("identity", &self.identity)
            .field("python_files", &self.python_files)
            .field("unknown", &self.unknown.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Tv {
    /// A TV with the identifier, named by it, without address and identity, and with the
    /// default options.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            address: String::new(),
            manufacturer: String::new(),
            model: String::new(),
            supports_push_to_talk: false,
            needs_pairing: false,
            options: Options::default(),
            identity: None,
            python_files: Vec::new(),
            unknown: Map::new(),
        }
    }

    /// The identifier of the TV, from which the identifiers of its entities are derived. It
    /// never changes.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The name of the TV for the user.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The network address; empty when the TV is to be searched by its identifier.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The manufacturer; empty until it is known.
    #[must_use]
    pub fn manufacturer(&self) -> &str {
        &self.manufacturer
    }

    /// The model; empty until it is known.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Whether the TV offers push-to-talk, as the driver learned it last; `false` until it is
    /// known.
    #[must_use]
    pub fn supports_push_to_talk(&self) -> bool {
        self.supports_push_to_talk
    }

    /// Whether the TV has to be paired again.
    #[must_use]
    pub fn needs_pairing(&self) -> bool {
        self.needs_pairing
    }

    /// The options the user chose.
    #[must_use]
    pub fn options(&self) -> &Options {
        &self.options
    }

    /// The identity the TV was paired with, if there is one.
    #[must_use]
    pub fn identity(&self) -> Option<&StoredIdentity> {
        self.identity.as_ref()
    }

    /// The names of the Python driver's files the identity was imported from, which are
    /// deleted when the TV is removed (design D14). Empty for a TV paired by this driver.
    #[must_use]
    pub fn python_files(&self) -> &[String] {
        &self.python_files
    }

    /// Sets the name. An empty name becomes the identifier.
    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        self.name = if name.is_empty() {
            self.id.clone()
        } else {
            name
        };
    }

    /// Sets the address; empty to search the TV by its identifier.
    pub fn set_address(&mut self, address: impl Into<String>) {
        self.address = address.into();
    }

    /// Sets the manufacturer.
    pub fn set_manufacturer(&mut self, manufacturer: impl Into<String>) {
        self.manufacturer = manufacturer.into();
    }

    /// Sets the model.
    pub fn set_model(&mut self, model: impl Into<String>) {
        self.model = model.into();
    }

    /// Sets whether the TV offers push-to-talk.
    pub fn set_supports_push_to_talk(&mut self, supports: bool) {
        self.supports_push_to_talk = supports;
    }

    /// Sets or removes the mark "needs pairing".
    pub fn set_needs_pairing(&mut self, needs_pairing: bool) {
        self.needs_pairing = needs_pairing;
    }

    /// The options, to change them.
    pub fn options_mut(&mut self) -> &mut Options {
        &mut self.options
    }

    /// Sets or removes the identity. Another identity than the stored one drops the names of
    /// the Python files: the TV no longer uses them (design D14).
    pub fn set_identity(&mut self, identity: Option<StoredIdentity>) {
        if self.identity != identity {
            self.python_files.clear();
        }
        self.identity = identity;
    }

    /// Records the Python driver's files that belong to the TV.
    pub(crate) fn set_python_files(&mut self, files: Vec<String>) {
        self.python_files = files;
    }

    /// What changed from `old` to this version of the TV.
    #[must_use]
    pub fn changed(&self, old: &Tv) -> Changed {
        Changed {
            connection: self.address != old.address
                || self.identity != old.identity
                || self.options.voice != old.options.voice,
            mark: self.needs_pairing != old.needs_pairing,
            device_info: self.manufacturer != old.manufacturer || self.model != old.model,
            entities: self.name != old.name
                || self.options != old.options
                || self.supports_push_to_talk != old.supports_push_to_talk,
        }
    }

    /// The TV a setup stores in place of the stored one (design D10), for
    /// `DeviceSetup::merge` of the SDK. `before` is the TV as the setup took it, `stored` as
    /// it is stored now, `edited` as the setup leaves it.
    ///
    /// - Address, manufacturer, model, push-to-talk support: the setup's value where it changed
    ///   it against `before`, else the stored one, which the running driver may have changed
    ///   meanwhile.
    /// - The mark: the setup's after a new pairing (another identity than the stored one),
    ///   else as the address.
    /// - Name, options, identity: the setup's.
    /// - The names of the Python files: the stored ones while the setup's identity is the
    ///   stored one, else the setup's; a new pairing does not use them (design D14).
    /// - Unknown members: the stored ones, with those of the setup over them.
    #[must_use]
    pub fn merge(before: Option<&Tv>, stored: &Tv, edited: Tv) -> Tv {
        let by_setup =
            |value: fn(&Tv) -> &str| before.is_some_and(|before| value(before) != value(&edited));
        let pick = |value: fn(&Tv) -> &str| {
            if by_setup(value) {
                value(&edited).to_owned()
            } else {
                value(stored).to_owned()
            }
        };
        let address = pick(|tv| &tv.address);
        let manufacturer = pick(|tv| &tv.manufacturer);
        let model = pick(|tv| &tv.model);
        let supports_push_to_talk = if before
            .is_some_and(|before| before.supports_push_to_talk != edited.supports_push_to_talk)
        {
            edited.supports_push_to_talk
        } else {
            stored.supports_push_to_talk
        };
        let mark_by_setup = edited.identity != stored.identity
            || before.is_some_and(|before| before.needs_pairing != edited.needs_pairing);
        let needs_pairing = if mark_by_setup {
            edited.needs_pairing
        } else {
            stored.needs_pairing
        };
        let python_files = if edited.identity == stored.identity {
            stored.python_files.clone()
        } else {
            edited.python_files
        };
        let mut unknown = stored.unknown.clone();
        unknown.extend(edited.unknown);
        Tv {
            id: edited.id,
            name: edited.name,
            address,
            manufacturer,
            model,
            supports_push_to_talk,
            needs_pairing,
            options: edited.options,
            identity: edited.identity,
            python_files,
            unknown,
        }
    }
}

impl DeviceConfig for Tv {
    fn id(&self) -> &str {
        &self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    /// The identifier without regard to case and to `:` or `-`, so that a TV found with its
    /// identifier written another way is recognised as configured.
    fn matches(&self, id: &str) -> bool {
        let normalised = |id: &str| {
            id.chars()
                .filter(|c| *c != ':' && *c != '-')
                .map(|c| c.to_ascii_uppercase())
                .collect::<String>()
        };
        self.id == id || normalised(&self.id) == normalised(id)
    }
}

/// A member of a JSON object as the import and the stored form read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Member<T> {
    /// Not there, or `null`.
    Absent,
    /// A value of the expected type.
    Valid(T),
    /// A value of another type, or out of range.
    Invalid,
}

impl<T> Member<T> {
    /// The value, or `default` when it is absent or invalid.
    pub(crate) fn or(self, default: T) -> T {
        match self {
            Member::Valid(value) => value,
            Member::Absent | Member::Invalid => default,
        }
    }
}

/// Takes the member `name` out of `object` and reads it with `read`.
fn take<T>(
    object: &mut Map<String, Value>,
    name: &str,
    read: impl FnOnce(&Value) -> Option<T>,
) -> Member<T> {
    match object.remove(name) {
        None | Some(Value::Null) => Member::Absent,
        Some(value) => read(&value).map_or(Member::Invalid, Member::Valid),
    }
}

/// Takes a text member.
pub(crate) fn take_text(object: &mut Map<String, Value>, name: &str) -> Member<String> {
    take(object, name, |value| value.as_str().map(str::to_owned))
}

/// Takes a boolean member.
pub(crate) fn take_bool(object: &mut Map<String, Value>, name: &str) -> Member<bool> {
    take(object, name, Value::as_bool)
}

/// Takes a volume step: a whole number from 1 to 50, also written as a decimal number such as
/// `5.0`. Another number or another type is invalid.
pub(crate) fn take_volume_step(object: &mut Map<String, Value>, name: &str) -> Member<u8> {
    take(object, name, |value| {
        let number = value.as_number()?;
        let whole = match number.as_u64() {
            Some(whole) => whole,
            None => {
                let decimal = number.as_f64()?;
                if decimal.fract() != 0.0 || !(0.0..=255.0).contains(&decimal) {
                    return None;
                }
                // A whole number from 0 to 255, checked above.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let whole = decimal as u64;
                whole
            }
        };
        u8::try_from(whole)
            .ok()
            .filter(|step| VOLUME_STEPS.contains(step))
    })
}

/// Takes a long-press duration: a whole number from 500 to 3000, also written as a decimal number
/// such as `800.0`. Another number or another type is invalid.
pub(crate) fn take_long_press_ms(object: &mut Map<String, Value>, name: &str) -> Member<u16> {
    take(object, name, |value| {
        let number = value.as_number()?;
        let whole = match number.as_u64() {
            Some(whole) => whole,
            None => {
                let decimal = number.as_f64()?;
                if decimal.fract() != 0.0 || !(0.0..=65_535.0).contains(&decimal) {
                    return None;
                }
                // A whole number from 0 to 65535, checked above.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let whole = decimal as u64;
                whole
            }
        };
        u16::try_from(whole)
            .ok()
            .filter(|millis| LONG_PRESS_MS.contains(millis))
    })
}

/// The members of the stored form, in the order they are written.
mod member {
    pub const ID: &str = "id";
    pub const NAME: &str = "name";
    pub const ADDRESS: &str = "address";
    pub const MANUFACTURER: &str = "manufacturer";
    pub const MODEL: &str = "model";
    pub const SUPPORTS_PUSH_TO_TALK: &str = "supports_push_to_talk";
    pub const NEEDS_PAIRING: &str = "needs_pairing";
    pub const CAST_MEDIA_INFO: &str = "cast_media_info";
    pub const CAST_VOLUME: &str = "cast_volume";
    pub const VOLUME_STEP: &str = "volume_step";
    pub const INTERNET_METADATA: &str = "internet_metadata";
    pub const VOICE: &str = "voice";
    pub const LONG_PRESS_MS: &str = "long_press_ms";
    pub const IDENTITY: &str = "identity";
    pub const PYTHON_FILES: &str = "python_files";
}

/// The stored form as it is written.
#[derive(Serialize)]
struct StoredForm<'a> {
    id: &'a str,
    name: &'a str,
    address: &'a str,
    manufacturer: &'a str,
    model: &'a str,
    supports_push_to_talk: bool,
    needs_pairing: bool,
    cast_media_info: bool,
    cast_volume: bool,
    volume_step: u8,
    internet_metadata: bool,
    voice: bool,
    long_press_ms: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    identity: Option<&'a StoredIdentity>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    python_files: &'a [String],
    #[serde(flatten)]
    unknown: &'a Map<String, Value>,
}

impl Serialize for Tv {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        StoredForm {
            id: &self.id,
            name: &self.name,
            address: &self.address,
            manufacturer: &self.manufacturer,
            model: &self.model,
            supports_push_to_talk: self.supports_push_to_talk,
            needs_pairing: self.needs_pairing,
            cast_media_info: self.options.cast_media_info,
            cast_volume: self.options.cast_volume,
            volume_step: self.options.volume_step,
            internet_metadata: self.options.internet_metadata,
            voice: self.options.voice,
            long_press_ms: self.options.long_press_ms,
            identity: self.identity.as_ref(),
            python_files: &self.python_files,
            unknown: &self.unknown,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Tv {
    /// Reads a TV leniently: only a missing `id`, or one that is not a text, is an error. The
    /// error names no value.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut object = Map::<String, Value>::deserialize(deserializer)?;
        let Member::Valid(id) = take_text(&mut object, member::ID) else {
            return Err(serde::de::Error::custom("a TV without the text `id`"));
        };
        Ok(Tv::from_object(id, &mut object))
    }
}

impl Tv {
    /// The TV with `id` and the members of the stored form in `object`; the members left in
    /// `object` are kept as unknown.
    fn from_object(id: String, object: &mut Map<String, Value>) -> Tv {
        let mut tv = Tv::new(id);
        tv.set_name(take_text(object, member::NAME).or(String::new()));
        tv.address = take_text(object, member::ADDRESS).or(String::new());
        tv.manufacturer = take_text(object, member::MANUFACTURER).or(String::new());
        tv.model = take_text(object, member::MODEL).or(String::new());
        tv.supports_push_to_talk = take_bool(object, member::SUPPORTS_PUSH_TO_TALK).or(false);
        tv.needs_pairing = take_bool(object, member::NEEDS_PAIRING).or(false);
        tv.options = Options {
            cast_media_info: take_bool(object, member::CAST_MEDIA_INFO).or(false),
            cast_volume: take_bool(object, member::CAST_VOLUME).or(false),
            volume_step: take_volume_step(object, member::VOLUME_STEP).or(DEFAULT_VOLUME_STEP),
            internet_metadata: take_bool(object, member::INTERNET_METADATA).or(false),
            voice: take_bool(object, member::VOICE).or(false),
            long_press_ms: take_long_press_ms(object, member::LONG_PRESS_MS)
                .or(DEFAULT_LONG_PRESS_MS),
        };
        tv.identity = match take(object, member::IDENTITY, StoredIdentity::from_value) {
            Member::Valid(identity) => Some(identity),
            Member::Absent | Member::Invalid => None,
        };
        tv.python_files = take(object, member::PYTHON_FILES, |value| {
            value
                .as_array()?
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect()
        })
        .or(Vec::new());
        tv.unknown = std::mem::take(object);
        tv
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use serde_json::json;

    use super::*;

    /// A PKCS#1 identity in the form the Python driver wrote, generated for the fixtures.
    const PKCS1_CERTIFICATE: &str =
        include_str!("../../tests/fixtures/python/v0.4-single/androidtv_remote_cert.pem");
    const PKCS1_KEY: &str =
        include_str!("../../tests/fixtures/python/v0.4-single/androidtv_remote_key.pem");

    /// A PKCS#8 identity, generated once for these tests as a pairing does.
    fn pkcs8() -> &'static StoredIdentity {
        static IDENTITY: OnceLock<StoredIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| {
            let generated = Identity::generate("test").expect("generated");
            StoredIdentity::new(generated.certificate_pem, generated.key_pem)
        })
    }

    fn pkcs1() -> StoredIdentity {
        StoredIdentity::new(PKCS1_CERTIFICATE.to_owned(), PKCS1_KEY.to_owned())
    }

    fn read(value: Value) -> Tv {
        serde_json::from_value(value).expect("a TV")
    }

    fn full() -> Value {
        json!({
            "id": "AABBCCDDEEFF",
            "name": "Living room",
            "address": "192.0.2.20",
            "manufacturer": "Google",
            "model": "Chromecast HD",
            "supports_push_to_talk": true,
            "needs_pairing": true,
            "cast_media_info": true,
            "cast_volume": true,
            "volume_step": 5,
            "internet_metadata": true,
            "voice": true,
            "long_press_ms": 1500,
            "identity": { "certificate": PKCS1_CERTIFICATE, "key": PKCS1_KEY },
            "python_files": ["androidtv_AABBCCDDEEFF_remote_cert.pem"]
        })
    }

    #[test]
    fn a_record_with_only_an_id_gets_every_default() {
        let tv = read(json!({ "id": "AABBCCDDEEFF" }));
        assert_eq!(tv, Tv::new("AABBCCDDEEFF"));
        assert_eq!(tv.id(), "AABBCCDDEEFF");
        assert_eq!(tv.name(), "AABBCCDDEEFF");
        assert_eq!(tv.address(), "");
        assert_eq!(tv.manufacturer(), "");
        assert_eq!(tv.model(), "");
        assert!(!tv.supports_push_to_talk());
        assert!(!tv.needs_pairing());
        assert_eq!(*tv.options(), Options::default());
        assert_eq!(tv.options().volume_step(), 10);
        assert_eq!(tv.identity(), None);
        assert!(tv.python_files().is_empty());
    }

    #[test]
    fn a_record_without_a_text_id_is_an_error_that_quotes_nothing() {
        // A value that is not an object is refused by `serde_json` itself, whose message can
        // quote it: the SDK and the import report only its position.
        for value in [
            json!({ "name": "secret-value" }),
            json!({ "id": 7, "key": "secret-value" }),
        ] {
            let error = serde_json::from_value::<Tv>(value).expect_err("no TV");
            assert!(!error.to_string().contains("secret-value"), "{error}");
        }
        let error = serde_json::from_str::<Vec<Tv>>(r#"[{"id": 7, "key": "secret-value"}]"#)
            .expect_err("no TV");
        assert!(!error.to_string().contains("secret-value"), "{error}");
        assert_eq!(error.line(), 1);
    }

    #[test]
    fn a_full_record_round_trips_to_the_same_json() {
        let tv = read(full());
        assert_eq!(tv.name(), "Living room");
        assert!(tv.needs_pairing());
        assert!(tv.supports_push_to_talk());
        assert_eq!(tv.options().volume_step(), 5);
        assert_eq!(tv.identity(), Some(&pkcs1()));
        assert_eq!(serde_json::to_value(&tv).expect("JSON"), full());
    }

    #[test]
    fn an_unknown_member_survives_read_change_and_write() {
        let mut value = full();
        value["later_option"] = json!({ "nested": [1, 2] });
        let mut tv = read(value);
        tv.set_address("192.0.2.30");
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["later_option"], json!({ "nested": [1, 2] }));
        assert_eq!(written["address"], "192.0.2.30");
        // Read again, it is still there.
        let again: Tv = serde_json::from_value(written).expect("a TV");
        assert_eq!(
            serde_json::to_value(&again).expect("JSON")["later_option"],
            json!({ "nested": [1, 2] })
        );
    }

    #[test]
    fn a_volume_step_outside_1_to_50_reads_as_10() {
        for (step, expected) in [
            (json!(0), 10),
            (json!(51), 10),
            (json!(70), 10),
            (json!(-5), 10),
            (json!(1), 1),
            (json!(50), 50),
            (json!(5.0), 5),
            (json!(5.5), 10),
            (json!("5"), 10),
        ] {
            let tv = read(json!({ "id": "A", "volume_step": step }));
            assert_eq!(tv.options().volume_step(), expected, "{step}");
        }
        let mut options = Options::default();
        options.set_volume_step(0);
        assert_eq!(options.volume_step(), 10);
        options.set_volume_step(50);
        assert_eq!(options.volume_step(), 50);
    }

    #[test]
    fn a_record_without_a_long_press_duration_reads_800() {
        let tv = read(json!({ "id": "A", "volume_step": 5 }));
        assert_eq!(tv.options().long_press_ms(), 800);
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["long_press_ms"], 800);
    }

    #[test]
    fn a_long_press_duration_outside_500_to_3000_reads_as_800() {
        for (millis, expected) in [
            (json!(4000), 800),
            (json!(100), 800),
            (json!(499), 800),
            (json!(3001), 800),
            (json!(-800), 800),
            (json!(1e9), 800),
            (json!("1500"), 800),
            (json!(1500.5), 800),
            (json!(500), 500),
            (json!(3000), 3000),
            (json!(1500), 1500),
            (json!(1500.0), 1500),
        ] {
            let tv = read(json!({ "id": "A", "long_press_ms": millis }));
            assert_eq!(tv.options().long_press_ms(), expected, "{millis}");
        }
        let mut options = Options::default();
        options.set_long_press_ms(4000);
        assert_eq!(options.long_press_ms(), 800);
        options.set_long_press_ms(1500);
        assert_eq!(options.long_press_ms(), 1500);
        options.set_long_press_ms(100);
        assert_eq!(options.long_press_ms(), 800);
    }

    #[test]
    fn a_long_press_duration_is_kept_next_to_an_unknown_member_of_an_older_record() {
        let mut tv = read(json!({ "id": "A", "later_option": true }));
        tv.options_mut().set_long_press_ms(1500);
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["long_press_ms"], 1500);
        assert_eq!(written["later_option"], true);
        let again = read(written);
        assert_eq!(again.options().long_press_ms(), 1500);
    }

    /// A record or a backup written before push-to-talk support was stored reads `false`; one
    /// written with it keeps `true` (design D17 of the change voice-assistant).
    #[test]
    fn a_record_without_push_to_talk_support_reads_false() {
        let tv = read(json!({ "id": "A", "voice": true, "model": "SHIELD" }));
        assert!(!tv.supports_push_to_talk());
        assert!(tv.options().voice);
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["supports_push_to_talk"], false);
        let mut tv = tv;
        tv.set_supports_push_to_talk(true);
        let again = read(serde_json::to_value(&tv).expect("JSON"));
        assert!(again.supports_push_to_talk());
        // A value of the wrong type reads `false`.
        let tv = read(json!({ "id": "A", "supports_push_to_talk": "yes" }));
        assert!(!tv.supports_push_to_talk());
    }

    /// An older record's unknown member stays next to the new member.
    #[test]
    fn push_to_talk_support_is_kept_next_to_an_unknown_member_of_an_older_record() {
        let mut tv = read(json!({ "id": "A", "later_option": [1] }));
        tv.set_supports_push_to_talk(true);
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["supports_push_to_talk"], true);
        assert_eq!(written["later_option"], json!([1]));
        let again = read(written);
        assert!(again.supports_push_to_talk());
    }

    #[test]
    fn merge_keeps_the_stored_push_to_talk_support_unless_the_setup_changed_it() {
        let before = tv(Some(&pkcs1()));
        let mut stored = before.clone();
        stored.set_supports_push_to_talk(true);
        // Learned by the driver during a configure: kept.
        let merged = Tv::merge(Some(&before), &stored, before.clone());
        assert!(merged.supports_push_to_talk());
        // Learned by the setup's reading after a pairing: the setup's.
        let mut edited = stored.clone();
        edited.set_supports_push_to_talk(false);
        let merged = Tv::merge(Some(&stored), &stored, edited);
        assert!(!merged.supports_push_to_talk());
    }

    #[test]
    fn a_member_of_the_wrong_type_takes_its_default() {
        let tv = read(json!({
            "id": "A",
            "name": 3,
            "address": false,
            "needs_pairing": "yes",
            "voice": 1,
            "identity": "text",
            "python_files": [1]
        }));
        assert_eq!(tv, Tv::new("A"));
        // And it is not kept as an unknown member.
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["needs_pairing"], false);
        assert_eq!(written.get("identity"), None);
    }

    #[test]
    fn matches_ignores_case_and_separators_and_keeps_the_id() {
        let tv = Tv::new("AABBCCDDEEFF");
        assert!(tv.matches("aa:bb:cc:dd:ee:ff"));
        assert!(tv.matches("AA-BB-CC-DD-EE-FF"));
        assert!(tv.matches("AABBCCDDEEFF"));
        assert!(!tv.matches("AABBCCDDEEF0"));
        assert_eq!(tv.id(), "AABBCCDDEEFF");
        assert!(Tv::new("aa:bb:cc:dd:ee:ff").matches("AABBCCDDEEFF"));
    }

    #[test]
    fn debug_prints_no_identity_and_no_unknown_value() {
        let mut value = full();
        value["token"] = json!("secret-value");
        let tv = read(value);
        let debug = format!("{tv:?}");
        assert!(!debug.contains("BEGIN"), "{debug}");
        assert!(!debug.contains("secret-value"), "{debug}");
        assert!(debug.contains("token"), "{debug}");
        assert_eq!(format!("{:?}", pkcs1()), "StoredIdentity { .. }");
    }

    #[test]
    fn load_accepts_pkcs1_and_pkcs8_and_refuses_an_empty_key() {
        pkcs1().load().expect("PKCS#1 loads");
        pkcs8().load().expect("PKCS#8 loads");
        let empty = StoredIdentity::new(PKCS1_CERTIFICATE.to_owned(), String::new());
        assert!(empty.load().is_err());
        // A key of another identity.
        let mixed = StoredIdentity::new(PKCS1_CERTIFICATE.to_owned(), pkcs8().key.clone());
        assert!(mixed.load().is_err());
    }

    /// A TV for the tables of `merge` and `changed`.
    fn tv(identity: Option<&StoredIdentity>) -> Tv {
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.set_name("TV");
        tv.set_address("192.0.2.1");
        tv.set_manufacturer("Google");
        tv.set_model("Chromecast HD");
        tv.set_identity(identity.cloned());
        tv
    }

    #[test]
    fn merge_keeps_what_the_driver_stored_and_takes_what_the_setup_changed() {
        let one = pkcs1();
        let two = pkcs8().clone();
        let before = tv(Some(&one));

        // An address stored by the driver during a configure is kept.
        let mut stored = before.clone();
        stored.set_address("192.0.2.2");
        let mut edited = before.clone();
        edited.set_name("Living room");
        edited.options_mut().voice = true;
        let merged = Tv::merge(Some(&before), &stored, edited);
        assert_eq!(merged.address(), "192.0.2.2");
        // Name and options come from the setup.
        assert_eq!(merged.name(), "Living room");
        assert!(merged.options().voice);

        // An address changed by the setup wins.
        let mut edited = before.clone();
        edited.set_address("192.0.2.3");
        let merged = Tv::merge(Some(&before), &stored, edited);
        assert_eq!(merged.address(), "192.0.2.3");

        // Device information completed by the driver is kept.
        let mut stored = before.clone();
        stored.set_model("Chromecast 4K");
        let merged = Tv::merge(Some(&before), &stored, before.clone());
        assert_eq!(merged.model(), "Chromecast 4K");

        // A new identity clears the mark even when the driver set it meanwhile.
        let mut stored = before.clone();
        stored.set_needs_pairing(true);
        let mut edited = before.clone();
        edited.set_identity(Some(two.clone()));
        let merged = Tv::merge(Some(&before), &stored, edited);
        assert!(!merged.needs_pairing());
        assert_eq!(merged.identity(), Some(&two));

        // The same identity keeps the driver's mark.
        let merged = Tv::merge(Some(&before), &stored, before.clone());
        assert!(merged.needs_pairing());
        assert_eq!(merged.identity(), Some(&one));

        // Without `before`, the stored values stay where the setup has no new identity.
        let merged = Tv::merge(None, &stored, before.clone());
        assert!(merged.needs_pairing());
        assert_eq!(merged.address(), "192.0.2.1");
    }

    #[test]
    fn merge_keeps_unknown_members_and_the_python_files_of_the_same_identity() {
        let mut stored = full();
        stored["later"] = json!(1);
        stored["both"] = json!("stored");
        let stored = read(stored);
        let mut edited = full();
        edited["both"] = json!("edited");
        edited["python_files"] = json!([]);
        let edited = read(edited);
        let merged = Tv::merge(Some(&stored), &stored, edited);
        let written = serde_json::to_value(&merged).expect("JSON");
        assert_eq!(written["later"], 1);
        assert_eq!(written["both"], "edited");
        assert_eq!(
            merged.python_files(),
            ["androidtv_AABBCCDDEEFF_remote_cert.pem"]
        );
    }

    #[test]
    fn a_new_identity_drops_the_python_files() {
        let stored = read(full());
        assert_eq!(stored.python_files().len(), 1);

        // The same identity keeps them.
        let mut same = stored.clone();
        same.set_identity(Some(pkcs1()));
        assert_eq!(same.python_files(), stored.python_files());
        let merged = Tv::merge(Some(&stored), &stored, same);
        assert_eq!(merged.python_files(), stored.python_files());

        // A new pairing, also when the setup built the TV from the stored one.
        let mut paired = stored.clone();
        paired.set_identity(Some(pkcs8().clone()));
        assert!(paired.python_files().is_empty());
        let merged = Tv::merge(Some(&stored), &stored, paired);
        assert!(merged.python_files().is_empty());
        assert_eq!(merged.identity(), Some(pkcs8()));
        let merged = Tv::merge(None, &stored, Tv::new("AABBCCDDEEFF"));
        assert!(merged.python_files().is_empty());

        let mut removed = stored.clone();
        removed.set_identity(None);
        assert!(removed.python_files().is_empty());
    }

    #[test]
    fn changed_reports_each_kind_alone() {
        let old = tv(Some(&pkcs1()));
        let check = |change: fn(&mut Tv), expected: Changed| {
            let mut new = old.clone();
            change(&mut new);
            assert_eq!(new.changed(&old), expected);
        };
        let connection = Changed {
            connection: true,
            ..Changed::default()
        };
        check(|tv| tv.set_address("192.0.2.9"), connection);
        check(|tv| tv.set_identity(None), connection);
        check(
            |tv| tv.set_needs_pairing(true),
            Changed {
                mark: true,
                ..Changed::default()
            },
        );
        let device_info = Changed {
            device_info: true,
            ..Changed::default()
        };
        check(|tv| tv.set_manufacturer("NVIDIA"), device_info);
        check(|tv| tv.set_model("SHIELD"), device_info);
        let entities = Changed {
            entities: true,
            ..Changed::default()
        };
        check(|tv| tv.set_name("Bedroom"), entities);
        check(|tv| tv.options_mut().cast_media_info = true, entities);
        check(|tv| tv.options_mut().set_volume_step(3), entities);
        check(|tv| tv.options_mut().set_long_press_ms(1500), entities);
        check(|tv| tv.set_supports_push_to_talk(true), entities);
        // The option "voice" is asked of the TV when connecting, and shown by an entity.
        check(
            |tv| tv.options_mut().voice = true,
            Changed {
                connection: true,
                entities: true,
                ..Changed::default()
            },
        );
        assert!(!old.changed(&old).any());
    }
}

//! The record of a configured TV and its stored form (design D3, D4, D10 and D11 of the change
//! `device-store`). Pure: no file is read or written here.
//!
//! The stored form is one JSON object per TV. Every member but `id` has a default, a member of
//! the wrong type takes its default, and members this version does not know are kept and written
//! back unchanged, so that a backup of an earlier or a later version can be restored.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::hash::BuildHasher;
use std::ops::RangeInclusive;

use androidtv_remote::Identity;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use shield_remote::Fingerprint;
use tracing::warn;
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

/// The connection wait of a TV that has none, or one outside [`CONNECT_WAIT_MS`], in
/// milliseconds: the SDK's default wait (design D2 of the change connect-wait).
pub const DEFAULT_CONNECT_WAIT_MS: u16 = 1500;

/// The connection waits a TV can have, in milliseconds; 0 for no wait.
pub const CONNECT_WAIT_MS: RangeInclusive<u16> = 0..=5000;

/// The initial reconnection delay of a TV that has none, or one outside
/// [`RECONNECT_INITIAL_MS`], in milliseconds: the maintainers' decision of 2026-12-20 (design D3
/// of the change reconnect-policy).
pub const DEFAULT_RECONNECT_INITIAL_MS: u16 = 500;

/// The initial reconnection delays a TV can have, in milliseconds: from the SDK's least gap
/// between two attempts to the 10 s limit of an attempt.
pub const RECONNECT_INITIAL_MS: RangeInclusive<u16> = 50..=10_000;

/// The maximum reconnection delay of a TV that has none, or one outside [`RECONNECT_MAX_MS`], in
/// milliseconds: the maintainers' decision of 2026-12-20 (design D3 of the change
/// reconnect-policy).
pub const DEFAULT_RECONNECT_MAX_MS: u32 = 5000;

/// The maximum reconnection delays a TV can have, in milliseconds; never less than its initial
/// delay.
pub const RECONNECT_MAX_MS: RangeInclusive<u32> = 50..=300_000;

/// The growth factor of the reconnection delay of a TV that has none, or one outside
/// [`RECONNECT_FACTOR_TENTHS`], in tenths: 2.0, twice as long after each failed attempt.
pub const DEFAULT_RECONNECT_FACTOR_TENTHS: u8 = 20;

/// The growth factors of the reconnection delay a TV can have, in tenths: 1.0 to 4.0.
pub const RECONNECT_FACTOR_TENTHS: RangeInclusive<u8> = 10..=40;

/// The most characters of a stored version of a TV; a longer one is cut (design D4 of the change
/// voice-by-support).
pub const MAX_VERSION_CHARS: usize = 64;

/// A version of the TV, cut at [`MAX_VERSION_CHARS`] characters.
fn cut_version(version: String) -> String {
    match version.char_indices().nth(MAX_VERSION_CHARS) {
        Some((end, _)) => version[..end].to_owned(),
        None => version,
    }
}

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

/// The longest client identifier of a SHIELD pairing that is read; the driver creates 16
/// hexadecimal digits.
pub const MAX_SHIELD_CLIENT_ID: usize = 64;

/// Why a stored SHIELD identity cannot be used: the error of the crate `shield-remote`, which
/// names the part that failed and never quotes the PEM text.
pub type ShieldIdentityError = shield_remote::Error;

/// The pairing of a SHIELD's app service (design D9 of the change shield-apps): the identity the
/// SHIELD issued, the client identifier it was issued under, the fingerprint of the SHIELD's
/// certificate at the pairing, and the mark that the SHIELD no longer knows the pairing.
///
/// The identity and the client identifier are secrets: its `Debug` prints only the mark. The
/// PEM text is checked only when it is [loaded](Self::load).
#[derive(Clone, PartialEq, Eq)]
pub struct ShieldPairing {
    client_id: String,
    certificate: String,
    key: String,
    fingerprint: Fingerprint,
    needs_pairing: bool,
}

impl std::fmt::Debug for ShieldPairing {
    /// Never prints the client identifier, the certificate or the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShieldPairing")
            .field("needs_pairing", &self.needs_pairing)
            .finish_non_exhaustive()
    }
}

impl ShieldPairing {
    /// A pairing with the client identifier it was made under, the PEM text of the issued
    /// certificate and key, and the fingerprint of the SHIELD's certificate; without the mark.
    #[must_use]
    pub fn new(
        client_id: impl Into<String>,
        certificate_pem: impl Into<String>,
        key_pem: impl Into<String>,
        fingerprint: Fingerprint,
    ) -> Self {
        Self {
            client_id: client_id.into(),
            certificate: certificate_pem.into(),
            key: key_pem.into(),
            fingerprint,
            needs_pairing: false,
        }
    }

    /// The client identifier the SHIELD issued the identity under; a later pairing of the same
    /// TV uses it again. Secret: never logged.
    #[must_use]
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// The fingerprint of the SHIELD's certificate at the pairing.
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// Whether the SHIELD no longer knows the pairing.
    #[must_use]
    pub fn needs_pairing(&self) -> bool {
        self.needs_pairing
    }

    /// Sets or removes the mark that the SHIELD no longer knows the pairing.
    pub fn set_needs_pairing(&mut self, needs_pairing: bool) {
        self.needs_pairing = needs_pairing;
    }

    /// Whether `other` is the same pairing: the same client identifier and identity, whatever
    /// the mark.
    #[must_use]
    pub fn same_pairing(&self, other: &ShieldPairing) -> bool {
        self.client_id == other.client_id
            && self.certificate == other.certificate
            && self.key == other.key
    }

    /// The identity for a connection to the SHIELD's app service.
    ///
    /// # Errors
    ///
    /// When the key or the certificate cannot be read, or the key does not belong to the
    /// certificate.
    pub fn load(&self) -> Result<shield_remote::Identity, ShieldIdentityError> {
        shield_remote::Identity::from_pem(&self.key, &self.certificate)
    }

    /// The pairing of a member `shield`; `None` for a value out of range: a client identifier
    /// that is empty, longer than [`MAX_SHIELD_CLIENT_ID`] or not made of letters and digits, an
    /// empty certificate or key, a fingerprint that is not 64 hexadecimal digits, or a mark that
    /// is not a boolean.
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let text = |name: &str| object.get(name)?.as_str().filter(|text| !text.is_empty());
        let client_id = text("client_id").filter(|id| {
            id.len() <= MAX_SHIELD_CLIENT_ID && id.chars().all(|c| c.is_ascii_alphanumeric())
        })?;
        let certificate = text("certificate")?;
        let key = text("key")?;
        let fingerprint = text("fingerprint")?.parse().ok()?;
        let needs_pairing = match object.get("needs_pairing") {
            None | Some(Value::Null) => false,
            Some(value) => value.as_bool()?,
        };
        let mut pairing = Self::new(client_id, certificate, key, fingerprint);
        pairing.needs_pairing = needs_pairing;
        Some(pairing)
    }
}

impl Serialize for ShieldPairing {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Form<'a> {
            client_id: &'a str,
            certificate: &'a str,
            key: &'a str,
            fingerprint: String,
            needs_pairing: bool,
        }
        Form {
            client_id: &self.client_id,
            certificate: &self.certificate,
            key: &self.key,
            fingerprint: self.fingerprint.to_string(),
            needs_pairing: self.needs_pairing,
        }
        .serialize(serializer)
    }
}

/// The port of a TV's ADB service when the record names none: the port `adb tcpip` and the
/// setting "ADB over network" use.
pub const DEFAULT_ADB_PORT: u16 = adb_client::PORT;

/// Why a stored ADB key cannot be used: the error of the crate `adb-client`, which names what is
/// wrong and never quotes the PEM text.
pub type AdbKeyError = adb_client::Error;

/// ADB of a TV (design D13 of the change adb-features): the private key the driver has for this
/// TV, the port of the TV's ADB service, the mark that the TV does not know the key, and how often
/// ADB was set up again with this key.
///
/// The count makes each setup a change of the record, also one that keeps the key and the port: the
/// connection starts over with it, and a mark of an attempt from before it does not count.
///
/// The key is a secret: its `Debug` prints everything but the key. The PEM text is checked only
/// when it is [loaded](Self::load).
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Adb {
    key: String,
    port: u16,
    needs_authorisation: bool,
    /// Written once ADB was set up again.
    #[serde(skip_serializing_if = "is_zero")]
    set_ups: u32,
}

/// Whether the count of [`Adb::set_ups`] is left out of the record.
#[allow(clippy::trivially_copy_pass_by_ref)] // The signature serde asks for.
fn is_zero(count: &u32) -> bool {
    *count == 0
}

impl std::fmt::Debug for Adb {
    /// Never prints the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Adb")
            .field("port", &self.port)
            .field("needs_authorisation", &self.needs_authorisation)
            .field("set_ups", &self.set_ups)
            .finish_non_exhaustive()
    }
}

impl Adb {
    /// ADB with the PEM text of the private key and the port, without the mark. A port of 0
    /// becomes [`DEFAULT_ADB_PORT`].
    #[must_use]
    pub fn new(key_pem: impl Into<String>, port: u16) -> Self {
        Self {
            key: key_pem.into(),
            port: if port == 0 { DEFAULT_ADB_PORT } else { port },
            needs_authorisation: false,
            set_ups: 0,
        }
    }

    /// The same key set up again at `port`, after the TV took it: without the mark, and never equal
    /// to this one (design D11).
    #[must_use]
    pub fn set_up_again(&self, port: u16) -> Self {
        Self {
            set_ups: self.set_ups.wrapping_add(1),
            ..Self::new(self.key.clone(), port)
        }
    }

    /// How often ADB was set up again with this key.
    #[must_use]
    pub fn set_ups(&self) -> u32 {
        self.set_ups
    }

    /// The port of the TV's ADB service, never 0.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether the TV does not know the key: ADB has to be set up again.
    #[must_use]
    pub fn needs_authorisation(&self) -> bool {
        self.needs_authorisation
    }

    /// Sets or removes the mark that the TV does not know the key.
    pub fn set_needs_authorisation(&mut self, needs_authorisation: bool) {
        self.needs_authorisation = needs_authorisation;
    }

    /// Whether `other` has the same key, whatever the port and the mark.
    #[must_use]
    pub fn same_key(&self, other: &Adb) -> bool {
        self.key == other.key
    }

    /// Whether `other` has the same key from the same setup, whatever the port and the mark.
    #[must_use]
    pub fn same_set_up(&self, other: &Adb) -> bool {
        self.same_key(other) && self.set_ups == other.set_ups
    }

    /// A hash of the key alone, whatever the port and the mark, to tell two keys apart without
    /// holding one.
    #[must_use]
    pub(crate) fn hash_key(&self, keys: &impl BuildHasher) -> u64 {
        keys.hash_one(&self.key)
    }

    /// The key for a connection to the TV's ADB service.
    ///
    /// # Errors
    ///
    /// When the text is not a private key the client can use: RSA of 2048 bits as PEM.
    pub fn load(&self) -> Result<adb_client::Key, AdbKeyError> {
        adb_client::Key::from_pem(&self.key)
    }

    /// ADB of a member `adb`; `None` for a value out of range: a key that is empty or not a
    /// text, a port that is not a whole number from 1 to 65535, or a mark that is not a boolean.
    /// A port that is missing is [`DEFAULT_ADB_PORT`], a missing mark not set. A count that is
    /// missing or no count is 0: it is worth no key.
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let key = object.get("key")?.as_str().filter(|key| !key.is_empty())?;
        let port = match object.get("port") {
            None | Some(Value::Null) => DEFAULT_ADB_PORT,
            Some(port) => u16::try_from(port.as_u64()?)
                .ok()
                .filter(|port| *port != 0)?,
        };
        let needs_authorisation = match object.get("needs_authorisation") {
            None | Some(Value::Null) => false,
            Some(value) => value.as_bool()?,
        };
        let set_ups = object.get("set_ups").and_then(Value::as_u64);
        Some(Self {
            needs_authorisation,
            set_ups: set_ups.and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            ..Self::new(key, port)
        })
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
    long_press_ms: u16,
    connect_wait_ms: u16,
    reconnect_initial_ms: u16,
    reconnect_max_ms: u32,
    reconnect_factor_tenths: u8,
    /// A SHIELD app opens through its Play Store link while the SHIELD's app service is not
    /// connected and the app has no link of its own (design D5, D8 of the change shield-apps).
    /// The one option that is on by default.
    pub store_fallback: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cast_media_info: false,
            cast_volume: false,
            volume_step: DEFAULT_VOLUME_STEP,
            internet_metadata: false,
            long_press_ms: DEFAULT_LONG_PRESS_MS,
            connect_wait_ms: DEFAULT_CONNECT_WAIT_MS,
            reconnect_initial_ms: DEFAULT_RECONNECT_INITIAL_MS,
            reconnect_max_ms: DEFAULT_RECONNECT_MAX_MS,
            reconnect_factor_tenths: DEFAULT_RECONNECT_FACTOR_TENTHS,
            store_fallback: true,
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

    /// How long a command that wakes the Remote waits for the TV's connection, in milliseconds,
    /// from 0 to 5000; 0 for no wait (design D1 of the change connect-wait).
    #[must_use]
    pub fn connect_wait_ms(&self) -> u16 {
        self.connect_wait_ms
    }

    /// Sets the connection wait. One outside 0 to 5000 becomes [`DEFAULT_CONNECT_WAIT_MS`].
    pub fn set_connect_wait_ms(&mut self, millis: u16) {
        self.connect_wait_ms = if CONNECT_WAIT_MS.contains(&millis) {
            millis
        } else {
            DEFAULT_CONNECT_WAIT_MS
        };
    }

    /// The delay before the second attempt to connect to the TV, in milliseconds, from 50 to
    /// 10000 (design D4 of the change reconnect-policy).
    #[must_use]
    pub fn reconnect_initial_ms(&self) -> u16 {
        self.reconnect_initial_ms
    }

    /// The longest delay between two attempts to connect to the TV, in milliseconds, from 50 to
    /// 300000 and never less than the [initial delay](Self::reconnect_initial_ms).
    #[must_use]
    pub fn reconnect_max_ms(&self) -> u32 {
        self.reconnect_max_ms
    }

    /// How much the delay grows after each further failed attempt, in tenths, from 10 to 40:
    /// 20 is twice as long.
    #[must_use]
    pub fn reconnect_factor_tenths(&self) -> u8 {
        self.reconnect_factor_tenths
    }

    /// Sets the reconnection settings. A value outside its range becomes its default
    /// ([`DEFAULT_RECONNECT_INITIAL_MS`], [`DEFAULT_RECONNECT_MAX_MS`],
    /// [`DEFAULT_RECONNECT_FACTOR_TENTHS`]); then a maximum less than the initial delay becomes
    /// the initial delay, the SDK's own rule for such a pair.
    pub fn set_reconnect(&mut self, initial_ms: u16, max_ms: u32, factor_tenths: u8) {
        let initial = if RECONNECT_INITIAL_MS.contains(&initial_ms) {
            initial_ms
        } else {
            DEFAULT_RECONNECT_INITIAL_MS
        };
        let max = if RECONNECT_MAX_MS.contains(&max_ms) {
            max_ms
        } else {
            DEFAULT_RECONNECT_MAX_MS
        };
        self.reconnect_initial_ms = initial;
        self.reconnect_max_ms = max.max(u32::from(initial));
        self.reconnect_factor_tenths = if RECONNECT_FACTOR_TENTHS.contains(&factor_tenths) {
            factor_tenths
        } else {
            DEFAULT_RECONNECT_FACTOR_TENTHS
        };
    }
}

/// What changed between two versions of a TV, for the followers of the store (design D11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changed {
    /// The address, the identity, the voice support, the SHIELD pairing or ADB: what a
    /// connection uses or asks the TV for (design D9 of the change voice-assistant, design D9 of
    /// the change shield-apps, design D2 of the change voice-by-support, design D13 of the change
    /// adb-features).
    pub connection: bool,
    /// The mark "needs pairing".
    pub mark: bool,
    /// Manufacturer or model.
    pub device_info: bool,
    /// The name, an option, the voice support, whether the TV offers push-to-talk or whether it
    /// has ADB: what the entities show (design D17 of the change voice-assistant, design D5 of
    /// the change voice-by-support, design D13 of the change adb-features). A version of the TV
    /// is none of these, nor is another key, port or mark of ADB.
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
    /// Whether the TV supports voice: device information, not an option (design D1 of the change
    /// voice-by-support). A connection only sets it; the reading after a pairing sets and clears
    /// it.
    supports_voice: bool,
    /// The version of the TV's Android TV Remote Service; empty while unknown (design D9 of the
    /// change voice-by-support).
    remote_service_version: String,
    /// The TV's Android version; empty while unknown (design D9 of the change
    /// voice-by-support).
    os_version: String,
    needs_pairing: bool,
    options: Options,
    identity: Option<StoredIdentity>,
    /// The pairing of the SHIELD's app service; `None` for every TV without the SHIELD's apps.
    shield: Option<ShieldPairing>,
    /// ADB; `None` for every TV it is not set up for.
    adb: Option<Adb>,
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
            .field("supports_voice", &self.supports_voice)
            .field("remote_service_version", &self.remote_service_version)
            .field("os_version", &self.os_version)
            .field("needs_pairing", &self.needs_pairing)
            .field("options", &self.options)
            .field("identity", &self.identity)
            .field("shield", &self.shield)
            .field("adb", &self.adb)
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
            supports_voice: false,
            remote_service_version: String::new(),
            os_version: String::new(),
            needs_pairing: false,
            options: Options::default(),
            identity: None,
            shield: None,
            adb: None,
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

    /// Whether the TV supports voice, as the driver learned it; `false` until it is known. The
    /// TV's voice-assistant entity follows it (design D5 of the change voice-by-support).
    #[must_use]
    pub fn supports_voice(&self) -> bool {
        self.supports_voice
    }

    /// The version of the TV's Android TV Remote Service, such as `7.1.1035172387`; empty until
    /// the TV reports it. It is not the TV's firmware.
    #[must_use]
    pub fn remote_service_version(&self) -> &str {
        &self.remote_service_version
    }

    /// The TV's Android version; empty until the TV reports it.
    #[must_use]
    pub fn os_version(&self) -> &str {
        &self.os_version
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

    /// The pairing of the SHIELD's app service, if the TV is a SHIELD paired for its apps.
    #[must_use]
    pub fn shield(&self) -> Option<&ShieldPairing> {
        self.shield.as_ref()
    }

    /// The pairing of the SHIELD's app service, to set or remove its mark.
    pub fn shield_mut(&mut self) -> Option<&mut ShieldPairing> {
        self.shield.as_mut()
    }

    /// Sets or removes the pairing of the SHIELD's app service.
    pub fn set_shield(&mut self, shield: Option<ShieldPairing>) {
        self.shield = shield;
    }

    /// ADB of the TV, if it is set up.
    #[must_use]
    pub fn adb(&self) -> Option<&Adb> {
        self.adb.as_ref()
    }

    /// ADB of the TV, to set or remove its mark.
    pub fn adb_mut(&mut self) -> Option<&mut Adb> {
        self.adb.as_mut()
    }

    /// Sets up ADB for the TV or turns it off.
    pub fn set_adb(&mut self, adb: Option<Adb>) {
        self.adb = adb;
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

    /// Sets whether the TV supports voice.
    pub fn set_supports_voice(&mut self, supports: bool) {
        self.supports_voice = supports;
    }

    /// Sets the version of the TV's Android TV Remote Service, cut at [`MAX_VERSION_CHARS`]
    /// characters.
    pub fn set_remote_service_version(&mut self, version: impl Into<String>) {
        self.remote_service_version = cut_version(version.into());
    }

    /// Sets the TV's Android version, cut at [`MAX_VERSION_CHARS`] characters.
    pub fn set_os_version(&mut self, version: impl Into<String>) {
        self.os_version = cut_version(version.into());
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
                || self.supports_voice != old.supports_voice
                || self.shield != old.shield
                || self.adb != old.adb,
            mark: self.needs_pairing != old.needs_pairing,
            device_info: self.manufacturer != old.manufacturer || self.model != old.model,
            entities: self.name != old.name
                || self.options != old.options
                || self.supports_voice != old.supports_voice
                || self.supports_push_to_talk != old.supports_push_to_talk
                || self.adb.is_some() != old.adb.is_some(),
        }
    }

    /// The TV a setup stores in place of the stored one (design D10), for
    /// `DeviceSetup::merge` of the SDK. `before` is the TV as the setup took it, `stored` as
    /// it is stored now, `edited` as the setup leaves it.
    ///
    /// - Address, manufacturer, model, voice and push-to-talk support, the versions: the setup's
    ///   value where it changed it against `before`, else the stored one, which the running
    ///   driver may have changed meanwhile.
    /// - The mark: the setup's after a new pairing (another identity than the stored one),
    ///   else as the address.
    /// - Name, options, identity: the setup's.
    /// - The SHIELD pairing: the setup's, as the identity (design D9 of the change shield-apps).
    ///   Its mark is the stored one while the setup's pairing is the stored one and the setup did
    ///   not change the mark against `before`, as the mark of the TV: the driver may have set it
    ///   meanwhile.
    /// - ADB: the setup's (design D13 of the change adb-features). Its mark is the stored one
    ///   while the setup's key is the stored one and the setup did not change the mark against
    ///   `before`, as the mark of the SHIELD pairing. ADB that was set up again with the stored key
    ///   has the setup's mark, whatever the driver stored meanwhile.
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
        let remote_service_version = pick(|tv| &tv.remote_service_version);
        let os_version = pick(|tv| &tv.os_version);
        let pick_bool = |value: fn(&Tv) -> bool| {
            if before.is_some_and(|before| value(before) != value(&edited)) {
                value(&edited)
            } else {
                value(stored)
            }
        };
        let supports_push_to_talk = pick_bool(|tv| tv.supports_push_to_talk);
        let supports_voice = pick_bool(|tv| tv.supports_voice);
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
        let shield = merge_shield(
            before.and_then(|before| before.shield.as_ref()),
            stored.shield.as_ref(),
            edited.shield,
        );
        let adb = merge_adb(
            before.and_then(|before| before.adb.as_ref()),
            stored.adb.as_ref(),
            edited.adb,
        );
        let mut unknown = stored.unknown.clone();
        unknown.extend(edited.unknown);
        Tv {
            id: edited.id,
            name: edited.name,
            address,
            manufacturer,
            model,
            supports_push_to_talk,
            supports_voice,
            remote_service_version,
            os_version,
            needs_pairing,
            options: edited.options,
            identity: edited.identity,
            shield,
            adb,
            python_files,
            unknown,
        }
    }
}

/// The SHIELD pairing of [`Tv::merge`]: the setup's, with the stored mark while the pairing is
/// the stored one and the setup did not change the mark.
fn merge_shield(
    before: Option<&ShieldPairing>,
    stored: Option<&ShieldPairing>,
    edited: Option<ShieldPairing>,
) -> Option<ShieldPairing> {
    let mut edited = edited?;
    let mark_by_setup = before.is_some_and(|before| {
        before.same_pairing(&edited) && before.needs_pairing != edited.needs_pairing
    });
    if let Some(stored) = stored
        && stored.same_pairing(&edited)
        && !mark_by_setup
    {
        edited.needs_pairing = stored.needs_pairing;
    }
    Some(edited)
}

/// ADB of [`Tv::merge`]: the setup's, with the stored mark while the key is the stored one, was not
/// set up again, and the setup did not change the mark.
fn merge_adb(before: Option<&Adb>, stored: Option<&Adb>, edited: Option<Adb>) -> Option<Adb> {
    let mut edited = edited?;
    let mark_by_setup = before.is_some_and(|before| {
        before.same_key(&edited) && before.needs_authorisation != edited.needs_authorisation
    });
    if let Some(stored) = stored
        && stored.same_set_up(&edited)
        && !mark_by_setup
    {
        edited.needs_authorisation = stored.needs_authorisation;
    }
    Some(edited)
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

/// Takes a number of milliseconds in `range`, such as a long-press duration, a connection wait
/// or a reconnection delay: a whole number, also written as a decimal number such as `800.0`.
/// Another number, a number outside `range` or another type is invalid.
pub(crate) fn take_millis<T>(
    object: &mut Map<String, Value>,
    name: &str,
    range: &RangeInclusive<T>,
) -> Member<T>
where
    T: TryFrom<u64> + PartialOrd,
{
    take(object, name, |value| {
        let number = value.as_number()?;
        let whole = match number.as_u64() {
            Some(whole) => whole,
            None => {
                let decimal = number.as_f64()?;
                if decimal.fract() != 0.0 || !(0.0..=4_294_967_295.0).contains(&decimal) {
                    return None;
                }
                // A whole number from 0 to `u32::MAX`, checked above.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let whole = decimal as u64;
                whole
            }
        };
        T::try_from(whole)
            .ok()
            .filter(|millis| range.contains(millis))
    })
}

/// Takes a growth factor in tenths in `range`: a number such as `1.5` or `2`, a whole number of
/// tenths (`1.55` is not). Another number, a number outside `range` or another type is invalid.
pub(crate) fn take_tenths(
    object: &mut Map<String, Value>,
    name: &str,
    range: &RangeInclusive<u8>,
) -> Member<u8> {
    take(object, name, |value| tenths(value.as_f64()?, range))
}

/// The number `value` in tenths, if it is a whole number of tenths in `range`.
pub(crate) fn tenths(value: f64, range: &RangeInclusive<u8>) -> Option<u8> {
    let scaled = value * 10.0;
    let rounded = scaled.round();
    // A decimal such as 2.3 is not exact in binary, and the Integration API carries the value of
    // a settings page as `f32` (2.3 as 2.299999952316284): a tenth is matched up to a small error.
    let whole = (scaled - rounded).abs() <= 1e-4;
    if !rounded.is_finite() || !whole || !(0.0..=255.0).contains(&rounded) {
        return None;
    }
    // A whole number from 0 to 255, checked above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let tenths = rounded as u8;
    range.contains(&tenths).then_some(tenths)
}

/// The members of the stored form, in the order they are written.
mod member {
    pub const ID: &str = "id";
    pub const NAME: &str = "name";
    pub const ADDRESS: &str = "address";
    pub const MANUFACTURER: &str = "manufacturer";
    pub const MODEL: &str = "model";
    pub const SUPPORTS_PUSH_TO_TALK: &str = "supports_push_to_talk";
    pub const SUPPORTS_VOICE: &str = "supports_voice";
    pub const REMOTE_SERVICE_VERSION: &str = "remote_service_version";
    pub const OS_VERSION: &str = "os_version";
    pub const NEEDS_PAIRING: &str = "needs_pairing";
    pub const CAST_MEDIA_INFO: &str = "cast_media_info";
    pub const CAST_VOLUME: &str = "cast_volume";
    pub const VOLUME_STEP: &str = "volume_step";
    pub const INTERNET_METADATA: &str = "internet_metadata";
    /// The voice option of an earlier version: read only while `supports_voice` is absent, never
    /// written (design D3, D4 of the change voice-by-support).
    pub const VOICE: &str = "voice";
    pub const LONG_PRESS_MS: &str = "long_press_ms";
    pub const CONNECT_WAIT_MS: &str = "connect_wait_ms";
    pub const RECONNECT_INITIAL_MS: &str = "reconnect_initial_ms";
    pub const RECONNECT_MAX_MS: &str = "reconnect_max_ms";
    pub const RECONNECT_FACTOR: &str = "reconnect_factor";
    pub const STORE_FALLBACK: &str = "store_fallback";
    pub const IDENTITY: &str = "identity";
    pub const SHIELD: &str = "shield";
    pub const ADB: &str = "adb";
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
    supports_voice: bool,
    remote_service_version: &'a str,
    os_version: &'a str,
    needs_pairing: bool,
    cast_media_info: bool,
    cast_volume: bool,
    volume_step: u8,
    internet_metadata: bool,
    long_press_ms: u16,
    connect_wait_ms: u16,
    reconnect_initial_ms: u16,
    reconnect_max_ms: u32,
    /// The growth factor as a number with one decimal, such as `2.0`.
    reconnect_factor: f64,
    /// Written only when it is off, so that the record of a TV that never turned it off stays
    /// as an earlier version wrote it.
    #[serde(skip_serializing_if = "is_true")]
    store_fallback: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    identity: Option<&'a StoredIdentity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shield: Option<&'a ShieldPairing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    adb: Option<&'a Adb>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    python_files: &'a [String],
    #[serde(flatten)]
    unknown: &'a Map<String, Value>,
}

/// Whether the option is on, for `skip_serializing_if`.
fn is_true(value: &bool) -> bool {
    *value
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
            supports_voice: self.supports_voice,
            remote_service_version: &self.remote_service_version,
            os_version: &self.os_version,
            needs_pairing: self.needs_pairing,
            cast_media_info: self.options.cast_media_info,
            cast_volume: self.options.cast_volume,
            volume_step: self.options.volume_step,
            internet_metadata: self.options.internet_metadata,
            long_press_ms: self.options.long_press_ms,
            connect_wait_ms: self.options.connect_wait_ms,
            reconnect_initial_ms: self.options.reconnect_initial_ms,
            reconnect_max_ms: self.options.reconnect_max_ms,
            reconnect_factor: f64::from(self.options.reconnect_factor_tenths) / 10.0,
            store_fallback: self.options.store_fallback,
            identity: self.identity.as_ref(),
            shield: self.shield.as_ref(),
            adb: self.adb.as_ref(),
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
        // A record of an earlier version has the voice option instead: on means supported, as the
        // pairing turned it off for a TV without voice (design D3 of the change
        // voice-by-support). It is taken out either way and not written again.
        let voice_option = take_bool(object, member::VOICE);
        tv.supports_voice = match take_bool(object, member::SUPPORTS_VOICE) {
            Member::Valid(supports) => supports,
            Member::Invalid => false,
            Member::Absent => voice_option.or(false),
        };
        tv.set_remote_service_version(
            take_text(object, member::REMOTE_SERVICE_VERSION).or(String::new()),
        );
        tv.set_os_version(take_text(object, member::OS_VERSION).or(String::new()));
        tv.needs_pairing = take_bool(object, member::NEEDS_PAIRING).or(false);
        tv.options = Options {
            cast_media_info: take_bool(object, member::CAST_MEDIA_INFO).or(false),
            cast_volume: take_bool(object, member::CAST_VOLUME).or(false),
            volume_step: take_volume_step(object, member::VOLUME_STEP).or(DEFAULT_VOLUME_STEP),
            internet_metadata: take_bool(object, member::INTERNET_METADATA).or(false),
            long_press_ms: take_millis(object, member::LONG_PRESS_MS, &LONG_PRESS_MS)
                .or(DEFAULT_LONG_PRESS_MS),
            connect_wait_ms: take_millis(object, member::CONNECT_WAIT_MS, &CONNECT_WAIT_MS)
                .or(DEFAULT_CONNECT_WAIT_MS),
            // On for a record without it (design D8 of the change shield-apps).
            store_fallback: take_bool(object, member::STORE_FALLBACK).or(true),
            ..Options::default()
        };
        // Each out of range reads as its default, then a maximum below the initial delay as the
        // initial delay (design D4 of the change reconnect-policy).
        tv.options.set_reconnect(
            take_millis(object, member::RECONNECT_INITIAL_MS, &RECONNECT_INITIAL_MS)
                .or(DEFAULT_RECONNECT_INITIAL_MS),
            take_millis(object, member::RECONNECT_MAX_MS, &RECONNECT_MAX_MS)
                .or(DEFAULT_RECONNECT_MAX_MS),
            take_tenths(object, member::RECONNECT_FACTOR, &RECONNECT_FACTOR_TENTHS)
                .or(DEFAULT_RECONNECT_FACTOR_TENTHS),
        );
        tv.identity = match take(object, member::IDENTITY, StoredIdentity::from_value) {
            Member::Valid(identity) => Some(identity),
            Member::Absent | Member::Invalid => None,
        };
        tv.shield = match take(object, member::SHIELD, ShieldPairing::from_value) {
            Member::Valid(shield) => Some(shield),
            Member::Absent => None,
            Member::Invalid => {
                // The value is a secret: only the TV is named.
                warn!(
                    tv = %tv.id,
                    "the stored SHIELD pairing of the TV is not valid: the TV is read without it"
                );
                None
            }
        };
        tv.adb = match take(object, member::ADB, Adb::from_value) {
            Member::Valid(adb) => Some(adb),
            Member::Absent => None,
            Member::Invalid => {
                // The value holds a secret: only the TV is named.
                warn!(
                    tv = %tv.id,
                    "the stored ADB entry of the TV is not valid: the TV is read without ADB"
                );
                None
            }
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
            "supports_voice": true,
            "remote_service_version": "7.1.1035172387",
            "os_version": "12",
            "needs_pairing": true,
            "cast_media_info": true,
            "cast_volume": true,
            "volume_step": 5,
            "internet_metadata": true,
            "long_press_ms": 1500,
            "connect_wait_ms": 3000,
            "reconnect_initial_ms": 2000,
            "reconnect_max_ms": 60000,
            "reconnect_factor": 1.5,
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
        assert!(!tv.supports_voice());
        assert_eq!(tv.remote_service_version(), "");
        assert_eq!(tv.os_version(), "");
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
        assert!(tv.supports_voice());
        assert_eq!(tv.remote_service_version(), "7.1.1035172387");
        assert_eq!(tv.os_version(), "12");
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

    #[test]
    fn a_record_without_a_connection_wait_reads_1500_and_writes_it() {
        let tv = read(json!({ "id": "A", "long_press_ms": 1200 }));
        assert_eq!(tv.options().connect_wait_ms(), 1500);
        assert_eq!(
            Options::default().connect_wait_ms(),
            DEFAULT_CONNECT_WAIT_MS
        );
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["connect_wait_ms"], 1500);
        // Written right after the long-press duration.
        let text = serde_json::to_string(&tv).expect("JSON");
        assert!(
            text.contains(r#""long_press_ms":1200,"connect_wait_ms":1500"#),
            "{text}"
        );
    }

    #[test]
    fn a_connection_wait_outside_0_to_5000_reads_as_1500() {
        for (millis, expected) in [
            (json!(0), 0),
            (json!(5000), 5000),
            (json!(3000), 3000),
            (json!(3000.0), 3000),
            (json!(5001), 1500),
            (json!(-1), 1500),
            (json!(1.5), 1500),
            (json!(1e9), 1500),
            (json!("3000"), 1500),
            (json!(null), 1500),
            (json!(true), 1500),
        ] {
            let tv = read(json!({ "id": "A", "connect_wait_ms": millis }));
            assert_eq!(tv.options().connect_wait_ms(), expected, "{millis}");
        }
        let mut options = Options::default();
        options.set_connect_wait_ms(0);
        assert_eq!(options.connect_wait_ms(), 0);
        options.set_connect_wait_ms(5000);
        assert_eq!(options.connect_wait_ms(), 5000);
        options.set_connect_wait_ms(5001);
        assert_eq!(options.connect_wait_ms(), 1500);
    }

    #[test]
    fn a_connection_wait_is_kept_next_to_an_unknown_member_of_an_older_record() {
        let mut tv = read(json!({ "id": "A", "later_option": true }));
        tv.options_mut().set_connect_wait_ms(3000);
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["connect_wait_ms"], 3000);
        assert_eq!(written["later_option"], true);
        let again = read(written);
        assert_eq!(again.options().connect_wait_ms(), 3000);
    }

    #[test]
    fn the_reconnection_settings_default_to_500_5000_and_2() {
        let options = Options::default();
        assert_eq!(options.reconnect_initial_ms(), 500);
        assert_eq!(options.reconnect_max_ms(), 5000);
        assert_eq!(options.reconnect_factor_tenths(), 20);
        assert_eq!(options.reconnect_initial_ms(), DEFAULT_RECONNECT_INITIAL_MS);
        assert_eq!(options.reconnect_max_ms(), DEFAULT_RECONNECT_MAX_MS);
        assert_eq!(
            options.reconnect_factor_tenths(),
            DEFAULT_RECONNECT_FACTOR_TENTHS
        );
    }

    #[test]
    fn the_reconnection_setter_takes_a_value_out_of_range_as_its_default() {
        let set = |initial, max, factor| {
            let mut options = Options::default();
            options.set_reconnect(initial, max, factor);
            (
                options.reconnect_initial_ms(),
                options.reconnect_max_ms(),
                options.reconnect_factor_tenths(),
            )
        };
        assert_eq!(set(50, 300_000, 10), (50, 300_000, 10));
        assert_eq!(set(10_000, 10_000, 40), (10_000, 10_000, 40));
        assert_eq!(set(50, 50, 10), (50, 50, 10));
        assert_eq!(set(49, 300_001, 9), (500, 5000, 20));
        assert_eq!(set(10_001, 5000, 41), (500, 5000, 20));
        // A maximum below the initial delay becomes the initial delay.
        assert_eq!(set(3000, 2000, 20), (3000, 3000, 20));
        // Also after an out-of-range maximum became its default.
        assert_eq!(set(8000, 300_001, 20), (8000, 8000, 20));
    }

    #[test]
    fn a_record_without_the_reconnection_settings_reads_the_defaults_and_writes_them() {
        let tv = read(json!({ "id": "A", "connect_wait_ms": 1200 }));
        assert_eq!(tv.options().reconnect_initial_ms(), 500);
        assert_eq!(tv.options().reconnect_max_ms(), 5000);
        assert_eq!(tv.options().reconnect_factor_tenths(), 20);
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["reconnect_initial_ms"], 500);
        assert_eq!(written["reconnect_max_ms"], 5000);
        assert_eq!(written["reconnect_factor"], 2.0);
        // Written right after the connection wait, the factor with one decimal.
        let text = serde_json::to_string(&tv).expect("JSON");
        assert!(
            text.contains(
                r#""connect_wait_ms":1200,"reconnect_initial_ms":500,"reconnect_max_ms":5000,"reconnect_factor":2.0"#
            ),
            "{text}"
        );
    }

    #[test]
    fn an_initial_reconnection_delay_outside_50_to_10000_reads_as_500() {
        for (millis, expected) in [
            (json!(50), 50),
            (json!(10_000), 10_000),
            (json!(3000.0), 3000),
            (json!(49), 500),
            (json!(10_001), 500),
            (json!(-1), 500),
            (json!(1.5), 500),
            (json!("3000"), 500),
            (json!(null), 500),
        ] {
            let tv = read(json!({ "id": "A", "reconnect_initial_ms": millis }));
            assert_eq!(tv.options().reconnect_initial_ms(), expected, "{millis}");
        }
    }

    #[test]
    fn a_maximum_reconnection_delay_outside_50_to_300000_reads_as_5000() {
        for (millis, expected) in [
            (json!(50), 500),
            (json!(300_000), 300_000),
            (json!(60_000.0), 60_000),
            (json!(49), 5000),
            (json!(300_001), 5000),
            (json!(900_000), 5000),
            (json!(1e12), 5000),
            (json!("60000"), 5000),
            (json!(null), 5000),
        ] {
            let tv = read(json!({ "id": "A", "reconnect_max_ms": millis }));
            assert_eq!(tv.options().reconnect_max_ms(), expected, "{millis}");
        }
        // 50 is kept with an initial delay of 50.
        let tv = read(json!({ "id": "A", "reconnect_initial_ms": 50, "reconnect_max_ms": 50 }));
        assert_eq!(tv.options().reconnect_max_ms(), 50);
    }

    #[test]
    fn a_maximum_below_the_initial_delay_reads_as_the_initial_delay() {
        let tv = read(json!({
            "id": "A", "reconnect_initial_ms": 3000, "reconnect_max_ms": 2000
        }));
        assert_eq!(tv.options().reconnect_initial_ms(), 3000);
        assert_eq!(tv.options().reconnect_max_ms(), 3000);
    }

    #[test]
    fn a_growth_factor_outside_1_to_4_or_with_two_decimals_reads_as_2() {
        for (factor, expected) in [
            (json!(1.0), 10),
            (json!(4.0), 40),
            (json!(1.5), 15),
            (json!(2), 20),
            (json!(2.3), 23),
            (json!(0.9), 20),
            (json!(4.1), 20),
            (json!(1.55), 20),
            (json!(-2), 20),
            (json!("1.5"), 20),
            (json!(null), 20),
            (json!(true), 20),
        ] {
            let tv = read(json!({ "id": "A", "reconnect_factor": factor }));
            assert_eq!(tv.options().reconnect_factor_tenths(), expected, "{factor}");
        }
    }

    #[test]
    fn a_growth_factor_is_a_whole_number_of_tenths_also_as_an_f32() {
        for tenth in RECONNECT_FACTOR_TENTHS {
            let decimal = f64::from(tenth) / 10.0;
            assert_eq!(
                tenths(decimal, &RECONNECT_FACTOR_TENTHS),
                Some(tenth),
                "{decimal}"
            );
            // As the Integration API carries it.
            #[allow(clippy::cast_possible_truncation)]
            let single = f64::from(decimal as f32);
            assert_eq!(
                tenths(single, &RECONNECT_FACTOR_TENTHS),
                Some(tenth),
                "{single}"
            );
        }
        for refused in [1.55, 1.25, 1.01, 0.9, 4.1, f64::NAN, f64::INFINITY, -1.0] {
            assert_eq!(tenths(refused, &RECONNECT_FACTOR_TENTHS), None, "{refused}");
        }
    }

    #[test]
    fn the_reconnection_settings_are_kept_next_to_an_unknown_member_of_an_older_record() {
        let mut tv = read(json!({ "id": "A", "later_option": true }));
        tv.options_mut().set_reconnect(2000, 60_000, 15);
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["reconnect_initial_ms"], 2000);
        assert_eq!(written["reconnect_max_ms"], 60_000);
        assert_eq!(written["reconnect_factor"], 1.5);
        assert_eq!(written["later_option"], true);
        let again = read(written);
        assert_eq!(again.options().reconnect_initial_ms(), 2000);
        assert_eq!(again.options().reconnect_max_ms(), 60_000);
        assert_eq!(again.options().reconnect_factor_tenths(), 15);
        assert_eq!(again, tv);
    }

    /// A record or a backup written before push-to-talk support was stored reads `false`; one
    /// written with it keeps `true` (design D17 of the change voice-assistant).
    #[test]
    fn a_record_without_push_to_talk_support_reads_false() {
        let tv = read(json!({ "id": "A", "voice": true, "model": "SHIELD" }));
        assert!(!tv.supports_push_to_talk());
        assert!(tv.supports_voice());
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

    /// The table of design D3 of the change voice-by-support: a record of an earlier version
    /// has the voice option instead of the support.
    #[test]
    fn voice_support_of_an_older_record_comes_from_its_voice_option() {
        let supports = |value: Value| read(value).supports_voice();
        // A record with the support: its value; the option is ignored.
        assert!(supports(json!({ "id": "A", "supports_voice": true })));
        assert!(!supports(json!({ "id": "A", "supports_voice": false })));
        assert!(supports(
            json!({ "id": "A", "supports_voice": true, "voice": false })
        ));
        assert!(!supports(
            json!({ "id": "A", "supports_voice": false, "voice": true })
        ));
        // Without it: the option on is supported.
        assert!(supports(json!({ "id": "A", "voice": true })));
        // The option off, missing or not a boolean: not supported.
        assert!(!supports(json!({ "id": "A", "voice": false })));
        assert!(!supports(json!({ "id": "A" })));
        assert!(!supports(json!({ "id": "A", "voice": "true" })));
        assert!(!supports(json!({ "id": "A", "voice": null })));
        // The versions of such a record are empty.
        let tv = read(json!({ "id": "A", "voice": true }));
        assert_eq!((tv.remote_service_version(), tv.os_version()), ("", ""));
    }

    /// The option is taken out of the record either way and never written again; the new
    /// members are written always, after push-to-talk support (design D4 of the change
    /// voice-by-support).
    #[test]
    fn the_voice_option_is_not_written_and_the_new_members_are() {
        for record in [
            json!({ "id": "A", "voice": true }),
            json!({ "id": "A", "voice": false }),
            json!({ "id": "A", "supports_voice": false, "voice": true }),
        ] {
            let written = serde_json::to_value(read(record)).expect("JSON");
            assert_eq!(written.get("voice"), None, "{written}");
            assert!(written["supports_voice"].is_boolean());
            assert_eq!(written["remote_service_version"], "");
            assert_eq!(written["os_version"], "");
        }
        let text = serde_json::to_string(&read(json!({ "id": "A", "voice": true }))).expect("JSON");
        let at = |member: &str| text.find(&format!("\"{member}\"")).expect(member);
        assert!(at("supports_push_to_talk") < at("supports_voice"));
        assert!(at("supports_voice") < at("remote_service_version"));
        assert!(at("remote_service_version") < at("os_version"));
        assert!(at("os_version") < at("needs_pairing"));
    }

    /// An older record's unknown member stays next to the new members.
    #[test]
    fn voice_support_and_the_versions_are_kept_next_to_an_unknown_member_of_an_older_record() {
        let mut tv = read(json!({ "id": "A", "voice": false, "later_option": [1] }));
        tv.set_supports_voice(true);
        tv.set_remote_service_version("7.1.1035172387");
        tv.set_os_version("12");
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["supports_voice"], true);
        assert_eq!(written["remote_service_version"], "7.1.1035172387");
        assert_eq!(written["os_version"], "12");
        assert_eq!(written["later_option"], json!([1]));
        assert_eq!(written.get("voice"), None);
        let again = read(written);
        assert_eq!(again, tv);
    }

    #[test]
    fn a_version_is_cut_at_64_characters() {
        let mut tv = Tv::new("A");
        let long = "9".repeat(65);
        tv.set_remote_service_version(long.clone());
        tv.set_os_version(long.clone());
        assert_eq!(tv.remote_service_version(), "9".repeat(64));
        assert_eq!(tv.os_version(), "9".repeat(64));
        let exact = "ä".repeat(64);
        tv.set_os_version(exact.clone());
        assert_eq!(tv.os_version(), exact, "characters, not bytes");
        let read_back = read(json!({ "id": "A", "remote_service_version": long }));
        assert_eq!(read_back.remote_service_version().len(), 64);
    }

    #[test]
    fn merge_keeps_the_stored_voice_support_and_versions_unless_the_setup_changed_them() {
        let before = tv(Some(&pkcs1()));
        let mut stored = before.clone();
        stored.set_supports_voice(true);
        stored.set_remote_service_version("7.2");
        stored.set_os_version("12");
        // Learned by the driver during a configure: kept.
        let merged = Tv::merge(Some(&before), &stored, before.clone());
        assert!(merged.supports_voice());
        assert_eq!(merged.remote_service_version(), "7.2");
        assert_eq!(merged.os_version(), "12");
        // Learned by the setup's reading after a pairing: the setup's.
        let mut edited = stored.clone();
        edited.set_supports_voice(false);
        edited.set_remote_service_version("7.3");
        edited.set_os_version("14");
        let merged = Tv::merge(Some(&stored), &stored, edited);
        assert!(!merged.supports_voice());
        assert_eq!(merged.remote_service_version(), "7.3");
        assert_eq!(merged.os_version(), "14");
    }

    #[test]
    fn a_member_of_the_wrong_type_takes_its_default() {
        let tv = read(json!({
            "id": "A",
            "name": 3,
            "address": false,
            "needs_pairing": "yes",
            "voice": 1,
            "supports_voice": "yes",
            "remote_service_version": 7,
            "os_version": ["12"],
            "identity": "text",
            "python_files": [1]
        }));
        assert_eq!(tv, Tv::new("A"));
        // And it is not kept as an unknown member.
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["needs_pairing"], false);
        assert_eq!(written["supports_voice"], false);
        assert_eq!(written["remote_service_version"], "");
        assert_eq!(written["os_version"], "");
        assert_eq!(written.get("voice"), None);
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

    // --- the SHIELD pairing and the option for the Play Store (change shield-apps) ----------

    /// A SHIELD identity as the SHIELD issues it, generated once for these tests.
    fn shield_pem() -> &'static (String, String) {
        static PEM: OnceLock<(String, String)> = OnceLock::new();
        PEM.get_or_init(|| {
            let issued = fake_tv::shield::issue_identity();
            let identity =
                shield_remote::Identity::from_der(issued.private_key, issued.certificate)
                    .expect("an identity");
            (identity.certificate_pem(), identity.private_key_pem())
        })
    }

    const FINGERPRINT: &str = "34aa000000000000000000000000000000000000000000000000000000000075";

    fn shield_pairing() -> ShieldPairing {
        let (certificate, key) = shield_pem();
        ShieldPairing::new(
            "0123456789abcdef",
            certificate.clone(),
            key.clone(),
            FINGERPRINT.parse().expect("a fingerprint"),
        )
    }

    fn shield_member() -> Value {
        let (certificate, key) = shield_pem();
        json!({
            "client_id": "0123456789abcdef",
            "certificate": certificate,
            "key": key,
            "fingerprint": FINGERPRINT,
            "needs_pairing": false
        })
    }

    #[test]
    fn a_shield_pairing_is_read_and_written_as_the_member_shield() {
        let mut value = full();
        value["shield"] = shield_member();
        let tv = read(value.clone());
        let shield = tv.shield().expect("a SHIELD pairing");
        assert_eq!(shield.client_id(), "0123456789abcdef");
        assert_eq!(shield.fingerprint().to_string(), FINGERPRINT);
        assert!(!shield.needs_pairing());
        shield.load().expect("the SHIELD identity loads");
        assert_eq!(serde_json::to_value(&tv).expect("JSON"), value);

        // The mark is written and read.
        let mut marked = tv.clone();
        marked
            .shield_mut()
            .expect("a SHIELD pairing")
            .set_needs_pairing(true);
        let written = serde_json::to_value(&marked).expect("JSON");
        assert_eq!(written["shield"]["needs_pairing"], true);
        assert!(read(written).shield().expect("kept").needs_pairing());

        // A fingerprint in upper case with colons is read, and written as 64 lower-case digits.
        let mut value = full();
        value["shield"] = shield_member();
        value["shield"]["fingerprint"] = json!(
            "34:AA:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:75"
        );
        let written = serde_json::to_value(read(value)).expect("JSON");
        assert_eq!(written["shield"]["fingerprint"], FINGERPRINT);
    }

    #[test]
    fn a_record_without_the_member_has_no_shield_pairing_and_writes_none() {
        let tv = read(full());
        assert_eq!(tv.shield(), None);
        assert_eq!(serde_json::to_value(&tv).expect("JSON").get("shield"), None);
        let mut tv = tv;
        tv.set_shield(Some(shield_pairing()));
        tv.set_shield(None);
        assert_eq!(serde_json::to_value(&tv).expect("JSON").get("shield"), None);
    }

    #[test]
    fn a_shield_member_with_a_value_out_of_range_is_read_as_absent_with_a_warning() {
        let cases: [(&str, Value); 10] = [
            ("client_id", json!("")),
            ("client_id", json!("x".repeat(MAX_SHIELD_CLIENT_ID + 1))),
            ("client_id", json!("0123-4567")),
            ("client_id", json!(7)),
            ("certificate", json!("")),
            ("key", json!(null)),
            ("fingerprint", json!("34aa")),
            ("fingerprint", json!("zz".repeat(32))),
            ("needs_pairing", json!("yes")),
            ("fingerprint", json!(false)),
        ];
        for (member, bad) in cases {
            let mut value = json!({ "id": "A1", "shield": shield_member() });
            value["shield"][member] = bad.clone();
            let (tv, log) = crate::store::testing::capture_log(|| read(value));
            assert_eq!(tv.shield(), None, "{member}: {bad}");
            assert!(log.contains("WARN"), "{member}: {log}");
            assert!(log.contains("A1"), "{log}");
            // Not kept as an unknown member, and no value in the log.
            assert_eq!(serde_json::to_value(&tv).expect("JSON").get("shield"), None);
            assert!(!log.contains("BEGIN"), "{log}");
            assert!(!log.contains("0123456789abcdef"), "{log}");
        }
        for not_an_object in [json!("text"), json!([1])] {
            let (tv, _) = crate::store::testing::capture_log(|| {
                read(json!({ "id": "A1", "shield": not_an_object }))
            });
            assert_eq!(tv.shield(), None);
        }
        // A pairing without the mark reads it as absent: not marked.
        let mut value = json!({ "id": "A1", "shield": shield_member() });
        value["shield"]
            .as_object_mut()
            .expect("an object")
            .remove("needs_pairing");
        assert!(!read(value).shield().expect("read").needs_pairing());
    }

    #[test]
    fn debug_shows_no_secret_of_the_shield_pairing() {
        let mut tv = read(full());
        let mut pairing = shield_pairing();
        pairing.set_needs_pairing(true);
        tv.set_shield(Some(pairing.clone()));
        let (certificate, key) = shield_pem();
        for debug in [format!("{tv:?}"), format!("{pairing:?}")] {
            assert!(!debug.contains("BEGIN"), "{debug}");
            assert!(!debug.contains("0123456789abcdef"), "{debug}");
            for line in certificate.lines().chain(key.lines()) {
                if line.len() > 8 && !line.starts_with("-----") {
                    assert!(!debug.contains(line), "{debug}");
                }
            }
        }
        assert_eq!(
            format!("{pairing:?}"),
            "ShieldPairing { needs_pairing: true, .. }"
        );
    }

    #[test]
    fn another_shield_pairing_is_a_change_of_the_connection() {
        let old = tv(Some(&pkcs1()));
        let connection = Changed {
            connection: true,
            ..Changed::default()
        };
        let mut added = old.clone();
        added.set_shield(Some(shield_pairing()));
        assert_eq!(added.changed(&old), connection);
        assert_eq!(old.changed(&added), connection);
        let mut marked = added.clone();
        marked
            .shield_mut()
            .expect("a SHIELD pairing")
            .set_needs_pairing(true);
        assert_eq!(marked.changed(&added), connection);
        assert!(!added.changed(&added).any());
        // The option for the Play Store is an option of the entities.
        let mut off = added.clone();
        off.options_mut().store_fallback = false;
        assert_eq!(
            off.changed(&added),
            Changed {
                entities: true,
                ..Changed::default()
            }
        );
    }

    #[test]
    fn merge_takes_the_setups_shield_pairing_with_the_stored_mark() {
        let base = tv(Some(&pkcs1()));
        let with = |pairing: Option<ShieldPairing>| {
            let mut tv = base.clone();
            tv.set_shield(pairing);
            tv
        };
        let paired = shield_pairing();
        let mut marked = paired.clone();
        marked.set_needs_pairing(true);
        let other = {
            let (certificate, key) = shield_pem();
            ShieldPairing::new(
                "fedcba9876543210",
                certificate.clone(),
                key.clone(),
                FINGERPRINT.parse().expect("a fingerprint"),
            )
        };
        type Case<'a> = (
            &'a str,
            Option<&'a ShieldPairing>,
            Option<&'a ShieldPairing>,
            Option<&'a ShieldPairing>,
            Option<&'a ShieldPairing>,
        );
        let cases: [Case<'_>; 7] = [
            // (case, before, stored, edited, merged)
            ("none anywhere", None, None, None, None),
            (
                "turned off by the setup",
                Some(&paired),
                Some(&paired),
                None,
                None,
            ),
            (
                "paired by the setup",
                None,
                None,
                Some(&paired),
                Some(&paired),
            ),
            (
                "paired again by the setup",
                Some(&marked),
                Some(&marked),
                Some(&other),
                Some(&other),
            ),
            (
                "marked by the driver meanwhile",
                Some(&paired),
                Some(&marked),
                Some(&paired),
                Some(&marked),
            ),
            (
                "mark removed by the setup",
                Some(&marked),
                Some(&marked),
                Some(&paired),
                Some(&paired),
            ),
            (
                "paired while the driver had none",
                None,
                Some(&marked),
                Some(&paired),
                Some(&marked),
            ),
        ];
        for (case, before, stored, edited, merged) in cases {
            let before = with(before.cloned());
            let result = Tv::merge(Some(&before), &with(stored.cloned()), with(edited.cloned()));
            assert_eq!(result.shield(), merged, "{case}");
        }
        // Without `before`, the stored mark stays on the same pairing.
        let result = Tv::merge(
            None,
            &with(Some(marked.clone())),
            with(Some(paired.clone())),
        );
        assert_eq!(result.shield(), Some(&marked));
    }

    #[test]
    fn the_option_for_the_play_store_is_on_by_default_and_written_only_when_off() {
        assert!(Options::default().store_fallback);
        // A record without the member reads it as on, and is written without it.
        let tv = read(full());
        assert!(tv.options().store_fallback);
        assert_eq!(serde_json::to_value(&tv).expect("JSON"), full());
        // Off is written and read.
        let mut tv = tv;
        tv.options_mut().store_fallback = false;
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["store_fallback"], false);
        assert!(!read(written).options().store_fallback);
        // On, written by hand, reads on; a value of the wrong type reads on.
        for value in [json!(true), json!("no"), json!(0)] {
            let tv = read(json!({ "id": "A", "store_fallback": value }));
            assert!(tv.options().store_fallback, "{value}");
        }
    }

    // --- ADB (change adb-features) ----------------------------------------------------------

    /// An ADB key as the driver stores it, generated once for these tests.
    fn adb_pem() -> &'static str {
        static PEM: OnceLock<String> = OnceLock::new();
        PEM.get_or_init(|| {
            adb_client::Key::generate()
                .expect("an ADB key")
                .to_pkcs8_pem()
        })
    }

    fn adb_member() -> Value {
        json!({ "key": adb_pem(), "port": 5557, "needs_authorisation": false })
    }

    /// Asserts that `text` holds no part of the ADB key.
    fn assert_without_the_adb_key(text: &str) {
        assert!(!text.contains("BEGIN"), "{text}");
        for line in adb_pem().lines().filter(|line| !line.starts_with("-----")) {
            assert!(!text.contains(line), "a line of the key in {text}");
        }
    }

    #[test]
    fn adb_is_read_and_written_as_the_member_adb() {
        let mut value = full();
        value["adb"] = adb_member();
        let tv = read(value.clone());
        let adb = tv.adb().expect("ADB");
        assert_eq!(adb.port(), 5557);
        assert!(!adb.needs_authorisation());
        let key = adb.load().expect("the key loads");
        assert_eq!(key.to_pkcs8_pem(), adb_pem());
        assert_eq!(serde_json::to_value(&tv).expect("JSON"), value);

        // The mark is written and read.
        let mut marked = tv.clone();
        marked.adb_mut().expect("ADB").set_needs_authorisation(true);
        let written = serde_json::to_value(&marked).expect("JSON");
        assert_eq!(written["adb"]["needs_authorisation"], true);
        assert!(read(written).adb().expect("kept").needs_authorisation());
    }

    #[test]
    fn a_record_without_the_member_has_no_adb_and_writes_none() {
        let mut tv = read(full());
        assert_eq!(tv.adb(), None);
        assert_eq!(serde_json::to_value(&tv).expect("JSON").get("adb"), None);
        tv.set_adb(Some(Adb::new(adb_pem(), 5555)));
        tv.set_adb(None);
        assert_eq!(serde_json::to_value(&tv).expect("JSON").get("adb"), None);
        // `null` is no ADB either, and nothing to warn about.
        let (tv, log) =
            crate::store::testing::capture_log(|| read(json!({ "id": "A1", "adb": null })));
        assert_eq!(tv.adb(), None);
        assert!(!log.contains("WARN"), "{log}");
    }

    #[test]
    fn adb_without_a_port_or_a_mark_reads_5555_and_not_marked() {
        for missing in [
            json!({ "key": adb_pem() }),
            json!({ "key": adb_pem(), "port": null, "needs_authorisation": null }),
        ] {
            let tv = read(json!({ "id": "A1", "adb": missing }));
            let adb = tv.adb().expect("ADB");
            assert_eq!(adb.port(), 5555);
            assert!(!adb.needs_authorisation());
            assert_eq!(
                serde_json::to_value(&tv).expect("JSON")["adb"],
                json!({ "key": adb_pem(), "port": 5555, "needs_authorisation": false })
            );
        }
        // Each end of the range is a port; 0 is none.
        for port in [1, 65535] {
            let tv = read(json!({ "id": "A1", "adb": { "key": adb_pem(), "port": port } }));
            assert_eq!(tv.adb().map(Adb::port), Some(port));
        }
        assert_eq!(Adb::new(adb_pem(), 0).port(), DEFAULT_ADB_PORT);
    }

    /// Design D11, D13: each setup is another member, also with the same key and port and without a
    /// mark that went. A count nobody can read costs no key.
    #[test]
    fn adb_that_is_set_up_again_is_another_member_with_the_same_key() {
        let mut first = Adb::new(adb_pem(), 5555);
        first.set_needs_authorisation(true);
        let again = first.set_up_again(5557);
        assert_eq!((again.port(), again.set_ups()), (5557, 1));
        assert!(!again.needs_authorisation());
        assert!(again.same_key(&first) && !again.same_set_up(&first));
        assert_ne!(again.set_up_again(5557), again);

        let mut tv = Tv::new("A1");
        tv.set_adb(Some(again.clone()));
        let written = serde_json::to_value(&tv).expect("JSON");
        assert_eq!(written["adb"]["set_ups"], 1);
        assert_eq!(read(written).adb(), Some(&again));
        for count in [
            json!("2"),
            json!(-1),
            json!(1.5),
            json!(u64::MAX),
            json!([]),
        ] {
            let mut member = adb_member();
            member["set_ups"] = count;
            let tv = read(json!({ "id": "A1", "adb": member }));
            assert_eq!(tv.adb().map(Adb::set_ups), Some(0));
        }
    }

    #[test]
    fn an_adb_member_with_a_value_out_of_range_is_read_as_absent_with_a_warning() {
        let cases: [(&str, Value); 12] = [
            ("key", json!("")),
            ("key", json!(null)),
            ("key", json!(7)),
            ("key", json!([adb_pem()])),
            ("port", json!(0)),
            ("port", json!(-1)),
            ("port", json!(65536)),
            ("port", json!(4_294_972_851_u64)),
            ("port", json!(5555.5)),
            ("port", json!("5557")),
            ("needs_authorisation", json!("yes")),
            ("needs_authorisation", json!(1)),
        ];
        let whole = [json!(adb_pem()), json!([1]), json!({}), json!(true)];
        let members = cases
            .into_iter()
            .map(|(member, bad)| {
                let mut value = adb_member();
                value[member] = bad;
                value
            })
            .chain(whole);
        for member in members {
            let (tv, log) = crate::store::testing::capture_log(|| {
                read(json!({ "id": "A1", "name": "Bedroom", "adb": member }))
            });
            assert_eq!(tv.adb(), None, "{log}");
            // The TV is otherwise read as it is, and the member not kept as an unknown one.
            assert_eq!(tv.name(), "Bedroom");
            assert_eq!(serde_json::to_value(&tv).expect("JSON").get("adb"), None);
            // The warning names the TV and no value.
            assert_eq!(log.matches("WARN").count(), 1, "{log}");
            assert!(log.contains("A1"), "{log}");
            assert_without_the_adb_key(&log);
            for value in ["5557", "65536", "4294972851", "5555.5", "yes"] {
                assert!(!log.contains(value), "{log}");
            }
        }
    }

    /// A text that is no key is kept by the record: the connection and the check of a backup
    /// load it and say so.
    #[test]
    fn a_key_text_that_does_not_load_is_read_and_refused_when_loaded() {
        let tv = read(json!({ "id": "A1", "adb": { "key": "no key" } }));
        assert!(tv.adb().expect("ADB").load().is_err());
    }

    #[test]
    fn debug_shows_the_port_and_the_mark_of_adb_and_not_the_key() {
        let mut adb = Adb::new(adb_pem(), 5557);
        adb.set_needs_authorisation(true);
        assert_eq!(
            format!("{adb:?}"),
            "Adb { port: 5557, needs_authorisation: true, set_ups: 0, .. }"
        );
        let mut tv = Tv::new("A1");
        tv.set_adb(Some(adb));
        assert_without_the_adb_key(&format!("{tv:?}"));
        assert_without_the_adb_key(&format!("{tv:#?}"));
    }

    #[test]
    fn another_adb_member_is_a_change_of_the_connection_and_its_coming_of_the_entities() {
        let without = tv(Some(&pkcs1()));
        let with = |adb: Adb| {
            let mut tv = without.clone();
            tv.set_adb(Some(adb));
            tv
        };
        let set_up = with(Adb::new("one", 5555));
        let connection = Changed {
            connection: true,
            ..Changed::default()
        };
        let comes_or_goes = Changed {
            entities: true,
            ..connection
        };
        assert_eq!(set_up.changed(&without), comes_or_goes);
        assert_eq!(without.changed(&set_up), comes_or_goes);

        let mut marked = Adb::new("one", 5555);
        marked.set_needs_authorisation(true);
        for other in [Adb::new("two", 5555), Adb::new("one", 5557), marked] {
            assert_eq!(
                with(other.clone()).changed(&set_up),
                connection,
                "{other:?}"
            );
        }
        assert!(!set_up.changed(&set_up).any());
    }

    #[test]
    fn merge_takes_the_setups_adb_with_the_stored_mark() {
        let base = tv(Some(&pkcs1()));
        let with = |adb: Option<&Adb>| {
            let mut tv = base.clone();
            tv.set_adb(adb.cloned());
            tv
        };
        let mark = |adb: &Adb| {
            let mut adb = adb.clone();
            adb.set_needs_authorisation(true);
            adb
        };
        let fine = Adb::new("one", 5555);
        let marked = mark(&fine);
        let moved = Adb::new("one", 5557);
        let moved_marked = mark(&moved);
        let other = Adb::new("two", 5555);
        let again = fine.set_up_again(5555);
        let again_moved = marked.set_up_again(5557);
        type Case<'a> = (&'a str, [Option<&'a Adb>; 4]);
        let cases: [Case<'_>; 16] = [
            // (case, [before, stored, edited, merged])
            ("none anywhere", [None, None, None, None]),
            ("set up", [None, None, Some(&fine), Some(&fine)]),
            ("turned off", [Some(&fine), Some(&fine), None, None]),
            (
                "turned off while the driver marked it",
                [Some(&fine), Some(&marked), None, None],
            ),
            (
                "untouched",
                [Some(&fine), Some(&fine), Some(&fine), Some(&fine)],
            ),
            (
                "untouched and marked",
                [Some(&marked), Some(&marked), Some(&marked), Some(&marked)],
            ),
            (
                "marked by the driver while the setup is open",
                [Some(&fine), Some(&marked), Some(&fine), Some(&marked)],
            ),
            (
                "set up again: the mark removed by the setup",
                [Some(&marked), Some(&marked), Some(&fine), Some(&fine)],
            ),
            (
                "set up again at another port",
                [Some(&marked), Some(&marked), Some(&moved), Some(&moved)],
            ),
            (
                "another port, marked by the driver meanwhile",
                [
                    Some(&fine),
                    Some(&marked),
                    Some(&moved),
                    Some(&moved_marked),
                ],
            ),
            (
                "another key, marked by the driver meanwhile",
                [Some(&fine), Some(&marked), Some(&other), Some(&other)],
            ),
            (
                "another key for a marked one",
                [Some(&marked), Some(&marked), Some(&other), Some(&other)],
            ),
            (
                "set up again, marked by the driver meanwhile",
                [Some(&fine), Some(&marked), Some(&again), Some(&again)],
            ),
            (
                "set up again at another port, marked by the driver meanwhile",
                [
                    Some(&fine),
                    Some(&marked),
                    Some(&again_moved),
                    Some(&again_moved),
                ],
            ),
            (
                "set up again with the mark",
                [Some(&marked), Some(&marked), Some(&again), Some(&again)],
            ),
            (
                "set up while the store had the key marked",
                [None, Some(&marked), Some(&fine), Some(&marked)],
            ),
        ];
        for (case, [before, stored, edited, merged]) in cases {
            let result = Tv::merge(Some(&with(before)), &with(stored), with(edited));
            assert_eq!(result.adb(), merged, "{case}");
        }
        // Without `before`, the stored mark stays on the same key.
        let result = Tv::merge(None, &with(Some(&marked)), with(Some(&fine)));
        assert_eq!(result.adb(), Some(&marked));
    }

    /// Spec `device-pairing` "Paired again": another Android TV identity changes neither the key
    /// nor the port, and a mark set meanwhile stays; ADB set up changes nothing of the pairing.
    #[test]
    fn a_tv_paired_again_keeps_its_adb() {
        let mut before = tv(Some(&pkcs1()));
        before.set_needs_pairing(true);
        before.set_adb(Some(Adb::new(adb_pem(), 5557)));
        let mut paired = before.clone();
        paired.set_identity(Some(pkcs8().clone()));
        paired.set_needs_pairing(false);
        let merged = Tv::merge(Some(&before), &before, paired.clone());
        assert_eq!(merged.identity(), Some(pkcs8()));
        assert!(!merged.needs_pairing());
        assert_eq!(merged.adb(), before.adb());

        let mut stored = before.clone();
        stored.adb_mut().expect("ADB").set_needs_authorisation(true);
        let merged = Tv::merge(Some(&before), &stored, paired);
        assert_eq!(merged.identity(), Some(pkcs8()));
        assert_eq!(merged.adb(), stored.adb());

        // The other way round.
        let mut edited = before.clone();
        edited.set_adb(Some(Adb::new("another", 5555)));
        let merged = Tv::merge(Some(&before), &before, edited);
        assert_eq!(merged.identity(), before.identity());
        assert!(merged.needs_pairing());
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
        edited.options_mut().internet_metadata = true;
        let merged = Tv::merge(Some(&before), &stored, edited);
        assert_eq!(merged.address(), "192.0.2.2");
        // Name and options come from the setup.
        assert_eq!(merged.name(), "Living room");
        assert!(merged.options().internet_metadata);

        // The connection wait comes from the setup too.
        let mut edited = before.clone();
        edited.options_mut().set_connect_wait_ms(3000);
        let merged = Tv::merge(Some(&before), &stored, edited);
        assert_eq!(merged.options().connect_wait_ms(), 3000);

        // And the reconnection settings.
        let mut edited = before.clone();
        edited.options_mut().set_reconnect(2000, 60_000, 15);
        let merged = Tv::merge(Some(&before), &stored, edited);
        assert_eq!(merged.options().reconnect_initial_ms(), 2000);
        assert_eq!(merged.options().reconnect_max_ms(), 60_000);
        assert_eq!(merged.options().reconnect_factor_tenths(), 15);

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
        check(|tv| tv.options_mut().set_connect_wait_ms(3000), entities);
        // A reconnection setting does not reconnect: the machine takes it for the next delay
        // (design D2 of the change reconnect-policy).
        check(
            |tv| tv.options_mut().set_reconnect(500, 60_000, 20),
            entities,
        );
        check(
            |tv| tv.options_mut().set_reconnect(2000, 5000, 20),
            entities,
        );
        check(|tv| tv.options_mut().set_reconnect(500, 5000, 15), entities);
        check(|tv| tv.set_supports_push_to_talk(true), entities);
        // Voice support is asked of the TV when connecting, and decides an entity (design D2 of
        // the change voice-by-support).
        check(
            |tv| tv.set_supports_voice(true),
            Changed {
                connection: true,
                entities: true,
                ..Changed::default()
            },
        );
        // A version changes neither the connection nor the entities.
        check(
            |tv| tv.set_remote_service_version("7.1.1035172387"),
            Changed::default(),
        );
        check(|tv| tv.set_os_version("12"), Changed::default());
        assert!(!old.changed(&old).any());
    }
}

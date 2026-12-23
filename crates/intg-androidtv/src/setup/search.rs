//! The search of the setup and its seam to the network (design D2, D3 and D13 of the change
//! setup-flow).
//!
//! [`PairingNetwork`] is all the I/O of the setup: the search, the certificate of a device at an
//! address, the start of a pairing, the reading of a TV after it, the identity of a pairing,
//! the app service of an NVIDIA SHIELD for the pairing of its apps (design D7 of the change
//! shield-apps), and the key and the connection of ADB, the only one that can offer the key to a TV
//! (design D11 of the change adb-features).
//! [`SetupNetwork`] is the production implementation on the protocol crate and the SDK's
//! discovery; tests route it to simulated TVs. [`find`] is the search of `DeviceSetup::discover`:
//! every TV found is identified by the certificate it presents, so that a configured TV is
//! recognised by its identifier and not by its name or address.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::identity::GeneratedIdentity;
use androidtv_remote::pairing::Pairing;
use androidtv_remote::session::{CONNECT_TIMEOUT, Features, Options, Session};
use androidtv_remote::{
    DeviceCertificate, Error, Identity, MDNS_SERVICE_TYPE, PAIRING_PORT, REMOTE_PORT, tls,
};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::{debug, info, warn};
use ucr_integration::Text;
use ucr_integration::discovery::{Discovery, MdnsQuery};
use ucr_integration::i18n::{Args, Catalog};
use ucr_integration::setup::{Search, SetupError};

use super::client_name::ClientNameError;
use super::texts::keys;
pub use crate::device::network::{IDENTIFY_LIMIT, SEARCH_TIME};

/// How long the TV at an entered address may take to present its certificate
/// (`device-discovery` "A TV can be added by its address").
pub const ADDRESS_LIMIT: Duration = Duration::from_secs(20);

/// The most TVs of one search that are identified; further ones are left out and logged.
pub const MAX_IDENTIFIED: usize = 20;

/// How many TVs are identified at the same time.
pub const PARALLEL: usize = 8;

/// A TV that announced itself in the network: its mDNS instance name and its address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announced {
    /// The instance name of the announcement, usually the name of the TV.
    pub name: String,
    /// The address, IPv4 where the TV has one.
    pub address: String,
}

/// What a TV tells about itself after the pairing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceRead {
    /// The manufacturer.
    pub manufacturer: String,
    /// The model.
    pub model: String,
    /// Whether the TV supports voice.
    pub voice: bool,
    /// Whether the TV offers push-to-talk (design D17 of the change voice-assistant).
    pub push_to_talk: bool,
    /// The version of the TV's Android TV Remote Service; empty if it reports none (design D9
    /// of the change voice-by-support).
    pub remote_service_version: String,
    /// The TV's Android version; empty if it reports none.
    pub os_version: String,
}

/// The offer of an ADB key to a TV that does not know it: the TV shows a dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbOffer {
    /// The name the TV stores with the key ([`adb_key_name`](super::client_name::adb_key_name)).
    pub name: String,
    /// How long the user has to allow it.
    pub wait: Duration,
}

/// All I/O of the setup towards the network. Each call returns a future that owns what it
/// needs; dropping it ends what it opened.
pub trait PairingNetwork: Send + Sync + 'static {
    /// Searches the network for Android TVs: one entry per announcement, with an address. A
    /// search that fails is logged and finds nothing.
    fn search(&self, discovery: Discovery)
    -> impl Future<Output = Vec<Announced>> + Send + 'static;

    /// Reads the certificate of the device at `address` on the pairing port, within `limit`,
    /// and closes the connection. No pairing is started.
    fn identify(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
        limit: Duration,
    ) -> impl Future<Output = Result<DeviceCertificate, Error>> + Send + 'static;

    /// Starts a pairing with the TV at `address`: on success the TV shows the code. `limit`
    /// bounds the connection.
    fn start_pairing(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
        client_name: String,
        limit: Duration,
    ) -> impl Future<Output = Result<Pairing, Error>> + Send + 'static;

    /// Connects once with a new identity to read what the TV tells about itself, then closes.
    fn read_device(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
    ) -> impl Future<Output = Result<DeviceRead, Error>> + Send + 'static;

    /// Generates the identity of a pairing, which carries `client_name`. Takes seconds of CPU
    /// on the Remote.
    fn generate_identity(
        &self,
        client_name: String,
    ) -> impl Future<Output = Result<GeneratedIdentity, Error>> + Send + 'static;

    /// Connects without an identity to the app service of an NVIDIA SHIELD at `address`, greeted
    /// with `client_name`, to pair its apps (design D7 of the change shield-apps). Returns once
    /// the SHIELD answered the greeting, within the protocol crate's connect limit.
    fn connect_shield(
        &self,
        address: String,
        client_name: String,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static;

    /// Generates an ADB key. Takes seconds of CPU on the Remote.
    fn generate_adb_key(
        &self,
    ) -> impl Future<Output = Result<adb_client::Key, adb_client::Error>> + Send + 'static;

    /// Connects to the ADB service of the TV at `address` and `port` with `key` (design D11 of the
    /// change adb-features). Without an `offer` nothing shows on the TV, and a TV that does not know
    /// the key ends the attempt; with one it shows its dialog.
    fn connect_adb(
        &self,
        address: String,
        port: u16,
        key: Arc<adb_client::Key>,
        offer: Option<AdbOffer>,
    ) -> impl Future<Output = Result<adb_client::Client, adb_client::Error>> + Send + 'static;
}

/// The network of the setup: the protocol crate towards the TVs and the SDK's discovery.
#[derive(Debug, Clone)]
pub struct SetupNetwork {
    remote_port: u16,
    pairing_port: u16,
    shield_port: u16,
}

impl Default for SetupNetwork {
    fn default() -> Self {
        Self::new()
    }
}

impl SetupNetwork {
    /// The network with the ports of a real TV: [`REMOTE_PORT`], [`PAIRING_PORT`] and the port
    /// of a SHIELD's app service, [`shield_remote::PORT`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            remote_port: REMOTE_PORT,
            pairing_port: PAIRING_PORT,
            shield_port: shield_remote::PORT,
        }
    }

    /// The same network with other ports, for a simulated TV.
    #[must_use]
    pub fn with_ports(mut self, remote_port: u16, pairing_port: u16) -> Self {
        self.remote_port = remote_port;
        self.pairing_port = pairing_port;
        self
    }

    /// The same network with another port of a SHIELD's app service, for a simulated SHIELD.
    #[must_use]
    pub fn with_shield_port(mut self, port: u16) -> Self {
        self.shield_port = port;
        self
    }
}

impl PairingNetwork for SetupNetwork {
    // The future owns what it needs and borrows nothing of `self` (`'static`).
    #[allow(clippy::manual_async_fn)]
    fn search(
        &self,
        discovery: Discovery,
    ) -> impl Future<Output = Vec<Announced>> + Send + 'static {
        async move {
            let query = MdnsQuery::new(MDNS_SERVICE_TYPE);
            let services = match discovery.find(query, SEARCH_TIME).await {
                Ok(services) => services,
                Err(error) => {
                    warn!(%error, "the search for Android TVs failed: nothing found");
                    return Vec::new();
                }
            };
            // One entry per instance name, sorted by it; a TV announced without an address is
            // left out.
            services
                .into_iter()
                .filter_map(|service| {
                    let address = service.ip_address()?.to_string();
                    Some(Announced {
                        name: service.name,
                        address,
                    })
                })
                .collect()
        }
    }

    fn identify(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
        limit: Duration,
    ) -> impl Future<Output = Result<DeviceCertificate, Error>> + Send + 'static {
        let port = self.pairing_port;
        async move {
            // The handshake alone presents the certificate; the connection is dropped after it,
            // before any message of a pairing.
            let connection = tls::connect(&address, port, &identity.identity, limit).await?;
            DeviceCertificate::parse(&connection.info.certificate)
        }
    }

    fn start_pairing(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
        client_name: String,
        limit: Duration,
    ) -> impl Future<Output = Result<Pairing, Error>> + Send + 'static {
        let port = self.pairing_port;
        async move { Pairing::start(&address, port, &identity.identity, &client_name, limit).await }
    }

    fn read_device(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
    ) -> impl Future<Output = Result<DeviceRead, Error>> + Send + 'static {
        let port = self.remote_port;
        async move {
            let options = Options {
                ime: false,
                voice: true,
                ptt: false,
                timeout: CONNECT_TIMEOUT,
                ..Options::default()
            };
            let session = Session::connect(&address, port, &identity.identity, options).await?;
            let info = session.info();
            Ok(DeviceRead {
                manufacturer: info.device.manufacturer.clone(),
                model: info.device.model.clone(),
                voice: info.supported.contains(Features::VOICE),
                push_to_talk: info.supported.contains(Features::PTT_ASSISTANT),
                remote_service_version: info.device.software_version.clone(),
                os_version: info.device.os_version.clone(),
            })
        }
    }

    // The future owns what it needs and borrows nothing of `self` (`'static`).
    #[allow(clippy::manual_async_fn)]
    fn generate_identity(
        &self,
        client_name: String,
    ) -> impl Future<Output = Result<GeneratedIdentity, Error>> + Send + 'static {
        async move {
            let generated =
                tokio::task::spawn_blocking(move || Identity::generate(&client_name)).await;
            generated.unwrap_or_else(|failed| {
                Err(Error::Identity(format!(
                    "the identity could not be generated: {failed}"
                )))
            })
        }
    }

    fn connect_shield(
        &self,
        address: String,
        client_name: String,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static
    {
        let port = self.shield_port;
        let options = shield_remote::Options::new(client_name);
        async move { shield_remote::Client::connect(&address, port, options).await }
    }

    // The future owns what it needs and borrows nothing of `self` (`'static`).
    #[allow(clippy::manual_async_fn)]
    fn generate_adb_key(
        &self,
    ) -> impl Future<Output = Result<adb_client::Key, adb_client::Error>> + Send + 'static {
        async {
            let generated = tokio::task::spawn_blocking(adb_client::Key::generate).await;
            generated.unwrap_or(Err(adb_client::Error::Key(
                adb_client::KeyError::Generation,
            )))
        }
    }

    // The future owns what it needs and borrows nothing of `self` (`'static`).
    #[allow(clippy::manual_async_fn)]
    fn connect_adb(
        &self,
        address: String,
        port: u16,
        key: Arc<adb_client::Key>,
        offer: Option<AdbOffer>,
    ) -> impl Future<Output = Result<adb_client::Client, adb_client::Error>> + Send + 'static {
        async move {
            let options = adb_client::Options::new(key);
            let options = match offer {
                Some(offer) => options.offer_key(&offer.name, offer.wait)?,
                None => options,
            };
            adb_client::Client::connect(&address, port, options).await
        }
    }
}

/// A TV the setup found and can pair: where it is, what its certificate says, and the identity
/// the setup made for the pairing. Its `Debug` prints no key.
#[derive(Clone)]
pub struct Found {
    address: String,
    name: String,
    id: String,
    identity: Arc<GeneratedIdentity>,
    client_name: String,
}

impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Found")
            .field("name", &self.name)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Found {
    /// The TV at `address` with the `name` and identifier `id` of its certificate, to be paired
    /// with `identity`, which carries `client_name`.
    #[must_use]
    pub fn new(
        address: impl Into<String>,
        name: impl Into<String>,
        id: impl Into<String>,
        identity: Arc<GeneratedIdentity>,
        client_name: impl Into<String>,
    ) -> Self {
        Self {
            address: address.into(),
            name: name.into(),
            id: id.into(),
            identity,
            client_name: client_name.into(),
        }
    }

    /// Where the TV answered.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The name in the TV's certificate.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The identifier of the TV, from its certificate.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The identity of the pairing.
    #[must_use]
    pub fn identity(&self) -> &Arc<GeneratedIdentity> {
        &self.identity
    }

    /// The client name the identity carries and the TV shows.
    #[must_use]
    pub fn client_name(&self) -> &str {
        &self.client_name
    }
}

/// A TV the search identified: what the SDK's `Candidate` is made of.
#[derive(Debug, Clone)]
pub struct Identified {
    /// The identifier from the certificate.
    pub id: String,
    /// What the user chooses it by: the name and the address.
    pub label: Text,
    /// What the pairing needs.
    pub found: Found,
}

/// The texts of a setup error that `find` and the pairing share.
pub(crate) fn client_name_error(texts: &Catalog, error: &ClientNameError) -> SetupError {
    warn!(%error, "no identity can be made for a pairing");
    SetupError::other(texts.text(keys::ERROR_CLIENT_NAME))
}

/// The error of an identity that could not be generated.
pub(crate) fn identity_error(error: &Error) -> SetupError {
    warn!(%error, "no identity could be made for a pairing");
    SetupError::other(Catalog::library().text("setup.error.unexpected"))
}

/// The TVs of `DeviceSetup::discover`: those in the network (design D2), or the TV at the
/// address the user entered (D3).
///
/// # Errors
///
/// - `InvalidInput` naming the TVs when TVs were announced but none presented its certificate
///   in time: the SDK shows its page "No device found" with the message and searches again.
/// - `InvalidInput` for an address that is not one, or at which no TV answered within
///   [`ADDRESS_LIMIT`]: the SDK shows the address page again with the message.
/// - `Other` when no identity can be made for the client name.
pub async fn find<N: PairingNetwork>(
    network: &N,
    texts: &Catalog,
    client_name: Result<&str, &ClientNameError>,
    search: &Search,
) -> Result<Vec<Identified>, SetupError> {
    let client_name = client_name.map_err(|error| client_name_error(texts, error))?;
    match search.address() {
        Some(address) => at_address(network, texts, client_name, address).await,
        None => in_network(network, texts, client_name, search.discovery()).await,
    }
}

/// The TVs in the network, each identified by its certificate.
async fn in_network<N: PairingNetwork>(
    network: &N,
    texts: &Catalog,
    client_name: &str,
    discovery: Discovery,
) -> Result<Vec<Identified>, SetupError> {
    // The key of the identity takes seconds on the Remote: made while the search listens.
    let (identity, announced) = tokio::join!(
        network.generate_identity(client_name.to_owned()),
        network.search(discovery)
    );
    if announced.is_empty() {
        info!("the search found no Android TV");
        return Ok(Vec::new());
    }
    let identity = Arc::new(identity.map_err(|error| identity_error(&error))?);
    let mut announced = announced;
    if announced.len() > MAX_IDENTIFIED {
        let left_out: Vec<&str> = announced[MAX_IDENTIFIED..]
            .iter()
            .map(|tv| tv.name.as_str())
            .collect();
        warn!(?left_out, "more Android TVs were found than are identified");
        announced.truncate(MAX_IDENTIFIED);
    }
    let identified = identify_all(network, announced, &identity).await;
    let mut found = Vec::new();
    let mut silent = Vec::new();
    for (tv, certificate) in identified {
        match certificate {
            Ok(certificate) => {
                let id = certificate.device_id();
                debug!(name = %tv.name, id, address = %tv.address, "an Android TV is identified");
                let args = Args::new()
                    .with("name", tv.name.as_str())
                    .with("address", tv.address.as_str());
                found.push(Identified {
                    label: texts.format(keys::SEARCH_LABEL, &args),
                    found: Found::new(
                        tv.address,
                        certificate.name,
                        id.clone(),
                        Arc::clone(&identity),
                        client_name,
                    ),
                    id,
                });
            }
            Err(error) => {
                info!(name = %tv.name, %error, "an Android TV found did not present its certificate");
                silent.push(tv.name);
            }
        }
    }
    if found.is_empty() {
        let args = Args::new()
            .with("count", silent.len())
            .with("names", silent.join(", "));
        return Err(SetupError::invalid_input(
            texts.format(keys::SEARCH_NO_ANSWER, &args),
        ));
    }
    Ok(found)
}

/// The TV at an address the user entered.
async fn at_address<N: PairingNetwork>(
    network: &N,
    texts: &Catalog,
    client_name: &str,
    address: &str,
) -> Result<Vec<Identified>, SetupError> {
    if !is_address(address) {
        return Err(SetupError::invalid_input(texts.text(keys::ADDRESS_INVALID)));
    }
    let identity = network.generate_identity(client_name.to_owned()).await;
    let identity = Arc::new(identity.map_err(|error| identity_error(&error))?);
    let identify = network.identify(address.to_owned(), Arc::clone(&identity), ADDRESS_LIMIT);
    let certificate = match tokio::time::timeout(ADDRESS_LIMIT, identify).await {
        Ok(Ok(certificate)) => certificate,
        Ok(Err(error)) => {
            info!(%error, "no Android TV answered at the entered address");
            return Err(no_answer(texts, address));
        }
        Err(_) => {
            info!(limit = ?ADDRESS_LIMIT, "no Android TV answered at the entered address in time");
            return Err(no_answer(texts, address));
        }
    };
    let id = certificate.device_id();
    let args = Args::new()
        .with("name", certificate.name.as_str())
        .with("address", address);
    Ok(vec![Identified {
        label: texts.format(keys::SEARCH_LABEL, &args),
        found: Found::new(address, certificate.name, id.clone(), identity, client_name),
        id,
    }])
}

fn no_answer(texts: &Catalog, address: &str) -> SetupError {
    let args = Args::new().with("address", address);
    SetupError::invalid_input(texts.format(keys::ADDRESS_NO_ANSWER, &args))
}

/// Whether the text can be an IP address or a host name: letters, digits and `.-:_%`.
fn is_address(address: &str) -> bool {
    !address.is_empty()
        && address
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:_%".contains(c))
}

/// Reads the certificate of each announced TV, at most [`PARALLEL`] at a time and each within
/// [`IDENTIFY_LIMIT`], in the order of the announcements. Dropping the future ends every
/// identification.
pub(crate) async fn identify_all<N: PairingNetwork>(
    network: &N,
    announced: Vec<Announced>,
    identity: &Arc<GeneratedIdentity>,
) -> Vec<(Announced, Result<DeviceCertificate, Error>)> {
    let permits = Arc::new(Semaphore::new(PARALLEL));
    let mut identifications = JoinSet::new();
    for (index, tv) in announced.into_iter().enumerate() {
        let identify = network.identify(tv.address.clone(), Arc::clone(identity), IDENTIFY_LIMIT);
        let permits = Arc::clone(&permits);
        identifications.spawn(async move {
            let _permit = permits.acquire_owned().await;
            let certificate = tokio::time::timeout(IDENTIFY_LIMIT, identify)
                .await
                .unwrap_or(Err(Error::Timeout(IDENTIFY_LIMIT, "identifying")));
            (index, tv, certificate)
        });
    }
    let mut identified = Vec::new();
    while let Some(done) = identifications.join_next().await {
        if let Ok(done) = done {
            identified.push(done);
        }
    }
    identified.sort_by_key(|(index, _, _)| *index);
    identified
        .into_iter()
        .map(|(_, tv, certificate)| (tv, certificate))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::is_address;

    #[test]
    fn addresses_and_host_names_are_told_from_other_text() {
        for address in ["192.168.1.20", "fe80::1%eth0", "living-room.local", "tv_1"] {
            assert!(is_address(address), "{address}");
        }
        for text in [
            "",
            "http://192.168.1.20",
            "living room",
            "1.2.3.4:6466/x",
            "tv?",
        ] {
            assert!(!is_address(text), "{text}");
        }
    }
}

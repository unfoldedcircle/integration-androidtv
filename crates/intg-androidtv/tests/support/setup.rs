//! Helpers of the tests of the setup: a network that routes documentation addresses to simulated
//! TVs, SHIELDs and ADB devices on the loopback interface, identities generated once per test
//! program, and an mDNS provider with a fixed list for the SDK's discovery.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use androidtv_remote::identity::GeneratedIdentity;
use androidtv_remote::pairing::Pairing;
use androidtv_remote::session::{Options, Requests, Session};
use androidtv_remote::{DeviceCertificate, Error, Identity};
use fake_tv::SimulatedTv;
use fake_tv::adb::SimulatedAdb;
use fake_tv::shield::SimulatedShield;

use super::adb::{key, other_key};
use super::devices::FakeCast;
use intg_androidtv::device::network::{Connection, Network, NoAdb, ShieldConnector, TvNetwork};
use intg_androidtv::setup::search::{
    AdbOffer, Announced, DeviceRead, PairingNetwork, SetupNetwork,
};
use intg_androidtv::setup::{TvSetup, texts};
use intg_androidtv::store::TvStore;
use ucr_integration::discovery::{
    Discovery, DiscoveryError, MdnsEvents, MdnsProvider, MdnsService,
};

/// The client name of the tests.
pub const CLIENT_NAME: &str = "test-remote (Preview)";

/// The PEM text of a few identities, generated once per test program: generating one takes a
/// while.
fn pool() -> &'static [(String, String)] {
    static POOL: OnceLock<Vec<(String, String)>> = OnceLock::new();
    POOL.get_or_init(|| {
        (0..3)
            .map(|_| {
                let generated = Identity::generate(CLIENT_NAME).expect("an identity");
                (generated.certificate_pem, generated.key_pem)
            })
            .collect()
    })
}

/// The identity `n` of the pool, as a new one.
pub fn pooled(n: usize) -> GeneratedIdentity {
    let (certificate, key) = &pool()[n % pool().len()];
    GeneratedIdentity {
        identity: Identity::from_pem(certificate.as_bytes(), key.as_bytes()).expect("loads"),
        certificate_pem: certificate.clone(),
        key_pem: key.clone(),
    }
}

/// What an address of the [`Routed`] network is.
#[derive(Debug, Clone, Copy)]
enum Route {
    /// A simulated TV with its ports.
    Tv { remote: u16, pairing: u16 },
    /// Takes the connection and never answers.
    Hang,
}

/// What an address of the [`Routed`] network is for the app service of a SHIELD.
#[derive(Debug, Clone, Copy)]
enum ShieldRoute {
    /// A simulated SHIELD on its port.
    Port(u16),
    /// Takes the connection and never answers.
    Hang,
}

/// What a port of an address of the [`Routed`] network is for ADB.
#[derive(Debug, Clone, Copy)]
enum AdbRoute {
    /// A simulated device on its port.
    Device(u16),
    /// Takes the connection and never answers.
    Hang,
}

/// An attempt of the setup to reach ADB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbAttempt {
    pub address: String,
    pub port: u16,
    /// Whether and how the key was offered to the TV.
    pub offer: Option<AdbOffer>,
}

#[derive(Debug, Default)]
struct Inner {
    adb: Mutex<HashMap<(String, u16), AdbRoute>>,
    adb_attempts: Mutex<Vec<AdbAttempt>>,
    adb_keys: AtomicUsize,
    lost_adb_offers: AtomicUsize,
    routes: Mutex<HashMap<String, Route>>,
    shields: Mutex<HashMap<String, ShieldRoute>>,
    shield_attempts: Mutex<Vec<String>>,
    announced: Mutex<Vec<Announced>>,
    identities: AtomicUsize,
    fail_reading: AtomicBool,
    searches: AtomicUsize,
}

/// A network for the setup: documentation addresses lead to simulated TVs, to nothing that
/// answers, or are refused; the search announces what the test says.
#[derive(Debug, Clone, Default)]
pub struct Routed(Arc<Inner>);

impl Routed {
    pub fn new() -> Self {
        Self::default()
    }

    /// `address` leads to the simulated TV.
    pub fn route(&self, address: &str, tv: &SimulatedTv) {
        let route = Route::Tv {
            remote: tv.remote_port(),
            pairing: tv.pairing_port(),
        };
        self.routes().insert(address.to_owned(), route);
    }

    /// At `address` a TV takes the connection and never answers.
    pub fn hang(&self, address: &str) {
        self.routes().insert(address.to_owned(), Route::Hang);
    }

    /// The app service of a SHIELD at `address` is the simulated SHIELD; without a route it is
    /// refused.
    pub fn route_shield(&self, address: &str, shield: &SimulatedShield) {
        self.shields()
            .insert(address.to_owned(), ShieldRoute::Port(shield.port()));
    }

    /// At `address` the app service of a SHIELD takes the connection and never answers.
    pub fn hang_shield(&self, address: &str) {
        self.shields().insert(address.to_owned(), ShieldRoute::Hang);
    }

    /// The addresses of the setup's and the device tasks' attempts to reach a SHIELD's app
    /// service so far.
    pub fn shield_attempts(&self) -> Vec<String> {
        self.0
            .shield_attempts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// ADB at `port` of `address` is the simulated device; without a route it is refused.
    pub fn route_adb(&self, address: &str, port: u16, adb: &SimulatedAdb) {
        // Made now: later it would hold up the thread that answers the Remote.
        let _ = (key(), other_key());
        self.adb()
            .insert((address.to_owned(), port), AdbRoute::Device(adb.port()));
    }

    /// `port` of `address` takes the connection and never answers.
    pub fn hang_adb(&self, address: &str, port: u16) {
        self.adb()
            .insert((address.to_owned(), port), AdbRoute::Hang);
    }

    /// The next `n` attempts that offer the key do not reach the TV.
    pub fn lose_adb_offers(&self, n: usize) {
        self.0.lost_adb_offers.store(n, Ordering::SeqCst);
    }

    /// The setup's attempts to reach ADB so far.
    pub fn adb_attempts(&self) -> Vec<AdbAttempt> {
        self.adb_tried().clone()
    }

    /// How many ADB keys were made.
    pub fn adb_keys_made(&self) -> usize {
        self.0.adb_keys.load(Ordering::SeqCst)
    }

    fn adb(&self) -> std::sync::MutexGuard<'_, HashMap<(String, u16), AdbRoute>> {
        self.0.adb.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn adb_tried(&self) -> std::sync::MutexGuard<'_, Vec<AdbAttempt>> {
        let attempts = self.0.adb_attempts.lock();
        attempts.unwrap_or_else(PoisonError::into_inner)
    }

    fn shields(&self) -> std::sync::MutexGuard<'_, HashMap<String, ShieldRoute>> {
        self.0
            .shields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the app service of a SHIELD at `address` leads: its port, `None` to hang, or a
    /// refusal. Recorded as an attempt.
    fn shield_at(&self, address: &str) -> Result<Option<u16>, shield_remote::Error> {
        self.0
            .shield_attempts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(address.to_owned());
        match self.shields().get(address).copied() {
            Some(ShieldRoute::Port(port)) => Ok(Some(port)),
            Some(ShieldRoute::Hang) => Ok(None),
            None => Err(shield_remote::Error::Io(Arc::new(std::io::Error::from(
                std::io::ErrorKind::ConnectionRefused,
            )))),
        }
    }

    /// The search finds a TV with this instance name at `address`.
    pub fn announce(&self, name: &str, address: &str) {
        let mut announced = self
            .0
            .announced
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        announced.push(Announced {
            name: name.to_owned(),
            address: address.to_owned(),
        });
    }

    /// Reading a TV after the pairing fails.
    pub fn fail_reading(&self) {
        self.0.fail_reading.store(true, Ordering::SeqCst);
    }

    /// The identity the next generation returns.
    pub fn next_identity(&self) -> GeneratedIdentity {
        pooled(self.0.identities.load(Ordering::SeqCst))
    }

    /// How many searches were made.
    pub fn searches(&self) -> usize {
        self.0.searches.load(Ordering::SeqCst)
    }

    fn routes(&self) -> std::sync::MutexGuard<'_, HashMap<String, Route>> {
        self.0.routes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where `address` leads: a network to the simulated TV, `None` to hang, or a refusal.
    fn at(&self, address: &str) -> Result<Option<SetupNetwork>, Error> {
        match self.routes().get(address) {
            Some(Route::Tv { remote, pairing }) => {
                Ok(Some(SetupNetwork::new().with_ports(*remote, *pairing)))
            }
            Some(Route::Hang) => Ok(None),
            None => Err(refused()),
        }
    }
}

/// Nobody answers at the address.
fn refused() -> Error {
    Error::Io(Arc::new(std::io::Error::from(
        std::io::ErrorKind::ConnectionRefused,
    )))
}

/// The loopback address of every simulated TV.
const LOOPBACK: &str = "127.0.0.1";

impl PairingNetwork for Routed {
    fn search(
        &self,
        _discovery: Discovery,
    ) -> impl Future<Output = Vec<Announced>> + Send + 'static {
        self.0.searches.fetch_add(1, Ordering::SeqCst);
        let announced = self
            .0
            .announced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        async move { announced }
    }

    fn identify(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
        limit: Duration,
    ) -> impl Future<Output = Result<DeviceCertificate, Error>> + Send + 'static {
        let at = self.at(&address);
        async move {
            match at? {
                Some(network) => network.identify(LOOPBACK.to_owned(), identity, limit).await,
                None => std::future::pending().await,
            }
        }
    }

    fn start_pairing(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
        client_name: String,
        limit: Duration,
    ) -> impl Future<Output = Result<Pairing, Error>> + Send + 'static {
        let at = self.at(&address);
        async move {
            match at? {
                Some(network) => {
                    network
                        .start_pairing(LOOPBACK.to_owned(), identity, client_name, limit)
                        .await
                }
                None => std::future::pending().await,
            }
        }
    }

    fn read_device(
        &self,
        address: String,
        identity: Arc<GeneratedIdentity>,
    ) -> impl Future<Output = Result<DeviceRead, Error>> + Send + 'static {
        let at = if self.0.fail_reading.load(Ordering::SeqCst) {
            Err(Error::ConnectionClosed)
        } else {
            self.at(&address)
        };
        async move {
            match at? {
                Some(network) => network.read_device(LOOPBACK.to_owned(), identity).await,
                None => std::future::pending().await,
            }
        }
    }

    fn generate_identity(
        &self,
        _client_name: String,
    ) -> impl Future<Output = Result<GeneratedIdentity, Error>> + Send + 'static {
        let n = self.0.identities.fetch_add(1, Ordering::SeqCst);
        async move { Ok(pooled(n)) }
    }

    fn connect_shield(
        &self,
        address: String,
        client_name: String,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static
    {
        let at = self.shield_at(&address);
        async move {
            match at? {
                Some(port) => {
                    SetupNetwork::new()
                        .with_shield_port(port)
                        .connect_shield(LOOPBACK.to_owned(), client_name)
                        .await
                }
                None => std::future::pending().await,
            }
        }
    }

    /// The keys of [`super::adb`] in turn: making one takes a while.
    fn generate_adb_key(
        &self,
    ) -> impl Future<Output = Result<adb_client::Key, adb_client::Error>> + Send + 'static {
        let made = self.0.adb_keys.fetch_add(1, Ordering::SeqCst);
        let key = if made.is_multiple_of(2) {
            key()
        } else {
            other_key()
        };
        std::future::ready(adb_client::Key::from_pem(&key.pem))
    }

    fn connect_adb(
        &self,
        address: String,
        port: u16,
        key: Arc<adb_client::Key>,
        offer: Option<AdbOffer>,
    ) -> impl Future<Output = Result<adb_client::Client, adb_client::Error>> + Send + 'static {
        self.adb_tried().push(AdbAttempt {
            address: address.clone(),
            port,
            offer: offer.clone(),
        });
        let lost = offer.is_some()
            && self
                .0
                .lost_adb_offers
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
        let route = self.adb().get(&(address, port)).copied().filter(|_| !lost);
        async move {
            match route {
                Some(AdbRoute::Device(port)) => {
                    SetupNetwork::new()
                        .connect_adb(LOOPBACK.to_owned(), port, key, offer)
                        .await
                }
                Some(AdbRoute::Hang) => std::future::pending().await,
                None => Err(adb_client::Error::Io(std::io::ErrorKind::ConnectionRefused)),
            }
        }
    }
}

/// The setup of the driver on the routed network, with the TVs of `store`.
pub fn tv_setup(network: &Routed, store: &TvStore) -> TvSetup<Routed> {
    TvSetup::new(
        network.clone(),
        texts::catalog().expect("the catalog"),
        Ok(CLIENT_NAME.to_owned()),
        store.devices().clone(),
    )
}

/// An mDNS provider that reports a fixed list of services and then nothing more.
#[derive(Debug, Clone, Default)]
pub struct FixedMdns(pub Vec<MdnsService>);

impl FixedMdns {
    /// An Android TV announced with its instance name and addresses.
    pub fn tv(mut self, name: &str, addresses: &[&str]) -> Self {
        let service = addresses.iter().fold(
            MdnsService::new(name, "_androidtvremote2._tcp").with_host("tv.local", 6466),
            |service, address| service.with_address(address.parse::<IpAddr>().expect("an address")),
        );
        self.0.push(service);
        self
    }
}

impl MdnsProvider for FixedMdns {
    fn browse(&self, _service_type: &str, events: MdnsEvents) -> Result<(), DiscoveryError> {
        let services = self.0.clone();
        tokio::spawn(async move {
            for service in services {
                if !events.found(service).await {
                    return;
                }
            }
            events.closed().await;
        });
        Ok(())
    }
}

/// The routed network for the device tasks: the TVs the setup stored at a documentation address
/// are connected at their simulated TV, and their SHIELD's app service at the simulated SHIELD of
/// the address. Its Google Cast refuses every attempt.
#[derive(Debug, Clone)]
pub struct RoutedDevices {
    routed: Routed,
    discovery: Discovery,
    cast: FakeCast,
    shield: RoutedShield,
}

impl Routed {
    /// The same routes for the device tasks, with the driver's discovery.
    pub fn devices(&self, discovery: Discovery) -> RoutedDevices {
        RoutedDevices {
            routed: self.clone(),
            discovery,
            cast: FakeCast::default(),
            shield: RoutedShield(self.clone()),
        }
    }
}

/// The SHIELD connector of [`RoutedDevices`]: the routes of [`Routed::route_shield`].
#[derive(Debug, Clone)]
pub struct RoutedShield(Routed);

impl ShieldConnector for RoutedShield {
    fn connect(
        &self,
        address: String,
        identity: Arc<shield_remote::Identity>,
    ) -> impl Future<Output = Result<shield_remote::Client, shield_remote::Error>> + Send + 'static
    {
        let at = self.0.shield_at(&address);
        async move {
            match at? {
                Some(port) => {
                    let options =
                        shield_remote::Options::new(CLIENT_NAME).with_identity((*identity).clone());
                    shield_remote::Client::connect(LOOPBACK, port, options).await
                }
                None => std::future::pending().await,
            }
        }
    }
}

impl RoutedDevices {
    fn at(&self, address: &str) -> Result<Option<TvNetwork>, Error> {
        match self.routed.routes().get(address).copied() {
            Some(Route::Tv { remote, pairing }) => Ok(Some(
                TvNetwork::new(self.discovery.clone()).with_ports(remote, pairing),
            )),
            Some(Route::Hang) => Ok(None),
            None => Err(refused()),
        }
    }
}

impl Network for RoutedDevices {
    type Requests = Requests;
    type Session = Session;
    type Cast = FakeCast;
    type Shield = RoutedShield;
    type Adb = NoAdb;

    fn adb(&self) -> &NoAdb {
        &NoAdb
    }

    fn cast(&self) -> &FakeCast {
        &self.cast
    }

    fn shield(&self) -> &RoutedShield {
        &self.shield
    }

    fn connect(
        &self,
        address: String,
        identity: Arc<Identity>,
        options: Options,
    ) -> impl Future<Output = Result<Connection<Requests, Session>, Error>> + Send + 'static {
        let at = self.at(&address);
        async move {
            match at? {
                Some(network) => {
                    network
                        .connect(LOOPBACK.to_owned(), identity, options)
                        .await
                }
                None => std::future::pending().await,
            }
        }
    }

    fn identify(
        &self,
        address: String,
        identity: Arc<Identity>,
    ) -> impl Future<Output = Result<String, Error>> + Send + 'static {
        let at = self.at(&address);
        async move {
            match at? {
                Some(network) => network.identify(LOOPBACK.to_owned(), identity).await,
                None => std::future::pending().await,
            }
        }
    }

    fn search(&self) -> impl Future<Output = Vec<String>> + Send + 'static {
        let announced = self
            .routed
            .0
            .announced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        async move { announced.into_iter().map(|tv| tv.address).collect() }
    }
}

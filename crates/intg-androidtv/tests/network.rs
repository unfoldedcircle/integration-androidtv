//! The production network of the device task against the simulated TV, and its search with an
//! mDNS provider given to the SDK (design D1 of the change device-connection).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::session::Options;
use androidtv_remote::{ErrorKind, Identity};
use fake_tv::{KeyPress, Rejection, SimulatedTv, TvConfig};
use intg_androidtv::device::network::{Network, TvNetwork, TvRequests};
use intg_androidtv::metadata;
use ucr_integration::Integration;
use ucr_integration::discovery::{
    Discovery, DiscoveryError, MdnsEvents, MdnsProvider, MdnsService,
};

const WAIT: Duration = Duration::from_secs(5);

fn identity() -> Arc<Identity> {
    Arc::new(
        Identity::generate("test-remote")
            .expect("identity")
            .identity,
    )
}

fn options() -> Options {
    Options {
        timeout: WAIT,
        ..Options::default()
    }
}

/// A discovery whose providers are the SDK's, for the tests that do not search.
async fn discovery_with(provider: impl MdnsProvider) -> Discovery {
    let integration = Integration::builder(metadata().expect("metadata"))
        .listen(([127, 0, 0, 1], 0))
        .mdns(false)
        .mdns_discovery(provider)
        .bind()
        .await
        .expect("bind");
    integration.handle().discovery()
}

async fn network_for(tv: &SimulatedTv) -> TvNetwork {
    TvNetwork::new(discovery_with(Fails).await).with_ports(tv.remote_port(), tv.pairing_port())
}

#[tokio::test]
async fn connect_returns_the_device_info_the_requests_and_the_reports() {
    let tv = SimulatedTv::start(TvConfig {
        manufacturer: "NVIDIA".to_owned(),
        model: "SHIELD Android TV".to_owned(),
        is_on: false,
        ..TvConfig::default()
    })
    .await;
    let network = network_for(&tv).await;
    let mut connection = network
        .connect(tv.address().to_owned(), identity(), options())
        .await
        .expect("connects");
    assert_eq!(connection.info.manufacturer, "NVIDIA");
    assert_eq!(connection.info.model, "SHIELD Android TV");
    assert_eq!(connection.info.identifier, Some(tv.device_id()));
    assert!(!connection.state.borrow().is_on);

    // A report of the TV is a change of the state.
    tv.set_power(true);
    tokio::time::timeout(WAIT, connection.state.wait_for(|state| state.is_on))
        .await
        .expect("reported in time")
        .expect("the session lives");

    // A key through a clone of the requests arrives.
    let home = "HOME".parse::<KeyCode>().expect("key");
    let requests = connection.requests.clone();
    TvRequests::key(&requests, home, Direction::Short)
        .await
        .expect("sent");
    TvRequests::launch_app(&requests, "com.example.app".to_owned())
        .await
        .expect("sent");
    let record = tokio::time::timeout(
        WAIT,
        tv.wait_for(|r| r.keys.len() == 1 && r.app_links.len() == 1),
    )
    .await
    .expect("recorded");
    assert_eq!(
        record.keys,
        [KeyPress {
            key_code: 3,
            direction: Direction::Short as i32
        }]
    );

    // The end of the connection resolves with the reason; the requests do not keep it.
    tv.close_sessions();
    let ended = tokio::time::timeout(WAIT, connection.session.closed())
        .await
        .expect("ended in time");
    assert_eq!(ended.kind(), ErrorKind::Lost, "{ended}");
    let error = TvRequests::key(&requests, home, Direction::Short)
        .await
        .expect_err("the session ended");
    assert_eq!(error.kind(), ErrorKind::Lost);
}

#[tokio::test]
async fn dropping_the_end_of_a_connection_closes_it() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let network = network_for(&tv).await;
    let connection = network
        .connect(tv.address().to_owned(), identity(), options())
        .await
        .expect("connects");
    tv.wait_for(|r| r.open == 1).await;
    drop(connection);
    tokio::time::timeout(WAIT, tv.wait_for(|r| r.open == 0))
        .await
        .expect("closed in time");
}

#[tokio::test]
async fn identify_reads_the_identifier_without_a_pairing() {
    let tv = SimulatedTv::start(TvConfig {
        mac: "0A:1B:2C:3D:4E:5F".to_owned(),
        ..TvConfig::default()
    })
    .await;
    let network = network_for(&tv).await;
    let identifier = network
        .identify(tv.address().to_owned(), identity())
        .await
        .expect("identified");
    assert_eq!(identifier, "0A1B2C3D4E5F");
    // The TV counts the connection once its side of the handshake is done.
    let record = tokio::time::timeout(WAIT, tv.wait_for(|r| r.pairing_connections == 1))
        .await
        .expect("counted in time");
    assert_eq!(record.pairing_requests, 0, "{record:?}");
    assert_eq!(record.sessions, 0, "{record:?}");
}

#[tokio::test]
async fn a_rejected_identity_is_told_apart() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.reject(Some(Rejection::CertificateUnknown));
    let network = network_for(&tv).await;
    let error = network
        .connect(tv.address().to_owned(), identity(), options())
        .await
        .expect_err("rejected");
    assert_eq!(error.kind(), ErrorKind::IdentityRejected, "{error}");
}

#[tokio::test]
async fn nobody_at_the_address_is_unreachable() {
    let tv = SimulatedTv::start(TvConfig::default()).await;
    let network = network_for(&tv).await;
    let (remote, pairing) = (tv.remote_port(), tv.pairing_port());
    drop(tv);
    let network = network.with_ports(remote, pairing);
    let error = network
        .connect("127.0.0.1".to_owned(), identity(), options())
        .await
        .expect_err("nobody there");
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    let error = network
        .identify("127.0.0.1".to_owned(), identity())
        .await
        .expect_err("nobody there");
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
}

/// A provider that reports the services it is given at once and then waits.
struct Announces(Vec<MdnsService>);

impl MdnsProvider for Announces {
    fn browse(&self, service_type: &str, events: MdnsEvents) -> Result<(), DiscoveryError> {
        assert_eq!(service_type, "_androidtvremote2._tcp");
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

/// A provider that fails at once.
struct Fails;

impl MdnsProvider for Fails {
    fn browse(&self, _: &str, events: MdnsEvents) -> Result<(), DiscoveryError> {
        tokio::spawn(events.failed(DiscoveryError::Failed("no network".into())));
        Ok(())
    }
}

fn service(name: &str, addresses: &[IpAddr]) -> MdnsService {
    addresses.iter().fold(
        MdnsService::new(name, "_androidtvremote2._tcp").with_host("tv.local", 6466),
        |service, address| service.with_address(*address),
    )
}

#[tokio::test(start_paused = true)]
async fn a_search_returns_one_ipv4_address_per_tv() {
    let v4 = |last| IpAddr::V4(Ipv4Addr::new(192, 168, 1, last));
    let v6 = IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1));
    let provider = Announces(vec![
        service("Living room", &[v6, v4(20)]),
        service("Bedroom", &[v4(21)]),
        // The same TV announced twice, and one with the address of another.
        service("Bedroom", &[v4(21)]),
        service("Kitchen", &[v4(20)]),
        // Without an address.
        service("Attic", &[]),
    ]);
    let network = TvNetwork::new(discovery_with(provider).await);
    let mut addresses = network.search().await;
    addresses.sort();
    assert_eq!(addresses, ["192.168.1.20", "192.168.1.21"]);
}

#[tokio::test(start_paused = true)]
async fn a_failing_search_finds_nothing() {
    let network = TvNetwork::new(discovery_with(Fails).await);
    assert!(network.search().await.is_empty());
}

/// The connector of Google Cast reaches the simulated receiver over TLS with the driver's
/// configuration and sees its status (task 7.1 of the change cast-media-info).
#[tokio::test]
async fn google_cast_connects_to_the_simulated_receiver_with_the_drivers_configuration() {
    use fake_tv::{CastApp, CastMedia, CastMetadata};
    use google_cast::api::{CastConnector, PlayerState};

    let tv = SimulatedTv::start(TvConfig {
        cast: true,
        ..TvConfig::default()
    })
    .await;
    let cast = tv.cast().expect("Google Cast");
    cast.set_app(Some(CastApp::new("CC1AD845", "Video", "s1")));
    cast.set_media(Some(CastMedia {
        metadata: Some(CastMetadata {
            title: Some("Clip".to_owned()),
            ..CastMetadata::default()
        }),
        ..CastMedia::default()
    }));
    let network = network_for(&tv)
        .await
        .with_cast_port(tv.cast_port().expect("a Cast port"));
    let address = tv.address().parse().expect("an address");
    let session = tokio::time::timeout(WAIT, network.cast().connect(address))
        .await
        .expect("in time")
        .expect("connected");
    let mut state = session.state();
    let seen = tokio::time::timeout(WAIT, state.wait_for(|s| s.media.is_some()))
        .await
        .expect("in time")
        .expect("the session runs")
        .clone();
    let media = seen.media.expect("media");
    assert_eq!(media.status.player_state, Some(PlayerState::Playing));
    let title = media.status.metadata.and_then(|m| m.title);
    assert_eq!(title.as_deref(), Some("Clip"));
    assert_eq!(cast.record().connections, 1);
    session.close().await;
}

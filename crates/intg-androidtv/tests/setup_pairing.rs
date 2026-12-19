//! The search and the pairing of the setup (phase 5 of the change setup-flow) with the SDK's
//! `SetupScript`, against simulated TVs that pair and a routed network.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::sync::Arc;
use std::time::Duration;

use fake_tv::{PairingMode, SimulatedTv, TvConfig};
use intg_androidtv::setup::client_name::{self, ClientNameError};
use intg_androidtv::setup::search::{self, Found, Identified, PairingNetwork, SetupNetwork};
use intg_androidtv::setup::{TvSetup, texts};
use intg_androidtv::store::{Tv, TvStore};
use support::TestDir;
use support::setup::{CLIENT_NAME, FixedMdns, Routed, pooled, tv_setup};
use tokio::time::Instant;
use ucr_integration::setup::{DeviceSetup, InputValues, SetupErrorKind, SetupScript};
use ucr_integration::{Integration, IntegrationHandle};

const A: &str = "192.0.2.1";
const B: &str = "192.0.2.2";
const SOON: Duration = Duration::from_secs(5);

/// A simulated TV that pairs. Not an NVIDIA SHIELD: the pairing of a SHIELD's apps after the
/// pairing has its tests in `setup_shield.rs`.
async fn pairing_tv(name: &str, mac: &str) -> SimulatedTv {
    let tv = SimulatedTv::start(TvConfig {
        name: name.to_owned(),
        mac: mac.to_owned(),
        manufacturer: "Philips".to_owned(),
        model: "Android TV 4K".to_owned(),
        ..TvConfig::default()
    })
    .await;
    tv.set_pairing(PairingMode::Pairs);
    tv
}

/// An empty store in a directory of its own.
async fn store() -> (TvStore, TestDir) {
    let dir = TestDir::new();
    let (store, _) = TvStore::open(dir.path()).await.expect("a store");
    (store, dir)
}

fn english(error: &ucr_integration::setup::SetupError) -> String {
    let message = error.message().and_then(|message| message.get("en"));
    message.unwrap_or_default().to_owned()
}

/// What the search at the address finds, for a pairing.
async fn found_at(network: &Routed, address: &str) -> Found {
    let search = SetupScript::new().address_search(address, InputValues::default());
    let mut found = search::find(network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect("a TV at the address");
    found.remove(0).found
}

fn catalog() -> ucr_integration::i18n::Catalog {
    texts::catalog().expect("a catalog")
}

/// The script of a pairing that enters `codes` one after the other.
fn pairing_script(codes: &[&str]) -> SetupScript {
    let script = SetupScript::new().wait("pairing");
    let script = codes.iter().fold(script, |script, code| {
        script.answer("code", [("pin", *code)])
    });
    script.wait("reading")
}

/// A code of the right form whose check characters do not match.
fn mistyped(code: &str) -> String {
    let first = u8::from_str_radix(&code[..2], 16).expect("hexadecimal");
    format!("{:02X}{}", first.wrapping_add(1), &code[2..])
}

// --- 5.1 The network of the setup ---

/// A driver bound with the discovery provider, for its `Discovery`.
async fn discovery_of(provider: FixedMdns) -> (IntegrationHandle, tokio::task::JoinHandle<()>) {
    let metadata = intg_androidtv::metadata().expect("metadata");
    let integration = Integration::builder(metadata)
        .listen(([127, 0, 0, 1], 0))
        .mdns(false)
        .mdns_discovery(provider)
        .bind()
        .await
        .expect("bound");
    let handle = integration.handle();
    let run = tokio::spawn(async move {
        let _ = integration.run_until(std::future::pending::<()>()).await;
    });
    (handle, run)
}

#[tokio::test(start_paused = true)]
async fn the_search_takes_one_address_per_announcement_ipv4_first() {
    let provider = FixedMdns::default()
        .tv("Living room", &["fe80::1", "192.0.2.1"])
        .tv("Kitchen", &["192.0.2.2"])
        .tv("Without address", &[]);
    let (handle, run) = discovery_of(provider).await;
    let announced = SetupNetwork::new().search(handle.discovery()).await;
    let pairs: Vec<(&str, &str)> = announced
        .iter()
        .map(|tv| (tv.name.as_str(), tv.address.as_str()))
        .collect();
    assert_eq!(pairs, [("Kitchen", B), ("Living room", A)]);
    run.abort();
}

#[tokio::test]
async fn the_network_identifies_pairs_and_reads_a_simulated_tv() {
    let tv = pairing_tv("Living room", "12:34:56:78:9A:BC").await;
    let network = SetupNetwork::new().with_ports(tv.remote_port(), tv.pairing_port());
    let identity = Arc::new(pooled(0));

    let certificate = network
        .identify(tv.address().to_owned(), Arc::clone(&identity), SOON)
        .await
        .expect("identified");
    assert_eq!(certificate.name, "Living room");
    assert_eq!(certificate.device_id(), "123456789ABC");
    assert_eq!(tv.record().pairing_requests, 0, "no pairing was started");

    let code = tv.next_code(identity.identity.public_key());
    let mut pairing = network
        .start_pairing(
            tv.address().to_owned(),
            Arc::clone(&identity),
            CLIENT_NAME.to_owned(),
            SOON,
        )
        .await
        .expect("the code is shown");
    pairing.finish(&code).await.expect("paired");

    let read = network
        .read_device(tv.address().to_owned(), Arc::clone(&identity))
        .await
        .expect("read");
    assert_eq!(read.manufacturer, "Philips");
    assert_eq!(read.model, "Android TV 4K");
    assert!(read.voice);
    assert!(read.push_to_talk);
}

#[tokio::test]
async fn a_tv_without_voice_reports_it() {
    let tv = SimulatedTv::start(TvConfig {
        features: fake_tv::TV_FEATURES & !(1 << 3),
        ..TvConfig::default()
    })
    .await;
    let network = SetupNetwork::new().with_ports(tv.remote_port(), tv.pairing_port());
    let read = network
        .read_device(tv.address().to_owned(), Arc::new(pooled(0)))
        .await
        .expect("read");
    assert!(!read.voice);
}

/// Push-to-talk support is read after the pairing (`device-pairing` "What the TV supports is
/// determined after pairing").
#[tokio::test]
async fn a_tv_without_push_to_talk_reports_it() {
    let tv = SimulatedTv::start(TvConfig {
        features: fake_tv::TV_FEATURES & !(1 << 4),
        ..TvConfig::default()
    })
    .await;
    let network = SetupNetwork::new().with_ports(tv.remote_port(), tv.pairing_port());
    let read = network
        .read_device(tv.address().to_owned(), Arc::new(pooled(0)))
        .await
        .expect("read");
    assert!(read.voice);
    assert!(!read.push_to_talk);
}

#[tokio::test]
async fn the_identity_of_a_pairing_carries_the_client_name() {
    let name = client_name::client_name(None, Some("remote-3.local")).expect("a name");
    let generated = SetupNetwork::new()
        .generate_identity(name)
        .await
        .expect("an identity");
    assert!(generated.certificate_pem.contains("BEGIN CERTIFICATE"));
}

// --- 5.2 The search ---

#[tokio::test]
async fn two_tvs_are_offered_with_name_and_address() {
    let living = pairing_tv("Living room", "0A:1B:2C:3D:4E:01").await;
    let kitchen = pairing_tv("Kitchen", "0A:1B:2C:3D:4E:02").await;
    let network = Routed::new();
    network.route(A, &living);
    network.route(B, &kitchen);
    network.announce("Living room", A);
    network.announce("Kitchen", B);
    let (store, _dir) = store().await;
    let setup = tv_setup(&network, &store);

    let search = SetupScript::new().search(InputValues::default());
    let found = search::find(&network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect("found");
    let offered: Vec<(&str, Option<&str>)> = found
        .iter()
        .map(|tv| (tv.id.as_str(), tv.label.get("en")))
        .collect();
    assert_eq!(
        offered,
        [
            ("0A1B2C3D4E01", Some("Living room [192.0.2.1]")),
            ("0A1B2C3D4E02", Some("Kitchen [192.0.2.2]"))
        ]
    );
    // Through the setup as well.
    assert_eq!(setup.discover(&search).await.expect("found").len(), 2);
}

#[tokio::test]
async fn a_tv_announced_twice_has_one_identifier() {
    // The SDK offers a candidate once per identifier (tests/setup_flow.rs).
    let tv = pairing_tv("Living room", "0A:1B:2C:3D:4E:01").await;
    let network = Routed::new();
    network.route(A, &tv);
    network.route(B, &tv);
    network.announce("Living room", A);
    network.announce("Living room (2)", B);
    let search = SetupScript::new().search(InputValues::default());
    let found: Vec<Identified> = search::find(&network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect("found");
    assert!(found.iter().all(|tv| tv.id == "0A1B2C3D4E01"));
}

#[tokio::test(start_paused = true)]
async fn a_tv_that_does_not_answer_is_named_and_searched_again() {
    let network = Routed::new();
    network.hang(A);
    network.announce("Living room", A);
    let started = Instant::now();
    let search = SetupScript::new().search(InputValues::default());
    let error = search::find(&network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect_err("nothing identified");
    assert!(started.elapsed() >= search::IDENTIFY_LIMIT);
    assert_eq!(error.kind(), SetupErrorKind::InvalidInput);
    assert!(
        english(&error).starts_with("Living room was found but did not answer."),
        "{}",
        english(&error)
    );
}

#[tokio::test]
async fn nothing_announced_is_no_candidate() {
    let network = Routed::new();
    let search = SetupScript::new().search(InputValues::default());
    let found = search::find(&network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect("no error");
    assert!(found.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_wrong_address_is_refused_after_the_limit() {
    let network = Routed::new();
    network.hang(A);
    let started = Instant::now();
    let search = SetupScript::new().address_search(A, InputValues::default());
    let error = search::find(&network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect_err("nobody answers");
    assert!(started.elapsed() >= search::ADDRESS_LIMIT);
    assert_eq!(error.kind(), SetupErrorKind::InvalidInput);
    assert_eq!(
        english(&error),
        "No Android TV answered at 192.0.2.1. Check the address and make sure the TV is on."
    );
    let search = SetupScript::new().address_search("http://tv", InputValues::default());
    let error = search::find(&network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect_err("not an address");
    assert_eq!(error.kind(), SetupErrorKind::InvalidInput);
}

#[tokio::test]
async fn a_tv_at_an_address_is_offered_with_the_name_of_its_certificate() {
    let tv = pairing_tv("Bedroom", "0A:1B:2C:3D:4E:03").await;
    let network = Routed::new();
    network.route(A, &tv);
    let search = SetupScript::new().address_search(A, InputValues::default());
    let found = search::find(&network, &catalog(), Ok(CLIENT_NAME), &search)
        .await
        .expect("found");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "0A1B2C3D4E03");
    assert_eq!(found[0].found.name(), "Bedroom");
    assert_eq!(found[0].label.get("en"), Some("Bedroom [192.0.2.1]"));
}

#[tokio::test]
async fn a_client_name_that_cannot_be_used_ends_the_setup() {
    let network = Routed::new();
    let error = client_name::client_name(Some("Küche"), None).expect_err("not ASCII");
    let search = SetupScript::new().search(InputValues::default());
    let result: Result<_, _> = search::find(
        &network,
        &catalog(),
        Err::<&str, &ClientNameError>(&error),
        &search,
    )
    .await;
    let error = result.expect_err("refused");
    assert_eq!(error.kind(), SetupErrorKind::Other);
    assert!(english(&error).contains("UC_CLIENT_NAME"));
}

// --- 5.3 The pairing ---

/// A setup with one pairing TV at `A`, the TV, and what the search at `A` found with the code
/// the TV will show.
async fn ready() -> (
    TvSetup<Routed>,
    Routed,
    SimulatedTv,
    TvStore,
    TestDir,
    Found,
    String,
) {
    let tv = pairing_tv("Living room", "0A:1B:2C:3D:4E:01").await;
    let network = Routed::new();
    network.route(A, &tv);
    let (store, dir) = store().await;
    let setup = tv_setup(&network, &store);
    let identity = network.next_identity();
    let found = found_at(&network, A).await;
    let code = tv.next_code(identity.identity.public_key());
    (setup, network, tv, store, dir, found, code)
}

#[tokio::test]
async fn a_pairing_with_the_shown_code_returns_the_paired_tv() {
    let (setup, _network, tv, _store, _dir, found, code) = ready().await;
    let script = pairing_script(&[&code]);
    let paired = setup.pair(&mut script.ui(), found).await.expect("paired");
    assert!(script.is_done());
    assert_eq!(paired.id(), "0A1B2C3D4E01");
    assert_eq!(paired.name(), "Living room");
    assert_eq!(paired.address(), A);
    assert_eq!(paired.manufacturer(), "Philips");
    assert_eq!(paired.model(), "Android TV 4K");
    // The simulated TV offers push-to-talk.
    assert!(paired.supports_push_to_talk());
    assert!(!paired.needs_pairing());
    let identity = paired
        .identity()
        .expect("an identity")
        .load()
        .expect("loads");
    // The TV accepts the new identity also while it rejects others.
    tv.reject(Some(fake_tv::Rejection::CertificateUnknown));
    let session = androidtv_remote::session::Session::connect(
        tv.address(),
        tv.remote_port(),
        &identity,
        androidtv_remote::session::Options::default(),
    )
    .await;
    assert!(session.is_ok(), "{:?}", session.err());
    // The code page: a note and an empty code field.
    let shown = script.shown();
    let code_page = shown
        .iter()
        .find(|page| page.id() == Some("code"))
        .expect("the code page");
    assert_eq!(code_page.fields(), ["info", "pin"]);
    assert_eq!(code_page.title(), "Pairing code");
}

#[tokio::test]
async fn a_mistyped_code_is_asked_again_and_the_right_code_then_pairs() {
    let (setup, _network, tv, _store, _dir, found, code) = ready().await;
    let script = pairing_script(&[&mistyped(&code), &code]);
    setup.pair(&mut script.ui(), found).await.expect("paired");
    let shown = script.shown();
    let again = shown
        .iter()
        .filter(|page| page.id() == Some("code"))
        .nth(1)
        .expect("asked again");
    assert_eq!(
        again.error(),
        Some("This is not the code shown on Living room. Check it and enter it again.")
    );
    assert_eq!(tv.record().paired, 1);
}

#[tokio::test]
async fn ten_wrong_codes_end_with_an_authorization_error() {
    let (setup, _network, tv, _store, _dir, found, code) = ready().await;
    let wrong = mistyped(&code);
    let codes: Vec<&str> = (0..10).map(|_| wrong.as_str()).collect();
    let script = SetupScript::new().wait("pairing");
    let script = codes.iter().fold(script, |script, code| {
        script.answer("code", [("pin", *code)])
    });
    let error = setup
        .pair(&mut script.ui(), found)
        .await
        .expect_err("too many");
    assert_eq!(error.kind(), SetupErrorKind::AuthorizationError);
    assert!(script.is_done());
    assert_eq!(tv.record().paired, 0);
}

#[tokio::test]
async fn a_refused_code_ends_with_an_authorization_error() {
    let (setup, _network, tv, _store, _dir, found, code) = ready().await;
    tv.refuse_next_code();
    let script = SetupScript::new()
        .wait("pairing")
        .answer("code", [("pin", code.as_str())]);
    let error = setup
        .pair(&mut script.ui(), found)
        .await
        .expect_err("refused");
    assert_eq!(error.kind(), SetupErrorKind::AuthorizationError);
    assert_eq!(english(&error), "The TV refused the pairing.");
}

#[tokio::test]
async fn a_dismissed_dialog_ends_with_connection_refused() {
    let (setup, _network, tv, _store, _dir, found, code) = ready().await;
    tv.dismiss_next_code();
    let script = SetupScript::new()
        .wait("pairing")
        .answer("code", [("pin", code.as_str())]);
    let ui = &mut script.ui();
    let pairing = setup.pair(ui, found);
    let error = pairing.await.expect_err("dismissed");
    assert_eq!(error.kind(), SetupErrorKind::ConnectionRefused, "{error:?}");
}

#[tokio::test(start_paused = true)]
async fn a_silent_tv_ends_with_a_timeout_after_the_limit() {
    let network = Routed::new();
    network.hang(A);
    let (store, _dir) = store().await;
    let setup = tv_setup(&network, &store);
    let found = Found::new(
        A,
        "Living room",
        "0A1B2C3D4E01",
        Arc::new(pooled(0)),
        CLIENT_NAME,
    );
    let started = Instant::now();
    let script = SetupScript::new().wait("pairing");
    let error = setup
        .pair(&mut script.ui(), found)
        .await
        .expect_err("silent");
    assert!(started.elapsed() >= intg_androidtv::setup::pairing::START_LIMIT);
    assert_eq!(error.kind(), SetupErrorKind::Timeout);
}

#[tokio::test]
async fn a_tv_that_cannot_be_read_after_pairing_is_stored_without_its_information() {
    let (setup, network, _tv, _store, _dir, found, code) = ready().await;
    network.fail_reading();
    let script = pairing_script(&[&code]);
    let paired = setup.pair(&mut script.ui(), found).await.expect("paired");
    assert_eq!(paired.manufacturer(), "");
    assert!(!paired.supports_push_to_talk());
    assert!(paired.identity().is_some());
}

#[tokio::test]
async fn an_abort_on_the_code_page_closes_the_pairing() {
    let (setup, _network, tv, _store, _dir, found, _code) = ready().await;
    let script = SetupScript::new().wait("pairing").abort("code");
    let error = setup
        .pair(&mut script.ui(), found)
        .await
        .expect_err("aborted");
    assert_eq!(error.kind(), SetupErrorKind::Aborted);
    tokio::time::timeout(SOON, tv.wait_for(|record| record.pairing_open == 0))
        .await
        .expect("the pairing connection is closed");
    assert_eq!(tv.record().paired, 0);
}

#[tokio::test]
async fn another_tv_at_the_address_is_not_paired_as_the_chosen_one() {
    let (setup, network, tv, _store, _dir, _found, _code) = ready().await;
    let identity = network.next_identity();
    // Chosen as another TV, but the TV at A answers.
    let found = Found::new(
        A,
        "Kitchen",
        "0A1B2C3D4E09",
        Arc::new(identity),
        CLIENT_NAME,
    );
    let tv_code = tv.next_code(found.identity().identity.public_key());
    let script = SetupScript::new()
        .wait("pairing")
        .answer("code", [("pin", tv_code.as_str())]);
    let error = setup
        .pair(&mut script.ui(), found)
        .await
        .expect_err("another TV");
    assert_eq!(error.kind(), SetupErrorKind::Other);
}

#[tokio::test]
async fn a_configured_tv_paired_again_in_a_reset_keeps_its_name_and_options() {
    let (setup, _network, _tv, store, _dir, found, code) = ready().await;
    let mut configured = Tv::new("0A1B2C3D4E01");
    configured.set_name("My TV");
    configured.set_address("192.0.2.200");
    configured.options_mut().cast_volume = true;
    configured.set_needs_pairing(true);
    store
        .devices()
        .replace(vec![configured])
        .await
        .expect("stored");
    let script = pairing_script(&[&code]);
    let paired = setup.pair(&mut script.ui(), found).await.expect("paired");
    assert_eq!(paired.name(), "My TV");
    assert!(paired.options().cast_volume);
    assert_eq!(paired.address(), A);
    assert!(!paired.needs_pairing());
}

// --- 5.4 Pair again ---

/// The script of pair again with one code.
fn pair_again_script(code: &str) -> SetupScript {
    // The identity of the routed network is ready at once: no page "preparing".
    SetupScript::new()
        .wait("pairing")
        .answer("code", [("pin", code)])
        .wait("reading")
}

/// A configured TV marked as needing pairing, with options of its own.
fn marked(address: &str) -> Tv {
    let mut tv = Tv::new("0A1B2C3D4E01");
    tv.set_name("Bedroom");
    tv.set_address(address);
    tv.set_needs_pairing(true);
    tv.options_mut().internet_metadata = true;
    tv
}

#[tokio::test]
async fn pair_again_clears_the_mark_and_keeps_the_options() {
    let tv = pairing_tv("Bedroom TV", "0A:1B:2C:3D:4E:01").await;
    let network = Routed::new();
    network.route(A, &tv);
    let (store, _dir) = store().await;
    let setup = tv_setup(&network, &store);
    let code = tv.next_code(network.next_identity().identity.public_key());
    let script = pair_again_script(&code);
    let paired = setup
        .action(&mut script.ui(), "pair_again", Some(marked(A)))
        .await
        .expect("paired again")
        .expect("a TV");
    assert!(script.is_done());
    assert!(!paired.needs_pairing());
    assert_eq!(paired.name(), "Bedroom", "the name is kept");
    assert!(paired.options().internet_metadata);
    assert!(paired.identity().is_some());
    assert_eq!(network.searches(), 0, "found at its address");
}

#[tokio::test]
async fn pair_again_finds_a_tv_at_a_new_address() {
    let tv = pairing_tv("Bedroom TV", "0A:1B:2C:3D:4E:01").await;
    let other = pairing_tv("Kitchen", "0A:1B:2C:3D:4E:02").await;
    let network = Routed::new();
    // The old address now has another TV; the TV announces itself at B.
    network.route(A, &other);
    network.route(B, &tv);
    network.announce("Kitchen", A);
    network.announce("Bedroom TV", B);
    let (store, _dir) = store().await;
    let setup = tv_setup(&network, &store);
    let code = tv.next_code(network.next_identity().identity.public_key());
    let script = pair_again_script(&code);
    let paired = setup
        .action(&mut script.ui(), "pair_again", Some(marked(A)))
        .await
        .expect("paired again")
        .expect("a TV");
    assert_eq!(paired.address(), B);
    assert_eq!(
        other.record().pairing_requests,
        0,
        "the other TV shows no code"
    );
}

#[tokio::test]
async fn pair_again_of_a_tv_that_is_not_found_ends_with_a_timeout() {
    let network = Routed::new();
    let (store, _dir) = store().await;
    let setup = tv_setup(&network, &store);
    let script = SetupScript::new().wait("pairing");
    let error = setup
        .action(&mut script.ui(), "pair_again", Some(marked(A)))
        .await
        .expect_err("not found");
    assert_eq!(error.kind(), SetupErrorKind::Timeout);
    assert_eq!(
        english(&error),
        "The TV was not found. Make sure it is on and in the same network as the Remote."
    );
}

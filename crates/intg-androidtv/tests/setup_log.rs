//! The log of a pairing holds no code (design D14 of the change setup-flow). Alone in its test
//! program: the log of one thread is captured, and no other test may meet the same log lines
//! first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use fake_tv::{PairingMode, SimulatedTv, TvConfig};
use intg_androidtv::setup::search;
use intg_androidtv::setup::texts;
use intg_androidtv::store::TvStore;
use support::setup::{CLIENT_NAME, Routed, tv_setup};
use support::{CapturedLog, TestDir};
use ucr_integration::setup::{DeviceSetup, InputValues, SetupScript};

#[tokio::test]
async fn the_code_appears_in_no_log_line() {
    let log = CapturedLog::start();
    let tv = SimulatedTv::start(TvConfig::default()).await;
    tv.set_pairing(PairingMode::Pairs);
    let network = Routed::new();
    network.route("192.0.2.1", &tv);
    let dir = TestDir::new();
    let (store, _) = TvStore::open(dir.path()).await.expect("a store");
    let setup = tv_setup(&network, &store);
    let identity = network.next_identity();
    let search = SetupScript::new().address_search("192.0.2.1", InputValues::default());
    let catalog = texts::catalog().expect("a catalog");
    let mut found = search::find(&network, &catalog, Ok(CLIENT_NAME), &search)
        .await
        .expect("found");
    let code = tv.next_code(identity.identity.public_key());
    let first = u8::from_str_radix(&code[..2], 16).expect("hexadecimal");
    let wrong = format!("{:02X}{}", first.wrapping_add(1), &code[2..]);
    let script = SetupScript::new()
        .wait("pairing")
        .answer("code", [("pin", wrong.as_str())])
        .answer("code", [("pin", code.as_str())])
        .wait("reading");
    setup
        .pair(&mut script.ui(), found.remove(0).found)
        .await
        .expect("paired");
    let text = log.text();
    assert!(text.contains("a pairing starts"), "{text}");
    assert!(text.contains("the TV is paired"), "{text}");
    assert!(!text.contains(&code), "{text}");
    assert!(!text.contains(&wrong), "{text}");
}

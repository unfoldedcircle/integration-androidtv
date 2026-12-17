//! Starts the Android TV integration driver.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use intg_androidtv::apps::Apps;
use intg_androidtv::device::network::TvNetwork;
use intg_androidtv::device::registry::Devices;
use intg_androidtv::entities::MediaPlayers;
use intg_androidtv::metadata::{Service, Settings};
use intg_androidtv::profiles::Profiles;
use intg_androidtv::setup::search::SetupNetwork;
use intg_androidtv::setup::{TvSetup, client_name, flow, texts};
use intg_androidtv::store::{Opened, TvStore};
use intg_androidtv::{VERSION, metadata};
use tracing::{error, info, warn};
use ucr_integration::artwork::ArtworkConfig;
use ucr_integration::{Integration, ShutdownSignal};

/// The most the artwork cache may take, in MB: app icons and the Android TV image (design D2 of
/// the change app-metadata). `UC_ARTWORK_CACHE_SIZE_MB` overrides it.
const ARTWORK_CACHE_MB: u32 = 16;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let log = ucr_integration::logging::init();
    // Catches the stop signal of the Remote from here on, also while the driver starts.
    let signal = ShutdownSignal::new();
    // One crypto provider for the whole process (ADR 0006), before anything builds a TLS
    // configuration.
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        warn!("a crypto provider was installed before the driver's");
    }

    // Before the integration is bound, so that no setup runs while the store starts.
    let config_dir = ucr_integration::config::config_dir();
    let (tvs, opened) = match TvStore::open(&config_dir).await {
        Ok(opened) => opened,
        Err(failed) => {
            error!(error = %failed, "the driver cannot start");
            return Err(failed.into());
        }
    };
    log_opened(&opened);
    // Read once at start (design D3, D4 of the change media-player).
    let hooks = MediaPlayers::new(Profiles::load(&config_dir), Apps::load(&config_dir));

    // The setup on the SDK's standard flow (the change setup-flow, design D1).
    let client_name = client_name::from_system();
    if let Err(error) = &client_name {
        warn!(%error, "no TV can be paired until the client name is set");
    }
    let tv_setup = TvSetup::new(
        SetupNetwork::new(),
        texts::catalog()?,
        client_name,
        tvs.devices().clone(),
    );
    let integration = Integration::builder(metadata()?)
        .setup(flow(tv_setup, log))
        .artwork(ArtworkConfig::new().cache_size_mb(ARTWORK_CACHE_MB))
        .bind()
        .await?;
    let handle = integration.handle();
    // App names and icons from the internet, for the TVs with that option (the change
    // app-metadata, design D6). It contacts nothing until such a TV asks.
    let data_dir = ucr_integration::config::data_dir();
    let lookups = Service::start(Settings::google(data_dir), handle.artwork());
    let hooks = hooks
        .with_artwork(handle.artwork())
        .with_lookups(lookups.lookups());
    let network = TvNetwork::new(handle.discovery());
    let devices = Devices::start(handle, tvs, hooks, network);
    info!(version = VERSION, address = %integration.local_addr(), "Android TV driver started");
    let result = integration.run_until(signal).await;
    devices.stop().await;
    lookups.stop().await;
    result?;
    Ok(())
}

/// Logs what the start of the store found.
fn log_opened(opened: &Opened) {
    match opened {
        Opened::Own { tvs } => info!(tvs, "the configured TVs are loaded"),
        Opened::Imported {
            tvs,
            without_identity,
        } => info!(
            tvs,
            without_identity = ?without_identity,
            "the TVs of the Python driver are imported"
        ),
        Opened::SetAside { file } => warn!(
            file = %file.display(),
            "the configuration was damaged and is kept apart: no TV is configured"
        ),
        Opened::Empty => info!("no TV is configured"),
        _ => info!(?opened, "the configured TVs are opened"),
    }
}

//! Starts the Android TV integration driver.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use intg_androidtv::store::{Opened, TvStore};
use intg_androidtv::{VERSION, metadata};
use tracing::{error, info, warn};
use ucr_integration::{Integration, ShutdownSignal};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _log = ucr_integration::logging::init();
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
    let (_tvs, opened) = match TvStore::open(&config_dir).await {
        Ok(opened) => opened,
        Err(failed) => {
            error!(error = %failed, "the driver cannot start");
            return Err(failed.into());
        }
    };
    log_opened(&opened);

    let integration = Integration::builder(metadata()?).bind().await?;
    info!(version = VERSION, address = %integration.local_addr(), "Android TV driver started");
    integration.run_until(signal).await?;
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

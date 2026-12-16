//! Starts the Android TV integration driver.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use intg_androidtv::{VERSION, metadata};
use tracing::{info, warn};
use ucr_integration::{Error, Integration, ShutdownSignal};

#[tokio::main]
async fn main() -> Result<(), Error> {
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

    let integration = Integration::builder(metadata()?).bind().await?;
    info!(version = VERSION, address = %integration.local_addr(), "Android TV driver started");
    integration.run_until(signal).await
}

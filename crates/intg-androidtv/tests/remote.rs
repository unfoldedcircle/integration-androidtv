//! The driver as a Remote sees it, with the SDK's test client `RemoteSimulator`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use intg_androidtv::{VERSION, metadata};
use ucr_integration::Integration;
use ucr_integration_testing::RemoteSimulator;

#[tokio::test]
async fn a_remote_reads_the_version_and_the_metadata() {
    let integration = Integration::builder(metadata().expect("metadata"))
        .listen(([127, 0, 0, 1], 0))
        .mdns(false)
        .bind()
        .await
        .expect("bind");
    let address = integration.local_addr();
    let driver = tokio::spawn(integration.run_until(std::future::pending::<()>()));

    let mut remote = RemoteSimulator::connect(address).await.expect("connect");
    let version = remote
        .request("get_driver_version", None)
        .await
        .expect("version");
    assert_eq!(version["msg_data"]["version"]["driver"], VERSION);

    let metadata = remote
        .request("get_driver_metadata", None)
        .await
        .expect("metadata");
    assert_eq!(metadata["msg_data"]["driver_id"], "androidtv");
    assert_eq!(metadata["msg_data"]["version"], VERSION);

    let entities = remote
        .request("get_available_entities", None)
        .await
        .expect("entities");
    assert_eq!(
        entities["msg_data"]["available_entities"],
        serde_json::json!([])
    );

    remote.close().await;
    driver.abort();
}

//! Nothing secret reaches the log (task 4.5 of the change shield-protocol, design D10): a
//! pairing and an app list at trace level, and the log holds no code, client identifier, key or
//! certificate.
//!
//! A test binary of its own: it installs the process-wide log subscriber.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake_tv::shield::{ShieldConfig, SimulatedShield};
use shield_remote::{Client, Options};

/// Collects what the log subscriber writes.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const TIMEOUT: Duration = Duration::from_secs(10);
const CLIENT_ID: &str = "c0ffee0123456789";

#[tokio::test]
async fn a_pairing_and_an_app_list_at_trace_level_log_nothing_secret() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        // No clock: its digits could hold the code by chance.
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("the only log subscriber");

    let shield = SimulatedShield::start(ShieldConfig::default()).await;
    let client = tokio::time::timeout(
        TIMEOUT,
        Client::connect(shield.address(), shield.port(), Options::new("Log test")),
    )
    .await
    .expect("in time")
    .expect("connects");
    client.request_code().await.expect("code shown");
    let code = shield.shown_code().expect("a code");
    let identity = client.send_code(&code, CLIENT_ID).await.expect("paired");
    tracing::debug!(?identity, "the identity as Debug");
    let list = client.apps().await.expect("apps");
    assert_eq!(list.apps.len(), 3);
    client.close().await;

    let options = Options::new("Log test").with_identity(identity.clone());
    let client = Client::connect(shield.address(), shield.port(), options)
        .await
        .expect("connects with the identity");
    client.apps().await.expect("apps");
    client.close().await;

    let log = String::from_utf8(captured.0.lock().expect("log buffer").clone()).expect("text");
    assert!(log.contains("code_request"), "the log is captured:\n{log}");

    let key_pem = identity.private_key_pem();
    let certificate_pem = identity.certificate_pem();
    let base64_line = |pem: &str| {
        pem.lines()
            .find(|line| line.len() == 64 && !line.starts_with("-----"))
            .expect("a full line")
            .to_owned()
    };
    let key_der: Vec<u8> = {
        use rustls_pki_types::pem::PemObject;
        rustls_pki_types::PrivatePkcs8KeyDer::from_pem_slice(key_pem.as_bytes())
            .expect("PEM")
            .secret_pkcs8_der()
            .to_vec()
    };
    let certificate_der = identity.certificate().as_ref().to_vec();
    let debug_prefix = |der: &[u8]| {
        format!("{:?}", &der[40..48])
            .trim_end_matches(']')
            .trim_start_matches('[')
            .to_owned()
    };
    let hex_prefix = |der: &[u8]| {
        der[40..56]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    for (what, needle) in [
        ("the code", code.clone()),
        ("the client identifier", CLIENT_ID.to_owned()),
        ("a line of the key", base64_line(&key_pem)),
        ("a line of the certificate", base64_line(&certificate_pem)),
        ("bytes of the key", debug_prefix(&key_der)),
        ("bytes of the certificate", debug_prefix(&certificate_der)),
        ("the key in hexadecimal", hex_prefix(&key_der)),
        (
            "the certificate in hexadecimal",
            hex_prefix(&certificate_der),
        ),
    ] {
        assert!(!log.contains(&needle), "{what} is in the log:\n{log}");
    }
}

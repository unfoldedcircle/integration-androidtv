//! Nothing secret reaches the log (task 5.4 of the change adb-protocol, design D11): two
//! connections at trace level, one whose key the TV does not know and offers it, one authorised
//! by the signature; a short command, a long-running command with standard input and a file
//! write. The log then holds neither the private key, a token, a signature, the public key, a
//! command's arguments, input or output, nor the file's content; and it does hold what D11 logs.
//!
//! A test binary of its own: it installs the process-wide log subscriber.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use adb_client::core::message::AUTH_SIGNATURE;
use adb_client::{
    Authorisation, Channel, Client, Command, CommandEvent, CommandLimits, CommandStream, Key,
    Options,
};
use fake_tv::adb::{AdbConfig, Dialog, KeyAuth, Script, SimulatedAdb};
use rsa::BoxedUint;
use rsa::pkcs1::DecodeRsaPrivateKey as _;
use rsa::traits::{PrivateKeyParts as _, PublicKeyParts as _};
use rustls_pki_types::PrivatePkcs1KeyDer;
use rustls_pki_types::pem::PemObject as _;
use tracing_subscriber::fmt::format::FmtSpan;

/// The test key; see `tests/data/README.md`.
const KEY: &str = include_str!("data/rsa-2048-test-key.pem");
const NAME: &str = "remote@log-test";
const WAIT: Duration = Duration::from_secs(10);
const TEST_LIMIT: Duration = Duration::from_secs(60);

/// The short command: its program is logged, its arguments are not.
const SHORT: &str = "dumpsys qx7argumentshort --zv3flag";
const SHORT_STDOUT: &[u8] = b"qx7stdoutshort output of the command\n";
const SHORT_STDERR: &[u8] = b"qx7stderrshort error text\n";
const SHORT_EXIT: u8 = 3;
/// The long-running command, which echoes its input.
const LONG: &str = "cat qx7argumentlong";
const LONG_STDIN: &[u8] = b"qx7stdinlong a line of input\n";
const FILE_PATH: &str = "/data/local/tmp/log-test";
const FILE_MARKER: &[u8] = b"qx7filecontent";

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

fn key() -> Key {
    Key::from_pem(KEY).expect("the test key")
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_LIMIT, future)
        .await
        .expect("done in time")
}

/// The file's content: the marker between bytes of every value.
fn file_content() -> Vec<u8> {
    let mut content: Vec<u8> = (0..=255).collect();
    content.extend_from_slice(FILE_MARKER);
    content.extend((0..=255).rev());
    content
}

/// Everything a long-running command writes to standard output, to its end; and its exit code.
async fn read_to_end(command: &mut CommandStream) -> (Vec<u8>, Option<u8>) {
    let mut stdout = Vec::new();
    let mut exit = None;
    while let Some(event) = within(command.recv()).await.expect("an event") {
        tracing::debug!(?event, "a command event as Debug");
        match event {
            CommandEvent::Output {
                channel: Channel::Stdout,
                data,
            } => stdout.extend_from_slice(&data),
            CommandEvent::Output { .. } => {}
            CommandEvent::Exit(code) => exit = Some(code),
        }
    }
    (stdout, exit)
}

/// The token a signature of the test key signs: the last 20 bytes of `signature ^ e mod n`.
fn token_of(signature: &[u8]) -> Vec<u8> {
    let rsa = private_key().to_public_key();
    let n = rsa.n();
    let precision = n.bits_precision();
    let s = BoxedUint::from_be_slice(signature, precision).expect("a signature of the key");
    let mut m = BoxedUint::one_with_precision(precision);
    for byte in rsa.e_bytes().iter() {
        for bit in (0..8).rev() {
            m = m.square_mod(n);
            if (byte >> bit) & 1 == 1 {
                m = m.mul_mod(&s, n);
            }
        }
    }
    let block = m.to_be_bytes();
    let token = block[block.len() - 20..].to_vec();
    // The recovery is right: the client's signature of the token is the one sent.
    let token_array: [u8; 20] = token.clone().try_into().expect("20 bytes");
    assert_eq!(
        key().sign_token(&token_array).expect("signs").as_slice(),
        signature
    );
    token
}

fn private_key() -> rsa::PrivateKey {
    let der = PrivatePkcs1KeyDer::from_pem_slice(KEY.as_bytes()).expect("PKCS#1 PEM");
    rsa::PrivateKey::from_pkcs1_der(der.secret_pkcs1_der()).expect("the test key")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// How `Debug` prints bytes, without the brackets: `1, 2, 3`.
fn debug_form(bytes: &[u8]) -> String {
    format!("{bytes:?}")
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned()
}

/// Standard Base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The forms of `bytes` a log could hold: hexadecimal, `Debug` and Base64 of its middle.
fn forms(what: &str, bytes: &[u8]) -> Vec<(String, String)> {
    let middle = bytes.len() / 2 - 6..bytes.len() / 2 + 6;
    let base64 = base64(bytes);
    let base64_middle = base64.len() / 2 - 8..base64.len() / 2 + 8;
    vec![
        (
            format!("{what} in hexadecimal"),
            hex(&bytes[middle.clone()]),
        ),
        (format!("{what} as Debug"), debug_form(&bytes[middle])),
        (
            format!("{what} in Base64"),
            base64[base64_middle].to_owned(),
        ),
    ]
}

#[tokio::test]
async fn a_session_at_trace_level_logs_nothing_secret() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        // No clock: its digits could match bytes by chance.
        .without_time()
        .with_span_events(FmtSpan::FULL)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("the only log subscriber");

    let dialog = Dialog::Allow {
        after: Duration::from_millis(50),
        always: true,
    };
    let config = AdbConfig {
        commands: vec![
            (
                SHORT.to_owned(),
                Script::answer(SHORT_STDOUT, SHORT_STDERR, SHORT_EXIT),
            ),
            (LONG.to_owned(), Script::Echo),
        ],
        ..AdbConfig::default().with_keys(KeyAuth::allowing(Vec::new()).answering(dialog))
    };
    let adb = SimulatedAdb::start(config).await;

    // The TV does not know the key: the signature is refused, the key offered and allowed.
    let options = Options::new(key()).offer_key(NAME, WAIT).expect("an offer");
    tracing::debug!(?options, "the options as Debug");
    let client = within(Client::connect(adb.address(), adb.port(), options))
        .await
        .expect("connects");
    assert_eq!(client.info().authorisation, Authorisation::KeyConfirmed);
    client.close().await;

    // "Always allow": the next connection is authorised by the signature.
    let client = within(Client::connect(
        adb.address(),
        adb.port(),
        Options::new(key()),
    ))
    .await
    .expect("connects");
    assert_eq!(client.info().authorisation, Authorisation::KnownKey);
    tracing::debug!(info = ?client.info(), "the connection as Debug");

    let output = within(client.shell(SHORT, CommandLimits::default()))
        .await
        .expect("an output");
    tracing::debug!(?output, "the output as Debug");
    assert_eq!(output.stdout, SHORT_STDOUT);
    assert_eq!(output.stderr, SHORT_STDERR);
    assert_eq!(output.exit_code, Some(SHORT_EXIT));

    let mut long = within(client.start(LONG)).await.expect("starts");
    within(long.write(LONG_STDIN)).await.expect("written");
    within(long.close_input()).await.expect("closed");
    assert_eq!(read_to_end(&mut long).await, (LONG_STDIN.to_vec(), Some(0)));

    within(client.write_file(FILE_PATH, 0o640, file_content()))
        .await
        .expect("written");
    assert_eq!(adb.file(FILE_PATH).expect("a file").content, file_content());
    client.close().await;

    let record = adb.record();
    assert!(record.violations.is_empty(), "{:?}", record.violations);
    assert_eq!(record.signatures_rejected, 1);
    assert_eq!(record.signatures_accepted, 1);
    let signatures: Vec<&[u8]> = record
        .received
        .iter()
        .filter(|r| r.message.command == Command::Auth && r.message.arg0 == AUTH_SIGNATURE)
        .map(|r| &r.message.body[..])
        .collect();
    assert_eq!(signatures.len(), 2);

    let log = String::from_utf8(captured.0.lock().expect("log buffer").clone()).expect("text");

    // What D11 logs is there, so the test cannot pass with an empty log.
    for needle in [
        "the TV asks for authorisation",
        "the connection is open",
        "model=Some(\"Chromecast\")",
        "code=0",
        "program=\"dumpsys\"",
        "program=\"cat\"",
        &format!("stdout={}", SHORT_STDOUT.len()),
        &format!("stderr={}", SHORT_STDERR.len()),
        &format!("exit_code=Some({SHORT_EXIT})"),
        "a long-running command exited",
        FILE_PATH,
        &format!("size={}", file_content().len()),
    ] {
        assert!(log.contains(needle), "{needle:?} is not in the log:\n{log}");
    }

    let mut secrets: Vec<(String, String)> = Vec::new();
    // The private key: its PEM lines, PKCS#1 and PKCS#8, and its private exponent and primes.
    let pkcs8 = key().to_pkcs8_pem();
    for line in KEY.lines().chain(pkcs8.lines()) {
        if !line.starts_with("-----") && line.len() >= 16 {
            secrets.push(("a line of the private key".to_owned(), line.to_owned()));
        }
    }
    let rsa = private_key();
    secrets.extend(forms("the private exponent", &rsa.d().to_be_bytes()));
    for prime in rsa.primes() {
        secrets.extend(forms("a prime of the key", &prime.to_be_bytes()));
    }
    // The public key: not a secret, but not among what D11 logs.
    let public_form = key().public_form(NAME).expect("a public form");
    let public_base64 = public_form.split(' ').next().expect("Base64");
    secrets.push((
        "the public key".to_owned(),
        public_base64[public_base64.len() / 2..public_base64.len() / 2 + 16].to_owned(),
    ));
    // Every signature and the token it signs.
    for signature in &signatures {
        secrets.extend(forms("a signature", signature));
        secrets.extend(forms("a token", &token_of(signature)));
    }
    // The commands' arguments, input and output, and the file's content.
    for (what, text) in [
        ("an argument", "qx7argumentshort"),
        ("an argument", "--zv3flag"),
        ("an argument", "qx7argumentlong"),
        ("standard output", "qx7stdoutshort"),
        ("standard error", "qx7stderrshort"),
        ("standard input", "qx7stdinlong"),
        ("the file's content", "qx7filecontent"),
    ] {
        secrets.push((what.to_owned(), text.to_owned()));
    }
    secrets.extend(forms("the file's content", &file_content()));

    for (what, needle) in &secrets {
        assert!(
            !log.contains(needle.as_str()),
            "{what} ({needle}) is in the log:\n{log}"
        );
    }
    // Nor any part of a marker, whatever was cut around it.
    assert!(!log.contains("qx7"), "a marker is in the log:\n{log}");
}

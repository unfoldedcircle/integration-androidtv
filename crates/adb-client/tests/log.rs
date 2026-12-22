//! Nothing secret reaches the log (task 5.4 of the change adb-protocol, design D11): two
//! connections at trace level, one whose key the TV does not know and offers it, one authorised
//! by the signature; a short command, a long-running command with standard input and a file
//! write. The log then holds neither the private key, a token, a signature, the public key, a
//! command's arguments, input or output, nor the file's content; and it does hold what D11 logs.
//!
//! Nothing private does either (task 5.5 of the change adb-helper, design D17; the requirement
//! "Titles, labels and images are not logged"): every query of the TV's shell, a switch to an
//! input and an app, and a session with the helper with apps, inputs, images, media and artwork,
//! with each value logged as `Debug` as well.
//!
//! A test binary of its own: it installs the process-wide log subscriber, which its tests share.
//! What a test looks for is not what another one logs, and no marker of any may be there.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use adb_client::core::launch::{app_command, input_command};
use adb_client::core::message::AUTH_SIGNATURE;
use adb_client::helper::{AppImage, Event, Helper, HelperOptions};
use adb_client::launch::{
    Category, InputMethod, Launched, input_methods, open_app, show_input, show_input_by,
};
use adb_client::query::Product;
use adb_client::{
    Authorisation, Channel, Client, Command, CommandEvent, CommandLimits, CommandStream, Key,
    Options, core, query,
};
use fake_tv::adb::helper::{
    HelperApp, HelperConfig, HelperFault, HelperImage, HelperInput, HelperSession,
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

impl Captured {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().expect("log buffer").clone()).expect("text")
    }
}

/// The log of this process at trace level.
fn log() -> &'static Captured {
    static LOG: OnceLock<Captured> = OnceLock::new();
    LOG.get_or_init(|| {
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
        captured
    })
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
    let captured = log();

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

    let log = captured.text();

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

/// The value of a query's fixture with each of `texts` replaced: what the TV shows its user
/// becomes a marker.
fn marked(fixture: &str, texts: &[(&str, &str)]) -> String {
    let mut output = fixture.to_owned();
    for (text, marker) in texts {
        assert!(output.contains(text), "{text}");
        output = output.replace(text, marker);
    }
    output
}

/// Bytes of an image: of every value, without a period.
fn image_bytes(len: usize, seed: usize) -> Vec<u8> {
    (0..len)
        .map(|n| (n * n * 7 + n * 31 + seed) as u8 ^ (n >> 5) as u8)
        .collect()
}

/// Scenario: A full run at the most detailed log level.
#[tokio::test]
async fn a_full_run_at_the_most_detailed_log_level() {
    const INPUT: &str = "com.example.tvinput/.qx7Input/HW3";
    // An app whose package is not logged: the list of the apps is private too.
    const PACKAGE: &str = "com.example.qx7package";

    let captured = log();
    let adb = SimulatedAdb::start(AdbConfig::default()).await;
    let client = within(Client::connect(
        adb.address(),
        adb.port(),
        Options::new(key()),
    ))
    .await
    .expect("connects");
    let requests = client.requests();

    // Every query of the shell.
    let media_output = marked(
        include_str!("data/query/media-onn-playing.txt"),
        &[
            ("This Bridge Is Too Long", "qx7title of a song"),
            ("Zoë Exámple", "qx7artist Zoë"),
        ],
    );
    let inputs_output = marked(
        include_str!("data/query/inputs-hisense-input.txt"),
        &[("Demo TV Stick", "qx7device Stick")],
    );
    let apps_output = format!("1 activities found:\n  Activity #0:\n    {PACKAGE}/.Main\n");
    for (query, output) in [
        (
            core::query::foreground::QUERY,
            include_str!("data/query/foreground-onn-app.txt"),
        ),
        (core::query::media::QUERY, media_output.as_str()),
        (core::query::inputs::QUERY, inputs_output.as_str()),
        (core::query::apps::QUERY, apps_output.as_str()),
        (
            core::query::input_labels::QUERY,
            "labels\na%2Fb,qx7userlabel%20K%C3%BCche\nhidden\na%2Fb\n",
        ),
    ] {
        adb.set_command(query.command, Script::output(output));
    }
    let foreground = within(query::foreground(&requests)).await.expect("a value");
    tracing::debug!(?foreground, "the app in front as Debug");
    let media = within(query::media(&requests)).await.expect("a value");
    tracing::debug!(?media, "the media as Debug");
    let titles: Vec<_> = media
        .sessions
        .iter()
        .filter_map(|s| s.title.as_deref())
        .collect();
    assert!(titles.contains(&"qx7title of a song"), "{titles:?}");
    let inputs = within(query::inputs(&requests)).await.expect("a value");
    tracing::debug!(?inputs, "the inputs as Debug");
    let mut devices = inputs.inputs.iter().filter_map(|i| i.device.as_deref());
    assert!(devices.any(|device| device == "qx7device Stick"));
    let apps = within(query::apps(&requests)).await.expect("a value");
    assert_eq!(apps.activities[0].package(), PACKAGE);

    let labels = within(query::input_labels(&requests))
        .await
        .expect("a value");
    assert_eq!(labels.label("a/b"), Some("qx7userlabel Küche"));
    tracing::debug!(?labels, "the user's labels as Debug");

    // A switch to an input, and to an app.
    let command = input_command(INPUT, InputMethod::Passthrough).expect("a command");
    adb.set_command(&command, Script::output("Starting: qx7intent\n"));
    let shown = within(show_input(&requests, INPUT, InputMethod::Passthrough)).await;
    tracing::debug!(?shown, "the switch as Debug");
    assert!(shown.is_ok());
    // The methods of a Philips TV: the first is answered with an error, then the one above.
    let methods = input_methods(&Product::new("TPV", ""), Some(1));
    let command = input_command(INPUT, methods[0]).expect("a command");
    adb.set_command(&command, Script::answer("", "Error: qx7error\n", 1));
    let shown = within(show_input_by(&requests, INPUT, &methods)).await;
    tracing::debug!(?shown, "the switch by its methods as Debug");
    assert!(shown.is_ok_and(|shown| shown.launched == Launched::Started));
    let command = app_command(
        PACKAGE,
        &format!("{PACKAGE}.Main"),
        Category::LeanbackLauncher,
    )
    .expect("a command");
    adb.set_command(&command, Script::answer("", "Error: qx7error\n", 1));
    let opened = open_app(&requests, PACKAGE, None, Category::LeanbackLauncher);
    let opened = within(opened).await;
    tracing::debug!(?opened, "the start of an app as Debug");
    assert!(matches!(opened, Ok(Launched::NotStarted { .. })));

    // A session with the helper.
    let banner = image_bytes(9000, 1);
    let icon = image_bytes(3000, 2);
    let cover = image_bytes(20_000, 3);
    let some = |text: &str| Some(text.to_owned());
    let hdmi = "com.example.tvinput/.HdmiInputService/HW4";
    adb.set_helper(HelperConfig {
        apps: vec![
            HelperApp {
                banner: Some(HelperImage::png(320, 180, banner.clone())),
                icon: Some(HelperImage::png(192, 192, icon.clone())),
                ..HelperApp::new(PACKAGE, &format!("{PACKAGE}.Main"), "qx7label Zürich")
            },
            HelperApp::new(
                "com.example.video",
                "com.example.video.Main",
                "qx7label 映画",
            ),
        ],
        inputs: vec![HelperInput {
            custom_label: some("qx7customlabel Küche"),
            ..HelperInput::hdmi(hdmi, "qx7inputlabel")
        }],
        sessions: vec![HelperSession {
            title: some("qx7title Zürich"),
            artist: some("qx7artist"),
            album: some("qx7album"),
            subtitle: some("qx7subtitle"),
            artwork: Some(HelperImage::jpeg(480, 480, cover.clone())),
            artwork_address: some("https://images.example.com/qx7address.jpg"),
            ..HelperSession::playing("music", "com.example.music")
        }],
        ..HelperConfig::default()
    });
    let (helper, mut events) = within(Helper::start(&requests, HelperOptions::default()))
        .await
        .expect("starts");
    tracing::debug!(?helper, ?events, "the helper as Debug");
    let apps = within(helper.apps()).await.expect("the apps");
    assert_eq!(apps[0].label, "qx7label Zürich");
    tracing::debug!(app = ?apps[1], "an app as Debug");
    let inputs = within(helper.inputs()).await.expect("the inputs");
    assert_eq!(inputs[0].label, "qx7inputlabel");
    tracing::debug!(?inputs, "the inputs of the helper as Debug");
    for (kind, bytes) in [(AppImage::Banner, &banner), (AppImage::Icon, &icon)] {
        let image = within(helper.image(PACKAGE, None, kind))
            .await
            .expect("an image");
        assert_eq!(image.bytes, bytes);
        tracing::debug!(?image, "an image as Debug");
    }
    within(helper.watch(true, true)).await.expect("watched");
    let session = loop {
        let event = within(events.recv()).await.expect("an event");
        tracing::debug!(?event, "an event as Debug");
        if let Event::Media(session) = event {
            break session;
        }
    };
    assert_eq!(session.title.as_deref(), Some("qx7title Zürich"));
    let artwork = session.artwork.expect("artwork");
    let image = within(helper.artwork(session.id, artwork.hash))
        .await
        .expect("an image");
    assert_eq!(image.bytes, cover);
    tracing::debug!(?image, "the artwork as Debug");
    // Its end, with an error text.
    adb.set_helper_fault(Some(HelperFault::ExitAfterLines {
        lines: 1,
        exit_code: 137,
        error_text: "qx7errortext\n".to_owned(),
    }));
    let reason = within(helper.closed()).await;
    let text = reason.error_text().expect("an error text");
    assert_eq!(text.as_bytes(), b"qx7errortext\n");
    tracing::debug!(?reason, %reason, "the end of the helper as Debug");
    client.close().await;
    let violations = adb.record().violations;
    assert!(violations.is_empty(), "{violations:?}");

    let log = captured.text();
    // What D17 logs is there, so the test cannot pass with an empty log.
    for needle in [
        "query=\"foreground\"",
        "query=\"media\"",
        "query=\"inputs\"",
        "query=\"apps\"",
        "query=\"input-labels\"",
        "package=\"com.example.1\"",
        "asked the TV to show an input method=Passthrough",
        "asked the TV to show an input method=TvApp(Philips)",
        "asked the TV to open an app",
        "the helper runs",
        "a line to the helper",
        "exit_code: Some(137)",
        // A `Debug` value tells that there is a text, by its length.
        "15 characters",
        &artwork.hash.to_string(),
    ] {
        assert!(log.contains(needle), "{needle:?} is not in the log:\n{log}");
    }

    let mut private = Vec::new();
    for (what, bytes) in [
        ("the banner", &banner),
        ("the icon", &icon),
        ("the artwork", &cover),
    ] {
        private.extend(forms(what, bytes));
    }
    // The markers stand for the texts; and the texts beside them, as a line holds them too.
    for text in [
        "Zürich",
        "Z%C3%BCrich",
        "Küche",
        "K%C3%BCche",
        "映画",
        "Zoë",
        "qx7",
    ] {
        private.push(("a text of the TV".to_owned(), text.to_owned()));
    }
    for (what, needle) in &private {
        assert!(
            !log.contains(needle.as_str()),
            "{what} ({needle}) is in the log:\n{log}"
        );
    }
}

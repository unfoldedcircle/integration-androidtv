//! The commands of the tool.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::time::Duration;

use androidtv_remote::keycode::{Direction, KeyCode};
use androidtv_remote::pairing::Pairing;
use androidtv_remote::session::{Features, Options, Session, SessionInfo, State, codec_name};
use androidtv_remote::tls::{self, TlsInfo};
use androidtv_remote::{DeviceCertificate, Identity, MDNS_SERVICE_TYPE, PAIRING_PORT, REMOTE_PORT};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

use crate::{Error, IdentityFiles, files};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `--long` holds a key, in milliseconds: the default long-press duration of the
/// driver.
pub(crate) const LONG_PRESS_MS: u64 = 800;
/// How long to wait for a TV to react to an identity it does not know.
const REJECTION_WAIT: Duration = Duration::from_secs(3);
/// How often a mistyped pairing code may be entered again.
const CODE_ATTEMPTS: usize = 3;

/// Shortens a MAC address so a report does not identify the device.
fn masked(mac: &str) -> String {
    match mac.char_indices().nth(8) {
        Some((cut, _)) if mac.is_ascii() => format!("{}:xx:xx:xx", &mac[..cut]),
        _ => "(not a MAC address)".to_owned(),
    }
}

fn print_tls(port: u16, info: &TlsInfo) {
    println!("port {port}: TLS handshake ok");
    println!("  protocol        {}", info.protocol);
    println!("  cipher suite    {}", info.cipher_suite);
    match DeviceCertificate::parse(&info.certificate) {
        Ok(cert) => {
            println!("  device name     {}", cert.name);
            println!("  MAC             {}", masked(&cert.mac));
            println!("  key             RSA {} bits", cert.public_key.bits());
            println!("  cert signature  {}", cert.signature_algorithm);
        }
        Err(e) => println!("  certificate     NOT USABLE: {e}"),
    }
}

fn print_state(state: &State) {
    let volume = state.volume.as_ref().map_or_else(
        || "unknown".to_owned(),
        |v| match (v.level, v.max) {
            (Some(level), Some(max)) => format!(
                "{level}/{max}{}",
                if v.muted == Some(true) { " muted" } else { "" }
            ),
            _ => format!("no level ({} control)", v.control),
        },
    );
    let app = if state.current_app.is_empty() {
        "unknown"
    } else {
        &state.current_app
    };
    println!(
        "  state: power {}, app {app}, volume {volume}",
        if state.is_on { "on" } else { "off" }
    );
}

pub(crate) async fn discover(seconds: u64) -> Result<(), Error> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    let events = daemon.browse(MDNS_SERVICE_TYPE)?;
    println!("searching for {MDNS_SERVICE_TYPE} for {seconds} s …");

    let mut found = 0;
    let search = async {
        while let Ok(event) = events.recv_async().await {
            if let mdns_sd::ServiceEvent::ServiceResolved(service) = event {
                found += 1;
                let name = service
                    .fullname
                    .strip_suffix(&format!(".{MDNS_SERVICE_TYPE}"))
                    .unwrap_or(&service.fullname);
                let mut addresses: Vec<String> = service
                    .addresses
                    .iter()
                    .map(|a| a.to_ip_addr().to_string())
                    .collect();
                addresses.sort();
                println!("  {name}  port {}  {}", service.port, addresses.join(" "));
            }
        }
    };
    // The search has no end of its own; the time limit is the normal way out.
    let _ = tokio::time::timeout(Duration::from_secs(seconds), search).await;
    if let Ok(stopped) = daemon.shutdown() {
        let _ = stopped.recv_async().await;
    }
    println!("{found} found");
    Ok(())
}

pub(crate) async fn tls(host: &str) -> Result<(), Error> {
    println!(
        "atv-probe {} — TLS report for {host}",
        env!("CARGO_PKG_VERSION")
    );
    println!("generating a temporary identity …");
    let identity = tokio::task::spawn_blocking(|| Identity::generate("atv-probe"))
        .await
        .map_err(|e| Error::Input(format!("key generation was interrupted: {e}")))??
        .identity;

    // The pairing service accepts every client certificate.
    let pairing = tls::connect(host, PAIRING_PORT, &identity, CONNECT_TIMEOUT).await;
    match &pairing {
        Ok(connection) => print_tls(PAIRING_PORT, &connection.info),
        Err(e) => println!("port {PAIRING_PORT}: FAILED: {e}\n  detail: {e:?}"),
    }
    drop(pairing);

    // The remote service only accepts a paired identity. How a TV refuses an unknown one is what
    // the driver has to recognise as "pairing required".
    match tls::connect(host, REMOTE_PORT, &identity, CONNECT_TIMEOUT).await {
        Ok(connection) => {
            print_tls(REMOTE_PORT, &connection.info);
            let mut stream = connection.stream;
            let mut buf = [0u8; 1024];
            let read = tokio::time::timeout(REJECTION_WAIT, stream.read(&mut buf)).await;
            let reaction = match read {
                Ok(read) => reaction(read),
                Err(_) => format!("no reaction within {REJECTION_WAIT:?}"),
            };
            println!("  unknown identity: {reaction}");
        }
        Err(e) => {
            println!("port {REMOTE_PORT}: handshake with an unknown identity: {e}\n  detail: {e:?}")
        }
    }
    Ok(())
}

pub(crate) async fn pair(host: &str, name: &str, identity: &IdentityFiles) -> Result<(), Error> {
    let (id, is_new) = files::load_or_generate(identity, name).await?;
    if is_new {
        println!(
            "new identity stored in {} and {}",
            identity.cert.display(),
            identity.key.display()
        );
    } else {
        println!("using the identity in {}", identity.cert.display());
    }

    let mut pairing = Pairing::start(host, PAIRING_PORT, &id, name, CONNECT_TIMEOUT).await?;
    print_tls(PAIRING_PORT, pairing.tls());

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    for attempt in 1..=CODE_ATTEMPTS {
        println!("enter the code shown on the TV:");
        let line = lines
            .next_line()
            .await
            .map_err(|e| Error::Input(format!("cannot read the code: {e}")))?;
        let code = line.ok_or_else(|| Error::Input("no code entered".to_owned()))?;
        let code = code.trim();
        match pairing.check_code(code) {
            Ok(()) => {
                let device = pairing.finish(code).await?;
                println!("paired with {} ({})", device.name, masked(&device.mac));
                return Ok(());
            }
            Err(e) if attempt < CODE_ATTEMPTS => println!("{e}"),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Opens the remote session with `options`, ready `settle` after the TV's "remote start".
async fn open(
    host: &str,
    identity: &IdentityFiles,
    options: Options,
    settle: Duration,
) -> Result<Session, Error> {
    let id = files::load(identity)?;
    let options = Options { settle, ..options };
    Ok(Session::connect(host, REMOTE_PORT, &id, options).await?)
}

/// Prints what the TV told about itself and what was negotiated.
pub(crate) fn print_session(info: &SessionInfo) {
    print_tls(REMOTE_PORT, &info.tls);
    println!("  manufacturer    {}", info.device.manufacturer);
    println!("  model           {}", info.device.model);
    println!("  remote service  {}", info.device.software_version);
    println!(
        "  supported       {:?} ({:#x})",
        info.supported,
        info.supported.bits()
    );
    println!("  active          {:?}", info.active);
    let offered = |feature| {
        if info.supported.contains(feature) {
            "offered"
        } else {
            "not offered"
        }
    };
    println!("  voice           {}", offered(Features::VOICE));
    println!("  push-to-talk    {}", offered(Features::PTT_ASSISTANT));
    let codecs: Vec<String> = info.voice_codecs.iter().map(|&c| codec_name(c)).collect();
    println!(
        "  voice codecs    {}",
        if codecs.is_empty() {
            "none listed besides PCM".to_owned()
        } else {
            codecs.join(", ")
        }
    );
}

pub(crate) async fn connect(
    host: &str,
    watch: u64,
    voice: bool,
    ptt: bool,
    ime: bool,
    settle: Duration,
    identity: &IdentityFiles,
) -> Result<(), Error> {
    println!(
        "atv-probe {} — session report for {host}",
        env!("CARGO_PKG_VERSION")
    );
    let options = Options {
        ime,
        voice,
        ptt,
        timeout: CONNECT_TIMEOUT,
        ..Options::default()
    };
    let session = open(host, identity, options, settle).await?;
    print_session(session.info());

    let mut state = session.state();
    print_state(&state.borrow_and_update());
    println!("watching for {watch} s; use the TV's own remote to change app, volume or power …");

    let deadline = tokio::time::sleep(Duration::from_secs(watch));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            () = &mut deadline => {
                println!("still connected after {watch} s");
                session.close().await;
                return Ok(());
            }
            changed = state.changed() => {
                if changed.is_err() {
                    return Err(session.closed().await.into());
                }
                print_state(&state.borrow_and_update());
            }
        }
    }
}

pub(crate) async fn key(
    host: &str,
    key: &str,
    hold: Option<Duration>,
    settle: Duration,
    identity: &IdentityFiles,
) -> Result<(), Error> {
    let code: KeyCode = key.parse()?;
    let session = open(host, identity, Options::default(), settle).await?;
    let pressed = press(&session, code, hold).await?;
    let name = code.name().unwrap_or("unnamed key code");
    match pressed {
        Pressed::Short => println!("sent {name} ({}) as a short press", code.value()),
        Pressed::Held { start, end } => {
            println!("sent {name} ({}) as a long press", code.value());
            println!("  START_LONG sent at {:>6} ms", start.as_millis());
            println!("  END_LONG   sent at {:>6} ms", end.as_millis());
            println!("  held for          {:>6} ms", (end - start).as_millis());
        }
    }
    // Closed rather than dropped, which would reset the connection.
    session.close().await;
    Ok(())
}

/// How a key was sent, with the times since [`press`] began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pressed {
    /// One short press.
    Short,
    /// A native long press: when its start and its end were handed to the session.
    Held { start: Duration, end: Duration },
}

/// Sends `code` on `session`: a short press without `hold`, else the start of a long press, the
/// wait of `hold` and its end.
pub(crate) async fn press(
    session: &Session,
    code: KeyCode,
    hold: Option<Duration>,
) -> Result<Pressed, Error> {
    let Some(hold) = hold else {
        session.key(code, Direction::Short).await?;
        return Ok(Pressed::Short);
    };
    let began = tokio::time::Instant::now();
    session.key(code, Direction::StartLong).await?;
    let start = began.elapsed();
    tokio::time::sleep(hold).await;
    session.key(code, Direction::EndLong).await?;
    let end = began.elapsed();
    Ok(Pressed::Held { start, end })
}

pub(crate) async fn volume(
    host: &str,
    plan: &crate::volume::Plan,
    settle: Duration,
    identity: &IdentityFiles,
) -> Result<(), Error> {
    plan.check()?;
    println!(
        "atv-probe {} — volume report for {host}",
        env!("CARGO_PKG_VERSION")
    );
    let options = Options {
        timeout: CONNECT_TIMEOUT,
        ..Options::default()
    };
    let session = open(host, identity, options, settle).await?;
    print_session(session.info());
    let result = crate::volume::run(&session, plan, std::io::stdout()).await;
    session.close().await;
    result
}

pub(crate) async fn keys(
    host: &str,
    mode: crate::keys::ImeMode,
    settle: Duration,
    identity: &IdentityFiles,
) -> Result<(), Error> {
    println!("atv-probe {} — keys for {host}", env!("CARGO_PKG_VERSION"));
    let options = Options {
        timeout: CONNECT_TIMEOUT,
        ..Options::default()
    };
    let session = open(host, identity, options, settle).await?;
    print_session(session.info());
    println!("{}", crate::keys::LEGEND);
    println!("{}", mode.line());
    let result = match crate::keys::Terminal::start() {
        Ok((terminal, input)) => {
            let result = crate::keys::run(&session, input, &mut std::io::stdout(), mode).await;
            // Restores the terminal before anything else is printed.
            drop(terminal);
            result
        }
        Err(error) => Err(error),
    };
    session.close().await;
    result
}

pub(crate) async fn text(
    host: &str,
    plan: &crate::text::Plan,
    settle: Duration,
    identity: &IdentityFiles,
) -> Result<(), Error> {
    println!(
        "atv-probe {} — text input for {host}",
        env!("CARGO_PKG_VERSION")
    );
    let options = Options {
        timeout: CONNECT_TIMEOUT,
        ..Options::default()
    };
    let session = open(host, identity, options, settle).await?;
    print_session(session.info());
    if !session.info().active.contains(Features::IME) {
        session.close().await;
        return Err(Error::Input(
            "the TV did not grant text input (IME) for this connection".to_owned(),
        ));
    }
    println!("waiting up to {} s for a text field …", plan.wait.as_secs());
    let result = crate::text::run(&session, plan, std::io::stdout()).await;
    session.close().await;
    result
}

pub(crate) async fn app(
    host: &str,
    plan: &crate::app::Plan,
    settle: Duration,
    identity: &IdentityFiles,
) -> Result<(), Error> {
    println!(
        "atv-probe {} — app launch on {host}",
        env!("CARGO_PKG_VERSION")
    );
    let session = open(host, identity, Options::default(), settle).await?;
    print_session(session.info());
    let result = crate::app::run(&session, plan, std::io::stdout()).await;
    session.close().await;
    result
}

#[cfg(test)]
mod tests {
    use androidtv_remote::Identity;
    use fake_tv::{KeyPress, SimulatedTv, TvConfig};

    use super::*;

    async fn session(tv: &SimulatedTv) -> Session {
        let identity = Identity::generate("atv-probe-test")
            .expect("an identity")
            .identity;
        let options = Options {
            timeout: Duration::from_secs(5),
            ..Options::default()
        };
        Session::connect(tv.address(), tv.remote_port(), &identity, options)
            .await
            .expect("connects")
    }

    /// Waits until the TV has received `count` keys and returns them with the time each
    /// arrived, measured from `since`.
    async fn arrivals(
        tv: &SimulatedTv,
        count: usize,
        since: tokio::time::Instant,
    ) -> Vec<(KeyPress, Duration)> {
        let mut seen = Vec::new();
        while seen.len() < count {
            let have = seen.len();
            let record = tokio::time::timeout(
                Duration::from_secs(5),
                tv.wait_for(|record| record.keys.len() > have),
            )
            .await
            .expect("the TV receives the key");
            let at = since.elapsed();
            seen.extend(record.keys[have..].iter().map(|key| (*key, at)));
        }
        seen
    }

    #[tokio::test]
    async fn a_hold_is_the_start_and_the_end_of_a_long_press_the_hold_apart() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let session = session(&tv).await;
        let code: KeyCode = "VOLUME_DOWN".parse().expect("a key");
        let hold = Duration::from_millis(400);
        let since = tokio::time::Instant::now();
        let (pressed, keys) =
            tokio::join!(press(&session, code, Some(hold)), arrivals(&tv, 2, since));
        let Ok(Pressed::Held { start, end }) = pressed else {
            panic!("held: {pressed:?}");
        };
        assert!(end - start >= hold, "{start:?} {end:?}");
        let [(first, started), (second, ended)] = keys[..] else {
            panic!("two keys: {keys:?}");
        };
        let code = code.value();
        assert_eq!(
            first,
            KeyPress {
                key_code: code,
                direction: Direction::StartLong as i32
            }
        );
        assert_eq!(
            second,
            KeyPress {
                key_code: code,
                direction: Direction::EndLong as i32
            }
        );
        let apart = ended - started;
        assert!(
            apart >= hold - Duration::from_millis(50) && apart < hold + Duration::from_millis(500),
            "the TV saw them {apart:?} apart"
        );
    }

    #[tokio::test]
    async fn without_a_hold_the_key_is_one_short_press() {
        let tv = SimulatedTv::start(TvConfig::default()).await;
        let session = session(&tv).await;
        let code: KeyCode = "HOME".parse().expect("a key");
        let since = tokio::time::Instant::now();
        let (pressed, keys) = tokio::join!(press(&session, code, None), arrivals(&tv, 1, since));
        assert_eq!(pressed.expect("sent"), Pressed::Short);
        assert_eq!(
            keys[0].0,
            KeyPress {
                key_code: 3,
                direction: Direction::Short as i32
            }
        );
    }

    #[test]
    fn a_mac_address_keeps_its_vendor_part_only() {
        assert_eq!(masked("AA:BB:CC:DD:EE:FF"), "AA:BB:CC:xx:xx:xx");
    }

    #[test]
    fn anything_else_is_not_printed() {
        assert_eq!(masked("short"), "(not a MAC address)");
        assert_eq!(masked("ÄÄ:BB:CC:DD:EE:FF"), "(not a MAC address)");
    }
}

/// How the remote service reacted to an identity it does not know: the first read after the
/// handshake. A TLS alert is printed by name; it is what the driver takes as "pairing needed".
fn reaction(read: std::io::Result<usize>) -> String {
    match read {
        Err(e) => match androidtv_remote::Error::from_io(e) {
            androidtv_remote::Error::Unauthorized(alert) => {
                format!("TLS alert {alert:?}: the TV rejects the identity")
            }
            other => format!("{other}\n    detail: {other:?}"),
        },
        Ok(0) => "the TV closed the connection without a TLS alert".to_owned(),
        Ok(_) => "the TV sent a message although the identity is not paired".to_owned(),
    }
}

pub(crate) async fn voice(
    host: &str,
    file: &std::path::Path,
    plan: &crate::voice::Plan,
    settle: Duration,
    identity: &IdentityFiles,
) -> Result<(), Error> {
    plan.check()?;
    let bytes = tokio::fs::read(file).await.map_err(|source| Error::File {
        path: file.to_owned(),
        source,
    })?;
    let audio = crate::wav::prepare(&bytes, plan.sample_rate()).map_err(|why| {
        Error::Input(format!(
            "{}: {why}\n{}",
            file.display(),
            crate::wav::CONVERT_HINT
        ))
    })?;
    println!(
        "atv-probe {} — voice report for {host}",
        env!("CARGO_PKG_VERSION")
    );
    let session = open(host, identity, plan.options(CONNECT_TIMEOUT), settle).await?;
    print_session(session.info());
    println!("file: {}", audio.note);
    println!("voice: {}", plan.describe());
    let result = crate::voice::voice(&session, &audio.bytes, plan).await;
    session.close().await;
    result
}

#[cfg(test)]
mod reaction_tests {
    use super::reaction;
    use rustls::AlertDescription;

    #[test]
    fn an_alert_is_printed_by_name() {
        let alert = std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            rustls::Error::AlertReceived(AlertDescription::CertificateUnknown),
        );
        let text = reaction(Err(alert));
        assert!(text.contains("CertificateUnknown"), "{text}");
        assert!(text.contains("rejects the identity"), "{text}");
    }

    #[test]
    fn a_close_without_an_alert_says_so() {
        assert_eq!(
            reaction(Ok(0)),
            "the TV closed the connection without a TLS alert"
        );
    }
}

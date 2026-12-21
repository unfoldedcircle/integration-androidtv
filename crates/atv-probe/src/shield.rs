//! The `shield` commands: the NVIDIA SHIELD's own remote service through the crate
//! `shield-remote` (design D13 of the change `shield-protocol`).
//!
//! They exist to check the service on SHIELDs before the driver uses it: what a SHIELD offers,
//! the pairing, the app list, app launch and the reports of installed, updated and removed apps.
//! The identity the SHIELD issues, the client identifier and the fingerprint of the SHIELD's
//! certificate are stored in private files in the directory of `--dir`, by default the current
//! directory, next to the Android TV Remote identity. Nothing secret is printed: no key, no
//! certificate, no client identifier and no pairing code.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Subcommand};
use shield_remote::discovery::{MDNS_SERVICE_TYPE, parse_txt};
use shield_remote::{
    Access, AppList, Client, ConnectionInfo, Error as ShieldError, ErrorKind, Event, Fingerprint,
    HostInfo, Options, PORT, PairingFailure, Services, TlsInfo,
};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader};
use tokio::sync::broadcast;
use tokio::time::Instant;

use crate::{Error, files};

/// The name the SHIELD shows while pairing, unless `pair --name` gives another.
const CLIENT_NAME: &str = "atv-probe";
/// How often a code may be asked for in one `pair`.
const CODE_ATTEMPTS: usize = 3;
/// The longest `watch`, in seconds: a day.
const MAX_WATCH: u64 = 86_400;

/// The identity files of the SHIELD, in the directory of `--dir`.
const KEY_FILE: &str = "atv-probe-shield-key.pem";
const CERT_FILE: &str = "atv-probe-shield-cert.pem";
const CLIENT_ID_FILE: &str = "atv-probe-shield-client-id.txt";
const FINGERPRINT_FILE: &str = "atv-probe-shield-fingerprint.txt";

/// Writes a line of the report. A report that cannot be written has no one to tell.
macro_rules! say {
    ($out:expr, $($arg:tt)*) => {
        let _ = writeln!($out, $($arg)*);
    };
}

/// The commands for the NVIDIA SHIELD's own remote service.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Search the local network for SHIELDs: name, address, device identifier and the services
    /// they announce.
    Discover {
        /// How long to search, in seconds.
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Report TLS, the fingerprint of the SHIELD's certificate, the access level, the offered
    /// services and the host information. Pairs nothing; uses the stored identity if there is
    /// one.
    Info {
        /// Address or host name of the SHIELD.
        host: String,
        #[command(flatten)]
        files: Files,
    },
    /// Pair with a SHIELD: it shows a code on the TV that has to be entered. Stores the identity
    /// the SHIELD issues, the client identifier and the fingerprint of the SHIELD's certificate.
    Pair {
        /// Address or host name of the SHIELD.
        host: String,
        /// Name the SHIELD shows for this client while pairing.
        #[arg(long, default_value = CLIENT_NAME)]
        name: String,
        #[command(flatten)]
        files: Files,
    },
    /// List the installed apps of a paired SHIELD: package, name, category, TV app, enabled and
    /// banner address.
    Apps {
        /// Address or host name of the SHIELD.
        host: String,
        /// Then download each app's banner image into this directory (created if missing), named
        /// after the package with .png, .jpg, .webp or .bin; an existing file is replaced.
        #[arg(long, value_name = "DIR")]
        banners: Option<PathBuf>,
        #[command(flatten)]
        files: Files,
    },
    /// Launch an app on a paired SHIELD by its package and print the result and the time it
    /// took.
    Launch {
        /// Address or host name of the SHIELD.
        host: String,
        /// The app's package, for example com.netflix.ninja.
        package: String,
        #[command(flatten)]
        files: Files,
    },
    /// Stay connected to a paired SHIELD and print every report of an installed, updated or
    /// removed app, and the round-trip times.
    Watch {
        /// Address or host name of the SHIELD.
        host: String,
        /// How long to stay connected, in seconds (1 to 86400).
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=MAX_WATCH))]
        seconds: u64,
        #[command(flatten)]
        files: Files,
    },
    /// Ask a paired SHIELD to forget this client, then delete the stored identity and
    /// fingerprint. The client identifier stays.
    Unpair {
        /// Address or host name of the SHIELD.
        host: String,
        #[command(flatten)]
        files: Files,
    },
}

/// Where the SHIELD identity is stored.
#[derive(Debug, Clone, Args)]
pub(crate) struct Files {
    /// Directory of the SHIELD identity files (atv-probe-shield-*): the key and certificate the
    /// SHIELD issued, the client identifier and the SHIELD's fingerprint.
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub(crate) dir: PathBuf,
}

impl Files {
    /// The private key the SHIELD issued (PEM). Secret.
    pub(crate) fn key(&self) -> PathBuf {
        self.dir.join(KEY_FILE)
    }

    /// The certificate the SHIELD issued (PEM).
    pub(crate) fn cert(&self) -> PathBuf {
        self.dir.join(CERT_FILE)
    }

    /// The client identifier the SHIELD keeps the certificate under.
    pub(crate) fn client_id(&self) -> PathBuf {
        self.dir.join(CLIENT_ID_FILE)
    }

    /// The fingerprint of the SHIELD's certificate at pairing.
    pub(crate) fn fingerprint(&self) -> PathBuf {
        self.dir.join(FINGERPRINT_FILE)
    }
}

/// Where the SHIELD's service listens.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Target<'a> {
    pub(crate) host: &'a str,
    pub(crate) port: u16,
}

/// Runs a `shield` command with the terminal as input and output.
pub(crate) async fn run(command: Command) -> Result<(), Error> {
    let target = |host| Target { host, port: PORT };
    let mut out = std::io::stdout();
    match command {
        Command::Discover { seconds } => discover(seconds, &mut out).await,
        Command::Info { host, files } => info(target(&host), &files, &mut out).await,
        Command::Pair { host, name, files } => {
            let input = BufReader::new(tokio::io::stdin());
            pair(target(&host), &name, &files, input, &mut out).await
        }
        Command::Apps {
            host,
            banners,
            files,
        } => apps(target(&host), banners.as_deref(), &files, &mut out).await,
        Command::Launch {
            host,
            package,
            files,
        } => launch(target(&host), &package, &files, &mut out).await,
        Command::Watch {
            host,
            seconds,
            files,
        } => {
            let watch = Duration::from_secs(seconds);
            self::watch(target(&host), watch, &files, &mut out).await
        }
        Command::Unpair { host, files } => unpair(target(&host), &files, &mut out).await,
    }
}

/// The command line that pairs with `host`, with the `--dir` of `files` unless it is the default.
fn pair_hint(host: &str, files: &Files) -> String {
    if files.dir == std::path::Path::new(".") {
        format!("atv-probe shield pair {host}")
    } else {
        format!("atv-probe shield pair {host} --dir {}", files.dir.display())
    }
}

/// The error of a command, in one line: what happened and what to do, with its kind.
fn failed(target: Target<'_>, files: &Files, error: &ShieldError) -> Error {
    let kind = error.kind();
    let message = match kind {
        ErrorKind::ConnectionFailed => format!(
            "cannot reach the SHIELD's remote service at {} port {}: {error}",
            target.host, target.port
        ),
        ErrorKind::NotPaired => format!(
            "the SHIELD does not know the stored identity: it was reset, unpaired, or paired again \
             under the same client identifier; pair again: {}",
            pair_hint(target.host, files)
        ),
        ErrorKind::Protocol => format!("the SHIELD broke the protocol: {error}"),
        ErrorKind::RefusedLocally => match error {
            ShieldError::NotAuthorized => format!(
                "{error}: {}; nothing was sent",
                pair_hint(target.host, files)
            ),
            _ => format!("{error}; nothing was sent"),
        },
        // Lost, no answer, pairing failed: the error says it.
        _ => format!("{error}"),
    };
    Error::Shield(format!("{message} (kind {kind:?})"))
}

/// The first line of a report.
fn header(out: &mut impl Write, what: &str, host: &str) {
    say!(
        out,
        "atv-probe {} — {what} for {host}",
        env!("CARGO_PKG_VERSION")
    );
}

/// What TLS negotiated, with the fingerprint compared with the one stored at pairing.
fn print_tls(out: &mut impl Write, port: u16, tls: &TlsInfo, stored: Option<Fingerprint>) {
    say!(out, "port {port}: TLS handshake ok");
    say!(out, "  protocol        {}", tls.protocol);
    say!(out, "  cipher suite    {}", tls.cipher_suite);
    say!(out, "  fingerprint     {}", tls.fingerprint);
    let at_pairing = match stored {
        None => "not stored".to_owned(),
        Some(stored) if stored == tls.fingerprint => "the same".to_owned(),
        Some(stored) => format!("DIFFERENT: {stored}"),
    };
    say!(out, "  at pairing      {at_pairing}");
    say!(
        out,
        "  client cert     {}",
        if tls.client_certificate {
            "the stored identity"
        } else {
            "none sent"
        }
    );
    warn_fingerprint(out, stored, tls.fingerprint);
}

/// Warns when the SHIELD's certificate is not the one stored at pairing.
fn warn_fingerprint(out: &mut impl Write, stored: Option<Fingerprint>, now: Fingerprint) {
    if let Some(stored) = stored
        && stored != now
    {
        say!(
            out,
            "WARNING: the SHIELD's certificate is not the one stored at pairing ({stored}): \
             another device answers at this address, or the SHIELD was reset"
        );
    }
}

/// The SHIELD's answer to the greeting.
fn print_access(out: &mut impl Write, access: &Access) {
    say!(out, "access level      {}", access.level);
    say!(out, "  device name     {:?}", access.device_name);
    say!(
        out,
        "  services        {} ({})",
        access.services,
        access.services.bits()
    );
    say!(
        out,
        "  media (32)      {}",
        offered(access.services, Services::MEDIA)
    );
    say!(
        out,
        "  apps (8192)     {}",
        offered(access.services, Services::APPS)
    );
}

fn offered(services: Services, service: Services) -> &'static str {
    if services.contains(service) {
        "offered"
    } else {
        "not offered"
    }
}

fn print_host(out: &mut impl Write, host: &HostInfo) {
    say!(out, "host information");
    say!(out, "  device name     {:?}", host.device_name);
    say!(out, "  address         {}", host.address);
    say!(out, "  port            {}", host.port);
    say!(out, "  device id       {}", host.device_id);
    say!(out, "  ABIs            {}", host.abis.join(", "));
}

/// Connects without an identity.
async fn connect_unpaired(target: Target<'_>, name: &str, files: &Files) -> Result<Client, Error> {
    Client::connect(target.host, target.port, Options::new(name))
        .await
        .map_err(|e| failed(target, files, &e))
}

/// Connects with the stored identity, prints the connection in one line and warns when the
/// SHIELD's certificate is not the one stored at pairing.
async fn connect_paired(
    target: Target<'_>,
    files: &Files,
    out: &mut impl Write,
) -> Result<Client, Error> {
    let Some(identity) = files::load_shield(files)? else {
        return Err(Error::Shield(format!(
            "no SHIELD identity in {}; pair first: {}",
            files.dir.display(),
            pair_hint(target.host, files)
        )));
    };
    let stored = files::stored_fingerprint(files)?;
    let options = Options::new(CLIENT_NAME).with_identity(identity);
    let client = Client::connect(target.host, target.port, options)
        .await
        .map_err(|e| failed(target, files, &e))?;
    let ConnectionInfo { access, tls } = client.info();
    say!(
        out,
        "connected with the stored identity: {}, access level {}, SHIELD {:?}",
        tls.protocol,
        access.level,
        access.device_name
    );
    warn_fingerprint(out, stored, tls.fingerprint);
    Ok(client)
}

/// `shield discover`.
pub(crate) async fn discover(seconds: u64, out: &mut impl Write) -> Result<(), Error> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    let events = daemon.browse(MDNS_SERVICE_TYPE)?;
    say!(out, "searching for {MDNS_SERVICE_TYPE} for {seconds} s …");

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
                let txt = parse_txt(
                    service
                        .txt_properties
                        .iter()
                        .map(|property| (property.key(), property.val_str())),
                );
                say!(
                    out,
                    "  {name}  port {}  {}",
                    service.port,
                    addresses.join(" ")
                );
                say!(
                    out,
                    "    device id     {}",
                    txt.device_id.as_deref().unwrap_or("not announced")
                );
                let services = txt.services.map_or_else(
                    || "not announced".to_owned(),
                    |services| format!("{services} ({})", services.bits()),
                );
                say!(out, "    services      {services}");
            }
        }
    };
    // The search has no end of its own; the time limit is the normal way out.
    let _ = tokio::time::timeout(Duration::from_secs(seconds), search).await;
    if let Ok(stopped) = daemon.shutdown() {
        let _ = stopped.recv_async().await;
    }
    say!(out, "{found} found");
    Ok(())
}

/// `shield info`.
pub(crate) async fn info(
    target: Target<'_>,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "SHIELD report", target.host);
    let stored = files::stored_fingerprint(files)?;
    let client = match files::load_shield(files)? {
        Some(identity) => {
            say!(out, "identity: stored in {}", files.dir.display());
            let options = Options::new(CLIENT_NAME).with_identity(identity);
            match Client::connect(target.host, target.port, options).await {
                Ok(client) => client,
                Err(e) if e.kind() == ErrorKind::NotPaired => {
                    say!(
                        out,
                        "the SHIELD does not know the stored identity; connecting without it \
                         (pair again: {})",
                        pair_hint(target.host, files)
                    );
                    connect_unpaired(target, CLIENT_NAME, files).await?
                }
                Err(e) => return Err(failed(target, files, &e)),
            }
        }
        None => {
            say!(
                out,
                "identity: none stored in {}; connecting without one",
                files.dir.display()
            );
            connect_unpaired(target, CLIENT_NAME, files).await?
        }
    };
    let ConnectionInfo { access, tls } = client.info();
    print_tls(out, target.port, tls, stored);
    print_access(out, access);
    match client.host_info().await {
        Ok(host) => print_host(out, &host),
        Err(e) if matches!(e.kind(), ErrorKind::NoAnswer | ErrorKind::RefusedLocally) => {
            say!(out, "host information: {e}");
        }
        Err(e) => return Err(failed(target, files, &e)),
    }
    client.close().await;
    Ok(())
}

/// Whether `code` can be a pairing code: six digits.
fn is_code(code: &str) -> bool {
    code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())
}

/// Waits until the code on the TV ends without a result: it expired, or another client asked
/// for one. Waits forever once the connection has ended; the next request reports that.
async fn code_ended(events: &mut broadcast::Receiver<Event>) -> PairingFailure {
    loop {
        match events.recv().await {
            Ok(Event::PairingEnded(failure)) => return failure,
            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
        }
    }
}

/// What came of waiting for the user's code.
enum Typed {
    Code(String),
    Ended(PairingFailure),
}

/// Reads lines until one is a six-digit code, or the code on the TV ends.
async fn read_code(
    lines: &mut tokio::io::Lines<impl AsyncBufRead + Unpin>,
    events: &mut broadcast::Receiver<Event>,
    out: &mut impl Write,
) -> Result<Typed, Error> {
    loop {
        say!(out, "enter the code shown on the TV:");
        let line = tokio::select! {
            line = lines.next_line() => line
                .map_err(|e| Error::Input(format!("cannot read the code: {e}")))?
                .ok_or_else(|| Error::Input("no code entered".to_owned()))?,
            failure = code_ended(events) => return Ok(Typed::Ended(failure)),
        };
        let code = line.trim();
        if is_code(code) {
            return Ok(Typed::Code(code.to_owned()));
        }
        say!(out, "a code is six digits");
    }
}

/// `shield pair`, with the code read from `input`.
pub(crate) async fn pair(
    target: Target<'_>,
    name: &str,
    files: &Files,
    input: impl AsyncBufRead + Unpin,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "SHIELD pairing", target.host);
    let (client_id, new) = files::shield_client_id(files)?;
    let id_file = files.client_id();
    if new {
        say!(out, "new client identifier stored in {}", id_file.display());
    } else {
        say!(out, "using the client identifier in {}", id_file.display());
    }
    if files.key().exists() {
        say!(
            out,
            "an identity is stored in {}; a successful pairing replaces it",
            files.dir.display()
        );
    }
    let stored = files::stored_fingerprint(files)?;
    let client = connect_unpaired(target, name, files).await?;
    let ConnectionInfo { access, tls } = client.info();
    print_tls(out, target.port, tls, stored);
    print_access(out, access);
    let fingerprint = tls.fingerprint;

    let mut events = client.events();
    let mut lines = input.lines();
    for attempt in 1..=CODE_ATTEMPTS {
        let last = attempt == CODE_ATTEMPTS;
        client
            .request_code()
            .await
            .map_err(|e| failed(target, files, &e))?;
        let code = match read_code(&mut lines, &mut events, out).await? {
            Typed::Code(code) => code,
            Typed::Ended(failure) if !last => {
                say!(out, "{failure}; asking for a new code");
                continue;
            }
            Typed::Ended(failure) => {
                return Err(failed(target, files, &ShieldError::Pairing(failure)));
            }
        };
        match client.send_code(&code, &client_id).await {
            Ok(identity) => {
                files::store_shield(files, &identity, fingerprint)?;
                say!(
                    out,
                    "paired: the identity is stored in {} and {}, the SHIELD's fingerprint in {}",
                    files.key().display(),
                    files.cert().display(),
                    files.fingerprint().display()
                );
                say!(out, "access level now  {}", client.access().borrow().level);
                client.close().await;
                return Ok(());
            }
            Err(ShieldError::Pairing(failure)) if failure.can_retry() && !last => {
                say!(out, "{failure}; asking for a new code");
            }
            // The code ended while it was typed.
            Err(e @ ShieldError::InvalidRequest(_)) if !last => {
                say!(out, "{e}; asking for a new code");
            }
            Err(e) => return Err(failed(target, files, &e)),
        }
    }
    Err(Error::Shield(format!(
        "not paired after {CODE_ATTEMPTS} codes"
    )))
}

/// The apps as a table, then how many the SHIELD sent and whether it announced the answer.
fn print_apps(out: &mut impl Write, list: &AppList, took: Duration) {
    let yes_no = |flag: bool| if flag { "yes" } else { "no" };
    let rows: Vec<[String; 6]> = list
        .apps
        .iter()
        .map(|app| {
            [
                app.package.clone(),
                app.name.clone(),
                app.category.to_string(),
                yes_no(app.tv_app).to_owned(),
                yes_no(app.enabled).to_owned(),
                app.banner_url.clone(),
            ]
        })
        .collect();
    let titles = ["package", "name", "category", "TV app", "enabled", "banner"];
    let mut widths = titles.map(|title| title.chars().count());
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let line = |cells: [&str; 6]| {
        let mut text = String::from(" ");
        for (cell, width) in cells.iter().zip(widths) {
            text.push(' ');
            text.push_str(cell);
            let pad = width.saturating_sub(cell.chars().count());
            text.push_str(&" ".repeat(pad + 1));
        }
        text.trim_end().to_owned()
    };
    say!(out, "{}", line(titles));
    for row in &rows {
        say!(out, "{}", line(row.each_ref().map(String::as_str)));
    }
    say!(
        out,
        "{} entries received, {} after removing duplicates (at most {}); the answer was {}; \
         {} ms",
        list.received,
        list.apps.len(),
        shield_remote::MAX_APPS,
        if list.announced {
            "announced"
        } else {
            "not announced"
        },
        took.as_millis()
    );
}

/// `shield apps`.
/// `shield apps`, with the banners downloaded into `banners` if given.
pub(crate) async fn apps(
    target: Target<'_>,
    banners: Option<&std::path::Path>,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "SHIELD apps", target.host);
    let client = connect_paired(target, files, out).await?;
    let started = Instant::now();
    let list = client.apps().await;
    let took = started.elapsed();
    let list = match list {
        Ok(list) => list,
        Err(e) => {
            client.close().await;
            return Err(failed(target, files, &e));
        }
    };
    print_apps(out, &list, took);
    // At once: the SHIELD's banner server stops 20 seconds after its last request (design D6).
    if let Some(dir) = banners {
        crate::banners::download(&list.apps, dir, out).await;
    }
    client.close().await;
    Ok(())
}

/// `shield launch`.
pub(crate) async fn launch(
    target: Target<'_>,
    package: &str,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "SHIELD app launch", target.host);
    let client = connect_paired(target, files, out).await?;
    let started = Instant::now();
    let result = client.launch(package).await;
    let took = started.elapsed().as_millis();
    let result = match result {
        Ok(result) => result,
        Err(e) => {
            client.close().await;
            return Err(failed(target, files, &e));
        }
    };
    say!(out, "launch {package}: {result} after {took} ms");
    client.close().await;
    Ok(())
}

/// The round-trip times seen by `watch` (and `adb watch`).
#[derive(Debug, Default)]
pub(crate) struct RoundTrips {
    count: u32,
    min: Option<Duration>,
    max: Duration,
    total: Duration,
}

impl RoundTrips {
    pub(crate) fn add(&mut self, time: Duration) {
        self.count += 1;
        self.min = Some(self.min.map_or(time, |min| min.min(time)));
        self.max = self.max.max(time);
        self.total += time;
    }

    pub(crate) fn summary(&self) -> String {
        match self.min {
            None => "round trips: none".to_owned(),
            Some(min) => format!(
                "round trips: {}, {} to {} ms, {} ms on average",
                self.count,
                min.as_millis(),
                self.max.as_millis(),
                (self.total / self.count).as_millis()
            ),
        }
    }
}

/// An event as a line of `watch`.
fn event_line(event: &Event, trips: &mut RoundTrips) -> String {
    let yes_no = |flag: bool| if flag { "yes" } else { "no" };
    let app = |app: &shield_remote::App| {
        format!(
            "{} {:?} ({}, TV app {}, enabled {}, banner {})",
            app.package,
            app.name,
            app.category,
            yes_no(app.tv_app),
            yes_no(app.enabled),
            app.banner_url
        )
    };
    match event {
        Event::RoundTrip(time) => {
            trips.add(*time);
            format!("round trip {} ms", time.as_millis())
        }
        Event::AppAdded(added) => format!("app added: {}", app(added)),
        Event::AppUpdated(updated) => format!("app updated: {}", app(updated)),
        Event::AppRemoved(package) => format!("app removed: {package}"),
        Event::AccessLevel(access) => format!(
            "access level {}, SHIELD {:?}, services {} ({})",
            access.level,
            access.device_name,
            access.services,
            access.services.bits()
        ),
        Event::PairingEnded(failure) => format!("pairing code ended: {failure}"),
        other => format!("{other:?}"),
    }
}

/// `shield watch`.
pub(crate) async fn watch(
    target: Target<'_>,
    seconds: Duration,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "SHIELD watch", target.host);
    let client = connect_paired(target, files, out).await?;
    let mut events = client.events();
    let started = Instant::now();
    let deadline = started + seconds;
    let mut trips = RoundTrips::default();
    let whole = seconds.as_secs();
    say!(
        out,
        "watching for {whole} s; install, update or remove an app on the SHIELD …"
    );
    loop {
        let at = |out: &mut dyn Write, line: &str| {
            let elapsed = started.elapsed().as_secs_f64();
            let _ = writeln!(out, "[{elapsed:>7.1} s] {line}");
        };
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => {
                at(out, &format!("still connected after {whole} s; closing"));
                say!(out, "{}", trips.summary());
                client.close().await;
                return Ok(());
            }
            reason = client.closed() => {
                at(out, "the connection ended");
                say!(out, "{}", trips.summary());
                return Err(failed(target, files, &reason));
            }
            event = events.recv() => match event {
                Ok(event) => at(out, &event_line(&event, &mut trips)),
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    at(out, &format!("{missed} reports missed"));
                }
                // The client holds the sender; the end comes through `closed`.
                Err(broadcast::error::RecvError::Closed) => {}
            },
        }
    }
}

/// `shield unpair`.
pub(crate) async fn unpair(
    target: Target<'_>,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "SHIELD unpairing", target.host);
    let client = connect_paired(target, files, out).await?;
    if let Err(e) = client.unpair().await {
        client.close().await;
        return Err(failed(target, files, &e));
    }
    // Closing writes what was handed over first.
    client.close().await;
    say!(out, "unpair sent; the SHIELD does not answer it");
    let deleted = files::delete_shield(files)?;
    let names: Vec<String> = deleted.iter().map(|p| p.display().to_string()).collect();
    say!(out, "deleted {}", names.join(", "));
    say!(
        out,
        "kept {}: it identifies this installation, and a later pairing uses it again",
        files.client_id().display()
    );
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use fake_tv::shield::{ShieldConfig, SimulatedShield, app};
    use tokio::io::AsyncWriteExt;

    use super::*;

    /// Limit for each step of a test.
    const TIMEOUT: Duration = Duration::from_secs(10);

    /// A directory of its own for a test under the system's temporary directory, removed at the
    /// end.
    pub(crate) struct TestDir(PathBuf);

    impl TestDir {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "atv-probe-shield-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a test directory");
            Self(dir)
        }

        pub(crate) fn path(&self) -> &std::path::Path {
            &self.0
        }

        pub(crate) fn files(&self) -> Files {
            Files {
                dir: self.0.clone(),
            }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn target(shield: &SimulatedShield) -> Target<'_> {
        Target {
            host: shield.address(),
            port: shield.port(),
        }
    }

    async fn within<T>(future: impl Future<Output = T>) -> T {
        tokio::time::timeout(TIMEOUT, future)
            .await
            .expect("in time")
    }

    /// Waits until the SHIELD shows a code other than `before`.
    async fn shown_code(shield: &SimulatedShield, before: Option<&str>) -> String {
        within(async {
            loop {
                match shield.shown_code() {
                    Some(code) if Some(code.as_str()) != before => return code,
                    _ => tokio::time::sleep(Duration::from_millis(5)).await,
                }
            }
        })
        .await
    }

    /// The report of a command, also shown with `--nocapture`.
    fn text(out: Vec<u8>) -> String {
        let text = String::from_utf8(out).expect("text");
        println!("{text}");
        text
    }

    /// Pairs with the code the SHIELD shows, typed after the lines of `before`. A six-digit line
    /// among them is a wrong code: the code typed then is the next one the SHIELD shows.
    async fn pair_typing(
        shield: &SimulatedShield,
        files: &Files,
        before: &[&str],
    ) -> (Result<(), Error>, String) {
        let (mut keyboard, input) = tokio::io::duplex(256);
        let mut out = Vec::new();
        let typist = async {
            let code = shown_code(shield, None).await;
            for line in before {
                keyboard
                    .write_all(format!("{line}\n").as_bytes())
                    .await
                    .expect("typed");
            }
            let code = if before.iter().any(|line| is_code(line)) {
                // A wrong code was typed: the SHIELD shows a new one.
                shown_code(shield, Some(&code)).await
            } else {
                code
            };
            keyboard
                .write_all(format!("{code}\n").as_bytes())
                .await
                .expect("typed");
            keyboard
        };
        let input = BufReader::new(input);
        let (result, _keyboard) = within(async {
            tokio::join!(
                pair(target(shield), "probe test", files, input, &mut out),
                typist
            )
        })
        .await;
        (result, text(out))
    }

    #[tokio::test]
    async fn pair_stores_the_identity_and_apps_launch_and_unpair_use_it() {
        let shield = SimulatedShield::start(ShieldConfig::default()).await;
        let dir = TestDir::new();
        let files = dir.files();

        let (paired, printed) = pair_typing(&shield, &files, &["12345", "abcdef", "000000"]).await;
        paired.expect("paired");
        assert!(
            printed.contains("new client identifier stored in"),
            "{printed}"
        );
        assert!(printed.contains("access level      none"), "{printed}");
        assert_eq!(
            printed.matches("a code is six digits").count(),
            2,
            "{printed}"
        );
        assert!(
            printed.contains("wrong code; asking for a new code"),
            "{printed}"
        );
        assert!(
            printed.contains("paired: the identity is stored in"),
            "{printed}"
        );
        assert!(printed.contains("access level now  full"), "{printed}");
        let client_id = std::fs::read_to_string(files.client_id()).expect("a client identifier");
        let client_id = client_id.trim();
        assert_eq!(shield.paired_clients(), [client_id]);
        assert!(!printed.contains(client_id), "{printed}");
        assert!(!printed.contains("PRIVATE KEY"), "{printed}");
        let fingerprint = Fingerprint::of(shield.certificate());
        assert_eq!(
            files::stored_fingerprint(&files).expect("readable"),
            Some(fingerprint)
        );

        let mut out = Vec::new();
        within(apps(target(&shield), None, &files, &mut out))
            .await
            .expect("apps");
        let printed = text(out);
        assert!(
            printed.contains("connected with the stored identity: TLSv1_3, access level full"),
            "{printed}"
        );
        assert!(!printed.contains("WARNING"), "{printed}");
        assert!(
            printed.contains("  package                        name     category  TV app"),
            "{printed}"
        );
        assert!(
            printed.contains(
                "  com.netflix.ninja              Netflix  video     yes     yes      \
                 http://192.168.1.20:40123/com.netflix.ninja"
            ),
            "{printed}"
        );
        assert!(
            printed.contains("3 entries received, 3 after removing duplicates (at most 1000)"),
            "{printed}"
        );

        let mut out = Vec::new();
        within(launch(
            target(&shield),
            "com.netflix.ninja",
            &files,
            &mut out,
        ))
        .await
        .expect("launched");
        let printed = text(out);
        assert!(
            printed.contains("launch com.netflix.ninja: started after"),
            "{printed}"
        );
        let mut out = Vec::new();
        within(launch(
            target(&shield),
            "org.example.none",
            &files,
            &mut out,
        ))
        .await
        .expect("answered");
        assert!(text(out).contains("launch org.example.none: no such app after"));
        assert_eq!(
            shield.record().launches,
            ["com.netflix.ninja", "org.example.none"]
        );

        let mut out = Vec::new();
        within(unpair(target(&shield), &files, &mut out))
            .await
            .expect("unpaired");
        let printed = text(out);
        assert!(printed.contains("unpair sent"), "{printed}");
        assert_eq!(shield.record().unpairs, 1);
        assert!(shield.paired_clients().is_empty());
        for gone in [files.key(), files.cert(), files.fingerprint()] {
            assert!(!gone.exists(), "{}", gone.display());
        }
        assert!(files.client_id().exists());

        let refused = within(apps(target(&shield), None, &files, &mut Vec::new()))
            .await
            .expect_err("not paired any more");
        assert!(
            refused.to_string().starts_with("no SHIELD identity in"),
            "{refused}"
        );

        // A new pairing keeps the client identifier.
        let (paired, _) = pair_typing(&shield, &files, &[]).await;
        paired.expect("paired again");
        assert_eq!(shield.paired_clients(), [client_id]);
    }

    #[tokio::test]
    async fn a_wrong_or_expired_code_asks_for_a_new_one() {
        let shield = SimulatedShield::start(ShieldConfig::default()).await;
        let dir = TestDir::new();
        let files = dir.files();
        // Never the code the SHIELD shows first, which is 009153.
        let (paired, printed) = pair_typing(&shield, &files, &["000000"]).await;
        paired.expect("paired with the second code");
        assert!(
            printed.contains("wrong code; asking for a new code"),
            "{printed}"
        );

        let shield = SimulatedShield::start(ShieldConfig {
            code_lifetime: Duration::from_millis(200),
            ..ShieldConfig::default()
        })
        .await;
        let dir = TestDir::new();
        let files = dir.files();
        let mut out = Vec::new();
        let (keyboard, input) = tokio::io::duplex(64);
        let result = within(pair(
            target(&shield),
            "probe test",
            &files,
            BufReader::new(input),
            &mut out,
        ))
        .await;
        drop(keyboard);
        let printed = text(out);
        let error = result.expect_err("nobody typed");
        assert_eq!(
            printed
                .matches("the code expired; asking for a new code")
                .count(),
            CODE_ATTEMPTS - 1,
            "{printed}"
        );
        assert!(
            error.to_string().ends_with("(kind PairingFailed)"),
            "{error}"
        );
        assert!(!files.key().exists());
    }

    #[tokio::test]
    async fn info_reports_an_unpaired_shield() {
        let shield = SimulatedShield::start(ShieldConfig::default()).await;
        let dir = TestDir::new();
        let files = dir.files();
        let mut out = Vec::new();
        within(info(target(&shield), &files, &mut out))
            .await
            .expect("a report");
        let printed = text(out);
        for line in [
            "identity: none stored in",
            "port ",
            "  protocol        TLSv1_3",
            &format!(
                "  fingerprint     {}",
                Fingerprint::of(shield.certificate())
            ),
            "  at pairing      not stored",
            "  client cert     none sent",
            "access level      none",
            "  device name     \"SHIELD\"",
            "  services        host_info framing code_expiry round_trip apps +0x11817 (81623)",
            "  media (32)      not offered",
            "  apps (8192)     offered",
            "  address         192.168.1.20",
            "  port            8987",
            "  device id       0123456789abcdef",
            "  ABIs            arm64-v8a, armeabi-v7a, armeabi",
        ] {
            assert!(printed.contains(line), "{line:?} in {printed}");
        }
        // Nothing was stored.
        assert_eq!(std::fs::read_dir(&dir.0).expect("the directory").count(), 0);
    }

    #[tokio::test]
    async fn a_shield_that_forgot_the_identity_says_pair_again() {
        let shield = SimulatedShield::start(ShieldConfig::default()).await;
        let dir = TestDir::new();
        let files = dir.files();
        pair_typing(&shield, &files, &[]).await.0.expect("paired");
        shield.forget_identities();

        let mut out = Vec::new();
        within(info(target(&shield), &files, &mut out))
            .await
            .expect("a report");
        let printed = text(out);
        assert!(
            printed.contains("the SHIELD does not know the stored identity; connecting without it"),
            "{printed}"
        );
        assert!(printed.contains("access level      none"), "{printed}");
        assert!(printed.contains("  at pairing      the same"), "{printed}");

        let error = within(apps(target(&shield), None, &files, &mut Vec::new()))
            .await
            .expect_err("not paired");
        let error = error.to_string();
        assert!(
            error.contains(&format!(
                "pair again: atv-probe shield pair 127.0.0.1 --dir {}",
                dir.0.display()
            )),
            "{error}"
        );
        assert!(error.ends_with("(kind NotPaired)"), "{error}");
    }

    #[tokio::test]
    async fn another_certificate_than_at_pairing_is_warned_about() {
        let shield = SimulatedShield::start(ShieldConfig::default()).await;
        let dir = TestDir::new();
        let files = dir.files();
        pair_typing(&shield, &files, &[]).await.0.expect("paired");
        let other = Fingerprint([7; 32]);
        std::fs::write(files.fingerprint(), format!("{other}\n")).expect("written");

        for command in ["apps", "info"] {
            let mut out = Vec::new();
            let run = async {
                match command {
                    "apps" => apps(target(&shield), None, &files, &mut out).await,
                    _ => info(target(&shield), &files, &mut out).await,
                }
            };
            within(run).await.expect("runs");
            let printed = text(out);
            assert!(
                printed.contains(&format!(
                    "WARNING: the SHIELD's certificate is not the one stored at pairing ({other})"
                )),
                "{command}: {printed}"
            );
        }
    }

    #[tokio::test]
    async fn watch_prints_the_app_reports() {
        let shield = SimulatedShield::start(ShieldConfig::default()).await;
        let dir = TestDir::new();
        let files = dir.files();
        pair_typing(&shield, &files, &[]).await.0.expect("paired");
        let connections = shield.record().connections;

        let mut out = Vec::new();
        let reports = async {
            within(shield.wait_for(|r| r.connections > connections)).await;
            // The client subscribes right after it connected.
            tokio::time::sleep(Duration::from_millis(200)).await;
            shield.report_app_added(app("org.example.new", "New"));
            shield.report_app_updated(app("org.example.new", "New 2"));
            shield.report_app_removed("org.example.new");
        };
        let (watched, ()) = tokio::join!(
            within(watch(
                target(&shield),
                Duration::from_secs(2),
                &files,
                &mut out
            )),
            reports
        );
        watched.expect("watched");
        let printed = text(out);
        for line in [
            "watching for 2 s",
            "] app added: org.example.new \"New\" (video, TV app yes, enabled yes, banner \
             http://192.168.1.20:40123/org.example.new)",
            "] app updated: org.example.new \"New 2\"",
            "] app removed: org.example.new",
            "] still connected after 2 s; closing",
            "round trips: none",
        ] {
            assert!(printed.contains(line), "{line:?} in {printed}");
        }
    }

    #[tokio::test]
    async fn a_long_list_is_announced_and_printed_once_per_package() {
        let mut apps_of_shield: Vec<_> = (0..60)
            .map(|n| app(&format!("org.example.app{n:02}"), &format!("App {n}")))
            .collect();
        apps_of_shield.push(app("org.example.app07", "App 7 again"));
        let shield = SimulatedShield::start(ShieldConfig {
            apps: apps_of_shield,
            ..ShieldConfig::default()
        })
        .await;
        let dir = TestDir::new();
        let files = dir.files();
        pair_typing(&shield, &files, &[]).await.0.expect("paired");
        let mut out = Vec::new();
        within(apps(target(&shield), None, &files, &mut out))
            .await
            .expect("apps");
        let printed = text(out);
        assert!(
            printed.contains(
                "61 entries received, 60 after removing duplicates (at most 1000); the answer \
                 was announced"
            ),
            "{printed}"
        );
        assert_eq!(printed.matches("org.example.app07").count(), 2, "{printed}");
        assert!(!printed.contains("App 7 again"), "{printed}");
    }

    /// A tiny HTTP server for banners: `/png` and `/jpeg` answer an image, `/big` more than
    /// 5 MiB without a length, `/huge` a length above 5 MiB, anything else 404.
    async fn banner_server() -> (u16, tokio::task::JoinHandle<()>) {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("address").port();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    }
                    let request = String::from_utf8_lossy(&request);
                    let path = request.split(' ').nth(1).unwrap_or("").to_owned();
                    let image = |kind: &str, body: &[u8]| {
                        let mut answer = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                             Connection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        answer.extend_from_slice(body);
                        answer
                    };
                    let answer = match path.as_str() {
                        "/png" => image("image/png", b"\x89PNG banner"),
                        "/jpeg" => image("image/jpeg; charset=binary", b"\xff\xd8 banner"),
                        "/huge" => b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\
                                     Content-Length: 6000000\r\nConnection: close\r\n\r\n"
                            .to_vec(),
                        "/big" => {
                            let _ = stream
                                .write_all(
                                    b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\
                                      Connection: close\r\n\r\n",
                                )
                                .await;
                            let piece = vec![0u8; 64 * 1024];
                            for _ in 0..(crate::banners::MAX_SIZE / piece.len() + 2) {
                                if stream.write_all(&piece).await.is_err() {
                                    return;
                                }
                            }
                            return;
                        }
                        _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\
                               Connection: close\r\n\r\n"
                            .to_vec(),
                    };
                    let _ = stream.write_all(&answer).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        (port, task)
    }

    #[tokio::test]
    async fn apps_with_banners_saves_them_and_counts_what_failed() {
        let (port, server) = banner_server().await;
        let with_banner = |package: &str, path: &str| {
            let mut app = app(package, package);
            app.banner_url = if path.is_empty() || path.contains(':') {
                path.to_owned()
            } else {
                format!("http://127.0.0.1:{port}{path}")
            };
            app
        };
        let shield = SimulatedShield::start(ShieldConfig {
            apps: vec![
                with_banner("com.example.png", "/png"),
                with_banner("com.example.jpeg", "/jpeg"),
                with_banner("com.example.missing", "/missing"),
                with_banner("com.example.big", "/big"),
                with_banner("com.example.huge", "/huge"),
                with_banner("com.example.none", ""),
                with_banner("com.example.ftp", "ftp://127.0.0.1/banner"),
            ],
            ..ShieldConfig::default()
        })
        .await;
        let dir = TestDir::new();
        let files = dir.files();
        pair_typing(&shield, &files, &[]).await.0.expect("paired");
        let banners = dir.0.join("banners").join("of the SHIELD");
        std::fs::create_dir_all(&banners).expect("a directory");
        std::fs::write(banners.join("com.example.png.png"), "an older banner").expect("written");
        let mut out = Vec::new();
        within(apps(target(&shield), Some(&banners), &files, &mut out))
            .await
            .expect("the list, whatever the banners");
        let printed = text(out);
        let png = banners.join("com.example.png.png");
        let jpeg = banners.join("com.example.jpeg.jpg");
        assert_eq!(std::fs::read(&png).expect("saved"), b"\x89PNG banner");
        assert_eq!(std::fs::read(&jpeg).expect("saved"), b"\xff\xd8 banner");
        for line in [
            format!("downloading 7 banners into {} …", banners.display()),
            format!(
                "  banner com.example.png: saved {} (11 bytes)",
                png.display()
            ),
            format!(
                "  banner com.example.jpeg: saved {} (9 bytes)",
                jpeg.display()
            ),
            "  banner com.example.missing: failed: HTTP 404 Not Found".to_owned(),
            format!(
                "  banner com.example.big: failed: larger than {} bytes",
                crate::banners::MAX_SIZE
            ),
            format!(
                "  banner com.example.huge: failed: larger than {} bytes",
                crate::banners::MAX_SIZE
            ),
            "  banner com.example.none: skipped, no banner address".to_owned(),
            "  banner com.example.ftp: failed: not an http or https address: ftp".to_owned(),
            format!(
                "banners: 2 saved, 1 skipped, 4 failed, in {}",
                banners.display()
            ),
        ] {
            assert!(printed.contains(&line), "{line:?} in {printed}");
        }
        let mut saved: Vec<String> = std::fs::read_dir(&banners)
            .expect("the directory")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        saved.sort();
        assert_eq!(saved, ["com.example.jpeg.jpg", "com.example.png.png"]);
        server.abort();
    }

    #[test]
    fn round_trips_are_summed_up() {
        let mut trips = RoundTrips::default();
        for millis in [12, 8, 25] {
            let line = event_line(&Event::RoundTrip(Duration::from_millis(millis)), &mut trips);
            assert_eq!(line, format!("round trip {millis} ms"));
        }
        assert_eq!(
            trips.summary(),
            "round trips: 3, 8 to 25 ms, 15 ms on average"
        );
    }

    #[test]
    fn a_code_is_six_digits() {
        assert!(is_code("012345"));
        for bad in ["12345", "1234567", "12345a", "", "١٢٣٤٥٦"] {
            assert!(!is_code(bad), "{bad:?}");
        }
    }
}

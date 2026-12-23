//! The `adb` commands: the ADB service of a TV (network debugging, port 5555) through the crate
//! `adb-client` (design D13 of the change `adb-protocol`, D19 of the change `adb-helper`).
//!
//! They exist to check ADB on TVs before the driver uses it: whether the port answers and how,
//! the dialog that allows the key, commands, a file, the connection through standby and wake, and
//! a fixed report of read-only commands the next changes are designed from. What the driver will
//! use on top of it is checked by [`query`] (what the TV's shell tells), [`input`]
//! and [`launch`] (showing an input, opening an app) and [`helper`] (the helper program on the TV). The key is stored in
//! a private file in the directory of `--dir`, by default the current directory, next to the
//! other identities; `--key <FILE>` uses a key file of the `adb` program instead. Nothing secret
//! is printed: no private key.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use adb_client::core::query::input_labels;
use adb_client::{
    Authorisation, Client, CommandLimits, CommandOutput, ConnectionEvent, ConnectionInfo,
    Error as AdbError, ErrorKind, Key, Options, PORT, quote,
};
use clap::{Args, Subcommand};
use tokio::sync::broadcast;
use tokio::time::Instant;

use self::awake::{Awake, awake_ticks};
use crate::shield::RoundTrips;
use crate::{Error, files};

/// The name the TV stores with the key, unless `authorise --name` gives another.
const KEY_NAME: &str = "atv-probe";
/// The key file in the directory of `--dir`.
const KEY_FILE: &str = "atv-probe-adb-key.pem";
/// The longest wait for the dialog, and the longest command, in seconds: the crate's maximum.
const MAX_WAIT: u64 = 3600;
/// The longest `watch`, in seconds: a day.
const MAX_WATCH: u64 = 86_400;
/// The largest `shell --max-output`, in KiB: the crate's maximum of 4 MiB.
const MAX_OUTPUT_KIB: usize = 4096;
/// The limits of each command of `report`.
const REPORT_LIMITS: CommandLimits = CommandLimits {
    output: MAX_OUTPUT_KIB * 1024,
    time: Duration::from_secs(20),
};

/// The read-only commands of `report` (design D13; D19 of the change adb-helper), each with the
/// name of its file.
pub(crate) const REPORT: &[(&str, &str)] = &[
    (
        "properties",
        "for p in ro.build.version.release ro.build.version.sdk ro.product.manufacturer \
         ro.product.model ro.build.fingerprint; do echo \"$p=$(getprop $p)\"; done",
    ),
    (
        "activity",
        "dumpsys activity activities | grep -E 'mResumedActivity|topResumedActivity|ResumedActivity'",
    ),
    (
        "window",
        "dumpsys window | grep -E 'mCurrentFocus|mFocusedApp'",
    ),
    ("media-session", "dumpsys media_session"),
    ("media-session-list", "cmd media_session list-sessions"),
    ("tv-input", "dumpsys tv_input"),
    (
        "launcher-apps",
        "cmd package query-activities --brief -a android.intent.action.MAIN \
         -c android.intent.category.LEANBACK_LAUNCHER",
    ),
    ("packages", "pm list packages -3"),
    (
        "power",
        "dumpsys power | grep -E 'mWakefulness|Display Power'",
    ),
    ("app-process", "ls -l /system/bin/app_process*"),
    ("id", "id"),
    (
        "tmp-writable",
        "touch /data/local/tmp/atv-probe-check && rm /data/local/tmp/atv-probe-check \
         && echo writable",
    ),
    // For the change adb-helper: the TV's clock, and the settings with the user's labels of the
    // inputs, whose form no TV has shown yet.
    ("uptime", "cat /proc/uptime"),
    ("input-labels", input_labels::QUERY.command),
];

/// Writes a line of the report. A report that cannot be written has no one to tell.
macro_rules! say {
    ($out:expr, $($arg:tt)*) => {
        let _ = writeln!($out, $($arg)*);
    };
}

mod awake;
pub(crate) mod helper;
pub(crate) mod input;
pub(crate) mod launch;
pub(crate) mod query;

/// The commands for the ADB service of a TV.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Connect without offering the key and report the TV's protocol version, largest message,
    /// properties and features, and whether it asked for authorisation. Shows nothing on the TV.
    Info {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
    /// Offer the key to the TV and wait for the dialog "Allow USB debugging?" on the TV. Creates
    /// and stores the key if there is none.
    Authorise {
        #[command(flatten)]
        tv: Tv,
        /// How long to wait for the dialog to be allowed, in seconds (1 to 3600).
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=MAX_WAIT))]
        wait: u64,
        /// Name the TV stores with the key: printable ASCII without spaces, up to 64 characters.
        #[arg(long, default_value = KEY_NAME)]
        name: String,
        #[command(flatten)]
        files: Files,
    },
    /// Run a command on the TV and print its output, error text, exit code and time. The probe
    /// ends with the command's exit code. Give options before the command.
    Shell {
        #[command(flatten)]
        tv: Tv,
        /// How long the command may take, in seconds (1 to 3600).
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=MAX_WAIT))]
        seconds: u64,
        /// The most output and error text kept, in KiB (1 to 4096); more ends the command.
        #[arg(long, value_name = "KIB", default_value_t = 256, value_parser = output_kib)]
        max_output: usize,
        #[command(flatten)]
        files: Files,
        /// The command, as the TV's shell reads it; quote it as one argument or give its words.
        #[arg(required = true, num_args = 1.., trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Write a file of at most 1 MiB to the TV, then read its size back with a command.
    Push {
        #[command(flatten)]
        tv: Tv,
        /// The file to write.
        file: PathBuf,
        /// Where on the TV, for example /data/local/tmp/test.bin: letters, digits, `.`, `_`, `-`
        /// and `/`.
        path: String,
        /// Permission bits, in octal.
        #[arg(long, default_value = "644", value_parser = mode)]
        mode: u32,
        #[command(flatten)]
        files: Files,
    },
    /// Stay connected and print the round-trip times and how the connection ends: for standby
    /// and wake checks.
    Watch {
        #[command(flatten)]
        tv: Tv,
        /// How long to stay connected, in seconds (1 to 86400).
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=MAX_WATCH))]
        seconds: u64,
        #[command(flatten)]
        files: Files,
    },
    /// Run a fixed list of read-only commands and save each output to a file in a directory,
    /// with a summary.txt. The files hold names of installed apps, titles of what plays and the
    /// labels of your inputs.
    Report {
        #[command(flatten)]
        tv: Tv,
        /// Directory for the files (created if missing); files of an earlier report are replaced.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        #[command(flatten)]
        files: Files,
    },
    /// Print the app in front and whether the TV is awake, as the TV's shell tells it.
    Foreground {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
    /// Print the media sessions with state, position and title, as the TV's shell tells them.
    Media {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
    /// List the TV's inputs with kind, HDMI port, state, connected device, the label you gave
    /// them, and the one the TV shows.
    Inputs {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
    /// List the apps of the TV's launcher as packages and activities. `helper apps` lists their
    /// names.
    Apps {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
    /// Show an input of the TV, and print 2 seconds later which input the TV shows. TVs need
    /// different ways; the probe picks those known for the TV, and --method chooses one.
    Input {
        #[command(flatten)]
        tv: Tv,
        /// The input: "HDMI 2", its identifier as `inputs` lists it, or the last part of that
        /// (HW3).
        input: String,
        /// How the input is shown.
        #[arg(long, value_enum, default_value_t = input::Method::Auto)]
        method: input::Method,
        #[command(flatten)]
        files: Files,
    },
    /// Open an app, and print 2 seconds later which app is in front.
    Launch {
        #[command(flatten)]
        tv: Tv,
        /// The package of the app, for example com.example.tv, as `apps` lists it.
        package: String,
        /// The full name of the activity, as `apps` lists it. Without it the probe asks
        /// the TV for the one of its launcher.
        #[arg(long)]
        activity: Option<String>,
        /// Start it as a phone's launcher does: for an app that is not in the TV's launcher.
        #[arg(long)]
        launcher: bool,
        #[command(flatten)]
        files: Files,
    },
    /// Check the helper, a small program the probe writes to the TV and runs there while a
    /// command needs it: info, apps, banner, inputs, watch, remove. It only reads.
    Helper {
        #[command(subcommand)]
        command: helper::Command,
    },
}

/// Where the TV's ADB service listens.
#[derive(Debug, Clone, Args)]
pub(crate) struct Tv {
    /// Address or host name of the TV.
    pub(crate) host: String,
    /// The TV's ADB port.
    #[arg(long, default_value_t = PORT)]
    pub(crate) port: u16,
}

impl Tv {
    /// The command line of an `adb` command for the same TV and files.
    fn command(&self, command: &str, files: &Files) -> String {
        let port = if self.port == PORT {
            String::new()
        } else {
            format!(" --port {}", self.port)
        };
        format!(
            "atv-probe adb {command} {}{port}{}",
            self.host,
            files.options()
        )
    }
}

/// Where the key is.
#[derive(Debug, Clone, Args)]
pub(crate) struct Files {
    /// Directory of the ADB key file (atv-probe-adb-key.pem), next to the other identities.
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub(crate) dir: PathBuf,
    /// Use this key file of the `adb` program instead, for example ~/.android/adbkey (PEM,
    /// PKCS#8 or PKCS#1, unencrypted). It is only read.
    #[arg(long, value_name = "FILE")]
    pub(crate) key: Option<PathBuf>,
}

impl Files {
    /// The stored key (PEM). Secret.
    pub(crate) fn stored_key(&self) -> PathBuf {
        self.dir.join(KEY_FILE)
    }

    /// The options of a command line for the same files, empty for the defaults.
    fn options(&self) -> String {
        let mut options = String::new();
        if self.dir != Path::new(".") {
            options.push_str(&format!(" --dir {}", self.dir.display()));
        }
        if let Some(key) = &self.key {
            options.push_str(&format!(" --key {}", key.display()));
        }
        options
    }
}

/// A size limit in KiB that the crate takes.
fn output_kib(value: &str) -> Result<usize, String> {
    match value.parse::<usize>() {
        Ok(kib) if (1..=MAX_OUTPUT_KIB).contains(&kib) => Ok(kib),
        _ => Err(format!("{value:?} is not 1 to {MAX_OUTPUT_KIB} KiB")),
    }
}

/// Permission bits in octal, at most 7777.
fn mode(value: &str) -> Result<u32, String> {
    let digits = value.strip_prefix("0o").unwrap_or(value);
    match u32::from_str_radix(digits, 8) {
        Ok(mode) if mode <= 0o7777 && !digits.is_empty() => Ok(mode),
        _ => Err(format!(
            "{value:?} is not permission bits in octal, for example 644"
        )),
    }
}

/// Runs an `adb` command with the terminal as output. Returns the exit status of the probe: the
/// command's exit code for `shell`.
pub(crate) async fn run(command: Command) -> Result<ExitCode, Error> {
    let mut out = std::io::stdout();
    match command {
        Command::Info { tv, files } => info(&tv, &files, &mut out).await,
        Command::Authorise {
            tv,
            wait,
            name,
            files,
        } => authorise(&tv, Duration::from_secs(wait), &name, &files, &mut out).await,
        Command::Shell {
            tv,
            seconds,
            max_output,
            files,
            command,
        } => {
            let limits = CommandLimits {
                output: max_output * 1024,
                time: Duration::from_secs(seconds),
            };
            let code = shell(&tv, &command.join(" "), limits, &files, &mut out).await?;
            return Ok(code.map_or(ExitCode::SUCCESS, ExitCode::from));
        }
        Command::Push {
            tv,
            file,
            path,
            mode,
            files,
        } => push(&tv, &file, &path, mode, &files, &mut out).await,
        Command::Watch { tv, seconds, files } => {
            watch(&tv, Duration::from_secs(seconds), &files, &mut out).await
        }
        Command::Report {
            tv,
            out: dir,
            files,
        } => report(&tv, &dir, &files, &mut out).await,
        Command::Foreground { tv, files } => query::foreground(&tv, &files, &mut out).await,
        Command::Media { tv, files } => query::media(&tv, &files, &mut out).await,
        Command::Inputs { tv, files } => query::inputs(&tv, &files, &mut out).await,
        Command::Apps { tv, files } => query::apps(&tv, &files, &mut out).await,
        Command::Input {
            tv,
            input,
            method,
            files,
        } => input::input(&tv, &input, method, &files, &mut out).await,
        Command::Launch {
            tv,
            package,
            activity,
            launcher,
            files,
        } => {
            let activity = activity.as_deref();
            launch::launch(&tv, &package, activity, launcher, &files, &mut out).await
        }
        Command::Helper { command } => helper::run(command, &mut out).await,
    }
    .map(|()| ExitCode::SUCCESS)
}

/// The error of a command, in one line: what happened and what to do, with its kind.
fn failed(tv: &Tv, files: &Files, error: &AdbError) -> Error {
    let kind = error.kind();
    let authorise = tv.command("authorise", files);
    let message = match kind {
        ErrorKind::ConnectionFailed => format!(
            "cannot reach ADB at {} port {}: {error}; check that network debugging (or USB \
             debugging, on most Philips and Sony TVs) is on, and the port",
            tv.host, tv.port
        ),
        ErrorKind::NotAuthorised => format!(
            "not authorised: the TV does not know the key and asks for it to be allowed; nothing \
             was shown on the TV. Offer it and allow it on the TV: {authorise}"
        ),
        ErrorKind::NotConfirmed => format!(
            "not confirmed: {error}. Run it again and allow the dialog on the TV: {authorise}"
        ),
        ErrorKind::TlsRequired => "TLS required: the TV offers wireless debugging (with a pairing \
             code) only, which is not supported. Turn on network debugging or USB debugging \
             instead, if the TV has it"
            .to_owned(),
        ErrorKind::Lost => format!("the connection was lost: {error}"),
        ErrorKind::Protocol => format!("the TV broke the protocol: {error}"),
        ErrorKind::RefusedLocally => format!("{error}; nothing was sent"),
        ErrorKind::Refused => format!("the TV refused: {error}"),
        ErrorKind::NoAnswer => format!("no answer: {error}"),
        // Closed by the caller, and kinds of later versions: the error says it.
        _ => format!("{error}"),
    };
    Error::Adb(format!("{message} (kind {kind:?})"))
}

/// A text of the TV or of an app on one line of the terminal: a control character becomes a
/// space, so the text cannot steer the terminal.
fn one_line(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.trim().to_owned()
}

/// The first line of a report.
fn header(out: &mut impl Write, what: &str, tv: &Tv) {
    say!(
        out,
        "atv-probe {} — ADB {what} for {} port {}",
        env!("CARGO_PKG_VERSION"),
        tv.host,
        tv.port
    );
}

/// The key a command connects with.
struct LoadedKey {
    key: Arc<Key>,
    /// Where it comes from, for the report.
    from: String,
}

/// Loads the key: from `--key`, the stored key, or else a new one that is stored if `store`, or
/// only for this run if not.
async fn load_key(files: &Files, store: bool) -> Result<LoadedKey, Error> {
    if let Some(path) = &files.key {
        let key = files::load_adb_key(path)?
            .ok_or_else(|| Error::Adb(format!("{}: no such file", path.display())))?;
        return Ok(LoadedKey {
            key: Arc::new(key),
            from: format!("from {}", path.display()),
        });
    }
    let path = files.stored_key();
    if let Some(key) = files::load_adb_key(&path)? {
        return Ok(LoadedKey {
            key: Arc::new(key),
            from: format!("stored in {}", path.display()),
        });
    }
    let key = tokio::task::spawn_blocking(Key::generate)
        .await
        .map_err(|e| Error::Input(format!("key generation was interrupted: {e}")))?
        .map_err(|e| Error::Adb(format!("cannot create a key: {e}")))?;
    if store {
        files::store_adb_key(files, &path, &key)?;
        return Ok(LoadedKey {
            key: Arc::new(key),
            from: format!("new, stored in {}", path.display()),
        });
    }
    Ok(LoadedKey {
        key: Arc::new(key),
        from: format!(
            "none stored in {}; a temporary key the TV does not know",
            files.dir.display()
        ),
    })
}

/// How the TV came to open the connection, in words.
fn authorisation(authorisation: Authorisation) -> &'static str {
    match authorisation {
        Authorisation::NotAsked => "not asked: the TV lets every client in without a key",
        Authorisation::KnownKey => "the TV knows the key",
        Authorisation::KeyConfirmed => "the key was allowed on the TV just now",
    }
}

/// Loads the key and connects without offering it; prints the key and the connection.
async fn connect(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<Client, Error> {
    let loaded = load_key(files, false).await?;
    say!(out, "key: {}", loaded.from);
    let client = Client::connect(&tv.host, tv.port, Options::new(loaded.key))
        .await
        .map_err(|e| failed(tv, files, &e))?;
    let info = client.info();
    say!(
        out,
        "connected: {}; model {}",
        authorisation(info.authorisation),
        info.description.model.as_deref().unwrap_or("not told")
    );
    Ok(client)
}

/// What the TV said when it opened the connection.
fn print_info(out: &mut impl Write, info: &ConnectionInfo) {
    let told = |value: &Option<String>| value.clone().unwrap_or_else(|| "not told".to_owned());
    let description = &info.description;
    let checksums = if info.version == 0x0100_0000 {
        "with checksums"
    } else {
        "without checksums"
    };
    say!(
        out,
        "authorisation     {}",
        authorisation(info.authorisation)
    );
    say!(
        out,
        "  version         0x{:08x} ({checksums})",
        info.version
    );
    say!(out, "  largest body    {} bytes", info.max_body);
    say!(out, "  system type     {}", description.system_type);
    say!(out, "  product         {}", told(&description.product_name));
    say!(out, "  model           {}", told(&description.model));
    say!(out, "  device          {}", told(&description.device));
    say!(out, "  features        {}", description.features.join(", "));
    for (key, value) in &description.other {
        say!(out, "  {key} = {value}");
    }
    say!(
        out,
        "  shell_v2        {}",
        if description.has_feature("shell_v2") {
            "yes: output and error text apart, exit codes, files can be written"
        } else {
            "no: output and error text combined, no exit codes, no files"
        }
    );
}

/// `adb info`.
pub(crate) async fn info(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    header(out, "report", tv);
    let loaded = load_key(files, false).await?;
    say!(out, "key: {}", loaded.from);
    let client = Client::connect(&tv.host, tv.port, Options::new(loaded.key))
        .await
        .map_err(|e| failed(tv, files, &e))?;
    print_info(out, client.info());
    client.close().await;
    Ok(())
}

/// `adb authorise`.
pub(crate) async fn authorise(
    tv: &Tv,
    wait: Duration,
    name: &str,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "authorisation", tv);
    let loaded = load_key(files, true).await?;
    say!(out, "key: {}", loaded.from);
    let options = Options::new(loaded.key)
        .offer_key(name, wait)
        .map_err(|e| failed(tv, files, &e))?;
    say!(
        out,
        "If the TV does not know the key, it shows \"Allow USB debugging?\" with the key's \
         fingerprint (stored with the name {name:?}):"
    );
    say!(out, "  1. tick \"Always allow from this computer\"");
    say!(out, "  2. select Allow");
    say!(out, "waiting up to {} s …", wait.as_secs());
    let started = Instant::now();
    let client = match Client::connect(&tv.host, tv.port, options).await {
        Ok(client) => client,
        Err(e) if e.kind() == ErrorKind::NotConfirmed => {
            say!(
                out,
                "not confirmed: the dialog was not allowed within {} s. The TV says nothing when \
                 the dialog is cancelled, and the dialog stays open after the probe gives up: \
                 close it on the TV. If no dialog appeared, turn debugging off and on again on \
                 the TV, then run this again",
                wait.as_secs()
            );
            return Err(failed(tv, files, &e));
        }
        Err(e) => return Err(failed(tv, files, &e)),
    };
    let took = started.elapsed().as_millis();
    let result = match client.info().authorisation {
        Authorisation::KeyConfirmed => format!(
            "confirmed (KeyConfirmed) after {took} ms: the key was allowed on the TV. With \
             \"Always allow\" ticked, `atv-probe adb info` now reports that the TV knows the key"
        ),
        Authorisation::KnownKey => {
            "known (KnownKey): the TV knows the key already; no dialog was needed".to_owned()
        }
        Authorisation::NotAsked => {
            "not asked (NotAsked): the TV lets every client in without a key; nothing to allow"
                .to_owned()
        }
    };
    say!(out, "{result}");
    client.close().await;
    Ok(())
}

/// Writes `bytes` as they are, with a line end after them if they have none.
fn write_block(out: &mut impl Write, bytes: &[u8]) {
    let _ = out.write_all(bytes);
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        let _ = out.write_all(b"\n");
    }
}

/// `adb shell`. Returns the command's exit code.
pub(crate) async fn shell(
    tv: &Tv,
    command: &str,
    limits: CommandLimits,
    files: &Files,
    out: &mut impl Write,
) -> Result<Option<u8>, Error> {
    header(out, "shell", tv);
    let client = connect(tv, files, out).await?;
    say!(out, "$ {command}");
    let started = Instant::now();
    let result = client.shell(command, limits).await;
    let took = started.elapsed().as_millis();
    let output = match result {
        Ok(output) => output,
        Err(e) => {
            client.close().await;
            return Err(failed(tv, files, &e));
        }
    };
    write_block(out, &output.stdout);
    if !output.stderr.is_empty() {
        say!(out, "--- stderr ---");
        write_block(out, &output.stderr);
    }
    say!(out, "---");
    let exit = output.exit_code.map_or_else(
        || "no exit code".to_owned(),
        |code| format!("exit code {code}"),
    );
    say!(
        out,
        "{exit} after {took} ms; {} bytes of output, {} bytes of error text",
        output.stdout.len(),
        output.stderr.len()
    );
    notes(out, &output, limits);
    client.close().await;
    Ok(output.exit_code)
}

/// What a command's result says beyond its output.
fn notes(out: &mut impl Write, output: &CommandOutput, limits: CommandLimits) {
    if output.cut {
        say!(
            out,
            "cut: the output reached the limit of {} KiB and the command was ended",
            limits.output / 1024
        );
    }
    if !output.separated {
        say!(
            out,
            "the TV has no shell_v2: output and error text are combined, and there is no exit code"
        );
    }
}

/// `adb push`.
pub(crate) async fn push(
    tv: &Tv,
    file: &Path,
    path: &str,
    mode: u32,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "push", tv);
    let content = std::fs::read(file).map_err(|source| Error::File {
        path: file.to_owned(),
        source,
    })?;
    let size = content.len();
    let client = connect(tv, files, out).await?;
    let started = Instant::now();
    if let Err(e) = client.write_file(path, mode, content).await {
        client.close().await;
        return Err(failed(tv, files, &e));
    }
    say!(
        out,
        "written: {size} bytes to {path} with mode {mode:04o} in {} ms",
        started.elapsed().as_millis()
    );
    let command = format!("wc -c < {}", quote(path));
    let result = client.shell(&command, CommandLimits::default()).await;
    client.close().await;
    let output = result.map_err(|e| failed(tv, files, &e))?;
    let text = String::from_utf8_lossy(&output.stdout);
    match text.trim().parse::<usize>() {
        Ok(read) if read == size => {
            say!(out, "read back: {read} bytes, the same");
            Ok(())
        }
        Ok(read) => Err(Error::Adb(format!(
            "read back: {read} bytes instead of {size}"
        ))),
        Err(_) => Err(Error::Adb(format!(
            "read back: `{command}` printed {:?}, exit code {:?}, error text {:?}",
            text.trim(),
            output.exit_code,
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

/// `adb watch`.
pub(crate) async fn watch(
    tv: &Tv,
    seconds: Duration,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "watch", tv);
    let client = connect(tv, files, out).await?;
    let mut events = client.events();
    let started = Instant::now();
    let deadline = started + seconds;
    let mut trips = RoundTrips::default();
    let whole = seconds.as_secs();
    say!(
        out,
        "watching for {whole} s; a round trip follows 10 s without traffic …"
    );
    let mut awake = Awake::new(SystemTime::now());
    let mut tick = awake_ticks();
    loop {
        // Whatever comes first after a standstill, the standstill is told before it.
        let mut stood_still = |out: &mut dyn Write| {
            if let Some(line) = awake.check(SystemTime::now()) {
                let elapsed = started.elapsed().as_secs_f64();
                let _ = writeln!(out, "[{elapsed:>7.1} s] {line}");
            }
        };
        let mut at = |out: &mut dyn Write, line: &str| {
            stood_still(out);
            let elapsed = started.elapsed().as_secs_f64();
            let _ = writeln!(out, "[{elapsed:>7.1} s] {line}");
        };
        tokio::select! {
            _ = tick.tick() => stood_still(out),
            () = tokio::time::sleep_until(deadline) => {
                at(out, &format!("still connected after {whole} s; closing"));
                say!(out, "{}", trips.summary());
                client.close().await;
                return Ok(());
            }
            reason = client.closed() => {
                at(out, &format!("the connection ended: {reason} (kind {:?})", reason.kind()));
                say!(out, "{}", trips.summary());
                return Err(failed(tv, files, &reason));
            }
            event = events.recv() => match event {
                Ok(ConnectionEvent::RoundTrip(time)) => {
                    trips.add(time);
                    at(out, &format!("round trip {} ms", time.as_millis()));
                }
                Ok(other) => at(out, &format!("{other:?}")),
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    at(out, &format!("{missed} events missed"));
                }
                // The client holds the sender; the end comes through `closed`.
                Err(broadcast::error::RecvError::Closed) => {}
            },
        }
    }
}

/// Writes a file of the report.
fn write_report_file(path: &Path, content: &[u8]) -> Result<(), Error> {
    std::fs::write(path, content).map_err(|source| Error::File {
        path: path.to_owned(),
        source,
    })
}

/// `adb report`.
pub(crate) async fn report(
    tv: &Tv,
    dir: &Path,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    std::fs::create_dir_all(dir).map_err(|source| Error::File {
        path: dir.to_owned(),
        source,
    })?;
    let mut summary = Vec::new();
    header(&mut summary, "report", tv);
    let client = connect(tv, files, &mut summary).await?;
    print_info(&mut summary, client.info());
    say!(
        summary,
        "limits per command: {} s, {} KiB",
        REPORT_LIMITS.time.as_secs(),
        REPORT_LIMITS.output / 1024
    );
    say!(summary, "");
    for (number, (name, command)) in REPORT.iter().enumerate() {
        let base = format!("{:02}-{name}", number + 1);
        let started = Instant::now();
        let result = client.shell(command, REPORT_LIMITS).await;
        let took = started.elapsed().as_millis();
        say!(summary, "{base}: $ {command}");
        match result {
            Ok(output) => {
                write_report_file(&dir.join(format!("{base}.txt")), &output.stdout)?;
                let mut stderr = String::new();
                if !output.stderr.is_empty() {
                    write_report_file(&dir.join(format!("{base}.stderr.txt")), &output.stderr)?;
                    stderr = format!(", {} bytes of error text", output.stderr.len());
                }
                let exit = output.exit_code.map_or_else(
                    || "no exit code".to_owned(),
                    |code| format!("exit code {code}"),
                );
                say!(
                    summary,
                    "  {exit}, {} bytes of output{stderr}, {took} ms",
                    output.stdout.len()
                );
                let mut note = Vec::new();
                notes(&mut note, &output, REPORT_LIMITS);
                for line in String::from_utf8_lossy(&note).lines() {
                    say!(summary, "  {line}");
                }
            }
            Err(e) => {
                say!(
                    summary,
                    "  failed after {took} ms: {e} (kind {:?})",
                    e.kind()
                );
            }
        }
    }
    client.close().await;
    write_report_file(&dir.join("summary.txt"), &summary)?;
    let _ = out.write_all(&summary);
    say!(
        out,
        "saved in {}; read the files before attaching them to an issue: they hold names of \
         installed apps, titles of what plays and the labels of your inputs",
        dir.display()
    );
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use fake_tv::adb::{AdbAuth, AdbConfig, Dialog, KeyAuth, Script, SimulatedAdb};

    use super::*;
    use crate::shield::tests::TestDir;

    /// The test key of `adb-client`; see its `tests/data/README.md`.
    const TEST_KEY: &str = include_str!("../../adb-client/tests/data/rsa-2048-test-key.pem");
    /// Limit for each step of a test.
    const TIMEOUT: Duration = Duration::from_secs(60);

    fn tv(adb: &SimulatedAdb) -> Tv {
        Tv {
            host: adb.address().to_owned(),
            port: adb.port(),
        }
    }

    fn files(dir: &TestDir) -> Files {
        Files {
            dir: dir.path().to_owned(),
            key: None,
        }
    }

    /// Stores the test key as the probe's key.
    fn store_test_key(files: &Files) {
        std::fs::write(files.stored_key(), TEST_KEY).expect("stored");
    }

    fn test_key_public_form() -> String {
        Key::from_pem(TEST_KEY)
            .expect("the test key")
            .public_form("someone@computer")
            .expect("a public form")
    }

    /// An output of a TV's command, of the fixtures of `adb-client`; see its
    /// `tests/data/query/README.md`.
    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../adb-client/tests/data/query/",
                $name,
                ".txt"
            ))
        };
    }
    pub(crate) use fixture;

    /// A simulated TV that asks for no key, and the arguments of a command for it.
    pub(crate) struct Setup {
        pub(crate) adb: SimulatedAdb,
        pub(crate) tv: Tv,
        pub(crate) files: Files,
        pub(crate) dir: TestDir,
    }

    impl Setup {
        pub(crate) async fn new() -> Self {
            Self::with(AdbConfig::default()).await
        }

        pub(crate) async fn with(config: AdbConfig) -> Self {
            let adb = SimulatedAdb::start(config).await;
            let dir = TestDir::new();
            let files = files(&dir);
            // Creating a key takes longer than anything else in a test.
            store_test_key(&files);
            Self {
                tv: tv(&adb),
                files,
                adb,
                dir,
            }
        }
    }

    /// Each of `lines` is in `printed`.
    #[track_caller]
    pub(crate) fn assert_lines(printed: &str, lines: &[&str]) {
        for line in lines {
            assert!(printed.contains(line), "{line:?} in {printed}");
        }
    }

    pub(crate) async fn within<T>(future: impl Future<Output = T>) -> T {
        tokio::time::timeout(TIMEOUT, future)
            .await
            .expect("in time")
    }

    /// The report of a command, also shown with `--nocapture`.
    pub(crate) fn text(out: Vec<u8>) -> String {
        let text = String::from_utf8(out).expect("text");
        println!("{text}");
        text
    }

    #[tokio::test]
    async fn info_with_a_known_key_reports_the_tv() {
        let adb = SimulatedAdb::start(
            AdbConfig::default().with_keys(KeyAuth::allowing(vec![test_key_public_form()])),
        )
        .await;
        let dir = TestDir::new();
        let files = files(&dir);
        store_test_key(&files);
        let mut out = Vec::new();
        within(info(&tv(&adb), &files, &mut out))
            .await
            .expect("a report");
        let printed = text(out);
        for line in [
            "— ADB report for 127.0.0.1 port ",
            "key: stored in ",
            "authorisation     the TV knows the key",
            "  version         0x01000001 (without checksums)",
            "  largest body    ",
            "  system type     device",
            "  product         sabrina",
            "  model           Chromecast",
            "  device          sabrina",
            "  features        shell_v2, cmd, stat_v2,",
            "  shell_v2        yes",
        ] {
            assert!(printed.contains(line), "{line:?} in {printed}");
        }
        assert!(!printed.contains("PRIVATE KEY"), "{printed}");
        let record = adb.record();
        assert_eq!(
            (record.signatures_accepted, record.dialogs),
            (1, 0),
            "{record:?}"
        );
    }

    #[tokio::test]
    async fn info_without_a_known_key_says_authorise_and_shows_nothing() {
        let adb =
            SimulatedAdb::start(AdbConfig::default().with_keys(KeyAuth::allowing(vec![]))).await;
        let dir = TestDir::new();
        let files = files(&dir);
        let mut out = Vec::new();
        let error = within(info(&tv(&adb), &files, &mut out))
            .await
            .expect_err("not authorised");
        let printed = text(out);
        assert!(
            printed.contains("a temporary key the TV does not know"),
            "{printed}"
        );
        let error = error.to_string();
        assert!(error.starts_with("not authorised:"), "{error}");
        assert!(
            error.contains(&format!(
                "atv-probe adb authorise 127.0.0.1 --port {} --dir {}",
                adb.port(),
                dir.path().display()
            )),
            "{error}"
        );
        assert!(error.ends_with("(kind NotAuthorised)"), "{error}");
        let record = adb.record();
        assert_eq!((record.dialogs, record.public_keys.len()), (0, 0));
        // `info` stores no key.
        assert!(!files.stored_key().exists());
    }

    #[tokio::test]
    async fn info_of_a_tv_that_asks_for_tls_says_it_is_not_supported() {
        let adb = SimulatedAdb::start(AdbConfig {
            authorisation: AdbAuth::Tls,
            ..AdbConfig::default()
        })
        .await;
        let dir = TestDir::new();
        let files = files(&dir);
        store_test_key(&files);
        let error = within(info(&tv(&adb), &files, &mut Vec::new()))
            .await
            .expect_err("TLS required")
            .to_string();
        assert!(error.contains("wireless debugging"), "{error}");
        assert!(error.contains("not supported."), "{error}");
        assert!(error.ends_with("(kind TlsRequired)"), "{error}");
    }

    #[tokio::test]
    async fn info_on_a_closed_port_says_what_to_check() {
        // A port nobody listens on.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let tv = Tv {
            host: "127.0.0.1".to_owned(),
            port: listener.local_addr().expect("an address").port(),
        };
        drop(listener);
        let dir = TestDir::new();
        let files = files(&dir);
        store_test_key(&files);
        let error = within(info(&tv, &files, &mut Vec::new()))
            .await
            .expect_err("no connection")
            .to_string();
        assert!(
            error.starts_with("cannot reach ADB at 127.0.0.1 port"),
            "{error}"
        );
        assert!(error.contains("network debugging"), "{error}");
        assert!(error.ends_with("(kind ConnectionFailed)"), "{error}");
    }

    #[tokio::test]
    async fn authorise_creates_and_stores_the_key_and_the_tv_knows_it_afterwards() {
        let adb = SimulatedAdb::start(AdbConfig::default().with_keys(
            KeyAuth::allowing(vec![]).answering(Dialog::Allow {
                after: Duration::from_millis(50),
                always: true,
            }),
        ))
        .await;
        let dir = TestDir::new();
        let files = files(&dir);
        let mut out = Vec::new();
        within(authorise(
            &tv(&adb),
            Duration::from_secs(10),
            "probe@test",
            &files,
            &mut out,
        ))
        .await
        .expect("allowed");
        let printed = text(out);
        assert!(printed.contains("key: new, stored in"), "{printed}");
        assert!(
            printed.contains("Always allow from this computer"),
            "{printed}"
        );
        assert!(printed.contains("confirmed (KeyConfirmed)"), "{printed}");
        assert!(!printed.contains("PRIVATE KEY"), "{printed}");
        let stored = files::load_adb_key(&files.stored_key())
            .expect("readable")
            .expect("stored");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(files.stored_key())
                .expect("a file")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let public_form = stored.public_form("probe@test").expect("a public form");
        assert_eq!(adb.allowed_keys(), [public_form]);

        // Again: the TV knows the key, and `info` says so.
        let mut out = Vec::new();
        within(authorise(
            &tv(&adb),
            Duration::from_secs(10),
            "probe@test",
            &files,
            &mut out,
        ))
        .await
        .expect("known");
        let printed = text(out);
        assert!(printed.contains("key: stored in"), "{printed}");
        assert!(printed.contains("known (KnownKey)"), "{printed}");
        let mut out = Vec::new();
        within(info(&tv(&adb), &files, &mut out))
            .await
            .expect("a report");
        assert!(text(out).contains("authorisation     the TV knows the key"));
        assert_eq!(adb.record().dialogs, 1);
    }

    #[tokio::test]
    async fn authorise_without_an_answer_is_not_confirmed() {
        let adb =
            SimulatedAdb::start(AdbConfig::default().with_keys(KeyAuth::allowing(vec![]))).await;
        let dir = TestDir::new();
        let files = files(&dir);
        store_test_key(&files);
        let mut out = Vec::new();
        let error = within(authorise(
            &tv(&adb),
            Duration::from_secs(1),
            KEY_NAME,
            &files,
            &mut out,
        ))
        .await
        .expect_err("not confirmed")
        .to_string();
        let printed = text(out);
        assert!(printed.contains("not confirmed: the dialog was not allowed within 1 s"));
        assert!(printed.contains("close it on the TV"), "{printed}");
        assert!(error.ends_with("(kind NotConfirmed)"), "{error}");
        assert_eq!(adb.record().dialogs, 1);
    }

    #[tokio::test]
    async fn a_key_file_of_the_adb_program_is_used_and_not_copied() {
        let adb = SimulatedAdb::start(
            AdbConfig::default().with_keys(KeyAuth::allowing(vec![test_key_public_form()])),
        )
        .await;
        let dir = TestDir::new();
        let adbkey = dir.path().join("adbkey");
        std::fs::write(&adbkey, TEST_KEY).expect("written");
        let files = Files {
            dir: dir.path().to_owned(),
            key: Some(adbkey.clone()),
        };
        let mut out = Vec::new();
        within(info(&tv(&adb), &files, &mut out))
            .await
            .expect("a report");
        let printed = text(out);
        assert!(
            printed.contains(&format!("key: from {}", adbkey.display())),
            "{printed}"
        );
        assert!(printed.contains("the TV knows the key"), "{printed}");
        assert!(!files.stored_key().exists());

        // A file that is not a key, or none.
        std::fs::write(&adbkey, "garbage").expect("written");
        let error = within(info(&tv(&adb), &files, &mut Vec::new()))
            .await
            .expect_err("not a key")
            .to_string();
        assert!(error.contains("adbkey"), "{error}");
        assert!(!error.contains("garbage"), "{error}");
        std::fs::remove_file(&adbkey).expect("removed");
        let error = within(info(&tv(&adb), &files, &mut Vec::new()))
            .await
            .expect_err("no file")
            .to_string();
        assert!(error.ends_with("adbkey: no such file"), "{error}");
    }

    #[tokio::test]
    async fn shell_prints_output_error_text_and_exit_code() {
        let adb = SimulatedAdb::start(AdbConfig {
            commands: vec![(
                "ls /nowhere".to_owned(),
                Script::answer("first\n", "ls: /nowhere: No such file", 3),
            )],
            ..AdbConfig::default()
        })
        .await;
        let dir = TestDir::new();
        let files = files(&dir);
        let mut out = Vec::new();
        let code = within(shell(
            &tv(&adb),
            "ls /nowhere",
            CommandLimits::default(),
            &files,
            &mut out,
        ))
        .await
        .expect("ran");
        assert_eq!(code, Some(3));
        let printed = text(out);
        assert!(
            printed.contains(
                "$ ls /nowhere\nfirst\n--- stderr ---\nls: /nowhere: No such file\n---\nexit code 3 after "
            ),
            "{printed}"
        );
        assert!(
            printed.contains("ms; 6 bytes of output, 26 bytes of error text"),
            "{printed}"
        );
        assert!(
            printed.contains("not asked: the TV lets every client in"),
            "{printed}"
        );
    }

    #[tokio::test]
    async fn push_writes_the_file_and_reads_its_size_back() {
        let adb = SimulatedAdb::start(AdbConfig {
            commands: vec![(
                "wc -c < '/data/local/tmp/probe.bin'".to_owned(),
                Script::output("    6000\n"),
            )],
            ..AdbConfig::default()
        })
        .await;
        let dir = TestDir::new();
        let files = files(&dir);
        let local = dir.path().join("probe.bin");
        let content: Vec<u8> = (0..6000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(&local, &content).expect("written");
        let mut out = Vec::new();
        within(push(
            &tv(&adb),
            &local,
            "/data/local/tmp/probe.bin",
            0o640,
            &files,
            &mut out,
        ))
        .await
        .expect("pushed");
        let printed = text(out);
        assert!(
            printed.contains("written: 6000 bytes to /data/local/tmp/probe.bin with mode 0640"),
            "{printed}"
        );
        assert!(
            printed.contains("read back: 6000 bytes, the same"),
            "{printed}"
        );
        let stored = adb.file("/data/local/tmp/probe.bin").expect("stored");
        assert_eq!((stored.content, stored.mode), (content, 0o640));

        // A size that differs is an error.
        adb.set_command(
            "wc -c < '/data/local/tmp/probe.bin'",
            Script::output("5999\n"),
        );
        let error = within(push(
            &tv(&adb),
            &local,
            "/data/local/tmp/probe.bin",
            0o640,
            &files,
            &mut Vec::new(),
        ))
        .await
        .expect_err("another size")
        .to_string();
        assert_eq!(error, "read back: 5999 bytes instead of 6000");
    }

    #[tokio::test]
    async fn watch_ends_with_the_end_of_the_connection() {
        let adb = SimulatedAdb::start(AdbConfig::default()).await;
        let dir = TestDir::new();
        let files = files(&dir);
        let mut out = Vec::new();
        let target = tv(&adb);
        let closer = async {
            adb.wait_for(|record| record.open > 0).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            adb.close_connections();
        };
        let (result, ()) = within(async {
            tokio::join!(
                watch(&target, Duration::from_secs(60), &files, &mut out),
                closer
            )
        })
        .await;
        let error = result.expect_err("lost").to_string();
        assert!(error.ends_with("(kind Lost)"), "{error}");
        let printed = text(out);
        assert!(printed.contains("the connection ended: "), "{printed}");
        assert!(printed.contains("round trips: none"), "{printed}");
    }

    #[tokio::test]
    async fn watch_closes_after_its_time() {
        let adb = SimulatedAdb::start(AdbConfig::default()).await;
        let dir = TestDir::new();
        let files = files(&dir);
        let mut out = Vec::new();
        within(watch(&tv(&adb), Duration::from_secs(1), &files, &mut out))
            .await
            .expect("closed");
        let printed = text(out);
        assert!(
            printed.contains("still connected after 1 s; closing"),
            "{printed}"
        );
    }

    #[tokio::test]
    async fn report_saves_each_output_and_a_summary() {
        let (properties, activity) = (REPORT[0].1, REPORT[1].1);
        let adb = SimulatedAdb::start(AdbConfig {
            commands: vec![
                (
                    properties.to_owned(),
                    Script::output("ro.build.version.release=11\nro.build.version.sdk=30\n"),
                ),
                (
                    activity.to_owned(),
                    Script::output(
                        "  mResumedActivity: ActivityRecord{1 u0 com.example/.Main t1}\n",
                    ),
                ),
                ("id".to_owned(), Script::answer("", "id: denied\n", 1)),
                ("pm list packages -3".to_owned(), Script::Endless),
                (
                    "cat /proc/uptime".to_owned(),
                    Script::output("5135.86 18020.44\n"),
                ),
                (
                    "echo labels; settings get secure tv_input_custom_labels; \
                     echo hidden; settings get secure tv_input_hidden_inputs"
                        .to_owned(),
                    Script::output("labels\na%2Fb,Games\nhidden\nnull\n"),
                ),
            ],
            ..AdbConfig::default()
        })
        .await;
        let dir = TestDir::new();
        let files = files(&dir);
        let report_dir = dir.path().join("report");
        let target = tv(&adb);
        let mut out = Vec::new();
        // The endless command takes the report's 20 s.
        within(async {
            let report = report(&target, &report_dir, &files, &mut out);
            tokio::pin!(report);
            tokio::select! {
                result = &mut report => result,
                () = async {
                    adb.wait_for(|record| record.stream_of("pm list packages -3").is_some()).await;
                    // The TV's answer to the opening reaches the client.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    tokio::time::pause();
                    tokio::time::advance(REPORT_LIMITS.time).await;
                    tokio::time::resume();
                    std::future::pending::<()>().await;
                } => unreachable!(),
            }
        })
        .await
        .expect("a report");
        let printed = text(out);
        let read = |name: &str| std::fs::read_to_string(report_dir.join(name)).expect(name);
        assert_eq!(
            read("01-properties.txt"),
            "ro.build.version.release=11\nro.build.version.sdk=30\n"
        );
        assert!(read("02-activity.txt").contains("com.example/.Main"));
        assert_eq!(read("11-id.txt"), "");
        assert_eq!(read("11-id.stderr.txt"), "id: denied\n");
        assert_eq!(read("13-uptime.txt"), "5135.86 18020.44\n");
        assert_eq!(
            read("14-input-labels.txt"),
            "labels\na%2Fb,Games\nhidden\nnull\n"
        );
        assert!(printed.contains("the labels of your inputs"), "{printed}");
        // A command the TV does not have.
        assert!(read("06-tv-input.stderr.txt").contains("inaccessible or not found"));
        assert!(!report_dir.join("08-packages.txt").exists());
        let summary = read("summary.txt");
        assert!(printed.starts_with(&summary), "{printed}");
        for line in [
            &format!(
                "atv-probe {} — ADB report for 127.0.0.1",
                env!("CARGO_PKG_VERSION")
            ),
            "limits per command: 20 s, 4096 KiB",
            &format!("01-properties: $ {properties}"),
            "  exit code 0, 52 bytes of output, ",
            "11-id: $ id",
            "  exit code 1, 0 bytes of output, 11 bytes of error text, ",
            "06-tv-input: $ dumpsys tv_input",
            "  exit code 127, 0 bytes of output, ",
            "08-packages: $ pm list packages -3",
            "  failed after ",
            "no answer from the TV within 20s to a command (kind NoAnswer)",
            "12-tmp-writable: $ touch",
        ] {
            assert!(summary.contains(line), "{line:?} in {summary}");
        }
        // A file per command but the one without an answer (13), the error text of `id` and of
        // the 8 commands the simulator does not have (9), and the summary.
        assert_eq!(
            std::fs::read_dir(&report_dir)
                .expect("the directory")
                .count(),
            23
        );
    }
}

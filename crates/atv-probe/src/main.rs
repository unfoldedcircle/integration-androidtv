//! `atv-probe` — tests whether an Android TV works with the protocol client of the driver.
//!
//! The tool is meant for devices the maintainers do not have. It prints a report that can be
//! pasted into an issue: it contains no keys and no pairing code, and shortens the MAC address.
//! `atv-probe shield` checks the NVIDIA SHIELD's own remote service with the client
//! `shield-remote`, `atv-probe adb` the ADB service of a TV with the client `adb-client`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod adb;
mod app;
mod banners;
mod cast;
mod commands;
mod files;
mod keys;
mod shield;
mod text;
mod voice;
mod volume;
mod wav;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Tests an Android TV with the Android TV Remote v2 protocol client.
///
/// Typical order: `discover`, `tls <host>`, `pair <host>`, `connect <host>`, `key <host> HOME`.
/// `cast <host>` tests the Google Cast receiver of the device and needs no pairing. `shield …`
/// checks the NVIDIA SHIELD's own remote service, `adb …` the ADB service of a TV (network
/// debugging).
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Print protocol details while running.
    #[arg(long, short, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Search the local network for Android TVs.
    Discover {
        /// How long to search, in seconds.
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Report what the TLS handshake with a TV negotiates. Does not pair and stores nothing.
    Tls {
        /// Address or host name of the TV.
        host: String,
    },
    /// Pair with a TV. The TV shows a code that has to be entered.
    Pair {
        /// Address or host name of the TV.
        host: String,
        /// Name the TV shows for this client. Must be usable as a host name.
        #[arg(long, default_value = "atv-probe")]
        name: String,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Connect to a paired TV, report what it supports, and watch its state.
    Connect {
        /// Address or host name of the TV.
        host: String,
        /// How long to stay connected and print state changes, in seconds.
        #[arg(long, default_value_t = 20)]
        watch: u64,
        /// Also ask for the voice feature.
        #[arg(long)]
        voice: bool,
        /// Also ask for push-to-talk (and voice), if the TV offers it.
        #[arg(long)]
        ptt: bool,
        /// Do not ask for text input state. The foreground app is then not reported.
        #[arg(long)]
        no_ime: bool,
        #[command(flatten)]
        settle: Settle,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Send one key press to a paired TV.
    Key {
        /// Address or host name of the TV.
        host: String,
        /// Key code name or number, for example HOME, KEYCODE_DPAD_CENTER or 3.
        // Not named `key`: `--key` of the identity is an argument of this command too.
        #[arg(value_name = "KEY")]
        code: String,
        /// Hold the key for 0.8 seconds instead of a short press: the same as `--hold 800`.
        #[arg(long, conflicts_with = "hold")]
        long: bool,
        /// Hold the key for this many milliseconds (1 to 10000) as one native long press: the
        /// start of the long press, the wait, its end. Prints when each was sent.
        #[arg(long, value_name = "MS", value_parser = clap::value_parser!(u64).range(1..=10_000))]
        hold: Option<u64>,
        #[command(flatten)]
        settle: Settle,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Send every key typed on the keyboard to a paired TV as a key press, until Ctrl+C or
    /// Ctrl+D, and print what the TV reports meanwhile. Prints the key table at the start. In a
    /// text field of the TV, typed characters go through its input method (`--ime-mode`).
    Keys {
        /// Address or host name of the TV.
        host: String,
        /// How characters reach the TV's text input: `text` sets the text of a focused field (or
        /// types blind while only the keyboard is shown), `type` always types blind, `key` sends
        /// input-method keys, `off` key presses. Ctrl+T switches while the command runs.
        #[arg(long, value_enum, default_value_t = keys::ImeMode::Text)]
        ime_mode: keys::ImeMode,
        #[command(flatten)]
        settle: Settle,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Set the text of the focused text field of a paired TV through its input method, and print
    /// what the TV confirms. Waits for a field: open a search field on the TV first.
    Text {
        /// Address or host name of the TV.
        host: String,
        /// The text.
        text: String,
        /// Then run the field's action (for example search), or press Enter without one.
        #[arg(long)]
        submit: bool,
        /// How long to wait for a focused text field, in seconds (1 to 600).
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=600))]
        wait: u64,
        #[command(flatten)]
        settle: Settle,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Send a spoken search to a paired TV: voice sessions with the audio of a WAV file (PCM,
    /// 16-bit, mono or stereo; converted to the chosen rate by an integer factor). Prints for
    /// each attempt what was sent, when the TV began and whether it ended the session.
    ///
    /// By default after the analysis of remote service 7.1: the search key, then 16 kHz raw
    /// audio in 200-byte chunks in real time.
    Voice {
        /// Address or host name of the TV.
        host: String,
        /// WAV file with the spoken search.
        file: PathBuf,
        /// Sample rate the TV is told: 8000, 12000, 16000, 24000 or 48000.
        #[arg(long, default_value_t = 16_000, value_parser = sample_rate)]
        rate: u32,
        /// Bytes of audio per message: even, 2 to 20480.
        #[arg(long, default_value_t = 200, value_parser = chunk)]
        chunk: usize,
        /// `realtime`: one chunk per its duration, as a microphone; `fast`: all at once.
        #[arg(long, value_enum, default_value_t = voice::Pace::Realtime)]
        pace: voice::Pace,
        /// Send as androidtvremote2 and the Python driver do, for comparison: no audio
        /// configuration (8 kHz), the whole file at once, wrapped in 8 to 20 KB messages.
        #[arg(long, conflicts_with_all = ["rate", "chunk", "pace", "tail"])]
        legacy: bool,
        /// The key that makes the TV listen.
        // Not named `--key`: that is the identity's key file.
        #[arg(long, value_enum, default_value_t = voice::VoiceKey::Search)]
        voice_key: voice::VoiceKey,
        /// Push-to-talk instead of a key: a session of the client's own (negative id), if the
        /// TV offers it. Needs 8000 or 16000 Hz.
        #[arg(long, conflicts_with = "voice_key")]
        ptt: bool,
        /// Press HOME and wait 2 s before each attempt, to close a voice search left open.
        #[arg(long)]
        home: bool,
        /// How long to wait for the TV to ask for the session after the key, in milliseconds.
        #[arg(long, default_value_t = 2000, value_parser = clap::value_parser!(u64).range(1..=60_000))]
        wait: u64,
        /// Attempts on one connection.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=100))]
        repeat: u32,
        /// Pause between attempts, in milliseconds.
        #[arg(long, default_value_t = 3000, value_parser = clap::value_parser!(u64).range(0..=600_000))]
        pause: u64,
        /// After the file, keep the microphone open: silence in real time for at most this many
        /// milliseconds, or until the TV ends the session. 0 ends the session after the file.
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u64).range(0..=60_000))]
        tail: u64,
        #[command(flatten)]
        settle: Settle,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Show the volume and the output device a paired TV reports, and set the level or mute or
    /// step the volume through the remote protocol. Prints what the TV reports after each action.
    Volume {
        /// Address or host name of the TV.
        host: String,
        /// Set the level, in the TV's units: between the minimum and the maximum it reports. A
        /// level outside them is sent anyway, with a note.
        #[arg(long, value_name = "LEVEL")]
        set: Option<u32>,
        /// Mute or unmute.
        #[arg(long)]
        mute: Option<Switch>,
        /// One step: up, down, or mute (toggles mute).
        #[arg(long, value_enum, conflicts_with_all = ["set", "mute"])]
        adjust: Option<volume::Adjust>,
        /// How often `--adjust up|down` is sent, 1 to 50, 0.3 s apart.
        #[arg(
            long,
            default_value_t = 1,
            requires = "adjust",
            value_parser = clap::value_parser!(u32).range(1..=i64::from(volume::MAX_TIMES))
        )]
        times: u32,
        /// After the actions, print every volume change for this many seconds.
        #[arg(long, default_value_t = 0)]
        watch: u64,
        #[command(flatten)]
        settle: Settle,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Launch an app on a paired TV, print exactly what was sent, then the app the TV reports.
    App {
        /// Address or host name of the TV.
        host: String,
        /// App identifier (com.netflix.ninja) or link (https://…, market://…).
        app: String,
        #[command(flatten)]
        launch: app::Options,
        #[command(flatten)]
        settle: Settle,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Connect to the Google Cast receiver of a device (port 8009), report what TLS negotiates,
    /// and watch the receiver and media status. Needs no pairing; starts and stops nothing.
    Cast {
        /// Address or host name of the device.
        host: String,
        /// How long to stay connected and print status changes, in seconds.
        #[arg(long, default_value_t = 20)]
        watch: u64,
        /// Seek what plays to this position, in seconds. Waits for the app's media status first.
        #[arg(long, value_parser = seconds)]
        seek: Option<f64>,
        /// Set the volume of the receiver, in percent.
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
        volume: Option<u8>,
        /// Mute or unmute the receiver.
        #[arg(long)]
        mute: Option<Switch>,
    },
    /// Check the NVIDIA SHIELD's own remote service (port 8987): discover, info, pair, apps,
    /// launch, watch, unpair. It has a pairing and an identity of its own.
    Shield {
        #[command(subcommand)]
        command: shield::Command,
    },
    /// Check the ADB service of a TV (network debugging, port 5555): info, authorise, shell,
    /// push, watch, report; what the TV's shell tells (foreground, media, inputs, apps), showing
    /// an input and opening an app (input, launch), and the helper program (helper …). Optional
    /// and advanced: debugging has to be turned on on the TV.
    Adb {
        #[command(subcommand)]
        command: adb::Command,
    },
}

/// On or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Switch {
    On,
    Off,
}

/// How long `key` holds its key: `--hold`, `--long` as `--hold 800`, or `None` for a short press.
fn held(long: bool, hold: Option<u64>) -> Option<std::time::Duration> {
    let millis = hold.or(long.then_some(commands::LONG_PRESS_MS))?;
    Some(std::time::Duration::from_millis(millis))
}

/// A sample rate the TV takes.
fn sample_rate(value: &str) -> Result<u32, String> {
    let rate: u32 = value
        .parse()
        .map_err(|_| format!("{value:?} is not a sample rate in Hz"))?;
    androidtv_remote::session::RawConfig::new(rate, 200)
        .map(|config| config.sample_rate())
        .map_err(|e| e.to_string())
}

/// A chunk size the TV takes.
fn chunk(value: &str) -> Result<usize, String> {
    let chunk: usize = value
        .parse()
        .map_err(|_| format!("{value:?} is not a number of bytes"))?;
    androidtv_remote::session::RawConfig::new(16_000, chunk)
        .map(|config| config.chunk())
        .map_err(|e| e.to_string())
}

/// The plan of the voice command from its options.
#[allow(clippy::too_many_arguments)]
fn voice_plan(
    rate: u32,
    chunk: usize,
    pace: voice::Pace,
    legacy: bool,
    voice_key: voice::VoiceKey,
    ptt: bool,
    home: bool,
    wait: u64,
    repeat: u32,
    pause: u64,
    tail: u64,
) -> Result<voice::Plan, Error> {
    let mode = if legacy {
        voice::Mode::Legacy
    } else {
        voice::Mode::Raw {
            config: androidtv_remote::session::RawConfig::new(rate, chunk)?,
            pace,
        }
    };
    let plan = voice::Plan {
        mode,
        trigger: if ptt {
            voice::Trigger::PushToTalk
        } else {
            voice::Trigger::Key(voice_key)
        },
        home,
        wait: std::time::Duration::from_millis(wait),
        repeat,
        pause: std::time::Duration::from_millis(pause),
        tail: std::time::Duration::from_millis(tail),
    };
    plan.check()?;
    Ok(plan)
}

/// The plan of the volume command from its options.
fn volume_plan(
    set: Option<u32>,
    mute: Option<Switch>,
    adjust: Option<volume::Adjust>,
    times: u32,
    watch: u64,
) -> volume::Plan {
    volume::Plan {
        set,
        mute: mute.map(|m| m == Switch::On),
        adjust,
        times,
        watch: std::time::Duration::from_secs(watch),
        report_wait: volume::REPORT_WAIT,
        step_pause: volume::STEP_PAUSE,
    }
}

/// A position in seconds: a number, not negative.
fn seconds(value: &str) -> Result<f64, String> {
    let seconds: f64 = value
        .parse()
        .map_err(|_| format!("{value:?} is not a number of seconds"))?;
    if seconds.is_finite() && seconds >= 0.0 {
        Ok(seconds)
    } else {
        Err(format!("{value:?} is not a position: 0 or more seconds"))
    }
}

/// Where the client identity is stored.
///
/// When the session is ready for the first message.
#[derive(Debug, Args)]
struct Settle {
    /// Milliseconds after the TV's "remote start" before the first key or other message, 0 to
    /// 5000. A Chromecast HD ignores a key sent at once; raise it for a device that loses the
    /// first key, lower it to find the limit.
    #[arg(
        long = "settle",
        value_name = "MS",
        default_value_t = DEFAULT_SETTLE_MS,
        value_parser = clap::value_parser!(u64).range(0..=5000)
    )]
    ms: u64,
}

/// [`START_SETTLE`](androidtv_remote::session::START_SETTLE) in milliseconds: the driver's
/// settle time for a TV whose device profile sets none.
// 100 ms fits in any integer.
#[allow(clippy::cast_possible_truncation)]
const DEFAULT_SETTLE_MS: u64 = androidtv_remote::session::START_SETTLE.as_millis() as u64;

impl Settle {
    fn duration(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.ms)
    }
}

/// To test an identity of the Python driver, point these at its
/// `androidtv_<id>_remote_cert.pem` and `androidtv_<id>_remote_key.pem`.
#[derive(Debug, Args)]
struct IdentityFiles {
    /// Client certificate (PEM).
    #[arg(long, default_value = "atv-probe-cert.pem")]
    cert: PathBuf,
    /// Client private key (PEM, unencrypted).
    #[arg(long, default_value = "atv-probe-key.pem")]
    key: PathBuf,
}

/// What can make a command fail.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("{0}")]
    Protocol(#[from] androidtv_remote::Error),
    #[error("{path}: {source}")]
    File {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("discovery failed: {0}")]
    Discovery(#[from] mdns_sd::Error),
    #[error("{0}")]
    Input(String),
    #[error("{0} (kind {kind:?})", kind = .0.kind())]
    Cast(#[from] google_cast::Error),
    /// A failed `shield` command, in one line with the kind of the error.
    #[error("{0}")]
    Shield(String),
    /// A failed `adb` command, in one line with the kind of the error where it has one.
    #[error("{0}")]
    Adb(String),
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.verbose {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(std::io::stderr)
            .init();
    }

    let result = match cli.command {
        Command::Discover { seconds } => commands::discover(seconds).await,
        Command::Tls { host } => commands::tls(&host).await,
        Command::Pair {
            host,
            name,
            identity,
        } => commands::pair(&host, &name, &identity).await,
        Command::Connect {
            host,
            watch,
            voice,
            ptt,
            no_ime,
            settle,
            identity,
        } => {
            let settle = settle.duration();
            commands::connect(&host, watch, voice, ptt, !no_ime, settle, &identity).await
        }
        Command::Key {
            host,
            code,
            long,
            hold,
            settle,
            identity,
        } => commands::key(&host, &code, held(long, hold), settle.duration(), &identity).await,
        Command::App {
            host,
            app,
            launch,
            settle,
            identity,
        } => match app::Plan::new(&app, &launch) {
            Ok(plan) => commands::app(&host, &plan, settle.duration(), &identity).await,
            Err(error) => Err(error),
        },
        Command::Keys {
            host,
            ime_mode,
            settle,
            identity,
        } => commands::keys(&host, ime_mode, settle.duration(), &identity).await,
        Command::Text {
            host,
            text,
            submit,
            wait,
            settle,
            identity,
        } => {
            let plan = text::Plan {
                text,
                submit,
                wait: std::time::Duration::from_secs(wait),
                confirm_wait: text::CONFIRM_WAIT,
            };
            commands::text(&host, &plan, settle.duration(), &identity).await
        }
        Command::Volume {
            host,
            set,
            mute,
            adjust,
            times,
            watch,
            settle,
            identity,
        } => {
            let plan = volume_plan(set, mute, adjust, times, watch);
            commands::volume(&host, &plan, settle.duration(), &identity).await
        }
        Command::Voice {
            host,
            file,
            rate,
            chunk,
            pace,
            legacy,
            voice_key,
            ptt,
            home,
            wait,
            repeat,
            pause,
            tail,
            settle,
            identity,
        } => match voice_plan(
            rate, chunk, pace, legacy, voice_key, ptt, home, wait, repeat, pause, tail,
        ) {
            Ok(plan) => commands::voice(&host, &file, &plan, settle.duration(), &identity).await,
            Err(error) => Err(error),
        },
        Command::Cast {
            host,
            watch,
            seek,
            volume,
            mute,
        } => {
            let plan = cast::Plan {
                watch: std::time::Duration::from_secs(watch),
                volume,
                mute: mute.map(|m| m == Switch::On),
                seek,
            };
            cast::cast(&host, &plan).await
        }
        Command::Shield { command } => shield::run(command).await,
        Command::Adb { command } => match adb::run(command).await {
            // `adb shell` ends with the command's exit code.
            Ok(code) => return code,
            Err(error) => Err(error),
        },
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            // The cause often is the useful part, for example the TLS alert a TV sent.
            let mut source = std::error::Error::source(&error);
            while let Some(cause) = source {
                eprintln!("  caused by: {cause}");
                source = cause.source();
            }
            // A `shield` or `adb` error is one line that says it all.
            if !matches!(error, Error::Shield(_) | Error::Adb(_)) {
                eprintln!("  detail: {error:?}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// clap checks the definition of every command and its arguments only when one is used; a
    /// clash such as two arguments named `key` failed only at the first `atv-probe key`.
    #[test]
    fn every_command_is_defined_consistently() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    fn shield(args: &[&str]) -> Result<shield::Command, clap::Error> {
        let mut all = vec!["atv-probe", "shield"];
        all.extend_from_slice(args);
        Cli::try_parse_from(all).map(|cli| match cli.command {
            Command::Shield { command } => command,
            other => panic!("not a shield command: {other:?}"),
        })
    }

    #[test]
    fn every_shield_command_parses_with_its_defaults() {
        use shield::Command as Shield;
        let here = PathBuf::from(".");
        assert!(matches!(
            shield(&["discover"]),
            Ok(Shield::Discover { seconds: 5 })
        ));
        let Ok(Shield::Info { host, files }) = shield(&["info", "192.0.2.1"]) else {
            panic!("info");
        };
        assert_eq!((host.as_str(), &files.dir), ("192.0.2.1", &here));
        let Ok(Shield::Pair { host, name, files }) = shield(&["pair", "192.0.2.1"]) else {
            panic!("pair");
        };
        assert_eq!(
            (host.as_str(), name.as_str(), &files.dir),
            ("192.0.2.1", "atv-probe", &here)
        );
        assert!(matches!(
            shield(&["apps", "192.0.2.1"]),
            Ok(Shield::Apps { .. })
        ));
        let Ok(Shield::Launch { host, package, .. }) =
            shield(&["launch", "192.0.2.1", "com.netflix.ninja"])
        else {
            panic!("launch");
        };
        assert_eq!(
            (host.as_str(), package.as_str()),
            ("192.0.2.1", "com.netflix.ninja")
        );
        assert!(matches!(
            shield(&["watch", "192.0.2.1"]),
            Ok(Shield::Watch { seconds: 60, .. })
        ));
        assert!(matches!(
            shield(&["unpair", "192.0.2.1"]),
            Ok(Shield::Unpair { .. })
        ));
    }

    #[test]
    fn every_shield_option_parses() {
        use shield::Command as Shield;
        assert!(matches!(
            shield(&["discover", "--seconds", "12"]),
            Ok(Shield::Discover { seconds: 12 })
        ));
        let Ok(Shield::Pair { name, files, .. }) =
            shield(&["pair", "192.0.2.1", "--name", "Living room", "--dir", "ids"])
        else {
            panic!("pair");
        };
        assert_eq!(
            (name.as_str(), files.dir),
            ("Living room", PathBuf::from("ids"))
        );
        for command in ["info", "apps", "watch", "unpair"] {
            let Ok(parsed) = shield(&[command, "192.0.2.1", "--dir", "ids"]) else {
                panic!("{command}");
            };
            let files = match parsed {
                Shield::Info { files, .. }
                | Shield::Apps { files, .. }
                | Shield::Watch { files, .. }
                | Shield::Unpair { files, .. } => files,
                other => panic!("{other:?}"),
            };
            assert_eq!(files.dir, PathBuf::from("ids"), "{command}");
        }
        let Ok(Shield::Launch { files, .. }) =
            shield(&["launch", "192.0.2.1", "org.example", "--dir", "ids"])
        else {
            panic!("launch");
        };
        assert_eq!(files.dir, PathBuf::from("ids"));
        // `-v` is global.
        assert!(
            Cli::try_parse_from(["atv-probe", "shield", "info", "192.0.2.1", "-v"])
                .is_ok_and(|cli| cli.verbose)
        );
    }

    #[test]
    fn shield_apps_banners_takes_a_directory() {
        use shield::Command as Shield;
        let Ok(Shield::Apps { banners, .. }) = shield(&["apps", "192.0.2.1"]) else {
            panic!("apps");
        };
        assert_eq!(banners, None);
        let Ok(Shield::Apps { banners, .. }) =
            shield(&["apps", "192.0.2.1", "--banners", "banners"])
        else {
            panic!("apps --banners");
        };
        assert_eq!(banners, Some(PathBuf::from("banners")));
        let refused = shield(&["apps", "192.0.2.1", "--banners"]).expect_err("no directory");
        assert_eq!(refused.kind(), clap::error::ErrorKind::InvalidValue);
    }

    #[test]
    fn shield_watch_lasts_1_s_to_a_day() {
        use shield::Command as Shield;
        for (ok, seconds) in [("1", 1), ("600", 600), ("86400", 86_400)] {
            assert!(
                matches!(
                    shield(&["watch", "192.0.2.1", "--seconds", ok]),
                    Ok(Shield::Watch { seconds: s, .. }) if s == seconds
                ),
                "{ok}"
            );
        }
        for bad in ["0", "86401", "-1", "1.5"] {
            assert!(
                shield(&["watch", "192.0.2.1", "--seconds", bad]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn shield_commands_need_their_arguments() {
        for args in [
            &["info"][..],
            &["pair"],
            &["apps"],
            &["launch", "192.0.2.1"],
            &["watch"],
            &["unpair"],
        ] {
            let refused = shield(args).expect_err("refused");
            assert_eq!(
                refused.kind(),
                clap::error::ErrorKind::MissingRequiredArgument,
                "{args:?}"
            );
        }
    }

    fn adb(args: &[&str]) -> Result<adb::Command, clap::Error> {
        let mut all = vec!["atv-probe", "adb"];
        all.extend_from_slice(args);
        Cli::try_parse_from(all).map(|cli| match cli.command {
            Command::Adb { command } => command,
            other => panic!("not an adb command: {other:?}"),
        })
    }

    #[test]
    fn every_adb_command_parses_with_its_defaults() {
        use adb::Command as Adb;
        let here = PathBuf::from(".");
        let Ok(Adb::Info { tv, files }) = adb(&["info", "192.0.2.1"]) else {
            panic!("info");
        };
        assert_eq!((tv.host.as_str(), tv.port), ("192.0.2.1", 5555));
        assert_eq!((&files.dir, &files.key), (&here, &None));
        assert_eq!(files.stored_key(), here.join("atv-probe-adb-key.pem"));
        let Ok(Adb::Authorise { wait, name, .. }) = adb(&["authorise", "192.0.2.1"]) else {
            panic!("authorise");
        };
        assert_eq!((wait, name.as_str()), (60, "atv-probe"));
        let Ok(Adb::Shell {
            seconds,
            max_output,
            command,
            ..
        }) = adb(&["shell", "192.0.2.1", "dumpsys window"])
        else {
            panic!("shell");
        };
        assert_eq!((seconds, max_output), (10, 256));
        assert_eq!(command, ["dumpsys window"]);
        let Ok(Adb::Push {
            file, path, mode, ..
        }) = adb(&["push", "192.0.2.1", "test.bin", "/data/local/tmp/test.bin"])
        else {
            panic!("push");
        };
        assert_eq!(
            (file, path.as_str(), mode),
            (PathBuf::from("test.bin"), "/data/local/tmp/test.bin", 0o644)
        );
        assert!(matches!(
            adb(&["watch", "192.0.2.1"]),
            Ok(Adb::Watch { seconds: 60, .. })
        ));
        let Ok(Adb::Report { out, .. }) = adb(&["report", "192.0.2.1", "--out", "report"]) else {
            panic!("report");
        };
        assert_eq!(out, PathBuf::from("report"));
        for (name, args) in [
            ("foreground", &["foreground", "192.0.2.1"]),
            ("media", &["media", "192.0.2.1"]),
            ("inputs", &["inputs", "192.0.2.1"]),
            ("apps", &["apps", "192.0.2.1"]),
        ] {
            let parsed = match adb(args) {
                Ok(Adb::Foreground { .. }) => "foreground",
                Ok(Adb::Media { .. }) => "media",
                Ok(Adb::Inputs { .. }) => "inputs",
                Ok(Adb::Apps { .. }) => "apps",
                other => panic!("{name}: {other:?}"),
            };
            assert_eq!(parsed, name);
        }
    }

    #[test]
    fn adb_input_and_launch_take_what_to_show() {
        use adb::Command as Adb;
        use adb::input::Method;
        let methods = [
            (None, Method::Auto),
            (Some("auto"), Method::Auto),
            (Some("address"), Method::Address),
            // The name of version 0.10.0.
            (Some("passthrough"), Method::Address),
            (Some("tv-app"), Method::TvApp),
            (Some("key"), Method::Key),
        ];
        for (given, expected) in methods {
            let mut args = vec!["input", "192.0.2.1", "HDMI 2"];
            args.extend(given.iter().flat_map(|&name| ["--method", name]));
            let Ok(Adb::Input {
                tv, input, method, ..
            }) = adb(&args)
            else {
                panic!("{args:?}");
            };
            assert_eq!(
                (tv.host.as_str(), input.as_str(), method),
                ("192.0.2.1", "HDMI 2", expected)
            );
        }
        let Ok(Adb::Launch {
            package,
            activity,
            launcher,
            ..
        }) = adb(&["launch", "192.0.2.1", "com.example.tv"])
        else {
            panic!("launch");
        };
        assert_eq!(
            (package.as_str(), activity, launcher),
            ("com.example.tv", None, false)
        );
        let Ok(Adb::Launch {
            activity, launcher, ..
        }) = adb(&[
            "launch",
            "192.0.2.1",
            "com.example.tv",
            "--activity",
            "com.example.tv.Main",
            "--launcher",
        ])
        else {
            panic!("launch with options");
        };
        assert_eq!(
            (activity.as_deref(), launcher),
            (Some("com.example.tv.Main"), true)
        );
        for bad in [
            &["input", "192.0.2.1"][..],
            &["input", "192.0.2.1", "a/b", "--method", "magic"],
            &["launch", "192.0.2.1"],
        ] {
            assert!(adb(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn every_adb_helper_command_parses() {
        use adb::helper::Command as Helper;
        let helper = |args: &[&str]| {
            let mut all = vec!["helper"];
            all.extend_from_slice(args);
            match adb(&all) {
                Ok(adb::Command::Helper { command }) => Ok(command),
                Ok(other) => panic!("not a helper command: {other:?}"),
                Err(error) => Err(error),
            }
        };
        assert!(matches!(
            helper(&["info", "192.0.2.1"]),
            Ok(Helper::Info { .. })
        ));
        assert!(matches!(
            helper(&["inputs", "192.0.2.1"]),
            Ok(Helper::Inputs { .. })
        ));
        assert!(matches!(
            helper(&["remove", "192.0.2.1"]),
            Ok(Helper::Remove { .. })
        ));
        assert!(matches!(
            helper(&["apps", "192.0.2.1"]),
            Ok(Helper::Apps { banners: None, .. })
        ));
        assert!(matches!(
            helper(&["apps", "192.0.2.1", "--banners", "b"]),
            Ok(Helper::Apps { banners: Some(dir), .. }) if dir == std::path::Path::new("b")
        ));
        let Ok(Helper::Banner {
            package,
            activity,
            icon,
            out,
            ..
        }) = helper(&["banner", "192.0.2.1", "com.example.tv", "--out", "tv.png"])
        else {
            panic!("banner");
        };
        assert_eq!(
            (package.as_str(), activity, icon, out),
            ("com.example.tv", None, false, PathBuf::from("tv.png"))
        );
        assert!(matches!(
            helper(&[
                "banner", "192.0.2.1", "com.example.tv", "--out", "tv.png", "--icon",
                "--activity", "com.example.tv.Main"
            ]),
            Ok(Helper::Banner { icon: true, activity: Some(a), .. }) if a == "com.example.tv.Main"
        ));
        // Until Ctrl+C by default.
        assert!(matches!(
            helper(&["watch", "192.0.2.1"]),
            Ok(Helper::Watch {
                seconds: None,
                artwork: None,
                ..
            })
        ));
        let Ok(Helper::Watch {
            tv,
            seconds,
            artwork,
            files,
        }) = helper(&[
            "watch",
            "192.0.2.1",
            "--seconds",
            "600",
            "--artwork",
            "art",
            "--port",
            "5556",
            "--dir",
            "ids",
            "--key",
            "adbkey",
        ])
        else {
            panic!("watch");
        };
        assert_eq!((tv.port, seconds), (5556, Some(600)));
        assert_eq!(artwork, Some(PathBuf::from("art")));
        assert_eq!(files.dir, PathBuf::from("ids"));
        assert_eq!(files.key, Some(PathBuf::from("adbkey")));
        for bad in [
            &["banner", "192.0.2.1", "com.example.tv"][..],
            &["banner", "192.0.2.1", "--out", "tv.png"],
            &["watch", "192.0.2.1", "--seconds", "0"],
            &["watch", "192.0.2.1", "--seconds", "86401"],
            &["apps", "192.0.2.1", "--banners"],
            &["info"],
            &[],
        ] {
            assert!(helper(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn every_adb_command_takes_the_port_the_directory_and_a_key_file() {
        use adb::Command as Adb;
        for args in [
            &["info", "192.0.2.1"][..],
            &["authorise", "192.0.2.1"],
            &["shell", "192.0.2.1"],
            &["push", "192.0.2.1", "a", "/b"],
            &["watch", "192.0.2.1"],
            &["report", "192.0.2.1", "--out", "r"],
            &["foreground", "192.0.2.1"],
            &["media", "192.0.2.1"],
            &["inputs", "192.0.2.1"],
            &["apps", "192.0.2.1"],
            &["input", "192.0.2.1", "a/b/HW1"],
            &["launch", "192.0.2.1", "com.example.tv"],
        ] {
            let mut all = args.to_vec();
            all.extend(["--port", "5556", "--dir", "ids", "--key", "adbkey"]);
            if args[0] == "shell" {
                all.push("id");
            }
            let (tv, files) = match adb(&all) {
                Ok(
                    Adb::Info { tv, files }
                    | Adb::Authorise { tv, files, .. }
                    | Adb::Shell { tv, files, .. }
                    | Adb::Push { tv, files, .. }
                    | Adb::Watch { tv, files, .. }
                    | Adb::Report { tv, files, .. }
                    | Adb::Foreground { tv, files }
                    | Adb::Media { tv, files }
                    | Adb::Inputs { tv, files }
                    | Adb::Apps { tv, files }
                    | Adb::Input { tv, files, .. }
                    | Adb::Launch { tv, files, .. },
                ) => (tv, files),
                other => panic!("{args:?}: {other:?}"),
            };
            assert_eq!(tv.port, 5556, "{args:?}");
            assert_eq!(files.dir, PathBuf::from("ids"), "{args:?}");
            assert_eq!(files.key, Some(PathBuf::from("adbkey")), "{args:?}");
        }
    }

    #[test]
    fn adb_shell_takes_the_words_of_the_command_after_its_options() {
        use adb::Command as Adb;
        let Ok(Adb::Shell {
            seconds,
            max_output,
            command,
            ..
        }) = adb(&[
            "shell",
            "192.0.2.1",
            "--seconds",
            "60",
            "--max-output",
            "4096",
            "ls",
            "-l",
            "--color",
            "/data/local/tmp",
        ])
        else {
            panic!("shell");
        };
        assert_eq!((seconds, max_output), (60, 4096));
        assert_eq!(command, ["ls", "-l", "--color", "/data/local/tmp"]);
        for bad in [
            &["--seconds", "0", "id"][..],
            &["--seconds", "3601", "id"],
            &["--max-output", "0", "id"],
            &["--max-output", "4097", "id"],
            &[],
        ] {
            let mut all = vec!["shell", "192.0.2.1"];
            all.extend_from_slice(bad);
            assert!(adb(&all).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn adb_limits_and_modes_are_checked() {
        use adb::Command as Adb;
        for (ok, mode) in [
            ("755", 0o755),
            ("0o4755", 0o4755),
            ("0644", 0o644),
            ("0", 0),
        ] {
            assert!(
                matches!(
                    adb(&["push", "192.0.2.1", "a", "/b", "--mode", ok]),
                    Ok(Adb::Push { mode: m, .. }) if m == mode
                ),
                "{ok}"
            );
        }
        for bad in ["8", "17777", "rw", "", "0o", "-1"] {
            assert!(
                adb(&["push", "192.0.2.1", "a", "/b", "--mode", bad]).is_err(),
                "{bad}"
            );
        }
        for (args, ok) in [
            (&["authorise", "192.0.2.1", "--wait", "1"][..], true),
            (&["authorise", "192.0.2.1", "--wait", "3600"], true),
            (&["authorise", "192.0.2.1", "--wait", "0"], false),
            (&["authorise", "192.0.2.1", "--wait", "3601"], false),
            (&["watch", "192.0.2.1", "--seconds", "86400"], true),
            (&["watch", "192.0.2.1", "--seconds", "86401"], false),
            (&["info", "192.0.2.1", "--port", "65536"], false),
            (&["report", "192.0.2.1"], false),
            (&["push", "192.0.2.1", "a"], false),
            (&["info"], false),
        ] {
            assert_eq!(adb(args).is_ok(), ok, "{args:?}");
        }
        // `-v` is global.
        assert!(
            Cli::try_parse_from(["atv-probe", "adb", "info", "192.0.2.1", "-v"])
                .is_ok_and(|cli| cli.verbose)
        );
    }

    #[test]
    fn a_key_command_with_its_own_identity_files_parses() {
        let cli = Cli::try_parse_from([
            "atv-probe",
            "key",
            "192.0.2.1",
            "HOME",
            "--long",
            "--cert",
            "c.pem",
            "--key",
            "k.pem",
        ])
        .expect("parses");
        let Command::Key {
            host,
            code,
            long,
            hold,
            settle,
            identity,
        } = cli.command
        else {
            panic!("not the key command");
        };
        assert_eq!(
            (host.as_str(), code.as_str(), long, hold),
            ("192.0.2.1", "HOME", true, None)
        );
        assert_eq!(settle.duration(), androidtv_remote::session::START_SETTLE);
        assert_eq!(identity.key, std::path::PathBuf::from("k.pem"));
        assert_eq!(identity.cert, std::path::PathBuf::from("c.pem"));
    }

    #[test]
    fn settle_is_taken_in_milliseconds_up_to_five_seconds() {
        let Ok(Command::Key { settle, .. }) = key(&["--settle", "0"]) else {
            panic!("parses");
        };
        assert_eq!(settle.duration(), Duration::ZERO);
        let Ok(Command::Voice { settle, .. }) = voice_args(&["--settle", "5000"]) else {
            panic!("parses");
        };
        assert_eq!(settle.duration(), Duration::from_secs(5));
        let refused = key(&["--settle", "5001"]).expect_err("too long");
        assert_eq!(refused.kind(), clap::error::ErrorKind::ValueValidation);
        for command in ["connect", "app", "volume", "keys", "text"] {
            let mut args = vec!["atv-probe", command, "192.0.2.1"];
            if command == "app" {
                args.push("com.example.app");
            }
            if command == "text" {
                args.push("hello");
            }
            args.extend(["--settle", "750"]);
            assert!(Cli::try_parse_from(args).is_ok(), "{command}");
        }
    }

    fn app_args(app: &str, args: &[&str]) -> Result<app::Plan, String> {
        let mut all = vec!["atv-probe", "app", "192.0.2.1", app];
        all.extend_from_slice(args);
        let Command::App { app, launch, .. } = Cli::try_parse_from(all)
            .map_err(|e| e.kind().to_string())?
            .command
        else {
            panic!("not the app command");
        };
        app::Plan::new(&app, &launch).map_err(|e| e.to_string())
    }

    #[test]
    fn app_takes_the_fields_of_the_request_and_waits_5_s_by_default() {
        let plan = app_args("https://www.youtube.com/watch?v=abc", &[]).expect("parses");
        assert_eq!(
            plan.launch,
            androidtv_remote::session::AppLaunch::new("https://www.youtube.com/watch?v=abc")
        );
        assert_eq!((plan.dpad_up, plan.wait), (false, Duration::from_secs(5)));
        let plan = app_args(
            "https://www.youtube.com/watch?v=abc",
            &[
                "--package",
                "com.google.android.youtube.tv",
                "--play-store",
                "--start-playback",
                "--dpad-up",
                "--wait",
                "0",
            ],
        )
        .expect("parses");
        assert_eq!(
            plan.launch.package.as_deref(),
            Some("com.google.android.youtube.tv")
        );
        assert!(plan.launch.redirect_to_play_store && plan.launch.start_playback && plan.dpad_up);
        assert_eq!(plan.wait, Duration::ZERO);
    }

    #[test]
    fn app_play_store_needs_a_package() {
        let refused = app_args("com.example.app", &["--play-store"]).expect_err("refused");
        assert_eq!(
            refused,
            clap::error::ErrorKind::MissingRequiredArgument.to_string()
        );
    }

    #[test]
    fn app_full_with_a_link_needs_a_package() {
        let refused = app_args("https://www.youtube.com", &["--full"]).expect_err("refused");
        assert!(refused.contains("needs --package"), "{refused}");
        let plan = app_args("com.example.app", &["--full"]).expect("parses");
        assert_eq!(plan.launch.package.as_deref(), Some("com.example.app"));
        assert!(plan.launch.redirect_to_play_store && plan.launch.start_playback && plan.dpad_up);
    }

    #[test]
    fn app_waits_up_to_600_s() {
        assert!(app_args("com.example.app", &["--wait", "600"]).is_ok());
        for bad in ["601", "-1", "1.5"] {
            assert!(
                app_args("com.example.app", &["--wait", bad]).is_err(),
                "{bad}"
            );
        }
    }

    fn key(args: &[&str]) -> Result<Command, clap::Error> {
        let mut all = vec!["atv-probe", "key", "192.0.2.1", "VOLUME_DOWN"];
        all.extend_from_slice(args);
        Cli::try_parse_from(all).map(|cli| cli.command)
    }

    #[test]
    fn key_holds_from_1_to_10000_ms() {
        for (ok, millis) in [("1", 1), ("3000", 3000), ("10000", 10_000)] {
            let Ok(Command::Key { long, hold, .. }) = key(&["--hold", ok]) else {
                panic!("{ok} parses");
            };
            assert_eq!(held(long, hold), Some(Duration::from_millis(millis)));
        }
        for bad in ["0", "10001", "-1", "1.5", "long", ""] {
            assert!(key(&["--hold", bad]).is_err(), "{bad}");
        }
    }

    #[test]
    fn key_long_is_a_hold_of_800_ms_and_not_given_with_hold() {
        let Ok(Command::Key { long, hold, .. }) = key(&["--long"]) else {
            panic!("--long parses");
        };
        assert_eq!(held(long, hold), Some(Duration::from_millis(800)));
        let Ok(Command::Key { long, hold, .. }) = key(&[]) else {
            panic!("a short press parses");
        };
        assert_eq!(held(long, hold), None);
        let both = key(&["--long", "--hold", "1000"]).expect_err("refused");
        assert_eq!(both.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    fn voice_args(args: &[&str]) -> Result<Command, clap::Error> {
        let mut all = vec!["atv-probe", "voice", "192.0.2.1", "search.wav"];
        all.extend_from_slice(args);
        Cli::try_parse_from(all).map(|cli| cli.command)
    }

    fn plan_of(args: &[&str]) -> Result<voice::Plan, String> {
        let Command::Voice {
            rate,
            chunk,
            pace,
            legacy,
            voice_key,
            ptt,
            home,
            wait,
            repeat,
            pause,
            tail,
            ..
        } = voice_args(args).map_err(|e| e.to_string())?
        else {
            panic!("not the voice command");
        };
        voice_plan(
            rate, chunk, pace, legacy, voice_key, ptt, home, wait, repeat, pause, tail,
        )
        .map_err(|e| e.to_string())
    }

    #[test]
    fn voice_defaults_to_google_s_client() {
        let plan = plan_of(&[]).expect("parses");
        assert_eq!(
            plan.mode,
            voice::Mode::Raw {
                config: androidtv_remote::session::RawConfig::default(),
                pace: voice::Pace::Realtime
            }
        );
        assert_eq!(plan.trigger, voice::Trigger::Key(voice::VoiceKey::Search));
        assert_eq!(
            (plan.home, plan.wait, plan.repeat, plan.pause, plan.tail),
            (
                false,
                Duration::from_secs(2),
                1,
                Duration::from_secs(3),
                Duration::ZERO
            )
        );
    }

    #[test]
    fn voice_takes_every_option() {
        let plan = plan_of(&[
            "--rate",
            "8000",
            "--chunk",
            "320",
            "--pace",
            "fast",
            "--voice-key",
            "voice-assist",
            "--home",
            "--wait",
            "5000",
            "--repeat",
            "5",
            "--pause",
            "1000",
            "--tail",
            "3000",
            "--cert",
            "c.pem",
            "--key",
            "k.pem",
        ])
        .expect("parses");
        assert_eq!(
            plan.mode,
            voice::Mode::Raw {
                config: androidtv_remote::session::RawConfig::new(8_000, 320).expect("valid"),
                pace: voice::Pace::Fast
            }
        );
        assert_eq!(
            plan.trigger,
            voice::Trigger::Key(voice::VoiceKey::VoiceAssist)
        );
        assert!(plan.home);
        assert_eq!(plan.repeat, 5);
        assert_eq!(plan.tail, Duration::from_secs(3));
        let ptt = plan_of(&["--ptt", "--rate", "8000"]).expect("parses");
        assert_eq!(ptt.trigger, voice::Trigger::PushToTalk);
        assert_eq!(
            plan_of(&["--legacy"]).expect("parses").mode,
            voice::Mode::Legacy
        );
    }

    #[test]
    fn voice_refuses_what_the_tv_does_not_take() {
        for (args, why) in [
            (&["--rate", "44100"][..], "crashes"),
            (&["--rate", "32000"][..], "crashes"),
            (&["--rate", "22050"][..], "not one of"),
            (&["--chunk", "201"][..], "even"),
            (&["--chunk", "0"][..], "even"),
            (&["--chunk", "40000"][..], "even"),
            (&["--ptt", "--rate", "48000"][..], "divides 16000"),
            (&["--legacy", "--rate", "16000"][..], "cannot be used with"),
            (&["--legacy", "--tail", "100"][..], "cannot be used with"),
            (
                &["--ptt", "--voice-key", "assist"][..],
                "cannot be used with",
            ),
            (&["--repeat", "0"][..], "0"),
            (&["--wait", "0"][..], "0"),
            (&["--voice-key", "home"][..], "home"),
        ] {
            let error = plan_of(args).expect_err(why);
            assert!(error.contains(why), "{args:?}: {error}");
        }
    }

    #[test]
    fn connect_asks_for_push_to_talk_on_request() {
        let cli =
            Cli::try_parse_from(["atv-probe", "connect", "192.0.2.1", "--ptt"]).expect("parses");
        assert!(matches!(cli.command, Command::Connect { ptt: true, .. }));
    }

    fn cast(args: &[&str]) -> Result<Command, clap::Error> {
        let mut all = vec!["atv-probe", "cast", "192.0.2.1"];
        all.extend_from_slice(args);
        Cli::try_parse_from(all).map(|cli| cli.command)
    }

    #[test]
    fn cast_takes_volume_mute_seek_and_watch() {
        let Ok(Command::Cast {
            host,
            watch,
            seek,
            volume,
            mute,
        }) = cast(&[
            "--volume", "30", "--mute", "on", "--seek", "12.5", "--watch", "5",
        ])
        else {
            panic!("the arguments parse");
        };
        assert_eq!(host, "192.0.2.1");
        assert_eq!(watch, 5);
        assert_eq!(seek, Some(12.5));
        assert_eq!(volume, Some(30));
        assert_eq!(mute, Some(Switch::On));
    }

    #[test]
    fn cast_watches_for_20_seconds_and_sends_nothing_by_default() {
        let Ok(Command::Cast {
            watch,
            seek,
            volume,
            mute,
            ..
        }) = cast(&[])
        else {
            panic!("the arguments parse");
        };
        assert_eq!((watch, seek, volume, mute), (20, None, None, None));
    }

    #[test]
    fn cast_takes_the_volume_in_percent() {
        for ok in ["0", "100"] {
            assert!(cast(&["--volume", ok]).is_ok(), "{ok}");
        }
        for bad in ["101", "-1", "0.5", "half"] {
            assert!(cast(&["--volume", bad]).is_err(), "{bad}");
        }
    }

    #[test]
    fn cast_mutes_with_on_or_off() {
        assert!(matches!(
            cast(&["--mute", "off"]),
            Ok(Command::Cast {
                mute: Some(Switch::Off),
                ..
            })
        ));
        for bad in ["yes", "true", "1", ""] {
            assert!(cast(&["--mute", bad]).is_err(), "{bad}");
        }
    }

    fn volume_args(args: &[&str]) -> Result<volume::Plan, clap::Error> {
        let mut all = vec!["atv-probe", "volume", "192.0.2.1"];
        all.extend_from_slice(args);
        let Command::Volume {
            set,
            mute,
            adjust,
            times,
            watch,
            ..
        } = Cli::try_parse_from(all)?.command
        else {
            panic!("not the volume command");
        };
        Ok(volume_plan(set, mute, adjust, times, watch))
    }

    #[test]
    fn volume_only_reports_by_default() {
        let plan = volume_args(&[]).expect("parses");
        assert_eq!(
            (plan.set, plan.mute, plan.adjust, plan.times, plan.watch),
            (None, None, None, 1, Duration::ZERO)
        );
        assert_eq!(plan.report_wait, Duration::from_secs(3));
    }

    #[test]
    fn volume_takes_a_level_and_mute_together() {
        let plan = volume_args(&["--set", "12", "--mute", "off", "--watch", "30"]).expect("parses");
        assert_eq!(
            (plan.set, plan.mute, plan.watch),
            (Some(12), Some(false), Duration::from_secs(30))
        );
    }

    #[test]
    fn volume_steps_up_to_50_times() {
        let plan = volume_args(&["--adjust", "down", "--times", "50"]).expect("parses");
        assert_eq!((plan.adjust, plan.times), (Some(volume::Adjust::Down), 50));
        assert!(volume_args(&["--adjust", "mute"]).is_ok());
    }

    #[test]
    fn volume_refuses_what_does_not_fit_together() {
        for (args, kind) in [
            (
                &["--adjust", "up", "--set", "3"][..],
                clap::error::ErrorKind::ArgumentConflict,
            ),
            (
                &["--adjust", "up", "--mute", "on"][..],
                clap::error::ErrorKind::ArgumentConflict,
            ),
            (
                &["--times", "3"][..],
                clap::error::ErrorKind::MissingRequiredArgument,
            ),
            (
                &["--adjust", "up", "--times", "0"][..],
                clap::error::ErrorKind::ValueValidation,
            ),
            (
                &["--adjust", "up", "--times", "51"][..],
                clap::error::ErrorKind::ValueValidation,
            ),
            (
                &["--set", "-1"][..],
                clap::error::ErrorKind::UnknownArgument,
            ),
            (
                &["--set", "half"][..],
                clap::error::ErrorKind::ValueValidation,
            ),
            (
                &["--adjust", "left"][..],
                clap::error::ErrorKind::InvalidValue,
            ),
        ] {
            let error = volume_args(args).expect_err("refused");
            assert_eq!(error.kind(), kind, "{args:?}: {error}");
        }
        let toggles = volume_args(&["--adjust", "mute", "--times", "2"]).expect("parses");
        assert!(toggles.check().is_err());
    }

    #[test]
    fn keys_types_into_text_fields_by_default_and_takes_each_mode() {
        let mode = |args: &[&str]| {
            let mut all = vec!["atv-probe", "keys", "192.0.2.1"];
            all.extend_from_slice(args);
            match Cli::try_parse_from(all).map(|cli| cli.command) {
                Ok(Command::Keys { ime_mode, .. }) => Ok(ime_mode),
                Ok(other) => panic!("not keys: {other:?}"),
                Err(error) => Err(error.kind()),
            }
        };
        assert_eq!(mode(&[]), Ok(keys::ImeMode::Text));
        for (value, expected) in [
            ("text", keys::ImeMode::Text),
            ("type", keys::ImeMode::Type),
            ("key", keys::ImeMode::Key),
            ("off", keys::ImeMode::Off),
        ] {
            assert_eq!(mode(&["--ime-mode", value]), Ok(expected), "{value}");
        }
        assert_eq!(
            mode(&["--ime-mode", "on"]),
            Err(clap::error::ErrorKind::InvalidValue)
        );
    }

    #[test]
    fn text_waits_10_s_and_submits_on_request() {
        let parse = |args: &[&str]| {
            let mut all = vec!["atv-probe", "text", "192.0.2.1"];
            all.extend_from_slice(args);
            Cli::try_parse_from(all).map(|cli| cli.command)
        };
        let Ok(Command::Text {
            text, submit, wait, ..
        }) = parse(&["Café 😀"])
        else {
            panic!("parses");
        };
        assert_eq!((text.as_str(), submit, wait), ("Café 😀", false, 10));
        let Ok(Command::Text { submit, wait, .. }) = parse(&["abc", "--submit", "--wait", "60"])
        else {
            panic!("parses");
        };
        assert_eq!((submit, wait), (true, 60));
        for bad in [
            &["abc", "--wait", "0"][..],
            &["abc", "--wait", "601"][..],
            &[][..],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn cast_seeks_to_a_position_of_0_or_more_seconds() {
        assert_eq!(seconds("0"), Ok(0.0));
        assert_eq!(seconds("90.5"), Ok(90.5));
        for bad in ["-1", "NaN", "inf", "1:30", ""] {
            assert!(seconds(bad).is_err(), "{bad}");
        }
    }
}

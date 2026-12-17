//! `atv-probe` — tests whether an Android TV works with the protocol client of the driver.
//!
//! The tool is meant for devices the maintainers do not have. It prints a report that can be
//! pasted into an issue: it contains no keys and no pairing code, and shortens the MAC address.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod cast;
mod commands;
mod files;
mod wav;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Tests an Android TV with the Android TV Remote v2 protocol client.
///
/// Typical order: `discover`, `tls <host>`, `pair <host>`, `connect <host>`, `key <host> HOME`.
/// `cast <host>` tests the Google Cast receiver of the device and needs no pairing.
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
        /// Do not ask for text input state. The foreground app is then not reported.
        #[arg(long)]
        no_ime: bool,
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
        identity: IdentityFiles,
    },
    /// Send a spoken search to a paired TV: a voice session with the audio of a WAV file (PCM,
    /// 16-bit, 8 kHz, mono). Prints how long the TV takes to begin the session.
    Voice {
        /// Address or host name of the TV.
        host: String,
        /// WAV file with the spoken search.
        file: PathBuf,
        /// How long to wait for the TV to begin the voice session, in milliseconds.
        #[arg(long, default_value_t = 2000)]
        wait: u64,
        #[command(flatten)]
        identity: IdentityFiles,
    },
    /// Launch an app on a paired TV.
    App {
        /// Address or host name of the TV.
        host: String,
        /// App identifier (com.netflix.ninja) or link (https://…, market://…).
        app: String,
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
            no_ime,
            identity,
        } => commands::connect(&host, watch, voice, !no_ime, &identity).await,
        Command::Key {
            host,
            code,
            long,
            hold,
            identity,
        } => commands::key(&host, &code, held(long, hold), &identity).await,
        Command::App {
            host,
            app,
            identity,
        } => commands::app(&host, &app, &identity).await,
        Command::Voice {
            host,
            file,
            wait,
            identity,
        } => commands::voice(&host, &file, wait, &identity).await,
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
            eprintln!("  detail: {error:?}");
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
            identity,
        } = cli.command
        else {
            panic!("not the key command");
        };
        assert_eq!(
            (host.as_str(), code.as_str(), long, hold),
            ("192.0.2.1", "HOME", true, None)
        );
        assert_eq!(identity.key, std::path::PathBuf::from("k.pem"));
        assert_eq!(identity.cert, std::path::PathBuf::from("c.pem"));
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

    #[test]
    fn cast_seeks_to_a_position_of_0_or_more_seconds() {
        assert_eq!(seconds("0"), Ok(0.0));
        assert_eq!(seconds("90.5"), Ok(90.5));
        for bad in ["-1", "NaN", "inf", "1:30", ""] {
            assert!(seconds(bad).is_err(), "{bad}");
        }
    }
}

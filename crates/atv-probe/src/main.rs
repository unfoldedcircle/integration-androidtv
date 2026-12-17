//! `atv-probe` — tests whether an Android TV works with the protocol client of the driver.
//!
//! The tool is meant for devices the maintainers do not have. It prints a report that can be
//! pasted into an issue: it contains no keys and no pairing code, and shortens the MAC address.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod commands;
mod files;
mod wav;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

/// Tests an Android TV with the Android TV Remote v2 protocol client.
///
/// Typical order: `discover`, `tls <host>`, `pair <host>`, `connect <host>`, `key <host> HOME`.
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
        key: String,
        /// Hold the key for 0.8 seconds instead of a short press.
        #[arg(long)]
        long: bool,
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
            key,
            long,
            identity,
        } => commands::key(&host, &key, long, &identity).await,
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

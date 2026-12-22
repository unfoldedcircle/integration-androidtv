//! The menu action "Set up ADB for a TV" of the advanced setup (design D11 of the change
//! adb-features).
//!
//! The conversation says what network debugging means, asks for the port, and connects with the
//! TV's stored key or a new one. Only when the TV does not know the key is it offered, which makes
//! the TV show its dialog, at most [`MAX_OFFERS`] times. Then it connects once more without an
//! offer, to see that the TV keeps the key. This is the only place of the driver that offers a key.
//!
//! The conversation stores nothing: it returns the TV with its ADB member, and the SDK stores it.
//! Whatever else ends it leaves the stored TV as it is. Dropping it drops the attempt that runs,
//! which closes its connection.
//!
//! The log names the TV by its name and identifier, the port and the step; never the key or its
//! public form.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use adb_client::{Client, Error, ErrorKind, Key};
use tracing::{debug, info, warn};
use ucr_integration::i18n::{Args, Catalog};
use ucr_integration::setup::{Confirmation, Field, Form, InputValues, SetupError, SetupUi};

use crate::device::machine::ADB_ATTEMPT_LIMIT;
use crate::setup::search::{AdbOffer, PairingNetwork};
use crate::setup::texts::keys;
use crate::store::{Adb, DEFAULT_ADB_PORT, Tv};

/// The id of the menu action "Set up ADB for a TV".
pub const SETUP_ADB: &str = "setup_adb";

/// The oldest Android version ADB is offered for (decision 1 of the change adb-features).
pub const MIN_ANDROID: u32 = 11;

/// How long the user has to allow the key on the TV.
pub const OFFER_WAIT: Duration = Duration::from_secs(120);

/// How often the key is offered at most in one conversation: each offer shows a dialog on the TV.
pub const MAX_OFFERS: u32 = 3;

/// How long the TV gets to store the key it was just told to keep, before it is asked a second time
/// whether it knows it.
pub const KEEP_WAIT: Duration = Duration::from_secs(1);

/// The ids of the pages of the conversation.
pub mod page {
    /// What ADB means, the preparation on the TV, and the port.
    pub const SETUP: &str = "adb.setup";
    /// While the driver connects without offering the key.
    pub const CONNECTING: &str = "adb.connecting";
    /// While the TV shows its dialog.
    pub const ALLOW: &str = "adb.allow";
}

/// The ids of the fields of the page [`page::SETUP`].
pub mod field {
    /// What ADB means.
    pub const NOTE: &str = "adb_note";
    /// The preparation on the TV.
    pub const PREPARE: &str = "adb_prepare";
    /// The port of the TV's ADB service.
    pub const PORT: &str = "adb_port";
}

/// Whether ADB can be set up for the TV: it has Android [`MIN_ANDROID`] or newer, or did not tell
/// its version.
#[must_use]
pub fn applies(tv: &Tv) -> bool {
    let version = tv.os_version().trim();
    let digits = version.bytes().take_while(u8::is_ascii_digit).count();
    // A version that starts with no number, or an impossible one, is not known.
    version[..digits]
        .parse()
        .map_or(true, |major: u32| major >= MIN_ANDROID)
}

/// Why the first page shows again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The port is not a whole number from 1 to 65535.
    PortRange,
    /// Nothing answers as ADB at the port.
    Unreachable,
    /// The TV asks for TLS: wireless debugging with a pairing code.
    Tls,
    /// The key was not allowed on the TV.
    NotAllowed,
    /// The connection failed in another way.
    Failed,
}

impl Problem {
    /// The problem an attempt that ended with `error` is for the user.
    #[must_use]
    pub fn of(error: &Error) -> Self {
        match error.kind() {
            ErrorKind::ConnectionFailed => Self::Unreachable,
            ErrorKind::TlsRequired => Self::Tls,
            ErrorKind::NotAuthorised | ErrorKind::NotConfirmed => Self::NotAllowed,
            _ => Self::Failed,
        }
    }

    /// The key of its text.
    fn key(self) -> &'static str {
        match self {
            Self::PortRange => keys::ADB_PROBLEM_PORT_RANGE,
            Self::Unreachable => keys::ADB_PROBLEM_UNREACHABLE,
            Self::Tls => keys::ADB_PROBLEM_TLS,
            Self::NotAllowed => keys::ADB_PROBLEM_NOT_ALLOWED,
            Self::Failed => keys::ADB_PROBLEM_FAILED,
        }
    }
}

/// Whether an attempt with an offer ended because nobody allowed the key: the wait passed, or the
/// TV ended the connection that showed the dialog.
fn not_allowed(error: &Error) -> bool {
    matches!(
        error,
        Error::NotConfirmed(_)
            | Error::ConnectionClosed
            | Error::Io(io::ErrorKind::ConnectionReset)
    )
}

/// The setup of ADB for one TV: the network, the texts, and the name the TV stores with the key.
pub(crate) struct Conversation<'a, N> {
    pub network: &'a N,
    pub texts: &'a Catalog,
    pub key_name: String,
}

impl<N: PairingNetwork> Conversation<'_, N> {
    /// Sets ADB up for `tv` and returns it with the member `adb`: its stored key, or a new one, at
    /// the port the user entered, known to the TV.
    ///
    /// # Errors
    ///
    /// `AuthorizationError` after [`MAX_OFFERS`] dialogs without success, `Aborted` when the setup is
    /// aborted, `Other` when no key can be made.
    pub(crate) async fn action(&self, ui: &mut SetupUi, mut tv: Tv) -> Result<Tv, SetupError> {
        info!(tv = tv.name(), id = tv.id(), "ADB is to be set up");
        let mut port = tv.adb().map_or(DEFAULT_ADB_PORT, Adb::port);
        let mut input = ui.ask(self.form(tv.name(), port)).await?;
        // A stored key that does not load is replaced, as if there was none.
        let stored = tv
            .adb()
            .and_then(|adb| Some((adb.clone(), adb.load().ok()?)));
        let (stored, key) = match stored {
            Some((adb, key)) => (Some(adb), Arc::new(key)),
            None => (None, Arc::new(self.new_key(ui, tv.name()).await?)),
        };
        let mut offers = 0;
        loop {
            let problem = match entered_port(&input, port) {
                None => Problem::PortRange,
                Some(entered) => {
                    port = entered;
                    match self.authorise(ui, &tv, port, &key, &mut offers).await? {
                        Ok(()) => break,
                        Err(problem) => problem,
                    }
                }
            };
            info!(tv = tv.name(), port, ?problem, "ADB is not set up yet");
            if problem == Problem::NotAllowed && offers >= MAX_OFFERS {
                let text = self.texts.text(keys::ADB_GIVEN_UP);
                return Err(SetupError::authorization(text));
            }
            let args = Args::new().with("port", port.to_string());
            let problem = self.texts.format(problem.key(), &args);
            input = ui.ask_again(problem).await?;
        }
        info!(tv = tv.name(), id = tv.id(), port, "ADB is set up");
        tv.set_adb(Some(match stored {
            Some(adb) => adb.set_up_again(port),
            None => Adb::new(key.to_pkcs8_pem(), port),
        }));
        Ok(tv)
    }

    /// Makes sure that the TV knows the key at `port` and keeps it: at once if it does, else with
    /// the user's help. The inner `Err` is the problem the first page shows again with.
    async fn authorise(
        &self,
        ui: &mut SetupUi,
        tv: &Tv,
        port: u16,
        key: &Arc<Key>,
        offers: &mut u32,
    ) -> Result<Result<(), Problem>, SetupError> {
        match self.known(ui, tv, port, key, false).await? {
            Ok(()) => return Ok(Ok(())),
            Err(Problem::NotAllowed) => {}
            Err(problem) => return Ok(Err(problem)),
        }
        let mut once_only = false;
        while *offers < MAX_OFFERS {
            *offers += 1;
            let offer = AdbOffer {
                name: self.key_name.clone(),
                wait: OFFER_WAIT,
            };
            let address = tv.address().to_owned();
            let attempt = self
                .network
                .connect_adb(address, port, Arc::clone(key), Some(offer));
            let offered = async { close(attempt.await?).await };
            match ui
                .wait_for(self.allow_page(tv.name(), once_only), offered)
                .await?
            {
                Ok(()) => {
                    // The user allowed it: does the TV keep it?
                    let kept = self.known(ui, tv, port, key, true).await?;
                    if kept != Err(Problem::NotAllowed) {
                        return Ok(kept);
                    }
                    info!(tv = tv.name(), offers, "the TV does not keep the ADB key");
                    once_only = true;
                }
                Err(error) if not_allowed(&error) => {
                    info!(tv = tv.name(), offers, %error, "the ADB key was not allowed on the TV");
                    // The TV may have stored the key all the same: the answer to the dialog can
                    // reach another client's connection (design D11).
                    return self.known(ui, tv, port, key, false).await;
                }
                Err(error) => {
                    if error.kind() == ErrorKind::ConnectionFailed {
                        // The TV was not reached, so it showed no dialog.
                        *offers -= 1;
                    }
                    info!(tv = tv.name(), offers, %error, "the offer of the ADB key failed");
                    return Ok(Err(Problem::of(&error)));
                }
            }
        }
        Ok(Err(Problem::NotAllowed))
    }

    /// Whether the TV lets the driver in at `port` with the key, without an offer: nothing shows on
    /// the TV. `NotAllowed` if it does not know the key; with `just_allowed`, a TV that says so is
    /// asked once more after [`KEEP_WAIT`].
    async fn known(
        &self,
        ui: &mut SetupUi,
        tv: &Tv,
        port: u16,
        key: &Arc<Key>,
        just_allowed: bool,
    ) -> Result<Result<(), Problem>, SetupError> {
        let connect = || {
            let address = tv.address().to_owned();
            let attempt = self
                .network
                .connect_adb(address, port, Arc::clone(key), None);
            async {
                let opened = async { close(attempt.await?).await };
                tokio::time::timeout(ADB_ATTEMPT_LIMIT, opened)
                    .await
                    .unwrap_or(Err(Error::Timeout(ADB_ATTEMPT_LIMIT, "connecting")))
            }
        };
        let work = async {
            let mut result = connect().await;
            if just_allowed && result == Err(Error::NotAuthorised) {
                tokio::time::sleep(KEEP_WAIT).await;
                result = connect().await;
            }
            result
        };
        let result = ui.wait_for(self.connecting_page(tv.name()), work).await?;
        Ok(result.map_err(|error| {
            debug!(tv = tv.name(), port, %error, "ADB did not open the connection");
            Problem::of(&error)
        }))
    }

    /// A new key for the TV.
    async fn new_key(&self, ui: &mut SetupUi, name: &str) -> Result<Key, SetupError> {
        let made = ui.wait_for(self.connecting_page(name), self.network.generate_adb_key());
        made.await?.map_err(|error| {
            warn!(tv = name, %error, "no ADB key could be made");
            SetupError::other(Catalog::library().text("setup.error.unexpected"))
        })
    }

    /// The first page: what ADB means, the preparation on the TV, and the port.
    fn form(&self, name: &str, port: u16) -> Form {
        let texts = self.texts;
        let title = texts.text(keys::ADB_SETUP_TITLE);
        let note = texts.format(keys::ADB_SETUP_NOTE, &Args::new().with("name", name));
        let port = Field::number(field::PORT, texts.text(keys::ADB_SETUP_PORT), port)
            .min(1)
            .max(u16::MAX)
            .steps(1)
            .decimals(0);
        Form::new(title.clone())
            .id(page::SETUP)
            .field(Field::label(field::NOTE, title, note))
            .field(Field::label(
                field::PREPARE,
                texts.text(keys::ADB_SETUP_PREPARE_LABEL),
                texts.text(keys::ADB_SETUP_PREPARE),
            ))
            .field(port)
    }

    /// The page while the driver connects without an offer, and while the key is made.
    fn connecting_page(&self, name: &str) -> Confirmation {
        let args = Args::new().with("name", name);
        Confirmation::new(self.texts.text(keys::ADB_CONNECTING_TITLE))
            .id(page::CONNECTING)
            .message(self.texts.format(keys::ADB_CONNECTING_MESSAGE, &args))
    }

    /// The page while the TV shows its dialog; `once_only`: the TV allowed the key and did not keep
    /// it.
    fn allow_page(&self, name: &str, once_only: bool) -> Confirmation {
        let args = Args::new().with("name", name);
        let page = Confirmation::new(self.texts.text(keys::ADB_ALLOW_TITLE))
            .id(page::ALLOW)
            .message(self.texts.format(keys::ADB_ALLOW_MESSAGE, &args));
        if once_only {
            page.error(self.texts.text(keys::ADB_ALLOW_ONCE_ONLY))
        } else {
            page
        }
    }
}

/// Closes a connection that was opened only to see whether the TV lets the driver in.
async fn close(client: Client) -> Result<(), Error> {
    client.close().await;
    Ok(())
}

/// The port of the page, a whole number from 1 to 65535, also written as `5555.0`; `shown` when the
/// page sent none.
fn entered_port(input: &InputValues, shown: u16) -> Option<u16> {
    let Some(value) = input.get(field::PORT) else {
        return Some(shown);
    };
    let value = value.trim();
    let value = value.strip_suffix(".0").unwrap_or(value);
    value.parse().ok().filter(|port| *port != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adb_is_offered_for_android_11_or_newer_or_an_unknown_version() {
        let mut tv = Tv::new("AABBCCDDEEFF");
        assert!(applies(&tv), "unknown");
        for (version, expected) in [
            ("9", false),
            ("10", false),
            ("8.0.0", false),
            ("7.1.2", false),
            ("11", true),
            (" 12 ", true),
            ("12L", true),
            ("14", true),
            ("REL", true),
        ] {
            tv.set_os_version(version);
            assert_eq!(applies(&tv), expected, "{version:?}");
        }
    }

    #[test]
    fn the_port_is_a_whole_number_from_1_to_65535() {
        let entered = |value: &str| entered_port(&[(field::PORT, value)].into_iter().collect(), 9);
        for (value, port) in [
            ("5555", 5555),
            (" 42481 ", 42481),
            ("1.0", 1),
            ("65535", 65535),
        ] {
            assert_eq!(entered(value), Some(port), "{value:?}");
        }
        for value in ["0", "70000", "-1", "5555.5", "", "adb"] {
            assert_eq!(entered(value), None, "{value:?}");
        }
        assert_eq!(entered_port(&InputValues::default(), 9), Some(9));
    }

    #[test]
    fn each_error_is_the_problem_of_the_design() {
        let problem = |error: Error| Problem::of(&error);
        let refused = || Error::Io(io::ErrorKind::ConnectionRefused);
        assert_eq!(problem(refused()), Problem::Unreachable);
        assert_eq!(
            problem(Error::Timeout(ADB_ATTEMPT_LIMIT, "connecting")),
            Problem::Unreachable
        );
        assert_eq!(problem(Error::TlsRequired), Problem::Tls);
        assert_eq!(problem(Error::NotAuthorised), Problem::NotAllowed);
        assert_eq!(
            problem(Error::Lost(Box::new(Error::ConnectionClosed))),
            Problem::Failed
        );
        // The end of an offer: the wait passed, or the TV ended the connection of the dialog.
        assert!(not_allowed(&Error::NotConfirmed(OFFER_WAIT)));
        assert!(not_allowed(&Error::ConnectionClosed));
        assert!(!not_allowed(&refused()));
        assert!(!not_allowed(&Error::TlsRequired));
    }
}

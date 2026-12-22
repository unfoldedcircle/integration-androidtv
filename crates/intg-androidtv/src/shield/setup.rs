//! The pairing of a SHIELD's apps in the setup (design D7 and D8 of the change shield-apps): after
//! the Android TV pairing of a TV that reports the manufacturer NVIDIA, and in the menu action
//! "Pair the apps of a SHIELD" for a configured one.
//!
//! The conversation connects to the SHIELD's app service at the TV's address, asks it for a code,
//! takes the code the user reads on the TV (a new code after a wrong, expired or replaced one, at
//! most [`MAX_CODES`]), and reads the list of apps into the TV's directory of the data directory.
//! A failure never costs the TV: the user continues without the installed apps.
//!
//! The log names the TV by its name and identifier and the step; never the code, the client
//! identifier, the key or the certificate. Dropping a call drops the client, which closes its
//! connection.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::path::Path;
use std::time::{Duration, SystemTime};

use shield_remote::{Client, Error, Event, PairingFailure, Services};
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};
use tracing::{debug, info, warn};
use ucr_integration::Text;
use ucr_integration::i18n::{Args, Catalog};
use ucr_integration::setup::{Confirmation, Field, Form, SetupError, SetupUi};

use super::keeper;
use crate::installed::file;
use crate::installed::list::InstalledApps;
use crate::setup::search::PairingNetwork;
use crate::setup::texts::keys;
use crate::store::{ShieldPairing, Tv};

/// The manufacturer a SHIELD reports (the profile `NVIDIA_SHIELD.json`).
pub const NVIDIA: &str = "NVIDIA";

/// The most codes the SHIELD shows for one pairing (design D7); each lives 60 seconds.
pub const MAX_CODES: usize = 5;

/// What the code field accepts: the six digits the SHIELD shows.
pub const CODE_PATTERN: &str = "^[0-9]{6}$";

/// How long the setup reads the list of apps after the pairing, and later the banners (design
/// D7). What is not read then is read at the next connection.
pub const READ_LIMIT: Duration = Duration::from_secs(30);

/// The id of the menu action "Pair the apps of a SHIELD" (design D8).
pub const PAIR_SHIELD: &str = "pair_shield";

/// The ids of the pages of the conversation.
pub mod page {
    /// The offer of the advanced setup.
    pub const OFFER: &str = "shield.offer";
    /// While the SHIELD is asked for a code.
    pub const CONNECTING: &str = "shield.connecting";
    /// The code the SHIELD shows.
    pub const CODE: &str = "shield.code";
    /// While the list of apps is read.
    pub const READING: &str = "shield.reading";
    /// After a failure: continue without the installed apps.
    pub const FAILED: &str = "shield.failed";
}

/// The ids of the fields of the conversation.
pub mod field {
    /// The note of the offer page.
    pub const OFFER_NOTE: &str = "shield_note";
    /// The checkbox of the offer page.
    pub const APPS: &str = "shield_apps";
    /// The note of the code page.
    pub const CODE_NOTE: &str = "shield_info";
    /// The code.
    pub const CODE: &str = "shield_code";
}

/// Whether the TV is a SHIELD: it reports the manufacturer NVIDIA.
#[must_use]
pub fn is_shield(tv: &Tv) -> bool {
    tv.manufacturer().trim().eq_ignore_ascii_case(NVIDIA)
}

/// Why a SHIELD pairing failed, as the page after it names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The SHIELD's service did not answer, or the connection ended.
    Unreachable,
    /// The SHIELD does not offer its apps.
    NoApps,
    /// The SHIELD refused the pairing.
    Refused,
    /// [`MAX_CODES`] codes did not pair it.
    TooMany,
}

impl Failure {
    /// The failure an error of the protocol crate stands for.
    #[must_use]
    pub fn of(error: &Error) -> Self {
        match error {
            Error::ServiceNotOffered(_) => Self::NoApps,
            Error::Pairing(PairingFailure::NoAnswer(_)) => Self::Unreachable,
            Error::Pairing(_) | Error::NotPaired => Self::Refused,
            _ => Self::Unreachable,
        }
    }

    /// The key of its text.
    fn key(self) -> &'static str {
        match self {
            Self::Unreachable => keys::SHIELD_REASON_UNREACHABLE,
            Self::NoApps => keys::SHIELD_REASON_NO_APPS,
            Self::Refused => keys::SHIELD_REASON_REFUSED,
            Self::TooMany => keys::SHIELD_REASON_TOO_MANY,
        }
    }
}

/// The SHIELD pairing of one setup: the network, the texts, the client name the SHIELD shows,
/// and the data directory, where the list of apps is kept.
pub(crate) struct Conversation<'a, N> {
    pub network: &'a N,
    pub texts: &'a Catalog,
    pub client_name: &'a str,
    pub data_dir: Option<&'a Path>,
}

/// What the code page got: a code, or the end of the shown code, or the end of the connection.
enum Asked {
    Code(String),
    Ended(PairingFailure),
    Closed(Error),
}

impl<N: PairingNetwork> Conversation<'_, N> {
    /// After the Android TV pairing (design D7): a TV that reports NVIDIA is paired for its apps,
    /// unless the user leaves them out in the advanced setup. Returns the TV with the SHIELD
    /// pairing, or without one when the apps are left out or the user continues after a failure.
    /// Another TV is returned as it is, and nothing is connected for it.
    ///
    /// # Errors
    ///
    /// `Aborted` when the setup is aborted, or the user declines to continue after a failure.
    pub(crate) async fn after_pairing(
        &self,
        ui: &mut SetupUi,
        mut tv: Tv,
    ) -> Result<Tv, SetupError> {
        if !is_shield(&tv) {
            return Ok(tv);
        }
        if ui.expert() && !self.offer(ui).await? {
            info!(
                tv = tv.name(),
                id = tv.id(),
                "the SHIELD's apps are left out"
            );
            tv.set_shield(None);
            return Ok(tv);
        }
        match self.pair(ui, &tv).await? {
            Ok(pairing) => Ok(with_pairing(tv, pairing)),
            Err(failure) => {
                self.failed(ui, tv.name(), failure).await?;
                tv.set_shield(None);
                Ok(tv)
            }
        }
    }

    /// The menu action "Pair the apps of a SHIELD" for a configured TV (design D8): the pairing
    /// at its stored address, with its client identifier if it has one. Returns the TV with the
    /// new pairing and without the mark, or `None` when the user continues after a failure.
    ///
    /// # Errors
    ///
    /// `Other` with the text that the TV is not a SHIELD that offers its apps, for a TV that does
    /// not report NVIDIA or whose service does not offer the apps; `Aborted` when the setup is
    /// aborted or the user declines to continue after a failure.
    pub(crate) async fn action(&self, ui: &mut SetupUi, tv: Tv) -> Result<Option<Tv>, SetupError> {
        if !is_shield(&tv) {
            info!(
                tv = tv.name(),
                id = tv.id(),
                "the TV chosen to pair the apps of a SHIELD is not one"
            );
            return Err(self.not_shield(tv.name()));
        }
        match self.pair(ui, &tv).await? {
            Ok(pairing) => Ok(Some(with_pairing(tv, pairing))),
            Err(Failure::NoApps) => Err(self.not_shield(tv.name())),
            Err(failure) => {
                self.failed(ui, tv.name(), failure).await?;
                Ok(None)
            }
        }
    }

    /// The offer of the advanced setup: whether the user keeps the checkbox.
    async fn offer(&self, ui: &mut SetupUi) -> Result<bool, SetupError> {
        let texts = self.texts;
        let title = texts.text(keys::SHIELD_OFFER_TITLE);
        let note = Field::label(
            field::OFFER_NOTE,
            title.clone(),
            texts.text(keys::SHIELD_OFFER_NOTE),
        );
        let apps = Field::checkbox(field::APPS, texts.text(keys::SHIELD_OFFER_LABEL), true);
        let form = Form::new(title).id(page::OFFER).field(note).field(apps);
        Ok(ui.ask(form).await?.checked(field::APPS))
    }

    /// Pairs the SHIELD's apps and reads its list (design D7 steps 3 to 5). The inner `Err` is a
    /// failure the user can continue after.
    async fn pair(
        &self,
        ui: &mut SetupUi,
        tv: &Tv,
    ) -> Result<Result<ShieldPairing, Failure>, SetupError> {
        let name = tv.name();
        info!(tv = name, id = tv.id(), "the SHIELD's apps are paired");
        let client_id = match tv.shield() {
            Some(pairing) => pairing.client_id().to_owned(),
            None => shield_remote::new_client_id().map_err(|error| {
                warn!(%error, "no client identifier could be made for a SHIELD pairing");
                SetupError::other(Catalog::library().text("setup.error.unexpected"))
            })?,
        };
        let connect = self
            .network
            .connect_shield(tv.address().to_owned(), self.client_name.to_owned());
        let started = async move {
            let client = connect.await?;
            if !client.info().access.services.contains(Services::APPS) {
                return Err(Error::ServiceNotOffered("apps"));
            }
            let events = client.events();
            client.request_code().await?;
            Ok((client, events))
        };
        let (client, mut events) = match ui.wait_for(self.connecting(name), started).await? {
            Ok(started) => started,
            Err(error) => return Ok(Err(self.failure(tv, "asking for a code", &error))),
        };
        let args = Args::new().with("name", name);
        let form = self.code_form(&args);
        let mut again: Option<Text> = None;
        let mut codes = 1;
        let identity = loop {
            let asked = {
                let question = async {
                    match again.take() {
                        None => ui.ask(form.clone()).await,
                        Some(message) => ui.ask_again(message).await,
                    }
                };
                tokio::select! {
                    input = question => {
                        Asked::Code(input?.get(field::CODE).unwrap_or_default().trim().to_owned())
                    }
                    failure = ended(&mut events) => Asked::Ended(failure),
                    reason = client.closed() => Asked::Closed(reason),
                }
            };
            let failure = match asked {
                Asked::Code(code) => match client.send_code(&code, &client_id).await {
                    Ok(identity) => break identity,
                    Err(Error::Pairing(failure)) if failure.can_retry() => failure,
                    // No code is shown any more: it ended while the user typed it.
                    Err(Error::InvalidRequest(_)) => {
                        ended_before(&mut events).unwrap_or(PairingFailure::WrongCode)
                    }
                    Err(error) => return Ok(Err(self.failure(tv, "sending the code", &error))),
                },
                Asked::Ended(failure) => failure,
                Asked::Closed(reason) => {
                    return Ok(Err(self.failure(tv, "waiting for the code", &reason)));
                }
            };
            info!(tv = name, reason = %failure, codes, "the SHIELD did not take the code");
            if codes >= MAX_CODES {
                return Ok(Err(Failure::TooMany));
            }
            codes += 1;
            events = client.events();
            let requests = client.requests();
            let request = async move { requests.request_code().await };
            if let Err(error) = ui.wait_for(self.connecting(name), request).await? {
                return Ok(Err(self.failure(tv, "asking for a new code", &error)));
            }
            again = Some(self.texts.format(retry_key(&failure), &args));
        };
        let pairing = ShieldPairing::new(
            client_id,
            identity.certificate_pem(),
            identity.private_key_pem(),
            client.info().tls.fingerprint,
        );
        info!(tv = name, id = tv.id(), "the SHIELD is paired for its apps");
        self.read(ui, &client, tv).await?;
        client.close().await;
        Ok(Ok(pairing))
    }

    /// Reads the SHIELD's list of apps within [`READ_LIMIT`] and keeps it in the TV's directory
    /// (design D4, D7). A list that cannot be read keeps the pairing: it is read at the next
    /// connection.
    async fn read(&self, ui: &mut SetupUi, client: &Client, tv: &Tv) -> Result<(), SetupError> {
        let args = Args::new().with("name", tv.name());
        let page = Confirmation::new(self.texts.text(keys::SHIELD_READING_TITLE))
            .id(page::READING)
            .message(self.texts.format(keys::SHIELD_READING_MESSAGE, &args));
        let requests = client.requests();
        let dir = self.data_dir.and_then(|data| keeper::dir_of(data, tv.id()));
        let (name, id) = (tv.name().to_owned(), tv.id().to_owned());
        let work = async move {
            let list = match tokio::time::timeout(READ_LIMIT, requests.apps()).await {
                Ok(Ok(list)) => list,
                Ok(Err(error)) => {
                    info!(tv = name, %error, "the SHIELD's apps were not read: they are read at the next connection");
                    return;
                }
                Err(_) => {
                    info!(
                        tv = name,
                        "the SHIELD's apps were not read in time: they are read at the next connection"
                    );
                    return;
                }
            };
            let apps = InstalledApps::from(&list);
            info!(
                tv = name,
                id,
                apps = apps.len(),
                "the SHIELD's apps are read"
            );
            let Some(dir) = dir else {
                debug!(
                    tv = name,
                    "no data directory: the SHIELD's apps are not kept"
                );
                return;
            };
            let kept =
                tokio::task::spawn_blocking(move || file::store(&dir, &apps, SystemTime::now()))
                    .await;
            match kept {
                Ok(Ok(())) => debug!(tv = name, "the SHIELD's apps are kept"),
                Ok(Err(error)) => warn!(tv = name, %error, "the SHIELD's apps could not be kept"),
                Err(error) => warn!(tv = name, %error, "the SHIELD's apps could not be kept"),
            }
        };
        ui.wait_for(page, work).await
    }

    /// The page after a failure, with its reason: continue without the installed apps.
    ///
    /// # Errors
    ///
    /// `Aborted` when the user declines.
    async fn failed(
        &self,
        ui: &mut SetupUi,
        name: &str,
        failure: Failure,
    ) -> Result<(), SetupError> {
        info!(tv = name, ?failure, "the SHIELD's apps could not be paired");
        let page = Confirmation::new(self.texts.text(keys::SHIELD_FAILED_TITLE))
            .id(page::FAILED)
            .message(self.failed_message(name, failure));
        ui.confirm(page).await
    }

    /// The message of the page after a failure, in every language with the reason in that
    /// language.
    fn failed_message(&self, name: &str, failure: Failure) -> Text {
        let texts = self.texts;
        let reason = texts.text(failure.key());
        let english = reason.get("en").unwrap_or_default();
        let languages = texts.languages().into_iter().chain(["en"]);
        languages.fold(Text::default(), |message, language| {
            let args = Args::new()
                .with("name", name)
                .with("reason", reason.get(language).unwrap_or(english));
            let text = texts.format(keys::SHIELD_FAILED_MESSAGE, &args);
            match text.get(language) {
                Some(text) => message.with(language, text),
                None => message,
            }
        })
    }

    /// The error of a TV that is not a SHIELD that offers its apps.
    fn not_shield(&self, name: &str) -> SetupError {
        let args = Args::new().with("name", name);
        SetupError::other(self.texts.format(keys::ERROR_NOT_SHIELD, &args))
    }

    /// The failure of an error in a step, logged.
    fn failure(&self, tv: &Tv, step: &str, error: &Error) -> Failure {
        let failure = Failure::of(error);
        info!(tv = tv.name(), id = tv.id(), step, %error, "the SHIELD pairing failed");
        failure
    }

    /// The page while the SHIELD is asked for a code.
    fn connecting(&self, name: &str) -> Confirmation {
        let args = Args::new().with("name", name);
        Confirmation::new(self.texts.text(keys::SHIELD_CONNECTING_TITLE))
            .id(page::CONNECTING)
            .message(self.texts.format(keys::SHIELD_CONNECTING_MESSAGE, &args))
    }

    /// The page of the code the SHIELD shows.
    fn code_form(&self, args: &Args) -> Form {
        let texts = self.texts;
        let title = texts.text(keys::SHIELD_CODE_TITLE);
        let note = Field::label(
            field::CODE_NOTE,
            title.clone(),
            texts.format(keys::SHIELD_CODE_NOTE, args),
        );
        let code =
            Field::text(field::CODE, texts.text(keys::SHIELD_CODE_LABEL)).pattern(CODE_PATTERN);
        Form::new(title).id(page::CODE).field(note).field(code)
    }
}

/// The TV with a new SHIELD pairing, without the mark; the option for the Play Store on for a TV
/// that had none (design D8).
fn with_pairing(mut tv: Tv, pairing: ShieldPairing) -> Tv {
    if tv.shield().is_none() {
        tv.options_mut().store_fallback = true;
    }
    tv.set_shield(Some(pairing));
    tv
}

/// The key of the text that asks for the new code after `failure`.
fn retry_key(failure: &PairingFailure) -> &'static str {
    match failure {
        PairingFailure::Expired => keys::SHIELD_CODE_EXPIRED,
        PairingFailure::Replaced => keys::SHIELD_CODE_REPLACED,
        _ => keys::SHIELD_CODE_WRONG,
    }
}

/// Waits until the shown code ends: it expired, or another client asked for a code.
async fn ended(events: &mut broadcast::Receiver<Event>) -> PairingFailure {
    loop {
        match events.recv().await {
            Ok(Event::PairingEnded(failure)) => return failure,
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            // The client keeps the sender while it lives: not before it is dropped.
            Err(RecvError::Closed) => std::future::pending::<()>().await,
        }
    }
}

/// How the shown code ended, if the SHIELD said so already.
fn ended_before(events: &mut broadcast::Receiver<Event>) -> Option<PairingFailure> {
    loop {
        match events.try_recv() {
            Ok(Event::PairingEnded(failure)) => return Some(failure),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty | TryRecvError::Closed) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::texts::catalog;

    #[test]
    fn a_shield_is_a_tv_that_reports_nvidia() {
        let mut tv = Tv::new("AABBCCDDEEFF");
        assert!(!is_shield(&tv));
        for manufacturer in ["NVIDIA", "nvidia", " Nvidia "] {
            tv.set_manufacturer(manufacturer);
            assert!(is_shield(&tv), "{manufacturer}");
        }
        tv.set_manufacturer("Google");
        assert!(!is_shield(&tv));
    }

    #[test]
    fn each_error_has_the_reason_of_the_design() {
        let lost = Error::Lost(Box::new(Error::ConnectionClosed));
        assert_eq!(Failure::of(&lost), Failure::Unreachable);
        assert_eq!(Failure::of(&Error::ConnectionClosed), Failure::Unreachable);
        assert_eq!(
            Failure::of(&Error::ServiceNotOffered("apps")),
            Failure::NoApps
        );
        let refused = Error::Pairing(PairingFailure::Failed(3, "no".to_owned()));
        assert_eq!(Failure::of(&refused), Failure::Refused);
        let silent = Error::Pairing(PairingFailure::NoAnswer(Duration::from_secs(10)));
        assert_eq!(Failure::of(&silent), Failure::Unreachable);
    }

    #[test]
    fn a_new_code_says_why() {
        assert_eq!(
            retry_key(&PairingFailure::WrongCode),
            keys::SHIELD_CODE_WRONG
        );
        assert_eq!(
            retry_key(&PairingFailure::Expired),
            keys::SHIELD_CODE_EXPIRED
        );
        assert_eq!(
            retry_key(&PairingFailure::Replaced),
            keys::SHIELD_CODE_REPLACED
        );
    }

    #[test]
    fn the_message_after_a_failure_has_the_reason_in_each_language() {
        let texts = catalog().expect("a catalog");
        let network = crate::setup::search::SetupNetwork::new();
        let conversation = Conversation {
            network: &network,
            texts: &texts,
            client_name: "test",
            data_dir: None,
        };
        let message = conversation.failed_message("Living room", Failure::TooMany);
        let english = message.get("en").expect("English");
        assert!(
            english.starts_with(
                "The installed apps of Living room could not be set up: Too many wrong codes. "
            ),
            "{english}"
        );
        let german = message.get("de_DE").expect("German");
        assert!(german.contains(": Zu viele falsche Codes. "), "{german}");
        let french = message.get("fr_FR").expect("French");
        assert!(french.contains(" : Trop de codes erronés. "), "{french}");
    }

    #[test]
    fn a_new_pairing_turns_the_option_for_the_play_store_on() {
        let fingerprint = "00".repeat(32).parse().expect("a fingerprint");
        let pairing = ShieldPairing::new("0123456789abcdef", "certificate", "key", fingerprint);
        let mut tv = Tv::new("AABBCCDDEEFF");
        tv.options_mut().store_fallback = false;
        let tv = with_pairing(tv, pairing.clone());
        assert!(tv.options().store_fallback);
        // A TV paired before keeps its choice.
        let mut again = tv.clone();
        again.options_mut().store_fallback = false;
        let again = with_pairing(again, pairing);
        assert!(!again.options().store_fallback);
    }
}

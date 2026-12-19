//! The pairing conversation of the setup (design D5, D6 and D8 of the change setup-flow): the
//! start of a pairing, the code the TV shows, the reading of the TV after it, the pairing of a
//! SHIELD's apps after it (design D7 of the change shield-apps), the TV that is stored, and "pair
//! again", which leaves the SHIELD pairing as it is.
//!
//! The code is never logged; the log names the TV by its name and identifier and the step.
//! Dropping a call drops the pairing, which closes its connection.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::identity::GeneratedIdentity;
use androidtv_remote::pairing::Pairing;
use androidtv_remote::session::CONNECT_TIMEOUT;
use androidtv_remote::{DeviceCertificate, Error};
use tracing::{debug, info, warn};
use ucr_integration::config::DeviceConfig;
use ucr_integration::i18n::{Args, Catalog};
use ucr_integration::setup::{Confirmation, Field, Form, SetupError, SetupUi};

use super::TvSetup;
use super::search::{
    DeviceRead, Found, IDENTIFY_LIMIT, PairingNetwork, client_name_error, identify_all,
    identity_error,
};
use super::texts::keys;
use crate::store::{StoredIdentity, Tv};

/// How long the start of a pairing may take, up to the code on the TV: connecting and the
/// exchange (`device-pairing`, parity with the Python driver's 20 seconds).
pub const START_LIMIT: Duration = Duration::from_secs(20);

/// The most codes a user can enter for one pairing.
pub const MAX_CODES: usize = 10;

/// What the code field accepts: six hexadecimal characters.
pub const CODE_PATTERN: &str = "^[0-9A-Fa-f]{6}$";

/// The ids of the pages of the conversation.
pub mod page {
    /// While the pairing starts.
    pub const CONNECTING: &str = "pairing";
    /// The code the TV shows.
    pub const CODE: &str = "code";
    /// While the TV is read after the pairing.
    pub const READING: &str = "reading";
    /// While the identity of a new pairing is made.
    pub const PREPARING: &str = "preparing";
}

/// The ids of the fields of the code page.
pub mod field {
    /// The note.
    pub const INFO: &str = "info";
    /// The code.
    pub const PIN: &str = "pin";
}

/// The id of the menu action "pair again".
pub const PAIR_AGAIN: &str = "pair_again";

/// Pairs the TV the user chose (D5, D6) and returns it as it is stored: from its stored record
/// when its identifier is configured, else new with the name of its certificate. A TV that
/// reports NVIDIA is then paired for its SHIELD apps (design D7 of the change shield-apps).
pub(crate) async fn pair<N: PairingNetwork>(
    setup: &TvSetup<N>,
    ui: &mut SetupUi,
    found: Found,
) -> Result<Tv, SetupError> {
    let texts = &setup.texts;
    info!(
        tv = found.name(),
        id = found.id(),
        client_name = found.client_name(),
        "a pairing starts"
    );
    debug!(
        tv = found.name(),
        address = found.address(),
        "the TV of the pairing"
    );
    let start = setup.network.start_pairing(
        found.address().to_owned(),
        Arc::clone(found.identity()),
        found.client_name().to_owned(),
        START_LIMIT,
    );
    let mut pairing = ui
        .wait_for(connecting(texts, found.name()), limited(start))
        .await?
        .map_err(|error| start_error(texts, found.name(), &error))?;
    let certificate = enter_code(texts, ui, &mut pairing, found.name()).await?;
    drop(pairing);
    if certificate.device_id() != found.id() {
        warn!(tv = found.name(), id = found.id(), other = %certificate.device_id(), "another TV answered at the address");
        return Err(SetupError::other(texts.text(keys::ERROR_OTHER_TV)));
    }
    info!(tv = found.name(), id = found.id(), "the TV is paired");
    let read = read(setup, ui, found.address(), found.identity(), found.name()).await?;
    let stored = setup
        .devices
        .all()
        .into_iter()
        .find(|tv| tv.matches(found.id()));
    let tv = stored.unwrap_or_else(|| {
        let mut tv = Tv::new(found.id());
        tv.set_name(found.name());
        tv
    });
    let tv = paired(setup, tv, found.address(), found.identity(), read);
    setup
        .shield(found.client_name())
        .after_pairing(ui, tv)
        .await
}

/// Pairs a configured TV again (D8): a new identity, the pairing at the stored address if the
/// TV answers there, else at the address where a search finds it. Name, options and entities
/// are kept.
pub(crate) async fn pair_again<N: PairingNetwork>(
    setup: &TvSetup<N>,
    ui: &mut SetupUi,
    tv: Tv,
) -> Result<Tv, SetupError> {
    let texts = &setup.texts;
    let client_name = setup
        .client_name
        .as_deref()
        .map_err(|error| client_name_error(texts, error))?
        .to_owned();
    info!(
        tv = tv.name(),
        id = tv.id(),
        client_name,
        "the TV is paired again"
    );
    let preparing = Confirmation::new(texts.text(keys::PAIR_PREPARING_TITLE)).id(page::PREPARING);
    let identity = ui
        .wait_for(
            preparing,
            setup.network.generate_identity(client_name.clone()),
        )
        .await?
        .map_err(|error| identity_error(&error))?;
    let identity = Arc::new(identity);
    let discovery = ui.discovery();
    let started = async {
        let address = locate(setup, &tv, &identity, discovery).await?;
        let start = setup.network.start_pairing(
            address.clone(),
            Arc::clone(&identity),
            client_name.clone(),
            START_LIMIT,
        );
        let pairing = limited(start)
            .await
            .map_err(|error| start_error(texts, tv.name(), &error))?;
        Ok::<_, SetupError>((address, pairing))
    };
    let (address, mut pairing) = ui.wait_for(connecting(texts, tv.name()), started).await??;
    let certificate = enter_code(texts, ui, &mut pairing, tv.name()).await?;
    drop(pairing);
    if !tv.matches(&certificate.device_id()) {
        warn!(tv = tv.name(), id = tv.id(), other = %certificate.device_id(), "another TV answered at the address");
        return Err(SetupError::other(texts.text(keys::ERROR_OTHER_TV)));
    }
    info!(tv = tv.name(), id = tv.id(), "the TV is paired again");
    let read = read(setup, ui, &address, &identity, tv.name()).await?;
    Ok(paired(setup, tv, &address, &identity, read))
}

/// Where the TV to pair again answers: at its stored address if the certificate there is the
/// TV's, else at the address where a search finds it.
async fn locate<N: PairingNetwork>(
    setup: &TvSetup<N>,
    tv: &Tv,
    identity: &Arc<GeneratedIdentity>,
    discovery: ucr_integration::discovery::Discovery,
) -> Result<String, SetupError> {
    let network = &setup.network;
    if !tv.address().is_empty() {
        let identify = network.identify(
            tv.address().to_owned(),
            Arc::clone(identity),
            IDENTIFY_LIMIT,
        );
        match tokio::time::timeout(IDENTIFY_LIMIT, identify).await {
            Ok(Ok(certificate)) if tv.matches(&certificate.device_id()) => {
                return Ok(tv.address().to_owned());
            }
            Ok(Ok(_)) => info!(tv = tv.name(), "another TV answers at the stored address"),
            Ok(Err(error)) => {
                info!(tv = tv.name(), %error, "the TV does not answer at its address")
            }
            Err(_) => info!(
                tv = tv.name(),
                "the TV does not answer at its address in time"
            ),
        }
    }
    info!(
        tv = tv.name(),
        id = tv.id(),
        "the network is searched for the TV"
    );
    let announced = network.search(discovery).await;
    let identified = identify_all(network, announced, identity).await;
    let address = identified.into_iter().find_map(|(found, certificate)| {
        certificate
            .ok()
            .filter(|certificate| tv.matches(&certificate.device_id()))
            .map(|_| found.address)
    });
    match address {
        Some(address) => {
            debug!(tv = tv.name(), address, "the TV is found at a new address");
            Ok(address)
        }
        None => {
            info!(tv = tv.name(), id = tv.id(), "the TV was not found");
            Err(SetupError::timeout(setup.texts.text(keys::ERROR_NOT_FOUND)))
        }
    }
}

/// The start of a pairing within [`START_LIMIT`].
async fn limited(
    start: impl Future<Output = Result<Pairing, Error>> + Send,
) -> Result<Pairing, Error> {
    tokio::time::timeout(START_LIMIT, start)
        .await
        .unwrap_or(Err(Error::Timeout(START_LIMIT, "starting the pairing")))
}

/// The page while a pairing starts.
fn connecting(texts: &Catalog, name: &str) -> Confirmation {
    let args = Args::new().with("name", name);
    Confirmation::new(texts.text(keys::PAIR_CONNECTING_TITLE))
        .id(page::CONNECTING)
        .message(texts.format(keys::PAIR_CONNECTING_MESSAGE, &args))
}

/// Asks for the code the TV shows until the TV accepts it (D5). A mistyped code is asked again
/// while the TV keeps showing it, at most [`MAX_CODES`] codes.
async fn enter_code(
    texts: &Catalog,
    ui: &mut SetupUi,
    pairing: &mut Pairing,
    name: &str,
) -> Result<DeviceCertificate, SetupError> {
    let args = Args::new().with("name", name);
    let title = texts.text(keys::PAIR_CODE_TITLE);
    let note = Field::label(
        field::INFO,
        title.clone(),
        texts.format(keys::PAIR_CODE_NOTE, &args),
    );
    let code = Field::text(field::PIN, texts.text(keys::PAIR_CODE_LABEL)).pattern(CODE_PATTERN);
    let form = Form::new(title).id(page::CODE).field(note).field(code);
    let mut input = ui.ask(form).await?;
    let mut codes = 1;
    loop {
        let code = input.get(field::PIN).unwrap_or_default().trim().to_owned();
        match pairing.finish(&code).await {
            Ok(certificate) => return Ok(certificate),
            Err(Error::InvalidCode(reason)) => {
                info!(tv = name, reason, codes, "the code entered is not the TV's");
                if codes >= MAX_CODES {
                    return Err(SetupError::authorization(
                        texts.text(keys::PAIR_CODE_TOO_MANY),
                    ));
                }
                codes += 1;
                input = ui
                    .ask_again(texts.format(keys::PAIR_CODE_WRONG, &args))
                    .await?;
            }
            Err(error) => return Err(finish_error(texts, name, &error)),
        }
    }
}

/// The setup error of a pairing that could not start.
fn start_error(texts: &Catalog, name: &str, error: &Error) -> SetupError {
    info!(tv = name, %error, "the pairing could not start");
    match error {
        Error::Timeout(..) => SetupError::timeout(texts.text(keys::ERROR_TIMEOUT)),
        Error::PairingRejected(_) => SetupError::authorization(texts.text(keys::ERROR_REFUSED)),
        Error::Io(_) | Error::Tls(_) | Error::Unauthorized(_) | Error::ConnectionClosed => {
            SetupError::connection_refused(texts.text(keys::ERROR_UNREACHABLE))
        }
        _ => SetupError::other(Catalog::library().text("setup.error.unexpected")),
    }
}

/// The setup error of a code the TV did not accept.
fn finish_error(texts: &Catalog, name: &str, error: &Error) -> SetupError {
    info!(tv = name, %error, "the pairing ended without success");
    match error {
        Error::PairingRejected(_) => SetupError::authorization(texts.text(keys::ERROR_REFUSED)),
        Error::ConnectionClosed => {
            SetupError::connection_refused(texts.text(keys::ERROR_CANCELLED))
        }
        Error::Timeout(..) => SetupError::timeout(texts.text(keys::ERROR_TIMEOUT)),
        Error::Io(_) | Error::Tls(_) | Error::WriteStalled(_) => {
            SetupError::connection_refused(texts.text(keys::ERROR_UNREACHABLE))
        }
        _ => SetupError::other(Catalog::library().text("setup.error.unexpected")),
    }
}

/// Reads manufacturer, model, voice and push-to-talk support with the new identity (D6). `None`
/// when the TV cannot be read: it is stored without them (D-DP-7).
///
/// # Errors
///
/// `Aborted` when the setup is aborted meanwhile.
async fn read<N: PairingNetwork>(
    setup: &TvSetup<N>,
    ui: &mut SetupUi,
    address: &str,
    identity: &Arc<GeneratedIdentity>,
    name: &str,
) -> Result<Option<DeviceRead>, SetupError> {
    let texts = &setup.texts;
    let args = Args::new().with("name", name);
    let page = Confirmation::new(texts.text(keys::PAIR_READING_TITLE))
        .id(page::READING)
        .message(texts.format(keys::PAIR_READING_MESSAGE, &args));
    let work = tokio::time::timeout(
        CONNECT_TIMEOUT,
        setup
            .network
            .read_device(address.to_owned(), Arc::clone(identity)),
    );
    Ok(match ui.wait_for(page, work).await? {
        Ok(Ok(read)) => Some(read),
        Ok(Err(error)) => {
            warn!(tv = name, %error, "the TV could not be read after the pairing: stored without its information");
            None
        }
        Err(_) => {
            warn!(
                tv = name,
                "the TV could not be read in time after the pairing: stored without its information"
            );
            None
        }
    })
}

/// The TV with its new pairing: the address where it was paired, the new identity, the mark
/// removed, and what the reading learned, push-to-talk support included; voice off when the TV
/// does not support it.
fn paired<N>(
    setup: &TvSetup<N>,
    mut tv: Tv,
    address: &str,
    identity: &GeneratedIdentity,
    read: Option<DeviceRead>,
) -> Tv {
    tv.set_address(address);
    tv.set_identity(Some(StoredIdentity::new(
        identity.certificate_pem.clone(),
        identity.key_pem.clone(),
    )));
    tv.set_needs_pairing(false);
    if let Some(read) = read {
        if !read.manufacturer.is_empty() {
            tv.set_manufacturer(read.manufacturer);
        }
        if !read.model.is_empty() {
            tv.set_model(read.model);
        }
        if !read.voice {
            tv.options_mut().voice = false;
        }
        tv.set_supports_push_to_talk(read.push_to_talk);
        setup.voice_supported_is(tv.id(), read.voice);
    }
    tv
}

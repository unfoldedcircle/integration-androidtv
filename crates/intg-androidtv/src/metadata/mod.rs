//! App names and icons from the internet (`app-metadata`; design D3 to D7 of the change
//! app-metadata): one lookup service for the driver, which asks the Google Play store for the
//! name and icon of an app, loads the icon into the SDK's artwork cache and keeps what it found.
//!
//! The updaters of the TVs ask for a package with [`Lookups::ask`] and read what is known from
//! [`Lookups::known`]. The pure parts are [`policy`] (which package, when again) and [`page`] (the
//! address and the reading of the page); [`kept`] is the file of the names found.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod kept;
pub mod page;
pub mod policy;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use reqwest::redirect::Policy;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};
use tracing::{debug, info, warn};
use ucr_integration::artwork::{ArtworkStore, ImageRequest};

use self::kept::Kept;
use self::page::{Outcome, Reader, Reason};
use self::policy::{Entry, Found, Known, Pause};
use crate::entities::cast::Moment;

/// How many packages wait for a lookup; a request beyond is dropped.
pub const QUEUE: usize = 16;

/// How long the page of one app may take.
pub const PAGE_TIMEOUT: Duration = Duration::from_secs(10);

/// The most redirects of the page, all within the store.
pub const MAX_REDIRECTS: usize = 3;

/// How often the kept file is written at most.
pub const WRITE_INTERVAL: Duration = Duration::from_secs(10);

/// Where the service looks apps up and keeps what it found.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The store, without a path: [`page::STORE`], or a test server.
    pub store: String,
    /// The start of the icon addresses that are accepted: [`page::IMAGE_SERVER`], or a test
    /// server.
    pub icons: String,
    /// The directory of the kept file.
    pub data_dir: PathBuf,
    /// The User-Agent of the page requests.
    pub user_agent: String,
}

impl Settings {
    /// The Google Play store and Google's image server, with the kept file in `data_dir`.
    #[must_use]
    pub fn google(data_dir: PathBuf) -> Self {
        Self {
            store: page::STORE.to_owned(),
            icons: page::IMAGE_SERVER.to_owned(),
            data_dir,
            user_agent: format!("intg-androidtv/{}", crate::VERSION),
        }
    }
}

/// What the updaters of the TVs use of the service: they ask for packages and read what is
/// known. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Lookups {
    requests: mpsc::Sender<String>,
    known: watch::Receiver<Arc<Known>>,
}

impl Lookups {
    /// Asks for a lookup of `package`, without waiting. A full queue drops the request: the
    /// next time the app comes to the foreground asks again.
    pub fn ask(&self, package: &str) {
        match self.requests.try_send(package.to_owned()) {
            Ok(()) => debug!(package, "a lookup is asked for"),
            Err(mpsc::error::TrySendError::Full(_)) => {
                debug!(
                    package,
                    "the queue of lookups is full: the request is dropped"
                );
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                debug!(package, "the lookup service has stopped");
            }
        }
    }

    /// What is known of the apps, as the service publishes it.
    #[must_use]
    pub fn known(&self) -> watch::Receiver<Arc<Known>> {
        self.known.clone()
    }
}

/// The lookup service of the driver: one task, one lookup at a time.
#[derive(Debug)]
pub struct Service {
    lookups: Lookups,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl Service {
    /// Starts the service. It reads the kept file first; the HTTP client is created at the first
    /// lookup.
    #[must_use]
    pub fn start(settings: Settings, artwork: ArtworkStore) -> Self {
        let (requests, queue) = mpsc::channel(QUEUE);
        let (known, known_rx) = watch::channel(Arc::new(Known::new()));
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(run(Worker::new(settings, artwork, known), queue, stopped));
        Self {
            lookups: Lookups {
                requests,
                known: known_rx,
            },
            stop: Some(stop),
            task,
        }
    }

    /// What the updaters of the TVs use.
    #[must_use]
    pub fn lookups(&self) -> Lookups {
        self.lookups.clone()
    }

    /// Stops the service: a running lookup is dropped, and the kept file is written if it
    /// changed.
    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = (&mut self.task).await;
    }
}

/// The current moment: Tokio's clock, so that tests with paused time are exact, and the wall
/// clock.
fn now() -> Moment {
    Moment {
        instant: Instant::now().into_std(),
        wall: SystemTime::now(),
    }
}

/// What the task of the service owns.
struct Worker {
    settings: Settings,
    artwork: ArtworkStore,
    known: watch::Sender<Arc<Known>>,
    /// The snapshot as it is published.
    snapshot: Known,
    kept: Kept,
    /// The kept data changed since it was written.
    dirty: bool,
    /// When the kept file was written last.
    written: Option<Instant>,
    client: Option<reqwest::Client>,
    /// Whether a page that was not understood was logged as a warning in this run.
    warned: bool,
}

impl Worker {
    fn new(settings: Settings, artwork: ArtworkStore, known: watch::Sender<Arc<Known>>) -> Self {
        Self {
            settings,
            artwork,
            known,
            snapshot: Known::new(),
            kept: Kept::default(),
            dirty: false,
            written: None,
            client: None,
            warned: false,
        }
    }

    /// Reads the kept file and publishes what it holds.
    async fn load(&mut self) {
        let dir = self.settings.data_dir.clone();
        let loaded = tokio::task::spawn_blocking(move || kept::load(&dir)).await;
        let (kept, ignored) = loaded.unwrap_or_default();
        if let Some(ignored) = ignored {
            warn!(
                file = kept::FILE_NAME,
                %ignored,
                "the kept app names are not used: they are looked up again"
            );
        }
        debug!(
            apps = kept.apps.len(),
            unknown = kept.unknown.len(),
            "the kept app names are read"
        );
        self.snapshot = kept.known();
        self.kept = kept;
        self.publish();
    }

    fn publish(&self) {
        self.known.send_replace(Arc::new(self.snapshot.clone()));
    }

    /// When the kept file is to be written next; `None` if nothing changed.
    fn write_at(&self) -> Option<Instant> {
        if !self.dirty {
            return None;
        }
        Some(
            self.written
                .map_or_else(Instant::now, |at| at + WRITE_INTERVAL),
        )
    }

    /// Writes the kept file. A failure is logged and tried again with the next change.
    async fn write(&mut self) {
        let dir = self.settings.data_dir.clone();
        let kept = self.kept.clone();
        let result = tokio::task::spawn_blocking(move || kept::store(&dir, &kept)).await;
        self.dirty = false;
        self.written = Some(Instant::now());
        match result {
            Ok(Ok(())) => debug!(file = kept::FILE_NAME, "the kept app names are written"),
            Ok(Err(error)) => warn!(
                file = kept::FILE_NAME,
                %error,
                "the kept app names cannot be written"
            ),
            Err(error) => warn!(
                file = kept::FILE_NAME,
                %error,
                "the kept app names cannot be written"
            ),
        }
    }

    /// The client of the page requests, created at the first lookup.
    fn client(&mut self) -> Result<reqwest::Client, Reason> {
        if let Some(client) = &self.client {
            return Ok(client.clone());
        }
        // Without a provider, reqwest would panic (ADR 0006: the driver installs it in `main`).
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            warn!("no crypto provider is installed: app names cannot be looked up");
            return Err(Reason::Network);
        }
        let store = reqwest::Url::parse(&self.settings.store).map_err(|_| Reason::Network)?;
        let redirects = Policy::custom(move |attempt| {
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if attempt.url().origin() == store.origin() {
                attempt.follow()
            } else {
                attempt.error("a redirect away from the store")
            }
        });
        let client = reqwest::Client::builder()
            .user_agent(self.settings.user_agent.clone())
            .redirect(redirects)
            .build()
            .map_err(|error| {
                warn!(%error, "the HTTP client cannot be created: app names cannot be looked up");
                Reason::Network
            })?;
        self.client = Some(client.clone());
        Ok(client)
    }

    /// Looks `package` up, if it is wanted now, and publishes what was found.
    async fn lookup(&mut self, package: String) {
        if !self.snapshot.wanted(&package, now()) {
            debug!(package, "no lookup: known, paused or not a package name");
            return;
        }
        let outcome = match self.client() {
            Ok(client) => {
                let url = page::url(&self.settings.store, &package);
                debug!(package, "the store is asked");
                match timeout(PAGE_TIMEOUT, fetch(&client, &url, &self.settings.icons)).await {
                    Ok(outcome) => outcome,
                    Err(_) => Outcome::Failed(Reason::Timeout),
                }
            }
            Err(reason) => Outcome::Failed(reason),
        };
        let at = now();
        let entry = match outcome {
            Outcome::Found(found) => self.found(&package, found, at).await,
            Outcome::NotInStore => {
                debug!(package, "the store does not know the app");
                self.kept.not_in_store(&package, at.wall);
                self.dirty = true;
                Entry {
                    found: None,
                    pause: Some(Pause::not_in_store(at)),
                }
            }
            Outcome::Failed(reason) => {
                self.failed(&package, reason);
                Entry {
                    found: None,
                    pause: Some(Pause::failed(at)),
                }
            }
        };
        self.snapshot.set(package, entry);
        self.publish();
    }

    /// The entry of an app the page names: its icon loaded into the artwork cache first, so
    /// that a broken icon is known.
    async fn found(&mut self, package: &str, found: Found, at: Moment) -> Entry {
        let Some(icon) = found.icon.clone() else {
            info!(
                package,
                name = found.name,
                "an app is found, without an icon"
            );
            self.kept.found(package, &found, at.wall);
            self.dirty = true;
            return Entry::found(found);
        };
        match self.artwork.load(ImageRequest::new(icon)).await {
            Ok(_) => {
                info!(package, name = found.name, "an app is found");
                self.kept.found(package, &found, at.wall);
                self.dirty = true;
                Entry::found(found)
            }
            Err(error) => {
                debug!(package, %error, "the icon of the app cannot be loaded: asked again later");
                Entry {
                    found: Some(Found {
                        icon: None,
                        ..found
                    }),
                    pause: Some(Pause::failed(now())),
                }
            }
        }
    }

    fn failed(&mut self, package: &str, reason: Reason) {
        if reason == Reason::NotUnderstood && !self.warned {
            self.warned = true;
            warn!(
                package,
                "the Google Play page of the app was not understood: app names and icons from the \
                 internet need an update of the driver"
            );
        } else {
            debug!(package, %reason, "the lookup failed: asked again later");
        }
    }
}

/// The page at `url`, read until it decides the outcome.
async fn fetch(client: &reqwest::Client, url: &str, icons: &str) -> Outcome {
    let failure = |error: &reqwest::Error| {
        if error.is_timeout() {
            Outcome::Failed(Reason::Timeout)
        } else {
            debug!(%error, "the page cannot be read");
            Outcome::Failed(Reason::Network)
        }
    };
    let mut response = match client.get(url).send().await {
        Ok(response) => response,
        Err(error) => return failure(&error),
    };
    if let Some(outcome) = page::status(response.status().as_u16()) {
        return outcome;
    }
    if response
        .content_length()
        .is_some_and(|length| length > page::MAX_BODY as u64)
    {
        return Outcome::Failed(Reason::TooLarge);
    }
    let mut reader = Reader::new(icons);
    loop {
        match response.chunk().await {
            Ok(Some(piece)) => {
                if let Some(outcome) = reader.push(&piece) {
                    return outcome;
                }
            }
            Ok(None) => return reader.finish(),
            Err(error) => return failure(&error),
        }
    }
}

/// The task of the service.
async fn run(
    mut worker: Worker,
    mut queue: mpsc::Receiver<String>,
    mut stop: oneshot::Receiver<()>,
) {
    worker.load().await;
    loop {
        let write_at = worker.write_at();
        tokio::select! {
            biased;
            _ = &mut stop => break,
            () = sleep_until(write_at.unwrap_or_else(Instant::now)), if write_at.is_some() => {
                worker.write().await;
            }
            request = queue.recv() => {
                let Some(package) = request else { break };
                tokio::select! {
                    biased;
                    _ = &mut stop => {
                        debug!(package, "the driver stops: the lookup is dropped");
                        break;
                    }
                    () = worker.lookup(package.clone()) => {}
                }
            }
        }
    }
    if worker.dirty {
        worker.write().await;
    }
}

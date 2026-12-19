//! The banners of a SHIELD's apps (design D6 of the change shield-apps): the keeper's worker
//! downloads them from the SHIELD with the SDK's `ArtworkStore::fetch`, four at a time, only from
//! the address of the SHIELD's connection and at most [`MAX_BANNER`] each, and keeps them with
//! `ArtworkStore::keep` under the package in the TV's artwork scope, where they stay across
//! restarts. A removed app's banner is removed; an installed or updated app's is loaded again
//! and replaces the kept one.
//!
//! The worker takes its jobs in order, so that a removal never comes before a load that was asked
//! earlier. It publishes which packages have a kept banner.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{BTreeSet, VecDeque};
use std::net::IpAddr;

use reqwest::Url;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tracing::debug;
use ucr_integration::artwork::{ArtworkError, ArtworkSource, ArtworkStore, Image, ImageRequest};

/// How many banners are downloaded at a time (design D6): the SDK's 10 s of a download include
/// the wait for its own 4 slots.
pub const DOWNLOADS: usize = 4;

/// The largest banner that is kept, in bytes (design D6).
pub const MAX_BANNER: usize = 5 * 1024 * 1024;

/// The jobs that can wait for the worker. A further one is dropped: the next list read loads
/// what is missing and removes what is no longer listed.
pub const JOBS: usize = 16;

/// The bytes of the source of a kept banner: none. The source names the kept image by its key
/// and loads only from it; without a kept image it fails, and the next picture is shown.
const KEPT_ONLY: &[u8] = &[];

/// The source of the kept banner of `package` in the TV's artwork scope, for the picture chain
/// of the media player (design D6).
#[must_use]
pub fn kept(package: &str) -> ArtworkSource {
    ArtworkSource::from(KEPT_ONLY).with_key(package)
}

/// Whether `url` is a banner address of the SHIELD at `address` (`shield-apps` "Banners are
/// loaded only from the SHIELD"): plain HTTP, no user information, and the host of the address
/// (an IP address compared as an address, a name regardless of case), at any port.
#[must_use]
pub fn is_from(url: &str, address: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    if url.scheme() != "http" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let address = address.trim_start_matches('[').trim_end_matches(']');
    match (host.parse::<IpAddr>(), address.parse::<IpAddr>()) {
        (Ok(host), Ok(address)) => host == address,
        (Err(_), Err(_)) => !host.is_empty() && host.eq_ignore_ascii_case(address),
        _ => false,
    }
}

/// An app whose banner is loaded: its package and the banner address the SHIELD gave.
#[derive(Clone, PartialEq, Eq)]
pub struct Wanted {
    /// The package, the key of the kept banner.
    pub package: String,
    /// The banner address; never logged.
    pub url: String,
}

impl std::fmt::Debug for Wanted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Not the address: it is not needed in a log (design D12).
        f.debug_struct("Wanted")
            .field("package", &self.package)
            .finish_non_exhaustive()
    }
}

/// What the keeper asks of the worker.
#[derive(Debug)]
pub enum Job {
    /// The packages of the kept list at the start: which of them have a kept banner.
    Known(Vec<String>),
    /// A list the SHIELD at `address` sent: the banners of its apps that are not kept are
    /// loaded, those of the packages not in it removed.
    List {
        /// The address of the SHIELD's connection.
        address: String,
        /// The apps of the source list.
        apps: Vec<Wanted>,
    },
    /// Apps reported installed or updated by the SHIELD at `address`: their banners are loaded
    /// again and replace the kept ones.
    Load {
        /// The address of the SHIELD's connection.
        address: String,
        /// The apps.
        apps: Vec<Wanted>,
    },
    /// Packages that left the list: their banners are removed.
    Remove(Vec<String>),
}

/// The worker of one TV's banners.
pub struct Worker {
    tv: String,
    /// The TV's artwork scope.
    store: ArtworkStore,
    /// The packages with a kept banner.
    kept: watch::Sender<BTreeSet<String>>,
    /// Set when the keeper stops.
    stop: watch::Receiver<bool>,
}

impl Worker {
    /// A worker for the TV `tv` in its artwork scope `store`. It publishes into `kept` and ends
    /// once `stop` is set.
    #[must_use]
    pub fn new(
        tv: String,
        store: ArtworkStore,
        kept: watch::Sender<BTreeSet<String>>,
        stop: watch::Receiver<bool>,
    ) -> Self {
        Self {
            tv,
            store,
            kept,
            stop,
        }
    }

    /// Takes the jobs in order until there are none or the keeper stops.
    pub async fn run(mut self, mut jobs: mpsc::Receiver<Job>) {
        loop {
            let job = tokio::select! {
                biased;
                _ = self.stop.wait_for(|stop| *stop) => return,
                job = jobs.recv() => job,
            };
            let Some(job) = job else {
                return;
            };
            match job {
                Job::Known(packages) => self.known(packages).await,
                Job::List { address, apps } => {
                    let listed: BTreeSet<&str> = apps.iter().map(|a| a.package.as_str()).collect();
                    let gone: Vec<String> = self
                        .kept
                        .borrow()
                        .iter()
                        .filter(|package| !listed.contains(package.as_str()))
                        .cloned()
                        .collect();
                    self.remove(gone).await;
                    let missing = apps
                        .into_iter()
                        .filter(|app| !self.kept.borrow().contains(&app.package))
                        .collect();
                    self.load(&address, missing).await;
                }
                Job::Load { address, apps } => self.load(&address, apps).await,
                Job::Remove(packages) => self.remove(packages).await,
            }
        }
    }

    /// Finds the kept banners of `packages`.
    async fn known(&self, packages: Vec<String>) {
        let mut found = BTreeSet::new();
        for package in packages {
            if self.store.cached(&package).await.is_some() {
                found.insert(package);
            }
        }
        debug!(
            tv = self.tv,
            banners = found.len(),
            "the kept banners are found"
        );
        self.kept.send_if_modified(|kept| {
            let before = kept.len();
            kept.extend(found);
            kept.len() != before
        });
    }

    /// Removes the banners of `packages`.
    async fn remove(&self, packages: Vec<String>) {
        for package in packages {
            if let Err(error) = self.store.remove(&package).await {
                debug!(tv = self.tv, package, %error, "the banner cannot be removed");
            }
            self.kept.send_if_modified(|kept| kept.remove(&package));
        }
    }

    /// Loads the banners of `apps` from the SHIELD at `address`, [`DOWNLOADS`] at a time, and
    /// keeps each as it comes.
    async fn load(&mut self, address: &str, apps: Vec<Wanted>) {
        let mut queue: VecDeque<Wanted> = VecDeque::new();
        for app in apps {
            if is_from(&app.url, address) {
                queue.push_back(app);
            } else {
                debug!(
                    tv = self.tv,
                    package = app.package,
                    "the banner is not loaded: its address is not the SHIELD's"
                );
            }
        }
        let mut fetches: JoinSet<(String, Result<Image, ArtworkError>)> = JoinSet::new();
        loop {
            while fetches.len() < DOWNLOADS
                && let Some(app) = queue.pop_front()
            {
                let store = self.store.clone();
                fetches.spawn(async move {
                    let fetched = store.fetch(ImageRequest::new(app.url)).await;
                    (app.package, fetched)
                });
            }
            let joined = tokio::select! {
                biased;
                _ = self.stop.wait_for(|stop| *stop) => return,
                joined = fetches.join_next() => joined,
            };
            let Some(joined) = joined else {
                return;
            };
            if let Ok((package, fetched)) = joined {
                self.keep(package, fetched).await;
            }
        }
    }

    /// Keeps a downloaded banner, unless it failed or is larger than [`MAX_BANNER`].
    async fn keep(&self, package: String, fetched: Result<Image, ArtworkError>) {
        let image = match fetched {
            Ok(image) => image,
            Err(error) => {
                let error = without_address(&error);
                debug!(tv = self.tv, package, error, "the banner cannot be loaded");
                return;
            }
        };
        let size = image.bytes().len();
        if size > MAX_BANNER {
            debug!(
                tv = self.tv,
                package, size, "the banner is larger than 5 MiB: it is not kept"
            );
            return;
        }
        let source = ArtworkSource::from(image).with_key(package.as_str());
        match self.store.keep(source).await {
            Ok(_) => {
                debug!(tv = self.tv, package, size, "the banner is kept");
                self.kept.send_if_modified(|kept| kept.insert(package));
            }
            Err(error) => debug!(tv = self.tv, package, %error, "the banner cannot be kept"),
        }
    }
}

/// Why a download failed, without the banner address the SDK's text of a failed download names
/// (design D12: a banner address is never logged).
#[must_use]
pub fn without_address(error: &ArtworkError) -> String {
    match error {
        ArtworkError::Download(_) => "the download failed".to_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_http_address_of_the_shield_is_loaded() {
        let shield = "192.168.1.20";
        for url in [
            "http://192.168.1.20:40123/com.netflix.ninja",
            "http://192.168.1.20/banner.png",
            "HTTP://192.168.1.20:1/x",
        ] {
            assert!(is_from(url, shield), "{url}");
        }
        for url in [
            "https://192.168.1.20:40123/x",
            "http://192.168.1.21:40123/x",
            "http://user@192.168.1.20:40123/x",
            "http://user:secret@192.168.1.20:40123/x",
            "http://192.168.1.20.example.com/x",
            "ftp://192.168.1.20/x",
            "file:///etc/passwd",
            "/com.netflix.ninja",
            "",
        ] {
            assert!(!is_from(url, shield), "{url}");
        }
        assert!(is_from("http://[fe80::1]:40123/x", "fe80::1"));
        assert!(is_from("http://[fe80::1]:40123/x", "[fe80::1]"));
        assert!(!is_from("http://[fe80::2]:40123/x", "fe80::1"));
        assert!(is_from("http://Shield.local:1/x", "shield.local"));
        assert!(!is_from("http://shield.local:1/x", "192.168.1.20"));
        assert!(!is_from("http://192.168.1.20:1/x", "shield.local"));
    }

    #[test]
    fn the_address_of_a_wanted_banner_is_not_in_its_debug_form() {
        let wanted = Wanted {
            package: "com.netflix.ninja".to_owned(),
            url: "http://192.168.1.20:40123/com.netflix.ninja".to_owned(),
        };
        let shown = format!("{wanted:?}");
        assert!(shown.contains("com.netflix.ninja"), "{shown}");
        assert!(!shown.contains("40123"), "{shown}");
    }

    #[test]
    fn a_failed_download_is_logged_without_its_address() {
        let failed = ArtworkError::Download("http://192.168.1.20:40123/x".to_owned());
        assert_eq!(without_address(&failed), "the download failed");
        assert_eq!(
            without_address(&ArtworkError::Status(404)),
            "the server answered with status 404"
        );
    }

    #[test]
    fn the_kept_source_has_the_package_as_its_key_and_no_bytes() {
        assert_eq!(format!("{:?}", kept("com.netflix.ninja")), "[\"0 bytes\"]");
    }
}

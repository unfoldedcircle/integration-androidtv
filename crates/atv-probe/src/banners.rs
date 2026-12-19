//! `shield apps --banners <DIR>`: the banner image of each app, downloaded into a directory.
//!
//! The banner address of an app points to plain HTTP on the SHIELD, on a port that changes, and
//! the server behind it stops 20 seconds after its last request (design D6 of the change
//! `shield-protocol`). The banners are therefore fetched right after the list arrived, a few at a
//! time, and each is reported as soon as it is done. Each request is limited in time and size and
//! follows no redirect. A banner that fails is reported and counted; it does not fail the command.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use shield_remote::App;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// How long one banner may take, from connecting to the last byte.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(10);
/// The largest banner taken, in bytes.
pub(crate) const MAX_SIZE: usize = 5 * 1024 * 1024;
/// Banners downloaded at the same time.
const PARALLEL: usize = 4;
/// The longest file name, without the extension.
const MAX_NAME: usize = 200;

/// The file name of the banner of `package`, without the extension: a single path component of
/// letters, digits, `.`, `-` and `_`. Any other character becomes `_`, and a leading `.` gets a
/// `_` before it, so that the name is never `.`, `..` or hidden. `None` for an empty package.
pub(crate) fn file_stem(package: &str) -> Option<String> {
    let mut name: String = package
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        return None;
    }
    if name.starts_with('.') {
        name.insert(0, '_');
    }
    Some(name)
}

/// The file extension for a `Content-Type`: `png`, `jpg` and `webp` for those images, else `bin`
/// (the bytes are kept as they came).
pub(crate) fn extension(content_type: Option<&str>) -> &'static str {
    let essence = content_type
        .and_then(|value| value.split(';').next())
        .map(|essence| essence.trim().to_ascii_lowercase());
    match essence.as_deref() {
        Some("image/png") => "png",
        Some("image/jpeg" | "image/jpg") => "jpg",
        Some("image/webp") => "webp",
        _ => "bin",
    }
}

/// What came of one banner.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Saved { path: PathBuf, size: usize },
    Skipped(&'static str),
    Failed(String),
}

/// The HTTP client of the banners: no redirect, no proxy, [`TIMEOUT`] per request.
fn client() -> Result<reqwest::Client, String> {
    // reqwest takes the process's crypto provider; the probe's is aws-lc-rs, as in the driver
    // (ADR 0006). Installed already is fine.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|e| format!("no HTTP client: {e}"))
}

/// Reads the banner at `url`: an `http` or `https` address, a successful answer, at most
/// [`MAX_SIZE`] bytes. Returns the bytes and the extension of their type.
async fn fetch(client: &reqwest::Client, url: &str) -> Result<(Vec<u8>, &'static str), String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("not an address: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("not an http or https address: {}", parsed.scheme()));
    }
    let mut response = client.get(parsed).send().await.map_err(|e| describe(&e))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let too_large = || format!("larger than {MAX_SIZE} bytes");
    if response
        .content_length()
        .is_some_and(|length| length > MAX_SIZE as u64)
    {
        return Err(too_large());
    }
    let ext = extension(
        response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
    );
    let mut body = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(|e| describe(&e))? {
        if body.len() + piece.len() > MAX_SIZE {
            return Err(too_large());
        }
        body.extend_from_slice(&piece);
    }
    Ok((body, ext))
}

/// A request error in a few words.
fn describe(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        format!("no answer within {} s", TIMEOUT.as_secs())
    } else {
        let mut text = error.to_string();
        let mut source = std::error::Error::source(error);
        while let Some(cause) = source {
            text.push_str(": ");
            text.push_str(&cause.to_string());
            source = cause.source();
        }
        text
    }
}

/// Downloads the banner of `app` into `dir`, replacing a file of the same name.
async fn save(client: reqwest::Client, app: App, dir: PathBuf) -> Outcome {
    if app.banner_url.is_empty() {
        return Outcome::Skipped("no banner address");
    }
    let Some(stem) = file_stem(&app.package) else {
        return Outcome::Failed("no file name for an empty package".to_owned());
    };
    let (bytes, ext) = match fetch(&client, &app.banner_url).await {
        Ok(fetched) => fetched,
        Err(why) => return Outcome::Failed(why),
    };
    // One path component: never outside `dir`.
    let path = dir.join(format!("{stem}.{ext}"));
    match tokio::fs::write(&path, &bytes).await {
        Ok(()) => Outcome::Saved {
            path,
            size: bytes.len(),
        },
        Err(e) => Outcome::Failed(format!("{}: {e}", path.display())),
    }
}

/// How many banners were saved, skipped and failed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) saved: usize,
    pub(crate) skipped: usize,
    pub(crate) failed: usize,
}

/// Downloads the banners of `apps` into `dir`, [`PARALLEL`] at a time, and prints a line for each
/// as it is done, then the counts.
pub(crate) async fn download(apps: &[App], dir: &Path, out: &mut impl Write) -> Counts {
    let mut counts = Counts::default();
    let _ = writeln!(
        out,
        "downloading {} banners into {} …",
        apps.len(),
        dir.display()
    );
    let prepared = std::fs::create_dir_all(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))
        .and_then(|()| client());
    let client = match prepared {
        Ok(client) => client,
        Err(why) => {
            let _ = writeln!(out, "banners: {why}");
            counts.failed = apps.len();
            summary(out, counts, dir);
            return counts;
        }
    };
    let slots = Arc::new(Semaphore::new(PARALLEL));
    let mut running = JoinSet::new();
    for app in apps {
        let (client, app, dir, slots) = (
            client.clone(),
            app.clone(),
            dir.to_owned(),
            Arc::clone(&slots),
        );
        running.spawn(async move {
            // The semaphore is never closed.
            let _slot = slots.acquire_owned().await;
            let package = app.package.clone();
            (package, save(client, app, dir).await)
        });
    }
    while let Some(done) = running.join_next().await {
        let (package, outcome) = match done {
            Ok(done) => done,
            Err(e) => (String::new(), Outcome::Failed(format!("interrupted: {e}"))),
        };
        match outcome {
            Outcome::Saved { path, size } => {
                counts.saved += 1;
                let _ = writeln!(
                    out,
                    "  banner {package}: saved {} ({size} bytes)",
                    path.display()
                );
            }
            Outcome::Skipped(why) => {
                counts.skipped += 1;
                let _ = writeln!(out, "  banner {package}: skipped, {why}");
            }
            Outcome::Failed(why) => {
                counts.failed += 1;
                let _ = writeln!(out, "  banner {package}: failed: {why}");
            }
        }
    }
    summary(out, counts, dir);
    counts
}

fn summary(out: &mut impl Write, counts: Counts, dir: &Path) {
    let _ = writeln!(
        out,
        "banners: {} saved, {} skipped, {} failed, in {}",
        counts.saved,
        counts.skipped,
        counts.failed,
        dir.display()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_becomes_one_safe_path_component() {
        let cases = [
            ("com.netflix.ninja", Some("com.netflix.ninja")),
            ("org.example.app_2-b", Some("org.example.app_2-b")),
            ("../evil", Some("_.._evil")),
            ("a/b\\c", Some("a_b_c")),
            ("..", Some("_..")),
            (".", Some("_.")),
            (".hidden", Some("_.hidden")),
            ("C:x y", Some("C_x_y")),
            ("äpp", Some("_pp")),
            ("", None),
        ];
        for (package, expected) in cases {
            assert_eq!(file_stem(package).as_deref(), expected, "{package:?}");
        }
        let long = "a".repeat(500);
        assert_eq!(file_stem(&long).map(|name| name.len()), Some(MAX_NAME));
    }

    #[test]
    fn the_extension_follows_the_content_type() {
        let cases = [
            (Some("image/png"), "png"),
            (Some("image/jpeg"), "jpg"),
            (Some("IMAGE/JPEG; charset=binary"), "jpg"),
            (Some("image/jpg"), "jpg"),
            (Some("image/webp"), "webp"),
            (Some("image/gif"), "bin"),
            (Some("text/html"), "bin"),
            (Some(""), "bin"),
            (None, "bin"),
        ];
        for (content_type, ext) in cases {
            assert_eq!(extension(content_type), ext, "{content_type:?}");
        }
    }
}

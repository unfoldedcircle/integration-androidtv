//! `adb helper …`: the helper program on the TV, through its client in `adb-client` (design D8 to
//! D16 and D19 of the change adb-helper, ADR 0012).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Every command but `remove` starts the helper, which writes its one file to the TV if it is not
//! there, and closes it at the end, so that no process stays on the TV. A capability the helper
//! lacks on a TV is said with its reason and is no error: that is a result the checks look for.
//!
//! An image is saved under the package of its app and the hash of its bytes, and never in place
//! of another file.

use std::collections::{HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::{Duration, SystemTime};

use adb_client::core::helper::install::{DEX, DIRECTORY, FILE_PREFIX};
use adb_client::helper::{
    self, App, AppImage, Capability, Ended, Event, Events, Helper, HelperError, HelperInfo,
    HelperOptions, Image, ImageFormat, ImageHash, MediaSession, Missing, RemoveError, RequestError,
    SessionId, Started, TvInput, Unavailable,
};
use adb_client::query::{self, InputLabels, Inputs};
use adb_client::{Component, ConnectionEvent, Requests};
use clap::Subcommand;
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::awake::{Awake, awake_ticks};
use super::query::{
    clock_time, connection_ended, detail, input_line, kind, query_failed, shown, state, timed,
    user_label, user_labels,
};
use super::{Files, MAX_WATCH, Tv, connect, failed, header, one_line};
use crate::shield::RoundTrips;
use crate::{Error, banners};

/// The commands for the helper program on the TV.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Start the helper and print where its file is on the TV, how long it took to greet, the
    /// versions, and what it can do on this TV or why not.
    Info {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
    /// List the apps of the TV's launcher with their names, and save their banners on request.
    Apps {
        #[command(flatten)]
        tv: Tv,
        /// Save the banner of each app, or its icon if it has none, into this directory (created
        /// if missing). No file is overwritten.
        #[arg(long, value_name = "DIR")]
        banners: Option<PathBuf>,
        #[command(flatten)]
        files: Files,
    },
    /// Save the banner or the icon of one app to a file, with its format, size and time.
    Banner {
        #[command(flatten)]
        tv: Tv,
        /// The package of the app, for example com.example.tv.
        package: String,
        /// The full name of the activity, as `helper apps` lists it. Without it the image of the
        /// app as a whole, which some apps do not have.
        #[arg(long)]
        activity: Option<String>,
        /// The icon instead of the banner.
        #[arg(long)]
        icon: bool,
        /// The file to save the PNG image to. An existing file is not overwritten.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        #[command(flatten)]
        files: Files,
    },
    /// List the TV's inputs with the TV's label and yours, next to the kind and the HDMI port of
    /// `adb inputs`.
    Inputs {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
    /// Print what plays and the app in front as they change, until Ctrl+C or for `--seconds`.
    Watch {
        #[command(flatten)]
        tv: Tv,
        /// How long to watch, in seconds (1 to 86400). Without it, until Ctrl+C.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=MAX_WATCH))]
        seconds: Option<u64>,
        /// Save each new artwork once into this directory (created if missing). No file is
        /// overwritten.
        #[arg(long, value_name = "DIR")]
        artwork: Option<PathBuf>,
        #[command(flatten)]
        files: Files,
    },
    /// Delete the helper's file from the TV.
    Remove {
        #[command(flatten)]
        tv: Tv,
        #[command(flatten)]
        files: Files,
    },
}

/// Runs a `helper` command.
pub(crate) async fn run(command: Command, out: &mut impl Write) -> Result<(), Error> {
    match command {
        Command::Info { tv, files } => info(&tv, &files, out).await,
        Command::Apps { tv, banners, files } => apps(&tv, banners.as_deref(), &files, out).await,
        Command::Banner {
            tv,
            package,
            activity,
            icon,
            out: file,
            files,
        } => {
            let image = Wanted {
                package: &package,
                activity: activity.as_deref(),
                kind: if icon {
                    AppImage::Icon
                } else {
                    AppImage::Banner
                },
            };
            banner(&tv, &image, &file, &files, out).await
        }
        Command::Inputs { tv, files } => inputs(&tv, &files, out).await,
        Command::Watch {
            tv,
            seconds,
            artwork,
            files,
        } => {
            let stop = async {
                if tokio::signal::ctrl_c().await.is_err() {
                    // Ctrl+C then ends the process as it does by default.
                    std::future::pending::<()>().await;
                }
            };
            let seconds = seconds.map(Duration::from_secs);
            watch(&tv, seconds, artwork.as_deref(), &files, stop, out).await
        }
        Command::Remove { tv, files } => remove(&tv, &files, out).await,
    }
}

/// An exit code in words.
fn exit(code: Option<u8>) -> String {
    code.map_or_else(
        || "no exit code".to_owned(),
        |code| format!("exit code {code}"),
    )
}

/// The error of the helper, in one line: what happened and what to do, with its kind.
fn helper_failed(tv: &Tv, files: &Files, error: &HelperError) -> Error {
    let message = match error {
        HelperError::Connection(error) => return failed(tv, files, error),
        HelperError::Unavailable(why) => {
            let why = match why {
                Unavailable::Exited { exit_code, .. } => format!(
                    "its process ended before its greeting ({})",
                    exit(*exit_code)
                ),
                other => other.to_string(),
            };
            format!(
                "the helper cannot run on this TV: {why}. Report this with the lines above; `adb \
                 foreground`, `media`, `inputs` and `apps` work without the helper"
            )
        }
        HelperError::Ended(_) => {
            let ended = how_it_ended(error);
            format!("{ended}. Run the command again, and report this if it repeats")
        }
        HelperError::Request(why) => {
            format!("the helper stays, but this request failed: {why}. Report it")
        }
        other => other.to_string(),
    };
    Error::Adb(format!("{message} (kind {:?})", error.kind()))
}

/// How a helper that ran ended, in one line.
fn how_it_ended(error: &HelperError) -> String {
    match error {
        HelperError::Ended(Ended::Exited { exit_code, .. }) => {
            format!("the helper ended: its process ended ({})", exit(*exit_code))
        }
        other => other.to_string(),
    }
}

/// Prints what the helper's process wrote to its standard error before it ended, before or
/// after its greeting: it names the Java exception, which is what a report needs.
fn print_error_text(error: &HelperError, out: &mut impl Write) {
    let Some(text) = error.error_text() else {
        return;
    };
    if text.is_empty() {
        // A helper that ran and ended without a word ended as it should: nothing to say.
        if matches!(error, HelperError::Unavailable(_)) {
            say!(out, "the helper wrote no error text");
        }
        return;
    }
    say!(out, "--- the helper's error text ---");
    for line in text.text().lines() {
        say!(out, "{}", one_line(line));
    }
    say!(out, "---");
    let kept = text.as_bytes().len();
    if text.total() > kept {
        say!(
            out,
            "cut: the first {kept} of {} bytes of error text",
            text.total()
        );
    }
}

/// The error of a helper that ended, for the end of a command: its error text is printed first.
fn helper_ended(tv: &Tv, files: &Files, error: &HelperError, out: &mut impl Write) -> Error {
    print_error_text(error, out);
    helper_failed(tv, files, error)
}

/// A helper that runs, for the body of a command.
struct Running<'a> {
    requests: &'a Requests,
    helper: &'a Helper,
    events: Events,
    /// What happens to the connection next to the helper: its round trips.
    connection: broadcast::Receiver<ConnectionEvent>,
}

/// Connects, starts the helper, gives it to `body`, and closes it and the connection, whatever
/// the result is.
async fn with_helper<W: Write>(
    what: &str,
    tv: &Tv,
    files: &Files,
    out: &mut W,
    body: impl AsyncFnOnce(Running<'_>, &mut W) -> Result<(), Error>,
) -> Result<(), Error> {
    header(out, what, tv);
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    say!(out, "starting the helper on the TV …");
    let result = match Helper::start(&requests, HelperOptions::default()).await {
        Ok((helper, events)) => {
            print_started(helper.started(), out);
            let running = Running {
                requests: &requests,
                helper: &helper,
                events,
                connection: client.events(),
            };
            let result = body(running, out).await;
            let unread = helper.unread();
            if unread > 0 {
                say!(
                    out,
                    "{unread} entries or events were left out: the TV names an app, an input or \
                     a session in a way the driver does not take. Report this"
                );
            }
            helper.close().await;
            result
        }
        Err(error) => Err(helper_ended(tv, files, &error, out)),
    };
    client.close().await;
    result
}

fn print_started(started: &Started, out: &mut impl Write) {
    let file = if started.repaired {
        "was damaged and written again"
    } else if started.written {
        "written now"
    } else {
        "was there already"
    };
    say!(out, "its file: {}, {file}", started.path);
    say!(out, "it greeted after {} ms", started.greeting.as_millis());
}

/// What the helper does with a capability, and what a caller does without it.
fn capability(capability: Capability) -> (&'static str, &'static str) {
    match capability {
        Capability::Apps => (
            "the apps with their names",
            "`adb apps` lists them without names",
        ),
        Capability::Images => (
            "the banners and icons of the apps",
            "nothing else tells them",
        ),
        Capability::Inputs => (
            "the inputs with the TV's labels",
            "`adb inputs` lists them without the TV's labels",
        ),
        Capability::Foreground => (
            "the app in front as it changes",
            "`adb foreground` asks for it",
        ),
        Capability::Media => ("what plays as it changes", "`adb media` asks for it"),
        Capability::Artwork => ("the artwork of what plays", "nothing else tells it"),
        // One a later version of the client knows.
        _ => ("something this probe does not know", "update the probe"),
    }
}

/// Why a capability is missing: the word of the helper, and what it means.
fn reason(missing: Missing) -> String {
    let meaning = match missing {
        Missing::NoPermission => "the TV refuses it to the user of ADB",
        Missing::NoService => "the TV does not have the service",
        Missing::NoApi => "the TV's Android does not have the call",
        Missing::Error => "the TV failed it",
        _ => "a reason this probe does not know",
    };
    format!("{}: {meaning}", missing.word())
}

/// Whether the helper has a capability; if not, says why and what there is instead.
fn has(info: &HelperInfo, wanted: Capability, out: &mut impl Write) -> bool {
    let Some(missing) = info.missing(wanted) else {
        return true;
    };
    let (what, instead) = capability(wanted);
    say!(
        out,
        "not on this TV: {what} ({}); {instead}",
        reason(missing)
    );
    false
}

/// `adb helper info`.
pub(crate) async fn info(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    with_helper("helper info", tv, files, out, async |running, out| {
        let info = running.helper.info();
        say!(out, "helper version    {}", info.helper);
        say!(out, "protocol          {}", info.protocol);
        say!(out, "size of its file  {} bytes", DEX.len());
        say!(out, "Android API level {}", info.sdk);
        say!(out, "what it can do on this TV:");
        for &known in Capability::ALL {
            let (what, instead) = capability(known);
            let told = info.missing(known).map_or_else(
                || format!("yes  {what}"),
                |missing| format!("NO   {what}: {}; {instead}", reason(missing)),
            );
            say!(out, "  {:<12}{told}", known.word());
        }
        Ok(())
    })
    .await
}

/// `adb helper apps`, with the images saved into `banners` if given.
pub(crate) async fn apps(
    tv: &Tv,
    banners: Option<&Path>,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    with_helper("helper apps", tv, files, out, async |running, out| {
        let helper = running.helper;
        if !has(helper.info(), Capability::Apps, out) {
            return Ok(());
        }
        let started = Instant::now();
        let apps = helper.apps().await;
        let took = started.elapsed().as_millis();
        let apps = match apps {
            Ok(apps) => apps,
            Err(error) => return Err(helper_ended(tv, files, &error, out)),
        };
        say!(out, "{} apps after {took} ms:", apps.len());
        let width = apps.iter().map(|app| app.component.package().len()).max();
        let width = width.unwrap_or_default().min(60);
        for app in &apps {
            let label = one_line(&app.label);
            say!(
                out,
                "  {:<8}{:<width$}  {}",
                if app.banner { "banner" } else { "icon" },
                app.component.package(),
                if label.is_empty() {
                    "(no name)"
                } else {
                    &label
                }
            );
            // For `helper banner --activity` and `adb launch --activity`.
            say!(out, "          activity {}", app.component.activity());
        }
        match banners {
            Some(dir) if has(helper.info(), Capability::Images, out) => {
                let saved = save_banners(helper, &apps, dir, out).await?;
                saved.map_err(|e| helper_ended(tv, files, &e, out))
            }
            _ => Ok(()),
        }
    })
    .await
}

/// Asks for the image of each app, one after the other so that each time is its own, and saves
/// it. An image that fails is said and counted. The inner error is the end of the helper.
async fn save_banners(
    helper: &Helper,
    apps: &[App],
    dir: &Path,
    out: &mut impl Write,
) -> Result<Result<(), HelperError>, Error> {
    create_dir(dir)?;
    say!(
        out,
        "saving the banner, or else the icon, of each app into {} …",
        dir.display()
    );
    let (mut new, mut there, mut failed) = (0, 0, 0);
    let mut times: Vec<Duration> = Vec::new();
    for app in apps {
        let wanted = if app.banner {
            AppImage::Banner
        } else {
            AppImage::Icon
        };
        let image = match app_image(helper, &app.component, wanted, &mut times).await {
            // The list said that it has one.
            Err(HelperError::Request(RequestError::NotFound)) if app.banner => {
                app_image(helper, &app.component, AppImage::Icon, &mut times).await
            }
            other => other,
        };
        let package = app.component.package();
        let image = match image {
            Ok(image) => image,
            Err(HelperError::Request(why)) => {
                failed += 1;
                let kind = if wanted == AppImage::Banner {
                    "banner"
                } else {
                    "icon"
                };
                say!(out, "  {package}: no {kind}: {why}");
                continue;
            }
            Err(ended) => return Ok(Err(ended)),
        };
        let path = dir.join(image_name(package, &image));
        let took = times.last().copied().unwrap_or_default().as_millis();
        let described = describe(&image);
        match save_new(&path, &image.bytes) {
            Ok(saved) => {
                match saved {
                    Saved::New => new += 1,
                    Saved::There => there += 1,
                }
                let word = saved.word();
                say!(
                    out,
                    "  {package}: {described}, {took} ms: {word} {}",
                    path.display()
                );
            }
            Err(why) => {
                failed += 1;
                say!(out, "  {package}: {described}, {took} ms: not saved: {why}");
            }
        }
    }
    say!(
        out,
        "images: {new} saved, {there} there already, {failed} failed{}",
        summary(&times)
    );
    Ok(Ok(()))
}

/// Asks for an image of an activity and adds the time it took, if it came.
async fn app_image(
    helper: &Helper,
    component: &Component,
    kind: AppImage,
    times: &mut Vec<Duration>,
) -> Result<Image, HelperError> {
    let started = Instant::now();
    let image = helper
        .image(component.package(), Some(component.activity()), kind)
        .await?;
    times.push(started.elapsed());
    Ok(image)
}

/// The shortest, longest and average time per image.
fn summary(times: &[Duration]) -> String {
    let (Some(shortest), Some(longest)) = (times.iter().min(), times.iter().max()) else {
        return String::new();
    };
    let average = times.iter().map(Duration::as_millis).sum::<u128>() / times.len() as u128;
    format!(
        "; per image {} to {} ms, {average} ms on average",
        shortest.as_millis(),
        longest.as_millis()
    )
}

/// An image in words.
fn describe(image: &Image) -> String {
    format!(
        "{} {} x {} pixels, {}, {} bytes",
        image.kind.word(),
        image.width,
        image.height,
        image.format.word(),
        image.bytes.len()
    )
}

fn create_dir(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir).map_err(|source| Error::File {
        path: dir.to_owned(),
        source,
    })
}

/// The file name of an image of `package`: the package, the kind, and the hash of the bytes, so
/// that two images never have one name. It is a file name on Windows as on Linux.
fn image_name(package: &str, image: &Image) -> String {
    let stem = banners::file_stem(package).unwrap_or_else(|| "app".to_owned());
    // Windows takes a name whose part before the first dot is one of these for a device.
    let first = stem.split('.').next().unwrap_or_default();
    let first = first.to_ascii_lowercase();
    let port = first
        .strip_prefix("com")
        .or_else(|| first.strip_prefix("lpt"))
        .is_some_and(|number| number.len() == 1 && number.bytes().all(|b| b.is_ascii_digit()));
    let device = port || matches!(first.as_str(), "con" | "prn" | "aux" | "nul");
    let extension = match image.format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        // A format a later version of the client knows: the file holds the bytes all the same.
        _ => "img",
    };
    format!(
        "{}{stem}-{}-{}.{extension}",
        if device { "_" } else { "" },
        image.kind.word(),
        image.hash
    )
}

/// What happened to an image that was to be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saved {
    /// It is a new file.
    New,
    /// A file with these bytes is there already.
    There,
}

impl Saved {
    fn word(self) -> &'static str {
        match self {
            Self::New => "saved as",
            Self::There => "there already:",
        }
    }
}

/// Writes `bytes` to a new file. An existing file is never written: it is the image already, or
/// an error.
fn save_new(path: &Path, bytes: &[u8]) -> Result<Saved, String> {
    let error = |e: std::io::Error| format!("{}: {e}", path.display());
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path);
    match created {
        Ok(mut file) => {
            file.write_all(bytes).map_err(error)?;
            Ok(Saved::New)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if std::fs::read(path).is_ok_and(|there| there == bytes) {
                Ok(Saved::There)
            } else {
                Err(format!(
                    "{} is there already with other content and is not overwritten",
                    path.display()
                ))
            }
        }
        Err(e) => Err(error(e)),
    }
}

/// The image `helper banner` asks for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wanted<'a> {
    pub(crate) package: &'a str,
    pub(crate) activity: Option<&'a str>,
    pub(crate) kind: AppImage,
}

/// `adb helper banner`.
pub(crate) async fn banner(
    tv: &Tv,
    wanted: &Wanted<'_>,
    file: &Path,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    if file.exists() {
        return Err(Error::Adb(format!(
            "{} is there already and is not overwritten: give another name; nothing was sent",
            file.display()
        )));
    }
    with_helper("helper banner", tv, files, out, async |running, out| {
        let helper = running.helper;
        if !has(helper.info(), Capability::Images, out) {
            return Ok(());
        }
        let started = Instant::now();
        let image = helper
            .image(wanted.package, wanted.activity, wanted.kind)
            .await;
        let took = started.elapsed().as_millis();
        let image = match image {
            Ok(image) => image,
            Err(HelperError::Request(why)) => {
                return Err(Error::Adb(no_image(tv, files, wanted, why)));
            }
            Err(ended) => return Err(helper_ended(tv, files, &ended, out)),
        };
        say!(out, "{}, after {took} ms", describe(&image));
        let saved = save_new(file, &image.bytes).map_err(Error::Adb)?;
        say!(out, "{} {}", saved.word(), file.display());
        Ok(())
    })
    .await
}

/// Why there is no image, and what to try.
fn no_image(tv: &Tv, files: &Files, wanted: &Wanted<'_>, why: RequestError) -> String {
    let icon = wanted.kind == AppImage::Icon;
    let kind = if icon { "icon" } else { "banner" };
    let next = match why {
        RequestError::NotFound => {
            let activity = if wanted.activity.is_none() {
                "--activity with the activity it lists"
            } else {
                "another activity"
            };
            let icon = if icon { "" } else { ", or --icon" };
            format!(
                "the TV does not have the app, or the app does not have the image. Check the \
                 package with `{}`; try {activity}{icon}",
                tv.command("helper apps", files)
            )
        }
        other => format!("{other}. Report it with the TV's model"),
    };
    format!("no {kind} of {}: {next} (kind Request)", wanted.package)
}

/// `adb helper inputs`.
pub(crate) async fn inputs(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    with_helper("helper inputs", tv, files, out, async |running, out| {
        let helper = running.helper;
        if !has(helper.info(), Capability::Inputs, out) {
            return Ok(());
        }
        let started = Instant::now();
        let inputs = helper.inputs().await;
        let took = started.elapsed().as_millis();
        let inputs = match inputs {
            Ok(inputs) => inputs,
            Err(error) => return Err(helper_ended(tv, files, &error, out)),
        };
        say!(out, "asked the helper for the inputs: {took} ms");
        let requests = running.requests;
        let shell = match timed("the inputs", query::inputs(requests), out).await {
            Ok(shell) => Some(shell),
            Err(error) if connection_ended(&error) => {
                return Err(query_failed(tv, files, &error));
            }
            Err(error) => {
                let error = query_failed(tv, files, &error);
                say!(out, "HDMI ports and devices are left out: {error}");
                None
            }
        };
        let labels = user_labels(requests, tv, files, out).await?;
        print_inputs(&inputs, shell.as_ref(), labels.as_ref(), out);
        Ok(())
    })
    .await
}

/// The helper's inputs, each with what the shell tells of the same input.
fn print_inputs(
    inputs: &[TvInput],
    shell: Option<&Inputs>,
    labels: Option<&InputLabels>,
    out: &mut impl Write,
) {
    say!(
        out,
        "{} inputs from the helper; * marks the one the TV shows",
        inputs.len()
    );
    let is_shown = |id: &str| shell.is_some_and(|shell| shell.shown.as_deref() == Some(id));
    for input in inputs {
        let same = shell.and_then(|shell| shell.inputs.iter().find(|other| other.id == input.id));
        let name = same.map_or_else(|| kind(input.kind, None), |same| kind(same.kind, same.port));
        input_line(&input.id, &name, input.state, is_shown(&input.id), out);
        let label = one_line(&input.label);
        let label = if label.is_empty() { "(none)" } else { &label };
        detail(out, "TV's label", label);
        // Most TVs refuse the helper these two; the shell's query tells them.
        let custom = input.custom_label.as_deref();
        if custom.is_some() && custom != labels.and_then(|labels| labels.label(&input.id)) {
            let custom = one_line(custom.unwrap_or_default());
            detail(out, "your label", &format!("{custom} (told by the helper)"));
        }
        if input.hidden == Some(true) && !labels.is_some_and(|labels| labels.is_hidden(&input.id)) {
            detail(out, "hidden", "yes, by you (told by the helper)");
        }
        user_label(&input.id, labels, out);
        if let Some(device) = same.and_then(|same| same.device.as_deref()) {
            detail(out, "device", device);
        }
        if let Some(same) = same
            && same.kind != input.kind
        {
            let differs = format!(
                "{} (Android type {})",
                kind(input.kind, None),
                input.type_number
            );
            detail(out, "for the helper", &differs);
        }
        if let Some(parent) = &input.parent {
            detail(out, "belongs to", &one_line(parent));
        }
    }
    let Some(shell) = shell else {
        return;
    };
    for input in &shell.inputs {
        if !inputs.iter().any(|other| other.id == input.id) {
            say!(
                out,
                "only the shell lists: {} ({})",
                kind(input.kind, input.port),
                one_line(&input.id)
            );
        }
    }
    say!(out, "shown now: {}", shown(shell));
}

/// Artwork that is asked for: its session, the package and the hash.
type Ask = (SessionId, String, ImageHash);

/// What came of it, with the time it took.
type Answer = (Ask, Result<Image, HelperError>, Duration);

/// What a watch counted.
#[derive(Debug, Default)]
struct Counts {
    foreground: usize,
    media: usize,
    gone: usize,
    missed: u32,
    artwork: usize,
    trips: RoundTrips,
}

/// The time of a round trip that is told when it happens, not only in the summary.
const LATE_ANSWER: Duration = Duration::from_secs(1);

/// `adb helper watch`: until `stop`, or for `seconds`.
pub(crate) async fn watch(
    tv: &Tv,
    seconds: Option<Duration>,
    artwork: Option<&Path>,
    files: &Files,
    stop: impl Future<Output = ()>,
    out: &mut impl Write,
) -> Result<(), Error> {
    if let Some(dir) = artwork {
        create_dir(dir)?;
    }
    with_helper("helper watch", tv, files, out, async |mut running, out| {
        let info = running.helper.info();
        let media = has(info, Capability::Media, out);
        let foreground = has(info, Capability::Foreground, out);
        if !media && !foreground {
            say!(out, "nothing to watch on this TV");
            return Ok(());
        }
        // Without sessions there is no artwork to miss.
        let artwork = artwork.filter(|_| media && has(info, Capability::Artwork, out));
        let time = seconds.map_or_else(
            || "until Ctrl+C".to_owned(),
            |time| format!("for {} s, or until Ctrl+C", time.as_secs()),
        );
        say!(out, "watching {time}; the current state comes first …");
        let started = Instant::now();
        let mut counts = Counts::default();
        let result = watching(
            &mut running,
            (media, foreground),
            seconds.map(|time| started + time),
            artwork,
            stop,
            started,
            &mut counts,
            out,
        )
        .await;
        say!(
            out,
            "{} lines of the app in front, {} of media, {} sessions gone, {} events missed, {} \
             artworks transferred",
            counts.foreground,
            counts.media,
            counts.gone,
            counts.missed,
            counts.artwork
        );
        say!(out, "{}", counts.trips.summary());
        if let Err(error) = result {
            return Err(helper_ended(tv, files, &error, out));
        }
        let closing = Instant::now();
        running.helper.close().await;
        say!(
            out,
            "the helper was asked to exit and its command is closed, after {} ms",
            closing.elapsed().as_millis()
        );
        Ok(())
    })
    .await
}

/// Prints the events until the time is over, `stop`, or the end of the helper, which is the
/// error. Artwork is asked for next to it, so that it holds no event back.
#[allow(clippy::too_many_arguments)]
async fn watching(
    running: &mut Running<'_>,
    (media, foreground): (bool, bool),
    deadline: Option<Instant>,
    artwork: Option<&Path>,
    stop: impl Future<Output = ()>,
    started: Instant,
    counts: &mut Counts,
    out: &mut impl Write,
) -> Result<(), HelperError> {
    let helper = running.helper;
    let mut at = |line: &str| {
        let elapsed = started.elapsed().as_secs_f64();
        say!(out, "[{elapsed:>8.2} s] {line}");
    };
    let mut tick = awake_ticks();
    let mut connected = true;
    helper.watch(media, foreground).await?;
    // From here on: a TV that takes its time for the request is no standstill of the probe.
    let mut awake = Awake::new(SystemTime::now());
    let mut seen: HashSet<ImageHash> = HashSet::new();
    let mut waiting: VecDeque<Ask> = VecDeque::new();
    let mut asked: Option<Pin<Box<dyn Future<Output = Answer> + '_>>> = None;
    let over = async {
        match deadline {
            Some(deadline) => tokio::time::sleep_until(deadline).await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(over, stop);
    loop {
        if asked.is_none()
            && let Some(ask) = waiting.pop_front()
        {
            asked = Some(Box::pin(async move {
                let began = Instant::now();
                let image = helper.artwork(ask.0, ask.2).await;
                (ask, image, began.elapsed())
            }));
        }
        let answer = async {
            match asked.as_mut() {
                Some(asked) => asked.await,
                None => std::future::pending().await,
            }
        };
        // Whatever comes first after a standstill, the standstill is told before it.
        let mut told = |at: &mut dyn FnMut(&str)| {
            if let Some(line) = awake.check(SystemTime::now()) {
                at(&line);
            }
        };
        tokio::select! {
            _ = tick.tick() => told(&mut at),
            event = running.connection.recv(), if connected => {
                told(&mut at);
                match event {
                    Ok(ConnectionEvent::RoundTrip(time)) => {
                        counts.trips.add(time);
                        if time >= LATE_ANSWER {
                            let time = time.as_millis();
                            at(&format!("the TV answered a round trip after {time} ms"));
                        }
                    }
                    // The reason comes with the end of the helper.
                    Err(broadcast::error::RecvError::Closed) => connected = false,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                }
            }
            () = &mut over => {
                told(&mut at);
                at("the time is over; closing");
                return Ok(());
            }
            () = &mut stop => {
                told(&mut at);
                at("stopped; closing");
                return Ok(());
            }
            event = running.events.recv() => { told(&mut at); match event {
                Ok(Event::Foreground(front)) => {
                    counts.foreground += 1;
                    let name = front.activity.map_or_else(
                        || "no activity told".to_owned(),
                        |activity| activity.to_string(),
                    );
                    let used = if front.in_use { "in use" } else { "not in use (standby)" };
                    at(&format!("in front: {name}; the TV is {used}"));
                }
                Ok(Event::Media(session)) => {
                    counts.media += 1;
                    at(&media_line(&session));
                    if let (Some(_), Some(art)) = (artwork, session.artwork)
                        && seen.insert(art.hash)
                    {
                        waiting.push_back((session.id, session.package, art.hash));
                    }
                }
                Ok(Event::MediaGone(id)) => {
                    counts.gone += 1;
                    at(&format!("media {id} is gone"));
                }
                Ok(Event::Missed(missed)) => {
                    counts.missed += missed;
                    at(&format!("{missed} events missed; asking for the current state again"));
                    helper.watch(media, foreground).await?;
                    // The probe waited for the TV and did not tick.
                    awake = Awake::new(SystemTime::now());
                }
                Ok(_) => at("an event the probe does not know"),
                Err(reason) => {
                    // With the reason: the error itself goes to standard error, which a tester
                    // who writes the output to a file does not send.
                    at(&how_it_ended(&reason));
                    return Err(reason);
                }
            } },
            ((_, package, hash), image, took) = answer => {
                told(&mut at);
                asked = None;
                match image {
                    Ok(image) => {
                        counts.artwork += 1;
                        let described = describe(&image);
                        let took = took.as_millis();
                        let path = artwork.unwrap_or(Path::new("")).join(image_name(&package, &image));
                        let result = match save_new(&path, &image.bytes) {
                            Ok(saved) => format!("{} {}", saved.word(), path.display()),
                            Err(why) => format!("not saved: {why}"),
                        };
                        at(&format!("artwork {hash}: {described}, {took} ms: {result}"));
                    }
                    Err(HelperError::Request(why)) => {
                        // Another image by now; this one may come back.
                        if why == RequestError::Gone {
                            seen.remove(&hash);
                        }
                        at(&format!("artwork {hash}: {why}"));
                    }
                    // The events tell the end of the helper.
                    Err(_) => {}
                }
            }
        }
    }
}

/// A media session on one line. What the app does not give is left out.
fn media_line(session: &MediaSession) -> String {
    let mut line = format!(
        "media {} {}: {}",
        session.id,
        one_line(&session.package),
        state(session.state)
    );
    match session.position_now() {
        Some(now) => line += &format!(" at {}", clock_time(now)),
        None => line += ", position not told",
    }
    if let Some(duration) = session.duration {
        line += &format!(" of {}", clock_time(duration));
    }
    if let Some(position) = session.position
        && session.state.advances()
        && (position.speed() - 1.0).abs() > f32::EPSILON
    {
        line += &format!(", speed {}", position.speed());
    }
    if session.button {
        line += ", gets the media keys";
    }
    for (what, text) in [
        ("title", &session.title),
        ("artist", &session.artist),
        ("album", &session.album),
        ("subtitle", &session.subtitle),
    ] {
        if let Some(text) = text {
            line += &format!("; {what} \"{}\"", one_line(text));
        }
    }
    if let Some(artwork) = session.artwork {
        line += &format!("; artwork {}, {} bytes", artwork.hash, artwork.size);
    }
    if let Some(address) = &session.artwork_address {
        line += &format!("; artwork address {}", one_line(address));
    }
    line
}

/// `adb helper remove`.
pub(crate) async fn remove(tv: &Tv, files: &Files, out: &mut impl Write) -> Result<(), Error> {
    header(out, "helper remove", tv);
    let client = connect(tv, files, out).await?;
    let requests = client.requests();
    let result = helper::remove(&requests).await;
    let separated = requests.separated();
    client.close().await;
    match result {
        Ok(()) if separated => {
            say!(
                out,
                "removed: no file {DIRECTORY}/{FILE_PREFIX}* is left on the TV"
            );
            Ok(())
        }
        Ok(()) => {
            say!(
                out,
                "nothing to remove: the TV has no shell_v2, so the helper is never written to it"
            );
            Ok(())
        }
        Err(RemoveError::Client(error)) => Err(failed(tv, files, &error)),
        Err(RemoveError::Failed { exit_code }) => Err(Error::Adb(format!(
            "the TV did not delete the helper's files {DIRECTORY}/{FILE_PREFIX}* ({}). Report it \
             (kind NotRemoved)",
            exit(exit_code)
        ))),
        Err(other) => Err(Error::Adb(other.to_string())),
    }
}

#[cfg(test)]
mod tests;

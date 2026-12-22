//! The file that keeps the list of installed apps of a TV across restarts (design D4 of the change
//! shield-apps, design D5 of the change adb-features): `<data dir>/<directory>/<tv id>/apps.json`.
//! The directory is the caller's: each source of a list has its own.
//!
//! The file holds only the package, the name and, if there is one, the activity of each app, and
//! when the list was read; never a banner address. It is written atomically (a temporary file,
//! synced, then renamed), and ignored when it is damaged, too large or of another version.
//!
//! For a TV with ADB it also holds the TV's inputs, in the optional member `inputs`, and which
//! answers of the TV they were joined from, in `inputs_from` ([`load_lists`], [`store_lists`]). A
//! list without them is written without the members, so the file of a SHIELD ([`load`], [`store`])
//! does not know them.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tracing::debug;

use super::list::{InstalledApp, InstalledApps};
use crate::adb::sources::{Input, Lists, ToldBy, bounded};

/// The name of the kept list in the directory of a TV.
pub const FILE_NAME: &str = "apps.json";

/// The largest kept list that is read.
pub const MAX_FILE: u64 = 1024 * 1024;

/// The version of the kept list.
pub const VERSION: u32 = 1;

/// The directory of the TV `tv` in the directory `name` of `data_dir`; `None` for an identifier
/// that is no plain name: only ASCII letters, digits, `-`, `_`, `:` and `.`, not starting with a
/// dot.
#[must_use]
pub fn dir_of(data_dir: &Path, name: &str, tv: &str) -> Option<PathBuf> {
    is_plain_name(tv).then(|| data_dir.join(name).join(tv))
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}

/// Why a kept list was ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ignored {
    /// It cannot be read.
    Unreadable(String),
    /// It is larger than [`MAX_FILE`].
    TooLarge,
    /// It is not a kept list of [`VERSION`]. The reason quotes no text of the file.
    Damaged(String),
}

impl fmt::Display for Ignored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(f, "it cannot be read: {error}"),
            Self::TooLarge => write!(f, "it is larger than {MAX_FILE} bytes"),
            Self::Damaged(error) => write!(f, "it is damaged: {error}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct KeptFile {
    version: u32,
    read: String,
    apps: Vec<KeptApp>,
    /// A list of [`KeptInput`], read one by one; null without inputs.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    inputs: Value,
    /// The names of [`ToldBy`] in a list; null if the inputs were never read.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    inputs_from: Value,
}

/// The names of the answers in the member `inputs_from`.
const HELPER: &str = "helper";
const SHELL: &str = "shell";
const LABELS: &str = "labels";

#[derive(Serialize, Deserialize)]
struct KeptApp {
    package: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    activity: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct KeptInput {
    id: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<u8>,
}

/// The content of a kept list of apps.
#[must_use]
pub fn render(apps: &InstalledApps, read: SystemTime) -> Vec<u8> {
    let lists = Lists {
        apps: apps.clone(),
        ..Lists::default()
    };
    render_lists(&lists, read)
}

/// The content of the kept lists of a TV with ADB.
#[must_use]
pub fn render_lists(lists: &Lists, read: SystemTime) -> Vec<u8> {
    let Lists {
        inputs,
        inputs_told_by,
        apps,
    } = lists;
    let inputs: Vec<KeptInput> = inputs
        .iter()
        .map(|input| KeptInput {
            id: input.id.clone(),
            name: input.name.clone(),
            port: input.port,
        })
        .collect();
    let file = KeptFile {
        version: VERSION,
        read: OffsetDateTime::from(read)
            .format(&Rfc3339)
            .unwrap_or_default(),
        apps: apps
            .apps()
            .iter()
            .map(|app| KeptApp {
                package: app.package.clone(),
                name: apps
                    .names()
                    .get(&app.package)
                    .cloned()
                    .unwrap_or_else(|| app.name.clone()),
                activity: app.activity.clone(),
            })
            .collect(),
        inputs: if inputs.is_empty() {
            Value::Null
        } else {
            serde_json::to_value(inputs).unwrap_or_default()
        },
        inputs_from: told_by_names(*inputs_told_by),
    };
    // Plain strings and numbers always serialise.
    serde_json::to_vec(&file).unwrap_or_default()
}

/// The member `inputs_from`; null for none.
fn told_by_names(told_by: ToldBy) -> Value {
    let ToldBy {
        helper,
        shell,
        labels,
    } = told_by;
    let names: Vec<&str> = [(HELPER, helper), (SHELL, shell), (LABELS, labels)]
        .into_iter()
        .filter_map(|(name, told)| told.then_some(name))
        .collect();
    if names.is_empty() {
        Value::Null
    } else {
        names.into()
    }
}

/// Reads the apps of a kept list.
///
/// # Errors
///
/// [`Ignored::Damaged`] for anything but a kept list of [`VERSION`].
pub fn parse(bytes: &[u8]) -> Result<InstalledApps, Ignored> {
    parse_lists(bytes).map(|lists| lists.apps)
}

/// Reads the content of the kept lists of a TV with ADB. An input that cannot be read is left out,
/// and a member `inputs` that is no list counts as none: the rest of the file is still good, and
/// the inputs are read from the TV again at the next connection. Then `inputs_from` does not count
/// either, so that whatever the TV answers next replaces the inputs. A name in `inputs_from` that
/// is not known is left out.
///
/// # Errors
///
/// As for [`parse`].
pub fn parse_lists(bytes: &[u8]) -> Result<Lists, Ignored> {
    let file: KeptFile = serde_json::from_slice(bytes).map_err(damaged)?;
    if file.version != VERSION {
        return Err(Ignored::Damaged(format!("version {}", file.version)));
    }
    OffsetDateTime::parse(&file.read, &Rfc3339)
        .map_err(|error| Ignored::Damaged(format!("the time: {error}")))?;
    let apps = file.apps.into_iter().map(|app| InstalledApp {
        package: app.package,
        name: app.name,
        activity: app.activity,
    });
    let told = |name: &str| {
        let names = file.inputs_from.as_array();
        names.is_some_and(|names| names.iter().any(|told| told == name))
    };
    let told_by = ToldBy {
        helper: told(HELPER),
        shell: told(SHELL),
        labels: told(LABELS),
    };
    let (inputs, all) = inputs(file.inputs);
    Ok(Lists {
        inputs_told_by: if all { told_by } else { ToldBy::default() },
        inputs,
        apps: InstalledApps::new(apps),
    })
}

/// Why a file is no kept list, without the parser's own message: that can quote a name from the
/// file, and names are not for the log.
fn damaged(error: serde_json::Error) -> Ignored {
    Ignored::Damaged(format!(
        "{:?} error at line {} column {}",
        error.classify(),
        error.line(),
        error.column()
    ))
}

/// The inputs of the member `inputs` that can be read, and whether these are all of them.
fn inputs(member: Value) -> (Vec<Input>, bool) {
    let entries = match member {
        Value::Null => return (Vec::new(), true),
        Value::Array(entries) => entries,
        _ => {
            debug!("the kept inputs are no list: they are left out");
            return (Vec::new(), false);
        }
    };
    let kept = entries.len();
    let inputs = bounded(entries.into_iter().filter_map(|entry| {
        let input: KeptInput = serde_json::from_value(entry).ok()?;
        Input::new(&input.id, &input.name, input.port)
    }));
    let left_out = kept - inputs.len();
    if left_out > 0 {
        debug!(left_out, "kept inputs that cannot be used are left out");
    }
    (inputs, left_out == 0)
}

/// Reads the kept list of apps of `dir`: `None` if there is none, and `None` with the reason if it
/// cannot be used. Blocking.
#[must_use]
pub fn load(dir: &Path) -> (Option<InstalledApps>, Option<Ignored>) {
    let (lists, ignored) = load_lists(dir);
    (lists.map(|lists| lists.apps), ignored)
}

/// Reads the kept lists of a TV with ADB, as [`load`] does. Blocking.
#[must_use]
pub fn load_lists(dir: &Path) -> (Option<Lists>, Option<Ignored>) {
    let file = match fs::File::open(dir.join(FILE_NAME)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (None, None),
        Err(error) => return (None, Some(Ignored::Unreadable(error.to_string()))),
    };
    let mut bytes = Vec::new();
    if let Err(error) = file.take(MAX_FILE + 1).read_to_end(&mut bytes) {
        return (None, Some(Ignored::Unreadable(error.to_string())));
    }
    if bytes.len() as u64 > MAX_FILE {
        return (None, Some(Ignored::TooLarge));
    }
    match parse_lists(&bytes) {
        Ok(lists) => (Some(lists), None),
        Err(ignored) => (None, Some(ignored)),
    }
}

/// Writes the kept list of apps of `dir` atomically: a temporary file, written and synced, then
/// renamed over the old one. Blocking.
///
/// # Errors
///
/// When the directory cannot be created or written.
pub fn store(dir: &Path, apps: &InstalledApps, read: SystemTime) -> io::Result<()> {
    write(dir, &render(apps, read))
}

/// Writes the kept lists of a TV with ADB, as [`store`] does. Blocking.
///
/// # Errors
///
/// As for [`store`].
pub fn store_lists(dir: &Path, lists: &Lists, read: SystemTime) -> io::Result<()> {
    write(dir, &render_lists(lists, read))
}

fn write(dir: &Path, content: &[u8]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE_NAME);
    let temporary = dir.join(format!("{FILE_NAME}.tmp"));
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Deletes the directory of a TV with its kept list; one that is not there is fine. Blocking.
///
/// # Errors
///
/// When it exists and cannot be deleted.
pub fn remove(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes from the directory `name` of `data_dir` the directory of every TV not in `keep`
/// (design D10 of the change shield-apps), and returns the TVs they were of. What cannot be
/// deleted is logged. Blocking.
pub fn remove_others(data_dir: &Path, name: &str, keep: &HashSet<String>) -> Vec<String> {
    let Ok(entries) = fs::read_dir(data_dir.join(name)) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if keep.contains(name) || !is_plain_name(name) {
            continue;
        }
        match remove(&entry.path()) {
            Ok(()) => removed.push(name.to_owned()),
            Err(error) => debug!(tv = name, %error, "the kept app list cannot be deleted"),
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "intg-androidtv-installed-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("a directory");
            Self(dir)
        }

        fn tv(&self) -> PathBuf {
            dir_of(&self.0, "shield", "0A1B2C3D4E5F").expect("a plain name")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn app(package: &str, name: &str) -> InstalledApp {
        InstalledApp {
            package: package.to_owned(),
            name: name.to_owned(),
            activity: None,
        }
    }

    #[test]
    fn a_kept_list_comes_back_with_only_package_and_name() {
        let apps = InstalledApps::new(vec![
            app("org.xbmc.kodi.beta", "Kodi"),
            app("org.xbmc.kodi", "Kodi"),
            app("com.netflix.ninja", "Netflix"),
        ]);
        let bytes = render(
            &apps,
            SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        );
        let text = String::from_utf8(bytes.clone()).expect("UTF-8");
        assert!(text.starts_with(r#"{"version":1,"read":"2027-01-15T08:00:00Z","apps":["#));
        assert!(!text.contains("http"), "no banner address: {text}");
        assert!(text.contains(r#"{"package":"org.xbmc.kodi.beta","name":"Kodi"}"#));
        assert_eq!(parse(&bytes), Ok(apps));
    }

    #[test]
    fn an_activity_is_kept_and_an_app_without_one_has_no_member_for_it() {
        let mut netflix = app("com.netflix.ninja", "Netflix");
        netflix.activity = Some("com.netflix.ninja.MainActivity".to_owned());
        let apps = InstalledApps::new([netflix, app("org.xbmc.kodi", "Kodi")]);
        let bytes = render(&apps, SystemTime::UNIX_EPOCH);
        assert_eq!(
            String::from_utf8(bytes.clone()).expect("UTF-8"),
            concat!(
                r#"{"version":1,"read":"1970-01-01T00:00:00Z","apps":["#,
                r#"{"package":"org.xbmc.kodi","name":"Kodi"},"#,
                r#"{"package":"com.netflix.ninja","name":"Netflix","#,
                r#""activity":"com.netflix.ninja.MainActivity"}]}"#,
            )
        );
        assert_eq!(parse(&bytes), Ok(apps));
    }

    #[test]
    fn a_damaged_or_other_kept_list_is_ignored() {
        for (bytes, expected) in [
            (&b"{"[..], "Eof error at line 1 column 1"),
            (
                br#"{"version":2,"read":"2026-12-19T10:00:00Z","apps":[]}"#,
                "version 2",
            ),
            (br#"{"version":1,"read":"yesterday","apps":[]}"#, "the time"),
            (
                br#"{"version":1,"read":"2026-12-19T10:00:00Z"}"#,
                "Data error at line 1 column 43",
            ),
        ] {
            match parse(bytes) {
                Err(Ignored::Damaged(reason)) => assert!(reason.contains(expected), "{reason}"),
                other => panic!("{other:?}"),
            }
        }
    }

    /// The reason is for the log, which has no name of an app or an input (design D14 of the change
    /// adb-features): where the damage is, and nothing of what is there.
    #[test]
    fn the_reason_quotes_nothing_from_the_file() {
        for file in [
            r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":"Secret"}"#,
            r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":["Secret"]}"#,
            r#"{"version":"Secret","read":"2026-12-19T10:00:00Z","apps":[]}"#,
            r#"{"version":1,"read":"Secret","apps":[]}"#,
            r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":[],"apps":["Secret"]}"#,
            r#"{"version":1,"read":"2026-12-19T10:00:00Z","apps":[{"package":"a","name":"Secret"#,
            r#""Secret""#,
        ] {
            let ignored = parse(file.as_bytes()).expect_err("no kept list");
            for text in [ignored.to_string(), format!("{ignored:?}")] {
                assert!(!text.contains("Secret"), "{text}");
            }
        }
    }

    #[test]
    fn a_missing_too_large_or_damaged_file_is_none() {
        let dir = Dir::new();
        let tv = dir.tv();
        assert_eq!(load(&tv), (None, None));
        fs::create_dir_all(&tv).expect("a directory");
        fs::write(tv.join(FILE_NAME), vec![b' '; 1024 * 1024 + 1]).expect("written");
        assert_eq!(load(&tv), (None, Some(Ignored::TooLarge)));
        fs::write(tv.join(FILE_NAME), "[]").expect("written");
        assert!(matches!(load(&tv), (None, Some(Ignored::Damaged(_)))));
        let apps = InstalledApps::new(vec![app("org.xbmc.kodi", "Kodi")]);
        store(&tv, &apps, SystemTime::now()).expect("kept");
        assert_eq!(load(&tv), (Some(apps), None));
        assert!(!tv.join(format!("{FILE_NAME}.tmp")).exists());
    }

    #[test]
    fn only_plain_names_get_a_directory() {
        let data = Path::new("/data");
        assert_eq!(
            dir_of(data, "shield", "AA:BB:CC:DD:EE:FF"),
            Some(PathBuf::from("/data/shield/AA:BB:CC:DD:EE:FF"))
        );
        assert_eq!(
            dir_of(data, "shield", "living-room_2.tv"),
            Some(PathBuf::from("/data/shield/living-room_2.tv"))
        );
        for name in ["", ".", "..", ".hidden", "a/b", "a\\b", "ä", "a b"] {
            assert_eq!(dir_of(data, "shield", name), None, "{name:?}");
        }
    }

    #[test]
    fn the_directories_of_other_tvs_are_deleted() {
        let dir = Dir::new();
        for tv in ["KEEP", "GONE", "ALSO_GONE"] {
            let path = dir_of(&dir.0, "shield", tv).expect("a plain name");
            fs::create_dir_all(&path).expect("a directory");
            fs::write(path.join(FILE_NAME), "{}").expect("written");
        }
        fs::create_dir_all(dir.0.join("shield").join(".other")).expect("a directory");
        let other = dir_of(&dir.0, "other", "GONE").expect("a plain name");
        fs::create_dir_all(&other).expect("a directory");
        let keep = HashSet::from(["KEEP".to_owned()]);
        let mut removed = remove_others(&dir.0, "shield", &keep);
        removed.sort();
        assert_eq!(removed, ["ALSO_GONE", "GONE"]);
        assert!(dir.0.join("shield/KEEP/apps.json").exists());
        assert!(!dir.0.join("shield/GONE").exists());
        assert!(dir.0.join("shield/.other").exists(), "not a TV's");
        assert!(other.exists(), "in another directory");
        assert!(remove_others(&dir.0.join("nothing"), "shield", &keep).is_empty());
        remove(&dir.0.join("shield/KEEP")).expect("deleted");
        remove(&dir.0.join("shield/KEEP")).expect("deleted twice is fine");
    }

    /// Design D6: the published list marks the apps with a kept banner, and a change of the marks
    /// alone is published but not written.
    #[test]
    fn the_marks_of_kept_banners_do_not_change_the_apps() {
        let apps = InstalledApps::new(vec![
            app("org.xbmc.kodi", "Kodi"),
            app("com.netflix.ninja", "Netflix"),
        ]);
        let kept = BTreeSet::from(["org.xbmc.kodi".to_owned(), "com.example.gone".to_owned()]);
        let marked = apps.clone().with_banners(&kept);
        assert!(marked.has_banner("org.xbmc.kodi"));
        assert!(!marked.has_banner("com.netflix.ninja"));
        assert!(!marked.has_banner("com.example.gone"), "not in the list");
        assert_ne!(marked, apps);
        assert!(marked.same_apps(&apps));
        assert_eq!(
            render(&marked, SystemTime::UNIX_EPOCH),
            render(&apps, SystemTime::UNIX_EPOCH)
        );
    }

    fn tv_lists() -> Lists {
        let mut kodi = app("org.xbmc.kodi", "Kodi");
        kodi.activity = Some("org.xbmc.kodi.Splash".to_owned());
        let input = |id, name, port| Input::new(id, name, port).expect("an input");
        Lists {
            inputs: vec![
                input("a/.S/HW3", "Kodi", Some(2)),
                input("a/.S/HW6", "AV", None),
            ],
            inputs_told_by: ToldBy {
                helper: true,
                shell: true,
                labels: false,
            },
            apps: InstalledApps::new([kodi]),
        }
    }

    /// The names are kept as the TV and the user gave them, without what makes them unique.
    #[test]
    fn the_inputs_of_a_tv_with_adb_are_kept_after_the_apps() {
        let lists = tv_lists();
        let bytes = render_lists(&lists, SystemTime::UNIX_EPOCH);
        assert_eq!(
            String::from_utf8(bytes.clone()).expect("UTF-8"),
            concat!(
                r#"{"version":1,"read":"1970-01-01T00:00:00Z","apps":["#,
                r#"{"package":"org.xbmc.kodi","name":"Kodi","activity":"org.xbmc.kodi.Splash"}],"#,
                r#""inputs":[{"id":"a/.S/HW3","name":"Kodi","port":2},"#,
                r#"{"id":"a/.S/HW6","name":"AV"}],"inputs_from":["helper","shell"]}"#,
            )
        );
        assert_eq!(parse_lists(&bytes), Ok(lists.clone()));
        // What reads only the apps does not mind the inputs.
        assert_eq!(parse(&bytes), Ok(lists.apps.clone()));

        let dir = Dir::new();
        let tv = dir.tv();
        assert_eq!(load_lists(&tv), (None, None));
        store_lists(&tv, &lists, SystemTime::now()).expect("kept");
        assert_eq!(load_lists(&tv), (Some(lists), None));
    }

    #[test]
    fn a_file_without_inputs_is_that_of_the_apps_alone() {
        let lists = Lists {
            apps: tv_lists().apps,
            ..Lists::default()
        };
        let bytes = render_lists(&lists, SystemTime::UNIX_EPOCH);
        assert_eq!(bytes, render(&lists.apps, SystemTime::UNIX_EPOCH));
        assert!(!String::from_utf8_lossy(&bytes).contains("inputs"));
        assert_eq!(parse_lists(&bytes), Ok(lists));
    }

    /// A box has no inputs, and that was told by its answers. Names of answers that are not known,
    /// and a member that is no list, count as not told.
    #[test]
    fn the_answers_the_inputs_came_from_are_kept_without_inputs_too() {
        let all = ToldBy {
            helper: true,
            shell: true,
            labels: true,
        };
        let lists = Lists {
            inputs_told_by: all,
            ..Lists::default()
        };
        let bytes = render_lists(&lists, SystemTime::UNIX_EPOCH);
        assert_eq!(parse_lists(&bytes), Ok(lists));
        for (member, labels) in [
            (r#"["labels","later",7]"#, true),
            (r#""labels""#, false),
            ("null", false),
            ("{}", false),
        ] {
            let file = format!(
                r#"{{"version":1,"read":"2026-12-19T10:00:00Z","apps":[],"inputs_from":{member}}}"#
            );
            let expected = ToldBy {
                labels,
                ..ToldBy::default()
            };
            let lists = parse_lists(file.as_bytes()).expect("read");
            assert_eq!(lists.inputs_told_by, expected, "{member}");
        }
    }

    #[test]
    fn a_damaged_input_costs_neither_the_others_nor_the_apps() {
        let with = |inputs: &str| {
            let file = format!(
                r#"{{"version":1,"read":"2026-12-19T10:00:00Z",
                    "apps":[{{"package":"org.xbmc.kodi","name":"Kodi"}}],"inputs":{inputs}}}"#
            );
            let lists = parse_lists(file.as_bytes()).expect("read");
            assert_eq!(lists.apps.source_list(), ["Kodi"], "{inputs}");
            lists.inputs
        };
        let good = Input::new("a/.S/HW3", "Console", Some(1)).expect("an input");
        for damaged in [
            "7",
            "null",
            "{}",
            r#"{"id":"a/.S/HW4"}"#,
            r#"{"id":4,"name":"Four"}"#,
            r#"{"id":"a/.S/HW4","name":"Four","port":300}"#,
            r#"{"id":"a/.S/HW4","name":"Four","port":"4"}"#,
            r#"{"id":"","name":"Four"}"#,
            r#"{"id":"a/.S/HW4\n","name":"Four"}"#,
            r#"{"id":"a/.S/HW4","name":" ","port":0}"#,
            // The same input again.
            r#"{"id":"a/.S/HW3","name":"Again","port":2}"#,
        ] {
            let inputs = with(&format!(
                r#"[{{"id":"a/.S/HW3","name":"Console","port":1,"later":true}},{damaged}]"#
            ));
            assert_eq!(inputs, std::slice::from_ref(&good), "{damaged}");
        }
        // Mended: a name with a control character, and a port without a name.
        let mended = with(
            r#"[{"id":"a/.S/HW3","name":" Con\u0007sole","port":1},{"id":"a/.S/HW4","name":"","port":2}]"#,
        );
        assert_eq!(mended[0], good);
        assert_eq!(mended[1].name, "HDMI 2");
        for no_list in ["null", "7", "{}", r#""HDMI 1""#, "[]"] {
            assert_eq!(with(no_list), [], "{no_list}");
        }
        // What is left does not count as told by any answer. Without a member there were no
        // inputs, and the answers told that.
        let told_by = |inputs: &str| {
            let file = format!(
                r#"{{"version":1,"read":"2026-12-19T10:00:00Z","apps":[],{inputs}
                    "inputs_from":["helper","shell","labels"]}}"#
            );
            parse_lists(file.as_bytes()).expect("read").inputs_told_by
        };
        let all = ToldBy {
            helper: true,
            shell: true,
            labels: true,
        };
        for (member, expected) in [
            ("", all),
            (r#""inputs":null,"#, all),
            (r#""inputs":[],"#, all),
            (
                r#""inputs":[{"id":"a/.S/HW3","name":"Console","port":1}],"#,
                all,
            ),
            (r#""inputs":7,"#, ToldBy::default()),
            (r#""inputs":{"id":"a/.S/HW3"},"#, ToldBy::default()),
            (r#""inputs":["Console"],"#, ToldBy::default()),
            (
                r#""inputs":[{"id":"a/.S/HW3","name":"Console","port":1},{"id":7}],"#,
                ToldBy::default(),
            ),
        ] {
            assert_eq!(told_by(member), expected, "{member}");
        }
        let many: Vec<String> = (0..100)
            .map(|n| format!(r#"{{"id":"a/.S/HW{n}","name":"N"}}"#))
            .collect();
        assert_eq!(with(&format!("[{}]", many.join(","))).len(), 64);
    }
}

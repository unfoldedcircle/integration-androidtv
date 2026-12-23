//! The `adb helper` commands against the simulated helper of `fake-tv`. What the simulated TV
//! shows is invented; its images are bytes and no pictures.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::{Arc, Mutex};

use adb_client::core::helper::install::{path, remove_command};
use adb_client::core::query::{input_labels::QUERY as LABELS, inputs::QUERY as INPUTS};
use bytes::Bytes;
use fake_tv::adb::helper::{
    HelperApp, HelperCapability, HelperChange, HelperConfig, HelperFault, HelperForeground,
    HelperImage, HelperInput, HelperMissing, HelperPlayback, HelperSession,
};
use fake_tv::adb::{AdbConfig, Script};
use tokio::sync::Notify;

use super::*;
use crate::adb::tests::{Setup, assert_lines, fixture, text, within};

/// The output of a command that runs, so that a test can wait for a line.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("the output").extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().expect("the output").clone()).expect("text")
    }

    /// Waits until `line` was printed.
    async fn printed(&self, line: &str) {
        while !self.text().contains(line) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

async fn setup(helper: HelperConfig) -> Setup {
    let setup = Setup::new().await;
    setup.adb.set_helper(helper);
    setup
}

fn missing(words: &[(HelperCapability, HelperMissing)]) -> HelperConfig {
    HelperConfig {
        missing: words.to_vec(),
        ..HelperConfig::default()
    }
}

/// The helper's process has ended: nothing of it stays but its file.
async fn assert_no_process(setup: &Setup) {
    within(setup.adb.wait_for(|record| record.helpers_running() == 0)).await;
    let violations = setup.adb.record().violations;
    assert!(violations.is_empty(), "{violations:?}");
}

/// The files of a directory with their content, by name.
fn saved(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("the directory")
        .map(|entry| {
            let entry = entry.expect("an entry");
            let name = entry.file_name().into_string().expect("a name");
            (name, std::fs::read(entry.path()).expect("readable"))
        })
        .collect();
    files.sort();
    files
}

async fn info_of(setup: &Setup) -> (Result<(), String>, String) {
    let mut out = Vec::new();
    let result = within(info(&setup.tv, &setup.files, &mut out)).await;
    (result.map_err(|e| e.to_string()), text(out))
}

#[tokio::test]
async fn info_prints_the_file_the_time_the_versions_and_the_capabilities() {
    let setup = setup(missing(&[
        (HelperCapability::Media, HelperMissing::NoPermission),
        (HelperCapability::Artwork, HelperMissing::NoPermission),
        (HelperCapability::Inputs, HelperMissing::NoService),
    ]))
    .await;
    let (result, printed) = info_of(&setup).await;
    result.expect("the helper runs");
    assert_lines(
        &printed,
        &[
            "— ADB helper info for 127.0.0.1",
            &format!("its file: {}, written now", path()),
            "it greeted after ",
            "helper version    0.1.0",
            "Android API level 34",
            "  apps        yes  the apps with their names\n",
            "  inputs      NO   the inputs with the TV's labels: no-service: the TV does not have \
             the service; `adb inputs` lists them without the TV's labels",
            "  media       NO   what plays as it changes: no-permission: the TV refuses it to the \
             user of ADB; `adb media` asks for it",
            "  artwork     NO ",
        ],
    );
    assert!(setup.adb.has_helper_file());
    assert_no_process(&setup).await;

    let (result, printed) = info_of(&setup).await;
    result.expect("the helper runs again");
    assert_lines(&printed, &["was there already"]);
}

#[tokio::test]
async fn info_says_that_a_damaged_file_was_repaired() {
    let setup = setup(HelperConfig::default()).await;
    setup.adb.put_file(path(), "not a dex", 0o444);
    let (result, printed) = info_of(&setup).await;
    result.expect("the helper runs");
    assert_lines(&printed, &["was damaged and written again"]);
}

#[tokio::test]
async fn a_helper_that_cannot_start_prints_its_error_text_and_what_to_do() {
    let setup = setup(HelperConfig {
        fault: Some(HelperFault::ExitBeforeGreeting {
            exit_code: 71,
            error_text: "uc-adb-helper: java.lang.NullPointerException: \u{1b}[2Jconfiguration\n"
                .to_owned(),
        }),
        ..HelperConfig::default()
    })
    .await;
    let (result, printed) = info_of(&setup).await;
    let error = result.expect_err("no helper");
    assert_lines(
        &printed,
        &[
            "starting the helper on the TV …",
            "--- the helper's error text ---\nuc-adb-helper: java.lang.NullPointerException:  \
             [2Jconfiguration\n---\n",
        ],
    );
    assert_eq!(
        error,
        "the helper cannot run on this TV: its process ended before its greeting (exit code 71). \
         Report this with the lines above; `adb foreground`, `media`, `inputs` and `apps` work \
         without the helper (kind Unavailable)"
    );
    // The other commands say the same.
    let mut out = Vec::new();
    let error = within(apps(&setup.tv, None, &setup.files, &mut out)).await;
    let error = error.expect_err("no helper").to_string();
    assert!(error.ends_with("(kind Unavailable)"), "{error}");
    assert_lines(&text(out), &["java.lang.NullPointerException"]);
}

#[tokio::test]
async fn a_tv_without_shell_v2_gets_no_helper_and_has_nothing_to_remove() {
    let setup = Setup::with(AdbConfig::default().without_shell_v2()).await;
    setup.adb.set_helper(HelperConfig::default());
    let (result, _) = info_of(&setup).await;
    let error = result.expect_err("no helper");
    assert_lines(&error, &["shell_v2", "(kind Unavailable)"]);
    let mut out = Vec::new();
    within(remove(&setup.tv, &setup.files, &mut out))
        .await
        .expect("nothing to do");
    assert_lines(&text(out), &["nothing to remove: the TV has no shell_v2"]);
    assert!(setup.adb.record().streams.is_empty());
}

/// Three apps: with a banner, with an icon only, and one whose image the TV fails.
fn some_apps() -> HelperConfig {
    HelperConfig {
        apps: vec![
            HelperApp {
                banner: Some(HelperImage::png(320, 180, "banner of the video app")),
                icon: Some(HelperImage::png(192, 192, "icon of the video app")),
                ..HelperApp::new("com.example.video", "com.example.video.Main", "Vidéo 映画")
            },
            HelperApp {
                icon: Some(HelperImage::png(96, 96, "icon of the music app")),
                ..HelperApp::new("com.example.music", "com.example.music.Tv", "Music\u{7}Box")
            },
            HelperApp {
                icon: Some(HelperImage::png(96, 96, "")),
                ..HelperApp::new("com.example.broken", "com.example.broken.Main", "")
            },
        ],
        ..HelperConfig::default()
    }
}

#[tokio::test]
async fn apps_prints_the_names_and_the_activities() {
    let setup = setup(some_apps()).await;
    let mut out = Vec::new();
    within(apps(&setup.tv, None, &setup.files, &mut out))
        .await
        .expect("the apps");
    assert_lines(
        &text(out),
        &[
            "3 apps after ",
            "  banner  com.example.video   Vidéo 映画\n          activity \
             com.example.video.Main\n",
            "  icon    com.example.music   Music Box\n",
            "  icon    com.example.broken  (no name)\n",
        ],
    );
    assert_no_process(&setup).await;
}

#[tokio::test]
async fn apps_with_banners_saves_an_image_per_app_and_overwrites_none() {
    let setup = setup(some_apps()).await;
    let dir = setup.dir.path().join("banners").join("of the TV");
    let mut out = Vec::new();
    within(apps(&setup.tv, Some(&dir), &setup.files, &mut out))
        .await
        .expect("the apps");
    let banner = ImageHash::of(b"banner of the video app");
    let icon = ImageHash::of(b"icon of the music app");
    let banner_name = format!("com.example.video-banner-{banner}.png");
    let icon_name = format!("com.example.music-icon-{icon}.png");
    assert_lines(
        &text(out),
        &[
            "  com.example.video: banner 320 x 180 pixels, png, 23 bytes, ",
            &format!(" ms: saved as {}", dir.join(&banner_name).display()),
            "  com.example.music: icon 96 x 96 pixels, png, 21 bytes, ",
            "  com.example.broken: no icon: the TV failed the request\n",
            "images: 2 saved, 0 there already, 1 failed; per image ",
            " ms on average",
        ],
    );
    let expected = [
        (icon_name.clone(), b"icon of the music app".to_vec()),
        (banner_name.clone(), b"banner of the video app".to_vec()),
    ];
    assert_eq!(saved(&dir), expected);

    // Again: one is there, and one name is taken by something else.
    std::fs::write(dir.join(&icon_name), "the tester's own").expect("written");
    let mut out = Vec::new();
    within(apps(&setup.tv, Some(&dir), &setup.files, &mut out))
        .await
        .expect("the apps");
    assert_lines(
        &text(out),
        &[
            "there already: ",
            "with other content and is not overwritten",
            "images: 0 saved, 1 there already, 2 failed",
        ],
    );
    assert_eq!(saved(&dir)[0].1, b"the tester's own");
    assert_no_process(&setup).await;
}

#[tokio::test]
async fn a_missing_capability_is_said_with_its_reason_and_is_no_error() {
    use HelperCapability as Can;
    let dir;
    {
        let setup = setup(HelperConfig {
            missing: vec![(Can::Images, HelperMissing::NoApi)],
            ..some_apps()
        })
        .await;
        dir = setup.dir.path().join("banners");
        let mut out = Vec::new();
        within(apps(&setup.tv, Some(&dir), &setup.files, &mut out))
            .await
            .expect("the apps without images");
        assert_lines(
            &text(out),
            &[
                "3 apps after ",
                "not on this TV: the banners and icons of the apps (no-api: the TV's Android does \
                 not have the call); nothing else tells them",
            ],
        );
        assert!(!dir.exists());
    }

    let setup = setup(missing(&[
        (Can::Apps, HelperMissing::Error),
        (Can::Images, HelperMissing::Error),
        (Can::Inputs, HelperMissing::NoService),
        (Can::Media, HelperMissing::NoPermission),
        (Can::Artwork, HelperMissing::NoPermission),
        (Can::Foreground, HelperMissing::NoPermission),
    ]))
    .await;
    let (tv, files) = (&setup.tv, &setup.files);
    let wanted = Wanted {
        package: "com.example.video",
        activity: None,
        kind: AppImage::Banner,
    };
    let file = setup.dir.path().join("banner.png");
    let mut out = Vec::new();
    within(apps(tv, None, files, &mut out)).await.expect("said");
    within(banner(tv, &wanted, &file, files, &mut out))
        .await
        .expect("said");
    within(inputs(tv, files, &mut out)).await.expect("said");
    let stop = std::future::pending();
    within(watch(tv, None, Some(&dir), files, stop, &mut out))
        .await
        .expect("said");
    assert_lines(
        &text(out),
        &[
            "the apps with their names (error: the TV failed it); `adb apps` lists them",
            "the banners and icons of the apps (error",
            "the inputs with the TV's labels (no-service",
            "what plays as it changes (no-permission",
            "the app in front as it changes (no-permission",
            "nothing to watch on this TV",
        ],
    );
    assert!(!file.exists());
    assert_no_process(&setup).await;
}

#[tokio::test]
async fn banner_saves_one_image_and_says_what_to_try_without_one() {
    let setup = setup(some_apps()).await;
    let (tv, files) = (&setup.tv, &setup.files);
    let file = setup.dir.path().join("image.png");
    let wanted = |package, activity, kind| Wanted {
        package,
        activity,
        kind,
    };
    let mut out = Vec::new();
    let video = wanted("com.example.video", None, AppImage::Banner);
    within(banner(tv, &video, &file, files, &mut out))
        .await
        .expect("saved");
    assert_lines(
        &text(out),
        &[
            "banner 320 x 180 pixels, png, 23 bytes, after ",
            &format!("saved as {}\n", file.display()),
        ],
    );
    assert_eq!(
        std::fs::read(&file).expect("a file"),
        b"banner of the video app"
    );

    // The file is there now: nothing is sent.
    let connections = setup.adb.record().connections;
    let error = within(banner(tv, &video, &file, files, &mut Vec::new())).await;
    let error = error.expect_err("refused").to_string();
    assert_lines(&error, &["is not overwritten: give another name"]);
    assert_eq!(setup.adb.record().connections, connections);

    let icon = setup.dir.path().join("icon.png");
    let activity = Some("com.example.music.Tv");
    let music = wanted("com.example.music", activity, AppImage::Banner);
    let error = within(banner(tv, &music, &icon, files, &mut Vec::new())).await;
    let error = error.expect_err("no banner").to_string();
    assert_lines(
        &error,
        &[
            "no banner of com.example.music: the TV does not have the app, or the app does not",
            "`atv-probe adb helper apps 127.0.0.1 --port ",
            "try another activity, or --icon (kind Request)",
        ],
    );
    let music = wanted("com.example.music", activity, AppImage::Icon);
    within(banner(tv, &music, &icon, files, &mut Vec::new()))
        .await
        .expect("saved");
    assert!(icon.exists());

    let bad = wanted("not a package", None, AppImage::Icon);
    let other = setup.dir.path().join("other.png");
    let error = within(banner(tv, &bad, &other, files, &mut Vec::new())).await;
    let error = error.expect_err("refused").to_string();
    assert_lines(&error, &["not allowed: a package"]);
    assert!(!other.exists());
    assert_no_process(&setup).await;
}

const SERVICE: &str = "com.sony.dtv.tvinput.external/.ExternalTvInputService";

fn some_inputs() -> HelperConfig {
    let hdmi =
        |hardware: u32, label: &str| HelperInput::hdmi(&format!("{SERVICE}/HW{hardware}"), label);
    HelperConfig {
        inputs: vec![
            hdmi(4, "HDMI 3/ARC"),
            HelperInput {
                custom_label: Some("Radio".to_owned()),
                hidden: Some(true),
                ..hdmi(5, "HDMI 4")
            },
            HelperInput {
                parent: Some(format!("{SERVICE}/HW4")),
                ..HelperInput::hdmi(&format!("{SERVICE}/HDMI34000B"), "Example Box")
            },
        ],
        ..HelperConfig::default()
    }
}

#[tokio::test]
async fn inputs_prints_the_labels_next_to_kind_and_port() {
    let setup = setup(some_inputs()).await;
    for (query, output) in [
        (INPUTS, fixture!("inputs-sony-input")),
        (LABELS, fixture!("input-labels")),
    ] {
        setup.adb.set_command(query.command, Script::output(output));
    }
    let mut out = Vec::new();
    within(inputs(&setup.tv, &setup.files, &mut out))
        .await
        .expect("the inputs");
    assert_lines(
        &text(out),
        &[
            "asked the helper for the inputs: ",
            "asked the TV's shell for the inputs: ",
            "3 inputs from the helper; * marks the one the TV shows",
            &format!(
                "* HDMI 3            connected                     {SERVICE}/HW4\n    TV's label      \
                 HDMI 3/ARC\n    your label      Games console\n    device          Example Box\n"
            ),
            "    TV's label      HDMI 4\n    your label      Radio (told by the helper)\n    \
             hidden          yes, by you (told by the helper)\n",
            "  device on HDMI 3  connected ",
            &format!("    belongs to      {SERVICE}/HW4\n"),
            &format!("only the shell lists: composite ({SERVICE}/HW6)"),
            &format!("shown now: HDMI 3 ({SERVICE}/HW4)"),
        ],
    );
    assert_no_process(&setup).await;
}

#[tokio::test]
async fn inputs_without_the_shell_s_queries_has_the_labels_of_the_tv() {
    let setup = setup(some_inputs()).await;
    let mut out = Vec::new();
    within(inputs(&setup.tv, &setup.files, &mut out))
        .await
        .expect("the inputs");
    assert_lines(
        &text(out),
        &[
            "HDMI ports and devices are left out: the TV's answer to the query \"inputs\"",
            "your labels are left out: ",
            &format!("  HDMI              connected                     {SERVICE}/HW4\n"),
            "    TV's label      HDMI 3/ARC\n",
        ],
    );
}

fn song(title: &str, position: i64, cover: &str) -> HelperSession {
    HelperSession {
        title: Some(title.to_owned()),
        artist: Some("Zoë Exámple".to_owned()),
        album: Some("An\u{1b}[2JAlbum".to_owned()),
        duration: Some(225_000),
        button: true,
        playback: Some(HelperPlayback {
            state: 2,
            position,
            updated: 24 * 3600 * 1000,
            speed: 1.0,
        }),
        artwork: Some(HelperImage::jpeg(480, 480, cover)),
        ..HelperSession::playing("music", "com.example.music")
    }
}

/// Runs `watch` until `steps`, which gets the output, is done.
async fn watching_until(
    setup: &Setup,
    artwork: Option<&Path>,
    steps: impl AsyncFnOnce(&Shared),
) -> (Result<(), String>, String) {
    let shared = Shared::default();
    let stop = Notify::new();
    let mut out = shared.clone();
    let run = watch(
        &setup.tv,
        None,
        artwork,
        &setup.files,
        stop.notified(),
        &mut out,
    );
    let (result, ()) = within(async {
        tokio::join!(run, async {
            steps(&shared).await;
            stop.notify_one();
        })
    })
    .await;
    let printed = shared.text();
    println!("{printed}");
    (result.map_err(|e| e.to_string()), printed)
}

#[tokio::test]
async fn watch_prints_every_change_saves_artwork_once_and_ends_the_helper() {
    let setup = setup(HelperConfig {
        sessions: vec![song("The First", 62_000, "a cover")],
        ..HelperConfig::default()
    })
    .await;
    let adb = &setup.adb;
    let dir = setup.dir.path().join("artwork");
    let cover = ImageHash::of(b"a cover");
    let other = ImageHash::of(b"another cover");
    let (result, printed) = watching_until(&setup, Some(&dir), async |out| {
        out.printed(&format!("] artwork {cover}: artwork 480 x 480 pixels"))
            .await;
        out.printed("] in front: com.example.launcher/").await;
        // The next track has the same cover, the one after it another.
        adb.change_helper(song("The Second", 0, "a cover"));
        out.printed("The Second").await;
        adb.change_helper(song("The Third", 0, "another cover"));
        out.printed(&format!("] artwork {other}: ")).await;
        adb.change_helper(HelperForeground::app(
            "com.example.tv",
            "com.example.tv.Main",
        ));
        out.printed("com.example.tv.Main; the TV is in use").await;
        let front = HelperForeground::app("com.example.tv", "com.example.tv.Main");
        adb.change_helper(front.in_standby());
        out.printed("the TV is not in use (standby)").await;
        adb.change_helper(HelperChange::SessionEnded("music".to_owned()));
        out.printed(" is gone").await;
    })
    .await;
    result.expect("stopped");
    assert_lines(
        &printed,
        &[
            "watching until Ctrl+C; the current state comes first …",
            &format!(
                " s] media 0 com.example.music: paused at 0:01:02 of 0:03:45, gets the media keys; \
                 title \"The First\"; artist \"Zoë Exámple\"; album \"An [2JAlbum\"; artwork \
                 {cover}, 7 bytes\n"
            )
            .replace("media 0 ", &format!("media {} ", first_session(&printed))),
            "jpeg, 7 bytes, ",
            " s] stopped; closing\n",
            "3 lines of the app in front, 3 of media, 1 sessions gone, 0 events missed, 2 artworks",
            "the helper was asked to exit and its command is closed, after ",
        ],
    );
    let mut expected = [
        (
            format!("com.example.music-artwork-{cover}.jpg"),
            b"a cover".to_vec(),
        ),
        (
            format!("com.example.music-artwork-{other}.jpg"),
            b"another cover".to_vec(),
        ),
    ];
    expected.sort();
    assert_eq!(saved(&dir), expected);
    // The helper was asked to exit, and no image was asked for twice.
    let lines = adb.record().helper_lines;
    assert!(
        lines.last().is_some_and(|line| line.ends_with(" bye")),
        "{lines:?}"
    );
    let asked = lines.iter().filter(|line| line.contains(" artwork "));
    assert_eq!(asked.count(), 2, "{lines:?}");
    assert_no_process(&setup).await;
}

/// The number the helper gave the first session of a watch.
fn first_session(printed: &str) -> &str {
    let (_, rest) = printed.split_once("] media ").expect("a session");
    rest.split(' ').next().expect("a number")
}

#[tokio::test]
async fn watch_goes_on_when_the_artwork_is_gone() {
    let quiet = HelperSession {
        artwork: None,
        ..song("The First", 0, "")
    };
    let setup = setup(HelperConfig {
        sessions: vec![quiet],
        ..HelperConfig::default()
    })
    .await;
    let adb = &setup.adb;
    let dir = setup.dir.path().join("artwork");
    let cover = ImageHash::of(b"a cover");
    let (result, printed) = watching_until(&setup, Some(&dir), async |out| {
        out.printed("The First").await;
        // The helper answers when the session shows another image already.
        adb.set_helper_fault(Some(HelperFault::NoAnswers));
        adb.change_helper(song("The Second", 0, "a cover"));
        adb.wait_for(|record| record.helper_lines.iter().any(|l| l.contains(" artwork ")))
            .await;
        adb.change_helper(song("The Third", 0, "another cover"));
        out.printed("The Third").await;
        adb.set_helper_fault(None);
        out.printed(&format!(
            "] artwork {cover}: the session or its image is gone"
        ))
        .await;
        out.printed(" ms: saved as ").await;
    })
    .await;
    result.expect("stopped");
    assert_lines(&printed, &["1 artworks transferred"]);
    assert_eq!(saved(&dir).len(), 1);
}

#[tokio::test]
async fn watch_ends_after_its_seconds_without_what_the_helper_lacks() {
    let setup = setup(HelperConfig {
        sessions: vec![song("The First", 0, "a cover")],
        ..missing(&[(HelperCapability::Foreground, HelperMissing::NoPermission)])
    })
    .await;
    let mut out = Vec::new();
    let seconds = Some(Duration::from_secs(1));
    let stop = std::future::pending();
    within(watch(
        &setup.tv,
        seconds,
        None,
        &setup.files,
        stop,
        &mut out,
    ))
    .await
    .expect("over");
    let printed = text(out);
    assert_lines(
        &printed,
        &[
            "not on this TV: the app in front as it changes (no-permission",
            "watching for 1 s, or until Ctrl+C",
            "the time is over; closing",
            "0 lines of the app in front, 1 of media, 0 sessions gone, 0 events missed, 0 artworks",
            "round trips: none\n",
        ],
    );
    let lines = setup.adb.record().helper_lines;
    assert!(
        lines[0].ends_with(" watch media=1 foreground=0"),
        "{lines:?}"
    );
    // Artwork is not asked for without a directory.
    assert!(!lines.iter().any(|l| l.contains(" artwork ")), "{lines:?}");
    assert_no_process(&setup).await;
}

#[tokio::test]
async fn watch_says_how_a_helper_that_ends_by_itself_ended() {
    let setup = setup(HelperConfig::default()).await;
    let adb = &setup.adb;
    let (result, printed) = watching_until(&setup, None, async |out| {
        out.printed("in front: ").await;
        adb.set_helper_fault(Some(HelperFault::ExitAfterLines {
            lines: 1,
            exit_code: 69,
            error_text: "uc-adb-helper: the system process of Android is \u{1b}[2Jgone\n"
                .to_owned(),
        }));
        out.printed("] the helper ended: its process ended (exit code 69)\n")
            .await;
    })
    .await;
    assert_eq!(
        result.expect_err("the helper ended"),
        "the helper ended: its process ended (exit code 69). Run the command again, and report \
         this if it repeats (kind Ended)"
    );
    // Its error text is what a report needs, also after the greeting; nothing of it steers the
    // terminal.
    assert_lines(
        &printed,
        &[
            "1 lines of the app in front",
            "--- the helper's error text ---\nuc-adb-helper: the system process of Android is  \
             [2Jgone\n---\n",
        ],
    );
}

#[tokio::test]
async fn remove_deletes_the_file() {
    let setup = setup(HelperConfig::default()).await;
    info_of(&setup).await.0.expect("the helper runs");
    assert!(setup.adb.has_helper_file());
    let mut out = Vec::new();
    within(remove(&setup.tv, &setup.files, &mut out))
        .await
        .expect("removed");
    assert_lines(
        &text(out),
        &["removed: no file /data/local/tmp/uc-adb-helper-* is left on the TV"],
    );
    assert!(setup.adb.files().is_empty());

    let refused = Script::answer("", "rm: denied\n", 1);
    setup.adb.set_command(&remove_command(DIRECTORY), refused);
    let error = within(remove(&setup.tv, &setup.files, &mut Vec::new())).await;
    let error = error.expect_err("refused").to_string();
    assert_lines(&error, &["(exit code 1)", "(kind NotRemoved)"]);
}

#[test]
fn the_file_name_of_an_image_is_one_on_windows_and_linux() {
    let image = |format| Image {
        kind: helper::ImageKind::Icon,
        format,
        width: 1,
        height: 1,
        hash: ImageHash::of(b"x"),
        bytes: Bytes::from_static(b"x"),
    };
    let png = image(ImageFormat::Png);
    let hash = png.hash;
    for (package, name) in [
        ("com.example.tv", "com.example.tv"),
        ("../../etc/passwd", "_.._.._etc_passwd"),
        (r"a\b:c*d", "a_b_c_d"),
        ("映画", "__"),
        ("", "app"),
        // Names of devices on Windows, also with something after a dot.
        ("con.example", "_con.example"),
        ("NUL", "_NUL"),
        ("com1.example", "_com1.example"),
        ("lpt9", "_lpt9"),
        ("com10.example", "com10.example"),
        ("console.example", "console.example"),
    ] {
        assert_eq!(
            image_name(package, &png),
            format!("{name}-icon-{hash}.png"),
            "{package}"
        );
    }
    let long = image_name(&"p".repeat(255), &image(ImageFormat::Jpeg));
    assert!(long.len() < 240 && long.ends_with(".jpg"), "{long}");
}

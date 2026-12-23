//! What is logged of what a TV with ADB plays: the package of the app in front and the state of
//! its session, and neither a title, an artist, an album nor the name of an app or an input
//! (design D14 of the change adb-features, task 6.6). Alone in its test program: the log of one
//! thread is captured, and no other test may meet the same log lines first without it.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use fake_tv::adb::helper::{HelperImage, HelperSession};
use support::adb::{A, TV, adb_tv, input_id, shows_input};
use support::adb_media::{BANNER, MUSIC, Player, RED, SECOND, TV_APP, playing};
use support::devices::pass;
use support::{CapturedLog, png};

/// A song with its cover, the image of the app, and an input the TV shows, at trace level.
#[tokio::test]
async fn the_log_holds_neither_a_title_nor_a_name() {
    let log = CapturedLog::start();
    let secret = HelperSession {
        title: Some("Verysecrettitle".to_owned()),
        artist: Some("Verysecretartist".to_owned()),
        album: Some("Verysecretalbum".to_owned()),
        subtitle: Some("Verysecretsubtitle".to_owned()),
        duration: Some(180_000),
        artwork: Some(HelperImage::jpeg(1, 1, png(RED))),
        ..HelperSession::playing("song", MUSIC)
    };
    let config = playing(MUSIC, vec![secret.clone()]);
    let mut player = Player::start(adb_tv(TV, A), config, None, MUSIC).await;
    let shown = player.titled("Verysecrettitle").await;
    assert_eq!(shown["media_artist"], "Verysecretartist");
    player.shows(&png(RED)).await;

    // Paused, and without a title: the image of the app.
    let paused = HelperSession {
        title: None,
        ..support::adb_media::in_state(secret, 2, 10, 0.0)
    };
    player.adb.change_helper(paused);
    player.titled("Music").await;
    player.shows(&png(BANNER)).await;

    // An input.
    shows_input(&player.adb, Some(&input_id(3)));
    player.show_app(TV_APP);
    pass(SECOND).await;
    player.titled("HDMI 2 (Game)").await;

    let text = log.text();
    for line in [
        "DEBUG message=the helper program told the app in front tv=\"0A1B2C3D4E01\" package=\"com.example.music\" in_use=true published=true",
        "DEBUG message=the helper program told a media session in another state tv=\"0A1B2C3D4E01\" package=\"com.example.music\" session=1 state=Playing has_title=true",
        "state=Paused has_title=false",
        "DEBUG message=the TV told which input it shows tv=\"0A1B2C3D4E01\" shows_one=true",
        "DEBUG message=what ADB tells of the TV now is applied",
        "DEBUG message=the image of the app is kept tv=\"0A1B2C3D4E01\" package=\"com.example.music\" banner=true",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert!(text.contains("TRACE "), "the crates' lines, too: {text}");
    // The images of the apps are no change of the list.
    let changed = text.matches("the lists of the TV changed").count();
    assert_eq!(changed, 1, "{text}");
    for name in [
        "Verysecret",
        "Music",
        "Video",
        "Plain",
        "Inputs",
        "Console",
        "HDMI 2",
        "HDMI 4",
    ] {
        let found = text.lines().find(|line| line.contains(name));
        assert_eq!(found, None, "{name:?} in the log");
    }
    drop(log);
    player.stop().await;
}

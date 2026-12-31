//! What the keeper of ADB tells of a TV at this moment (task 6.3 of the change adb-features), with
//! the simulated ADB device and its helper program: the app in front, what it plays with its
//! artwork, and the input the TV shows. The lists are in `adb_keeper.rs`, the images of the apps in
//! `adb_images.rs`, and what the Remote gets of it in `adb_media.rs`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use adb_client::core::query::input_labels;
use adb_client::helper::ANSWER_TIME;
use fake_tv::adb::helper::{
    HelperCapability, HelperChange, HelperConfig, HelperFault, HelperImage, HelperMissing,
    HelperPlayback, HelperSession,
};
use fake_tv::adb::{AdbConfig, AdbRecord, Script};
use intg_androidtv::adb::front::{AFTER_SWITCH, ASK_AGAIN, Front, HOME_HOLD, INPUT_INTERVAL, Now};
use intg_androidtv::adb::keeper::{WATCH_AGAIN, WATCH_TRIES};
use intg_androidtv::adb::media::{Playing, TITLE_GAP};
use support::adb::{
    ALL_ANSWERS, HOME, asked, front_of, has_inputs, helper, input_id, looks_at_the_input,
    pass_connected, readings, requests, shows_input,
};
use support::adb_keeper::{MINUTE, SECOND, Tv, settle};
use support::devices::pass;
use support::{TestDir, eventually, png};

const MUSIC: &str = "com.example.music";
const VIDEO: &str = "com.example.video";
/// The app of the TV set that shows its inputs.
const TV_APP: &str = "com.example.tvinput";

const RED: [u8; 3] = [200, 0, 0];
const BLUE: [u8; 3] = [0, 0, 200];
const GREEN: [u8; 3] = [0, 200, 0];

/// A song the music app plays, with this cover.
fn song(title: &str, cover: Option<[u8; 3]>) -> HelperSession {
    HelperSession {
        title: Some(title.to_owned()),
        artist: Some("An artist".to_owned()),
        album: Some("An album".to_owned()),
        duration: Some(180_000),
        artwork: cover.map(|colour| HelperImage::jpeg(1, 1, png(colour))),
        ..HelperSession::playing("song", MUSIC)
    }
}

/// The helper of the TV set with the app `front` in front and these media sessions.
fn playing(front: &str, sessions: Vec<HelperSession>) -> HelperConfig {
    HelperConfig {
        foreground: front_of(front),
        sessions,
        ..helper(&["Kodi", "Plex"])
    }
}

/// A connected TV set with the helper `config` that shows the input `shown`, or none, and whose
/// lists were read.
async fn tv_set(config: HelperConfig, shown: Option<&str>) -> Tv {
    let mut tv = Tv::start(AdbConfig::default(), TestDir::new(), false).await;
    has_inputs(&tv.adb);
    shows_input(&tv.adb, shown);
    tv.adb.set_helper(config);
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Kodi,Plex")).await;
    tv
}

/// Everything the keeper publishes of this moment from now on, in order.
fn follow(tv: &Tv) -> Arc<Mutex<Vec<Arc<Now>>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (mut now, list) = (tv.keeper.now(), seen.clone());
    now.borrow_and_update();
    tokio::spawn(async move {
        while now.changed().await.is_ok() {
            let published = now.borrow_and_update().clone();
            list.lock().expect("a list").push(published);
        }
    });
    seen
}

/// The TV is asked twice which input it shows for an app that shows none: when the app comes to the
/// front, and once more a moment later. Waits until it was asked `looks` times in all, the second
/// of the two included.
async fn looked_twice(tv: &Tv, looks: usize) {
    tv.wait_for("the look", |record| looks_at_the_input(record) >= looks - 1)
        .await;
    settle().await;
    pass(ASK_AGAIN).await;
    tv.wait_for("the second look", |record| {
        looks_at_the_input(record) == looks
    })
    .await;
    settle().await;
}

fn cover(now: &Now) -> Option<Vec<u8>> {
    now.art.as_ref().map(|art| art.image().bytes.to_vec())
}

fn title(now: &Now) -> Option<&str> {
    now.media.as_ref()?.title.as_deref()
}

/// Specs "What plays comes from the helper program", "Artwork comes from the TV": a song of the app
/// in front with all it tells and its cover; the next song replaces both, and the cover of the song
/// before stays until the new one is there. Nothing is published while nothing changes.
#[tokio::test]
async fn a_song_is_shown_with_its_cover_and_the_next_one_replaces_it() {
    let tv = tv_set(playing(MUSIC, vec![song("One", Some(RED))]), None).await;
    let now = tv.wait_now("the cover", |now| now.art.is_some()).await;
    assert_eq!(now.front, Front::App(MUSIC.to_owned()));
    assert_eq!(now.input, None);
    let media = now.media.as_ref().expect("a song");
    assert_eq!(
        (media.package.as_str(), media.state),
        (MUSIC, Playing::Playing)
    );
    assert_eq!(media.title.as_deref(), Some("One"));
    assert_eq!(media.artist.as_deref(), Some("An artist"));
    assert_eq!(media.album.as_deref(), Some("An album"));
    assert_eq!(media.duration, Some(180));
    let (position, _) = media.position.expect("a position");
    assert!(position < 30, "it began to play just now: {position}");
    assert_eq!(cover(&now), Some(png(RED)));
    looked_twice(&tv, 2).await;

    // A minute of the song: the position is not told again, and the TV is asked nothing.
    let seen = follow(&tv);
    let streams = tv.adb.record().streams.len();
    pass_connected(MINUTE).await;
    settle().await;
    let published = seen.lock().expect("a list").clone();
    assert_eq!(published.len(), 0, "nothing changed: {published:?}");
    let record = tv.adb.record();
    assert_eq!(record.streams.len(), streams);
    assert_eq!(
        (requests(&record, "artwork"), looks_at_the_input(&record)),
        (1, 2)
    );

    tv.adb.change_helper(song("Two", Some(BLUE)));
    let two = |now: &Now| title(now) == Some("Two") && cover(now) == Some(png(BLUE));
    tv.wait_now("the next song", two).await;
    let seen = seen.lock().expect("a list").clone();
    let without_cover = seen.iter().filter(|now| now.art.is_none()).count();
    assert_eq!(
        without_cover, 0,
        "the cover before stays meanwhile: {seen:?}"
    );

    // Paused, and ended.
    let paused = HelperSession {
        playback: Some(HelperPlayback {
            state: 2,
            position: 42_000,
            updated: 0,
            speed: 0.0,
        }),
        ..song("Two", Some(BLUE))
    };
    tv.adb.change_helper(paused);
    let is_paused = |now: &Now| now.media.as_ref().map(|m| m.state) == Some(Playing::Paused);
    let now = tv.wait_now("paused", is_paused).await;
    let at = now.media.as_ref().and_then(|media| media.position);
    assert_eq!(at.map(|(position, _)| position), Some(42));
    tv.adb
        .change_helper(HelperChange::SessionEnded("song".to_owned()));
    settle().await;
    pass(TITLE_GAP).await;
    let now = tv.wait_now("the end", |now| now.media.is_none()).await;
    assert_eq!(
        (now.art.clone(), &now.front),
        (None, &Front::App(MUSIC.to_owned()))
    );
    assert_eq!(requests(&tv.adb.record(), "artwork"), 2, "each cover once");
    tv.assert_no_violation();
}

/// Spec "The next video in a new session" (#292, YouTube on a Sony TV): the session ends, and the next
/// one has its title a moment later. Neither the title nor the cover is gone in between. A session
/// that ends without a next one leaves nothing after two seconds.
#[tokio::test]
async fn the_next_video_in_a_new_session_shows_no_gap() {
    let tv = tv_set(playing(MUSIC, vec![song("One", Some(RED))]), None).await;
    tv.wait_now("the cover", |now| now.art.is_some()).await;
    looked_twice(&tv, 2).await;
    let seen = follow(&tv);

    let ended = |id: &str| HelperChange::SessionEnded(id.to_owned());
    let next = |title: Option<&str>, cover| HelperSession {
        name: "next".to_owned(),
        title: title.map(str::to_owned),
        ..song("", cover)
    };
    tv.adb.change_helper(ended("song"));
    settle().await;
    tv.adb.change_helper(in_state(next(None, None), 3, 0));
    settle().await;
    pass(SECOND).await;
    tv.adb.change_helper(next(Some("Two"), Some(BLUE)));
    let two = |now: &Now| title(now) == Some("Two") && cover(now) == Some(png(BLUE));
    tv.wait_now("the next video", two).await;
    let published = std::mem::take(&mut *seen.lock().expect("a list"));
    for now in &published {
        assert!(title(now).is_some() && now.art.is_some(), "{published:?}");
    }

    tv.adb.change_helper(ended("next"));
    settle().await;
    pass(TITLE_GAP - SECOND).await;
    settle().await;
    assert_eq!(seen.lock().expect("a list").len(), 0, "it stays");
    pass(SECOND).await;
    let now = tv.wait_now("the end", |now| now.media.is_none()).await;
    assert_eq!(now.art, None);
    assert_eq!(requests(&tv.adb.record(), "artwork"), 2, "each cover once");
    tv.assert_no_violation();
}

/// Review finding: "next" pressed twice. The session of the second video ends while its cover is
/// still being loaded: the cover before stays until one of the next is there.
#[tokio::test]
async fn a_session_that_ends_before_its_cover_is_there_shows_no_gap() {
    let tv = tv_set(playing(MUSIC, vec![song("One", Some(RED))]), None).await;
    tv.wait_now("the cover", |now| now.art.is_some()).await;
    looked_twice(&tv, 2).await;
    let seen = follow(&tv);

    tv.adb.set_helper_fault(Some(HelperFault::NoAnswers));
    tv.adb.change_helper(song("Two", Some(BLUE)));
    tv.wait_for("the cover is asked for", |record| {
        requests(record, "artwork") == 2
    })
    .await;
    tv.adb
        .change_helper(HelperChange::SessionEnded("song".to_owned()));
    settle().await;
    let now = tv.now();
    assert_eq!((title(&now), cover(&now)), (Some("Two"), Some(png(RED))));
    tv.adb.change_helper(HelperSession {
        name: "next".to_owned(),
        ..song("Three", Some(GREEN))
    });
    let now = tv
        .wait_now("the third video", |now| title(now) == Some("Three"))
        .await;
    assert_eq!(cover(&now), Some(png(RED)));
    tv.adb.set_helper_fault(None);
    tv.wait_now("its cover", |now| cover(now) == Some(png(GREEN)))
        .await;
    let published = seen.lock().expect("a list").clone();
    for now in &published {
        assert!(title(now).is_some() && now.art.is_some(), "{published:?}");
    }
    tv.assert_no_violation();
}

/// Spec "The app in front decides": of two apps that play, the one in front is shown; the home
/// screen shows none.
#[tokio::test]
async fn what_plays_is_what_the_app_in_front_plays() {
    let film = HelperSession {
        title: Some("A film".to_owned()),
        ..HelperSession::playing("film", VIDEO)
    };
    let tv = tv_set(playing(MUSIC, vec![film, song("One", None)]), None).await;
    let now = tv.wait_now("the song", |now| now.media.is_some()).await;
    assert_eq!((title(&now), cover(&now)), (Some("One"), None));
    looked_twice(&tv, 2).await;

    tv.adb.change_helper(front_of(VIDEO));
    pass(SECOND).await;
    let now = tv
        .wait_now("the film", |now| title(now) == Some("A film"))
        .await;
    assert_eq!(now.front, Front::App(VIDEO.to_owned()));
    assert_eq!(now.media.as_ref().map(|m| m.artist.clone()), Some(None));
    looked_twice(&tv, 4).await;

    tv.adb.change_helper(front_of(HOME));
    pass(SECOND + HOME_HOLD).await;
    let home = Front::App(HOME.to_owned());
    let now = tv
        .wait_now("the home screen", |now| now.front == home)
        .await;
    assert_eq!(now.media, None);
    assert_eq!(
        looks_at_the_input(&tv.adb.record()),
        4,
        "twice per app, and not for the home screen"
    );
    assert_eq!(requests(&tv.adb.record(), "artwork"), 0);
    tv.assert_no_violation();
}

/// Specs "The input being shown is the source", "No media information while an input is shown": the
/// input the TV shows is told, an input the user changes on the TV is noticed within ten seconds,
/// and a session of the TV's input app is not shown. Without a shown input the TV is not asked on a
/// timer.
#[tokio::test]
async fn an_input_changed_on_the_tv_is_noticed() {
    // As a Hisense TV does it: its live TV app "plays" without a title while an input is shown.
    let live = HelperSession::playing("live", TV_APP);
    let config = playing(TV_APP, vec![live, song("One", None)]);
    let tv = tv_set(config, Some(&input_id(3))).await;
    let hdmi_2 = Some(input_id(3));
    let now = tv.wait_now("HDMI 2", |now| now.input == hdmi_2).await;
    assert_eq!(
        (&now.front, &now.media),
        (&Front::App(TV_APP.to_owned()), &None)
    );
    assert_eq!(looks_at_the_input(&tv.adb.record()), 1);

    // The user takes the TV's remote.
    shows_input(&tv.adb, Some(&input_id(5)));
    pass_connected(INPUT_INTERVAL).await;
    let hdmi_4 = Some(input_id(5));
    tv.wait_now("HDMI 4", |now| now.input == hdmi_4).await;
    assert_eq!(looks_at_the_input(&tv.adb.record()), 2);
    pass_connected(MINUTE).await;
    settle().await;
    let looks = looks_at_the_input(&tv.adb.record());
    assert!((7..=9).contains(&looks), "every ten seconds: {looks}");

    // An app: no input, and what it plays. The TV is asked when the app comes, and once more.
    shows_input(&tv.adb, None);
    tv.adb.change_helper(front_of(MUSIC));
    pass(SECOND).await;
    let now = tv
        .wait_now("the song", |now| title(now) == Some("One"))
        .await;
    assert_eq!(now.input, None);
    looked_twice(&tv, looks + 2).await;
    let looks = looks_at_the_input(&tv.adb.record());
    pass_connected(MINUTE).await;
    settle().await;
    assert_eq!(
        looks_at_the_input(&tv.adb.record()),
        looks,
        "not on a timer"
    );
    assert_eq!(readings(&tv.adb.record()), 1);
    tv.assert_no_violation();
}

/// What testers' TVs did: with a device connected by HDMI-CEC the TV names the input of the device.
/// The input of its port is the one of the source list.
#[tokio::test]
async fn the_input_of_a_connected_device_is_the_one_of_its_port() {
    let device = "com.sony.dtv.tvinput.external/.ExternalTvInputService/HDMI200004";
    let tv = tv_set(playing(TV_APP, Vec::new()), Some(device)).await;
    let now = tv.wait_now("an input", |now| now.input.is_some()).await;
    assert_eq!(now.input, Some(input_id(3)), "the input of port 2");
}

/// Design D7: after the driver switched an input, the TV is asked which one it shows, since nothing
/// else tells it while the TV's input app stays in front.
#[tokio::test]
async fn an_input_the_driver_switched_is_looked_at() {
    let tv = tv_set(playing(TV_APP, Vec::new()), None).await;
    looked_twice(&tv, 2).await;
    assert_eq!(tv.now().input, None);

    shows_input(&tv.adb, Some(&input_id(2)));
    tv.keeper.input_switched();
    settle().await;
    pass(AFTER_SWITCH).await;
    let hdmi_1 = Some(input_id(2));
    tv.wait_now("HDMI 1", |now| now.input == hdmi_1).await;
    assert_eq!(looks_at_the_input(&tv.adb.record()), 3);
}

/// Design "Bounds": the question for the shown input does not run beside a reading of the lists,
/// which asks the shell itself. It is asked when the reading is done.
#[tokio::test]
async fn the_shown_input_is_not_asked_for_beside_a_reading() {
    let tv = tv_set(playing(TV_APP, Vec::new()), None).await;
    looked_twice(&tv, 2).await;

    // A reading whose question to the shell stays open for the ten seconds the crate gives it.
    tv.adb
        .set_command(input_labels::QUERY.command, Script::Endless);
    tv.keeper.read_again();
    tv.wait_for("the reading", |record| readings(record) == 2)
        .await;
    shows_input(&tv.adb, Some(&input_id(2)));
    tv.keeper.input_switched();
    settle().await;
    pass(AFTER_SWITCH * 3).await;
    settle().await;
    assert_eq!(looks_at_the_input(&tv.adb.record()), 2, "not meanwhile");
    assert_eq!(tv.now().input, None);

    pass(10 * SECOND).await;
    let hdmi_1 = Some(input_id(2));
    tv.wait_now("HDMI 1", |now| now.input == hdmi_1).await;
    assert_eq!(looks_at_the_input(&tv.adb.record()), 3);
    tv.assert_no_violation();
}

/// Spec "The helper program ends": nothing is told of this moment until the next one runs.
#[tokio::test]
async fn the_end_of_the_helper_clears_what_plays() {
    let tv = tv_set(playing(MUSIC, vec![song("One", Some(RED))]), None).await;
    tv.wait_now("the cover", |now| now.art.is_some()).await;
    tv.end_helper(1).await;
    eventually("nothing", || *tv.now() == Now::default()).await;

    pass(5 * SECOND).await;
    let now = tv
        .wait_now("the cover again", |now| now.art.is_some())
        .await;
    assert_eq!((title(&now), cover(&now)), (Some("One"), Some(png(RED))));
    assert_eq!(tv.runs(), 2);

    // And the end of the connection.
    let mut tv = tv;
    tv.disconnect();
    eventually("nothing", || *tv.now() == Now::default()).await;
}

/// Design D3: the helper is asked for what it can tell on this TV.
#[tokio::test]
async fn a_helper_that_cannot_read_the_media_sessions_tells_the_app_in_front() {
    let config = HelperConfig {
        missing: vec![(HelperCapability::Media, HelperMissing::NoPermission)],
        ..playing(MUSIC, vec![song("One", Some(RED))])
    };
    let tv = tv_set(config, None).await;
    let music = Front::App(MUSIC.to_owned());
    let now = tv.wait_now("the app", |now| now.front == music).await;
    assert_eq!((&now.media, &now.art), (&None, &None));
    let record = tv.adb.record();
    assert_eq!(asked(&record, "watch media=0 foreground=1"), 1);
    assert_eq!(requests(&record, "artwork"), 0);
}

// --- What the review of phase 6 found ----------------------------------------------------------

/// The helper that runs exits when it reads its next line, instead of answering it; the one after
/// it runs as it should.
fn exits_at_its_next_line(tv: &Tv) {
    let lines = tv.adb.record().helper_lines.len();
    tv.adb.set_helper_fault(Some(HelperFault::ExitAfterLines {
        lines: lines + 1,
        exit_code: 137,
        error_text: String::new(),
    }));
}

/// Review finding 1: the helper ends while the cover of the shown session is asked for. The keeper
/// asked the helper that had ended again and again, never took its end, and so never started the
/// next one. It is started again, and the cover comes from that one.
#[tokio::test]
async fn a_helper_that_ends_while_a_cover_is_asked_for_is_started_again() {
    let tv = tv_set(playing(MUSIC, vec![song("One", None)]), None).await;
    tv.wait_now("the song", |now| title(now) == Some("One"))
        .await;
    settle().await;

    exits_at_its_next_line(&tv);
    tv.adb.change_helper(song("One", Some(RED)));
    tv.wait_for("the end", |record| record.helpers_running() == 0)
        .await;
    tv.adb.set_helper_fault(None);
    eventually("nothing is told", || *tv.now() == Now::default()).await;
    assert_eq!(requests(&tv.adb.record(), "artwork"), 1);

    pass(5 * SECOND).await;
    tv.wait_runs(2).await;
    let now = tv.wait_now("the cover", |now| now.art.is_some()).await;
    assert_eq!((title(&now), cover(&now)), (Some("One"), Some(png(RED))));
    assert_eq!(requests(&tv.adb.record(), "artwork"), 2);
    tv.assert_no_violation();
}

/// Review finding 2: the TV's input app is in front a moment before the TV has its input. The
/// first "none" was final; the TV is asked once more, and no more than that for an app.
#[tokio::test]
async fn the_input_app_is_in_front_a_moment_before_its_input() {
    let tv = tv_set(playing(TV_APP, Vec::new()), None).await;
    let looked = |looks| move |record: &AdbRecord| looks_at_the_input(record) == looks;
    tv.wait_for("the first look", looked(1)).await;
    settle().await;
    assert_eq!(tv.now().input, None);

    shows_input(&tv.adb, Some(&input_id(3)));
    pass(ASK_AGAIN).await;
    let hdmi_2 = Some(input_id(3));
    tv.wait_now("HDMI 2", |now| now.input == hdmi_2).await;
    assert_eq!(looks_at_the_input(&tv.adb.record()), 2);

    // An ordinary app: the TV is asked twice, and then not while the app stays.
    shows_input(&tv.adb, None);
    tv.adb.change_helper(front_of(MUSIC));
    pass(SECOND).await;
    tv.wait_now("no input", |now| now.input.is_none()).await;
    pass_connected(MINUTE).await;
    settle().await;
    assert_eq!(looks_at_the_input(&tv.adb.record()), 4);
    tv.assert_no_violation();
}

/// Review finding 1, as it was found: the helper does not answer the request for the cover within
/// the 30 s the crate gives it, and the crate ends it. The next one is started, and gives the
/// cover.
#[tokio::test]
async fn a_helper_that_does_not_answer_for_a_cover_is_ended_and_started_again() {
    let tv = tv_set(playing(MUSIC, vec![song("One", None)]), None).await;
    tv.wait_now("the song", |now| title(now) == Some("One"))
        .await;
    settle().await;

    tv.adb.set_helper_fault(Some(HelperFault::NoAnswers));
    tv.adb.change_helper(song("One", Some(RED)));
    let asked = |tv: &Tv| requests(&tv.adb.record(), "artwork");
    tv.wait_for("the cover is asked for", |record| {
        requests(record, "artwork") == 1
    })
    .await;
    let limit = ANSWER_TIME + 2 * SECOND;
    pass_until(limit, "the end", || tv.adb.record().helpers_running() == 0).await;
    tv.adb.set_helper_fault(None);
    eventually("nothing is told", || *tv.now() == Now::default()).await;
    assert_eq!(asked(&tv), 1);

    pass(5 * SECOND).await;
    tv.wait_runs(2).await;
    let now = tv.wait_now("the cover", |now| now.art.is_some()).await;
    assert_eq!((title(&now), cover(&now)), (Some("One"), Some(png(RED))));
    assert_eq!(asked(&tv), 2);
    tv.assert_no_violation();
}

/// Review finding 4: a cover the TV did not give was never asked for again, also not for another
/// session that names the same one.
#[tokio::test]
async fn a_cover_the_tv_did_not_give_is_asked_for_with_the_next_session() {
    let config = HelperConfig {
        fault: Some(HelperFault::RequestFails("artwork".to_owned())),
        ..playing(MUSIC, vec![song("One", Some(RED))])
    };
    let tv = tv_set(config, None).await;
    tv.wait_for("the cover is asked for", |record| {
        requests(record, "artwork") == 1
    })
    .await;
    settle().await;
    // The song goes on: the TV is not asked again for it.
    tv.adb
        .change_helper(in_state(song("One", Some(RED)), 2, 10));
    let is_paused = |now: &Now| now.media.as_ref().map(|m| m.state) == Some(Playing::Paused);
    let now = tv.wait_now("paused", is_paused).await;
    assert_eq!(now.art, None);
    settle().await;
    assert_eq!(requests(&tv.adb.record(), "artwork"), 1);

    // The next session of the app has the same cover.
    tv.adb.set_helper_fault(None);
    tv.adb
        .change_helper(HelperChange::SessionEnded("song".to_owned()));
    let next = HelperSession {
        name: "next".to_owned(),
        ..song("Two", Some(RED))
    };
    tv.adb.change_helper(next);
    let now = tv.wait_now("the cover", |now| now.art.is_some()).await;
    assert_eq!((title(&now), cover(&now)), (Some("Two"), Some(png(RED))));
    assert_eq!(requests(&tv.adb.record(), "artwork"), 2);
    tv.assert_no_violation();
}

/// The same session in Android's state `state` at `position` seconds.
fn in_state(session: HelperSession, state: i32, position: i64) -> HelperSession {
    HelperSession {
        playback: Some(HelperPlayback {
            state,
            position: position * 1000,
            updated: 0,
            speed: 0.0,
        }),
        ..session
    }
}

/// Lets time pass in steps of a second until `done` holds, at most `limit`: for a time that began
/// when the keeper took an answer, a moment after the TV gave it.
async fn pass_until(limit: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let mut passed = Duration::ZERO;
    while passed <= limit {
        for _ in 0..5 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        pass(SECOND).await;
        passed += SECOND;
    }
    eventually(what, done).await;
}

/// Review finding: a request to watch that failed was not made again, so the TV told neither its
/// app nor what plays for the whole connection. It is made again a few times.
#[tokio::test]
async fn a_request_to_watch_that_fails_is_made_again() {
    let config = HelperConfig {
        fault: Some(HelperFault::RequestFails("watch".to_owned())),
        ..playing(MUSIC, vec![song("One", None)])
    };
    let tv = tv_set(config, None).await;
    let watches = |record: &AdbRecord| asked(record, "watch media=1 foreground=1");
    tv.wait_for("the watch", |record| watches(record) == 1)
        .await;
    settle().await;
    assert_eq!(*tv.now(), Now::default());

    let limit = WATCH_AGAIN + 2 * SECOND;
    pass_until(limit, "the second watch", || watches(&tv.adb.record()) == 2).await;
    tv.adb.set_helper_fault(None);
    pass_until(limit, "the song", || title(&tv.now()) == Some("One")).await;
    assert_eq!(tv.now().front, Front::App(MUSIC.to_owned()));
    // And not again once it was taken.
    pass_connected(MINUTE).await;
    settle().await;
    assert_eq!((watches(&tv.adb.record()), tv.runs()), (3, 1));

    // One that fails every time is given up for this helper.
    let config = HelperConfig {
        fault: Some(HelperFault::RequestFails("watch".to_owned())),
        ..playing(MUSIC, vec![song("One", None)])
    };
    let tv = tv_set(config, None).await;
    pass_connected(10 * MINUTE).await;
    settle().await;
    let record = tv.adb.record();
    let tries = usize::from(WATCH_TRIES) + 1;
    assert_eq!((watches(&record), tv.runs()), (tries, 1));
    assert_eq!(*tv.now(), Now::default());
    tv.assert_no_violation();
}

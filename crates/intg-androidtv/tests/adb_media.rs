//! What the media player of a TV with ADB shows of what plays (tasks 6.4 and 6.5 of the change
//! adb-features), with the SDK's test client `TestRemote`, a scripted TV with a fake Google Cast,
//! and the simulated ADB device with its helper program: the app in front by the newest report,
//! the input the TV shows, what the app plays with its artwork, Google Cast before ADB, the
//! features, and the images of the apps. What the keeper tells of it is in `adb_now.rs`, and what
//! is logged of it in `adb_media_log.rs`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use std::time::Duration;

use fake_tv::adb::helper::{HelperChange, HelperImage, HelperSession};
use intg_androidtv::adb::front::{HOME_HOLD, INPUT_INTERVAL};
use intg_androidtv::entities::cast::BINDING_GRACE;
use intg_androidtv::entities::present::ANDROID_TV;
use serde_json::{Value, json};
use support::adb::{
    A, HOME, TV, adb_tv, front_of, input_id, looks_at_the_input, pass_connected, requests,
    shows_input,
};
use support::adb_media::{
    BANNER, ICON, LARGE, MUSIC, PLAIN, Player, RED, SECOND, TV_APP, VIDEO, cast, cast_tv, in_state,
    playing, song,
};
use support::devices::{CastAnswer, ScriptedNetwork, pass, tv};
use support::{eventually, png};

/// No media information: neither artist, album, duration nor position.
fn assert_no_media(attributes: &Value) {
    for attribute in [
        "media_artist",
        "media_album",
        "media_duration",
        "media_position",
    ] {
        assert_eq!(attributes[attribute], Value::Null, "{attribute}");
    }
}

/// Specs "What the app in front plays is shown" with its scenarios, "Playback without a title shows
/// the app", "The position is reported when it does not follow": a TV with ADB only.
#[tokio::test]
async fn with_adb_only_the_media_player_shows_what_the_app_in_front_plays() {
    let old = in_state(HelperSession::playing("old", VIDEO), 2, 5, 0.0);
    let old = HelperSession {
        title: Some("An old film".to_owned()),
        ..old
    };
    let config = playing(MUSIC, vec![song("One", Some(RED)), old]);
    let mut player = Player::start(adb_tv(TV, A), config, None, MUSIC).await;
    let shown = player.titled("One").await;
    assert_eq!(
        (&shown["state"], &shown["source"]),
        (&json!("PLAYING"), &json!("Music"))
    );
    assert_eq!(shown["media_artist"], "An artist");
    assert_eq!(shown["media_album"], "An album");
    assert_eq!(shown["media_duration"], 180);
    let position = shown["media_position"].as_u64().expect("a position");
    assert!(position < 30, "it began to play just now: {position}");
    assert!(shown["media_position_updated_at"].is_string(), "{shown}");
    assert_eq!(shown["media_type"], Value::Null, "ADB tells none");
    player.shows(&png(RED)).await;

    // Steady playback: the app repeats its state every second, and the Remote gets nothing. Nor
    // does it when the images of the apps are kept meanwhile: the cover has the same address.
    player.changes().await;
    for second in 1..=3 {
        pass(SECOND).await;
        let mut again = song("One", Some(RED));
        if let Some(playback) = &mut again.playback {
            playback.position = second * 1000;
            playback.updated += second * 1000;
        }
        player.adb.change_helper(again);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(player.changes().await, Vec::<Value>::new());

    // Skipped by a minute on the TV.
    let mut skipped = song("One", Some(RED));
    if let Some(playback) = &mut skipped.playback {
        playback.position = 63_000;
        playback.updated += 3000;
    }
    player.adb.change_helper(skipped);
    let at = |a: &Value| a["media_position"].as_u64().is_some_and(|at| at >= 60);
    player.attributes_where(at).await;

    // Paused: the title stays. Loading: a session that plays at speed 0.
    player
        .adb
        .change_helper(in_state(song("One", Some(RED)), 2, 70, 0.0));
    let shown = player.attributes_where(|a| a["state"] == "PAUSED").await;
    assert_eq!(
        (&shown["media_title"], &shown["media_position"]),
        (&json!("One"), &json!(70))
    );
    player
        .adb
        .change_helper(in_state(song("One", Some(RED)), 3, 70, 0.0));
    player.attributes_where(|a| a["state"] == "BUFFERING").await;

    // Without a title: the state, and the name and the image of the app.
    let untitled = HelperSession {
        title: None,
        ..in_state(song("", Some(RED)), 2, 70, 0.0)
    };
    player.adb.change_helper(untitled);
    let shown = player.titled("Music").await;
    assert_eq!(shown["state"], "PAUSED");
    assert_no_media(&shown);
    player.shows(&png(BANNER)).await;

    // Another app in front that plays nothing; then the one with the old session.
    player.show_app(PLAIN);
    pass(SECOND).await;
    let shown = player.titled("Plain").await;
    assert_eq!(shown["state"], "PLAYING", "as an app without ADB");
    assert_no_media(&shown);
    player.show_app(VIDEO);
    pass(SECOND).await;
    let shown = player.titled("An old film").await;
    assert_eq!(
        (&shown["state"], &shown["source"]),
        (&json!("PAUSED"), &json!("Video"))
    );
    assert_eq!(requests(&player.adb.record(), "artwork"), 1);
    player.stop().await;
}

/// Specs "The app in front comes from the newest report", "A home screen that shows for a moment is
/// not reported": the last change of either source counts, and the power is the remote
/// connection's.
#[tokio::test]
async fn the_app_in_front_is_the_one_reported_last() {
    let film = HelperSession {
        title: Some("A film".to_owned()),
        ..HelperSession::playing("film", VIDEO)
    };
    let config = playing(VIDEO, vec![film.clone()]);
    let mut player = Player::start(adb_tv(TV, A), config, None, VIDEO).await;
    let shown = player.titled("A film").await;
    assert_eq!(shown["source"], "Video");

    // The remote connection tells first. ADB still tells the app before, and what it plays: that
    // is no report of the app.
    player.report_app(MUSIC);
    player.titled("Music").await;
    player.adb.change_helper(in_state(film, 2, 30, 0.0));
    tokio::time::sleep(Duration::from_millis(400)).await;
    let shown = player.attributes().await;
    assert_eq!(
        (&shown["source"], &shown["media_title"]),
        (&json!("Music"), &json!("Music"))
    );
    assert_eq!(shown["state"], "PLAYING", "not the film that is paused");
    // ADB follows.
    player.adb.change_helper(front_of(MUSIC));
    pass(SECOND).await;

    // Only ADB tells.
    player.adb.change_helper(front_of(PLAIN));
    pass(SECOND).await;
    player.attributes_where(|a| a["source"] == "Plain").await;

    // An activity of the home screen for a second, as at the end of a screensaver.
    player.changes().await;
    player.adb.change_helper(front_of(HOME));
    pass(SECOND).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    player.adb.change_helper(front_of(MUSIC));
    pass(SECOND).await;
    player.attributes_where(|a| a["source"] == "Music").await;
    let changes = player.changes().await;
    let sources = changes.iter().filter_map(|change| change.get("source"));
    let sources: Vec<&Value> = sources.collect();
    assert_eq!(
        sources,
        [&json!("Music")],
        "without the home screen between"
    );

    // The home screen that stays.
    player.adb.change_helper(front_of(HOME));
    pass(SECOND + HOME_HOLD).await;
    let shown = player.attributes_where(|a| a["state"] == "ON").await;
    assert_eq!(shown["media_title"], Value::Null);

    // Standby: the TV still names its app over ADB.
    player.adb.change_helper(front_of(MUSIC).in_standby());
    player.net.session(0).report(|state| state.is_on = false);
    pass(SECOND).await;
    player.attributes_where(|a| a["state"] == "OFF").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(player.attributes().await["state"], "OFF");
    player.stop().await;
}

/// Specs "The input being shown is the source", "No media information while an input is shown": the
/// name of the input, the state `PLAYING` and nothing of what the TV's input app says it plays; a
/// change on the TV within 15 seconds; an input that is not offered shows the app.
#[tokio::test]
async fn an_input_the_tv_shows_is_the_source_without_media_information() {
    // As a Philips and a Sony TV do it: the input app has a session with a title and an image.
    let live = HelperSession {
        title: Some("HDMI".to_owned()),
        artist: Some("An artist".to_owned()),
        duration: Some(60_000),
        artwork: Some(HelperImage::jpeg(1, 1, png(RED))),
        ..HelperSession::playing("live", TV_APP)
    };
    let config = playing(TV_APP, vec![live]);
    let hdmi_2 = input_id(3);
    let mut player = Player::start(adb_tv(TV, A), config, Some(&hdmi_2), TV_APP).await;
    let shown = player.titled("HDMI 2 (Game)").await;
    assert_eq!(
        (&shown["source"], &shown["state"]),
        (&json!("HDMI 2 (Game)"), &json!("PLAYING"))
    );
    assert_no_media(&shown);
    assert_eq!(requests(&player.adb.record(), "artwork"), 0);

    // Changed with the TV's own remote.
    shows_input(&player.adb, Some(&input_id(5)));
    pass_connected(INPUT_INTERVAL).await;
    let shown = player.titled("HDMI 4").await;
    assert_eq!(shown["source"], "HDMI 4");
    assert_no_media(&shown);

    // The input the user hid is not offered: the app, and what it plays.
    shows_input(&player.adb, Some(&input_id(4)));
    pass_connected(INPUT_INTERVAL).await;
    let shown = player.titled("Inputs").await;
    assert_eq!(shown["source"], "Inputs");
    assert_no_media(&shown);

    // An app: its name at once, before the TV said that it shows no input, which it is asked.
    shows_input(&player.adb, None);
    let looks = looks_at_the_input(&player.adb.record());
    player.show_app(PLAIN);
    pass(SECOND).await;
    player.titled("Plain").await;
    eventually("the TV is asked", || {
        looks_at_the_input(&player.adb.record()) > looks
    })
    .await;
    let record = player.adb.record();
    assert_eq!(requests(&record, "artwork"), 0, "never of an input");
    player.stop().await;
}

/// Spec "Google Cast media comes before ADB media", both scenarios: the session of Google Cast with
/// a title of its own is shown alone; without one, what ADB tells is.
#[tokio::test]
async fn google_cast_with_a_title_comes_before_adb_and_is_not_mixed_with_it() {
    let net = ScriptedNetwork::default();
    net.google_cast().answer(CastAnswer::Accept);
    net.google_cast().start_with(cast(None));
    let config = playing(MUSIC, vec![song("One", Some(RED))]);
    let mut player = Player::start_with(cast_tv(), config, None, MUSIC, net).await;
    player.net.google_cast().wait_for(|r| r.open == 1).await;

    // Played on the TV: Google Cast reports no title.
    let shown = player.titled("One").await;
    assert_eq!(
        (&shown["state"], &shown["media_artist"]),
        (&json!("PLAYING"), &json!("An artist"))
    );
    assert_eq!(shown["media_duration"], 180);
    player.shows(&png(RED)).await;
    let features = player.features().await;
    assert!(
        features.iter().any(|feature| feature == "seek"),
        "of Google Cast"
    );

    // Cast to the TV: the same app, and Google Cast reports the video.
    let video = cast(Some("A cast video"));
    player
        .net
        .google_cast()
        .session(0)
        .report(|state| *state = video);
    let shown = player.titled("A cast video").await;
    assert_eq!(shown["state"], "PAUSED");
    assert_eq!(
        (&shown["media_position"], &shown["media_duration"]),
        (&json!(600), &json!(3600))
    );
    assert_eq!(
        shown["media_artist"],
        Value::Null,
        "not the artist ADB tells"
    );
    assert_eq!(shown["media_album"], Value::Null);
    // Nor its cover: the image of the app.
    player.shows(&png(BANNER)).await;

    // The session of Google Cast ends: ADB again.
    player
        .net
        .google_cast()
        .session(0)
        .report(|state| state.media = None);
    let shown = player.titled("One").await;
    assert_eq!(shown["media_artist"], "An artist");
    player.shows(&png(RED)).await;
    player.stop().await;
}

/// Spec "ADB adds media features": with the set-up of ADB and until it is turned off; no `seek`.
#[tokio::test]
async fn the_features_follow_the_set_up_of_adb() {
    let adb = adb_tv(TV, A).adb().cloned();
    let mut player = Player::start(tv(TV, A), playing(MUSIC, Vec::new()), None, MUSIC).await;
    let before = player.features_with_adbs(false).await;
    assert!(!before.iter().any(|feature| feature == "seek"));

    player.change(|tv| tv.set_adb(adb)).await;
    let with = player.features_with_adbs(true).await;
    assert_eq!(with.len(), before.len() + 4, "these four: {with:?}");
    assert!(!with.iter().any(|feature| feature == "seek"));

    player.change(|tv| tv.set_adb(None)).await;
    assert_eq!(player.features_with_adbs(false).await, before);
    player.stop().await;
}

/// Spec "The images of the apps come from the TV"; task 6.5: the banner of an app, the icon of one
/// without a banner, nothing of one whose image is too large; each asked for once; all removed
/// when ADB is turned off.
#[tokio::test]
async fn the_image_of_the_app_in_front_is_the_one_of_the_tv() {
    let mut player = Player::start(adb_tv(TV, A), playing(MUSIC, Vec::new()), None, MUSIC).await;
    player.shows(&png(BANNER)).await;
    player.wait_kept(&[MUSIC, VIDEO], true).await;
    player.show_app(VIDEO);
    pass(SECOND).await;
    player.titled("Video").await;
    player.shows(&png(ICON)).await;
    for package in [PLAIN, LARGE] {
        player.show_app(package);
        pass(SECOND).await;
        player.attributes_where(|a| a["source"] != "Video").await;
        player.shows(ANDROID_TV).await;
        assert!(!player.kept(package).await, "{package}");
    }
    let record = player.adb.record();
    assert_eq!(requests(&record, "image"), 5, "each app once");

    // The lists are read again: nothing is loaded again, also not what the TV did not give.
    player.net.session(0).end();
    player.adb.close_connections();
    player.net.wait_for(|record| record.open == 1).await;
    let connected = |record: &fake_tv::adb::AdbRecord| record.connections == 2;
    support::eventually("ADB again", || connected(&player.adb.record())).await;
    player.report_app(MUSIC);
    player.adb.change_helper(front_of(MUSIC));
    pass(SECOND).await;
    player.shows(&png(BANNER)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(requests(&player.adb.record(), "image"), 5);

    // ADB is turned off.
    player.change(|tv| tv.set_adb(None)).await;
    player.wait_kept(&[MUSIC, VIDEO], false).await;
    player.shows(ANDROID_TV).await;
    assert_eq!(player.adb.record().violations, Vec::<String>::new());
    player.stop().await;
}

/// What a session that ended leaves: nothing.
#[tokio::test]
async fn a_session_that_ends_leaves_the_app() {
    let config = playing(MUSIC, vec![song("One", Some(RED))]);
    let mut player = Player::start(adb_tv(TV, A), config, None, MUSIC).await;
    player.titled("One").await;
    player.shows(&png(RED)).await;
    player
        .adb
        .change_helper(HelperChange::SessionEnded("song".to_owned()));
    let shown = player.titled("Music").await;
    assert_eq!(shown["state"], "PLAYING");
    assert_no_media(&shown);
    player.shows(&png(BANNER)).await;
    player.stop().await;
}

/// Review finding 3: with Google Cast and ADB, a paused session of Google Cast can be behind the
/// app whose media ADB tells. A seek went to that hidden session and was answered "ok". It is
/// refused unless what is shown is the session of Google Cast.
#[tokio::test]
async fn a_seek_is_refused_while_the_session_of_google_cast_is_not_what_is_shown() {
    let net = ScriptedNetwork::default();
    net.google_cast().answer(CastAnswer::Accept);
    net.google_cast().start_with(cast(Some("A cast video")));
    let config = playing(VIDEO, vec![song("One", None)]);
    let mut player = Player::start_with(cast_tv(), config, None, VIDEO, net).await;
    player.net.google_cast().wait_for(|r| r.open == 1).await;
    player.titled("A cast video").await;
    assert_eq!(player.seek(700).await, 200);
    assert_eq!(player.net.google_cast().record().lines(), ["seek 700"]);

    // The music app comes to the front, with its song as ADB tells it: later than an app that
    // takes over a session of Google Cast that was just seen.
    pass(BINDING_GRACE + SECOND).await;
    player.show_app(MUSIC);
    pass(SECOND).await;
    let shown = player.titled("One").await;
    assert_eq!(shown["media_duration"], 180);
    assert_eq!(player.seek(30).await, 503);
    // Nor at the home screen, where nothing plays.
    player.show_app(HOME);
    pass(SECOND + HOME_HOLD).await;
    player.attributes_where(|a| a["state"] == "ON").await;
    assert_eq!(player.seek(30).await, 503);
    assert_eq!(player.net.google_cast().record().lines(), ["seek 700"]);

    // The app of the Cast session is back.
    player.show_app(VIDEO);
    pass(SECOND).await;
    player.titled("A cast video").await;
    assert_eq!(player.seek(800).await, 200);
    assert_eq!(
        player.net.google_cast().record().lines(),
        ["seek 700", "seek 800"]
    );
    player.stop().await;
}

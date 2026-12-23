//! The images of the apps of a TV with ADB (task 6.5 of the change adb-features, design D9), with
//! the keeper, the simulated ADB device with its helper program, and the artwork store of a
//! driver: each image is loaded once and kept, found again after a restart, removed with its app,
//! and none is loaded beyond the limit of the kept images. What the media player shows of them is
//! in `adb_media.rs`.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

mod support;

use fake_tv::adb::AdbConfig;
use fake_tv::adb::helper::{HelperApp, HelperConfig, HelperFault, HelperImage};
use support::adb::{ALL_ANSWERS, TV, has_inputs, helper, readings, requests};
use support::adb_keeper::{SECOND, Tv, settle};
use support::devices::{Driver, pass};
use support::{TestDir, eventually, png, png_of};
use ucr_integration::artwork::{ArtworkSource, ArtworkStore};

const KODI: &str = "com.example.kodi";
const PLEX: &str = "com.example.plex";
const ARTE: &str = "com.example.arte";

const BANNER: [u8; 3] = [0, 200, 0];
const ICON: [u8; 3] = [200, 200, 0];

fn app(package: &str, name: &str) -> HelperApp {
    HelperApp::new(package, &format!("{package}.Main"), name)
}

/// `Kodi` with a banner and an icon, `Plex` with an icon only, `Arte` with neither.
fn three_apps() -> Vec<HelperApp> {
    vec![
        app(ARTE, "Arte"),
        HelperApp {
            banner: Some(HelperImage::png(1, 1, png(BANNER))),
            icon: Some(HelperImage::png(1, 1, png(ICON))),
            ..app(KODI, "Kodi")
        },
        HelperApp {
            icon: Some(HelperImage::png(1, 1, png(ICON))),
            ..app(PLEX, "Plex")
        },
    ]
}

fn with(apps: Vec<HelperApp>) -> HelperConfig {
    HelperConfig {
        apps,
        ..helper(&[])
    }
}

/// A driver that keeps images, for its artwork store, and the keeper of a TV set with these apps
/// that is connected and whose lists were read.
async fn tv_set(
    apps: Vec<HelperApp>,
    names: &str,
    limit: u32,
) -> (Tv, ArtworkStore, Driver, TestDir) {
    let dir = TestDir::new();
    let driver = Driver::keeping_at_most(dir.path(), limit).await;
    let artwork = driver.handle.artwork();
    let config = AdbConfig::default();
    let mut tv = Tv::start_keeping(config, TestDir::new(), false, Some(artwork.clone())).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(with(apps));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|{names}")).await;
    (tv, artwork.scoped(TV), driver, dir)
}

/// The apps the published list marks as having a kept image.
fn marked(tv: &Tv) -> Vec<String> {
    let lists = tv.keeper.lists().borrow().clone();
    let apps = lists.apps.apps().iter();
    let marked = apps.filter(|app| lists.apps.has_banner(&app.package));
    marked.map(|app| app.package.clone()).collect()
}

async fn wait_marked(tv: &Tv, packages: &[&str]) {
    eventually("the marks", || marked(tv) == packages).await;
}

async fn is_kept(scope: &ArtworkStore, package: &str) -> bool {
    scope.cached(package).await.is_some()
}

/// Spec "The images of the apps come from the TV": the banner, or the icon of an app without one;
/// each asked for once, published as one change and not written to the list's file; found again
/// after a restart without the TV; an app that left the list loses its image.
#[tokio::test]
async fn each_image_is_loaded_once_kept_and_removed_with_its_app() {
    let (tv, scope, driver, _dir) = tv_set(three_apps(), "Arte,Kodi,Plex", 16).await;
    wait_marked(&tv, &[KODI, PLEX]).await;
    settle().await;
    assert!(is_kept(&scope, KODI).await && is_kept(&scope, PLEX).await);
    assert!(!is_kept(&scope, ARTE).await);
    let lines = tv.adb.record().helper_lines;
    let images: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.split_once(" image "))
        .map(|(_, image)| image)
        .collect();
    assert_eq!(images.len(), 3, "each app once: {images:?}");
    assert!(
        images
            .iter()
            .any(|image| image.contains(KODI) && image.contains("banner")),
        "{images:?}"
    );
    assert!(
        images
            .iter()
            .any(|image| image.contains(PLEX) && image.contains("icon")),
        "{images:?}"
    );
    assert_eq!(
        tv.published().len(),
        2,
        "the list, and once the images of it"
    );
    tv.wait_kept("inputs_from").await;
    let file = tv.kept().expect("a file");
    assert!(
        !file.contains("banner"),
        "the file does not say which image is kept"
    );

    // Read again on the same connection: nothing is asked for, also not of the app without one.
    tv.keeper.read_again();
    tv.wait_for("the reading", |record| readings(record) == 2)
        .await;
    settle().await;
    assert_eq!(requests(&tv.adb.record(), "image"), 3);
    assert_eq!(tv.published().len(), 2);

    // The driver starts again: the images are there before the TV is.
    let mut tv = tv.restart().await;
    wait_marked(&tv, &[KODI, PLEX]).await;
    assert_eq!(requests(&tv.adb.record(), "image"), 3);
    assert_eq!(
        tv.kept().as_deref(),
        Some(file.as_str()),
        "nothing is written for it"
    );

    // Plex was removed on the TV meanwhile.
    let mut apps = three_apps();
    apps.pop();
    tv.adb.set_helper(with(apps));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|Arte,Kodi")).await;
    wait_marked(&tv, &[KODI]).await;
    for _ in 0..250 {
        if !is_kept(&scope, PLEX).await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(!is_kept(&scope, PLEX).await && is_kept(&scope, KODI).await);
    settle().await;
    let record = tv.adb.record();
    assert_eq!(
        requests(&record, "image"),
        4,
        "only the app without one is asked about again"
    );
    tv.assert_no_violation();

    // ADB is turned off.
    tv.keeper.forget().await;
    assert!(!is_kept(&scope, KODI).await);
    driver.stop().await;
}

/// Design D9: the images of the apps of a SHIELD paired for its apps are the SHIELD's banners. ADB
/// loads none and removes none.
#[tokio::test]
async fn the_images_of_a_shield_paired_for_its_apps_are_left_alone() {
    let dir = TestDir::new();
    let driver = Driver::keeping(dir.path()).await;
    let artwork = driver.handle.artwork();
    let scope = artwork.scoped(TV);
    let banner = ArtworkSource::from(png(BANNER)).with_key(KODI);
    scope.keep(banner).await.expect("kept");
    let mut tv = Tv::start_keeping(AdbConfig::default(), TestDir::new(), true, Some(artwork)).await;
    has_inputs(&tv.adb);
    tv.adb.set_helper(with(three_apps()));
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|")).await;
    settle().await;
    assert_eq!(requests(&tv.adb.record(), "image"), 0);
    assert_eq!(marked(&tv), Vec::<String>::new());
    tv.keeper.forget().await;
    assert!(is_kept(&scope, KODI).await);
    driver.stop().await;
}

/// Design D9, "Bounds": at the limit of the kept images no further image is loaded on the
/// connection, and the others stay.
#[tokio::test]
async fn at_the_limit_of_the_kept_images_no_further_one_is_loaded() {
    // Ten banners of 120 KiB each, and room for 1 MiB.
    let package = |n: u8| format!("com.example.app{n}");
    let apps = (0..10u8).map(|n| HelperApp {
        banner: Some(HelperImage::png(1, 1, png_of([n, 0, 0], 120 * 1024))),
        ..app(&package(n), &format!("App {n}"))
    });
    let names: Vec<String> = (0..10).map(|n| format!("App {n}")).collect();
    let (tv, scope, driver, _dir) = tv_set(apps.collect(), &names.join(","), 1).await;
    eventually("the images", || marked(&tv).len() == 8).await;
    settle().await;
    assert_eq!(
        requests(&tv.adb.record(), "image"),
        9,
        "the ninth did not fit"
    );
    assert!(is_kept(&scope, &package(7)).await && !is_kept(&scope, &package(8)).await);

    tv.keeper.read_again();
    tv.wait_for("the reading", |record| readings(record) == 2)
        .await;
    settle().await;
    assert_eq!(
        requests(&tv.adb.record(), "image"),
        9,
        "not on this connection"
    );
    assert_eq!(marked(&tv).len(), 8);
    tv.assert_no_violation();
    driver.stop().await;
}

/// The helper ends while an image of an app is asked for: the images that are left are asked of the
/// next one, and the one that was being asked for is asked for again.
#[tokio::test]
async fn the_images_that_are_left_are_asked_of_the_next_helper() {
    let banner = |n: u8| Some(HelperImage::png(1, 1, png([n, 0, 0])));
    let apps: Vec<HelperApp> = (0..4u8)
        .map(|n| HelperApp {
            banner: banner(n),
            ..app(&format!("com.example.app{n}"), &format!("App {n}"))
        })
        .collect();
    let dir = TestDir::new();
    let driver = Driver::keeping(dir.path()).await;
    let artwork = driver.handle.artwork();
    let config = AdbConfig::default();
    let mut tv = Tv::start_keeping(config, TestDir::new(), false, Some(artwork.clone())).await;
    has_inputs(&tv.adb);
    // It reads the request to watch, the two of the lists and one for an image, and exits at
    // the next one.
    tv.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::ExitAfterLines {
            lines: 5,
            exit_code: 137,
            error_text: String::new(),
        }),
        ..with(apps)
    });
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|App 0,App 1,App 2,App 3"))
        .await;
    tv.wait_for("the end", |record| record.helpers_running() == 0)
        .await;
    tv.adb.set_helper_fault(None);
    settle().await;
    assert_eq!(requests(&tv.adb.record(), "image"), 2);

    pass(5 * SECOND).await;
    tv.wait_runs(2).await;
    eventually("the images", || marked(&tv).len() == 4).await;
    settle().await;
    assert_eq!(requests(&tv.adb.record(), "image"), 5, "one of them twice");
    tv.assert_no_violation();
    driver.stop().await;
}

/// Review finding: the image of one app ends the helper each time it is asked for. It was the first
/// one asked of every next helper, and after the fourth end there was no helper on that connection
/// and no image of the other apps. It is asked for once more, after all the others, and no more.
#[tokio::test]
async fn an_image_that_ends_the_helper_does_not_cost_the_others() {
    let apps: Vec<HelperApp> = (0..4u8)
        .map(|n| HelperApp {
            banner: Some(HelperImage::png(1, 1, png([n, 0, 0]))),
            ..app(&format!("com.example.app{n}"), &format!("App {n}"))
        })
        .collect();
    let dir = TestDir::new();
    let driver = Driver::keeping(dir.path()).await;
    let artwork = driver.handle.artwork();
    let config = AdbConfig::default();
    let mut tv = Tv::start_keeping(config, TestDir::new(), false, Some(artwork.clone())).await;
    has_inputs(&tv.adb);
    let ends = "image package=com.example.app1";
    tv.adb.set_helper(HelperConfig {
        fault: Some(HelperFault::ExitAtRequest(ends.to_owned())),
        ..with(apps)
    });
    tv.connect().await;
    tv.wait(&format!("{ALL_ANSWERS}|App 0,App 1,App 2,App 3"))
        .await;
    let asked = |tv: &Tv| {
        let lines = tv.adb.record().helper_lines;
        lines.iter().filter(|line| line.contains(ends)).count()
    };
    for run in 1..=2 {
        tv.wait_runs(run).await;
        eventually("the image that ends it", || asked(&tv) == run).await;
        tv.wait_for("the end", |record| record.helpers_running() == 0)
            .await;
        settle().await;
        pass(5 * SECOND).await;
    }
    tv.wait_runs(3).await;
    eventually("the others", || marked(&tv).len() == 3).await;
    settle().await;
    let record = tv.adb.record();
    assert_eq!((record.helpers_running(), asked(&tv)), (1, 2));
    assert_eq!(requests(&record, "image"), 5, "each of the others once");
    tv.assert_no_violation();
    driver.stop().await;
}

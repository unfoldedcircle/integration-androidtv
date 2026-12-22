//! Tests of the simulated helper's own answers: one run by itself with the time passed in, its
//! lines against the examples of `tools/adb-helper/testdata/lines.txt`, and the device's commands
//! around it with a client.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use adb_client::core::helper::install;
use adb_client::{Client, CommandEvent, CommandLimits, Key, Options};

use super::super::{AdbConfig, AdbRecord, ClosedBy, SimulatedAdb};
use super::*;

/// The examples both sides of the protocol are tested with.
const EXAMPLES: &str = include_str!("../../../../../tools/adb-helper/testdata/lines.txt");

const DAY: Duration = Duration::from_secs(24 * 3600);

/// The lines of the examples the helper writes.
fn examples() -> impl Iterator<Item = &'static str> {
    EXAMPLES.lines().filter_map(|line| line.strip_prefix("< "))
}

/// The lines of the examples that start with `start`, with their ends.
fn example(start: &str) -> String {
    let lines = examples().filter(|line| line.starts_with(start));
    lines.flat_map(|line| [line, "\n"]).collect()
}

#[track_caller]
fn assert_example(line: &str) {
    let line = line.strip_suffix('\n').expect("a line");
    assert!(examples().any(|example| example == line), "{line}");
}

/// The bytes of the image that answers the request `number` in the examples.
fn image_bytes(number: u32) -> Vec<u8> {
    let start = format!("< {number} data ");
    let mut lines = EXAMPLES.lines();
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        if line.starts_with(&start) {
            let hex = lines.find_map(|line| line.strip_prefix("  bytes = hex:"));
            for byte in hex.expect("its bytes").as_bytes().chunks(2) {
                let digits = std::str::from_utf8(byte).expect("digits");
                out.push(u8::from_str_radix(digits, 16).expect("a byte"));
            }
        }
    }
    out
}

/// One run of the helper on a TV, and the time.
struct Bench {
    world: World,
    run: Run,
    now: Instant,
    /// The error text and the code it exited with.
    exit: Option<(u8, String)>,
    read: Vec<String>,
    violations: Vec<String>,
}

impl Bench {
    fn new(config: HelperConfig) -> Self {
        let now = Instant::now();
        Self {
            world: World::new(config, None, now),
            run: Run::new(now),
            now,
            exit: None,
            read: Vec::new(),
            violations: Vec::new(),
        }
    }

    /// A helper that greeted.
    fn greeted(config: HelperConfig) -> Self {
        let mut bench = Self::new(config);
        assert!(bench.look().starts_with("- hello v=1 "));
        bench
    }

    fn take(&mut self, acts: Vec<Act>) -> String {
        let mut out = String::new();
        for act in acts {
            assert!(self.exit.is_none(), "{act:?} after the exit");
            match act {
                Act::Read(line) => self.read.push(line),
                Act::Violation(what) => self.violations.push(what),
                Act::Write(bytes) => out.push_str(&String::from_utf8(bytes).expect("text")),
                Act::Exit {
                    exit_code,
                    error_text,
                } => self.exit = Some((exit_code, error_text)),
            }
        }
        out
    }

    fn look(&mut self) -> String {
        let acts = self.run.look(&mut self.world, self.now, false);
        self.take(acts)
    }

    /// What it writes to `line`, and what it says by itself then.
    fn ask(&mut self, line: &str) -> (String, String) {
        let input = format!("{line}\n");
        let acts = self.run.input(input.as_bytes(), &mut self.world, self.now);
        let answer = self.take(acts);
        let events = if self.exit.is_none() {
            self.look()
        } else {
            String::new()
        };
        (answer, events)
    }

    /// The answer to a request that makes the helper say nothing by itself.
    fn answer(&mut self, line: &str) -> String {
        let (answer, events) = self.ask(line);
        assert_eq!(events, "");
        answer
    }

    /// What it says by itself after `time`.
    fn after(&mut self, time: Duration) -> String {
        self.now += time;
        self.look()
    }

    fn change(&mut self, change: impl Into<HelperChange>) -> String {
        self.world.change(change.into());
        self.look()
    }
}

/// The apps, inputs and images of the examples.
fn tv_of_the_examples() -> HelperConfig {
    let app = |package: &str, activity: &str, label: &str, banner: bool| HelperApp {
        banner: banner.then(|| HelperImage::png(2, 1, image_bytes(3))),
        ..HelperApp::new(
            &format!("com.example.{package}"),
            &format!("com.example.{package}.{activity}"),
            label,
        )
    };
    let mut video = app("video", "MainActivity", "Example Video", true);
    video.icon = Some(HelperImage::png(1, 1, image_bytes(4)));
    let hdmi = |id: &str, label: &str| {
        HelperInput::hdmi(
            &format!("com.example.tvinput/.HdmiInputService/{id}"),
            label,
        )
    };
    HelperConfig {
        apps: vec![
            video,
            app("shop", "tv.StartActivity", "50% Off = Deals", true),
            app("cafe", "MainActivity", "Café Zürich", false),
            app("player", "TvActivity", "動画プレーヤー", true),
            app("music", "MainActivity", "Music 🎵", true),
            app("lines", "MainActivity", "Two\nLines", false),
            app("tv", "Main$Leanback", "", false),
        ],
        inputs: vec![
            HelperInput {
                custom_label: Some("Game Console".to_owned()),
                hidden: Some(false),
                ..hdmi("HW4", "HDMI 1")
            },
            HelperInput {
                parent: Some("com.example.tvinput/.HdmiInputService/HW4".to_owned()),
                hidden: Some(true),
                ..hdmi("HDMI100004", "Player")
            },
            HelperInput {
                type_number: 0,
                state: 2,
                passthrough: false,
                ..HelperInput::hdmi("com.example.tvinput/.TunerInputService/HW0", "Antenna")
            },
            HelperInput {
                state: 1,
                // Cut to its first 200 characters.
                ..hdmi(
                    "HW5",
                    &format!("{}HDMI 1 é and more", "Zürich 映画 🎬 ".repeat(16)),
                )
            },
        ],
        ..HelperConfig::default()
    }
}

/// A session of the examples.
fn session(package: &str, state: i32, position: i64, updated: i64, speed: f32) -> HelperSession {
    HelperSession {
        playback: Some(HelperPlayback {
            state,
            position,
            updated,
            speed,
        }),
        ..HelperSession::new(package, &format!("com.example.{package}"))
    }
}

mod the_lines_are_those_of_the_examples {
    use super::*;

    #[test]
    fn the_greeting() {
        use HelperCapability::*;
        use HelperMissing::*;
        let refused = vec![(Artwork, NoPermission), (Media, NoPermission)];
        let nothing = vec![
            (Apps, Error),
            (Images, Error),
            (Inputs, NoService),
            (Foreground, NoPermission),
            (Media, NoApi),
            (Artwork, NoApi),
        ];
        for (sdk, missing) in [(34, Vec::new()), (30, refused), (31, nothing)] {
            let mut bench = Bench::new(HelperConfig {
                sdk,
                missing,
                ..HelperConfig::default()
            });
            let line = bench.look();
            assert!(line.contains(&format!(" sdk={sdk} ")));
            assert_example(&line);
        }
    }

    #[test]
    fn the_answers() {
        let mut bench = Bench::greeted(tv_of_the_examples());
        assert_example(&bench.answer("1 ping"));
        assert_eq!(bench.answer("2 apps"), {
            // The examples of the request 2 begin with two ends of other lists.
            let lines = example("2 app ");
            format!("{lines}2 ok count=7\n")
        });
        let banner = "3 image package=com.example.video \
                      activity=com.example.video.MainActivity kind=banner";
        assert_eq!(bench.answer(banner), example("3 "));
        let icon = "4 image package=com.example.video kind=icon";
        assert_eq!(bench.answer(icon), example("4 "));
        assert_eq!(bench.answer("6 inputs"), example("6 "));
        assert_example(&bench.answer("7 foreground"));
        // As another client might write it: lower-case escapes, an unknown key.
        assert_eq!(
            bench.answer("14 image package=com%2eexample%2evideo kind=icon"),
            example("4 ")
                .replace("4 image", "14 image")
                .replace("4 data", "14 data")
                .replace("4 ok", "14 ok")
        );
        assert_eq!(bench.answer("15 ping later=a%20b"), "15 ok\n");
        assert_example(&bench.answer("4294967295 ping"));
        assert!(bench.violations.is_empty(), "{:?}", bench.violations);
        assert_eq!(bench.read[0], "1 ping");
        assert_eq!(bench.read.len(), 9);
    }

    #[test]
    fn the_errors() {
        let mut config = tv_of_the_examples();
        config.missing = vec![(HelperCapability::Inputs, HelperMissing::NoService)];
        config.apps[1].banner = Some(HelperImage::png(320, 180, vec![1; IMAGE_MAX + 1]));
        config.apps[3].banner = Some(HelperImage::png(320, 180, Vec::new()));
        let mut bench = Bench::greeted(config);
        for line in [
            "20 reboot",
            "21 watch media=1",
            "22 inputs",
            "23 image package=com.example.cafe kind=banner",
            "24 image package=com.example.shop kind=banner",
            "25 artwork id=1 hash=0123456789abcdef",
            "26 image package=com.example.player kind=banner",
        ] {
            assert_example(&bench.answer(line));
        }
        assert_eq!(bench.violations.len(), 2, "{:?}", bench.violations);
    }

    #[test]
    fn the_app_in_front() {
        let video = HelperForeground::app("com.example.video", "com.example.video.MainActivity");
        let mut bench = Bench::greeted(HelperConfig {
            foreground: video.clone(),
            ..HelperConfig::default()
        });
        assert_example(&bench.ask("9 watch media=0 foreground=1").1);
        for front in [video, HelperForeground::app("", "")] {
            bench.world.change(front.in_standby().into());
            assert_example(&bench.after(FRONT_INTERVAL));
        }
        assert_eq!(
            bench.answer("7 foreground"),
            "7 ok package= activity= interactive=0\n"
        );
    }

    /// A line of a session: the only one of its TV, or behind `others` of them.
    fn media(id: u32, others: usize, uptime: Duration, session: HelperSession) -> String {
        let before = (0..others).map(|n| HelperSession::new(&format!("{n}"), "com.example"));
        let mut bench = Bench::greeted(HelperConfig {
            sessions: before.chain([session]).collect(),
            uptime,
            ..HelperConfig::default()
        });
        bench.run.next_id = id - u32::try_from(others).expect("a few");
        let events = bench.ask("10 watch media=1 foreground=0").1;
        assert_eq!(events.lines().count(), others + 1);
        format!("{}\n", events.lines().last().expect("a line"))
    }

    #[test]
    fn the_media_sessions() {
        let at = Duration::from_millis;
        let some = |text: &str| Some(text.to_owned());
        assert_example(&media(
            1,
            1,
            DAY,
            HelperSession::new("", "com.example.music"),
        ));

        let cover = HelperImage::jpeg(480, 270, image_bytes(12));
        let mut video = HelperSession {
            button: true,
            duration: Some(5_400_000),
            title: some("The Example, Part 2"),
            artist: some("Zoë & The Examples"),
            album: some("Größte Erfolge 100%"),
            subtitle: some("Season 1 = Episode 3"),
            artwork: Some(cover),
            artwork_address: some("https://images.example.com/cover/123.jpg?size=480&v=2"),
            ..session("video", 3, 754_321, 86_400_123, 1.0)
        };
        assert_example(&media(2, 0, at(86_400_456), video.clone()));
        video.playback = session("video", 2, 760_000, 86_405_802, 0.0).playback;
        (video.artist, video.album, video.subtitle) = (None, None, None);
        video.artwork_address = some("content://com.example.video/cover");
        assert_example(&media(2, 0, at(86_405_810), video));

        let player = HelperSession {
            title: some("映画のタイトル"),
            artist: some("アーティスト"),
            ..session("player", 3, 1000, 86_410_000, 1.5)
        };
        assert_example(&media(3, 2, at(86_410_001), player));
        let player = HelperSession {
            title: some("Two\nLines 🎵"),
            subtitle: some("Tab\there"),
            ..session("player", 5, 90_000, 86_420_000, -2.0)
        };
        assert_example(&media(3, 2, at(86_420_002), player));
        let player = HelperSession {
            artwork_address: some("http://images.example.com/a.png"),
            ..session("player", 3, 0, 86_430_000, 0.125)
        };
        assert_example(&media(3, 1, at(86_430_000), player));
        let live = HelperSession {
            button: true,
            title: some("News"),
            ..session("livetv", 3, 1_797_840_000_000, 86_440_000, 1.0)
        };
        assert_example(&media(4, 0, at(86_440_500), live));
    }

    /// The largest line: four texts over 200 characters of four bytes, an identifier and an
    /// address at their limits. The size of its artwork is the largest one, which has another
    /// hash than the example names.
    #[test]
    fn the_largest_media_line() {
        let example = example("- media id=4294967 ");
        let long = |character: &str| Some(character.repeat(201));
        let start = "https://images.example.com/";
        let largest = HelperSession {
            button: true,
            package: format!("com.example.{}", "p".repeat(255 - 12)),
            duration: Some(86_400_000),
            title: long("🎵"),
            artist: long("🎬"),
            album: long("📺"),
            subtitle: long("🔊"),
            artwork: Some(HelperImage::jpeg(480, 480, vec![7; IMAGE_MAX])),
            artwork_address: Some(format!("{start}{}", "a".repeat(2048 - start.len()))),
            ..session("largest", 3, 86_399_999, 4_294_967_295_000, -999.999)
        };
        let hash = largest.artwork.as_ref().expect("artwork").hash();
        let line = media(
            4_294_967,
            7,
            Duration::from_millis(4_294_967_295_999),
            largest,
        );
        assert_eq!(line.replace(&hash, "4c47cebb68883e35"), example);
        assert!(line.len() <= LINE_MAX);
    }

    #[test]
    fn the_artwork_and_the_end_of_a_session() {
        let mut video = HelperSession::new("video", "com.example.video");
        video.artwork = Some(HelperImage::jpeg(480, 270, image_bytes(12)));
        let mut bench = Bench::greeted(HelperConfig {
            sessions: vec![video],
            ..HelperConfig::default()
        });
        bench.run.next_id = 2;
        assert!(
            bench
                .ask("8 watch media=1 foreground=0")
                .1
                .contains(" art=4c47cebb68883e35 ")
        );
        let line = "12 artwork id=2 hash=4c47cebb68883e35";
        assert_eq!(bench.answer(line), example("12 "));
        let gone = bench.change(HelperChange::SessionEnded("video".to_owned()));
        assert_example(&gone);
        assert_eq!(
            bench.answer("13 artwork id=2 hash=4c47cebb68883e35"),
            "13 error code=gone\n"
        );
    }
}

mod events {
    use super::*;

    fn watching(sessions: Vec<HelperSession>) -> Bench {
        let mut bench = Bench::greeted(HelperConfig {
            sessions,
            ..HelperConfig::default()
        });
        assert_eq!(bench.ask("1 watch media=1 foreground=0").0, "1 ok\n");
        bench
    }

    fn titled(name: &str, title: &str) -> HelperSession {
        HelperSession {
            title: Some(title.to_owned()),
            ..HelperSession::playing(name, "com.example.music")
        }
    }

    #[test]
    fn a_session_has_one_line_in_250_ms_with_the_newest_state() {
        let mut bench = watching(vec![titled("a", "0")]);
        for title in ["1", "2", "3"] {
            assert_eq!(bench.change(titled("a", title)), "");
        }
        let blocked = false;
        let deadline = bench.run.deadline(&bench.world, blocked);
        assert_eq!(deadline, Some(bench.now + MEDIA_INTERVAL));
        assert_eq!(bench.after(MEDIA_INTERVAL - Duration::from_millis(1)), "");
        let line = bench.after(Duration::from_millis(1));
        assert!(
            line.contains(" title=3") && line.lines().count() == 1,
            "{line}"
        );
        // A change that tells nothing new has no line, and counts as a read.
        bench.now += MEDIA_INTERVAL;
        assert_eq!(bench.change(titled("a", "3")), "");
        assert_eq!(bench.change(titled("a", "4")), "");
        assert!(bench.after(MEDIA_INTERVAL).contains(" title=4"));
    }

    #[test]
    fn a_client_that_does_not_read_gets_the_newest_state_later() {
        let mut bench = watching(vec![titled("a", "0"), titled("b", "0")]);
        for title in ["1", "2"] {
            bench.now += MEDIA_INTERVAL * 2;
            bench.world.change(titled("a", title).into());
            assert_eq!(bench.run.look(&mut bench.world, bench.now, true), []);
            // Only its exit is due by the time.
            let deadline = bench.run.deadline(&bench.world, true);
            assert_eq!(deadline, Some(bench.run.heard + HEARD_LIMIT));
        }
        bench
            .world
            .change(HelperChange::SessionEnded("b".to_owned()));
        let events = bench.look();
        let lines: Vec<&str> = events.lines().collect();
        assert_eq!(lines.len(), 2, "{events}");
        assert_eq!(lines[0], "- media-gone id=2");
        assert!(lines[1].starts_with("- media id=1 ") && lines[1].ends_with(" title=2"));
    }

    #[test]
    fn the_first_eight_sessions_are_reported() {
        let sessions = (0..9).map(|n| titled(&n.to_string(), &n.to_string()));
        let mut bench = watching(sessions.collect());
        assert_eq!(bench.run.followed.len(), SESSIONS_MAX);
        // One ends: the ninth moves up, and the ranks of those behind it change.
        bench.now += MEDIA_INTERVAL;
        let events = bench.change(HelperChange::SessionEnded("6".to_owned()));
        let lines: Vec<&str> = events.lines().collect();
        assert_eq!(lines.len(), 3, "{events}");
        assert_eq!(lines[0], "- media-gone id=7");
        assert!(lines[1].starts_with("- media id=8 rank=6 "));
        assert!(lines[2].starts_with("- media id=9 rank=7 "));
    }

    #[test]
    fn the_mark_of_the_media_keys_goes_to_the_session_that_has_it() {
        let mut first = titled("a", "a");
        first.button = true;
        let mut bench = watching(vec![first.clone()]);
        bench.now += MEDIA_INTERVAL;
        let mut second = titled("b", "b");
        second.button = true;
        let events = bench.change(second);
        assert!(events.contains("- media id=2 rank=0 button=1 "), "{events}");
        assert!(events.contains("- media id=1 rank=1 package="), "{events}");

        // Before Android 13 the TV does not tell it.
        let mut bench = Bench::greeted(HelperConfig {
            sdk: 32,
            sessions: vec![first],
            ..HelperConfig::default()
        });
        assert!(
            !bench
                .ask("1 watch media=1 foreground=0")
                .1
                .contains("button")
        );
    }

    #[test]
    fn the_app_in_front_is_checked_once_a_second() {
        let mut bench = Bench::greeted(HelperConfig::default());
        let first = bench.ask("1 watch media=0 foreground=1").1;
        assert!(first.starts_with("- foreground package=com.example.launcher "));
        assert_eq!(
            bench.change(HelperForeground::app("com.example.a", "com.example.a.A")),
            ""
        );
        let front = bench.after(FRONT_INTERVAL);
        assert_eq!(
            front,
            "- foreground package=com.example.a activity=com.example.a.A interactive=1\n"
        );
        assert_eq!(bench.after(FRONT_INTERVAL), "", "nothing changed");
    }

    #[test]
    fn the_steps_count_from_the_first_watch_and_happen_in_the_order_of_their_time() {
        let at = Duration::from_millis;
        let ended = HelperChange::SessionEnded("a".to_owned());
        let mut bench = Bench::greeted(HelperConfig {
            steps: vec![
                HelperStep::new(at(600), ended),
                HelperStep::new(at(300), titled("b", "b")),
                HelperStep::new(at(0), titled("a", "a")),
            ],
            ..HelperConfig::default()
        });
        bench.now += DAY;
        assert_eq!(bench.world.arm(), None, "nothing is watched");
        bench.ask("1 watch media=1 foreground=0");
        let watched = bench.now;
        let mut told = String::new();
        for after in [0, 300, 600] {
            assert_eq!(bench.world.arm(), Some(watched + at(after)));
            assert_eq!(bench.world.arm(), None, "one timer at a time");
            bench.now = watched + at(after);
            bench.world.run_steps(bench.now);
            told.push_str(&bench.look());
        }
        assert_eq!(bench.world.arm(), None, "no step is left");
        let starts = told.lines().map(|line| line.split(" package=").next());
        let expected = [
            "- media id=1 rank=0",
            // The one that starts comes first.
            "- media id=1 rank=1",
            "- media id=2 rank=0",
            "- media-gone id=1",
        ];
        assert!(starts.eq(expected.map(Some)), "{told}");
    }

    #[test]
    fn a_second_watch_tells_the_current_state_again_and_none_ends_the_events() {
        let mut bench = watching(vec![titled("a", "0")]);
        // The session was read a moment ago: its line comes within 250 ms.
        let (_, events) = bench.ask("2 watch media=1 foreground=1");
        assert!(events.starts_with("- foreground ") && events.lines().count() == 1);
        assert!(bench.after(MEDIA_INTERVAL).starts_with("- media id=1 "));

        assert_eq!(bench.answer("3 watch media=0 foreground=0"), "3 ok\n");
        bench.world.change(titled("a", "1").into());
        bench
            .world
            .change(HelperForeground::app("com.example.a", "com.example.a.A").into());
        assert_eq!(bench.after(FRONT_INTERVAL), "");
        // Watched again the session is a new one for the helper.
        assert!(
            bench
                .ask("4 watch media=1 foreground=0")
                .1
                .starts_with("- media id=2 ")
        );
    }

    #[test]
    fn artwork_over_128_kib_is_left_out() {
        let mut large = titled("a", "a");
        large.artwork = Some(HelperImage::jpeg(480, 480, vec![1; IMAGE_MAX + 1]));
        let mut bench = Bench::greeted(HelperConfig {
            sessions: vec![large],
            ..HelperConfig::default()
        });
        assert!(!bench.ask("1 watch media=1 foreground=0").1.contains("art"));
    }

    #[test]
    fn a_watch_is_refused_as_a_whole() {
        let mut bench = Bench::greeted(HelperConfig {
            missing: vec![(HelperCapability::Media, HelperMissing::NoPermission)],
            ..HelperConfig::default()
        });
        let answer = bench.answer("1 watch media=1 foreground=1");
        assert_eq!(answer, "1 error code=unsupported\n");
        assert_eq!(bench.after(FRONT_INTERVAL), "");
        assert_eq!(bench.ask("2 watch media=0 foreground=1").0, "2 ok\n");
    }
}

/// The helper filters what it reads from the TV with its client's rule: a line the client would
/// leave out is not written.
mod what_the_client_would_not_take {
    use super::*;

    const ODD: [&str; 6] = [
        "",
        "com.example tv",
        "com.example/tv",
        "com.example.tv\n",
        "com.example\u{1b}[2J",
        "com.example\u{a0}tv",
    ];

    #[test]
    fn an_app_whose_package_or_activity_is_no_name_is_left_out() {
        let mut apps = vec![HelperApp::new("com.example.a", "com.example.a.Main", "A")];
        for odd in ODD {
            apps.push(HelperApp::new(odd, "com.example.Main", "odd"));
            apps.push(HelperApp::new("com.example.odd", odd, "odd"));
        }
        apps.push(HelperApp::new(&"p".repeat(256), "com.example.Main", "odd"));
        apps.push(HelperApp::new(
            "com.example.b",
            "com.example.b.Main$Tv",
            "B\nB",
        ));
        let mut bench = Bench::greeted(HelperConfig {
            apps,
            ..HelperConfig::default()
        });
        assert_eq!(
            bench.answer("1 apps"),
            "1 app package=com.example.a activity=com.example.a.Main label=A banner=0\n\
             1 app package=com.example.b activity=com.example.b.Main%24Tv label=B%0AB banner=0\n\
             1 ok count=2\n"
        );
    }

    #[test]
    fn an_app_in_front_that_is_no_pair_of_names_is_told_as_none() {
        for odd in ODD {
            for front in [
                HelperForeground::app("com.example.tv", odd),
                HelperForeground::app(odd, "com.example.tv.Main"),
            ] {
                let mut bench = Bench::greeted(HelperConfig {
                    foreground: front,
                    ..HelperConfig::default()
                });
                let none = "package= activity= interactive=1\n";
                assert_eq!(bench.answer("1 foreground"), format!("1 ok {none}"));
                let (_, events) = bench.ask("2 watch media=0 foreground=1");
                assert_eq!(events, format!("- foreground {none}"), "{odd:?}");
            }
        }
    }

    #[test]
    fn an_input_or_a_session_with_a_control_character_in_its_identifier_is_left_out() {
        let odd = "com.example/.Hdmi/HW1\u{1b}[2J";
        let mut child = HelperInput::hdmi("com.example/.Hdmi/HDMI100004", "Box");
        child.parent = Some("com.example/.Hdmi/HW1\r".to_owned());
        let mut bench = Bench::greeted(HelperConfig {
            inputs: vec![
                HelperInput::hdmi(odd, "odd"),
                HelperInput::hdmi("com.example/.Hdmi Service/HW2", "HDMI 2"),
                child,
            ],
            sessions: vec![
                HelperSession::new("odd", "com.example\n.music"),
                HelperSession::new("good", "com.example.music"),
            ],
            ..HelperConfig::default()
        });
        // A space and a `/` are part of an input's identifier; a parent that is none is left out.
        assert_eq!(
            bench.answer("1 inputs"),
            "1 input id=com.example/.Hdmi%20Service/HW2 type=1007 state=0 label=HDMI%202 \
             passthrough=1\n\
             1 input id=com.example/.Hdmi/HDMI100004 type=1007 state=0 label=Box passthrough=1\n\
             1 ok count=2\n"
        );
        let (_, events) = bench.ask("2 watch media=1 foreground=0");
        assert_eq!(events.lines().count(), 1, "{events}");
        assert!(events.contains(" package=com.example.music "), "{events}");
    }

    #[test]
    fn artwork_without_a_byte_and_an_address_with_a_control_character_are_left_out() {
        let mut session = HelperSession::playing("a", "com.example.music");
        session.artwork = Some(HelperImage::jpeg(480, 480, Vec::new()));
        session.artwork_address = Some("https://images.example.com/a\n.png".to_owned());
        let mut bench = Bench::greeted(HelperConfig {
            sessions: vec![session],
            ..HelperConfig::default()
        });
        let (_, events) = bench.ask("1 watch media=1 foreground=0");
        assert!(events.starts_with("- media id=1 "), "{events}");
        assert!(!events.contains("art"), "{events}");
    }
}

mod the_end {
    use super::*;

    #[test]
    fn a_bye_is_answered_and_exits() {
        let mut bench = Bench::greeted(HelperConfig::default());
        assert_eq!(bench.answer("1 bye"), "1 ok\n");
        assert_eq!(bench.exit, Some((0, String::new())));
    }

    #[test]
    fn the_end_of_the_input_exits() {
        let mut bench = Bench::greeted(HelperConfig::default());
        let acts = bench.run.input_closed();
        bench.take(acts);
        assert_eq!(bench.exit, Some((0, String::new())));
    }

    #[test]
    fn ninety_seconds_without_a_line_exit() {
        let mut bench = Bench::greeted(HelperConfig::default());
        let blocked = false;
        let deadline = bench.run.deadline(&bench.world, blocked);
        assert_eq!(deadline, Some(bench.now + HEARD_LIMIT));
        bench.after(Duration::from_secs(60));
        bench.answer("1 ping");
        bench.after(Duration::from_secs(89));
        assert_eq!(bench.exit, None);
        bench.after(Duration::from_secs(1));
        assert_eq!(bench.exit, Some((0, String::new())));
        assert_eq!(bench.run.deadline(&bench.world, blocked), None);
    }

    #[test]
    fn a_line_that_cannot_be_answered_exits_with_70() {
        let long = format!("1 ping later={}", "x".repeat(LINE_MAX));
        for line in [
            "",
            "ping",
            "0 ping",
            "01 ping",
            "-1 ping",
            "4294967296 ping",
            "1 é",
            &long,
        ] {
            let mut bench = Bench::greeted(HelperConfig::default());
            assert_eq!(bench.answer(line), "", "{line:.20}");
            let (code, text) = bench.exit.expect("exited");
            assert_eq!(code, 70);
            assert!(text.starts_with("uc-adb-helper: ") && text.ends_with('\n'));
            assert_eq!(bench.violations.len(), 1);
        }
    }

    #[test]
    fn a_line_with_a_number_that_is_not_a_request_is_a_bad_request() {
        for line in [
            "1",
            "1 ",
            "1  ping",
            "1 ping ",
            "1 PING",
            "1 watch media=1 foreground",
            "1 watch media=1 media=1 foreground=1",
            "1 watch media=2 foreground=1",
            "1 image package= kind=icon",
            "1 image package=a%2 kind=icon",
            "1 image package=a kind=artwork",
            "1 artwork id=1 hash=12",
        ] {
            let mut bench = Bench::greeted(HelperConfig::default());
            assert_eq!(bench.answer(line), "1 error code=bad-request\n", "{line}");
            assert_eq!(bench.violations.len(), 1, "{line}");
        }
    }

    #[test]
    fn a_request_number_used_twice_is_told() {
        let mut bench = Bench::greeted(HelperConfig::default());
        bench.answer("1 ping");
        assert_eq!(bench.answer("1 ping"), "1 ok\n");
        assert_eq!(bench.violations, ["request number 1 again"]);
    }
}

mod faults {
    use super::*;

    fn faulty(fault: HelperFault) -> HelperConfig {
        HelperConfig {
            fault: Some(fault),
            ..tv_of_the_examples()
        }
    }

    #[test]
    fn no_greeting() {
        let mut bench = Bench::new(faulty(HelperFault::ExitBeforeGreeting {
            exit_code: 71,
            error_text: "no context\n".to_owned(),
        }));
        assert_eq!(bench.look(), "");
        assert_eq!(bench.exit, Some((71, "no context\n".to_owned())));

        let mut bench = Bench::new(faulty(HelperFault::NoGreeting));
        assert_eq!(bench.look(), "");
        assert_eq!(bench.answer("1 ping"), "");
        // It greets late, and answers what waited.
        bench.world.set_fault(None);
        assert!(bench.look().ends_with("nocaps=\n1 ok\n"));
    }

    #[test]
    fn lines_that_break_the_protocol() {
        let mut bench = Bench::greeted(faulty(HelperFault::LineTooLong));
        let answer = bench.answer("1 ping");
        assert!(answer.len() > LINE_MAX && !answer.contains('\n'));
        bench.world.set_fault(Some(HelperFault::NotPrintable));
        assert!(!bench.answer("2 ping").is_ascii());
        bench.world.set_fault(Some(HelperFault::UnknownAnswer));
        assert_eq!(bench.answer("3 ping"), "4294967295 ok\n");
        bench.world.set_fault(None);
        assert_eq!(bench.answer("4 ping"), "4 ok\n");
    }

    #[test]
    fn images_that_are_not_as_announced() {
        let mut bench = Bench::greeted(tv_of_the_examples());
        let mut icon = |fault, number| {
            bench.world.set_fault(fault);
            bench.answer(&format!(
                "{number} image package=com.example.video kind=icon"
            ))
        };
        let good = icon(None, 1);
        let larger = icon(Some(HelperFault::ImageLargerThanAnnounced), 2);
        assert!(larger.contains(" size=70 hash=35ba91b83fbb0260\n"));
        let data = |answer: &str| answer.lines().nth(1).map(str::to_owned);
        // One byte more, in place of the padding.
        assert_ne!(
            data(&larger).map(|line| line.trim_end_matches('=').len()),
            data(&good).map(|line| line.trim_end_matches('=').len())
        );
        let over = icon(Some(HelperFault::ImageOverLimit), 3);
        assert!(over.contains(" size=131073 "));
        assert_eq!(over.lines().count(), 1 + 22 + 1);
        let wrong = icon(Some(HelperFault::ImageWrongHash), 4);
        assert!(!wrong.contains("35ba91b83fbb0260") && wrong.len() == good.len());
    }

    #[test]
    fn a_helper_that_does_not_answer_still_tells_changes() {
        let mut bench = Bench::greeted(HelperConfig::default());
        bench.ask("1 watch media=0 foreground=1");
        bench.world.set_fault(Some(HelperFault::NoAnswers));
        assert_eq!(bench.answer("2 ping"), "");
        assert_eq!(bench.answer("3 apps"), "");
        bench
            .world
            .change(HelperForeground::app("com.example.a", "com.example.a.A").into());
        assert!(bench.after(FRONT_INTERVAL).starts_with("- foreground "));
        bench.world.set_fault(None);
        assert_eq!(bench.look(), "2 ok\n3 ok count=0\n");
    }

    #[test]
    fn an_exit_after_a_number_of_lines() {
        let fault = HelperFault::ExitAfterLines {
            lines: 2,
            exit_code: 137,
            error_text: String::new(),
        };
        let mut bench = Bench::greeted(faulty(fault.clone()));
        assert_eq!(bench.answer("1 ping"), "1 ok\n");
        assert_eq!(bench.answer("2 ping"), "");
        assert_eq!(bench.exit, Some((137, String::new())));
        // Set for one that read more already: at once.
        let mut bench = Bench::greeted(HelperConfig::default());
        for number in 1..=3 {
            bench.answer(&format!("{number} ping"));
        }
        bench.world.set_fault(Some(fault));
        assert_eq!(bench.look(), "");
        assert_eq!(bench.exit, Some((137, String::new())));
    }
}

/// The device around the helper: its commands, its file, its process.
mod on_the_device {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(20);

    async fn within<T>(future: impl Future<Output = T>) -> T {
        tokio::time::timeout(LIMIT, future).await.expect("in time")
    }

    async fn device(helper: Option<HelperConfig>) -> (SimulatedAdb, Client) {
        let adb = SimulatedAdb::start(AdbConfig::default()).await;
        if let Some(helper) = helper {
            adb.set_helper(helper);
        }
        let options = Options::new(Key::generate().expect("a key"));
        let client = within(Client::connect(adb.address(), adb.port(), options))
            .await
            .expect("connects");
        (adb, client)
    }

    async fn exit_code(client: &Client, command: &str) -> Option<u8> {
        let output = client.shell(command, CommandLimits::default());
        within(output).await.expect("an output").exit_code
    }

    fn start() -> String {
        install::start_command(install::path())
    }

    #[tokio::test]
    async fn the_check_and_the_removals_are_answered_from_the_files() {
        // Also on a device without a helper: they are commands of its shell.
        let (adb, client) = device(None).await;
        let path = install::path();
        let check = install::check_command(path);
        assert_eq!(exit_code(&client, &check).await, Some(1));
        adb.put_file(path, "", 0o444);
        assert_eq!(exit_code(&client, &check).await, Some(1), "an empty file");
        adb.put_file(path, "x", 0o444);
        assert_eq!(exit_code(&client, &check).await, Some(0));

        let older = "/data/local/tmp/uc-adb-helper-0123456789abcdef.dex";
        let others = ["/data/local/tmp/other", "/data/local/tmp/uc-adb-helper-x/y"];
        // What another client may be writing right now, and what a write of an earlier version
        // left.
        let being_written = format!("{path}.tmp");
        let left = format!("{older}.tmp");
        for file in [older, others[0], others[1], &being_written, &left] {
            adb.put_file(file, "x", 0o644);
        }
        let paths = || adb.files().into_keys().collect::<Vec<_>>();
        let cleanup = install::cleanup_command(install::DIRECTORY, path);
        assert_eq!(exit_code(&client, &cleanup).await, Some(0));
        assert_eq!(paths().len(), 4);
        assert!(adb.file(path).is_some() && adb.file(&being_written).is_some());
        assert!(adb.file(older).is_none() && adb.file(&left).is_none());
        let remove = install::remove_command(install::DIRECTORY);
        assert_eq!(exit_code(&client, &remove).await, Some(0));
        assert_eq!(paths(), others);
        assert_eq!(exit_code(&client, &start()).await, Some(127));
    }

    #[tokio::test]
    async fn the_helper_runs_only_from_a_file_with_its_dex() {
        let (adb, client) = device(Some(HelperConfig::default())).await;
        assert_eq!(exit_code(&client, &start()).await, Some(NOT_THE_DEX));
        adb.put_file(install::path(), &install::DEX[1..], 0o444);
        assert!(!adb.has_helper_file());
        assert_eq!(exit_code(&client, &start()).await, Some(NOT_THE_DEX));

        adb.put_file(install::path(), install::DEX, 0o444);
        assert!(adb.has_helper_file());
        let mut helper = within(client.start(&start())).await.expect("starts");
        let Some(CommandEvent::Output { data, .. }) = within(helper.recv()).await.expect("runs")
        else {
            panic!("no greeting");
        };
        assert!(data.starts_with(b"- hello v=1 "));
        assert_eq!(adb.record().helpers_running(), 1);
        within(helper.write("1 ping\n")).await.expect("written");
        helper.close();
        let record = within(adb.wait_for(|record| record.helpers_running() == 0)).await;
        assert_eq!(record.helper_lines, ["1 ping"]);
        let runs: Vec<_> = record.helper_runs().map(|run| run.exit_code).collect();
        assert_eq!(runs, [Some(NOT_THE_DEX), Some(NOT_THE_DEX), None]);
        let last = record.helper_runs().last().expect("a run");
        assert_eq!(last.closed_by, Some(ClosedBy::Client));
        assert!(record.violations.is_empty(), "{:?}", record.violations);
    }

    #[tokio::test]
    async fn the_steps_happen_after_the_first_watch_and_the_output_comes_in_pieces() {
        let step = |ms, name: &str| {
            let session = HelperSession::new(name, &format!("com.example.{name}"));
            HelperStep::new(Duration::from_millis(ms), session)
        };
        let (adb, client) = device(Some(HelperConfig {
            steps: vec![step(200, "b"), step(0, "a")],
            message_size: Some(7),
            ..HelperConfig::default()
        }))
        .await;
        adb.put_file(install::path(), install::DEX, 0o444);
        let mut helper = within(client.start(&start())).await.expect("starts");
        within(helper.write("1 watch media=1 foreground=0\n"))
            .await
            .expect("written");
        let mut out = String::new();
        let told = |out: &str, name: &str| {
            let package = format!(" package=com.example.{name} ");
            out.lines().any(|line| line.contains(&package))
        };
        while !(told(&out, "a") && told(&out, "b")) {
            if let Some(CommandEvent::Output { data, .. }) =
                within(helper.recv()).await.expect("runs")
            {
                assert!(data.len() <= 7);
                out.push_str(std::str::from_utf8(&data).expect("ASCII"));
            }
        }
        assert_eq!(out.lines().nth(1), Some("1 ok"), "{out}");
    }

    #[tokio::test]
    async fn a_helper_that_does_not_read_leaves_its_input_unacknowledged() {
        let (adb, client) = device(Some(HelperConfig::default())).await;
        adb.put_file(install::path(), install::DEX, 0o444);
        let helper = within(client.start(&start())).await.expect("starts");
        within(helper.write("1 ping\n")).await.expect("written");
        adb.set_helper_fault(Some(HelperFault::NotReading));
        // The TV has the bytes, and the write is not done.
        let there = |record: &AdbRecord| {
            record
                .helper_runs()
                .any(|run| run.stdin == b"1 ping\n2 ping\n")
        };
        let record = tokio::select! {
            biased;
            result = helper.write("2 ping\n") => panic!("acknowledged: {result:?}"),
            record = within(async {
                adb.wait_for(there).await;
                // An acknowledgement would be here by now.
                tokio::time::sleep(Duration::from_millis(50)).await;
                adb.record()
            }) => record,
        };
        // And the rest of the connection works.
        assert_eq!(record.helper_lines, ["1 ping"]);
        assert_eq!(exit_code(&client, "echo x").await, Some(0));
    }
}

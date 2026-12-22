// Tests of the whole helper on the JDK, with pretend classes of Android in place of a TV (fakes/).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.app.ActivityThread;
import android.content.Context;
import android.fake.Picture;
import android.fake.Session;
import android.fake.World;
import android.graphics.Bitmap;
import android.media.MediaMetadata;
import android.media.session.PlaybackState;
import android.media.tv.TvInputInfo;

import com.unfoldedcircle.adbhelper.core.Check;
import com.unfoldedcircle.adbhelper.core.Clock;
import com.unfoldedcircle.adbhelper.core.Exit;
import com.unfoldedcircle.adbhelper.core.Output;
import com.unfoldedcircle.adbhelper.core.Watchdog;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Runs the classes that call Android against the pretend Android of {@code fakes/}. This shows that the
 * helper's own logic holds together: the wiring, the order of its calls, what it does when a call is
 * refused. It does not show what a TV answers: that is for the device checks.
 */
public final class HelperTest {
    private static final String ALL = "caps=apps,images,inputs,foreground,media,artwork nocaps=";

    private HelperTest() {
    }

    /** The helper as {@link Main} wires it, in this process, with the output kept. */
    private static final class Run {
        final Check.Capture capture = new Check.Capture();
        final Check.FakeExit exit = new Check.FakeExit();
        private final PipedOutputStream toHelper = new PipedOutputStream();
        private final Thread thread;
        private long request = 100;

        /** Starts the helper on the TV that {@link World} holds and waits for its greeting. */
        Run() throws Exception {
            final PipedInputStream in = new PipedInputStream(toHelper, 65536);
            final Context context = Shell.context();
            final Clock clock = new Check.RealClock();
            final Watchdog watchdog = new Watchdog(clock, exit);
            thread = new Thread(new Runnable() {
                @Override
                public void run() {
                    Main.serve(context, in, new Output(capture, exit), clock, watchdog, exit);
                }
            }, "helper");
            thread.setDaemon(true);
            thread.start();
            lines(1);
        }

        String hello() {
            return capture.lines().get(0);
        }

        /** Waits until the helper wrote this many lines, the greeting included. */
        List<String> lines(final int count) throws InterruptedException {
            Check.soon(new Check.Condition() {
                @Override
                public boolean holds() {
                    return capture.count() >= count;
                }
            }, count + " lines, have " + capture.lines());
            return capture.lines();
        }

        /** Sends a request and returns the lines up to its end, without what the helper said by itself. */
        List<String> ask(String request) throws Exception {
            final String n = Long.toString(this.request++);
            final int from = capture.count();
            toHelper.write((n + " " + request + "\n").getBytes(StandardCharsets.US_ASCII));
            toHelper.flush();
            final List<String> answer = new ArrayList<String>();
            Check.soon(new Check.Condition() {
                @Override
                public boolean holds() {
                    answer.clear();
                    List<String> lines = capture.lines();
                    for (String line : lines.subList(from, lines.size())) {
                        if (line.startsWith(n + " ")) {
                            answer.add(line.substring(n.length() + 1));
                            if (line.startsWith(n + " ok") || line.startsWith(n + " error")) {
                                return true;
                            }
                        }
                    }
                    return false;
                }
            }, "the answer to " + request);
            return answer;
        }

        /** The lines the helper wrote by itself, from the given line on. */
        List<String> events(int from) {
            List<String> events = new ArrayList<String>();
            List<String> lines = capture.lines();
            for (String line : lines.subList(from, lines.size())) {
                if (line.startsWith("- ")) {
                    events.add(line.substring(2));
                }
            }
            return events;
        }

        /** Waits for this many lines the helper wrote by itself after the greeting. */
        List<String> events(final int from, final int count) throws InterruptedException {
            Check.soon(new Check.Condition() {
                @Override
                public boolean holds() {
                    return events(from).size() >= count;
                }
            }, count + " events, have " + events(from));
            return events(from);
        }

        void end() throws Exception {
            Check.equal("[ok]", ask("bye").toString());
            thread.join(5000);
            Check.that(!thread.isAlive(), "the helper goes on after bye");
            Check.equal(Exit.DONE, exit.code());
        }

        /** Ends a helper that a test made exit for a reason of its own: here the exit only records. */
        void stop() throws Exception {
            toHelper.close();
            thread.join(5000);
            Check.that(!thread.isAlive(), "the helper goes on after the end of its input");
        }
    }

    private static Run tv() throws Exception {
        World.front("com.example.home", "com.example.home.MainActivity");
        return new Run();
    }

    // --- The context and the greeting (task 3.5) ------------------------------------------------

    static void testTheGreetingNamesWhatWorks() throws Exception {
        World.reset();
        Run run = tv();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 " + ALL, run.hello());
        Check.that(World.modules && World.looper, "the looper and the modules of Android were not prepared");
        // The session of the media keys is told to the manager as Android made it: nothing of it is changed.
        Check.equal("android", World.context.media.names());
        World.sessions.add(new Session("com.example.video"));
        World.button = World.sessions.get(0);
        run.ask("watch media=1 foreground=0");
        Check.equal("[media id=1 rank=0 button=1 package=com.example.video state=0 position=-1 updated=0 "
                + "now=1000000 speed=0]", run.events(1, 1).toString());
        run.end();
    }

    static void testATvThatChecksThePackageIsAskedForTheSessionOfTheMediaKeysAsTheShell() throws Exception {
        World.reset();
        World.buttonChecksPackage = true;
        Run run = tv();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 " + ALL, run.hello());
        Check.equal("com.android.shell", World.context.media.names());
        World.sessions.add(new Session("com.example.video"));
        World.button = World.sessions.get(0);
        run.ask("watch media=1 foreground=0");
        Check.equal("[media id=1 rank=0 button=1 package=com.example.video state=0 position=-1 updated=0 "
                + "now=1000000 speed=0]", run.events(1, 1).toString());
        run.end();
    }

    static void testOnAndroid11TheSessionOfTheMediaKeysIsNotAskedFor() throws Exception {
        System.setProperty("fake.sdk", "30");
        try {
            World.reset();
            Run run = tv();
            Check.equal("- hello v=1 helper=0.1.0 sdk=30 " + ALL, run.hello());
            Check.equal("android", World.context.media.names());
            World.sessions.add(new Session("com.example.video"));
            Check.equal("[ok]", run.ask("watch media=1 foreground=0").toString());
            Check.equal("[media id=1 rank=0 package=com.example.video state=0 position=-1 updated=0 now=1000000 "
                    + "speed=0]", run.events(1, 1).toString());
            for (String call : World.calls()) {
                Check.that(!call.startsWith("getMediaKeyEventSession"), "asked: " + call);
            }
            run.end();
        } finally {
            System.clearProperty("fake.sdk");
        }
    }

    static void testAManagerThatRefusesTheSessionOfTheMediaKeysGetsItsContextBack() throws Exception {
        World.reset();
        World.buttonChecksPackage = true;
        World.buttonRefused = true;
        Run run = tv();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 " + ALL, run.hello());
        Check.equal("android", World.context.media.names());
        World.sessions.add(new Session("com.example.video"));
        World.button = World.sessions.get(0);
        run.ask("watch media=1 foreground=0");
        Check.equal("[media id=1 rank=0 package=com.example.video state=0 position=-1 updated=0 now=1000000 "
                + "speed=0]", run.events(1, 1).toString());
        run.end();
    }

    /**
     * Android 11 tells a caller without the right to see tasks the home task, whatever is in front. The
     * helper must not report it as the app in front.
     */
    static void testOnAndroid11TheAppInFrontIsMissingWithoutTheRightToSeeTasks() throws Exception {
        System.setProperty("fake.sdk", "30");
        try {
            World.reset();
            World.seesTasks = false;
            World.front("com.example.home", "com.example.home.MainActivity");
            Run run = new Run();
            Check.equal("- hello v=1 helper=0.1.0 sdk=30 caps=apps,images,inputs,media,artwork "
                    + "nocaps=foreground:no-permission", run.hello());
            Check.equal("[error code=unsupported]", run.ask("foreground").toString());
            run.end();

            World.reset();
            run = tv();
            Check.equal("- hello v=1 helper=0.1.0 sdk=30 " + ALL, run.hello());
            Check.that(World.calls().contains("checkPermission android.permission.REAL_GET_TASKS com.android.shell"),
                    "asked: " + World.calls());
            run.end();
        } finally {
            System.clearProperty("fake.sdk");
        }
        // From Android 12 no task is told without the right, and the right is not looked up.
        World.reset();
        World.seesTasks = false;
        Run run = tv();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 " + ALL, run.hello());
        for (String call : World.calls()) {
            Check.that(!call.startsWith("checkPermission"), "asked: " + call);
        }
        run.end();
    }

    /** The scenario "Media sessions are refused on a vendor's build". */
    static void testRefusedMediaSessionsAreAMissingCapabilityAndTheRestWorks() throws Exception {
        World.reset();
        World.mediaRefused = true;
        World.app("com.example.video", "com.example.video.Main", "Video", 0);
        Run run = tv();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 caps=apps,images,inputs,foreground "
                + "nocaps=media:no-permission,artwork:no-permission", run.hello());
        Check.equal("[error code=unsupported]", run.ask("watch media=1 foreground=0").toString());
        Check.equal("[error code=unsupported]", run.ask("artwork id=1 hash=0123456789abcdef").toString());
        Check.equal("[app package=com.example.video activity=com.example.video.Main label=Video banner=0, "
                + "ok count=1]", run.ask("apps").toString());
        Check.equal("[ok]", run.ask("watch media=0 foreground=1").toString());
        run.end();
    }

    /** The scenario "A TV without TV inputs", and the other reasons. */
    static void testEveryCapabilityIsTriedByItself() throws Exception {
        World.reset();
        World.noTvInputService = true;
        Run run = tv();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 caps=apps,images,foreground,media,artwork "
                + "nocaps=inputs:no-service", run.hello());
        Check.equal("[error code=unsupported]", run.ask("inputs").toString());
        run.end();

        // Android tells no task: the shell user may not see them.
        World.reset();
        run = new Run();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 caps=apps,images,inputs,media,artwork "
                + "nocaps=foreground:no-permission", run.hello());
        Check.equal("[error code=unsupported]", run.ask("foreground").toString());
        Check.equal("[error code=unsupported]", run.ask("watch media=0 foreground=1").toString());
        run.end();

        World.reset();
        World.noBitmaps = true;
        run = tv();
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 caps=apps,inputs,foreground,media "
                + "nocaps=images:error,artwork:error", run.hello());
        Check.equal("[error code=unsupported]", run.ask("image package=a kind=icon").toString());
        run.end();
    }

    // --- Apps, images and inputs (task 3.6) -----------------------------------------------------

    static void testAppsAreListedWithTheirNames() throws Exception {
        World.reset();
        World.app("com.example.video", "com.example.video.MainActivity", "Example Video", 7);
        World.app("com.example.cafe", "com.example.cafe.Main$Tv", "Caf\u00e9 \ud83c\udfb5", 0);
        World.app("com.example.broken", "com.example.broken.Main", null, 0);
        Run run = tv();
        Check.equal("[app package=com.example.video activity=com.example.video.MainActivity label=Example%20Video "
                + "banner=1, app package=com.example.cafe activity=com.example.cafe.Main%24Tv "
                + "label=Caf%C3%A9%20%F0%9F%8E%B5 banner=0, app package=com.example.broken "
                + "activity=com.example.broken.Main label= banner=0, ok count=3]", run.ask("apps").toString());
        // The launcher's activities are asked for; nothing is sent.
        Check.that(World.calls().contains("queryIntentActivities android.intent.action.MAIN "
                + "[android.intent.category.LEANBACK_LAUNCHER] 0"), "asked: " + World.calls());
        run.end();
    }

    static void testABannerIsScaledDownDrawnOnceAndSentAsPng() throws Exception {
        World.reset();
        World.app("com.example.video", "com.example.video.MainActivity", "Video", 7);
        Picture banner = new Picture(640, 360);
        World.banners.put("com.example.video/com.example.video.MainActivity", banner);
        Run run = tv();
        List<String> answer = run.ask("image package=com.example.video activity=com.example.video.MainActivity "
                + "kind=banner");
        // The pretend encoder writes one byte for each pixel.
        Check.that(answer.get(0).startsWith("image kind=banner format=png width=320 height=180 size=57600 hash="),
                answer.get(0));
        Check.equal(1 + 10 + 1, answer.size());
        Check.equal("ok", answer.get(11));
        Check.equal("[320x180 on 320x180]", banner.drawn.toString());
        // Asked at the density at which a banner has these pixels, not at the one of the helper's process.
        Check.that(World.calls().contains("getDrawableForDensity com.example.video 320"), "asked: " + World.calls());
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        for (String line : answer.subList(1, 11)) {
            bytes.write(java.util.Base64.getDecoder().decode(line.substring("data ".length())));
        }
        Check.equal(57600, bytes.size());
        Check.that(new String(bytes.toByteArray(), 0, 20, StandardCharsets.US_ASCII).startsWith("PNG 320x180 q100 "),
                "not what the encoder wrote");
        Check.equal(0, Bitmap.alive);
        run.end();
    }

    static void testAnImageOver128KiBIsDrawnAgainAtHalfTheSizeOrAnsweredTooLarge() throws Exception {
        World.reset();
        World.app("com.example.video", "com.example.video.MainActivity", "Video", 7);
        Picture banner = new Picture(320, 180);
        World.banners.put("com.example.video", banner);
        Run run = tv();
        World.bytesPerPixel = 3;
        List<String> answer = run.ask("image package=com.example.video kind=banner");
        Check.that(answer.get(0).startsWith("image kind=banner format=png width=160 height=90 size=43200 hash="),
                answer.get(0));
        Check.equal("[320x180 on 320x180, 160x90 on 160x90]", banner.drawn.toString());
        World.bytesPerPixel = 40;
        Check.equal("[error code=too-large]", run.ask("image package=com.example.video kind=banner").toString());
        Check.equal(0, Bitmap.alive);
        run.end();
    }

    /** The scenario "An app without a banner". */
    static void testAnAppWithoutABannerIsNotFoundAndItsIconCanBeAskedFor() throws Exception {
        World.reset();
        World.app("com.example.video", "com.example.video.MainActivity", "Video", 0);
        World.icons.put("com.example.video", new Picture(96, 96));
        Run run = tv();
        Check.equal("[error code=not-found]", run.ask("image package=com.example.video kind=banner").toString());
        Check.equal("[error code=not-found]",
                run.ask("image package=com.example.video activity=com.example.video.MainActivity kind=banner")
                        .toString());
        // An icon is never enlarged; the activity has the application's.
        Check.that(run.ask("image package=com.example.video activity=com.example.video.MainActivity kind=icon")
                .get(0).startsWith("image kind=icon format=png width=96 height=96 size=9216 hash="), "the icon");
        Check.that(World.calls().contains("getDrawableForDensity com.example.video 640"), "asked: " + World.calls());
        Check.equal("[error code=not-found]", run.ask("image package=com.example.none kind=icon").toString());
        // An app without an icon has none: Android's own default icon is not passed off as the app's.
        World.app("com.example.bare", "com.example.bare.Main", "Bare", 0);
        Check.equal("[error code=not-found]", run.ask("image package=com.example.bare kind=icon").toString());
        Check.equal("[error code=not-found]",
                run.ask("image package=com.example.bare activity=com.example.bare.Main kind=icon").toString());
        run.end();
    }

    /** Android draws an adaptive icon only in a process whose current ActivityThread has an application. */
    static void testAnAdaptiveIconIsDrawnBecauseTheProcessHasAnApplication() throws Exception {
        World.reset();
        World.app("com.example.video", "com.example.video.MainActivity", "Video", 0);
        Picture icon = new Picture(288, 288);
        icon.adaptive = true;
        World.icons.put("com.example.video", icon);
        Run run = tv();
        Check.equal("com.android.shell", ActivityThread.currentActivityThread().getApplication().getPackageName());
        Check.that(run.ask("image package=com.example.video kind=icon").get(0)
                .startsWith("image kind=icon format=png width=192 height=192 size=36864 hash="), "the icon");
        run.end();
    }

    private static void inputs() {
        World.inputs.add(new TvInputInfo("com.example.tv/.Hdmi/HW4", 1007, null, true, "HDMI 1", "Console", false));
        World.inputs.add(new TvInputInfo("com.example.tv/.Hdmi/HDMI100004", 1007, "com.example.tv/.Hdmi/HW4", true,
                "Player", null, true));
        World.inputs.add(new TvInputInfo("com.example.tv/.Tuner/HW0", 0, null, false, "Antenna", null, false));
        World.inputStates.put("com.example.tv/.Hdmi/HW4", 0);
        World.inputStates.put("com.example.tv/.Hdmi/HDMI100004", 1);
    }

    /** The scenario "An input the user named". */
    static void testInputsAreListedWithTheLabelsOfTheUserWhereTheTvTellsThem() throws Exception {
        World.reset();
        inputs();
        Run run = tv();
        Check.equal("[input id=com.example.tv/.Hdmi/HW4 type=1007 state=0 label=HDMI%201 custom=Console "
                + "passthrough=1 hidden=0, input id=com.example.tv/.Hdmi/HDMI100004 type=1007 state=1 label=Player "
                + "parent=com.example.tv/.Hdmi/HW4 passthrough=1 hidden=1, input id=com.example.tv/.Tuner/HW0 "
                + "type=0 state=2 label=Antenna passthrough=0 hidden=0, ok count=3]", run.ask("inputs").toString());
        run.end();
    }

    /** The scenario "The user's labels cannot be read". */
    static void testInputsAreListedWithoutTheLabelsOfTheUserWhereTheTvRefusesThem() throws Exception {
        World.reset();
        inputs();
        World.userLabelsRefused = true;
        Run run = tv();
        String expected = "[input id=com.example.tv/.Hdmi/HW4 type=1007 state=0 label=HDMI%201 passthrough=1, "
                + "input id=com.example.tv/.Hdmi/HDMI100004 type=1007 state=1 label=Player "
                + "parent=com.example.tv/.Hdmi/HW4 passthrough=1, input id=com.example.tv/.Tuner/HW0 type=0 state=2 "
                + "label=Antenna passthrough=0, ok count=3]";
        Check.equal(expected, run.ask("inputs").toString());
        Check.equal(expected, run.ask("inputs").toString());
        // Asked once, and not again after the refusal.
        int asked = 0;
        for (String call : World.calls()) {
            asked += call.startsWith("a secure setting read") ? 1 : 0;
        }
        Check.equal(1, asked);
        run.end();
    }

    // --- The foreground and media (task 3.7) ----------------------------------------------------

    static void testTheForegroundIsAnsweredAndItsChangesArePushed() throws Exception {
        World.reset();
        Run run = tv();
        Check.equal("[ok package=com.example.home activity=com.example.home.MainActivity interactive=1]",
                run.ask("foreground").toString());
        Check.equal("[ok]", run.ask("watch media=0 foreground=1").toString());
        Check.equal("[foreground package=com.example.home activity=com.example.home.MainActivity interactive=1]",
                run.events(1, 1).toString());
        World.front("com.example.video", "com.example.video.PlayerActivity");
        Check.equal("foreground package=com.example.video activity=com.example.video.PlayerActivity interactive=1",
                run.events(1, 2).get(1));
        synchronized (World.class) {
            World.interactive = false;
        }
        Check.equal("foreground package=com.example.video activity=com.example.video.PlayerActivity interactive=0",
                run.events(1, 3).get(2));
        // Nothing while nothing changes: two more checks.
        Thread.sleep(2200);
        Check.equal(3, run.events(1).size());
        run.end();
    }

    /** The scenario "Nothing was asked to be watched". */
    static void testNothingIsPushedBeforeAWatch() throws Exception {
        World.reset();
        Session session = new Session("com.example.video");
        World.sessions.add(session);
        Run run = tv();
        run.ask("apps");
        World.front("com.example.video", "com.example.video.PlayerActivity");
        session.state(new PlaybackState(3, 0, 0, 1));
        World.sessionsChanged();
        Thread.sleep(1300);
        Check.equal("[]", run.events(1).toString());
        Check.equal(0, session.callbacks());
        run.end();
    }

    private static MediaMetadata track(String title, Bitmap art) {
        MediaMetadata metadata = new MediaMetadata().put(MediaMetadata.METADATA_KEY_TITLE, title)
                .put(MediaMetadata.METADATA_KEY_ARTIST, "The Examples").put(MediaMetadata.METADATA_KEY_ALBUM, "Album")
                .put(MediaMetadata.METADATA_KEY_DURATION, Long.valueOf(180000))
                .put(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE, "Live")
                .put(MediaMetadata.METADATA_KEY_ART_URI, "content://com.example.music/art/1")
                .put(MediaMetadata.METADATA_KEY_ALBUM_ART_URI, "https://images.example.com/1.jpg");
        if (art != null) {
            metadata.put(MediaMetadata.METADATA_KEY_ALBUM_ART, art);
        }
        return metadata;
    }

    static void testMediaSessionsArePushedWithTheirStateMetadataAndArtwork() throws Exception {
        World.reset();
        Session video = new Session("com.example.video");
        Session music = new Session("com.example.music");
        World.sessions.addAll(Arrays.asList(video, music));
        World.button = video;
        Run run = tv();
        Check.equal("[ok]", run.ask("watch media=1 foreground=0").toString());
        Check.equal("[media id=1 rank=0 button=1 package=com.example.video state=0 position=-1 updated=0 "
                + "now=1000000 speed=0, media id=2 rank=1 package=com.example.music state=0 position=-1 updated=0 "
                + "now=1000000 speed=0]", run.events(1, 2).toString());
        // Each session has one callback, registered with the shell's package.
        Check.equal("[com.android.shell]", music.registeredAs.toString());
        Check.equal(1, video.callbacks());

        // Playback starts, with a cover of 600 x 300 pixels.
        synchronized (World.class) {
            World.elapsed = 1000500;
            World.button = music;
        }
        music.metadata(track("First, Song", Bitmap.of(600, 300)));
        music.state(new PlaybackState(3, 1500, 1000400, 1.0f));
        List<String> events = run.events(1, 4);
        String playing = events.get(2).startsWith("media id=2") ? events.get(2) : events.get(3);
        String start = "media id=2 rank=1 button=1 package=com.example.music state=3 position=1500 updated=1000400 "
                + "now=1000500 speed=1 duration=180000 title=First,%20Song artist=The%20Examples album=Album "
                + "subtitle=Live art=";
        Check.that(playing.startsWith(start), playing);
        Check.that(playing.endsWith(" art_size=115200 art_uri=https://images.example.com/1.jpg"), playing);
        String hash = playing.substring(start.length(), start.length() + 16);
        // The other session lost the mark of the media keys.
        String other = events.get(2).startsWith("media id=1") ? events.get(2) : events.get(3);
        Check.equal("media id=1 rank=0 package=com.example.video state=0 position=-1 updated=0 now=1000500 speed=0",
                other);

        // The artwork is sent when it is asked for by its hash.
        List<String> artwork = run.ask("artwork id=2 hash=" + hash);
        Check.equal("image kind=artwork format=jpeg width=480 height=240 size=115200 hash=" + hash, artwork.get(0));
        Check.equal(1 + 19 + 1, artwork.size());
        Check.equal("[error code=gone]", run.ask("artwork id=1 hash=" + hash).toString());
        Check.equal("[error code=gone]", run.ask("artwork id=9 hash=" + hash).toString());

        // Paused: a line with the paused state; the artwork is the same and is not encoded again.
        music.state(new PlaybackState(2, 9000, 1000450, 0.0f));
        events = run.events(1, 5);
        Check.that(events.get(4).startsWith("media id=2 rank=1 button=1 package=com.example.music state=2 "
                + "position=9000 updated=1000450 now=1000500 speed=0 duration=180000 title=First,%20Song"),
                events.get(4));
        Check.that(events.get(4).contains(" art=" + hash + " art_size=115200 "), events.get(4));

        // The next track has no cover: the artwork asked for is gone.
        music.metadata(track("Second", null));
        events = run.events(1, 6);
        Check.that(events.get(5).contains(" title=Second ") && !events.get(5).contains(" art="), events.get(5));
        Check.equal("[error code=gone]", run.ask("artwork id=2 hash=" + hash).toString());
        Check.equal(0, Bitmap.alive);

        // Metadata that cannot be unpacked: the line tells the state alone.
        MediaMetadata broken = new MediaMetadata();
        broken.broken = true;
        music.metadata(broken);
        events = run.events(1, 7);
        Check.equal("media id=2 rank=1 button=1 package=com.example.music state=2 position=9000 updated=1000450 "
                + "now=1000500 speed=0", events.get(6));

        // The video app is closed: its session is gone, and the other moves up.
        synchronized (World.class) {
            World.sessions.remove(video);
        }
        video.destroy();
        World.sessionsChanged();
        events = run.events(1, 9);
        Check.equal("media-gone id=1", events.get(7));
        Check.that(events.get(8).startsWith("media id=2 rank=0 button=1 "), events.get(8));
        Check.equal(0, video.callbacks());

        // Watching ends: no callback is left, and nothing more is written.
        Check.equal("[ok]", run.ask("watch media=0 foreground=0").toString());
        Check.equal(0, music.callbacks());
        music.state(new PlaybackState(3, 1, 2, 1.0f));
        World.sessionsChanged();
        Thread.sleep(400);
        Check.equal(9, run.events(1).size());

        // Watching again: the session is reported anew, under a new number.
        Check.equal("[ok]", run.ask("watch media=1 foreground=0").toString());
        events = run.events(1, 10);
        Check.that(events.get(9).startsWith("media id=3 rank=0 button=1 package=com.example.music state=3 "),
                events.get(9));
        run.end();
    }

    static void testArtworkThatStaysTooLargeIsLeftOutOfTheLine() throws Exception {
        World.reset();
        World.bytesPerPixel = 40;
        Session music = new Session("com.example.music");
        music.metadata = track("Song", Bitmap.of(480, 480));
        World.sessions.add(music);
        Run run = tv();
        run.ask("watch media=1 foreground=0");
        String line = run.events(1, 1).get(0);
        Check.that(line.contains(" title=Song ") && !line.contains(" art="), line);
        Check.that(line.endsWith(" art_uri=https://images.example.com/1.jpg"), line);
        Check.equal(0, Bitmap.alive);
        run.end();
    }

    static void testAtMostEightSessionsAreFollowed() throws Exception {
        World.reset();
        for (int i = 0; i < 10; i++) {
            World.sessions.add(new Session("com.example.app" + i));
        }
        Run run = tv();
        run.ask("watch media=1 foreground=0");
        List<String> events = run.events(1, 8);
        Thread.sleep(300);
        Check.equal(8, run.events(1).size());
        Check.that(events.get(7).startsWith("media id=8 rank=7 package=com.example.app7 "), events.get(7));
        Check.equal(0, World.sessions.get(8).callbacks());
        // The first ends: the ninth moves up and is reported, every other rank changes.
        Session first;
        synchronized (World.class) {
            first = World.sessions.remove(0);
        }
        World.sessionsChanged();
        events = run.events(1, 8 + 1 + 8);
        Check.equal("media-gone id=1", events.get(8));
        Check.that(events.contains("media id=9 rank=7 package=com.example.app8 state=0 position=-1 updated=0 "
                + "now=1000000 speed=0"), events.toString());
        Check.that(events.contains("media id=2 rank=0 package=com.example.app1 state=0 position=-1 updated=0 "
                + "now=1000000 speed=0"), events.toString());
        Check.equal(0, first.callbacks());
        run.end();
    }

    /** The scenario "An app that sets its state very often". */
    static void testAnAppThatSetsItsStateVeryOftenGetsAtMostFourLinesASecond() throws Exception {
        World.reset();
        Session video = new Session("com.example.video");
        World.sessions.add(video);
        Run run = tv();
        run.ask("watch media=1 foreground=0");
        run.events(1, 1);
        long end = System.nanoTime() + 1000L * 1000 * 1000;
        int position = 0;
        while (System.nanoTime() < end) {
            video.state(new PlaybackState(3, ++position, 5, 1.0f));
            Thread.sleep(5);
        }
        Thread.sleep(300);
        List<String> events = run.events(1);
        // The first line, at most four in the second, and the last state after it.
        Check.that(events.size() >= 2 && events.size() <= 6, events.size() + " lines in a second");
        Check.that(events.get(events.size() - 1).contains(" position=" + position + " "), "not the newest state");
        run.end();
    }

    // --- The process (design D8) ----------------------------------------------------------------

    /** Runs {@link Main} in a process of its own, as a TV does, and returns its exit code, output and error text. */
    private static String[] process(String input, String... options) throws Exception {
        List<String> command = new ArrayList<String>();
        command.add(System.getProperty("java.home") + File.separator + "bin" + File.separator + "java");
        command.addAll(Arrays.asList(options));
        command.addAll(Arrays.asList("-classpath", System.getProperty("java.class.path"),
                "com.unfoldedcircle.adbhelper.Main"));
        final Process process = new ProcessBuilder(command).start();
        final ByteArrayOutputStream output = new ByteArrayOutputStream();
        final ByteArrayOutputStream error = new ByteArrayOutputStream();
        Thread outputReader = copy(process.getInputStream(), output);
        Thread errorReader = copy(process.getErrorStream(), error);
        OutputStream stdin = process.getOutputStream();
        try {
            stdin.write(input.getBytes(StandardCharsets.US_ASCII));
            stdin.close();
        } catch (java.io.IOException e) {
            // The process ended before it read everything.
        }
        int code = process.waitFor();
        outputReader.join();
        errorReader.join();
        return new String[] {Integer.toString(code), output.toString("US-ASCII"), error.toString("US-ASCII")};
    }

    private static Thread copy(final InputStream from, final ByteArrayOutputStream to) {
        Thread thread = new Thread(new Runnable() {
            @Override
            public void run() {
                byte[] buffer = new byte[4096];
                try {
                    int count;
                    while ((count = from.read(buffer)) >= 0) {
                        to.write(buffer, 0, count);
                    }
                } catch (java.io.IOException e) {
                    // The process ended.
                }
            }
        });
        thread.start();
        return thread;
    }

    private static final String NO_TASK = "caps=apps,images,inputs,media,artwork nocaps=foreground:no-permission\n";

    static void testTheProcessGreetsAnswersAndExitsWith0AfterBye() throws Exception {
        String[] result = process("1 ping\n2 bye\n3 ping\n");
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 " + NO_TASK + "1 ok\n2 ok\n", result[1]);
        Check.equal("0", result[0]);
        Check.equal("", result[2]);
    }

    static void testTheProcessExitsWith0WhenItsInputEnds() throws Exception {
        String[] result = process("1 ping\n", "-Dfake.sdk=30");
        Check.equal("- hello v=1 helper=0.1.0 sdk=30 " + NO_TASK + "1 ok\n", result[1]);
        Check.equal("0", result[0]);
        Check.equal("", result[2]);
    }

    static void testTheProcessExitsWith70AndOneLineForALineItCannotAnswer() throws Exception {
        String[] result = process("1 ping\nping\n2 ping\n");
        Check.equal("- hello v=1 helper=0.1.0 sdk=34 " + NO_TASK + "1 ok\n", result[1]);
        Check.equal("70", result[0]);
        Check.equal("uc-adb-helper: a line of the client does not start with a request number\n", result[2]);
    }

    /**
     * Android's system process ends while the helper runs (design D8): the check of the app in front
     * fails within a second, and the helper ends instead of asking again for ever.
     */
    static void testTheHelperEndsWhenTheSystemProcessIsGoneWhileTheForegroundIsWatched() throws Exception {
        World.reset();
        final Run run = tv();
        Check.equal("[ok]", run.ask("watch media=0 foreground=1").toString());
        run.events(1, 1);
        Check.that(!run.exit.called(), "an exit while Android answers");
        synchronized (World.class) {
            World.systemGone = true;
        }
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return run.exit.called();
            }
        }, "the exit");
        Check.equal(Exit.SYSTEM_GONE, run.exit.code());
        Check.that(run.exit.reason().startsWith("the system process of Android is gone: "), run.exit.reason());
        run.stop();
    }

    /** A helper that only watches the media sessions makes no call that fails: it learns it with a ping. */
    static void testTheHelperEndsWhenTheSystemProcessIsGoneWithTheNextPing() throws Exception {
        World.reset();
        World.sessions.add(new Session("com.example.video"));
        final Run run = tv();
        Check.equal("[ok]", run.ask("watch media=1 foreground=0").toString());
        run.events(1, 1);
        Check.equal("[ok]", run.ask("ping").toString());
        Check.that(!run.exit.called(), "an exit while Android answers");
        synchronized (World.class) {
            World.systemGone = true;
        }
        run.ask("ping");
        Check.equal(Exit.SYSTEM_GONE, run.exit.code());
        run.stop();
    }

    /** With a system process that is gone from the start, the helper does not greet with nothing it can do. */
    static void testTheProcessExitsWith69AndOneLineWhenTheSystemProcessIsGone() throws Exception {
        String[] result = process("1 ping\n", "-Dfake.systemgone=true");
        Check.equal("", result[1]);
        Check.equal("69", result[0]);
        Check.equal("uc-adb-helper: the system process of Android is gone: java.lang.RuntimeException: "
                + "android.os.DeadSystemException; caused by android.os.DeadSystemException\n", result[2]);
    }

    static void testTheProcessExitsWith71AndOneLineWithoutAContext() throws Exception {
        String[] result = process("1 ping\n", "-Dfake.nocontext=true");
        Check.equal("", result[1]);
        Check.equal("71", result[0]);
        Check.equal("uc-adb-helper: no context as the shell user: java.lang.IllegalStateException: this TV has "
                + "another ActivityThread\n", result[2]);
    }
}

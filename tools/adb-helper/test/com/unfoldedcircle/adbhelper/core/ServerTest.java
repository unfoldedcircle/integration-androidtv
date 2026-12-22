// Tests of the request loop (design D8, D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.List;

final class ServerTest {
    private ServerTest() {
    }

    /** The TV as a test sets it, with a record of what was asked of it. */
    private static final class Tv implements Device {
        List<App> apps = new ArrayList<App>();
        List<Input> inputs = new ArrayList<Input>();
        Picture picture;
        Exception fails;
        Front front = new Front("com.example.home", "com.example.home.Main", true);
        final List<String> asked = new ArrayList<String>();
        Check.Capture capture;

        private void ask(String what) throws Exception {
            asked.add(what + (capture == null ? "" : " after " + capture.count() + " lines"));
            if (fails != null) {
                throw fails;
            }
        }

        @Override
        public void alive() throws Exception {
            if (fails != null) {
                throw fails;
            }
        }

        @Override
        public List<App> apps() throws Exception {
            ask("apps");
            return apps;
        }

        @Override
        public Picture image(String packageName, String activity, boolean banner) throws Exception {
            ask("image " + packageName + " " + activity + " " + banner);
            return picture;
        }

        @Override
        public List<Input> inputs() throws Exception {
            ask("inputs");
            return inputs;
        }

        @Override
        public Front front() throws Exception {
            ask("front");
            return front;
        }

        @Override
        public void mediaWatch(boolean on) throws Exception {
            ask("mediaWatch " + on);
        }

        @Override
        public void mediaReport() {
            asked.add("mediaReport" + (capture == null ? "" : " after " + capture.count() + " lines"));
        }

        @Override
        public Picture artwork(int session, String hash) throws Exception {
            ask("artwork " + session + " " + hash);
            return picture;
        }
    }

    private static final class Run {
        final Check.Capture capture = new Check.Capture();
        final Check.FakeExit exit = new Check.FakeExit();
        final Check.ManualClock clock = new Check.ManualClock();
        final Tv tv = new Tv();
        final Caps caps = new Caps();
        final Output out = new Output(capture, exit);
        final Events events = new Events(out, clock);
        final Watchdog watchdog = new Watchdog(clock, exit);

        Run(String... capabilities) {
            for (String capability : capabilities) {
                caps.works(capability);
            }
        }

        static Run all() {
            return new Run(Caps.APPS, Caps.IMAGES, Caps.INPUTS, Caps.FOREGROUND, Caps.MEDIA, Caps.ARTWORK);
        }

        List<String> run(String input) {
            return run(new ByteArrayInputStream(input.getBytes(StandardCharsets.ISO_8859_1)));
        }

        List<String> run(InputStream input) {
            new Server(out, caps, tv, events, watchdog, exit).run(input);
            Check.that(!capture.partial(), "a line without its end");
            return capture.lines();
        }
    }

    static void testPingIsAnsweredAndTheEndOfInputEndsTheHelper() {
        Run run = Run.all();
        Check.equal("[1 ok, 4294967295 ok]", run.run("1 ping\n4294967295 ping\n").toString());
        Check.equal(Exit.DONE, run.exit.code());
        Check.equal(null, run.exit.reason());
    }

    static void testByeIsAnsweredAndNothingAfterItIsRead() {
        Run run = Run.all();
        Check.equal("[1 ok, 2 ok]", run.run("1 ping\n2 bye\n3 ping\n").toString());
        Check.equal(Exit.DONE, run.exit.code());
    }

    static void testAnInputThatEndsAtOnceEndsTheHelper() {
        Run run = Run.all();
        Check.equal("[]", run.run("").toString());
        Check.equal(Exit.DONE, run.exit.code());
    }

    static void testAnUnknownKindIsAnsweredAsUnknown() {
        Run run = Run.all();
        Check.equal("[1 error code=unknown, 2 error code=unknown, 3 ok]",
                run.run("1 play\n2 hello v=1\n3 ping\n").toString());
        Check.equal("[]", run.tv.asked.toString());
    }

    static void testARequestThatIsNotAsTheProtocolSaysIsABadRequest() {
        Run run = Run.all();
        String[] bad = {"1", "2  ping", "3 ping x", "4 image kind=banner", "5 image package=a kind=poster",
            "6 image package=%ZZ kind=icon", "7 image package=a package=b kind=icon", "8 Ping",
            "9 watch media=2 foreground=0", "10 watch media=1", "11 artwork id=1 hash=xyz",
            "12 artwork id=one hash=0123456789abcdef", "13 image package= kind=icon",
            "14 image package=a activity= kind=icon", "15 artwork hash=0123456789abcdef"};
        StringBuilder input = new StringBuilder();
        List<String> expected = new ArrayList<String>();
        for (int i = 0; i < bad.length; i++) {
            input.append(bad[i]).append('\n');
            expected.add((i + 1) + " error code=bad-request");
        }
        Check.equal(expected, run.run(input.toString()));
        Check.equal("[]", run.tv.asked.toString());
        // The helper goes on.
        Check.equal(Exit.DONE, run.exit.code());
    }

    static void testALineThatCannotBeAnsweredEndsTheHelperWithOneLineOfErrorText() {
        StringBuilder over = new StringBuilder("1 ping ");
        while (over.length() < Line.MAX) {
            over.append('a');
        }
        for (String line : new String[] {"ping", "0 ping", "4294967296 ping", "- ping", "1 ping \u00e9",
            "1 ping\r", over.toString()}) {
            Run run = Run.all();
            Check.equal("[2 ok]", run.run("2 ping\n" + line + "\n3 ping\n").toString());
            Check.equal(Exit.ERROR, run.exit.code());
            String reason = run.exit.reason();
            Check.that(reason != null && reason.indexOf('\n') < 0 && reason.startsWith("a line of the client"),
                    "the reason: " + reason);
        }
    }

    static void testARequestForAMissingCapabilityIsUnsupportedAndTheHelperGoesOn() {
        Run run = new Run(Caps.APPS);
        Check.equal("[1 error code=unsupported, 2 error code=unsupported, 3 error code=unsupported, "
                + "4 error code=unsupported, 5 error code=unsupported, 6 error code=unsupported, "
                + "7 ok count=0, 8 ok, 9 ok]",
                run.run("1 image package=a kind=icon\n2 inputs\n3 foreground\n4 watch media=1 foreground=0\n"
                        + "5 watch media=0 foreground=1\n6 artwork id=1 hash=0123456789abcdef\n7 apps\n"
                        + "8 watch media=0 foreground=0\n9 ping\n").toString());
        Check.equal("[apps]", run.tv.asked.toString());
    }

    /** The scenario "Media sessions are refused on a vendor's build". */
    static void testWithoutMediaTheForegroundCanStillBeWatched() {
        Run run = new Run(Caps.APPS, Caps.IMAGES, Caps.INPUTS, Caps.FOREGROUND);
        Check.equal("[1 error code=unsupported, 2 ok]",
                run.run("1 watch media=1 foreground=1\n2 watch media=0 foreground=1\n").toString());
        Check.equal("[]", run.tv.asked.toString());
    }

    static void testAppsAreListedWithTheirCount() {
        Run run = Run.all();
        StringBuilder long256 = new StringBuilder();
        while (long256.length() < 256) {
            long256.append('p');
        }
        run.tv.apps = Arrays.asList(new App("com.example.a", "com.example.a.Main", "Caf\u00e9 A", true),
                new App(long256.toString(), "com.example.b.Main", "dropped", true),
                new App("com.example.c", "", "dropped", true), null,
                // What the client would not take as a package or an activity, and would drop the line for.
                new App("com.example e", "com.example.e.Main", "dropped", true),
                new App("com.example.f", "com.example/f.Main", "dropped", true),
                new App("com.example.g", "com.example.g.Main\n", "dropped", true),
                new App("com.example.h\u001b[2J", "com.example.h.Main", "dropped", true),
                new App("com.example.d", "com.example.d.Main$Tv", null, false));
        Check.equal("[1 app package=com.example.a activity=com.example.a.Main label=Caf%C3%A9%20A banner=1, "
                + "1 app package=com.example.d activity=com.example.d.Main%24Tv label= banner=0, 1 ok count=2]",
                run.run("1 apps\n").toString());
    }

    static void testAtMost512AppsAnd64InputsAreListed() {
        Run run = Run.all();
        for (int i = 0; i < 600; i++) {
            run.tv.apps.add(new App("com.example.a" + i, "com.example.Main", "App " + i, false));
        }
        for (int i = 0; i < 70; i++) {
            run.tv.inputs.add(new Input("com.example/.Service/HW" + i, 1007, 0, "HDMI " + i, null, null, true, null));
        }
        List<String> lines = run.run("1 apps\n2 inputs\n");
        Check.equal(513 + 65, lines.size());
        Check.equal("1 ok count=512", lines.get(512));
        Check.equal("2 input id=com.example/.Service/HW63 type=1007 state=0 label=HDMI%2063 passthrough=1",
                lines.get(513 + 63));
        Check.equal("2 ok count=64", lines.get(513 + 64));
    }

    static void testInputsAreListedWithWhatTheTvTells() {
        Run run = Run.all();
        run.tv.inputs = Arrays.asList(
                new Input("com.example/.Hdmi/HW4", 1007, 0, "HDMI 1", "Console", null, true, Boolean.FALSE),
                new Input("", 0, 0, "dropped", null, null, false, null),
                // An identifier the client would drop the line for.
                new Input("com.example/.Hdmi/HW5\n", 1007, 0, "dropped", null, null, true, null),
                new Input("com.example/.Hdmi/\u001b[2J", 1007, 0, "dropped", null, null, true, null),
                new Input("com.example/.Hdmi/HDMI100004", 1007, 1, "Player", null, "com.example/.Hdmi/HW4", true,
                        Boolean.TRUE),
                // A parent the client would not take is left out of its line.
                new Input("com.example/.Hdmi/HDMI200004", 1007, 1, "Box", null, "com.example/.Hdmi/HW5\r", true,
                        null));
        Check.equal("[1 input id=com.example/.Hdmi/HW4 type=1007 state=0 label=HDMI%201 custom=Console "
                + "passthrough=1 hidden=0, 1 input id=com.example/.Hdmi/HDMI100004 type=1007 state=1 label=Player "
                + "parent=com.example/.Hdmi/HW4 passthrough=1 hidden=1, "
                + "1 input id=com.example/.Hdmi/HDMI200004 type=1007 state=1 label=Box passthrough=1, 1 ok count=3]",
                run.run("1 inputs\n").toString());
    }

    static void testAnImageIsSentInLinesOfAtMost6144BytesWithItsHash() throws Exception {
        for (int size : new int[] {1, 2, 3, 6143, 6144, 6145, 12288, 20000, Pictures.MAX_BYTES}) {
            Run run = Run.all();
            byte[] bytes = new byte[size];
            for (int i = 0; i < size; i++) {
                bytes[i] = (byte) (i * 31 + size);
            }
            run.tv.picture = new Picture(Picture.PNG, 320, 180, bytes);
            List<String> lines = run.run("7 image package=com.example.a activity=com.example.a.Main kind=banner\n");
            Check.equal("[image com.example.a com.example.a.Main true]", run.tv.asked.toString());
            String hash = Text.hex(MessageDigest.getInstance("SHA-256").digest(bytes), 8);
            Check.equal("7 image kind=banner format=png width=320 height=180 size=" + size + " hash=" + hash,
                    lines.get(0));
            Check.equal((size + 6143) / 6144 + 2, lines.size());
            ByteArrayOutputStream received = new ByteArrayOutputStream();
            for (int i = 1; i < lines.size() - 1; i++) {
                String line = lines.get(i);
                Check.that(line.startsWith("7 data "), "not a data line: " + line);
                Check.that(line.length() + 1 <= 9216, "a data line of " + line.length() + " bytes");
                byte[] part = Base64.getDecoder().decode(line.substring(7));
                Check.that(i == lines.size() - 2 || part.length == Lines.DATA_BYTES, "a line that is not full");
                received.write(part);
            }
            Check.that(Arrays.equals(bytes, received.toByteArray()), "the bytes received");
            Check.equal("7 ok", lines.get(lines.size() - 1));
        }
    }

    static void testAnIconIsAskedWithoutAnActivity() {
        Run run = Run.all();
        run.tv.picture = new Picture(Picture.PNG, 1, 1, new byte[] {1});
        Check.equal("1 image kind=icon format=png width=1 height=1 size=1 "
                + "hash=4bf5122f344554c5", run.run("1 image package=com.example.a kind=icon\n").get(0));
        Check.equal("[image com.example.a null false]", run.tv.asked.toString());
    }

    static void testAnImageThatIsNotThereOrTooLargeOrFailsEndsItsRequestOnly() {
        Run run = Run.all();
        run.tv.picture = null;
        Check.equal("[1 error code=not-found, 2 error code=gone]",
                run.run("1 image package=a kind=banner\n2 artwork id=3 hash=0123456789ABCDEF\n").toString());
        Check.equal("[image a null true, artwork 3 0123456789abcdef]", run.tv.asked.toString());

        run = Run.all();
        run.tv.fails = new Failure(Failure.TOO_LARGE);
        Check.equal("[1 error code=too-large, 2 ok]", run.run("1 image package=a kind=banner\n2 ping\n").toString());

        run = Run.all();
        run.tv.fails = new IllegalStateException("Android threw");
        Check.equal("[1 error code=failed, 2 error code=failed, 3 error code=failed, 4 error code=failed, "
                + "5 error code=failed, 6 error code=failed, 7 ok]",
                run.run("1 image package=a kind=banner\n2 apps\n3 inputs\n4 foreground\n"
                        + "5 artwork id=3 hash=0123456789abcdef\n6 watch media=1 foreground=1\n7 ping\n").toString());

        run = Run.all();
        run.tv.picture = new Picture(Picture.PNG, 1, 1, new byte[Pictures.MAX_BYTES + 1]);
        Check.equal("[1 error code=too-large]", run.run("1 image package=a kind=banner\n").toString());

        run = Run.all();
        run.tv.picture = new Picture(Picture.PNG, 1, 1, new byte[0]);
        Check.equal("[1 error code=failed]", run.run("1 image package=a kind=banner\n").toString());
    }

    static void testArtworkIsSentAsAnImageOfItsKind() {
        Run run = Run.all();
        run.tv.picture = new Picture(Picture.JPEG, 480, 270, new byte[] {'a', 'b', 'c'});
        Check.equal("[5 image kind=artwork format=jpeg width=480 height=270 size=3 hash=ba7816bf8f01cfea, "
                + "5 data YWJj, 5 ok]", run.run("5 artwork id=2 hash=ba7816bf8f01cfea\n").toString());
        Check.equal("[artwork 2 ba7816bf8f01cfea]", run.tv.asked.toString());
    }

    static void testTheForegroundIsAnswered() {
        Run run = Run.all();
        Check.equal("[1 ok package=com.example.home activity=com.example.home.Main interactive=1]",
                run.run("1 foreground\n").toString());
        run = Run.all();
        run.tv.front = new Front(null, null, false);
        Check.equal("[1 ok package= activity= interactive=0]", run.run("1 foreground\n").toString());
        // A package without an activity the client takes is no app in front: the client ended the helper
        // for the package alone.
        String[][] odd = {{"com.example.tv", ""}, {"com.example.tv", null}, {"", "com.example.tv.Main"},
            {"com.example.tv", "com.example/tv.Main"}, {"com.example tv", "com.example.tv.Main"},
            {"com.example.tv", "com.example.tv.Main\n"}};
        for (String[] names : odd) {
            run = Run.all();
            run.tv.front = new Front(names[0], names[1], true);
            Check.equal("[1 ok package= activity= interactive=1]", run.run("1 foreground\n").toString());
            Check.equal("- foreground package= activity= interactive=1", Lines.foreground(run.tv.front));
        }
        run = Run.all();
        run.tv.front = null;
        Check.equal("[1 error code=failed]", run.run("1 foreground\n").toString());
    }

    /** Nothing of a watch is reported before its answer, and nothing is pushed without one. */
    static void testWatchIsAnsweredBeforeAnythingIsReported() {
        Run run = Run.all();
        run.tv.capture = run.capture;
        Check.equal("[1 ok count=0, 2 ok, 3 ok, 4 ok]",
                run.run("1 apps\n2 watch media=1 foreground=1\n3 watch media=0 foreground=1\n"
                        + "4 watch media=0 foreground=0\n").toString());
        Check.equal("[apps after 0 lines, mediaWatch true after 1 lines, mediaReport after 2 lines, "
                + "mediaWatch false after 2 lines, mediaWatch false after 3 lines]", run.tv.asked.toString());
    }

    /** The whole of it with the events thread: the answer, then the current state, then nothing more. */
    static void testWatchWritesTheCurrentForegroundAfterItsAnswer() throws Exception {
        final Run run = Run.all();
        run.events.attach(new Events.Source() {
            @Override
            public MediaState media(int id) {
                return null;
            }

            @Override
            public Front front() {
                return run.tv.front;
            }
        });
        Thread thread = new Thread(run.events, "events");
        thread.setDaemon(true);
        thread.start();
        new Server(run.out, run.caps, run.tv, run.events, run.watchdog, run.exit)
                .answer(Request.parse("1 watch media=0 foreground=1"));
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return run.capture.count() >= 2;
            }
        }, "the foreground line");
        Check.equal("[1 ok, - foreground package=com.example.home activity=com.example.home.Main interactive=1]",
                run.capture.lines().toString());
        run.events.stop();
        thread.join(5000);
    }

    static void testAWriteThatFailsEndsTheHelper() {
        Run run = Run.all();
        run.capture.fail();
        Check.equal("[]", run.run("1 ping\n2 ping\n").toString());
        Check.equal(Exit.DONE, run.exit.code());
        Check.equal(null, run.exit.reason());
    }

    /** Android's system process is gone: the helper ends, where another failure fails its request only. */
    static void testARequestThatFailsBecauseTheSystemIsGoneEndsTheHelper() {
        Run run = Run.all();
        run.tv.fails = new IllegalStateException("another failure");
        Check.equal("[1 error code=failed, 2 error code=failed]", run.run("1 apps\n2 foreground\n").toString());
        Check.equal(Exit.DONE, run.exit.code());

        for (String request : new String[] {"apps", "inputs", "foreground", "image package=a kind=icon",
            "watch media=1 foreground=0", "artwork id=1 hash=0123456789abcdef"}) {
            run = Run.all();
            run.tv.fails = new RuntimeException(new android.os.DeadSystemException());
            run.run("1 " + request + "\n");
            Check.equal(Exit.SYSTEM_GONE, run.exit.code(), request);
            Check.that(run.exit.reason().startsWith("the system process of Android is gone: "), run.exit.reason());
        }
    }

    /** A helper that only waits for changes learns it with the client's sign of life. */
    static void testAPingAsksWhetherTheSystemIsThere() {
        Run run = Run.all();
        Check.equal("[1 ok]", run.run("1 ping\n").toString());
        Check.equal(Exit.DONE, run.exit.code());

        // Another failure of the question is none of the ping.
        run = Run.all();
        run.tv.fails = new SecurityException("refused");
        Check.equal("[1 ok]", run.run("1 ping\n").toString());
        Check.equal(Exit.DONE, run.exit.code());

        run = Run.all();
        run.tv.fails = new RuntimeException(new android.os.DeadObjectException());
        run.run("1 ping\n");
        Check.equal(Exit.SYSTEM_GONE, run.exit.code());
    }

    /** Standard output is a PrintStream, which keeps a failure instead of throwing it. */
    static void testAPrintStreamThatFailedEndsTheHelper() {
        Check.Capture capture = new Check.Capture();
        Check.FakeExit exit = new Check.FakeExit();
        Output out = new Output(new PrintStream(capture, false), exit);
        out.line("1 ok");
        Check.that(!exit.called(), "exit after a line that was written");
        capture.fail();
        try {
            out.line("2 ok");
            throw new AssertionError("written");
        } catch (Stopped expected) {
            // As it should be.
        }
        Check.equal(Exit.DONE, exit.code());
        Check.equal("[1 ok]", capture.lines().toString());
    }

    static void testEveryLineOfTheClientIsHeardByTheWatchdog() throws Exception {
        final Run run = Run.all();
        Thread thread = new Thread(run.watchdog, "watchdog");
        thread.setDaemon(true);
        thread.start();
        // 80 s without a line, then a line the helper answers with an error, then 80 s more.
        run.clock.advanceMillis(80000);
        Server server = new Server(run.out, run.caps, run.tv, run.events, run.watchdog, run.exit);
        server.run(new ByteArrayInputStream("1 nothing\n".getBytes(StandardCharsets.US_ASCII)) {
            @Override
            public synchronized int read(byte[] buffer, int offset, int length) {
                int count = super.read(buffer, offset, length);
                if (count < 0) {
                    // The end of the input is no line: the time goes on from the last one.
                    run.clock.advanceMillis(80000);
                    run.watchdog.wake();
                }
                return count;
            }
        });
        Check.equal("[1 error code=unknown]", run.capture.lines().toString());
        run.watchdog.stop();
        thread.join(5000);
        Check.equal(1, calls(run.exit));
    }

    private static int calls(Check.FakeExit exit) {
        return exit.called() ? 1 : 0;
    }
}

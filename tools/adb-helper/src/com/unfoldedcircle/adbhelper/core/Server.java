// The request loop: one thread reads standard input and answers the requests in their order (design D8, D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;

/** Reads the lines of the client and answers each request. */
public final class Server {
    /** The most apps in one answer. */
    public static final int MAX_APPS = 512;
    /** The most inputs in one answer. */
    public static final int MAX_INPUTS = 64;

    private final Output out;
    private final Caps caps;
    private final Device device;
    private final Events events;
    private final Watchdog watchdog;
    private final Exit exit;
    private final Gone gone;

    public Server(Output out, Caps caps, Device device, Events events, Watchdog watchdog, Exit exit) {
        this.out = out;
        this.caps = caps;
        this.device = device;
        this.events = events;
        this.watchdog = watchdog;
        this.exit = exit;
        this.gone = new Gone(exit);
    }

    /**
     * Runs until standard input ends, the client says {@code bye}, or a line cannot be answered. Ends the
     * process through {@link Exit}.
     */
    public void run(InputStream in) {
        LineReader reader = new LineReader(in);
        try {
            while (true) {
                String line;
                try {
                    line = reader.next();
                } catch (IOException e) {
                    line = null;
                }
                if (line == null) {
                    exit.exit(Exit.DONE, null);
                    return;
                }
                watchdog.heard();
                if (!answer(Request.parse(line))) {
                    exit.exit(Exit.DONE, null);
                    return;
                }
            }
        } catch (Garbled e) {
            exit.exit(Exit.ERROR, e.getMessage());
        } catch (Stopped e) {
            // The output failed and the process was told to end.
        }
    }

    /** Answers one request. Returns false after {@code bye}. */
    boolean answer(Request request) {
        long n = request.number;
        if (request.bad) {
            out.line(Lines.error(n, Failure.BAD_REQUEST));
            return true;
        }
        try {
            switch (request.kind) {
                case "ping":
                    alive();
                    out.line(Lines.ok(n));
                    return true;
                case "bye":
                    out.line(Lines.ok(n));
                    return false;
                case "apps":
                    apps(n);
                    return true;
                case "image":
                    image(request);
                    return true;
                case "inputs":
                    inputs(n);
                    return true;
                case "foreground":
                    foreground(n);
                    return true;
                case "watch":
                    watch(request);
                    return true;
                case "artwork":
                    artwork(request);
                    return true;
                default:
                    throw new Failure(Failure.UNKNOWN);
            }
        } catch (Failure failure) {
            out.line(Lines.error(n, failure.code));
        } catch (Stopped stopped) {
            throw stopped;
        } catch (Throwable error) {
            // Whatever Android threw: this request failed, the helper goes on. Unless Android's
            // system process is gone: then every further request would fail too.
            gone.check(error);
            out.line(Lines.error(n, Failure.FAILED));
        }
        return true;
    }

    /**
     * With the client's sign of life, the helper asks for Android's: a helper that only waits for changes
     * makes no call that would tell it that Android's system process is gone.
     */
    private void alive() {
        try {
            device.alive();
        } catch (Stopped stopped) {
            throw stopped;
        } catch (Throwable error) {
            // Any other error says nothing: the ping is the client's question, and is answered.
            gone.check(error);
        }
    }

    private void need(String capability) throws Failure {
        if (!caps.has(capability)) {
            throw new Failure(Failure.UNSUPPORTED);
        }
    }

    private void apps(long n) throws Exception {
        need(Caps.APPS);
        List<String> lines = new ArrayList<String>();
        for (App app : device.apps()) {
            if (lines.size() == MAX_APPS) {
                break;
            }
            // An app whose package or activity the client would not take is left out.
            if (app != null && Text.name(app.packageName) && Text.name(app.activity)) {
                lines.add(Lines.app(n, app));
            }
        }
        list(n, lines);
    }

    private void inputs(long n) throws Exception {
        need(Caps.INPUTS);
        List<String> lines = new ArrayList<String>();
        for (Input input : device.inputs()) {
            if (lines.size() == MAX_INPUTS) {
                break;
            }
            if (input != null && Text.identifier(input.id)) {
                lines.add(Lines.input(n, input));
            }
        }
        list(n, lines);
    }

    private void list(long n, List<String> lines) {
        for (String line : lines) {
            out.line(line);
        }
        out.line(Lines.ok(n, lines.size()));
    }

    private void image(Request request) throws Exception {
        need(Caps.IMAGES);
        String packageName = request.name("package");
        String activity = request.optional("activity") == null ? null : request.name("activity");
        String kind = request.word("kind", Lines.BANNER, Lines.ICON);
        Picture picture = device.image(packageName, activity, kind.equals(Lines.BANNER));
        if (picture == null) {
            throw new Failure(Failure.NOT_FOUND);
        }
        picture(request.number, kind, picture);
    }

    private void artwork(Request request) throws Exception {
        need(Caps.ARTWORK);
        int session = (int) request.number("id", Integer.MAX_VALUE);
        String hash = request.hash("hash");
        Picture picture = device.artwork(session, hash);
        if (picture == null) {
            throw new Failure(Failure.GONE);
        }
        picture(request.number, Lines.ARTWORK, picture);
    }

    private void picture(long n, String kind, Picture picture) throws Failure {
        if (picture.bytes.length == 0) {
            throw new Failure(Failure.FAILED);
        }
        if (picture.bytes.length > Pictures.MAX_BYTES) {
            throw new Failure(Failure.TOO_LARGE);
        }
        out.line(Lines.image(n, kind, picture));
        for (int offset = 0; offset < picture.bytes.length; offset += Lines.DATA_BYTES) {
            int length = Math.min(Lines.DATA_BYTES, picture.bytes.length - offset);
            out.line(Lines.data(n, picture.bytes, offset, length));
        }
        out.line(Lines.ok(n));
    }

    private void foreground(long n) throws Exception {
        need(Caps.FOREGROUND);
        Front front = device.front();
        if (front == null) {
            throw new Failure(Failure.FAILED);
        }
        out.line(Lines.ok(n, front));
    }

    private void watch(Request request) throws Exception {
        boolean media = request.flag("media");
        boolean front = request.flag("foreground");
        if (media) {
            need(Caps.MEDIA);
        }
        if (front) {
            need(Caps.FOREGROUND);
        }
        if (caps.has(Caps.MEDIA)) {
            device.mediaWatch(media);
        }
        if (!front) {
            // Before the answer: no line of what is no longer watched follows it.
            events.watchFront(false);
        }
        // The answer first: no event of this request is written before it.
        out.line(Lines.ok(request.number));
        if (front) {
            events.watchFront(true);
        }
        if (media) {
            device.mediaReport();
        }
    }
}

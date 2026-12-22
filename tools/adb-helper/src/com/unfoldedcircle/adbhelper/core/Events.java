// The thread that writes what the helper says by itself (design D12, D13).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.HashMap;
import java.util.Map;

/**
 * Writes the {@code media}, {@code media-gone} and {@code foreground} lines. The callbacks of Android
 * only mark a session as changed and never wait; this thread reads the newest state when it writes. While
 * the client does not read, the thread waits in its write and what is pending stays one line per session
 * and one for the foreground.
 */
public final class Events implements Runnable {
    /** The time between two checks of the app in front, in nanoseconds. */
    public static final long FRONT_INTERVAL = 1000L * 1000 * 1000;

    /** Where the thread reads the TV's state. */
    public interface Source {
        /** The state of a session now, or {@code null} when it is gone. */
        MediaState media(int id);

        /** The app in front now. */
        Front front() throws Exception;
    }

    private final Output out;
    private final Clock clock;
    private final Gone gone;
    private final Object lock = new Object();
    /**
     * Held while a line is decided and written. The end of a watch takes it too, so it waits for a line
     * that is being written and no line follows it: the answer to that request is the last word. Taken
     * before {@link #lock}, and never while the state of the TV is read.
     */
    private final Object gate = new Object();
    private final Coalescer media = new Coalescer();
    /** The last line of each session without its clock, to leave out a line that tells nothing new. */
    private final Map<Integer, String> told = new HashMap<Integer, String>();
    private Source source;
    /** Counts the ends of a watch of media: a line of a session read before the last one is not written. */
    private int mediaWatch;
    private boolean watchFront;
    /** A check is due without waiting for its time. */
    private boolean frontNow;
    /** The next line is written also when it tells what the last one did. */
    private boolean frontAgain;
    private long frontDue;
    private Front front;
    private boolean stopped;

    public Events(Output out, Clock clock) {
        this.out = out;
        this.clock = clock;
        this.gone = new Gone(out.exit());
    }

    /** Sets where the state is read. Before the thread starts. */
    public void attach(Source source) {
        synchronized (lock) {
            this.source = source;
        }
    }

    /** A session is new or changed. Never waits for the client. */
    public void mediaChanged(int id) {
        synchronized (lock) {
            media.changed(id);
            lock.notifyAll();
        }
    }

    /** A session is no longer active. */
    public void mediaGone(int id) {
        synchronized (lock) {
            media.ended(id);
            lock.notifyAll();
        }
    }

    /** Every session is written again, also one whose state is what the client has. */
    public void mediaAgain() {
        synchronized (lock) {
            told.clear();
            media.all();
            lock.notifyAll();
        }
    }

    /**
     * The client stopped watching media: nothing more is written for a session, also not a line whose
     * state was read already. Waits for a line that is being written.
     */
    public void mediaOff() {
        synchronized (gate) {
            synchronized (lock) {
                told.clear();
                media.clear();
                mediaWatch++;
            }
        }
    }

    /**
     * Starts or stops the check of the app in front. Starting writes the current one. Stopping waits for
     * a line that is being written; none is written after it.
     */
    public void watchFront(boolean on) {
        if (on) {
            front(true);
            return;
        }
        synchronized (gate) {
            front(false);
        }
    }

    private void front(boolean on) {
        synchronized (lock) {
            watchFront = on;
            frontNow = on;
            frontAgain = on;
            lock.notifyAll();
        }
    }

    /** Ends the thread. */
    public void stop() {
        synchronized (lock) {
            stopped = true;
            lock.notifyAll();
        }
    }

    /** Wakes the thread to look at the clock again. For a test that sets the clock. */
    public void wake() {
        synchronized (lock) {
            lock.notifyAll();
        }
    }

    /** The number of sessions with something kept for them. */
    public int pending() {
        synchronized (lock) {
            return media.size();
        }
    }

    @Override
    public void run() {
        try {
            while (round()) {
                // Until stopped.
            }
        } catch (InterruptedException | Stopped e) {
            // The helper is ending.
        }
    }

    private boolean round() throws InterruptedException {
        Coalescer.Work work;
        boolean checkFront;
        Source from;
        int watch;
        synchronized (lock) {
            while (true) {
                if (stopped) {
                    return false;
                }
                long now = clock.nanos();
                checkFront = watchFront && (frontNow || now - frontDue >= 0);
                work = media.take(now);
                if (checkFront) {
                    frontNow = false;
                    frontDue = now + FRONT_INTERVAL;
                }
                if (checkFront || !work.isEmpty()) {
                    break;
                }
                long wait = media.delay(now);
                if (watchFront) {
                    wait = Math.min(wait, frontDue - now);
                }
                if (wait == Long.MAX_VALUE) {
                    lock.wait();
                } else {
                    lock.wait(Math.max(1, (wait + 999999) / 1000000));
                }
            }
            from = source;
            watch = mediaWatch;
        }
        for (Integer id : work.gone) {
            synchronized (gate) {
                boolean write;
                synchronized (lock) {
                    write = watch == mediaWatch;
                    told.remove(id);
                }
                if (write) {
                    out.line(Lines.mediaGone(id));
                }
            }
        }
        for (Integer id : work.changed) {
            write(from, id, watch);
        }
        if (checkFront) {
            check(from);
        }
        return true;
    }

    private void write(Source from, int id, int watch) {
        MediaState state = null;
        try {
            state = from.media(id);
        } catch (RuntimeException | LinkageError | OutOfMemoryError e) {
            // A session that cannot be read has no line.
            gone.check(e);
        }
        String same = state == null ? null : Lines.media(state, false);
        synchronized (gate) {
            boolean write;
            synchronized (lock) {
                write = watch == mediaWatch && same != null && !same.equals(told.get(id));
            }
            if (write) {
                out.line(Lines.media(state, true));
            }
            synchronized (lock) {
                if (media.wrote(id, write, clock.nanos()) && write) {
                    told.put(id, same);
                }
            }
        }
    }

    private void check(Source from) {
        Front now = null;
        try {
            now = from.front();
        } catch (Exception | LinkageError e) {
            // No line this time; the next check asks again. Not when Android's system process is
            // gone: the next check would fail as well, for good.
            gone.check(e);
        }
        synchronized (gate) {
            boolean write;
            synchronized (lock) {
                write = watchFront && now != null && (frontAgain || !now.equals(front));
                if (write) {
                    // Decided here: a request to watch that arrives during the write asks for a line of
                    // its own.
                    front = now;
                    frontAgain = false;
                }
            }
            if (write) {
                out.line(Lines.foreground(now));
            }
        }
    }
}

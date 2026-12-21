// Ends a helper whose client is gone without the ADB daemon noticing (design D8).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/**
 * The helper exits when it has read no line from its client for 90 s. A thread of its own, so the limit
 * holds also while every other thread waits in a write nobody reads.
 */
public final class Watchdog implements Runnable {
    /** The longest time without a line from the client, in nanoseconds. */
    public static final long LIMIT = 90L * 1000 * 1000 * 1000;

    private final Clock clock;
    private final Exit exit;
    private final Object lock = new Object();
    private long heard;
    private boolean stopped;

    public Watchdog(Clock clock, Exit exit) {
        this.clock = clock;
        this.exit = exit;
        this.heard = clock.nanos();
    }

    /** A line of the client was read. */
    public void heard() {
        synchronized (lock) {
            heard = clock.nanos();
        }
    }

    /** Wakes the thread to look at the clock again. For a test that sets the clock. */
    public void wake() {
        synchronized (lock) {
            lock.notifyAll();
        }
    }

    /** Ends the thread without ending the helper. */
    public void stop() {
        synchronized (lock) {
            stopped = true;
            lock.notifyAll();
        }
    }

    @Override
    public void run() {
        try {
            synchronized (lock) {
                while (true) {
                    if (stopped) {
                        return;
                    }
                    long left = heard + LIMIT - clock.nanos();
                    if (left <= 0) {
                        break;
                    }
                    lock.wait(Math.max(1, (left + 999999) / 1000000));
                }
            }
        } catch (InterruptedException e) {
            return;
        }
        exit.exit(Exit.DONE, null);
    }
}

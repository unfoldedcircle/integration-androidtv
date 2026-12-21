// What the tests of the helper share: checks and stand-ins for the process, the clock and the output.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/** Checks and stand-ins. */
public final class Check {
    private Check() {
    }

    public static void that(boolean condition, String what) {
        if (!condition) {
            throw new AssertionError(what);
        }
    }

    public static void equal(Object expected, Object actual) {
        equal(expected, actual, "");
    }

    public static void equal(Object expected, Object actual, String what) {
        if (expected == null ? actual != null : !expected.equals(actual)) {
            throw new AssertionError(what + "\n  expected: " + expected + "\n  actual:   " + actual);
        }
    }

    /** Waits up to five seconds for a condition another thread makes true. */
    public static void soon(Condition condition, String what) throws InterruptedException {
        long end = System.nanoTime() + 5L * 1000 * 1000 * 1000;
        while (!condition.holds()) {
            if (System.nanoTime() > end) {
                throw new AssertionError("not within 5 s: " + what);
            }
            Thread.sleep(2);
        }
    }

    /** Something another thread makes true. */
    public interface Condition {
        boolean holds();
    }

    /** Records how the process would have ended. */
    public static final class FakeExit implements Exit {
        private int code = -1;
        private String reason;
        private int calls;

        @Override
        public synchronized void exit(int code, String reason) {
            if (calls++ == 0) {
                this.code = code;
                this.reason = reason;
            }
        }

        public synchronized boolean called() {
            return calls > 0;
        }

        public synchronized int code() {
            return code;
        }

        public synchronized String reason() {
            return reason;
        }
    }

    /** A clock a test sets. */
    public static final class ManualClock implements Clock {
        private long nanos;

        @Override
        public synchronized long nanos() {
            return nanos;
        }

        public synchronized void advanceMillis(long millis) {
            nanos += millis * 1000 * 1000;
        }
    }

    /** The clock of the machine. */
    public static final class RealClock implements Clock {
        @Override
        public long nanos() {
            return System.nanoTime();
        }
    }

    /** Keeps the lines written, and can stop taking them as a client that does not read. */
    public static final class Capture extends OutputStream {
        private final ByteArrayOutputStream pending = new ByteArrayOutputStream();
        private final List<String> lines = new ArrayList<String>();
        private final List<Long> times = new ArrayList<Long>();
        private boolean closed;
        private boolean broken;
        private int waiting;

        @Override
        public void write(int b) throws IOException {
            write(new byte[] {(byte) b}, 0, 1);
        }

        @Override
        public synchronized void write(byte[] bytes, int offset, int length) throws IOException {
            waiting++;
            try {
                while (closed) {
                    wait();
                }
            } catch (InterruptedException e) {
                throw new IOException(e);
            } finally {
                waiting--;
            }
            if (broken) {
                throw new IOException("nobody reads");
            }
            for (int i = offset; i < offset + length; i++) {
                if (bytes[i] == '\n') {
                    lines.add(new String(pending.toByteArray(), StandardCharsets.US_ASCII));
                    times.add(System.nanoTime());
                    pending.reset();
                } else {
                    pending.write(bytes[i]);
                }
            }
        }

        /** The client stops or starts reading. */
        public synchronized void block(boolean on) {
            closed = on;
            notifyAll();
        }

        /** Every write fails from now on. */
        public synchronized void fail() {
            broken = true;
        }

        /** Whether a writer waits for the client. */
        public synchronized boolean blocked() {
            return waiting > 0;
        }

        public synchronized List<String> lines() {
            return new ArrayList<String>(lines);
        }

        public synchronized int count() {
            return lines.size();
        }

        /** When a line was written, in nanoseconds of the machine. */
        public synchronized long time(int index) {
            return times.get(index);
        }

        /** Whether text without a line end was written. */
        public synchronized boolean partial() {
            return pending.size() > 0;
        }
    }
}

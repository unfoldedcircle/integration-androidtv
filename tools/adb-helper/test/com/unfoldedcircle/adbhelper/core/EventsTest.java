// Tests of the thread that writes what the helper says by itself (design D12, D13).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.HashMap;
import java.util.List;
import java.util.Map;

final class EventsTest {
    private EventsTest() {
    }

    /** The TV's state as a test sets it. */
    private static final class Tv implements Events.Source {
        private final Map<Integer, Long> positions = new HashMap<Integer, Long>();
        private Front front = new Front("com.example.home", "com.example.home.Main", true);
        private boolean frontFails;
        private RuntimeException frontError = new IllegalStateException("refused");
        private int frontCalls;
        private boolean hold;
        private boolean held;

        /** Makes the next read of the TV's state wait until it is let go. */
        synchronized void hold(boolean on) {
            hold = on;
            notifyAll();
        }

        /** Whether a read of the TV's state waits. */
        synchronized boolean held() {
            return held;
        }

        private void waitWhileHeld() {
            while (hold) {
                held = true;
                try {
                    wait();
                } catch (InterruptedException e) {
                    throw new IllegalStateException(e);
                }
            }
            held = false;
        }

        synchronized void position(int id, long position) {
            positions.put(id, position);
        }

        synchronized void remove(int id) {
            positions.remove(id);
        }

        synchronized void front(Front front) {
            this.front = front;
        }

        synchronized void frontFails(RuntimeException error) {
            frontError = error;
            frontFails = true;
        }

        synchronized void frontFails(boolean fails) {
            frontFails = fails;
        }

        synchronized int frontCalls() {
            return frontCalls;
        }

        @Override
        public synchronized MediaState media(int id) {
            waitWhileHeld();
            Long position = positions.get(id);
            if (position == null) {
                return null;
            }
            MediaState state = new MediaState();
            state.id = id;
            state.packageName = "com.example";
            state.state = 3;
            state.position = position.longValue();
            state.now = position.longValue() + 5;
            return state;
        }

        @Override
        public synchronized Front front() {
            waitWhileHeld();
            frontCalls++;
            if (frontFails) {
                throw frontError;
            }
            return front;
        }
    }

    private static final class Run {
        final Check.Capture capture = new Check.Capture();
        final Check.FakeExit exit = new Check.FakeExit();
        final Tv tv = new Tv();
        final Events events;
        final Thread thread;

        Run(Clock clock) {
            events = new Events(new Output(capture, exit), clock);
            events.attach(tv);
            thread = new Thread(events, "events");
            thread.setDaemon(true);
            thread.start();
        }

        void lines(final int count) throws InterruptedException {
            Check.soon(new Check.Condition() {
                @Override
                public boolean holds() {
                    return capture.count() >= count;
                }
            }, count + " lines, have " + capture.lines());
        }

        void end() throws InterruptedException {
            events.stop();
            thread.join(5000);
            Check.that(!thread.isAlive(), "the thread did not end");
        }
    }

    private static String media(int id, long position) {
        return "- media id=" + id + " rank=0 package=com.example state=3 position=" + position + " updated=0 now="
                + (position + 5) + " speed=0";
    }

    /** Task 3.4: a writer that blocks keeps one pending line per session, the newest. */
    static void testAWriterThatBlocksKeepsOnePendingLinePerSession() throws Exception {
        final Run run = new Run(new Check.RealClock());
        run.capture.block(true);
        run.tv.position(1, 0);
        run.events.mediaChanged(1);
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return run.capture.blocked();
            }
        }, "the thread waits in its write");
        // The client does not read: 1000 changes of two sessions.
        for (int i = 1; i <= 1000; i++) {
            run.tv.position(1, i);
            run.events.mediaChanged(1);
            run.tv.position(2, i);
            run.events.mediaChanged(2);
        }
        Check.equal(2, run.events.pending());
        Check.equal(0, run.capture.count());
        run.capture.block(false);
        run.lines(3);
        Thread.sleep(400);
        List<String> lines = run.capture.lines();
        // The line that was being written, then one line per session with its newest state.
        Check.equal("[" + media(1, 0) + ", " + media(2, 1000) + ", " + media(1, 1000) + "]", lines.toString());
        long apart = run.capture.time(2) - run.capture.time(0);
        Check.that(apart >= 240L * 1000 * 1000, "two lines of a session " + apart / 1000000 + " ms apart");
        run.end();
    }

    static void testAStateTheClientHasIsNotWrittenAgain() throws Exception {
        Check.ManualClock clock = new Check.ManualClock();
        Run run = new Run(clock);
        run.tv.position(1, 10);
        run.events.mediaChanged(1);
        run.lines(1);
        clock.advanceMillis(1000);
        run.events.mediaChanged(1);
        run.tv.position(2, 20);
        run.events.mediaChanged(2);
        run.lines(2);
        Check.equal("[" + media(1, 10) + ", " + media(2, 20) + "]", run.capture.lines().toString());
        // On request it is written again.
        clock.advanceMillis(1000);
        run.events.mediaAgain();
        run.lines(4);
        Check.equal(media(1, 10), run.capture.lines().get(2));
        run.end();
    }

    static void testASessionThatEndedIsToldAsGoneOnlyWhenItWasTold() throws Exception {
        Check.ManualClock clock = new Check.ManualClock();
        Run run = new Run(clock);
        run.tv.position(1, 10);
        run.events.mediaChanged(1);
        run.lines(1);
        // Session 2 comes and goes while the client does not read.
        run.capture.block(true);
        run.tv.remove(1);
        run.events.mediaGone(1);
        run.events.mediaChanged(2);
        run.events.mediaGone(2);
        run.tv.position(3, 30);
        run.events.mediaChanged(3);
        run.capture.block(false);
        run.lines(3);
        Check.equal("[" + media(1, 10) + ", - media-gone id=1, " + media(3, 30) + "]",
                run.capture.lines().toString());
        // A session that is marked as changed but cannot be read has no line.
        run.events.mediaChanged(4);
        run.tv.position(5, 50);
        run.events.mediaChanged(5);
        run.lines(4);
        Check.equal(media(5, 50), run.capture.lines().get(3));
        Check.equal(2, run.events.pending());
        run.events.mediaOff();
        Check.equal(0, run.events.pending());
        run.end();
    }

    /** The answer to the end of a watch is the last word: a state that was read before it is not written. */
    static void testNoLineFollowsTheEndOfAWatch() throws Exception {
        final Run run = new Run(new Check.RealClock());
        Check.Condition held = new Check.Condition() {
            @Override
            public boolean holds() {
                return run.tv.held();
            }
        };
        run.tv.position(1, 10);
        run.tv.hold(true);
        run.events.mediaChanged(1);
        Check.soon(held, "the state of the session is being read");
        run.events.mediaOff();
        run.tv.hold(false);
        Thread.sleep(200);
        Check.equal("[]", run.capture.lines().toString());
        // The same for the app in front.
        run.tv.hold(true);
        run.events.watchFront(true);
        Check.soon(held, "the app in front is being read");
        run.events.watchFront(false);
        run.tv.hold(false);
        Thread.sleep(200);
        Check.equal("[]", run.capture.lines().toString());
        // A watch after it writes again.
        run.events.watchFront(true);
        run.tv.position(2, 20);
        run.events.mediaChanged(2);
        run.lines(2);
        run.end();
    }

    static void testTheForegroundIsWrittenAtOnceAndThenOnlyWhenItChanges() throws Exception {
        Check.ManualClock clock = new Check.ManualClock();
        final Run run = new Run(clock);
        // Nothing is written before it is watched.
        Thread.sleep(50);
        Check.equal(0, run.tv.frontCalls());
        run.events.watchFront(true);
        run.lines(1);
        Check.equal("- foreground package=com.example.home activity=com.example.home.Main interactive=1",
                run.capture.lines().get(0));
        // A second later it is asked again; the same answer is no line.
        check(run, clock, 2);
        Check.equal(1, run.capture.count());
        // Not asked again before a second passed.
        clock.advanceMillis(999);
        run.events.wake();
        Thread.sleep(50);
        Check.equal(2, run.tv.frontCalls());
        run.tv.front(new Front("com.example.video", "com.example.video.Main", true));
        clock.advanceMillis(1);
        run.events.wake();
        run.lines(2);
        run.tv.front(new Front("com.example.video", "com.example.video.Main", false));
        check(run, clock, 4);
        run.lines(3);
        Check.equal("- foreground package=com.example.video activity=com.example.video.Main interactive=0",
                run.capture.lines().get(2));
        // Asking to watch again writes the current value again.
        run.events.watchFront(true);
        run.lines(4);
        Check.equal(run.capture.lines().get(2), run.capture.lines().get(3));
        // Not watched: not asked.
        run.events.watchFront(false);
        int calls = run.tv.frontCalls();
        clock.advanceMillis(5000);
        run.events.wake();
        Thread.sleep(50);
        Check.equal(calls, run.tv.frontCalls());
        Check.equal(4, run.capture.count());
        run.end();
    }

    static void testAForegroundThatCannotBeReadIsAskedAgainASecondLater() throws Exception {
        Check.ManualClock clock = new Check.ManualClock();
        final Run run = new Run(clock);
        run.tv.frontFails(true);
        run.events.watchFront(true);
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return run.tv.frontCalls() >= 1;
            }
        }, "the first check of the foreground");
        Thread.sleep(100);
        // No line, and no asking in a loop.
        Check.equal(1, run.tv.frontCalls());
        Check.equal(0, run.capture.count());
        run.tv.frontFails(false);
        clock.advanceMillis(1000);
        run.events.wake();
        run.lines(1);
        run.end();
    }

    /** A check that fails because Android's system process is gone is not asked again: the helper ends. */
    static void testAForegroundThatCannotBeReadBecauseTheSystemIsGoneEndsTheHelper() throws Exception {
        final Run run = new Run(new Check.ManualClock());
        run.tv.frontFails(new RuntimeException(new android.os.DeadSystemException()));
        run.events.watchFront(true);
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return run.exit.called();
            }
        }, "the exit");
        Check.equal(Exit.SYSTEM_GONE, run.exit.code());
        Check.equal(0, run.capture.count());
        run.end();
    }

    static void testAWriteThatFailsEndsTheHelper() throws Exception {
        final Run run = new Run(new Check.ManualClock());
        run.capture.fail();
        run.tv.position(1, 10);
        run.events.mediaChanged(1);
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return run.exit.called();
            }
        }, "the exit");
        Check.equal(Exit.DONE, run.exit.code());
        Check.equal(null, run.exit.reason());
        run.thread.join(5000);
        Check.that(!run.thread.isAlive(), "the thread goes on after the exit");
    }

    /** Waits until the foreground was asked for {@code calls} times, one second of the clock later. */
    private static void check(final Run run, Check.ManualClock clock, final int calls) throws InterruptedException {
        if (run.tv.frontCalls() < calls) {
            clock.advanceMillis(1000);
            run.events.wake();
        }
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return run.tv.frontCalls() >= calls;
            }
        }, calls + " checks of the foreground");
    }
}

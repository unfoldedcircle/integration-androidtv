// Tests of the exit after 90 s without a line from the client (design D8).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

final class WatchdogTest {
    private WatchdogTest() {
    }

    static void testTheHelperExitsAfter90SecondsWithoutALine() throws Exception {
        Check.ManualClock clock = new Check.ManualClock();
        final Check.FakeExit exit = new Check.FakeExit();
        Watchdog watchdog = new Watchdog(clock, exit);
        Thread thread = new Thread(watchdog, "watchdog");
        thread.setDaemon(true);
        thread.start();
        clock.advanceMillis(89999);
        watchdog.wake();
        Thread.sleep(50);
        Check.that(!exit.called(), "exit before 90 s");
        // A line of the client starts the time again.
        watchdog.heard();
        clock.advanceMillis(89999);
        watchdog.wake();
        Thread.sleep(50);
        Check.that(!exit.called(), "exit 90 s after the start, with a line in between");
        clock.advanceMillis(1);
        watchdog.wake();
        Check.soon(new Check.Condition() {
            @Override
            public boolean holds() {
                return exit.called();
            }
        }, "the exit");
        Check.equal(Exit.DONE, exit.code());
        Check.equal(null, exit.reason());
        thread.join(5000);
        Check.that(!thread.isAlive(), "the thread goes on");
    }

    static void testAStoppedWatchdogEndsNothing() throws Exception {
        Check.ManualClock clock = new Check.ManualClock();
        Check.FakeExit exit = new Check.FakeExit();
        Watchdog watchdog = new Watchdog(clock, exit);
        Thread thread = new Thread(watchdog, "watchdog");
        thread.start();
        watchdog.stop();
        thread.join(5000);
        Check.that(!thread.isAlive() && !exit.called(), "stopped");
    }
}

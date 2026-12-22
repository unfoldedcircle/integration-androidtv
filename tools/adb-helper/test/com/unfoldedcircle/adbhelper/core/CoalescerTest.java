// Tests of which media session has a line to write, and when (design D12).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

final class CoalescerTest {
    private static final long MS = 1000L * 1000;

    private CoalescerTest() {
    }

    static void testANewSessionIsDueAtOnce() {
        Coalescer coalescer = new Coalescer();
        Check.equal(Long.MAX_VALUE, coalescer.delay(0));
        coalescer.changed(1);
        Check.equal(0L, coalescer.delay(0));
        Coalescer.Work work = coalescer.take(0);
        Check.equal("[1] []", work.changed + " " + work.gone);
        // While its line is written it is not taken again.
        coalescer.changed(1);
        Check.that(coalescer.take(0).isEmpty(), "taken twice");
        Check.equal(Long.MAX_VALUE, coalescer.delay(0));
    }

    static void testASessionGetsAtMostOneLineIn250Milliseconds() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(1);
        coalescer.take(0);
        coalescer.wrote(1, true, 0);
        coalescer.changed(1);
        Check.that(coalescer.take(249 * MS).isEmpty(), "due after 249 ms");
        Check.equal(MS, coalescer.delay(249 * MS));
        Check.equal("[1]", coalescer.take(250 * MS).changed.toString());
    }

    /** The scenario "An app that sets its state very often": 50 changes a second give at most 4 lines. */
    static void testFiftyChangesASecondGiveAtMostFourLinesASecond() {
        Coalescer coalescer = new Coalescer();
        int[] lines = new int[10];
        for (long now = 0; now < 10000 * MS; now += 20 * MS) {
            coalescer.changed(7);
            Coalescer.Work work = coalescer.take(now);
            if (!work.changed.isEmpty()) {
                coalescer.wrote(7, true, now);
                lines[(int) (now / (1000 * MS))]++;
            }
        }
        // A change every 20 ms meets the 250 ms every 260 ms.
        for (int second = 0; second < lines.length; second++) {
            Check.that(lines[second] == 3 || lines[second] == 4, lines[second] + " lines in second " + second);
        }
    }

    /** An app that sets the same state again and again: its state is read 4 times a second, not 50 times. */
    static void testAReadThatTellsNothingNewCountsForThe250Milliseconds() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(7);
        coalescer.take(0);
        coalescer.wrote(7, true, 0);
        int reads = 0;
        for (long now = 1000 * MS; now < 2000 * MS; now += 20 * MS) {
            coalescer.changed(7);
            if (!coalescer.take(now).changed.isEmpty()) {
                // The state is what the client has: no line.
                Check.that(coalescer.wrote(7, false, now), "forgotten");
                reads++;
            }
        }
        Check.equal(4, reads);
        // A session that could not be read and changes on is not read more often either.
        coalescer = new Coalescer();
        reads = 0;
        for (long now = 0; now < 1000 * MS; now += 20 * MS) {
            coalescer.changed(8);
            if (!coalescer.take(now).changed.isEmpty()) {
                coalescer.changed(8);
                coalescer.wrote(8, false, now);
                reads++;
            }
        }
        Check.equal(4, reads);
    }

    static void testManyChangesKeepOnePendingLinePerSession() {
        Coalescer coalescer = new Coalescer();
        for (int i = 0; i < 1000; i++) {
            coalescer.changed(1 + i % 8);
        }
        Check.equal(8, coalescer.size());
        Check.equal("[1, 2, 3, 4, 5, 6, 7, 8]", coalescer.take(0).changed.toString());
    }

    static void testASessionThatEndedIsToldAsGoneWhenTheClientKnowsIt() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(1);
        coalescer.take(0);
        coalescer.wrote(1, true, 0);
        coalescer.changed(1);
        coalescer.ended(1);
        Check.equal(0L, coalescer.delay(1));
        Coalescer.Work work = coalescer.take(1);
        Check.equal("[] [1]", work.changed + " " + work.gone);
        Check.equal(0, coalescer.size());
        // A change after the end is of no session.
        coalescer.ended(1);
        Check.that(coalescer.take(2).isEmpty(), "gone twice");
    }

    static void testASessionTheClientNeverHeardOfEndsWithoutALine() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(1);
        coalescer.ended(1);
        Check.equal(0, coalescer.size());
        Check.that(coalescer.take(0).isEmpty(), "a line for a session nobody heard of");
    }

    static void testASessionThatEndsWhileItsFirstLineIsWrittenIsToldAsGoneAfterIt() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(1);
        coalescer.take(0);
        coalescer.ended(1);
        Check.that(coalescer.take(0).isEmpty(), "gone before its line");
        coalescer.wrote(1, true, 0);
        Check.equal("[1]", coalescer.take(0).gone.toString());
        Check.equal(0, coalescer.size());
    }

    static void testASessionThatEndsBeforeItsFirstLineCouldBeReadHasNoLineAtAll() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(1);
        coalescer.take(0);
        coalescer.ended(1);
        coalescer.wrote(1, false, 0);
        Check.that(coalescer.take(0).isEmpty(), "gone without a line before");
        Check.equal(0, coalescer.size());
    }

    static void testChurnWhileNothingIsWrittenStaysBounded() {
        Coalescer coalescer = new Coalescer();
        for (int id = 1; id <= 8; id++) {
            coalescer.changed(id);
        }
        for (Integer id : coalescer.take(0).changed) {
            coalescer.wrote(id, true, 0);
        }
        // The client stops reading; sessions come and go.
        for (int id = 1; id <= 8; id++) {
            coalescer.ended(id);
        }
        for (int id = 9; id < 10000; id++) {
            coalescer.changed(id);
            if (id >= 17) {
                coalescer.ended(id - 8);
            }
        }
        Check.equal(16, coalescer.size());
        Coalescer.Work work = coalescer.take(1);
        Check.equal(8, work.gone.size());
        Check.equal(8, work.changed.size());
    }

    static void testAllSessionsAreWrittenAgainOnRequest() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(1);
        coalescer.changed(2);
        for (Integer id : coalescer.take(0).changed) {
            coalescer.wrote(id, true, 0);
        }
        coalescer.all();
        Check.equal("[1, 2]", coalescer.take(250 * MS).changed.toString());
        coalescer.clear();
        Check.equal(0, coalescer.size());
    }

    static void testASessionThatCannotBeReadAndWasNeverToldIsForgotten() {
        Coalescer coalescer = new Coalescer();
        coalescer.changed(1);
        coalescer.take(0);
        Check.that(!coalescer.wrote(1, false, 0), "kept");
        Check.equal(0, coalescer.size());
        Check.that(!coalescer.wrote(2, true, 0), "a session that is not kept");
    }
}

// Tests of how the helper tells that Android's system process is gone (design D8, D16).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import android.os.DeadObjectException;
import android.os.DeadSystemException;
import android.os.RemoteException;

final class GoneTest {
    private GoneTest() {
    }

    static void testADeadObjectAndADeadSystemSayThatTheSystemIsGone() {
        Check.that(Gone.is(new DeadObjectException()), "a dead object");
        Check.that(Gone.is(new DeadSystemException()), "a dead system");
        // As a manager of Android throws it.
        Check.that(Gone.is(new RuntimeException(new DeadSystemException())), "the cause of a runtime exception");
        Check.that(Gone.is(new IllegalStateException("x", new RuntimeException(new DeadObjectException("y")))),
                "the cause of a cause");
    }

    static void testNoOtherErrorSaysIt() {
        Check.that(!Gone.is(null), "none");
        Check.that(!Gone.is(new RemoteException("another failure of a call")), "a remote exception");
        Check.that(!Gone.is(new SecurityException("refused")), "a refusal");
        Check.that(!Gone.is(new RuntimeException(new RemoteException())), "the cause of a runtime exception");
        Check.that(!Gone.is(new OutOfMemoryError()), "an error");
        // An error that names the class in its text only.
        Check.that(!Gone.is(new IllegalStateException("android.os.DeadObjectException")), "a text");
    }

    static void testOnlyTheFirstCausesAreLookedAt() {
        Throwable error = new DeadSystemException();
        for (int i = 0; i < 7; i++) {
            error = new RuntimeException(error);
        }
        Check.that(Gone.is(error), "the eighth of a chain");
        Check.that(!Gone.is(new RuntimeException(error)), "the ninth of a chain");
    }

    static void testTheHelperEndsWithItsOwnCodeAndOneLine() {
        Check.FakeExit exit = new Check.FakeExit();
        Gone gone = new Gone(exit);
        gone.check(new IllegalStateException("refused"));
        Check.that(!exit.called(), "an exit for another error");
        gone.check(new RuntimeException(new DeadSystemException()));
        Check.equal(69, Exit.SYSTEM_GONE);
        Check.equal(Exit.SYSTEM_GONE, exit.code());
        Check.equal("the system process of Android is gone: java.lang.RuntimeException: "
                + "android.os.DeadSystemException; caused by android.os.DeadSystemException", exit.reason());
    }
}

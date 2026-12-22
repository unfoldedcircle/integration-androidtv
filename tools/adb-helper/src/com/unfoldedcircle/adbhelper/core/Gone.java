// The end of Android's system process, which ends the helper too (design D8, D16).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/**
 * Ends the helper when a call into Android fails because Android's system process is gone.
 *
 * <p>When that process ends and starts again, every manager the helper holds talks to a process that is
 * no more: its calls fail for good and its callbacks never come again, while the helper's own process
 * and its ADB connection live on. A helper that went on would answer every request as failed and report
 * nothing. So it exits with {@link Exit#SYSTEM_GONE}, and its owner starts a new one.
 *
 * <p>Android tells it with a {@code android.os.DeadObjectException}, of which
 * {@code android.os.DeadSystemException} is one, most often as the cause of a
 * {@code RuntimeException}. The classes are told by their names: this package is compiled without
 * Android.
 */
public final class Gone {
    private static final String DEAD = "android.os.DeadObjectException";
    /** How many causes of an error are looked at. */
    private static final int DEPTH = 8;

    private final Exit exit;

    public Gone(Exit exit) {
        this.exit = exit;
    }

    /** Whether an error, or one of the errors it was caused by, is Android's "dead object". */
    public static boolean is(Throwable error) {
        Throwable cause = error;
        for (int depth = 0; cause != null && depth < DEPTH; depth++) {
            for (Class<?> type = cause.getClass(); type != null; type = type.getSuperclass()) {
                if (DEAD.equals(type.getName())) {
                    return true;
                }
            }
            cause = cause.getCause();
        }
        return false;
    }

    /**
     * Called with whatever a call into Android threw, before it is handled as the failure of that call:
     * ends the helper if the error says that the system process is gone.
     */
    public void check(Throwable error) {
        if (is(error)) {
            exit.exit(Exit.SYSTEM_GONE, "the system process of Android is gone: " + Text.describe(error));
        }
    }
}

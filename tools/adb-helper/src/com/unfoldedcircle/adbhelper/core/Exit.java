// How the helper's process ends (design D8).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** Ends the process. A test records the call instead. */
public interface Exit {
    /** Its connection ended, the client said {@code bye}, or it heard nothing for 90 s. */
    int DONE = 0;
    /**
     * Android's system process is gone ({@link Gone}): what the helper holds of Android is dead. A new
     * helper works again once Android has started again.
     */
    int SYSTEM_GONE = 69;
    /** An error the helper cannot handle. */
    int ERROR = 70;
    /** No context as the shell user. */
    int NO_CONTEXT = 71;

    /**
     * @param code the exit code
     * @param reason one line for standard error, or {@code null} for an end that is no error
     */
    void exit(int code, String reason);
}

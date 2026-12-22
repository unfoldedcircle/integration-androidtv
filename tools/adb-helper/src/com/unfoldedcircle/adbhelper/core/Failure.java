// A request the helper answers with an error code (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** Ends one request with {@code <n> error code=<word>}; the helper goes on. */
public final class Failure extends Exception {
    public static final String UNKNOWN = "unknown";
    public static final String BAD_REQUEST = "bad-request";
    public static final String UNSUPPORTED = "unsupported";
    public static final String NOT_FOUND = "not-found";
    public static final String TOO_LARGE = "too-large";
    public static final String GONE = "gone";
    public static final String FAILED = "failed";

    private static final long serialVersionUID = 1L;

    public final String code;

    public Failure(String code) {
        super(code);
        this.code = code;
    }
}

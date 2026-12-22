// Thrown through a thread of the helper once the process was told to end.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** Unwinds a thread after {@link Exit#exit}; on a TV the process is gone before it is thrown. */
public final class Stopped extends RuntimeException {
    private static final long serialVersionUID = 1L;

    public Stopped() {
        super("the helper is ending");
    }
}

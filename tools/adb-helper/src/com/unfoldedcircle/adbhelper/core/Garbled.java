// A line of the client that belongs to no request, which ends the helper (design D8).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** The input is not the protocol: the helper writes one line of error text and exits with code 70. */
public final class Garbled extends Exception {
    private static final long serialVersionUID = 1L;

    public Garbled(String message) {
        super(message);
    }
}

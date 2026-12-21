// The time the helper measures its limits with.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** A clock that only goes forward, in nanoseconds. A test sets it. */
public interface Clock {
    long nanos();
}

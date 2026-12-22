// A stub of android.media.tv.TvInputInfo to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.tv;

import android.content.Context;

/** SDK, API 21. */
public final class TvInputInfo {
    private TvInputInfo() {
        throw new RuntimeException("stub");
    }

    public String getId() {
        throw new RuntimeException("stub");
    }

    public int getType() {
        throw new RuntimeException("stub");
    }

    public String getParentId() {
        throw new RuntimeException("stub");
    }

    public boolean isPassthroughInput() {
        throw new RuntimeException("stub");
    }

    public CharSequence loadLabel(Context context) {
        throw new RuntimeException("stub");
    }

    /** SDK, API 24. */
    public CharSequence loadCustomLabel(Context context) {
        throw new RuntimeException("stub");
    }

    /** SDK, API 24. */
    public boolean isHidden(Context context) {
        throw new RuntimeException("stub");
    }
}

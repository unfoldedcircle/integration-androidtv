// A pretend android.media.tv.TvInputInfo for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.tv;

import android.content.Context;
import android.fake.World;

public final class TvInputInfo {
    private final String id;
    private final int type;
    private final String parent;
    private final boolean passthrough;
    private final String label;
    private final String custom;
    private final boolean hidden;

    /** For a test. */
    public TvInputInfo(String id, int type, String parent, boolean passthrough, String label, String custom,
            boolean hidden) {
        this.id = id;
        this.type = type;
        this.parent = parent;
        this.passthrough = passthrough;
        this.label = label;
        this.custom = custom;
        this.hidden = hidden;
    }

    public String getId() {
        return id;
    }

    public int getType() {
        return type;
    }

    public String getParentId() {
        return parent;
    }

    public boolean isPassthroughInput() {
        return passthrough;
    }

    public CharSequence loadLabel(Context context) {
        return label;
    }

    private void setting(Context context) {
        World.call("a secure setting read as " + context.getPackageName());
        if (World.userLabelsRefused) {
            throw new SecurityException("Unable to find app for caller");
        }
    }

    public CharSequence loadCustomLabel(Context context) {
        setting(context);
        return custom;
    }

    public boolean isHidden(Context context) {
        setting(context);
        return hidden;
    }
}

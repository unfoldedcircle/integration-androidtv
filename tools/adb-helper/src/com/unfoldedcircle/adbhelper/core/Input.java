// An input of the TV, as the helper lists it.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** One TV input. {@code type} and {@code state} are Android's numbers. */
public final class Input {
    public final String id;
    public final int type;
    public final int state;
    public final String label;
    /** The label the user gave it; {@code null} when there is none or the TV does not tell. */
    public final String custom;
    /** The input this one belongs to; {@code null} for an input of its own. */
    public final String parent;
    public final boolean passthrough;
    /** Whether the user hid it; {@code null} when the TV does not tell. */
    public final Boolean hidden;

    public Input(String id, int type, int state, String label, String custom, String parent, boolean passthrough,
            Boolean hidden) {
        this.id = id;
        this.type = type;
        this.state = state;
        this.label = label;
        this.custom = custom;
        this.parent = parent;
        this.passthrough = passthrough;
        this.hidden = hidden;
    }
}

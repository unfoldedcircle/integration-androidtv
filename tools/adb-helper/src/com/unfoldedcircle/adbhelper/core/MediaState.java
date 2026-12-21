// The whole state of one media session, as one media line tells it (design D12).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** What a {@code media} line holds. The texts are as the app set them; the line cuts them. */
public final class MediaState {
    public int id;
    public int rank;
    public boolean button;
    public String packageName = "";
    /** Android's number of the playback state; 0 for a session without a state. */
    public int state;
    /** Milliseconds, as the app set it; -1 for a session without a state. */
    public long position = -1;
    /** The TV's clock when the app set the position. */
    public long updated;
    /** The TV's clock when this state was read. */
    public long now;
    public float speed;
    /** Milliseconds; 0 or less when the app gives none. */
    public long duration;
    public String title;
    public String artist;
    public String album;
    public String subtitle;
    /** The hash of the artwork the helper keeps for this session; {@code null} without artwork. */
    public String artHash;
    public int artSize;
    /** An internet address the app gave for its artwork. */
    public String artUri;
}

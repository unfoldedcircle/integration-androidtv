// Which media sessions have a line to write, and when (design D12).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Keeps one pending line per session: the fact that it changed, not its state, so the line that is
 * written tells the newest state. A session gets at most one line in 250 ms, and its state is read at
 * most that often too: also a read that tells nothing new counts, so an app that sets the same state or
 * the same artwork again and again does not keep the helper reading and encoding. A session that ended
 * gets a {@code media-gone} line when the client was told of it, and nothing otherwise.
 *
 * <p>Not safe for threads by itself; {@link Events} holds its lock around every call.
 */
public final class Coalescer {
    /** The shortest time between two lines of one session, in nanoseconds. */
    public static final long INTERVAL = 250L * 1000 * 1000;

    private static final class Entry {
        boolean changed;
        boolean ended;
        /** A line of it was taken and is being written. */
        boolean writing;
        /** The client was told of the session. */
        boolean told;
        /** The state of the session was read for a line before, at {@link #read}. */
        boolean wasRead;
        long read;

        Entry() {
        }
    }

    /** What is to be written now. */
    public static final class Work {
        /** Sessions to tell as gone, first. */
        public final List<Integer> gone = new ArrayList<Integer>();
        /** Sessions whose state is to be read and written, in the order of their numbers. */
        public final List<Integer> changed = new ArrayList<Integer>();

        public boolean isEmpty() {
            return gone.isEmpty() && changed.isEmpty();
        }
    }

    private final Map<Integer, Entry> entries = new HashMap<Integer, Entry>();

    /** A session is new or its state changed. */
    public void changed(int id) {
        Entry entry = entries.get(id);
        if (entry == null) {
            entry = new Entry();
            entries.put(id, entry);
        }
        if (!entry.ended) {
            entry.changed = true;
        }
    }

    /** A session is no longer active. */
    public void ended(int id) {
        Entry entry = entries.get(id);
        if (entry == null) {
            return;
        }
        entry.changed = false;
        if (entry.told || entry.writing) {
            entry.ended = true;
        } else {
            // The client never heard of it.
            entries.remove(id);
        }
    }

    /** Takes what is due at this time. Every session in {@code changed} is answered with {@link #wrote}. */
    public Work take(long now) {
        Work work = new Work();
        List<Integer> ids = new ArrayList<Integer>(entries.keySet());
        Collections.sort(ids);
        for (Integer id : ids) {
            Entry entry = entries.get(id);
            if (entry.writing) {
                continue;
            }
            if (entry.ended) {
                entries.remove(id);
                if (entry.told) {
                    work.gone.add(id);
                }
            } else if (entry.changed && due(entry, now)) {
                entry.changed = false;
                entry.writing = true;
                work.changed.add(id);
            }
        }
        return work;
    }

    /**
     * The line of a taken session is done.
     *
     * @param written whether a line was written; none is for a session that is gone or whose state is
     *                what the client already has
     * @param now     the time, from which the 250 ms to the next read of this session count
     * @return whether the session is still kept
     */
    public boolean wrote(int id, boolean written, long now) {
        Entry entry = entries.get(id);
        if (entry == null) {
            return false;
        }
        entry.writing = false;
        entry.wasRead = true;
        entry.read = now;
        if (written) {
            entry.told = true;
        } else if (!entry.told && !entry.changed && !entry.ended) {
            // Nothing could be read of it and the client never heard of it.
            entries.remove(id);
            return false;
        }
        return true;
    }

    /** Nanoseconds until something is due; 0 when it is now, {@link Long#MAX_VALUE} when nothing waits. */
    public long delay(long now) {
        long wait = Long.MAX_VALUE;
        for (Entry entry : entries.values()) {
            if (entry.writing) {
                continue;
            }
            if (entry.ended) {
                return 0;
            }
            if (entry.changed) {
                wait = Math.min(wait, due(entry, now) ? 0 : entry.read + INTERVAL - now);
            }
        }
        return wait;
    }

    /** Every session that is not ended is to be written again. */
    public void all() {
        for (Entry entry : entries.values()) {
            if (!entry.ended) {
                entry.changed = true;
            }
        }
    }

    /** Forgets every session without a line: the client stopped watching. */
    public void clear() {
        entries.clear();
    }

    /** The number of sessions kept. */
    public int size() {
        return entries.size();
    }

    private static boolean due(Entry entry, long now) {
        return !entry.wasRead || now - entry.read >= INTERVAL;
    }
}

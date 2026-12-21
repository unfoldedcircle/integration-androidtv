// One line of the helper being written: words separated by one space (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** Builds a line: the request number or {@code -}, the kind, then {@code key=value} words. */
public final class Line {
    /** The most bytes of a line with its end. */
    public static final int MAX = 16 * 1024;

    private final StringBuilder text = new StringBuilder(96);

    private Line(String first, String kind) {
        text.append(first).append(' ').append(kind);
    }

    /** A line that belongs to the request with this number. */
    public static Line answer(long request, String kind) {
        return new Line(Long.toString(request), kind);
    }

    /** A line the helper writes by itself. */
    public static Line event(String kind) {
        return new Line("-", kind);
    }

    /** Adds a key with a text, encoded. */
    public Line text(String key, String value) {
        text.append(' ').append(key).append('=').append(Text.encode(value));
        return this;
    }

    /** Adds a key with a number. */
    public Line number(String key, long value) {
        text.append(' ').append(key).append('=').append(value);
        return this;
    }

    /** Adds a key with {@code 0} or {@code 1}. */
    public Line flag(String key, boolean value) {
        text.append(' ').append(key).append('=').append(value ? '1' : '0');
        return this;
    }

    /** Adds a word as it is: the Base64 text of a {@code data} line. */
    public Line word(String word) {
        text.append(' ').append(word);
        return this;
    }

    /** The line without its end. */
    @Override
    public String toString() {
        return text.toString();
    }
}

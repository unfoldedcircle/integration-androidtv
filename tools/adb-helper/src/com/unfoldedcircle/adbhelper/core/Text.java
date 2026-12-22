// The encoding of a value in a line of the helper, and the bounds of a text (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.lang.reflect.InvocationTargetException;
import java.nio.charset.StandardCharsets;

/**
 * Values of a line: text in UTF-8 with every byte other than letters, digits and
 * {@code - . _ ~ / : ,} written as {@code %XX}.
 */
public final class Text {
    /** The most characters (Unicode scalar values) of a text from the TV. */
    public static final int MAX_TEXT = 200;
    /** The most bytes of an identifier (package, activity, input). */
    public static final int MAX_IDENTIFIER = 255;
    /** The most bytes of an internet address once it is encoded. */
    public static final int MAX_ADDRESS = 2048;
    /** The most characters of the one line of error text. */
    public static final int MAX_ERROR = 300;

    private static final char[] UPPER = "0123456789ABCDEF".toCharArray();
    private static final char[] LOWER = "0123456789abcdef".toCharArray();

    private Text() {
    }

    /** Whether a byte is written as it is. */
    static boolean plain(int b) {
        return (b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z') || (b >= '0' && b <= '9')
                || b == '-' || b == '.' || b == '_' || b == '~' || b == '/' || b == ':' || b == ',';
    }

    /** Encodes a text as the value of a key. A surrogate without its pair becomes U+FFFD. */
    public static String encode(String value) {
        StringBuilder out = new StringBuilder(value.length() + 16);
        int i = 0;
        while (i < value.length()) {
            int point = value.codePointAt(i);
            i += Character.charCount(point);
            if (point >= 0xD800 && point <= 0xDFFF) {
                point = 0xFFFD;
            }
            if (point < 0x80) {
                if (plain(point)) {
                    out.append((char) point);
                } else {
                    escape(out, point);
                }
            } else if (point < 0x800) {
                escape(out, 0xC0 | (point >> 6));
                escape(out, 0x80 | (point & 0x3F));
            } else if (point < 0x10000) {
                escape(out, 0xE0 | (point >> 12));
                escape(out, 0x80 | ((point >> 6) & 0x3F));
                escape(out, 0x80 | (point & 0x3F));
            } else {
                escape(out, 0xF0 | (point >> 18));
                escape(out, 0x80 | ((point >> 12) & 0x3F));
                escape(out, 0x80 | ((point >> 6) & 0x3F));
                escape(out, 0x80 | (point & 0x3F));
            }
        }
        return out.toString();
    }

    private static void escape(StringBuilder out, int b) {
        out.append('%').append(UPPER[(b >> 4) & 0xF]).append(UPPER[b & 0xF]);
    }

    /**
     * Decodes the value of a key. Both cases of the hexadecimal digits are read.
     *
     * @return the text, or {@code null} for a value that is not encoded as a value is
     */
    public static String decode(String raw) {
        byte[] bytes = new byte[raw.length()];
        int count = 0;
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            if (c == '%') {
                if (i + 2 >= raw.length()) {
                    return null;
                }
                int high = digit(raw.charAt(i + 1));
                int low = digit(raw.charAt(i + 2));
                if (high < 0 || low < 0) {
                    return null;
                }
                bytes[count++] = (byte) ((high << 4) | low);
                i += 2;
            } else if (c < 0x80 && plain(c)) {
                bytes[count++] = (byte) c;
            } else {
                return null;
            }
        }
        return new String(bytes, 0, count, StandardCharsets.UTF_8);
    }

    private static int digit(char c) {
        if (c >= '0' && c <= '9') {
            return c - '0';
        }
        if (c >= 'A' && c <= 'F') {
            return c - 'A' + 10;
        }
        if (c >= 'a' && c <= 'f') {
            return c - 'a' + 10;
        }
        return -1;
    }

    /** Cuts a text to its first {@code max} characters, never inside a surrogate pair. */
    public static String cut(String text, int max) {
        if (text.codePointCount(0, text.length()) <= max) {
            return text;
        }
        return text.substring(0, text.offsetByCodePoints(0, max));
    }

    /** The number of bytes of a text in UTF-8. */
    public static int bytes(String text) {
        int count = 0;
        int i = 0;
        while (i < text.length()) {
            int point = text.codePointAt(i);
            i += Character.charCount(point);
            count += point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
        }
        return count;
    }

    /**
     * Whether a text is an identifier the helper reports (an input, the package of a session): not empty,
     * at most 255 bytes, and without a control character. It is the client's rule: what the client would
     * not take is not written.
     */
    public static boolean identifier(String text) {
        return text != null && !text.isEmpty() && text.length() <= MAX_IDENTIFIER && bytes(text) <= MAX_IDENTIFIER
                && !holds(text, false);
    }

    /**
     * Whether a text is a name the helper reports (a package, the class of an activity): an identifier
     * without white space and without a {@code /}. It is the client's rule for an activity.
     */
    public static boolean name(String text) {
        return identifier(text) && !holds(text, true);
    }

    /**
     * Whether a text holds a control character (Unicode's category Cc), or, for a name, white space
     * (Unicode's property White_Space) or a {@code /}. Written out: Java's own tests for characters draw
     * both lines elsewhere than the client does.
     */
    private static boolean holds(String text, boolean name) {
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c <= 0x1F || (c >= 0x7F && c <= 0x9F)) {
                return true;
            }
            if (name && (c == ' ' || c == '/' || c == 0xA0 || c == 0x1680 || (c >= 0x2000 && c <= 0x200A)
                    || c == 0x2028 || c == 0x2029 || c == 0x202F || c == 0x205F || c == 0x3000)) {
                return true;
            }
        }
        return false;
    }

    /**
     * Whether a text is an internet address the helper passes on: {@code http:} or {@code https:}, at
     * most 2048 bytes once encoded, and without a control character.
     */
    public static boolean address(String text) {
        if (text == null || text.length() > MAX_ADDRESS || holds(text, false)) {
            return false;
        }
        boolean web = text.regionMatches(true, 0, "http://", 0, 7) || text.regionMatches(true, 0, "https://", 0, 8);
        return web && encode(text).length() <= MAX_ADDRESS;
    }

    /** The first {@code count} bytes as lower-case hexadecimal digits. */
    public static String hex(byte[] bytes, int count) {
        StringBuilder out = new StringBuilder(count * 2);
        for (int i = 0; i < count; i++) {
            out.append(LOWER[(bytes[i] >> 4) & 0xF]).append(LOWER[bytes[i] & 0xF]);
        }
        return out.toString();
    }

    /**
     * A playback speed as a decimal number without an exponent: at most three digits after the point, no
     * zeros at its end, within -1000 to 1000. A value that is not a number is 0.
     */
    public static String speed(float speed) {
        if (Float.isNaN(speed) || Float.isInfinite(speed)) {
            return "0";
        }
        double bounded = Math.max(-1000.0, Math.min(1000.0, speed));
        long thousandths = Math.round(bounded * 1000.0);
        if (thousandths == 0) {
            return "0";
        }
        StringBuilder out = new StringBuilder();
        if (thousandths < 0) {
            out.append('-');
            thousandths = -thousandths;
        }
        out.append(thousandths / 1000);
        long rest = thousandths % 1000;
        if (rest != 0) {
            String digits = Long.toString(1000 + rest).substring(1);
            int end = digits.length();
            while (digits.charAt(end - 1) == '0') {
                end--;
            }
            out.append('.').append(digits, 0, end);
        }
        return out.toString();
    }

    /**
     * One line of text for an error: the class of the exception and its message, and the same for what
     * caused it. Bytes that are not printable ASCII become {@code ?}.
     */
    public static String describe(Throwable error) {
        StringBuilder out = new StringBuilder();
        Throwable current = error;
        for (int depth = 0; current != null && depth < 4; depth++) {
            Throwable cause = current.getCause();
            if (current instanceof InvocationTargetException && cause != null) {
                // The call by reflection only wraps what the called method threw.
                current = cause;
                continue;
            }
            if (out.length() > 0) {
                out.append("; caused by ");
            }
            out.append(current.getClass().getName());
            if (current.getMessage() != null) {
                out.append(": ").append(current.getMessage());
            }
            current = cause;
        }
        return line(out.toString());
    }

    /** Makes a text one line of printable ASCII of at most 300 characters. */
    public static String line(String text) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < text.length() && out.length() < MAX_ERROR; i++) {
            char c = text.charAt(i);
            out.append(c >= 0x20 && c <= 0x7E ? c : c == '\n' || c == '\r' || c == '\t' ? ' ' : '?');
        }
        return out.toString();
    }
}

// A line of the client read into a request (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.HashMap;
import java.util.Map;

/**
 * A request: its number, its kind and its {@code key=value} words. A key the helper does not know is
 * never read, so a later client can add one.
 */
public final class Request {
    /** The largest request number. */
    public static final long MAX_NUMBER = 4294967295L;

    public final long number;
    /** The kind; empty when the line has none that can be read. */
    public final String kind;
    /** The line has a number, and something after it that is not as the protocol says. */
    public final boolean bad;
    private final Map<String, String> fields;

    private Request(long number, String kind, Map<String, String> fields, boolean bad) {
        this.number = number;
        this.kind = kind;
        this.fields = fields;
        this.bad = bad;
    }

    /**
     * Reads a line without its end.
     *
     * @throws Garbled when the line starts with no request number: it cannot be answered
     */
    public static Request parse(String line) throws Garbled {
        String[] words = line.split(" ", -1);
        long number = decimal(words[0], MAX_NUMBER);
        if (number < 1) {
            throw new Garbled("a line of the client does not start with a request number");
        }
        Map<String, String> fields = new HashMap<String, String>();
        if (words.length < 2 || !kind(words[1])) {
            return new Request(number, "", fields, true);
        }
        boolean bad = false;
        for (int i = 2; i < words.length; i++) {
            int equals = words[i].indexOf('=');
            if (equals < 1 || !key(words[i], equals) || fields.containsKey(words[i].substring(0, equals))) {
                bad = true;
                break;
            }
            fields.put(words[i].substring(0, equals), words[i].substring(equals + 1));
        }
        return new Request(number, words[1], fields, bad);
    }

    /** A decimal number from 0 to {@code max} without a sign or a leading zero; -1 for anything else. */
    static long decimal(String word, long max) {
        if (word.isEmpty() || word.length() > 10 || (word.length() > 1 && word.charAt(0) == '0')) {
            return -1;
        }
        long value = 0;
        for (int i = 0; i < word.length(); i++) {
            char c = word.charAt(i);
            if (c < '0' || c > '9') {
                return -1;
            }
            value = value * 10 + (c - '0');
        }
        return value <= max ? value : -1;
    }

    private static boolean kind(String word) {
        if (word.isEmpty() || word.charAt(0) < 'a' || word.charAt(0) > 'z') {
            return false;
        }
        for (int i = 1; i < word.length(); i++) {
            char c = word.charAt(i);
            if (!((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-')) {
                return false;
            }
        }
        return true;
    }

    private static boolean key(String word, int end) {
        for (int i = 0; i < end; i++) {
            char c = word.charAt(i);
            if (!((c >= 'a' && c <= 'z') || (i > 0 && ((c >= '0' && c <= '9') || c == '_')))) {
                return false;
            }
        }
        return true;
    }

    /** The text of a key that must be there. */
    public String text(String key) throws Failure {
        String text = optional(key);
        if (text == null) {
            throw new Failure(Failure.BAD_REQUEST);
        }
        return text;
    }

    /** The text of a key, or {@code null} when the line does not have it. */
    public String optional(String key) throws Failure {
        String raw = fields.get(key);
        if (raw == null) {
            return null;
        }
        String text = Text.decode(raw);
        if (text == null) {
            throw new Failure(Failure.BAD_REQUEST);
        }
        return text;
    }

    /** A package or the class of an activity: a text that {@link Text#name} takes. */
    public String name(String key) throws Failure {
        String text = text(key);
        if (!Text.name(text)) {
            throw new Failure(Failure.BAD_REQUEST);
        }
        return text;
    }

    /** {@code 0} or {@code 1}. */
    public boolean flag(String key) throws Failure {
        String text = text(key);
        if (text.equals("1")) {
            return true;
        }
        if (text.equals("0")) {
            return false;
        }
        throw new Failure(Failure.BAD_REQUEST);
    }

    /** One of the given words. */
    public String word(String key, String... allowed) throws Failure {
        String text = text(key);
        for (String word : allowed) {
            if (word.equals(text)) {
                return word;
            }
        }
        throw new Failure(Failure.BAD_REQUEST);
    }

    /** A decimal number from 0 to {@code max}. */
    public long number(String key, long max) throws Failure {
        long value = decimal(text(key), max);
        if (value < 0) {
            throw new Failure(Failure.BAD_REQUEST);
        }
        return value;
    }

    /** The 16 hexadecimal digits of a hash, in lower case. */
    public String hash(String key) throws Failure {
        String text = text(key);
        if (text.length() != 16) {
            throw new Failure(Failure.BAD_REQUEST);
        }
        StringBuilder out = new StringBuilder(16);
        for (int i = 0; i < 16; i++) {
            char c = Character.toLowerCase(text.charAt(i));
            if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) {
                throw new Failure(Failure.BAD_REQUEST);
            }
            out.append(c);
        }
        return out.toString();
    }
}

// Every line the helper writes, from typed values (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.Arrays;
import java.util.Base64;

/** The lines from the helper. Each method returns one line without its end. */
public final class Lines {
    /** The version of the protocol. */
    public static final int PROTOCOL = 1;
    /** The most bytes of an image in one {@code data} line: 8192 characters of Base64. */
    public static final int DATA_BYTES = 6144;

    public static final String BANNER = "banner";
    public static final String ICON = "icon";
    public static final String ARTWORK = "artwork";

    private Lines() {
    }

    public static String hello(String helper, int sdk, Caps caps) {
        return Line.event("hello").number("v", PROTOCOL).text("helper", helper).number("sdk", sdk)
                .text("caps", caps.caps()).text("nocaps", caps.nocaps()).toString();
    }

    public static String ok(long request) {
        return Line.answer(request, "ok").toString();
    }

    /** The end of a list. */
    public static String ok(long request, int count) {
        return Line.answer(request, "ok").number("count", count).toString();
    }

    /** The answer to {@code foreground}. */
    public static String ok(long request, Front front) {
        return front(Line.answer(request, "ok"), front);
    }

    public static String error(long request, String code) {
        return Line.answer(request, "error").text("code", code).toString();
    }

    public static String app(long request, App app) {
        return Line.answer(request, "app").text("package", app.packageName).text("activity", app.activity)
                .text("label", cut(app.label)).flag("banner", app.banner).toString();
    }

    public static String input(long request, Input input) {
        Line line = Line.answer(request, "input").text("id", input.id).number("type", input.type)
                .number("state", input.state).text("label", cut(input.label));
        if (input.custom != null && !input.custom.isEmpty()) {
            line.text("custom", cut(input.custom));
        }
        if (Text.identifier(input.parent)) {
            line.text("parent", input.parent);
        }
        line.flag("passthrough", input.passthrough);
        if (input.hidden != null) {
            line.flag("hidden", input.hidden.booleanValue());
        }
        return line.toString();
    }

    /** The line before the {@code data} lines of an image. */
    public static String image(long request, String kind, Picture picture) {
        return Line.answer(request, "image").text("kind", kind).text("format", picture.format)
                .number("width", picture.width).number("height", picture.height)
                .number("size", picture.bytes.length).text("hash", picture.hash()).toString();
    }

    /** One {@code data} line: {@code length} bytes from {@code offset} as Base64 with padding. */
    public static String data(long request, byte[] bytes, int offset, int length) {
        byte[] part = Arrays.copyOfRange(bytes, offset, offset + length);
        return Line.answer(request, "data").word(Base64.getEncoder().encodeToString(part)).toString();
    }

    /** The app in front or the use of the TV changed. */
    public static String foreground(Front front) {
        return front(Line.event("foreground"), front);
    }

    private static String front(Line line, Front front) {
        return line.text("package", front.packageName).text("activity", front.activity)
                .flag("interactive", front.interactive).toString();
    }

    /**
     * The state of a session.
     *
     * @param clock whether the line holds {@code now}; without it two lines are equal exactly when the
     *              state they tell is
     */
    public static String media(MediaState media, boolean clock) {
        Line line = Line.event("media").number("id", media.id).number("rank", media.rank);
        if (media.button) {
            line.flag("button", true);
        }
        line.text("package", media.packageName).number("state", media.state).number("position", media.position)
                .number("updated", media.updated);
        if (clock) {
            line.number("now", media.now);
        }
        line.text("speed", Text.speed(media.speed));
        if (media.duration > 0) {
            line.number("duration", media.duration);
        }
        optional(line, "title", media.title);
        optional(line, "artist", media.artist);
        optional(line, "album", media.album);
        optional(line, "subtitle", media.subtitle);
        // Artwork without a byte is none: the client asks for an image of 1 byte at least.
        if (media.artHash != null && media.artSize > 0) {
            line.text("art", media.artHash).number("art_size", media.artSize);
        }
        if (Text.address(media.artUri)) {
            line.text("art_uri", media.artUri);
        }
        return line.toString();
    }

    public static String mediaGone(int id) {
        return Line.event("media-gone").number("id", id).toString();
    }

    private static void optional(Line line, String key, String text) {
        if (text != null && !text.isEmpty()) {
            line.text(key, cut(text));
        }
    }

    private static String cut(String text) {
        return Text.cut(text == null ? "" : text, Text.MAX_TEXT);
    }
}

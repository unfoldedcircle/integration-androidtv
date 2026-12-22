// Tests that every line of the helper is written exactly as the shared examples say.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.IOException;
import java.util.List;

final class LinesTest {
    private LinesTest() {
    }

    /** Every line marked {@code <} of lines.txt, written from the values next to it. */
    static void testEveryExampleFromTheHelperIsWrittenFromItsValues() throws IOException {
        int written = 0;
        for (Examples example : Examples.read(Tests.examples)) {
            if (example.mark.equals("<")) {
                Check.equal(example.line, write(example), "the line of an example");
                written++;
            }
        }
        Check.that(written >= 40, "only " + written + " examples from the helper");
    }

    /** Every kind of line of design D10 has an example in each direction it is used in. */
    static void testEveryKindOfLineHasAnExample() throws IOException {
        List<Examples> examples = Examples.read(Tests.examples);
        for (String kind : new String[] {"hello", "ok", "error", "app", "input", "image", "data", "foreground",
            "media", "media-gone"}) {
            Check.that(count(examples, "<", kind) > 0, "no example from the helper of " + kind);
        }
        for (String kind : new String[] {"ping", "apps", "image", "inputs", "foreground", "watch", "artwork",
            "bye"}) {
            Check.that(count(examples, ">", kind) > 0, "no example to the helper of " + kind);
        }
        for (String code : new String[] {Failure.UNKNOWN, Failure.BAD_REQUEST, Failure.UNSUPPORTED,
            Failure.NOT_FOUND, Failure.TOO_LARGE, Failure.GONE, Failure.FAILED}) {
            boolean found = false;
            for (Examples example : examples) {
                found |= example.word("kind").equals("error") && example.word("code").equals(code);
            }
            Check.that(found, "no example of the error " + code);
        }
    }

    private static int count(List<Examples> examples, String mark, String kind) {
        int count = 0;
        for (Examples example : examples) {
            if (example.mark.equals(mark) && example.word("kind").equals(kind)) {
                count++;
            }
        }
        return count;
    }

    /** No line is over the limit: the examples hold the largest media line. */
    static void testTheLargestMediaLineStaysUnder13KiB() throws IOException {
        int largest = 0;
        for (Examples example : Examples.read(Tests.examples)) {
            Check.that(example.line.length() + 1 <= Line.MAX, "an example over the limit of a line");
            if (example.mark.equals("<") && example.word("kind").equals("media")) {
                largest = Math.max(largest, example.line.length() + 1);
            }
        }
        // Design D10: such a line stays under 13 KiB.
        Check.that(largest > 11 * 1024 && largest < 13 * 1024, "the largest media line has " + largest + " bytes");
    }

    static void testTextsAreCutTo200Characters() {
        StringBuilder text = new StringBuilder();
        StringBuilder encoded = new StringBuilder();
        for (int i = 0; i < 201; i++) {
            text.append("\ud83c\udfb5");
            if (i < 200) {
                encoded.append("%F0%9F%8E%B5");
            }
        }
        Check.equal("1 app package=p activity=a label=" + encoded + " banner=0",
                Lines.app(1, new App("p", "a", text.toString(), false)));
        Check.equal("1 input id=i type=0 state=0 label=" + encoded + " custom=" + encoded + " passthrough=0",
                Lines.input(1, new Input("i", 0, 0, text.toString(), text.toString(), null, false, null)));
        MediaState media = new MediaState();
        media.packageName = "p";
        media.title = text.toString();
        media.artist = text.toString();
        media.album = text.toString();
        media.subtitle = text.toString();
        Check.equal("- media id=0 rank=0 package=p state=0 position=-1 updated=0 now=0 speed=0 title=" + encoded
                + " artist=" + encoded + " album=" + encoded + " subtitle=" + encoded, Lines.media(media, true));
    }

    static void testWhatAnAppDoesNotGiveIsLeftOut() {
        MediaState media = new MediaState();
        media.id = 3;
        media.packageName = "com.example";
        media.title = "";
        media.artUri = "content://com.example/art/1";
        media.duration = -1;
        Check.equal("- media id=3 rank=0 package=com.example state=0 position=-1 updated=0 now=0 speed=0",
                Lines.media(media, true));
        Check.equal("- media id=3 rank=0 package=com.example state=0 position=-1 updated=0 speed=0",
                Lines.media(media, false));
        Check.equal("1 input id=i type=0 state=0 label= passthrough=1 hidden=1",
                Lines.input(1, new Input("i", 0, 0, null, "", "", true, Boolean.TRUE)));
        // Artwork without a byte, and an address with a control character.
        media.artHash = "e3b0c44298fc1c14";
        media.artSize = 0;
        media.artUri = "https://images.example.com/a\n.png";
        Check.equal("- media id=3 rank=0 package=com.example state=0 position=-1 updated=0 speed=0",
                Lines.media(media, false));
    }

    static void testAnImageIsNamedByTheStartOfItsSha256() {
        // SHA-256 of "abc" starts with ba7816bf8f01cfea.
        Picture picture = new Picture(Picture.PNG, 2, 1, new byte[] {'a', 'b', 'c'});
        Check.equal("ba7816bf8f01cfea", picture.hash());
        Check.equal("9 image kind=icon format=png width=2 height=1 size=3 hash=ba7816bf8f01cfea",
                Lines.image(9, Lines.ICON, picture));
    }

    private static String write(Examples example) {
        long n = example.has("request") ? example.number("request") : 0;
        String kind = example.word("kind");
        switch (kind) {
            case "hello":
                Caps caps = new Caps();
                for (String capability : example.list("caps")) {
                    caps.works(capability);
                }
                for (String missing : example.list("nocaps")) {
                    int colon = missing.indexOf(':');
                    caps.missing(missing.substring(0, colon), missing.substring(colon + 1));
                }
                Check.equal(Long.valueOf(Lines.PROTOCOL), example.number("v"));
                return Lines.hello(example.text("helper"), (int) example.number("sdk"), caps);
            case "ok":
                if (example.has("count")) {
                    return Lines.ok(n, (int) example.number("count"));
                }
                if (example.has("package")) {
                    return Lines.ok(n, front(example));
                }
                return Lines.ok(n);
            case "error":
                return Lines.error(n, example.word("code"));
            case "app":
                return Lines.app(n, new App(example.text("package"), example.text("activity"),
                        example.text("label"), example.flag("banner")));
            case "input":
                return Lines.input(n, new Input(example.text("id"), (int) example.number("type"),
                        (int) example.number("state"), example.text("label"), example.text("custom"),
                        example.text("parent"), example.flag("passthrough"),
                        example.has("hidden") ? Boolean.valueOf(example.flag("hidden")) : null));
            case "image":
                return Line.answer(n, "image").text("kind", example.word("image"))
                        .text("format", example.word("format")).number("width", example.number("width"))
                        .number("height", example.number("height")).number("size", example.number("size"))
                        .text("hash", example.text("hash")).toString();
            case "data":
                byte[] bytes = example.bytes("bytes");
                return Lines.data(n, bytes, 0, bytes.length);
            case "foreground":
                return Lines.foreground(front(example));
            case "media":
                return Lines.media(media(example), true);
            case "media-gone":
                return Lines.mediaGone((int) example.number("id"));
            default:
                throw new AssertionError("an example of an unknown kind: " + kind);
        }
    }

    private static Front front(Examples example) {
        return new Front(example.text("package"), example.text("activity"), example.flag("interactive"));
    }

    private static MediaState media(Examples example) {
        MediaState media = new MediaState();
        media.id = (int) example.number("id");
        media.rank = (int) example.number("rank");
        media.button = example.has("button") && example.flag("button");
        media.packageName = example.text("package");
        media.state = (int) example.number("state");
        media.position = example.number("position");
        media.updated = example.number("updated");
        media.now = example.number("now");
        media.speed = example.decimal("speed");
        media.duration = example.has("duration") ? example.number("duration") : 0;
        media.title = example.text("title");
        media.artist = example.text("artist");
        media.album = example.text("album");
        media.subtitle = example.text("subtitle");
        media.artHash = example.text("art");
        media.artSize = example.has("art_size") ? (int) example.number("art_size") : 0;
        media.artUri = example.text("art_uri");
        return media;
    }
}

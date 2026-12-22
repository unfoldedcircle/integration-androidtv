// Tests of the encoding of values and of the bounds of a text.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.IOException;
import java.lang.reflect.InvocationTargetException;

final class TextTest {
    private TextTest() {
    }

    static void testPlainBytesAreWrittenAsTheyAre() {
        String plain = "abcxyzABCXYZ0189-._~/:,";
        Check.equal(plain, Text.encode(plain));
    }

    static void testEveryOtherByteIsWrittenAsPercent() {
        Check.equal("%20", Text.encode(" "));
        Check.equal("%25", Text.encode("%"));
        Check.equal("%3D", Text.encode("="));
        Check.equal("%0A", Text.encode("\n"));
        Check.equal("%0D%09%00%7F", Text.encode("\r\t\u0000\u007f"));
        Check.equal("%2B%26%3F%23%40%24%21%2A%27%28%29%3B%5C%22", Text.encode("+&?#@$!*'();\\\""));
        Check.equal("%C3%A9", Text.encode("\u00e9"));
        Check.equal("%E6%98%A0", Text.encode("\u6620"));
        Check.equal("%F0%9F%8E%B5", Text.encode("\ud83c\udfb5"));
        Check.equal("", Text.encode(""));
    }

    static void testASurrogateWithoutItsPairBecomesTheReplacementCharacter() {
        Check.equal("a%EF%BF%BDb", Text.encode("a\ud83cb"));
        Check.equal("%EF%BF%BD", Text.encode("\udfb5"));
    }

    static void testEveryByteValueSurvivesEncodingAndDecoding() {
        for (int point = 0; point < 0x11000; point += point < 0x800 ? 1 : 0x3D) {
            if (point >= 0xD800 && point <= 0xDFFF) {
                continue;
            }
            String text = "x" + new String(Character.toChars(point)) + "y";
            String encoded = Text.encode(text);
            for (int i = 0; i < encoded.length(); i++) {
                char c = encoded.charAt(i);
                Check.that(c == '%' || Text.plain(c), "not printable in a value: " + (int) c);
            }
            Check.equal(text, Text.decode(encoded));
        }
    }

    static void testDecodingReadsBothCasesAndMoreEscapesThanNeeded() {
        Check.equal("com.example", Text.decode("com%2eexample"));
        Check.equal("com.example", Text.decode("com%2Eexample"));
        Check.equal("\u00e9", Text.decode("%c3%A9"));
        Check.equal("", Text.decode(""));
    }

    static void testDecodingRefusesWhatIsNotAValue() {
        for (String raw : new String[] {"%", "%4", "a%", "%ZZ", "%4G", "a b", "a=b", "a+b", "\u00e9", "a%2"}) {
            Check.equal(null, Text.decode(raw), raw);
        }
    }

    static void testATextIsCutToItsFirstCharacters() {
        Check.equal("abc", Text.cut("abc", 3));
        Check.equal("abc", Text.cut("abcd", 3));
        Check.equal("", Text.cut("abcd", 0));
        // A character of two code units counts once and is never cut in half.
        String notes = "\ud83c\udfb5\ud83c\udfb5\ud83c\udfb5";
        Check.equal("\ud83c\udfb5\ud83c\udfb5", Text.cut(notes, 2));
        Check.equal(notes, Text.cut(notes, 3));
        StringBuilder text = new StringBuilder();
        for (int i = 0; i < 250; i++) {
            text.append(i % 2 == 0 ? "\ud83c\udfb5" : "\u00e9");
        }
        String cut = Text.cut(text.toString(), Text.MAX_TEXT);
        Check.equal(200, cut.codePointCount(0, cut.length()));
        Check.equal(300, cut.length());
    }

    static void testAnIdentifierIsNotEmptyAndAtMost255Bytes() {
        StringBuilder long255 = new StringBuilder();
        for (int i = 0; i < 255; i++) {
            long255.append('a');
        }
        Check.that(Text.identifier("com.example"), "a package");
        Check.that(Text.identifier(long255.toString()), "255 bytes");
        Check.that(!Text.identifier(long255 + "a"), "256 bytes");
        Check.that(!Text.identifier(long255.substring(0, 254) + "\u00e9"), "254 bytes and one of two");
        Check.that(!Text.identifier(""), "empty");
        Check.that(!Text.identifier(null), "none");
        Check.equal(7, Text.bytes("a\u00e9\ud83c\udfb5"));
    }

    /** The client drops a line with a control character in an identifier: the helper writes none. */
    static void testAnIdentifierHoldsNoControlCharacter() {
        Check.that(Text.identifier("com.example/.Hdmi Service/HW4"), "an input may hold a space and a slash");
        Check.that(Text.identifier("com.example/\u00e9\u6620\ud83c\udfb5"), "characters outside ASCII");
        for (String control : new String[] {"\n", "\r", "\t", "\u0000", "\u001b", "\u007f", "\u0085", "\u009f"}) {
            Check.that(!Text.identifier("com.example" + control + "/HW4"), "a control character in the middle");
            Check.that(!Text.identifier("com.example/HW4" + control), "a control character at the end");
        }
        Check.that(Text.identifier("com.example\u00a0/HW4"), "U+00A0 is no control character");
    }

    /** The client's rule for a package and for the class of an activity. */
    static void testANameIsAnIdentifierWithoutWhiteSpaceAndWithoutASlash() {
        Check.that(Text.name("com.example.tv"), "a package");
        Check.that(Text.name("com.example.tv.Main$Leanback"), "a class");
        Check.that(Text.name("com.example.\u00e9\u6620"), "characters outside ASCII");
        Check.that(!Text.name(""), "empty");
        Check.that(!Text.name(null), "none");
        Check.that(!Text.name("com.example/Main"), "a slash");
        // Unicode's white space, as the client's language defines it.
        for (String space : new String[] {" ", "\t", "\n", "\u000b", "\u000c", "\r", "\u0085", "\u00a0", "\u1680",
            "\u2000", "\u200a", "\u2028", "\u2029", "\u202f", "\u205f", "\u3000"}) {
            Check.that(!Text.name("com.example" + space + "tv"), "white space U+" + Integer.toHexString(space.charAt(0)));
        }
        Check.that(!Text.name("com.example\u001btv"), "a control character");
        Check.that(Text.name("com.example\u200btv"), "U+200B is no white space");
        StringBuilder long256 = new StringBuilder();
        while (long256.length() < 256) {
            long256.append('a');
        }
        Check.that(!Text.name(long256.toString()), "256 bytes");
        Check.that(Text.name(long256.substring(1)), "255 bytes");
    }

    static void testOnlyAnInternetAddressOfBoundedLengthIsPassedOn() {
        Check.that(Text.address("https://images.example.com/a.jpg?x=1&y=2"), "https");
        Check.that(Text.address("HTTP://images.example.com/a.jpg"), "http in upper case");
        Check.that(!Text.address("content://com.example.provider/art/1"), "content");
        Check.that(!Text.address("file:///sdcard/a.jpg"), "file");
        Check.that(!Text.address("android.resource://com.example/1"), "resource");
        Check.that(!Text.address(""), "empty");
        Check.that(!Text.address(null), "none");
        StringBuilder address = new StringBuilder("https://images.example.com/");
        while (address.length() < 2048) {
            address.append('a');
        }
        Check.that(Text.address(address.toString()), "2048 bytes");
        Check.that(!Text.address(address + "a"), "2049 bytes");
        Check.that(!Text.address(address.substring(0, 2047) + " "), "2050 bytes once encoded");
        Check.that(Text.address("https://images.example.com/a b.jpg"), "a space");
        Check.that(!Text.address("https://images.example.com/a\n.jpg"), "a line feed");
        Check.that(!Text.address("https://images.example.com/\u001b[2J"), "an escape");
    }

    static void testASpeedIsADecimalNumberWithoutExponent() {
        Check.equal("1", Text.speed(1.0f));
        Check.equal("0", Text.speed(0.0f));
        Check.equal("0", Text.speed(-0.0f));
        Check.equal("1.5", Text.speed(1.5f));
        Check.equal("-2", Text.speed(-2.0f));
        Check.equal("0.125", Text.speed(0.125f));
        Check.equal("0.333", Text.speed(1.0f / 3));
        Check.equal("-0.05", Text.speed(-0.05f));
        Check.equal("0.001", Text.speed(0.001f));
        Check.equal("0", Text.speed(0.0004f));
        Check.equal("0", Text.speed(1.0e-20f));
        Check.equal("1000", Text.speed(3.0e30f));
        Check.equal("-1000", Text.speed(-1.0e9f));
        Check.equal("0", Text.speed(Float.NaN));
        Check.equal("0", Text.speed(Float.POSITIVE_INFINITY));
        Check.equal("-999.999", Text.speed(-999.999f));
    }

    static void testHexIsLowerCase() {
        Check.equal("00ff10ab", Text.hex(new byte[] {0, (byte) 0xFF, 0x10, (byte) 0xAB, 0x55}, 4));
    }

    static void testAnErrorIsOneLineOfPrintableAscii() {
        Throwable error = new IllegalStateException("first\nsecond \u00e9", new IOException("why"));
        Check.equal("java.lang.IllegalStateException: first second ?; caused by java.io.IOException: why",
                Text.describe(error));
        Throwable wrapped = new InvocationTargetException(new SecurityException("not allowed"));
        Check.equal("java.lang.SecurityException: not allowed", Text.describe(wrapped));
        StringBuilder message = new StringBuilder();
        for (int i = 0; i < 1000; i++) {
            message.append('x');
        }
        Check.equal(Text.MAX_ERROR, Text.describe(new RuntimeException(message.toString())).length());
    }
}

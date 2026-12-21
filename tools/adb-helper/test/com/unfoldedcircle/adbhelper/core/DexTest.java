// Checks the dex that was just built: it holds the helper's classes and no class of Android.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

final class DexTest {
    /** The size budget of design D14. */
    private static final int MAX = 256 * 1024;

    private DexTest() {
    }

    static void testTheDexHoldsOnlyTheHelpersClasses() throws IOException {
        if (Tests.dex == null) {
            return;
        }
        byte[] dex = read(Tests.dex);
        Check.that(dex.length <= MAX, "the dex has " + dex.length + " bytes");
        Check.equal("dex\n", new String(dex, 0, 4, java.nio.charset.StandardCharsets.US_ASCII));
        Check.equal(0, (int) dex[7]);
        List<String> classes = classes(dex);
        Check.that(classes.contains("Lcom/unfoldedcircle/adbhelper/Main;"), "no Main in " + classes);
        for (String name : classes) {
            Check.that(name.startsWith("Lcom/unfoldedcircle/adbhelper/"), "a class that is not the helper's: " + name);
        }
    }

    private static byte[] read(File file) throws IOException {
        byte[] bytes = new byte[(int) file.length()];
        FileInputStream in = new FileInputStream(file);
        try {
            int at = 0;
            while (at < bytes.length) {
                int count = in.read(bytes, at, bytes.length - at);
                if (count < 0) {
                    throw new IOException("the file ended early");
                }
                at += count;
            }
        } finally {
            in.close();
        }
        return bytes;
    }

    /** The descriptors of the classes a dex file defines (the class_defs of its header). */
    private static List<String> classes(byte[] dex) {
        int stringIds = word(dex, 0x3C);
        int typeIds = word(dex, 0x44);
        int count = word(dex, 0x60);
        int defs = word(dex, 0x64);
        List<String> names = new ArrayList<String>();
        for (int i = 0; i < count; i++) {
            int type = word(dex, defs + i * 32);
            int string = word(dex, typeIds + type * 4);
            int at = word(dex, stringIds + string * 4);
            // The length in UTF-16 units as ULEB128, then the text, ended by a zero byte.
            while ((dex[at] & 0x80) != 0) {
                at++;
            }
            at++;
            int end = at;
            while (dex[end] != 0) {
                end++;
            }
            names.add(new String(dex, at, end - at, java.nio.charset.StandardCharsets.UTF_8));
        }
        return names;
    }

    private static int word(byte[] bytes, int at) {
        return (bytes[at] & 0xFF) | (bytes[at + 1] & 0xFF) << 8 | (bytes[at + 2] & 0xFF) << 16
                | (bytes[at + 3] & 0xFF) << 24;
    }
}

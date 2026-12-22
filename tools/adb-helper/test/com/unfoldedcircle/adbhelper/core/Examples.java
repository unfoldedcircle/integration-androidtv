// Reads the examples of lines shared with the client (tools/adb-helper/testdata/lines.txt).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** One example: its mark, its line and its values, read as the top of the file describes. */
final class Examples {
    final String mark;
    final String line;
    /** The values by name: Long, Double, Boolean, {@link Word}, String, a list of String, or bytes. */
    final Map<String, Object> values = new LinkedHashMap<String, Object>();

    /** A fixed word of the protocol. */
    static final class Word {
        final String word;

        Word(String word) {
            this.word = word;
        }
    }

    private Examples(String mark, String line) {
        this.mark = mark;
        this.line = line;
    }

    static List<Examples> read(File file) throws IOException {
        List<Examples> examples = new ArrayList<Examples>();
        BufferedReader reader = new BufferedReader(new InputStreamReader(new FileInputStream(file),
                StandardCharsets.UTF_8));
        try {
            Examples current = null;
            String text;
            int number = 0;
            while ((text = reader.readLine()) != null) {
                number++;
                if (text.isEmpty()) {
                    current = null;
                } else if (text.startsWith("#")) {
                    Check.that(current == null, "line " + number + ": a comment inside an example");
                } else if (text.startsWith("  ")) {
                    Check.that(current != null, "line " + number + ": a value without an example");
                    int equals = text.indexOf(" = ");
                    Check.that(equals > 2, "line " + number + ": not a value");
                    String name = text.substring(2, equals);
                    Check.that(!current.values.containsKey(name), "line " + number + ": a name twice");
                    current.values.put(name, value(text.substring(equals + 3), number));
                } else {
                    int space = text.indexOf(' ');
                    String mark = space < 0 ? "" : text.substring(0, space);
                    Check.that(Arrays.asList("<", ">", "<~", ">~").contains(mark), "line " + number + ": no mark");
                    Check.that(current == null, "line " + number + ": no empty line before an example");
                    current = new Examples(mark, text.substring(space + 1));
                    examples.add(current);
                }
            }
        } finally {
            reader.close();
        }
        return examples;
    }

    private static Object value(String text, int number) {
        if (text.equals("true")) {
            return Boolean.TRUE;
        }
        if (text.equals("false")) {
            return Boolean.FALSE;
        }
        if (text.startsWith("\"")) {
            return text(text, number);
        }
        if (text.startsWith("[")) {
            Check.that(text.endsWith("]"), "line " + number + ": a list without its end");
            String inner = text.substring(1, text.length() - 1);
            return inner.isEmpty() ? new ArrayList<String>() : new ArrayList<String>(Arrays.asList(inner.split(" ")));
        }
        if (text.startsWith("hex:")) {
            byte[] bytes = new byte[(text.length() - 4) / 2];
            for (int i = 0; i < bytes.length; i++) {
                bytes[i] = (byte) Integer.parseInt(text.substring(4 + 2 * i, 6 + 2 * i), 16);
            }
            return bytes;
        }
        char first = text.charAt(0);
        if (first == '-' || (first >= '0' && first <= '9')) {
            return text.indexOf('.') >= 0 ? (Object) Double.valueOf(text) : (Object) Long.valueOf(text);
        }
        return new Word(text);
    }

    private static String text(String literal, int number) {
        Check.that(literal.length() >= 2 && literal.endsWith("\""), "line " + number + ": a text without its end");
        StringBuilder out = new StringBuilder();
        int i = 1;
        while (i < literal.length() - 1) {
            char c = literal.charAt(i++);
            if (c != '\\') {
                out.append(c);
                continue;
            }
            char escaped = literal.charAt(i++);
            switch (escaped) {
                case 'n':
                    out.append('\n');
                    break;
                case 'r':
                    out.append('\r');
                    break;
                case 't':
                    out.append('\t');
                    break;
                case 'u':
                    int end = literal.indexOf('}', i);
                    out.appendCodePoint(Integer.parseInt(literal.substring(i + 1, end), 16));
                    i = end + 1;
                    break;
                default:
                    out.append(escaped);
            }
        }
        return out.toString();
    }

    boolean has(String name) {
        return values.containsKey(name);
    }

    long number(String name) {
        return ((Long) values.get(name)).longValue();
    }

    boolean flag(String name) {
        return ((Boolean) values.get(name)).booleanValue();
    }

    String word(String name) {
        return ((Word) values.get(name)).word;
    }

    /** A text, or {@code null} when the example has no such value. */
    String text(String name) {
        return (String) values.get(name);
    }

    @SuppressWarnings("unchecked")
    List<String> list(String name) {
        return (List<String>) values.get(name);
    }

    byte[] bytes(String name) {
        return (byte[]) values.get(name);
    }

    float decimal(String name) {
        return ((Number) values.get(name)).floatValue();
    }
}

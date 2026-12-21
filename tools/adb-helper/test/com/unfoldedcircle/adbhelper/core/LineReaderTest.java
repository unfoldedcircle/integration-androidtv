// Tests of reading lines from standard input however its bytes are cut.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;

final class LineReaderTest {
    private LineReaderTest() {
    }

    /** Gives its bytes in pieces of a fixed size. */
    private static final class Pieces extends InputStream {
        private final byte[] bytes;
        private final int size;
        private int at;

        Pieces(String text, int size) {
            this.bytes = text.getBytes(StandardCharsets.ISO_8859_1);
            this.size = size;
        }

        @Override
        public int read() {
            return at < bytes.length ? bytes[at++] & 0xFF : -1;
        }

        @Override
        public int read(byte[] buffer, int offset, int length) {
            if (at == bytes.length) {
                return -1;
            }
            int count = Math.min(Math.min(size, length), bytes.length - at);
            System.arraycopy(bytes, at, buffer, offset, count);
            at += count;
            return count;
        }
    }

    static void testLinesAreTakenOnceAndWholeForAnySplit() throws Exception {
        String input = "1 ping\n2 apps\n\n3 image package=com.example kind=icon\n";
        for (int size = 1; size <= input.length(); size++) {
            LineReader reader = new LineReader(new Pieces(input, size));
            Check.equal("1 ping", reader.next());
            Check.equal("2 apps", reader.next());
            Check.equal("", reader.next());
            Check.equal("3 image package=com.example kind=icon", reader.next());
            Check.equal(null, reader.next());
            Check.equal(null, reader.next());
        }
    }

    static void testTextAfterTheLastLineEndIsDropped() throws Exception {
        LineReader reader = new LineReader(new Pieces("1 ping\n2 by", 3));
        Check.equal("1 ping", reader.next());
        Check.equal(null, reader.next());
    }

    static void testALineOfTheLimitIsReadAndOneByteMoreIsNot() throws Exception {
        StringBuilder line = new StringBuilder();
        while (line.length() < Line.MAX - 1) {
            line.append('a');
        }
        LineReader reader = new LineReader(new Pieces(line + "\n1 ping\n", 1000));
        Check.equal(line.toString(), reader.next());
        Check.equal("1 ping", reader.next());
        garbled(new LineReader(new Pieces(line + "a\n", 1000)));
        // Also without a line end at all.
        garbled(new LineReader(new Pieces(line.toString() + line, 4096)));
    }

    static void testAByteThatIsNotPrintableAsciiIsRefused() throws IOException {
        for (String text : new String[] {"1 ping\r\n", "1 pi\tng\n", "1 ping\u0000\n", "1 ping \u00e9\n",
            "1 ping\u007f\n", "\u00ff\n"}) {
            garbled(new LineReader(new Pieces(text, 64)));
        }
    }

    static void testAnInputThatFailsIsAnError() throws Exception {
        LineReader reader = new LineReader(new InputStream() {
            @Override
            public int read() throws IOException {
                throw new IOException("closed");
            }
        });
        try {
            reader.next();
            throw new AssertionError("read");
        } catch (IOException expected) {
            // As it should be.
        }
        Check.equal(null, new LineReader(new ByteArrayInputStream(new byte[0])).next());
    }

    private static void garbled(LineReader reader) throws IOException {
        try {
            reader.next();
            throw new AssertionError("read");
        } catch (Garbled expected) {
            // As it should be.
        }
    }
}

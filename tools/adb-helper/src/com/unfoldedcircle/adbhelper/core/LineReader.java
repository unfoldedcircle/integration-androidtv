// Lines from the bytes of the helper's standard input, however they are cut (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.IOException;
import java.io.InputStream;

/** Reads lines of printable ASCII of at most 16 KiB with their end. */
public final class LineReader {
    private final InputStream in;
    private final byte[] chunk = new byte[4096];
    private int chunkAt;
    private int chunkEnd;
    private final byte[] line = new byte[Line.MAX];

    public LineReader(InputStream in) {
        this.in = in;
    }

    /**
     * The next line without its end.
     *
     * @return the line, or {@code null} at the end of the input; text after the last line end is dropped
     * @throws Garbled for a line over the limit or a byte that is not printable ASCII
     */
    public String next() throws IOException, Garbled {
        int length = 0;
        while (true) {
            if (chunkAt == chunkEnd) {
                chunkEnd = in.read(chunk, 0, chunk.length);
                chunkAt = 0;
                if (chunkEnd <= 0) {
                    chunkEnd = 0;
                    return null;
                }
            }
            byte b = chunk[chunkAt++];
            if (b == '\n') {
                return new String(line, 0, length, java.nio.charset.StandardCharsets.US_ASCII);
            }
            if (b < 0x20 || b > 0x7E) {
                throw new Garbled("a line of the client holds a byte that is not printable ASCII");
            }
            if (length == Line.MAX - 1) {
                throw new Garbled("a line of the client is over " + Line.MAX + " bytes");
            }
            line[length++] = b;
        }
    }
}

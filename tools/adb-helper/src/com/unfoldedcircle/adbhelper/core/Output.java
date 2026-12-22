// The helper's standard output: every line whole, under one lock, and flushed (design D8).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.IOException;
import java.io.OutputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;

/** Writes lines. A write that fails ends the helper: nobody reads it any more. */
public final class Output {
    private final OutputStream out;
    private final Exit exit;

    public Output(OutputStream out, Exit exit) {
        this.out = out;
        this.exit = exit;
    }

    /** How the process ends: for the parts that end it for a reason of their own. */
    public Exit exit() {
        return exit;
    }

    /**
     * Writes one line and its end. Blocks while the client does not read.
     *
     * @throws Stopped after the write failed and the process was told to end
     */
    public synchronized void line(String line) {
        byte[] bytes = (line + "\n").getBytes(StandardCharsets.US_ASCII);
        if (bytes.length > Line.MAX) {
            throw new IllegalStateException("a line of " + bytes.length + " bytes");
        }
        boolean failed;
        try {
            out.write(bytes, 0, bytes.length);
            out.flush();
            // A PrintStream, as standard output is one, keeps a failure instead of throwing it.
            failed = out instanceof PrintStream && ((PrintStream) out).checkError();
        } catch (IOException e) {
            failed = true;
        }
        if (failed) {
            exit.exit(Exit.DONE, null);
            throw new Stopped();
        }
    }
}

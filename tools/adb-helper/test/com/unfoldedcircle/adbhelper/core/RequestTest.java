// Tests of reading a line of the client into a request.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.io.IOException;
import java.util.Map;

final class RequestTest {
    private RequestTest() {
    }

    /** Every line marked {@code >} or {@code >~} of lines.txt, read into the values next to it. */
    static void testEveryExampleToTheHelperIsReadIntoItsValues() throws Exception {
        int read = 0;
        for (Examples example : Examples.read(Tests.examples)) {
            if (!example.mark.startsWith(">")) {
                continue;
            }
            Request request = Request.parse(example.line);
            Check.that(!request.bad, "read as a bad request: " + example.line);
            for (Map.Entry<String, Object> value : example.values.entrySet()) {
                String name = value.getKey();
                String key = name.equals("image") ? "kind" : name;
                Object expected = value.getValue();
                if (name.equals("request")) {
                    Check.equal(expected, Long.valueOf(request.number), example.line);
                } else if (name.equals("kind")) {
                    Check.equal(((Examples.Word) expected).word, request.kind, example.line);
                } else if (expected instanceof Boolean) {
                    Check.equal(expected, Boolean.valueOf(request.flag(key)), example.line);
                } else if (expected instanceof Long) {
                    Check.equal(expected, Long.valueOf(request.number(key, Integer.MAX_VALUE)), example.line);
                } else if (expected instanceof Examples.Word) {
                    Check.equal(((Examples.Word) expected).word, request.text(key), example.line);
                } else if (name.equals("hash")) {
                    Check.equal(expected, request.hash(key), example.line);
                } else {
                    Check.equal(expected, request.text(key), example.line);
                }
            }
            read++;
        }
        Check.that(read >= 15, "only " + read + " examples to the helper");
    }

    static void testALineWithoutARequestNumberCannotBeAnswered() {
        for (String line : new String[] {"", "ping", "- ping", "0 ping", "01 ping", "4294967296 ping",
            "99999999999 ping", "-1 ping", "+1 ping", " 1 ping", "1x ping", "0x1 ping"}) {
            try {
                Request.parse(line);
                throw new AssertionError("read: " + line);
            } catch (Garbled expected) {
                // As it should be.
            }
        }
    }

    static void testALineWithANumberAndSomethingWrongIsABadRequest() throws Garbled {
        for (String line : new String[] {"1", "1 ", "1  ping", "1 ping ", "1 Ping", "1 ping x", "1 ping =x",
            "1 ping a=1 a=2", "1 ping A=1", "1 ping 1a=1", "1 pi_ng", "1 ping  a=1"}) {
            Request request = Request.parse(line);
            Check.equal(Long.valueOf(1), Long.valueOf(request.number), line);
            Check.that(request.bad, "not bad: " + line);
        }
    }

    static void testAKeyTheHelperDoesNotKnowIsNeverRead() throws Exception {
        Request request = Request.parse("7 image package=com.example later=%ZZ kind=icon");
        Check.that(!request.bad, "an unknown key with a value that cannot be decoded");
        Check.equal("com.example", request.name("package"));
        Check.equal(null, request.optional("activity"));
    }

    static void testAValueThatIsNotAsItsKeyNeedsIsABadRequest() throws Garbled {
        final Request request = Request.parse("7 x a=%ZZ flag=2 word=poster n=12a hash=0123456789abcdeg empty= "
                + "short=0123 big=4294967296 spaced=a%20b slashed=a/b lines=a%0Ab");
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.text("a");
            }
        });
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.text("missing");
            }
        });
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.flag("flag");
            }
        });
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.word("word", "banner", "icon");
            }
        });
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.number("n", 100);
            }
        });
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.number("big", Request.MAX_NUMBER);
            }
        });
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.hash("hash");
            }
        });
        bad(new Read() {
            @Override
            public void read() throws Failure {
                request.hash("short");
            }
        });
        for (final String key : new String[] {"empty", "spaced", "slashed", "lines"}) {
            bad(new Read() {
                @Override
                public void read() throws Failure {
                    request.name(key);
                }
            });
        }
    }

    static void testAHashIsReadInBothCases() throws Exception {
        Check.equal("0123456789abcdef", Request.parse("1 artwork id=1 hash=0123456789ABCDEF").hash("hash"));
    }

    private interface Read {
        void read() throws Failure;
    }

    private static void bad(Read read) {
        try {
            read.read();
            throw new AssertionError("read without a failure");
        } catch (Failure failure) {
            Check.equal(Failure.BAD_REQUEST, failure.code);
        }
    }

    /** Not a test of the helper: the examples file itself is as its top says. */
    static void testTheExamplesFileHasNoLineThatEndsWithASpace() throws IOException {
        java.io.BufferedReader reader = new java.io.BufferedReader(new java.io.InputStreamReader(
                new java.io.FileInputStream(Tests.examples), java.nio.charset.StandardCharsets.UTF_8));
        try {
            String line;
            while ((line = reader.readLine()) != null) {
                Check.that(!line.endsWith(" "), "a line of the examples ends with a space: " + line);
            }
        } finally {
            reader.close();
        }
    }
}

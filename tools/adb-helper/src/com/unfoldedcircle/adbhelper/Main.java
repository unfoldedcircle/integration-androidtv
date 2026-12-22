// The entry of the ADB helper: a program the driver starts on a TV with app_process (design D8, ADR 0012).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.content.Context;
import android.os.Build;

import com.unfoldedcircle.adbhelper.core.Caps;
import com.unfoldedcircle.adbhelper.core.Clock;
import com.unfoldedcircle.adbhelper.core.Events;
import com.unfoldedcircle.adbhelper.core.Exit;
import com.unfoldedcircle.adbhelper.core.Gone;
import com.unfoldedcircle.adbhelper.core.Lines;
import com.unfoldedcircle.adbhelper.core.Output;
import com.unfoldedcircle.adbhelper.core.Server;
import com.unfoldedcircle.adbhelper.core.Text;
import com.unfoldedcircle.adbhelper.core.Watchdog;

import java.io.InputStream;

/**
 * Started as {@code CLASSPATH=<dex> exec app_process / --nice-name=uc-adb-helper
 * com.unfoldedcircle.adbhelper.Main}. It greets, answers the requests it reads from standard input, and
 * writes changes of the TV, all as lines on standard output.
 *
 * <p>It only reads the state of the TV (ADR 0012 item 2): it opens no socket, creates and writes no file,
 * changes no setting, sends no key and no command to an app, starts no activity and asks for no
 * permission. It ends when its standard input ends, when a write fails, when the ADB daemon ends it,
 * when it has read no line for 90 s, and when Android's system process is gone ({@link Gone}).
 */
public final class Main {
    /** The version of the helper, told in the greeting. */
    static final String VERSION = "0.1.0";

    private Main() {
    }

    public static void main(String[] args) {
        final Exit exit = new Exit() {
            @Override
            public void exit(int code, String reason) {
                if (reason != null) {
                    System.err.println("uc-adb-helper: " + Text.line(reason));
                    System.err.flush();
                }
                // Without the hooks of the runtime: nothing of the helper is worth waiting for.
                Runtime.getRuntime().halt(code);
            }
        };
        Thread.setDefaultUncaughtExceptionHandler(new Thread.UncaughtExceptionHandler() {
            @Override
            public void uncaughtException(Thread thread, Throwable error) {
                // Also on a thread of Android's callbacks, where no part of the helper catches it.
                exit.exit(Gone.is(error) ? Exit.SYSTEM_GONE : Exit.ERROR, Text.describe(error));
            }
        });
        Clock clock = new Clock() {
            @Override
            public long nanos() {
                return System.nanoTime();
            }
        };
        // From the start: a helper whose client never writes ends as well.
        Watchdog watchdog = new Watchdog(clock, exit);
        start(watchdog, "uc-adb-helper-watchdog");

        Context context;
        try {
            context = Shell.context();
        } catch (Throwable error) {
            exit.exit(Exit.NO_CONTEXT, "no context as the shell user: " + Text.describe(error));
            return;
        }
        serve(context, System.in, new Output(System.out, exit), clock, watchdog, exit);
    }

    /**
     * Greets and answers requests until the helper ends.
     *
     * @param context the context as the shell user
     */
    static void serve(Context context, InputStream in, Output out, Clock clock, Watchdog watchdog, Exit exit) {
        Events events = new Events(out, clock);
        Tv tv = new Tv(context, events, new Gone(exit));
        Caps caps = tv.probe();
        events.attach(tv);
        out.line(Lines.hello(VERSION, Build.VERSION.SDK_INT, caps));
        start(events, "uc-adb-helper-events");
        new Server(out, caps, tv, events, watchdog, exit).run(in);
        events.stop();
    }

    private static void start(Runnable runnable, String name) {
        Thread thread = new Thread(runnable, name);
        thread.setDaemon(true);
        thread.start();
    }
}

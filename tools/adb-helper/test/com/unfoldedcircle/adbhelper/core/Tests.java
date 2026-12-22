// Runs the tests of the helper's parts without Android on the JDK (design D14).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import com.unfoldedcircle.adbhelper.HelperTest;

import java.io.File;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;

/**
 * Usage: {@code Tests <lines.txt> [<dex file>]}. Runs every public static method without parameters whose
 * name starts with {@code test} of the classes below and exits with 1 when one fails. No test library is
 * used, so the build needs nothing but a JDK.
 */
public final class Tests {
    /** The examples of lines shared with the client. */
    static File examples;
    /** The dex that was just built, or {@code null}. */
    static File dex;

    private static final Class<?>[] CLASSES = {
        TextTest.class, LinesTest.class, RequestTest.class, LineReaderTest.class, PicturesTest.class,
        CapsTest.class, CoalescerTest.class, EventsTest.class, WatchdogTest.class, GoneTest.class,
        ServerTest.class, DexTest.class, HelperTest.class,
    };

    private Tests() {
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 1) {
            System.err.println("usage: Tests <lines.txt> [<dex file>]");
            System.exit(2);
        }
        examples = new File(args[0]);
        dex = args.length > 1 ? new File(args[1]) : null;
        int run = 0;
        List<String> failed = new ArrayList<String>();
        for (Class<?> type : CLASSES) {
            List<Method> methods = new ArrayList<Method>();
            for (Method method : type.getDeclaredMethods()) {
                if (method.getName().startsWith("test") && Modifier.isStatic(method.getModifiers())
                        && method.getParameterTypes().length == 0) {
                    methods.add(method);
                }
            }
            Collections.sort(methods, new Comparator<Method>() {
                @Override
                public int compare(Method a, Method b) {
                    return a.getName().compareTo(b.getName());
                }
            });
            for (Method method : methods) {
                String name = type.getSimpleName() + "." + method.getName();
                run++;
                try {
                    method.setAccessible(true);
                    method.invoke(null);
                } catch (InvocationTargetException e) {
                    failed.add(name);
                    System.err.println("FAILED " + name);
                    e.getCause().printStackTrace();
                }
            }
        }
        if (!failed.isEmpty()) {
            System.err.println(failed.size() + " of " + run + " tests failed: " + failed);
            System.exit(1);
        }
        System.out.println(run + " tests passed");
        System.exit(0);
    }
}

// The context of the shell user, and the one place where the helper uses API that is not public (design D8, D9).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.app.Application;
import android.content.AttributionSource;
import android.content.Context;
import android.content.ContextWrapper;
import android.os.Looper;

import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;

/**
 * The helper runs as uid 2000 outside an app, so Android gives it no context. As other programs started
 * with {@code app_process} do, it creates an {@code ActivityThread} and takes its system context. All of
 * that is hidden API and can differ on a TV: every name is looked up by reflection, and a failure is the
 * caller's to report (exit code 71).
 *
 * <p>What is named here, and nowhere else in the helper: the class {@code android.app.ActivityThread} with
 * its private constructor, its static method {@code initializeMainlineModules}, its fields
 * {@code sCurrentActivityThread}, {@code mSystemThread} and {@code mInitialApplication} and its method
 * {@code getSystemContext}; and the field {@code mContext} of the media session manager.
 */
final class Shell {
    /** The package of uid 2000. */
    static final String PACKAGE = "com.android.shell";
    /** The uid of the shell user. */
    static final int UID = 2000;

    private Shell() {
    }

    /**
     * Creates the context. Call once, on the main thread.
     *
     * @throws Exception whatever the hidden API threw, or that it is not there
     */
    static Context context() throws Exception {
        try {
            // The ActivityThread creates a handler in its constructor, which needs a looper on this thread.
            Looper.prepareMainLooper();
        } catch (RuntimeException e) {
            // This thread has one already.
        }
        Class<?> type = Class.forName("android.app.ActivityThread");
        try {
            // What every app process does first and a program started with app_process has to do itself
            // (as Android's own telecom command does): it tells the parts of Android that are updated apart
            // from the system where their services are. Without it the media session manager of Android 12
            // and later cannot be created. It sets values in this process and nothing on the TV.
            Method modules = type.getDeclaredMethod("initializeMainlineModules");
            modules.setAccessible(true);
            modules.invoke(null);
        } catch (ReflectiveOperationException | RuntimeException | LinkageError e) {
            // Not there before Android 11, where nothing needs it. A capability that does need it is
            // reported as missing when it is tried.
        }
        Constructor<?> constructor = type.getDeclaredConstructor();
        constructor.setAccessible(true);
        Object thread = constructor.newInstance();

        Field current = type.getDeclaredField("sCurrentActivityThread");
        current.setAccessible(true);
        current.set(null, thread);

        Field system = type.getDeclaredField("mSystemThread");
        system.setAccessible(true);
        system.setBoolean(thread, true);

        Method method = type.getDeclaredMethod("getSystemContext");
        method.setAccessible(true);
        Object base = method.invoke(thread);
        if (!(base instanceof Context)) {
            throw new IllegalStateException("no system context");
        }
        Wrapper context = new Wrapper((Context) base);
        try {
            // Android's own code asks the current ActivityThread for the application of the process and
            // uses it without a check: an adaptive icon, which most apps have, reads the shape of its mask
            // from that application's resources. A process that is no app has none, so it is given one
            // that stands for the helper. It is an object in this process and nothing on the TV.
            Field application = type.getDeclaredField("mInitialApplication");
            application.setAccessible(true);
            application.set(thread, new Program(context));
        } catch (ReflectiveOperationException | RuntimeException | LinkageError e) {
            // The icons of most apps cannot be drawn then; everything else works.
        }
        return context;
    }

    /**
     * Sets the context a manager of Android names in its calls, its hidden field {@code mContext}. With
     * the helper's context it sends the shell's package instead of the system context's, for a TV that
     * refuses the system context's from uid 2000.
     *
     * @return the context the manager had before, or {@code null} when the field could not be set
     */
    static Object swap(Object manager, Object context) {
        try {
            Field field = manager.getClass().getDeclaredField("mContext");
            field.setAccessible(true);
            Object before = field.get(manager);
            field.set(manager, context);
            return before;
        } catch (ReflectiveOperationException | RuntimeException e) {
            return null;
        }
    }

    /** The application Android finds for the helper's process: the helper's context and nothing else. */
    static final class Program extends Application {
        Program(Context base) {
            attachBaseContext(base);
        }
    }

    /** The system context, reporting the package of the shell user where Android checks it against the caller. */
    static final class Wrapper extends ContextWrapper {
        Wrapper(Context base) {
            super(base);
        }

        @Override
        public String getPackageName() {
            return PACKAGE;
        }

        @Override
        public String getOpPackageName() {
            return PACKAGE;
        }

        @Override
        public Context getApplicationContext() {
            // The system context has no application; code that asks for it gets this context.
            return this;
        }

        /** Called by Android 12 (API 31) and later only; the class it names is not there before. */
        @Override
        public AttributionSource getAttributionSource() {
            return new AttributionSource.Builder(UID).setPackageName(PACKAGE).build();
        }
    }
}

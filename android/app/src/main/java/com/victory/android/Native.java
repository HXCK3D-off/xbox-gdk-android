package com.victory.android;

/**
 * The two numbers the launcher can only get from inside the running title.
 *
 * <p>The title presents through the native host's Vulkan swap chain, which lives in
 * {@code libvictory_android.so}. A window this process draws itself cannot see those
 * frames, so frame rate and present-to-present gaps are read from the host's own
 * counters through these three methods. They are the only Java-to-native calls in
 * the launcher, and all three only read an atomic.
 *
 * <p>The library is loaded on first use and never before: the launcher's settings
 * screens work with no title running, and a missing or unloadable host must leave
 * them working rather than crash the app. Every caller checks {@link #available()}
 * or catches {@link UnsatisfiedLinkError} and shows "unavailable".
 */
public final class Native {

    private static boolean loaded;
    private static boolean tried;

    private Native() {
    }

    /**
     * Loads the host library, once. Safe to call from any thread: the app runs in one
     * process, so a value read after the game has started sees the game's counters.
     */
    public static synchronized boolean available() {
        if (!tried) {
            tried = true;
            try {
                System.loadLibrary("victory_android");
                loaded = true;
            } catch (UnsatisfiedLinkError | SecurityException error) {
                loaded = false;
            }
        }
        return loaded;
    }

    /** Frames the title has presented since the host started. */
    public static native long presents();

    /** The longest gap between two presents, in nanoseconds; 0 until there are two. */
    public static native long maxPresentGapNanos();

    /** Milliseconds since the last present, or -1 when the title has presented nothing. */
    public static native long lastPresentAgeMillis();

    /** Width of the frame the title last presented, in pixels; 0 before the first. */
    public static native long presentWidth();

    /** Height of the frame the title last presented, in pixels; 0 before the first. */
    public static native long presentHeight();
}

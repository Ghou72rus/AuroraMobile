package com.aurora.browser;

/**
 * Native entry points implemented in Rust (libaurora.so).
 * All methods are called on the main thread.
 */
public final class Rust {
    static {
        System.loadLibrary("aurora");
    }

    private Rust() {}

    /** Boot the browser: store activity ref, load persisted state, create tabs. */
    public static native void init(MainActivity activity, String dataDir);

    /** Chrome UI commands and WebView events (JSON). */
    public static native void onMessage(String json);

    /** Hardware back button. Returns 0 when handled, 1 when the activity should finish. */
    public static native int backRequested();

    /** Lifecycle notifications: "create", "resume", "pause", "destroy". */
    public static native void lifecycle(String ev);
}

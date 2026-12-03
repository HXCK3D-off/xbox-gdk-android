package com.victory.android;

import android.app.NativeActivity;

/**
 * The title's activity.
 *
 * <p>It is a Java subclass of {@link NativeActivity} for one reason: the framework
 * activity cannot tell anyone that it finished, and the last-run panel needs an
 * ending it can trust. The native side is unchanged - the {@code lib_name} meta-data
 * in the manifest still loads {@code libvictory_android.so} and calls
 * {@code android_main}, and nothing here touches a frame.
 *
 * <p>A run that crashes never reaches {@link #onDestroy}, which is exactly why the
 * launcher also treats a stale {@code run.state=running} as "no ending was written".
 * The absence is the record.
 */
public final class GameActivity extends NativeActivity {

    @Override
    protected void onDestroy() {
        new LastRun(new Store(this)).ended("The game activity finished at "
            + Util.stamp(System.currentTimeMillis()) + ".");
        super.onDestroy();
    }
}

package io.github.dkane00.tabletdisplay;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Takes the secret the PC gives us over adb, which the app sends back when it
 * connects (see linux/src/key.rs). The manifest lets only senders holding
 * android.permission.DUMP reach this: adb's shell does, other apps don't.
 */
public final class KeyReceiver extends BroadcastReceiver {
    private static final String STORE = "link";

    @Override
    public void onReceive(Context context, Intent intent) {
        String key = intent.getStringExtra("key");
        if (key == null || !key.matches("[0-9a-f]{32}")) return;
        context.getSharedPreferences(STORE, Context.MODE_PRIVATE).edit().putString("key", key).commit();
        setResultCode(1); // tells the PC it arrived
    }

    /** The key the PC last gave us, or "" if none has. */
    static String key(Context context) {
        return context.getSharedPreferences(STORE, Context.MODE_PRIVATE).getString("key", "");
    }
}

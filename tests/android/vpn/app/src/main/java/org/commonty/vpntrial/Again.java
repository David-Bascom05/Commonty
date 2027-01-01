package org.commonty.vpntrial;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.util.Log;

// After the phone's restart and after an update of the app
public class Again extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        // not told yet: nothing was on
        if (!Net.told(context).toFile().exists()) return;
        try {
            context.startForegroundService(new Intent(context, Net.class));
            Log.i(Net.TAG, "again: " + intent.getAction());
        } catch (RuntimeException e) {
            Log.i(Net.TAG, "again: refused: " + e);
        }
    }
}

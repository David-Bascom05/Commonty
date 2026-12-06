package org.commonty.testdistributor;

import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.util.Base64;
import android.util.Log;

// What the push service received for a token (base64), passed on to its
// app as a real distributor does: the app raised to the foreground for a
// while, then the message
public class Forward extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        String token = intent.getStringExtra("token");
        String body = intent.getStringExtra("body");
        String app = context.getSharedPreferences("tokens", Context.MODE_PRIVATE).getString(token, null);
        if (app == null || body == null) {
            Log.w("TestDistributor", "no such token");
            return;
        }
        Context c = context.getApplicationContext();
        ServiceConnection raised = new ServiceConnection() {
            @Override public void onServiceConnected(ComponentName n, IBinder b) {}
            @Override public void onServiceDisconnected(ComponentName n) {}
        };
        c.bindService(new Intent("org.unifiedpush.android.connector.RAISE_TO_FOREGROUND").setPackage(app), raised, Context.BIND_AUTO_CREATE);
        Intent message = new Intent("org.unifiedpush.android.connector.MESSAGE")
            .setPackage(app)
            .putExtra("token", token)
            .putExtra("bytesMessage", Base64.decode(body, Base64.DEFAULT));
        c.sendBroadcast(message);
        new Handler(Looper.getMainLooper()).postDelayed(() -> c.unbindService(raised), 5000);
        Log.i("TestDistributor", "passed on to " + app);
    }
}

package org.commonty.testdistributor;

import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.util.Log;

// An app asks for an address: the token is kept with the app's package, and
// the address given is a made-up push service's, which the test sends to
public class Register extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (!"org.unifiedpush.android.distributor.REGISTER".equals(intent.getAction())) return;
        String token = intent.getStringExtra("token");
        PendingIntent pi = intent.getParcelableExtra("pi");
        if (token == null || pi == null) return;
        String app = pi.getCreatorPackage();
        context.getSharedPreferences("tokens", Context.MODE_PRIVATE).edit().putString(token, app).commit();
        Intent answer = new Intent("org.unifiedpush.android.connector.NEW_ENDPOINT")
            .setPackage(app)
            .putExtra("token", token)
            .putExtra("endpoint", "https://up.push.test/u/" + token);
        context.sendBroadcast(answer);
        Log.i("TestDistributor", "address given to " + app);
    }
}

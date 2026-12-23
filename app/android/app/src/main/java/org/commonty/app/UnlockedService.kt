// While the app is unlocked: a foreground service, so the phone keeps the
// app running off the screen and its syncs and "new mail" go on until the
// idle lock (Phone.setUnlocked, from Rust). Its notification says the app
// is unlocked; a tap opens it.
package org.commonty.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

class UnlockedService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(CHANNEL, "Unlocked", NotificationManager.IMPORTANCE_MIN)
            getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val note = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle("Commonty is unlocked")
            .setContentText("It locks once you have been away a while")
            .setContentIntent(open)
            .setOngoing(true)
            // not on the lock screen: it would tell someone holding the phone
            .setVisibility(NotificationCompat.VISIBILITY_SECRET)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
        ServiceCompat.startForeground(this, NOTE, note, type)
        return START_NOT_STICKY
    }

    // Android 15's limit on such services: stopped, the phone may stop the
    // app, which then starts locked
    override fun onTimeout(startId: Int, fgsType: Int) {
        stopSelf()
    }

    companion object {
        private const val CHANNEL = "unlocked"
        private const val NOTE = 2
    }
}

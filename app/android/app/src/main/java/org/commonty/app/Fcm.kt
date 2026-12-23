// Phone push for the live change feed (docs/design/feed.md, Push handles):
// FCM wakes the phone with the same empty ping every time, or with a preview
// a member's app sealed and the storage Worker sealed again to this phone's
// notify key (`n`). Unlocked, the app is told and follows its box again,
// fetching and opening what changed itself; locked, the notify key says what
// the preview says (Notify.kt), and without one the phone says only that
// something is new. The Firebase project is named in fleet.json
// (`fcm`: projectId, appId, apiKey, senderId; none of it secret); without
// it there is no FCM and the feed works as before.
package org.commonty.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.google.android.gms.tasks.Tasks
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import org.json.JSONObject
import java.util.concurrent.TimeUnit

object Fcm {
    private const val CHANNEL = "activity"
    private const val NOTE = 4

    // a wake not yet taken by the app (Rust asks, `pushWoken`)
    @Volatile
    var woken = false

    // Firebase started from fleet.json's `fcm`, once; false without it
    fun start(context: Context, config: String): Boolean {
        if (FirebaseApp.getApps(context).isNotEmpty()) return true
        val c = try { JSONObject(config) } catch (e: Exception) { return false }
        val project = c.optString("projectId")
        val app = c.optString("appId")
        val key = c.optString("apiKey")
        val sender = c.optString("senderId")
        if (project.isEmpty() || app.isEmpty() || key.isEmpty() || sender.isEmpty()) return false
        val options = FirebaseOptions.Builder()
            .setProjectId(project)
            .setApplicationId(app)
            .setApiKey(key)
            .setGcmSenderId(sender)
            .build()
        FirebaseApp.initializeApp(context, options)
        return true
    }

    // This phone's FCM token, asked of Google Play services (off the main
    // thread: Rust calls it from its own)
    fun token(context: Context, config: String): String? {
        if (!start(context, config)) return null
        return try {
            Tasks.await(FirebaseMessaging.getInstance().token, 20, TimeUnit.SECONDS)
        } catch (e: Exception) {
            android.util.Log.w("Commonty", "fcm: no token: ${e.message}")
            null
        }
    }

    // The same words every time: what changed stays in the app until it is unlocked
    fun sayNew(context: Context) {
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(CHANNEL, "Something new", NotificationManager.IMPORTANCE_DEFAULT)
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
        val open = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val note = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle("Commonty")
            .setContentText("Something new")
            .setContentIntent(open)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .build()
        try {
            NotificationManagerCompat.from(context).notify(NOTE, note)
        } catch (e: SecurityException) {
            android.util.Log.w("Commonty", "fcm: notifications are off")
        }
    }

    // A ping: the unlocked app is told (it follows its box again and shows
    // the real notification); a locked one says the preview it carries, or
    // that something is new
    fun wake(context: Context, preview: String?) {
        android.util.Log.i("Commonty", "fcm: woken")
        if (Phone.unlocked) {
            woken = true
        } else if (preview.isNullOrEmpty() || !Notify.wake(context, preview)) {
            sayNew(context)
        }
    }
}

class FeedMessagingService : FirebaseMessagingService() {
    override fun onMessageReceived(message: RemoteMessage) {
        Fcm.wake(applicationContext, message.data["n"])
    }

    // a new token: the app asks the storage Worker for a new handle at its next sync
    override fun onNewToken(token: String) {
        android.util.Log.i("Commonty", "fcm: a new token")
    }
}

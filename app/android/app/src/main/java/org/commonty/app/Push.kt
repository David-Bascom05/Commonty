// "You have mail" while the app is locked or not running: the mail service
// wakes the phone through its UnifiedPush distributor with a few bytes that
// say nothing else, and this shows "New mail". With previews on for Mail, the
// phone's notify key opens who wrote and the subject the service sealed to it
// (Notify.kt). Nothing here unlocks the app or reaches its keys; the mail
// itself is taken in at the next unlock.
package org.commonty.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import org.json.JSONObject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

object Push {
    private const val PREFS = "push"
    private const val CHANNEL = "mail"
    private const val NOTE = 3

    // The distributor asked for an address: the one in use, or the only one
    // installed. None installed: no wakes, mail is said at the next sync
    fun register(context: Context, vapid: String?) {
        val chosen = UnifiedPush.getAckDistributor(context)
            ?: UnifiedPush.getDistributors(context).singleOrNull()?.also { UnifiedPush.saveDistributor(context, it) }
            ?: return
        UnifiedPush.register(context, vapid = vapid?.takeIf { it.isNotEmpty() })
        android.util.Log.i("Commonty", "push: asked $chosen for an address")
    }

    fun address(context: Context): JSONObject {
        val p = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val out = JSONObject()
        p.getString("endpoint", null)?.let {
            out.put("endpoint", it).put("p256dh", p.getString("p256dh", "")).put("auth", p.getString("auth", ""))
        }
        return out
    }

    fun keep(context: Context, endpoint: PushEndpoint?) {
        val e = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear()
        val keys = endpoint?.pubKeySet
        if (endpoint != null && keys != null) {
            e.putString("endpoint", endpoint.url).putString("p256dh", keys.pubKey).putString("auth", keys.auth)
        }
        e.apply()
    }

    // The words are the same for every wake: who, what and how many stay in
    // the app until it is unlocked
    fun sayNewMail(context: Context) {
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(CHANNEL, "New mail", NotificationManager.IMPORTANCE_DEFAULT)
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
            .setContentText("New mail")
            .setContentIntent(open)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .build()
        try {
            NotificationManagerCompat.from(context).notify(NOTE, note)
        } catch (e: SecurityException) {
            android.util.Log.w("Commonty", "push: notifications are off")
        }
    }
}

class PushServiceImpl : PushService() {
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) = Push.keep(this, endpoint)

    // "mail", then a preview sealed to the notify key when there is one
    override fun onMessage(message: PushMessage, instance: String) {
        val c = message.content
        if (c.size > 4 && Notify.mail(this, c.copyOfRange(4, c.size))) return
        Push.sayNewMail(this)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) = Push.keep(this, null)

    override fun onUnregistered(instance: String) = Push.keep(this, null)
}

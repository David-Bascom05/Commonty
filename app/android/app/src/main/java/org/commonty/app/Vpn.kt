package org.commonty.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import org.json.JSONObject
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

// The private networks through the system (docs/design/compute.md,
// Networking): one VPN interface carrying every network this phone is on,
// its addresses and routes only theirs, names asked of their DNS addresses,
// which pass all but `.internal` on to the phone's own network (Names.java). The person approves it once with the system's own dialog
// (VpnService.prepare); its descriptor goes to the app's router (privnet.rs).
// Two services have it, one at a time: PrivnetVpn the app's own, until it
// locks, and NetworkVpn a person's own networks, whether it is locked or not.
private fun VpnService.Builder.carrying(c: JSONObject): VpnService.Builder {
    setSession("Commonty").setMtu(c.optInt("mtu", 1280)).setBlocking(false)
    fun each(name: String, f: (String, Int) -> Unit) {
        val a = c.getJSONArray(name)
        for (i in 0 until a.length()) {
            val (at, bits) = a.getString(i).split("/")
            f(at, bits.toInt())
        }
    }
    each("addresses") { a, p -> addAddress(a, p) }
    each("routes") { a, p -> addRoute(a, p) }
    val dns = c.getJSONArray("dns")
    for (i in 0 until dns.length()) addDnsServer(dns.getString(i))
    return addSearchDomain("internal")
}

class PrivnetVpn : VpnService() {
    companion object {
        @Volatile
        private var config: JSONObject? = null
        @Volatile
        private var running: ParcelFileDescriptor? = null
        private val made = LinkedBlockingQueue<Int>(1)

        // starts the service with the networks' addresses and waits for its
        // interface: the descriptor, detached for the app's router, or -1
        fun start(context: Context, json: String): Int {
            config = JSONObject(json)
            made.clear()
            context.startService(Intent(context, PrivnetVpn::class.java))
            return made.poll(20, TimeUnit.SECONDS) ?: -1
        }

        fun stop(context: Context) {
            running?.close()
            running = null
            context.stopService(Intent(context, PrivnetVpn::class.java))
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val c = config ?: return START_NOT_STICKY
        val fd = try {
            Builder().carrying(c).establish()
        } catch (e: Exception) {
            null
        }
        running?.close()
        running = fd
        made.offer(fd?.dup()?.detachFd() ?: -1)
        return START_NOT_STICKY
    }

    override fun onRevoke() {
        running?.close()
        running = null
        super.onRevoke()
    }
}

// A person's own networks while Commonty is locked or closed (docs/design/
// network-locked.md, What runs): a process of its own (the manifest), in which
// the app's library runs the service and nothing else. The system keeps it, and
// starts it again if it had to end it; it ends by itself when it is turned off
// or this phone is removed.
class NetworkVpn : VpnService() {
    companion object {
        const val HOW = "how"
        private const val CHANNEL = "network"
        private const val NOTE = 3
        private const val TAG = "Commonty"

        @Volatile
        private var here: NetworkVpn? = null

        // the interface's descriptor, wholly the caller's, or -1: only where
        // the person has allowed it, as nobody can be asked here
        fun establish(json: String): Int = try {
            val s = here
            if (s == null || prepare(s) != null) -1 else s.Builder().carrying(JSONObject(json)).establish()?.detachFd() ?: -1
        } catch (e: Exception) {
            Log.w(TAG, "network: no VPN interface", e)
            -1
        }
    }

    private external fun serve(folder: String, socket: String, release: String): String

    private val lock = Object()
    private var how: JSONObject? = null
    private var last = 0
    private var working = false

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        here = this
        shown()
        // Android itself starts it with nothing: after it ended the process,
        // and at the phone's start for a person who set "Always-on VPN"
        val told = intent?.getStringExtra(HOW)?.let { JSONObject(it) }
        synchronized(lock) {
            how = told ?: how ?: JSONObject()
                .put("folder", File(dataDir, "private.network").path)
                .put("socket", File(dataDir, "private.door/service.sock").path)
                .put("release", packageManager.getPackageInfo(packageName, 0).versionName ?: "")
            last = startId
            if (!working) {
                working = true
                Thread({ work() }, "network-service").start()
            }
        }
        return START_STICKY
    }

    private fun work() {
        System.loadLibrary("commonty_app")
        while (true) {
            val (c, nth) = synchronized(lock) { how!! to last }
            val why = serve(c.getString("folder"), c.getString("socket"), c.getString("release"))
            if (why.isNotEmpty()) Log.w(TAG, "network: $why")
            synchronized(lock) {
                // started again while it ended: once more, as it was told then
                if (last == nth) {
                    working = false
                    stopSelfResult(nth)
                    return
                }
            }
        }
    }

    private fun shown() {
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(CHANNEL, "Private network", NotificationManager.IMPORTANCE_MIN)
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
            .setContentTitle("Private network on")
            .setContentIntent(open)
            .setOngoing(true)
            // not on the lock screen, as the app's other notice
            .setVisibility(NotificationCompat.VISIBILITY_SECRET)
            .build()
        // Android 14 on wants a kind: a VPN's own once the person has allowed
        // the VPN, else the general one the manifest explains
        val kind = when {
            Build.VERSION.SDK_INT < 34 -> 0
            prepare(this) == null -> ServiceInfo.FOREGROUND_SERVICE_TYPE_SYSTEM_EXEMPTED
            else -> ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
        }
        ServiceCompat.startForeground(this, NOTE, note, kind)
    }

    // another app has the VPN now, or the person took it back in Android's
    // settings: the interface is gone, and the forwards go on without it
    override fun onRevoke() {}

    override fun onDestroy() {
        here = null
        super.onDestroy()
    }
}

package org.commonty.app

import android.content.Context
import android.content.Intent
import android.net.VpnService
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

// The private networks through the system (docs/design/compute.md,
// Networking): one VPN interface carrying every network this phone is on,
// its addresses and routes only theirs, `.internal` names asked of their
// DNS addresses. The person approves it once with the system's own dialog
// (VpnService.prepare); its descriptor goes to the app's router (privnet.rs).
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
            val b = Builder().setSession("Commonty").setMtu(c.optInt("mtu", 1280)).setBlocking(false)
            val addrs = c.getJSONArray("addresses")
            for (i in 0 until addrs.length()) {
                val (a, p) = addrs.getString(i).split("/")
                b.addAddress(a, p.toInt())
            }
            val routes = c.getJSONArray("routes")
            for (i in 0 until routes.length()) {
                val (a, p) = routes.getString(i).split("/")
                b.addRoute(a, p.toInt())
            }
            val dns = c.getJSONArray("dns")
            for (i in 0 until dns.length()) b.addDnsServer(dns.getString(i))
            b.addSearchDomain("internal")
            b.establish()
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

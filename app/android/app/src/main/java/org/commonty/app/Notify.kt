// The notify-only key (docs/design/feed.md, Notify-only key): what a locked
// app may say. The app, unlocked, keeps here this phone's notify key and the
// preview keys of the shared spaces whose service has previews on, under a
// keystore key that needs no person (anyone who unlocks the phone itself can
// read the previews; that was the choice). They open previews and nothing
// else: the device key, the account's keys and every space's keys stay
// behind the person. A preview comes sealed (core/feed's notify.rs, the same
// seal): from the mail service in its push message, from a member's app
// through a box and the storage Worker in an FCM message.
package org.commonty.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import org.json.JSONObject
import java.io.File
import java.math.BigInteger
import java.security.AlgorithmParameters
import java.security.KeyFactory
import java.security.KeyStore
import java.security.MessageDigest
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPrivateKeySpec
import java.security.spec.ECPublicKeySpec
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.KeyGenerator
import javax.crypto.Mac
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

object Notify {
    // a mail's notice: its message's id, and what was pressed
    const val ID = "org.commonty.app.mail"
    const val ACT = "org.commonty.app.act"
    private const val MAIL_NOTE = 5
    private val MAIL = Regex("[0-9a-f]{32}")
    private const val ALIAS = "commonty-notify"
    private const val FILE = "notify.bin"
    private const val ID_LEN = 8
    private const val PUBLIC_LEN = 65
    // a preview older than this is not said
    private const val MOST_AGE = 2 * 24 * 3600L

    // the keystore key the file is sealed under: no person needed, on this phone only
    private fun storeKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    // Kept by the unlocked app (Rust, notify.rs); an empty text forgets it
    fun keep(context: Context, json: String) {
        val file = File(context.filesDir, FILE)
        if (json.isEmpty()) {
            file.delete()
            return
        }
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.ENCRYPT_MODE, storeKey())
        val sealed = c.iv + c.doFinal(json.toByteArray())
        val tmp = File(context.filesDir, "$FILE.tmp")
        tmp.writeBytes(sealed)
        tmp.renameTo(file)
    }

    fun read(context: Context): JSONObject? {
        val file = File(context.filesDir, FILE)
        if (!file.exists()) return null
        return try {
            val b = file.readBytes()
            val c = Cipher.getInstance("AES/GCM/NoPadding")
            c.init(Cipher.DECRYPT_MODE, storeKey(), GCMParameterSpec(128, b.copyOfRange(0, 12)))
            JSONObject(String(c.doFinal(b.copyOfRange(12, b.size))))
        } catch (e: Exception) {
            android.util.Log.w("Commonty", "notify: the store does not open: ${e.message}")
            null
        }
    }

    private fun unhex(s: String): ByteArray = ByteArray(s.length / 2) { s.substring(it * 2, it * 2 + 2).toInt(16).toByte() }

    private fun curve(): ECParameterSpec {
        val p = AlgorithmParameters.getInstance("EC")
        p.init(ECGenParameterSpec("secp256r1"))
        return p.getParameterSpec(ECParameterSpec::class.java)
    }

    private fun hmac(key: ByteArray, data: ByteArray): ByteArray {
        val m = Mac.getInstance("HmacSHA256")
        m.init(SecretKeySpec(key, "HmacSHA256"))
        return m.doFinal(data)
    }

    // The seal's other side: ECDH with the ephemeral key, HKDF-SHA256 over
    // both public keys and the label, AES-256-GCM. Null when it does not open
    fun open(secret: ByteArray, public: ByteArray, label: String, sealed: ByteArray): ByteArray? {
        if (sealed.size < PUBLIC_LEN + 16 || sealed[0] != 4.toByte()) return null
        return try {
            val spec = curve()
            val kf = KeyFactory.getInstance("EC")
            val mine = kf.generatePrivate(ECPrivateKeySpec(BigInteger(1, secret), spec))
            val eph = sealed.copyOfRange(0, PUBLIC_LEN)
            val point = ECPoint(BigInteger(1, eph.copyOfRange(1, 33)), BigInteger(1, eph.copyOfRange(33, 65)))
            val theirs = kf.generatePublic(ECPublicKeySpec(point, spec))
            val ka = KeyAgreement.getInstance("ECDH")
            ka.init(mine)
            ka.doPhase(theirs, true)
            val z = ka.generateSecret()
            val prk = hmac(eph + public, z)
            val key = hmac(prk, "commonty notify v1 $label".toByteArray() + byteArrayOf(1))
            val c = Cipher.getInstance("AES/GCM/NoPadding")
            c.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, ByteArray(12)))
            c.updateAAD(label.toByteArray())
            c.doFinal(sealed.copyOfRange(PUBLIC_LEN, sealed.size))
        } catch (e: Exception) {
            null
        }
    }

    private fun on(store: JSONObject, service: String): Boolean {
        val s = store.optJSONArray("services") ?: return false
        return (0 until s.length()).any { s.optString(it) == service }
    }

    // What a preview says, as core/feed's Note::words puts it: for a shared
    // space, `author` the name kept for the key that signed it, `space` the
    // space's own name here
    private fun words(note: JSONObject, author: String?, space: String): Pair<String, String>? {
        val at = note.optLong("at")
        if (System.currentTimeMillis() / 1000 - at > MOST_AGE) return null
        return when (note.optString("service")) {
            "mail" -> Pair("New mail from ${note.optString("who").take(64)}", note.optString("text").take(120))
            "photos" -> if (note.optBoolean("comment")) Pair("${author ?: "Someone"} commented in ${space.ifEmpty { "an album" }}", "") else {
                val n = note.optInt("count")
                val what = if (n == 1) "a photo" else "$n photos"
                Pair("${author ?: "Someone"} added $what to ${space.ifEmpty { "an album" }}", "")
            }
            else -> null
        }
    }

    private fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it) }

    // A shared space's note: the author's key, its ECDSA signature over the
    // note and the space's key id, then the note. The key, when it verifies
    private fun signedBy(id: ByteArray, plain: ByteArray): Pair<String, JSONObject>? {
        if (plain.size < PUBLIC_LEN + 2) return null
        val author = plain.copyOfRange(0, PUBLIC_LEN)
        val n = plain[PUBLIC_LEN].toInt() and 0xff
        if (plain.size < PUBLIC_LEN + 1 + n) return null
        val der = plain.copyOfRange(PUBLIC_LEN + 1, PUBLIC_LEN + 1 + n)
        val json = plain.copyOfRange(PUBLIC_LEN + 1 + n, plain.size)
        return try {
            val spec = curve()
            val point = ECPoint(BigInteger(1, author.copyOfRange(1, 33)), BigInteger(1, author.copyOfRange(33, 65)))
            val key = KeyFactory.getInstance("EC").generatePublic(ECPublicKeySpec(point, spec))
            val v = java.security.Signature.getInstance("SHA256withECDSA")
            v.initVerify(key)
            v.update("commonty note v1\n".toByteArray() + id + json)
            if (!v.verify(der)) return null
            Pair(hex(author), JSONObject(String(json)))
        } catch (e: Exception) {
            null
        }
    }

    // A mail preview from the mail service's push message: said, or false
    // (the app then says "New mail" as before)
    fun mail(context: Context, sealed: ByteArray): Boolean {
        val store = read(context) ?: return false
        if (!on(store, "mail")) return false
        val plain = open(unhex(store.getString("secret")), unhex(store.getString("public")), "mail", sealed) ?: return false
        val note = try { JSONObject(String(plain)) } catch (e: Exception) { return false }
        if (note.optString("service") != "mail") return false
        val (title, text) = words(note, null, "") ?: return false
        show(context, "mail", "New mail", title, text, "New mail", note.optString("id").takeIf { MAIL.matches(it) }?.let { Mail(it, note.optBoolean("reply"), false) })
        android.util.Log.i("Commonty", "notify: a mail preview said")
        return true
    }

    // A shared space's preview from an FCM wake (`n`): said, or false
    fun wake(context: Context, b64: String): Boolean {
        val store = read(context) ?: return false
        val sealed = try { Base64.decode(b64, Base64.DEFAULT) } catch (e: Exception) { return false }
        val inner = open(unhex(store.getString("secret")), unhex(store.getString("public")), "wake", sealed) ?: return false
        if (inner.size < ID_LEN + PUBLIC_LEN + 16) return false
        val id = inner.copyOfRange(0, ID_LEN)
        val previews = store.optJSONArray("previews") ?: return false
        for (i in 0 until previews.length()) {
            val p = previews.getJSONObject(i)
            if (!unhex(p.getString("id")).contentEquals(id)) continue
            // its news is turned off (notify.rs): nothing is said of it
            if (p.optBoolean("quiet")) return true
            val service = p.optString("service")
            if (!on(store, service)) return false
            val plain = open(unhex(p.getString("secret")), unhex(p.getString("public")), "preview", inner.copyOfRange(ID_LEN, inner.size)) ?: return false
            // unsigned, or signed by no one: not said; signed by a key the
            // album's own record does not name: "Someone"
            val (by, note) = signedBy(id, plain) ?: return false
            if (note.optString("service") != service) return false
            val authors = p.optJSONObject("authors")
            val author = if (authors != null && authors.has(by)) authors.optString(by).take(64) else null
            val (title, text) = words(note, author, p.optString("name").take(64)) ?: return false
            show(context, "activity", "Something new", title, text, "Something new")
            android.util.Log.i("Commonty", "notify: a $service preview said")
            return true
        }
        return false
    }

    // A mail its notice can act on: whether it can be answered, and whether
    // the app is unlocked and archives it with no window
    private class Mail(val id: String, val reply: Boolean, val here: Boolean)

    // One mail that came while the app is unlocked off the screen
    fun unlocked(context: Context, id: String, who: String, subject: String, reply: Boolean) =
        show(context, "mail", "New mail", "New mail from $who", subject, "New mail", Mail(id, reply, true))

    // its notice goes
    fun done(context: Context, id: String) = NotificationManagerCompat.from(context).cancel(id, MAIL_NOTE)

    fun unlockFirst(context: Context, id: String) =
        show(context, "mail", "New mail", "Unlock Commonty to archive this email", "", "New mail", Mail(id, false, false))

    // What a notice's button does. Unlocked off the screen Archive needs no
    // window; everything else opens the app, which asks who it is first
    private fun act(context: Context, id: String, act: String, here: Boolean): PendingIntent {
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        // (extras do not tell two intents apart: the data does)
        val at = android.net.Uri.parse("commonty://mail/$act/$id")
        if (here) return PendingIntent.getBroadcast(context, 0, Intent(context, Phone.NoteArchive::class.java).setData(at).putExtra(ID, id).putExtra(ACT, act), flags)
        val open = Intent(context, MainActivity::class.java).setData(at).putExtra(ID, id).putExtra(ACT, act)
        return PendingIntent.getActivity(context, 0, open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP), flags)
    }

    // the phone asks to be unlocked before either
    private fun button(context: Context, words: String, id: String, act: String, here: Boolean): NotificationCompat.Action =
        NotificationCompat.Action.Builder(0, words, act(context, id, act, here)).setAuthenticationRequired(true).build()

    // The words, private on the lock screen where the person asked the
    // phone to hide what notifications say; their public version is the topic
    private fun show(context: Context, channel: String, channelName: String, title: String, text: String, public: String, mail: Mail? = null) {
        if (Build.VERSION.SDK_INT >= 26) {
            val c = NotificationChannel(channel, channelName, NotificationManager.IMPORTANCE_DEFAULT)
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(c)
        }
        val open = if (mail != null) act(context, mail.id, "open", false) else PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val publicNote = NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle("Commonty")
            .setContentText(public)
            .build()
        val b = NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle(title)
            .setContentIntent(open)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(publicNote)
        if (text.isNotEmpty()) b.setContentText(text)
        if (mail != null) {
            b.addAction(button(context, "Archive", mail.id, "archive", mail.here))
            if (mail.reply) b.addAction(button(context, "Reply", mail.id, "reply", false))
        }
        try {
            if (mail != null) {
                NotificationManagerCompat.from(context).notify(mail.id, MAIL_NOTE, b.build())
                return
            }
            // one notification a preview: a later one does not take an earlier's place
            val id = 1000 + (MessageDigest.getInstance("SHA-256").digest((title + text).toByteArray())[0].toInt() and 0xff)
            NotificationManagerCompat.from(context).notify(id, b.build())
        } catch (e: SecurityException) {
            android.util.Log.w("Commonty", "notify: notifications are off")
        }
    }
}

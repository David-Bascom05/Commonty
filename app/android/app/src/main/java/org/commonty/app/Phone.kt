// What the app asks of the phone, called from Rust (app/tauri/src/android.rs)
// on a background thread: each call waits for the system and answers JSON,
// {"error": "..."} when it did not happen, so Rust never sees a Java exception.
// The window never reaches these: Rust calls them for its own commands.
package org.commonty.app

import android.provider.DocumentsContract
import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.DocumentsContract.Document
import android.provider.Settings
import android.util.Log
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import org.json.JSONObject
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

object Phone {
    private const val TAG = "Commonty"
    private const val WAIT_SECONDS = 300L
    private const val MOST_FILES = 20_000 // of a folder picked, as Import takes
    private const val MAIL_CHANNEL = "mail"
    private const val MAIL_NOTE = 1
    private const val APP_NOTE = 40
    private const val NOTE_KEY = "org.commonty.note"
    private val keys = AtomicInteger()

    private fun failure(why: String?): String = JSONObject().put("error", why ?: "it did not happen").toString()

    private fun ok(): String = JSONObject().put("ok", true).toString()

    // One activity result, waited for: the launcher is registered for this
    // call only and let go after
    private fun <I, O> ask(
        contract: androidx.activity.result.contract.ActivityResultContract<I, O>,
        input: I,
    ): Result<O> {
        val activity = MainActivity.activity() ?: return Result.failure(IllegalStateException("no window to ask in"))
        val done = CountDownLatch(1)
        var out: Result<O> = Result.failure(IllegalStateException("no answer"))
        activity.runOnUiThread {
            try {
                var launcher: androidx.activity.result.ActivityResultLauncher<I>? = null
                launcher = activity.activityResultRegistry.register("commonty-${keys.incrementAndGet()}", contract) { o ->
                    out = Result.success(o)
                    launcher?.unregister()
                    done.countDown()
                }
                launcher.launch(input)
            } catch (e: Exception) {
                out = Result.failure(e)
                done.countDown()
            }
        }
        if (!done.await(WAIT_SECONDS, TimeUnit.SECONDS)) return Result.failure(IllegalStateException("no answer in time"))
        return out
    }

    // The private networks through the system: the person's consent (the
    // system's own dialog, once), then the VPN interface; {"fd": n}
    @JvmStatic
    fun vpnStart(context: Context, config: String): String {
        val consent = android.net.VpnService.prepare(context)
        if (consent != null) {
            val r = ask(androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult(), consent)
            if (r.getOrNull()?.resultCode != android.app.Activity.RESULT_OK) return failure("not approved")
        }
        val fd = PrivnetVpn.start(context, config)
        return if (fd < 0) failure("the VPN interface was not made") else JSONObject().put("fd", fd).toString()
    }

    @JvmStatic
    fun vpnStop(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        PrivnetVpn.stop(context)
        return ok()
    }

    // The add-a-device code, read from the new device's screen with the camera
    @JvmStatic
    fun scan(context: Context, prompt: String): String {
        val options = ScanOptions()
            .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
            .setPrompt(prompt)
            .setBeepEnabled(false)
            .setOrientationLocked(false)
        return ask(ScanContract(), options).fold(
            { r -> r.contents?.let { JSONObject().put("text", it).toString() } ?: failure("nothing was scanned") },
            { e -> failure(e.message) },
        )
    }

    // Android's own screen for setting a screen lock, without which the
    // device key cannot be made
    @JvmStatic
    fun lockSettings(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val activity = MainActivity.activity() ?: return failure("no window to ask in")
        return try {
            activity.startActivity(Intent(android.app.admin.DevicePolicyManager.ACTION_SET_NEW_PASSWORD))
            ok()
        } catch (e: Exception) {
            Log.w(TAG, "screen lock: no settings screen: ${e.message}")
            failure("Open Android's settings and set a screen lock under Security.")
        }
    }

    // What the phone calls itself, to tell the person who is asking to join
    @JvmStatic
    fun model(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String =
        JSONObject().put("text", android.os.Build.MODEL ?: "phone").toString()

    // A commonty.org/add link the app was opened with (a camera app read the
    // code): kept in memory until the window takes it, once
    @Volatile
    private var link: String? = null

    // What mails' notices were pressed for: {id, act}. Each waits here until
    // the app asks, which keeps it until it is done (presses.rs)
    private class Note(val id: String, val act: String, val at: Long)

    private val notes = ArrayList<Note>()
    private val archives = ArrayList<Note>()

    private fun press(list: ArrayList<Note>, n: Note) {
        synchronized(list) { list.add(n) }
    }

    // all of them, each once, with how long ago it was pressed
    private fun pressed(list: ArrayList<Note>): String {
        val all = org.json.JSONArray()
        synchronized(list) {
            list.forEach { all.put(JSONObject().put("id", it.id).put("act", it.act).put("ago", SystemClock.elapsedRealtime() - it.at)) }
            list.clear()
        }
        return JSONObject().put("notes", all).toString()
    }

    // what an intent of the notice's says; another app can send one too, but
    // knows no message's id, and Rust checks the shape of it again
    private fun noted(intent: Intent?): Note? {
        val id = intent?.getStringExtra(Notify.ID) ?: return null
        return Note(id, intent.getStringExtra(Notify.ACT) ?: "open", SystemClock.elapsedRealtime())
    }

    @JvmStatic
    fun openedNotes(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String = pressed(notes)

    // Archive pressed in the notice of an app unlocked off the screen: Rust
    // asks each second, as for a push
    @JvmStatic
    fun archivedNotes(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String = pressed(archives)

    // locked meanwhile, or ended: only the app itself can ask who it is, and
    // a notice's button may not open it. The notice stays and says so
    class NoteArchive : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val n = noted(intent) ?: return
            if (unlocked) {
                press(archives, n)
                Notify.done(context, n.id)
            } else {
                Notify.unlockFirst(context, n.id)
            }
        }
    }

    fun opened(intent: Intent?) {
        noted(intent)?.let {
            press(notes, it)
            // taken once: the activity made anew comes with the same intent
            intent?.removeExtra(Notify.ID)
            return
        }
        intent?.getStringExtra(NOTE_KEY)?.let { note = it }
        val data = intent?.takeIf { it.action == Intent.ACTION_VIEW }?.data ?: return
        val add = (data.scheme == "https" && data.host == "commonty.org" && data.path == "/add") ||
            (data.scheme == "commonty" && data.host == "add")
        if (add) link = data.toString()
    }

    @JvmStatic
    fun openedLink(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val l = link
        link = null
        return if (l == null) ok() else JSONObject().put("text", l).toString()
    }

    // An attachment, saved where the person picks in the system's dialog;
    // the app learns no path, and keeps no copy
    @JvmStatic
    fun save(context: Context, name: String, mime: String, bytes: ByteArray): String {
        val uri = ask(ActivityResultContracts.CreateDocument(mime), name).getOrElse { return failure(it.message) }
            ?: return failure("not saved")
        return try {
            context.contentResolver.openOutputStream(uri, "wt")?.use { it.write(bytes) } ?: return failure("could not write there")
            saved = uri to mime
            ok()
        } catch (e: Exception) {
            failure(e.message)
        }
    }

    // the file written last, and what it is
    @Volatile
    private var saved: Pair<Uri, String>? = null

    // It, in the app the person opens such files with
    @JvmStatic
    fun openSaved(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val (uri, mime) = saved ?: return failure("Nothing was saved yet")
        val activity = MainActivity.activity() ?: return failure("no window to open it from")
        return try {
            activity.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
            ok()
        } catch (_: android.content.ActivityNotFoundException) {
            failure("No app on this phone opens this kind of file")
        }
    }

    // Files the person picks in the system's dialog: where each is, and what
    // its provider says of it. Only Rust sees the places, not the window
    @JvmStatic
    fun pickFiles(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val uris = ask(ActivityResultContracts.OpenMultipleDocuments(), arrayOf("*/*")).getOrElse { return failure(it.message) }
        val files = org.json.JSONArray()
        for (uri in uris) {
            val file = JSONObject().put("uri", uri.toString()).put("name", "file")
            // one its provider says nothing of is still opened by its place
            try {
                context.contentResolver.query(uri, null, null, null, null)?.use { c ->
                    if (!c.moveToFirst()) return@use
                    fun at(column: String) = c.getColumnIndex(column).takeIf { it >= 0 && !c.isNull(it) }
                    at(android.provider.OpenableColumns.DISPLAY_NAME)?.let { file.put("name", c.getString(it)) }
                    at(android.provider.OpenableColumns.SIZE)?.let { file.put("size", c.getLong(it)) }
                    // milliseconds
                    at(android.provider.DocumentsContract.Document.COLUMN_LAST_MODIFIED)?.let { file.put("modified", c.getLong(it)) }
                }
            } catch (e: Exception) {
                Log.w(TAG, "a picked file's name was not read: ${e.message}")
            }
            files.put(file)
        }
        return JSONObject().put("files", files).toString()
    }

    // A folder the person picks: every file in it and in the folders in it, as pickFiles gives them
    @JvmStatic
    fun pickFolder(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val files = org.json.JSONArray()
        val tree = ask(ActivityResultContracts.OpenDocumentTree(), null).getOrElse { return failure(it.message) }
            ?: return JSONObject().put("files", files).toString()
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED)
        val folders = ArrayDeque(listOf(DocumentsContract.getTreeDocumentId(tree)))
        val seen = folders.toHashSet()
        while (folders.isNotEmpty() && files.length() < MOST_FILES) {
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, folders.removeFirst())
            try {
                context.contentResolver.query(children, columns, null, null, null)?.use { c ->
                    while (c.moveToNext() && files.length() < MOST_FILES) {
                        val id = c.getString(0) ?: continue
                        if (c.getString(2) == Document.MIME_TYPE_DIR) {
                            if (seen.add(id)) folders.add(id)
                        } else {
                            val file = JSONObject().put("name", c.getString(1) ?: "file").put("uri", DocumentsContract.buildDocumentUriUsingTree(tree, id).toString())
                            if (!c.isNull(3)) file.put("size", c.getLong(3))
                            if (!c.isNull(4)) file.put("modified", c.getLong(4))
                            files.put(file)
                        }
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "a folder picked: one in it could not be read: ${e.message}")
            }
        }
        return JSONObject().put("files", files).toString()
    }

    // A picked file, opened to be read: {"fd": n}, Rust's from here on
    @JvmStatic
    fun openFile(context: Context, uri: String): String =
        try {
            val fd = context.contentResolver.openFileDescriptor(Uri.parse(uri), "r")
            if (fd == null) failure("it cannot be opened") else JSONObject().put("fd", fd.detachFd()).toString()
        } catch (e: Exception) {
            failure(e.message)
        }

    // Whether the gallery may be read, and what a backup waits for (Rust:
    // photos_phone.rs). `mark` is another one when anything in it changed
    @JvmStatic
    fun galleryNow(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val net = context.getSystemService(android.net.ConnectivityManager::class.java)
        val power = context.getSystemService(android.os.BatteryManager::class.java)
        val out = JSONObject()
            .put("allowed", galleryAllowed(context))
            .put("unmetered", net.activeNetwork != null && !net.isActiveNetworkMetered)
            .put("charging", power.isCharging)
            // from Android 10 on one still being written is not listed
            .put("whole", Build.VERSION.SDK_INT >= 29)
        // photos picked one by one change no mark: listed anew each time
        if (Build.VERSION.SDK_INT >= 30 && galleryAllowed(context) == "all") {
            try {
                val volumes = android.provider.MediaStore.getExternalVolumeNames(context).sorted()
                val mark = volumes.joinToString(" ") {
                    "$it:${android.provider.MediaStore.getVersion(context, it)}:${android.provider.MediaStore.getGeneration(context, it)}"
                }
                out.put("mark", mark)
            } catch (e: Exception) {
                Log.w(TAG, "the gallery's state: ${e.message}")
            }
        }
        return out.toString()
    }

    private fun has(context: Context, permission: String) =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    private fun galleryAllowed(context: Context): String = when {
        Build.VERSION.SDK_INT < 33 -> if (has(context, Manifest.permission.READ_EXTERNAL_STORAGE)) "all" else "none"
        has(context, Manifest.permission.READ_MEDIA_IMAGES) && has(context, Manifest.permission.READ_MEDIA_VIDEO) -> "all"
        Build.VERSION.SDK_INT >= 34 && has(context, Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED) -> "some"
        // one of the two
        has(context, Manifest.permission.READ_MEDIA_IMAGES) || has(context, Manifest.permission.READ_MEDIA_VIDEO) -> "some"
        else -> "none"
    }

    // The person is asked; "settings": in the phone's own settings, as
    // Android does not ask a third time. What they said, galleryNow tells
    @JvmStatic
    fun galleryAsk(context: Context, where: String): String {
        if (galleryAllowed(context) == "all") return ok()
        if (where == "settings") {
            val activity = MainActivity.activity() ?: return failure("no window to ask in")
            return try {
                activity.startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}")),
                )
                ok()
            } catch (e: Exception) {
                failure(e.message)
            }
        }
        val wanted = mutableListOf<String>()
        if (Build.VERSION.SDK_INT >= 33) {
            wanted += Manifest.permission.READ_MEDIA_IMAGES
            wanted += Manifest.permission.READ_MEDIA_VIDEO
        } else {
            wanted += Manifest.permission.READ_EXTERNAL_STORAGE
        }
        if (Build.VERSION.SDK_INT >= 34) wanted += Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED
        if (Build.VERSION.SDK_INT >= 29) wanted += Manifest.permission.ACCESS_MEDIA_LOCATION
        return ask(ActivityResultContracts.RequestMultiplePermissions(), wanted.toTypedArray()).fold({ ok() }, { failure(it.message) })
    }

    // Every photo and video of the gallery, the newest first:
    // {"files": [[uri, folder, name, size, seconds], ..]}. One being written
    // by a camera is not listed yet
    @JvmStatic
    fun gallery(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val files = org.json.JSONArray()
        val media = android.provider.MediaStore.Files.getContentUri("external")
        val id = android.provider.BaseColumns._ID
        val name = android.provider.MediaStore.MediaColumns.DISPLAY_NAME
        val size = android.provider.MediaStore.MediaColumns.SIZE
        val modified = android.provider.MediaStore.MediaColumns.DATE_MODIFIED
        val type = android.provider.MediaStore.Files.FileColumns.MEDIA_TYPE
        val image = android.provider.MediaStore.Files.FileColumns.MEDIA_TYPE_IMAGE
        val video = android.provider.MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO
        val scoped = Build.VERSION.SDK_INT >= 29
        @Suppress("DEPRECATION")
        val where = if (scoped) android.provider.MediaStore.MediaColumns.RELATIVE_PATH else android.provider.MediaStore.MediaColumns.DATA
        val columns = mutableListOf(id, name, size, modified, type, where)
        if (scoped) columns += android.provider.MediaStore.MediaColumns.VOLUME_NAME
        return try {
            val order = "$modified DESC, $id DESC"
            context.contentResolver.query(media, columns.toTypedArray(), "$type IN ($image, $video)", null, order)?.use { c ->
                while (c.moveToNext()) {
                    val base = if (c.getInt(4) == video) {
                        android.provider.MediaStore.Video.Media.EXTERNAL_CONTENT_URI
                    } else {
                        android.provider.MediaStore.Images.Media.EXTERNAL_CONTENT_URI
                    }
                    var folder = c.getString(5) ?: ""
                    if (scoped) {
                        // a card's folders apart from the phone's own
                        val volume = c.getString(6) ?: ""
                        if (volume != "" && volume != "external_primary") folder = "$volume/$folder"
                    } else {
                        @Suppress("DEPRECATION")
                        folder = folder.removePrefix("${android.os.Environment.getExternalStorageDirectory()}/").substringBeforeLast('/', "")
                    }
                    files.put(
                        org.json.JSONArray()
                            .put(android.content.ContentUris.withAppendedId(base, c.getLong(0)).toString())
                            .put(folder).put(c.getString(1) ?: continue).put(c.getLong(2)).put(c.getLong(3)),
                    )
                }
            } ?: return failure("the gallery did not answer")
            JSONObject().put("files", files).toString()
        } catch (e: Exception) {
            failure(e.message)
        }
    }

    // One of them, byte for byte: with the place it was taken where the
    // person allowed that, as Android else blanks it out
    @JvmStatic
    fun galleryOpen(context: Context, uri: String): String {
        if (Build.VERSION.SDK_INT >= 29 && has(context, Manifest.permission.ACCESS_MEDIA_LOCATION)) {
            try {
                val whole = android.provider.MediaStore.setRequireOriginal(Uri.parse(uri))
                val fd = context.contentResolver.openFileDescriptor(whole, "r")
                if (fd != null) return JSONObject().put("fd", fd.detachFd()).toString()
            } catch (e: Exception) {
                Log.w(TAG, "a photo's original: ${e.message}")
            }
        }
        return openFile(context, uri)
    }

    // "New mail", without who or what: the lock screen may show it
    @JvmStatic
    fun notifyMail(context: Context, said: String): String {
        val mail = try { JSONObject(said) } catch (e: Exception) { return failure(e.message) }
        val count = mail.optInt("count")
        val manager = NotificationManagerCompat.from(context)
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            val granted = ask(ActivityResultContracts.RequestPermission(), Manifest.permission.POST_NOTIFICATIONS).getOrDefault(false)
            if (!granted) return failure("notifications are off")
        }
        if (mail.has("id")) {
            Notify.unlocked(context, mail.getString("id"), mail.optString("who").take(64), mail.optString("subject").take(120), mail.optBoolean("reply"))
            return ok()
        }
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(MAIL_CHANNEL, "New mail", NotificationManager.IMPORTANCE_DEFAULT)
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
        val open = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val text = if (count == 1) "1 new message" else "$count new messages"
        val note = NotificationCompat.Builder(context, MAIL_CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle("Commonty")
            .setContentText(text)
            .setContentIntent(open)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .build()
        return try {
            manager.notify(MAIL_NOTE, note)
            ok()
        } catch (e: SecurityException) {
            failure(e.message)
        }
    }

    // The key of the notification last pressed, until the window takes it.
    // It names what to open to this run of the app only
    @Volatile
    private var note: String? = null

    @JvmStatic
    fun notePressed(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val key = note
        note = null
        return if (key == null) ok() else JSONObject().put("key", key).toString()
    }

    // What an app says (app/shared/notify): each app a channel of its own, so
    // the phone's settings turn it off too. A locked phone shows which app, no more
    @JvmStatic
    fun note(context: Context, json: String): String {
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            return failure("notifications are off")
        }
        val n = JSONObject(json)
        val key = n.getString("key")
        val name = n.getString("name")
        val channel = "app-" + n.getString("app")
        if (Build.VERSION.SDK_INT >= 26) {
            context.getSystemService(NotificationManager::class.java)
                .createNotificationChannel(NotificationChannel(channel, name, NotificationManager.IMPORTANCE_DEFAULT))
        }
        // two intents that differ only in what they carry are one to Android: the key tells them apart
        val open = PendingIntent.getActivity(
            context,
            key.hashCode(),
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP).putExtra(NOTE_KEY, key),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val plain = NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle(name)
            .setContentText("Something new")
            .build()
        val shown = NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setSubText(name)
            .setContentTitle(n.getString("title"))
            .setContentText(n.getString("text"))
            .setStyle(NotificationCompat.BigTextStyle().bigText(n.getString("text")))
            .setContentIntent(open)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(plain)
            .build()
        return try {
            NotificationManagerCompat.from(context).notify(key, APP_NOTE, shown)
            ok()
        } catch (e: SecurityException) {
            failure(e.message)
        }
    }

    @JvmStatic
    fun notesTaken(context: Context, json: String): String {
        val keys = org.json.JSONArray(json)
        val manager = NotificationManagerCompat.from(context)
        for (i in 0 until keys.length()) manager.cancel(keys.getString(i), APP_NOTE)
        return ok()
    }

    // Asked once a run, at an unlock (the app is in front then): "new mail"
    // and the unlocked notice need it from Android 13
    @Volatile
    private var askedNotifications = false

    private fun askNotifications(context: Context) {
        if (Build.VERSION.SDK_INT < 33 || askedNotifications) return
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        askedNotifications = true
        Thread { ask(ActivityResultContracts.RequestPermission(), Manifest.permission.POST_NOTIFICATIONS) }.start()
    }

    // The person, checked by the phone itself (Presence.kt)
    @JvmStatic
    fun confirmPresence(context: Context, reason: String): String =
        Presence.confirm(context, reason).fold({ ok() }, { failure(it.message ?: "not confirmed") })

    // The push distributor asked for an address (Push.kt), and the address it gave
    @JvmStatic
    fun pushRegister(context: Context, vapid: String): String {
        return try {
            Push.register(context, vapid)
            ok()
        } catch (e: Exception) {
            failure(e.message)
        }
    }

    @JvmStatic
    fun pushAddress(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String = Push.address(context).toString()

    // This phone's FCM token for the live change feed (Fcm.kt), `config`
    // fleet.json's `fcm`; {} without one
    @JvmStatic
    fun fcmToken(context: Context, config: String): String {
        val t = Fcm.token(context, config) ?: return JSONObject().toString()
        return JSONObject().put("token", t).toString()
    }

    // An FCM wake the unlocked app has not taken yet; taken by asking
    @JvmStatic
    fun pushWoken(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val w = Fcm.woken
        Fcm.woken = false
        return JSONObject().put("woken", w).toString()
    }

    // A wake as FCM gives one, with the data's `n` (a sealed preview) or
    // none, for the emulator test (debuggable builds only)
    @JvmStatic
    fun pushTestWake(context: Context, preview: String): String {
        if (context.applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE == 0) return failure("not a test build")
        Fcm.wake(context, preview)
        return ok()
    }

    // The notify-only key's store (Notify.kt): kept by the unlocked app, an
    // empty text forgets it; read back as it was kept, {} for none
    @JvmStatic
    fun notifyKeep(context: Context, json: String): String {
        return try {
            Notify.keep(context, json)
            ok()
        } catch (e: Exception) {
            failure(e.message)
        }
    }

    @JvmStatic
    fun notifyRead(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String =
        (Notify.read(context) ?: JSONObject()).toString()

    // Whether the app's activity is on the screen (MainActivity tells)
    @Volatile
    var front = false

    @JvmStatic
    fun inFront(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String =
        JSONObject().put("front", front).toString()

    // Unlocked: the foreground service runs, so the app goes on off the
    // screen; locked: it stops, and the phone may stop the app
    // The phone locked, or its screen off: the app locks at once (Rust asks
    // each second)
    @JvmStatic
    fun phoneLocked(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val keyguard = context.getSystemService(android.app.KeyguardManager::class.java)
        val power = context.getSystemService(android.os.PowerManager::class.java)
        val locked = keyguard.isKeyguardLocked || !power.isInteractive
        return JSONObject().put("locked", locked).toString()
    }

    // Music's controls (Media.kt): the queue's songs, a cover of theirs, and
    // a look at the player when something of it changed
    @JvmStatic
    fun mediaQueue(context: Context, songs: String): String =
        try {
            JSONObject().put("have", Media.queue(context, songs)).toString()
        } catch (e: Exception) {
            failure(e.message)
        }

    @JvmStatic
    fun mediaCover(context: Context, art: String, @Suppress("UNUSED_PARAMETER") mime: String, bytes: ByteArray): String {
        Media.cover(context, art, bytes)
        return ok()
    }

    @JvmStatic
    fun mediaLook(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        Media.look(context)
        return JSONObject().put("told", Media.songs.isNotEmpty()).toString()
    }

    // Whether the network now counts what is used: what is kept on the phone
    // waits for another, unless the person allows it (here.rs)
    @JvmStatic
    fun metered(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val network = context.getSystemService(android.net.ConnectivityManager::class.java)
        return JSONObject().put("metered", network.isActiveNetworkMetered).toString()
    }

    // The app closes itself (hooks.rs, end_app). The window goes first: a
    // process that ends with one in front is started again by the system
    @JvmStatic
    fun leave(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        context.stopService(Intent(context, UnlockedService::class.java))
        context.stopService(Intent(context, MediaService::class.java))
        MainActivity.activity()?.let { a ->
            val gone = java.util.concurrent.CountDownLatch(1)
            a.runOnUiThread {
                a.finishAndRemoveTask()
                gone.countDown()
            }
            gone.await(1, java.util.concurrent.TimeUnit.SECONDS)
        }
        android.os.Process.killProcess(android.os.Process.myPid())
        return ok()
    }

    // Unlocked: the window is kept out of recents' snapshots and screenshots
    @Volatile
    var unlocked = false
        private set

    fun secure(activity: android.app.Activity) {
        val flag = android.view.WindowManager.LayoutParams.FLAG_SECURE
        if (unlocked) activity.window.addFlags(flag) else activity.window.clearFlags(flag)
    }

    @JvmStatic
    fun setUnlocked(context: Context, now: String): String {
        unlocked = now == "true"
        MainActivity.activity()?.let { a -> a.runOnUiThread { secure(a) } }
        val service = Intent(context, UnlockedService::class.java)
        if (now == "true") askNotifications(context)
        return try {
            if (now == "true") ContextCompat.startForegroundService(context, service) else context.stopService(service)
            ok()
        } catch (e: Exception) {
            failure(e.message)
        }
    }

    // Whether the microphone may be used; the person is asked, until Android
    // no longer does after refusals
    @JvmStatic
    fun translateAsk(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        if (!front) return failure("Open Commonty to start translating.")
        val may = ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED ||
            ask(ActivityResultContracts.RequestPermission(), Manifest.permission.RECORD_AUDIO).getOrDefault(false)
        return if (may) ok() else failure("Allow the microphone to translate.")
    }

    // This app's page in the phone's settings, where a refused permission is allowed
    @JvmStatic
    fun appSettings(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String = try {
        context.startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        ok()
    } catch (e: Exception) {
        failure(e.message)
    }

    // The translator's microphone (TranslateService.kt): opened only with the
    // app in front, once allowed (translateAsk); the screen kept on while it runs
    @JvmStatic
    fun translateMic(context: Context, mode: String): String {
        val service = Intent(context, TranslateService::class.java)
        if (mode == "off") {
            context.stopService(service)
            return ok()
        }
        val open = JSONObject(mode)
        service.putExtra(TranslateService.ECHO, open.getBoolean("echo")).putExtra(TranslateService.TALK, open.getLong("talk"))
        if (!front) return failure("Open Commonty to start translating.")
        askNotifications(context)
        return try {
            ContextCompat.startForegroundService(context, service)
            MainActivity.activity()?.let { a -> a.runOnUiThread { awake(a, true) } }
            ok()
        } catch (e: Exception) {
            failure(e.message)
        }
    }

    // The translator's files picked by hand: of the folder the person picks,
    // each listed name is copied into the app's folder as `<name>.picked`, no
    // further than its listed size (and one byte, so a longer one is seen).
    // Rust checks each hash before it counts
    @JvmStatic
    fun translateFolder(context: Context, wanted: String): String {
        val ask = JSONObject(wanted)
        val into = java.io.File(ask.getString("into"))
        val files = ask.getJSONArray("files")
        val sizes = (0 until files.length()).associate { i -> files.getJSONObject(i).let { it.getString("name") to it.getLong("size") } }
        val tree = ask(ActivityResultContracts.OpenDocumentTree(), null as android.net.Uri?).getOrElse { return failure(it.message) }
            ?: return JSONObject().put("picked", false).toString()
        return try {
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
            val columns = arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            context.contentResolver.query(children, columns, null, null, null)?.use { found ->
                while (found.moveToNext()) {
                    val name = found.getString(1)
                    val size = sizes[name] ?: continue
                    val from = DocumentsContract.buildDocumentUriUsingTree(tree, found.getString(0))
                    context.contentResolver.openInputStream(from)?.use { input ->
                        java.io.File(into, "$name.picked").outputStream().use { out ->
                            val part = ByteArray(1 shl 20)
                            var left = size + 1
                            while (left > 0) {
                                val n = input.read(part, 0, minOf(left, part.size.toLong()).toInt())
                                if (n < 0) break
                                out.write(part, 0, n)
                                left -= n
                            }
                        }
                    }
                }
            }
            JSONObject().put("picked", true).toString()
        } catch (e: Exception) {
            failure(e.message)
        }
    }

    // the translator's voice (TranslateVoice.kt)
    @JvmStatic
    fun voiceState(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String = TranslateVoice.state(context).toString()

    @JvmStatic
    fun voiceSay(context: Context, utterance: String): String {
        val u = JSONObject(utterance)
        TranslateVoice.say(context, u.getLong("id"), u.getString("text"), u.getString("lang"), u.getString("out"), u.getInt("speed"))
        return ok()
    }

    @JvmStatic
    fun voicePace(@Suppress("UNUSED_PARAMETER") context: Context, pace: String): String {
        val p = JSONObject(pace)
        TranslateVoice.pace(p.getLong("id"), p.getInt("speed"))
        return ok()
    }

    @JvmStatic
    fun voiceHush(@Suppress("UNUSED_PARAMETER") context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        TranslateVoice.hush()
        return ok()
    }

    @JvmStatic
    fun voiceSettings(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String =
        try {
            TranslateVoice.settings(context)
            ok()
        } catch (e: Exception) {
            failure("This phone has no voice settings to open.")
        }

    fun awake(activity: android.app.Activity, on: Boolean) {
        val flag = android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        if (on) activity.window.addFlags(flag) else activity.window.clearFlags(flag)
    }

    @JvmStatic
    fun memory(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val info = android.app.ActivityManager.MemoryInfo()
        context.getSystemService(android.app.ActivityManager::class.java).getMemoryInfo(info)
        return JSONObject().put("total", info.totalMem).put("short", info.lowMemory).toString()
    }

    // what the battery has left, in percent, and whether it is on a charger
    @JvmStatic
    fun battery(context: Context, @Suppress("UNUSED_PARAMETER") unused: String): String {
        val now = context.registerReceiver(null, android.content.IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return "{}"
        val level = now.getIntExtra(android.os.BatteryManager.EXTRA_LEVEL, -1)
        val scale = now.getIntExtra(android.os.BatteryManager.EXTRA_SCALE, 0)
        if (level < 0 || scale <= 0) return "{}"
        return JSONObject().put("left", level * 100 / scale).put("plugged", now.getIntExtra(android.os.BatteryManager.EXTRA_PLUGGED, 0) != 0).toString()
    }

    // The update Rust checked against the release key, waiting to be put in
    // front of the person: the system's installer asks them to confirm, once
    // the app is in front; once a check, not again until the next
    @Volatile
    private var update: String? = null

    @Volatile
    private var asked = false

    @JvmStatic
    fun offerUpdate(context: Context, path: String): String {
        update = path
        asked = false
        MainActivity.activity()?.let { a -> a.runOnUiThread { resumed(a) } }
        return ok()
    }

    // sent to the "install unknown apps" setting once a run
    @Volatile
    private var sentToSetting = false

    fun resumed(activity: MainActivity) {
        val path = update ?: return
        if (asked) return
        if (!activity.packageManager.canRequestPackageInstalls()) {
            // the person lets Commonty install its own updates, once; checked
            // again when they come back
            if (sentToSetting) return
            sentToSetting = true
            try {
                activity.startActivity(
                    Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${activity.packageName}")),
                )
            } catch (e: Exception) {
                Log.w(TAG, "update: no settings screen: ${e.message}")
            }
            return
        }
        asked = true
        val context = activity.applicationContext
        Thread { install(context, path) }.start()
    }

    private fun install(context: Context, path: String) {
        val file = File(path)
        val installer = context.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        // only this app: a package by any other name is refused
        params.setAppPackageName(context.packageName)
        if (Build.VERSION.SDK_INT >= 31) {
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
        }
        try {
            val id = installer.createSession(params)
            installer.openSession(id).use { session ->
                file.inputStream().use { input ->
                    session.openWrite("commonty.apk", 0, file.length()).use { out ->
                        input.copyTo(out)
                        session.fsync(out)
                    }
                }
                val done = Intent(context, InstallResult::class.java).setPackage(context.packageName)
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                session.commit(PendingIntent.getBroadcast(context, id, done, flags).intentSender)
            }
        } catch (e: Exception) {
            Log.w(TAG, "update: not installed: ${e.message}")
        }
    }

    class InstallResult : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
                PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                    @Suppress("DEPRECATION")
                    val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                    confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    context.startActivity(confirm)
                }
                PackageInstaller.STATUS_SUCCESS -> Log.i(TAG, "update: installed")
                else -> {
                    // passed over: asked again at the next check (6 hours) or start
                    Log.w(TAG, "update: not installed ($status): ${intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)}")
                }
            }
        }
    }
}

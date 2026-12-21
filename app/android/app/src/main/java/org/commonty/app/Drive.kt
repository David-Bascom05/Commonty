// The drive's way into Rust (app/tauri/src/drive/android.rs) and back:
// DriveProvider.kt's calls answered there as JSON, reads and writes of the
// proxy file descriptors by handle, and notifyChange when a sync or the
// lock changed what is listed. The library is loaded here too: Android may
// start the process for the provider alone, before the app's window.
package org.commonty.app

import android.content.Context
import android.provider.DocumentsContract
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

object Drive {
    const val AUTHORITY = "org.commonty.app.drive"
    const val ROOT = "root"

    @Volatile
    var context: Context? = null
    private val loaded = AtomicBoolean(false)

    fun init(c: Context) {
        context = c.applicationContext
        if (loaded.compareAndSet(false, true)) {
            System.loadLibrary("commonty_app")
            nativeInit()
        }
    }

    // One call, its answer: {"error": kind, "why": ...} when refused
    fun call(op: String, args: JSONObject, uid: Int, packages: String): JSONObject =
        JSONObject(nativeCall(op, args.toString(), uid, packages))

    @JvmStatic external fun nativeInit()

    @JvmStatic external fun nativeCall(op: String, args: String, uid: Int, packages: String): String

    @JvmStatic external fun nativeRead(fh: Long, offset: Long, size: Int, into: ByteArray): Int

    @JvmStatic external fun nativeWrite(fh: Long, offset: Long, size: Int, from: ByteArray): Int

    @JvmStatic external fun nativeSize(fh: Long): Long

    @JvmStatic external fun nativeFsync(fh: Long): Int

    @JvmStatic external fun nativeRelease(fh: Long)

    @JvmStatic external fun nativeCheck(args: String): String

    // What changed, from Rust's worker: the roots (locked, unlocked, the
    // switch) and each folder whose listing differs
    @JvmStatic
    fun changed(json: String) {
        val c = context ?: return
        val said = JSONObject(json)
        val resolver = c.contentResolver
        if (said.optBoolean("roots")) {
            resolver.notifyChange(DocumentsContract.buildRootsUri(AUTHORITY), null)
            resolver.notifyChange(DocumentsContract.buildChildDocumentsUri(AUTHORITY, ROOT), null)
        }
        val folders = said.optJSONArray("folders") ?: return
        for (i in 0 until folders.length()) {
            resolver.notifyChange(DocumentsContract.buildChildDocumentsUri(AUTHORITY, folders.getString(i)), null)
        }
    }

    // The emulator test (android_check.rs): its lines
    @JvmStatic
    fun check(): String {
        val c = context ?: return "FAILED no context"
        return DriveCheck.run(c)
    }
}

// The drive's way into Rust (app/tauri/src/drive/android.rs) and back:
// DriveProvider.kt's calls answered there as JSON, reads and writes of the
// proxy file descriptors by handle, and notifyChange when a sync or the
// lock changed what is listed. The library is loaded here too, on the first
// call (a binder thread) or when the app's window starts: Android may start
// the process for the provider alone, at boot, and its main thread does
// nothing for the provider but note it.
package org.commonty.app

import android.content.Context
import android.provider.DocumentsContract
import org.json.JSONObject

object Drive {
    const val AUTHORITY = "org.commonty.app.drive"
    const val ROOT = "root"

    @Volatile
    var context: Context? = null

    // the provider, for revoking grants on documents gone
    @Volatile
    var provider: DriveProvider? = null
    @Volatile
    private var loaded = false

    // the library and its way back here, once; never on the provider's onCreate
    @Synchronized
    fun init(c: Context) {
        context = c.applicationContext
        if (!loaded) {
            System.loadLibrary("commonty_app")
            nativeInit()
            loaded = true
        }
    }

    // One call, its answer: {"error": kind, "why": ...} when refused
    fun call(op: String, args: JSONObject, uid: Int, packages: String): JSONObject {
        if (!loaded) init(context ?: throw IllegalStateException("no context"))
        return JSONObject(nativeCall(op, args.toString(), uid, packages))
    }

    @JvmStatic external fun nativeInit()

    @JvmStatic external fun nativeCall(op: String, args: String, uid: Int, packages: String): String

    @JvmStatic external fun nativeRead(fh: Long, offset: Long, size: Int, into: ByteArray): Int

    @JvmStatic external fun nativeWrite(fh: Long, offset: Long, size: Int, from: ByteArray): Int

    @JvmStatic external fun nativeSize(fh: Long): Long

    @JvmStatic external fun nativeFsync(fh: Long): Int

    @JvmStatic external fun nativeRelease(fh: Long)

    @JvmStatic external fun nativeCheck(args: String): String

    // What changed, from Rust's worker: the roots (locked, unlocked, the
    // switch), each folder whose listing differs, and the documents gone
    // with their files, whose grants no app keeps
    @JvmStatic
    fun changed(json: String) {
        val c = context ?: return
        val said = JSONObject(json)
        val revoked = said.optJSONArray("revoked")
        if (revoked != null) {
            for (i in 0 until revoked.length()) provider?.revoke(revoked.getString(i))
        }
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

// Commonty in the Files app and every app's file picker
// (docs/design/files-drive.md): a DocumentsProvider in the app's own
// process. Only the system may call it (MANAGE_DOCUMENTS, in the manifest):
// apps get only the documents the person picks, through the system. Every
// answer comes from Rust (app/tauri/src/drive/provider.rs): listings from
// what the device holds, with no write, delete, rename or create flags
// below Write; files through proxy file descriptors read and written on
// the drive's own handler thread, never the main one. Locked, opening asks
// to unlock (AuthenticationRequiredException with the unlock screen); a file
// not on this device while no box answers fails at once with the reason.
// Platform API only.
package org.commonty.app

import android.app.AuthenticationRequiredException
import android.app.PendingIntent
import android.content.Intent
import android.content.res.AssetFileDescriptor
import android.database.Cursor
import android.database.MatrixCursor
import android.graphics.Point
import android.media.ExifInterface
import android.os.Binder
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.os.ProxyFileDescriptorCallback
import android.os.storage.StorageManager
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import android.system.ErrnoException
import android.webkit.MimeTypeMap
import org.json.JSONObject
import java.io.FileNotFoundException

class DriveProvider : DocumentsProvider() {
    private lateinit var handler: Handler

    override fun onCreate(): Boolean {
        // nothing loaded here: the first call loads the library, off the main thread
        Drive.context = (context ?: return false).applicationContext
        Drive.provider = this
        val thread = HandlerThread("commonty-drive").apply { start() }
        handler = Handler(thread.looper)
        return true
    }

    // The calling app as the system knows it: its uid, and the packages the
    // system gives for that uid. Never a name the caller supplies
    private fun caller(): Pair<Int, String> {
        val uid = Binder.getCallingUid()
        val packages = context?.packageManager?.getPackagesForUid(uid)?.sorted()?.joinToString(",") ?: ""
        return uid to packages
    }

    private fun unlock(): PendingIntent {
        val c = context!!
        val open = Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        return PendingIntent.getActivity(c, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    private fun refused(kind: String, why: String): Exception = when (kind) {
        "locked" -> AuthenticationRequiredException(SecurityException(why), unlock())
        "readOnly" -> UnsupportedOperationException(why)
        else -> FileNotFoundException(why)
    }

    // One call to Rust: its answer, or the refusal thrown as the system expects it
    private fun ask(op: String, args: JSONObject): JSONObject {
        val (uid, packages) = caller()
        val a = Drive.call(op, args, uid, packages)
        val error = a.optString("error")
        if (error.isNotEmpty()) throw refused(error, a.optString("why"))
        return a
    }

    // A document gone with its file: no app keeps a grant on its id
    fun revoke(documentId: String) = revokeDocumentPermission(documentId)

    private fun told(a: JSONObject) {
        val revoked = a.optJSONArray("revoked")
        if (revoked != null) {
            for (i in 0 until revoked.length()) revoke(revoked.getString(i))
        }
        val folders = a.optJSONArray("changed") ?: return
        val resolver = context?.contentResolver ?: return
        for (i in 0 until folders.length()) {
            resolver.notifyChange(DocumentsContract.buildChildDocumentsUri(Drive.AUTHORITY, folders.getString(i)), null)
        }
    }

    private fun mime(name: String, folder: Boolean): String {
        if (folder) return Document.MIME_TYPE_DIR
        val ext = name.substringAfterLast('.', "").lowercase()
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
    }

    private fun add(c: MatrixCursor, r: JSONObject) {
        val folder = r.optBoolean("folder")
        var flags = 0
        if (r.optBoolean("write")) flags = flags or Document.FLAG_SUPPORTS_WRITE
        if (r.optBoolean("delete")) flags = flags or Document.FLAG_SUPPORTS_DELETE
        if (r.optBoolean("rename")) flags = flags or Document.FLAG_SUPPORTS_RENAME
        if (r.optBoolean("move")) flags = flags or Document.FLAG_SUPPORTS_MOVE
        if (r.optBoolean("create")) flags = flags or Document.FLAG_DIR_SUPPORTS_CREATE
        val name = r.optString("name")
        c.newRow()
            .add(Document.COLUMN_DOCUMENT_ID, r.optString("id"))
            .add(Document.COLUMN_DISPLAY_NAME, name)
            .add(Document.COLUMN_MIME_TYPE, mime(name, folder))
            .add(Document.COLUMN_SIZE, if (folder) null else r.optLong("size"))
            .add(Document.COLUMN_LAST_MODIFIED, r.optLong("modified"))
            .add(Document.COLUMN_FLAGS, flags)
            .add(Document.COLUMN_SUMMARY, if (r.isNull("summary")) null else r.optString("summary"))
    }

    override fun queryRoots(projection: Array<out String>?): Cursor {
        val c = MatrixCursor(projection ?: ROOT_COLUMNS)
        val (uid, packages) = caller()
        val a = Drive.call("root", JSONObject(), uid, packages)
        if (!a.optBoolean("shown", true)) return c
        val held = a.optBoolean("held")
        c.newRow()
            .add(Root.COLUMN_ROOT_ID, Drive.ROOT)
            .add(Root.COLUMN_DOCUMENT_ID, Drive.ROOT)
            .add(Root.COLUMN_TITLE, "Commonty")
            .add(Root.COLUMN_SUMMARY, if (held) null else a.optString("summary"))
            .add(Root.COLUMN_ICON, R.mipmap.ic_launcher)
            .add(Root.COLUMN_FLAGS, Root.FLAG_SUPPORTS_IS_CHILD or (if (held) Root.FLAG_SUPPORTS_CREATE else 0))
            .add(Root.COLUMN_MIME_TYPES, "*/*")
        c.setNotificationUri(context?.contentResolver, DocumentsContract.buildRootsUri(Drive.AUTHORITY))
        return c
    }

    override fun queryDocument(documentId: String, projection: Array<out String>?): Cursor {
        val c = MatrixCursor(projection ?: DOCUMENT_COLUMNS)
        val (uid, packages) = caller()
        val a = Drive.call("document", JSONObject().put("id", documentId), uid, packages)
        when {
            !a.has("error") -> add(c, a)
            // the root itself shows while the drive holds nothing; its listing asks to unlock
            documentId == Drive.ROOT -> add(c, JSONObject().put("id", Drive.ROOT).put("name", "Commonty").put("folder", true))
            else -> throw refused(a.optString("error"), a.optString("why"))
        }
        return c
    }

    override fun queryChildDocuments(parentDocumentId: String, projection: Array<out String>?, sortOrder: String?): Cursor {
        val c = MatrixCursor(projection ?: DOCUMENT_COLUMNS)
        val rows = ask("children", JSONObject().put("id", parentDocumentId)).optJSONArray("rows")
        if (rows != null) {
            for (i in 0 until rows.length()) add(c, rows.getJSONObject(i))
        }
        c.setNotificationUri(context?.contentResolver, DocumentsContract.buildChildDocumentsUri(Drive.AUTHORITY, parentDocumentId))
        return c
    }

    override fun isChildDocument(parentDocumentId: String, documentId: String): Boolean =
        Drive.call("isChild", JSONObject().put("parent", parentDocumentId).put("id", documentId), caller().first, "").optBoolean("child")

    override fun openDocument(documentId: String, mode: String, signal: CancellationSignal?): ParcelFileDescriptor {
        val fh = ask("open", JSONObject().put("id", documentId).put("mode", mode)).getLong("fh")
        val access = ParcelFileDescriptor.parseMode(mode) and ParcelFileDescriptor.MODE_READ_WRITE
        val storage = context!!.getSystemService(StorageManager::class.java)
        return try {
            storage.openProxyFileDescriptor(access, Proxy(fh), handler)
        } catch (e: Exception) {
            Drive.nativeRelease(fh)
            throw FileNotFoundException("could not open: ${e.message}")
        }
    }

    // The proxy file descriptor's calls, on the drive's handler thread: each
    // read fetches only the chunks covering it
    private class Proxy(private val fh: Long) : ProxyFileDescriptorCallback() {
        override fun onGetSize(): Long {
            val n = Drive.nativeSize(fh)
            if (n < 0) throw ErrnoException("onGetSize", (-n).toInt())
            return n
        }

        override fun onRead(offset: Long, size: Int, data: ByteArray): Int {
            val n = Drive.nativeRead(fh, offset, size, data)
            if (n < 0) throw ErrnoException("onRead", -n)
            return n
        }

        override fun onWrite(offset: Long, size: Int, data: ByteArray): Int {
            val n = Drive.nativeWrite(fh, offset, size, data)
            if (n < 0) throw ErrnoException("onWrite", -n)
            return n
        }

        override fun onFsync() {
            val n = Drive.nativeFsync(fh)
            if (n < 0) throw ErrnoException("onFsync", -n)
        }

        // closed: a file written commits on the version it was opened at
        override fun onRelease() {
            Drive.nativeRelease(fh)
        }
    }

    override fun createDocument(parentDocumentId: String, mimeType: String, displayName: String): String {
        val a = ask("create", JSONObject().put("parent", parentDocumentId).put("name", displayName).put("folder", mimeType == Document.MIME_TYPE_DIR))
        told(a)
        return a.getString("id")
    }

    override fun renameDocument(documentId: String, displayName: String): String? {
        val a = ask("rename", JSONObject().put("id", documentId).put("name", displayName))
        told(a)
        // the id follows the file: every grant on it still names it
        val id = a.getString("id")
        return if (id == documentId) null else id
    }

    override fun moveDocument(sourceDocumentId: String, sourceParentDocumentId: String, targetParentDocumentId: String): String {
        val a = ask("move", JSONObject().put("id", sourceDocumentId).put("from", sourceParentDocumentId).put("to", targetParentDocumentId))
        told(a)
        return a.getString("id")
    }

    // to Trash in storage's history, restorable from the app; nothing deletes for good here
    // the folder's documents too: told back as revoked
    override fun deleteDocument(documentId: String) {
        told(ask("delete", JSONObject().put("id", documentId)))
        revoke(documentId)
    }

    // A photo's thumbnail from the grid's tiles: the Photos folder's step
    override fun openDocumentThumbnail(documentId: String, sizeHint: Point?, signal: CancellationSignal?): AssetFileDescriptor {
        ask("thumbnail", JSONObject().put("id", documentId))
        throw FileNotFoundException("no thumbnail for $documentId")
    }

    // A photo's EXIF from the Photos records, without reading the photo
    override fun getDocumentMetadata(documentId: String): Bundle? {
        val m = ask("metadata", JSONObject().put("id", documentId))
        if (!m.has("width")) return null
        val exif = Bundle()
        exif.putInt(ExifInterface.TAG_IMAGE_WIDTH, m.optInt("width"))
        exif.putInt(ExifInterface.TAG_IMAGE_LENGTH, m.optInt("height"))
        if (m.has("taken")) exif.putString(ExifInterface.TAG_DATETIME_ORIGINAL, m.optString("taken"))
        if (m.has("camera")) exif.putString(ExifInterface.TAG_MODEL, m.optString("camera"))
        if (m.has("latitude")) {
            exif.putDouble(ExifInterface.TAG_GPS_LATITUDE, m.optDouble("latitude"))
            exif.putDouble(ExifInterface.TAG_GPS_LONGITUDE, m.optDouble("longitude"))
        }
        return Bundle().apply {
            putStringArray(DocumentsContract.METADATA_TYPES, arrayOf(DocumentsContract.METADATA_EXIF))
            putBundle(DocumentsContract.METADATA_EXIF, exif)
        }
    }

    companion object {
        private val ROOT_COLUMNS = arrayOf(
            Root.COLUMN_ROOT_ID, Root.COLUMN_DOCUMENT_ID, Root.COLUMN_TITLE, Root.COLUMN_SUMMARY,
            Root.COLUMN_ICON, Root.COLUMN_FLAGS, Root.COLUMN_MIME_TYPES,
        )
        private val DOCUMENT_COLUMNS = arrayOf(
            Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED, Document.COLUMN_FLAGS, Document.COLUMN_SUMMARY,
        )
    }
}

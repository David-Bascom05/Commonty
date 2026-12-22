// The emulator test's walk through the drive (tests/android/walk.sh,
// app/tauri/src/drive/android_check.rs): in a debuggable build only, the
// provider called the way any app reaches it, through the system's
// ContentResolver, DocumentsContract and real proxy file descriptors, over
// a drive with boxes in memory. Each step's line, or FAILED and why.
package org.commonty.app

import android.app.AuthenticationRequiredException
import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.system.Os
import org.json.JSONObject
import java.io.FileNotFoundException

object DriveCheck {
    private const val AUTH = Drive.AUTHORITY

    private class Row(val id: String, val name: String, val flags: Int, val size: Long, val summary: String?)

    private fun doc(id: String): Uri = DocumentsContract.buildDocumentUri(AUTH, id)

    private fun hook(args: JSONObject): JSONObject {
        val a = JSONObject(Drive.nativeCheck(args.toString()))
        if (a.has("error")) throw IllegalStateException(a.getString("error"))
        return a
    }

    private fun hook(op: String, vararg kv: Pair<String, Any>): JSONObject {
        val a = JSONObject().put("do", op)
        for ((k, v) in kv) a.put(k, v)
        return hook(a)
    }

    private fun rows(r: ContentResolver, uri: Uri): List<Row> {
        val out = ArrayList<Row>()
        r.query(uri, null, null, null, null)!!.use { c ->
            while (c.moveToNext()) {
                val s = c.getColumnIndex(Document.COLUMN_SUMMARY)
                out.add(
                    Row(
                        c.getString(c.getColumnIndexOrThrow(Document.COLUMN_DOCUMENT_ID)),
                        c.getString(c.getColumnIndexOrThrow(Document.COLUMN_DISPLAY_NAME)),
                        c.getInt(c.getColumnIndexOrThrow(Document.COLUMN_FLAGS)),
                        c.getLong(c.getColumnIndexOrThrow(Document.COLUMN_SIZE)),
                        if (s >= 0 && !c.isNull(s)) c.getString(s) else null,
                    ),
                )
            }
        }
        return out
    }

    private fun kids(r: ContentResolver, id: String) = rows(r, DocumentsContract.buildChildDocumentsUri(AUTH, id))

    // a file or folder in Files by its path, as a file manager finds it: by
    // name, folder by folder (ids are the provider's own, never a path)
    private fun at(r: ContentResolver, path: String): String =
        path.split('/').fold("f:") { id, name -> kids(r, id).singleOrNull { it.name == name }?.id ?: throw IllegalStateException("no $path") }

    private fun must(ok: Boolean, why: String) {
        if (!ok) throw IllegalStateException(why)
    }

    private fun stored(name: String): String? = hook("stored", "name" to name).let { if (it.isNull("text")) null else it.getString("text") }

    private fun write(r: ContentResolver, uri: Uri, mode: String, text: String) {
        r.openFileDescriptor(uri, mode)!!.use { pfd ->
            val b = text.toByteArray()
            must(Os.pwrite(pfd.fileDescriptor, b, 0, b.size, 0) == b.size, "a short write")
        }
    }

    private fun readAll(r: ContentResolver, uri: Uri): String =
        r.openFileDescriptor(uri, "r")!!.use { pfd -> ParcelFileDescriptor.AutoCloseInputStream(pfd.dup()).use { String(it.readBytes()) } }

    private inline fun <reified T : Throwable> refused(what: String, f: () -> Any?) {
        try {
            val got = f()
            // DocumentsContract's helpers answer null or false where the provider threw
            if (got == null || got == false) return
        } catch (e: Throwable) {
            if (e is T) return
            throw IllegalStateException("$what: ${e.javaClass.simpleName} ${e.message}")
        }
        throw IllegalStateException("$what: not refused")
    }

    fun run(context: Context): String {
        val r = context.contentResolver
        val lines = ArrayList<String>()
        var step = "start"
        fun pass(said: String) = lines.add("$step: $said")
        try {
            step = "the root"
            val roots = ArrayList<Pair<String, Int>>()
            r.query(DocumentsContract.buildRootsUri(AUTH), null, null, null, null)!!.use { c ->
                while (c.moveToNext()) {
                    val title = c.getString(c.getColumnIndexOrThrow(Root.COLUMN_TITLE))
                    val s = c.getColumnIndexOrThrow(Root.COLUMN_SUMMARY)
                    must(title == "Commonty" && c.isNull(s), "titled $title")
                    roots.add(c.getString(c.getColumnIndexOrThrow(Root.COLUMN_ROOT_ID)) to c.getInt(c.getColumnIndexOrThrow(Root.COLUMN_FLAGS)))
                }
            }
            must(roots.size == 1 && roots[0].first == Drive.ROOT, "roots $roots")
            must((roots[0].second and Root.FLAG_SUPPORTS_IS_CHILD) != 0, "no IS_CHILD")
            pass("Commonty, one root")

            step = "listing reads no chunk"
            val r0 = hook("reads").getLong("reads")
            must(kids(r, Drive.ROOT).map { it.name } == listOf("Files", "Photos"), "the top")
            val files = kids(r, "f:")
            must(files.map { it.name }.containsAll(listOf("docs", "video.bin", "edit.txt", "mass", "away.bin")), "Files: ${files.map { it.name }}")
            must(kids(r, at(r, "docs")).single().let { it.name == "report.txt" && it.size == 10L }, "docs")
            must(rows(r, doc(at(r, "video.bin"))).single().size == 9_000_000L, "video.bin's size")
            must(hook("reads").getLong("reads") == r0, "the boxes were asked")
            pass("Files and Photos, every name and size, no box asked")

            step = "a range through a proxy fd"
            hook("mark")
            val got = ByteArray(4096)
            r.openFileDescriptor(doc(at(r, "video.bin")), "r")!!.use { pfd ->
                var n = 0
                while (n < got.size) {
                    val k = Os.pread(pfd.fileDescriptor, got, n, got.size - n, 5_000_000L + n)
                    must(k > 0, "short read")
                    n += k
                }
            }
            val partial = hook("partial", "name" to "video.bin", "offset" to 5_000_000, "got" to got.joinToString("") { "%02x".format(it) })
            pass("4096 bytes at 5 MB, ${partial.getLong("read")} bytes from the boxes of ${partial.getInt("chunks")} chunks")

            step = "a write through rw commits on its base"
            write(r, doc(at(r, "edit.txt")), "rw", "second")
            hook("commit")
            must(stored("edit.txt") == "second", "edit.txt is ${stored("edit.txt")}")
            pass("edit.txt saved on close")

            step = "a save over a moved version is a conflict"
            r.openFileDescriptor(doc(at(r, "moved.txt")), "rw")!!.use { pfd ->
                hook("put", "name" to "moved.txt", "text" to "theirs")
                val b = "mine after".toByteArray()
                Os.pwrite(pfd.fileDescriptor, b, 0, b.size, 0)
            }
            hook("commit")
            val listed = hook("listed", "prefix" to "moved").getJSONArray("files")
            val texts = (0 until listed.length()).map { stored(listed.getJSONObject(it).getString("name")) }.toSet()
            val conflicts = (0 until listed.length()).count { listed.getJSONObject(it).getBoolean("conflict") }
            must(texts == setOf("theirs", "mine after") && conflicts == 1, "moved: $listed $texts")
            pass("both kept, one marked")

            step = "create, rename, move, delete"
            val made = DocumentsContract.createDocument(r, doc("f:"), "text/plain", "new.txt")!!
            write(r, made, "w", "hello")
            val renamed = DocumentsContract.renameDocument(r, made, "renamed.txt")!!
            val dir = DocumentsContract.createDocument(r, doc("f:"), Document.MIME_TYPE_DIR, "dir")!!
            DocumentsContract.moveDocument(r, renamed, doc("f:"), dir)!!
            must(DocumentsContract.deleteDocument(r, doc(at(r, "old.txt"))), "old.txt not deleted")
            hook("commit")
            must(stored("dir/renamed.txt") == "hello", "dir/renamed.txt is ${stored("dir/renamed.txt")}")
            must(stored("new.txt") == null && stored("renamed.txt") == null && stored("old.txt") == null, "left behind")
            pass("dir/renamed.txt holds hello, old.txt gone")

            step = "a view-only space refuses"
            val space = hook("readOnly").getString("space")
            val acme = kids(r, "f:").single { it.id == space }
            val changes = Document.FLAG_SUPPORTS_WRITE or Document.FLAG_SUPPORTS_DELETE or Document.FLAG_SUPPORTS_RENAME or Document.FLAG_SUPPORTS_MOVE or Document.FLAG_DIR_SUPPORTS_CREATE
            must((acme.flags and changes) == 0, "Acme's flags ${acme.flags}")
            val plan = kids(r, space).single()
            must(plan.name == "plan.txt" && (plan.flags and changes) == 0, "plan.txt's flags ${plan.flags}")
            refused<Exception>("a new file") { DocumentsContract.createDocument(r, doc(space), "text/plain", "x.txt") }
            refused<Exception>("a write") { r.openFileDescriptor(doc(plan.id), "w") }
            refused<Exception>("a deletion") { DocumentsContract.deleteDocument(r, doc(plan.id)) }
            refused<Exception>("a rename") { DocumentsContract.renameDocument(r, doc(plan.id), "p.txt") }
            hook("own")
            pass("no write, delete, rename or create flag, and each refused")

            step = "locked"
            hook("lock")
            must(kids(r, "f:").any { it.name == "video.bin" }, "names gone while locked")
            refused<AuthenticationRequiredException>("an open while locked") { r.openFileDescriptor(doc(at(r, "video.bin")), "r")?.also { it.close() }; "opened" }
            hook("unlock")
            r.openFileDescriptor(doc(at(r, "video.bin")), "r")!!.close()
            hook("forget")
            r.query(DocumentsContract.buildRootsUri(AUTH), null, null, null, null)!!.use { c ->
                must(c.moveToFirst() && c.getString(c.getColumnIndexOrThrow(Root.COLUMN_SUMMARY)) == "Unlock Commonty", "the root's summary")
            }
            refused<AuthenticationRequiredException>("a listing after the process ended") { kids(r, Drive.ROOT); "listed" }
            hook("hold")
            pass("names listed, opening asks to unlock and opens after; after the process ended Unlock Commonty and nothing listed")

            step = "offline"
            must(readAll(r, doc(at(r, "docs/report.txt"))) == "the report", "report.txt")
            hook("offline", "on" to true)
            val began = System.nanoTime()
            try {
                r.openFileDescriptor(doc(at(r, "away.bin")), "r")?.close()
                throw IllegalStateException("away.bin opened offline")
            } catch (e: FileNotFoundException) {
                val ms = (System.nanoTime() - began) / 1_000_000
                must(ms < 1000 && e.message.orEmpty().contains("not on this device"), "${ms}ms: ${e.message}")
            }
            must(readAll(r, doc(at(r, "docs/report.txt"))) == "the report", "a kept file offline")
            hook("offline", "on" to false)
            pass("a kept file opens, another fails at once with the reason")

            step = "mass delete stops and asks"
            val mass = kids(r, at(r, "mass"))
            must(mass.size == 210, "mass holds ${mass.size}")
            for (m in mass) DocumentsContract.deleteDocument(r, doc(m.id))
            hook("commit")
            must(hook("listed", "prefix" to "mass/").getJSONArray("files").length() == 210, "deleted without asking")
            // the 210, and this app's deletion of old.txt above, in the same five minutes
            val qs = hook("questions").getJSONArray("questions")
            must(qs.length() == 1, "questions $qs")
            val q = qs.getJSONObject(0)
            must(q.getString("program").startsWith("${context.packageName} [uid ") && q.getInt("deletions") == 211, "asked $q")
            hook("answer", "program" to q.getString("program"), "delete" to false, "upto" to q.getLong("upto"))
            must(kids(r, at(r, "mass")).size == 210, "not put back")
            hook("commit")
            must(hook("listed", "prefix" to "mass/").getJSONArray("files").length() == 210, "gone after Put them back")
            pass("210 deletions (211 in the window) by ${q.getString("program")} held, asked about, put back")

            step = "ids follow the file"
            val report = kids(r, at(r, "docs")).single().id
            DocumentsContract.renameDocument(r, doc(at(r, "docs")), "papers")
            must(kids(r, "f:").any { it.name == "papers" }, "docs not renamed")
            must(readAll(r, doc(report)) == "the report", "report.txt by its id after its folder's rename")
            val edit = at(r, "edit.txt")
            must(DocumentsContract.deleteDocument(r, doc(edit)), "edit.txt not deleted")
            val again = DocumentsContract.createDocument(r, doc("f:"), "text/plain", "edit.txt")!!
            write(r, again, "w", "someone else's")
            refused<FileNotFoundException>("the old id on the new edit.txt") { readAll(r, doc(edit)) }
            must(DocumentsContract.getDocumentId(again) != edit, "a deleted file's id used again")
            pass("a folder renamed keeps its files' ids; a new file at a deleted one's name is another document")

            lines.add("passed")
        } catch (e: Throwable) {
            lines.add("FAILED $step: ${e.javaClass.simpleName} ${e.message}")
        }
        return lines.joinToString("\n")
    }
}

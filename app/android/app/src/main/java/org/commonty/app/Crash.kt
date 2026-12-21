package org.commonty.app

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

// Crash reports (docs/design/app.md, Crash reports): an uncaught Java
// exception, written for the app to take in at its next start, only while
// Rust's switch file says the setting is on (crash.rs). Its class and our
// own classes' frames, never its message
object Crash {
    @Volatile
    private var installed = false

    fun install(context: Context) {
        if (installed) return
        installed = true
        val dir = File(context.filesDir, "crash-java")
        val before = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, e ->
            try {
                if (File(dir, "on").exists()) write(dir, e)
            } catch (_: Throwable) {
            }
            before?.uncaughtException(thread, e)
        }
    }

    private fun write(dir: File, e: Throwable) {
        val frames = JSONArray()
        var cause: Throwable? = e
        var depth = 0
        while (cause != null && depth < 4 && frames.length() < 64) {
            for (f in cause.stackTrace) {
                if (frames.length() >= 64) break
                if (!f.className.startsWith("org.commonty.")) continue
                frames.put(JSONObject().put("class", f.className).put("method", f.methodName).put("line", f.lineNumber))
            }
            cause = cause.cause
            depth++
        }
        val report = JSONObject().put("class", e.javaClass.name).put("frames", frames)
        File(dir, "${System.currentTimeMillis()}.json").writeText(report.toString())
    }
}

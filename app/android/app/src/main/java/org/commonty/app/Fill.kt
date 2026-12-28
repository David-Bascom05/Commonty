// Filling in apps and websites through the phone's own autofill
// (docs/design/passwords.md, Filling on a phone). The system shows what is on
// the screen to the one app the person chose for it in its settings, and
// shows what that app answers under the field. This side reads the form and
// builds the answer; which form, whose it is and which logins fit is decided
// in Rust (app/passwords, phone.rs). A name is told before a press, a
// password after one, and nothing while the app is locked.
package org.commonty.app

import android.app.PendingIntent
import android.app.assist.AssistStructure
import android.app.assist.AssistStructure.ViewNode
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.Dataset
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.FillResponse
import android.service.autofill.SaveCallback
import android.service.autofill.SaveRequest
import android.view.View
import android.view.autofill.AutofillId
import android.view.autofill.AutofillValue
import android.widget.RemoteViews
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicInteger

object Fill {
    // Rust's answer, which it gives itself in at the app's start
    // (app/device/src/android.rs, answer_fills); only while the app runs, unlocked:
    // before that its library may not be there
    private external fun serve(ask: String): String

    fun ask(ask: JSONObject): JSONObject {
        if (!Phone.unlocked) return JSONObject().put("closed", true)
        return try {
            JSONObject(serve(ask.toString()))
        } catch (e: Throwable) {
            JSONObject().put("error", e.message ?: "it did not happen")
        }
    }

    // The browsers whose word for a page's site is taken. An app that only
    // calls itself one is not: its name has to be here, and it came with the
    // phone, from the phone's store, or is the person's own choice of browser
    private val BROWSERS = setOf(
        "com.android.chrome", "com.chrome.beta", "com.chrome.dev", "com.chrome.canary", "org.chromium.chrome",
        "org.mozilla.firefox", "org.mozilla.firefox_beta", "org.mozilla.fenix", "org.mozilla.focus", "org.mozilla.klar", "org.mozilla.fennec_fdroid",
        "com.microsoft.emmx", "com.brave.browser", "com.brave.browser_beta", "com.opera.browser", "com.opera.mini.native", "com.vivaldi.browser",
        "com.duckduckgo.mobile.android", "com.sec.android.app.sbrowser", "com.kiwibrowser.browser", "com.ecosia.android", "app.vanadium.browser",
    )
    private val STORES = setOf("com.android.vending", "com.sec.android.app.samsungapps")

    fun browser(context: Context, app: String): Boolean {
        if (app !in BROWSERS) return false
        val pm = context.packageManager
        return try {
            val own = pm.getApplicationInfo(app, 0).flags and (ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP) != 0
            val from = if (Build.VERSION.SDK_INT >= 30) {
                pm.getInstallSourceInfo(app).installingPackageName
            } else {
                @Suppress("DEPRECATION")
                pm.getInstallerPackageName(app)
            }
            val web = Intent(Intent.ACTION_VIEW, Uri.parse("https://")).addCategory(Intent.CATEGORY_BROWSABLE)
            own || from in STORES || pm.resolveActivity(web, PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo?.packageName == app
        } catch (e: PackageManager.NameNotFoundException) {
            false
        }
    }

    // The app's name as the phone shows it
    fun label(context: Context, app: String): String = try {
        val pm = context.packageManager
        pm.getApplicationLabel(pm.getApplicationInfo(app, 0)).toString()
    } catch (e: PackageManager.NameNotFoundException) {
        app
    }

    class Seen(val json: JSONObject, val ids: List<AutofillId>)

    // Every field a person can type into, in the order of the screen
    fun read(context: Context, structure: AssistStructure): Seen {
        val ids = ArrayList<AutofillId>()
        val fields = JSONArray()
        fun walk(n: ViewNode, host: String?, scheme: String?) {
            if (n.visibility != View.VISIBLE) return
            // a page says its site once, for all that is in it
            val h = n.webDomain ?: host
            val s = if (n.webDomain != null) n.webScheme else scheme
            val id = n.autofillId
            val html = n.htmlInfo
            val typed = n.autofillType == View.AUTOFILL_TYPE_TEXT
            if (typed && ids.size < FIELDS && id != null && n.isEnabled && (html == null || html.tag == "input")) {
                val attrs = html?.attributes.orEmpty().associate { it.first to it.second }
                ids.add(id)
                fields.put(
                    JSONObject()
                        .put("hints", JSONArray(n.autofillHints.orEmpty().toList()))
                        .put("auto", attrs["autocomplete"] ?: "")
                        .put("type", if (html == null) "" else attrs["type"] ?: "text")
                        .put("name", attrs["name"] ?: "")
                        .put("id", n.idEntry ?: attrs["id"] ?: "")
                        .put("label", listOfNotNull(n.hint, attrs["label"], n.contentDescription).joinToString(" ").take(200))
                        .put("input", n.inputType)
                        .put("focused", n.isFocused)
                        .putOpt("host", h)
                        .putOpt("scheme", s),
                )
            }
            for (i in 0 until n.childCount) walk(n.getChildAt(i), h, s)
        }
        for (i in 0 until structure.windowNodeCount) walk(structure.getWindowNodeAt(i).rootViewNode, null, null)
        val app = structure.activityComponent.packageName
        return Seen(JSONObject().put("app", app).put("browser", browser(context, app)).put("fields", fields), ids)
    }

    private fun row(context: Context, name: String, under: String): RemoteViews =
        RemoteViews(context.packageName, R.layout.fill_row).apply {
            setTextViewText(R.id.fill_name, name)
            setTextViewText(R.id.fill_under, under)
            setViewVisibility(R.id.fill_under, if (under.isEmpty()) View.GONE else View.VISIBLE)
        }

    private val asks = AtomicInteger()

    private fun press(context: Context, intent: Intent) = PendingIntent.getActivity(
        context,
        asks.incrementAndGet(),
        intent,
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_CANCEL_CURRENT,
    ).intentSender

    // What stands under the field, null for nothing
    fun response(context: Context, seen: Seen): FillResponse? {
        val offer = ask(JSONObject().put("do", "offer").put("seen", seen.json))
        val app = seen.json.getString("app")
        if (offer.optBoolean("closed")) {
            // locked: whose the form is, and whether anything fits it, is not said.
            // Without the app's own word on the fields, any that could be a login's
            val places = offer.optJSONObject("places")
            val into = if (places != null) into(places, seen.ids) else maybe(seen)
            if (into.isEmpty()) return null
            val open = Intent(context, FillActivity::class.java).putExtra(FillActivity.SEEN, seen.json.toString())
                .putParcelableArrayListExtra(FillActivity.IDS, ArrayList(seen.ids))
            @Suppress("DEPRECATION")
            return FillResponse.Builder()
                .setAuthentication(into.toTypedArray(), press(context, open), row(context, context.getString(R.string.fill_unlock), ""))
                .build()
        }
        val logins = offer.optJSONArray("logins") ?: return null
        if (logins.length() == 0) return null
        val into = into(offer.getJSONObject("places"), seen.ids)
        val site = offer.getJSONObject("site")
        val shown = if (site.has("app")) label(context, app) else site.getString("origin").substringAfter("://")
        val out = FillResponse.Builder()
        for (i in 0 until minOf(logins.length(), MOST)) {
            val l = logins.getJSONObject(i)
            // saved for another host of the site, or a site anybody on the way reads: said, and asked after the press
            val near = if (l.isNull("near")) "" else l.getString("near")
            val under = if (near.isEmpty()) l.optString("user") else context.getString(R.string.fill_saved_for, near)
            val open = Intent(context, FillActivity::class.java)
                .putExtra(FillActivity.SITE, site.toString())
                .putExtra(FillActivity.ID, l.getString("id"))
                .putExtra(FillActivity.SHOWN, shown)
                .putExtra(FillActivity.NAME, l.optString("name"))
                .putExtra(FillActivity.NEAR, near)
                .putExtra(FillActivity.OPEN, l.optBoolean("open"))
                .putExtra(FillActivity.PLACES, offer.getJSONObject("places").toString())
                .putParcelableArrayListExtra(FillActivity.IDS, ArrayList(seen.ids))
            @Suppress("DEPRECATION")
            val set = Dataset.Builder(row(context, l.optString("name"), under))
            into.forEach { set.setValue(it, null) }
            set.setAuthentication(press(context, open))
            out.addDataset(set.build())
        }
        return out.build()
    }

    private fun into(places: JSONObject, ids: List<AutofillId>) =
        listOf("user", "password").filter { !places.isNull(it) }.map { ids[places.getInt(it)] }

    // the field the person is in, where the app says itself that it is a password's or a user name's
    private fun maybe(seen: Seen): List<AutofillId> {
        val fields = seen.json.getJSONArray("fields")
        val at = (0 until fields.length()).filter { fields.getJSONObject(it).getBoolean("focused") }
        return at.filter { i ->
            val f = fields.getJSONObject(i)
            val kind = f.getInt("input") and 0xff0
            val clazz = f.getInt("input") and 0xf
            val said = (f.getJSONArray("hints").toString() + f.getString("auto")).lowercase()
            f.getString("type") == "password" || (clazz == 1 && (kind == 0x80 || kind == 0xe0)) || (clazz == 2 && kind == 0x10) ||
                listOf("username", "current-password", "\"password\"").any { it in said }
        }.map { seen.ids[it] }
    }

    // The values, once they are given: straight into the fields, never kept
    fun filled(context: Context, places: JSONObject, ids: List<AutofillId>, given: JSONObject): Dataset {
        @Suppress("DEPRECATION")
        val set = Dataset.Builder(row(context, context.getString(R.string.app_name), ""))
        for ((place, key) in listOf("user" to "username", "password" to "password")) {
            if (!places.isNull(place) && !given.isNull(key)) set.setValue(ids[places.getInt(place)], AutofillValue.forText(given.getString(key)))
        }
        return set.build()
    }

    private const val MOST = 8

    // more than any form has; the whole travels with each press
    private const val FIELDS = 200
}

class FillService : AutofillService() {
    override fun onFillRequest(request: FillRequest, cancellation: CancellationSignal, callback: FillCallback) {
        val structure = request.fillContexts.lastOrNull()?.structure
        // Commonty's own fields are never filled by it
        if (structure == null || structure.activityComponent.packageName == packageName) return callback.onSuccess(null)
        // Rust may wait for the vault: never on the thread the system calls on
        Thread {
            val out = try {
                Fill.response(this, Fill.read(this, structure))
            } catch (e: Exception) {
                // what was on the screen is in no log
                android.util.Log.w("Commonty", "fill: ${e.javaClass.simpleName}")
                null
            }
            if (!cancellation.isCanceled) callback.onSuccess(out)
        }.start()
    }

    // nothing is offered to be saved yet, so the system never asks
    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) = callback.onSuccess()
}

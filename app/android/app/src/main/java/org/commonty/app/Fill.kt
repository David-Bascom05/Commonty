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
import android.os.Bundle
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.Dataset
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.FillResponse
import android.service.autofill.SaveCallback
import android.service.autofill.SaveInfo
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
                        .put("max", attrs["maxlength"]?.toIntOrNull() ?: n.maxTextLength)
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
    fun response(context: Context, seen: Seen, before: Bundle? = null): FillResponse? {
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
        val out = FillResponse.Builder()
        val saves = offer.optJSONObject("save")?.let { save(out, it, app, seen.ids, before) } ?: false
        val logins = offer.optJSONArray("logins") ?: JSONArray()
        if (logins.length() == 0) return if (saves) out.build() else null
        val into = into(offer.getJSONObject("places"), seen.ids)
        val site = offer.getJSONObject("site")
        val shown = if (site.has("app")) label(context, app) else site.getString("origin").substringAfter("://")
        for (i in 0 until minOf(logins.length(), MOST)) {
            val l = logins.getJSONObject(i)
            // saved for another host of the site, or a site anybody on the way reads: said, and asked after the press
            val near = if (l.isNull("near")) "" else l.getString("near")
            val user = l.optString("user")
            val mine = if (offer.getJSONObject("places").has("code")) listOf(context.getString(R.string.fill_code), user).filter { it.isNotEmpty() }.joinToString(" · ") else user
            val under = if (near.isEmpty()) mine else context.getString(R.string.fill_saved_for, near)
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

    // What the system asks to keep once it is typed. Which field is which is
    // held by the system till then, never what is in one. A user name alone is
    // held for the screen after it, which Android does from 10 on
    private fun save(out: FillResponse.Builder, save: JSONObject, app: String, ids: List<AutofillId>, before: Bundle?): Boolean {
        val site = save.getJSONObject("site").toString()
        val places = save.getJSONObject("places")
        val password = if (places.isNull("password")) null else ids[places.getInt("password")]
        val user = if (!places.isNull("user")) {
            ids[places.getInt("user")]
        } else {
            before?.takeIf { it.getString(SITE) == site }?.let { user(it) }
        }
        if (password == null && (user == null || Build.VERSION.SDK_INT < 29)) return false
        val info = SaveInfo.Builder(SaveInfo.SAVE_DATA_TYPE_USERNAME or SaveInfo.SAVE_DATA_TYPE_PASSWORD, arrayOf(password ?: user!!))
        if (password == null) {
            info.setFlags(SaveInfo.FLAG_DELAY_SAVE)
        } else {
            if (user != null) info.setOptionalIds(arrayOf(user))
            // an app that changes its screen and says nothing of it; a browser says when a form is sent
            if (JSONObject(site).has("app")) info.setFlags(SaveInfo.FLAG_SAVE_ON_ALL_VIEWS_INVISIBLE)
        }
        out.setSaveInfo(info.build()).setClientState(
            Bundle().apply {
                putString(SITE, site)
                putString(APP, app)
                putParcelable(USER, user)
                putParcelable(PASSWORD, password)
            },
        )
        return true
    }

    private fun user(held: Bundle): AutofillId? = field(held, USER)

    private fun field(held: Bundle, key: String): AutofillId? = if (Build.VERSION.SDK_INT >= 33) {
        held.getParcelable(key, AutofillId::class.java)
    } else {
        @Suppress("DEPRECATION")
        held.getParcelable(key)
    }

    // A login typed and said yes to, on its way to the vault: in this process
    // alone, never in an Intent, which the system keeps
    class Typed(val site: JSONObject, val user: String, val password: String, val name: String)

    fun typed(context: Context, request: SaveRequest): Typed? {
        val held = request.clientState ?: return null
        val site = JSONObject(held.getString(SITE) ?: return null)
        val password = field(held, PASSWORD) ?: return null
        // the last word on each field, over all the screens of one sign-in
        val said = HashMap<AutofillId, String>()
        fun walk(n: ViewNode) {
            val id = n.autofillId
            val v = n.autofillValue
            if (id != null && v != null && v.isText) said[id] = v.textValue.toString()
            for (i in 0 until n.childCount) walk(n.getChildAt(i))
        }
        for (c in request.fillContexts) for (i in 0 until c.structure.windowNodeCount) walk(c.structure.getWindowNodeAt(i).rootViewNode)
        val word = said[password]?.takeIf { it.isNotEmpty() } ?: return null
        val name = if (site.has("app")) label(context, held.getString(APP).orEmpty()) else ""
        return Typed(site, user(held)?.let { said[it] }.orEmpty(), word, name)
    }

    // `choice`: a login's id, or "yes"; without one what is unclear comes back as a question
    fun keep(t: Typed, choice: String?): JSONObject = ask(
        JSONObject().put("do", "keep").put("site", t.site).put("user", t.user).put("password", t.password).put("name", t.name).putOpt("as", choice),
    )

    // the one login a question is open about (FillActivity), with its answer from Rust
    private var waiting: Triple<Int, Typed, JSONObject>? = null

    fun askAbout(context: Context, t: Typed, question: JSONObject): android.content.IntentSender {
        val n = asks.incrementAndGet()
        synchronized(this) { waiting = Triple(n, t, question) }
        return press(context, Intent(context, FillActivity::class.java).putExtra(FillActivity.SAVE, n))
    }

    fun askedAbout(n: Int): Pair<Typed, JSONObject>? = synchronized(this) {
        waiting?.takeIf { it.first == n }?.let { waiting = null; it.second to it.third }
    }

    // locked: nothing typed is held any longer
    fun forget() = synchronized(this) { waiting = null }

    private fun into(places: JSONObject, ids: List<AutofillId>): List<AutofillId> {
        val code = places.optJSONArray("code")
        if (code != null) return (0 until code.length()).map { ids[code.getInt(it)] }
        return listOf("user", "password").filter { !places.isNull(it) }.map { ids[places.getInt(it)] }
    }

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
        val code = given.optJSONArray("code")
        if (code != null) into(places, ids).forEachIndexed { i, id -> set.setValue(id, AutofillValue.forText(code.getString(i))) }
        for ((place, key) in listOf("user" to "username", "password" to "password")) {
            if (!places.isNull(place) && !given.isNull(key)) set.setValue(ids[places.getInt(place)], AutofillValue.forText(given.getString(key)))
        }
        return set.build()
    }

    private const val MOST = 8

    private const val SITE = "site"
    private const val APP = "app"
    private const val USER = "user"
    private const val PASSWORD = "password"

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
                Fill.response(this, Fill.read(this, structure), request.clientState)
            } catch (e: Exception) {
                // what was on the screen is in no log
                android.util.Log.w("Commonty", "fill: ${e.javaClass.simpleName}")
                null
            }
            if (!cancellation.isCanceled) callback.onSuccess(out)
        }.start()
    }

    // The person said yes to the system's "Save to Commonty?"
    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) {
        Thread {
            var words = getString(R.string.fill_not_saved)
            var next: android.content.IntentSender? = null
            try {
                val t = Fill.typed(this, request)
                if (t != null) {
                    val v = Fill.keep(t, null)
                    when {
                        v.optBoolean("saved") -> words = getString(R.string.fill_saved)
                        v.optBoolean("same") -> words = getString(R.string.fill_same)
                        v.has("state") -> next = Fill.askAbout(this, t, v)
                        v.optBoolean("closed") -> words = getString(R.string.fill_not_saved_locked)
                        v.has("error") -> words = v.getString("error")
                    }
                }
            } catch (e: Exception) {
                android.util.Log.w("Commonty", "keep: ${e.javaClass.simpleName}")
            }
            if (next != null) return@Thread callback.onSuccess(next)
            android.os.Handler(mainLooper).post { android.widget.Toast.makeText(this, words, android.widget.Toast.LENGTH_LONG).show() }
            callback.onSuccess()
        }.start()
    }
}

// After a press on what stands under a field (Fill.kt): the login's values
// fetched, with the phone's own check of the person for one that asks for it,
// and handed to the system for the form. Nothing of its own is drawn: only
// the system's questions. While Commonty is locked it opens the app instead,
// and the next press on the field finds it unlocked.
package org.commonty.app

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.autofill.AutofillId
import android.view.autofill.AutofillManager
import android.widget.Toast
import androidx.fragment.app.FragmentActivity
import org.json.JSONObject

class FillActivity : FragmentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // made anew by the system: the press it was for is over
        if (savedInstanceState != null) return finish()
        if (intent.hasExtra(SAVE)) return save(intent.getIntExtra(SAVE, 0))
        val seen = intent.getStringExtra(SEEN)
        if (seen != null) return opened(Fill.Seen(JSONObject(seen), ids()))
        val near = intent.getStringExtra(NEAR).orEmpty()
        val shown = intent.getStringExtra(SHOWN).orEmpty()
        val open = intent.getBooleanExtra(OPEN, false)
        val words = when {
            near.isNotEmpty() && open -> getString(R.string.fill_other_open, intent.getStringExtra(NAME), near, shown)
            near.isNotEmpty() -> getString(R.string.fill_other, intent.getStringExtra(NAME), near, shown)
            open -> getString(R.string.fill_open, shown)
            else -> return give(false)
        }
        AlertDialog.Builder(this).setMessage(words)
            .setPositiveButton(R.string.fill_yes) { _, _ -> give(true) }
            .setNegativeButton(R.string.fill_no) { _, _ -> finish() }
            .setOnCancelListener { finish() }
            .show()
            // a press meant for what was under it is no yes
            .getButton(AlertDialog.BUTTON_POSITIVE).filterTouchesWhenObscured = true
    }

    private fun ids(): List<AutofillId> = if (Build.VERSION.SDK_INT >= 33) {
        intent.getParcelableArrayListExtra(IDS, AutofillId::class.java).orEmpty()
    } else {
        @Suppress("DEPRECATION")
        intent.getParcelableArrayListExtra<AutofillId>(IDS).orEmpty()
    }

    private fun opened(seen: Fill.Seen) {
        Thread {
            val out = try { Fill.response(this, seen).takeIf { Phone.unlocked } } catch (e: Exception) { null }
            // still closed: the app says so, and shows Passwords where it is unlocked itself
            val closed = Fill.ask(JSONObject().put("do", "open")).optBoolean("closed")
            runOnUiThread {
                if (closed) {
                    startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                } else if (out != null) {
                    setResult(Activity.RESULT_OK, Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, out))
                } else {
                    Toast.makeText(this, R.string.fill_none, Toast.LENGTH_SHORT).show()
                }
                finish()
            }
        }.start()
    }

    // A login typed, and one like it is there already: which it is, the person says
    private fun save(n: Int) {
        val (typed, question) = Fill.askedAbout(n) ?: return finish()
        val choices = ArrayList<Pair<String, String>>()
        if (question.getString("state") == "elsewhere") {
            choices.add(getString(R.string.fill_use_here, question.optString("name")) to "yes")
        } else {
            val logins = question.getJSONArray("logins")
            for (i in 0 until logins.length()) {
                val l = logins.getJSONObject(i)
                val name = listOf(l.optString("name"), l.optString("user")).filter { it.isNotEmpty() }.joinToString(" · ")
                choices.add(getString(R.string.fill_change, name) to l.getString("id"))
            }
            choices.add(getString(R.string.fill_new) to "yes")
        }
        AlertDialog.Builder(this).setTitle(R.string.fill_save)
            .setItems(choices.map { it.first }.toTypedArray()) { _, i ->
                Thread {
                    val v = Fill.keep(typed, choices[i].second)
                    val words = when {
                        v.optBoolean("saved") -> getString(R.string.fill_saved)
                        v.optBoolean("closed") -> getString(R.string.fill_not_saved_locked)
                        else -> v.optString("error")
                    }
                    runOnUiThread {
                        Toast.makeText(this, words, Toast.LENGTH_LONG).show()
                        finish()
                    }
                }.start()
            }
            .setNegativeButton(R.string.fill_no) { _, _ -> finish() }
            .setOnCancelListener { finish() }
            .show()
            // a press meant for what was under it is no yes
            .window?.decorView?.filterTouchesWhenObscured = true
    }

    private fun give(sure: Boolean) {
        now = this
        val places = JSONObject(intent.getStringExtra(PLACES).orEmpty())
        Thread {
            val given = Fill.ask(
                JSONObject().put("do", "give")
                    .put("site", JSONObject(intent.getStringExtra(SITE).orEmpty()))
                    .put("id", intent.getStringExtra(ID))
                    .put("shown", intent.getStringExtra(SHOWN))
                    .put("sure", sure)
                    .putOpt("boxes", places.optJSONArray("code")?.length()),
            )
            runOnUiThread {
                if (given.has("password") || given.has("code")) {
                    val set = Fill.filled(this, places, ids(), given)
                    setResult(Activity.RESULT_OK, Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, set))
                } else {
                    Toast.makeText(this, if (given.optBoolean("closed")) getString(R.string.fill_unlock) else given.optString("error"), Toast.LENGTH_LONG).show()
                }
                finish()
            }
        }.start()
    }

    override fun onDestroy() {
        if (now === this) now = null
        super.onDestroy()
    }

    companion object {
        const val SAVE = "save"
        const val SEEN = "seen"
        const val IDS = "ids"
        const val SITE = "site"
        const val ID = "id"
        const val SHOWN = "shown"
        const val NAME = "name"
        const val NEAR = "near"
        const val OPEN = "open"
        const val PLACES = "places"

        // where the check of the person is shown (Presence.kt)
        @Volatile
        var now: FillActivity? = null
            private set
    }
}

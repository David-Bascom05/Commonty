// The voice keyboard on fields of this screen, with a scripted engine in place
// of Rust (tests/android/walk.sh): what the person had written or selected is
// never lost. Only in the check build
package org.commonty.app

import android.app.Activity
import android.os.Bundle
import android.text.InputType
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.view.inspector.WindowInspector
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.LinearLayout
import org.json.JSONObject
import java.util.concurrent.Callable
import java.util.concurrent.FutureTask

class KeyboardCheck : Activity() {
    private lateinit var one: EditText
    private lateinit var two: EditText
    private val plain = InputType.TYPE_CLASS_TEXT
    private val secret = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD

    // the engine's part: what it has heard so far, and in the end
    @Volatile private var heard = ""

    @Volatile private var text = ""
    private val asked = java.util.Collections.synchronizedList(mutableListOf<String>())

    private fun answer(action: String): String {
        val a = JSONObject(action)
        val what = a.getString("do")
        val out = JSONObject()
        val mic = a.getJSONObject("field").getInt("type") != secret
        if (what != "level") asked.add(what)
        // as app/dictation/src/keyboard.rs answers
        if (!mic) return out.put("say", "Not in a password field").put("dropped", what == "level" || what == "end").toString()
        when (what) {
            "begin" -> out.put("run", 1)
            "level" -> out.put("run", 1).put("heard", heard)
            "end" -> out.put("text", text)
        }
        return out.toString()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Voice.answer = ::answer
        one = EditText(this)
        two = EditText(this)
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(one, LinearLayout.LayoutParams(-1, -2))
            addView(two, LinearLayout.LayoutParams(-1, -2))
        })
        Thread {
            var failed = 0
            for ((name, check) in checks) {
                val e = runCatching { check() }.exceptionOrNull()
                if (e != null) failed++
                Log.i(TAG, "$name: ${e?.message ?: "ok"}")
            }
            Log.i(TAG, "done, $failed failed")
        }.start()
    }

    private fun <T> ui(f: () -> T): T = FutureTask(Callable { f() }).also { runOnUiThread(it) }.get()

    private fun until(what: String, so: () -> Boolean) {
        val end = System.nanoTime() + 20_000_000_000
        while (!ui(so)) {
            check(System.nanoTime() < end) { "not in 20 s: $what; ${ui { "[${one.text}] [${two.text}]" }}, asked $asked" }
            Thread.sleep(50)
        }
    }

    private fun named(v: View, name: String): View? = when {
        v.isShown && v.isEnabled && v.contentDescription == name -> v
        v is ViewGroup -> (0 until v.childCount).firstNotNullOfOrNull { named(v.getChildAt(it), name) }
        else -> null
    }

    private fun key(name: String) = WindowInspector.getGlobalWindowViews().firstNotNullOfOrNull { named(it, name) }

    private fun press(name: String) {
        until("the key $name") { key(name) != null }
        ui { key(name)!!.performClick() }
    }

    private val hands get() = getSystemService(InputMethodManager::class.java)

    // The first field with this in it, the part from `from` selected, and the keyboard up
    private fun field(words: String, from: Int = words.length) {
        ui {
            one.inputType = plain
            one.setText(words)
            two.setText("")
            one.requestFocus()
            one.setSelection(from, words.length)
        }
        until("the keyboard") {
            hands.showSoftInput(one, 0)
            key("Speak") != null
        }
        heard = ""
        text = ""
        // what came before is over
        Thread.sleep(700)
        asked.clear()
    }

    private fun speak() {
        press("Speak")
        until("recording") { "begin" in asked && key("Stop") != null }
        // past the first look at what is heard
        Thread.sleep(1200)
    }

    private fun close() {
        ui { hands.hideSoftInputFromWindow(one.windowToken, 0) }
        until("the recording dropped") { "drop" in asked }
        Thread.sleep(500)
    }

    private fun stop() {
        press("Stop")
        until("ended") { "end" in asked && key("Speak") != null }
        Thread.sleep(500)
    }

    private fun holds(e: EditText, words: String) = ui { check(e.text.toString() == words) { "the field holds [${e.text}], not [$words]" } }

    private val checks = listOf(
        "the words stand in the field, then the final text" to {
            field("Dear")
            heard = " good mor"
            speak()
            holds(one, "Dear good mor")
            text = " good morning."
            stop()
            holds(one, "Dear good morning.")
        },
        "closed while the words stand: they go" to {
            field("Dear")
            heard = " good mor"
            speak()
            close()
            holds(one, "Dear")
        },
        "selected, closed before any word: it stays" to {
            field("a long paragraph", 0)
            speak()
            close()
            holds(one, "a long paragraph")
        },
        "selected, nothing heard in the end: it stays" to {
            field("a long paragraph", 0)
            speak()
            stop()
            holds(one, "a long paragraph")
        },
        "selected, closed after some words: it stays" to {
            field("a long paragraph", 0)
            heard = "good mor"
            speak()
            holds(one, "a long paragraph")
            close()
            holds(one, "a long paragraph")
        },
        "selected, spoken to the end: the final text takes its place" to {
            field("a long paragraph", 2)
            heard = "good mor"
            speak()
            text = "good morning."
            stop()
            holds(one, "a good morning.")
        },
        "on to a field with text selected: it stays, before any word and after some" to {
            for (words in listOf("", " good mor")) {
                field("Dear")
                heard = words
                ui { two.setText("another paragraph") }
                speak()
                ui {
                    two.requestFocus()
                    two.selectAll()
                    hands.showSoftInput(two, 0)
                }
                until("the recording dropped") { "drop" in asked }
                Thread.sleep(700)
                holds(two, "another paragraph")
                // (its own words may stay in the field that was left: they are the person's there)
                ui { check(one.text.startsWith("Dear")) { "the first holds [${one.text}]" } }
            }
        },
        "nothing heard where words stood: they stay" to {
            field("Dear")
            heard = " good mor"
            speak()
            stop()
            holds(one, "Dear good mor")
        },
        "the field starts anew: the words go on in their place" to {
            field("Dear")
            heard = " good mor"
            speak()
            ui { hands.restartInput(one) }
            Thread.sleep(1200)
            holds(one, "Dear good mor")
            text = " good morning."
            stop()
            holds(one, "Dear good morning.")
        },
        "sent by the app's own button while the words stand: they are not written again" to {
            field("Dear")
            heard = " good mor"
            speak()
            ui { one.setText("") }
            heard = " good morning"
            text = " good morning."
            until("ended") { "end" in asked && key("Speak") != null }
            Thread.sleep(500)
            holds(one, "")
        },
        "the field becomes a password's: the recording is dropped and nothing more is written" to {
            field("Dear")
            speak()
            ui {
                one.inputType = secret
                hands.restartInput(one)
            }
            heard = " good mor"
            until("the recording dropped") { "drop" in asked }
            Thread.sleep(1200)
            holds(one, "Dear")
            check("end" !in asked) { "asked $asked" }
            until("no microphone") { key("Speak") == null && key("Stop") == null }
        },
    )

    private companion object {
        const val TAG = "KeyboardCheck"
    }
}

// Commonty Voice (docs/design/dictation.md, Android voice input): a keyboard
// one speaks into, in any app. The microphone is held while speaking, or
// tapped to start and to stop; the words stand in the field while they are said. It listens only while it
// is on the screen, and never by itself. What may be dictated into, who hears
// it and what is kept is decided in Rust (app/dictation/src/keyboard.rs).
package org.commonty.app

import android.content.Intent
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.inputmethodservice.InputMethodService
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject
import java.util.concurrent.Executors

class VoiceKeyboard : InputMethodService() {
    private val main = Handler(Looper.getMainLooper())

    // one call at a time, in their order
    private val calls = Executors.newSingleThreadExecutor()

    // the recording under way: its number once it has one, and the field it is for
    private class Going(var field: JSONObject, var into: InputConnection?) {
        var run = -1L
        var ending = false

        // the words so far as they stand in the field, underlined, and whether
        // the field has said so; and whether the person or the app took them
        // since: sent, moved on, written over
        var words = ""
        var standing = false
        var taken = false
    }

    private var going: Going? = null
    private var colours = Colours(false)
    private var words: TextView? = null
    private var mic: ImageButton? = null
    private var open: TextView? = null

    // the app's own colours (app/web/kit/kit.css), by day and by night
    private class Colours(dark: Boolean) {
        val ground = Color.parseColor(if (dark) "#0F1F33" else "#EEF1F5")
        val key = Color.parseColor(if (dark) "#1D4470" else "#FFFFFF")
        val ink = Color.parseColor(if (dark) "#FFFFFF" else "#1A1F1C")
        val accent = Color.parseColor("#1D5C42")
        val live = Color.parseColor("#B3401F")
    }

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    override fun onCreateInputView(): View {
        val night = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        colours = Colours(night)
        val said = TextView(this).apply {
            textSize = 16f
            setTextColor(colours.ink)
            gravity = Gravity.CENTER
            minLines = 2
            maxLines = 4
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        val go = TextView(this).apply {
            text = "Open Commonty"
            textSize = 16f
            setTextColor(Color.WHITE)
            gravity = Gravity.CENTER
            minHeight = dp(48)
            setPadding(dp(20), 0, dp(20), 0)
            background = shape(colours.accent, dp(10))
            visibility = View.GONE
            setOnClickListener { openCommonty() }
        }
        val speak = key(R.drawable.ic_voice_mic, "Speak", 80, colours.accent, Color.WHITE) { tapped() }.apply { setOnTouchListener { v, e -> pressed(v, e) } }
        val keys = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(key(R.drawable.ic_voice_keyboard, "Back to your keyboard", 48, colours.key, colours.ink) { leave() }, margins(48))
            addView(space(), LinearLayout.LayoutParams(0, dp(48), 1f).apply { setMargins(dp(4), 0, dp(4), 0) })
            addView(key(R.drawable.ic_voice_back, "Delete", 48, colours.key, colours.ink) { delete() }.apply {
                // held: on and on
                setOnLongClickListener { v ->
                    v.post(object : Runnable {
                        override fun run() {
                            if (!v.isPressed) return
                            delete()
                            v.postDelayed(this, 60)
                        }
                    })
                    true
                }
            }, margins(48))
            // what this field's own Enter does: a new line, or Send, Search, Next
            addView(key(R.drawable.ic_voice_enter, "Enter", 48, colours.key, colours.ink) { stop { sendKeyChar('\n') } }, margins(48))
        }
        words = said
        open = go
        mic = speak
        val wrap = LinearLayout.LayoutParams.WRAP_CONTENT
        val match = LinearLayout.LayoutParams.MATCH_PARENT
        val all = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setBackgroundColor(colours.ground)
            addView(said, LinearLayout.LayoutParams(match, wrap).apply { setMargins(dp(20), dp(16), dp(20), dp(12)) })
            addView(go, LinearLayout.LayoutParams(wrap, wrap).apply { bottomMargin = dp(12) })
            addView(speak, LinearLayout.LayoutParams(dp(80), dp(80)))
            addView(keys, LinearLayout.LayoutParams(match, wrap).apply { setMargins(dp(8), dp(16), dp(8), dp(8)) })
        }
        // clear of the phone's own bar
        ViewCompat.setOnApplyWindowInsetsListener(all) { v, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            v.setPadding(bars.left, 0, bars.right, bars.bottom)
            insets
        }
        return all
    }

    private fun margins(size: Int) = LinearLayout.LayoutParams(dp(size), dp(48)).apply { setMargins(dp(4), 0, dp(4), 0) }

    private fun shape(colour: Int, radius: Int) = RippleDrawable(
        ColorStateList.valueOf(0x33888888),
        GradientDrawable().apply { setColor(colour); cornerRadius = radius.toFloat() },
        null,
    )

    private fun key(icon: Int, name: String, size: Int, colour: Int, ink: Int, tap: () -> Unit) = ImageButton(this).apply {
        setImageResource(icon)
        imageTintList = ColorStateList.valueOf(ink)
        contentDescription = name
        background = shape(colour, if (size > 48) dp(size) / 2 else dp(8))
        scaleType = android.widget.ImageView.ScaleType.FIT_CENTER
        val inside = if (size > 48) dp(22) else dp(12)
        setPadding(inside, inside, inside, inside)
        setOnClickListener { tap() }
    }

    private fun space() = TextView(this).apply {
        text = "Space"
        textSize = 14f
        gravity = Gravity.CENTER
        setTextColor(colours.ink)
        background = shape(colours.key, dp(8))
        setOnClickListener { stop { currentInputConnection?.commitText(" ", 1) } }
    }

    // --- what the field and the phone tell

    override fun onEvaluateFullscreenMode() = false

    override fun onStartInput(info: EditorInfo?, restarting: Boolean) {
        super.onStartInput(info, restarting)
        // another field: what was said for the one before is not for this one
        if (restarting) again(info) else drop()
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        if (going == null) look()
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        drop()
        super.onFinishInputView(finishingInput)
    }

    override fun onWindowHidden() {
        drop()
        super.onWindowHidden()
    }

    override fun onDestroy() {
        drop()
        main.removeCallbacksAndMessages(null)
        calls.shutdown()
        super.onDestroy()
    }

    override fun onUpdateSelection(oldStart: Int, oldEnd: Int, newStart: Int, newEnd: Int, wordsStart: Int, wordsEnd: Int) {
        super.onUpdateSelection(oldStart, oldEnd, newStart, newEnd, wordsStart, wordsEnd)
        selected = newStart != newEnd
        val g = going ?: return
        if (wordsStart >= 0) {
            g.standing = true
        } else if (g.standing && !g.taken) {
            held(g, if (selected) -1 else newEnd)
        }
    }

    // Text the person has selected. Android puts whatever is written in its
    // place while no words of ours stand in the field: so nothing is written
    // then but the final text, and never an empty one
    private var selected = false
    private fun selected(into: InputConnection) = into.getSelectedText(0)?.isNotEmpty() ?: selected

    // The same field once more, with a connection of its own, and perhaps of
    // another kind: a password's, where nothing may be said
    private fun again(info: EditorInfo?) {
        val g = going ?: return
        g.into = currentInputConnection
        g.field = field().put("before", g.field.optString("before"))
        if (g.words.isNotEmpty() && !g.taken) held(g, info?.initialSelEnd ?: -1)
        if (g.run >= 0) ask("level", g, g.field) { r -> if (going === g && r.optBoolean("dropped")) refused() }
    }

    // The field let go of our words: they are still ours where they stand
    // right before the cursor, at `end`. Elsewhere they are the person's, and
    // nothing is written a second time: what was said is in the history
    private fun held(g: Going, end: Int) {
        val from = end - g.words.length
        val there = from >= 0 && g.into?.getTextBeforeCursor(g.words.length, 0)?.toString() == g.words
        if (there && g.into?.setComposingRegion(from, end) == true) return
        g.taken = true
        stop {}
    }

    // Nothing may be said into this field any more
    private fun refused() {
        drop()
        look()
    }

    private fun field(): JSONObject {
        val info = currentInputEditorInfo
        val name = info?.packageName ?: ""
        // as the person knows the app, where Android tells
        val app = try {
            packageManager.getApplicationLabel(packageManager.getApplicationInfo(name, 0)).toString()
        } catch (_: Exception) {
            name
        }
        return JSONObject().put("type", info?.inputType ?: 0).put("options", info?.imeOptions ?: 0).put("app", app)
    }

    // --- speaking

    private fun ask(action: String, going: Going?, field: JSONObject, then: (JSONObject) -> Unit) {
        if (calls.isShutdown) return
        calls.execute {
            val a = JSONObject().put("do", action).put("field", field)
            if (going != null) a.put("run", going.run)
            val r = Voice.call(a)
            main.post { then(r) }
        }
    }

    private fun show(text: String, canOpen: Boolean = false) {
        words?.text = text
        open?.visibility = if (canOpen) View.VISIBLE else View.GONE
    }

    private fun paint() {
        val live = going?.ending == false
        mic?.apply {
            setImageResource(if (live) R.drawable.ic_voice_stop else R.drawable.ic_voice_mic)
            contentDescription = if (live) "Stop" else "Speak"
            background = shape(if (live) colours.live else colours.accent, dp(40))
            isEnabled = going?.ending != true
            alpha = if (isEnabled) 1f else 0.5f
        }
    }

    // Whether something can be said here, before the person tries
    private fun look() {
        paint()
        show("")
        ask("look", null, field()) { r ->
            if (going != null) return@ask
            val say = r.optString("say")
            show(say.ifEmpty { "Tap to speak" }, r.optBoolean("open"))
            mic?.isEnabled = say.isEmpty()
            mic?.alpha = if (say.isEmpty()) 1f else 0.5f
        }
    }

    // a key ends what is being said, and comes after it
    private fun delete() = stop { sendDownUpKeyEvents(KeyEvent.KEYCODE_DEL) }

    // when the press that began the recording came
    private var since = 0L

    // The finger on the microphone; a screen reader's tap comes to `tapped`
    private fun pressed(v: View, e: MotionEvent): Boolean {
        if (!v.isEnabled) return false
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                since = if (going == null) e.eventTime else 0
                v.isPressed = true
                tapped()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                v.isPressed = false
                if (since > 0 && e.eventTime - since > HELD) stop {}
                since = 0
            }
        }
        return true
    }

    private companion object {
        // longer than a tap: letting go ends it (core/voice/src/session.rs, TAP)
        const val HELD = 300L
    }

    private fun tapped() {
        val now = going
        if (now != null) return stop {}
        if (!VoicePermission.granted(this)) {
            startActivity(Intent(this, VoicePermission::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return
        }
        val before = currentInputConnection?.getTextBeforeCursor(1, 0)?.toString() ?: ""
        val g = Going(field().put("before", before), currentInputConnection)
        going = g
        paint()
        show("Listening")
        ask("begin", null, g.field) { r ->
            g.run = r.optLong("run", -1)
            when {
                // gone while it began: the microphone that is open now is closed again
                going !== g -> if (g.run >= 0) end("drop", g) {}
                g.run < 0 -> {
                    going = null
                    paint()
                    show(r.optString("say"), r.optBoolean("open"))
                }
                g.ending -> finish(g)
                else -> main.postDelayed({ follow(g) }, 300)
            }
        }
    }

    // The words so far, twice a second: they stand in the field, underlined
    private fun follow(g: Going) {
        if (going !== g || g.ending) return
        val asked = g.field
        ask("level", g, asked) { r ->
            if (going !== g || g.ending) return@ask
            // of the field as it was: it lets go of our words first
            if (g.field !== asked) {
                main.postDelayed({ follow(g) }, 500)
                return@ask
            }
            if (r.optBoolean("dropped")) return@ask refused()
            if (r.optLong("run", -1) != g.run) {
                // it ended by itself: what was heard stays
                currentInputConnection?.finishComposingText()
                going = null
                paint()
                show(r.optString("say").ifEmpty { "The recording ended" }, r.optBoolean("open"))
                return@ask
            }
            val heard = r.optString("heard")
            val stand = g.into?.let { it === currentInputConnection && !selected(it) } == true
            if (heard.isNotBlank() && stand) {
                g.into?.setComposingText(heard, 1)
                g.words = heard
            }
            val by = r.optJSONObject("heardBy")?.optString("name").orEmpty()
            val who = if (by.isEmpty()) "Listening" else "Heard by $by"
            // over a selection the words stand here until the final text takes its place
            show(if (heard.isNotBlank() && g.words.isEmpty()) "$who\n${heard.trim().takeLast(80)}" else who)
            main.postDelayed({ follow(g) }, 500)
        }
    }

    private var afterwards: () -> Unit = {}

    private fun stop(then: () -> Unit) {
        val g = going ?: return then()
        afterwards = then
        if (g.ending) return
        g.ending = true
        paint()
        show("Writing")
        // one that has no number yet ends when it gets it
        if (g.run >= 0) finish(g)
    }

    private fun finish(g: Going) {
        val asked = g.field
        end("end", g) { r ->
            when {
                going !== g -> {}
                r.optBoolean("dropped") -> refused()
                // it started anew meanwhile: may this still be written there?
                g.field !== asked -> end("level", g) { now ->
                    if (going === g) if (now.optBoolean("dropped")) refused() else write(g, r)
                }
                else -> write(g, r)
            }
        }
    }

    private fun write(g: Going, r: JSONObject) {
        going = null
        paint()
        val say = r.optString("say")
        if (say.isEmpty()) {
            val text = r.optString("text")
            // in place of the words so far, unless those are the person's now
            if (text.isNotEmpty() && !g.taken && g.into === currentInputConnection) {
                g.into?.commitText(text, 1)
            } else {
                currentInputConnection?.finishComposingText()
            }
            show("Tap to speak")
        } else {
            currentInputConnection?.finishComposingText()
            show(say, r.optBoolean("open"))
        }
        val then = afterwards
        afterwards = {}
        if (say.isEmpty()) then()
    }

    private fun end(how: String, g: Going, then: (JSONObject) -> Unit) = ask(how, g, g.field, then)

    // The keyboard or its field goes: nothing more is heard, and what was
    // said is thrown away
    private fun drop() {
        val g = going ?: return
        going = null
        afterwards = {}
        // cleared only where our own words stand, in the field they were said for
        g.into?.takeIf { it === currentInputConnection }?.apply {
            if (g.words.isNotEmpty() && !g.taken && !selected(this)) setComposingText("", 1)
            finishComposingText()
        }
        paint()
        if (g.run >= 0 && !g.ending) end("drop", g) {}
    }

    // Back to the keyboard one came from, with what was said written first
    private fun leave() = stop {
        if (!switchToPreviousInputMethod()) getSystemService(InputMethodManager::class.java).showInputMethodPicker()
    }

    private fun openCommonty() {
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP))
    }
}

// The translator's voice: Android's own text-to-speech, only with a voice
// that needs no network. The speech is taken as sound in memory (the file it
// would be written to is /dev/null) and played, as it is made, on the output
// the app names:
// the earbuds or the phone's speaker. What was meant for earbuds never plays
// on the speaker. The app queues and routes (app/translate/src/voice.rs)
package org.commonty.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTimestamp
import android.media.AudioTrack
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import android.util.Log
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

object TranslateVoice {
    private const val EARBUDS = "earbuds"

    // our own echo canceller has this long after the speaker stops
    private const val TAIL_MS = 300L
    private const val LOOK_MS = 2000L

    // an engine silent for so long in the middle of a piece has given up
    private const val STUCK_MS = 5000L

    private var tts: TextToSpeech? = null

    @Volatile
    private var ready = false

    // the engine said whether it can speak; what was asked for before that
    private var answered = false
    private val early = ArrayList<() -> Unit>()

    @Volatile
    private var audio: AudioManager? = null

    // moved on by every hush: what was on its way is dropped
    @Volatile
    private var generation = 0

    // and by the earbuds going: theirs alone
    @Volatile
    private var earGeneration = 0

    private class Saying(val id: Long, val out: String, val generation: Int, val earGeneration: Int, val made: Int) {
        val asked = System.nanoTime()

        // as fast as it is to be heard; `made`: as fast as the engine speaks it.
        // Both in hundredths of the voice's own
        @Volatile
        var pace = made

        // set before the first sound
        var rate = 0
        var channels = 1

        // made and not yet played; an empty one is the end
        val sound = LinkedBlockingQueue<ByteArray>()
        var begun = false

        fun end() = sound.put(ByteArray(0))
    }

    private val saying = ConcurrentHashMap<String, Saying>()

    // asked for and not yet over
    private val open = ConcurrentHashMap<Long, Saying>()

    // one player for each output, so the two can be heard at once
    private val players = HashMap<String, Handler>()

    // the longest pause inside a piece, in ms: as the voice makes them at its own
    // speed; while it catches up 300, and 100 from 1.3 on (voice.rs, NORMAL).
    // A stop inside a word is shorter than that
    private fun pause(speed: Int) = if (speed <= 100) 60_000 else maxOf(100, 300 - (speed - 100) * 20 / 3)

    private external fun playing(speaker: Boolean, on: Boolean)

    private external fun said(id: Long)

    private external fun earbudsGone()

    @Synchronized
    private fun start(context: Context) {
        if (tts != null) return
        val app = context.applicationContext
        val manager = app.getSystemService(AudioManager::class.java)
        audio = manager
        val main = Handler(Looper.getMainLooper())
        manager.registerAudioDeviceCallback(
            object : AudioDeviceCallback() {
                override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) {
                    if (removed.any { isEarbud(it) } && earbud() == null) gone()
                }
            },
            main,
        )
        // said before the system moves what is playing to the speaker
        ContextCompat.registerReceiver(
            app,
            object : BroadcastReceiver() {
                override fun onReceive(c: Context, i: Intent) = gone()
            },
            IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        tts = TextToSpeech(app) { status ->
            val waited = synchronized(this) {
                ready = status == TextToSpeech.SUCCESS
                answered = true
                early.toList().also { early.clear() }
            }
            waited.forEach { it() }
        }.apply {
            setOnUtteranceProgressListener(listener)
        }
    }

    private fun gone() {
        earGeneration++
        earbudsGone()
    }

    private fun isEarbud(d: AudioDeviceInfo) = d.type == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP ||
        d.type == AudioDeviceInfo.TYPE_WIRED_HEADPHONES || d.type == AudioDeviceInfo.TYPE_WIRED_HEADSET ||
        d.type == AudioDeviceInfo.TYPE_USB_HEADSET || d.type == AudioDeviceInfo.TYPE_HEARING_AID ||
        d.type == AudioDeviceInfo.TYPE_BLE_HEADSET

    private fun outputs() = audio?.getDevices(AudioManager.GET_DEVICES_OUTPUTS) ?: emptyArray()

    private fun earbud() = outputs().firstOrNull { isEarbud(it) }

    private fun speaker() = outputs().firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }

    // what typed text goes into (core/translate/src/tongues.rs)
    private val LANGUAGES = listOf("en", "zh", "id", "ms", "cs", "es", "fr", "nl", "pt", "vi", "tr", "ru", "uk", "ar", "ko", "ja")

    private fun voices(): Collection<Voice> = runCatching { tts?.voices }.getOrNull() ?: emptySet()

    // a voice for `lang` ("zh": Mandarin) that is installed and needs no network
    private fun voice(lang: String, all: Collection<Voice> = voices()): Voice? {
        // engines name a language by two letters or three, and Indonesian also by its old two
        val named = Locale(lang).isO3Language
        return all.filter { v ->
            val l = runCatching { v.locale.isO3Language }.getOrNull()
            val spoken = if (lang == "zh") (l == "zho" || l == "cmn") && v.locale.country != "HK" else l == named
            spoken && !v.isNetworkConnectionRequired && TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in v.features
        }.maxByOrNull { it.quality }
    }

    // the languages with no voice, and when the engine was last asked: the
    // screen asks several times a second, a voice is installed rarely
    private var lacking = emptyList<String>()
    private var lookedAt = 0L

    @Synchronized
    fun state(context: Context): JSONObject {
        start(context)
        // unknown until the engine answers: not said to be missing before
        val now = SystemClock.elapsedRealtime()
        if (ready && (lookedAt == 0L || now - lookedAt > LOOK_MS)) {
            val all = voices()
            lacking = LANGUAGES.filter { voice(it, all) == null }
            lookedAt = now
        }
        return JSONObject().put("earbuds", earbud() != null).put("missing", JSONArray(lacking))
    }

    // `speed`: in hundredths of the voice's own
    fun say(context: Context, id: Long, text: String, lang: String, out: String, speed: Int) {
        start(context)
        val asked = generation
        val waits = synchronized(this) {
            if (!answered) early.add { if (generation == asked) say(context, id, text, lang, out, speed) else said(id) }
            !answered
        }
        if (waits) return
        val engine = tts
        val found = voice(lang)
        if (engine == null || found == null) {
            said(id)
            return
        }
        val key = id.toString()
        val piece = Saying(id, out, generation, earGeneration, speed)
        saying[key] = piece
        open[id] = piece
        engine.voice = found
        engine.setSpeechRate(speed / 100f)
        if (engine.synthesizeToFile(text, null, File("/dev/null"), key) != TextToSpeech.SUCCESS) {
            saying.remove(key)
            open.remove(id)
            said(id)
        }
    }

    fun pace(id: Long, speed: Int) {
        open[id]?.pace = speed
    }

    private val listener = object : UtteranceProgressListener() {
        override fun onStart(utteranceId: String) {}

        override fun onBeginSynthesis(utteranceId: String, sampleRateInHz: Int, audioFormat: Int, channelCount: Int) {
            val s = saying[utteranceId] ?: return
            // 16-bit sound, what every engine gives for a file
            if (audioFormat == AudioFormat.ENCODING_PCM_16BIT) s.rate = sampleRateInHz
            s.channels = channelCount
        }

        // played from here on, while the rest is still made
        override fun onAudioAvailable(utteranceId: String, audio: ByteArray) {
            val s = saying[utteranceId] ?: return
            if (s.rate == 0 || audio.isEmpty()) return
            s.sound.put(audio)
            if (!s.begun) {
                s.begun = true
                player(s.out).post { play(s) }
            }
        }

        override fun onDone(utteranceId: String) = over(utteranceId)

        @Deprecated("the older form")
        override fun onError(utteranceId: String) = over(utteranceId)

        private fun over(utteranceId: String) {
            val s = saying.remove(utteranceId) ?: return
            if (s.begun) {
                s.end()
            } else {
                open.remove(s.id)
                said(s.id)
            }
        }

        override fun onStop(utteranceId: String, interrupted: Boolean) = over(utteranceId)
    }

    @Synchronized
    private fun player(out: String): Handler = players.getOrPut(out) {
        Handler(HandlerThread("voice-$out").apply { start() }.looper)
    }

    private fun play(s: Saying) {
        val ears = s.out == EARBUDS
        val dropped = { s.generation != generation || (ears && s.earGeneration != earGeneration) }
        val device = if (ears) earbud() else speaker()
        if (dropped() || device == null) {
            forget(s)
            said(s.id)
            return
        }
        val mask = if (s.channels == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
        val format = AudioFormat.Builder().setSampleRate(s.rate).setChannelMask(mask).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build()
        val track = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(format)
            // room for a voice made faster while it is heard
            .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(s.rate, mask, AudioFormat.ENCODING_PCM_16BIT) * 3 / 2, s.rate / 5))
            .build()
        // refused: not played anywhere else
        if (!track.setPreferredDevice(device)) {
            track.release()
            forget(s)
            said(s.id)
            return
        }
        // else it waits until its whole buffer is full
        if (Build.VERSION.SDK_INT >= 31) track.setStartThresholdInFrames(s.rate / 25)
        if (!ears) {
            player(s.out).removeCallbacks(quiet)
            playing(true, true)
        }
        var heard = 0L
        var frames = 0
        val frame = 2 * s.channels
        var paced = s.made
        try {
            track.play()
            val off = { dropped() || (ears && track.routedDevice?.let { isEarbud(it) } == false) }
            val stamp = AudioTimestamp()
            // when its first sound left the phone, the output's own delay in it
            val look = {
                if (heard == 0L && track.getTimestamp(stamp) && stamp.framePosition > 0) {
                    heard = stamp.nanoTime - stamp.framePosition * 1_000_000_000L / s.rate
                }
            }
            // a tenth of a second at a time, so that it falls silent at once
            val write = { sound: ByteArray, from: Int, to: Int ->
                var at = from
                while (at < to && !off()) {
                    if (s.pace != paced) {
                        paced = s.pace
                        // its pitch stays. Refused: only the next piece changes
                        runCatching { track.playbackParams = track.playbackParams.setPitch(1f).setSpeed(paced / s.made.toFloat()) }
                    }
                    val n = track.write(sound, at, minOf(s.rate / 10 * frame, to - at))
                    if (n <= 0) break
                    at += n
                    look()
                }
                (at - from) / frame
            }
            val ends = VoiceEnds(s.rate, s.channels, pause(s.made)) { sound, from, to -> frames += write(sound, from, to) }
            var waited = 0L
            while (!off() && waited < STUCK_MS) {
                val sound = s.sound.poll(100, TimeUnit.MILLISECONDS)
                if (sound == null) {
                    waited += 100
                    continue
                }
                if (sound.isEmpty()) break
                waited = 0
                ends.take(sound)
                sound.fill(0)
            }
            ends.end()
            // the next one's sound is made while the last of this is heard
            said(s.id)
            // a last bit shorter than the buffer would not be played: silence
            // after it pushes it out
            val push = ByteArray(track.bufferSizeInFrames * frame)
            write(push, 0, push.size)
            waited = 0
            while (!off() && track.playbackHeadPosition < frames && waited < 3000) {
                Thread.sleep(20)
                waited += 20
                look()
            }
            track.pause()
            track.flush()
        } finally {
            track.release()
            forget(s)
            // how long each part took, and no word of what was said
            if (heard != 0L) Log.i("Commonty", "translate: piece ${s.id}: heard ${(heard - s.asked) / 1_000_000} ms after it was asked, ${frames * 1000L / s.rate} ms long")
            if (!ears) player(s.out).postDelayed(quiet, TAIL_MS)
            // also where it broke off before; a second time says nothing
            said(s.id)
        }
    }

    // the speaker is silent, and no piece came right after the last
    private val quiet = Runnable { playing(true, false) }

    // what was made and is not played
    private fun forget(s: Saying) {
        open.remove(s.id)
        while (true) (s.sound.poll() ?: return).fill(0)
    }

    fun hush() {
        generation++
        tts?.stop()
        // a player waiting for more need not
        saying.values.forEach { it.end() }
        saying.clear()
        open.clear()
    }

    fun settings(context: Context) {
        context.startActivity(Intent("com.android.settings.TTS_SETTINGS").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

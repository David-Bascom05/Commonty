// The translator's voice: Android's own text-to-speech, only with a voice
// that needs no network. The speech is taken as sound in memory (the file it
// would be written to is /dev/null) and played on the output the app names:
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
import android.media.AudioTrack
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.ConcurrentHashMap

object TranslateVoice {
    private const val EARBUDS = "earbuds"

    // our own echo canceller has this long after the speaker stops
    private const val TAIL_MS = 300L
    private const val LOOK_MS = 2000L

    private var tts: TextToSpeech? = null

    @Volatile
    private var ready = false

    @Volatile
    private var audio: AudioManager? = null

    // moved on by every hush: what was on its way is dropped
    @Volatile
    private var generation = 0

    // and by the earbuds going: theirs alone
    @Volatile
    private var earGeneration = 0

    private class Saying(val id: Long, val out: String, val generation: Int, val earGeneration: Int) {
        var rate = 0
        var channels = 1
        val sound = ByteArrayOutputStream()
    }

    private val saying = ConcurrentHashMap<String, Saying>()

    // one player for each output, so the two can be heard at once
    private val players = HashMap<String, Handler>()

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
        tts = TextToSpeech(app) { status -> ready = status == TextToSpeech.SUCCESS }.apply {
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

    // a voice for `lang` ("en", "zh": Mandarin) that is installed and needs no network
    private fun voice(lang: String): Voice? {
        val all = runCatching { tts?.voices }.getOrNull() ?: return null
        return all.filter { v ->
            val l = v.locale.language
            val spoken = if (lang == "zh") (l == "zh" || l == "zho" || l == "cmn") && v.locale.country != "HK" else l == "en" || l == "eng"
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
            lacking = listOf("en", "zh").filter { voice(it) == null }
            lookedAt = now
        }
        return JSONObject().put("earbuds", earbud() != null).put("missing", JSONArray(lacking))
    }

    fun say(context: Context, id: Long, text: String, lang: String, out: String) {
        start(context)
        val engine = tts
        val found = voice(lang)
        if (engine == null || found == null) {
            said(id)
            return
        }
        val key = id.toString()
        saying[key] = Saying(id, out, generation, earGeneration)
        engine.voice = found
        if (engine.synthesizeToFile(text, null, File("/dev/null"), key) != TextToSpeech.SUCCESS) {
            saying.remove(key)
            said(id)
        }
    }

    private val listener = object : UtteranceProgressListener() {
        override fun onStart(utteranceId: String) {}

        override fun onBeginSynthesis(utteranceId: String, sampleRateInHz: Int, audioFormat: Int, channelCount: Int) {
            val s = saying[utteranceId] ?: return
            // 16-bit sound, what every engine gives for a file
            if (audioFormat == AudioFormat.ENCODING_PCM_16BIT) s.rate = sampleRateInHz
            s.channels = channelCount
        }

        override fun onAudioAvailable(utteranceId: String, audio: ByteArray) {
            saying[utteranceId]?.sound?.write(audio)
        }

        override fun onDone(utteranceId: String) {
            val s = saying.remove(utteranceId) ?: return
            player(s.out).post { play(s) }
        }

        @Deprecated("the older form")
        override fun onError(utteranceId: String) {
            saying.remove(utteranceId)?.let { said(it.id) }
        }

        override fun onStop(utteranceId: String, interrupted: Boolean) {
            saying.remove(utteranceId)
        }
    }

    @Synchronized
    private fun player(out: String): Handler = players.getOrPut(out) {
        Handler(HandlerThread("voice-$out").apply { start() }.looper)
    }

    private fun play(s: Saying) {
        val ears = s.out == EARBUDS
        val dropped = { s.generation != generation || (ears && s.earGeneration != earGeneration) }
        val device = if (ears) earbud() else speaker()
        val sound = s.sound.toByteArray()
        if (dropped() || device == null || s.rate == 0 || sound.isEmpty()) {
            sound.fill(0)
            said(s.id)
            return
        }
        val mask = if (s.channels == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
        val format = AudioFormat.Builder().setSampleRate(s.rate).setChannelMask(mask).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build()
        val track = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(format)
            .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(s.rate, mask, AudioFormat.ENCODING_PCM_16BIT), s.rate / 5))
            .build()
        // refused: not played anywhere else
        if (!track.setPreferredDevice(device)) {
            track.release()
            sound.fill(0)
            said(s.id)
            return
        }
        if (!ears) playing(true, true)
        try {
            track.play()
            val step = s.rate / 10 * 2 * s.channels
            var at = 0
            val off = { dropped() || (ears && track.routedDevice?.let { isEarbud(it) } == false) }
            while (at < sound.size && !off()) {
                val n = track.write(sound, at, minOf(step, sound.size - at))
                if (n <= 0) break
                at += n
            }
            val frames = at / 2 / s.channels
            var waited = 0
            while (!off() && track.playbackHeadPosition < frames && waited < 3000) {
                Thread.sleep(20)
                waited += 20
            }
            track.pause()
            track.flush()
        } finally {
            track.release()
            sound.fill(0)
            if (!ears) {
                Thread.sleep(TAIL_MS)
                playing(true, false)
            }
            said(s.id)
        }
    }

    fun hush() {
        generation++
        tts?.stop()
        saying.clear()
    }

    fun settings(context: Context) {
        context.startActivity(Intent("com.android.settings.TTS_SETTINGS").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

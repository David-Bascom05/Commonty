// The microphone while the translator runs: a foreground service of the
// microphone type, its notification with Stop. The sound goes straight to
// Rust (app/translate) and is wiped; nothing is written. Started from the
// front only (Phone.translateMic); it goes when Stop is pressed, or the
// app locks
package org.commonty.app

import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

class TranslateService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    @Volatile
    private var recorder: AudioRecord? = null
    private var thread: Thread? = null
    // the phone will speak: its own voice is to be taken out of what it hears
    private var echo = false

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == STOP) {
            // the person's Stop, in the notification: the app is told
            ended(false)
            stopSelf()
            return START_NOT_STICKY
        }
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = NotificationChannel(CHANNEL, "Translating", NotificationManager.IMPORTANCE_LOW)
            getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val stop = PendingIntent.getService(this, 1, Intent(this, TranslateService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
        val note = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle("Translating")
            .setContentIntent(open)
            .addAction(0, "Stop", stop)
            .setOngoing(true)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 30) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
        try {
            ServiceCompat.startForeground(this, NOTE, note, type)
        } catch (e: Exception) {
            // refused from the background, or the permission taken back
            ended(true)
            stopSelf()
            return START_NOT_STICKY
        }
        val wanted = intent?.getBooleanExtra(ECHO, false) ?: false
        if (thread != null && wanted != echo) quiet()
        echo = wanted
        if (thread == null) listen()
        return START_NOT_STICKY
    }

    // the permission is asked before the service is started (Phone.translateAsk)
    @SuppressLint("MissingPermission")
    private fun listen() {
        val format = AudioFormat.CHANNEL_IN_MONO
        val least = AudioRecord.getMinBufferSize(RATE, format, AudioFormat.ENCODING_PCM_16BIT)
        val r = try {
            val source = if (echo) MediaRecorder.AudioSource.VOICE_COMMUNICATION else MediaRecorder.AudioSource.VOICE_RECOGNITION
            AudioRecord(source, RATE, format, AudioFormat.ENCODING_PCM_16BIT, maxOf(least, RATE))
        } catch (e: Exception) {
            null
        }
        if (r == null || r.state != AudioRecord.STATE_INITIALIZED) {
            r?.release()
            ended(true)
            stopSelf()
            return
        }
        recorder = r
        // the phone's own microphone hears both people; an earbud's would
        // drop Bluetooth to the quality of a call
        getSystemService(AudioManager::class.java).getDevices(AudioManager.GET_DEVICES_INPUTS)
            .firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_MIC }
            ?.let { r.preferredDevice = it }
        val canceller = if (echo && AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(r.audioSessionId) else null
        canceller?.enabled = true
        // a call or another app may take the sound: Android then hands silence
        // here, and says so
        val watch = if (Build.VERSION.SDK_INT >= 29) {
            object : AudioManager.AudioRecordingCallback() {
                private var was = false

                override fun onRecordingConfigChanged(configs: MutableList<AudioRecordingConfiguration>) {
                    val now = configs.any { it.clientAudioSessionId == r.audioSessionId && it.isClientSilenced }
                    if (recorder !== r || now == was) return
                    was = now
                    held(now)
                }
            }.also { r.registerAudioRecordingCallback(mainExecutor, it) }
        } else {
            null
        }
        r.startRecording()
        thread = Thread {
            // a tenth of a second at a time, one buffer, wiped after use
            // 40 ms: half of what the engine hears at once (talk.rs, STEP)
            val sound = ShortArray(RATE / 25)
            while (recorder === r) {
                val n = r.read(sound, 0, sound.size)
                if (n < 0) break
                if (n > 0 && recorder === r) heard(sound, n)
                sound.fill(0)
            }
            // the read failed, and nobody asked it to end
            if (recorder === r) {
                ended(true)
                stopSelf()
            }
            if (Build.VERSION.SDK_INT >= 29 && watch != null) r.unregisterAudioRecordingCallback(watch)
            canceller?.release()
            r.release()
        }.also { it.start() }
    }

    private fun quiet() {
        val r = recorder
        recorder = null
        // unblocks a read; the thread releases it
        runCatching { r?.stop() }
        thread = null
    }

    override fun onDestroy() {
        quiet()
        MainActivity.activity()?.let { a -> a.runOnUiThread { Phone.awake(a, false) } }
        super.onDestroy()
    }

    private external fun heard(sound: ShortArray, length: Int)

    // `lost`: not the person's Stop
    private external fun ended(lost: Boolean)

    private external fun held(on: Boolean)

    companion object {
        const val ECHO = "echo"
        private const val CHANNEL = "translating"
        private const val NOTE = 3
        private const val RATE = 16000
        private const val STOP = "org.commonty.app.STOP_TRANSLATING"
    }
}

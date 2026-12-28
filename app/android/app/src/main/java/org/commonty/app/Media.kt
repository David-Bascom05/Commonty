// Music on the phone's own controls (docs/design/music.md, Media controls):
// the lock screen, the notification, headphones and the car's buttons, with
// the system's MediaSession and a mediaPlayback foreground service, so that
// music plays on with the screen off and Commonty locked.
//
// The player is Rust's (app/music, music_phone.rs). This side holds only the
// titles and covers of the queue, in memory, told while Commonty is
// unlocked; it asks the player what plays and passes each press to it.
package org.commonty.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import kotlin.math.abs

object Media {
    class Song(val title: String, val artist: String, val album: String, val art: String?)

    /** What the player says; [id] null when there is nothing to play */
    class Now(val id: String?, val playing: Boolean, val ms: Long, val length: Long, val asked: Long)

    private const val SIDE = 256 // a cover's longest side here, about

    // one at a time and in order: a press, then the look at what it did
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())

    // set with the first queue, once Rust answers `now` and `press`
    @Volatile
    private var ready = false

    @Volatile
    var songs: Map<String, Song> = emptyMap()
        private set
    val covers = ConcurrentHashMap<String, Bitmap>()

    // on the main thread only
    var service: MediaService? = null
    private var starting = false

    @JvmStatic
    external fun now(): String

    @JvmStatic
    external fun press(op: String, ms: Long)

    fun queue(context: Context, json: String): JSONArray {
        val list = JSONArray(json)
        val told = HashMap<String, Song>()
        for (i in 0 until list.length()) {
            val s = list.getJSONObject(i)
            told[s.getString("id")] =
                Song(s.optString("title"), s.optString("artist"), s.optString("album"), if (s.isNull("art")) null else s.optString("art"))
        }
        take(told)
        ready = true
        look(context)
        return JSONArray(covers.keys.toList())
    }

    @Synchronized
    private fun take(told: Map<String, Song>) {
        songs = told
        covers.keys.retainAll(told.values.mapNotNull { it.art }.toSet())
    }

    fun cover(context: Context, art: String, bytes: ByteArray) {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        var part = 1
        while (maxOf(size.outWidth, size.outHeight) / (part * 2) >= SIDE) part *= 2
        val small = BitmapFactory.Options().apply {
            inSampleSize = part
            inPreferredConfig = Bitmap.Config.RGB_565
        }
        val picture = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, small) ?: return
        // another queue meanwhile: not of these songs
        if (songs.values.none { it.art == art }) return
        covers[art] = picture
        look(context)
    }

    /** The queue is gone, and with it what was known of it; a newer one told meanwhile stays */
    @Synchronized
    private fun forget(old: Map<String, Song>) {
        if (songs !== old) return
        songs = emptyMap()
        covers.clear()
    }

    /** Looks at the player: the service starts when it plays, shows what changed, and goes with the queue */
    fun look(context: Context) {
        if (!ready) return
        val app = context.applicationContext
        worker.execute {
            val told = songs
            val now = read()
            if (now.id == null) forget(told)
            main.post { show(app, now) }
        }
    }

    fun press(context: Context, op: String, ms: Long = 0) {
        if (!ready) return
        worker.execute { press(op, ms) }
        look(context)
    }

    private fun read(): Now {
        val v = JSONObject(now())
        val id = if (v.isNull("id")) null else v.getString("id")
        return Now(id, v.optBoolean("playing"), v.optLong("ms"), if (v.isNull("length")) -1 else v.getLong("length"), SystemClock.elapsedRealtime())
    }

    private fun show(app: Context, now: Now) {
        val s = service
        if (s != null) {
            starting = false
            s.show(now)
        } else if (now.playing && !starting) {
            try {
                ContextCompat.startForegroundService(app, Intent(app, MediaService::class.java))
                starting = true
            } catch (e: Exception) {
                // begun off the screen, which the system may refuse: it plays as long as the phone lets the app run
                Log.w("Commonty", "music's controls: ${e.message}")
            }
        }
    }
}

class MediaService : Service() {
    private lateinit var session: MediaSession
    private lateinit var audio: AudioManager
    private lateinit var focus: AudioFocusRequest
    private lateinit var awake: PowerManager.WakeLock
    private val main = Handler(Looper.getMainLooper())
    private var shown: Media.Now? = null
    private var picture: Bitmap? = null
    private var title: Media.Song? = null
    private var inFront = false // a foreground service now
    private var focused = false
    private var goOn = false // paused for a call: plays on after it

    private val tick = Runnable { Media.look(this) }
    private val rest = Runnable {
        // paused a long while: the notification stays, and the phone may stop the app
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_DETACH)
        inFront = false
    }

    // the headphones came out
    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            goOn = false
            Media.press(context, "pause")
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Music", NotificationManager.IMPORTANCE_LOW).apply {
                lockscreenVisibility = Notification.VISIBILITY_PUBLIC
                setShowBadge(false)
            },
        )
        session = MediaSession(this, "Commonty")
        session.setSessionActivity(opens())
        session.setCallback(object : MediaSession.Callback() {
            override fun onPlay() = pressed("play")
            override fun onPause() = pressed("pause")
            override fun onStop() = pressed("pause")
            override fun onSkipToNext() = pressed("next")
            override fun onSkipToPrevious() = pressed("previous")
            override fun onSeekTo(pos: Long) = Media.press(this@MediaService, "seek", pos)
        }, main)
        audio = getSystemService(AudioManager::class.java)
        focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build(),
            )
            .setOnAudioFocusChangeListener({ heard(it) }, main)
            .build()
        awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "commonty:music").apply {
            setReferenceCounted(false)
        }
        ContextCompat.registerReceiver(
            this,
            unplugged,
            IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val op = intent?.action
        if (op == null) {
            // the system wants its notification at once; the look fills it
            front()
            Media.service = this
            Media.look(this)
        } else if (op == GONE) {
            // swiped away, which is only possible while paused
            stopSelf()
        } else {
            pressed(op)
        }
        return START_NOT_STICKY
    }

    private fun pressed(op: String) {
        goOn = false
        Media.press(this, op)
    }

    // another app's sound, or a call
    private fun heard(change: Int) {
        when (change) {
            AudioManager.AUDIOFOCUS_LOSS -> {
                focused = false
                goOn = false
                Media.press(this, "pause")
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                goOn = shown?.playing == true
                Media.press(this, "pause")
            }
            AudioManager.AUDIOFOCUS_GAIN -> if (goOn) {
                goOn = false
                Media.press(this, "play")
            }
        }
    }

    fun show(now: Media.Now) {
        main.removeCallbacks(tick)
        if (now.id == null) {
            shown = null
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            inFront = false
            getSystemService(NotificationManager::class.java).cancel(NOTE)
            stopSelf()
            return
        }
        val was = shown
        val song = Media.songs[now.id]
        val cover = song?.art?.let { Media.covers[it] }
        val began = now.playing && was?.playing != true
        val ended = !now.playing && was?.playing != false
        val other = was == null || was.id != now.id || was.length != now.length || song !== title || cover !== picture
        // where the last look says it is by now
        val due = was?.let { it.ms + if (it.playing) now.asked - it.asked else 0 }
        val moved = due == null || abs(due - now.ms) > 1500
        shown = now
        title = song
        picture = cover

        if (began) {
            main.removeCallbacks(rest)
            awake.acquire()
            // refused in a call: the music waits until it is asked for again
            if (!focused) focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
            if (!focused) Media.press(this, "pause")
            session.isActive = true
        }
        if (ended) {
            awake.release()
            main.removeCallbacks(rest)
            main.postDelayed(rest, PAUSED_FOR)
        }
        if (other) {
            session.setMetadata(
                MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, song?.title ?: "Music")
                    .putString(MediaMetadata.METADATA_KEY_ARTIST, song?.artist.orEmpty())
                    .putString(MediaMetadata.METADATA_KEY_ALBUM, song?.album.orEmpty())
                    .putLong(MediaMetadata.METADATA_KEY_DURATION, now.length)
                    .apply { if (cover != null) putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover) }
                    .build(),
            )
        }
        if (other || began || ended || moved) {
            session.setPlaybackState(
                PlaybackState.Builder()
                    .setActions(ACTIONS)
                    .setState(
                        if (now.playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED,
                        now.ms,
                        if (now.playing) 1f else 0f,
                        now.asked,
                    )
                    .build(),
            )
        }
        if (began && !inFront) front() else if (other || began || ended) getSystemService(NotificationManager::class.java).notify(NOTE, note())
        if (now.playing) main.postDelayed(tick, 1000)
    }

    private fun front() {
        val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK else 0
        try {
            ServiceCompat.startForeground(this, NOTE, note(), type)
            inFront = true
        } catch (e: Exception) {
            // refused off the screen: it plays as long as the phone lets the app run
            Log.w("Commonty", "music's controls: ${e.message}")
        }
    }

    private fun opens(): PendingIntent = PendingIntent.getActivity(
        this,
        0,
        Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE,
    )

    private fun asks(op: String): PendingIntent =
        PendingIntent.getService(this, 0, Intent(this, MediaService::class.java).setAction(op), PendingIntent.FLAG_IMMUTABLE)

    private fun button(op: String, name: String, icon: Int): Notification.Action =
        Notification.Action.Builder(Icon.createWithResource(this, icon), name, asks(op)).build()

    private fun note(): Notification {
        val playing = shown?.playing ?: true
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle(title?.title ?: "Music")
            .setContentText(title?.artist.orEmpty())
            .setLargeIcon(picture)
            .setContentIntent(opens())
            .setDeleteIntent(asks(GONE))
            .setOngoing(playing)
            .setShowWhen(false)
            // the queue's title, artist and cover, and nothing else of Commonty
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(button("previous", "Previous", android.R.drawable.ic_media_previous))
            .addAction(
                if (playing) button("pause", "Pause", android.R.drawable.ic_media_pause) else button("play", "Play", android.R.drawable.ic_media_play),
            )
            .addAction(button("next", "Next", android.R.drawable.ic_media_next))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2))
            .build()
    }

    // the app swiped from the recent ones: paused, nothing is left to control
    override fun onTaskRemoved(rootIntent: Intent?) {
        if (shown?.playing != true) stopSelf()
    }

    override fun onDestroy() {
        if (Media.service === this) Media.service = null
        main.removeCallbacksAndMessages(null)
        unregisterReceiver(unplugged)
        audio.abandonAudioFocusRequest(focus)
        awake.release()
        session.release()
        // one left from a long pause has nothing behind it now
        getSystemService(NotificationManager::class.java).cancel(NOTE)
        super.onDestroy()
    }

    companion object {
        private const val CHANNEL = "music"
        private const val NOTE = 4
        private const val GONE = "gone"
        private const val PAUSED_FOR = 10 * 60 * 1000L
        private const val ACTIONS = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_STOP or PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_SEEK_TO
    }
}

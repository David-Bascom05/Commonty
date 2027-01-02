// New photos go up while Commonty is locked or closed (docs/design/add-key.md,
// On Android). Android starts these jobs, in a process of their own that has
// no window and no device: Rust's photos_job.rs reads what the last unlock
// left for it and sends, sealed, with a key that can only add.
//
// CHANGED: the gallery changed. LOOK: every few hours, and the only one
// Android keeps over a restart beside SEND; it sets CHANGED up again. Both only
// plan SEND, which waits a random while, so that a box does not see to the
// minute when a photo was taken. FIRST: many files at once, begun with the app
// on the screen, as Android 14's transfer a person began, which may go on for
// hours where a plain job gets ten minutes. It does not wait, so it leaves the
// photos of the last hour to SEND. SEND takes none from after it was planned:
// those get a random while of their own, also when it was held up.
// Only the app ends these jobs, when the person turns the backup off: a run
// that finds it off may have met a setting being changed.
package org.commonty.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PersistableBundle
import android.provider.MediaStore
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.core.app.NotificationCompat
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import kotlin.random.Random

class PhotosJob : JobService() {
    // the runs Android has not stopped: only such a one is finished
    private val running = ConcurrentHashMap<Int, JobParameters>()

    override fun onStartJob(params: JobParameters): Boolean {
        val set = Settings(params.extras)
        when (params.jobId) {
            CHANGED -> {
                later(this, set)
                // in place of its end: what changes meanwhile starts the next
                watch(this, set)
                return false
            }
            LOOK -> {
                later(this, set)
                if (scheduler(this).getPendingJob(CHANGED) == null) watch(this, set)
                return false
            }
        }
        running[params.jobId] = params
        // it lists the gallery from here
        if (params.jobId == SEND) again = false
        System.loadLibrary("commonty_app")
        begin(params.jobId)
        if (Build.VERSION.SDK_INT >= 34 && params.jobId == FIRST) show(params, 0)
        Thread({ run(params, set) }, "photos ${params.jobId}").start()
        return true
    }

    private fun run(params: JobParameters, set: Settings) {
        val id = params.jobId
        val first = id == FIRST
        val how = if (first) firstOne(params) else once(id, params.extras.getLong(BEFORE))
        // stopped by Android, which has planned it again by itself
        if (running.remove(id, params).not()) return
        // a photo came while this ran: the next one in place of its end
        val more = !first && again
        if (!first) again = false
        when (how) {
            "all" -> if (more) soon(this, set) else jobFinished(params, false)
            "later" -> if (first) { jobFinished(params, false); later(this, set) } else soon(this, set)
            "ended" -> jobFinished(params, false)
            // no box, or not as the person set it: Android waits longer each time
            else -> jobFinished(params, true)
        }
    }

    private fun once(id: Int, before: Long): String {
        val how = try { send(applicationContext, applicationInfo.dataDir, id, before) } catch (e: Throwable) { "error: $e" }
        Log.i(TAG, "photos: job $id: $how")
        return how
    }

    // While the app is unlocked it sends them itself, and this waits its turn
    private fun firstOne(params: JobParameters): String {
        val before = params.extras.getLong(BEFORE)
        val shown = Thread {
            while (running[FIRST] === params) {
                try { Thread.sleep(SHOWN_EVERY) } catch (_: InterruptedException) { return@Thread }
                if (Build.VERSION.SDK_INT >= 34 && running[FIRST] === params) show(params, left(FIRST))
            }
        }
        shown.start()
        try {
            while (true) {
                val how = once(FIRST, before)
                if (how != "busy" || running[FIRST] !== params) return how
                Thread.sleep(TURN_EVERY)
            }
        } finally {
            shown.interrupt()
        }
    }

    override fun onStopJob(params: JobParameters): Boolean {
        if (Build.VERSION.SDK_INT >= 31) Log.i(TAG, "photos: job ${params.jobId} stopped: ${params.stopReason}")
        running.remove(params.jobId)
        stop(params.jobId)
        // what it has sent is kept, and the rest goes on from there
        return true
    }

    @RequiresApi(34)
    private fun show(params: JobParameters, left: Int) {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Photos backup", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val note: Notification = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_logo)
            .setContentTitle("Backing up photos")
            .apply { if (left > 0) setContentText(if (left == 1) "1 left" else "%,d left".format(left)) }
            .setContentIntent(open)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .build()
        try {
            setNotification(params, NOTE, note, JOB_END_NOTIFICATION_POLICY_REMOVE)
        } catch (e: Exception) {
            // it ended meanwhile
            Log.i(TAG, "photos: no notice: ${e.message}")
        }
    }

    // Jobs that watch the gallery are gone after a restart
    class Started : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
            val look = scheduler(context).getPendingJob(LOOK) ?: return
            val set = Settings(look.extras)
            watch(context, set)
            later(context, set)
        }
    }

    // What the person set, which each job carries: to plan the next, none
    // needs what is sealed
    private class Settings(val wifi: Boolean, val charging: Boolean) {
        constructor(b: PersistableBundle) : this(b.getInt(WIFI, 1) == 1, b.getInt(CHARGING) == 1)

        fun extras() = PersistableBundle().apply {
            putInt(WIFI, if (wifi) 1 else 0)
            putInt(CHARGING, if (charging) 1 else 0)
        }
    }

    companion object {
        private const val TAG = "Commonty"
        // Android knows a job by its number: never given to another
        const val CHANGED = 7301
        const val LOOK = 7302
        const val SEND = 7303
        const val FIRST = 7304
        private const val WIFI = "wifi"
        private const val CHARGING = "charging"
        private const val BEFORE = "before"
        private const val CHANNEL = "photos-backup"
        private const val NOTE = 41
        private const val MINUTE = 60_000L
        private const val MOST_WAIT = 60 * MINUTE
        private const val LOOK_EVERY = 4 * 60 * MINUTE
        private const val SHOWN_EVERY = 5_000L
        private const val TURN_EVERY = 10_000L
        // fewer go up in a plain job's ten minutes
        private const val MANY_FILES = 50
        private const val MANY_BYTES = 300_000_000L

        // the gallery changed while SEND ran, which may have listed it before
        @Volatile
        private var again = false

        @JvmStatic private external fun begin(job: Int)
        @JvmStatic private external fun stop(job: Int)
        @JvmStatic private external fun left(job: Int): Int
        @JvmStatic private external fun send(context: Context, dir: String, job: Int, before: Long): String

        private fun scheduler(context: Context) = context.getSystemService(JobScheduler::class.java)

        private fun job(context: Context, id: Int, set: Settings) =
            JobInfo.Builder(id, ComponentName(context, PhotosJob::class.java)).setExtras(set.extras())

        // as the person set it: Android starts it then, and stops it when that ends
        private fun JobInfo.Builder.asSet(set: Settings) =
            setRequiredNetworkType(if (set.wifi) JobInfo.NETWORK_TYPE_UNMETERED else JobInfo.NETWORK_TYPE_ANY).setRequiresCharging(set.charging)

        // one that Android does not take holds back no other
        private fun plan(context: Context, id: Int, job: () -> JobInfo) {
            val done = try { scheduler(context).schedule(job()) == JobScheduler.RESULT_SUCCESS } catch (e: Exception) {
                Log.w(TAG, "photos: job $id: ${e.message}")
                false
            }
            if (!done) Log.w(TAG, "photos: job $id was not taken")
        }

        private fun watch(context: Context, set: Settings) {
            val below = JobInfo.TriggerContentUri.FLAG_NOTIFY_FOR_DESCENDANTS
            plan(context, CHANGED) { job(context, CHANGED, set)
                .addTriggerContentUri(JobInfo.TriggerContentUri(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, below))
                .addTriggerContentUri(JobInfo.TriggerContentUri(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, below))
                // many photos one after the other are one change
                .setTriggerContentUpdateDelay(10_000)
                .setTriggerContentMaxDelay(5 * MINUTE)
                .build() }
        }

        // SEND, unless it is planned already
        private fun later(context: Context, set: Settings) {
            if (scheduler(context).getPendingJob(SEND) == null) soon(context, set) else again = true
        }

        // after its random while
        private fun soon(context: Context, set: Settings) {
            val extras = set.extras().apply { putLong(BEFORE, System.currentTimeMillis() / 1000) }
            plan(context, SEND) { job(context, SEND, set).asSet(set).setExtras(extras)
                .setMinimumLatency(Random.nextLong(MOST_WAIT))
                .setBackoffCriteria(10 * MINUTE, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
                .setRequiresBatteryNotLow(true)
                .setPersisted(true)
                .build() }
        }

        fun cancel(context: Context) {
            val s = scheduler(context)
            for (id in intArrayOf(CHANGED, LOOK, SEND, FIRST)) s.cancel(id)
        }

        // What the unlocked app says at each look: {on, wifi, charging, files,
        // bytes}. Called often: what is planned as it is to be stays
        fun set(context: Context, json: JSONObject) {
            if (!json.getBoolean("on")) return cancel(context)
            val set = Settings(json.getBoolean("wifi"), json.getBoolean("charging"))
            val s = scheduler(context)
            val old = s.getPendingJob(LOOK)?.let { Settings(it.extras) }
            if (old == null || old.wifi != set.wifi || old.charging != set.charging) {
                if (old != null) cancel(context)
                plan(context, LOOK) { job(context, LOOK, set).setPeriodic(LOOK_EVERY).setPersisted(true).build() }
            }
            if (s.getPendingJob(CHANGED) == null) watch(context, set)
            val (files, bytes) = json.getInt("files") to json.getLong("bytes")
            // what the app does not get to before it locks
            if (files > 0) later(context, set)
            if (Build.VERSION.SDK_INT >= 34 && (files >= MANY_FILES || bytes >= MANY_BYTES) && Phone.front && s.getPendingJob(FIRST) == null) {
                val extras = set.extras().apply { putLong(BEFORE, (System.currentTimeMillis() - MOST_WAIT) / 1000) }
                plan(context, FIRST) { job(context, FIRST, set).asSet(set).setExtras(extras)
                    .setUserInitiated(true)
                    .setEstimatedNetworkBytes(JobInfo.NETWORK_BYTES_UNKNOWN.toLong(), bytes)
                    .setBackoffCriteria(MINUTE, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
                    .setPersisted(true)
                    .build() }
            }
        }
    }
}

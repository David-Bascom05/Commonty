// New photos sent while Commonty is locked (docs/design/add-key.md, On
// Android; app/photos/src/photos_job.rs): jobs of Android's own scheduler, in
// a process of their own. That one holds nothing of the unlocked app, and no
// window ever starts there. The unlocked app arms them by the backup's
// settings (Phone.photosArm) and sends by itself.
package org.commonty.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.PersistableBundle
import android.provider.MediaStore
import android.util.Log
import kotlin.concurrent.thread

class PhotosJob : JobService() {
    // the run under way, until Android ends it
    @Volatile
    private var run = 0

    @Volatile
    private var now = 0

    private external fun begin(app: Context)

    private external fun send(dir: String, run: Int): Int

    // asked by Rust before each part
    fun going(of: Int): Boolean = now == of

    override fun onStartJob(params: JobParameters): Boolean {
        if (params.jobId != SEND) {
            // the gallery changed, or the look twice a day, which also
            // follows a restart of the phone
            watch(this)
            soon(this, params.extras)
            return false
        }
        // the unlocked app does it, and arms this again at its lock
        if (unlocked()) return false
        val mine = ++run
        now = mine
        thread(name = "photos-job") {
            val after = try {
                synchronized(PhotosJob::class.java) {
                    if (!ready) {
                        System.loadLibrary("commonty_app")
                        begin(applicationContext)
                        ready = true
                    }
                    send(applicationInfo.dataDir, mine)
                }
            } catch (e: Throwable) {
                Log.w(TAG, "photos while locked: ${e.message}")
                LEFT
            }
            Log.i(TAG, "photos while locked: ended with $after")
            // nothing is set up to send with: the next unlock arms it
            if (after == NOTHING) disarm(this)
            jobFinished(params, after == LEFT)
        }
        return true
    }

    // Wi-Fi or the charger gone, the time Android gives is over, or the app
    // was unlocked: the part under way is the last, and the rest goes later
    override fun onStopJob(params: JobParameters): Boolean {
        now = 0
        return true
    }

    @Suppress("DEPRECATION") // of this app's own services it still tells
    private fun unlocked(): Boolean = getSystemService(android.app.ActivityManager::class.java)
        .getRunningServices(50).any { it.service.className == UnlockedService::class.java.name }

    companion object {
        private const val TAG = "Commonty"
        private const val CHANGED = 41
        private const val SEND = 42
        private const val LOOK = 43
        private const val LEFT = 1
        private const val NOTHING = 2
        private const val HOUR = 3_600_000L

        // the library is loaded and knows this process's context
        private var ready = false

        private fun scheduler(context: Context) = context.getSystemService(JobScheduler::class.java)

        private fun job(context: Context, id: Int) = JobInfo.Builder(id, ComponentName(context, PhotosJob::class.java))

        // by the settings of the unlocked app, told again after each change
        fun arm(context: Context, wifi: Boolean, charging: Boolean) {
            val s = scheduler(context)
            val with = PersistableBundle().apply {
                putBoolean("wifi", wifi)
                putBoolean("charging", charging)
            }
            val had = s.getPendingJob(LOOK)?.extras
            if (had == null || had.getBoolean("wifi") != wifi || had.getBoolean("charging") != charging) {
                s.cancel(SEND)
                s.schedule(job(context, LOOK).setPeriodic(12 * HOUR).setPersisted(true).setExtras(with).build())
            }
            if (s.getPendingJob(CHANGED) == null) watch(context)
        }

        fun disarm(context: Context) {
            for (id in listOf(CHANGED, LOOK, SEND)) scheduler(context).cancel(id)
        }

        // the unlocked app takes over
        fun stop(context: Context) = scheduler(context).cancel(SEND)

        // it locked: what it did not get to goes later
        fun locked(context: Context) {
            scheduler(context).getPendingJob(LOOK)?.let { soon(context, it.extras) }
        }

        // Such a job runs once, and is lost with a restart of the phone
        private fun watch(context: Context) {
            val all = JobInfo.TriggerContentUri.FLAG_NOTIFY_FOR_DESCENDANTS
            val with = scheduler(context).getPendingJob(LOOK)?.extras ?: return
            scheduler(context).schedule(
                job(context, CHANGED)
                    .addTriggerContentUri(JobInfo.TriggerContentUri(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, all))
                    .addTriggerContentUri(JobInfo.TriggerContentUri(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, all))
                    .setExtras(with)
                    .build(),
            )
        }

        // At a random time within the hour: a box does not see to the minute
        // when a photo was taken. One that waits already is left as it is
        private fun soon(context: Context, with: PersistableBundle) {
            val s = scheduler(context)
            if (s.getPendingJob(SEND) != null) return
            val net = if (with.getBoolean("wifi", true)) JobInfo.NETWORK_TYPE_UNMETERED else JobInfo.NETWORK_TYPE_ANY
            s.schedule(
                job(context, SEND)
                    .setRequiredNetworkType(net)
                    .setRequiresCharging(with.getBoolean("charging"))
                    .setMinimumLatency((java.security.SecureRandom().nextDouble() * HOUR).toLong())
                    .setPersisted(true)
                    .setExtras(with)
                    .build(),
            )
        }
    }
}

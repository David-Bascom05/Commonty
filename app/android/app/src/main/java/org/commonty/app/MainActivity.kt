package org.commonty.app

import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.lang.ref.WeakReference

class MainActivity : TauriActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        current = WeakReference(this)
        Crash.install(applicationContext)
        Phone.opened(intent)
        // the drive's way back from Rust (notifyChange, the emulator test)
        Drive.init(this)
        Phone.secure(this)
        // the page sits between the system bars and above the keyboard
        val content = findViewById<View>(android.R.id.content)
        ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime(),
            )
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            WindowInsetsCompat.CONSUMED
        }
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        Phone.opened(intent)
    }

    override fun onStart() {
        super.onStart()
        Phone.front = true
    }

    override fun onStop() {
        super.onStop()
        Phone.front = false
    }

    override fun onResume() {
        super.onResume()
        current = WeakReference(this)
        Phone.resumed(this)
    }

    companion object {
        @Volatile
        private var current: WeakReference<MainActivity>? = null

        // the window Rust's requests are shown over (passkeys, the scanner,
        // the save dialog, the installer)
        fun activity(): MainActivity? = current?.get()?.takeUnless { it.isFinishing || it.isDestroyed }
    }
}

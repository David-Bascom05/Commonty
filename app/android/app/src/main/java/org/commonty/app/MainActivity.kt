package org.commonty.app

import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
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
        if (first) Phone.dropPhoto(applicationContext)
        first = false
        Phone.opened(intent)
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

    // back, by its gesture or its button: the page's first (app.js, phoneBack:
    // the photo editor asks about unsaved edits), then the phone's own
    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                webView.evaluateJavascript("window.__back?.() === true") { taken ->
                    if (taken == "true") return@evaluateJavascript
                    isEnabled = false
                    onBackPressedDispatcher.onBackPressed()
                    isEnabled = true
                }
            }
        })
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

        // since the app was started; not the window made again while the
        // camera is open
        private var first = true

        // the window Rust's requests are shown over (passkeys, the scanner,
        // the save dialog, the installer)
        fun activity(): MainActivity? = current?.get()?.takeUnless { it.isFinishing || it.isDestroyed }
    }
}

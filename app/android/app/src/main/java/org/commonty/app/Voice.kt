package org.commonty.app

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.ActivityCompat
import org.json.JSONObject

// Dictation as the voice keyboard asks for it (app/dictation/src/keyboard.rs)
object Voice {
    init {
        System.loadLibrary("commonty_app")
    }

    @JvmStatic
    private external fun ask(action: String): String?

    // the check build's test puts a scripted one in its place (KeyboardCheck.kt)
    @Volatile
    internal var answer: (String) -> String? = ::ask

    // Waits for the answer: never on the main thread. What cannot be done is
    // in "say"
    fun call(action: JSONObject): JSONObject = try {
        JSONObject(answer(action.toString()) ?: "")
    } catch (_: Throwable) {
        JSONObject().put("say", "That did not work")
    }
}

// Android's question for the microphone, which needs a screen. Asked in vain
// before, Android shows nothing any more: its page of the app's settings then
class VoicePermission : AppCompatActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val asked = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            if (!granted && !ActivityCompat.shouldShowRequestPermissionRationale(this, Manifest.permission.RECORD_AUDIO)) {
                startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
            }
            finish()
        }
        if (savedInstanceState == null) asked.launch(Manifest.permission.RECORD_AUDIO)
    }

    companion object {
        fun granted(context: android.content.Context): Boolean =
            context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    }
}

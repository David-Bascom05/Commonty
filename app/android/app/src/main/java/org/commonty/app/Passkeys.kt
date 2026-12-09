// Called from Rust (app/authn/src/android.rs) on a background thread: one
// Credential Manager request, waited for, its WebAuthn JSON returned. Errors
// come back as {"error": "..."} so Rust never sees a Java exception.
// The system checks the passkeys' host (id.commonty.org, RP_ID in
// app/authn/src/lib.rs) serves /.well-known/assetlinks.json naming this
// app's signing key before it makes or uses a passkey there.
package org.commonty.app

import android.content.Context
import android.os.CancellationSignal
import androidx.credentials.CreateCredentialResponse
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.NoCredentialException
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

object Passkeys {
    private const val WAIT_SECONDS = 180L
    private const val NONE_YET = "no passkey for this request on the phone"

    private fun failure(why: String?): String =
        JSONObject().put("error", why ?: "the passkey was not used").toString()

    @JvmStatic
    fun create(context: Context, requestJson: String): String {
        val activity = MainActivity.activity() ?: return failure("no window to ask in")
        val done = CountDownLatch(1)
        var out = failure(null)
        CredentialManager.create(activity).createCredentialAsync(
            activity,
            CreatePublicKeyCredentialRequest(requestJson),
            CancellationSignal(),
            Executors.newSingleThreadExecutor(),
            object : CredentialManagerCallback<CreateCredentialResponse, CreateCredentialException> {
                override fun onResult(result: CreateCredentialResponse) {
                    out = (result as? CreatePublicKeyCredentialResponse)?.registrationResponseJson
                        ?: failure("not a passkey")
                    done.countDown()
                }

                override fun onError(e: CreateCredentialException) {
                    out = failure(e.message)
                    done.countDown()
                }
            },
        )
        if (!done.await(WAIT_SECONDS, TimeUnit.SECONDS)) return failure("no answer in time")
        return out
    }

    @JvmStatic
    fun get(context: Context, requestJson: String): String = get(requestJson, false)

    // only passkeys on this phone now, no offer of another device: NoCredential
    // comes back at once (as android.rs's NONE_YET) for the caller to ask again
    @JvmStatic
    fun getNow(context: Context, requestJson: String): String = get(requestJson, true)

    private fun get(requestJson: String, now: Boolean): String {
        val activity = MainActivity.activity() ?: return failure("no window to ask in")
        val done = CountDownLatch(1)
        var out = failure(null)
        val request = GetCredentialRequest(
            listOf(GetPublicKeyCredentialOption(requestJson)),
            preferImmediatelyAvailableCredentials = now,
        )
        CredentialManager.create(activity).getCredentialAsync(
            activity,
            request,
            CancellationSignal(),
            Executors.newSingleThreadExecutor(),
            object : CredentialManagerCallback<GetCredentialResponse, GetCredentialException> {
                override fun onResult(result: GetCredentialResponse) {
                    out = (result.credential as? PublicKeyCredential)?.authenticationResponseJson
                        ?: failure("not a passkey")
                    done.countDown()
                }

                override fun onError(e: GetCredentialException) {
                    out = failure(if (now && e is NoCredentialException) NONE_YET else e.message)
                    done.countDown()
                }
            },
        )
        if (!done.await(WAIT_SECONDS, TimeUnit.SECONDS)) return failure("no answer in time")
        return out
    }
}

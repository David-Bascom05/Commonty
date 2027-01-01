// The person, now: before what asks again even while unlocked (revoking a
// device, adding a way in, changing the password), the phone checks it is
// them with a fingerprint, face or the phone's PIN. The check is bound to a
// keystore key that works for one use only after it (no time window), so a
// yes from anything but the phone's own check cannot pass.
package org.commonty.app

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import androidx.biometric.BiometricManager.Authenticators
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import java.security.KeyStore
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

object Presence {
    private const val ALIAS = "commonty-presence"
    private const val WAIT_SECONDS = 180L

    private fun make(strongbox: Boolean): SecretKey {
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
            .apply {
                // 0: every use needs its own check
                if (Build.VERSION.SDK_INT >= 30) {
                    setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL)
                } else {
                    @Suppress("DEPRECATION")
                    setUserAuthenticationValidityDurationSeconds(-1)
                }
                if (strongbox) setIsStrongBoxBacked(true)
            }
            .build()
        val g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        g.init(spec)
        return g.generateKey()
    }

    private fun cipher(context: android.content.Context): Cipher {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val strongbox = context.packageManager.hasSystemFeature("android.hardware.strongbox_keystore")
        val fresh = {
            ks.deleteEntry(ALIAS)
            try {
                make(strongbox)
            } catch (e: StrongBoxUnavailableException) {
                make(false)
            }
        }
        val key = (ks.getKey(ALIAS, null) as SecretKey?) ?: fresh()
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        try {
            c.init(Cipher.ENCRYPT_MODE, key)
        } catch (e: KeyPermanentlyInvalidatedException) {
            // a new fingerprint or lock screen ended the old key; it holds nothing
            c.init(Cipher.ENCRYPT_MODE, fresh())
        }
        return c
    }

    // `over`: the window it is asked over; the app's own, where none is said
    fun confirm(context: android.content.Context, reason: String, over: androidx.fragment.app.FragmentActivity? = null): Result<Unit> {
        val activity = over ?: MainActivity.activity() ?: return Result.failure(IllegalStateException("no window to ask in"))
        val c = try {
            cipher(context)
        } catch (e: Exception) {
            return Result.failure(e)
        }
        val done = CountDownLatch(1)
        var out: Result<Unit> = Result.failure(IllegalStateException("not confirmed"))
        activity.runOnUiThread {
            val prompt = BiometricPrompt(
                activity,
                ContextCompat.getMainExecutor(activity),
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                        // the key works only now, after the phone's own check
                        out = try {
                            val used = result.cryptoObject?.cipher ?: throw IllegalStateException("no key")
                            used.doFinal(ByteArray(16))
                            Result.success(Unit)
                        } catch (e: Exception) {
                            Result.failure(e)
                        }
                        done.countDown()
                    }

                    override fun onAuthenticationError(code: Int, message: CharSequence) {
                        out = Result.failure(IllegalStateException(message.toString()))
                        done.countDown()
                    }
                },
            )
            val info = BiometricPrompt.PromptInfo.Builder()
                .setTitle(reason)
                .apply {
                    if (Build.VERSION.SDK_INT >= 30) {
                        setAllowedAuthenticators(Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL)
                    } else {
                        setAllowedAuthenticators(Authenticators.BIOMETRIC_STRONG)
                        setNegativeButtonText("Cancel")
                    }
                }
                .build()
            try {
                prompt.authenticate(info, BiometricPrompt.CryptoObject(c))
            } catch (e: Exception) {
                out = Result.failure(e)
                done.countDown()
            }
        }
        if (!done.await(WAIT_SECONDS, TimeUnit.SECONDS)) return Result.failure(IllegalStateException("no answer in time"))
        return out
    }
}

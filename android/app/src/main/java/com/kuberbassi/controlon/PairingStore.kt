package com.kuberbassi.controlon

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

class PairingStore(context: Context) {
    private val prefs = context.getSharedPreferences("controlon", Context.MODE_PRIVATE)
    private val alias = "controlon-phone-secret-v1"

    @Synchronized fun phoneId(): ByteArray {
        val stored = prefs.getString("phone_id", null)
        if (stored != null) return Base64.decode(stored, Base64.NO_WRAP)
        val id = ByteArray(16).also(SecureRandom()::nextBytes)
        prefs.edit().putString("phone_id", Base64.encodeToString(id, Base64.NO_WRAP)).apply()
        return id
    }

    fun phoneIdHex(): String = phoneId().joinToString("") { "%02x".format(it) }

    @Synchronized fun deviceSecret(): ByteArray? {
        val sealed = prefs.getString("device_secret", null)?.let { Base64.decode(it, Base64.NO_WRAP) } ?: return null
        if (sealed.size < 13) return null
        return try {
            val iv = sealed.copyOfRange(0, 12)
            val ciphertext = sealed.copyOfRange(12, sealed.size)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, iv))
            cipher.doFinal(ciphertext)
        } catch (_: Exception) {
            null
        }
    }

    @Synchronized fun saveDeviceSecret(secret: ByteArray) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val sealed = cipher.iv + cipher.doFinal(secret)
        prefs.edit().putString("device_secret", Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
    }

    @Synchronized fun clearDeviceSecret() {
        prefs.edit().remove("device_secret").apply()
    }

    fun lastHost(): String = prefs.getString("last_host", "") ?: ""

    fun saveLastHost(host: String) {
        prefs.edit().putString("last_host", host.trim()).apply()
    }

    /** -1 = Auto, 0..3 = Player 1..4 */
    fun preferredSlot(): Int = prefs.getInt("preferred_slot", -1)

    fun savePreferredSlot(slot: Int) {
        prefs.edit().putInt("preferred_slot", slot.coerceIn(-1, 3)).apply()
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setRandomizedEncryptionRequired(true)
            .build())
        return generator.generateKey()
    }
}

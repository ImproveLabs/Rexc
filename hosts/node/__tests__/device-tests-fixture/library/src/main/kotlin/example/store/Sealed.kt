package example.store

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Seals text with a key that never leaves the device's keystore. */
internal class Sealed(private val alias: String) {
  private val keys = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

  private fun key(): SecretKey = keys.getKey(alias, null) as SecretKey? ?: run {
    val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    val spec = KeyGenParameterSpec.Builder(alias, purposes)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .build()
    KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply { init(spec) }.generateKey()
  }

  fun seal(text: String): ByteArray = Cipher.getInstance(TRANSFORMATION).run {
    init(Cipher.ENCRYPT_MODE, key())
    byteArrayOf(iv.size.toByte()) + iv + doFinal(text.toByteArray())
  }

  fun open(bytes: ByteArray): String = Cipher.getInstance(TRANSFORMATION).run {
    val end = 1 + bytes[0]
    init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, bytes, 1, end - 1))
    doFinal(bytes, end, bytes.size - end).decodeToString()
  }

  fun forget() = keys.deleteEntry(alias)

  private companion object {
    const val TRANSFORMATION = "AES/GCM/NoPadding"
    const val TAG_BITS = 128
  }
}

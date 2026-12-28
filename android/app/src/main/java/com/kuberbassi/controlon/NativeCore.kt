package com.kuberbassi.controlon

object NativeCore {
    init { System.loadLibrary("controlon_android_bridge") }

    @JvmStatic external fun nativeDeriveDeviceSecret(pairingSecret: ByteArray, phoneId: ByteArray): ByteArray?
    @JvmStatic external fun nativeCreateSession(secret: ByteArray, hostNonce: ByteArray, phoneNonce: ByteArray, phoneId: ByteArray): Long
    @JvmStatic external fun nativeSeal(handle: Long, plaintext: ByteArray): ByteArray?
    @JvmStatic external fun nativeOpen(handle: Long, packet: ByteArray): ByteArray?
    @JvmStatic external fun nativeFreeSession(handle: Long)
    @JvmStatic external fun nativeVerifyEd25519Spki(message: ByteArray, signature: ByteArray, spkiDer: ByteArray): Boolean
}

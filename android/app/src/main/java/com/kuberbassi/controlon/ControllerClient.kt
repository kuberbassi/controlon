package com.kuberbassi.controlon

import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.DataInputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.SecureRandom
import java.util.concurrent.atomic.AtomicBoolean

class ControllerClient(
    private val store: PairingStore,
    private val pad: ControllerPadView,
    private val listener: Listener,
) {
    interface Listener {
        fun onStatus(text: String)
        fun onWelcome(slot: Int, paired: Boolean)
        fun onRumble(low: Int, high: Int)
        fun onDisconnected(reason: String?)
    }

    private val running = AtomicBoolean(false)
    @Volatile private var socket: Socket? = null
    @Volatile private var sessionHandle = 0L

    fun connect(host: String, pairingCode: String) {
        if (!running.compareAndSet(false, true)) return
        Thread({ runConnection(host.trim(), pairingCode.trim()) }, "controlon-link").start()
    }

    fun disconnect() {
        running.set(false)
        try { socket?.close() } catch (_: Exception) { }
        socket = null
    }

    private fun runConnection(host: String, pairingCode: String) {
        var failure: String? = null
        var reader: Thread? = null
        try {
            val peer = Socket()
            socket = peer
            peer.tcpNoDelay = true
            peer.keepAlive = true
            peer.connect(InetSocketAddress(host, PORT), 8_000)
            peer.soTimeout = 8_000
            val input = DataInputStream(BufferedInputStream(peer.getInputStream()))
            val output = BufferedOutputStream(peer.getOutputStream())

            val magic = ByteArray(4)
            input.readFully(magic)
            check(magic.contentEquals("CON1".toByteArray(Charsets.US_ASCII))) { "This PC did not identify as ControlON." }
            val hostNonce = ByteArray(32).also(SecureRandom()::nextBytes)
            input.readFully(hostNonce)

            val phoneId = store.phoneId()
            val pairedSecret = store.deviceSecret()
            val secret = if (pairedSecret != null) pairedSecret else parsePairingCode(pairingCode)
            val mode = if (pairedSecret != null) 0 else 1
            val phoneNonce = ByteArray(32).also(SecureRandom()::nextBytes)
            val handle = NativeCore.nativeCreateSession(secret, hostNonce, phoneNonce, phoneId)
            check(handle != 0L) { "Secure session could not start." }
            sessionHandle = handle

            output.write(phoneId)
            output.write(mode)
            output.write(phoneNonce)
            writeFrame(output, helloMessage(android.os.Build.MODEL ?: "Android phone"))
            output.flush()

            val welcome = readMessage(input, handle)
            check(welcome.isNotEmpty() && (welcome[0].toInt() and 0xff) == 0x81) { "The PC rejected pairing." }
            check(welcome.size >= 4) { "The PC sent an invalid welcome." }
            val slot = welcome[1].toInt() and 0xff
            val wasPaired = welcome[2].toInt() == 1
            check(slot < 4) { "The PC returned an invalid player slot." }
            if (mode == 1 && wasPaired) {
                val deviceSecret = NativeCore.nativeDeriveDeviceSecret(secret, phoneId)
                    ?: error("Could not save this phone's secure key.")
                store.saveDeviceSecret(deviceSecret)
            }
            peer.soTimeout = 0
            listener.onWelcome(slot, mode == 1 && wasPaired)

            reader = Thread({ readHost(input, handle) }, "controlon-feedback").apply { isDaemon = true; start() }
            var sequence = 0
            while (running.get() && !peer.isClosed) {
                val state = pad.snapshot()
                val payload = inputMessage(sequence++, state)
                writeFrame(output, seal(handle, payload))
                output.flush()
                Thread.sleep(16)
            }
            reader.interrupt()
        } catch (error: Exception) {
            if (running.get()) failure = error.message ?: "Connection ended."
        } finally {
            running.set(false)
            try { socket?.close() } catch (_: Exception) { }
            reader?.interrupt()
            try { reader?.join() } catch (_: InterruptedException) { Thread.currentThread().interrupt() }
            val handle = sessionHandle
            sessionHandle = 0
            if (handle != 0L) NativeCore.nativeFreeSession(handle)
            socket = null
            listener.onDisconnected(failure)
        }
    }

    private fun readHost(input: DataInputStream, handle: Long) {
        try {
            while (running.get()) {
                val message = readMessage(input, handle)
                if (message.size == 5 && (message[0].toInt() and 0xff) == 0x82) {
                    val low = ((message[1].toInt() and 0xff) shl 8) or (message[2].toInt() and 0xff)
                    val high = ((message[3].toInt() and 0xff) shl 8) or (message[4].toInt() and 0xff)
                    listener.onRumble(low, high)
                }
            }
        } catch (_: Exception) {
            if (running.get()) disconnect()
        }
    }

    private fun readMessage(input: DataInputStream, handle: Long): ByteArray {
        val length = input.readInt()
        require(length in 24..16_408) { "The PC sent an invalid packet." }
        val packet = ByteArray(length)
        input.readFully(packet)
        return NativeCore.nativeOpen(handle, packet) ?: error("The PC sent an unauthenticated packet.")
    }

    private fun writeFrame(output: BufferedOutputStream, plaintext: ByteArray) {
        val packet = seal(sessionHandle, plaintext)
        writeFrameRaw(output, packet)
    }

    private fun writeFrameRaw(output: BufferedOutputStream, packet: ByteArray) {
        val prefix = ByteBuffer.allocate(4).order(ByteOrder.BIG_ENDIAN).putInt(packet.size).array()
        output.write(prefix)
        output.write(packet)
    }

    private fun seal(handle: Long, plaintext: ByteArray): ByteArray =
        NativeCore.nativeSeal(handle, plaintext) ?: error("Could not encrypt controller input.")

    private fun helloMessage(name: String): ByteArray {
        val bytes = name.toByteArray(Charsets.UTF_8).take(24).toByteArray()
        return byteArrayOf(0x01, 0x01, bytes.size.toByte()) + bytes
    }

    private fun inputMessage(sequence: Int, state: PadState): ByteArray = ByteBuffer.allocate(21)
        .order(ByteOrder.BIG_ENDIAN)
        .put(0x02)
        .putInt(sequence)
        .putInt(state.buttons)
        .putShort(state.leftX).putShort(state.leftY)
        .putShort(state.rightX).putShort(state.rightY)
        .putShort(state.leftTrigger.toShort()).putShort(state.rightTrigger.toShort())
        .array()

    private fun parsePairingCode(value: String): ByteArray {
        val hex = value.filter { it.isLetterOrDigit() }
        require(hex.length == 64 && hex.all { it.digitToIntOrNull(16) != null }) {
            "Enter the 64-character pairing code shown on the PC."
        }
        return ByteArray(32) { index -> hex.substring(index * 2, index * 2 + 2).toInt(16).toByte() }
    }

    companion object { const val PORT = 39137 }
}

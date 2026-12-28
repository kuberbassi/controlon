package com.kuberbassi.controlon

import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.DataInputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.URI
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.SecureRandom
import java.util.concurrent.atomic.AtomicBoolean

data class DiscoveredHost(
    val name: String,
    val endpoints: List<String>,
    val primaryEndpoint: String,
    val paired: Boolean,
)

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
    private val wakeLock = Object()
    @Volatile private var inputDirty = false
    @Volatile private var socket: Socket? = null
    @Volatile private var sessionHandle = 0L

    fun notifyInputChanged() {
        inputDirty = true
        synchronized(wakeLock) { wakeLock.notifyAll() }
    }

    fun connect(hostsSpec: String, pairingCode: String = "") {
        if (!running.compareAndSet(false, true)) return
        Thread({ runConnection(hostsSpec.trim(), pairingCode.trim()) }, "controlon-link").start()
    }

    fun disconnect() {
        running.set(false)
        synchronized(wakeLock) { wakeLock.notifyAll() }
        try { socket?.close() } catch (_: Exception) { }
        socket = null
    }

    private fun runConnection(hostsSpec: String, pairingCode: String) {
        var failure: String? = null
        var reader: Thread? = null
        try {
            val endpoints = parseEndpoints(hostsSpec)
            val peer = connectFirstReachable(endpoints)
            socket = peer
            peer.tcpNoDelay = true
            peer.keepAlive = true
            peer.soTimeout = 8_000
            val input = DataInputStream(BufferedInputStream(peer.getInputStream()))
            val output = BufferedOutputStream(peer.getOutputStream())

            val magic = ByteArray(4)
            input.readFully(magic)
            if (magic.contentEquals("ERR1".toByteArray(Charsets.US_ASCII))) {
                error(readPlaintextError(input))
            }
            check(magic.contentEquals("CON1".toByteArray(Charsets.US_ASCII))) { "This PC did not identify as ControlON." }
            val hostNonce = ByteArray(32)
            input.readFully(hostNonce)

            val phoneId = store.phoneId()
            val forceNewPair = pairingCode.isNotEmpty()
            val pairedSecret = if (forceNewPair) null else store.deviceSecret()
            val secret = pairedSecret ?: parsePairingCode(pairingCode)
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

            // First connection can trigger Windows UAC and ViGEmBus initialization.
            peer.soTimeout = 35_000
            val welcome = readMessage(input, handle)
            check(welcome.isNotEmpty()) { "The PC sent an empty response." }
            val msgType = welcome[0].toInt() and 0xff
            if (msgType == 0xff) {
                error("The PC rejected pairing (code ${welcome.getOrNull(1)?.toInt()?.and(0xff) ?: 0}).")
            }
            check(msgType == 0x81) { "The PC rejected pairing." }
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
            var heartbeatCounter = 0
            var lastSentAt = 0L
            var lastHeartbeatAt = 0L
            var lastSnapshot: PadState? = null
            val sendBuf = ByteBuffer.allocate(21).order(ByteOrder.BIG_ENDIAN)

            while (running.get() && !peer.isClosed) {
                val now = android.os.SystemClock.elapsedRealtime()
                inputDirty = false
                val state = pad.snapshot()
                val changed = state != lastSnapshot
                if (changed) {
                    lastSnapshot = state
                    sendBuf.clear()
                    sendBuf.put(0x02)
                        .putInt(sequence++)
                        .putInt(state.buttons)
                        .putShort(state.leftX).putShort(state.leftY)
                        .putShort(state.rightX).putShort(state.rightY)
                        .putShort(state.leftTrigger.toShort()).putShort(state.rightTrigger.toShort())
                    writeFrame(output, sendBuf.array())
                    output.flush()
                    lastSentAt = now
                    lastHeartbeatAt = now
                } else if (now - lastHeartbeatAt >= 200L) {
                    val hb = ByteBuffer.allocate(5).order(ByteOrder.BIG_ENDIAN)
                        .put(0x03)
                        .putInt(heartbeatCounter++)
                        .array()
                    writeFrame(output, hb)
                    output.flush()
                    lastHeartbeatAt = now
                }

                val elapsed = android.os.SystemClock.elapsedRealtime() - lastSentAt
                val waitMs = if (inputDirty) 0L else (if (elapsed < 24L) 4L else 20L)
                if (waitMs > 0L) {
                    synchronized(wakeLock) {
                        if (!inputDirty && running.get()) wakeLock.wait(waitMs)
                    }
                }
            }
            reader.interrupt()
        } catch (error: Exception) {
            if (running.get()) failure = error.message ?: "Connection ended."
        } finally {
            running.set(false)
            try { socket?.close() } catch (_: Exception) { }
            reader?.interrupt()
            try { reader?.join(400) } catch (_: InterruptedException) { Thread.currentThread().interrupt() }
            val handle = sessionHandle
            sessionHandle = 0
            if (handle != 0L) NativeCore.nativeFreeSession(handle)
            socket = null
            listener.onDisconnected(failure)
        }
    }

    private fun connectFirstReachable(endpoints: List<InetSocketAddress>): Socket {
        var lastError: Exception? = null
        val timeout = if (endpoints.size == 1) 5_000 else 2_200
        for (endpoint in endpoints) {
            if (!running.get()) throw InterruptedException("Cancelled")
            val candidate = Socket()
            try {
                candidate.connect(endpoint, timeout)
                return candidate
            } catch (error: Exception) {
                lastError = error
                try { candidate.close() } catch (_: Exception) { }
            }
        }
        throw IllegalStateException(
            lastError?.message ?: "Could not reach PC on Wi-Fi. Make sure both devices are on the same network."
        )
    }

    private fun readHost(input: DataInputStream, handle: Long) {
        try {
            while (running.get()) {
                val message = try {
                    readMessage(input, handle)
                } catch (e: Exception) {
                    // Any IO error (EOF, socket closed) is fatal for this thread
                    android.util.Log.e("ControlON", "readHost: fatal read error: ${e.message}")
                    if (running.get()) disconnect()
                    return
                }
                if (message.size == 5 && (message[0].toInt() and 0xff) == 0x82) {
                    val low = ((message[1].toInt() and 0xff) shl 8) or (message[2].toInt() and 0xff)
                    val high = ((message[3].toInt() and 0xff) shl 8) or (message[4].toInt() and 0xff)
                    listener.onRumble(low, high)
                } else {
                    android.util.Log.w("ControlON", "readHost: unexpected message size=${message.size}")
                }
            }
        } catch (_: Exception) {
            if (running.get()) disconnect()
        }
    }

    private fun readMessage(input: DataInputStream, handle: Long): ByteArray {
        val length = input.readInt()
        if (length == ERR1_MAGIC) {
            error(readPlaintextError(input))
        }
        require(length in 24..16_408) { "The PC sent an invalid packet." }
        val packet = ByteArray(length)
        input.readFully(packet)
        return NativeCore.nativeOpen(handle, packet) ?: error("The PC rejected this session. Scan a fresh QR code to pair.")
    }

    private fun readPlaintextError(input: DataInputStream): String {
        val len = input.readUnsignedShort().coerceIn(0, 512)
        val bytes = ByteArray(len)
        input.readFully(bytes)
        return bytes.toString(Charsets.UTF_8).ifBlank { "Connection rejected by PC." }
    }

    private fun writeFrame(output: BufferedOutputStream, plaintext: ByteArray) {
        val packet = seal(sessionHandle, plaintext)
        val size = packet.size
        output.write((size ushr 24) and 0xff)
        output.write((size ushr 16) and 0xff)
        output.write((size ushr 8) and 0xff)
        output.write(size and 0xff)
        output.write(packet)
    }

    private fun seal(handle: Long, plaintext: ByteArray): ByteArray =
        NativeCore.nativeSeal(handle, plaintext) ?: error("Could not encrypt controller input.")

    private fun helloMessage(name: String): ByteArray {
        val clean = name.trim().ifBlank { "Android phone" }
        val pref = store.preferredSlot()
        val tagged = if (pref in 0..3) {
            val base = utf8Prefix(clean, 20).trim().ifBlank { "Android" }
            "$base@P${pref + 1}"
        } else {
            utf8Prefix(clean, 24).trim().ifBlank { "Android phone" }
        }
        val bytes = tagged.toByteArray(Charsets.UTF_8)
        return byteArrayOf(0x01, 0x01, bytes.size.toByte()) + bytes
    }

    private fun utf8Prefix(value: String, maxBytes: Int): String {
        val builder = StringBuilder()
        var used = 0
        var i = 0
        while (i < value.length) {
            val cp = value.codePointAt(i)
            val charCount = Character.charCount(cp)
            val ch = String(Character.toChars(cp))
            val byteLen = ch.toByteArray(Charsets.UTF_8).size
            if (used + byteLen > maxBytes) break
            builder.append(ch)
            used += byteLen
            i += charCount
        }
        return builder.toString()
    }

    private fun parsePairingCode(value: String): ByteArray {
        val hex = value.filter { it.isLetterOrDigit() }
        require(hex.length == 64 && hex.all { it.digitToIntOrNull(16) != null }) {
            "Scan the QR code on your PC to pair."
        }
        return ByteArray(32) { index -> hex.substring(index * 2, index * 2 + 2).toInt(16).toByte() }
    }

    private fun parseEndpoints(spec: String): List<InetSocketAddress> {
        val list = spec.split(',').mapNotNull { part ->
            val cleaned = part.trim()
            if (cleaned.isEmpty()) return@mapNotNull null
            val uri = URI("tcp://$cleaned")
            val hostname = uri.host ?: return@mapNotNull null
            val port = if (uri.port == -1) PORT else uri.port
            require(port in 1..65535) { "The PC port must be between 1 and 65535." }
            InetSocketAddress(hostname, port)
        }
        require(list.isNotEmpty()) { "Scan the QR code or enter your PC address." }
        return list
    }

    companion object {
        const val PORT = 39137
        private const val ERR1_MAGIC = 0x45525231

        fun discoverHosts(phoneIdHex: String, timeoutMs: Int = 900): List<DiscoveredHost> {
            val found = LinkedHashMap<String, DiscoveredHost>()
            val query = "CON1_DISCOVER:$phoneIdHex".toByteArray(Charsets.UTF_8)
            var socket: DatagramSocket? = null
            try {
                socket = DatagramSocket().apply {
                    broadcast = true
                    soTimeout = 250
                }
                val targets = linkedSetOf(InetAddress.getByName("255.255.255.255"))
                runCatching {
                    val interfaces = NetworkInterface.getNetworkInterfaces()
                    while (interfaces.hasMoreElements()) {
                        val ni = interfaces.nextElement()
                        if (!ni.isUp || ni.isLoopback) continue
                        for (addr in ni.interfaceAddresses) {
                            if (addr.address is Inet4Address) {
                                addr.broadcast?.let { targets.add(it) }
                            }
                        }
                    }
                }
                for (target in targets) {
                    runCatching { socket.send(DatagramPacket(query, query.size, target, PORT)) }
                }
                val buf = ByteArray(1024)
                val deadline = android.os.SystemClock.elapsedRealtime() + timeoutMs
                while (android.os.SystemClock.elapsedRealtime() < deadline) {
                    val packet = DatagramPacket(buf, buf.size)
                    try {
                        socket.receive(packet)
                        val text = String(packet.data, 0, packet.length, Charsets.UTF_8)
                        val json = JSONObject(text)
                        if (json.optString("magic") != "CON1") continue
                        val name = json.optString("name", "ControlON PC")
                        val port = json.optInt("port", PORT)
                        val addrs = mutableListOf<String>()
                        val senderIp = packet.address.hostAddress
                        if (!senderIp.isNullOrBlank()) addrs.add("$senderIp:$port")
                        val arr = json.optJSONArray("addresses")
                        if (arr != null) {
                            for (i in 0 until arr.length()) {
                                val ep = "${arr.optString(i)}:$port"
                                if (!addrs.contains(ep)) addrs.add(ep)
                            }
                        }
                        if (addrs.isNotEmpty()) {
                            found[name] = DiscoveredHost(
                                name = name,
                                endpoints = addrs,
                                primaryEndpoint = addrs.first(),
                                paired = json.optBoolean("paired", false),
                            )
                        }
                    } catch (_: SocketTimeoutException) {
                        // continue until deadline
                    } catch (_: Exception) {
                        // ignore malformed datagrams
                    }
                }
            } catch (_: Exception) {
            } finally {
                try { socket?.close() } catch (_: Exception) { }
            }
            return found.values.toList()
        }
    }
}

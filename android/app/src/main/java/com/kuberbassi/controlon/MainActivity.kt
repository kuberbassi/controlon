package com.kuberbassi.controlon

import android.app.AlertDialog
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.media.AudioAttributes
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.TextView
import androidx.activity.ComponentActivity
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.sqrt

class MainActivity : ComponentActivity(), ControllerClient.Listener, ControllerPadView.Listener, SensorEventListener {
    private lateinit var client: ControllerClient
    private lateinit var pairingStore: PairingStore
    private lateinit var pad: ControllerPadView
    private lateinit var connectPill: Button
    private lateinit var settingsPill: Button
    private lateinit var editBar: LinearLayout
    private var connectDialog: AlertDialog? = null

    private var connected = false
    private var scanningQr = false
    private var rumbleEnabled = true
    private var rumbleStrength = 1.0f
    private var touchHapticsEnabled = true
    private var gyroTarget = GyroTarget.OFF
    private var gyroSensitivity = 1.6f

    private var lastRumbleAt = 0L
    private var lastRumbleAmp = 0
    private var sensorManager: SensorManager? = null
    private var gyroSensor: Sensor? = null
    private var rotationSensor: Sensor? = null
    private var steeringCenter: Float? = null
    private var filteredGyroX = 0f
    private var filteredGyroY = 0f
    private var lastGyroTimestamp = 0L

    private val uiHandler = Handler(Looper.getMainLooper())
    private val rumbleAutoStop = Runnable { stopRumble() }

    private val qrScanner = registerForActivityResult(ScanContract()) { result ->
        scanningQr = false
        val contents = result.contents ?: return@registerForActivityResult
        connectFromQr(contents)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        applyFullscreen()

        pairingStore = PairingStore(this)
        loadPreferences()
        pad = ControllerPadView(this).apply {
            listener = this@MainActivity
            deadzone = getPreferences(Context.MODE_PRIVATE).getFloat("deadzone", 0.03f)
            stickCurve = getPreferences(Context.MODE_PRIVATE).getFloat("curve", 1.0f)
            floatingStick = getPreferences(Context.MODE_PRIVATE).getBoolean("floating_stick", false)
            gyroTarget = this@MainActivity.gyroTarget
        }
        client = ControllerClient(pairingStore, pad, this)
        sensorManager = getSystemService(Context.SENSOR_SERVICE) as? SensorManager
        gyroSensor = sensorManager?.getDefaultSensor(Sensor.TYPE_GYROSCOPE)
        rotationSensor = sensorManager?.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)

        setContentView(buildRootView())
        if (pairingStore.lastHost().isNotBlank() && pairingStore.deviceSecret() != null) {
            connectPill.text = "Reconnect"
        }
        if (!connected) {
            uiHandler.postDelayed({ if (!connected && !isFinishing) showConnectDialog() }, 250)
        }
        checkForAppUpdate()
    }

    private fun checkForAppUpdate() {
        Thread {
            try {
                val url = java.net.URL("https://api.github.com/repos/kuberbassi/controlon/releases/latest")
                val conn = (url.openConnection() as java.net.HttpURLConnection).apply {
                    requestMethod = "GET"
                    setRequestProperty("Accept", "application/vnd.github+json")
                    connectTimeout = 5000
                    readTimeout = 5000
                }
                if (conn.responseCode != 200) return@Thread
                val body = conn.inputStream.bufferedReader().use { it.readText() }
                val json = org.json.JSONObject(body)
                val latestTag = json.optString("tag_name", "").removePrefix("v").trim()
                if (latestTag.isEmpty()) return@Thread
                val currentVersion = packageManager.getPackageInfo(packageName, 0).versionName?.removePrefix("v")?.trim() ?: "0.0.0"
                if (!isNewerVersion(latestTag, currentVersion)) return@Thread

                var apkUrl = json.optString("html_url", "https://github.com/kuberbassi/controlon/releases/latest")
                val assets = json.optJSONArray("assets")
                if (assets != null) {
                    for (i in 0 until assets.length()) {
                        val asset = assets.getJSONObject(i)
                        if (asset.optString("name", "").endsWith(".apk")) {
                            apkUrl = asset.optString("browser_download_url", apkUrl)
                            break
                        }
                    }
                }
                uiHandler.post {
                    if (isFinishing) return@post
                    connectDialog?.dismiss()
                    AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                        .setTitle("Update Required (v$latestTag)")
                        .setMessage("A newer version of ControlON is available. Please update to continue using the app.")
                        .setCancelable(false)
                        .setPositiveButton("Download Update") { _, _ ->
                            startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, Uri.parse(apkUrl)))
                            finish()
                        }
                        .show()
                }
            } catch (_: Exception) { }
        }.start()
    }

    private fun isNewerVersion(latest: String, current: String): Boolean {
        val l = latest.split('.').map { it.toIntOrNull() ?: 0 }
        val c = current.split('.').map { it.toIntOrNull() ?: 0 }
        val maxLen = maxOf(l.size, c.size)
        for (i in 0 until maxLen) {
            val lv = l.getOrElse(i) { 0 }
            val cv = c.getOrElse(i) { 0 }
            if (lv != cv) return lv > cv
        }
        return false
    }

    private fun applyFullscreen() {
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = (View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
            View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION)
    }

    private fun loadPreferences() {
        val prefs = getPreferences(Context.MODE_PRIVATE)
        rumbleEnabled = prefs.getBoolean("haptics", true)
        rumbleStrength = prefs.getFloat("rumble_strength", 1.0f)
        touchHapticsEnabled = prefs.getBoolean("touch_haptics", true)
        gyroSensitivity = prefs.getFloat("gyro_sens", 1.6f)
        gyroTarget = GyroTarget.entries.getOrElse(prefs.getInt("gyro_target", 0)) { GyroTarget.OFF }
    }

    private fun buildRootView(): View {
        val root = FrameLayout(this)
        root.addView(pad, FrameLayout.LayoutParams(-1, -1))

        // Compact pill sitting cleanly in the gap between LB and Guide
        connectPill = makePillButton("Pair / Connect") {
            if (connected) showConnectedMenu() else showConnectDialog()
        }
        val leftParams = FrameLayout.LayoutParams(-2, dp(32)).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            topMargin = dp(8)
            marginEnd = dp(104)
        }
        root.addView(connectPill, leftParams)

        // Compact Settings pill sitting in the gap between Guide and RB
        settingsPill = makePillButton("Pad Settings") { showSettingsDialog() }
        val rightParams = FrameLayout.LayoutParams(-2, dp(32)).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            topMargin = dp(8)
            marginStart = dp(104)
        }
        root.addView(settingsPill, rightParams)

        // Floating toolbar visible only in Layout Edit Mode
        editBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            visibility = View.GONE
            background = GradientDrawable().apply {
                setColor(0xdd0b1622.toInt())
                setStroke(dp(1), 0xff1be0ff.toInt())
                cornerRadius = dp(14).toFloat()
            }
            setPadding(dp(10), dp(6), dp(10), dp(6))
            addView(makeSmallAction("Smaller") { pad.adjustSelectedGroupScale(-0.08f) })
            addView(makeSmallAction("Larger") { pad.adjustSelectedGroupScale(0.08f) })
            addView(makeSmallAction("Reset") { pad.resetCustomLayout() })
            addView(makeSmallAction("Done") {
                pad.editLayoutMode = false
                visibility = View.GONE
            })
        }
        root.addView(editBar, FrameLayout.LayoutParams(-2, -2).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            topMargin = dp(48)
        })

        return root
    }

    private fun makePillButton(label: String, onClick: () -> Unit): Button = Button(this).apply {
        text = label
        isAllCaps = false
        textSize = 11f
        maxWidth = dp(106)
        setSingleLine(true)
        ellipsize = android.text.TextUtils.TruncateAt.END
        setTextColor(0xffd7edf4.toInt())
        setPadding(dp(10), 0, dp(10), 0)
        minHeight = 0
        minimumHeight = 0
        minWidth = 0
        minimumWidth = 0
        background = GradientDrawable().apply {
            setColor(0xcc091521.toInt())
            setStroke(dp(1), 0xff1b5f78.toInt())
            cornerRadius = dp(16).toFloat()
        }
        setOnClickListener { onClick() }
    }

    private fun makeSmallAction(label: String, onClick: () -> Unit): Button = Button(this).apply {
        text = label
        isAllCaps = false
        textSize = 12f
        setTextColor(Color.WHITE)
        setPadding(dp(10), dp(4), dp(10), dp(4))
        setOnClickListener { onClick() }
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private fun showConnectedMenu() {
        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Connected to PC")
            .setItems(arrayOf("Pad Settings (Gyro, Haptics, Layout)", "Test Vibration", "Disconnect")) { _, which ->
                when (which) {
                    0 -> showSettingsDialog()
                    1 -> testRumble()
                    2 -> client.disconnect()
                }
            }
            .setNegativeButton("Close", null)
            .show()
    }

    private fun showConnectDialog() {
        connectDialog?.dismiss()
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(18), dp(14), dp(18), dp(10))
        }

        val discoveryRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, dp(8))
        }
        val spinner = android.widget.ProgressBar(this, null, android.R.attr.progressBarStyleSmall).apply {
            isIndeterminate = true
        }
        val statusLabel = TextView(this).apply {
            text = "Searching local Wi-Fi for PCs…"
            setTextColor(0xffc9dce2.toInt())
            textSize = 13f
            setPadding(dp(8), 0, 0, 0)
        }
        discoveryRow.addView(spinner)
        discoveryRow.addView(statusLabel)
        layout.addView(discoveryRow)

        val discoveredContainer = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        layout.addView(discoveredContainer)

        val scanBtn = Button(this).apply {
            text = "Scan QR Code on PC (Backup)"
            isAllCaps = false
            textSize = 14f
            setTextColor(Color.WHITE)
            background = GradientDrawable().apply {
                setColor(0xff135c63.toInt())
                cornerRadius = dp(10).toFloat()
            }
            setOnClickListener {
                connectDialog?.dismiss()
                launchQrScanner()
            }
        }
        layout.addView(scanBtn, LinearLayout.LayoutParams(-1, dp(42)).apply {
            topMargin = dp(6)
            bottomMargin = dp(8)
        })

        val manualToggle = TextView(this).apply {
            text = "▸ Enter IP / code manually"
            setTextColor(0xff8ee9ff.toInt())
            textSize = 13f
            setPadding(0, dp(4), 0, dp(6))
        }
        val manualBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
        }
        val manualHost = EditText(this).apply {
            hint = "PC IP:Port (e.g. 192.168.1.20:39137)"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            setSingleLine()
            setText(pairingStore.lastHost().substringBefore(','))
            setTextColor(Color.WHITE)
            setHintTextColor(0xff7d959e.toInt())
        }
        val manualCode = EditText(this).apply {
            hint = "Optional pair code (if not scanning QR)"
            inputType = InputType.TYPE_CLASS_TEXT
            setSingleLine()
            setTextColor(Color.WHITE)
            setHintTextColor(0xff7d959e.toInt())
            if (pairingStore.deviceSecret() != null) visibility = View.GONE
        }
        manualBox.addView(manualHost)
        manualBox.addView(manualCode)
        manualToggle.setOnClickListener {
            val open = manualBox.visibility != View.VISIBLE
            manualBox.visibility = if (open) View.VISIBLE else View.GONE
            manualToggle.text = if (open) "▾ Hide manual IP / code" else "▸ Enter IP / code manually"
        }
        layout.addView(manualToggle)
        layout.addView(manualBox)

        val builder = AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Connect to PC")
            .setView(layout)
            .setPositiveButton("Connect") { _, _ ->
                val host = manualHost.text.toString().trim()
                val code = manualCode.text.toString().trim()
                if (host.isNotBlank()) {
                    pairingStore.saveLastHost(host)
                    startConnect(host, code)
                }
            }
            .setNegativeButton("Close", null)

        if (pairingStore.deviceSecret() != null) {
            builder.setNeutralButton("Reset Pairing") { _, _ ->
                pairingStore.clearDeviceSecret()
                connectPill.text = "Pair / Connect"
                showConnectDialog()
            }
        }

        val dialog = builder.create()
        connectDialog = dialog
        dialog.show()

        // Run background UDP LAN discovery so local PCs appear at the top in 1 tap
        Thread {
            val hosts = ControllerClient.discoverHosts(pairingStore.phoneIdHex())
            uiHandler.post {
                if (!dialog.isShowing) return@post
                spinner.visibility = View.GONE
                statusLabel.setPadding(0, 0, 0, 0)
                discoveredContainer.removeAllViews()
                if (hosts.isEmpty()) {
                    statusLabel.text = "No PC found on Wi-Fi. Scan QR or enter IP below."
                    return@post
                }
                statusLabel.text = "Tap a PC on your local Wi-Fi:"
                for (host in hosts) {
                    val ready = host.paired && pairingStore.deviceSecret() != null
                    val btn = Button(this).apply {
                        text = if (ready) {
                            "${host.name} (${host.primaryEndpoint})\nTap to connect"
                        } else {
                            "${host.name} (${host.primaryEndpoint})\nTap to scan QR & pair"
                        }
                        isAllCaps = false
                        textSize = 14f
                        setTextColor(if (ready) 0xffffffff.toInt() else 0xff9cf2ff.toInt())
                        setPadding(dp(14), dp(10), dp(14), dp(10))
                        background = GradientDrawable().apply {
                            setColor(if (ready) 0xff137a63.toInt() else 0xff102636.toInt())
                            setStroke(dp(1), if (ready) 0xff2ce8b5.toInt() else 0xff1b5f78.toInt())
                            cornerRadius = dp(10).toFloat()
                        }
                        setOnClickListener {
                            val joined = host.endpoints.joinToString(",")
                            pairingStore.saveLastHost(joined)
                            dialog.dismiss()
                            if (ready) {
                                startConnect(joined, "")
                            } else {
                                launchQrScanner()
                            }
                        }
                    }
                    discoveredContainer.addView(btn, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(8) })
                }
            }
        }.start()
    }

    private fun showSettingsDialog() {
        val prefs = getPreferences(Context.MODE_PRIVATE)
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(18), dp(12), dp(18), dp(8))
        }

        val rumbleCb = CheckBox(this).apply {
            text = "Game vibration (rumble)"
            isChecked = rumbleEnabled
            setTextColor(Color.WHITE)
        }
        val touchCb = CheckBox(this).apply {
            text = "Button press tactile tick"
            isChecked = touchHapticsEnabled
            setTextColor(Color.WHITE)
        }
        val floatCb = CheckBox(this).apply {
            text = "Floating stick center (starts where thumb lands)"
            isChecked = pad.floatingStick
            setTextColor(Color.WHITE)
        }
        val gyroLabel = TextView(this).apply {
            text = "Gyroscope: ${gyroTargetLabel(gyroTarget)}"
            setTextColor(0xff8ee9ff.toInt())
            setPadding(0, dp(8), 0, dp(4))
        }
        val gyroBtn = Button(this).apply {
            text = "Switch Gyro Mode"
            isAllCaps = false
            setOnClickListener {
                gyroTarget = GyroTarget.entries[(gyroTarget.ordinal + 1) % GyroTarget.entries.size]
                gyroLabel.text = "Gyroscope: ${gyroTargetLabel(gyroTarget)}"
                pad.gyroTarget = gyroTarget
                prefs.edit().putInt("gyro_target", gyroTarget.ordinal).apply()
                updateGyroRegistration()
            }
        }
        val recenterGyroBtn = Button(this).apply {
            text = "Recenter Tilt Steering"
            isAllCaps = false
            setOnClickListener {
                steeringCenter = null
                filteredGyroX = 0f
                filteredGyroY = 0f
                pad.setGyroOffset(0f, 0f)
            }
        }

        val dzLabel = TextView(this).apply {
            text = "Stick deadzone: ${(pad.deadzone * 100).toInt()}%"
            setTextColor(Color.WHITE)
            setPadding(0, dp(8), 0, 0)
        }
        val dzSeek = SeekBar(this).apply {
            max = 15
            progress = (pad.deadzone * 100).toInt()
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(sb: SeekBar?, p: Int, fromUser: Boolean) {
                    pad.deadzone = p / 100f
                    dzLabel.text = "Stick deadzone: $p%"
                }
                override fun onStartTrackingTouch(sb: SeekBar?) {}
                override fun onStopTrackingTouch(sb: SeekBar?) {
                    prefs.edit().putFloat("deadzone", pad.deadzone).apply()
                }
            })
        }

        val gyroSensLabel = TextView(this).apply {
            text = "Gyro sensitivity: ${"%.1f".format(gyroSensitivity)}x"
            setTextColor(Color.WHITE)
            setPadding(0, dp(8), 0, 0)
        }
        val gyroSensSeek = SeekBar(this).apply {
            max = 30
            progress = ((gyroSensitivity - 0.5f) * 10f).toInt().coerceIn(0, 30)
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(sb: SeekBar?, p: Int, fromUser: Boolean) {
                    gyroSensitivity = 0.5f + p / 10f
                    gyroSensLabel.text = "Gyro sensitivity: ${"%.1f".format(gyroSensitivity)}x"
                }
                override fun onStartTrackingTouch(sb: SeekBar?) {}
                override fun onStopTrackingTouch(sb: SeekBar?) {
                    prefs.edit().putFloat("gyro_sens", gyroSensitivity).apply()
                }
            })
        }

        val slotLabel = TextView(this).apply {
            text = "Preferred Player Slot: ${slotPrefLabel(pairingStore.preferredSlot())}"
            setTextColor(0xff8ee9ff.toInt())
            setPadding(0, dp(8), 0, dp(4))
        }
        val slotBtn = Button(this).apply {
            text = "Cycle Player Slot (Auto / P1–P4)"
            isAllCaps = false
            setOnClickListener {
                val next = if (pairingStore.preferredSlot() >= 3) -1 else pairingStore.preferredSlot() + 1
                pairingStore.savePreferredSlot(next)
                slotLabel.text = "Preferred Player Slot: ${slotPrefLabel(next)}"
            }
        }

        val editBtn = Button(this).apply {
            text = "Customize / Move Controls"
            isAllCaps = false
        }

        layout.addView(rumbleCb)
        layout.addView(touchCb)
        layout.addView(floatCb)
        layout.addView(slotLabel)
        layout.addView(slotBtn)
        layout.addView(gyroLabel)
        layout.addView(gyroBtn)
        layout.addView(recenterGyroBtn)
        layout.addView(dzLabel)
        layout.addView(dzSeek)
        layout.addView(gyroSensLabel)
        layout.addView(gyroSensSeek)
        layout.addView(editBtn)

        val scroll = ScrollView(this).apply {
            isFillViewport = true
            addView(layout)
        }

        val dlg = AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Gamepad Settings")
            .setView(scroll)
            .setPositiveButton("Save") { _, _ ->
                rumbleEnabled = rumbleCb.isChecked
                touchHapticsEnabled = touchCb.isChecked
                pad.floatingStick = floatCb.isChecked
                prefs.edit()
                    .putBoolean("haptics", rumbleEnabled)
                    .putBoolean("touch_haptics", touchHapticsEnabled)
                    .putBoolean("floating_stick", pad.floatingStick)
                    .apply()
                if (!rumbleEnabled) stopRumble()
            }
            .show()

        editBtn.setOnClickListener {
            dlg.dismiss()
            pad.editLayoutMode = true
            editBar.visibility = View.VISIBLE
        }
    }

    private fun slotPrefLabel(slot: Int): String = if (slot in 0..3) "Player ${slot + 1}" else "Auto"

    private fun gyroTargetLabel(target: GyroTarget): String = when (target) {
        GyroTarget.OFF -> "Off"
        GyroTarget.RIGHT_STICK -> "Aim (Right Stick)"
        GyroTarget.LEFT_STICK -> "Tilt Steering (Left Stick)"
    }

    private fun launchQrScanner() {
        scanningQr = true
        qrScanner.launch(ScanOptions()
            .setDesiredBarcodeFormats(listOf(ScanOptions.QR_CODE))
            .setPrompt("Scan the QR code on your PC")
            .setOrientationLocked(false)
            .setBeepEnabled(false))
    }

    private fun connectFromQr(contents: String) {
        try {
            val qr = Uri.parse(contents)
            require(qr.scheme == "controlon" && qr.host == "pair") { "Not a ControlON QR code." }
            val host = qr.getQueryParameter("host") ?: error("The QR code has no PC address.")
            val port = qr.getQueryParameter("port")?.toIntOrNull() ?: ControllerClient.PORT
            val alt = qr.getQueryParameter("alt")
            val code = qr.getQueryParameter("code") ?: ""
            val candidates = buildList {
                add("$host:$port")
                if (!alt.isNullOrBlank()) {
                    alt.split(',').forEach { ip ->
                        val cleaned = ip.trim()
                        if (cleaned.isNotEmpty()) add("$cleaned:$port")
                    }
                }
            }.joinToString(",")
            pairingStore.saveLastHost(candidates)
            startConnect(candidates, code)
        } catch (error: Exception) {
            connectPill.text = error.message ?: "Invalid QR code"
        }
    }

    private fun startConnect(hostsSpec: String, code: String) {
        connectPill.text = "Connecting…"
        client.connect(hostsSpec, code)
    }

    override fun onPadInputChanged(buttonPressed: Boolean, isDragTick: Boolean) {
        client.notifyInputChanged()
        if (buttonPressed && touchHapticsEnabled) {
            triggerTouchTick(isDragTick)
        }
    }

    override fun onStatus(text: String) = runOnUiThread {
        connectPill.text = text
    }

    override fun onWelcome(slot: Int, paired: Boolean) = runOnUiThread {
        connected = true
        connectDialog?.dismiss()
        connectPill.text = "P${slot + 1} · Live"
        updateGyroRegistration()
    }

    override fun onRumble(low: Int, high: Int) {
        uiHandler.post { applyGameRumble(low, high) }
    }

    override fun onDisconnected(reason: String?) = runOnUiThread {
        connected = false
        updateGyroRegistration()
        stopRumble()
        connectPill.text = if (reason.isNullOrBlank()) "Disconnected · Tap to connect" else reason.take(36)
        if (!reason.isNullOrBlank() && !isFinishing) {
            AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("Connection notice")
                .setMessage(reason)
                .setPositiveButton("Retry / Scan QR") { _, _ -> showConnectDialog() }
                .setNegativeButton("OK", null)
                .show()
        }
    }

    private fun updateGyroRegistration() {
        val sm = sensorManager ?: return
        sm.unregisterListener(this)
        steeringCenter = null
        filteredGyroX = 0f
        filteredGyroY = 0f
        lastGyroTimestamp = 0L
        val sensor = when (gyroTarget) {
            GyroTarget.OFF -> null
            GyroTarget.LEFT_STICK -> rotationSensor
            GyroTarget.RIGHT_STICK -> gyroSensor
        }
        if (connected && sensor != null) {
            sm.registerListener(this, sensor, SensorManager.SENSOR_DELAY_GAME)
        } else {
            pad.setGyroOffset(0f, 0f)
        }
    }

    override fun onSensorChanged(event: SensorEvent) {
        if (gyroTarget == GyroTarget.OFF || !connected) return
        @Suppress("DEPRECATION")
        val rot = if (Build.VERSION.SDK_INT >= 30) display?.rotation else windowManager.defaultDisplay?.rotation
        if (gyroTarget == GyroTarget.LEFT_STICK && event.sensor.type == Sensor.TYPE_ROTATION_VECTOR) {
            val rotationMatrix = FloatArray(9)
            val screenMatrix = FloatArray(9)
            val orientation = FloatArray(3)
            SensorManager.getRotationMatrixFromVector(rotationMatrix, event.values)
            when (rot ?: android.view.Surface.ROTATION_0) {
                android.view.Surface.ROTATION_90 ->
                    SensorManager.remapCoordinateSystem(rotationMatrix, SensorManager.AXIS_Y, SensorManager.AXIS_MINUS_X, screenMatrix)
                android.view.Surface.ROTATION_180 ->
                    SensorManager.remapCoordinateSystem(rotationMatrix, SensorManager.AXIS_MINUS_X, SensorManager.AXIS_MINUS_Y, screenMatrix)
                android.view.Surface.ROTATION_270 ->
                    SensorManager.remapCoordinateSystem(rotationMatrix, SensorManager.AXIS_MINUS_Y, SensorManager.AXIS_X, screenMatrix)
                else -> rotationMatrix.copyInto(screenMatrix)
            }
            SensorManager.getOrientation(screenMatrix, orientation)

            val pitch = orientation[1]
            val center = steeringCenter
            if (center == null) {
                steeringCenter = pitch
                return
            }
            val delta = atan2(sin(pitch - center), cos(pitch - center))
            val deadzoneRadians = Math.toRadians(2.5).toFloat()
            val rangeRadians = Math.toRadians((35f / gyroSensitivity.coerceAtLeast(0.5f)).toDouble()).toFloat()
            val magnitude = abs(delta)
            val steer = if (magnitude <= deadzoneRadians) 0f else {
                (delta.signValue() * ((magnitude - deadzoneRadians) / (rangeRadians - deadzoneRadians))
                    .coerceIn(0f, 1f))
            }
            val smoothed = smoothGyro(steer, 0f, event.timestamp)
            pad.setGyroOffset(smoothed.first, 0f)
        } else if (gyroTarget == GyroTarget.RIGHT_STICK && event.sensor.type == Sensor.TYPE_GYROSCOPE) {
            // Smooth the rate signal to remove sensor jitter without adding noticeable latency.
            val flip = if (rot == android.view.Surface.ROTATION_270) -1f else 1f
            val gain = gyroSensitivity * 0.35f
            fun deadzoneGyro(v: Float): Float =
                if (abs(v) < 0.035f) 0f else v - 0.035f * v.signValue()
            val yaw = (-deadzoneGyro(event.values[0]) * flip * gain).coerceIn(-1f, 1f)
            val pitch = (deadzoneGyro(event.values[1]) * flip * gain).coerceIn(-1f, 1f)
            val smoothed = smoothGyro(yaw, pitch, event.timestamp)
            pad.setGyroOffset(smoothed.first, smoothed.second)
        }
    }

    private fun smoothGyro(x: Float, y: Float, timestamp: Long): Pair<Float, Float> {
        val elapsed = if (lastGyroTimestamp == 0L) 16_000_000L else
            (timestamp - lastGyroTimestamp).coerceIn(1_000_000L, 100_000_000L)
        lastGyroTimestamp = timestamp
        val alpha = elapsed.toFloat() / (45_000_000L + elapsed).toFloat()
        filteredGyroX += (x - filteredGyroX) * alpha
        filteredGyroY += (y - filteredGyroY) * alpha
        return filteredGyroX to filteredGyroY
    }

    private fun Float.signValue(): Float = when {
        this > 0f -> 1f
        this < 0f -> -1f
        else -> 0f
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}

    private fun applyGameRumble(low: Int, high: Int) {
        if (!rumbleEnabled) return
        uiHandler.removeCallbacks(rumbleAutoStop)
        val peak = maxOf(low, high).toDouble() / 65535.0
        val rms = sqrt((low.toDouble() * low + high.toDouble() * high) / 2.0) / 65535.0
        val rawStrength = (peak * 0.65 + rms * 0.35).coerceIn(0.0, 1.0)
        if (rawStrength < 0.02) {
            stopRumble()
            return
        }
        // Boost curve so medium game rumble drives phone motors strongly, up to max 255
        val boosted = Math.pow(rawStrength, 0.45)
        val strength = (boosted * rumbleStrength).coerceIn(0.0, 1.0)
        val amplitude = (160 + strength * 95).toInt().coerceIn(160, 255)
        val now = SystemClock.elapsedRealtime()
        if (now - lastRumbleAt < 65L && abs(amplitude - lastRumbleAmp) < 40) {
            uiHandler.postDelayed(rumbleAutoStop, 450L)
            return
        }
        lastRumbleAt = now
        lastRumbleAmp = amplitude
        val motor = vibrator()
        val effect = if (motor.hasAmplitudeControl()) {
            VibrationEffect.createOneShot(250L, amplitude)
        } else {
            VibrationEffect.createWaveform(longArrayOf(0, 250), intArrayOf(0, 255), -1)
        }
        vibrateEffect(effect)
        uiHandler.postDelayed(rumbleAutoStop, 450L)
    }

    private fun testRumble() {
        val motor = vibrator()
        if (!motor.hasVibrator()) return
        val effect = if (motor.hasAmplitudeControl()) {
            VibrationEffect.createOneShot(300L, 255)
        } else {
            VibrationEffect.createOneShot(300L, VibrationEffect.DEFAULT_AMPLITUDE)
        }
        vibrateEffect(effect)
    }

    private fun triggerTouchTick(isDrag: Boolean = false) {
        val motor = vibrator()
        if (!motor.hasVibrator()) return
        val duration = if (isDrag) 12L else 20L
        val amp = if (motor.hasAmplitudeControl()) {
            val base = if (isDrag) 160 else 190
            val span = if (isDrag) 95 else 65
            (base + span * rumbleStrength).toInt().coerceIn(base, 255)
        } else {
            VibrationEffect.DEFAULT_AMPLITUDE
        }
        vibrateEffect(VibrationEffect.createOneShot(duration, amp))
    }

    private fun vibrateEffect(effect: VibrationEffect) {
        val motor = vibrator()
        if (!motor.hasVibrator()) return
        if (Build.VERSION.SDK_INT >= 33) {
            val attrs = VibrationAttributes.Builder()
                .setUsage(VibrationAttributes.USAGE_ALARM)
                .build()
            motor.vibrate(effect, attrs)
        } else {
            @Suppress("DEPRECATION")
            val audioAttrs = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_GAME)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build()
            @Suppress("DEPRECATION")
            motor.vibrate(effect, audioAttrs)
        }
    }

    private fun stopRumble() {
        uiHandler.removeCallbacks(rumbleAutoStop)
        vibrator().cancel()
        lastRumbleAmp = 0
        lastRumbleAt = 0L
    }

    private fun vibrator(): Vibrator = if (Build.VERSION.SDK_INT >= 31) {
        getSystemService(VibratorManager::class.java).defaultVibrator
    } else {
        @Suppress("DEPRECATION")
        getSystemService(Vibrator::class.java)
    }

    override fun onResume() {
        super.onResume()
        applyFullscreen()
        updateGyroRegistration()
    }

    override fun onStop() {
        if (!scanningQr) {
            client.disconnect()
            stopRumble()
        }
        super.onStop()
    }
}

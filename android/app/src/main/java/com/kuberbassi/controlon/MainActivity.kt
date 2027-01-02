package com.kuberbassi.controlon

import android.content.Context
import android.content.Intent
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
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AlertDialog
import androidx.core.widget.NestedScrollView
import com.google.android.material.bottomsheet.BottomSheetBehavior
import com.google.android.material.bottomsheet.BottomSheetDialog
import com.google.android.material.button.MaterialButton
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import com.google.android.material.materialswitch.MaterialSwitch
import com.google.android.material.slider.Slider
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.hypot

class MainActivity : ComponentActivity(), ControllerClient.Listener, ControllerPadView.Listener, SensorEventListener {
    private lateinit var client: ControllerClient
    private lateinit var pairingStore: PairingStore
    private lateinit var pad: ControllerPadView
    private lateinit var uiHaptics: UiHaptics
    private lateinit var connectPill: MaterialButton
    private lateinit var settingsPill: MaterialButton
    private lateinit var editBar: LinearLayout
    private var connectDialog: AlertDialog? = null
    private var updateDialog: AlertDialog? = null
    @Volatile
    private var updateCheckInFlight = false
    private var lastUpdateCheckAtMs = 0L

    private var connected = false
    private var scanningQr = false
    private var rumbleEnabled = true
    private var rumbleStrength = 1.0f
    private var touchHapticsEnabled = true
    private var analogDragHaptics = false
    private var maxHapticsEnabled = false
    private var touchHapticStrength = 1.0f
    private var gyroTarget = GyroTarget.OFF
    private var gyroSensitivity = 1.6f
    private var steeringSensitivity = 1.6f
    private var gyroNoise = 0.025f
    private var gyroResponse = 1.25f
    private var gyroSmoothing = 24f
    private var gyroFloor = 0.12f
    private var invertYaw = false
    private var invertPitch = false
    private var gyroWhileTrigger = false
    private var gravityAlignedAim = true
    private var steeringHaptics = false
    private var rumbleBoost = false
    private var rumbleMix = 0.5f
    private var inForeground = false
    private val motionFilter = MotionFilter()
    private val rotationMatrix = FloatArray(9)
    private val screenMatrix = FloatArray(9)
    private val orientation = FloatArray(3)
    private var lastDisplayRotation = -1

    private var lastRumbleAmp = 0
    private var targetRumbleAmp = 0
    private var lastRumbleUpdateAt = 0L
    private var sensorManager: SensorManager? = null
    private var gyroSensor: Sensor? = null
    private var rotationSensor: Sensor? = null
    private var gravitySensor: Sensor? = null
    private var gravityX = 0f
    private var gravityY = 0f
    private var gravityZ = 0f
    private var steeringCenter: Float? = null
    private var gyroBiasX = 0f
    private var gyroBiasY = 0f
    private var gyroBiasZ = 0f
    private var gyroCalibrationActive = false
    private var gyroCalibrationSamples = 0
    private var gyroCalibrationSumX = 0.0
    private var gyroCalibrationSumY = 0.0
    private var gyroCalibrationSumZ = 0.0
    private var gyroCalibrationMoving = false

    private val uiHandler = Handler(Looper.getMainLooper())
    private val rumbleAutoStop = Runnable { stopRumble() }
    private val updateRumbleMotor = Runnable { updateGameMotor(targetRumbleAmp) }
    private val finishGyroCalibration = Runnable {
        if (!gyroCalibrationActive) return@Runnable
        gyroCalibrationActive = false
        if (gyroCalibrationSamples >= 20 && !gyroCalibrationMoving) {
            gyroBiasX = (gyroCalibrationSumX / gyroCalibrationSamples).toFloat()
            gyroBiasY = (gyroCalibrationSumY / gyroCalibrationSamples).toFloat()
            gyroBiasZ = (gyroCalibrationSumZ / gyroCalibrationSamples).toFloat()
            getPreferences(Context.MODE_PRIVATE).edit()
                .putFloat("gyro_bias_x", gyroBiasX)
                .putFloat("gyro_bias_y", gyroBiasY)
                .putFloat("gyro_bias_z", gyroBiasZ)
                .apply()
            uiHaptics.success()
            Toast.makeText(this, "Gyroscope calibrated", Toast.LENGTH_SHORT).show()
        } else {
            uiHaptics.error()
            Toast.makeText(this, "Could not calibrate. Keep the phone still and try again.", Toast.LENGTH_LONG).show()
        }
        updateGyroRegistration()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        applyFullscreen()

        pairingStore = PairingStore(this)
        loadPreferences()
        uiHaptics = UiHaptics(
            context = this,
            isEnabled = { touchHapticsEnabled && lastRumbleAmp == 0 && !gyroCalibrationActive },
            strength = { touchHapticStrength },
            boost = { maxHapticsEnabled },
        )
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                uiHaptics.dismiss()
                isEnabled = false
                onBackPressedDispatcher.onBackPressed()
                isEnabled = true
            }
        })
        pad = ControllerPadView(this).apply {
            listener = this@MainActivity
            val prefs = getPreferences(Context.MODE_PRIVATE)
            deadzone = prefs.getFloat("deadzone", 0.03f).let { if (it.isFinite()) it.coerceIn(0f, 0.15f) else 0.03f }
            stickCurve = prefs.getFloat("curve", 1.0f).let { if (it.isFinite()) it.coerceIn(0.6f, 2.0f) else 1.0f }
            floatingStick = prefs.getBoolean("floating_stick", false)
            gyroTarget = this@MainActivity.gyroTarget
            gyroHapticsEnabled = steeringHaptics
            maxHapticsEnabled = this@MainActivity.maxHapticsEnabled
            analogTriggers = prefs.getBoolean("analog_triggers", false)
        }
        client = ControllerClient(pairingStore, pad, this)
        sensorManager = getSystemService(Context.SENSOR_SERVICE) as? SensorManager
        gyroSensor = sensorManager?.getDefaultSensor(Sensor.TYPE_GYROSCOPE)
        gravitySensor = sensorManager?.getDefaultSensor(Sensor.TYPE_GRAVITY)
        rotationSensor = sensorManager?.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR)
            ?: sensorManager?.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)

        setContentView(buildRootView())
        if (pairingStore.lastHost().isNotBlank() && pairingStore.deviceSecret() != null) {
            connectPill.text = "Reconnect"
        }
        if (!connected) {
            uiHandler.postDelayed({ if (!connected && !isFinishing) showConnectDialog() }, 250)
        }
        AppUpdater.cleanupUpdatesDir(this)
        AppUpdater.schedulePeriodicCheck(this)
        uiHandler.postDelayed({ if (!isFinishing) checkForAppUpdate() }, 1_000L)
    }

    private fun checkForAppUpdate(showUpToDate: Boolean = false) {
        if (updateCheckInFlight) return
        val now = SystemClock.elapsedRealtime()
        if (showUpToDate && now - lastUpdateCheckAtMs < 2_500L) return
        if (updateDialog?.isShowing == true) {
            if (showUpToDate) uiHaptics.tick()
            return
        }
        updateCheckInFlight = true
        lastUpdateCheckAtMs = now
        Thread({
            val result = try {
                AppUpdater.checkAndInstallIfNewer(applicationContext)
            } finally {
                updateCheckInFlight = false
            }
            uiHandler.post {
                if (isFinishing || isDestroyed) return@post
                when (result) {
                    is AppUpdater.InstallResult.UpToDate -> {
                        if (showUpToDate) {
                            uiHaptics.success()
                            Toast.makeText(this, "ControlON is up to date.", Toast.LENGTH_SHORT).show()
                        }
                    }
                    is AppUpdater.InstallResult.InstallStarted -> {
                        uiHaptics.success()
                        Toast.makeText(this, "Installing verified update…", Toast.LENGTH_SHORT).show()
                    }
                    is AppUpdater.InstallResult.PermissionRequired -> {
                        showUpdateDialog(
                            title = "Update available · v${result.info.latestVersion}",
                            message = "A new version of ControlON is ready. Allow \"Install unknown apps\" once for automatic in-app updates, or open the GitHub release page.",
                            releaseUrl = result.info.releaseUrl,
                            offerAllowPermission = true,
                        )
                    }
                    is AppUpdater.InstallResult.NoApkAsset -> {
                        showUpdateDialog(
                            title = "Update available · v${result.info.latestVersion}",
                            message = "v${result.info.latestVersion} is published on GitHub. Open the release page to view available downloads.",
                            releaseUrl = result.info.releaseUrl,
                            offerAllowPermission = false,
                        )
                    }
                    is AppUpdater.InstallResult.Failed -> {
                        if (showUpToDate) {
                            uiHaptics.error()
                            showUpdateDialog(
                                title = "Update failed",
                                message = "${result.message}\n\nYou can also download the latest version from the GitHub release page.",
                                releaseUrl = "https://github.com/${BuildConfig.GITHUB_REPOSITORY}/releases/latest",
                                offerAllowPermission = false,
                            )
                        }
                    }
                }
            }
        }, "controlon-update-check").apply { isDaemon = true }.start()
    }

    private fun showUpdateDialog(
        title: String,
        message: String,
        releaseUrl: String,
        offerAllowPermission: Boolean,
    ) {
        val showDialog = {
            if (!isFinishing && !isDestroyed && updateDialog?.isShowing != true) {
                val builder = MaterialAlertDialogBuilder(this)
                    .setTitle(title)
                    .setMessage(message)
                    .setNeutralButton("Later") { _, _ -> uiHaptics.dismiss() }
                if (offerAllowPermission && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    builder.setPositiveButton("Allow auto-update") { _, _ ->
                        uiHaptics.confirm()
                        runCatching {
                            val intent = Intent(
                                android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                                Uri.parse("package:$packageName"),
                            )
                            startActivity(intent)
                        }.onFailure { error ->
                            uiHaptics.error()
                            Toast.makeText(
                                this,
                                "Could not open install settings: ${error.localizedMessage}",
                                Toast.LENGTH_LONG,
                            ).show()
                        }
                    }
                    builder.setNegativeButton("Release page") { _, _ ->
                        uiHaptics.tap()
                        openLatestReleasePage(releaseUrl)
                    }
                } else {
                    builder.setPositiveButton("Open release page") { _, _ ->
                        uiHaptics.tap()
                        openLatestReleasePage(releaseUrl)
                    }
                }
                val dialog = builder.showWithTouchHaptics()
                dialog.setOnDismissListener {
                    if (updateDialog === dialog) updateDialog = null
                }
                updateDialog = dialog
            }
        }
        val pairingDialog = connectDialog
        if (pairingDialog?.isShowing == true) {
            pairingDialog.setOnDismissListener { showDialog() }
        } else {
            showDialog()
        }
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
            .let { if (it.isFinite()) it.coerceIn(0f, 1f) else 1.0f }
        touchHapticsEnabled = prefs.getBoolean("touch_haptics", true)
        analogDragHaptics = prefs.getBoolean("analog_drag_haptics", false)
        maxHapticsEnabled = prefs.getBoolean("max_haptics", false)
        touchHapticStrength = prefs.getFloat("touch_haptic_strength", 1.0f)
            .let { if (it.isFinite()) it.coerceIn(0.25f, 1.0f) else 1.0f }
        gyroSensitivity = prefs.getFloat("gyro_sens", 1.6f).let { if (it.isFinite()) it.coerceIn(0.5f, 3.5f) else 1.6f }
        steeringSensitivity = prefs.getFloat("steering_sens", gyroSensitivity).let { if (it.isFinite()) it.coerceIn(0.5f, 3.5f) else 1.6f }
        gyroNoise = prefs.getFloat("gyro_noise", 0.025f).let { if (it.isFinite()) it.coerceIn(0f, 0.1f) else 0.025f }
        gyroResponse = prefs.getFloat("gyro_response", 1.25f).let { if (it.isFinite()) it.coerceIn(0.75f, 2f) else 1.25f }
        gyroSmoothing = prefs.getFloat("gyro_smoothing", 24f).let { if (it.isFinite()) it.coerceIn(0f, 80f) else 24f }
        gyroFloor = prefs.getFloat("gyro_floor", 0.12f).let { if (it.isFinite()) it.coerceIn(0f, 0.35f) else 0.12f }
        invertYaw = prefs.getBoolean("invert_yaw", false)
        invertPitch = prefs.getBoolean("invert_pitch", false)
        gyroWhileTrigger = prefs.getBoolean("gyro_while_trigger", false)
        gravityAlignedAim = prefs.getBoolean("gravity_aligned_aim", true)
        steeringHaptics = prefs.getBoolean("steering_haptics", false)
        rumbleBoost = prefs.getBoolean("rumble_boost", false)
        rumbleMix = prefs.getFloat("rumble_mix", 0.5f).let { if (it.isFinite()) it.coerceIn(0f, 1f) else 0.5f }
        gyroBiasX = prefs.getFloat("gyro_bias_x", 0f).let { if (it.isFinite()) it else 0f }
        gyroBiasY = prefs.getFloat("gyro_bias_y", 0f).let { if (it.isFinite()) it else 0f }
        gyroBiasZ = prefs.getFloat("gyro_bias_z", 0f).let { if (it.isFinite()) it else 0f }
        gyroTarget = GyroTarget.entries.getOrElse(prefs.getInt("gyro_target", 0)) { GyroTarget.OFF }
    }

    private fun buildRootView(): View {
        val root = FrameLayout(this)
        root.addView(pad, FrameLayout.LayoutParams(-1, -1))

        // Compact pill sitting cleanly in the gap between LB and Guide
        connectPill = makePillButton("Connect") {
            uiHaptics.tap()
            if (connected) showConnectedMenu() else showConnectDialog()
        }
        val leftParams = FrameLayout.LayoutParams(-2, dp(32)).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            topMargin = dp(8)
            marginEnd = dp(104)
        }
        root.addView(connectPill, leftParams)

        // Compact Settings pill sitting in the gap between Guide and RB
        settingsPill = makePillButton("Settings") {
            uiHaptics.tap()
            showSettingsDialog()
        }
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
                setColor(0xdd211c2b.toInt())
                setStroke(dp(1), 0xffc2a5ff.toInt())
                cornerRadius = dp(14).toFloat()
            }
            setPadding(dp(10), dp(6), dp(10), dp(6))
            addView(makeSmallAction("Smaller") {
                uiHaptics.tick()
                pad.adjustSelectedGroupScale(-0.08f)
            })
            addView(makeSmallAction("Larger") {
                uiHaptics.tick()
                pad.adjustSelectedGroupScale(0.08f)
            })
            addView(makeSmallAction("Reset") {
                uiHaptics.confirm()
                pad.resetCustomLayout()
            })
            addView(makeSmallAction("Done") {
                uiHaptics.success()
                pad.editLayoutMode = false
                visibility = View.GONE
            })
        }
        root.addView(editBar, FrameLayout.LayoutParams(-2, -2).apply {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            topMargin = dp(48)
        })

        bindTouchHaptics(root)
        return root
    }

    private fun makePillButton(label: String, onClick: () -> Unit): MaterialButton = MaterialButton(this).apply {
        text = label
        isAllCaps = false
        textSize = 11f
        maxWidth = dp(106)
        setSingleLine(true)
        ellipsize = android.text.TextUtils.TruncateAt.END
        setTextColor(0xffeadbff.toInt())
        setPadding(dp(10), 0, dp(10), 0)
        minHeight = dp(32)
        minimumHeight = dp(32)
        minWidth = 0
        minimumWidth = 0
        insetTop = 0
        insetBottom = 0
        insetLeft = 0
        insetRight = 0
        backgroundTintList = android.content.res.ColorStateList.valueOf(0xcc15121b.toInt())
        strokeColor = android.content.res.ColorStateList.valueOf(0xff5b4677.toInt())
        strokeWidth = dp(1)
        cornerRadius = dp(16)
        setOnClickListener { onClick() }
    }

    private fun makeSmallAction(label: String, onClick: () -> Unit): MaterialButton = MaterialButton(this).apply {
        text = label
        isAllCaps = false
        textSize = 12f
        setTextColor(Color.WHITE)
        minHeight = dp(36)
        insetTop = 0
        insetBottom = 0
        setPadding(dp(10), 0, dp(10), 0)
        setOnClickListener { onClick() }
    }

    private fun bindTouchHaptics(view: View) {
        if (view !is Slider && view !is EditText && view !is ScrollView &&
            view !is NestedScrollView && view !is MaterialSwitch && view.isClickable
        ) {
            view.setOnTouchListener { target, event ->
                when (event.actionMasked) {
                    MotionEvent.ACTION_DOWN -> if (target.isEnabled) {
                        target.animate().cancel()
                        target.animate().scaleX(0.97f).scaleY(0.97f).setDuration(90L).start()
                    }
                    MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                        target.animate().cancel()
                        target.animate().scaleX(1f).scaleY(1f).setDuration(140L).start()
                    }
                }
                false
            }
        }
        if (view is ViewGroup) {
            for (index in 0 until view.childCount) bindTouchHaptics(view.getChildAt(index))
        }
    }

    private fun MaterialAlertDialogBuilder.showWithTouchHaptics(): AlertDialog {
        val dialog = create()
        dialog.setOnCancelListener { uiHaptics.dismiss() }
        dialog.setOnShowListener {
            dialog.window?.decorView?.let(::bindTouchHaptics)
        }
        dialog.show()
        return dialog
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private fun openExternalUrl(url: String, label: String) {
        runCatching {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        }.onFailure { error ->
            uiHaptics.error()
            Toast.makeText(
                this,
                "Could not open $label: ${error.localizedMessage}",
                Toast.LENGTH_LONG,
            ).show()
        }
    }

    private fun openGitHubRepo() {
        openExternalUrl("https://github.com/${BuildConfig.GITHUB_REPOSITORY}", "GitHub")
    }

    private fun openLatestReleasePage(releaseUrl: String? = null) {
        val fallback = "https://github.com/${BuildConfig.GITHUB_REPOSITORY}/releases/latest"
        val safeUrl = releaseUrl
            ?.takeIf { it.startsWith("https://github.com/${BuildConfig.GITHUB_REPOSITORY}/releases/") }
            ?: fallback
        openExternalUrl(safeUrl, "releases page")
    }

    private fun showConnectedMenu() {
        MaterialAlertDialogBuilder(this)
            .setTitle("Connected to PC")
            .setItems(
                arrayOf(
                    "Pad Settings (Gyro, Haptics, Layout)",
                    "Test Vibration",
                    "Open GitHub Repository",
                    "Disconnect",
                )
            ) { _, which ->
                when (which) {
                    0 -> {
                        uiHaptics.tap()
                        showSettingsDialog()
                    }
                    1 -> testRumble()
                    2 -> {
                        uiHaptics.tap()
                        openGitHubRepo()
                    }
                    3 -> client.disconnect()
                }
            }
            .setNegativeButton("Close") { _, _ -> uiHaptics.dismiss() }
            .showWithTouchHaptics()
    }

    private fun showConnectDialog() {
        connectDialog?.dismiss()
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(8), dp(20), dp(8))
        }

        val discoveryRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, dp(10))
        }
        val spinner = android.widget.ProgressBar(this, null, android.R.attr.progressBarStyleSmall).apply {
            isIndeterminate = true
            indeterminateTintList = android.content.res.ColorStateList.valueOf(getColor(R.color.controlon_primary))
        }
        val statusLabel = TextView(this).apply {
            text = "Searching your Wi-Fi…"
            setTextColor(getColor(R.color.controlon_secondary))
            textSize = 14f
            setPadding(dp(10), 0, 0, 0)
        }
        discoveryRow.addView(spinner)
        discoveryRow.addView(statusLabel, LinearLayout.LayoutParams(0, -2, 1f))
        content.addView(discoveryRow)

        val discoveredContainer = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        content.addView(discoveredContainer)

        val scanBtn = MaterialButton(this).apply {
            text = "Scan QR code"
            isAllCaps = false
            textSize = 14f
            setTextColor(getColor(R.color.controlon_on_primary))
            backgroundTintList = android.content.res.ColorStateList.valueOf(getColor(R.color.controlon_primary))
            cornerRadius = dp(14)
            minHeight = dp(48)
            insetTop = 0
            insetBottom = 0
            insetLeft = 0
            insetRight = 0
            setOnClickListener {
                uiHaptics.confirm()
                connectDialog?.dismiss()
                launchQrScanner()
            }
        }
        content.addView(scanBtn, LinearLayout.LayoutParams(-1, dp(48)).apply {
            topMargin = dp(8)
            bottomMargin = dp(6)
        })

        val manualToggle = MaterialButton(this).apply {
            text = "Enter IP or pairing code"
            isAllCaps = false
            textSize = 13f
            gravity = Gravity.START or Gravity.CENTER_VERTICAL
            setTextColor(getColor(R.color.controlon_primary))
            backgroundTintList = android.content.res.ColorStateList.valueOf(Color.TRANSPARENT)
            minHeight = dp(44)
            insetTop = 0
            insetBottom = 0
            insetLeft = 0
            insetRight = 0
        }
        val manualBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
        }
        val manualHost = EditText(this).apply {
            hint = "PC address (port ${ControllerClient.PORT})"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            setSingleLine()
            setText(pairingStore.lastHost().substringBefore(','))
            setTextColor(getColor(R.color.controlon_on_surface))
            setHintTextColor(getColor(R.color.controlon_secondary))
        }
        val manualCode = EditText(this).apply {
            hint = "Pairing code (optional)"
            inputType = InputType.TYPE_CLASS_TEXT
            setSingleLine()
            setTextColor(getColor(R.color.controlon_on_surface))
            setHintTextColor(getColor(R.color.controlon_secondary))
            if (pairingStore.deviceSecret() != null) visibility = View.GONE
        }
        val manualConnect = MaterialButton(this).apply {
            text = "Connect"
            isAllCaps = false
            textSize = 14f
            setTextColor(getColor(R.color.controlon_on_primary))
            backgroundTintList = android.content.res.ColorStateList.valueOf(getColor(R.color.controlon_primary))
            cornerRadius = dp(14)
            minHeight = dp(48)
            insetTop = 0
            insetBottom = 0
            insetLeft = 0
            insetRight = 0
            setOnClickListener {
                val host = manualHost.text.toString().trim()
                if (host.isBlank()) {
                    uiHaptics.error()
                    manualHost.error = "Enter a PC address"
                    manualHost.requestFocus()
                    return@setOnClickListener
                }
                uiHaptics.confirm()
                manualHost.error = null
                pairingStore.saveLastHost(host)
                startConnect(host, manualCode.text.toString().trim())
                connectDialog?.dismiss()
            }
        }
        manualBox.addView(manualHost, LinearLayout.LayoutParams(-1, -2))
        manualBox.addView(manualCode, LinearLayout.LayoutParams(-1, -2))
        manualBox.addView(manualConnect, LinearLayout.LayoutParams(-1, dp(48)).apply {
            topMargin = dp(8)
        })
        manualToggle.setOnClickListener {
            uiHaptics.snap()
            val open = manualBox.visibility != View.VISIBLE
            manualBox.visibility = if (open) View.VISIBLE else View.GONE
            manualToggle.text = if (open) "Hide manual entry" else "Use IP address"
        }
        content.addView(manualToggle)
        content.addView(manualBox)

        if (pairingStore.deviceSecret() != null) {
            val resetPairing = MaterialButton(this).apply {
                text = "Reset saved pairing"
                isAllCaps = false
                textSize = 13f
                setTextColor(getColor(R.color.controlon_secondary))
                backgroundTintList = android.content.res.ColorStateList.valueOf(Color.TRANSPARENT)
                minHeight = dp(40)
                insetTop = 0
                insetBottom = 0
                insetLeft = 0
                insetRight = 0
                setOnClickListener {
                    uiHaptics.confirm()
                    pairingStore.clearDeviceSecret()
                    connectPill.text = "Connect"
                    showConnectDialog()
                }
            }
            manualBox.addView(resetPairing, LinearLayout.LayoutParams(-1, dp(40)))
        }

        val shorterScreenDimension = minOf(resources.displayMetrics.widthPixels, resources.displayMetrics.heightPixels)
        val scrollView = BoundedScrollView(this, (shorterScreenDimension * 0.5f).toInt()).apply {
            isFillViewport = false
            overScrollMode = View.OVER_SCROLL_IF_CONTENT_SCROLLS
            addView(content, FrameLayout.LayoutParams(-1, -2))
        }
        val builder = MaterialAlertDialogBuilder(this)
            .setTitle("Connect to PC")
            .setView(scrollView)
            .setNegativeButton("Close") { _, _ -> uiHaptics.dismiss() }

        val dialog = builder.create()
        dialog.setOnCancelListener { uiHaptics.dismiss() }
        connectDialog = dialog
        dialog.show()
        dialog.window?.decorView?.let(::bindTouchHaptics)

        // Run background UDP LAN discovery so local PCs appear at the top in 1 tap
        Thread {
            val hosts = ControllerClient.discoverHosts(pairingStore.phoneIdHex())
            uiHandler.post {
                if (!dialog.isShowing) return@post
                spinner.visibility = View.GONE
                statusLabel.setPadding(0, 0, 0, 0)
                discoveredContainer.removeAllViews()
                if (hosts.isEmpty()) {
                    statusLabel.text = "No PC found. Scan QR or use an IP address."
                    return@post
                }
                statusLabel.text = "Select a PC to connect or pair:"
                for (host in hosts) {
                    val ready = host.paired && pairingStore.deviceSecret() != null
                    val btn = MaterialButton(this).apply {
                        text = "${host.name}\n${host.primaryEndpoint} · ${if (ready) "Paired" else "Pair with QR"}"
                        isAllCaps = false
                        textSize = 13f
                        maxLines = 2
                        gravity = Gravity.START or Gravity.CENTER_VERTICAL
                        setTextColor(getColor(R.color.controlon_on_surface))
                        setPadding(dp(14), dp(8), dp(14), dp(8))
                        backgroundTintList = android.content.res.ColorStateList.valueOf(getColor(R.color.controlon_surface))
                        strokeColor = android.content.res.ColorStateList.valueOf(getColor(R.color.controlon_primary))
                        strokeWidth = dp(1)
                        cornerRadius = dp(14)
                        minHeight = dp(56)
                        insetTop = 0
                        insetBottom = 0
                        insetLeft = 0
                        insetRight = 0
                        setOnClickListener {
                            uiHaptics.confirm()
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
                    bindTouchHaptics(btn)
                    discoveredContainer.addView(btn, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(8) })
                }
            }
        }.start()
    }

    private class BoundedScrollView(context: Context, private val maxHeightPx: Int) : ScrollView(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val parentHeight = View.MeasureSpec.getSize(heightMeasureSpec)
            val availableHeight = if (View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.UNSPECIFIED) {
                maxHeightPx
            } else {
                minOf(maxHeightPx, parentHeight)
            }
            val cappedHeightSpec = View.MeasureSpec.makeMeasureSpec(availableHeight, View.MeasureSpec.AT_MOST)
            super.onMeasure(widthMeasureSpec, cappedHeightSpec)
        }
    }

    private fun showSettingsDialog() {
        val prefs = getPreferences(Context.MODE_PRIVATE)
        val sheet = BottomSheetDialog(this)
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(4), dp(20), dp(12))
        }

        content.addView(TextView(this).apply {
            text = "Controller settings"
            textSize = 22f
            setTypeface(typeface, android.graphics.Typeface.BOLD)
            setTextColor(getColor(R.color.controlon_on_surface))
        })
        content.addView(TextView(this).apply {
            text = "Tune your controls, motion, and feedback."
            textSize = 13f
            setTextColor(getColor(R.color.controlon_secondary))
            setPadding(0, dp(4), 0, dp(12))
        })

        addSettingsSection(content, "FEEDBACK")
        addSettingsSwitch(
            content,
            "Game rumble",
            "Use phone vibration for in-game feedback.",
            rumbleEnabled,
        ) { enabled ->
            rumbleEnabled = enabled
            prefs.edit().putBoolean("haptics", enabled).apply()
            if (!enabled) stopRumble()
        }
        addSettingsSwitch(
            content,
            "Touch haptics",
            "Vibrate when pressing controls.",
            touchHapticsEnabled,
            playDefaultHaptic = false,
        ) { enabled ->
            touchHapticsEnabled = enabled
            prefs.edit().putBoolean("touch_haptics", enabled).apply()
            if (enabled) triggerTouchTick(isDrag = false)
        }
        addSettingsSwitch(content, "Analog drag feedback", "Add vibration ticks while moving sticks and triggers.", analogDragHaptics) { enabled ->
            analogDragHaptics = enabled
            prefs.edit().putBoolean("analog_drag_haptics", enabled).apply()
        }
        addSettingsSwitch(
            content,
            "Stronger touch feedback",
            "Use stronger and longer touch pulses. Game rumble has its own tuning.",
            maxHapticsEnabled,
            playDefaultHaptic = false,
        ) { enabled ->
            maxHapticsEnabled = enabled
            pad.maxHapticsEnabled = enabled
            prefs.edit().putBoolean("max_haptics", enabled).apply()
            if (enabled && touchHapticsEnabled) {
                triggerTouchTick(isDrag = false)
            } else {
                uiHaptics.snap()
            }
        }
        addSettingsSwitch(
            content,
            "Floating sticks",
            "Place each stick where your thumb first lands.",
            pad.floatingStick,
        ) { enabled ->
            pad.floatingStick = enabled
            prefs.edit().putBoolean("floating_stick", enabled).apply()
        }

        addSettingsSwitch(content, "Boost game rumble", "Lift weak vibration effects while preserving their relative strength.", rumbleBoost) { enabled ->
            rumbleBoost = enabled
            prefs.edit().putBoolean("rumble_boost", enabled).apply()
        }
        addSliderSetting(content, "Rumble motor blend", rumbleMix, 0f, 1f, 0.05f,
            { value -> "${(value * 100).toInt()}% high motor" }, "rumble_mix") { rumbleMix = it }

        addSettingsSection(content, "MOTION")
        var gyroCenterButton: MaterialButton? = null
        val gyroModeButton = MaterialButton(this).apply {
            text = "Gyroscope · ${gyroTargetLabel(gyroTarget)}"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.tap()
                val labels = arrayOf(
                    "Off",
                    "Gyro aim · Right Stick${if (gyroSensor == null) " · unavailable" else ""}",
                    "Tilt steering · Left Stick${if (rotationSensor == null) " · unavailable" else ""}",
                )
                MaterialAlertDialogBuilder(this@MainActivity)
                    .setTitle("Gyroscope mode")
                    .setSingleChoiceItems(labels, gyroTarget.ordinal) { dialog, which ->
                        val next = GyroTarget.entries[which]
                        val available = when (next) {
                            GyroTarget.OFF -> true
                            GyroTarget.RIGHT_STICK -> gyroSensor != null
                            GyroTarget.LEFT_STICK -> rotationSensor != null
                        }
                        if (!available) {
                            uiHaptics.error()
                            Toast.makeText(this@MainActivity, "This phone does not provide that motion sensor.", Toast.LENGTH_LONG).show()
                        } else {
                            uiHaptics.snap()
                            gyroTarget = next
                            pad.gyroTarget = next
                            prefs.edit().putInt("gyro_target", next.ordinal).apply()
                            updateGyroRegistration()
                            text = "Gyroscope · ${gyroTargetLabel(gyroTarget)}"
                            gyroCenterButton?.text = when (gyroTarget) {
                                GyroTarget.OFF -> "Choose a gyro mode to calibrate"
                                GyroTarget.RIGHT_STICK -> "Calibrate gyro aim"
                                GyroTarget.LEFT_STICK -> "Recenter tilt steering"
                            }
                            dialog.dismiss()
                        }
                    }
                    .setNegativeButton("Cancel") { _, _ -> uiHaptics.dismiss() }
                    .showWithTouchHaptics()
            }
        }
        content.addView(gyroModeButton, matchWidth())
        content.addView(TextView(this).apply {
            text = "Motion sensors: ${if (gyroSensor != null) "gyro aim" else "no gyro"} · ${if (rotationSensor != null) "tilt steering" else "no rotation sensor"}"
            textSize = 11f
            setTextColor(getColor(R.color.controlon_secondary))
            setPadding(dp(2), dp(2), dp(2), dp(4))
        })

        val aimSensitivitySlider = addSliderSetting(
            content,
            "Aim sensitivity",
            gyroSensitivity,
            0.5f,
            3.5f,
            0.1f,
            { value -> "${formatSetting(value)}×" },
            "gyro_sens",
        ) { value -> gyroSensitivity = value }

        val aimNoiseSlider = addSliderSetting(content, "Aim noise rejection", gyroNoise, 0f, 0.1f, 0.005f,
            { value -> String.format(java.util.Locale.ROOT, "%.3f rad/s", value) }, "gyro_noise") { gyroNoise = it }
        val aimCurveSlider = addSliderSetting(content, "Aim response curve", gyroResponse, 0.75f, 2f, 0.05f,
            { value -> String.format(java.util.Locale.ROOT, "%.2f", value) }, "gyro_response") { gyroResponse = it }
        val aimSmoothingSlider = addSliderSetting(content, "Aim smoothing", gyroSmoothing, 0f, 80f, 4f,
            { value -> "${value.toInt()} ms" }, "gyro_smoothing") { gyroSmoothing = it }
        val aimCompensationSlider = addSliderSetting(content, "Game stick deadzone compensation", gyroFloor, 0f, 0.35f, 0.01f,
            { value -> "${(value * 100).toInt()}%" }, "gyro_floor") { gyroFloor = it }
        content.addView(MaterialButton(this).apply {
            text = "Choose aim preset"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.tap()
                val presets = arrayOf(
                    floatArrayOf(1.1f, 0.035f, 1.5f, 40f, 0.10f),
                    floatArrayOf(1.6f, 0.025f, 1.25f, 24f, 0.12f),
                    floatArrayOf(2.3f, 0.020f, 1.0f, 12f, 0.14f),
                )
                MaterialAlertDialogBuilder(this@MainActivity)
                    .setTitle("Aim preset")
                    .setItems(arrayOf("Precision", "Balanced", "Fast")) { _, which ->
                        uiHaptics.confirm()
                        val preset = presets[which]
                        aimSensitivitySlider.value = preset[0]
                        aimNoiseSlider.value = preset[1]
                        aimCurveSlider.value = preset[2]
                        aimSmoothingSlider.value = preset[3]
                        aimCompensationSlider.value = preset[4]
                        motionFilter.reset()
                        pad.setGyroOffset(0f, 0f)
                    }
                    .setNegativeButton("Cancel") { _, _ -> uiHaptics.dismiss() }
                    .showWithTouchHaptics()
            }
        }, matchWidth())
        addSettingsSwitch(content, "Aim only while holding LT", "Use the left trigger as a gyro clutch.", gyroWhileTrigger) { enabled ->
            gyroWhileTrigger = enabled
            prefs.edit().putBoolean("gyro_while_trigger", enabled).apply()
        }
        addSettingsSwitch(content, "Gravity-aligned yaw", "Keep horizontal aim consistent when the phone is tilted, using the gravity sensor when available.", gravityAlignedAim) { enabled ->
            gravityAlignedAim = enabled
            prefs.edit().putBoolean("gravity_aligned_aim", enabled).apply()
        }
        addSettingsSwitch(content, "Invert horizontal aim", "Reverse gyro yaw.", invertYaw) { enabled ->
            invertYaw = enabled
            prefs.edit().putBoolean("invert_yaw", enabled).apply()
        }
        addSettingsSwitch(content, "Invert vertical aim", "Reverse gyro pitch.", invertPitch) { enabled ->
            invertPitch = enabled
            prefs.edit().putBoolean("invert_pitch", enabled).apply()
        }
        addSliderSetting(content, "Tilt steering sensitivity", steeringSensitivity, 0.5f, 3.5f, 0.1f,
            { value -> "${formatSetting(value)}x" }, "steering_sens") { steeringSensitivity = it }
        addSettingsSwitch(content, "Steering haptics", "Feel tilt steering bands. Gyro aim stays quiet.", steeringHaptics) { enabled ->
            steeringHaptics = enabled
            pad.gyroHapticsEnabled = enabled
            prefs.edit().putBoolean("steering_haptics", enabled).apply()
        }

        val gyroCenterAction = MaterialButton(this).apply {
            text = when (gyroTarget) {
                GyroTarget.OFF -> "Choose a gyro mode to calibrate"
                GyroTarget.RIGHT_STICK -> "Calibrate gyro aim"
                GyroTarget.LEFT_STICK -> "Recenter tilt steering"
            }
            isAllCaps = false
            setOnClickListener {
                when (gyroTarget) {
                    GyroTarget.OFF -> {
                        uiHaptics.error()
                        Toast.makeText(this@MainActivity, "Choose a gyroscope mode first.", Toast.LENGTH_SHORT).show()
                    }
                    GyroTarget.RIGHT_STICK -> beginGyroCalibration()
                    GyroTarget.LEFT_STICK -> {
                        uiHaptics.success()
                        steeringCenter = null
                        motionFilter.reset()
                        pad.setGyroOffset(0f, 0f)
                        Toast.makeText(this@MainActivity, "Hold the phone in a neutral position.", Toast.LENGTH_SHORT).show()
                    }
                }
            }
        }
        gyroCenterButton = gyroCenterAction
        content.addView(gyroCenterAction, matchWidth())

        addSettingsSection(content, "CONTROLS")
        addSettingsSwitch(content, "Precision triggers", "Use the full trigger travel for throttle and braking instead of the quick trigger response.", pad.analogTriggers) { enabled ->
            pad.analogTriggers = enabled
            prefs.edit().putBoolean("analog_triggers", enabled).apply()
        }
        addSliderSetting(
            content,
            "Stick deadzone",
            pad.deadzone,
            0f,
            0.15f,
            0.01f,
            { value -> "${(value * 100).toInt()}%" },
            "deadzone",
        ) { value -> pad.deadzone = value }

        addSliderSetting(
            content,
            "Stick response",
            pad.stickCurve,
            0.6f,
            2.0f,
            0.1f,
            { value -> "${formatSetting(value)}×" },
            "curve",
        ) { value -> pad.stickCurve = value }

        addSliderSetting(
            content,
            "Touch haptic strength",
            touchHapticStrength,
            0.25f,
            1f,
            0.05f,
            { value -> "${(value * 100).toInt()}%" },
            "touch_haptic_strength",
        ) { value -> touchHapticStrength = value }

        addSliderSetting(
            content,
            "Rumble strength",
            rumbleStrength,
            0f,
            1f,
            0.05f,
            { value -> "${(value * 100).toInt()}%" },
            "rumble_strength",
        ) { value -> rumbleStrength = value; if (value == 0f) stopRumble() }

        val centerButton = MaterialButton(this).apply {
            text = "Reset controller layout"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.tap()
                MaterialAlertDialogBuilder(this@MainActivity)
                    .setTitle("Reset controller layout?")
                    .setMessage("All control positions and sizes will return to their defaults.")
                    .setNegativeButton("Cancel") { _, _ -> uiHaptics.dismiss() }
                    .setPositiveButton("Reset") { _, _ ->
                        uiHaptics.confirm()
                        pad.resetCustomLayout()
                        Toast.makeText(this@MainActivity, "Controller layout reset.", Toast.LENGTH_SHORT).show()
                    }
                    .showWithTouchHaptics()
            }
        }
        content.addView(centerButton, matchWidth())
        val slotLabel = TextView(this).apply {
            text = "Preferred player slot · ${slotPrefLabel(pairingStore.preferredSlot())}"
            textSize = 13f
            setTextColor(getColor(R.color.controlon_on_surface))
        }
        val slotBtn = MaterialButton(this).apply {
            text = "Choose player slot"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.tap()
                val options = arrayOf("Automatic", "Player 1", "Player 2", "Player 3", "Player 4")
                val selected = (pairingStore.preferredSlot() + 1).coerceIn(0, 4)
                MaterialAlertDialogBuilder(this@MainActivity)
                    .setTitle("Preferred player slot")
                    .setSingleChoiceItems(options, selected) { dialog, which ->
                        uiHaptics.snap()
                        val slot = which - 1
                        pairingStore.savePreferredSlot(slot)
                        slotLabel.text = "Preferred player slot · ${slotPrefLabel(slot)}"
                        dialog.dismiss()
                    }
                    .setNegativeButton("Cancel") { _, _ -> uiHaptics.dismiss() }
                    .showWithTouchHaptics()
            }
        }
        content.addView(slotLabel, matchWidth())
        content.addView(slotBtn, matchWidth())

        val actionRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
        }
        val vibrationButton = MaterialButton(this).apply {
            text = "Test vibration"
            isAllCaps = false
            setOnClickListener { testRumble() }
        }
        val layoutButton = MaterialButton(this).apply {
            text = "Edit layout"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.confirm()
                sheet.dismiss()
                pad.editLayoutMode = true
                editBar.visibility = View.VISIBLE
            }
        }
        actionRow.addView(vibrationButton, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(6) })
        actionRow.addView(layoutButton, LinearLayout.LayoutParams(0, -2, 1f).apply { marginStart = dp(6) })
        content.addView(actionRow, matchWidth())

        addSettingsSection(content, "APP")
        content.addView(TextView(this).apply {
            text = "ControlON v${BuildConfig.VERSION_NAME}"
            textSize = 12f
            setTextColor(getColor(R.color.controlon_secondary))
            setPadding(0, dp(2), 0, dp(8))
        })
        val updateButton = MaterialButton(this).apply {
            text = "Check for updates"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.tap()
                checkForAppUpdate(showUpToDate = true)
            }
        }
        content.addView(updateButton, matchWidth())
        val releasesButton = MaterialButton(
            this,
            null,
            com.google.android.material.R.attr.materialButtonOutlinedStyle,
        ).apply {
            text = "Releases"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.tap()
                openLatestReleasePage()
            }
        }
        content.addView(releasesButton, matchWidth())

        content.addView(View(this).apply {
            setBackgroundColor(Color.argb(38, 255, 255, 255))
        }, LinearLayout.LayoutParams(-1, dp(1)).apply {
            topMargin = dp(12)
            bottomMargin = dp(10)
        })

        val makeIconPill = { iconRes: Int, contentDesc: String, onClick: () -> Unit ->
            android.widget.ImageButton(this).apply {
                setImageResource(iconRes)
                imageTintList = android.content.res.ColorStateList.valueOf(getColor(R.color.controlon_on_surface))
                scaleType = android.widget.ImageView.ScaleType.CENTER_INSIDE
                contentDescription = contentDesc
                setPadding(dp(8), dp(8), dp(8), dp(8))
                background = GradientDrawable().apply {
                    shape = GradientDrawable.OVAL
                    setColor(Color.argb(24, 255, 255, 255))
                    setStroke(dp(1), Color.argb(40, 255, 255, 255))
                }
                setOnClickListener {
                    uiHaptics.tap()
                    onClick()
                }
            }
        }
        val creditsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(2), 0, dp(4))
        }
        val authorRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setOnClickListener {
                uiHaptics.tap()
                openExternalUrl("https://kuberbassi.com", "website")
            }
            addView(android.widget.ImageView(this@MainActivity).apply {
                setImageResource(R.drawable.ic_phosphor_copyright)
                imageTintList = android.content.res.ColorStateList.valueOf(getColor(R.color.controlon_secondary))
            }, LinearLayout.LayoutParams(dp(14), dp(14)).apply { marginEnd = dp(6) })
            addView(TextView(this@MainActivity).apply {
                text = "Kuber Bassi"
                textSize = 13f
                setTypeface(typeface, android.graphics.Typeface.BOLD)
                setTextColor(getColor(R.color.controlon_secondary))
            })
        }
        creditsRow.addView(authorRow, LinearLayout.LayoutParams(0, -2, 1f))
        creditsRow.addView(
            makeIconPill(R.drawable.ic_phosphor_globe, "ControlON website") {
                openExternalUrl("https://controlon.kuberbassi.com/", "website")
            },
            LinearLayout.LayoutParams(dp(36), dp(36)).apply { marginEnd = dp(8) },
        )
        creditsRow.addView(
            makeIconPill(R.drawable.ic_phosphor_github, "ControlON on GitHub") { openGitHubRepo() },
            LinearLayout.LayoutParams(dp(36), dp(36)).apply { marginEnd = dp(8) },
        )
        creditsRow.addView(
            makeIconPill(R.drawable.ic_phosphor_mail, "Email me@kuberbassi.com") {
                openExternalUrl("mailto:me@kuberbassi.com", "email client")
            },
            LinearLayout.LayoutParams(dp(36), dp(36)),
        )
        content.addView(creditsRow, matchWidth())

        val scroll = NestedScrollView(this).apply {
            isFillViewport = false
            addView(content)
        }
        val shorterScreenDimension = minOf(resources.displayMetrics.widthPixels, resources.displayMetrics.heightPixels)
        val sheetHeight = minOf(
            dp(620),
            (shorterScreenDimension * 0.75f).toInt() - dp(92),
        ).coerceAtLeast(dp(180))
        val doneButton = MaterialButton(this).apply {
            text = "Done"
            isAllCaps = false
            setOnClickListener {
                uiHaptics.confirm()
                sheet.dismiss()
            }
        }
        val sheetLayout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            // Keep the handle fixed above the scrolling settings content.
            addView(View(this@MainActivity).apply {
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                background = GradientDrawable().apply {
                    cornerRadius = dp(3).toFloat()
                    setColor(getColor(R.color.controlon_secondary))
                    alpha = 110
                }
            }, LinearLayout.LayoutParams(dp(36), dp(4)).apply {
                gravity = Gravity.CENTER_HORIZONTAL
                topMargin = dp(12)
                bottomMargin = dp(10)
            })
            addView(scroll, LinearLayout.LayoutParams(-1, sheetHeight))
            addView(doneButton, LinearLayout.LayoutParams(-1, dp(48)).apply {
                setMargins(dp(20), dp(4), dp(20), dp(12))
            })
        }
        sheet.setContentView(sheetLayout)
        sheet.setOnCancelListener { uiHaptics.dismiss() }
        sheet.setOnShowListener {
            sheet.behavior.state = BottomSheetBehavior.STATE_EXPANDED
            scroll.postDelayed({ scroll.scrollTo(0, 0) }, 300L)
            sheet.window?.decorView?.let(::bindTouchHaptics)
        }
        sheet.show()
    }

    private fun addSettingsSection(layout: LinearLayout, title: String) {
        layout.addView(TextView(this).apply {
            text = title
            textSize = 11f
            setTypeface(typeface, android.graphics.Typeface.BOLD)
            setTextColor(getColor(R.color.controlon_secondary))
            letterSpacing = 0.08f
            setPadding(dp(2), dp(12), 0, dp(5))
        }, matchWidth())
    }

    private fun addSettingsSwitch(
        layout: LinearLayout,
        title: String,
        summary: String,
        checked: Boolean,
        playDefaultHaptic: Boolean = true,
        onChange: (Boolean) -> Unit,
    ): MaterialSwitch {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(12), dp(9), dp(10), dp(9))
            background = GradientDrawable().apply {
                setColor(getColor(R.color.controlon_surface))
                cornerRadius = dp(16).toFloat()
            }
        }
        val copy = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        copy.addView(TextView(this).apply {
            text = title
            textSize = 14f
            setTextColor(getColor(R.color.controlon_on_surface))
        })
        copy.addView(TextView(this).apply {
            text = summary
            textSize = 11f
            setTextColor(getColor(R.color.controlon_secondary))
            setPadding(0, dp(2), 0, 0)
        })
        val toggle = MaterialSwitch(this).apply {
            isChecked = checked
            contentDescription = title
            setOnCheckedChangeListener { _, enabled ->
                onChange(enabled)
                if (playDefaultHaptic) uiHaptics.snap()
            }
        }
        row.addView(copy, LinearLayout.LayoutParams(0, -2, 1f))
        row.addView(toggle, LinearLayout.LayoutParams(-2, -2).apply { marginStart = dp(8) })
        layout.addView(row, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(6) })
        return toggle
    }

    private fun addSliderSetting(
        layout: LinearLayout,
        title: String,
        value: Float,
        min: Float,
        max: Float,
        step: Float,
        format: (Float) -> String,
        preferenceKey: String,
        onChange: (Float) -> Unit,
    ): Slider {
        val label = TextView(this).apply {
            text = "$title · ${format(value)}"
            textSize = 13f
            setTextColor(getColor(R.color.controlon_on_surface))
            setPadding(dp(2), dp(8), 0, 0)
        }
        val slider = Slider(this).apply {
            valueFrom = min
            valueTo = max
            stepSize = step
            this.value = (min + kotlin.math.round((value.coerceIn(min, max) - min) / step) * step).coerceIn(min, max)
            addOnChangeListener { _, next, fromUser ->
                onChange(next)
                label.text = "$title · ${format(next)}"
                getPreferences(Context.MODE_PRIVATE).edit().putFloat(preferenceKey, next).apply()
                if (fromUser) uiHaptics.tick()
            }
        }
        layout.addView(label, matchWidth())
        layout.addView(slider, LinearLayout.LayoutParams(-1, dp(44)).apply {
            bottomMargin = dp(4)
        })
        return slider
    }

    private fun matchWidth() = LinearLayout.LayoutParams(-1, -2)

    private fun formatSetting(value: Float) = String.format(java.util.Locale.ROOT, "%.1f", value)

    private fun beginGyroCalibration() {
        if (gyroSensor == null) {
            uiHaptics.error()
            Toast.makeText(this, "This phone does not provide a gyroscope.", Toast.LENGTH_LONG).show()
            return
        }
        uiHandler.removeCallbacks(finishGyroCalibration)
        gyroCalibrationSamples = 0
        gyroCalibrationSumX = 0.0
        gyroCalibrationSumY = 0.0
        gyroCalibrationSumZ = 0.0
        gyroCalibrationMoving = false
        gyroCalibrationActive = true
        stopRumble()
        updateGyroRegistration()
        Toast.makeText(this, "Keep the phone still while gyro aim calibrates.", Toast.LENGTH_LONG).show()
        uiHandler.postDelayed(finishGyroCalibration, 900L)
    }

    private fun slotPrefLabel(slot: Int): String = if (slot in 0..3) "Player ${slot + 1}" else "Auto"

    private fun gyroTargetLabel(target: GyroTarget): String = when (target) {
        GyroTarget.OFF -> "Off"
        GyroTarget.RIGHT_STICK -> "Aim (Right Stick)"
        GyroTarget.LEFT_STICK -> "Tilt Steering (Left Stick)"
    }

    private fun launchQrScanner() {
        if (scanningQr) return
        scanningQr = true
        val options = GmsBarcodeScannerOptions.Builder()
            .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
            .build()
        GmsBarcodeScanning.getClient(this, options).startScan()
            .addOnSuccessListener { barcode ->
                val contents = barcode.rawValue
                if (contents.isNullOrBlank()) {
                    showQrScannerError("The scanner returned no QR content.")
                } else {
                    connectFromQr(contents)
                }
            }
            .addOnFailureListener { error ->
                showQrScannerError(error.localizedMessage ?: error.javaClass.simpleName)
            }
            .addOnCompleteListener {
                scanningQr = false
            }
    }

    private fun showQrScannerError(detail: String) {
        if (isFinishing) return
        uiHaptics.error()
        MaterialAlertDialogBuilder(this)
            .setTitle("QR scanner unavailable")
            .setMessage("Google Play services could not scan the code: $detail\n\nYou can still pair manually.")
            .setPositiveButton("Manual pairing") { _, _ ->
                uiHaptics.confirm()
                showConnectDialog()
            }
            .setNegativeButton("Cancel") { _, _ -> uiHaptics.dismiss() }
            .showWithTouchHaptics()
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
            uiHaptics.confirm()
            startConnect(candidates, code)
        } catch (error: Exception) {
            uiHaptics.error()
            connectPill.text = error.message ?: "Invalid QR code"
        }
    }

    private fun startConnect(hostsSpec: String, code: String) {
        connectPill.text = "Connecting…"
        client.connect(hostsSpec, code)
    }

    override fun onPadInputChanged(buttonPressed: Boolean, isDragTick: Boolean) {
        client.notifyInputChanged()
        if (buttonPressed && touchHapticsEnabled && (!isDragTick || analogDragHaptics)) {
            triggerTouchTick(isDragTick)
        }
    }

    override fun onGyroHapticTick() {
        if (steeringHaptics) {
            triggerTouchTick(isDrag = true)
        }
    }

    override fun onStatus(text: String) = runOnUiThread {
        connectPill.text = text
    }

    override fun onWelcome(slot: Int, paired: Boolean) = runOnUiThread {
        connected = true
        pad.setConnected(true)
        connectDialog?.dismiss()
        connectPill.text = "P${slot + 1} · Live"
        uiHaptics.success()
        updateGyroRegistration()
    }

    override fun onRumble(low: Int, high: Int) {
        uiHandler.post { if (connected && inForeground) applyGameRumble(low, high) }
    }

    override fun onDisconnected(reason: String?) = runOnUiThread {
        val wasConnected = connected
        connected = false
        pad.setConnected(false)
        updateGyroRegistration()
        stopRumble()
        connectPill.text = if (reason.isNullOrBlank()) "Disconnected · Tap to connect" else reason.take(36)
        if (!reason.isNullOrBlank() && !isFinishing) {
            if (inForeground) uiHaptics.error()
            MaterialAlertDialogBuilder(this)
                .setTitle("Connection notice")
                .setMessage(reason)
                .setPositiveButton("Retry / Scan QR") { _, _ ->
                    uiHaptics.confirm()
                    showConnectDialog()
                }
                .setNegativeButton("OK") { _, _ -> uiHaptics.dismiss() }
                .showWithTouchHaptics()
        } else if (wasConnected && inForeground && !isFinishing) {
            uiHaptics.dismiss()
        }
    }

    private fun updateGyroRegistration() {
        val sm = sensorManager ?: return
        if (gyroTarget != GyroTarget.RIGHT_STICK && gyroCalibrationActive) {
            gyroCalibrationActive = false
            uiHandler.removeCallbacks(finishGyroCalibration)
        }
        sm.unregisterListener(this)
        steeringCenter = null
        motionFilter.reset()
        lastDisplayRotation = -1
        gravityX = 0f
        gravityY = 0f
        gravityZ = 0f
        pad.setGyroOffset(0f, 0f)
        val sensor = when (gyroTarget) {
            GyroTarget.OFF -> null
            GyroTarget.LEFT_STICK -> rotationSensor
            GyroTarget.RIGHT_STICK -> gyroSensor
        }
        if (inForeground && (connected || gyroCalibrationActive) && sensor != null) {
            sm.registerListener(this, sensor, 10_000, 0)
            if (gyroTarget == GyroTarget.RIGHT_STICK) {
                gravitySensor?.let { sm.registerListener(this, it, 20_000, 0) }
            }
        } else {
            pad.setGyroOffset(0f, 0f)
        }
    }

    override fun onSensorChanged(event: SensorEvent) {
        if (gyroTarget == GyroTarget.OFF || !inForeground) return
        if (event.sensor.type == Sensor.TYPE_GRAVITY) {
            gravityX = event.values[0]
            gravityY = event.values[1]
            gravityZ = event.values[2]
            return
        }
        @Suppress("DEPRECATION")
        val rot = if (Build.VERSION.SDK_INT >= 30) display?.rotation else windowManager.defaultDisplay?.rotation
        val displayRotation = rot ?: android.view.Surface.ROTATION_0
        if (displayRotation != lastDisplayRotation) {
            lastDisplayRotation = displayRotation
            steeringCenter = null
            motionFilter.reset()
        }
        if (!gyroCalibrationActive && (!connected || !pad.hasWindowFocus() || pad.editLayoutMode)) {
            motionFilter.reset()
            pad.setGyroOffset(0f, 0f)
            return
        }
        if (gyroTarget == GyroTarget.LEFT_STICK && event.sensor.type == rotationSensor?.type) {
            if (!connected) return
            SensorManager.getRotationMatrixFromVector(rotationMatrix, event.values)
            when (displayRotation) {
                android.view.Surface.ROTATION_90 ->
                    SensorManager.remapCoordinateSystem(rotationMatrix, SensorManager.AXIS_Y, SensorManager.AXIS_MINUS_X, screenMatrix)
                android.view.Surface.ROTATION_180 ->
                    SensorManager.remapCoordinateSystem(rotationMatrix, SensorManager.AXIS_MINUS_X, SensorManager.AXIS_MINUS_Y, screenMatrix)
                android.view.Surface.ROTATION_270 ->
                    SensorManager.remapCoordinateSystem(rotationMatrix, SensorManager.AXIS_MINUS_Y, SensorManager.AXIS_X, screenMatrix)
                else -> rotationMatrix.copyInto(screenMatrix)
            }
            SensorManager.getOrientation(screenMatrix, orientation)

            val roll = orientation[2]
            val center = steeringCenter
            if (center == null) {
                steeringCenter = roll
                return
            }
            val delta = atan2(sin(roll - center), cos(roll - center))
            val deadzoneRadians = Math.toRadians(1.5).toFloat()
            val rangeRadians = Math.toRadians((35f / steeringSensitivity.coerceAtLeast(0.5f)).toDouble()).toFloat()
            val magnitude = abs(delta)
            val steer = if (magnitude <= deadzoneRadians) 0f else {
                val normalized = ((magnitude - deadzoneRadians) / (rangeRadians - deadzoneRadians))
                    .coerceIn(0f, 1f)
                delta.signValue() * normalized.pow(1.2f)
            }
            val smoothed = motionFilter.update(StickVector(steer, 0f), event.timestamp, 24f)
            pad.setGyroOffset(smoothed.x, 0f)
        } else if (gyroTarget == GyroTarget.RIGHT_STICK && event.sensor.type == Sensor.TYPE_GYROSCOPE) {
            if (gyroCalibrationActive) {
                if (hypot(hypot(event.values[0], event.values[1]), event.values[2]) > 0.10f) gyroCalibrationMoving = true
                gyroCalibrationSumX += event.values[0]
                gyroCalibrationSumY += event.values[1]
                gyroCalibrationSumZ += event.values[2]
                gyroCalibrationSamples++
                return
            }
            if (!connected) return
            if (gyroWhileTrigger && pad.snapshot().leftTrigger == 0) {
                motionFilter.reset()
                pad.setGyroOffset(0f, 0f)
                return
            }
            val (screenX, screenY) = remapToScreenAxes(
                event.values[0] - gyroBiasX,
                event.values[1] - gyroBiasY,
                displayRotation,
            )
            // Gyro angular velocity about screen Y is yaw; about screen X is pitch.
            val (_, upY) = remapToScreenAxes(gravityX, gravityY, displayRotation)
            val upLength = hypot(upY, gravityZ)
            val yawRate = if (gravityAlignedAim && upLength > 2f) {
                (screenY * upY + (event.values[2] - gyroBiasZ) * gravityZ) / upLength
            } else screenY
            val yaw = -yawRate * (if (invertYaw) -1f else 1f)
            val pitch = screenX * (if (invertPitch) -1f else 1f)
            val target = InputTuning.aim(yaw, pitch, gyroSensitivity, gyroNoise, gyroResponse)
            val smooth = motionFilter.update(target, event.timestamp, gyroSmoothing)
            val output = InputTuning.radial(smooth.x, smooth.y, 0.002f, 1f, gyroFloor)
            pad.setGyroOffset(output.x, output.y)
        }
    }

    private fun remapToScreenAxes(x: Float, y: Float, rotation: Int): Pair<Float, Float> = when (rotation) {
        android.view.Surface.ROTATION_90 -> y to -x
        android.view.Surface.ROTATION_180 -> -x to -y
        android.view.Surface.ROTATION_270 -> -y to x
        else -> x to y
    }

    private fun Float.signValue(): Float = when {
        this > 0f -> 1f
        this < 0f -> -1f
        else -> 0f
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}

    private fun applyGameRumble(low: Int, high: Int) {
        if (!rumbleEnabled || gyroCalibrationActive) return
        val amplitude = InputTuning.rumbleAmplitude(low, high, rumbleStrength, rumbleMix, rumbleBoost)
        if (amplitude == 0) {
            if (lastRumbleAmp != 0) stopRumble()
            return
        }
        // The host refreshes held motor state. Stop if the link stops refreshing it.
        uiHandler.removeCallbacks(rumbleAutoStop)
        uiHandler.postDelayed(rumbleAutoStop, 1500L)
        targetRumbleAmp = amplitude
        uiHandler.removeCallbacks(updateRumbleMotor)
        if (lastRumbleAmp == amplitude) return
        val elapsed = SystemClock.elapsedRealtime() - lastRumbleUpdateAt
        if (lastRumbleAmp != 0 && elapsed < 32L && abs(lastRumbleAmp - amplitude) < 40) {
            uiHandler.postDelayed(updateRumbleMotor, 32L - elapsed)
        } else {
            updateGameMotor(amplitude)
        }
    }

    private fun updateGameMotor(amplitude: Int) {
        if (amplitude == 0 || amplitude == lastRumbleAmp) return
        val motor = vibrator()
        if (!motor.hasVibrator()) return
        val effect = if (motor.hasAmplitudeControl()) {
            VibrationEffect.createWaveform(longArrayOf(0L, 100L), intArrayOf(0, amplitude), 1)
        } else {
            // Hardware without amplitude control approximates intensity with duty cycle.
            val on = (100L * amplitude / 255).coerceIn(12L, 100L)
            if (on == 100L) VibrationEffect.createWaveform(longArrayOf(0L, 100L), 1)
            else VibrationEffect.createWaveform(longArrayOf(0L, on, 100L - on), 1)
        }
        lastRumbleAmp = amplitude
        lastRumbleUpdateAt = SystemClock.elapsedRealtime()
        vibrateEffect(effect, game = true)
    }

    private fun testRumble() {
        val motor = vibrator()
        if (!motor.hasVibrator()) {
            uiHaptics.error()
            Toast.makeText(this, "This phone does not support vibration.", Toast.LENGTH_SHORT).show()
            return
        }
        if (lastRumbleAmp != 0) return
        val amplitude = InputTuning.rumbleAmplitude(45000, 36000, rumbleStrength, rumbleMix, rumbleBoost)
        if (amplitude == 0) {
            uiHaptics.error()
            Toast.makeText(this, "Increase rumble strength to test vibration.", Toast.LENGTH_SHORT).show()
            return
        }
        val effect = VibrationEffect.createOneShot(280L, if (motor.hasAmplitudeControl()) amplitude else VibrationEffect.DEFAULT_AMPLITUDE)
        vibrateEffect(effect, game = true)
    }

    private fun triggerTouchTick(isDrag: Boolean = false) {
        if (lastRumbleAmp != 0 || gyroCalibrationActive) return
        val motor = vibrator()
        if (!motor.hasVibrator()) return
        val scale = touchHapticStrength.coerceIn(0.25f, 1.0f)
        val duration = if (maxHapticsEnabled) {
            if (isDrag) (20f * scale).toLong().coerceIn(10L, 22L)
            else (36f * scale).toLong().coerceIn(18L, 38L)
        } else {
            if (isDrag) (12f * scale).toLong().coerceIn(7L, 14L)
            else (20f * scale).toLong().coerceIn(10L, 22L)
        }
        val amp = if (motor.hasAmplitudeControl()) {
            val peak = if (maxHapticsEnabled) (if (isDrag) 180 else 255) else (if (isDrag) 65 else 130)
            (peak * scale).toInt().coerceIn(1, 255)
        } else {
            VibrationEffect.DEFAULT_AMPLITUDE
        }
        vibrateEffect(VibrationEffect.createOneShot(duration, amp))
    }

    private fun vibrateEffect(effect: VibrationEffect, game: Boolean = false) {
        val motor = vibrator()
        if (!motor.hasVibrator()) return
        if (Build.VERSION.SDK_INT >= 33) {
            val usage = if (game) VibrationAttributes.USAGE_MEDIA else VibrationAttributes.USAGE_TOUCH
            val attrs = VibrationAttributes.Builder()
                .setUsage(usage)
                .build()
            motor.vibrate(effect, attrs)
        } else {
            @Suppress("DEPRECATION")
            val audioUsage = if (game) AudioAttributes.USAGE_GAME else AudioAttributes.USAGE_ASSISTANCE_SONIFICATION
            @Suppress("DEPRECATION")
            val audioAttrs = AudioAttributes.Builder()
                .setUsage(audioUsage)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build()
            @Suppress("DEPRECATION")
            motor.vibrate(effect, audioAttrs)
        }
    }

    private fun stopRumble() {
        uiHandler.removeCallbacks(rumbleAutoStop)
        uiHandler.removeCallbacks(updateRumbleMotor)
        vibrator().cancel()
        lastRumbleAmp = 0
        targetRumbleAmp = 0
        lastRumbleUpdateAt = 0L
    }

    private fun vibrator(): Vibrator = if (Build.VERSION.SDK_INT >= 31) {
        getSystemService(VibratorManager::class.java).defaultVibrator
    } else {
        @Suppress("DEPRECATION")
        getSystemService(Vibrator::class.java)
    }

    override fun onResume() {
        super.onResume()
        inForeground = true
        applyFullscreen()
        updateGyroRegistration()
    }

    override fun onStop() {
        inForeground = false
        motionFilter.reset()
        pad.setGyroOffset(0f, 0f)
        stopRumble()
        uiHandler.removeCallbacks(finishGyroCalibration)
        gyroCalibrationActive = false
        sensorManager?.unregisterListener(this)
        if (!scanningQr) {
            client.disconnect()
        }
        super.onStop()
    }
}

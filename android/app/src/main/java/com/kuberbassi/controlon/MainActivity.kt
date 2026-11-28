package com.kuberbassi.controlon

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView

class MainActivity : Activity(), ControllerClient.Listener {
    private lateinit var hostField: EditText
    private lateinit var pairingField: EditText
    private lateinit var status: TextView
    private lateinit var connectButton: Button
    private lateinit var hapticsButton: Button
    private lateinit var client: ControllerClient
    private lateinit var pairingStore: PairingStore
    private lateinit var pad: ControllerPadView
    private var connected = false
    private var hapticsEnabled = true
    private var lastHapticAt = 0L
    private var lastHapticAmplitude = -1

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = (View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
            View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION)

        pairingStore = PairingStore(this)
        hapticsEnabled = getPreferences(Context.MODE_PRIVATE).getBoolean("haptics", true)
        pad = ControllerPadView(this)
        client = ControllerClient(pairingStore, pad, this)
        setContentView(buildLayout())
    }

    private fun buildLayout(): View {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.rgb(23, 35, 30))
            setPadding(dp(10), dp(6), dp(10), dp(4))
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        hostField = EditText(this).apply {
            hint = "PC address"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            setSingleLine()
            setTextColor(Color.WHITE)
            setHintTextColor(Color.rgb(137, 155, 144))
            setText(getPreferences(Context.MODE_PRIVATE).getString("host", ""))
            textSize = 15f
            setPadding(dp(12), 0, dp(8), 0)
            setBackgroundColor(Color.rgb(35, 50, 42))
        }
        pairingField = EditText(this).apply {
            hint = "One-time pair code"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS
            setSingleLine()
            setTextColor(Color.WHITE)
            setHintTextColor(Color.rgb(137, 155, 144))
            textSize = 14f
            setPadding(dp(12), 0, dp(8), 0)
            setBackgroundColor(Color.rgb(35, 50, 42))
            if (pairingStore.deviceSecret() != null) visibility = View.GONE
        }
        connectButton = Button(this).apply {
            text = "Connect"
            isAllCaps = false
            textSize = 14f
            setOnClickListener {
                if (connected) {
                    client.disconnect()
                    return@setOnClickListener
                }
                val host = hostField.text.toString().trim()
                if (host.isBlank()) {
                    onStatus("Enter the PC address shown in ControlON.")
                    return@setOnClickListener
                }
                getPreferences(Context.MODE_PRIVATE).edit().putString("host", host).apply()
                connectButton.isEnabled = false
                status.text = "Connecting securely…"
                client.connect(host, pairingField.text.toString())
            }
        }
        hapticsButton = Button(this).apply {
            isAllCaps = false
            textSize = 12f
            setOnClickListener {
                hapticsEnabled = !hapticsEnabled
                getPreferences(Context.MODE_PRIVATE).edit().putBoolean("haptics", hapticsEnabled).apply()
                updateHapticsButton()
                if (!hapticsEnabled) vibrator().cancel()
            }
        }
        bar.addView(hostField, LinearLayout.LayoutParams(0, dp(48), 1.1f).apply { marginEnd = dp(6) })
        bar.addView(pairingField, LinearLayout.LayoutParams(0, dp(48), 1.35f).apply { marginEnd = dp(6) })
        bar.addView(connectButton, LinearLayout.LayoutParams(dp(106), dp(48)).apply { marginEnd = dp(4) })
        bar.addView(hapticsButton, LinearLayout.LayoutParams(dp(92), dp(48)))

        status = TextView(this).apply {
            text = "Ready · Enter your PC address"
            setTextColor(Color.rgb(184, 201, 190))
            textSize = 13f
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(6), 0, 0, 0)
        }
        root.addView(bar, LinearLayout.LayoutParams(-1, dp(54)))
        root.addView(status, LinearLayout.LayoutParams(-1, dp(30)))
        root.addView(pad, LinearLayout.LayoutParams(-1, 0, 1f))
        updateHapticsButton()
        return root
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private fun updateHapticsButton() {
        if (::hapticsButton.isInitialized) hapticsButton.text = if (hapticsEnabled) "Haptics on" else "Haptics off"
    }

    override fun onStatus(text: String) = runOnUiThread {
        status.text = text
        connectButton.isEnabled = true
    }

    override fun onWelcome(slot: Int, paired: Boolean) = runOnUiThread {
        connected = true
        connectButton.isEnabled = true
        connectButton.text = "Disconnect"
        pairingField.visibility = View.GONE
        pairingField.text.clear()
        status.text = "Player ${slot + 1} · Securely connected"
    }

    override fun onRumble(low: Int, high: Int) {
        if (!hapticsEnabled) return
        val now = SystemClock.elapsedRealtime()
        if (now - lastHapticAt < 18) return
        val strongest = maxOf(low, high).coerceIn(0, 65535)
        if (strongest < 900) {
            if (lastHapticAmplitude != 0) vibrator().cancel()
            lastHapticAmplitude = 0
            return
        }
        val amplitude = (strongest * 255 / 65535).coerceIn(1, 255)
        if (kotlin.math.abs(amplitude - lastHapticAmplitude) < 5) return
        lastHapticAmplitude = amplitude
        lastHapticAt = now
        val duration = (12 + (low * 20 / 65535)).coerceIn(12, 32).toLong()
        val effectAmplitude = if (vibrator().hasAmplitudeControl()) amplitude else VibrationEffect.DEFAULT_AMPLITUDE
        vibrator().vibrate(VibrationEffect.createOneShot(duration, effectAmplitude))
    }

    private fun vibrator(): Vibrator = if (Build.VERSION.SDK_INT >= 31) {
        getSystemService(VibratorManager::class.java).defaultVibrator
    } else {
        @Suppress("DEPRECATION")
        getSystemService(Vibrator::class.java)
    }

    override fun onDisconnected(reason: String?) = runOnUiThread {
        connected = false
        connectButton.isEnabled = true
        connectButton.text = "Connect"
        if (pairingStore.deviceSecret() != null) pairingField.visibility = View.GONE
        status.text = reason?.let { "Disconnected · $it" } ?: "Not connected"
        vibrator().cancel()
        lastHapticAmplitude = 0
    }

    override fun onStop() {
        client.disconnect()
        vibrator().cancel()
        super.onStop()
    }
}

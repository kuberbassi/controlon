package com.kuberbassi.controlon

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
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
    private lateinit var client: ControllerClient
    private lateinit var pad: ControllerPadView
    private var lastHapticAt = 0L

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = (View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
            View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION)

        setContentView(buildLayout())
        pad = padRef
        client = ControllerClient(PairingStore(this), pad, this)
    }
    private lateinit var padRef: ControllerPadView

    private fun buildLayout(): View {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.rgb(23, 35, 30))
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(12), dp(7), dp(12), dp(7))
        }
        hostField = EditText(this).apply {
            hint = "PC address"
            setSingleLine()
            setTextColor(Color.WHITE)
            setHintTextColor(Color.LTGRAY)
            setText(getPreferences(Context.MODE_PRIVATE).getString("host", "127.0.0.1"))
            textSize = 14f
        }
        pairingField = EditText(this).apply {
            hint = "Pair code (first time)"
            setSingleLine()
            setTextColor(Color.WHITE)
            setHintTextColor(Color.LTGRAY)
            textSize = 14f
        }
        status = TextView(this).apply {
            text = "Not connected"
            setTextColor(Color.rgb(172, 192, 180))
            textSize = 12f
            gravity = Gravity.CENTER_VERTICAL
        }
        val connect = Button(this).apply {
            text = "Connect"
            setOnClickListener {
                getPreferences(Context.MODE_PRIVATE).edit().putString("host", hostField.text.toString()).apply()
                status.text = "Connecting…"
                client.connect(hostField.text.toString(), pairingField.text.toString())
            }
        }
        bar.addView(hostField, LinearLayout.LayoutParams(0, dp(46), 1.2f))
        bar.addView(pairingField, LinearLayout.LayoutParams(0, dp(46), 1.6f))
        bar.addView(connect, LinearLayout.LayoutParams(dp(108), dp(46)))
        bar.addView(status, LinearLayout.LayoutParams(dp(170), dp(46)))
        padRef = ControllerPadView(this)
        root.addView(bar, LinearLayout.LayoutParams(-1, dp(60)))
        root.addView(padRef, LinearLayout.LayoutParams(-1, 0, 1f))
        return root
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    override fun onStatus(text: String) = runOnUiThread { status.text = text }

    override fun onWelcome(slot: Int, paired: Boolean) = runOnUiThread {
        status.text = "Player ${slot + 1} connected"
        pairingField.text.clear()
    }

    override fun onRumble(low: Int, high: Int) {
        val now = System.currentTimeMillis()
        if (now - lastHapticAt < 38) return
        lastHapticAt = now
        val lowAmplitude = (low / 257).coerceIn(0, 255)
        val highAmplitude = (high / 257).coerceIn(0, 255)
        if (maxOf(lowAmplitude, highAmplitude) < 8) return
        val vibrator = if (Build.VERSION.SDK_INT >= 31) {
            getSystemService(VibratorManager::class.java).defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            getSystemService(Vibrator::class.java)
        }
        if (vibrator.hasVibrator()) {
            vibrator.vibrate(VibrationEffect.createWaveform(
                longArrayOf(0, 18, 12, 18),
                intArrayOf(0, lowAmplitude, 0, highAmplitude),
                -1,
            ))
        }
    }

    override fun onDisconnected(reason: String?) = runOnUiThread {
        status.text = reason?.let { "Disconnected: $it" } ?: "Not connected"
    }

    override fun onStop() {
        client.disconnect()
        super.onStop()
    }
}

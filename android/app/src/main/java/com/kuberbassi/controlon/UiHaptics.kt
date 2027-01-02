package com.kuberbassi.controlon

import android.content.Context
import android.media.AudioAttributes
import android.os.Build
import android.os.SystemClock
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager

/**
 * Precision Linear Resonant Actuator (LRA) haptic engine for non-gamepad UI feedback.
 * Uses Android 11+ VibrationEffect.Composition hardware primitives, Android 13+
 * VibrationAttributes.USAGE_TOUCH, and safe fallbacks down to API 26.
 *
 * Gamepad input/rumble haptics remain completely separate in MainActivity/ControllerPadView.
 */
internal class UiHaptics(
    context: Context,
    private val isEnabled: () -> Boolean = { true },
    private val strength: () -> Float = { 1.0f },
    private val boost: () -> Boolean = { false },
) {
    private val vibrator: Vibrator? = runCatching {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val manager = context.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
            manager?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
    }.getOrNull()

    private val hasVibrator: Boolean = runCatching { vibrator?.hasVibrator() == true }.getOrDefault(false)

    private val hasAmplitudeControl: Boolean = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        runCatching { vibrator?.hasAmplitudeControl() == true }.getOrDefault(false)
    } else {
        false
    }

    private val supportsComposition: Boolean = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
        runCatching {
            vibrator?.areAllPrimitivesSupported(
                VibrationEffect.Composition.PRIMITIVE_TICK,
                VibrationEffect.Composition.PRIMITIVE_CLICK,
            ) == true
        }.getOrDefault(false)

    private val supportsLowTick: Boolean = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
        runCatching {
            vibrator?.areAllPrimitivesSupported(VibrationEffect.Composition.PRIMITIVE_LOW_TICK) == true
        }.getOrDefault(false)

    private val supportsThud: Boolean = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
        runCatching {
            vibrator?.areAllPrimitivesSupported(VibrationEffect.Composition.PRIMITIVE_THUD) == true
        }.getOrDefault(false)

    private val touchVibrationAttributes: VibrationAttributes? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        VibrationAttributes.Builder()
            .setUsage(VibrationAttributes.USAGE_TOUCH)
            .build()
    } else {
        null
    }

    @Suppress("DEPRECATION")
    private val legacyTouchAttributes: AudioAttributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()

    private var lastTickMs: Long = 0L

    /** Ultra-crisp slider/step/micro-detent (throttled at 24ms to prevent motor muddiness). */
    fun tick() {
        if (!canPlay()) return
        val now = SystemClock.elapsedRealtime()
        if (now - lastTickMs < 24L) return
        lastTickMs = now

        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && supportsLowTick -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_LOW_TICK, scaled(0.52f))
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && supportsComposition -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, scaled(0.45f))
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q -> {
                play(VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK))
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                playOneShot(durationMs = 8L, baseAmplitude = 110)
            }
            else -> playLegacy(8L)
        }
    }

    /** Crisp light tap for standard buttons, pills, menu opens, and links. */
    fun tap() {
        if (!canPlay()) return
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && supportsComposition -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, scaled(0.62f))
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q -> {
                play(VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK))
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                playOneShot(durationMs = 12L, baseAmplitude = 150)
            }
            else -> playLegacy(12L)
        }
    }

    /** Magnetic tactile detent for switches, slot/mode selections, and section toggles. */
    fun snap() {
        if (!canPlay()) return
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && supportsComposition -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, scaled(0.74f))
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q -> {
                play(VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK))
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                playOneShot(durationMs = 16L, baseAmplitude = 190)
            }
            else -> playLegacy(16L)
        }
    }

    /** Authoritative confirmation for primary CTAs, QR launch, submit, reset, and Done. */
    fun confirm() {
        if (!canPlay()) return
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && supportsComposition -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, scaled(0.92f))
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q -> {
                play(VibrationEffect.createPredefined(VibrationEffect.EFFECT_HEAVY_CLICK))
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                playOneShot(durationMs = 24L, baseAmplitude = 235)
            }
            else -> playLegacy(24L)
        }
    }

    /** Rising double-pulse for successful connection, calibration, or up-to-date/install state. */
    fun success() {
        if (!canPlay()) return
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && supportsComposition -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, scaled(0.55f), 0)
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, scaled(0.95f), 48)
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                playWaveform(
                    timings = longArrayOf(0L, 12L, 42L, 20L),
                    amplitudes = intArrayOf(0, amp(160), 0, amp(240)),
                )
            }
            else -> playLegacy(32L)
        }
    }

    /** Descending grounded double-pulse for validation errors, connection failures, and unavailable actions. */
    fun error() {
        if (!canPlay()) return
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && supportsThud -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, scaled(0.85f), 0)
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_THUD, scaled(0.95f), 55)
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && supportsComposition -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, scaled(0.90f), 0)
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, scaled(0.55f), 58)
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                playWaveform(
                    timings = longArrayOf(0L, 20L, 45L, 28L),
                    amplitudes = intArrayOf(0, amp(220), 0, amp(150)),
                )
            }
            else -> playLegacy(40L)
        }
    }

    /** Soft grounded pulse for back navigation, dismissals, cancels, and disconnects. */
    fun dismiss() {
        if (!canPlay()) return
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && supportsThud -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_THUD, scaled(0.55f))
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && supportsComposition -> {
                play(
                    VibrationEffect.startComposition()
                        .addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, scaled(0.45f))
                        .compose(),
                )
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q -> {
                play(VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK))
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                playOneShot(durationMs = 10L, baseAmplitude = 105)
            }
            else -> playLegacy(10L)
        }
    }

    private fun canPlay(): Boolean = hasVibrator && vibrator != null && runCatching { isEnabled() }.getOrDefault(false)

    private fun scaled(base: Float): Float {
        val userScale = runCatching { strength() }.getOrDefault(1.0f).coerceIn(0.25f, 1.0f)
        val boostFactor = if (runCatching { boost() }.getOrDefault(false)) 1.15f else 1.0f
        return (base * (0.45f + 0.55f * userScale) * boostFactor).coerceIn(0.18f, 1.0f)
    }

    private fun amp(base: Int): Int {
        val userScale = runCatching { strength() }.getOrDefault(1.0f).coerceIn(0.25f, 1.0f)
        val boostFactor = if (runCatching { boost() }.getOrDefault(false)) 1.15f else 1.0f
        return (base * (0.45f + 0.55f * userScale) * boostFactor).toInt().coerceIn(1, 255)
    }

    private fun playOneShot(durationMs: Long, baseAmplitude: Int) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val amplitude = if (hasAmplitudeControl) amp(baseAmplitude) else VibrationEffect.DEFAULT_AMPLITUDE
        play(VibrationEffect.createOneShot(durationMs, amplitude))
    }

    private fun playWaveform(timings: LongArray, amplitudes: IntArray) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val effect = if (hasAmplitudeControl) {
            VibrationEffect.createWaveform(timings, amplitudes, -1)
        } else {
            VibrationEffect.createWaveform(timings, -1)
        }
        play(effect)
    }

    private fun play(effect: VibrationEffect) {
        val v = vibrator ?: return
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && touchVibrationAttributes != null) {
                v.vibrate(effect, touchVibrationAttributes)
            } else {
                @Suppress("DEPRECATION")
                v.vibrate(effect, legacyTouchAttributes)
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun playLegacy(durationMs: Long) {
        val v = vibrator ?: return
        runCatching { v.vibrate(durationMs) }
    }
}

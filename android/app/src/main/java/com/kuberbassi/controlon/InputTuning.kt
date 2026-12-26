package com.kuberbassi.controlon

import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.pow
import kotlin.math.roundToInt

internal data class StickVector(val x: Float, val y: Float)

internal object InputTuning {
    fun radial(x: Float, y: Float, deadzone: Float, curve: Float, floor: Float = 0f): StickVector {
        val magnitude = hypot(x, y)
        if (!magnitude.isFinite() || magnitude <= maxOf(deadzone, 0.00001f)) return StickVector(0f, 0f)
        val normalized = ((magnitude - deadzone) / (1f - deadzone)).coerceIn(0f, 1f)
        val response = floor + (1f - floor) * normalized.pow(curve)
        return StickVector(x / magnitude * response, y / magnitude * response)
    }

    fun aim(yaw: Float, pitch: Float, sensitivity: Float, noise: Float, curve: Float): StickVector {
        val scale = sensitivity / 4f
        return radial(yaw * scale, pitch * scale, (noise * scale).coerceAtMost(0.25f), curve)
    }

    fun rumbleAmplitude(low: Int, high: Int, strength: Float, highMix: Float, boost: Boolean): Int {
        val l = low.coerceIn(0, 65535) / 65535f
        val h = high.coerceIn(0, 65535) / 65535f
        // Preserve both channels on a single actuator, even when just one is active.
        val weightedLow = l * (1f - highMix * 0.5f)
        val weightedHigh = h * (0.5f + highMix * 0.5f)
        val combined = hypot(weightedLow, weightedHigh).coerceIn(0f, 1f)
        val shaped = if (boost) combined.pow(0.65f) else combined
        return (shaped * strength * 255f).roundToInt().coerceIn(0, 255)
    }
}

/** Time-based smoothing that stays steady at low speed and catches up during fast turns. */
internal class MotionFilter {
    private var value = StickVector(0f, 0f)
    private var timestamp = 0L

    fun reset() {
        value = StickVector(0f, 0f)
        timestamp = 0L
    }

    fun update(target: StickVector, time: Long, smoothingMs: Float): StickVector {
        val elapsed = if (timestamp == 0L) 10f else ((time - timestamp) / 1_000_000f).coerceIn(1f, 100f)
        timestamp = time
        val change = hypot(target.x - value.x, target.y - value.y)
        val settle = if (target.x == 0f && target.y == 0f) 5f else smoothingMs / (1f + change * 5f)
        val alpha = elapsed / (settle + elapsed)
        value = StickVector(
            (value.x + (target.x - value.x) * alpha).let { if (target.x == 0f && abs(it) < 0.002f) 0f else it },
            (value.y + (target.y - value.y) * alpha).let { if (target.y == 0f && abs(it) < 0.002f) 0f else it },
        )
        return value
    }
}

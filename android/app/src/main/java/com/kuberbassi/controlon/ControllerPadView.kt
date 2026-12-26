package com.kuberbassi.controlon

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

data class PadState(
    val buttons: Int = 0,
    val leftX: Short = 0,
    val leftY: Short = 0,
    val rightX: Short = 0,
    val rightY: Short = 0,
    val leftTrigger: Int = 0,
    val rightTrigger: Int = 0,
)

enum class GyroTarget { OFF, RIGHT_STICK, LEFT_STICK }

private object PadPalette {
    val backgroundTop = Color.rgb(42, 34, 56)
    val backgroundMiddle = Color.rgb(26, 22, 34)
    val backgroundBottom = Color.rgb(16, 14, 21)
    val surface = Color.rgb(26, 22, 34)
    val surfaceRaised = Color.rgb(48, 38, 63)
    val surfacePressed = Color.rgb(64, 52, 81)
    val accent = Color.rgb(194, 165, 255)
    val accentBright = Color.rgb(215, 195, 255)
    val accentMuted = Color.rgb(128, 97, 186)
    val outline = Color.rgb(91, 70, 119)
    val guide = Color.rgb(61, 40, 95)
}

/**
 * High-contrast ControlON touch gamepad:
 *  - LT/RT top-left/right; LB/RB directly beneath them
 *  - Circular disc D-pad (hybrid: looks like D-pad, acts like joystick + sends digital bits)
 *  - Floating analog sticks with deadzone/curve
 *  - Full-intensity haptic feedback
 *  - ControlON logo in center guide button
 *  - Glossy ABXY with depth
 *  - Screen-relative gyro input with deadzone and response tuning
 */
class ControllerPadView(context: Context) : View(context) {
    interface Listener {
        fun onPadInputChanged(buttonPressed: Boolean, isDragTick: Boolean = false)
        fun onGyroHapticTick() {}
    }

    var listener: Listener? = null

    // Feel settings
    var deadzone: Float = 0.03f
    var stickCurve: Float = 1.0f
    var floatingStick: Boolean = false
    var gyroTarget: GyroTarget = GyroTarget.OFF
    var analogTriggers: Boolean = false
    var gyroHapticsEnabled: Boolean = false
    var maxHapticsEnabled: Boolean = true

    // Layout edit mode
    var editLayoutMode: Boolean = false
        set(value) {
            field = value
            if (value) {
                clearActiveControls()
                selectedGroup = -1
            } else {
                draggingGroup = -1
                selectedGroup = -1
            }
            invalidate()
        }

    private val prefs = context.getSharedPreferences("controlon_pad_layout", Context.MODE_PRIVATE)
    private val layoutGroupLabels = arrayOf("Shoulders", "Center buttons", "D-pad", "Left stick", "Right stick", "Face buttons")
    private var groupOffsets = FloatArray(12) // [dx, dy] * 6 groups
    private var groupScales = FloatArray(6) { 1f }
    private var draggingGroup = -1
    private var selectedGroup = -1
    private var dragStartX = 0f
    private var dragStartY = 0f
    private var dragOrigDx = 0f
    private var dragOrigDy = 0f

    private var gyroX = 0f
    private var gyroY = 0f

    // Disc D-pad analog state (for smooth disc visuals)
    private var discDpadX = 0f
    private var discDpadY = 0f

    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER }
    private val boldTypeface = Typeface.create("sans-serif-black", Typeface.BOLD)
    private val medTypeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
    private var bgShader: Shader? = null
    private var idleShader: Shader? = null
    private var auroraShader: Shader? = null
    private var secondaryAuroraShader: Shader? = null
    private val auroraPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val auroraPath = Path()
    private val secondaryAuroraPath = Path()
    private val doodleDrawable = context.getDrawable(R.drawable.controller_doodle)?.mutate()
    private var isConnected = false
    private val auroraFrame = object : Runnable {
        override fun run() {
            if (!isConnected || !isAttachedToWindow) return
            invalidate()
            postDelayed(this, 80L)
        }
    }
    private val tempRect = RectF()
    private val controlonPath = Path()

    private val active = HashMap<Int, PointerControl>(10)
    private var leftX = 0f
    private var leftY = 0f
    private var rightX = 0f
    private var rightY = 0f
    private var leftOriginX = 0f
    private var leftOriginY = 0f
    private var rightOriginX = 0f
    private var rightOriginY = 0f
    private var leftTrigger = 0
    private var rightTrigger = 0
    private var lastReportedButtons = 0
    private var pendingPressHaptic = false
    private var pendingDragHaptic = false
    private var lastLeftStickTickX = 0f
    private var lastLeftStickTickY = 0f
    private var lastRightStickTickX = 0f
    private var lastRightStickTickY = 0f
    private var lastLeftTriggerBucket = 0
    private var lastRightTriggerBucket = 0
    private var lastAnalogTickAt = 0L
    private var lastGyroHapticXZone = 0
    private var lastGyroHapticYZone = 0
    private var lastGyroHapticAt = 0L

    private enum class Kind { BUTTON, DISC_DPAD, ABXY, LEFT_STICK, RIGHT_STICK, LEFT_TRIGGER, RIGHT_TRIGGER }
    private data class PointerControl(var kind: Kind, var bit: Int = 0)

    private data class PadGeometry(
        val w: Float,
        val h: Float,
        // Triggers: top-left / top-right
        val ltRect: RectF,
        val rtRect: RectF,
        // Bumpers: directly below triggers
        val lbRect: RectF,
        val rbRect: RectF,
        // Center cluster
        val guideX: Float,
        val guideY: Float,
        val guideRadius: Float,
        val menuX: Float,
        val menuY: Float,
        val viewX: Float,
        val viewY: Float,
        val lsX: Float,
        val lsY: Float,
        val rsX: Float,
        val rsY: Float,
        val centerBoxHalf: Float,
        // Disc D-pad
        val dpadX: Float,
        val dpadY: Float,
        val dpadRadius: Float,
        // Analog sticks
        val leftStickX: Float,
        val leftStickY: Float,
        val leftStickRadius: Float,
        val rightStickX: Float,
        val rightStickY: Float,
        val rightStickRadius: Float,
        // Face buttons
        val faceX: Float,
        val faceY: Float,
        val faceRadius: Float,
    )

    init { loadLayoutPrefs() }

    fun setConnected(connected: Boolean) {
        if (isConnected == connected) return
        isConnected = connected
        if (!connected) {
            lastGyroHapticXZone = 0
            lastGyroHapticYZone = 0
        }
        removeCallbacks(auroraFrame)
        if (connected && isAttachedToWindow) post(auroraFrame)
        invalidate()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (isConnected) post(auroraFrame)
    }

    @Synchronized
    fun setGyroOffset(x: Float, y: Float) {
        val nextX = x.coerceIn(-1f, 1f)
        val nextY = y.coerceIn(-1f, 1f)
        if (axis(nextX) == axis(gyroX) && axis(nextY) == axis(gyroY)) return
        if (isConnected && gyroTarget == GyroTarget.LEFT_STICK && gyroHapticsEnabled) {
            val xZone = gyroHapticZone(nextX)
            val yZone = gyroHapticZone(nextY)
            val enteredBand = (xZone != lastGyroHapticXZone && xZone != 0) ||
                (yZone != lastGyroHapticYZone && yZone != 0)
            val now = SystemClock.elapsedRealtime()
            if (enteredBand && now - lastGyroHapticAt >= 120L) {
                listener?.onGyroHapticTick()
                lastGyroHapticAt = now
            }
            lastGyroHapticXZone = xZone
            lastGyroHapticYZone = yZone
        } else {
            lastGyroHapticXZone = 0
            lastGyroHapticYZone = 0
        }
        gyroX = nextX
        gyroY = nextY
        listener?.onPadInputChanged(false)
        postInvalidateOnAnimation()
    }

    private fun gyroHapticZone(value: Float): Int {
        val magnitude = abs(value)
        if (magnitude < 0.18f) return 0
        val band = (((magnitude - 0.18f) / 0.22f).toInt() + 1).coerceIn(1, 4)
        return if (value < 0f) -band else band
    }

    fun resetCustomLayout() {
        groupOffsets.fill(0f); groupScales.fill(1f)
        saveLayoutPrefs(); invalidate()
    }

    fun adjustSelectedGroupScale(delta: Float) {
        if (selectedGroup in 0..5) {
            groupScales[selectedGroup] = (groupScales[selectedGroup] + delta).coerceIn(0.75f, 1.4f)
            saveLayoutPrefs(); invalidate()
        }
    }

    private fun loadLayoutPrefs() {
        for (i in 0 until 6) {
            groupOffsets[i * 2] = prefs.getFloat("dx_$i", 0f)
            groupOffsets[i * 2 + 1] = prefs.getFloat("dy_$i", 0f)
            groupScales[i] = prefs.getFloat("sc_$i", 1f).coerceIn(0.75f, 1.4f)
        }
    }

    private fun saveLayoutPrefs() {
        val ed = prefs.edit()
        for (i in 0 until 6) {
            ed.putFloat("dx_$i", groupOffsets[i * 2])
            ed.putFloat("dy_$i", groupOffsets[i * 2 + 1])
            ed.putFloat("sc_$i", groupScales[i])
        }
        ed.apply()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        bgShader = RadialGradient(
            w * 0.50f, h * 0.40f, max(w, h) * 0.75f,
            intArrayOf(PadPalette.backgroundTop, PadPalette.backgroundMiddle, PadPalette.backgroundBottom),
            floatArrayOf(0f, 0.52f, 1f),
            Shader.TileMode.CLAMP,
        )
        idleShader = LinearGradient(
            0f, 0f, w.toFloat(), h.toFloat(),
            intArrayOf(0xffffffff.toInt(), 0xfff8f5ff.toInt(), 0xffeee8f8.toInt()),
            floatArrayOf(0f, 0.58f, 1f),
            Shader.TileMode.CLAMP,
        )
        auroraShader = LinearGradient(
            0f, 0f, w.toFloat(), h.toFloat(),
            intArrayOf(0x2d9d72ff, 0x557a4bd0, 0x2b5e37b2, 0x005e37b2),
            floatArrayOf(0f, 0.38f, 0.76f, 1f),
            Shader.TileMode.CLAMP,
        )
        secondaryAuroraShader = LinearGradient(
            w.toFloat(), 0f, 0f, h.toFloat(),
            intArrayOf(0x226c43b5, 0x3e9b65e8, 0x205d39a8, 0x005d39a8),
            floatArrayOf(0f, 0.42f, 0.78f, 1f),
            Shader.TileMode.CLAMP,
        )
    }

    @Synchronized
    fun snapshot(): PadState {
        var buttons = 0
        for (c in active.values) buttons = buttons or c.bit
        val leftCombined = InputTuning.radial(
            leftX + if (gyroTarget == GyroTarget.LEFT_STICK) gyroX else 0f,
            leftY + if (gyroTarget == GyroTarget.LEFT_STICK) gyroY else 0f, 0f, 1f,
        )
        val lx = leftCombined.x
        val ly = leftCombined.y
        val rightCombined = InputTuning.radial(
            rightX + if (gyroTarget == GyroTarget.RIGHT_STICK) gyroX else 0f,
            rightY + if (gyroTarget == GyroTarget.RIGHT_STICK) gyroY else 0f, 0f, 1f,
        )
        val rx = rightCombined.x
        val ry = rightCombined.y
        return PadState(
            buttons = buttons,
            leftX = axis(lx), leftY = axis(ly),
            rightX = axis(rx), rightY = axis(ry),
            leftTrigger = leftTrigger, rightTrigger = rightTrigger,
        )
    }

    private fun axis(value: Float): Short {
        if (abs(value) < 0.0005f) return 0
        val scale = if (value < 0f) 32768f else 32767f
        return kotlin.math.round(value.coerceIn(-1f, 1f) * scale).toInt().toShort()
    }

    private fun geometry(): PadGeometry {
        val w = width.toFloat().coerceAtLeast(1f)
        val h = height.toFloat().coerceAtLeast(1f)
        // Group 0: shoulders; 1: center; 2: dpad; 3: leftStick; 4: rightStick; 5: abxy
        val shS = groupScales[0]; val shDx = groupOffsets[0] * w; val shDy = groupOffsets[1] * h
        val cS = groupScales[1]; val cDx = groupOffsets[2] * w; val cDy = groupOffsets[3] * h
        val dpS = groupScales[2]; val dpDx = groupOffsets[4] * w; val dpDy = groupOffsets[5] * h
        val lsS = groupScales[3]; val lsDx = groupOffsets[6] * w; val lsDy = groupOffsets[7] * h
        val rsS = groupScales[4]; val rsDx = groupOffsets[8] * w; val rsDy = groupOffsets[9] * h
        val abS = groupScales[5]; val abDx = groupOffsets[10] * w; val abDy = groupOffsets[11] * h

        val trigTop = h * 0.022f + shDy
        val trigH = h * 0.175f * shS
        val trigW = w * 0.168f * shS
        val bumpH = h * 0.148f * shS

        // LT left-side, RT right-side
        val ltLeft = w * 0.012f + shDx
        val rtRight = w * 0.988f + shDx
        val ltRect = RectF(ltLeft, trigTop, ltLeft + trigW, trigTop + trigH)
        val rtRect = RectF(rtRight - trigW, trigTop, rtRight, trigTop + trigH)
        // LB directly below LT, RB directly below RT
        val bumpTop = trigTop + trigH + h * 0.012f
        val lbRect = RectF(ltLeft, bumpTop, ltLeft + trigW, bumpTop + bumpH)
        val rbRect = RectF(rtRight - trigW, bumpTop, rtRight, bumpTop + bumpH)

        return PadGeometry(
            w = w, h = h,
            ltRect = ltRect, rtRect = rtRect,
            lbRect = lbRect, rbRect = rbRect,
            guideX = w * 0.500f + cDx,
            guideY = h * 0.155f + cDy,
            guideRadius = min(h * 0.072f, w * 0.038f) * cS,
            menuX = w * 0.405f + cDx,
            menuY = h * 0.300f + cDy,
            viewX = w * 0.595f + cDx,
            viewY = h * 0.300f + cDy,
            lsX = w * 0.405f + cDx,
            lsY = h * 0.480f + cDy,
            rsX = w * 0.595f + cDx,
            rsY = h * 0.480f + cDy,
            centerBoxHalf = min(h * 0.084f, w * 0.045f) * cS,
            dpadX = w * 0.148f + dpDx,
            dpadY = h * 0.420f + dpDy,
            dpadRadius = min(h * 0.148f, w * 0.078f) * dpS,
            leftStickX = w * 0.172f + lsDx,
            leftStickY = h * 0.750f + lsDy,
            leftStickRadius = min(h * 0.168f, w * 0.090f) * lsS,
            rightStickX = w * 0.510f + rsDx,
            rightStickY = h * 0.800f + rsDy,
            rightStickRadius = min(h * 0.168f, w * 0.090f) * rsS,
            faceX = w * 0.838f + abDx,
            faceY = h * 0.620f + abDy,
            faceRadius = min(h * 0.096f, w * 0.051f) * abS,
        )
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val g = geometry()

        drawBackground(canvas, g.w, g.h)

        // Triggers and bumpers
        drawTrigger(canvas, g.ltRect, leftTrigger, "LT")
        drawTrigger(canvas, g.rtRect, rightTrigger, "RT")
        drawBumper(canvas, g.lbRect, "LB", BIT_LB)
        drawBumper(canvas, g.rbRect, "RB", BIT_RB)

        // Center cluster
        drawGuide(canvas, g.guideX, g.guideY, g.guideRadius)
        drawCenterCircleButton(canvas, g.menuX, g.menuY, g.centerBoxHalf, BIT_START, isMenuIcon = true)
        drawCenterCircleButton(canvas, g.viewX, g.viewY, g.centerBoxHalf, BIT_BACK, isViewIcon = true)
        drawCenterCircleButton(canvas, g.lsX, g.lsY, g.centerBoxHalf, BIT_LS, label = "LS")
        drawCenterCircleButton(canvas, g.rsX, g.rsY, g.centerBoxHalf, BIT_RS, label = "RS")

        // Disc D-pad
        drawDiscDpad(canvas, g.dpadX, g.dpadY, g.dpadRadius)

        // Analog sticks
        val leftCombinedDisplay = InputTuning.radial(
            leftX + if (gyroTarget == GyroTarget.LEFT_STICK) gyroX else 0f,
            leftY + if (gyroTarget == GyroTarget.LEFT_STICK) gyroY else 0f, 0f, 1f,
        )
        val lxDisp = leftCombinedDisplay.x
        val lyDisp = leftCombinedDisplay.y
        val rightCombinedDisplay = InputTuning.radial(
            rightX + if (gyroTarget == GyroTarget.RIGHT_STICK) gyroX else 0f,
            rightY + if (gyroTarget == GyroTarget.RIGHT_STICK) gyroY else 0f, 0f, 1f,
        )
        val rxDisp = rightCombinedDisplay.x
        val ryDisp = rightCombinedDisplay.y
        drawStick(canvas, g.leftStickX, g.leftStickY, g.leftStickRadius, lxDisp, lyDisp, isPressed(BIT_LS))
        drawStick(canvas, g.rightStickX, g.rightStickY, g.rightStickRadius, rxDisp, ryDisp, isPressed(BIT_RS))

        // Face buttons
        drawFaceButtons(canvas, g.faceX, g.faceY, g.faceRadius)

        if (editLayoutMode) {
            drawEditSelection(canvas, g)
            paint.color = 0x44c2a5ff
            textPaint.color = PadPalette.accentBright
            textPaint.textSize = min(g.h * 0.034f, 20f * resources.displayMetrics.density)
            textPaint.typeface = medTypeface
            val hint = if (selectedGroup in 0..5) {
                "LAYOUT EDIT | ${layoutGroupLabels[selectedGroup]} · ${(groupScales[selectedGroup] * 100f).toInt()}%"
            } else {
                "LAYOUT EDIT | Tap a group to select · drag to move · resize"
            }
            canvas.drawText(hint, g.w * 0.5f, g.h * 0.962f, textPaint)
        }
    }

    private fun drawBackground(canvas: Canvas, width: Float, height: Float) {
        paint.alpha = 255
        paint.shader = if (isConnected) bgShader else idleShader
        canvas.drawRect(0f, 0f, width, height, paint)
        paint.shader = null

        if (isConnected) drawAurora(canvas, width, height)
        drawDoodles(canvas, width, height)
    }

    private fun drawAurora(canvas: Canvas, width: Float, height: Float) {
        val phase = SystemClock.uptimeMillis() / 5_000.0
        val sway = sin(phase).toFloat()
        val drift = cos(phase * 0.73).toFloat()

        auroraPath.reset()
        auroraPath.moveTo(0f, height * (0.18f + 0.05f * sway))
        auroraPath.cubicTo(
            width * 0.19f, height * (0.02f + 0.06f * drift),
            width * 0.36f, height * (0.53f + 0.05f * sway),
            width * 0.58f, height * (0.24f + 0.05f * drift),
        )
        auroraPath.cubicTo(
            width * 0.79f, height * (0.01f + 0.05f * sway),
            width * 0.91f, height * (0.46f + 0.05f * drift),
            width, height * (0.20f + 0.04f * sway),
        )
        auroraPath.lineTo(width, height * 0.59f)
        auroraPath.cubicTo(
            width * 0.80f, height * 0.83f,
            width * 0.65f, height * (0.35f + 0.04f * sway),
            width * 0.43f, height * 0.68f,
        )
        auroraPath.cubicTo(
            width * 0.22f, height * 0.91f,
            width * 0.09f, height * (0.55f + 0.04f * drift),
            0f, height * 0.80f,
        )
        auroraPath.close()

        secondaryAuroraPath.reset()
        secondaryAuroraPath.moveTo(0f, height * (0.68f + 0.03f * drift))
        secondaryAuroraPath.cubicTo(
            width * 0.22f, height * 0.46f,
            width * 0.41f, height * (0.90f + 0.03f * sway),
            width * 0.64f, height * 0.61f,
        )
        secondaryAuroraPath.cubicTo(
            width * 0.81f, height * 0.41f,
            width * 0.92f, height * (0.76f + 0.03f * drift),
            width, height * 0.53f,
        )
        secondaryAuroraPath.lineTo(width, height)
        secondaryAuroraPath.lineTo(0f, height)
        secondaryAuroraPath.close()

        auroraPaint.shader = auroraShader
        canvas.drawPath(auroraPath, auroraPaint)
        auroraPaint.shader = secondaryAuroraShader
        canvas.drawPath(secondaryAuroraPath, auroraPaint)
        auroraPaint.shader = null
    }

    private fun drawDoodles(canvas: Canvas, width: Float, height: Float) {
        val size = min(width, height) * 0.16f
        val alpha = if (isConnected) 62 else 48
        drawDoodle(canvas, width * 0.31f, height * 0.49f, size, -12f, alpha)
        drawDoodle(canvas, width * 0.70f, height * 0.47f, size * 0.88f, 14f, alpha)
        drawDoodle(canvas, width * 0.50f, height * 0.87f, size * 0.72f, -7f, alpha)
    }

    private fun drawDoodle(canvas: Canvas, centerX: Float, centerY: Float, size: Float, rotation: Float, alpha: Int) {
        val drawable = doodleDrawable ?: return
        val halfSize = size / 2f
        canvas.save()
        canvas.rotate(rotation, centerX, centerY)
        drawable.alpha = alpha
        drawable.setBounds(
            (centerX - halfSize).toInt(),
            (centerY - halfSize).toInt(),
            (centerX + halfSize).toInt(),
            (centerY + halfSize).toInt(),
        )
        drawable.draw(canvas)
        canvas.restore()
    }

    private fun isPressed(bit: Int): Boolean {
        for (c in active.values) if ((c.bit and bit) != 0) return true
        return false
    }

    private fun drawTrigger(canvas: Canvas, rect: RectF, value: Int, label: String) {
        val r = rect.height() * 0.22f
        paint.color = if (value > 0) PadPalette.surfaceRaised else PadPalette.surface
        canvas.drawRoundRect(rect, r, r, paint)
        if (value > 0) {
            val frac = (value / 65535f).coerceIn(0f, 1f)
            paint.color = 0x55c2a5ff
            tempRect.set(rect.left + 2f, rect.bottom - (rect.height() - 4f) * frac, rect.right - 2f, rect.bottom - 2f)
            canvas.drawRoundRect(tempRect, r * 0.75f, r * 0.75f, paint)
        }
        strokePaint.color = if (value > 0) PadPalette.accent else PadPalette.outline
        strokePaint.strokeWidth = max(2f, rect.height() * 0.025f)
        canvas.drawRoundRect(rect, r, r, strokePaint)
        drawPillBadge(canvas, rect.centerX(), rect.centerY(), rect.width() * 0.38f, rect.height() * 0.44f, label, value > 0)
    }

    private fun drawBumper(canvas: Canvas, rect: RectF, label: String, bit: Int) {
        val pressed = isPressed(bit)
        val r = rect.height() * 0.24f
        paint.color = if (pressed) PadPalette.surfaceRaised else PadPalette.surface
        canvas.drawRoundRect(rect, r, r, paint)
        strokePaint.color = if (pressed) PadPalette.accent else PadPalette.outline
        strokePaint.strokeWidth = max(2f, rect.height() * 0.025f)
        canvas.drawRoundRect(rect, r, r, strokePaint)
        drawPillBadge(canvas, rect.centerX(), rect.centerY(), rect.width() * 0.38f, rect.height() * 0.46f, label, pressed)
    }

    private fun drawPillBadge(canvas: Canvas, cx: Float, cy: Float, w: Float, h: Float, text: String, active: Boolean) {
        tempRect.set(cx - w / 2, cy - h / 2, cx + w / 2, cy + h / 2)
        paint.color = if (active) PadPalette.surfaceRaised else PadPalette.backgroundBottom
        canvas.drawRoundRect(tempRect, h * 0.20f, h * 0.20f, paint)
        textPaint.color = if (active) PadPalette.accentBright else 0xfff5f0fa.toInt()
        textPaint.textSize = h * 0.57f
        textPaint.typeface = medTypeface
        canvas.drawText(text, cx, cy + textPaint.textSize * 0.35f, textPaint)
    }

    /** ControlON mark in the system button. */
    private fun drawGuide(canvas: Canvas, cx: Float, cy: Float, radius: Float) {
        val pressed = isPressed(BIT_GUIDE)
        val half = radius * 1.40f
        tempRect.set(cx - half, cy - half, cx + half, cy + half)
        paint.color = PadPalette.surface
        canvas.drawRoundRect(tempRect, half * 0.36f, half * 0.36f, paint)
        strokePaint.color = if (pressed) PadPalette.accentBright else PadPalette.outline
        strokePaint.strokeWidth = max(2f, radius * 0.045f)
        canvas.drawRoundRect(tempRect, half * 0.36f, half * 0.36f, strokePaint)

        paint.color = if (pressed) 0xff7754b3.toInt() else PadPalette.guide
        canvas.drawCircle(cx, cy, radius * 0.92f, paint)

        paint.color = 0x30ffffff
        tempRect.set(cx - radius * 0.7f, cy - radius * 0.82f, cx + radius * 0.7f, cy + radius * 0.1f)
        canvas.drawArc(tempRect, 195f, 150f, false, paint)

        strokePaint.color = Color.WHITE
        strokePaint.strokeCap = Paint.Cap.ROUND
        strokePaint.strokeWidth = radius * 0.16f
        tempRect.set(cx - radius * 0.5f, cy - radius * 0.5f, cx + radius * 0.5f, cy + radius * 0.5f)
        canvas.drawArc(tempRect, 55f, 250f, false, strokePaint)
        paint.color = PadPalette.accentBright
        controlonPath.reset()
        controlonPath.moveTo(cx - radius * 0.12f, cy - radius * 0.25f)
        controlonPath.lineTo(cx + radius * 0.34f, cy)
        controlonPath.lineTo(cx - radius * 0.12f, cy + radius * 0.25f)
        controlonPath.close()
        canvas.drawPath(controlonPath, paint)
        strokePaint.strokeCap = Paint.Cap.BUTT
    }

    private fun drawCenterCircleButton(
        canvas: Canvas, cx: Float, cy: Float, half: Float, bit: Int,
        label: String? = null, isMenuIcon: Boolean = false, isViewIcon: Boolean = false,
    ) {
        val pressed = isPressed(bit)
        tempRect.set(cx - half, cy - half, cx + half, cy + half)
        paint.color = PadPalette.surface
        canvas.drawRoundRect(tempRect, half * 0.36f, half * 0.36f, paint)
        strokePaint.color = if (pressed) PadPalette.accent else PadPalette.outline
        strokePaint.strokeWidth = max(2f, half * 0.045f)
        canvas.drawRoundRect(tempRect, half * 0.36f, half * 0.36f, strokePaint)

        val cr = half * 0.72f
        paint.shader = LinearGradient(
            cx, cy - cr, cx, cy + cr,
            if (pressed) 0xff3b4956.toInt() else 0xff2b333a.toInt(),
            if (pressed) 0xff16212b.toInt() else 0xff07090b.toInt(),
            Shader.TileMode.CLAMP,
        )
        canvas.drawCircle(cx, cy, cr, paint)
        paint.shader = null
        paint.color = 0x38ffffff
        canvas.drawArc(RectF(cx - cr * 0.72f, cy - cr * 0.85f, cx + cr * 0.72f, cy + cr * 0.15f), 195f, 150f, false, paint)

        when {
            label != null -> {
                textPaint.color = if (pressed) PadPalette.accentBright else 0xfff3f7f8.toInt()
                textPaint.textSize = cr * 0.76f
                textPaint.typeface = boldTypeface
                canvas.drawText(label, cx, cy + textPaint.textSize * 0.35f, textPaint)
            }
            isMenuIcon -> {
                // ≡ three horizontal lines
                paint.color = Color.WHITE
                val lw = cr * 0.44f; val lh = max(2f, cr * 0.11f)
                for (dy in floatArrayOf(-cr * 0.26f, 0f, cr * 0.26f))
                    canvas.drawRoundRect(RectF(cx - lw, cy + dy - lh / 2, cx + lw, cy + dy + lh / 2), lh, lh, paint)
            }
            isViewIcon -> {
                // Two overlapping squares
                strokePaint.color = Color.WHITE
                strokePaint.strokeWidth = max(2f, cr * 0.11f)
                val s = cr * 0.30f
                canvas.drawRect(cx - s * 1.05f, cy - s * 1.05f, cx + s * 0.25f, cy + s * 0.25f, strokePaint)
                paint.color = 0xff12161a.toInt()
                canvas.drawRect(cx - s * 0.25f, cy - s * 0.25f, cx + s * 1.05f, cy + s * 1.05f, paint)
                canvas.drawRect(cx - s * 0.25f, cy - s * 0.25f, cx + s * 1.05f, cy + s * 1.05f, strokePaint)
            }
        }
    }

    /**
     * Circular disc D-pad: looks like a 4-section disc (like Switch Pro), acts as both:
     *  - Digital: fires BIT_DPAD_* bits based on 8-way sector
     *  - Analog thumb indicator: smooth glow dot that follows the touch direction within disc
     */
    private fun drawDiscDpad(canvas: Canvas, cx: Float, cy: Float, radius: Float) {
        val dpadBits = currentDpadBits()
        val up = (dpadBits and BIT_DPAD_UP) != 0
        val down = (dpadBits and BIT_DPAD_DOWN) != 0
        val left = (dpadBits and BIT_DPAD_LEFT) != 0
        val right = (dpadBits and BIT_DPAD_RIGHT) != 0

        // Outer disc
        paint.color = PadPalette.surface
        canvas.drawCircle(cx, cy, radius, paint)
        strokePaint.color = PadPalette.outline
        strokePaint.strokeWidth = max(2f, radius * 0.028f)
        canvas.drawCircle(cx, cy, radius, strokePaint)

        // Inner dividers (cross lines creating 4 sectors)
        val divW = max(2f, radius * 0.045f)
        strokePaint.color = 0xff251d34.toInt()
        strokePaint.strokeWidth = divW
        canvas.drawLine(cx - radius, cy, cx + radius, cy, strokePaint)
        canvas.drawLine(cx, cy - radius, cx, cy + radius, strokePaint)

        // Sector highlights on press
        fun sectorArc(startAngle: Float, pressed: Boolean) {
            paint.color = if (pressed) PadPalette.surfacePressed else 0xff251d34.toInt()
            tempRect.set(cx - radius * 0.98f, cy - radius * 0.98f, cx + radius * 0.98f, cy + radius * 0.98f)
            canvas.drawArc(tempRect, startAngle + 5f, 80f, true, paint)
        }
        sectorArc(-90f - 45f, up)   // Up
        sectorArc(90f - 45f, down)  // Down
        sectorArc(180f - 45f, left) // Left
        sectorArc(0f - 45f, right)  // Right

        // Active sector glow
        fun sectorGlow(startAngle: Float, pressed: Boolean) {
            if (!pressed) return
            paint.color = 0x22c2a5ff
            tempRect.set(cx - radius * 0.95f, cy - radius * 0.95f, cx + radius * 0.95f, cy + radius * 0.95f)
            canvas.drawArc(tempRect, startAngle + 5f, 80f, true, paint)
        }
        sectorGlow(-90f - 45f, up)
        sectorGlow(90f - 45f, down)
        sectorGlow(180f - 45f, left)
        sectorGlow(0f - 45f, right)

        // Arrow labels in each quadrant
        val arrowR = radius * 0.56f
        fun arrowAt(angle: Double, bit: Int) {
            val ax = cx + (arrowR * cos(Math.toRadians(angle))).toFloat()
            val ay = cy + (arrowR * sin(Math.toRadians(angle))).toFloat()
            val pr = (dpadBits and bit) != 0
            paint.color = if (pr) PadPalette.accentBright else PadPalette.accentMuted
            val s = radius * 0.14f
            val path = Path()
            when (bit) {
                BIT_DPAD_UP -> { path.moveTo(ax, ay - s); path.lineTo(ax + s, ay + s * 0.6f); path.lineTo(ax - s, ay + s * 0.6f) }
                BIT_DPAD_DOWN -> { path.moveTo(ax, ay + s); path.lineTo(ax + s, ay - s * 0.6f); path.lineTo(ax - s, ay - s * 0.6f) }
                BIT_DPAD_LEFT -> { path.moveTo(ax - s, ay); path.lineTo(ax + s * 0.6f, ay - s); path.lineTo(ax + s * 0.6f, ay + s) }
                else -> { path.moveTo(ax + s, ay); path.lineTo(ax - s * 0.6f, ay - s); path.lineTo(ax - s * 0.6f, ay + s) }
            }
            path.close()
            canvas.drawPath(path, paint)
        }
        arrowAt(-90.0, BIT_DPAD_UP)
        arrowAt(90.0, BIT_DPAD_DOWN)
        arrowAt(180.0, BIT_DPAD_LEFT)
        arrowAt(0.0, BIT_DPAD_RIGHT)

        // Centre dot
        paint.color = 0xff251d34.toInt()
        canvas.drawCircle(cx, cy, radius * 0.14f, paint)
        strokePaint.color = PadPalette.outline
        strokePaint.strokeWidth = max(1.5f, radius * 0.022f)
        canvas.drawCircle(cx, cy, radius * 0.14f, strokePaint)

        // Smooth thumb indicator dot if actively pressed
        if (dpadBits != 0) {
            val tx = cx + discDpadX * radius * 0.60f
            val ty = cy - discDpadY * radius * 0.60f
            paint.color = 0x55c2a5ff
            canvas.drawCircle(tx, ty, radius * 0.20f, paint)
            paint.color = PadPalette.accent
            canvas.drawCircle(tx, ty, radius * 0.11f, paint)
        }

        // Cyan ring outline when any direction pressed
        if (dpadBits != 0) {
            strokePaint.color = PadPalette.accent
            strokePaint.strokeWidth = max(2f, radius * 0.028f)
            canvas.drawCircle(cx, cy, radius, strokePaint)
        }
    }

    private fun currentDpadBits(): Int {
        for (c in active.values) if (c.kind == Kind.DISC_DPAD) return c.bit
        return 0
    }

    private fun drawStick(canvas: Canvas, cx: Float, cy: Float, radius: Float, x: Float, y: Float, clicked: Boolean) {
        // Dark well
        paint.color = PadPalette.backgroundBottom
        canvas.drawCircle(cx, cy, radius, paint)

        // Concentric ring guides
        for (i in 1..2) {
            strokePaint.color = 0x185b4677
            strokePaint.strokeWidth = max(1f, radius * 0.015f)
            canvas.drawCircle(cx, cy, radius * (0.4f + i * 0.26f), strokePaint)
        }

        // Outer ring
        strokePaint.color = if (clicked || x != 0f || y != 0f) PadPalette.accentBright else PadPalette.accentMuted
        strokePaint.strokeWidth = max(2.5f, radius * 0.038f)
        canvas.drawCircle(cx, cy, radius, strokePaint)

        // Inner glow when tilted
        if (x != 0f || y != 0f) {
            paint.color = 0x1ec2a5ff
            canvas.drawCircle(cx, cy, radius * 0.92f, paint)
        }

        // Thumb cap with shadow
        val travel = radius * 0.60f
        val tx = cx + x * travel
        val ty = cy - y * travel
        val capR = radius * 0.36f
        paint.color = 0x33c2a5ff
        canvas.drawCircle(tx, ty, capR * 1.24f, paint)
        paint.color = if (clicked) PadPalette.accentBright else PadPalette.accent
        canvas.drawCircle(tx, ty, capR, paint)
        // Rim highlight
        paint.color = 0x50ffffff
        tempRect.set(tx - capR * 0.65f, ty - capR * 0.78f, tx + capR * 0.65f, ty)
        canvas.drawArc(tempRect, 200f, 140f, false, paint)
    }

    private fun drawFaceButtons(canvas: Canvas, cx: Float, cy: Float, radius: Float) {
        val spacing = radius * 1.90f
        drawFace(canvas, cx, cy - spacing, "Y", BIT_Y, radius, 0xfff8ea00.toInt(), 0xffa89600.toInt())
        drawFace(canvas, cx - spacing, cy, "X", BIT_X, radius, 0xff3060ff.toInt(), 0xff1030b0.toInt())
        drawFace(canvas, cx + spacing, cy, "B", BIT_B, radius, 0xffff2222.toInt(), 0xffb00a0a.toInt())
        drawFace(canvas, cx, cy + spacing, "A", BIT_A, radius, 0xff22e832.toInt(), 0xff0a9818.toInt())
    }

    private fun drawFace(canvas: Canvas, cx: Float, cy: Float, label: String, bit: Int, radius: Float, topColor: Int, botColor: Int) {
        val pressed = isPressed(bit)
        val box = radius * 1.26f
        tempRect.set(cx - box, cy - box, cx + box, cy + box)
        // Dark backdrop with rounded square
        paint.color = if (pressed) PadPalette.surfacePressed else PadPalette.surface
        canvas.drawRoundRect(tempRect, box * 0.34f, box * 0.34f, paint)
        // Rim
        strokePaint.color = if (pressed) PadPalette.accent else PadPalette.outline
        strokePaint.strokeWidth = max(2f, radius * 0.045f)
        canvas.drawRoundRect(tempRect, box * 0.34f, box * 0.34f, strokePaint)

        val r = if (pressed) radius * 0.90f else radius * 0.98f
        // Drop shadow
        paint.color = 0x66000000
        canvas.drawCircle(cx, cy + r * 0.09f, r * 1.04f, paint)
        // Main color
        paint.color = topColor
        canvas.drawCircle(cx, cy, r, paint)
        // Lower depth shade
        paint.color = botColor
        tempRect.set(cx - r, cy - r, cx + r, cy + r)
        canvas.drawArc(tempRect, 15f, 150f, false, paint)
        // Press overlay
        if (pressed) { paint.color = 0x40ffffff; canvas.drawCircle(cx, cy, r, paint) }
        // Rim highlight (top-left arc)
        paint.color = 0x40ffffff
        tempRect.set(cx - r * 0.72f, cy - r * 0.86f, cx + r * 0.72f, cy + r * 0.1f)
        canvas.drawArc(tempRect, 195f, 150f, false, paint)

        // Letter
        textPaint.typeface = boldTypeface
        textPaint.textSize = r * 1.08f
        textPaint.color = 0x55000000
        canvas.drawText(label, cx, cy + textPaint.textSize * 0.36f + 2f, textPaint)
        textPaint.color = if (pressed) 0xffffffff.toInt() else 0xddffffff.toInt()
        canvas.drawText(label, cx, cy + textPaint.textSize * 0.35f, textPaint)
    }

    // ── Hit testing ──────────────────────────────────────────────────────────

    private fun controlAt(x: Float, y: Float, g: PadGeometry): PointerControl? {
        if (g.ltRect.contains(x, y)) return PointerControl(Kind.LEFT_TRIGGER)
        if (g.rtRect.contains(x, y)) return PointerControl(Kind.RIGHT_TRIGGER)
        // Bumpers have expanded hit area (fingers rest near edge)
        val lbHit = RectF(g.lbRect.left - g.lbRect.width() * 0.1f, g.lbRect.top, g.lbRect.right + g.lbRect.width() * 0.1f, g.lbRect.bottom)
        val rbHit = RectF(g.rbRect.left - g.rbRect.width() * 0.1f, g.rbRect.top, g.rbRect.right + g.rbRect.width() * 0.1f, g.rbRect.bottom)
        if (lbHit.contains(x, y)) return PointerControl(Kind.BUTTON, BIT_LB)
        if (rbHit.contains(x, y)) return PointerControl(Kind.BUTTON, BIT_RB)

        if (hypot(x - g.guideX, y - g.guideY) <= g.guideRadius * 1.48f) return PointerControl(Kind.BUTTON, BIT_GUIDE)
        val ch = g.centerBoxHalf * 1.18f
        if (abs(x - g.menuX) <= ch && abs(y - g.menuY) <= ch) return PointerControl(Kind.BUTTON, BIT_START)
        if (abs(x - g.viewX) <= ch && abs(y - g.viewY) <= ch) return PointerControl(Kind.BUTTON, BIT_BACK)
        if (abs(x - g.lsX) <= ch && abs(y - g.lsY) <= ch) return PointerControl(Kind.BUTTON, BIT_LS)
        if (abs(x - g.rsX) <= ch && abs(y - g.rsY) <= ch) return PointerControl(Kind.BUTTON, BIT_RS)

        if (hypot(x - g.leftStickX, y - g.leftStickY) <= g.leftStickRadius * 1.26f)
            return PointerControl(Kind.LEFT_STICK, 0)
        if (hypot(x - g.rightStickX, y - g.rightStickY) <= g.rightStickRadius * 1.26f)
            return PointerControl(Kind.RIGHT_STICK, 0)

        val dpadDist = hypot(x - g.dpadX, y - g.dpadY)
        if (dpadDist <= g.dpadRadius * 1.08f) {
            return PointerControl(Kind.DISC_DPAD)
        }

        val faceBits = faceBitsAt(x, y, g)
        if (faceBits != 0) return PointerControl(Kind.ABXY, faceBits)

        return null
    }

    private fun discDpadBitsAt(x: Float, y: Float, g: PadGeometry): Int {
        val dx = x - g.dpadX
        val dy = y - g.dpadY
        val dist = hypot(dx, dy)
        if (dist < g.dpadRadius * 0.10f) {
            discDpadX = 0f
            discDpadY = 0f
            return 0
        }
        val angleDeg = Math.toDegrees(atan2(-dy.toDouble(), dx.toDouble()))
        // Store normalized analog values for thumb indicator
        val norm = min(dist / g.dpadRadius, 1f)
        val angleRad = atan2(-dy, dx)
        discDpadX = cos(angleRad) * norm
        discDpadY = sin(angleRad) * norm
        // 8-way digital
        var bits = 0
        if (angleDeg in 22.5..157.5) bits = bits or BIT_DPAD_UP
        if (angleDeg in -157.5..-22.5) bits = bits or BIT_DPAD_DOWN
        if (angleDeg >= 112.5 || angleDeg <= -112.5) bits = bits or BIT_DPAD_LEFT
        if (angleDeg in -67.5..67.5) bits = bits or BIT_DPAD_RIGHT
        return bits
    }

    private fun faceBitsAt(x: Float, y: Float, g: PadGeometry): Int {
        val spacing = g.faceRadius * 1.90f
        val hit = g.faceRadius * 1.32f
        var bits = 0
        if (hypot(x - g.faceX, y - (g.faceY - spacing)) <= hit) bits = bits or BIT_Y
        if (hypot(x - (g.faceX - spacing), y - g.faceY) <= hit) bits = bits or BIT_X
        if (hypot(x - (g.faceX + spacing), y - g.faceY) <= hit) bits = bits or BIT_B
        if (hypot(x - g.faceX, y - (g.faceY + spacing)) <= hit) bits = bits or BIT_A
        // Inter-button chord fill
        if (bits == 0 && hypot(x - g.faceX, y - g.faceY) <= spacing * 1.28f) {
            if (y < g.faceY - g.faceRadius * 0.44f) bits = bits or BIT_Y
            if (y > g.faceY + g.faceRadius * 0.44f) bits = bits or BIT_A
            if (x < g.faceX - g.faceRadius * 0.44f) bits = bits or BIT_X
            if (x > g.faceX + g.faceRadius * 0.44f) bits = bits or BIT_B
        }
        return bits
    }

    private fun groupAt(x: Float, y: Float, g: PadGeometry): Int {
        if (y < g.h * 0.38f && (x < g.w * 0.26f || x > g.w * 0.74f)) return 0 // shoulders
        if (x in (g.w * 0.33f)..(g.w * 0.67f) && y < g.h * 0.60f) return 1 // center
        if (hypot(x - g.dpadX, y - g.dpadY) <= g.dpadRadius * 1.3f) return 2 // dpad
        if (hypot(x - g.leftStickX, y - g.leftStickY) <= g.leftStickRadius * 1.28f) return 3
        if (hypot(x - g.rightStickX, y - g.rightStickY) <= g.rightStickRadius * 1.28f) return 4
        if (hypot(x - g.faceX, y - g.faceY) <= g.faceRadius * 3.1f) return 5
        return -1
    }

    private fun drawEditSelection(canvas: Canvas, g: PadGeometry) {
        if (selectedGroup !in 0..5) return
        strokePaint.shader = null
        strokePaint.color = PadPalette.accentBright
        strokePaint.strokeWidth = max(2f, min(g.w, g.h) * 0.0035f)
        strokePaint.style = Paint.Style.STROKE
        val padding = max(4f, min(g.w, g.h) * 0.008f)
        when (selectedGroup) {
            0 -> {
                drawEditRect(canvas, g.ltRect, padding)
                drawEditRect(canvas, g.rtRect, padding)
                drawEditRect(canvas, g.lbRect, padding)
                drawEditRect(canvas, g.rbRect, padding)
            }
            1 -> {
                tempRect.set(g.w * 0.31f, g.h * 0.03f, g.w * 0.69f, g.h * 0.60f)
                canvas.drawRoundRect(tempRect, padding * 2f, padding * 2f, strokePaint)
            }
            2 -> canvas.drawCircle(g.dpadX, g.dpadY, g.dpadRadius * 1.35f, strokePaint)
            3 -> canvas.drawCircle(g.leftStickX, g.leftStickY, g.leftStickRadius * 1.35f, strokePaint)
            4 -> canvas.drawCircle(g.rightStickX, g.rightStickY, g.rightStickRadius * 1.35f, strokePaint)
            5 -> canvas.drawCircle(g.faceX, g.faceY, g.faceRadius * 3.15f, strokePaint)
        }
    }

    private fun drawEditRect(canvas: Canvas, rect: RectF, padding: Float) {
        tempRect.set(
            rect.left - padding,
            rect.top - padding,
            rect.right + padding,
            rect.bottom + padding,
        )
        canvas.drawRoundRect(tempRect, padding * 2f, padding * 2f, strokePaint)
    }

    // ── Touch handling ────────────────────────────────────────────────────────

    @Synchronized
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val g = geometry()
        if (editLayoutMode) {
            handleEditTouch(event, g)
            return true
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val index = event.actionIndex
                val id = event.getPointerId(index)
                val px = event.getX(index); val py = event.getY(index)
                val control = controlAt(px, py, g)
                if (control != null && (control.kind !in setOf(
                        Kind.LEFT_STICK,
                        Kind.RIGHT_STICK,
                        Kind.LEFT_TRIGGER,
                        Kind.RIGHT_TRIGGER,
                        Kind.DISC_DPAD,
                    ) ||
                            active.values.none { it.kind == control.kind })) {
                    active[id] = control
                    if (control.kind == Kind.LEFT_STICK) {
                        leftOriginX = if (floatingStick) px else g.leftStickX
                        leftOriginY = if (floatingStick) py else g.leftStickY
                        pendingPressHaptic = true
                    } else if (control.kind == Kind.RIGHT_STICK) {
                        rightOriginX = if (floatingStick) px else g.rightStickX
                        rightOriginY = if (floatingStick) py else g.rightStickY
                        pendingPressHaptic = true
                    } else if (control.kind == Kind.LEFT_TRIGGER || control.kind == Kind.RIGHT_TRIGGER) {
                        pendingPressHaptic = true
                    }
                    updateControl(id, px, py, g)
                    if (control.kind == Kind.LEFT_STICK) {
                        lastLeftStickTickX = leftX; lastLeftStickTickY = leftY
                    } else if (control.kind == Kind.RIGHT_STICK) {
                        lastRightStickTickX = rightX; lastRightStickTickY = rightY
                    }
                }
            }
            MotionEvent.ACTION_MOVE -> {
                val pointerIds = (0 until event.pointerCount).map(event::getPointerId).toSet()
                active.keys.filterNot(pointerIds::contains).toList().forEach(::releasePointer)
                for (index in 0 until event.pointerCount)
                    updateControl(event.getPointerId(index), event.getX(index), event.getY(index), g)
            }
            MotionEvent.ACTION_UP -> clearActiveControls()
            MotionEvent.ACTION_POINTER_UP -> releasePointer(event.getPointerId(event.actionIndex))
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_OUTSIDE -> clearActiveControls()
        }
        var currentButtons = 0
        for (c in active.values) currentButtons = currentButtons or c.bit
        val newlyPressed = ((currentButtons and lastReportedButtons.inv()) != 0) || pendingPressHaptic
        val isDragTick = !newlyPressed && pendingDragHaptic
        pendingPressHaptic = false
        pendingDragHaptic = false
        lastReportedButtons = currentButtons
        listener?.onPadInputChanged(newlyPressed || isDragTick, isDragTick)
        invalidate()
        return true
    }

    private fun handleEditTouch(event: MotionEvent, g: PadGeometry) {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                draggingGroup = groupAt(event.x, event.y, g)
                selectedGroup = draggingGroup
                if (draggingGroup >= 0) {
                    dragStartX = event.x; dragStartY = event.y
                    dragOrigDx = groupOffsets[draggingGroup * 2]
                    dragOrigDy = groupOffsets[draggingGroup * 2 + 1]
                }
                invalidate()
            }
            MotionEvent.ACTION_MOVE -> if (draggingGroup >= 0) {
                groupOffsets[draggingGroup * 2] = (dragOrigDx + (event.x - dragStartX) / g.w).coerceIn(-0.35f, 0.35f)
                groupOffsets[draggingGroup * 2 + 1] = (dragOrigDy + (event.y - dragStartY) / g.h).coerceIn(-0.35f, 0.35f)
                invalidate()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_OUTSIDE -> {
                if (draggingGroup >= 0) saveLayoutPrefs()
                draggingGroup = -1
            }
        }
    }

    private fun updateControl(id: Int, x: Float, y: Float, g: PadGeometry) {
        val ctrl = active[id] ?: return
        when (ctrl.kind) {
            Kind.LEFT_STICK -> updateStick(x, y, left = true, g)
            Kind.RIGHT_STICK -> updateStick(x, y, left = false, g)
            Kind.LEFT_TRIGGER -> {
                leftTrigger = triggerValue(y, g.ltRect)
                val bucket = leftTrigger / 16384
                if (bucket != lastLeftTriggerBucket) {
                    lastLeftTriggerBucket = bucket
                    val now = SystemClock.elapsedRealtime()
                    val cooldown = if (maxHapticsEnabled) 50L else 72L
                    if (now - lastAnalogTickAt >= cooldown) {
                        lastAnalogTickAt = now
                        pendingDragHaptic = true
                    }
                }
            }
            Kind.RIGHT_TRIGGER -> {
                rightTrigger = triggerValue(y, g.rtRect)
                val bucket = rightTrigger / 16384
                if (bucket != lastRightTriggerBucket) {
                    lastRightTriggerBucket = bucket
                    val now = SystemClock.elapsedRealtime()
                    val cooldown = if (maxHapticsEnabled) 50L else 72L
                    if (now - lastAnalogTickAt >= cooldown) {
                        lastAnalogTickAt = now
                        pendingDragHaptic = true
                    }
                }
            }
            Kind.DISC_DPAD -> {
                val bits = discDpadBitsAt(x, y, g)
                ctrl.bit = bits
            }
            Kind.ABXY -> {
                val bits = faceBitsAt(x, y, g)
                ctrl.bit = bits
            }
            Kind.BUTTON -> Unit
        }
    }

    private fun updateStick(x: Float, y: Float, left: Boolean, g: PadGeometry) {
        val cx = if (left) leftOriginX else rightOriginX
        val cy = if (left) leftOriginY else rightOriginY
        val radius = if (left) g.leftStickRadius else g.rightStickRadius
        val vector = InputTuning.radial((x - cx) / radius, -(y - cy) / radius, deadzone, stickCurve)
        val dx = vector.x
        val dy = vector.y
        if (left) {
            leftX = dx; leftY = dy
            val dist = hypot(dx - lastLeftStickTickX, dy - lastLeftStickTickY)
            val prevMag = hypot(lastLeftStickTickX, lastLeftStickTickY)
            val curMag = hypot(dx, dy)
            val hitRim = curMag >= 0.96f && prevMag < 0.96f
            if (dist >= 0.22f || hitRim) {
                val now = SystemClock.elapsedRealtime()
                val cooldown = if (maxHapticsEnabled) 50L else 72L
                if (now - lastAnalogTickAt >= cooldown) {
                    lastAnalogTickAt = now
                    lastLeftStickTickX = dx; lastLeftStickTickY = dy
                    pendingDragHaptic = true
                }
            }
        } else {
            rightX = dx; rightY = dy
            val dist = hypot(dx - lastRightStickTickX, dy - lastRightStickTickY)
            val prevMag = hypot(lastRightStickTickX, lastRightStickTickY)
            val curMag = hypot(dx, dy)
            val hitRim = curMag >= 0.96f && prevMag < 0.96f
            if (dist >= 0.22f || hitRim) {
                val now = SystemClock.elapsedRealtime()
                val cooldown = if (maxHapticsEnabled) 50L else 72L
                if (now - lastAnalogTickAt >= cooldown) {
                    lastAnalogTickAt = now
                    lastRightStickTickX = dx; lastRightStickTickY = dy
                    pendingDragHaptic = true
                }
            }
        }
    }

    private fun triggerValue(y: Float, rect: RectF): Int {
        val norm = ((y - rect.top) / rect.height()).coerceIn(0f, 1f)
        val value = if (analogTriggers) norm else if (norm >= 0.40f) 1f else (0.50f + norm / 0.40f * 0.50f)
        return (value * 65535f).toInt().coerceIn(0, 65535)
    }

    private fun releasePointer(id: Int) {
        val control = active.remove(id) ?: return
        when (control.kind) {
            Kind.LEFT_STICK -> { leftX = 0f; leftY = 0f; lastLeftStickTickX = 0f; lastLeftStickTickY = 0f }
            Kind.RIGHT_STICK -> { rightX = 0f; rightY = 0f; lastRightStickTickX = 0f; lastRightStickTickY = 0f }
            Kind.LEFT_TRIGGER -> { leftTrigger = 0; lastLeftTriggerBucket = 0 }
            Kind.RIGHT_TRIGGER -> { rightTrigger = 0; lastRightTriggerBucket = 0 }
            Kind.DISC_DPAD -> { discDpadX = 0f; discDpadY = 0f }
            else -> Unit
        }
    }

    @Synchronized
    private fun clearActiveControls() {
        active.clear()
        leftX = 0f; leftY = 0f; rightX = 0f; rightY = 0f
        leftTrigger = 0; rightTrigger = 0
        discDpadX = 0f; discDpadY = 0f
        lastLeftStickTickX = 0f; lastLeftStickTickY = 0f
        lastRightStickTickX = 0f; lastRightStickTickY = 0f
        lastLeftTriggerBucket = 0; lastRightTriggerBucket = 0
        lastReportedButtons = 0
        pendingPressHaptic = false; pendingDragHaptic = false
        listener?.onPadInputChanged(false)
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (!hasWindowFocus) clearActiveControls()
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(auroraFrame)
        clearActiveControls()
        super.onDetachedFromWindow()
    }

    companion object {
        const val BIT_A = 1 shl 0
        const val BIT_B = 1 shl 1
        const val BIT_X = 1 shl 2
        const val BIT_Y = 1 shl 3
        const val BIT_LB = 1 shl 4
        const val BIT_RB = 1 shl 5
        const val BIT_BACK = 1 shl 6
        const val BIT_START = 1 shl 7
        const val BIT_LS = 1 shl 8
        const val BIT_RS = 1 shl 9
        const val BIT_GUIDE = 1 shl 10
        const val BIT_DPAD_UP = 1 shl 11
        const val BIT_DPAD_DOWN = 1 shl 12
        const val BIT_DPAD_LEFT = 1 shl 13
        const val BIT_DPAD_RIGHT = 1 shl 14
    }
}

package com.kuberbassi.controlon

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.min

data class PadState(
    val buttons: Int = 0,
    val leftX: Short = 0,
    val leftY: Short = 0,
    val rightX: Short = 0,
    val rightY: Short = 0,
    val leftTrigger: Int = 0,
    val rightTrigger: Int = 0,
)

/** Responsive Xbox-style touch surface. Each pointer owns exactly one control. */
class ControllerPadView(context: Context) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val active = HashMap<Int, PointerControl>()
    private val colors = intArrayOf(
        0xff4b856d.toInt(), 0xffc89771.toInt(), 0xff789b89.toInt(),
        0xff7d91c7.toInt(), 0xffb87680.toInt(), 0xff35443d.toInt(),
    )
    private var leftX = 0f
    private var leftY = 0f
    private var rightX = 0f
    private var rightY = 0f
    private var leftTrigger = 0
    private var rightTrigger = 0

    private enum class Kind { BUTTON, LEFT_STICK, RIGHT_STICK, LEFT_TRIGGER, RIGHT_TRIGGER }
    private data class PointerControl(val kind: Kind, val bit: Int = 0)
    private data class Layout(
        val stickRadius: Float,
        val buttonRadius: Float,
        val leftStickX: Float,
        val rightStickX: Float,
        val stickY: Float,
        val dpadX: Float,
        val faceX: Float,
        val faceY: Float,
        val triggerY: Float,
        val triggerHeight: Float,
        val triggerWidth: Float,
    )

    @Synchronized
    fun snapshot(): PadState {
        val buttons = active.values.fold(0) { result, control -> result or control.bit }
        return PadState(
            buttons = buttons,
            leftX = axis(leftX), leftY = axis(leftY),
            rightX = axis(rightX), rightY = axis(rightY),
            leftTrigger = leftTrigger, rightTrigger = rightTrigger,
        )
    }

    private fun axis(value: Float) = (value.coerceIn(-1f, 1f) * Short.MAX_VALUE).toInt().toShort()

    private fun layout(): Layout {
        val w = width.toFloat().coerceAtLeast(1f)
        val h = height.toFloat().coerceAtLeast(1f)
        return Layout(
            stickRadius = min(h * .115f, w * .082f),
            buttonRadius = min(h * .046f, w * .034f),
            leftStickX = w * .285f,
            rightStickX = w * .715f,
            stickY = h * .59f,
            dpadX = w * .105f,
            faceX = w * .895f,
            faceY = h * .59f,
            triggerY = h * .115f,
            triggerHeight = min(h * .105f, 58f * resources.displayMetrics.density),
            triggerWidth = min(w * .135f, 170f * resources.displayMetrics.density),
        )
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val w = width.toFloat()
        val h = height.toFloat()
        val l = layout()
        canvas.drawColor(0xff17231e.toInt())

        // Shoulder controls sit at the top of the same side as their stick.
        drawTrigger(canvas, RectF(w * .045f, l.triggerY - l.triggerHeight / 2, w * .045f + l.triggerWidth, l.triggerY + l.triggerHeight / 2), leftTrigger, "LT")
        drawTopButton(canvas, RectF(w * .20f, l.triggerY - l.triggerHeight / 2, w * .20f + l.triggerWidth * .72f, l.triggerY + l.triggerHeight / 2), "LB", 1 shl 4)
        drawTopButton(canvas, RectF(w - w * .20f - l.triggerWidth * .72f, l.triggerY - l.triggerHeight / 2, w - w * .20f, l.triggerY + l.triggerHeight / 2), "RB", 1 shl 5)
        drawTrigger(canvas, RectF(w - w * .045f - l.triggerWidth, l.triggerY - l.triggerHeight / 2, w - w * .045f, l.triggerY + l.triggerHeight / 2), rightTrigger, "RT")

        drawDpad(canvas, l.dpadX, l.stickY, l.buttonRadius * .70f)
        drawStick(canvas, l.leftStickX, l.stickY, l.stickRadius, leftX, leftY, "L3", 1 shl 8)
        drawStick(canvas, l.rightStickX, l.stickY, l.stickRadius, rightX, rightY, "R3", 1 shl 9)
        drawFaceButtons(canvas, l.faceX, l.faceY, l.buttonRadius)

        val menuY = h * .895f
        drawMenuButton(canvas, w * .435f, menuY, "VIEW", 1 shl 6)
        drawMenuButton(canvas, w * .50f, menuY, "GUIDE", 1 shl 10)
        drawMenuButton(canvas, w * .565f, menuY, "MENU", 1 shl 7)
    }

    private fun drawTrigger(canvas: Canvas, rect: RectF, value: Int, label: String) {
        paint.color = 0xff27352e.toInt()
        canvas.drawRoundRect(rect, rect.height() * .32f, rect.height() * .32f, paint)
        if (value > 0) {
            paint.color = colors[0]
            val fill = RectF(rect.left, rect.bottom - rect.height() * value / 65535f, rect.right, rect.bottom)
            canvas.drawRoundRect(fill, rect.height() * .24f, rect.height() * .24f, paint)
        }
        paint.color = 0xffedf4ef.toInt()
        paint.textAlign = Paint.Align.CENTER
        paint.textSize = rect.height() * .40f
        canvas.drawText(label, rect.centerX(), rect.centerY() + paint.textSize * .35f, paint)
    }

    private fun drawTopButton(canvas: Canvas, rect: RectF, label: String, bit: Int) {
        paint.color = if (active.values.any { it.bit == bit }) colors[0] else 0xff34433b.toInt()
        canvas.drawRoundRect(rect, rect.height() * .32f, rect.height() * .32f, paint)
        paint.color = 0xffd7e1da.toInt()
        paint.textAlign = Paint.Align.CENTER
        paint.textSize = rect.height() * .37f
        canvas.drawText(label, rect.centerX(), rect.centerY() + paint.textSize * .35f, paint)
    }

    private fun drawStick(canvas: Canvas, cx: Float, cy: Float, radius: Float, x: Float, y: Float, label: String, bit: Int) {
        paint.color = 0xff202d27.toInt()
        canvas.drawCircle(cx, cy, radius * 1.18f, paint)
        paint.color = 0xff34443b.toInt()
        canvas.drawCircle(cx, cy, radius, paint)
        paint.color = 0xff46574e.toInt()
        canvas.drawCircle(cx, cy, radius * .72f, paint)
        paint.color = if (active.values.any { it.bit == bit }) colors[0] else 0xff84958b.toInt()
        canvas.drawCircle(cx + x * radius * .56f, cy - y * radius * .56f, radius * .36f, paint)
        paint.color = 0xffdce6df.toInt()
        paint.textAlign = Paint.Align.CENTER
        paint.textSize = radius * .18f
        canvas.drawText(label, cx, cy + radius * 1.42f, paint)
    }

    private fun drawDpad(canvas: Canvas, cx: Float, cy: Float, size: Float) {
        val gap = size * .12f
        drawDpadCell(canvas, RectF(cx - size / 2, cy - size * 1.5f - gap, cx + size / 2, cy - size / 2 - gap), 1 shl 11)
        drawDpadCell(canvas, RectF(cx - size / 2, cy + size / 2 + gap, cx + size / 2, cy + size * 1.5f + gap), 1 shl 12)
        drawDpadCell(canvas, RectF(cx - size * 1.5f - gap, cy - size / 2, cx - size / 2 - gap, cy + size / 2), 1 shl 13)
        drawDpadCell(canvas, RectF(cx + size / 2 + gap, cy - size / 2, cx + size * 1.5f + gap, cy + size / 2), 1 shl 14)
    }

    private fun drawDpadCell(canvas: Canvas, rect: RectF, bit: Int) {
        paint.color = if (active.values.any { it.bit == bit }) colors[0] else 0xff405047.toInt()
        canvas.drawRoundRect(rect, rect.width() * .2f, rect.width() * .2f, paint)
    }

    private fun drawFaceButtons(canvas: Canvas, cx: Float, cy: Float, radius: Float) {
        val spacing = radius * 1.52f
        drawFace(canvas, cx, cy - spacing, "Y", 1 shl 3, colors[1], radius)
        drawFace(canvas, cx - spacing, cy, "X", 1 shl 2, colors[2], radius)
        drawFace(canvas, cx + spacing, cy, "B", 1 shl 1, colors[3], radius)
        drawFace(canvas, cx, cy + spacing, "A", 1, colors[4], radius)
    }

    private fun drawFace(canvas: Canvas, cx: Float, cy: Float, label: String, bit: Int, color: Int, radius: Float) {
        paint.color = if (active.values.any { it.bit == bit }) lighten(color) else color
        canvas.drawCircle(cx, cy, radius, paint)
        paint.color = 0xff142019.toInt()
        paint.textAlign = Paint.Align.CENTER
        paint.textSize = radius * .72f
        canvas.drawText(label, cx, cy + paint.textSize * .34f, paint)
    }

    private fun drawMenuButton(canvas: Canvas, cx: Float, cy: Float, label: String, bit: Int) {
        val w = 48f * resources.displayMetrics.density
        val h = 30f * resources.displayMetrics.density
        val rect = RectF(cx - w / 2, cy - h / 2, cx + w / 2, cy + h / 2)
        paint.color = if (active.values.any { it.bit == bit }) colors[0] else 0xff34433b.toInt()
        canvas.drawRoundRect(rect, h * .34f, h * .34f, paint)
        paint.color = 0xffdce6df.toInt()
        paint.textAlign = Paint.Align.CENTER
        paint.textSize = h * .32f
        canvas.drawText(label, cx, cy + paint.textSize * .35f, paint)
    }

    private fun lighten(color: Int): Int = android.graphics.Color.rgb(
        min(255, android.graphics.Color.red(color) + 25),
        min(255, android.graphics.Color.green(color) + 25),
        min(255, android.graphics.Color.blue(color) + 25),
    )

    private fun controlAt(x: Float, y: Float): PointerControl? {
        val w = width.toFloat()
        val h = height.toFloat()
        val l = layout()
        val triggerTop = l.triggerY - l.triggerHeight / 2
        val triggerBottom = l.triggerY + l.triggerHeight / 2
        val leftTrigger = RectF(w * .045f, triggerTop, w * .045f + l.triggerWidth, triggerBottom)
        val rightTrigger = RectF(w - w * .045f - l.triggerWidth, triggerTop, w - w * .045f, triggerBottom)
        if (leftTrigger.contains(x, y)) return PointerControl(Kind.LEFT_TRIGGER)
        if (rightTrigger.contains(x, y)) return PointerControl(Kind.RIGHT_TRIGGER)
        if (RectF(w * .20f, triggerTop, w * .20f + l.triggerWidth * .72f, triggerBottom).contains(x, y)) return PointerControl(Kind.BUTTON, 1 shl 4)
        if (RectF(w - w * .20f - l.triggerWidth * .72f, triggerTop, w - w * .20f, triggerBottom).contains(x, y)) return PointerControl(Kind.BUTTON, 1 shl 5)

        val stickTouch = l.stickRadius * 1.32f
        if (hypot(x - l.leftStickX, y - l.stickY) <= stickTouch) return PointerControl(Kind.LEFT_STICK, 1 shl 8)
        if (hypot(x - l.rightStickX, y - l.stickY) <= stickTouch) return PointerControl(Kind.RIGHT_STICK, 1 shl 9)

        val d = l.buttonRadius * .70f
        val gap = d * .12f
        val dpadRects = listOf(
            RectF(l.dpadX - d / 2, l.stickY - d * 1.5f - gap, l.dpadX + d / 2, l.stickY - d / 2 - gap) to (1 shl 11),
            RectF(l.dpadX - d / 2, l.stickY + d / 2 + gap, l.dpadX + d / 2, l.stickY + d * 1.5f + gap) to (1 shl 12),
            RectF(l.dpadX - d * 1.5f - gap, l.stickY - d / 2, l.dpadX - d / 2 - gap, l.stickY + d / 2) to (1 shl 13),
            RectF(l.dpadX + d / 2 + gap, l.stickY - d / 2, l.dpadX + d * 1.5f + gap, l.stickY + d / 2) to (1 shl 14),
        )
        dpadRects.firstOrNull { it.first.contains(x, y) }?.let { return PointerControl(Kind.BUTTON, it.second) }

        val f = l.buttonRadius
        val s = f * 1.52f
        val faceButtons = listOf(
            Triple(l.faceX, l.faceY - s, 1 shl 3), Triple(l.faceX - s, l.faceY, 1 shl 2),
            Triple(l.faceX + s, l.faceY, 1 shl 1), Triple(l.faceX, l.faceY + s, 1),
        )
        faceButtons.firstOrNull { hypot(x - it.first, y - it.second) <= f * 1.15f }?.let {
            return PointerControl(Kind.BUTTON, it.third)
        }

        val menuY = h * .895f
        val menu = listOf(Triple(w * .435f, 1 shl 6, "VIEW"), Triple(w * .50f, 1 shl 10, "GUIDE"), Triple(w * .565f, 1 shl 7, "MENU"))
        menu.firstOrNull { abs(x - it.first) < 34f * resources.displayMetrics.density && abs(y - menuY) < 25f * resources.displayMetrics.density }?.let {
            return PointerControl(Kind.BUTTON, it.second)
        }
        return null
    }

    @Synchronized
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val i = event.actionIndex
                val id = event.getPointerId(i)
                controlAt(event.getX(i), event.getY(i))?.let { active[id] = it }
                updateControl(id, event.getX(i), event.getY(i))
            }
            MotionEvent.ACTION_MOVE -> for (i in 0 until event.pointerCount) {
                updateControl(event.getPointerId(i), event.getX(i), event.getY(i))
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                releasePointer(event.getPointerId(event.actionIndex))
                performClick()
            }
            MotionEvent.ACTION_CANCEL -> active.keys.toList().forEach(::releasePointer)
        }
        invalidate()
        return true
    }

    private fun updateControl(id: Int, x: Float, y: Float) {
        when (active[id]?.kind) {
            Kind.LEFT_STICK -> updateStick(x, y, true)
            Kind.RIGHT_STICK -> updateStick(x, y, false)
            Kind.LEFT_TRIGGER -> leftTrigger = triggerValue(y)
            Kind.RIGHT_TRIGGER -> rightTrigger = triggerValue(y)
            else -> Unit
        }
    }

    private fun updateStick(x: Float, y: Float, left: Boolean) {
        val l = layout()
        val cx = if (left) l.leftStickX else l.rightStickX
        var dx = ((x - cx) / l.stickRadius).coerceIn(-1f, 1f)
        var dy = (-(y - l.stickY) / l.stickRadius).coerceIn(-1f, 1f) // Positive Y is up for XInput.
        val magnitude = hypot(dx, dy)
        if (magnitude < .08f) { dx = 0f; dy = 0f }
        else if (magnitude > 1f) { dx /= magnitude; dy /= magnitude }
        if (left) { leftX = dx; leftY = dy } else { rightX = dx; rightY = dy }
    }

    private fun triggerValue(y: Float): Int {
        val l = layout()
        val top = l.triggerY - l.triggerHeight / 2
        val position = (1f - (y - top) / l.triggerHeight).coerceIn(0f, 1f)
        return (position * 65535f).toInt()
    }

    private fun releasePointer(id: Int) {
        val control = active.remove(id) ?: return
        when (control.kind) {
            Kind.LEFT_STICK -> { leftX = 0f; leftY = 0f }
            Kind.RIGHT_STICK -> { rightX = 0f; rightY = 0f }
            Kind.LEFT_TRIGGER -> leftTrigger = 0
            Kind.RIGHT_TRIGGER -> rightTrigger = 0
            Kind.BUTTON -> Unit
        }
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }
}

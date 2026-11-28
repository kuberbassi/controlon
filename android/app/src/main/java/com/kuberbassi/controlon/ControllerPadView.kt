package com.kuberbassi.controlon

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.view.MotionEvent
import android.view.View
import kotlin.math.max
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

class ControllerPadView(context: Context) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val held = HashMap<Int, Int>()
    private var leftX = 0f
    private var leftY = 0f
    private var rightX = 0f
    private var rightY = 0f
    private val green = 0xff3e775f.toInt()
    private val dark = 0xff17231e.toInt()
    private val surface = 0xff26332d.toInt()
    private val light = 0xffe5f0e9.toInt()
    private val muted = 0xffa5b6ac.toInt()

    @Synchronized fun snapshot(): PadState {
        var buttons = 0
        held.values.forEach { buttons = buttons or it }
        return PadState(buttons, axis(leftX), axis(leftY), axis(rightX), axis(rightY))
    }

    private fun axis(value: Float) = (value.coerceIn(-1f, 1f) * Short.MAX_VALUE).toInt().toShort()

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        canvas.drawColor(dark)
        val w = width.toFloat()
        val h = height.toFloat()
        val unit = min(w / 100f, h / 55f)
        paint.color = light
        paint.textSize = 14f * unit
        paint.textAlign = Paint.Align.LEFT
        canvas.drawText("CONTROLON", 22f * unit, 23f * unit, paint)
        paint.color = muted
        paint.textSize = 10f * unit
        canvas.drawText("Touch controls · each phone keeps its own player slot", 22f * unit, 38f * unit, paint)

        val lcx = w * 0.33f; val rcx = w * 0.67f; val cy = h * 0.62f
        drawStick(canvas, lcx, cy, leftX, leftY, unit)
        drawStick(canvas, rcx, cy, rightX, rightY, unit)
        drawButton(canvas, w * 0.11f, cy, "D", 1 shl 11, unit)
        drawButton(canvas, w * 0.89f, cy - 34f * unit, "Y", 1 shl 3, unit, 0xffc99772.toInt())
        drawButton(canvas, w * 0.84f, cy, "X", 1 shl 2, unit, 0xff779886.toInt())
        drawButton(canvas, w * 0.94f, cy, "B", 1 shl 1, unit, 0xff7e91c5.toInt())
        drawButton(canvas, w * 0.89f, cy + 34f * unit, "A", 1, unit, 0xffb2717b.toInt())
        drawPill(canvas, 18f * unit, 10f * unit, 21f * unit, 24f * unit, "L1", 1 shl 4, unit)
        drawPill(canvas, 18f * unit, 28f * unit, 21f * unit, 42f * unit, "L2", 0, unit)
        drawPill(canvas, w - 21f * unit, 10f * unit, w - 18f * unit, 24f * unit, "R1", 1 shl 5, unit)
        drawPill(canvas, w - 21f * unit, 28f * unit, w - 18f * unit, 42f * unit, "R2", 0, unit)
        drawPill(canvas, w * 0.46f, h * 0.86f, w * 0.49f, h * 0.94f, "BACK", 1 shl 6, unit)
        drawPill(canvas, w * 0.51f, h * 0.86f, w * 0.56f, h * 0.94f, "START", 1 shl 7, unit)
    }

    private fun drawStick(canvas: Canvas, cx: Float, cy: Float, x: Float, y: Float, unit: Float) {
        paint.color = surface
        canvas.drawCircle(cx, cy, 42f * unit, paint)
        paint.color = 0xff394a41.toInt()
        canvas.drawCircle(cx, cy, 32f * unit, paint)
        paint.color = 0xff71857a.toInt()
        canvas.drawCircle(cx + x * 25f * unit, cy + y * 25f * unit, 12f * unit, paint)
    }

    private fun drawButton(canvas: Canvas, cx: Float, cy: Float, label: String, bit: Int, unit: Float, color: Int = green) {
        paint.color = if (held.values.any { it == bit }) color else color
        canvas.drawCircle(cx, cy, 12f * unit, paint)
        paint.color = dark
        paint.textSize = 10f * unit
        paint.textAlign = Paint.Align.CENTER
        canvas.drawText(label, cx, cy + 3.5f * unit, paint)
    }

    private fun drawPill(canvas: Canvas, left: Float, top: Float, right: Float, bottom: Float, label: String, bit: Int, unit: Float) {
        paint.color = if (bit != 0 && held.values.any { it == bit }) green else surface
        canvas.drawRoundRect(RectF(left, top, right, bottom), 7f * unit, 7f * unit, paint)
        paint.color = light
        paint.textSize = 8f * unit
        paint.textAlign = Paint.Align.CENTER
        canvas.drawText(label, (left + right) / 2f, (top + bottom) / 2f + 3f * unit, paint)
    }

    private fun hit(x: Float, y: Float): Int {
        val w = width.toFloat(); val h = height.toFloat(); val cy = h * 0.62f
        if (x < w * 0.20f && y in (cy - 24f)..(cy + 24f)) return if (x < w * 0.10f) 1 shl 12 else 1 shl 13
        if (x < w * 0.20f && y < cy) return 1 shl 11
        if (x < w * 0.20f && y > cy) return 1 shl 14
        if (x > w * 0.80f) {
            if (y < cy - 17f) return 1 shl 3
            if (y > cy + 17f) return 1
            return if (x < w * 0.90f) 1 shl 2 else 1 shl 1
        }
        if (y < 26f) return if (x < w / 2f) 1 shl 4 else 1 shl 5
        if (y < 44f) return if (x < w / 2f) 0 else 0
        if (y > h * 0.82f && x in (w * 0.45f)..(w * 0.5f)) return 1 shl 6
        if (y > h * 0.82f && x in (w * 0.5f)..(w * 0.57f)) return 1 shl 7
        return 0
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val w = width.toFloat(); val cy = height * 0.62f
        synchronized(this) {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                    val index = event.actionIndex
                    val id = event.getPointerId(index)
                    val x = event.getX(index); val y = event.getY(index)
                    held[id] = hit(x, y)
                    moveStick(x, y, w, cy)
                }
                MotionEvent.ACTION_MOVE -> for (i in 0 until event.pointerCount) moveStick(event.getX(i), event.getY(i), w, cy)
                MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_CANCEL -> {
                    if (event.actionMasked == MotionEvent.ACTION_CANCEL) held.clear()
                    else held.remove(event.getPointerId(event.actionIndex))
                }
            }
        }
        invalidate()
        return true
    }

    private fun moveStick(x: Float, y: Float, w: Float, cy: Float) {
        val radius = 42f * min(w / 100f, height / 55f)
        val left = w * 0.33f; val right = w * 0.67f
        when {
            x < w * 0.48f && x > w * 0.20f && y in (cy - radius)..(cy + radius) -> {
                leftX = ((x - left) / radius).coerceIn(-1f, 1f); leftY = ((y - cy) / radius).coerceIn(-1f, 1f)
            }
            x > w * 0.52f && x < w * 0.80f && y in (cy - radius)..(cy + radius) -> {
                rightX = ((x - right) / radius).coerceIn(-1f, 1f); rightY = ((y - cy) / radius).coerceIn(-1f, 1f)
            }
        }
    }
}

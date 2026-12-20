package dev.diskmanagement.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import kotlin.math.roundToInt
import kotlin.math.sqrt

// The provider owns the single tap target. Nothing inside the artwork is a button.
internal fun widgetArt(
    context: Context, width: Int, height: Int, mode: String,
    metrics: List<Pair<String, String>>, light: Boolean, opacity: Int,
    gameLabel: String, history: List<Float>
): Bitmap {
    val w = width.coerceAtLeast(110).toFloat()
    val h = height.coerceAtLeast(48).toFloat()
    // Leave room for both RemoteViews orientations: ~400 KiB per bitmap.
    val scale = minOf(context.resources.displayMetrics.density, sqrt(100_000f / (w * h)), 1024f / maxOf(w, h))
    val bitmap = Bitmap.createBitmap((w * scale).roundToInt().coerceAtLeast(1),
        (h * scale).roundToInt().coerceAtLeast(1), Bitmap.Config.ARGB_8888)
    val canvas = Canvas(bitmap)
    canvas.scale(bitmap.width / w, bitmap.height / h)
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
        textAlign = Paint.Align.CENTER
    }
    val ink = if (light) 0xff11221f.toInt() else 0xfff4faf8.toInt()
    val mint = if (light) 0xff006448.toInt() else 0xff64f1ba.toInt()
    val muted = if (light) 0xff405854.toInt() else 0xffbdd0ca.toInt()
    val hot = if (light) 0xffaa2c16.toInt() else 0xffff947b.toInt()
    val warm = if (light) 0xff884800.toInt() else 0xffffca72.toInt()
    val base = if (light) 0xffedf3f1.toInt() else 0xff111718.toInt()
    val tile = if (light) Color.WHITE else 0xff20292b.toInt()
    val hero = if (light) 0xffccf5e5.toInt() else 0xff113b33.toInt()
    val minimal = mode == "Minimal"
    val game = mode == "Game Booster"
    val cleaner = mode == "Storage Cleaner"
    val title = when {
        game -> gameLabel.trim().ifEmpty { "Games" }
        cleaner -> "Safe Clean"
        else -> mode
    }
    val pad = (minOf(w, h) * .06f).coerceIn(4f, 10f)
    val gap = pad * .7f
    val radius = minOf(25f, h * .36f, w * .17f)
    val bounds = RectF(0f, 0f, w, h)
    val area = RectF(pad, pad, w - pad, h - pad)
    val icon = (h * .19f).coerceIn(16f, 22f)
    val header = !minimal && h >= 76f
    val shortcut = game || cleaner
    val titleOnly = metrics.isEmpty() || (!header && shortcut && w < 168f)
    val iconX = pad + 3f + icon / 2
    val iconY = if (header && !titleOnly) pad + icon / 2 else h / 2
    val titleLeft = iconX + icon / 2 + 5f
    var titleRight = area.right - 3f
    if (!titleOnly) {
        when {
            header -> area.top += icon + gap
            shortcut -> {
                area.left = minOf(w * .6f, 154f)
                titleRight = area.left - gap
            }
            else -> area.left = titleLeft
        }
    }

    val ordered = when {
        cleaner -> metrics.sortedBy { it.first != "Disk" }
        game -> metrics.sortedBy { it.first != "RAM" }
        else -> metrics
    }
    val cells = mutableListOf<RectF>()
    if (!titleOnly) {
        val cols = ((area.width() + gap) / (54f + gap)).toInt().coerceIn(1, 4)
        val rows = ((area.height() + gap) / (36f + gap)).toInt().coerceIn(1, 3)
        val capacity = when {
            minimal -> cols
            cols == 1 -> rows
            else -> 1 + (cols - 1) * rows
        }
        val count = minOf(ordered.size, capacity)
        // A full-height lead tile beside a balanced grid; stack on narrow launchers.
        var start = area.left
        if (!minimal && cols > 1 && count > 1) {
            val n = minOf(cols - 1, count - 1)
            val span = minOf(area.width() * 1.4f / (n + 1.4f), area.width() - n * (54f + gap))
            cells += RectF(start, area.top, start + span, area.bottom)
            start += span + gap
        }
        val remaining = count - cells.size
        val perRow = cols - cells.size
        val lines = (remaining + perRow - 1) / perRow
        val dy = (area.height() + gap) / lines
        for (row in 0 until lines) {
            val size = remaining / lines + if (row < remaining % lines) 1 else 0
            val dx = (area.right - start + gap) / size
            val y = area.top + row * dy
            repeat(size) { col ->
                val x = start + col * dx
                cells += RectF(x, y, x + dx - gap, y + dy - gap)
            }
        }
    }

    // Composite the surfaces once so overlapping cards never increase opacity.
    val alpha = opacity.coerceIn(0, 100) * 255 / 100
    if (alpha > 0) {
        if (alpha < 255) canvas.saveLayerAlpha(bounds, alpha)
        paint.color = base
        canvas.drawRoundRect(bounds, radius, radius, paint)
        if (!minimal) cells.forEachIndexed { i, box ->
            val r = minOf(radius - pad, box.height() * .32f, box.width() * .25f)
            paint.color = if (i == 0) hero else tile
            canvas.drawRoundRect(box, r, r, paint)
        }
        if (alpha < 255) canvas.restore()
    }
    val medium = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    val bold = Typeface.create("sans-serif", Typeface.BOLD)
    fun text(s: String, x: Float, y: Float, space: Float, size: Float, color: Int, strong: Boolean = false) {
        paint.style = Paint.Style.FILL
        paint.typeface = if (strong) bold else medium
        paint.textSize = size
        val measured = paint.measureText(s)
        if (measured > space) paint.textSize = maxOf(9f, size * (space - 2f) / measured)
        val line = if (paint.measureText(s) <= space) s else if (strong && s.any { it.isDigit() }) {
            paint.textScaleX = space / paint.measureText(s)
            s
        } else TextUtils.ellipsize(s, paint, space, TextUtils.TruncateAt.END).toString()
        paint.color = color
        canvas.drawText(line, x, y - (paint.ascent() + paint.descent()) / 2, paint)
        paint.textScaleX = 1f
    }
    if (alpha < 210) paint.setShadowLayer(2f, 0f, .5f, if (light) Color.WHITE else Color.BLACK)
    if (header || titleOnly || shortcut) {
        text(title, (titleLeft + titleRight) / 2, iconY, titleRight - titleLeft,
            if (titleOnly) 20f else icon * .76f, ink, true)
    }
    canvas.save()
    canvas.translate(iconX - icon / 2, iconY - icon / 2)
    canvas.scale(icon / 24, icon / 24)
    paint.color = mint
    paint.style = Paint.Style.STROKE
    paint.strokeWidth = 2.3f
    val symbol = Path().apply {
        when {
            cleaner -> {
                moveTo(21f, 3f); lineTo(13f, 11f)
                moveTo(10f, 8f); lineTo(16f, 14f); lineTo(13f, 21f)
                lineTo(2f, 21f); lineTo(7f, 11f); close()
                moveTo(7f, 21f); lineTo(9f, 17f)
            }
            game && gameLabel.isNotBlank() -> {
                moveTo(6f, 3f); lineTo(21f, 12f); lineTo(6f, 21f); close()
            }
            game -> {
                addRoundRect(RectF(2f, 5f, 22f, 19f), 5f, 5f, Path.Direction.CW)
                moveTo(6f, 12f); lineTo(10f, 12f); moveTo(8f, 10f); lineTo(8f, 14f)
                addCircle(15f, 13f, .45f, Path.Direction.CW); addCircle(18f, 10f, .45f, Path.Direction.CW)
            }
            mode == "Device Health" -> {
                moveTo(2f, 12f); lineTo(7f, 12f); lineTo(10f, 4f); lineTo(14f, 20f)
                lineTo(17f, 12f); lineTo(22f, 12f)
            }
            else -> {
                addArc(RectF(3f, 3f, 21f, 21f), 0f, 320f)
                moveTo(19f, 1f); lineTo(19f, 6.5f); lineTo(13.5f, 6.5f)
            }
        }
    }
    canvas.drawPath(symbol, paint)
    canvas.restore()

    cells.forEachIndexed { index, box ->
        val (key, value) = ordered[index]
        val pct = if (key in listOf("Battery", "RAM", "Disk") && value.endsWith('%'))
            value.dropLast(1).toIntOrNull()?.takeIf { it in 0..100 } else null
        val temp = if (key == "Batt temp" || key == "Temp") value.removeSuffix("°C").toFloatOrNull() else null
        val color = when {
            value == "N/A" -> muted
            value in listOf("Severe", "Critical", "Emergency", "Shutdown", "Review") -> hot
            temp != null && temp >= 45f -> hot
            temp != null && temp >= 40f || value == "Moderate" -> warm
            key == "Battery" && pct != null && pct <= 15 -> warm
            key == "Disk" && pct != null && pct >= 90 -> warm
            index == 0 || temp != null || key == "Thermal" -> mint
            else -> ink
        }
        val bw = box.width()
        val bh = box.height()
        val graph = key == "KiB/s in" && history.size >= 2 && history.all { it.isFinite() && it >= 0f }
        val ring = pct != null && !minimal
        val side = (ring || graph) && bw >= 94f && bh < 79f
        val above = (ring || graph) && !side && bh >= 77f
        val d = when {
            side -> minOf(bh - 13f, bw * .34f, 49f)
            above -> minOf(bh * .41f, bw - 19f, 62f)
            else -> 0f
        }
        val cx = if (side) box.left + 8f + d / 2 else box.centerX()
        val cy = if (above) box.top + (bh - d) * .11f + d / 2 else box.centerY()
        if (d > 0f) {
            paint.style = Paint.Style.STROKE
            if (ring && pct != null) {
                val r = d * .43f
                paint.strokeWidth = d * .105f
                paint.color = mint
                paint.alpha = 48
                canvas.drawCircle(cx, cy, r, paint)
                paint.color = if (color == ink) mint else color
                if (pct > 0) canvas.drawArc(cx - r, cy - r, cx + r, cy + r, -90f, pct * 3.6f, false, paint)
            } else if (graph) {
                val peak = history.maxOrNull()!!.coerceAtLeast(1f)
                val span = if (side) d else bw - 20f
                val trace = Path()
                history.forEachIndexed { i, sample ->
                    val x = cx - span / 2 + span * i / history.lastIndex
                    val y = cy + (.5f - sample / peak) * d * .68f
                    if (i == 0) trace.moveTo(x, y) else trace.lineTo(x, y)
                }
                paint.color = mint
                paint.strokeWidth = 1.9f
                canvas.drawPath(trace, paint)
            }
        }
        val inset = if (side) d + 10f else 0f
        val x = box.centerX() + inset / 2
        val y = box.centerY() + if (above) d / 2 else 0f
        val room = bw - inset - 8f
        val available = if (above) bh - d else bh
        val labelSize = (available * .24f).coerceIn(9f, 13f)
        val valueSize = (available * .42f).coerceIn(14f, if (index == 0) 32f else 24f)
        text(key, x, y - valueSize * .56f, room, labelSize, muted)
        text(value, x, y + labelSize * .6f, room, valueSize, color, true)
    }
    return bitmap
}

package dev.diskmanagement.mobile

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.roundToInt

@Immutable
internal data class DmColors(
    val isLight: Boolean,
    val bg: Color,
    val surface: Color,
    val elevated: Color,
    val rowEven: Color,
    val rowOdd: Color,
    val border: Color,
    val fg: Color,
    val muted: Color,
    val dim: Color,
    val primary: Color,
    val primarySubtle: Color,
    val warn: Color,
    val destructive: Color,
    val info: Color
)

internal val DarkDmColors = DmColors(
    isLight = false,
    bg = Color(0xFF0B0D0E),
    surface = Color(0xFF131619),
    elevated = Color(0xFF1B2024),
    rowEven = Color(0xFF131619),
    rowOdd = Color(0xFF171B1F),
    border = Color(0xFF22282E),
    fg = Color(0xFFF3F6F9),
    muted = Color(0xFF94A0AD),
    dim = Color(0xFF636E7B),
    primary = Color(0xFF1ED760),
    primarySubtle = Color(0xFF112D1C),
    warn = Color(0xFFFBBF24),
    destructive = Color(0xFFFF6B6B),
    info = Color(0xFF38BDF8)
)

internal val LightDmColors = DmColors(
    isLight = true,
    bg = Color(0xFFF3F6F5),
    surface = Color(0xFFFFFFFF),
    elevated = Color(0xFFEDF2F0),
    rowEven = Color(0xFFFFFFFF),
    rowOdd = Color(0xFFF7FAF9),
    border = Color(0xFFD8E2DE),
    fg = Color(0xFF0F171A),
    muted = Color(0xFF526068),
    dim = Color(0xFF7C8B94),
    primary = Color(0xFF16A34A),
    primarySubtle = Color(0xFFDCFCE7),
    warn = Color(0xFFD97706),
    destructive = Color(0xFFE11D48),
    info = Color(0xFF0284C7)
)

internal val LocalDmColors = staticCompositionLocalOf { DarkDmColors }

@Composable
internal fun DiskManagementTheme(lightMode: Boolean, content: @Composable () -> Unit) {
    val palette = if (lightMode) LightDmColors else DarkDmColors
    val m3Scheme = if (lightMode) {
        lightColorScheme(
            primary = palette.primary,
            onPrimary = Color.White,
            background = palette.bg,
            onBackground = palette.fg,
            surface = palette.surface,
            onSurface = palette.fg,
            surfaceVariant = palette.elevated,
            outline = palette.border,
            error = palette.destructive
        )
    } else {
        darkColorScheme(
            primary = palette.primary,
            onPrimary = Color(0xFF06120A),
            background = palette.bg,
            onBackground = palette.fg,
            surface = palette.surface,
            onSurface = palette.fg,
            surfaceVariant = palette.elevated,
            outline = palette.border,
            error = palette.destructive
        )
    }
    CompositionLocalProvider(LocalDmColors provides palette) {
        MaterialTheme(colorScheme = m3Scheme, content = content)
    }
}

@Composable
internal fun BentoCard(
    modifier: Modifier = Modifier,
    inverted: Boolean = false,
    contentPadding: PaddingValues = PaddingValues(14.dp),
    content: @Composable ColumnScope.() -> Unit
) {
    val c = LocalDmColors.current
    val bgColor = if (inverted && !c.isLight) Color(0xFFFFFFFF) else c.surface
    val borderColor = if (inverted && !c.isLight) Color(0xFFDDE5E1) else c.border
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(14.dp),
        color = bgColor,
        border = BorderStroke(1.dp, borderColor)
    ) {
        Column(modifier = Modifier.padding(contentPadding), content = content)
    }
}

@Composable
internal fun DmLogo(size: Dp = 32.dp) {
    val c = LocalDmColors.current
    Canvas(modifier = Modifier.size(size)) {
        val w = this.size.width
        val h = this.size.height
        val radius = CornerRadius(w * 0.24f, h * 0.24f)
        drawRoundRect(color = Color(0xFF0E1113), cornerRadius = radius)
        drawRoundRect(
            color = c.primary.copy(alpha = 0.65f),
            cornerRadius = radius,
            style = Stroke(width = w * 0.055f)
        )
        val platterW = w * 0.52f
        val platterH = h * 0.14f
        val left = (w - platterW) / 2f
        val ys = listOf(h * 0.25f, h * 0.44f, h * 0.63f)
        ys.forEach { y ->
            drawRoundRect(
                color = c.primary,
                topLeft = Offset(left, y),
                size = Size(platterW, platterH),
                cornerRadius = CornerRadius(platterH / 2f, platterH / 2f)
            )
            drawCircle(
                color = Color(0xFF0E1113),
                radius = platterH * 0.25f,
                center = Offset(left + platterW - platterH * 0.65f, y + platterH / 2f)
            )
        }
    }
}

@Composable
internal fun DonutGauge(
    fraction: Float,
    centerText: String,
    color: Color,
    size: Dp = 64.dp,
    strokeWidth: Dp = 7.dp
) {
    val c = LocalDmColors.current
    val clamped = fraction.coerceIn(0f, 1f)
    Box(modifier = Modifier.size(size), contentAlignment = Alignment.Center) {
        Canvas(modifier = Modifier.fillMaxSize()) {
            val stroke = strokeWidth.toPx()
            val inset = stroke / 2f
            val arcSize = Size(this.size.width - stroke, this.size.height - stroke)
            drawArc(
                color = c.elevated,
                startAngle = 0f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = arcSize,
                style = Stroke(width = stroke, cap = StrokeCap.Round)
            )
            if (clamped > 0f) {
                drawArc(
                    color = color,
                    startAngle = -90f,
                    sweepAngle = clamped * 360f,
                    useCenter = false,
                    topLeft = Offset(inset, inset),
                    size = arcSize,
                    style = Stroke(width = stroke, cap = StrokeCap.Round)
                )
            }
        }
        Text(
            text = centerText,
            color = c.fg,
            fontSize = 13.sp,
            fontWeight = FontWeight.Bold,
            maxLines = 1
        )
    }
}

@Composable
internal fun ShareBar(
    fraction: Float,
    color: Color,
    trackColor: Color? = null,
    height: Dp = 6.dp,
    modifier: Modifier = Modifier
) {
    val c = LocalDmColors.current
    val clamped = fraction.coerceIn(0f, 1f)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(height)
            .clip(RoundedCornerShape(height / 2))
            .background(trackColor ?: c.elevated)
    ) {
        if (clamped > 0f) {
            Box(
                modifier = Modifier
                    .fillMaxWidth(clamped)
                    .fillMaxHeight()
                    .clip(RoundedCornerShape(height / 2))
                    .background(color)
            )
        }
    }
}

@Composable
internal fun GrowthAreaChart(
    points: List<Pair<String, Long>>,
    lineColor: Color,
    modifier: Modifier = Modifier
) {
    val c = LocalDmColors.current
    if (points.isEmpty()) {
        Box(
            modifier = modifier.fillMaxWidth().height(92.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                "Run scans over multiple days to plot storage trends.",
                color = c.dim,
                fontSize = 11.sp
            )
        }
        return
    }
    Column(modifier = modifier.fillMaxWidth()) {
        Canvas(
            modifier = Modifier
                .fillMaxWidth()
                .height(86.dp)
        ) {
            val w = size.width
            val h = size.height
            val padH = 8f
            val usableH = (h - padH * 2f).coerceAtLeast(1f)

            // Horizontal subtle grid lines
            listOf(0.25f, 0.5f, 0.75f).forEach { frac ->
                val gy = padH + usableH * frac
                drawLine(c.border.copy(alpha = 0.55f), Offset(0f, gy), Offset(w, gy), strokeWidth = 1f)
            }

            val minV = points.minOf { it.second }
            val maxV = points.maxOf { it.second }
            val span = (maxV - minV).coerceAtLeast(1L).toFloat()

            val coords = if (points.size == 1) {
                val y = h * 0.5f
                listOf(Offset(8f, y), Offset(w - 8f, y))
            } else {
                points.mapIndexed { idx, (_, value) ->
                    val x = 8f + (w - 16f) * (idx.toFloat() / (points.size - 1).toFloat())
                    val norm = if (maxV == minV) 0.5f else ((value - minV).toFloat() / span)
                    val y = padH + usableH * (1f - norm)
                    Offset(x, y)
                }
            }

            val fillPath = Path().apply {
                moveTo(coords.first().x, h)
                coords.forEach { pt -> lineTo(pt.x, pt.y) }
                lineTo(coords.last().x, h)
                close()
            }
            drawPath(
                path = fillPath,
                brush = Brush.verticalGradient(
                    colors = listOf(lineColor.copy(alpha = 0.34f), lineColor.copy(alpha = 0.02f))
                )
            )

            val linePath = Path().apply {
                moveTo(coords.first().x, coords.first().y)
                for (i in 1 until coords.size) {
                    lineTo(coords[i].x, coords[i].y)
                }
            }
            drawPath(
                path = linePath,
                color = lineColor,
                style = Stroke(width = 3f, cap = StrokeCap.Round, join = StrokeJoin.Round)
            )
            coords.forEach { pt ->
                drawCircle(color = c.surface, radius = 5f, center = pt)
                drawCircle(color = lineColor, radius = 3.2f, center = pt)
            }
        }
        Spacer(Modifier.height(4.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Text(points.first().first, color = c.dim, fontSize = 10.sp)
            Text(
                "${points.last().first} · ${fmtBytes(points.last().second)}",
                color = c.muted,
                fontSize = 10.sp,
                fontWeight = FontWeight.SemiBold
            )
        }
    }
}

@Composable
internal fun StatusPill(
    text: String,
    bg: Color,
    fg: Color,
    border: Color? = null,
    modifier: Modifier = Modifier
) {
    val shape = RoundedCornerShape(999.dp)
    Box(
        modifier = modifier
            .clip(shape)
            .background(bg)
            .then(if (border != null) Modifier.border(1.dp, border, shape) else Modifier)
            .padding(horizontal = 9.dp, vertical = 3.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = text,
            color = fg,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
internal fun PillChip(
    text: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val c = LocalDmColors.current
    val shape = RoundedCornerShape(999.dp)
    val bg = if (selected) c.primary else c.elevated
    val fg = if (selected) (if (c.isLight) Color.White else Color(0xFF06120A)) else c.muted
    val borderColor = if (selected) c.primary else c.border
    Box(
        modifier = modifier
            .clip(shape)
            .background(bg)
            .border(1.dp, borderColor, shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 11.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = text,
            color = fg,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

internal enum class NavTab(val label: String) {
    OVERVIEW("Overview"),
    USAGE("Usage"),
    CLEANUP("Cleanup"),
    DUPLICATES("Duplicates"),
    MORE("More")
}

@Composable
internal fun NavTabIcon(tab: NavTab, color: Color, size: Dp = 19.dp) {
    Canvas(modifier = Modifier.size(size)) {
        val w = this.size.width
        val h = this.size.height
        val sw = w * 0.1f
        when (tab) {
            NavTab.OVERVIEW -> {
                val cell = w * 0.34f
                val gap = w * 0.12f
                val ox = w * 0.1f
                listOf(
                    Offset(ox, ox),
                    Offset(ox + cell + gap, ox),
                    Offset(ox, ox + cell + gap),
                    Offset(ox + cell + gap, ox + cell + gap)
                ).forEach { pos ->
                    drawRoundRect(
                        color = color,
                        topLeft = pos,
                        size = Size(cell, cell),
                        cornerRadius = CornerRadius(w * 0.08f, w * 0.08f),
                        style = Stroke(width = sw)
                    )
                }
            }
            NavTab.USAGE -> {
                drawRoundRect(
                    color = color,
                    topLeft = Offset(w * 0.1f, h * 0.14f),
                    size = Size(w * 0.8f, h * 0.72f),
                    cornerRadius = CornerRadius(w * 0.12f, w * 0.12f),
                    style = Stroke(width = sw)
                )
                drawLine(color, Offset(w * 0.45f, h * 0.14f), Offset(w * 0.45f, h * 0.86f), sw)
                drawLine(color, Offset(w * 0.45f, h * 0.5f), Offset(w * 0.9f, h * 0.5f), sw)
            }
            NavTab.CLEANUP -> {
                drawLine(color, Offset(w * 0.5f, h * 0.1f), Offset(w * 0.5f, h * 0.45f), sw, StrokeCap.Round)
                drawRoundRect(
                    color = color,
                    topLeft = Offset(w * 0.22f, h * 0.45f),
                    size = Size(w * 0.56f, h * 0.42f),
                    cornerRadius = CornerRadius(w * 0.08f, w * 0.08f),
                    style = Stroke(width = sw)
                )
                drawLine(color, Offset(w * 0.38f, h * 0.65f), Offset(w * 0.38f, h * 0.87f), sw)
                drawLine(color, Offset(w * 0.62f, h * 0.65f), Offset(w * 0.62f, h * 0.87f), sw)
            }
            NavTab.DUPLICATES -> {
                drawRoundRect(
                    color = color,
                    topLeft = Offset(w * 0.14f, h * 0.24f),
                    size = Size(w * 0.52f, h * 0.6f),
                    cornerRadius = CornerRadius(w * 0.09f, w * 0.09f),
                    style = Stroke(width = sw)
                )
                drawRoundRect(
                    color = color,
                    topLeft = Offset(w * 0.34f, h * 0.14f),
                    size = Size(w * 0.52f, h * 0.6f),
                    cornerRadius = CornerRadius(w * 0.09f, w * 0.09f),
                    style = Stroke(width = sw)
                )
            }
            NavTab.MORE -> {
                val r = w * 0.09f
                val cy = h * 0.5f
                drawCircle(color = color, radius = r, center = Offset(w * 0.22f, cy))
                drawCircle(color = color, radius = r, center = Offset(w * 0.50f, cy))
                drawCircle(color = color, radius = r, center = Offset(w * 0.78f, cy))
            }
        }
    }
}

@Composable
internal fun LockBadgeIcon(color: Color, size: Dp = 13.dp) {
    Canvas(modifier = Modifier.size(size)) {
        val w = this.size.width
        val h = this.size.height
        val sw = w * 0.12f
        drawArc(
            color = color,
            startAngle = 180f,
            sweepAngle = 180f,
            useCenter = false,
            topLeft = Offset(w * 0.28f, h * 0.1f),
            size = Size(w * 0.44f, h * 0.44f),
            style = Stroke(width = sw, cap = StrokeCap.Round)
        )
        drawRoundRect(
            color = color,
            topLeft = Offset(w * 0.18f, h * 0.42f),
            size = Size(w * 0.64f, h * 0.48f),
            cornerRadius = CornerRadius(w * 0.12f, w * 0.12f)
        )
    }
}

internal fun fmtGb(bytes: Long): String {
    val gb = bytes / (1024.0 * 1024.0 * 1024.0)
    return if (gb >= 100.0) "${gb.roundToInt()} GB" else String.format(Locale.US, "%.2f GB", gb)
}

internal fun fmtBytes(bytes: Long): String {
    val units = arrayOf("B", "KB", "MB", "GB", "TB")
    var value = bytes.toDouble().coerceAtLeast(0.0)
    var idx = 0
    while (value >= 1024.0 && idx < units.lastIndex) {
        value /= 1024.0
        idx++
    }
    return if (idx == 0) "$bytes B" else String.format(Locale.US, "%.2f %s", value, units[idx])
}

internal fun fmtDate(millis: Long): String {
    if (millis <= 0L) return "-"
    return SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US).format(Date(millis))
}

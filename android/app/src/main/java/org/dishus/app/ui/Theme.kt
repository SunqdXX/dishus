package org.dishus.app.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import org.dishus.app.R

/**
 * DiShus look: black, warm white and greys; one muted clay for warnings and nothing else in
 * colour. One typeface, Geist, in a few weights. Dark only: the app
 * frames a PC screen, and black around it reads as a monitor bezel.
 */
@Immutable
data class Palette(
    val bg: Color,
    /** Cards and rows: lighter than the background, so they need no border. */
    val row: Color,
    val label: Color,
    val secondary: Color,
    /** Chevrons and disabled text only: too dim (2.9:1) for anything that must be read. */
    val tertiary: Color,
    /** Hairline between rows inside a card. */
    val separator: Color,
    /** Track behind controls (segmented control, text fields). */
    val fill: Color,
    /** The chosen segment, raised on [fill]. */
    val thumb: Color,
    /** Warnings and destructive actions: the only colour in the app. */
    val accent: Color,
    /** Overlays on the PC picture: translucent black. */
    val glass: Color,
    val glassBorder: Color,
    val keyboardBg: Color,
    val key: Color,
    val keyFunction: Color,
    val keyPressed: Color,
    val keyLabel: Color,
)

val Mono = Palette(
    bg = Color(0xFF000000),
    row = Color(0xFF151515),
    label = Color(0xFFF2F1EC),
    secondary = Color(0xFF908E89),
    tertiary = Color(0xFF5C5A56),
    separator = Color(0xFF262626),
    fill = Color(0xFF212121),
    thumb = Color(0xFF3D3D3D),
    accent = Color(0xFFD27A5E),
    glass = Color(0xB30B0B0B),
    glassBorder = Color(0x26FFFFFF),
    keyboardBg = Color(0xFF000000),
    key = Color(0xFF222222),
    keyFunction = Color(0xFF141414),
    keyPressed = Color(0xFF454545),
    keyLabel = Color(0xFFF2F1EC),
)

val LocalPalette = staticCompositionLocalOf { Mono }

/** Shortcut: `P.label`, `P.row`, … inside composables. */
val P: Palette @Composable get() = LocalPalette.current

/** Geist (OFL, bundled): one variable file, one entry per weight. Weights up to 900 because the
 * system "Bold text" setting adds 300 to every weight the app asks for. */
@OptIn(ExperimentalTextApi::class)
val Geist = FontFamily(
    (3..9).map { w ->
        val weight = FontWeight(w * 100)
        Font(R.font.geist, weight, variationSettings = FontVariation.Settings(FontVariation.weight(w * 100)))
    },
)

private fun style(size: Int, weight: FontWeight, line: Int, track: Double = 0.0) =
    TextStyle(fontFamily = Geist, fontSize = size.sp, fontWeight = weight, lineHeight = line.sp, letterSpacing = track.em)

// Two weights only: SemiBold for titles and buttons, Normal for the rest.
private val Type = Typography(
    headlineLarge = style(40, FontWeight.SemiBold, 44, -0.035),
    headlineSmall = style(24, FontWeight.SemiBold, 30, -0.02),
    titleLarge = style(20, FontWeight.SemiBold, 26, -0.01),
    titleMedium = style(17, FontWeight.SemiBold, 22, -0.01),
    titleSmall = style(15, FontWeight.SemiBold, 20),
    bodyLarge = style(17, FontWeight.Normal, 22, -0.01),
    bodyMedium = style(15, FontWeight.Normal, 20),
    bodySmall = style(13, FontWeight.Normal, 18),
    labelLarge = style(16, FontWeight.SemiBold, 20),
    labelMedium = style(13, FontWeight.SemiBold, 18),
    labelSmall = style(12, FontWeight.Normal, 16, 0.02),
    displayLarge = style(57, FontWeight.Normal, 64),
    displayMedium = style(45, FontWeight.Normal, 52),
    displaySmall = style(36, FontWeight.Normal, 44),
)

private val Corners = Shapes(
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(14.dp),
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(22.dp),
)

@Composable
fun DishusTheme(content: @Composable () -> Unit) {
    val p = Mono
    val dialog = Color(0xFF161616)
    // Material components (sliders, dialogs, menus, fields) take these roles: white on black.
    val scheme = darkColorScheme(
        primary = p.label,
        onPrimary = Color.Black,
        primaryContainer = p.fill,
        onPrimaryContainer = p.label,
        secondary = p.label,
        onSecondary = Color.Black,
        secondaryContainer = p.fill,
        onSecondaryContainer = p.label,
        tertiary = p.accent,
        background = p.bg,
        onBackground = p.label,
        surface = p.bg,
        onSurface = p.label,
        surfaceVariant = p.fill,
        onSurfaceVariant = p.secondary,
        surfaceContainerLowest = p.bg,
        surfaceContainerLow = Color(0xFF0C0C0C),
        surfaceContainer = dialog,
        surfaceContainerHigh = dialog,
        surfaceContainerHighest = p.fill,
        inverseSurface = p.label,
        inverseOnSurface = Color.Black,
        outline = p.tertiary,
        outlineVariant = p.separator,
        error = p.accent,
        onError = Color.Black,
        scrim = Color(0xCC000000),
    )
    CompositionLocalProvider(LocalPalette provides p) {
        MaterialTheme(colorScheme = scheme, typography = Type, shapes = Corners, content = content)
    }
}

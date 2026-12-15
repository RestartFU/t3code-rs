package com.restartfu.t3coders.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import com.restartfu.t3coders.R
import com.restartfu.t3coders.core.StatusTone

@Immutable
data class Palette(
    val dark: Boolean,
    val screen: Color,
    val card: Color,
    val groupedCard: Color,
    val header: Color,
    val headerBorder: Color,
    val foreground: Color,
    val muted: Color,
    val tertiary: Color,
    val border: Color,
    val borderSubtle: Color,
    val subtle: Color,
    val rowHover: Color,
    val composerSurface: Color,
    val composerBorder: Color,
    val primary: Color,
    val onPrimary: Color,
    val primaryText: Color,
    val warning: Color,
    val onWarning: Color,
    val danger: Color,
    val onDanger: Color,
    val link: Color,
    val codeBackground: Color,
    val userBubble: Color,
    val userFence: Color,
    val userCode: Color,
    val info: Color,
    val success: Color,
    val indigo: Color,
    val guest: Color,
    val merged: Color,
    val closed: Color,
) {
    fun tone(tone: StatusTone): Color = when (tone) {
        StatusTone.INFO -> info
        StatusTone.MUTED -> muted
        StatusTone.WARNING -> onWarning
        StatusTone.INDIGO -> indigo
        StatusTone.GUEST -> guest
        StatusTone.ERROR -> onDanger
        StatusTone.SUCCESS -> success
    }
}

val LightPalette = Palette(
    dark = false,
    screen = Color(0xFFFCFCFC),
    card = Color(0xFFFFFFFF),
    groupedCard = Color(0xFFF4F4F5),
    header = Color(0xFFFCFCFC),
    headerBorder = Color(0xFFE4E4E7),
    foreground = Color(0xFF27272A),
    muted = Color(0xFF6F6F79),
    tertiary = Color(0xFF71717B),
    border = Color(0xFFE4E4E7),
    borderSubtle = Color(0xB3E4E4E7),
    subtle = Color(0xFFFAFAFA),
    rowHover = Color(0xFFF4F4F5),
    composerSurface = Color(0xF0F4F4F5),
    composerBorder = Color(0xCCE4E4E7),
    primary = Color(0xFF1B4ED8),
    onPrimary = Color.White,
    primaryText = Color(0xFF1B4ED8),
    warning = Color(0xFFFCF4E8),
    onWarning = Color(0xFFBB4D00),
    danger = Color(0xFFFCEBEC),
    onDanger = Color(0xFFC10007),
    link = Color(0xFF1B4ED8),
    codeBackground = Color(0xFFFFFFFF),
    userBubble = Color(0xFFEFEFF1),
    userFence = Color(0x29000000),
    userCode = Color(0x2E27272A),
    info = Color(0xFF0084D1),
    success = Color(0xFF009966),
    indigo = Color(0xFF4F39F6),
    guest = Color(0xFFC800DE),
    merged = Color(0xFF7F22FE),
    closed = Color(0xFFEC003F),
)

val DarkPalette = Palette(
    dark = true,
    screen = Color(0xFF0A0A0A),
    card = Color(0xFF111111),
    groupedCard = Color(0xFF1A1B1B),
    header = Color(0xFF0A0A0A),
    headerBorder = Color(0xFF191919),
    foreground = Color(0xFFF5F5F5),
    muted = Color(0xFF838383),
    tertiary = Color(0xFF818181),
    border = Color(0xFF191919),
    borderSubtle = Color(0xB3191919),
    subtle = Color(0xFF111111),
    rowHover = Color(0xFF141414),
    composerSurface = Color(0xE61A1B1B),
    composerBorder = Color(0xCC191919),
    primary = Color(0xFF346BF1),
    onPrimary = Color.White,
    primaryText = Color(0xFF4B7CF3),
    warning = Color(0xFF312108),
    onWarning = Color(0xFFFFB900),
    danger = Color(0xFF301214),
    onDanger = Color(0xFFFF6467),
    link = Color(0xFF3B70F1),
    codeBackground = Color(0xFF111111),
    userBubble = Color(0xFF161616),
    userFence = Color(0x47000000),
    userCode = Color(0x2EF5F5F5),
    info = Color(0xFF00BCFF),
    success = Color(0xFF00D492),
    indigo = Color(0xFFA3B3FF),
    guest = Color(0xFFF4A8FF),
    merged = Color(0xFFA684FF),
    closed = Color(0xFFFF637E),
)

private val ProjectColors = mapOf(
    "gray" to Color(0xFF6A7282),
    "red" to Color(0xFFFB2C36),
    "orange" to Color(0xFFFF6900),
    "amber" to Color(0xFFFE9A00),
    "yellow" to Color(0xFFF0B100),
    "lime" to Color(0xFF7CCF00),
    "green" to Color(0xFF00C950),
    "emerald" to Color(0xFF00BC7D),
    "teal" to Color(0xFF00BBA7),
    "cyan" to Color(0xFF00B8DB),
    "sky" to Color(0xFF00A6F4),
    "blue" to Color(0xFF2B7FFF),
    "indigo" to Color(0xFF615FFF),
    "violet" to Color(0xFF8E51FF),
    "purple" to Color(0xFFAD46FF),
    "fuchsia" to Color(0xFFE12AFB),
    "pink" to Color(0xFFF6339A),
    "rose" to Color(0xFFFF2056),
)

fun projectColor(name: String): Color = ProjectColors[name] ?: ProjectColors.getValue("gray")

@OptIn(ExperimentalTextApi::class)
private fun dmSans(weight: FontWeight) = Font(
    R.font.dm_sans,
    weight,
    variationSettings = FontVariation.Settings(FontVariation.weight(weight.weight)),
)

val DmSans = FontFamily(
    dmSans(FontWeight.Normal),
    dmSans(FontWeight.Medium),
    dmSans(FontWeight.Bold),
)

object Type {
    private fun style(size: Int, line: Int) =
        TextStyle(fontFamily = DmSans, fontSize = size.sp, lineHeight = line.sp)

    val caption = style(12, 16)
    val label = style(13, 17)
    val footnote = style(14, 19)
    val body = style(16, 23)
    val headline = style(18, 23)
    val title = style(21, 28)
    val largeTitle = style(26, 32)
}

val LocalPalette = staticCompositionLocalOf { LightPalette }

val palette: Palette
    @Composable get() = LocalPalette.current

@Composable
fun AppTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val colors = if (dark) DarkPalette else LightPalette
    val scheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = colors.primary,
        onPrimary = colors.onPrimary,
        background = colors.screen,
        onBackground = colors.foreground,
        surface = colors.screen,
        onSurface = colors.foreground,
        surfaceContainer = colors.card,
        surfaceContainerHigh = colors.card,
        onSurfaceVariant = colors.muted,
        outline = colors.border,
    )
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(
            LocalPalette provides colors,
            LocalTextSelectionColors provides TextSelectionColors(
                handleColor = colors.primary,
                backgroundColor = colors.primary.copy(alpha = 0.3f),
            ),
            content = content,
        )
    }
}

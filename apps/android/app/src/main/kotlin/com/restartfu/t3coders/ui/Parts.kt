package com.restartfu.t3coders.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun Symbol(icon: ImageVector, size: Dp, color: Color, modifier: Modifier = Modifier) {
    Image(icon, null, modifier.size(size), colorFilter = ColorFilter.tint(color))
}

@Composable
fun Label(
    text: String,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    weight: FontWeight = FontWeight.Normal,
    maxLines: Int = Int.MAX_VALUE,
    align: TextAlign? = null,
) {
    Text(
        text,
        modifier,
        color = color,
        style = style,
        fontWeight = weight,
        maxLines = maxLines,
        overflow = TextOverflow.Ellipsis,
        textAlign = align,
    )
}

@Composable
fun IconAction(
    icon: ImageVector,
    description: String,
    onClick: () -> Unit,
    color: Color = palette.foreground,
    size: Dp = 48.dp,
    iconSize: Dp = 24.dp,
    enabled: Boolean = true,
) {
    Box(
        Modifier
            .size(size)
            .alpha(if (enabled) 1f else 0.38f)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = ripple(bounded = false, radius = 20.dp),
                enabled = enabled,
                role = Role.Button,
                onClick = onClick,
            )
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) { Symbol(icon, iconSize, color) }
}

@Composable
fun AppBar(
    title: String,
    subtitle: String? = null,
    onBack: (() -> Unit)? = null,
    border: Boolean = true,
    titleContent: (@Composable () -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    Column(Modifier.fillMaxWidth().background(palette.header)) {
        Row(
            Modifier
                .statusBarsPadding()
                .padding(top = 4.dp, bottom = 7.dp, end = 4.dp)
                .height(56.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (onBack != null) {
                Box(Modifier.padding(start = 4.dp)) { IconAction(Icons.ArrowLeft, "Navigate up", onBack) }
            }
            Column(Modifier.weight(1f).padding(start = if (onBack == null) 16.dp else 4.dp)) {
                if (titleContent != null) {
                    titleContent()
                } else {
                    Label(
                        title,
                        Type.title,
                        palette.foreground,
                        Modifier.semantics { heading() },
                        maxLines = 1,
                    )
                }
                if (!subtitle.isNullOrEmpty()) Label(subtitle, Type.label, palette.muted, maxLines = 1)
            }
            actions()
        }
        if (border) Box(Modifier.fillMaxWidth().height(1.dp).background(palette.headerBorder))
    }
}

enum class Tone { Primary, Secondary, Danger, Text }

@Composable
fun AppButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tone: Tone = Tone.Secondary,
    enabled: Boolean = true,
) {
    val (background, foreground) = when (tone) {
        Tone.Primary -> palette.primary to palette.onPrimary
        Tone.Secondary -> palette.groupedCard to palette.foreground
        Tone.Danger -> palette.danger to palette.onDanger
        Tone.Text -> Color.Transparent to palette.primaryText
    }
    Box(
        modifier
            .heightIn(min = 48.dp)
            .alpha(if (enabled) 1f else 0.5f)
            .clip(CircleShape)
            .background(background)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 24.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) { Label(text, Type.footnote, foreground, weight = FontWeight.Medium, align = TextAlign.Center) }
}

@Composable
fun ProjectIcon(monogram: String, color: String, size: Dp = 20.dp) {
    val tint = projectColor(color)
    Box(
        Modifier.size(size).clip(RoundedCornerShape(size * 0.25f)).background(tint.copy(alpha = 0.15f)),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            monogram,
            color = tint,
            style = TextStyle(
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = (size.value * 0.46f).sp,
                lineHeight = size.value.sp,
            ),
        )
    }
}

@Composable
fun ProviderIcon(driver: String, size: Dp = 14.dp) {
    when {
        driver.startsWith("claude") -> Symbol(Icons.Claude, size, Color(0xFFD97757))
        driver == "codex" -> Symbol(Icons.OpenAi, size, palette.foreground)
        else -> Symbol(Icons.Terminal, size, palette.muted)
    }
}

fun machineIcon(machine: String?): ImageVector? = when (machine) {
    "laptop" -> Icons.Laptop
    "desktop" -> Icons.Monitor
    "server" -> Icons.Server
    "cloud" -> Icons.Cloud
    else -> null
}

@Composable
fun EmptyState(
    title: String,
    detail: String,
    modifier: Modifier = Modifier,
    action: (@Composable ColumnScope.() -> Unit)? = null,
) {
    Column(
        modifier.fillMaxWidth().padding(28.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Label(title, Type.title, palette.foreground, weight = FontWeight.Bold, align = TextAlign.Center)
        Label(detail, Type.body, palette.muted, Modifier.padding(top = 7.dp), align = TextAlign.Center)
        if (action != null) {
            Box(Modifier.height(18.dp))
            action()
        }
    }
}

@Composable
fun Gap(width: Dp) = Box(Modifier.width(width))

package com.restartfu.t3coders.ui

import android.content.ClipData
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.restartfu.t3coders.core.MarkdownBlock
import com.restartfu.t3coders.core.Span
import kotlinx.coroutines.launch

private val BlockGap = 12.dp

@Composable
fun Markdown(blocks: List<MarkdownBlock>, modifier: Modifier = Modifier, user: Boolean = false) {
    SelectionContainer(modifier) { Blocks(blocks, user, 0) }
}

@Composable
private fun Blocks(blocks: List<MarkdownBlock>, user: Boolean, depth: Int) {
    Column(verticalArrangement = Arrangement.spacedBy(if (depth > 0) 4.dp else BlockGap)) {
        for (block in blocks) Block(block, user, depth)
    }
}

private fun webLink(target: String) =
    target.startsWith("https://") || target.startsWith("http://") || target.startsWith("mailto:")

private fun inline(spans: List<Span>, colors: Palette, user: Boolean): AnnotatedString = buildAnnotatedString {
    val link = if (user) colors.primaryText else colors.link
    for (span in spans) {
        val style = SpanStyle(
            fontWeight = if (span.bold) FontWeight.Bold else null,
            fontStyle = if (span.italic) FontStyle.Italic else null,
            textDecoration = if (span.strike) TextDecoration.LineThrough else null,
            fontFamily = if (span.code) FontFamily.Monospace else null,
            fontSize = if (span.code) 14.sp else androidx.compose.ui.unit.TextUnit.Unspecified,
            background = when {
                !span.code -> androidx.compose.ui.graphics.Color.Unspecified
                user -> colors.userCode
                else -> colors.foreground.copy(alpha = 0.1f)
            },
            color = if (span.link != null) link else androidx.compose.ui.graphics.Color.Unspecified,
        )
        val target = span.link
        if (target != null && webLink(target)) {
            withLink(LinkAnnotation.Url(target, TextLinkStyles(style))) { append(span.text) }
        } else {
            withStyle(style) { append(span.text) }
        }
    }
}

@Composable
private fun Spans(
    spans: List<Span>,
    style: TextStyle,
    user: Boolean,
    modifier: Modifier = Modifier,
    weight: FontWeight? = null,
) {
    val colors = palette
    val text = remember(spans, colors, user) { inline(spans, colors, user) }
    Text(text, modifier, color = colors.foreground, style = style, fontWeight = weight)
}

private val HeadingSizes = listOf(21, 19, 17, 15, 15, 15)

private fun marker(start: ULong?, index: Int, depth: Int): String = when {
    start != null -> "${start + index.toULong()}."
    depth % 3 == 0 -> "•"
    depth % 3 == 1 -> "◦"
    else -> "▪"
}

@Composable
private fun Block(block: MarkdownBlock, user: Boolean, depth: Int) {
    when (block) {
        is MarkdownBlock.Paragraph -> Spans(block.spans, Type.body, user)
        is MarkdownBlock.Heading -> {
            val size = HeadingSizes[(block.level.toInt() - 1).coerceIn(0, 5)]
            Spans(
                block.spans,
                Type.body.copy(fontSize = size.sp, lineHeight = (size * 1.35f).sp),
                user,
                weight = FontWeight.Bold,
            )
        }
        is MarkdownBlock.ItemList -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            block.items.forEachIndexed { index, item ->
                Row {
                    Label(
                        marker(block.start, index, depth),
                        Type.body,
                        palette.muted,
                        Modifier.widthIn(min = 22.dp).padding(end = 6.dp),
                        align = TextAlign.End,
                    )
                    Box(Modifier.weight(1f)) { Blocks(item.blocks, user, depth + 1) }
                }
            }
        }
        is MarkdownBlock.Quote -> Row(Modifier.height(IntrinsicSize.Min)) {
            Box(Modifier.width(3.dp).fillMaxHeight().background(palette.border))
            Box(Modifier.padding(start = 12.dp)) { Blocks(block.blocks, user, depth + 1) }
        }
        is MarkdownBlock.Code -> Code(block.language, block.text, user)
        is MarkdownBlock.Rule -> Box(Modifier.fillMaxWidth().height(1.dp).background(palette.border))
        is MarkdownBlock.Table -> Column(Modifier.horizontalScroll(rememberScrollState())) {
            val rows = listOf(block.head) + block.rows.map { it.cells }
            rows.forEachIndexed { index, cells ->
                Row {
                    for (cell in cells) {
                        Spans(
                            cell.spans,
                            Type.footnote,
                            user,
                            Modifier.width(140.dp).padding(vertical = 7.dp).padding(end = 12.dp),
                            weight = if (index == 0) FontWeight.Bold else null,
                        )
                    }
                }
                Box(Modifier.width((140 * block.head.size).dp).height(1.dp).background(palette.border))
            }
        }
        is MarkdownBlock.Image -> Label(
            block.alt.ifEmpty { "Image" },
            Type.footnote,
            palette.muted,
            Modifier
                .clip(RoundedCornerShape(12.dp))
                .background(palette.subtle)
                .border(1.dp, palette.border, RoundedCornerShape(12.dp))
                .padding(horizontal = 12.dp, vertical = 8.dp),
        )
    }
}

@Composable
private fun Code(language: String?, text: String, user: Boolean) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val shape = RoundedCornerShape(12.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (user) palette.userFence else palette.codeBackground)
            .border(1.dp, palette.border, shape),
    ) {
        Row(Modifier.padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Label(
                language ?: "text",
                Type.caption.copy(fontFamily = FontFamily.Monospace),
                palette.muted,
                Modifier.weight(1f),
                maxLines = 1,
            )
            IconAction(
                Icons.Copy,
                "Copy code",
                { scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("code", text))) } },
                color = palette.muted,
                size = 36.dp,
                iconSize = 14.dp,
            )
        }
        Text(
            text,
            Modifier
                .horizontalScroll(rememberScrollState())
                .padding(start = 12.dp, end = 12.dp, bottom = 12.dp),
            color = palette.foreground,
            style = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 13.sp, lineHeight = 19.sp),
            softWrap = false,
        )
    }
}

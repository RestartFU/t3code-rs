package com.restartfu.t3coders.ui

import android.content.ClipData
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.restartfu.t3coders.core.ApprovalView
import com.restartfu.t3coders.core.Connection
import com.restartfu.t3coders.core.Decision
import com.restartfu.t3coders.core.Disclosure
import com.restartfu.t3coders.core.Entry
import com.restartfu.t3coders.core.EntryContent
import com.restartfu.t3coders.core.QuestionView
import com.restartfu.t3coders.core.QuestionsView
import com.restartfu.t3coders.core.ThreadScreen
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.launch

interface ThreadActions {
    fun back()
    fun send(text: String)
    fun stop()
    fun clearUnsent()
    fun toggle(disclosure: Disclosure)
    fun approve(approval: ApprovalView, decision: Decision)
    fun answer(request: QuestionsView, answers: Map<String, List<String>>)
    fun setSettled(settled: Boolean)
    fun setPinned(pinned: Boolean)
}

private fun clock(atMs: Long?): String =
    atMs?.let { DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it)) }.orEmpty()

@Composable
fun ThreadScreenView(thread: ThreadScreen, actions: ThreadActions) {
    Column(Modifier.fillMaxSize().background(palette.screen).imePadding()) {
        ThreadBar(thread, actions)
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
            val bubbleWidth = (minOf(maxWidth, 640.dp) - 28.dp) * 0.85f
            when {
                thread.loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator(Modifier.size(28.dp), color = palette.muted, strokeWidth = 3.dp)
                }
                thread.entries.isEmpty() -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    EmptyState(
                        if (thread.draft) thread.project else "No messages yet",
                        if (thread.draft) "Describe a task to start a new thread." else "Send a message to start.",
                    )
                }
                else -> LazyColumn(
                    Modifier.widthIn(max = 640.dp).fillMaxSize(),
                    reverseLayout = true,
                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp),
                ) {
                    items(thread.entries.asReversed(), key = { it.key }) { EntryRow(it, bubbleWidth, actions) }
                }
            }
        }
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(start = 12.dp, end = 12.dp, top = 6.dp, bottom = 8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            val approval = thread.approvals.firstOrNull()
            val questions = thread.questions.firstOrNull()
            Column(Modifier.widthIn(max = 640.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (approval != null) {
                    ApprovalCard(approval) { actions.approve(approval, it) }
                } else if (questions != null) {
                    QuestionsCard(questions) { actions.answer(questions, it) }
                }
                Composer(thread, actions)
            }
        }
    }
}

@Composable
private fun ThreadBar(thread: ThreadScreen, actions: ThreadActions) {
    var menu by remember { mutableStateOf(false) }
    val subtitle = when (thread.connection) {
        Connection.CONNECTED -> thread.project
        Connection.CONNECTING -> "Connecting"
        Connection.RECONNECTING -> "Reconnecting"
        Connection.FAILED -> "Offline"
    }
    AppBar(thread.title, subtitle, actions::back) {
        if (!thread.draft) {
            Box {
                IconAction(Icons.EllipsisVertical, "More actions", { menu = true })
                DropdownMenu(menu, { menu = false }, containerColor = palette.card) {
                    RowAction(
                        if (thread.settled) "Un-settle" else "Settle",
                        if (thread.settled) Icons.Undo2 else Icons.Check,
                    ) {
                        menu = false
                        actions.setSettled(!thread.settled)
                    }
                    RowAction(
                        if (thread.pinned) "Unpin" else "Pin",
                        if (thread.pinned) Icons.PinOff else Icons.Pin,
                    ) {
                        menu = false
                        actions.setPinned(!thread.pinned)
                    }
                }
            }
        }
    }
}

@Composable
private fun EntryRow(entry: Entry, bubbleWidth: Dp, actions: ThreadActions) {
    when (val content = entry.content) {
        is EntryContent.User -> Column(
            Modifier.fillMaxWidth().padding(bottom = 7.dp),
            horizontalAlignment = Alignment.End,
        ) {
            Markdown(
                content.blocks,
                Modifier
                    .widthIn(max = bubbleWidth)
                    .clip(RoundedCornerShape(20.dp))
                    .background(palette.userBubble)
                    .padding(horizontal = 12.dp, vertical = 9.dp),
                user = true,
            )
            Label(
                clock(content.atMs),
                Type.label,
                palette.muted,
                Modifier.padding(top = 4.dp, end = 2.dp),
                weight = FontWeight.Medium,
            )
        }
        is EntryContent.Assistant -> Markdown(
            content.blocks,
            Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, top = 8.dp, bottom = 4.dp),
        )
        is EntryContent.AssistantMeta -> AssistantMeta(content)
        is EntryContent.Work -> WorkRow(content, actions)
        is EntryContent.Fold -> Column(
            Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button) { actions.toggle(content.disclosure) },
        ) {
            Row(
                Modifier.heightIn(min = 44.dp).padding(horizontal = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Label(content.label, Type.footnote, palette.muted, weight = FontWeight.Medium, maxLines = 1)
                Chevron(content.disclosure.expanded)
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(palette.borderSubtle))
        }
        is EntryContent.Working -> Row(
            Modifier.heightIn(min = 36.dp).padding(horizontal = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CircularProgressIndicator(Modifier.size(12.dp), color = palette.info, strokeWidth = 2.dp)
            Label(content.label, Type.footnote, palette.muted, weight = FontWeight.Medium, maxLines = 1)
        }
        is EntryContent.Notice -> Label(
            content.label,
            Type.label,
            palette.muted,
            Modifier.fillMaxWidth().padding(vertical = 8.dp, horizontal = 5.dp),
        )
    }
}

@Composable
private fun Chevron(expanded: Boolean) =
    Symbol(Icons.ChevronRight, 12.dp, palette.muted, Modifier.rotate(if (expanded) 90f else 0f))

@Composable
private fun WorkRow(content: EntryContent.Work, actions: ThreadActions) {
    var open by rememberSaveable { mutableStateOf(false) }
    val disclosure = content.disclosure
    val detail = content.detail?.takeIf { it.isNotBlank() }
    val expandable = disclosure != null || detail != null
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(6.dp))
            .clickable(enabled = expandable, role = Role.Button) {
                if (disclosure != null) actions.toggle(disclosure) else open = !open
            }
            .padding(horizontal = 5.dp),
    ) {
        Row(
            Modifier.heightIn(min = 32.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Label(
                content.label.ifBlank { detail.orEmpty() },
                Type.footnote,
                palette.muted,
                Modifier.weight(1f, fill = false),
                maxLines = 1,
            )
            if (expandable) Chevron(disclosure?.expanded ?: open)
        }
        if (open && detail != null) {
            Label(
                detail,
                Type.caption.copy(fontFamily = FontFamily.Monospace),
                palette.foreground,
                Modifier
                    .fillMaxWidth()
                    .padding(bottom = 6.dp)
                    .heightIn(max = 240.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(palette.codeBackground)
                    .verticalScroll(rememberScrollState())
                    .padding(10.dp),
            )
        }
    }
}

@Composable
private fun AssistantMeta(content: EntryContent.AssistantMeta) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    Row(Modifier.padding(bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        IconAction(
            Icons.Copy,
            "Copy message",
            { scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("message", content.text))) } },
            color = palette.muted,
            size = 36.dp,
            iconSize = 15.dp,
        )
        IconAction(
            Icons.Share2,
            "Share message",
            {
                val share = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, content.text)
                context.startActivity(Intent.createChooser(share, null))
            },
            color = palette.muted,
            size = 36.dp,
            iconSize = 15.dp,
        )
        Label(clock(content.atMs), Type.label, palette.muted, weight = FontWeight.Medium)
    }
}

@Composable
private fun RequestCard(title: String, content: @Composable () -> Unit) {
    val shape = RoundedCornerShape(20.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(palette.card)
            .border(1.dp, palette.border, shape)
            .heightIn(max = 420.dp)
            .verticalScroll(rememberScrollState())
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Label(title, Type.headline, palette.foreground, weight = FontWeight.Bold)
        content()
    }
}

private fun approvalTitle(kind: String) = when {
    "command" in kind -> "Command approval requested"
    "file_read" in kind || "file-read" in kind -> "File-read approval requested"
    "file" in kind -> "File-change approval requested"
    else -> "Approval requested"
}

@Composable
private fun ApprovalCard(approval: ApprovalView, onDecide: (Decision) -> Unit) {
    var decided by remember(approval.requestId) { mutableStateOf(false) }
    RequestCard(approvalTitle(approval.kind)) {
        approval.detail?.let { Label(it, Type.footnote, palette.muted) }
        approval.reason?.let { Label(it, Type.label, palette.onWarning) }
        if (!approval.canRespond) {
            Label(
                "The provider process for this request is no longer available. " +
                    "Interrupt or restart the run to continue.",
                Type.footnote,
                palette.muted,
            )
        }
        for (option in approval.options) {
            AppButton(
                option.label,
                {
                    decided = true
                    onDecide(option.decision)
                },
                Modifier.fillMaxWidth(),
                when (option.decision) {
                    Decision.ACCEPT -> Tone.Primary
                    Decision.DECLINE -> Tone.Danger
                    else -> Tone.Secondary
                },
                enabled = approval.canRespond && !decided,
            )
        }
    }
}

@Composable
private fun QuestionsCard(request: QuestionsView, onAnswer: (Map<String, List<String>>) -> Unit) {
    val chosen = remember(request.requestId) { mutableStateMapOf<String, List<String>>() }
    val written = remember(request.requestId) { mutableStateMapOf<String, String>() }
    var sent by remember(request.requestId) { mutableStateOf(false) }
    val answers = request.questions.associate { question ->
        val own = written[question.id]?.trim().orEmpty()
        question.id to if (own.isNotEmpty()) listOf(own) else chosen[question.id].orEmpty()
    }
    RequestCard("Your input is needed") {
        for (question in request.questions) {
            Question(
                question,
                chosen[question.id].orEmpty(),
                written[question.id].orEmpty(),
                onChoose = { label ->
                    written.remove(question.id)
                    val current = chosen[question.id].orEmpty()
                    chosen[question.id] = when {
                        !question.multiSelect -> listOf(label)
                        label in current -> current - label
                        else -> current + label
                    }
                },
                onWrite = { written[question.id] = it },
            )
        }
        AppButton(
            "Submit",
            {
                sent = true
                onAnswer(answers)
            },
            Modifier.fillMaxWidth(),
            Tone.Primary,
            enabled = !sent && answers.values.all { it.isNotEmpty() },
        )
    }
}

@Composable
private fun Question(
    question: QuestionView,
    chosen: List<String>,
    written: String,
    onChoose: (String) -> Unit,
    onWrite: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        question.header?.let { Label(it, Type.label, palette.muted, weight = FontWeight.Medium) }
        Label(question.question, Type.body, palette.foreground)
        for (option in question.options) {
            val selected = option.label in chosen && written.isBlank()
            val shape = RoundedCornerShape(12.dp)
            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(shape)
                    .background(if (selected) palette.primary.copy(alpha = 0.15f) else palette.groupedCard)
                    .border(1.dp, if (selected) palette.primary else palette.borderSubtle, shape)
                    .clickable(role = if (question.multiSelect) Role.Checkbox else Role.RadioButton) {
                        onChoose(option.label)
                    }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
            ) {
                Label(option.label, Type.footnote, palette.foreground, weight = FontWeight.Medium)
                option.description?.let { Label(it, Type.label, palette.muted) }
            }
        }
        Box(
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(palette.groupedCard)
                .padding(horizontal = 12.dp, vertical = 10.dp),
        ) {
            if (written.isEmpty()) Label("Write your own answer", Type.footnote, palette.muted)
            BasicTextField(
                written,
                onWrite,
                Modifier.fillMaxWidth(),
                textStyle = Type.footnote.copy(color = palette.foreground),
                cursorBrush = SolidColor(palette.primary),
            )
        }
    }
}

@Composable
private fun Composer(thread: ThreadScreen, actions: ThreadActions) {
    var text by rememberSaveable(thread.threadId) { mutableStateOf("") }
    val unsent = thread.unsent
    LaunchedEffect(unsent) {
        if (unsent != null) {
            if (text.isBlank()) text = unsent
            actions.clearUnsent()
        }
    }
    val connected = thread.connection == Connection.CONNECTED
    val canSend = connected && text.isNotBlank() && !thread.loading
    val shape = RoundedCornerShape(27.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(palette.composerSurface)
            .border(1.dp, palette.composerBorder, shape)
            .padding(start = 16.dp, end = 5.dp, top = 5.dp, bottom = 5.dp),
    ) {
        Box(Modifier.fillMaxWidth().padding(top = 6.dp, end = 8.dp)) {
            if (text.isEmpty()) {
                Label(if (connected) "Ask anything" else "Waiting to reconnect", Type.body, palette.muted, maxLines = 1)
            }
            BasicTextField(
                text,
                { text = it },
                Modifier.fillMaxWidth().semantics { contentDescription = "Message" },
                textStyle = Type.body.copy(color = palette.foreground),
                cursorBrush = SolidColor(palette.primary),
                maxLines = 6,
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Label(thread.model, Type.label, palette.muted, Modifier.weight(1f), weight = FontWeight.Medium, maxLines = 1)
            if (thread.working && text.isBlank()) {
                RoundAction("Stop agent", palette.danger, connected, actions::stop) {
                    Box(Modifier.size(11.dp).clip(RoundedCornerShape(2.dp)).background(palette.onDanger))
                }
            } else {
                RoundAction(
                    "Send message",
                    if (canSend) palette.primary else palette.foreground.copy(alpha = 0.12f),
                    canSend,
                    {
                        actions.send(text)
                        text = ""
                    },
                ) {
                    Symbol(
                        Icons.ArrowUp,
                        16.dp,
                        if (canSend) palette.onPrimary else palette.foreground.copy(alpha = 0.38f),
                    )
                }
            }
        }
    }
}

@Composable
private fun RoundAction(
    description: String,
    background: androidx.compose.ui.graphics.Color,
    enabled: Boolean,
    onClick: () -> Unit,
    content: @Composable () -> Unit,
) {
    Box(
        Modifier
            .size(44.dp)
            .clip(CircleShape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier.size(30.dp).clip(CircleShape).background(background),
            contentAlignment = Alignment.Center,
        ) { content() }
    }
}

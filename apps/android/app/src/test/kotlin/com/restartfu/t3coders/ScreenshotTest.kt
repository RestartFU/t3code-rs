package com.restartfu.t3coders

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onRoot
import com.github.takahirom.roborazzi.captureRoboImage
import com.restartfu.t3coders.core.ApprovalOption
import com.restartfu.t3coders.core.ApprovalView
import com.restartfu.t3coders.core.Cell
import com.restartfu.t3coders.core.Connection
import com.restartfu.t3coders.core.Decision
import com.restartfu.t3coders.core.Disclosure
import com.restartfu.t3coders.core.DisclosureKind
import com.restartfu.t3coders.core.Entry
import com.restartfu.t3coders.core.EntryContent
import com.restartfu.t3coders.core.EnvironmentView
import com.restartfu.t3coders.core.HomeView
import com.restartfu.t3coders.core.ListItem
import com.restartfu.t3coders.core.MarkdownBlock
import com.restartfu.t3coders.core.ProjectView
import com.restartfu.t3coders.core.QuestionOption
import com.restartfu.t3coders.core.QuestionView
import com.restartfu.t3coders.core.QuestionsView
import com.restartfu.t3coders.core.SectionView
import com.restartfu.t3coders.core.ShelfKind
import com.restartfu.t3coders.core.Span
import com.restartfu.t3coders.core.StatusIcon
import com.restartfu.t3coders.core.StatusTone
import com.restartfu.t3coders.core.StatusView
import com.restartfu.t3coders.core.TableRow
import com.restartfu.t3coders.core.ThreadRowView
import com.restartfu.t3coders.core.ThreadScreen
import com.restartfu.t3coders.ui.AppTheme
import com.restartfu.t3coders.ui.EnvironmentsScreen
import com.restartfu.t3coders.ui.Filters
import com.restartfu.t3coders.ui.HomeActions
import com.restartfu.t3coders.ui.HomeScreen
import com.restartfu.t3coders.ui.NewThreadScreen
import com.restartfu.t3coders.ui.PairScreen
import com.restartfu.t3coders.ui.PairState
import com.restartfu.t3coders.ui.ThreadActions
import com.restartfu.t3coders.ui.ThreadScreenView
import com.restartfu.t3coders.ui.WelcomeScreen
import java.util.TimeZone
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode

private object NoHome : HomeActions {
    override fun open(row: ThreadRowView) = Unit
    override fun newThread() = Unit
    override fun settings() = Unit
    override fun filter(filters: Filters) = Unit
    override fun toggleShelf(kind: ShelfKind) = Unit
    override fun showMoreSettled() = Unit
    override fun setSettled(row: ThreadRowView, settled: Boolean) = Unit
    override fun setPinned(row: ThreadRowView, pinned: Boolean) = Unit
}

private object NoThread : ThreadActions {
    override fun back() = Unit
    override fun send(text: String) = Unit
    override fun stop() = Unit
    override fun clearUnsent() = Unit
    override fun toggle(disclosure: Disclosure) = Unit
    override fun approve(approval: ApprovalView, decision: Decision) = Unit
    override fun answer(request: QuestionsView, answers: Map<String, List<String>>) = Unit
    override fun setSettled(settled: Boolean) = Unit
    override fun setPinned(pinned: Boolean) = Unit
}

private fun plain(text: String) = Span(text, false, false, false, false, null)
private fun code(text: String) = Span(text, false, false, false, true, null)
private fun bold(text: String) = Span(text, true, false, false, false, null)
private fun link(text: String) = Span(text, false, false, false, false, "https://example.com")
private fun paragraph(vararg spans: Span) = MarkdownBlock.Paragraph(spans.toList())

private val environments = listOf(
    EnvironmentView("a", "workstation", "desktop", "192.168.1.100:3773", Connection.CONNECTED, null),
    EnvironmentView("b", "build-box", "server", "100.64.0.4:3773", Connection.RECONNECTING, "Connection refused"),
)

private val projects = listOf(
    ProjectView("a", "workstation", "1", "t3code-rs", "T", "blue", "~/Projects/t3code-rs"),
    ProjectView("b", "build-box", "2", "storefront", "S", "orange", "/srv/storefront"),
)

private fun row(
    id: String,
    title: String,
    status: StatusView? = null,
    pullRequest: ULong? = null,
    recedes: Boolean = false,
    second: Boolean = false,
) = ThreadRowView(
    key = id,
    environmentId = "a",
    threadId = id,
    title = title,
    project = if (second) "storefront" else "t3code-rs",
    monogram = if (second) "S" else "T",
    color = if (second) "orange" else "blue",
    environment = if (second) "build-box" else "workstation",
    machine = if (second) "server" else "desktop",
    provider = if (second) "codex" else "claudeAgent",
    time = "4m",
    status = status,
    pullRequest = pullRequest,
    pullRequestState = pullRequest?.let { "open" },
    pinned = false,
    settled = recedes,
    recedes = recedes,
)

private val home = HomeView(
    environments = environments,
    projects = projects,
    sections = listOf(
        SectionView(
            ShelfKind.ACTIVE,
            listOf(
                row(
                    "1",
                    "Make the reconnect handshake answer from memory after a network change",
                    StatusView("Approval", StatusTone.WARNING, StatusIcon.APPROVAL),
                ),
                row("2", "Fix checkout totals", StatusView("Done", StatusTone.SUCCESS, StatusIcon.DONE), 412u, second = true),
                row("3", "Release notes", StatusView("Failed", StatusTone.ERROR, StatusIcon.FAILED)),
                row("4", "Read the parity report"),
            ),
            4u,
            true,
        ),
        SectionView(
            ShelfKind.WORKING,
            listOf(row("5", "Port the resize handles", StatusView("Working", StatusTone.INFO, StatusIcon.WORKING))),
            1u,
            true,
        ),
        SectionView(ShelfKind.SETTLED, listOf(row("6", "Rename the crates", recedes = true)), 23u, true),
    ),
    loaded = true,
)

private fun thread(
    entries: List<Entry>,
    approvals: List<ApprovalView> = emptyList(),
    questions: List<QuestionsView> = emptyList(),
    working: Boolean = false,
    draft: Boolean = false,
) = ThreadScreen(
    environmentId = "a",
    threadId = "1",
    title = if (draft) "New thread" else "Make the reconnect handshake fast",
    project = "t3code-rs",
    model = "Claude Opus 5.5",
    draft = draft,
    loading = false,
    working = working,
    settled = false,
    pinned = false,
    connection = Connection.CONNECTED,
    entries = entries,
    approvals = approvals,
    questions = questions,
    unsent = null,
)

private val conversation = listOf(
    Entry("u", EntryContent.User(listOf(paragraph(plain("Why does "), code("reconnect"), plain(" take five seconds?"))), 0)),
    Entry("f", EntryContent.Fold("Worked for 42s", Disclosure(DisclosureKind.RUN, "r", true))),
    Entry("w1", EntryContent.Work("Read src/session.rs", "src/session.rs", null)),
    Entry("w2", EntryContent.Work("Ran cargo test -p t3-client-core --all-features -- --nocapture", "ok", null)),
    Entry(
        "a",
        EntryContent.Assistant(
            listOf(
                MarkdownBlock.Heading(2u, listOf(plain("What happens"))),
                paragraph(plain("The client waits for "), bold("the whole snapshot"), plain(" first. See "), link("the trace"), plain(".")),
                MarkdownBlock.ItemList(
                    1u,
                    listOf(
                        ListItem(listOf(paragraph(plain("Open the socket")))),
                        ListItem(
                            listOf(
                                paragraph(plain("Load the shell")),
                                MarkdownBlock.ItemList(null, listOf(ListItem(listOf(paragraph(plain("42 threads")))))),
                            ),
                        ),
                    ),
                ),
                MarkdownBlock.Code("rust", "let snapshot = shell.load().await?;\nsession.resume(snapshot.sequence).await?;"),
                MarkdownBlock.Table(
                    listOf(Cell(listOf(plain("Path"))), Cell(listOf(plain("Time")))),
                    listOf(TableRow(listOf(Cell(listOf(plain("Before"))), Cell(listOf(plain("5.1 s")))))),
                ),
                MarkdownBlock.Quote(listOf(paragraph(plain("Measured on the same machine.")))),
            ),
        ),
    ),
    Entry("m", EntryContent.AssistantMeta("text", 60_000)),
)

private val approval = ApprovalView(
    "q",
    "command",
    "cargo publish --dry-run",
    null,
    true,
    listOf(
        ApprovalOption(Decision.ACCEPT, "Allow once"),
        ApprovalOption(Decision.ACCEPT_FOR_SESSION, "Allow session"),
        ApprovalOption(Decision.DECLINE, "Decline"),
    ),
)

private val questions = QuestionsView(
    "q",
    listOf(
        QuestionView(
            "scope",
            "Scope",
            "Which clients should change?",
            listOf(QuestionOption("Desktop", "The GPUI app"), QuestionOption("Both", "Desktop and mobile")),
            false,
        ),
    ),
)

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ScreenshotTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    @Before
    fun fixTimeZone() = TimeZone.setDefault(TimeZone.getTimeZone("UTC"))

    private fun shoot(name: String, dark: Boolean, content: @Composable () -> Unit) {
        compose.setContent { AppTheme(dark, content) }
        compose.onRoot().captureRoboImage("build/screens/$name.png")
    }

    @Test
    fun homeDark() = shoot("home-dark", true) { HomeScreen(home, Filters(), NoHome) }

    @Test
    fun homeLight() = shoot("home-light", false) { HomeScreen(home, Filters(), NoHome) }

    @Test
    fun threadDark() = shoot("thread-dark", true) { ThreadScreenView(thread(conversation), NoThread) }

    @Test
    fun threadLight() = shoot("thread-light", false) { ThreadScreenView(thread(conversation), NoThread) }

    @Test
    fun approvalDark() = shoot("approval-dark", true) {
        ThreadScreenView(
            thread(
                conversation.take(3) + Entry("k", EntryContent.Working("Working for 12s")),
                approvals = listOf(approval),
                working = true,
            ),
            NoThread,
        )
    }

    @Test
    fun questionsLight() = shoot("questions-light", false) {
        ThreadScreenView(thread(conversation.take(1), questions = listOf(questions)), NoThread)
    }

    @Test
    fun draftDark() = shoot("draft-dark", true) { ThreadScreenView(thread(emptyList(), draft = true), NoThread) }

    @Test
    fun pairDark() = shoot("pair-dark", true) { PairScreen(PairState(), {}, {}, { _, _ -> }) }

    @Test
    fun pairLightError() = shoot("pair-light", false) {
        PairScreen(PairState(error = "The pairing code has expired."), {}, {}, { _, _ -> })
    }

    @Test
    fun welcome() = shoot("welcome", true) { WelcomeScreen {} }

    @Test
    fun environmentsDark() = shoot("environments-dark", true) {
        EnvironmentsScreen(environments, "0.1.3", {}, {}, {})
    }

    @Test
    fun newThreadLight() = shoot("new-thread-light", false) { NewThreadScreen(home, {}, {}) }
}

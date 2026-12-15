package com.restartfu.t3coders.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.restartfu.t3coders.core.Connection
import com.restartfu.t3coders.core.EnvironmentView
import com.restartfu.t3coders.core.HomeView
import com.restartfu.t3coders.core.SectionView
import com.restartfu.t3coders.core.ShelfKind
import com.restartfu.t3coders.core.StatusIcon
import com.restartfu.t3coders.core.StatusView
import com.restartfu.t3coders.core.ThreadRowView

data class Filters(val query: String = "", val environmentId: String? = null, val project: String? = null)

interface HomeActions {
    fun open(row: ThreadRowView)
    fun newThread()
    fun settings()
    fun filter(filters: Filters)
    fun toggleShelf(kind: ShelfKind)
    fun showMoreSettled()
    fun setSettled(row: ThreadRowView, settled: Boolean)
    fun setPinned(row: ThreadRowView, pinned: Boolean)
}

@Composable
fun HomeScreen(home: HomeView, filters: Filters, actions: HomeActions) {
    var searching by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().background(palette.screen)) {
        if (searching) {
            SearchBar(filters.query, { actions.filter(filters.copy(query = it)) }) {
                searching = false
                actions.filter(filters.copy(query = ""))
            }
        } else {
            AppBar("Threads", border = false, titleContent = { Brand() }) {
                IconAction(Icons.Search, "Search threads", { searching = true })
                IconAction(Icons.Settings, "Environments", actions::settings)
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
            LazyColumn(
                Modifier.widthIn(max = 640.dp).fillMaxSize().imePadding(),
                contentPadding = PaddingValues(bottom = 112.dp),
            ) {
                item(key = "filters") { FilterRow(home, filters, actions) }
                for (environment in home.environments) {
                    if (environment.connection != Connection.CONNECTED) {
                        item(key = "status:${environment.id}") { ConnectionRow(environment) }
                    }
                }
                if (home.sections.isEmpty()) item(key = "empty") { HomeEmpty(home, filters) }
                for (section in home.sections) section(section, actions)
            }
            Row(
                Modifier
                    .align(Alignment.BottomEnd)
                    .navigationBarsPadding()
                    .padding(16.dp)
                    .shadow(6.dp, RoundedCornerShape(16.dp))
                    .clip(RoundedCornerShape(16.dp))
                    .background(palette.primary)
                    .clickable(role = Role.Button, onClick = actions::newThread)
                    .height(56.dp)
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Symbol(Icons.SquarePen, 24.dp, palette.onPrimary)
                Label("New thread", Type.footnote, palette.onPrimary, weight = FontWeight.Medium)
            }
        }
    }
}

@Composable
private fun Brand() {
    Label(
        "t3code-rs",
        Type.title,
        palette.foreground,
        Modifier.semantics { heading() },
        weight = FontWeight.Medium,
        maxLines = 1,
    )
}

@Composable
private fun SearchBar(query: String, onQuery: (String) -> Unit, onClose: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    AppBar("Search", onBack = onClose, border = false, titleContent = {
        Box(contentAlignment = Alignment.CenterStart) {
            if (query.isEmpty()) Label("Search threads", Type.body, palette.muted)
            BasicTextField(
                query,
                onQuery,
                Modifier.fillMaxWidth().focusRequester(focus),
                singleLine = true,
                textStyle = Type.body.copy(color = palette.foreground),
                cursorBrush = SolidColor(palette.primary),
            )
        }
    }) {
        if (query.isNotEmpty()) IconAction(Icons.X, "Clear search", { onQuery("") })
    }
}

@Composable
private fun FilterRow(home: HomeView, filters: Filters, actions: HomeActions) {
    val projects = home.projects.map { it.title }.distinct().sortedBy { it.lowercase() }
    Row(
        Modifier
            .horizontalScroll(rememberScrollState())
            .padding(start = 18.dp, end = 18.dp, top = 2.dp, bottom = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        FilterMenu(
            "All environments",
            home.environments.map { it.id to it.label },
            filters.environmentId,
        ) { actions.filter(filters.copy(environmentId = it)) }
        FilterMenu("All projects", projects.map { it to it }, filters.project) {
            actions.filter(filters.copy(project = it))
        }
        if (filters.environmentId != null || filters.project != null) {
            IconAction(
                Icons.X,
                "Reset thread filters",
                { actions.filter(Filters(query = filters.query)) },
                color = palette.muted,
                size = 32.dp,
                iconSize = 16.dp,
            )
        }
    }
}

@Composable
private fun FilterMenu(
    all: String,
    options: List<Pair<String, String>>,
    selected: String?,
    onSelect: (String?) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier
                .clip(CircleShape)
                .background(if (selected == null) palette.groupedCard else palette.primary.copy(alpha = 0.18f))
                .clickable(role = Role.DropdownList) { open = true }
                .heightIn(min = 32.dp)
                .padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Label(
                options.firstOrNull { it.first == selected }?.second ?: all,
                Type.label,
                palette.foreground,
                weight = FontWeight.Medium,
            )
            Symbol(Icons.ChevronDown, 12.dp, palette.muted)
        }
        DropdownMenu(open, { open = false }, containerColor = palette.card) {
            for ((id, label) in listOf<Pair<String?, String>>(null to all) + options) {
                DropdownMenuItem(
                    text = { Label(label, Type.body, palette.foreground) },
                    onClick = {
                        open = false
                        onSelect(id)
                    },
                    trailingIcon = { if (id == selected) Symbol(Icons.Check, 16.dp, palette.primaryText) },
                )
            }
        }
    }
}

@Composable
private fun ConnectionRow(environment: EnvironmentView) {
    val failed = environment.connection == Connection.FAILED
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Symbol(Icons.WifiOff, 14.dp, if (failed) palette.onDanger else palette.muted)
        Label(
            when (environment.connection) {
                Connection.CONNECTING -> "Connecting to ${environment.label}"
                Connection.RECONNECTING -> "Reconnecting to ${environment.label}"
                else -> "Could not connect to ${environment.label}"
            },
            Type.label,
            if (failed) palette.onDanger else palette.muted,
            weight = FontWeight.Medium,
            maxLines = 1,
        )
    }
}

@Composable
private fun HomeEmpty(home: HomeView, filters: Filters) {
    val filtered = filters != Filters()
    val error = home.environments.firstNotNullOfOrNull { it.error }
    when {
        !home.loaded -> EmptyState(
            if (error == null) "Loading threads" else "Environment unavailable",
            error ?: "Waiting for your computer to answer.",
        )
        filtered -> EmptyState("No matching threads", "Try another search or filter.")
        else -> EmptyState("No threads yet", "Start one with New thread.")
    }
}

private fun androidx.compose.foundation.lazy.LazyListScope.section(section: SectionView, actions: HomeActions) {
    val shelf = section.kind == ShelfKind.WORKING ||
        section.kind == ShelfKind.SNOOZED ||
        section.kind == ShelfKind.SETTLED
    val label = when (section.kind) {
        ShelfKind.PINNED -> "Pinned"
        ShelfKind.ACTIVE -> "Inbox"
        ShelfKind.WORKING -> "Working"
        ShelfKind.SNOOZED -> "Snoozed"
        ShelfKind.SETTLED -> "Settled"
    }
    item(key = "section:${section.kind}") {
        if (shelf) ShelfHeader(label, section) { actions.toggleShelf(section.kind) } else SectionHeader(label)
    }
    items(section.rows, key = { it.key }) { ThreadRow(it, actions) }
    if (section.kind == ShelfKind.SETTLED && section.expanded && section.rows.size < section.total.toInt()) {
        item(key = "more") {
            Label(
                "Show more",
                Type.label,
                palette.muted,
                Modifier
                    .fillMaxWidth()
                    .clickable(onClick = actions::showMoreSettled)
                    .padding(horizontal = 18.dp, vertical = 12.dp),
                weight = FontWeight.Medium,
            )
        }
    }
}

@Composable
private fun SectionHeader(label: String) {
    Row(
        Modifier.padding(start = 18.dp, end = 18.dp, top = 14.dp, bottom = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        Label(label, Type.label, palette.tertiary, weight = FontWeight.Medium)
        Box(Modifier.weight(1f).height(1.dp).background(palette.border))
    }
}

@Composable
private fun ShelfHeader(label: String, section: SectionView, onToggle: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onToggle)
            .heightIn(min = 40.dp)
            .padding(horizontal = 18.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Label(label, Type.label, palette.muted, Modifier.weight(1f), weight = FontWeight.Medium)
        Label("${section.total}", Type.label, palette.muted)
        Symbol(Icons.ChevronDown, 12.dp, palette.muted, Modifier.rotate(if (section.expanded) 0f else -90f))
    }
}

private fun statusIcon(icon: StatusIcon) = when (icon) {
    StatusIcon.WORKING -> Icons.CircleDashed
    StatusIcon.WAITING -> Icons.CircleDotDashed
    StatusIcon.APPROVAL -> Icons.ShieldQuestionMark
    StatusIcon.INPUT -> Icons.MessageCircleQuestionMark
    StatusIcon.REQUEST -> Icons.UserRound
    StatusIcon.FAILED -> Icons.X
    StatusIcon.WOKE -> Icons.AlarmClock
    StatusIcon.DONE -> Icons.CircleCheck
}

@Composable
private fun StatusLabel(status: StatusView) {
    val color = palette.tone(status.tone)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Symbol(statusIcon(status.icon), 13.dp, color)
        Label(status.label, Type.label, color, weight = FontWeight.Bold, maxLines = 1)
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ThreadRow(row: ThreadRowView, actions: HomeActions) {
    var menu by remember { mutableStateOf(false) }
    Box {
        Column(
            Modifier
                .fillMaxWidth()
                .combinedClickable(
                    onClick = { actions.open(row) },
                    onLongClick = { menu = true },
                    onLongClickLabel = "Thread actions",
                )
                .padding(horizontal = 18.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.height(23.dp), contentAlignment = Alignment.Center) {
                    ProjectIcon(row.monogram, row.color)
                }
                Label(
                    row.title,
                    Type.body,
                    if (row.recedes) palette.muted else palette.foreground,
                    Modifier.weight(1f),
                    weight = if (row.recedes) FontWeight.Normal else FontWeight.Medium,
                    maxLines = 2,
                )
                Box(Modifier.height(23.dp), contentAlignment = Alignment.Center) {
                    val status = row.status
                    if (status != null) StatusLabel(status) else Label(row.time, Type.label, palette.muted)
                }
            }
            Row(
                Modifier.padding(start = 28.dp).heightIn(min = 17.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    Modifier.weight(1f),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    machineIcon(row.machine)?.let { Symbol(it, 13.dp, palette.muted) }
                    Label(row.environment, Type.label, palette.muted, maxLines = 1)
                }
                row.pullRequest?.let { PullRequest(it.toLong(), row.pullRequestState) }
                ProviderIcon(row.provider)
            }
        }
        DropdownMenu(menu, { menu = false }, containerColor = palette.card) {
            RowAction(if (row.settled) "Un-settle" else "Settle", if (row.settled) Icons.Undo2 else Icons.Check) {
                menu = false
                actions.setSettled(row, !row.settled)
            }
            if (!row.settled) {
                RowAction(if (row.pinned) "Unpin" else "Pin", if (row.pinned) Icons.PinOff else Icons.Pin) {
                    menu = false
                    actions.setPinned(row, !row.pinned)
                }
            }
        }
    }
}

@Composable
fun RowAction(label: String, icon: androidx.compose.ui.graphics.vector.ImageVector, onClick: () -> Unit) {
    DropdownMenuItem(
        text = { Label(label, Type.body, palette.foreground) },
        leadingIcon = { Symbol(icon, 18.dp, palette.foreground) },
        onClick = onClick,
    )
}

@Composable
private fun PullRequest(number: Long, state: String?) {
    val (icon, color) = when (state) {
        "open" -> Icons.GitPullRequest to palette.success
        "closed" -> Icons.GitPullRequestClosed to palette.closed
        "merged" -> Icons.GitMerge to palette.merged
        else -> Icons.GitPullRequest to palette.muted
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Symbol(icon, 12.dp, color)
        Label("$number", Type.label.copy(fontFamily = FontFamily.Monospace), color)
    }
}

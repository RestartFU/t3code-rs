package com.restartfu.t3coders

import android.app.Application
import androidx.compose.runtime.mutableStateListOf
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.restartfu.t3coders.core.ApprovalView
import com.restartfu.t3coders.core.Core
import com.restartfu.t3coders.core.CoreException
import com.restartfu.t3coders.core.Decision
import com.restartfu.t3coders.core.Disclosure
import com.restartfu.t3coders.core.HomeView
import com.restartfu.t3coders.core.Observer
import com.restartfu.t3coders.core.ProjectView
import com.restartfu.t3coders.core.QuestionsView
import com.restartfu.t3coders.core.ShelfKind
import com.restartfu.t3coders.core.ThreadRowView
import com.restartfu.t3coders.core.ThreadScreen
import com.restartfu.t3coders.ui.Filters
import com.restartfu.t3coders.ui.HomeActions
import com.restartfu.t3coders.ui.PairState
import com.restartfu.t3coders.ui.ThreadActions
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

enum class Screen { Home, Thread, Environments, Pair, NewThread }

private const val FRAME_MS = 40L
private const val WORKING_TICK_MS = 1_000L
private const val IDLE_TICK_MS = 30_000L

class AppModel(app: Application) : AndroidViewModel(app), HomeActions, ThreadActions {
    val screens = mutableStateListOf(Screen.Home)
    val home = MutableStateFlow<HomeView?>(null)
    val thread = MutableStateFlow<ThreadScreen?>(null)
    val filters = MutableStateFlow(Filters())
    val pairing = MutableStateFlow(PairState())
    val notice = MutableStateFlow<String?>(null)

    private val store = SecretStore(app)
    private val core = CompletableDeferred<Core>()
    private val changes = Channel<Unit>(Channel.CONFLATED)
    private val foreground = MutableStateFlow(true)

    init {
        viewModelScope.launch(Dispatchers.Default) {
            val observer = object : Observer {
                override fun changed() {
                    changes.trySend(Unit)
                }
            }
            val tablet = app.resources.configuration.smallestScreenWidthDp >= 600
            core.complete(Core(store.read(), BuildConfig.VERSION_NAME, tablet, observer))
            follow(core.await())
        }
    }

    private suspend fun follow(core: Core) {
        while (true) {
            foreground.first { it }
            home.value = filters.value.let { core.home(it.query, it.environmentId, it.project) }
            thread.value = core.thread()
            core.takeNotice()?.let { notice.value = it }
            delay(FRAME_MS)
            val tick = if (thread.value?.working == true) WORKING_TICK_MS else IDLE_TICK_MS
            withTimeoutOrNull(tick) { changes.receive() }
        }
    }

    private fun act(block: suspend (Core) -> Unit) {
        viewModelScope.launch(Dispatchers.Default) { block(core.await()) }
    }

    fun setForeground(value: Boolean) {
        foreground.value = value
        if (value) {
            act { it.wake() }
            changes.trySend(Unit)
        }
    }

    fun push(screen: Screen) {
        if (screens.last() != screen) screens.add(screen)
    }

    override fun back() {
        if (screens.size < 2) return
        if (screens.removeAt(screens.lastIndex) == Screen.Thread) act { it.closeThread() }
    }

    override fun open(row: ThreadRowView) {
        thread.value = null
        push(Screen.Thread)
        act { it.openThread(row.environmentId, row.threadId) }
    }

    override fun newThread() = push(Screen.NewThread)

    fun startThread(project: ProjectView) {
        thread.value = null
        screens.removeAt(screens.lastIndex)
        push(Screen.Thread)
        act { it.newThread(project.environmentId, project.id) }
    }

    override fun settings() = push(Screen.Environments)

    override fun filter(filters: Filters) {
        this.filters.value = filters
        changes.trySend(Unit)
    }

    override fun toggleShelf(kind: ShelfKind) = act { it.toggleShelf(kind) }

    override fun showMoreSettled() = act { it.showMoreSettled() }

    override fun setSettled(row: ThreadRowView, settled: Boolean) =
        act { it.setSettled(row.environmentId, row.threadId, settled) }

    override fun setPinned(row: ThreadRowView, pinned: Boolean) =
        act { it.setPinned(row.environmentId, row.threadId, pinned) }

    override fun send(text: String) = act { it.send(text) }

    override fun stop() = act { it.stop() }

    override fun clearUnsent() = act { it.clearUnsent() }

    override fun toggle(disclosure: Disclosure) = act { it.toggleDisclosure(disclosure.kind, disclosure.id) }

    override fun approve(approval: ApprovalView, decision: Decision) =
        act { it.respondToApproval(approval.requestId, decision) }

    override fun answer(request: QuestionsView, answers: Map<String, List<String>>) =
        act { it.answerQuestions(request.requestId, answers) }

    override fun setSettled(settled: Boolean) {
        val open = thread.value ?: return
        act { it.setSettled(open.environmentId, open.threadId, settled) }
        if (settled) back()
    }

    override fun setPinned(pinned: Boolean) {
        val open = thread.value ?: return
        act { it.setPinned(open.environmentId, open.threadId, pinned) }
    }

    fun editPairing() {
        pairing.value = PairState()
    }

    fun pair(host: String, code: String) {
        if (pairing.value.connecting) return
        pairing.value = PairState(connecting = true)
        act { core ->
            try {
                core.pair(host, code)
                store.write(core.saved())
                pairing.value = PairState()
                viewModelScope.launch(Dispatchers.Main) {
                    screens.clear()
                    screens.add(Screen.Home)
                }
            } catch (error: CoreException.Failed) {
                pairing.value = PairState(error = error.reason)
            }
        }
    }

    fun removeEnvironment(id: String) = act { core ->
        core.removeEnvironment(id)
        store.write(core.saved())
    }
}


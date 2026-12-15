package com.restartfu.t3coders

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Snackbar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.restartfu.t3coders.ui.AppTheme
import com.restartfu.t3coders.ui.EnvironmentsScreen
import com.restartfu.t3coders.ui.HomeScreen
import com.restartfu.t3coders.ui.Label
import com.restartfu.t3coders.ui.NewThreadScreen
import com.restartfu.t3coders.ui.PairScreen
import com.restartfu.t3coders.ui.ThreadScreenView
import com.restartfu.t3coders.ui.Type
import com.restartfu.t3coders.ui.WelcomeScreen
import com.restartfu.t3coders.ui.palette
import kotlinx.coroutines.delay

class MainActivity : ComponentActivity() {
    private val model: AppModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { AppTheme { App(model) } }
    }

    override fun onStart() {
        super.onStart()
        model.setForeground(true)
    }

    override fun onStop() {
        super.onStop()
        model.setForeground(false)
    }
}

@Composable
private fun App(model: AppModel) {
    val stack = model.screens
    BackHandler(stack.size > 1) { model.back() }
    Box(Modifier.fillMaxSize().background(palette.screen)) {
        AnimatedContent(
            stack.size to stack.last(),
            transitionSpec = {
                val forward = targetState.first >= initialState.first
                slideInHorizontally { if (forward) it else -it / 4 } togetherWith
                    slideOutHorizontally { if (forward) -it / 4 else it }
            },
            label = "screen",
        ) { (_, screen) -> ScreenContent(model, screen) }
        val notice by model.notice.collectAsState()
        notice?.let { text ->
            LaunchedEffect(text) {
                delay(6_000)
                model.notice.value = null
            }
            Snackbar(
                Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(16.dp),
                containerColor = palette.danger,
            ) { Label(text, Type.footnote, palette.onDanger, maxLines = 6) }
        }
    }
}

@Composable
private fun Loading() {
    Box(Modifier.fillMaxSize().background(palette.screen), contentAlignment = Alignment.Center) {
        CircularProgressIndicator(color = palette.muted)
    }
}

@Composable
private fun ScreenContent(model: AppModel, screen: Screen) {
    val home by model.home.collectAsState()
    val view = home
    when (screen) {
        Screen.Home -> {
            val filters by model.filters.collectAsState()
            when {
                view == null -> Loading()
                view.environments.isEmpty() -> WelcomeScreen { model.push(Screen.Pair) }
                else -> HomeScreen(view, filters, model)
            }
        }
        Screen.Thread -> {
            val thread by model.thread.collectAsState()
            thread?.let { ThreadScreenView(it, model) } ?: Loading()
        }
        Screen.Environments -> EnvironmentsScreen(
            view?.environments.orEmpty(),
            BuildConfig.VERSION_NAME,
            model::back,
            { model.push(Screen.Pair) },
            { model.removeEnvironment(it.id) },
        )
        Screen.Pair -> {
            val pairing by model.pairing.collectAsState()
            PairScreen(pairing, model::back, model::editPairing, model::pair)
        }
        Screen.NewThread -> view?.let { NewThreadScreen(it, model::back, model::startThread) } ?: Loading()
    }
}

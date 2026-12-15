package com.restartfu.t3coders.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import com.google.zxing.BarcodeFormat
import com.journeyapps.barcodescanner.BarcodeView
import com.journeyapps.barcodescanner.DefaultDecoderFactory
import com.restartfu.t3coders.core.Connection
import com.restartfu.t3coders.core.EnvironmentView
import com.restartfu.t3coders.core.HomeView
import com.restartfu.t3coders.core.ProjectView
import com.restartfu.t3coders.core.parsePairing

@Composable
fun WelcomeScreen(onConnect: () -> Unit) {
    LightSystemBarIcons()
    Column(
        Modifier.fillMaxSize().background(Color.Black).navigationBarsPadding().padding(24.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Label(
            "Welcome to t3code-rs",
            Type.largeTitle.copy(fontSize = 32.sp, lineHeight = 39.sp, letterSpacing = (-1.25).sp),
            Color.White,
            weight = FontWeight.Bold,
            align = TextAlign.Center,
        )
        Label(
            "Pair with your computer to use your agents from here.",
            Type.body.copy(fontSize = 17.sp, lineHeight = 24.sp),
            Color(0xFFAAA9B2),
            Modifier.padding(top = 10.dp).widthIn(max = 260.dp),
            align = TextAlign.Center,
        )
        Box(
            Modifier
                .padding(top = 32.dp)
                .widthIn(max = 432.dp)
                .fillMaxWidth()
                .heightIn(min = 54.dp)
                .clip(RoundedCornerShape(18.dp))
                .background(Color.White)
                .clickable(role = Role.Button, onClick = onConnect),
            contentAlignment = Alignment.Center,
        ) {
            Label("Add environment", Type.body.copy(fontSize = 17.sp), Color.Black, weight = FontWeight.Bold)
        }
    }
}

@Composable
private fun LightSystemBarIcons() {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window) {
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        val darkStatusIcons = bars.isAppearanceLightStatusBars
        val darkNavigationIcons = bars.isAppearanceLightNavigationBars
        bars.isAppearanceLightStatusBars = false
        bars.isAppearanceLightNavigationBars = false
        onDispose {
            bars.isAppearanceLightStatusBars = darkStatusIcons
            bars.isAppearanceLightNavigationBars = darkNavigationIcons
        }
    }
}

data class PairState(val connecting: Boolean = false, val error: String? = null)

@Composable
fun PairScreen(state: PairState, onBack: () -> Unit, onEdit: () -> Unit, onPair: (String, String) -> Unit) {
    var host by rememberSaveable { mutableStateOf("") }
    var code by rememberSaveable { mutableStateOf("") }
    val ready = host.isNotBlank() && code.isNotBlank() && !state.connecting
    val submit = { if (ready) onPair(host, code) }
    val fill = { value: String ->
        val pairing = parsePairing(value)
        if (pairing.code.isEmpty()) {
            host = value
        } else {
            host = pairing.host
            code = pairing.code
        }
        onEdit()
    }
    Column(Modifier.fillMaxSize().background(palette.screen).imePadding()) {
        AppBar("Add environment", onBack = onBack) {
            if (state.connecting) {
                Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator(Modifier.size(22.dp), color = palette.foreground, strokeWidth = 2.dp)
                }
            } else {
                IconAction(Icons.Check, "Add environment", submit, enabled = ready)
            }
        }
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(top = 12.dp, bottom = 32.dp)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(22.dp),
        ) {
            ScanCard(fill)
            Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
                Label(
                    "Or enter the address and code",
                    Type.footnote,
                    palette.muted,
                    Modifier.padding(horizontal = 14.dp),
                    weight = FontWeight.Medium,
                )
                val shape = RoundedCornerShape(26.dp)
                Column(
                    Modifier
                        .clip(shape)
                        .background(palette.groupedCard)
                        .border(1.dp, if (state.error == null) Color.Transparent else palette.onDanger, shape),
                ) {
                    Field("Address", "192.168.1.100:3773", host, KeyboardType.Uri, ImeAction.Next, {}, fill)
                    Box(Modifier.padding(start = 14.dp).fillMaxWidth().height(1.dp).background(palette.borderSubtle))
                    Field("Code", "Pairing code", code, KeyboardType.Ascii, ImeAction.Go, submit) {
                        code = it
                        onEdit()
                    }
                }
                Label(
                    state.error
                        ?: ("For machines on your local network or tailnet. " +
                            "The machine keeps its own provider credentials."),
                    Type.footnote,
                    if (state.error == null) palette.muted else palette.onDanger,
                    Modifier.padding(horizontal = 14.dp),
                )
            }
        }
    }
}

@Composable
private fun Field(
    label: String,
    placeholder: String,
    value: String,
    keyboard: KeyboardType,
    action: ImeAction,
    onAction: () -> Unit,
    onChange: (String) -> Unit,
) {
    val focus = remember { FocusRequester() }
    Row(
        Modifier
            .clickable(interactionSource = null, indication = null) { focus.requestFocus() }
            .heightIn(min = 48.dp)
            .padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Label(label, Type.body, palette.muted, Modifier.width(80.dp))
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
            if (value.isEmpty()) Label(placeholder, Type.body, palette.muted.copy(alpha = 0.6f), maxLines = 1)
            BasicTextField(
                value,
                onChange,
                Modifier.fillMaxWidth().focusRequester(focus).semantics { contentDescription = label },
                singleLine = true,
                textStyle = Type.body.copy(color = palette.foreground),
                cursorBrush = SolidColor(palette.primary),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    keyboardType = keyboard,
                    imeAction = action,
                ),
                keyboardActions = KeyboardActions(onGo = { onAction() }),
            )
        }
    }
}

@Composable
private fun ScanCard(onScan: (String) -> Unit) {
    val context = LocalContext.current
    var scanning by remember { mutableStateOf(false) }
    var denied by remember { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        scanning = it
        denied = !it
    }
    val start = {
        val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA)
        if (granted == PackageManager.PERMISSION_GRANTED) {
            scanning = true
        } else {
            permission.launch(Manifest.permission.CAMERA)
        }
    }
    val ink = if (palette.dark) Color.White else Color.Black
    val backdrop = if (palette.dark) {
        listOf(Color(0xFF2E2E2E), Color(0xFF0E0E0E))
    } else {
        listOf(Color(0xFFF4F4F5), Color(0xFFD9D9DC))
    }
    Box(
        Modifier
            .fillMaxWidth()
            .height(250.dp)
            .clip(RoundedCornerShape(26.dp))
            .background(Brush.radialGradient(backdrop))
            .clickable(enabled = !scanning, role = Role.Button, onClick = start),
        contentAlignment = Alignment.TopCenter,
    ) {
        if (scanning) {
            Scanner {
                scanning = false
                onScan(it)
            }
        }
        Column(
            Modifier.padding(top = 36.dp, start = 16.dp, end = 16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Column(
                Modifier
                    .size(150.dp)
                    .border(3.dp, ink.copy(alpha = 0.75f), RoundedCornerShape(28.dp)),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(7.dp, Alignment.CenterVertically),
            ) {
                if (!scanning) {
                    Symbol(Icons.ScanQrCode, 44.dp, ink.copy(alpha = 0.65f))
                    Label("Tap to scan", Type.footnote, ink.copy(alpha = 0.75f), weight = FontWeight.Medium)
                }
            }
            Label(
                if (denied) {
                    "Allow camera access in Android settings to scan a code."
                } else {
                    "On your computer, open Sharing & access or run t3 pair."
                },
                Type.footnote,
                if (scanning) Color.White else ink.copy(alpha = 0.75f),
                align = TextAlign.Center,
            )
        }
    }
}

@Composable
private fun Scanner(onScan: (String) -> Unit) {
    val context = LocalContext.current
    val view = remember {
        BarcodeView(context).apply {
            decoderFactory = DefaultDecoderFactory(listOf(BarcodeFormat.QR_CODE))
            decodeSingle { result -> post { onScan(result.text) } }
        }
    }
    DisposableEffect(view) {
        view.resume()
        onDispose { view.pause() }
    }
    AndroidView({ view }, Modifier.fillMaxSize())
}

@Composable
fun EnvironmentsScreen(
    environments: List<EnvironmentView>,
    version: String,
    onBack: () -> Unit,
    onAdd: () -> Unit,
    onRemove: (EnvironmentView) -> Unit,
) {
    Column(Modifier.fillMaxSize().background(palette.screen)) {
        AppBar("Environments", onBack = onBack) { IconAction(Icons.Plus, "Add environment", onAdd) }
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(16.dp).navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Column(Modifier.clip(RoundedCornerShape(26.dp)).background(palette.groupedCard)) {
                for (environment in environments) EnvironmentRow(environment) { onRemove(environment) }
            }
            Label("t3code-rs $version", Type.label, palette.muted, Modifier.padding(horizontal = 14.dp))
        }
    }
}

@Composable
private fun EnvironmentRow(environment: EnvironmentView, onRemove: () -> Unit) {
    var confirm by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, top = 10.dp, bottom = 10.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Symbol(machineIcon(environment.machine) ?: Icons.Server, 22.dp, palette.foreground)
        Column(Modifier.weight(1f)) {
            Label(environment.label, Type.body, palette.foreground, weight = FontWeight.Medium, maxLines = 1)
            Label(environment.address, Type.label, palette.muted, maxLines = 1)
            val (status, color) = when (environment.connection) {
                Connection.CONNECTED -> "Connected" to palette.success
                Connection.CONNECTING -> "Connecting" to palette.muted
                Connection.RECONNECTING -> (environment.error ?: "Reconnecting") to palette.onWarning
                Connection.FAILED -> (environment.error ?: "Could not connect") to palette.onDanger
            }
            Label(status, Type.label, color, maxLines = 3)
        }
        if (confirm) {
            AppButton("Remove", onRemove, tone = Tone.Danger)
            IconAction(Icons.X, "Keep environment", { confirm = false }, color = palette.muted)
        } else {
            IconAction(Icons.Trash, "Remove ${environment.label}", { confirm = true }, color = palette.muted)
        }
    }
}

@Composable
fun NewThreadScreen(home: HomeView, onBack: () -> Unit, onPick: (ProjectView) -> Unit) {
    Column(Modifier.fillMaxSize().background(palette.screen)) {
        AppBar("New thread", "Choose a project", onBack)
        if (home.projects.isEmpty()) {
            EmptyState("No projects", "Add a project on your computer to start a thread in it.")
        }
        Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding()) {
            for (project in home.projects.sortedBy { it.title.lowercase() }) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable(role = Role.Button) { onPick(project) }
                        .padding(horizontal = 18.dp, vertical = 11.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    ProjectIcon(project.monogram, project.color, 28.dp)
                    Column(Modifier.weight(1f)) {
                        Label(project.title, Type.body, palette.foreground, weight = FontWeight.Medium, maxLines = 1)
                        val place = if (home.environments.size > 1) "${project.environmentLabel} · " else ""
                        Label(place + project.path, Type.label, palette.muted, maxLines = 1)
                    }
                }
            }
        }
    }
}

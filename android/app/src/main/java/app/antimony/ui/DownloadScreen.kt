package app.antimony.ui

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.ErrorOutline
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Movie
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.MusicNote
import androidx.compose.material.icons.automirrored.filled.PlaylistPlay
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import app.antimony.AppModel
import app.antimony.Core
import app.antimony.Downloads
import app.antimony.Item
import app.antimony.Notice
import app.antimony.SavedFile
import app.antimony.Selection
import app.antimony.Status
import java.io.File

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DownloadScreen(model: AppModel, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val items by Downloads.items.collectAsState()
    val running by Downloads.running.collectAsState()
    val stopping by Downloads.stopping.collectAsState()
    val notice by Downloads.notice.collectAsState()
    val state by model.state.collectAsState()
    val mode by model.mode.collectAsState()
    val preset by model.preset.collectAsState()
    val extra by model.extra.collectAsState()
    var typing by rememberSaveable { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }

    val selection = Selection(preset, mode, extra)
    // What a download would do with the current choices (or why it can't).
    val plan = remember(state, selection) {
        runCatching { Core.plan(selection, File(context.filesDir, "staging")) }
    }

    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        if (Build.VERSION.SDK_INT < 29 && granted[Manifest.permission.WRITE_EXTERNAL_STORAGE] == false) {
            Downloads.say(
                Notice(
                    "antimony needs storage access to save files.",
                    "Tap Download again and allow it, or allow Storage in the app's settings.",
                    ok = false,
                ),
            )
        } else {
            Downloads.start(model.selection())
        }
    }
    val startAll = {
        val needed = buildList {
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
            if (Build.VERSION.SDK_INT < 29) add(Manifest.permission.WRITE_EXTERNAL_STORAGE)
        }.filter { ContextCompat.checkSelfPermission(context, it) != PackageManager.PERMISSION_GRANTED }
        if (needed.isEmpty()) Downloads.start(model.selection()) else permissions.launch(needed.toTypedArray())
    }

    Scaffold(
        modifier = modifier,
        contentWindowInsets = WindowInsets(0),
        topBar = {
            TopAppBar(
                title = { Text("antimony") },
                actions = {
                    IconButton(onClick = { menu = true }) { Icon(Icons.Filled.MoreVert, contentDescription = "More") }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(
                            text = { Text("Clear finished") },
                            enabled = items.any { it.status == Status.Done },
                            onClick = { Downloads.clearFinished(); menu = false },
                        )
                        DropdownMenuItem(
                            text = { Text("Clear all") },
                            enabled = items.isNotEmpty() && !running,
                            onClick = { Downloads.clearAll(); menu = false },
                        )
                    }
                },
            )
        },
        bottomBar = {
            Surface(tonalElevation = 3.dp) {
                Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
                    if (running) {
                        OutlinedButton(
                            onClick = { Downloads.stop() },
                            enabled = !stopping,
                            modifier = Modifier.fillMaxWidth().height(52.dp),
                        ) { Text(if (stopping) "Stopping…" else "Stop") }
                    } else {
                        val pending = items.count { it.status != Status.Done }
                        Button(
                            onClick = startAll,
                            enabled = pending > 0 && plan.isSuccess,
                            modifier = Modifier.fillMaxWidth().height(52.dp),
                        ) {
                            Text(
                                when {
                                    items.isEmpty() -> "Paste a link first"
                                    pending == 0 -> "Everything here is downloaded"
                                    pending == 1 -> "Download"
                                    else -> "Download all ($pending)"
                                },
                            )
                        }
                    }
                }
            }
        },
    ) { padding ->
        LazyColumn(
            modifier = Modifier.padding(padding).fillMaxSize(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item {
                OptionsCard(
                    model = model,
                    mode = mode,
                    preset = preset,
                    presets = state.presets.map { it.name to it.description },
                    enabled = !running,
                    summary = plan.fold(
                        { "${it.description}  ·  saves to ${it.dest}" },
                        { it.message ?: "" },
                    ),
                    problem = plan.isFailure,
                )
            }
            notice?.let { n -> item { NoticeCard(n, onDismiss = Downloads::dismissNotice) } }
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilledTonalButton(
                        onClick = {
                            val text = clipboardText(context)
                            if (text.isNullOrBlank()) {
                                Downloads.say(
                                    Notice(
                                        "Nothing to paste.",
                                        "In the YouTube app, tap Share > Copy link, then come back and tap Paste link.",
                                        ok = false,
                                    ),
                                )
                            } else {
                                Downloads.addText(text, model.selection())
                            }
                        },
                        modifier = Modifier.weight(1f).height(48.dp),
                    ) {
                        Icon(Icons.Filled.ContentPaste, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text("Paste link")
                    }
                    OutlinedButton(onClick = { typing = true }, modifier = Modifier.height(48.dp)) {
                        Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text("Type")
                    }
                }
            }
            if (items.isEmpty()) {
                item { EmptyState() }
            }
            items(items, key = { it.id }) { item ->
                LinkCard(
                    item,
                    onRemove = { Downloads.remove(item.id) },
                    onOpen = { open(context, it) },
                    onShare = { share(context, it) },
                    // "Download" retries everything not yet done, this one included.
                    onRetry = if (running) null else startAll,
                )
            }
            item { Advanced(model, extra, plan.getOrNull()?.command) }
        }
    }

    if (typing) {
        TypeLinkDialog(
            onAdd = { Downloads.addText(it, model.selection()); typing = false },
            onDismiss = { typing = false },
        )
    }
}

private fun clipboardText(context: Context): String? {
    val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip ?: return null
    return (0 until clip.itemCount).joinToString("\n") { clip.getItemAt(it).coerceToText(context).toString() }
}

/** Send a finished file to another app (messaging, Bluetooth, Drive...). */
private fun share(context: Context, file: SavedFile) {
    val uri = file.uri ?: return
    val send = Intent(Intent.ACTION_SEND).setType(file.mime)
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    context.startActivity(
        Intent.createChooser(send, file.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
}

private fun open(context: Context, file: SavedFile) {
    val uri = file.uri ?: return
    try {
        context.startActivity(
            Intent(Intent.ACTION_VIEW).setDataAndType(uri, file.mime)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    } catch (e: ActivityNotFoundException) {
        Downloads.say(Notice("No app on this phone can open ${file.name}.", "It's saved in ${file.folder}.", ok = false))
    }
}

@Composable
private fun OptionsCard(
    model: AppModel,
    mode: String,
    preset: String?,
    presets: List<Pair<String, String>>,
    enabled: Boolean,
    summary: String,
    problem: Boolean,
) {
    var open by remember { mutableStateOf(false) }
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                listOf("audio" to "Music", "video" to "Video").forEachIndexed { i, (value, label) ->
                    SegmentedButton(
                        selected = mode == value,
                        onClick = { model.mode.value = value },
                        enabled = enabled && preset == null,
                        shape = SegmentedButtonDefaults.itemShape(index = i, count = 2),
                        icon = {
                            Icon(
                                if (value == "audio") Icons.Filled.MusicNote else Icons.Filled.Movie,
                                contentDescription = null,
                                modifier = Modifier.size(18.dp),
                            )
                        },
                    ) { Text(label) }
                }
            }
            Box {
                OutlinedCard(
                    modifier = Modifier.fillMaxWidth().clickable(enabled = enabled) { open = true },
                ) {
                    Row(
                        Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.Filled.Tune, contentDescription = null, modifier = Modifier.size(20.dp))
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text("Preset", style = MaterialTheme.typography.labelMedium)
                            Text(preset ?: "None (use my settings)", style = MaterialTheme.typography.bodyLarge)
                        }
                        Icon(Icons.Filled.ExpandMore, contentDescription = null)
                    }
                }
                DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                    DropdownMenuItem(
                        text = { Text("None (use my settings)") },
                        onClick = { model.preset.value = null; open = false },
                    )
                    presets.forEach { (name, description) ->
                        DropdownMenuItem(
                            text = {
                                Column {
                                    Text(name)
                                    Text(description, style = MaterialTheme.typography.bodySmall)
                                }
                            },
                            onClick = { model.preset.value = name; open = false },
                        )
                    }
                }
            }
            Text(
                summary,
                style = MaterialTheme.typography.bodySmall,
                color = if (problem) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun EmptyState() {
    Column(
        Modifier.fillMaxWidth().padding(vertical = 32.dp, horizontal = 16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            Icons.Filled.Share,
            contentDescription = null,
            modifier = Modifier.size(40.dp),
            tint = MaterialTheme.colorScheme.primary,
        )
        Text("Add a YouTube link", style = MaterialTheme.typography.titleMedium)
        Text(
            "In the YouTube app, tap Share and choose antimony. Or copy the link and tap Paste link. " +
                "Add as many as you like, then tap Download.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun LinkCard(
    item: Item,
    onRemove: () -> Unit,
    onOpen: (SavedFile) -> Unit,
    onShare: (SavedFile) -> Unit,
    onRetry: (() -> Unit)?,
) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.Top) {
                Thumbnail(item, Modifier.width(112.dp).aspectRatio(16f / 9f))
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        item.info?.title ?: item.url,
                        style = MaterialTheme.typography.titleSmall,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    val sub = when {
                        item.lookingUp -> "Looking up…"
                        // Shown once: the download error below says the same.
                        item.lookupError != null && item.error?.msg == item.lookupError -> null
                        item.lookupError != null -> item.lookupError
                        else -> item.info?.let { info ->
                            listOfNotNull(
                                info.uploader,
                                info.duration,
                                info.playlistCount?.let { "Playlist · $it video${if (it == 1) "" else "s"}" },
                            ).joinToString("  ·  ")
                        }
                    }
                    if (!sub.isNullOrEmpty()) {
                        Text(
                            sub,
                            style = MaterialTheme.typography.bodySmall,
                            color = if (item.lookupError != null && !item.lookingUp) {
                                MaterialTheme.colorScheme.error
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                IconButton(onClick = onRemove) { Icon(Icons.Filled.Close, contentDescription = "Remove from list") }
            }
            StatusLine(item, onOpen, onShare, onRetry)
        }
    }
}

@Composable
private fun Thumbnail(item: Item, modifier: Modifier) {
    val url = item.info?.thumbnail?.takeIf { item.thumbnails }
    val image by produceState<ImageBitmap?>(url?.let(Thumbnails::cached), url) {
        if (url != null && value == null) value = Thumbnails.load(url)
    }
    Box(
        modifier.clip(RoundedCornerShape(8.dp)).background(MaterialTheme.colorScheme.secondaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        val img = image
        if (img != null) {
            Image(img, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        } else {
            Icon(
                if (item.info?.playlistCount != null) Icons.AutoMirrored.Filled.PlaylistPlay else Icons.Filled.MusicNote,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSecondaryContainer,
            )
        }
    }
}

@Composable
private fun StatusLine(
    item: Item,
    onOpen: (SavedFile) -> Unit,
    onShare: (SavedFile) -> Unit,
    onRetry: (() -> Unit)?,
) {
    val small = MaterialTheme.typography.bodySmall
    when (item.status) {
        Status.Idle -> {}
        Status.Waiting -> Text("Waiting…", style = small, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Status.Downloading, Status.Converting -> {
            val p = item.progress
            if (p != null && item.status == Status.Downloading) {
                LinearProgressIndicator(progress = { p }, modifier = Modifier.fillMaxWidth())
            } else {
                LinearProgressIndicator(Modifier.fillMaxWidth())
            }
            Text(item.progressText, style = small, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Status.Done -> {
            val saved = item.files.filterNot { it.skipped }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    Icons.Filled.CheckCircle,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(8.dp))
                val folder = item.files.firstOrNull()?.folder
                Text(
                    when {
                        item.files.isEmpty() -> "Already downloaded"
                        saved.isEmpty() -> "Already in $folder"
                        saved.size == 1 -> "Saved to $folder"
                        else -> "${saved.size} files saved to $folder"
                    },
                    style = small,
                    modifier = Modifier.weight(1f),
                )
                val one = saved.singleOrNull()
                if (one?.uri != null) {
                    TextButton(onClick = { onShare(one) }) { Text("Share") }
                    TextButton(onClick = { onOpen(one) }) { Text("Open") }
                }
            }
            item.error?.let { ErrorText(it.msg, it.hint) }
        }
        Status.Failed -> {
            item.error?.let { ErrorText(it.msg, it.hint) }
            if (onRetry != null) {
                TextButton(onClick = onRetry) { Text("Try again") }
            }
        }
        Status.Stopped -> Text(
            "Stopped. Tap Download to start it again.",
            style = small,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun ErrorText(msg: String, hint: String?) {
    Row {
        Icon(
            Icons.Filled.ErrorOutline,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.error,
            modifier = Modifier.size(18.dp),
        )
        Spacer(Modifier.width(8.dp))
        Column {
            Text(msg, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            hint?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        }
    }
}

@Composable
private fun Advanced(model: AppModel, extra: String, command: String?) {
    var open by rememberSaveable { mutableStateOf(false) }
    val context = LocalContext.current
    OutlinedCard(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().clickable { open = !open }.padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Advanced", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
            Icon(if (open) Icons.Filled.ExpandLess else Icons.Filled.ExpandMore, contentDescription = null)
        }
        AnimatedVisibility(open) {
            Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = extra,
                    onValueChange = { model.extra.value = it },
                    label = { Text("Extra yt-dlp arguments") },
                    placeholder = { Text("--limit-rate 2M") },
                    supportingText = { Text("Added last, so they win over antimony's choices.") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (command != null) {
                    HorizontalDivider()
                    Text("Command that will run for each link:", style = MaterialTheme.typography.labelMedium)
                    SelectionContainer {
                        Text(command, style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace))
                    }
                    TextButton(onClick = {
                        context.getSystemService(ClipboardManager::class.java)
                            ?.setPrimaryClip(ClipData.newPlainText("yt-dlp command", command))
                    }) { Text("Copy command") }
                }
            }
        }
    }
}

@Composable
private fun TypeLinkDialog(onAdd: (String) -> Unit, onDismiss: () -> Unit) {
    var text by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Add a link") },
        text = {
            OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                placeholder = { Text("youtu.be/…") },
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = { TextButton(onClick = { onAdd(text) }, enabled = text.isNotBlank()) { Text("Add") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

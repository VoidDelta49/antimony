package app.antimony.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Code
import androidx.compose.material.icons.filled.RestartAlt
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.antimony.AppModel
import app.antimony.Field
import app.antimony.Notice

/** The same settings as the terminal menu and the desktop window, saved to the same kind of config file. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(model: AppModel, modifier: Modifier = Modifier, onEditConfig: () -> Unit) {
    val state by model.state.collectAsState()
    val notice by model.settingsNotice.collectAsState()
    var editing by rememberSaveable { mutableStateOf<String?>(null) }
    var confirmReset by rememberSaveable { mutableStateOf(false) }

    Scaffold(
        modifier = modifier,
        contentWindowInsets = WindowInsets(0),
        topBar = { TopAppBar(title = { Text("Settings") }) },
    ) { padding ->
        LazyColumn(Modifier.padding(padding).fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
            state.configError?.let { e ->
                item {
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                        NoticeCard(Notice("Your config file has a problem: ${e.msg}", e.hint, ok = false))
                        TextButton(onClick = onEditConfig) { Text("Open it to fix it") }
                    }
                }
            }
            notice?.let { n ->
                item {
                    NoticeCard(n, onDismiss = model::dismissSettingsNotice, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                }
            }
            item {
                Text(
                    "Changes are saved right away." +
                        (state.filePreset?.let { " Your config file also applies the preset '$it' to every download." } ?: ""),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
            items(state.fields, key = { it.key }) { field ->
                val supporting = field.override?.let { "Compatibility mode uses $it" } ?: field.display
                if (field.kind == "toggle") {
                    val on = field.value == "true"
                    ListItem(
                        headlineContent = { Text(field.label) },
                        supportingContent = field.override?.let { { Text(supporting) } },
                        trailingContent = { Switch(checked = on, onCheckedChange = null) },
                        modifier = Modifier.selectable(
                            selected = on,
                            role = Role.Switch,
                            onClick = { model.set(field.key, (!on).toString()) },
                        ),
                    )
                } else {
                    ListItem(
                        headlineContent = { Text(field.label) },
                        supportingContent = { Text(supporting) },
                        modifier = Modifier.clickable { editing = field.key },
                    )
                }
            }
            item { HorizontalDivider(Modifier.padding(vertical = 8.dp)) }
            item {
                ListItem(
                    headlineContent = { Text("Edit config file (advanced)") },
                    supportingContent = { Text("Your own presets, raw yt-dlp arguments, and every other option") },
                    leadingContent = { Icon(Icons.Filled.Code, contentDescription = null) },
                    modifier = Modifier.clickable(onClick = onEditConfig),
                )
            }
            item {
                ListItem(
                    headlineContent = { Text("Reset everything to defaults") },
                    supportingContent = { Text("Your presets are kept") },
                    leadingContent = { Icon(Icons.Filled.RestartAlt, contentDescription = null) },
                    modifier = Modifier.clickable { confirmReset = true },
                )
            }
        }
    }

    state.fields.firstOrNull { it.key == editing }?.let { field ->
        val close = { editing = null }
        if (field.kind == "choice") {
            ChoiceDialog(field, onPick = { model.set(field.key, it); close() }, onDismiss = close)
        } else {
            TextDialog(
                field,
                onSave = { model.set(field.key, it); close() },
                onDefault = { model.set(field.key, null); close() },
                onDismiss = close,
            )
        }
    }

    if (confirmReset) {
        AlertDialog(
            onDismissRequest = { confirmReset = false },
            title = { Text("Reset all settings?") },
            text = { Text("Every setting goes back to its default. Your presets are kept.") },
            confirmButton = { TextButton(onClick = { model.reset(); confirmReset = false }) { Text("Reset") } },
            dismissButton = { TextButton(onClick = { confirmReset = false }) { Text("Keep my settings") } },
        )
    }
}

@Composable
private fun ChoiceDialog(field: Field, onPick: (String) -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(field.label) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                field.override?.let {
                    Text(
                        "Compatibility mode is on, so downloads use $it.",
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(bottom = 8.dp),
                    )
                }
                field.choices.forEach { choice ->
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .selectable(selected = choice.value == field.value, role = Role.RadioButton) { onPick(choice.value) }
                            .padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = choice.value == field.value, onClick = null)
                        Text(choice.label, modifier = Modifier.padding(start = 12.dp))
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** What to type, for the settings that are free text. */
private fun help(key: String, kind: String): String? = when {
    kind == "list" -> "Comma-separated, e.g. en, ja"
    key == "audio_dir" || key == "video_dir" ->
        "A folder in your phone's storage. ~/Music and ~/Podcasts are used as they are, ~/Videos " +
            "becomes Movies, and other names go inside Music or Movies."
    key == "output_template" -> "A yt-dlp output template, e.g. %(uploader)s/%(title)s.%(ext)s"
    key == "archive_file" -> "Leave empty to turn off. ~ means antimony's own storage."
    else -> null
}

@Composable
private fun TextDialog(field: Field, onSave: (String) -> Unit, onDefault: () -> Unit, onDismiss: () -> Unit) {
    var text by remember(field.key) { mutableStateOf(field.value) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(field.label) },
        text = {
            OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                singleLine = true,
                supportingText = help(field.key, field.kind)?.let { { Text(it) } },
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = { TextButton(onClick = { onSave(text) }) { Text("Save") } },
        dismissButton = {
            Row {
                TextButton(onClick = onDefault) { Text("Default") }
                TextButton(onClick = onDismiss) { Text("Cancel") }
            }
        },
    )
}

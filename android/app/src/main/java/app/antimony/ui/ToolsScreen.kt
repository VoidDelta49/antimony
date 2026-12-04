package app.antimony.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import app.antimony.AppModel
import app.antimony.Core
import app.antimony.Downloads

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ToolsScreen(model: AppModel, modifier: Modifier = Modifier, onEditConfig: () -> Unit) {
    val version by model.ytdlpVersion.collectAsState()
    val status by model.toolsStatus.collectAsState()
    val updating by model.updating.collectAsState()
    val running by Downloads.running.collectAsState()
    val state by model.state.collectAsState()

    Scaffold(
        modifier = modifier,
        contentWindowInsets = WindowInsets(0),
        topBar = { TopAppBar(title = { Text("Tools") }) },
    ) { padding ->
        LazyColumn(
            Modifier.padding(padding).fillMaxSize(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item {
                Section("yt-dlp") {
                    Text(
                        version?.let { "Version $it" } ?: "Setting up…",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    Text(
                        "The free tool that does the downloading. YouTube changes often: if downloads break, update first.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Button(onClick = model::updateYtdlp, enabled = !updating && !running) {
                        if (updating) {
                            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                            Spacer(Modifier.width(8.dp))
                            Text("Updating…")
                        } else {
                            Text("Update yt-dlp")
                        }
                    }
                    if (running) {
                        Text("Wait for the download to finish.", style = MaterialTheme.typography.bodySmall)
                    }
                    status?.let { NoticeCard(it) }
                }
            }
            item {
                Section("ffmpeg") {
                    Text(
                        "Built in. It converts music to your chosen format and joins video with its sound.",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
            item {
                Section("Presets") {
                    Text(
                        "Pick one on the Download tab. Add your own as [presets.<name>] in the config file.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    state.presets.forEach { p ->
                        Column(Modifier.padding(top = 4.dp)) {
                            Text(p.name, style = MaterialTheme.typography.titleSmall)
                            Text(p.description, style = MaterialTheme.typography.bodySmall)
                            Text(
                                p.summary,
                                style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
            item {
                Section("Config file") {
                    Text(
                        Core.configFile.path,
                        style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                    )
                    Text(
                        "The same format as antimony on a computer, so you can copy settings and presets across.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    OutlinedButton(onClick = onEditConfig) { Text("Edit config file") }
                }
            }
            item {
                Section("About") {
                    Text("antimony ${Core.version} for Android", style = MaterialTheme.typography.bodyMedium)
                    Text(
                        "Built on yt-dlp and ffmpeg. For content you have the right to download.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun Section(title: String, content: @Composable () -> Unit) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(title, style = MaterialTheme.typography.titleMedium)
            }
            content()
        }
    }
}

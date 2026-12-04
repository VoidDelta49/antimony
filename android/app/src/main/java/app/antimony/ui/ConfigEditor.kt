package app.antimony.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import app.antimony.AntimonyError
import app.antimony.AppModel
import app.antimony.Core
import app.antimony.Notice

/** The config file as text, for presets, extra_args and everything the Settings tab doesn't show. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConfigEditor(model: AppModel, onClose: () -> Unit) {
    var text by rememberSaveable {
        mutableStateOf(runCatching { Core.configFile.readText() }.getOrDefault(Core.exampleConfig))
    }
    var problem by rememberSaveable { mutableStateOf<Pair<String, String?>?>(null) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Config file") },
                navigationIcon = {
                    IconButton(onClick = onClose) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back without saving")
                    }
                },
                actions = {
                    TextButton(onClick = {
                        try {
                            model.saveConfig(text)
                            onClose()
                        } catch (e: AntimonyError) {
                            problem = e.msg to e.hint
                        }
                    }) { Text("Save") }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).imePadding().fillMaxSize().padding(horizontal = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            problem?.let { (msg, hint) ->
                NoticeCard(Notice("Not saved: $msg", hint, ok = false), onDismiss = { problem = null })
            }
            Text(
                "Lines starting with # are comments. Remove the # in front of a setting to change it.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                modifier = Modifier.fillMaxWidth().weight(1f),
            )
            Row(Modifier.fillMaxWidth()) {
                TextButton(onClick = { text = Core.exampleConfig }) { Text("Start over from the example") }
            }
        }
    }
}

package app.antimony.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Build
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import app.antimony.AppModel
import kotlinx.coroutines.flow.StateFlow

enum class Tab(val label: String, val icon: ImageVector) {
    Download("Download", Icons.Filled.Download),
    Settings("Settings", Icons.Filled.Settings),
    Tools("Tools", Icons.Filled.Build),
}

/** Download / Settings / Tools, like the desktop window, as bottom tabs. */
@Composable
fun MainScreen(model: AppModel, shared: StateFlow<Int>) {
    var tab by rememberSaveable { mutableStateOf(Tab.Download) }
    var editingConfig by rememberSaveable { mutableStateOf(false) }
    val sharedCount by shared.collectAsState()
    LaunchedEffect(sharedCount) {
        if (sharedCount > 0) {
            tab = Tab.Download
            editingConfig = false
        }
    }

    if (editingConfig) {
        BackHandler { editingConfig = false }
        ConfigEditor(model, onClose = { editingConfig = false })
        return
    }
    BackHandler(enabled = tab != Tab.Download) { tab = Tab.Download }

    // Each tab draws its own top bar, which handles the status bar.
    Scaffold(
        contentWindowInsets = WindowInsets(0),
        bottomBar = {
            NavigationBar {
                Tab.entries.forEach { t ->
                    NavigationBarItem(
                        selected = tab == t,
                        onClick = { tab = t },
                        icon = { Icon(t.icon, contentDescription = null) },
                        label = { Text(t.label) },
                    )
                }
            }
        },
    ) { padding ->
        val modifier = Modifier.padding(padding)
        when (tab) {
            Tab.Download -> DownloadScreen(model, modifier)
            Tab.Settings -> SettingsScreen(model, modifier, onEditConfig = { editingConfig = true })
            Tab.Tools -> ToolsScreen(model, modifier, onEditConfig = { editingConfig = true })
        }
    }
}

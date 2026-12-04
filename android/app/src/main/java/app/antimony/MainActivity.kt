package app.antimony

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import kotlinx.coroutines.flow.MutableStateFlow
import app.antimony.ui.AntimonyTheme
import app.antimony.ui.MainScreen

class MainActivity : ComponentActivity() {
    private val model: AppModel by viewModels()

    /** Bumped when links arrive from another app, so the Download tab is shown. */
    private val shared = MutableStateFlow(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) handle(intent)
        setContent {
            AntimonyTheme {
                MainScreen(model, shared)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        Downloads.visible = true
    }

    override fun onStop() {
        Downloads.visible = false
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    /** "Share" from the YouTube app or a browser sends the link here. */
    private fun handle(intent: Intent?) {
        val text = when (intent?.action) {
            Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)
            Intent.ACTION_PROCESS_TEXT -> intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)?.toString()
            else -> null
        } ?: return
        Downloads.addText(text, model.selection())
        shared.value++
    }
}

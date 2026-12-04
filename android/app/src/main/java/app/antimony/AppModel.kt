package app.antimony

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Settings and the Download screen's choices. The download queue itself is [Downloads]. */
class AppModel(app: Application) : AndroidViewModel(app) {
    private val _state = MutableStateFlow(Core.state())
    val state: StateFlow<AppState> = _state

    /** "audio" or "video": the Music/Video switch, starting from the Default download setting. */
    val mode = MutableStateFlow(_state.value.mode)

    /** A preset picked on the Download screen; null means "use my settings". */
    val preset = MutableStateFlow<String?>(null)

    /** Extra yt-dlp arguments typed under Advanced. */
    val extra = MutableStateFlow("")

    private val _settingsNotice = MutableStateFlow<Notice?>(null)
    val settingsNotice: StateFlow<Notice?> = _settingsNotice

    private val _ytdlpVersion = MutableStateFlow<String?>(null)
    val ytdlpVersion: StateFlow<String?> = _ytdlpVersion

    private val _toolsStatus = MutableStateFlow<Notice?>(null)
    val toolsStatus: StateFlow<Notice?> = _toolsStatus

    private val _updating = MutableStateFlow(false)
    val updating: StateFlow<Boolean> = _updating

    init {
        refreshVersion()
    }

    fun selection() = Selection(preset.value, mode.value, extra.value)

    fun reload() {
        val old = _state.value.mode
        _state.value = Core.state()
        // Keep the Music/Video switch in step with "Default download".
        if (_state.value.mode != old) mode.value = _state.value.mode
    }

    fun set(key: String, value: String?) {
        _settingsNotice.value = try {
            Core.set(key, value)
            null
        } catch (e: AntimonyError) {
            Notice(e.msg, e.hint, ok = false)
        }
        reload()
    }

    fun reset() {
        _settingsNotice.value = try {
            Core.reset()
            Notice("Settings reset to defaults. Your presets are kept.")
        } catch (e: AntimonyError) {
            Notice(e.msg, e.hint, ok = false)
        }
        reload()
    }

    fun dismissSettingsNotice() {
        _settingsNotice.value = null
    }

    /** Throws [AntimonyError] when [text] isn't valid; nothing is written then. */
    fun saveConfig(text: String) {
        Core.checkConfig(text)
        Core.configFile.writeText(text)
        reload()
        _settingsNotice.value = Notice("Saved.")
    }

    fun refreshVersion() = viewModelScope.launch {
        _ytdlpVersion.value = withContext(Dispatchers.IO) {
            try {
                Engine.await()
                Engine.version(getApplication())
            } catch (e: AntimonyError) {
                _toolsStatus.value = Notice(e.msg, e.hint, ok = false)
                null
            }
        }
    }

    fun updateYtdlp() {
        if (_updating.value) return
        _updating.value = true
        viewModelScope.launch {
            _toolsStatus.value = withContext(Dispatchers.IO) {
                try {
                    Engine.await()
                    Notice(Engine.update(getApplication()))
                } catch (e: AntimonyError) {
                    Notice(e.msg, e.hint, ok = false)
                } catch (e: Exception) {
                    Notice("Couldn't update yt-dlp: ${e.message}", "Check your internet connection and try again.", ok = false)
                }
            }
            _updating.value = false
            refreshVersion()
        }
    }
}

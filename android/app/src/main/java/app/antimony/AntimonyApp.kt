package app.antimony

import android.app.Application
import kotlin.concurrent.thread

class AntimonyApp : Application() {
    override fun onCreate() {
        super.onCreate()
        Core.init(filesDir)
        Downloads.init(this)
        DownloadService.createChannel(this)
        // Unpacking Python and ffmpeg takes a moment on first launch.
        thread(name = "antimony-init") { Engine.init(this) }
    }
}

package app.antimony

import android.content.Context
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLException
import com.yausername.youtubedl_android.YoutubeDLRequest
import kotlinx.coroutines.CompletableDeferred

/**
 * The bundled yt-dlp (with its own Python) and ffmpeg. This only runs commands; which
 * arguments to pass and what the output means comes from [Core].
 */
object Engine {
    private val ready = CompletableDeferred<Unit>()

    /** Unpacks Python, yt-dlp and ffmpeg on first launch (a few seconds). Call off the UI thread. */
    fun init(context: Context) {
        try {
            YoutubeDL.getInstance().init(context)
            FFmpeg.getInstance().init(context)
            ready.complete(Unit)
        } catch (e: Throwable) {
            ready.completeExceptionally(
                AntimonyError(
                    "Couldn't set up yt-dlp: ${e.message ?: e.javaClass.simpleName}",
                    "Reinstall antimony. If it keeps happening, your phone's processor may not be supported.",
                    3,
                ),
            )
        }
    }

    /** Waits for [init]; throws its error if it failed. */
    suspend fun await() = ready.await()

    fun version(context: Context): String? = YoutubeDL.getInstance().versionName(context)

    /** Updates yt-dlp; returns a message to show. */
    fun update(context: Context): String =
        when (YoutubeDL.getInstance().updateYoutubeDL(context, YoutubeDL.UpdateChannel._STABLE)) {
            YoutubeDL.UpdateStatus.ALREADY_UP_TO_DATE -> "yt-dlp is already up to date."
            else -> "Updated yt-dlp to ${version(context) ?: "the latest version"}."
        }

    /** Look up what a link is (title, channel, length). */
    fun lookup(sel: Selection, url: String): Pair<Info, Boolean> {
        val a = Core.lookupArgs(sel)
        val request = YoutubeDLRequest(url).addCommands(a.args)
        val info = try {
            val r = YoutubeDL.getInstance().execute(request)
            Core.lookupResult(true, r.out, r.err)
        } catch (e: YoutubeDLException) {
            Core.lookupResult(false, "", e.message ?: "")
        }
        return info to a.thumbnails
    }

    /**
     * Run yt-dlp with [args] (which end in `--`) on [url], passing each output line to
     * [onLine]. Throws [YoutubeDLException] (message: yt-dlp's stderr) when yt-dlp fails and
     * [YoutubeDL.CanceledException] after [cancel].
     */
    fun run(args: List<String>, url: String, processId: String, onLine: (String) -> Unit) {
        val request = YoutubeDLRequest(url).addCommands(args)
        YoutubeDL.getInstance().execute(request, processId) { _, _, line -> onLine(line) }
    }

    fun cancel(processId: String) {
        YoutubeDL.getInstance().destroyProcessById(processId)
    }
}

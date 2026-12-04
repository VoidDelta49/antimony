package app.antimony

import android.content.Context
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.io.File
import java.util.concurrent.atomic.AtomicLong

enum class Status { Idle, Waiting, Downloading, Converting, Done, Failed, Stopped }

data class Item(
    val id: Long,
    val url: String,
    val info: Info? = null,
    val lookingUp: Boolean = true,
    val lookupError: String? = null,
    val thumbnails: Boolean = true,
    val status: Status = Status.Idle,
    /** 0..1 while downloading, null when unknown. */
    val progress: Float? = null,
    val progressText: String = "",
    val files: List<SavedFile> = emptyList(),
    val error: AntimonyError? = null,
)

/** Something to tell the person, e.g. "All done: 3 files saved." */
data class Notice(val text: String, val hint: String? = null, val ok: Boolean = true)

/**
 * The list of links and the download queue: one yt-dlp run per link, one link at a time.
 * Links added during a download join the queue. Lives as long as the app process, so
 * downloads carry on while the screen is off ([DownloadService] keeps the process alive).
 */
@OptIn(ExperimentalCoroutinesApi::class)
object Downloads {
    private lateinit var app: Context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lookups = Dispatchers.IO.limitedParallelism(3)
    private val nextId = AtomicLong(1)

    private val _items = MutableStateFlow<List<Item>>(emptyList())
    val items: StateFlow<List<Item>> = _items

    private val _running = MutableStateFlow(false)
    val running: StateFlow<Boolean> = _running

    private val _stopping = MutableStateFlow(false)
    val stopping: StateFlow<Boolean> = _stopping

    private val _notice = MutableStateFlow<Notice?>(null)
    val notice: StateFlow<Notice?> = _notice

    @Volatile
    private var current: Long? = null

    /** Whether antimony is on screen; set by [MainActivity]. */
    @Volatile
    var visible = false

    /** Replace the list, for tests and previews. */
    fun show(items: List<Item>, notice: Notice? = null) {
        _items.value = items
        _notice.value = notice
    }

    fun init(context: Context) {
        app = context.applicationContext
    }

    fun dismissNotice() {
        _notice.value = null
    }

    fun say(notice: Notice) {
        _notice.value = notice
    }

    private fun edit(id: Long, f: (Item) -> Item) =
        _items.update { list -> list.map { if (it.id == id) f(it) else it } }

    /** Add the YouTube links found in [text]. Returns how many were new. */
    fun addText(text: String, sel: Selection): Int {
        val links = Core.findLinks(text)
        if (links.isEmpty()) {
            say(
                Notice(
                    "There's no YouTube link in that.",
                    "Copy the link from the YouTube app (Share > Copy link) or your browser, then paste again.",
                    ok = false,
                ),
            )
            return 0
        }
        val known = _items.value.map { it.url }.toSet()
        val new = links.filter { it !in known }
        if (new.isEmpty()) {
            say(Notice("That's already in the list."))
            return 0
        }
        val added = new.map { Item(id = nextId.getAndIncrement(), url = it) }
        _items.update { it + added }
        added.forEach { lookup(it, sel) }
        dismissNotice()
        return added.size
    }

    private fun lookup(item: Item, sel: Selection) = scope.launch(lookups) {
        try {
            Engine.await()
            val (info, thumbnails) = Engine.lookup(sel, item.url)
            edit(item.id) { it.copy(info = info, thumbnails = thumbnails, lookingUp = false) }
        } catch (e: AntimonyError) {
            edit(item.id) { it.copy(lookingUp = false, lookupError = e.msg) }
        } catch (e: Exception) {
            edit(item.id) { it.copy(lookingUp = false, lookupError = e.message) }
        }
    }

    fun remove(id: Long) {
        if (current == id) Engine.cancel(processId(id))
        _items.update { list -> list.filterNot { it.id == id } }
    }

    fun clearFinished() = _items.update { list -> list.filterNot { it.status == Status.Done } }

    fun clearAll() {
        if (!_running.value) _items.value = emptyList()
    }

    fun pending(): Int = _items.value.count { it.status != Status.Done }

    /** Download every link that isn't done yet, one after another. */
    fun start(sel: Selection) {
        if (!_running.compareAndSet(false, true)) return
        _stopping.value = false
        dismissNotice()
        DownloadService.start(app)
        scope.launch {
            var files = 0
            var skipped = 0
            var failed = 0
            val attempted = mutableSetOf<Long>()
            try {
                Engine.await()
                _items.update { list ->
                    list.map { if (it.status != Status.Done) it.copy(status = Status.Waiting, error = null) else it }
                }
                while (!_stopping.value) {
                    val next = _items.value.firstOrNull { it.status != Status.Done && it.id !in attempted } ?: break
                    attempted += next.id
                    val result = runOne(next, sel)
                    files += result.count { !it.skipped }
                    skipped += result.count { it.skipped }
                    if (_items.value.firstOrNull { it.id == next.id }?.status == Status.Failed) failed++
                }
                val done = when {
                    _stopping.value -> Notice("Stopped. $files finished; the rest are still in the list.")
                    failed > 0 -> Notice("$files saved, $failed didn't work. See the list for why.", ok = false)
                    files == 0 && skipped > 0 -> Notice("Nothing new to download. Files you already have are skipped.")
                    else -> Notice("All done: $files file${if (files == 1) "" else "s"} saved.")
                }
                _notice.value = done
                if (!_stopping.value && !visible) DownloadService.finished(app, done.text)
            } catch (e: AntimonyError) {
                _notice.value = Notice(e.msg, e.hint, ok = false)
            } finally {
                _items.update { list -> list.map { if (it.status == Status.Waiting) it.copy(status = Status.Idle) else it } }
                current = null
                _running.value = false
                _stopping.value = false
            }
        }
    }

    fun stop() {
        if (!_running.value) return
        _stopping.value = true
        current?.let { Engine.cancel(processId(it)) }
    }

    private fun processId(id: Long) = "antimony-$id"

    private fun runOne(item: Item, sel: Selection): List<SavedFile> {
        val staging = File(app.filesDir, "staging/${item.id}")
        staging.deleteRecursively()
        staging.mkdirs()
        val saved = mutableListOf<SavedFile>()
        val errors = mutableListOf<String>()
        current = item.id
        edit(item.id) { it.copy(status = Status.Downloading, progress = null, progressText = "Starting…", files = emptyList()) }
        try {
            val plan = Core.plan(sel, staging)
            var cancelled = false
            var failed = false
            try {
                Engine.run(plan.args, item.url, processId(item.id)) { line ->
                    when (val e = Core.parseLine(line)) {
                        is Event.Progress -> edit(item.id) {
                            it.copy(
                                status = Status.Downloading,
                                progress = e.total?.takeIf { t -> t > 0 }?.let { t -> ((e.downloaded ?: 0).toFloat() / t).coerceIn(0f, 1f) },
                                progressText = progressText(e, saved.size, it.info?.playlistCount),
                            )
                        }
                        Event.Converting -> edit(item.id) { it.copy(status = Status.Converting, progress = null, progressText = "Converting…") }
                        is Event.Done -> {
                            saved += MediaSaver.save(app, File(e.path), staging, plan.dest, plan.overwrite)
                            val files = saved.toList()
                            edit(item.id) { it.copy(files = files, progressText = "Next video…") }
                        }
                        is Event.Error -> errors += e.msg
                        null -> {}
                    }
                }
            } catch (e: YoutubeDL.CanceledException) {
                cancelled = true
            } catch (e: YoutubeDLException) {
                failed = true
                errors += (e.message ?: "").lines().filter { it.startsWith("ERROR: ") }.map { it.removePrefix("ERROR: ") }
            }
            if (_stopping.value) cancelled = true
            try {
                Core.outcome(cancelled, failed || cancelled, saved.size, errors)
                edit(item.id) { it.copy(status = Status.Done, progress = 1f) }
            } catch (e: AntimonyError) {
                val status = when {
                    e.code == 130 -> Status.Stopped
                    e.code == 5 -> Status.Done // some playlist items failed; the rest are saved
                    else -> Status.Failed
                }
                edit(item.id) { it.copy(status = status, error = e) }
            }
        } catch (e: AntimonyError) {
            edit(item.id) { it.copy(status = Status.Failed, error = e) }
        } catch (e: Exception) {
            edit(item.id) { it.copy(status = Status.Failed, error = AntimonyError(e.message ?: e.toString())) }
        } finally {
            current = null
            staging.deleteRecursively()
        }
        return saved
    }

    private fun progressText(e: Event.Progress, done: Int, playlistCount: Int?): String {
        val parts = mutableListOf<String>()
        if (playlistCount != null && playlistCount > 1) parts += "Video ${done + 1} of $playlistCount"
        val got = e.downloaded?.let(::size)
        parts += when {
            got != null && e.total != null -> "$got of ${size(e.total)}"
            got != null -> got
            else -> "Downloading…"
        }
        e.speed?.let { parts += "${size(it.toLong())}/s" }
        return parts.joinToString("  ·  ")
    }

    fun size(bytes: Long): String = when {
        bytes >= 1L shl 30 -> "%.1f GB".format(bytes / (1L shl 30).toDouble())
        bytes >= 1L shl 20 -> "%.1f MB".format(bytes / (1L shl 20).toDouble())
        bytes >= 1L shl 10 -> "%.0f KB".format(bytes / (1L shl 10).toDouble())
        else -> "$bytes B"
    }
}

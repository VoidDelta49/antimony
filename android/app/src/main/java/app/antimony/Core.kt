package app.antimony

import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** An error from the library: what went wrong, what to do next, and its exit code. */
class AntimonyError(val msg: String, val hint: String? = null, val code: Int = 1) : Exception(msg)

data class Choice(val value: String, val label: String)

data class Field(
    val key: String,
    val label: String,
    /** "choice", "toggle", "text" or "list". */
    val kind: String,
    val choices: List<Choice>,
    /** The value as typed in a text box. */
    val value: String,
    /** The value as shown to people ("best", "720p", "on"). */
    val display: String,
    /** What compatibility mode uses instead, if it overrides this setting. */
    val override: String?,
)

data class Preset(val name: String, val description: String, val summary: String)

data class AppState(
    val configError: AntimonyError?,
    val fields: List<Field>,
    val presets: List<Preset>,
    /** The "Default download" setting: "audio" or "video". */
    val mode: String,
    /** `preset = "..."` in the config file, applied to every download. */
    val filePreset: String?,
)

data class Info(
    val title: String,
    val uploader: String?,
    val duration: String?,
    val playlistCount: Int?,
    val thumbnail: String?,
)

data class Plan(
    val args: List<String>,
    val mode: String,
    /** Folder in shared storage, e.g. "Music" or "Movies/yt". */
    val dest: String,
    val description: String,
    val overwrite: Boolean,
    val command: String,
)

data class LookupArgs(val args: List<String>, val thumbnails: Boolean)

sealed interface Event {
    data class Progress(val title: String, val downloaded: Long?, val total: Long?, val speed: Double?) : Event
    data object Converting : Event
    data class Done(val id: String, val url: String, val path: String, val title: String) : Event
    data class Error(val msg: String) : Event
}

/** What a download is made from: settings plus the choices on the Download screen. */
data class Selection(val preset: String?, val mode: String, val extra: String)

/** Typed wrappers around [Native.call]. All of antimony's logic lives in the library. */
object Core {
    lateinit var configFile: File
        private set
    private lateinit var home: File

    fun init(filesDir: File) {
        home = filesDir
        configFile = File(filesDir, "antimony/config.toml")
        call("prepare", obj("config" to configFile.path))
    }

    private fun obj(vararg pairs: Pair<String, Any?>) = JSONObject().apply {
        for ((k, v) in pairs) put(k, v ?: JSONObject.NULL)
    }

    private fun call(method: String, args: JSONObject): JSONObject {
        val reply = JSONObject(Native.call(method, args.toString()))
        reply.optJSONObject("error")?.let { throw it.toError() }
        return reply
    }

    private fun JSONObject.toError() =
        AntimonyError(getString("msg"), str("hint"), optInt("code", 1))

    private fun JSONObject.str(key: String): String? = if (isNull(key)) null else optString(key)

    private fun JSONArray.strings() = List(length()) { getString(it) }

    private fun JSONArray.objects() = List(length()) { getJSONObject(it) }

    val version: String by lazy { call("version", JSONObject()).getString("version") }

    fun state(): AppState {
        val s = call("state", obj("config" to configFile.path))
        return AppState(
            configError = s.optJSONObject("config_error")?.toError(),
            fields = s.getJSONArray("fields").objects().map { f ->
                Field(
                    key = f.getString("key"),
                    label = f.getString("label"),
                    kind = f.getString("kind"),
                    choices = f.getJSONArray("choices").objects()
                        .map { Choice(it.getString("value"), it.getString("label")) },
                    value = f.getString("value"),
                    display = f.getString("display"),
                    override = f.str("override"),
                )
            },
            presets = s.getJSONArray("presets").objects().map {
                Preset(it.getString("name"), it.getString("description"), it.getString("summary"))
            },
            mode = s.getString("mode"),
            filePreset = s.str("file_preset"),
        )
    }

    /** Save one setting; `null` removes it from the config file (back to the default). */
    fun set(key: String, value: String?) {
        call("set", obj("config" to configFile.path, "key" to key, "value" to value))
    }

    fun reset() {
        call("reset", obj("config" to configFile.path))
    }

    /** Throws [AntimonyError] when the text isn't a valid config file. */
    fun checkConfig(text: String) {
        call("check_config", obj("text" to text))
    }

    val exampleConfig: String by lazy { call("example_config", JSONObject()).getString("text") }

    fun findLinks(text: String): List<String> =
        call("find_links", obj("text" to text)).getJSONArray("links").strings()

    private fun selection(sel: Selection, staging: File? = null) = obj(
        "config" to configFile.path,
        "preset" to sel.preset,
        "mode" to sel.mode,
        "extra" to sel.extra,
        "staging" to staging?.path,
        "home" to home.path,
    )

    fun plan(sel: Selection, staging: File): Plan {
        val p = call("plan", selection(sel, staging))
        return Plan(
            args = p.getJSONArray("args").strings(),
            mode = p.getString("mode"),
            dest = p.getString("dest"),
            description = p.getString("description"),
            overwrite = p.getBoolean("overwrite"),
            command = p.getString("command"),
        )
    }

    fun lookupArgs(sel: Selection): LookupArgs {
        val a = call("lookup_args", selection(sel))
        return LookupArgs(a.getJSONArray("args").strings(), a.getBoolean("thumbnails"))
    }

    fun lookupResult(ok: Boolean, stdout: String, stderr: String): Info {
        val i = call("lookup_result", obj("ok" to ok, "stdout" to stdout, "stderr" to stderr))
            .getJSONObject("info")
        return Info(
            title = i.getString("title"),
            uploader = i.str("uploader"),
            duration = i.str("duration"),
            playlistCount = if (i.isNull("playlist_count")) null else i.getInt("playlist_count"),
            thumbnail = i.str("thumbnail"),
        )
    }

    fun parseLine(line: String): Event? {
        val e = call("parse_line", obj("line" to line)).optJSONObject("event") ?: return null
        return when (e.getString("type")) {
            "progress" -> e.getJSONObject("data").run {
                Event.Progress(
                    title = getString("title"),
                    downloaded = if (isNull("downloaded")) null else getLong("downloaded"),
                    total = if (isNull("total")) null else getLong("total"),
                    speed = if (isNull("speed")) null else getDouble("speed"),
                )
            }
            "converting" -> Event.Converting
            "done" -> e.getJSONObject("data").run {
                Event.Done(getString("id"), getString("url"), getString("path"), getString("title"))
            }
            "error" -> Event.Error(e.getString("data"))
            else -> null
        }
    }

    /** Throws [AntimonyError] for a run that didn't fully succeed. */
    fun outcome(cancelled: Boolean, failed: Boolean, done: Int, errors: List<String>) {
        call(
            "outcome",
            obj("cancelled" to cancelled, "failed" to failed, "done" to done, "errors" to JSONArray(errors)),
        )
    }
}

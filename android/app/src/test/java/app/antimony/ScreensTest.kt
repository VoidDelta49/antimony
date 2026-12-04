package app.antimony

import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import app.antimony.ui.AntimonyTheme
import app.antimony.ui.MainScreen
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowDialog
import java.io.File

/**
 * The real screens and the real antimony library (built for this computer), drawn on the
 * JVM by Robolectric. yt-dlp itself isn't available here, so downloads aren't run; the
 * list is filled in by hand. Each screen is saved as a PNG under app/build/screenshots.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w400dp-h860dp-xhdpi")
class ScreensTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private fun model() = AppModel(ApplicationProvider.getApplicationContext())

    private fun snap(name: String, dialog: Boolean = false) {
        val dir = File(System.getProperty("antimony.screenshots") ?: "build/screenshots").apply { mkdirs() }
        compose.waitForIdle()
        // Draw the window directly: Robolectric can't do the screen copy captureToImage uses.
        val window = if (dialog) ShadowDialog.getLatestDialog().window!! else compose.activity.window
        val view = window.decorView
        val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        view.draw(Canvas(bitmap))
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test
    fun libraryBridge() {
        val app = ApplicationProvider.getApplicationContext<android.app.Application>()
        assertTrue(Core.configFile.readText().startsWith("# antimony"))
        val state = Core.state()
        assertEquals("audio", state.mode)
        assertTrue(state.presets.any { it.name == "compat" })

        Core.set("max_height", "720")
        assertEquals("720p", Core.state().fields.first { it.key == "max_height" }.display)
        val bad = runCatching { Core.set("max_height", "tall") }.exceptionOrNull() as AntimonyError
        assertTrue(bad.msg, bad.msg.contains("max_height"))

        val plan = Core.plan(Selection(null, "video", "--limit-rate 2M"), File(app.filesDir, "stage"))
        assertEquals("Movies", plan.dest)
        assertEquals("mp4, 720p", plan.description)
        assertEquals("--", plan.args.last())
        assertTrue(plan.args.containsAll(listOf("--limit-rate", "2M")))

        val e = Core.parseLine("antimony-progress:downloading|5|10|NA|2.0|Song") as Event.Progress
        assertEquals(10L, e.total)
        assertEquals(listOf("https://youtu.be/abc"), Core.findLinks("look: youtu.be/abc !"))
        val err = runCatching { Core.outcome(false, true, 0, listOf("[youtube] x: Private video")) }
            .exceptionOrNull() as AntimonyError
        assertEquals("Private video", err.msg)
        Core.reset()
    }

    @Test
    fun screens() {
        val model = model()
        Downloads.show(
            listOf(
                Item(
                    id = 1, url = "https://youtu.be/aqz-KE-bpKQ", lookingUp = false, thumbnails = false,
                    info = Info("Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film", "Blender", "10:35", null, null),
                    status = Status.Downloading, progress = 0.42f, progressText = "112.4 MB of 267.6 MB  ·  4.1 MB/s",
                ),
                Item(
                    id = 2, url = "https://youtu.be/eRsGyueVLvQ", lookingUp = false, thumbnails = false,
                    info = Info("Sintel - Open Movie by Blender Foundation", "Blender", "14:48", null, null),
                    status = Status.Done,
                    files = listOf(SavedFile("Sintel.mp3", "Music", null, "audio/mpeg", skipped = false)),
                ),
                Item(
                    id = 3, url = "https://www.youtube.com/playlist?list=PL123", lookingUp = false, thumbnails = false,
                    info = Info("Open movies", "Blender", null, 12, null), status = Status.Waiting,
                ),
                Item(
                    id = 4, url = "https://youtu.be/private1", lookingUp = false, thumbnails = false,
                    lookupError = "Private video. Sign in if you've been granted access to this video",
                    status = Status.Failed,
                    error = AntimonyError(
                        "Private video. Sign in if you've been granted access to this video",
                        "Check the link. If it worked before, YouTube may have changed something: update yt-dlp on the Tools tab.",
                        4,
                    ),
                ),
                Item(id = 5, url = "https://youtu.be/new"),
            ),
        )
        compose.setContent { AntimonyTheme { MainScreen(model, MutableStateFlow(0)) } }
        snap("1-download")
        // A failed link offers to try again.
        compose.onNode(hasScrollAction()).performScrollToNode(hasText("Try again"))
        snap("1b-download-failed")

        Downloads.show(emptyList(), Notice("That's already in the list."))
        snap("2-download-empty")

        compose.onNode(hasText("Settings") and hasClickAction()).performClick()
        snap("3-settings")
        compose.onNodeWithText("Music format").performClick()
        snap("4-settings-choice", dialog = true)
        compose.onNodeWithText("Cancel").performClick()

        compose.onNode(hasText("Tools") and hasClickAction()).performClick()
        snap("5-tools")
        compose.onNode(hasScrollAction()).performScrollToNode(hasText("Edit config file"))
        compose.onNodeWithText("Edit config file").performClick()
        snap("6-config")
    }
}

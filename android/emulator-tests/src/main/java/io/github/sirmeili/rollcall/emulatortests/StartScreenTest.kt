package io.github.sirmeili.rollcall.emulatortests

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.io.FileNotFoundException
import kotlin.math.abs
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The start screen on the dark theme (docs/checklist.md, Setting up by signing in), compared with
 * the reference screenshot in this module's assets, [REFERENCE]. android/README.md says how to
 * make it again when the start screen changes on purpose.
 *
 * The intro animation stands still for over a second in each cycle, with every word shown, so the
 * test screenshots the start screen over and over while it shows and passes when one frame matches.
 * When none does, it saves the frame the animation stood still on, as [ACTUAL], in the test APK's
 * files (`screenshots/`), which scripts/run-emulator-tests.sh copies off the emulator.
 */
@RunWith(AndroidJUnit4::class)
class StartScreenTest {
    private val app = RollCallApp()
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private var nightMode: String? = null
    private var navigation: String? = null
    private var animations: List<String> = emptyList()

    /**
     * The dark theme, and three-button navigation, the mode the reference is taken in: the
     * navigation bar's height, cropped off, and what it shows depend on the mode, and another
     * test class may have left a different one. Animations on, so the intro plays and stands
     * still.
     */
    @Before
    fun darkThemeAndThreeButtonNavigation() {
        nightMode = app.nightMode()
        navigation = app.navigation()
        animations = app.turnOnAnimations()
        app.useNightMode("yes")
        app.useNavigation(RollCallApp.THREE_BUTTON_NAVIGATION)
    }

    /** Puts back the emulator's dark theme setting, navigation mode and animations. */
    @After
    fun restoreTheEmulator() {
        app.useNavigation(navigation)
        nightMode?.let(app::useNightMode)
        app.restoreAnimations(animations)
    }

    @Test
    fun step69_theStartScreenOnTheDarkThemeMatchesItsReference() {
        val reference = reference()
        app.launchFresh()

        // The frame the animation last stood still on, for a person to look at if none matches.
        var still: Bitmap? = null
        var previous: Bitmap? = null
        var run = 0
        val deadline = System.currentTimeMillis() + START_SCREEN_MS
        while (System.currentTimeMillis() < deadline && !app.shows(FIRST_SCREEN)) {
            val frame = appArea(instrumentation.uiAutomation.takeScreenshot() ?: continue)
            if (reference != null && differingPixels(frame, reference) <= allowed(frame)) return
            run = if (previous != null && differingPixels(frame, previous) == 0) run + 1 else 0
            // A blank frame, before the intro draws, stands still too, but shows nothing to check.
            if (run >= STILL_FRAMES && !blank(frame)) still = frame
            previous = frame
        }

        val saved = still?.let(::save) ?: "not saved: no frame with the intro drawn stood still"
        throw AssertionError(
            if (reference == null) {
                "There is no reference screenshot, $REFERENCE in the emulator tests' assets. " +
                    "The frame the start screen stood still on is $saved: check its words are " +
                    "light, and commit it as the reference (android/README.md, Emulator tests)."
            } else {
                "No frame of the start screen on the dark theme matched $REFERENCE " +
                    "(${reference.width}x${reference.height}); the frame it stood still on is $saved."
            },
        )
    }

    private fun reference(): Bitmap? =
        try {
            instrumentation.context.assets.open(REFERENCE).use(BitmapFactory::decodeStream)
        } catch (_: FileNotFoundException) {
            null
        }

    /** The screenshot without the status bar and the navigation bar, whose clock and icons change. */
    private fun appArea(screen: Bitmap): Bitmap {
        val top = systemDimension("status_bar_height")
        val bottom = systemDimension("navigation_bar_height")
        return Bitmap.createBitmap(screen, 0, top, screen.width, screen.height - top - bottom)
    }

    private fun systemDimension(name: String): Int {
        val resources = Resources.getSystem()
        val id = resources.getIdentifier(name, "dimen", "android")
        return if (id == 0) 0 else resources.getDimensionPixelSize(id)
    }

    /** Whether every pixel is the first one's color, within [CHANNEL_TOLERANCE]: nothing drawn yet. */
    private fun blank(frame: Bitmap): Boolean {
        val all = pixels(frame)
        val first = all[0]
        return all.all { !channel(it, first, 16) && !channel(it, first, 8) && !channel(it, first, 0) }
    }

    /**
     * How many pixels differ by more than [CHANNEL_TOLERANCE] in a color channel; every pixel
     * when the sizes differ.
     */
    private fun differingPixels(a: Bitmap, b: Bitmap): Int {
        if (a.width != b.width || a.height != b.height) return a.width * a.height
        val first = pixels(a)
        val second = pixels(b)
        var count = 0
        for (i in first.indices) {
            val x = first[i]
            val y = second[i]
            if (channel(x, y, 16) || channel(x, y, 8) || channel(x, y, 0)) count++
        }
        return count
    }

    private fun pixels(bitmap: Bitmap): IntArray =
        IntArray(bitmap.width * bitmap.height).also {
            bitmap.getPixels(it, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        }

    private fun channel(x: Int, y: Int, shift: Int): Boolean =
        abs((x shr shift and 0xFF) - (y shr shift and 0xFF)) > CHANNEL_TOLERANCE

    /**
     * A tenth of a percent of the app's area. The intro's words drawn dark, as before the dark
     * theme lit them, change several times as many.
     */
    private fun allowed(frame: Bitmap): Int = frame.width * frame.height / 1000

    private fun save(frame: Bitmap): String {
        val directory = File(instrumentation.targetContext.getExternalFilesDir(null), "screenshots")
        directory.mkdirs()
        val file = File(directory, ACTUAL)
        file.outputStream().use { frame.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return file.absolutePath
    }

    private companion object {
        const val REFERENCE = "step69-dark-start-screen.png"
        const val ACTUAL = "step69-dark-start-screen.actual.png"

        /** The page a fresh app opens on once the start screen is done. */
        const val FIRST_SCREEN = "Set up this phone"

        /** One cycle of the intro (5 s) and the app's cold start, with room to spare. */
        const val START_SCREEN_MS = 15_000L
        const val CHANNEL_TOLERANCE = 32

        /** Frames in a row unchanged: the animation standing still, not a frame caught twice. */
        const val STILL_FRAMES = 2
    }
}

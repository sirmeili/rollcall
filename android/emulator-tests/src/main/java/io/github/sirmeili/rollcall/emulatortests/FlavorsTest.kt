package io.github.sirmeili.rollcall.emulatortests

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The checklist's Flavors section (docs/checklist.md). scripts/run-emulator-tests.sh runs it once
 * on each flavor, so the swap is checked starting from each.
 *
 * Instrumentation arguments, which the script passes: `thisApk`, the APK installed for this run,
 * and `otherApk`, the other flavor's, each a path on the emulator.
 */
@RunWith(AndroidJUnit4::class)
class FlavorsTest {
    private val app = RollCallApp()
    private val arguments = InstrumentationRegistry.getArguments()

    // The emulator has no NFC, so the step's "a scan records" isn't checked here: the
    // every-candidate steps 5 and 6 scan on the installed flavor by hand.
    @Test
    fun step42_theOtherFlavorInstallsOverTheTopAndBackStillSetUp() {
        val thisApk = apk("thisApk")
        val otherApk = apk("otherApk")
        app.launchFresh()
        app.pairWith(StackServer(app.serverUrl).registerDevice("step42"))

        installOverTheTop(otherApk)
        app.launch()
        app.waitFor(RollCallApp.PHONE_PAIRING)
        app.waitFor(ONLINE)

        installOverTheTop(thisApk)
        app.launch()
        app.waitFor(RollCallApp.PHONE_PAIRING)
        app.waitFor(ONLINE)
    }

    private fun apk(name: String): String =
        checkNotNull(arguments.getString(name)) {
            "step 42 needs -e $name <APK on the emulator>: run it with scripts/run-emulator-tests.sh and both flavors' APKs"
        }

    /**
     * `adb install -r`: an update in place, keeping the app's data, never an uninstall. It closes
     * the app, as an update does.
     */
    private fun installOverTheTop(apk: String) {
        val output = app.adb("pm install -r $apk")
        assertTrue("installing $apk over the top: $output", output.contains("Success"))
    }

    private companion object {
        /** Scan's status, once the server has answered the phone's token. */
        const val ONLINE = "Online"
    }
}

package io.github.sirmeili.rollcall.emulatortests

import android.widget.EditText
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until

/**
 * The installed RollCall app, driven as a tester would: through its screen, adb and the server
 * (ADR-0030). It reads nothing inside the app, so it works on the release-signed APK.
 *
 * Instrumentation arguments (`am instrument -e <name> <value>`):
 * - `appPackage`: the app under test, `io.github.sirmeili.rollcall` (the release app) unless
 *   given, such as `io.github.sirmeili.rollcall.debug` for a debug build;
 * - `serverUrl`: the end-to-end stack's server as the emulator reaches it, the host's
 *   `http://10.0.2.2:18000` unless given.
 */
class RollCallApp {
    private val arguments = InstrumentationRegistry.getArguments()
    val device: UiDevice = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
    val packageName: String = arguments.getString("appPackage") ?: RELEASE_PACKAGE
    val serverUrl: String = arguments.getString("serverUrl") ?: STACK_URL

    /** Clears the app's data, as on a fresh install, and opens it. */
    fun launchFresh() {
        adb("pm clear $packageName")
        launch()
    }

    /** Opens the app from its launcher activity, and waits until it is shown. */
    fun launch() {
        adb("am start -W -n $packageName/$ACTIVITY")
        device.wait(Until.hasObject(By.pkg(packageName).depth(0)), TIMEOUT_MS)
    }

    /** Closes the app fully, as swiping it away from the recent apps does. */
    fun close() {
        adb("am force-stop $packageName")
    }

    /**
     * From the app's first screen, pairs it with the device by typing the details, as in the
     * checklist's step 3, and waits for Scan, where a paired phone opens.
     */
    fun pairByTyping(device: Stack.Device) {
        tap("Pair with a code instead")
        tap("Type the details instead")
        fill(serverUrl, device.id, device.token)
        tap("Pair")
        waitFor(SCAN_PAIRING)
    }

    /** Runs an adb shell command on the emulator, and returns what it prints. */
    fun adb(command: String): String = device.executeShellCommand(command)

    /** Waits for the text (or a control labelled with it) to show, and returns it. */
    fun waitFor(text: String, timeoutMs: Long = TIMEOUT_MS): UiObject2 {
        val deadline = System.currentTimeMillis() + timeoutMs
        do {
            find(text)?.let { return it }
            device.waitForIdle(POLL_MS)
        } while (System.currentTimeMillis() < deadline)
        throw AssertionError("\"$text\" did not show within ${timeoutMs / 1000} s; the screen shows: ${screenText()}")
    }

    /** Whether the text (or a control labelled with it) shows now. */
    fun shows(text: String): Boolean = find(text) != null

    /** Taps the control labelled with the text, once it shows. */
    fun tap(label: String) {
        waitFor(label).click()
    }

    /**
     * Fills the screen's text fields, top to bottom, with the values given, in order. It sets
     * each field's text as an accessibility service does, so no keyboard covers the screen.
     */
    fun fill(vararg values: String) {
        device.wait(Until.hasObject(textFields()), TIMEOUT_MS)
        val fields = device.findObjects(textFields()).sortedBy { it.visibleBounds.top }
        check(fields.size >= values.size) {
            "expected ${values.size} text fields, found ${fields.size}; the screen shows: ${screenText()}"
        }
        fields.zip(values).forEach { (field, value) -> field.text = value }
    }

    private fun textFields() = By.pkg(packageName).clazz(EditText::class.java)

    private fun find(text: String): UiObject2? =
        device.findObject(By.pkg(packageName).text(text)) ?: device.findObject(By.pkg(packageName).desc(text))

    private fun screenText(): String =
        device.findObjects(By.pkg(packageName).textStartsWith(""))
            .mapNotNull { it.text?.takeIf(String::isNotBlank) }
            .joinToString(" | ")

    companion object {
        const val RELEASE_PACKAGE = "io.github.sirmeili.rollcall"
        const val STACK_URL = "http://10.0.2.2:18000"
        private const val ACTIVITY = "io.github.sirmeili.rollcall.MainActivity"

        /** Scan's Pairing button, which shows only on Scan, so only on a set-up phone. */
        const val SCAN_PAIRING = "Phone pairing"

        /** Long enough for a cold start of the app and its web view on the emulator. */
        const val TIMEOUT_MS = 30_000L
        private const val POLL_MS = 250L
    }
}

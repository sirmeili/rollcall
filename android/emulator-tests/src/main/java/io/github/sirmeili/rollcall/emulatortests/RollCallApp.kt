package io.github.sirmeili.rollcall.emulatortests

import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.EditText
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import java.util.regex.Pattern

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
        adb("am start -W -n $packageName/$MAIN_ACTIVITY")
        device.wait(Until.hasObject(By.pkg(packageName).depth(0)), TIMEOUT_MS)
    }

    /** Closes the app fully, as from the recent apps, and opens it again. */
    fun reopen() {
        adb("am force-stop $packageName")
        launch()
    }

    /**
     * Pairs the app, on a fresh install, with the scanner registered on the server, typing its
     * details as on Pair with a code instead, and waits for Scan.
     */
    fun pairWith(device: StackServer.Device) {
        tap("Pair with a code instead")
        tap("Type the details instead")
        fill(serverUrl, device.id, device.token)
        tapButton("Pair")
        waitFor(PHONE_PAIRING)
    }

    /**
     * Sets the app up, on a fresh install, by signing in to the stack's server as [username],
     * and answers what the phone is mainly for: [LOOKING_AT_STOCK] or [SCANNING]. It unlinks the
     * user's earlier phones first, so the server's limit on a user's phones never refuses it.
     */
    fun setUpBySigningIn(username: String, mainlyFor: String) {
        StackServer(serverUrl).unlinkPhonesOf(username)
        // Android would ask whether RollCall may show notifications, over the screen (step 47,
        // still checked by hand): allow them first.
        adb("pm grant $packageName android.permission.POST_NOTIFICATIONS")
        waitFor("Server address")
        fill(serverUrl)
        tap("Continue")
        signIn(username)
        tapStartingWith(mainlyFor)
    }

    /** Signs in as [username], with the stack's password, once the Sign in page shows. */
    fun signIn(username: String) {
        waitFor("Sign in")
        fill(username, StackServer.PASSWORD)
        tapButton("Sign in")
    }

    /** Presses the phone's Back the [way] given, the swipe-back gesture or the Back key. */
    fun pressBack(way: Back) {
        when (way) {
            Back.GESTURE -> {
                val middle = device.displayHeight / 2
                device.swipe(EDGE_PX, middle, device.displayWidth / 2, middle, SWIPE_STEPS)
            }
            Back.KEY -> device.pressBack()
        }
        device.waitForIdle()
    }

    /**
     * The system navigation overlay turned on now, such as [GESTURE_NAVIGATION], or null when
     * none is and the emulator's default applies. The navigation mode is the emulator's, so a
     * test that changes it puts this back afterwards.
     */
    fun navigation(): String? =
        adb("cmd overlay list").lineSequence()
            .map(String::trim)
            .firstOrNull { it.startsWith("[x] $NAVIGATION_OVERLAY") }
            ?.removePrefix("[x] ")

    /**
     * Turns on the navigation [overlay], such as [GESTURE_NAVIGATION] for the swipe-back gesture,
     * or with null turns off the one that is on, back to the emulator's default.
     */
    fun useNavigation(overlay: String?) {
        if (overlay != null) {
            adb("cmd overlay enable-exclusive --category $overlay")
        } else {
            navigation()?.let { adb("cmd overlay disable $it") }
        }
        device.waitForIdle()
    }

    /**
     * The dark theme setting now: `yes`, `no`, `auto` or `custom`. It is the emulator's, so a
     * test that changes it with [useNightMode] puts this back afterwards.
     */
    fun nightMode(): String {
        val shown = adb("cmd uimode night")
        return NIGHT_MODE.find(shown)?.groupValues?.get(1)
            ?: throw AssertionError("cmd uimode night showed no night mode: $shown")
    }

    /** Sets the dark theme: `yes`, `no`, `auto` or `custom`. */
    fun useNightMode(mode: String) {
        adb("cmd uimode night $mode")
        device.waitForIdle()
    }

    /**
     * Turns the emulator's animations on, and returns their settings before, for
     * [restoreAnimations]. The start screen's animation sets how long it shows, and an emulator
     * with animations off, as the Release workflow's is, cuts it short.
     */
    fun turnOnAnimations(): List<String> {
        val before = ANIMATION_SCALES.map { adb("settings get global $it").trim() }
        ANIMATION_SCALES.forEach { adb("settings put global $it 1") }
        return before
    }

    /** Puts back the animation settings [turnOnAnimations] returned. */
    fun restoreAnimations(before: List<String>) {
        ANIMATION_SCALES.zip(before).forEach { (scale, value) ->
            adb(if (value == "null") "settings delete global $scale" else "settings put global $scale $value")
        }
    }

    /** Waits until the app has gone to the background, and checks that it is still running. */
    fun waitForBackground() {
        if (!device.wait(Until.gone(By.pkg(packageName).depth(0)), TIMEOUT_MS)) {
            throw AssertionError("the app is still in front; the screen shows: ${screenText()}")
        }
        check(adb("pidof $packageName").isNotBlank()) { "the app closed instead of going to the background" }
    }

    /** Whether the app is in front. */
    fun inFront(): Boolean = device.hasObject(By.pkg(packageName).depth(0))

    /** Whether the app stays in front for [settleMs]. */
    fun stillInFront(settleMs: Long = SETTLE_MS): Boolean =
        !device.wait(Until.gone(By.pkg(packageName).depth(0)), settleMs)

    /** Whether text holding [part] shows within [settleMs]. */
    fun showsWithin(part: String, settleMs: Long = SETTLE_MS): Boolean =
        device.wait(Until.hasObject(By.pkg(packageName).textContains(part)), settleMs) == true

    /** Whether text holding [part] stays away for [settleMs]. */
    fun staysAway(part: String, settleMs: Long = SETTLE_MS): Boolean = !showsWithin(part, settleMs)

    /** Opens the app again from the recent apps, where it is the newest. */
    fun openFromRecents() {
        device.pressRecentApps()
        device.waitForIdle()
        // The newest app's card fills the middle of the screen.
        device.click(device.displayWidth / 2, device.displayHeight / 2)
        if (!device.wait(Until.hasObject(By.pkg(packageName).depth(0)), TIMEOUT_MS)) {
            throw AssertionError("the app didn't open from the recent apps")
        }
    }

    /**
     * Scrolls the page down until the text (or a control labelled with it) shows clear of the
     * bottom bar, and returns it. A [button] is looked for among buttons only.
     */
    fun scrollTo(text: String, button: Boolean = false): UiObject2 {
        repeat(MAX_SCROLLS) {
            val found = waitFor(text).let { shown -> if (button) findButton(text) ?: shown else shown }
            val bounds = found.visibleBounds
            if (!bounds.isEmpty && bounds.centerY() < device.displayHeight * 3 / 4) return found
            val x = device.displayWidth / 2
            device.swipe(x, device.displayHeight * 3 / 5, x, device.displayHeight * 2 / 5, SWIPE_STEPS)
            device.waitForIdle()
        }
        throw AssertionError("\"$text\" didn't scroll into view; the screen shows: ${screenText()}")
    }

    /**
     * Fills the text field under the label [label], such as "Title", or a label that starts
     * with it and a space, such as "Link (optional)".
     */
    fun fillField(label: String, value: String) {
        val labelled = Pattern.compile("^${Pattern.quote(label)}( .*)?$", Pattern.DOTALL)
        val shown = device.wait(Until.findObject(By.pkg(packageName).text(labelled)), TIMEOUT_MS)
            ?: throw AssertionError("no label \"$label\" showed; the screen shows: ${screenText()}")
        val top = scrollTo(shown.text).visibleBounds.top
        val field = device.findObjects(textFields())
            .filter { it.visibleBounds.top >= top }
            .minByOrNull { it.visibleBounds.top }
            ?: throw AssertionError("no text field under \"$label\"; the screen shows: ${screenText()}")
        field.text = value
    }

    /** Whether a text field holds the value. */
    fun fieldHolds(value: String): Boolean = device.findObjects(textFields()).any { it.text == value }

    /**
     * Clicks the control labelled with the text as a screen reader does, through the
     * accessibility node, for a control that a dimmed page covers from a finger.
     */
    fun clickAccessibly(label: String) {
        waitFor(label)
        val root = InstrumentationRegistry.getInstrumentation().uiAutomation.rootInActiveWindow
            ?: throw AssertionError("no window to click \"$label\" in")
        val node = root.findAccessibilityNodeInfosByText(label)
            .firstOrNull { it.text?.toString() == label || it.contentDescription?.toString() == label }
            ?: throw AssertionError("no control labelled \"$label\"; the screen shows: ${screenText()}")
        check(node.performAction(AccessibilityNodeInfo.ACTION_CLICK)) { "\"$label\" refused the click" }
    }

    /** Waits until the text (or a control labelled with it) has gone. */
    fun waitUntilGone(text: String) {
        val gone = device.wait(Until.gone(By.pkg(packageName).text(text)), TIMEOUT_MS) &&
            device.wait(Until.gone(By.pkg(packageName).desc(text)), TIMEOUT_MS)
        if (!gone) throw AssertionError("\"$text\" still shows; the screen shows: ${screenText()}")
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

    /** Waits for text that holds [part] to show, such as a long message, and returns it. */
    fun waitForContaining(part: String, timeoutMs: Long = TIMEOUT_MS): UiObject2 =
        device.wait(Until.findObject(By.pkg(packageName).textContains(part)), timeoutMs)
            ?: throw AssertionError("no text holding \"$part\" showed; the screen shows: ${screenText()}")

    /** Whether the text (or a control labelled with it) shows now. */
    fun shows(text: String): Boolean = find(text) != null

    /** Taps the control labelled with the text, once it shows. */
    fun tap(label: String) {
        waitFor(label).click()
    }

    /** Taps the button labelled with the text, once it shows, where a heading has it too. */
    fun tapButton(label: String) {
        val shown = waitFor(label)
        (findButton(label) ?: shown).click()
    }

    /**
     * Taps the control whose text starts with [label] and a space, once it shows, scrolling it
     * clear of the bottom bar: a choice that holds its hint, such as "Looking at stock Opens on
     * Inventory", or a row that holds its state, such as "This phone Paired".
     */
    fun tapStartingWith(label: String) {
        val starting = By.pkg(packageName).text(Pattern.compile("^${Pattern.quote(label)}( .*)?$", Pattern.DOTALL))
        val deadline = System.currentTimeMillis() + TIMEOUT_MS
        var scrolls = 0
        while (System.currentTimeMillis() < deadline) {
            val found = device.wait(Until.findObject(starting), LOOK_MS)
            if (found != null && found.visibleBounds.centerY() < device.displayHeight * 3 / 4) {
                found.click()
                return
            }
            // Below the screen, or still loading: scroll down a little, up to MAX_SCROLLS times.
            if (scrolls++ < MAX_SCROLLS) {
                val x = device.displayWidth / 2
                device.swipe(x, device.displayHeight * 3 / 5, x, device.displayHeight * 2 / 5, SWIPE_STEPS)
                device.waitForIdle()
            }
        }
        throw AssertionError("nothing starting \"$label\" showed; the screen shows: ${screenText()}")
    }

    private fun findButton(label: String): UiObject2? =
        device.findObject(By.pkg(packageName).clazz(Button::class.java).text(label))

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
        /** Scan's way to Pairing, which only Scan shows. */
        const val PHONE_PAIRING = "Phone pairing"
        /**
         * What a phone set up by signing in is mainly for, the start of its choice (tap it with
         * [tapStartingWith]): it opens on Inventory or on Scan.
         */
        const val LOOKING_AT_STOCK = "Looking at stock"
        const val SCANNING = "Scanning"
        /** Scan's way to the full app, which only Scan shows. */
        const val OPEN_THE_FULL_APP = "Open the full app"
        /** Inventory's introduction. */
        const val INVENTORY = "Every product on hand"
        /** Activity's introduction. */
        const val ACTIVITY = "Every event from scanners"
        private const val MAIN_ACTIVITY = "io.github.sirmeili.rollcall.MainActivity"

        /** The system navigation overlays, one for each navigation mode. */
        private const val NAVIGATION_OVERLAY = "com.android.internal.systemui.navbar."
        const val GESTURE_NAVIGATION = "${NAVIGATION_OVERLAY}gestural"
        const val THREE_BUTTON_NAVIGATION = "${NAVIGATION_OVERLAY}threebutton"
        private val ANIMATION_SCALES =
            listOf("window_animation_scale", "transition_animation_scale", "animator_duration_scale")
        private val NIGHT_MODE = Regex("Night mode: (\\w+)")

        /** Where the swipe-back gesture starts: at the screen's left edge. */
        private const val EDGE_PX = 2
        private const val SWIPE_STEPS = 20
        private const val MAX_SCROLLS = 10

        /** Long enough for a cold start of the app and its web view on the emulator. */
        const val TIMEOUT_MS = 30_000L
        /** How long a page is watched for something that mustn't happen. */
        const val SETTLE_MS = 3_000L
        private const val POLL_MS = 250L
        /** How long [tapStartingWith] looks before it scrolls. */
        private const val LOOK_MS = 2_000L
    }
}

/** The two ways to press the phone's Back: the swipe-back gesture and the Back key. */
enum class Back {
    GESTURE,
    KEY,
}

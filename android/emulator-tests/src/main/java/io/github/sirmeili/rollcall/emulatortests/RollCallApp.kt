package io.github.sirmeili.rollcall.emulatortests

import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import android.webkit.WebView
import android.widget.Button
import android.widget.EditText
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Direction
import androidx.test.uiautomator.SearchCondition
import androidx.test.uiautomator.StaleObjectException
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
        waitFresh(Until.hasObject(By.pkg(packageName).depth(0)), TIMEOUT_MS)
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
        // The keyboard, when it shows, takes a Back itself, to go away: put it away first, so
        // this Back reaches the app.
        if (keyboardShows()) {
            device.pressBack()
            val gone = System.currentTimeMillis() + KEYBOARD_MS
            while (keyboardShows() && System.currentTimeMillis() < gone) device.waitForIdle(POLL_MS)
            // Its closing animation still takes a Back gesture.
            SystemClock.sleep(KEYBOARD_MS / 4)
        }
        when (way) {
            Back.GESTURE -> {
                val middle = device.displayHeight / 2
                // As the input command swipes: UiAutomator's own swipe goes nowhere on a small
                // screen, such as the Release workflow's emulator's.
                adb("input swipe $EDGE_PX $middle ${device.displayWidth / 2} $middle $BACK_SWIPE_MS")
            }
            Back.KEY -> device.pressBack()
        }
        device.waitForIdle()
    }

    /** Whether the keyboard shows. */
    fun keyboardShows(): Boolean =
        InstrumentationRegistry.getInstrumentation().uiAutomation.windows
            .any { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }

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
        if (!waitFresh(Until.gone(By.pkg(packageName).depth(0)), TIMEOUT_MS)) {
            throw AssertionError("the app is still in front; the screen shows: ${screenText()}")
        }
        check(adb("pidof $packageName").isNotBlank()) { "the app closed instead of going to the background" }
    }

    /** Whether the app is in front. */
    fun inFront(): Boolean = freshView().hasObject(By.pkg(packageName).depth(0))

    /** Whether the app stays in front for [settleMs]. */
    fun stillInFront(settleMs: Long = SETTLE_MS): Boolean =
        !waitFresh(Until.gone(By.pkg(packageName).depth(0)), settleMs)

    /** Whether text holding [part] shows within [settleMs]. */
    fun showsWithin(part: String, settleMs: Long = SETTLE_MS): Boolean =
        waitFresh(Until.hasObject(By.pkg(packageName).textContains(part)), settleMs) == true

    /** Whether text holding [part] stays away for [settleMs]. */
    fun staysAway(part: String, settleMs: Long = SETTLE_MS): Boolean = !showsWithin(part, settleMs)

    /** Opens the app again from the recent apps, where it is the newest. */
    fun openFromRecents() {
        device.pressRecentApps()
        // The app's card, which the recent apps label with its name, once they show.
        val card = waitFresh(Until.findObject(By.desc(APP_NAME)), TIMEOUT_MS)
            ?: throw AssertionError("the recent apps showed no RollCall card")
        card.click()
        if (!waitFresh(Until.hasObject(By.pkg(packageName).depth(0)), TIMEOUT_MS)) {
            throw AssertionError("the app didn't open from the recent apps")
        }
    }

    /**
     * Scrolls the page down until the text (or a control labelled with it) shows clear of the
     * bottom bar, and returns it. A [button] is looked for among buttons only.
     */
    fun scrollTo(text: String, button: Boolean = false): UiObject2 =
        scrollUntil("\"$text\"") { if (button) findButton(text) ?: find(text) else find(text) }

    /**
     * Fills the text field under the label [label], such as "Title", or a label that starts
     * with it and a space, such as "Link (optional)". It focuses the field first, as a person
     * tapping it does, so the form knows it was started on, and leaves it once it is filled,
     * which puts the keyboard away. It finds the field again if the page redraws it between
     * finding and filling it, as a form can while it loads; whether the value took is still
     * for the caller to check.
     */
    fun fillField(label: String, value: String) {
        // The page may redraw under the field as it is found: find it again.
        repeat(FILL_TRIES - 1) {
            try {
                return tryToFillField(label, value)
            } catch (_: StaleObjectException) {
                device.waitForIdle()
            }
        }
        tryToFillField(label, value)
    }

    private fun tryToFillField(label: String, value: String) {
        val labelled = By.pkg(packageName).text(Pattern.compile("^${Pattern.quote(label)}( .*)?$", Pattern.DOTALL))
        val top = scrollUntil("the label \"$label\"") { device.findObject(labelled) }.visibleBounds.top
        val field = device.findObjects(textFields())
            .filter { it.visibleBounds.top >= top }
            .minByOrNull { it.visibleBounds.top }
            ?: throw AssertionError("no text field under \"$label\"; the screen shows: ${screenText()}")
        val node = accessibilityNode(field)
        check(node.performAction(AccessibilityNodeInfo.ACTION_FOCUS)) { "the field under \"$label\" refused the focus" }
        field.text = value
        node.performAction(AccessibilityNodeInfo.ACTION_CLEAR_FOCUS)
        device.waitForIdle()
    }

    /** The text field's accessibility node, to act on it as a screen reader does. */
    private fun accessibilityNode(field: UiObject2): AccessibilityNodeInfo {
        val bounds = field.visibleBounds
        val root = InstrumentationRegistry.getInstrumentation().uiAutomation.rootInActiveWindow
            ?: throw AssertionError("no window holding the field at $bounds")
        return nodes(root).firstOrNull { node ->
            node.isEditable && Rect().also(node::getBoundsInScreen) == bounds
        } ?: throw AssertionError("no accessibility node for the field at $bounds")
    }

    /** Whether the bounds end above the bottom bar, which takes the screen's bottom sixth at most. */
    private fun clearOfTheBottomBar(bounds: Rect): Boolean = bounds.bottom <= device.displayHeight * 5 / 6

    private fun nodes(root: AccessibilityNodeInfo): Sequence<AccessibilityNodeInfo> = sequence {
        yield(root)
        for (i in 0 until root.childCount) root.getChild(i)?.let { yieldAll(nodes(it)) }
    }

    /**
     * Looks for what [find] finds, scrolling the page down a little each time it hasn't shown
     * clear of the bottom bar, and returns it. A page's rows below the screen are left out of
     * its accessibility tree until they are scrolled to.
     */
    private fun scrollUntil(what: String, find: () -> UiObject2?): UiObject2 {
        // Long enough for the page to load, and for a look after each scroll.
        var deadline = System.currentTimeMillis() + TIMEOUT_MS
        var scrolls = 0
        var atTheEnd = false
        while (System.currentTimeMillis() < deadline) {
            val looking = System.currentTimeMillis() + LOOK_MS
            do {
                val found = find()
                if (found != null) {
                    val bounds = found.visibleBounds
                    // At the end of the page, it shows as clear of the bottom bar as it can be.
                    if (!bounds.isEmpty && (atTheEnd || clearOfTheBottomBar(bounds))) return found
                    if (!atTheEnd) break
                }
                device.waitForIdle(POLL_MS)
            } while (System.currentTimeMillis() < looking)
            // Once the page can't scroll further, stop: dragging past its end empties its
            // accessibility tree for a while.
            if (!atTheEnd && scrolls++ < MAX_SCROLLS) {
                atTheEnd = !scrollDown()
                deadline = maxOf(deadline, System.currentTimeMillis() + LOOK_MS)
            }
        }
        throw AssertionError("$what didn't show, or scroll into view; the screen shows: ${screenText()}")
    }

    /**
     * Scrolls the page down by part of the screen, and returns whether it can scroll further.
     * It swipes clear of the bottom bar, slowly enough not to fling the page.
     */
    private fun scrollDown(): Boolean {
        val page = device.findObject(By.pkg(packageName).clazz(WebView::class.java).scrollable(true))
            ?: return true.also { device.waitForIdle(POLL_MS) }
        page.setGestureMargins(0, device.displayHeight / 5, 0, device.displayHeight / 4)
        val more = page.scroll(Direction.DOWN, SCROLL_PART, SCROLL_SPEED)
        device.waitForIdle()
        return more
    }

    /** Whether a text field holds the value. */
    fun fieldHolds(value: String): Boolean = freshView().findObjects(textFields()).any { it.text == value }

    /**
     * Waits for the dialog or sheet named [name], such as the menu ("Menu"), to show. A sheet
     * is modal, so the page behind it, its dim layer included, is hidden from accessibility:
     * look for the sheet itself.
     */
    fun waitForDialog(name: String) {
        if (!waitFresh(Until.hasObject(dialog(name)), TIMEOUT_MS)) {
            throw AssertionError("no \"$name\" dialog showed; the screen shows: ${screenText()}")
        }
    }

    /** Whether the dialog or sheet named [name] shows now. */
    fun showsDialog(name: String): Boolean = freshView().hasObject(dialog(name))

    /** Waits until the dialog or sheet named [name] has gone. */
    fun waitUntilDialogGone(name: String) {
        if (!waitFresh(Until.gone(dialog(name)), TIMEOUT_MS)) {
            throw AssertionError("the \"$name\" dialog still shows; the screen shows: ${screenText()}")
        }
    }

    private fun dialog(name: String) = By.pkg(packageName).clazz(DIALOG_CLASS).text(name)

    /**
     * The device, with the test's view of the screen fetched afresh. On Android 16 the web view
     * doesn't report its scrolling to accessibility, so the view kept from before a scroll still
     * holds the old positions, and the rows scrolled to count as off the screen.
     */
    private fun freshView(): UiDevice {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            InstrumentationRegistry.getInstrumentation().uiAutomation.clearCache()
        }
        return device
    }

    /** As [UiDevice.wait], looking at the screen afresh each time ([freshView]). */
    private fun <R> waitFresh(condition: SearchCondition<R>, timeoutMs: Long): R {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (true) {
            val result = condition.apply(freshView())
            if ((result != null && result != false) || System.currentTimeMillis() >= deadline) return result
            SystemClock.sleep(POLL_MS)
        }
    }

    /** Waits until the text (or a control labelled with it) has gone. */
    fun waitUntilGone(text: String) {
        val gone = waitFresh(Until.gone(By.pkg(packageName).text(text)), TIMEOUT_MS) &&
            waitFresh(Until.gone(By.pkg(packageName).desc(text)), TIMEOUT_MS)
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
        waitFresh(Until.findObject(By.pkg(packageName).textContains(part)), timeoutMs)
            ?: throw AssertionError("no text holding \"$part\" showed; the screen shows: ${screenText()}")

    /** Whether the text (or a control labelled with it) shows now. */
    fun shows(text: String): Boolean = find(text) != null

    /** Taps the control labelled with the text, once it shows. */
    fun tap(label: String) {
        clickFound { waitFor(label) }
    }

    /** Taps the button labelled with the text, once it shows, where a heading has it too. */
    fun tapButton(label: String) {
        clickFound { waitFor(label).let { shown -> findButton(label) ?: shown } }
    }

    /**
     * Clicks what [find] finds, finding it again if the page redraws it first, as a dialog's
     * button can while the dialog opens.
     */
    private fun clickFound(find: () -> UiObject2) {
        repeat(CLICK_TRIES - 1) {
            try {
                return find().click()
            } catch (_: StaleObjectException) {
                device.waitForIdle()
            }
        }
        find().click()
    }

    /**
     * Taps the control whose text starts with [label] and a space, once it shows, scrolling it
     * clear of the bottom bar: a choice that holds its hint, such as "Looking at stock Opens on
     * Inventory", or a row that holds its state, such as "This phone Paired", or a product's
     * row on Inventory.
     */
    fun tapStartingWith(label: String) {
        val starting = By.pkg(packageName).text(Pattern.compile("^${Pattern.quote(label)}( .*)?$", Pattern.DOTALL))
        // Not a text field that holds the label, such as a search box.
        scrollUntil("text starting \"$label\"") {
            freshView().findObjects(starting).firstOrNull { it.className != EditText::class.java.name }
        }.click()
    }

    private fun findButton(label: String): UiObject2? =
        freshView().findObject(By.pkg(packageName).clazz(Button::class.java).text(label))

    /**
     * Fills the screen's text fields, top to bottom, with the values given, in order. It sets
     * each field's text as an accessibility service does, so no keyboard covers the screen.
     */
    fun fill(vararg values: String) {
        waitFresh(Until.hasObject(textFields()), TIMEOUT_MS)
        val fields = freshView().findObjects(textFields()).sortedBy { it.visibleBounds.top }
        check(fields.size >= values.size) {
            "expected ${values.size} text fields, found ${fields.size}; the screen shows: ${screenText()}"
        }
        fields.zip(values).forEach { (field, value) -> field.text = value }
    }

    private fun textFields() = By.pkg(packageName).clazz(EditText::class.java)

    private fun find(text: String): UiObject2? =
        freshView().findObject(By.pkg(packageName).text(text)) ?: device.findObject(By.pkg(packageName).desc(text))

    private fun screenText(): String =
        freshView().findObjects(By.pkg(packageName).textStartsWith(""))
            .mapNotNull { it.text?.takeIf(String::isNotBlank) }
            .joinToString(" | ")

    companion object {
        const val RELEASE_PACKAGE = "io.github.sirmeili.rollcall"
        const val STACK_URL = "http://10.0.2.2:18000"
        /** The app's name, as the recent apps label its card: "RollCall", or "RollCall (dev)". */
        private val APP_NAME = Pattern.compile("^RollCall( \\(dev\\))?$")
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
        /**
         * The class a WebView gives a dialog, such as a sheet, in its accessibility tree: a
         * modal one is an AlertDialog on Android 17, a Dialog on Android 16.
         */
        private val DIALOG_CLASS = Pattern.compile("android\\.app\\.(Alert)?Dialog")
        private val ANIMATION_SCALES =
            listOf("window_animation_scale", "transition_animation_scale", "animator_duration_scale")
        private val NIGHT_MODE = Regex("Night mode: (\\w+)")

        /** Where the swipe-back gesture starts: at the screen's left edge. */
        private const val EDGE_PX = 2
        private const val SWIPE_STEPS = 20
        /** How long the swipe-back gesture takes: a faster one goes nowhere on a small screen. */
        private const val BACK_SWIPE_MS = 300
        private const val MAX_SCROLLS = 20
        private const val FILL_TRIES = 3
        /** How long the keyboard takes to go away. */
        private const val KEYBOARD_MS = 2_000L
        /** How much of the page [scrollDown] scrolls, and how fast, in pixels a second: no fling. */
        private const val SCROLL_PART = 0.8f
        private const val SCROLL_SPEED = 1_000
        private const val CLICK_TRIES = 3

        /** Long enough for a cold start of the app and its web view on the emulator. */
        const val TIMEOUT_MS = 30_000L
        /** How long a page is watched for something that mustn't happen. */
        const val SETTLE_MS = 3_000L
        private const val POLL_MS = 250L
        /** How long [scrollUntil] looks before it scrolls. */
        private const val LOOK_MS = 3_000L
    }
}

/** The two ways to press the phone's Back: the swipe-back gesture and the Back key. */
enum class Back {
    GESTURE,
    KEY,
}

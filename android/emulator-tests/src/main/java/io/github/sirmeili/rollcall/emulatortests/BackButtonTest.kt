package io.github.sirmeili.rollcall.emulatortests

import androidx.test.uiautomator.By
import androidx.test.uiautomator.Until
import io.github.sirmeili.rollcall.emulatortests.RollCallApp.Companion.ACTIVITY
import io.github.sirmeili.rollcall.emulatortests.RollCallApp.Companion.INVENTORY
import io.github.sirmeili.rollcall.emulatortests.RollCallApp.Companion.OPEN_THE_FULL_APP
import org.junit.After
import org.junit.AfterClass
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Ignore
import org.junit.BeforeClass
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/**
 * The checklist's Back button steps (docs/checklist.md) that need no tag, each named for its
 * step id, and each run twice: with the swipe-back gesture and with the Back key. The scan card
 * (37, 38) and Delivery (72) need a tag, so they stay manual steps.
 *
 * The phone is set up by signing in as an Admin who may submit print requests, and its data
 * (spools, a print request submitted by a Requester) is put in through the server.
 */
@RunWith(Parameterized::class)
class BackButtonTest(private val way: Back) {
    private val app = RollCallApp()
    private val server = StackServer(app.serverUrl)
    private var animations: List<String> = emptyList()

    @Before
    fun freshInstall() {
        server.ensureUser(ADMIN, "admin", requester = true)
        server.ensureUser(REQUESTER, "viewer", requester = true)
        server.saveKeyDerivationConstant()
        server.cancelOpenRequests()
        app.launchFresh()
    }

    /** Puts back the animations step 33 turned on. */
    @After
    fun restoreAnimations() {
        app.restoreAnimations(animations)
    }

    @Test
    fun step31_backReturnsToTheSpoolThenToInventory() {
        val spool = server.addSpool("Back a page", opened = true)
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)
        app.fill(spool.productName) // Inventory's search
        app.tapStartingWith(spool.productName) // its row, which opens its detail
        app.tap(NOT_SEEN_BY_THE_AMS) // the open spool's bar
        app.waitForContaining("Spool #${spool.id} ")
        app.tap("Menu")
        app.tap("Activity")
        app.waitForContaining(ACTIVITY)

        app.pressBack(way)
        app.waitForContaining("Spool #${spool.id} ")
        app.pressBack(way)

        app.waitForContaining(INVENTORY)
        assertTrue("the app left the front", app.inFront())
    }

    @Test
    fun step32_backOnTheOpeningScreenSendsTheAppToTheBackgroundKeepingScan() {
        app.setUpBySigningIn(ADMIN, RollCallApp.SCANNING)
        app.waitFor(OPEN_THE_FULL_APP)
        app.reopen() // so Scan has nothing before it
        app.waitFor(OPEN_THE_FULL_APP)

        app.pressBack(way)
        app.waitForBackground()
        app.openFromRecents()

        app.waitFor(OPEN_THE_FULL_APP)
    }

    @Test
    fun step33_backOnTheStartScreenDoesNothing() {
        animations = app.turnOnAnimations()
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)

        app.reopen()
        app.waitFor(START_SCREEN)
        app.pressBack(way)

        assertTrue("Back closed the app on the start screen", app.stillInFront())
        app.waitForContaining(INVENTORY)
        assertTrue("the app left the front", app.inFront())
    }

    @Test
    fun step34_backClosesTheMenuFirst() {
        server.addSpool("Menu sheet")
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)

        app.tap("Menu")
        app.waitForDialog(MENU_SHEET)
        app.pressBack(way)

        app.waitUntilDialogGone(MENU_SHEET)
        app.waitForContaining(INVENTORY)
        assertTrue("the app left the front", app.inFront())
    }

    @Test
    fun step35_backClosesTheSpoolsFilterSheetLeavingTheFilters() {
        server.addSpool("Spools filter")
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)
        app.tap("Menu")
        app.tap("Spools")
        app.waitForContaining(SPOOLS_COUNT)

        app.tap("Filter")
        app.tapButton("Empty")
        assertTrue("the filter sheet closed before Back", app.showsDialog(FILTER_SHEET))
        app.pressBack(way)

        app.waitUntilDialogGone(FILTER_SHEET)
        app.waitForContaining(SPOOLS_COUNT)
        assertFilterOff()
    }

    @Test
    fun step35_backClosesTheCatalogFilterSheetLeavingTheFilters() {
        server.ensureCatalog()
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)
        app.tap("Menu")
        app.tap("Catalog")
        app.waitForContaining(CATALOG)

        app.tap("Filter")
        // Only the sheet offers this on a phone; the page's own chips include Owned.
        app.tap("Show discontinued")
        assertTrue("the filter sheet closed before Back", app.showsDialog(FILTER_SHEET))
        app.pressBack(way)

        app.waitUntilDialogGone(FILTER_SHEET)
        app.waitForContaining(CATALOG)
        assertFilterOff()
    }

    @Test
    @Ignore("Checked on the phone for now: the Release workflow's WebView hides it from UiAutomator (#483)")
    fun step36_backClosesTheRejectDialogLeavingTheRequestSubmitted() {
        val request = submittedRequest("Dialog")
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        openRequest(request.title)

        app.scrollTo("Reject", button = true).click() // on a small screen, under the bottom bar
        app.waitFor(REJECT_DIALOG)
        app.pressBack(way)

        app.waitUntilGone(REJECT_DIALOG)
        app.waitFor("Reject")
        assertEquals("submitted", server.requestStatus(request.id))
        app.pressBack(way)
        onRequests()
    }

    @Test
    fun step39_backAfterTypedPairingSendsTheAppToTheBackground() {
        app.pairWith(server.registerDevice("step39"))

        app.pressBack(way)

        app.waitForBackground()
    }

    @Test
    fun step39_backAfterSettingUpBySigningInReturnsToPairingWhichLeadsBackToTheApp() {
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)

        // Back goes back a step, to Pairing, where the phone was set up (#481).
        app.pressBack(way)
        app.waitForContaining(PAIRED_WITH)
        assertTrue("the app went to the background", app.inFront())

        // Pairing still leads back to the app: Scan, and from there the full app.
        app.tap("Scan")
        app.tap(OPEN_THE_FULL_APP)
        app.waitForContaining(INVENTORY)
    }

    @Test
    @Ignore("Checked on the phone for now: the Release workflow's WebView hides it from UiAutomator (#483)")
    fun step40_backAfterSavingARequestOrASpoolSkipsTheForm() {
        val spool = server.addSpool("Saved form")
        val title = "Saved form ${System.currentTimeMillis()}"
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)

        // A new print request.
        app.tap("Menu")
        app.tap("Requests")
        app.tap("New request")
        app.fillField("Title", title)
        app.fillField("Link", "https://example.com/models/saved-form")
        app.fillField("Add filament", spool.productName)
        app.scrollTo("Add ${spool.productName}").click()
        app.scrollTo("Submit request", button = true).click()
        app.waitForContaining(REQUESTED_BY)
        app.pressBack(way)
        onRequests()

        // The same request, edited.
        val edited = "$title, edited"
        app.scrollTo(title).click()
        app.waitForContaining(REQUESTED_BY)
        app.tap("Edit")
        app.fillField("Title", edited)
        app.scrollTo("Save changes", button = true).click()
        app.waitForContaining(REQUESTED_BY)
        app.pressBack(way)
        assertTrue("Back went to the form", app.staysAway("Edit request"))
        app.waitForContaining(REQUESTED_BY)
        app.waitFor(edited)
        app.pressBack(way)
        onRequests()

        // A new spool.
        app.tap("Menu")
        app.tap("Spools")
        app.tap("Add spool")
        app.scrollTo("A new product").click()
        app.fillField("Name", "Saved form spool ${System.currentTimeMillis()}")
        app.fillField("Filament type", "PLA")
        app.scrollTo("Add spool", button = true).click()
        app.waitForContaining("Spool #")
        app.pressBack(way)
        app.waitForContaining(SPOOLS_COUNT)
        assertFalse("Back went to the form", app.shows("Add a spool by hand"))
    }

    @Test
    @Ignore("Checked on the phone for now: the Release workflow's WebView hides it from UiAutomator (#483)")
    fun step41_backOnAChangedFormAsksFirst() {
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(INVENTORY)
        app.tap("Menu")
        app.tap("Requests")
        app.tap("New request")
        app.fillField("Title", "Unsaved")

        // Back on the warning stays, as Stay does.
        app.pressBack(way)
        app.waitFor(LEAVE_WITHOUT_SAVING)
        app.pressBack(way)
        app.waitUntilGone(LEAVE_WITHOUT_SAVING)
        assertTrue("the form lost the title", app.fieldHolds("Unsaved"))
        app.pressBack(way)
        app.tapButton("Stay")
        app.waitUntilGone(LEAVE_WITHOUT_SAVING)
        assertTrue("the form lost the title", app.fieldHolds("Unsaved"))

        app.pressBack(way)
        app.tapButton("Leave")
        onRequests()
        assertFalse("the form still shows", app.fieldHolds("Unsaved"))
    }

    @Test
    @Ignore("Checked on the phone for now: the Release workflow's WebView hides it from UiAutomator (#483)")
    fun step41_backOnTheRejectDialogWithAReasonAsksFirst() {
        val request = submittedRequest("Leave warning")
        app.setUpBySigningIn(ADMIN, RollCallApp.LOOKING_AT_STOCK)
        openRequest(request.title)
        app.scrollTo("Reject", button = true).click() // on a small screen, under the bottom bar
        app.fillField("Reason", "Out of PLA")

        app.pressBack(way)
        app.tapButton("Stay")
        app.waitUntilGone(LEAVE_WITHOUT_SAVING)
        assertTrue("the dialog closed", app.shows(REJECT_DIALOG))
        assertTrue("the dialog lost the reason", app.fieldHolds("Out of PLA"))

        app.pressBack(way)
        app.tapButton("Leave")
        app.waitUntilGone(REJECT_DIALOG)
        app.waitForContaining(REQUESTED_BY)
        assertEquals("submitted", server.requestStatus(request.id))
    }

    private data class Request(val id: Int, val title: String)

    /** A print request a Requester submitted, with a spool of its filament in stock. */
    private fun submittedRequest(name: String): Request {
        val title = "$name ${System.currentTimeMillis()}"
        return Request(server.submitRequest(REQUESTER, title, server.addSpool(name)), title)
    }

    /** Opens the print request's page from Requests. */
    private fun openRequest(title: String) {
        app.waitForContaining(INVENTORY)
        app.tap("Menu")
        app.tap("Requests")
        app.scrollTo(title).click()
        app.waitForContaining(REQUESTED_BY)
    }

    /** Waits for the Requests list, past any request's page. */
    private fun onRequests() {
        app.waitFor("Requests")
        assertTrue(
            "a request's page still shows",
            app.device.wait(Until.gone(By.pkg(app.packageName).textContains(REQUESTED_BY)), RollCallApp.TIMEOUT_MS),
        )
    }

    /** The page's Filter button says no filter is on. */
    private fun assertFilterOff() {
        app.waitFor("Filter")
        assertFalse("the filters changed", app.device.hasObject(By.pkg(app.packageName).descStartsWith("Filter, ")))
    }

    companion object {
        @JvmStatic
        @Parameterized.Parameters(name = "{0}")
        fun ways(): List<Back> = Back.entries

        /** The emulator's navigation mode before the class turned on gesture navigation. */
        private var navigation: String? = null

        /** Turns on gesture navigation, so the swipe-back gesture works, for the whole class. */
        @JvmStatic
        @BeforeClass
        fun gestureNavigation() {
            val app = RollCallApp()
            navigation = app.navigation()
            app.useNavigation(RollCallApp.GESTURE_NAVIGATION)
        }

        /** Puts back the emulator's navigation mode, for the test classes that run after. */
        @JvmStatic
        @AfterClass
        fun restoreNavigation() {
            RollCallApp().useNavigation(navigation)
        }

        const val ADMIN = "emu-back-admin"
        const val REQUESTER = "emu-requester"
        const val CATALOG = "Every Bambu Lab color"
        /**
         * The Spools page's count, at its top, such as "3 spools · 2 sealed · 1 open · 0 empty".
         * Its paging line, at the bottom, is off the screen once there are a few spools.
         */
        const val SPOOLS_COUNT = " sealed · "
        /** A print request's page, not the Requests list. */
        const val REQUESTED_BY = "Requested by "
        const val NOT_SEEN_BY_THE_AMS = "Not seen by the AMS"
        const val START_SCREEN = "Roll Call: every spool, accounted for"
        /** Pairing, once the phone is set up. */
        const val PAIRED_WITH = "Paired with "
        /** The menu sheet, and the filter sheets, as their dialogs are named. */
        const val MENU_SHEET = "Menu"
        const val FILTER_SHEET = "Filter"
        const val REJECT_DIALOG = "Reject this request?"
        const val LEAVE_WITHOUT_SAVING = "Leave without saving?"
    }
}

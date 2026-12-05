package io.github.sirmeili.rollcall.emulatortests

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Until
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The checklist's Full web app and unpairing steps (docs/checklist.md) that need no tag, and
 * unlinking a phone set up by signing in (30), each named for its step id. Revoking a token
 * (19) shows only on the next scan, which needs a tag.
 */
@RunWith(AndroidJUnit4::class)
class FullAppAndUnpairingTest {
    private val app = RollCallApp()
    private val server = StackServer(app.serverUrl)

    @Before
    fun freshInstall() {
        server.ensureUser(ADMIN, "admin")
        server.ensureUser(EDITOR, "editor")
        app.launchFresh()
    }

    @Test
    fun step18_theFullAppSignsInItsPagesWorkAndScanReturnsToScan() {
        app.pairWith(server.registerDevice("step18"))

        app.tap(OPEN_THE_FULL_APP)
        signIn(ADMIN)
        app.waitFor("Inventory")
        loaded()
        app.tap("Menu")
        app.tap("Activity")
        app.waitForContaining("Every event from scanners")
        loaded()
        app.tap("Menu")
        app.tap("Inventory")
        app.tap("Scan")

        app.waitFor(RollCallApp.PHONE_PAIRING)
    }

    @Test
    fun step20_unlinkRevokesTheTokenAndReturnsToPairing() {
        val device = server.registerDevice("step20")
        app.pairWith(device)

        app.tap(RollCallApp.PHONE_PAIRING)
        unlink()

        app.waitFor("This phone is unlinked, and its token was revoked on the server.")
        app.waitFor("Set up this phone")
        assertTrue("Devices doesn't list the phone as revoked", server.isRevoked(device.id))
    }

    @Test
    fun step21_unlinkWithTheServerStoppedKeepsThePhoneListed() {
        val device = server.registerDevice("step21")
        app.pairWith(device)

        server.stop()
        try {
            app.tap(OPEN_THE_FULL_APP)
            app.waitFor("Cannot reach the server.")
            app.tap("Phone pairing")
            unlink()
            app.waitForContaining("This phone is unlinked, but the server could not be reached")
        } finally {
            server.start()
        }

        assertFalse("Devices lists the phone as revoked", server.isRevoked(device.id))
    }

    @Test
    fun step30_unlinkingAPhoneSetUpBySigningInSignsItOutBackAtTheAddressStep() {
        app.fill(app.serverUrl)
        app.tap("Continue")
        signIn(EDITOR)
        app.tap("Scanning")
        app.tap(RollCallApp.PHONE_PAIRING)

        unlink()

        app.waitForContaining("its token was revoked on the server")
        app.waitFor("Server address")
        // Signed out: choosing the server again asks to sign in, instead of setting up again.
        app.fill(app.serverUrl)
        app.tap("Continue")
        app.waitFor("Sign in")
        assertFalse("the phone set itself up again, still signed in", showsWithin("This phone is set up"))
    }

    private fun signIn(username: String) {
        app.waitFor("Sign in")
        app.fill(username, StackServer.PASSWORD)
        app.tapButton("Sign in")
    }

    /** Unlink this phone, on Pairing, and confirm it. */
    private fun unlink() {
        app.tap("Unlink this phone")
        app.waitForContaining("Unlinking signs this phone out")
        app.tapButton("Unlink this phone")
    }

    /** Waits until the page has loaded its data, and checks it reached the server. */
    private fun loaded() {
        app.device.wait(Until.gone(By.pkg(app.packageName).text("Loading…")), RollCallApp.TIMEOUT_MS)
        assertFalse("the page couldn't reach the server", app.shows("Cannot reach the server."))
    }

    private fun showsWithin(part: String): Boolean =
        app.device.wait(Until.hasObject(By.pkg(app.packageName).textContains(part)), SETTLE_MS) == true

    private companion object {
        const val ADMIN = "emu-admin"
        const val EDITOR = "emu-editor"
        const val OPEN_THE_FULL_APP = "Open the full app"
        const val SETTLE_MS = 5_000L
    }
}

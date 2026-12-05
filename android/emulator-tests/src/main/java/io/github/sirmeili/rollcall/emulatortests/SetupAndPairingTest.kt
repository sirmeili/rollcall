package io.github.sirmeili.rollcall.emulatortests

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** The checklist's Setup and pairing steps (docs/checklist.md), each named for its step id. */
@RunWith(AndroidJUnit4::class)
class SetupAndPairingTest {
    private val app = RollCallApp()

    @Before
    fun freshInstall() {
        app.launchFresh()
    }

    @Test
    fun step01_firstLaunchOpensSetUpThisPhone() {
        app.waitFor("Set up this phone")
        app.waitFor("Server address")
        app.waitFor("Pair with a code instead")
    }

    @Test
    fun step04_typedPairingRefusesAnAddressOffTheLan() {
        app.tap("Pair with a code instead")
        app.tap("Type the details instead")
        app.fill("http://example.com", "kitchen-phone", "rcd_0123456789abcdef0123456789abcdef")
        app.tap("Pair")

        app.waitFor(OFF_LAN)
    }

    @Test
    fun step04_theServerAddressStepRefusesAnAddressOffTheLanButNotTheStack() {
        app.waitFor("Server address")
        app.fill("http://example.com")
        app.tap("Continue")
        app.waitFor(OFF_LAN)

        // The stack's address (the host, 10.0.2.2) is on the LAN, so the same step accepts it.
        app.fill(app.serverUrl)
        app.tap("Continue")
        app.waitFor("Sign in")
        assertFalse("the stack's address was refused", app.shows(OFF_LAN))
    }

    @Test
    fun step67_theAppOptsOutOfBackup() {
        val flags = app.adb("dumpsys package ${app.packageName}")
            .lines()
            .filter { it.trim().startsWith("pkgFlags=") }

        assertTrue("dumpsys package shows no pkgFlags for ${app.packageName}", flags.isNotEmpty())
        flags.forEach { assertFalse("the app allows backup: $it", it.contains("ALLOW_BACKUP")) }
    }

    private companion object {
        const val OFF_LAN = "Plain http:// works only for addresses on your home network. Use https://."
    }
}

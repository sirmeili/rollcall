package io.github.sirmeili.rollcall.emulatortests

import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The checklist's Setting up by signing in steps (docs/checklist.md) that need no tag and no
 * network away from home, each named for its step id. Unlinking such a phone (30) is in
 * FullAppAndUnpairingTest.
 */
@RunWith(AndroidJUnit4::class)
class SettingUpBySigningInTest {
    private val app = RollCallApp()
    private val server = StackServer(app.serverUrl)

    @Before
    fun freshInstall() {
        server.ensureUser(EDITOR, "editor")
        server.saveKeyDerivationConstant()
        app.launchFresh()
    }

    @Test
    fun step26_lookingAtStockOpensOnInventoryAndScanningOnScan() {
        app.setUpBySigningIn(EDITOR, RollCallApp.LOOKING_AT_STOCK)
        app.waitForContaining(RollCallApp.INVENTORY)
        app.reopen()
        app.waitForContaining(RollCallApp.INVENTORY)

        // Pairing, from Account (the signed-in user in the bottom bar).
        app.tap(EDITOR)
        app.tapStartingWith("This phone")
        app.tapStartingWith(RollCallApp.SCANNING)
        // The choice is saved in the background, quickly: give it time before closing the app.
        SystemClock.sleep(SAVE_MS)
        app.reopen()

        app.waitFor(RollCallApp.OPEN_THE_FULL_APP)
    }

    private companion object {
        const val EDITOR = "emu-editor"
        const val SAVE_MS = 1_000L
    }
}

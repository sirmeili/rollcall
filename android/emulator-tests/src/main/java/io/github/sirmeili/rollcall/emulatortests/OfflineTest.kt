package io.github.sirmeili.rollcall.emulatortests

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The checklist's Offline steps (docs/checklist.md) that need no tag, each named for its step
 * id. A queued scan needs a tag, so 17's queued-scan part stays a manual step, 71.
 */
@RunWith(AndroidJUnit4::class)
class OfflineTest {
    private val app = RollCallApp()
    private val server = StackServer(app.serverUrl)

    @Before
    fun pairedPhone() {
        app.launchFresh()
        app.pairWith(server.registerDevice("step17"))
    }

    @Test
    fun step17_reopeningTheAppKeepsItPairedAndOnScan() {
        app.reopen()

        app.waitFor("Scan")
        app.tap(RollCallApp.PHONE_PAIRING)
        app.waitFor("Unlink this phone")
    }
}

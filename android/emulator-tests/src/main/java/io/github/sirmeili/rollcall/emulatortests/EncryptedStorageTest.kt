package io.github.sirmeili.rollcall.emulatortests

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The checklist's encrypted storage step (docs/checklist.md, Setup and pairing). `run-as` reads
 * an app's files only when it is debuggable, so this class runs on the debug APK built from the
 * candidate's commit, on its own: the Release workflow runs it with `-e class`, and leaves it out
 * of the release APKs' run with `-e notClass`.
 */
@RunWith(AndroidJUnit4::class)
class EncryptedStorageTest {
    private val app = RollCallApp()
    private val stack = StackServer(app.serverUrl)

    @After
    fun turnTheAccessTokenOff() {
        stack.clearAccessToken()
    }

    @Test
    fun step66_theSecureStoreHoldsOnlyHexValues() {
        assertTrue(
            "step 66 needs the debug build, which run-as can read: ${app.packageName} isn't debuggable",
            app.adb("dumpsys package ${app.packageName}").contains("DEBUGGABLE"),
        )
        stack.saveScannerSettings(mapOf("cf_access_client_id" to ACCESS_ID, "cf_access_client_secret" to ACCESS_SECRET))
        val device = stack.registerDevice("step66")
        app.launchFresh()
        app.pairWith(device)

        val store = secureStore()
        SAVED.forEach { assertTrue("the secure store holds no $it: $store", store.contains("name=\"$it\"")) }
        val values = VALUE.findAll(store).map { it.groupValues[1] }.toList()
        assertTrue("the secure store holds no values: $store", values.isNotEmpty())
        values.forEach { assertTrue("a value in the secure store isn't hex: $it", HEX.matches(it)) }
        for (secret in listOf("rcd_", "ftd_", device.token, StackServer.KDF_SALT, ACCESS_SECRET)) {
            assertFalse("the secure store shows $secret", store.contains(secret, ignoreCase = true))
        }
    }

    /** The secure store's file, once pairing has saved the token, the constant and the Access token. */
    private fun secureStore(): String {
        val deadline = System.currentTimeMillis() + RollCallApp.TIMEOUT_MS
        var store: String
        do {
            store = app.adb("run-as ${app.packageName} cat shared_prefs/secure-store.xml")
            if (SAVED.all { store.contains("name=\"$it\"") }) return store
            Thread.sleep(POLL_MS)
        } while (System.currentTimeMillis() < deadline)
        return store
    }

    private companion object {
        const val ACCESS_ID = "emulatorstep66id.access"
        const val ACCESS_SECRET = "Emulator66AccessClientSecret0123456789ab"

        /** The pairing with its token, the key-derivation constant and the Access token, by name. */
        val SAVED = listOf("pairing", "kdf_salt", "cf_access")
        const val POLL_MS = 250L
        val VALUE = Regex("<string name=\"[^\"]*\">([^<]*)</string>")
        val HEX = Regex("^[0-9A-Fa-f]+$")
    }
}

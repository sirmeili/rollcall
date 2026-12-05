package io.github.sirmeili.rollcall.emulatortests

import androidx.test.platform.app.InstrumentationRegistry
import java.net.HttpURLConnection
import java.net.URL
import org.json.JSONArray
import org.json.JSONObject

/**
 * The end-to-end stack's server, set up through its API as an Admin would on the PC, with the
 * stack's `ADMIN_TOKEN` (deploy/test/compose.yaml). The test APK reaches it as the app does.
 *
 * Instrumentation argument `adminToken`: the server's admin token, the stack's unless given.
 */
class Stack(private val serverUrl: String) {
    private val adminToken: String =
        InstrumentationRegistry.getArguments().getString("adminToken") ?: STACK_ADMIN_TOKEN

    /** Saves the Scanners settings given, such as the tag key constant pairing needs. */
    fun saveScannerSettings(values: Map<String, String>) {
        request("PUT", "/api/v1/settings/scanners", JSONObject().put("values", JSONObject(values)))
    }

    /** Turns the Cloudflare Access service token off, removing its secret. */
    fun clearAccessToken() {
        val body = JSONObject()
            .put("values", JSONObject().put("cf_access_client_id", ""))
            .put("clear", JSONArray().put("cf_access_client_secret"))
        request("PUT", "/api/v1/settings/scanners", body)
    }

    /** Registers a device on Devices, and returns its token, which is shown only once. */
    fun registerDevice(id: String, name: String): String {
        val created = request("POST", "/api/v1/devices", JSONObject().put("id", id).put("name", name))
        return JSONObject(created).getString("token")
    }

    /**
     * Registers a device and saves the tag key constant pairing fetches, so the app can pair with
     * it by typing the details (`RollCallApp.pairByTyping`).
     */
    fun deviceToPair(prefix: String): Device {
        saveScannerSettings(mapOf("bambu_kdf_salt" to KDF_SALT))
        val id = "$prefix-${System.currentTimeMillis()}"
        return Device(id, registerDevice(id, id))
    }

    data class Device(val id: String, val token: String)

    private fun request(method: String, path: String, body: JSONObject): String {
        val connection = URL(serverUrl.trimEnd('/') + path).openConnection() as HttpURLConnection
        try {
            connection.requestMethod = method
            connection.connectTimeout = TIMEOUT_MS
            connection.readTimeout = TIMEOUT_MS
            connection.setRequestProperty("Authorization", "Bearer $adminToken")
            connection.setRequestProperty("Content-Type", "application/json")
            connection.setRequestProperty("X-Requested-With", "rollcall")
            connection.doOutput = true
            connection.outputStream.use { it.write(body.toString().toByteArray()) }
            val status = connection.responseCode
            val stream = if (status < 400) connection.inputStream else connection.errorStream
            val text = stream?.bufferedReader()?.use { it.readText() }.orEmpty()
            check(status < 400) { "$method $path answered $status: $text" }
            return text
        } finally {
            connection.disconnect()
        }
    }

    companion object {
        const val STACK_ADMIN_TOKEN = "compose-test-admin-token-0123456789"

        /** A tag key constant for the stack, as upper-case hex, the form the server keeps. */
        const val KDF_SALT = "5EC2E7C0FFEE5A17D00DFEED0BADCAFE"
        private const val TIMEOUT_MS = 15_000
    }
}

package io.github.sirmeili.rollcall.emulatortests

import androidx.test.platform.app.InstrumentationRegistry
import java.net.HttpURLConnection
import java.net.URL
import org.json.JSONArray
import org.json.JSONObject

/**
 * The end-to-end stack's server, as the tests set it up and check it: through its API, with
 * the stack's admin token, and through the host's stack control
 * (android/scripts/stack-control.py), which stops and starts the server's container.
 *
 * Instrumentation arguments (`am instrument -e <name> <value>`):
 * - `adminToken`: the server's `ADMIN_TOKEN`, deploy/test/compose.yaml's unless given;
 * - `stackControl`: the stack control as the emulator reaches it, the host's
 *   `http://10.0.2.2:18001` unless given.
 */
class StackServer(private val url: String) {
    private val arguments = InstrumentationRegistry.getArguments()
    private val adminToken: String = arguments.getString("adminToken") ?: STACK_ADMIN_TOKEN
    private val control: String = arguments.getString("stackControl") ?: STACK_CONTROL

    /**
     * Registers a scanner with a new id starting with [name], as on Devices, and returns it. It
     * saves the stack's tag key constant first, which pairing fetches: the server refuses
     * pairing without one, and only first-start setup or Settings sets it.
     */
    fun registerDevice(name: String): Device {
        saveScannerSettings(mapOf("bambu_kdf_salt" to KDF_SALT))
        val id = "$name-${System.currentTimeMillis()}"
        val body = JSONObject().put("id", id).put("name", "Emulator $name")
        val created = JSONObject(api("POST", "/devices", body))
        return Device(id, created.getString("token"))
    }

    /** Saves the Scanners settings given, as on the Settings page. */
    fun saveScannerSettings(values: Map<String, String>) {
        api("PUT", "/settings/scanners", JSONObject().put("values", JSONObject(values)))
    }

    /** Turns the Cloudflare Access service token off, removing its secret. */
    fun clearAccessToken() {
        val body = JSONObject()
            .put("values", JSONObject().put("cf_access_client_id", ""))
            .put("clear", JSONArray().put("cf_access_client_secret"))
        api("PUT", "/settings/scanners", body)
    }

    /** Whether Devices lists the device as revoked. */
    fun isRevoked(deviceId: String): Boolean {
        val devices = JSONArray(api("GET", "/devices"))
        for (i in 0 until devices.length()) {
            val device = devices.getJSONObject(i)
            if (device.getString("id") == deviceId) return device.getBoolean("revoked")
        }
        throw AssertionError("Devices does not list $deviceId")
    }

    /** Adds the account, unless it is there already. An Admin also closes first-start setup. */
    fun ensureUser(username: String, role: String) {
        val body = JSONObject().put("username", username).put("password", PASSWORD).put("role", role)
        api("POST", "/users", body, allowConflict = true)
    }

    /** Stops the server's container; [start] starts it again. */
    fun stop() {
        send("POST", "$control/server/stop", null, null)
    }

    /** Starts the server's container, and returns once it answers. */
    fun start() {
        send("POST", "$control/server/start", null, null)
    }

    private fun api(method: String, path: String, body: JSONObject? = null, allowConflict: Boolean = false): String =
        send(method, "${url.trimEnd('/')}/api/v1$path", body, adminToken, allowConflict)

    private fun send(
        method: String,
        address: String,
        body: JSONObject?,
        token: String?,
        allowConflict: Boolean = false,
    ): String {
        val connection = URL(address).openConnection() as HttpURLConnection
        try {
            connection.requestMethod = method
            connection.connectTimeout = TIMEOUT_MS
            // Starting the server waits until it answers.
            connection.readTimeout = 3 * TIMEOUT_MS
            token?.let { connection.setRequestProperty("Authorization", "Bearer $it") }
            if (body != null) {
                connection.doOutput = true
                connection.setRequestProperty("Content-Type", "application/json")
                connection.outputStream.use { it.write(body.toString().toByteArray()) }
            }
            val status = connection.responseCode
            val stream = if (status < 400) connection.inputStream else connection.errorStream
            val text = stream?.bufferedReader()?.use { it.readText() }.orEmpty()
            if (status >= 400 && !(allowConflict && status == HttpURLConnection.HTTP_CONFLICT)) {
                throw AssertionError("$method $address: HTTP $status $text")
            }
            return text
        } finally {
            connection.disconnect()
        }
    }

    /** A registered scanner: its id and the token shown once. */
    data class Device(val id: String, val token: String)

    companion object {
        const val STACK_ADMIN_TOKEN = "compose-test-admin-token-0123456789"
        const val STACK_CONTROL = "http://10.0.2.2:18001"
        const val PASSWORD = "correct horse battery"

        /** The stack's tag key constant, as upper-case hex, the form the server keeps. */
        const val KDF_SALT = "5EC2E7C0FFEE5A17D00DFEED0BADCAFE"
        private const val TIMEOUT_MS = 30_000
    }
}

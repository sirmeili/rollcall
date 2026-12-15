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
    private val apiUrl = "${url.trimEnd('/')}/api/v1"

    /**
     * Saves the stack's key-derivation constant, which pairing a phone and setting one up by
     * signing in fetch: the server refuses both without one, and only first-start setup or
     * Settings sets it.
     */
    fun saveKeyDerivationConstant() {
        saveScannerSettings(mapOf("bambu_kdf_salt" to KDF_SALT))
    }

    /**
     * Registers a scanner with a new id starting with [name], as on Devices, and returns it. It
     * saves the key-derivation constant first, which pairing fetches.
     */
    fun registerDevice(name: String): Device {
        saveKeyDerivationConstant()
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

    /**
     * Unlinks every phone [username] set up, as an Admin revoking them on Devices: the server
     * lets a user have only 5 phones set up, and each setup by signing in adds one.
     */
    fun unlinkPhonesOf(username: String) {
        val devices = JSONArray(api("GET", "/devices"))
        for (i in 0 until devices.length()) {
            val device = devices.getJSONObject(i)
            if (device.optString("owner") == username && !device.getBoolean("revoked")) {
                api("POST", "/devices/${device.getString("id")}/revoke")
            }
        }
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

    /**
     * Adds the account, unless it is there already. An Admin also closes first-start setup. A
     * [requester] may submit print requests.
     */
    fun ensureUser(username: String, role: String, requester: Boolean = false) {
        val body =
            JSONObject().put("username", username).put("password", PASSWORD).put("role", role)
                .put("requester", requester)
        api("POST", "/users", body, allowConflict = true)
    }

    /**
     * Adds a spool by hand, of a new product named [name] and the time, as on Add spool, and
     * returns it. An [opened] spool is then recorded opened, so Inventory lists it as open.
     */
    fun addSpool(name: String, opened: Boolean = false): Spool {
        val productName = "$name ${System.currentTimeMillis()}"
        val product =
            JSONObject().put("display_name", productName).put("filament_type", "PLA")
                .put("color_rgba", "2266AAFF")
        val productId = JSONObject(api("POST", "/products", product)).getInt("id")
        val spool = JSONObject(api("POST", "/spools", JSONObject().put("product_id", productId)))
        val spoolId = spool.getInt("id")
        if (opened) api("POST", "/spools/$spoolId/events", JSONObject().put("action", "opened"))
        return Spool(spoolId, productId, productName)
    }

    /**
     * Signs in as [requester], who must be able to submit print requests, and submits a print
     * request titled [title] for [spool]'s product, with a link to its model. Returns its id.
     */
    fun submitRequest(requester: String, title: String, spool: Spool): Int {
        val login = JSONObject().put("username", requester).put("password", PASSWORD)
        val session = send("POST", "$apiUrl/auth/login", login).cookie
            ?: throw AssertionError("signing in as $requester set no session cookie")
        val body =
            JSONObject().put("title", title).put("link", "https://example.com/models/release-check")
                .put("choices", JSONArray().put(JSONObject().put("product_id", spool.productId)))
        return JSONObject(send("POST", "$apiUrl/requests", body, cookie = session).text).getInt("id")
    }

    /**
     * Cancels every open print request, as an Admin can: earlier tests' requests would
     * otherwise pile up on Requests, which the tests scroll through to find theirs.
     */
    fun cancelOpenRequests() {
        val open = JSONArray(api("GET", "/requests"))
        for (i in 0 until open.length()) {
            val request = open.getJSONObject(i)
            val move = JSONObject().put("from_status", request.getString("status")).put("to_status", "cancelled")
                .put("note", "Emulator tests: tidying up")
            api("POST", "/requests/${request.getInt("id")}/moves", move)
        }
    }

    /** The print request's status, such as `submitted`. */
    fun requestStatus(id: Int): String = JSONObject(api("GET", "/requests/$id")).getString("status")

    /**
     * Syncs the catalog once, unless it has synced already. The stack never syncs it on its own
     * (`CATALOG_SYNC: "off"`), and until it does the Catalog page has no colors to filter. It
     * downloads the catalog's sources from the internet.
     */
    fun ensureCatalog() {
        if (catalogSynced()) return
        api("POST", "/catalog/sync")
        check(catalogSynced()) { "the catalog didn't sync: ${api("GET", "/catalog/sync")}" }
    }

    private fun catalogSynced(): Boolean = JSONObject(api("GET", "/catalog")).getBoolean("synced")

    /** Stops the server's container; [start] starts it again. */
    fun stop() {
        send("POST", "$control/server/stop", null)
    }

    /** Starts the server's container, and returns once it answers. */
    fun start() {
        send("POST", "$control/server/start", null)
    }

    private fun api(method: String, path: String, body: JSONObject? = null, allowConflict: Boolean = false): String =
        send(method, "$apiUrl$path", body, adminToken, allowConflict = allowConflict).text

    /**
     * Sends the request with the admin [token], or as the user signed in with the session
     * [cookie], with the web app's `X-Requested-With`, and returns the answer and the session
     * cookie it sets, if any.
     */
    private fun send(
        method: String,
        address: String,
        body: JSONObject?,
        token: String? = null,
        cookie: String? = null,
        allowConflict: Boolean = false,
    ): Answer {
        val connection = URL(address).openConnection() as HttpURLConnection
        try {
            connection.requestMethod = method
            connection.connectTimeout = TIMEOUT_MS
            // Starting the server waits until it answers.
            connection.readTimeout = 3 * TIMEOUT_MS
            token?.let { connection.setRequestProperty("Authorization", "Bearer $it") }
            cookie?.let { connection.setRequestProperty("Cookie", it) }
            connection.setRequestProperty("X-Requested-With", "rollcall")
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
            val session = connection.headerFields
                .filterKeys { it.equals("Set-Cookie", ignoreCase = true) }.values.flatten()
                .firstOrNull { it.startsWith("$SESSION_COOKIE=") }
            return Answer(text, session?.substringBefore(';'))
        } finally {
            connection.disconnect()
        }
    }

    /** A registered scanner: its id and the token shown once. */
    data class Device(val id: String, val token: String)

    /** A spool added by hand: its id, and its product's id and name. */
    data class Spool(val id: Int, val productId: Int, val productName: String)

    private data class Answer(val text: String, val cookie: String?)

    companion object {
        const val STACK_ADMIN_TOKEN = "compose-test-admin-token-0123456789"
        const val STACK_CONTROL = "http://10.0.2.2:18001"
        const val PASSWORD = "correct horse battery"

        /** The stack's key-derivation constant, as upper-case hex, the form the server keeps. */
        const val KDF_SALT = "5EC2E7C0FFEE5A17D00DFEED0BADCAFE"
        private const val SESSION_COOKIE = "rc_session"
        private const val TIMEOUT_MS = 30_000
    }
}

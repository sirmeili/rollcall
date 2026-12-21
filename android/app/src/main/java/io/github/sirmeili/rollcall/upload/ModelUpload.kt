package io.github.sirmeili.rollcall.upload

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** The server's answer to an upload: its status and its body, as text. */
data class UploadResult(val status: Int, val body: String)

/** The upload was cancelled ([ModelUpload.cancel]) before the server answered. */
class UploadCancelled : IOException("cancelled")

/**
 * One model upload from the phone app (#493, ADR-0032): [length] bytes from [source], streamed
 * to [url] as the request body, so a model of up to 95 MB is never held in memory. Capacitor's
 * native HTTP passes a body across the bridge whole, which runs out of memory for a large
 * model.
 *
 * [onProgress] gets each new percentage sent, from 0 to 100. Connecting, waiting for the
 * answer, and each write each fail after [timeoutMs] without progress, so a stuck upload
 * fails rather than hanging. Nothing here logs the headers or the file.
 */
class ModelUpload(
    private val url: String,
    private val headers: Map<String, String>,
    private val length: Long,
    private val source: () -> InputStream,
    private val onProgress: (Int) -> Unit,
    private val timeoutMs: Int = TIMEOUT_MS,
) {
    @Volatile private var cancelled = false

    @Volatile private var connection: HttpURLConnection? = null

    /** When the last write ended; 0 while not sending. */
    @Volatile private var lastWrite = 0L

    /** Send the file and give the server's answer. Throws [UploadCancelled] once cancelled,
     * or another [IOException] when the upload fails or stalls. */
    fun run(): UploadResult {
        if (!url.startsWith("http://", ignoreCase = true) && !url.startsWith("https://", ignoreCase = true)) {
            throw IOException("not an HTTP address")
        }
        if (cancelled) throw UploadCancelled()
        val opened = URL(url).openConnection() as HttpURLConnection
        connection = opened
        val watch = Executors.newSingleThreadScheduledExecutor { Thread(it, "model-upload-watch").apply { isDaemon = true } }
        val period = (timeoutMs / WATCHES_PER_TIMEOUT).coerceAtLeast(1).toLong()
        watch.scheduleWithFixedDelay({ disconnectIfStalled(opened) }, period, period, TimeUnit.MILLISECONDS)
        try {
            if (cancelled) throw UploadCancelled()
            return send(opened)
        } catch (failure: IOException) {
            if (cancelled) throw UploadCancelled()
            throw failure
        } finally {
            watch.shutdownNow()
            opened.disconnect()
        }
    }

    /** Stop the upload: it ends with [UploadCancelled]. */
    fun cancel() {
        cancelled = true
        connection?.disconnect()
    }

    private fun send(connection: HttpURLConnection): UploadResult {
        connection.requestMethod = "POST"
        connection.doOutput = true
        // A redirect is Access's sign-in page or another site: never follow it with the cookie.
        connection.instanceFollowRedirects = false
        connection.connectTimeout = timeoutMs
        connection.readTimeout = timeoutMs
        connection.setFixedLengthStreamingMode(length)
        headers.forEach(connection::setRequestProperty)
        source().use { input ->
            connection.outputStream.use { output ->
                lastWrite = System.nanoTime()
                copy(input) { buffer, count -> output.write(buffer, 0, count) }
            }
        }
        lastWrite = 0L
        val status = connection.responseCode
        val body = (if (status >= HttpURLConnection.HTTP_BAD_REQUEST) connection.errorStream else connection.inputStream)
        return UploadResult(status, body?.use(::readAtMost).orEmpty())
    }

    private fun copy(input: InputStream, write: (ByteArray, Int) -> Unit) {
        val buffer = ByteArray(BUFFER_BYTES)
        var sent = 0L
        var reported = -1
        fun report() {
            val percent = if (length == 0L) 100 else (sent * 100 / length).toInt()
            if (percent != reported) {
                reported = percent
                onProgress(percent)
            }
        }
        report()
        while (true) {
            if (cancelled) throw UploadCancelled()
            val read = input.read(buffer)
            if (read < 0) break
            write(buffer, read)
            lastWrite = System.nanoTime()
            sent += read
            report()
        }
    }

    /** A write blocked for longer than the timeout (Wi-Fi gone mid-upload, say) gets no read
     * timeout of its own: close the connection, which ends the write with an error. */
    private fun disconnectIfStalled(connection: HttpURLConnection) {
        val since = lastWrite
        if (since != 0L && TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - since) > timeoutMs) connection.disconnect()
    }

    /** The answer's body as text, up to [MAX_BODY_BYTES]: the server's answers are short JSON. */
    private fun readAtMost(input: InputStream): String {
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(BUFFER_BYTES)
        while (out.size() < MAX_BODY_BYTES) {
            val read = input.read(buffer)
            if (read < 0) break
            out.write(buffer, 0, read)
        }
        return out.toString(Charsets.UTF_8.name())
    }

    companion object {
        const val TIMEOUT_MS = 30_000
        private const val WATCHES_PER_TIMEOUT = 4
        private const val BUFFER_BYTES = 64 * 1024
        private const val MAX_BODY_BYTES = 1024 * 1024

        /** The headers to send: the web app's, with the signed-in session's [cookie] (from the
         * web view's cookies) in place of any cookie the web app named. */
        fun headers(web: Map<String, String>, cookie: String?): Map<String, String> {
            val sent = web.filterKeys { !it.equals("Cookie", ignoreCase = true) }
            return if (cookie.isNullOrEmpty()) sent else sent + ("Cookie" to cookie)
        }
    }
}

package io.github.sirmeili.rollcall.upload

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelUploadTest {
    private var server: TestServer? = null

    /** What the server got: the request's line, headers and body length. */
    private class Received {
        var method = ""
        var target = ""
        var headers = emptyMap<String, String>()
        var length = 0L
    }

    private fun serving(handle: (TestRequest, OutputStream) -> Unit) {
        server = TestServer(handle)
    }

    private fun url(): String = "http://127.0.0.1:${server?.port}/api/v1/requests/uploads?name=dragon.3mf"

    /** Serve each upload: read its body, then answer [status] with [body]. */
    private fun answering(status: Int, body: String): Received {
        val received = Received()
        serving { request, output ->
            received.method = request.method
            received.target = request.target
            received.headers = request.headers
            received.length = request.drain()
            TestServer.answer(output, status, body)
        }
        return received
    }

    /** Serve each upload by reading nothing, until the test ends. */
    private fun neverReading(): CountDownLatch {
        val release = CountDownLatch(1)
        serving { _, _ -> release.await(30, TimeUnit.SECONDS) }
        return release
    }

    /** [size] bytes of model, made as they are read rather than held in memory. */
    private fun model(size: Long): InputStream =
        object : InputStream() {
            private var sent = 0L

            override fun read(): Int = if (sent++ < size) 'x'.code else -1

            override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
                if (sent >= size) return -1
                val count = minOf(length.toLong(), size - sent).toInt()
                buffer.fill('x'.code.toByte(), offset, offset + count)
                sent += count
                return count
            }
        }

    private fun upload(
        size: Long,
        source: () -> InputStream = { model(size) },
        progress: MutableList<Int> = mutableListOf(),
        headers: Map<String, String> = mapOf("Accept" to "application/json"),
        timeoutMs: Int = 5_000,
    ) = ModelUpload(url(), headers, size, source, { progress.add(it) }, timeoutMs)

    private fun millisSince(started: Long): Long = TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started)

    @After
    fun stop() {
        server?.close()
    }

    @Test
    fun postsTheWholeFileWithItsHeadersAndGivesTheServersAnswer() {
        val received = answering(201, """{"id":"u1"}""")
        val headers = mapOf("Accept" to "application/json", "X-Requested-With" to "rollcall", "Cookie" to "session=abc")

        val result = upload(3_000_000, headers = headers).run()

        assertEquals(UploadResult(201, """{"id":"u1"}"""), result)
        assertEquals("POST", received.method)
        assertEquals("/api/v1/requests/uploads?name=dragon.3mf", received.target)
        assertEquals(3_000_000L, received.length)
        assertEquals("3000000", received.headers["content-length"])
        assertNull(received.headers["transfer-encoding"])
        assertEquals("rollcall", received.headers["x-requested-with"])
        assertEquals("session=abc", received.headers["cookie"])
    }

    @Test
    fun givesARefusalsStatusAndBody() {
        answering(422, """{"detail":{"problems":{"file":"Too big"}}}""")

        val result = upload(10).run()

        assertEquals(UploadResult(422, """{"detail":{"problems":{"file":"Too big"}}}"""), result)
    }

    @Test
    fun givesAnEmptyBodyWhenTheServerSendsNone() {
        answering(401, "")

        assertEquals(UploadResult(401, ""), upload(10).run())
    }

    @Test
    fun reportsProgressFromZeroToAHundredOnceEach() {
        answering(201, "{}")
        val progress = mutableListOf<Int>()

        upload(5_000_000, progress = progress).run()

        assertEquals(0, progress.first())
        assertEquals(100, progress.last())
        assertEquals(progress.sorted().distinct(), progress)
        assertTrue(progress.size > 2)
    }

    @Test
    fun anEmptyFileIsAllSentAtOnce() {
        answering(201, "{}")
        val progress = mutableListOf<Int>()

        upload(0, progress = progress).run()

        assertEquals(listOf(100), progress)
    }

    @Test
    fun streamsTheFileRatherThanReadingItAllBeforeSending() {
        // The source holds back its second chunk until the server has the request: a
        // connection that read the whole file before sending would never get there.
        val started = CountDownLatch(1)
        serving { request, output ->
            started.countDown()
            request.drain()
            TestServer.answer(output, 201, "{}")
        }
        val size = 4L * 1024 * 1024
        val held =
            object : InputStream() {
                private val inner = model(size)
                private var read = 0L

                override fun read(): Int = throw UnsupportedOperationException()

                override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
                    if (read > 0 && !started.await(5, TimeUnit.SECONDS)) throw IOException("never streamed")
                    return inner.read(buffer, offset, length).also { if (it > 0) read += it }
                }
            }

        val result = upload(size, source = { held }).run()

        assertEquals(201, result.status)
    }

    @Test
    fun failsWhenTheServerNeverAnswers() {
        val release = CountDownLatch(1)
        serving { request, _ ->
            request.drain()
            release.await(30, TimeUnit.SECONDS)
        }

        val started = System.nanoTime()
        val failure = assertThrows(IOException::class.java) { upload(10, timeoutMs = 300).run() }
        release.countDown()

        assertFalse(failure is UploadCancelled)
        assertTrue(millisSince(started) < 5_000)
    }

    @Test
    fun failsWhenSendingStalls() {
        // The server stops reading, so the phone's writes block once the sockets' buffers fill.
        val release = neverReading()

        val started = System.nanoTime()
        val failure = assertThrows(IOException::class.java) { upload(512L * 1024 * 1024, timeoutMs = 500).run() }
        release.countDown()

        assertFalse(failure is UploadCancelled)
        assertTrue(millisSince(started) < 15_000)
    }

    @Test
    fun aCancelledUploadStopsAndSaysSo() {
        val release = neverReading()
        val upload = upload(512L * 1024 * 1024)
        Thread {
            Thread.sleep(300)
            upload.cancel()
        }.start()

        val started = System.nanoTime()
        assertThrows(UploadCancelled::class.java) { upload.run() }
        release.countDown()

        assertTrue(millisSince(started) < 5_000)
    }

    @Test
    fun anUploadCancelledBeforeItStartsSendsNothing() {
        val received = answering(201, "{}")
        val upload = upload(10)

        upload.cancel()

        assertThrows(UploadCancelled::class.java) { upload.run() }
        assertEquals("", received.method)
    }

    @Test
    fun refusesAnAddressThatIsntHttp() {
        val upload = ModelUpload("file:///data/secret", emptyMap(), 10, { model(10) }, {})

        assertThrows(IOException::class.java) { upload.run() }
    }

    @Test
    fun addsTheSessionCookieToTheWebAppsHeaders() {
        val web = mapOf("Accept" to "application/json")

        assertEquals(mapOf("Accept" to "application/json", "Cookie" to "session=abc"), ModelUpload.headers(web, "session=abc"))
        assertEquals(web, ModelUpload.headers(web, null))
        assertEquals(web, ModelUpload.headers(web, ""))
    }

    @Test
    fun theSessionCookieReplacesAnyTheWebAppSends() {
        val web = mapOf("cookie" to "forged=1", "Accept" to "application/json")

        assertEquals(mapOf("Accept" to "application/json", "Cookie" to "session=abc"), ModelUpload.headers(web, "session=abc"))
        assertEquals(mapOf("Accept" to "application/json"), ModelUpload.headers(web, null))
    }
}

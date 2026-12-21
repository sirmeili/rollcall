package io.github.sirmeili.rollcall.upload

import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import kotlin.concurrent.thread

/** One request as [TestServer] read it: its request line's parts, its headers (names in lower
 * case) and its body, left for the handler to read. */
class TestRequest(val method: String, val target: String, val headers: Map<String, String>, val body: InputStream) {
    /** Read the whole body, as Content-Length says, and give its length. */
    fun drain(): Long {
        var left = headers["content-length"]?.toLong() ?: 0L
        val buffer = ByteArray(64 * 1024)
        while (left > 0) {
            val read = body.read(buffer, 0, minOf(buffer.size.toLong(), left).toInt())
            if (read < 0) break
            left -= read
        }
        return (headers["content-length"]?.toLong() ?: 0L) - left
    }
}

/**
 * A tiny HTTP/1.1 server on the loopback for the upload's tests: JVM unit tests run against
 * Android's API, which has no HTTP server. Each connection gets one request, handed to
 * [handle] with the connection's output to answer on.
 */
class TestServer(private val handle: (TestRequest, OutputStream) -> Unit) : AutoCloseable {
    private val socket = ServerSocket(0, 50, InetAddress.getLoopbackAddress())
    private val open = mutableListOf<Socket>()
    val port: Int get() = socket.localPort

    init {
        thread(isDaemon = true, name = "test-server") {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                synchronized(open) { open.add(client) }
                thread(isDaemon = true) { runCatching { serve(client) } }
            }
        }
    }

    private fun serve(client: Socket) {
        client.use {
            val input = BufferedInputStream(it.getInputStream())
            val request = line(input).split(' ')
            val headers = mutableMapOf<String, String>()
            while (true) {
                val header = line(input)
                if (header.isEmpty()) break
                headers[header.substringBefore(':').trim().lowercase()] = header.substringAfter(':').trim()
            }
            handle(TestRequest(request[0], request.getOrElse(1) { "" }, headers, input), it.getOutputStream())
        }
    }

    private fun line(input: InputStream): String {
        val out = ByteArrayOutputStream()
        while (true) {
            val next = input.read()
            if (next < 0 || next == '\n'.code) break
            if (next != '\r'.code) out.write(next)
        }
        return out.toString(Charsets.US_ASCII.name())
    }

    override fun close() {
        socket.close()
        synchronized(open) { open.forEach { runCatching { it.close() } } }
    }

    companion object {
        /** Answer [status] with [body] as JSON, and close the connection. */
        fun answer(output: OutputStream, status: Int, body: String) {
            val bytes = body.toByteArray()
            val head = "HTTP/1.1 $status Answer\r\nContent-Type: application/json\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
            output.write(head.toByteArray(Charsets.US_ASCII))
            output.write(bytes)
            output.flush()
        }
    }
}

package io.github.sirmeili.rollcall.upload

import java.io.File
import java.io.InputStream

/** What a model upload reads: its exact [length], and how to [open] it. */
class UploadSource(val length: Long, val open: () -> InputStream) {
    companion object {
        /**
         * The file the web app named by [source]: a picked document's content address, as long
         * as it was picked here ([pickedSize] knows its size), or one of the shared files'
         * copies ([held]). Null for anything else, so the web app can't have RollCall send
         * another file.
         */
        fun of(
            source: String,
            pickedSize: (String) -> Long?,
            held: (String) -> File?,
            openContent: (String) -> InputStream,
        ): UploadSource? {
            if (source.startsWith("content:")) {
                val size = pickedSize(source) ?: return null
                return UploadSource(size) { openContent(source) }
            }
            val copy = held(source) ?: return null
            return UploadSource(copy.length()) { copy.inputStream() }
        }
    }
}

/** How an upload that didn't get an answer ended, as the web app reads it. */
object UploadFailure {
    const val CANCELLED = "cancelled"
    const val DROPPED = "dropped"

    /** [CANCELLED] after a cancel, else [DROPPED]: the file couldn't be read, the connection
     * failed, or the upload stalled. */
    fun of(failure: Throwable): String = if (failure is UploadCancelled) CANCELLED else DROPPED
}

/** The number of bytes left in [input], read through and not kept. */
fun countBytes(input: InputStream): Long {
    val buffer = ByteArray(COUNT_BUFFER_BYTES)
    var total = 0L
    while (true) {
        val read = input.read(buffer)
        if (read < 0) return total
        total += read
    }
}

private const val COUNT_BUFFER_BYTES = 64 * 1024

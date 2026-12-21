package io.github.sirmeili.rollcall.share

import java.io.File
import java.io.InputStream
import java.util.UUID

/**
 * Shared files' copies in the app's cache, under [root], for the phone app to upload from
 * (ModelUpload). A model can be up to 95 MB, so the bytes never cross the bridge. Each copy
 * has a random name, so its path is safe to pass to the web app whatever the file is called;
 * the web app gets the name apart. The web app clears a copy once its upload succeeds or it
 * lets go of the file, and anything left over is cleared at start.
 */
class SharedFiles(private val root: File) {
    /** Copy a shared file in, returning the copy. A copy that fails part way, for any reason, is
     * deleted. */
    fun copy(input: InputStream): File {
        root.mkdirs()
        val copy = File(root, UUID.randomUUID().toString())
        try {
            input.use { source -> copy.outputStream().use { source.copyTo(it) } }
        } catch (failure: Exception) {
            copy.delete()
            throw failure
        }
        return copy
    }

    /** The copy at [path], to upload; null for a path outside [root] or a copy that is gone,
     * so the web app can't have RollCall send any other file. */
    fun held(path: String): File? = File(path).canonicalFile.takeIf { it.parentFile == root.canonicalFile && it.isFile }

    /** Delete the copy at [path]. Paths outside [root] are left alone. */
    fun remove(path: String) {
        held(path)?.delete()
    }

    /** Delete every copy. */
    fun clear() {
        root.deleteRecursively()
    }

    companion object {
        /** The name of a file the sharing app gives no usable name. */
        const val UNNAMED = "shared file"

        /** The name to give a shared file: the last part of its display name, without any
         * folders, or [UNNAMED]. */
        fun fileName(displayName: String?): String {
            val name = displayName?.substringAfterLast('/')?.substringAfterLast('\\')?.trim()
            return name?.takeIf { it.isNotEmpty() && it != "." && it != ".." } ?: UNNAMED
        }

        /**
         * Whether a shared file's address ([scheme] and [authority] of its URI) is another
         * app's content, which RollCall may copy. A `file:` address, or RollCall's own
         * content, is refused, so another app can't have RollCall pass on its private files.
         */
        fun fromAnotherApp(scheme: String?, authority: String?, packageName: String): Boolean =
            scheme == "content" &&
                !authority.isNullOrEmpty() &&
                authority.split(';').none { it == packageName || it.startsWith("$packageName.") }
    }
}

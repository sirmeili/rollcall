package io.github.sirmeili.rollcall.share

import java.io.File
import java.io.IOException
import java.io.InputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SharedFilesTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun root(): File = File(temp.root, "shared")

    private fun bytes(text: String) = text.byteInputStream()

    @Test
    fun copiesTheFileIntoItsFolder() {
        val copy = SharedFiles(root()).copy(bytes("solid dragon"))

        assertEquals("solid dragon", copy.readText())
        assertEquals(root().canonicalFile, copy.canonicalFile.parentFile)
    }

    @Test
    fun keepsTwoSharesApart() {
        val files = SharedFiles(root())

        val first = files.copy(bytes("one"))
        val second = files.copy(bytes("two"))

        assertNotEquals(first.canonicalPath, second.canonicalPath)
        assertEquals("one", first.readText())
        assertEquals("two", second.readText())
    }

    @Test
    fun deletesACopyThatFailsPartWay() {
        val failing =
            object : InputStream() {
                private var sent = 0

                override fun read(): Int = if (sent++ < 4) 'x'.code else throw IOException("gone")
            }

        assertThrows(IOException::class.java) { SharedFiles(root()).copy(failing) }
        assertEquals(emptyList<File>(), root().listFiles().orEmpty().toList())
    }

    @Test
    fun deletesACopyThatFailsPartWayWithAnyError() {
        val failing =
            object : InputStream() {
                private var sent = 0

                override fun read(): Int = if (sent++ < 4) 'x'.code else throw SecurityException("revoked")
            }

        assertThrows(SecurityException::class.java) { SharedFiles(root()).copy(failing) }
        assertEquals(emptyList<File>(), root().listFiles().orEmpty().toList())
    }

    @Test
    fun removesOneCopyAndLeavesTheOthers() {
        val files = SharedFiles(root())
        val used = files.copy(bytes("one"))
        val kept = files.copy(bytes("two"))

        files.remove(used.path)

        assertFalse(used.exists())
        assertTrue(kept.exists())
    }

    @Test
    fun leavesAloneAPathOutsideItsCopies() {
        val files = SharedFiles(root())
        val outside = File(temp.root, "keep.txt").apply { writeText("keep") }
        val copy = files.copy(bytes("one"))

        files.remove(outside.path)
        files.remove(File(root(), "../keep.txt").path)
        files.remove(root().path)
        files.remove("/")

        assertTrue(outside.exists())
        assertTrue(copy.exists())
    }

    @Test
    fun findsOneOfItsCopiesToUpload() {
        val files = SharedFiles(root())
        val copy = files.copy(bytes("solid dragon"))

        assertEquals(copy.canonicalFile, files.held(copy.path))
        assertEquals(copy.canonicalFile, files.held(File(root(), "../shared/${copy.name}").path))
    }

    @Test
    fun findsNothingToUploadOutsideItsCopies() {
        val files = SharedFiles(root())
        val outside = File(temp.root, "keep.txt").apply { writeText("keep") }
        val copy = files.copy(bytes("one"))

        assertNull(files.held(outside.path))
        assertNull(files.held(File(root(), "../keep.txt").path))
        assertNull(files.held(root().path))
        assertNull(files.held("/"))
        copy.delete()
        assertNull(files.held(copy.path))
    }

    @Test
    fun clearsEveryCopy() {
        val files = SharedFiles(root())
        files.copy(bytes("one"))
        files.copy(bytes("two"))

        files.clear()

        assertFalse(root().exists())
    }

    @Test
    fun clearsNothingWhenThereIsNothingToClear() {
        SharedFiles(root()).clear()

        assertFalse(root().exists())
    }

    @Test
    fun namesAFileByTheLastPartOfItsDisplayName() {
        assertEquals("dragon.3mf", SharedFiles.fileName("dragon.3mf"))
        assertEquals("dragon.3mf", SharedFiles.fileName("../../dragon.3mf"))
        assertEquals("dragon.3mf", SharedFiles.fileName("C:\\models\\dragon.3mf"))
        assertEquals("dragon.3mf", SharedFiles.fileName("  dragon.3mf "))
    }

    @Test
    fun namesAFileWithNoUsableDisplayName() {
        assertEquals(SharedFiles.UNNAMED, SharedFiles.fileName(null))
        assertEquals(SharedFiles.UNNAMED, SharedFiles.fileName(""))
        assertEquals(SharedFiles.UNNAMED, SharedFiles.fileName("models/"))
        assertEquals(SharedFiles.UNNAMED, SharedFiles.fileName(".."))
        assertEquals(SharedFiles.UNNAMED, SharedFiles.fileName("."))
    }

    @Test
    fun takesAnotherAppsContent() {
        assertTrue(SharedFiles.fromAnotherApp("content", "com.android.externalstorage.documents", APP))
        assertTrue(SharedFiles.fromAnotherApp("content", "io.github.sirmeili.rollcallother", APP))
    }

    @Test
    fun refusesFileAddressesAndRollCallsOwnContent() {
        assertFalse(SharedFiles.fromAnotherApp("file", "", APP))
        assertFalse(SharedFiles.fromAnotherApp("file", null, APP))
        assertFalse(SharedFiles.fromAnotherApp("content", null, APP))
        assertFalse(SharedFiles.fromAnotherApp("content", "$APP.fileprovider", APP))
        assertFalse(SharedFiles.fromAnotherApp("content", APP, APP))
        assertFalse(SharedFiles.fromAnotherApp("content", "com.example.files;$APP.fileprovider", APP))
        assertFalse(SharedFiles.fromAnotherApp(null, "com.example.files", APP))
    }

    private companion object {
        const val APP = "io.github.sirmeili.rollcall"
    }
}

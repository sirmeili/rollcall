package io.github.sirmeili.rollcall.upload

import java.io.File
import java.io.IOException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class UploadSourceTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val doc = "content://docs/document/7"

    private fun source(
        source: String,
        picked: Map<String, Long> = emptyMap(),
        held: (String) -> File? = { null },
    ) = UploadSource.of(source, picked::get, held) { "content of $it".byteInputStream() }

    @Test
    fun readsADocumentPickedHereAtItsPickedSize() {
        val found = source(doc, picked = mapOf(doc to 95L))

        assertEquals(95L, found?.length)
        assertEquals("content of $doc", found?.open?.invoke()?.reader()?.readText())
    }

    @Test
    fun refusesAContentAddressThatWasntPickedHere() {
        assertNull(source(doc))
        assertNull(source("content://io.github.sirmeili.rollcall.fileprovider/secret", picked = mapOf(doc to 95L)))
    }

    @Test
    fun readsASharedFilesCopyAtItsLength() {
        val copy = temp.newFile("copy").apply { writeText("solid dragon") }

        val found = source(copy.path, held = { if (it == copy.path) copy else null })

        assertEquals(12L, found?.length)
        assertEquals("solid dragon", found?.open?.invoke()?.reader()?.readText())
    }

    @Test
    fun refusesAPathThatIsntOneOfTheCopies() {
        assertNull(source("/data/data/io.github.sirmeili.rollcall/shared_prefs/secure.xml"))
    }

    @Test
    fun aCancelIsCancelledAndAnyOtherFailureDropped() {
        assertEquals("cancelled", UploadFailure.of(UploadCancelled()))
        assertEquals("dropped", UploadFailure.of(IOException("reset")))
        assertEquals("dropped", UploadFailure.of(SecurityException("revoked")))
    }

    @Test
    fun countsTheBytesLeft() {
        assertEquals(200_000L, countBytes(ByteArray(200_000).inputStream()))
        assertEquals(0L, countBytes(ByteArray(0).inputStream()))
    }
}

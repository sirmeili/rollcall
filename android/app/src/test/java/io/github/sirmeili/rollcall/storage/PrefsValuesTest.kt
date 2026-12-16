package io.github.sirmeili.rollcall.storage

import android.content.SharedPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.IOException

class PrefsValuesTest {
    /**
     * SharedPreferences as Android keeps them: an edit is in memory at once, and on disk only
     * when it is committed, or later for apply(). [disk] is what survives the app being ended.
     */
    private class FakePrefs(var writes: Boolean = true) : SharedPreferences {
        val memory = mutableMapOf<String, String>()
        val disk = mutableMapOf<String, String>()

        override fun getString(key: String, defValue: String?) = memory[key] ?: defValue

        override fun contains(key: String) = key in memory

        override fun getAll(): Map<String, *> = memory.toMap()

        override fun edit(): SharedPreferences.Editor = Edit()

        inner class Edit : SharedPreferences.Editor {
            private val puts = mutableMapOf<String, String>()
            private val removes = mutableSetOf<String>()

            override fun putString(key: String, value: String?) = apply { puts[key] = value!! }

            override fun remove(key: String) = apply { removes += key }

            private fun toMemory() {
                removes.forEach(memory::remove)
                memory.putAll(puts)
            }

            override fun commit(): Boolean {
                toMemory()
                if (!writes) return false
                removes.forEach(disk::remove)
                disk.putAll(puts)
                return true
            }

            // On disk later, in the background: not by the time the app could be ended.
            override fun apply() = toMemory()

            override fun putStringSet(key: String, values: MutableSet<String>?) = unused()

            override fun putInt(key: String, value: Int) = unused()

            override fun putLong(key: String, value: Long) = unused()

            override fun putFloat(key: String, value: Float) = unused()

            override fun putBoolean(key: String, value: Boolean) = unused()

            override fun clear() = unused()
        }

        override fun getStringSet(key: String, defValues: MutableSet<String>?) = unused()

        override fun getInt(key: String, defValue: Int) = unused()

        override fun getLong(key: String, defValue: Long) = unused()

        override fun getFloat(key: String, defValue: Float) = unused()

        override fun getBoolean(key: String, defValue: Boolean) = unused()

        override fun registerOnSharedPreferenceChangeListener(
            listener: SharedPreferences.OnSharedPreferenceChangeListener?,
        ) = unused()

        override fun unregisterOnSharedPreferenceChangeListener(
            listener: SharedPreferences.OnSharedPreferenceChangeListener?,
        ) = unused()
    }

    private val prefs = FakePrefs()
    private val values = PrefsValues(prefs)

    @Test
    fun aSavedValueIsOnDiskBeforePutReturns() {
        values.put("open_on", "stock")

        assertEquals("stock", prefs.disk["open_on"])
        assertEquals("stock", values.get("open_on"))
    }

    @Test
    fun aRemovedValueIsGoneFromDiskBeforeRemoveReturns() {
        prefs.memory["open_on"] = "stock"
        prefs.disk["open_on"] = "stock"

        values.remove("open_on")

        assertFalse("open_on" in prefs.disk)
        assertNull(values.get("open_on"))
    }

    @Test
    fun aPutThatIsNotWrittenThrows() {
        prefs.writes = false

        val failed = assertThrows(IOException::class.java) { values.put("pairing", "token") }

        assertEquals("pairing was not saved", failed.message)
    }

    @Test
    fun aRemoveThatIsNotWrittenThrows() {
        prefs.memory["pairing"] = "token"
        prefs.disk["pairing"] = "token"
        prefs.writes = false

        val failed = assertThrows(IOException::class.java) { values.remove("pairing") }

        assertEquals("pairing was not removed", failed.message)
    }

    private companion object {
        fun unused(): Nothing = throw UnsupportedOperationException("not used by PrefsValues")
    }
}

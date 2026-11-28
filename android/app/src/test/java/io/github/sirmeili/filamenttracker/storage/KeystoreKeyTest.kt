package io.github.sirmeili.filamenttracker.storage

import org.junit.Assert.assertEquals
import org.junit.Test

class KeystoreKeyTest {
    @Test
    fun keepsTheAliasPhonesAlreadyHold() {
        assertEquals("filament-tracker-storage", KeystoreKey.ALIAS)
    }
}

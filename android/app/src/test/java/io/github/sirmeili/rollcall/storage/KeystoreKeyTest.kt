package io.github.sirmeili.rollcall.storage

import org.junit.Assert.assertEquals
import org.junit.Test

class KeystoreKeyTest {
    @Test
    fun keepsTheAliasPhonesAlreadyHold() {
        assertEquals("filament-tracker-storage", KeystoreKey.ALIAS)
    }
}

package io.github.sirmeili.rollcall.push

import android.app.NotificationManager
import org.junit.Assert.assertEquals
import org.junit.Test

class NotificationChannelsTest {
    @Test
    fun eachKindHasItsOwnChannel() {
        val kinds =
            listOf(
                "new_request",
                "request_update",
                "new_photo",
                "low_stock",
                "suggestion",
                "nearly_out",
                "almost_gone",
                "backup_failed",
                "test",
            )

        val channels = kinds.map(NotificationChannels::of)

        assertEquals(kinds, channels.map { it.id })
        assertEquals(kinds.size, channels.map { it.name }.toSet().size)
        assertEquals("Request updates", NotificationChannels.of("request_update").name)
    }

    @Test
    fun almostGoneIsHighImportanceSoItCanSoundAndPopUp() {
        val almostGone = NotificationChannels.of("almost_gone")

        assertEquals("almost_gone", almostGone.id)
        assertEquals("Almost gone", almostGone.name)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, almostGone.importance)
    }

    @Test
    fun everyOtherChannelIsDefaultImportance() {
        val others = NotificationChannels.ALL.filter { it.id != "almost_gone" }

        assertEquals(9, others.size)
        others.forEach { assertEquals(it.id, NotificationManager.IMPORTANCE_DEFAULT, it.importance) }
    }

    @Test
    fun aKindTheAppDoesNotKnowYetStillShows() {
        assertEquals(NotificationChannels.OTHER, NotificationChannels.of("something_new"))
        assertEquals(NotificationChannels.OTHER, NotificationChannels.of(""))
    }

    @Test
    fun listsEveryChannelToCreateOnce() {
        val ids = NotificationChannels.ALL.map { it.id }

        assertEquals(ids.toSet().size, ids.size)
        assertEquals("other", ids.last())
        assertEquals(10, ids.size)
    }
}

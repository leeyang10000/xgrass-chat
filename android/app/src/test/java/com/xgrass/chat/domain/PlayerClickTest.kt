package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Test

class PlayerClickTest {
    @Test
    fun loneClickFiresAfterDelay() {
        val queued = ArrayList<() -> Unit>()
        var clicks = 0
        var dbl = 0
        val gate = PlayerClickGate(
            onClick = { clicks += 1 },
            onDblClick = { dbl += 1 },
            schedule = { _, work -> queued.add(work); queued.size },
            cancel = { queued.clear() },
        )
        gate.handleClick(1)
        assertEquals(0, clicks)
        queued.firstOrNull()?.invoke()
        assertEquals(1, clicks)
        assertEquals(0, dbl)
        assertEquals(250L, PLAYER_CLICK_DELAY_MS)
        gate.dispose()
    }

    @Test
    fun doubleClickCancelsPendingPlayToggle() {
        val queued = ArrayList<() -> Unit>()
        var clicks = 0
        var dbl = 0
        val gate = PlayerClickGate(
            onClick = { clicks += 1 },
            onDblClick = { dbl += 1 },
            schedule = { _, work -> queued.add(work); queued.size },
            cancel = { queued.clear() },
        )
        gate.handleClick(1)
        gate.handleClick(2)
        gate.handleDblClick()
        assertEquals(0, queued.size)
        assertEquals(0, clicks)
        assertEquals(1, dbl)
        gate.dispose()
    }

    @Test
    fun disposeClearsPendingClick() {
        var clicks = 0
        var canceled = 0
        val gate = PlayerClickGate(
            onClick = { clicks += 1 },
            onDblClick = {},
            schedule = { _, _ -> 7 },
            cancel = { canceled += 1 },
        )
        gate.handleClick()
        gate.dispose()
        assertEquals(1, canceled)
        assertEquals(0, clicks)
    }
}

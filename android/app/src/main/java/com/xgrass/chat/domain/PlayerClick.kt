package com.xgrass.chat.domain

const val PLAYER_CLICK_DELAY_MS = 250L

class PlayerClickGate(
    private val onClick: () -> Unit,
    private val onDblClick: () -> Unit,
    private val delayMs: Long = PLAYER_CLICK_DELAY_MS,
    private val schedule: (Long, () -> Unit) -> Any,
    private val cancel: (Any) -> Unit,
) {
    private var timer: Any? = null

    fun handleClick(detail: Int = 1) {
        if (detail > 1) return
        clear()
        timer = schedule(delayMs) {
            timer = null
            onClick()
        }
    }

    fun handleDblClick() {
        clear()
        onDblClick()
    }

    fun dispose() = clear()

    private fun clear() {
        val current = timer ?: return
        cancel(current)
        timer = null
    }
}

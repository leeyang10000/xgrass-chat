package com.xgrass.chat.voice

import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.UserEntry

/** Flattened user/assistant turns for the in-call transcript. */
data class VoiceCallTurn(
    val id: String,
    val fromUser: Boolean,
    val text: String,
    val pending: Boolean = false,
)

object VoiceCallTurns {
    fun isBootstrap(text: String): Boolean {
        val trimmed = text.trim()
        return trimmed.startsWith("这是语音通话任务") ||
            trimmed.startsWith("This is a voice-call task")
    }

    fun from(entries: List<ChatEntry>, liveUserCaption: String = ""): List<VoiceCallTurn> {
        val turns = ArrayList<VoiceCallTurn>()
        for (entry in entries) {
            when (entry) {
                is UserEntry -> {
                    if (entry.text.isBlank() || isBootstrap(entry.text)) continue
                    turns += VoiceCallTurn(entry.id, true, entry.text.trim())
                }
                is AssistantEntry -> {
                    val text = SpeakableText.voiceLine(
                        entry.text.ifBlank { entry.workerSummary?.summary.orEmpty() },
                        entry.thinking,
                    )
                    if (text.isBlank()) continue
                    turns += VoiceCallTurn(entry.id, false, text)
                }
                else -> Unit
            }
        }
        val caption = liveUserCaption.trim()
        val lastUser = turns.lastOrNull { it.fromUser }?.text
        if (caption.isNotBlank() && caption != lastUser) {
            turns += VoiceCallTurn("live-user", true, caption, pending = true)
        }
        return turns
    }
}

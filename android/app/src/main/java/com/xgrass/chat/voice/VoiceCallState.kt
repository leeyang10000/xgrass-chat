package com.xgrass.chat.voice

enum class VoiceCallPhase {
    Idle,
    Connecting,
    Listening,
    Hearing,
    Waiting,
    Speaking,
    Muted,
    Error,
}

data class VoiceCallState(
    val active: Boolean = false,
    val uiOpen: Boolean = false,
    val phase: VoiceCallPhase = VoiceCallPhase.Idle,
    val micMuted: Boolean = false,
    val speakerOn: Boolean = true,
    val userCaption: String = "",
    val assistantCaption: String = "",
    val error: String? = null,
    val startedAtElapsed: Long = 0L,
    val taskId: Int? = null,
)

package com.xgrass.chat.voice

import com.xgrass.chat.AppContainer
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.ui.tasks.TaskDetailController
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** Owns the worker task that a voice call talks to. The lead chat is never used. */
class VoiceWorkerHost(
    private val container: AppContainer,
    private val scope: CoroutineScope,
) {
    private val _transcript = MutableStateFlow(ChatState())
    val transcript: StateFlow<ChatState> = _transcript
    private var controller: TaskDetailController? = null
    private var collectJob: Job? = null
    var taskId: Int? = null
        private set

    suspend fun open(chinese: Boolean): Int {
        close()
        val text = if (chinese) BOOTSTRAP_ZH else BOOTSTRAP_EN
        val title = if (chinese) "语音通话" else "Voice call"
        val id = container.taskRepository.startWorkerTask(text, title)
        taskId = id
        val detail = TaskDetailController(container, id)
        controller = detail
        detail.start()
        collectJob = scope.launch {
            detail.stateFlow.collect { snap ->
                _transcript.value = ChatState(
                    entries = snap.entries,
                    busy = snap.live || snap.status == "pending" || snap.status == "running",
                )
            }
        }
        return id
    }

    fun send(text: String): Boolean {
        val id = taskId ?: return false
        val busy = _transcript.value.busy
        container.ensureVoicePhoneControl()
        scope.launch {
            runCatching { container.taskRepository.sendTaskMessage(id, text, now = busy) }
        }
        return true
    }

    fun close() {
        collectJob?.cancel()
        collectJob = null
        controller?.close()
        controller = null
        taskId = null
        _transcript.value = ChatState()
    }

    companion object {
        const val BOOTSTRAP_ZH =
            "这是语音通话任务。你是手机操作 worker，不是主智能体。用户接下来的话都是给你的指令。本任务全程都有 mcp__cua-driver__* 手机控制工具，每一轮都要用它们操作手机，不要说工具不可用。通话已自动申请不限时全系统控制；若某次调用失败，立刻重试同一工具。不要让用户去「手机控制」页。不要输出思考过程，直接说结果。先用一句话确认已就绪，等用户说话后再动手。回复短句，方便语音播报。"
        const val BOOTSTRAP_EN =
            "This is a voice-call task. You are the phone-control worker, not the lead. Everything the user says next is for you. mcp__cua-driver__* phone-control tools are attached for the whole call; use them every turn and do not claim they are missing. The call already requested unlimited system-wide control; if a call fails, retry the same tool. Do not send the holder to the Phone control page. Do not emit a thinking trace; speak the result. Confirm ready in one short sentence, then wait. Keep replies short for speech."
    }
}

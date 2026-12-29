package com.xgrass.chat.ui

import androidx.compose.runtime.staticCompositionLocalOf

/**
 * Opens a preview on the root preview stack from any nested Markdown text
 * (chat, task detail or the Markdown preview of another file).
 */
val LocalOpenPreview = staticCompositionLocalOf<(PreviewRequest) -> Unit> { {} }

/** Opens a task overlay from an inline `任务 #id` mention in Markdown. */
val LocalOpenTask = staticCompositionLocalOf<(Int) -> Unit> { {} }

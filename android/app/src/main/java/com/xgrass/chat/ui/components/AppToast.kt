package com.xgrass.chat.ui.components

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

enum class AppToastKind { Success, Error, Info, Loading }

data class AppToastItem(val id: Int, val kind: AppToastKind, val text: String)

object AppToast {
    private val scope = CoroutineScope(Dispatchers.Main.immediate)
    private val _items = MutableStateFlow<List<AppToastItem>>(emptyList())
    val items: StateFlow<List<AppToastItem>> = _items
    private var nextId = 1
    private val jobs = mutableMapOf<Int, Job>()

    fun show(kind: AppToastKind, text: String, durationMs: Long? = null): Int {
        val trimmed = text.trim()
        if (trimmed.isBlank()) return 0
        val id = nextId++
        _items.value = (_items.value + AppToastItem(id, kind, trimmed)).takeLast(3)
        val wait = durationMs ?: if (kind == AppToastKind.Loading) 0L else 2400L
        schedule(id, wait)
        return id
    }

    fun loading(text: String): Int = show(AppToastKind.Loading, text, 0)
    fun success(text: String) { show(AppToastKind.Success, text) }
    fun error(text: String) { show(AppToastKind.Error, text, 4000) }
    fun info(text: String) { show(AppToastKind.Info, text) }

    fun update(id: Int, kind: AppToastKind, text: String) {
        val list = _items.value
        val index = list.indexOfFirst { it.id == id }
        if (index < 0) {
            show(kind, text)
            return
        }
        _items.value = list.toMutableList().also { it[index] = AppToastItem(id, kind, text) }
        schedule(id, if (kind == AppToastKind.Loading) 0L else 2400L)
    }

    fun dismiss(id: Int) {
        jobs.remove(id)?.cancel()
        _items.value = _items.value.filterNot { it.id == id }
    }

    private fun schedule(id: Int, wait: Long) {
        jobs.remove(id)?.cancel()
        if (wait <= 0) return
        jobs[id] = scope.launch {
            delay(wait)
            dismiss(id)
        }
    }
}

@Composable
fun AppToastHost() {
    val items by AppToast.items.collectAsState()
    val c = LocalXColors.current
    Box(
        Modifier
            .fillMaxSize()
            .statusBarsPadding(),
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(
            Modifier
                .padding(top = 8.dp, start = 16.dp, end = 16.dp)
                .widthIn(max = 360.dp)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            items.forEach { item ->
                AnimatedVisibility(visible = true, enter = fadeIn(), exit = fadeOut()) {
                    val border = if (item.kind == AppToastKind.Error) c.red.copy(alpha = 0.28f) else c.border
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .background(c.surface, RoundedCornerShape(12.dp))
                            .border(1.dp, border, RoundedCornerShape(12.dp))
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        when (item.kind) {
                            AppToastKind.Loading -> CircularProgressIndicator(
                                Modifier.size(16.dp).padding(top = 1.dp),
                                color = c.blue,
                                strokeWidth = 2.dp,
                            )
                            AppToastKind.Success -> Icon(Icons.Outlined.CheckCircle, null, Modifier.size(16.dp), tint = c.green)
                            AppToastKind.Error -> Icon(Icons.Outlined.ErrorOutline, null, Modifier.size(16.dp), tint = c.red)
                            AppToastKind.Info -> Icon(Icons.Outlined.Info, null, Modifier.size(16.dp), tint = c.blue)
                        }
                        Text(item.text, color = c.secondary, style = XType.caption())
                    }
                }
            }
        }
    }
}

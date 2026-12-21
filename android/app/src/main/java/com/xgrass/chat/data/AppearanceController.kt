package com.xgrass.chat.data

import com.google.gson.JsonObject
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

data class AppearanceState(
    val theme: String = AppearanceDefaults.THEME,
    val palette: PaletteId = PaletteId.Neutral,
    val locale: String = AppearanceDefaults.LOCALE,
    val fontSize: Int = AppearanceDefaults.FONT_SIZE,
    val fromNode: Boolean = false,
)

/**
 * Theme/palette/locale/font-size state. Connected nodes are authoritative;
 * offline edits stay local and are never written back to a newly connected node.
 */
class AppearanceController(
    private val store: SecureStore,
    private val nodeManager: NodeSessionManager,
    private val settingsRepository: SettingsRepository,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _state = MutableStateFlow(loadLocal())
    val state: StateFlow<AppearanceState> = _state

    init {
        scope.launch {
            nodeManager.info.map { it?.generation }.distinctUntilChanged().collect { gen ->
                if (gen == null) _state.value = loadLocal()
                else refreshFromNode()
            }
        }
    }

    private fun loadLocal(): AppearanceState {
        val theme = store.getPref(PREF_THEME, AppearanceDefaults.THEME).takeIf { it in setOf("system", "light", "dark") } ?: AppearanceDefaults.THEME
        val palette = PaletteId.fromWire(store.getPref(PREF_PALETTE, AppearanceDefaults.PALETTE))
        val locale = store.getPref(PREF_LOCALE, AppearanceDefaults.LOCALE).takeIf { it == "zh" || it == "en" } ?: AppearanceDefaults.LOCALE
        val size = store.getPref(PREF_FONT_SIZE, AppearanceDefaults.FONT_SIZE.toString()).toIntOrNull()?.coerceIn(12, 20) ?: AppearanceDefaults.FONT_SIZE
        return AppearanceState(theme, palette, locale, size, fromNode = false)
    }

    private fun parseNodeAppearance(raw: JsonObject, fallback: AppearanceState): AppearanceState = AppearanceState(
        theme = raw.strOrNull("theme")?.takeIf { it in setOf("system", "light", "dark") } ?: fallback.theme,
        palette = PaletteId.fromWire(raw.strOrNull("palette") ?: store.getPref(PREF_PALETTE, AppearanceDefaults.PALETTE)),
        locale = raw.strOrNull("locale")?.takeIf { it == "zh" || it == "en" } ?: fallback.locale,
        fontSize = (raw.get("fontSize")?.let { runCatching { it.asInt }.getOrNull() } ?: fallback.fontSize).coerceIn(12, 20),
        fromNode = true,
    )

    suspend fun refreshFromNode() {
        if (nodeManager.current() == null) {
            _state.value = loadLocal()
            return
        }
        runCatching { settingsRepository.getSettings() }.onSuccess { raw ->
            if (nodeManager.current() != null) {
                _state.value = parseNodeAppearance(raw, _state.value)
            }
        }
    }

    /** Immediately preview a field; connected writes POST /api/appearance and roll back on failure. */
    suspend fun setAppearance(field: String, value: Any): String? {
        val session = nodeManager.current()
        if (session == null) {
            val prefKey = when (field) {
                "theme" -> PREF_THEME
                "palette" -> PREF_PALETTE
                "locale" -> PREF_LOCALE
                "fontSize" -> PREF_FONT_SIZE
                else -> return null
            }
            store.setPref(prefKey, value.toString())
            _state.value = loadLocal()
            return null
        }
        val previous = _state.value
        val optimistic = applyField(previous, field, value, fromNode = true)
        _state.value = optimistic
        return try {
            val saved = settingsRepository.applyAppearance(Json.obj(field to value))
            if (nodeManager.current() != null) {
                _state.value = parseNodeAppearance(saved, optimistic).copy(fromNode = true)
            }
            null
        } catch (e: Throwable) {
            if (nodeManager.current() != null) _state.value = previous
            when (e) {
                is HarnessError -> e.message ?: "保存外观失败"
                else -> e.message ?: "保存外观失败"
            }
        }
    }

    private fun applyField(state: AppearanceState, field: String, value: Any, fromNode: Boolean): AppearanceState = when (field) {
        "theme" -> state.copy(theme = value.toString(), fromNode = fromNode)
        "palette" -> state.copy(palette = PaletteId.fromWire(value.toString()), fromNode = fromNode)
        "locale" -> state.copy(locale = value.toString(), fromNode = fromNode)
        "fontSize" -> state.copy(fontSize = (value as? Number)?.toInt()?.coerceIn(12, 20) ?: state.fontSize, fromNode = fromNode)
        else -> state
    }

    companion object {
        const val PREF_THEME = "local_theme"
        const val PREF_PALETTE = "local_palette"
        const val PREF_LOCALE = "local_locale"
        const val PREF_FONT_SIZE = "local_font_size"
    }
}

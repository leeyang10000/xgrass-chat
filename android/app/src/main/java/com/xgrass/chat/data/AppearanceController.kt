package com.xgrass.chat.data

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

data class AppearanceState(
    val theme: String = AppearanceDefaults.THEME,
    val palette: PaletteId = PaletteId.Neutral,
    val locale: String = AppearanceDefaults.LOCALE,
    val fontSize: Int = AppearanceDefaults.FONT_SIZE,
)

/**
 * Local theme/palette/locale/font-size state. Only this device's preferences
 * are consulted; connecting or switching nodes never changes or writes them.
 */
class AppearanceController(
    private val store: SecureStore,
) {
    private val _state = MutableStateFlow(loadLocal())
    val state: StateFlow<AppearanceState> = _state

    private fun loadLocal(): AppearanceState {
        val theme = store.getPref(PREF_THEME, AppearanceDefaults.THEME).takeIf { it in setOf("system", "light", "dark") } ?: AppearanceDefaults.THEME
        val palette = PaletteId.fromWire(store.getPref(PREF_PALETTE, AppearanceDefaults.PALETTE))
        val locale = store.getPref(PREF_LOCALE, AppearanceDefaults.LOCALE).takeIf { it == "zh" || it == "en" } ?: AppearanceDefaults.LOCALE
        val size = store.getPref(PREF_FONT_SIZE, AppearanceDefaults.FONT_SIZE.toString()).toIntOrNull()?.coerceIn(12, 20) ?: AppearanceDefaults.FONT_SIZE
        return AppearanceState(theme, palette, locale, size)
    }

    /** Store one appearance field locally; never posts to the connected node. */
    suspend fun setAppearance(field: String, value: Any): String? {
        val prefKey = when (field) {
            "theme" -> PREF_THEME
            "palette" -> PREF_PALETTE
            "locale" -> PREF_LOCALE
            "fontSize" -> PREF_FONT_SIZE
            else -> return null
        }
        store.setPref(prefKey, if (prefKey == PREF_PALETTE) PaletteId.Neutral.wire else value.toString())
        _state.value = loadLocal()
        return null
    }

    companion object {
        const val PREF_THEME = "local_theme"
        const val PREF_PALETTE = "local_palette"
        const val PREF_LOCALE = "local_locale"
        const val PREF_FONT_SIZE = "local_font_size"
    }
}

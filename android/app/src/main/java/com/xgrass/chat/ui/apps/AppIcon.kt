package com.xgrass.chat.ui.apps

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Extension
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiRadius

/**
 * Usable logo glyph from the Harness manifest `icon`. Paths and URLs are
 * rejected (same rule as desktop `appEmojiIcon` and iOS `AppIconView.glyph`).
 */
fun appGlyph(raw: String?): String? {
    val t = raw?.trim().orEmpty()
    if (t.isEmpty() || t.codePointCount(0, t.length) > 2) return null
    if (t.any { it == '\\' || it == '/' || it == '.' || it == ':' }) return null
    return t
}

/** The single app-logo renderer: the glyph always comes from the Harness, never from app ids. */
@Composable
fun AppIcon(
    icon: String?,
    size: Dp = 40.dp,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(size * 0.28f)
    val glyph = appGlyph(icon)
    Box(
        modifier = modifier
            .size(size)
            .background(c.blueSoft, shape)
            .border(UiRadius.hairline, c.blueBorder, shape),
        contentAlignment = Alignment.Center,
    ) {
        if (glyph != null) {
            Text(glyph, fontSize = (size.value * 0.5f).sp)
        } else {
            Icon(Icons.Outlined.Extension, contentDescription = null, tint = c.blue, modifier = Modifier.size(size * 0.5f))
        }
    }
}

package com.xgrass.chat.ui.apps

import android.content.Context
import android.provider.Settings
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.data.AppKeys
import com.xgrass.chat.data.AppLogoLoader
import com.xgrass.chat.data.AppLogoRev
import com.xgrass.chat.data.AppLogoResult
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

/** Logo loader for the current node session; null (default, previews, tests) means emoji only. */
val LocalAppLogoLoader = staticCompositionLocalOf<AppLogoLoader<ImageBitmap>?> { null }

/** `app.key -> AppSummary.logo` (rev) from the loaded app list, for call sites that only know an app key. */
val LocalAppLogoRevs = staticCompositionLocalOf<Map<String, String>> { emptyMap() }

/** What [AppIcon] draws when no logo image is (yet) available. */
enum class AppIconFace { Logo, Emoji, Extension }

internal fun appIconFace(glyph: String?, hasImage: Boolean): AppIconFace = when {
    hasImage -> AppIconFace.Logo
    glyph != null -> AppIconFace.Emoji
    else -> AppIconFace.Extension
}

internal data class AppLogoTarget(val key: String, val rev: String)

/** A logo is requested only for a valid app key plus a host-published valid rev. */
internal fun appLogoTarget(appKey: String?, logo: String?): AppLogoTarget? {
    val rev = AppLogoRev.sanitize(logo) ?: return null
    if (appKey == null || AppKeys.parse(appKey) == null) return null
    return AppLogoTarget(appKey, rev)
}

private const val LOGO_FADE_MS = 180

/** True when the user turned system animations off ("remove animations"). */
private fun animatorsDisabled(context: Context): Boolean =
    Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f

/**
 * The single app-logo renderer. The host logo (full-bleed square PNG, clipped here) is shown when it
 * has loaded; until then, or on any failure, the Harness emoji, then the Extension icon. The box size is
 * fixed, so loading never shifts layout. Decorative: the name comes from the surrounding row/button.
 */
@Composable
fun AppIcon(
    icon: String?,
    size: Dp = 40.dp,
    modifier: Modifier = Modifier,
    appKey: String? = null,
    logo: String? = null,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(size * 0.28f)
    val glyph = appGlyph(icon)

    val loader = LocalAppLogoLoader.current
    val target = appLogoTarget(appKey, logo)
    var image by remember(loader, target) {
        mutableStateOf(if (loader != null && target != null) loader.peek(target.key, target.rev) else null)
    }
    val startedWithImage = remember(loader, target) { image != null }
    LaunchedEffect(loader, target) {
        if (loader != null && target != null && image == null) {
            val result = loader.load(target.key, target.rev)
            if (result is AppLogoResult.Loaded) image = result.value
        }
    }

    val context = LocalContext.current
    val fade = remember(image != null) { image != null && !startedWithImage && !animatorsDisabled(context) }
    val fadeSpec: AnimationSpec<Float> = if (fade) tween(durationMillis = LOGO_FADE_MS) else snap()
    val alpha by animateFloatAsState(
        targetValue = if (image != null) 1f else 0f,
        animationSpec = fadeSpec,
        label = "appLogoAlpha",
    )
    // Once the opaque logo is fully shown, no blueSoft plate and no emoji underneath.
    val logoSettled = image != null && alpha >= 1f

    Box(
        modifier = modifier
            .size(size)
            .then(if (logoSettled) Modifier else Modifier.background(c.blueSoft, shape))
            .border(UiRadius.hairline, c.blueBorder, shape),
        contentAlignment = Alignment.Center,
    ) {
        if (!logoSettled) {
            when (appIconFace(glyph, hasImage = false)) {
                AppIconFace.Emoji -> Text(glyph.orEmpty(), fontSize = (size.value * 0.5f).sp)
                else -> Icon(Icons.Outlined.Extension, contentDescription = null, tint = c.blue, modifier = Modifier.size(size * 0.5f))
            }
        }
        val bitmap = image
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.matchParentSize().clip(shape).alpha(alpha),
            )
        }
    }
}

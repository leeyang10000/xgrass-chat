package com.xgrass.chat.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowBack
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import android.view.View
import android.view.inputmethod.InputMethodManager
import androidx.core.view.WindowInsetsCompat
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.withFrameNanos
import kotlinx.coroutines.launch
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.data.AppearanceDefaults
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.PaletteId
import com.xgrass.chat.domain.presentationPolicyFor

/**
 * Semantic color tokens resolved from the Web `styles.css` cascade for all
 * 6 palettes x light/dark. Legacy names (`muted`, `inputBg`, `danger`,
 * `warn`) are derived aliases so existing call sites keep compiling.
 * `primary` / `primaryForeground` stay Orca in every palette.
 */
data class XColors(
    val bg: Color,
    val bgSoft: Color,
    val surface: Color,
    val surfaceStrong: Color,
    val text: Color,
    val secondary: Color,
    val tertiary: Color,
    val caption: Color,
    val border: Color,
    val borderStrong: Color,
    val hover: Color,
    val bubble: Color,
    val blue: Color,
    val blueStrong: Color,
    val blueSoft: Color,
    val blueBorder: Color,
    val green: Color,
    val amber: Color,
    val red: Color,
    val codeBg: Color,
    val overlay: Color,
    val dark: Boolean,
    val brand: Color,
) {
    val muted: Color get() = secondary
    val inputBg: Color get() = surface
    val danger: Color get() = red
    val dangerSoft: Color get() = if (dark) Color(0xFF3A2022) else Color(0xFFFEE2E2)
    val warn: Color get() = amber
    val primary: Color get() = if (dark) Color(0xFFE5E5E5) else Color(0xFF171717)
    val primaryForeground: Color get() = if (dark) Color(0xFF171717) else Color(0xFFFAFAFA)
    val onDanger: Color get() = if (dark) Color(0xFF450A0A) else Color.White
    val ring: Color get() = if (dark) Color(0xFF737373) else Color(0xFFA1A1A1)
    /** Doubao-like user bubble: saturated blue with white text in both themes. */
    val userBubble: Color get() = Color(0xFF1368EF)
    val userBubbleForeground: Color get() = Color.White
}

/** Testable token row matching one resolved CSS cascade combination. */
data class PaletteTokens(
    val bg: String,
    val bgSoft: String,
    val surface: String,
    val surfaceStrong: String,
    val text: String,
    val secondary: String,
    val tertiary: String,
    val caption: String,
    val border: String,
    val borderStrong: String,
    val hover: String,
    val bubble: String,
    val blue: String,
    val blueStrong: String,
    val blueSoft: String,
    val blueBorder: String,
    val green: String,
    val amber: String,
    val red: String,
    val codeBg: String,
    val overlay: String,
)

private fun orcaTokens(dark: Boolean): PaletteTokens = if (dark) PaletteTokens(
    bg = "#0A0A0A", bgSoft = "#171717", surface = "#171717", surfaceStrong = "#262626",
    text = "#F0F0F0", secondary = "#ACACAC", tertiary = "#ACACAC", caption = "#8F8F8F",
    border = "#12FFFFFF", borderStrong = "#24FFFFFF", hover = "#404040", bubble = "#2C2C2C",
    blue = "#4493F8", blueStrong = "#85C7FF", blueSoft = "#214493F8", blueBorder = "#574493F8",
    green = "#86EFAC", amber = "#EAB308", red = "#FF6568", codeBg = "#1E1E1E", overlay = "#AD000000",
) else PaletteTokens(
    bg = "#FFFFFF", bgSoft = "#FAFAFA", surface = "#FFFFFF", surfaceStrong = "#F5F5F5",
    text = "#0A0A0A", secondary = "#696969", tertiary = "#696969", caption = "#919191",
    border = "#E5E5E5", borderStrong = "#D4D4D4", hover = "#F5F5F5", bubble = "#F0F0F0",
    blue = "#0969DA", blueStrong = "#054A9E", blueSoft = "#1C0969DA", blueBorder = "#4D0969DA",
    green = "#147638", amber = "#CA8A04", red = "#E40014", codeBg = "#F6F6F6", overlay = "#8C000000",
)

fun paletteTokens(dark: Boolean, palette: PaletteId): PaletteTokens {
    val base = orcaTokens(dark)
    val overrides = if (dark) darkPaletteOverrides[palette] else lightPaletteOverrides[palette]
    return if (overrides == null) base else mergeTokens(base, overrides)
}

private fun mergeTokens(base: PaletteTokens, overrides: Map<String, String>): PaletteTokens {
    fun pick(key: String, fallback: String) = overrides[key] ?: fallback
    return base.copy(
        bg = pick("bg", base.bg), bgSoft = pick("bg-soft", base.bgSoft), surface = pick("surface", base.surface),
        surfaceStrong = pick("surface-strong", base.surfaceStrong), text = pick("text", base.text),
        secondary = pick("secondary", base.secondary), tertiary = pick("tertiary", base.tertiary),
        caption = pick("caption", base.caption), border = pick("border", base.border),
        borderStrong = pick("border-strong", base.borderStrong), hover = pick("hover", base.hover),
        bubble = pick("bubble", base.bubble), blue = pick("blue", base.blue),
        blueStrong = pick("blue-strong", base.blueStrong), blueSoft = pick("blue-soft", base.blueSoft),
        blueBorder = pick("blue-border", base.blueBorder), green = pick("green", base.green),
        amber = pick("amber", base.amber), red = pick("red", base.red), codeBg = pick("code-bg", base.codeBg),
    )
}

private val lightPaletteOverrides: Map<PaletteId, Map<String, String>> = mapOf(
    PaletteId.Warm to mapOf(
        "bg" to "#F6EFDF", "bg-soft" to "#F1E8D6", "surface" to "#FFFCF4", "surface-strong" to "#EDE1CC",
        "text" to "#251D14", "secondary" to "#6C5A45", "tertiary" to "#8A7863", "caption" to "#A4937C",
        "border" to "#E6DBC7", "border-strong" to "#D9CCB4", "hover" to "#EFE4CF", "bubble" to "#E9E2D3",
        "blue" to "#8A5A2B", "blue-strong" to "#6F4520", "blue-soft" to "#F3E6D1", "blue-border" to "#DDC7A3",
        "code-bg" to "#F5EEDF",
    ),
    PaletteId.Forest to mapOf(
        "bg" to "#E9EFE4", "bg-soft" to "#E2EAD9", "surface" to "#FBFDF8", "surface-strong" to "#D8E4CE",
        "text" to "#16201A", "secondary" to "#4F6054", "tertiary" to "#718076", "caption" to "#8B998F",
        "border" to "#D8E2CF", "border-strong" to "#C6D4BB", "hover" to "#DFE8D6", "bubble" to "#DCE3D8",
        "blue" to "#3F6B47", "blue-strong" to "#315438", "blue-soft" to "#E2EFDF", "blue-border" to "#BCD3B9",
        "code-bg" to "#EEF3E9",
    ),
    PaletteId.Ocean to mapOf(
        "bg" to "#E4EEF2", "bg-soft" to "#DCE9EE", "surface" to "#FAFDFE", "surface-strong" to "#D3E4EA",
        "text" to "#102026", "secondary" to "#47616A", "tertiary" to "#6B838C", "caption" to "#869BA3",
        "border" to "#D2E0E6", "border-strong" to "#BFD2DA", "hover" to "#D9E7EC", "bubble" to "#D7E2E6",
        "blue" to "#2F6473", "blue-strong" to "#244F5B", "blue-soft" to "#DCEEF4", "blue-border" to "#B4D3DE",
        "code-bg" to "#EBF2F5",
    ),
    PaletteId.Dusk to mapOf(
        "bg" to "#F2E9EE", "bg-soft" to "#EBDFE6", "surface" to "#FDF9FB", "surface-strong" to "#E4D3DD",
        "text" to "#241820", "secondary" to "#65505C", "tertiary" to "#826D79", "caption" to "#998793",
        "border" to "#E3D5DD", "border-strong" to "#D2C0CB", "hover" to "#E9DCE4", "bubble" to "#E6DCE2",
        "blue" to "#7C4A62", "blue-strong" to "#633A4E", "blue-soft" to "#F4E3EC", "blue-border" to "#DFBFD0",
        "code-bg" to "#F5EDF2",
    ),
    PaletteId.Graphite to mapOf(
        "bg" to "#E7EAEF", "bg-soft" to "#DFE4EA", "surface" to "#FAFBFC", "surface-strong" to "#D6DDE6",
        "text" to "#141A22", "secondary" to "#4C5966", "tertiary" to "#6C7987", "caption" to "#87939F",
        "border" to "#D7DDE4", "border-strong" to "#C4CDD8", "hover" to "#DCE2E9", "bubble" to "#DADEE3",
        "blue" to "#3C4658", "blue-strong" to "#2E3746", "blue-soft" to "#E2E8EF", "blue-border" to "#C2CCD9",
        "code-bg" to "#EEF1F5",
    ),
)

private val darkPaletteOverrides: Map<PaletteId, Map<String, String>> = mapOf(
    PaletteId.Warm to mapOf(
        "bg" to "#221B15", "bg-soft" to "#2A2119", "surface" to "#2B221A", "surface-strong" to "#3A2E22",
        "text" to "#F2E9DC", "secondary" to "#B8A891", "tertiary" to "#A08F79", "caption" to "#857663",
        "border" to "#3B2F24", "border-strong" to "#4A3C2D", "hover" to "#31271E", "bubble" to "#403932",
        "blue" to "#E0B07A", "blue-strong" to "#EFC593", "blue-soft" to "#3A2B1C", "blue-border" to "#5A452C",
        "code-bg" to "#2D241B",
    ),
    PaletteId.Forest to mapOf(
        "bg" to "#171F18", "bg-soft" to "#1D261D", "surface" to "#1D271E", "surface-strong" to "#2A362C",
        "text" to "#E8F0E8", "secondary" to "#A7B8A9", "tertiary" to "#87988A", "caption" to "#74867A",
        "border" to "#2B362D", "border-strong" to "#3A483B", "hover" to "#222D24", "bubble" to "#353D36",
        "blue" to "#9ECBA4", "blue-strong" to "#B6DDB9", "blue-soft" to "#223528", "blue-border" to "#36533C",
        "code-bg" to "#20291F",
    ),
    PaletteId.Ocean to mapOf(
        "bg" to "#131E23", "bg-soft" to "#18252B", "surface" to "#18262C", "surface-strong" to "#22323A",
        "text" to "#E5F0F4", "secondary" to "#A2B8C0", "tertiary" to "#8298A1", "caption" to "#70868F",
        "border" to "#26363D", "border-strong" to "#324750", "hover" to "#1D2C32", "bubble" to "#323C41",
        "blue" to "#8CC8DC", "blue-strong" to "#A9DBEA", "blue-soft" to "#16303A", "blue-border" to "#2B4A56",
        "code-bg" to "#1A262B",
    ),
    PaletteId.Dusk to mapOf(
        "bg" to "#211A20", "bg-soft" to "#281F26", "surface" to "#281F26", "surface-strong" to "#382C34",
        "text" to "#F2E8F0", "secondary" to "#BDA9B7", "tertiary" to "#9C8996", "caption" to "#857281",
        "border" to "#362B33", "border-strong" to "#493A45", "hover" to "#2D242B", "bubble" to "#3F383E",
        "blue" to "#DDA6C6", "blue-strong" to "#ECC0D8", "blue-soft" to "#35212F", "blue-border" to "#533349",
        "code-bg" to "#2B2229",
    ),
    PaletteId.Graphite to mapOf(
        "bg" to "#171B20", "bg-soft" to "#1D2329", "surface" to "#1D232A", "surface-strong" to "#2A323C",
        "text" to "#E9EEF4", "secondary" to "#A7B2C0", "tertiary" to "#8793A2", "caption" to "#727F8E",
        "border" to "#2A323B", "border-strong" to "#374252", "hover" to "#222932", "bubble" to "#363A3F",
        "blue" to "#9DB4D4", "blue-strong" to "#B8CBE6", "blue-soft" to "#1E2A3A", "blue-border" to "#34465E",
        "code-bg" to "#1F262E",
    ),
)

private fun colorOf(hex: String): Color {
    val raw = hex.removePrefix("#")
    val parsed = raw.toLong(16)
    return if (raw.length == 8) Color(parsed) else Color(0xFF000000L or parsed)
}

fun buildColors(dark: Boolean, palette: PaletteId): XColors {
    val t = paletteTokens(dark, palette)
    return XColors(
        bg = colorOf(t.bg), bgSoft = colorOf(t.bgSoft), surface = colorOf(t.surface),
        surfaceStrong = colorOf(t.surfaceStrong), text = colorOf(t.text), secondary = colorOf(t.secondary),
        tertiary = colorOf(t.tertiary), caption = colorOf(t.caption), border = colorOf(t.border),
        borderStrong = colorOf(t.borderStrong), hover = colorOf(t.hover), bubble = colorOf(t.bubble),
        blue = colorOf(t.blue), blueStrong = colorOf(t.blueStrong), blueSoft = colorOf(t.blueSoft),
        blueBorder = colorOf(t.blueBorder), green = colorOf(t.green), amber = colorOf(t.amber),
        red = colorOf(t.red), codeBg = colorOf(t.codeBg), overlay = colorOf(t.overlay), dark = dark,
        brand = colorOf(BrandPaths.GREEN),
    )
}

val LocalXColors = staticCompositionLocalOf { buildColors(false, PaletteId.Neutral) }
val LocalAppLocale = staticCompositionLocalOf { "zh" }
val LocalPresentationPolicy = staticCompositionLocalOf { presentationPolicyFor() }
/** Chrome font scale: host font size (12–20, default 13) / 13. */
val LocalXFontScale = staticCompositionLocalOf { 1f }
/** Transcript font scale: chat font size / [UiMetrics.chatTextSize] (Doubao-like 16). */
val LocalXChatFontScale = staticCompositionLocalOf { 1f }

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** Compose `SoftwareKeyboardController.show()` is a no-op without an input connection. */
internal fun View.showIme() {
    isFocusable = true
    isFocusableInTouchMode = true
    requestFocus()
    post {
        context.findActivity()?.window?.let { window ->
            WindowCompat.getInsetsController(window, this).show(WindowInsetsCompat.Type.ime())
        }
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
    }
}

internal fun View.hideIme() {
    context.findActivity()?.window?.let { window ->
        WindowCompat.getInsetsController(window, this).hide(WindowInsetsCompat.Type.ime())
    }
    val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
    imm?.hideSoftInputFromWindow(windowToken, 0)
}

/** Tap empty chrome (labels, padding) to unfocus and close the IME. Clickable children still win. */
internal fun Modifier.dismissKeyboardOnTap(): Modifier = composed {
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val view = LocalView.current
    pointerInput(Unit) {
        detectTapGestures(onTap = {
            focusManager.clearFocus()
            keyboard?.hide()
            view.hideIme()
        })
    }
}

@Suppress("DEPRECATION")
@Composable
fun XgrassTheme(state: AppearanceState, content: @Composable () -> Unit) {
    val systemDark = isSystemInDarkTheme()
    val dark = resolveDark(state.theme, systemDark)
    val look = Look(dark, state.palette)
    val colors = buildColors(dark, state.palette)
    val view = LocalView.current
    val window = remember(view) { view.context.findActivity()?.window }
    SideEffect {
        if (window != null) {
            val controller = WindowCompat.getInsetsController(window, view)
            controller.isAppearanceLightStatusBars = !dark
            controller.isAppearanceLightNavigationBars = !dark
            window.statusBarColor = android.graphics.Color.TRANSPARENT
            window.navigationBarColor = android.graphics.Color.TRANSPARENT
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                window.isNavigationBarContrastEnforced = false
            }
        }
    }
    val scheme = if (dark) darkColorScheme(
        primary = colors.primary, onPrimary = colors.primaryForeground, background = colors.bg, onBackground = colors.text,
        surface = colors.surface, onSurface = colors.text, outline = colors.border, error = colors.danger,
    ) else lightColorScheme(
        primary = colors.primary, onPrimary = colors.primaryForeground, background = colors.bg, onBackground = colors.text,
        surface = colors.surface, onSurface = colors.text, outline = colors.border, error = colors.danger,
    )
    val scale = state.fontSize.coerceIn(12, 20) / 13f
    val chatScale = AppearanceDefaults.normalizeChatFontSize(state.chatFontSize) / UiMetrics.chatTextSize
    val typography = MaterialTheme.typography.copy(
        headlineLarge = XType.base(26f * scale, 1.3f, FontWeight.SemiBold).copy(color = colors.text),
        headlineMedium = XType.base(22f * scale, 1.3f, FontWeight.SemiBold).copy(color = colors.text),
        headlineSmall = XType.title20(scale).copy(color = colors.text),
        titleLarge = XType.title18(scale).copy(color = colors.text),
        titleMedium = XType.title16(scale).copy(color = colors.text),
        titleSmall = XType.title14(scale).copy(color = colors.text),
        bodyLarge = XType.chatBody(chatScale).copy(color = colors.text),
        bodyMedium = XType.body(scale).copy(color = colors.text),
        bodySmall = XType.caption(scale).copy(color = colors.tertiary),
        labelLarge = XType.base(14f * scale, 1.4f, FontWeight.SemiBold).copy(color = colors.text, letterSpacing = 0.1.sp),
        labelMedium = XType.base(12f * scale, 1.35f, FontWeight.SemiBold).copy(color = colors.text, letterSpacing = 0.2.sp),
        labelSmall = XType.micro(scale).copy(color = colors.tertiary, letterSpacing = 0.2.sp),
    )
    CompositionLocalProvider(
        LocalXColors provides colors,
        LocalAppLocale provides state.locale,
        LocalXFontScale provides scale,
        LocalXChatFontScale provides chatScale,
    ) {
        MaterialTheme(colorScheme = scheme, typography = typography) {
            Surface(color = colors.bg, modifier = Modifier.fillMaxSize()) {
                ThemeRevealHost(window, state, systemDark, look) {
                    content()
                }
            }
        }
    }
}

@Composable
fun BrandMark(size: Dp, modifier: Modifier = Modifier) {
    val squircle = rememberPath(BrandPaths.SQUIRCLE)
    val sprouts = BrandPaths.SPROUTS.map { rememberPath(it) }
    Canvas(modifier = modifier.size(size)) {
        val s = this.size.minDimension / 32f
        scale(s, s, pivot = Offset.Zero) {
            drawPath(squircle, color = colorOf(BrandPaths.GREEN))
            for (path in sprouts) drawPath(path, color = Color.White)
        }
    }
}

@Composable
private fun rememberPath(data: String): Path =
    remember(data) { PathParser().parsePathString(data).toPath() }

@Composable
private fun XButtonShell(
    onClick: () -> Unit,
    modifier: Modifier,
    enabled: Boolean,
    primary: Boolean,
    danger: Boolean,
    content: @Composable (Color) -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.sm)
    val bg = when {
        !enabled -> c.surfaceStrong
        danger -> c.red.copy(alpha = 0.12f)
        primary -> c.primary
        else -> Color.Transparent
    }
    val fg = when {
        !enabled -> c.caption
        danger -> c.red
        primary -> c.primaryForeground
        else -> c.text
    }
    Box(
        modifier = modifier
            .heightIn(min = 48.dp)
            .background(bg, shape)
            .then(
                if (!primary && !danger) Modifier.border(UiRadius.hairline, c.borderStrong, shape)
                else if (danger) Modifier.border(UiRadius.hairline, c.red.copy(alpha = 0.28f), shape)
                else Modifier
            )
            .clickable(enabled = enabled, role = androidx.compose.ui.semantics.Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        content(fg)
    }
}

@Composable
fun XButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    primary: Boolean = true,
    danger: Boolean = false,
) {
    XButtonShell(onClick, modifier, enabled, primary, danger) { fg ->
        Text(text, color = fg, fontWeight = FontWeight.Medium, fontSize = MaterialTheme.typography.bodyMedium.fontSize)
    }
}

@Composable
fun XButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    primary: Boolean = true,
    danger: Boolean = false,
    content: @Composable (Color) -> Unit,
) {
    XButtonShell(onClick, modifier, enabled, primary, danger, content)
}

@Composable
fun XTextField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String = "",
    modifier: Modifier = Modifier,
    password: Boolean = false,
    showPassword: Boolean = false,
    trailing: (@Composable () -> Unit)? = null,
    enabled: Boolean = true,
    singleLine: Boolean = true,
    keyboardType: KeyboardType = KeyboardType.Text,
    /** Null picks Done for single-line and Default (Enter = newline) for multi-line. */
    imeAction: ImeAction? = null,
    /**
     * Business action for the keyboard Done/Go/Search/Send key on single-line
     * fields. When null the default is to clear focus and hide the keyboard.
     * Multi-line fields always keep Enter as newline and never fire this.
     */
    onImeAction: (() -> Unit)? = null,
    focusRequester: FocusRequester? = null,
    onFocusChanged: ((Boolean) -> Unit)? = null,
    minHeight: Dp = 48.dp,
    textStyle: TextStyle? = null,
    error: Boolean = false,
) {
    val c = LocalXColors.current
    val view = LocalView.current
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val scope = rememberCoroutineScope()
    val bringIntoView = remember { BringIntoViewRequester() }
    val requester = focusRequester ?: remember { FocusRequester() }
    val tapSource = remember { MutableInteractionSource() }
    var focused by remember { mutableStateOf(false) }
    val style = textStyle ?: MaterialTheme.typography.bodyMedium
    val shape = RoundedCornerShape(UiRadius.md)
    val edge = when {
        error -> c.red
        focused && enabled -> c.ring
        !enabled -> c.border
        else -> c.borderStrong
    }
    // Multi-line fields always keep Enter as a newline, never a submit action.
    val resolvedIme = if (!singleLine) ImeAction.Default else imeAction ?: ImeAction.Done
    fun finishWithoutAction() {
        focusManager.clearFocus()
        keyboard?.hide()
    }
    val keyboardActions = if (!singleLine) {
        KeyboardActions()
    } else {
        KeyboardActions(
            onDone = { if (onImeAction != null) onImeAction() else finishWithoutAction() },
            onGo = { if (onImeAction != null) onImeAction() else finishWithoutAction() },
            onSearch = { if (onImeAction != null) onImeAction() else finishWithoutAction() },
            onSend = { if (onImeAction != null) onImeAction() else finishWithoutAction() },
            onNext = { if (onImeAction != null) onImeAction() else finishWithoutAction() },
        )
    }
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        enabled = enabled,
        singleLine = singleLine,
        textStyle = style.copy(color = if (enabled) c.text else c.tertiary),
        cursorBrush = SolidColor(c.primary),
        visualTransformation = if (password && !showPassword) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = !password,
            // Password variation skips the soft keyboard on several OEMs / Autofill.
            keyboardType = if (password) KeyboardType.Text else keyboardType,
            imeAction = resolvedIme,
        ),
        keyboardActions = keyboardActions,
        modifier = modifier
            .focusRequester(requester)
            .onFocusChanged { state ->
                focused = state.isFocused
                onFocusChanged?.invoke(state.isFocused)
                if (state.isFocused) {
                    keyboard?.show()
                    view.showIme()
                    scope.launch {
                        withFrameNanos { }
                        runCatching { bringIntoView.bringIntoView() }
                        withFrameNanos { }
                        keyboard?.show()
                        view.showIme()
                    }
                }
            },
        decorationBox = { inner ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .bringIntoViewRequester(bringIntoView)
                    .heightIn(min = minHeight)
                    .background(if (enabled) c.surface else c.bgSoft, shape)
                    .border(if (focused && enabled) 1.dp else UiRadius.hairline, edge, shape)
                    .clickable(
                        interactionSource = tapSource,
                        indication = null,
                        enabled = enabled,
                        onClick = {
                            requester.requestFocus()
                            keyboard?.show()
                            view.showIme()
                        },
                    )
                    .padding(horizontal = 12.dp, vertical = if (singleLine) 0.dp else 10.dp),
                verticalAlignment = if (singleLine) Alignment.CenterVertically else Alignment.Top,
            ) {
                Box(
                    Modifier.weight(1f).then(if (singleLine) Modifier.fillMaxHeight() else Modifier),
                    contentAlignment = if (singleLine) Alignment.CenterStart else Alignment.TopStart,
                ) {
                    if (value.isEmpty() && placeholder.isNotEmpty()) {
                        Text(placeholder, color = c.caption, style = style)
                    }
                    Box(Modifier.fillMaxWidth().then(if (singleLine) Modifier.fillMaxHeight() else Modifier)) {
                        inner()
                    }
                }
                trailing?.invoke()
            }
        },
    )
}

/** Hide the IME on the first system/gesture back; leave page/dialog handlers for the next press. */
@Composable
fun KeyboardBackPolicy() {
    val density = LocalDensity.current
    val imeVisible = WindowInsets.ime.getBottom(density) > 0
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val view = LocalView.current
    BackHandler(enabled = imeVisible) {
        focusManager.clearFocus()
        keyboard?.hide()
        view.hideIme()
    }
}

@Composable
fun TopBar(
    title: String? = null,
    subtitle: String? = null,
    onBack: (() -> Unit)? = null,
    actions: @Composable () -> Unit = {},
) {
    val c = LocalXColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .heightIn(min = 56.dp)
            .padding(horizontal = 8.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onBack != null) {
            com.xgrass.chat.ui.components.XInlineIconButton(
                icon = Icons.Outlined.ArrowBack,
                contentDescription = "返回",
                onClick = onBack,
                iconSize = 20.dp,
                visualSize = 40.dp,
            )
        }
        if (title != null) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (subtitle != null) Text(subtitle, style = MaterialTheme.typography.bodySmall, color = c.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        } else Spacer(Modifier.weight(1f))
        actions()
    }
}

fun symbolTextStyle(fontSize: TextUnit, color: Color) = TextStyle(
    color = color,
    fontSize = fontSize,
    lineHeight = fontSize,
    platformStyle = PlatformTextStyle(includeFontPadding = false),
    lineHeightStyle = LineHeightStyle(
        alignment = LineHeightStyle.Alignment.Center,
        trim = LineHeightStyle.Trim.Both,
    ),
)

@Composable
fun CenteredGlyph(
    glyph: String,
    color: Color,
    fontSize: TextUnit,
    modifier: Modifier = Modifier,
) {
    Box(modifier, contentAlignment = Alignment.Center) {
        Text(glyph, style = symbolTextStyle(fontSize, color), maxLines = 1)
    }
}

@Composable
fun GlyphLabel(
    leading: String? = null,
    label: String,
    trailing: String? = null,
    color: Color,
    fontSize: TextUnit,
    fontWeight: FontWeight? = null,
    modifier: Modifier = Modifier,
) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        if (leading != null) {
            CenteredGlyph(leading, color, fontSize)
            Spacer(Modifier.width(4.dp))
        }
        Text(label, color = color, fontSize = fontSize, fontWeight = fontWeight)
        if (trailing != null) {
            Spacer(Modifier.width(4.dp))
            CenteredGlyph(trailing, color, fontSize)
        }
    }
}

@Composable
fun InfixGlyph(
    before: String,
    glyph: String,
    after: String,
    color: Color,
    fontSize: TextUnit,
    fontWeight: FontWeight? = null,
    modifier: Modifier = Modifier,
    textDecoration: TextDecoration? = null,
) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Text(before, color = color, fontSize = fontSize, fontWeight = fontWeight, textDecoration = textDecoration)
        Spacer(Modifier.width(4.dp))
        CenteredGlyph(glyph, color, fontSize)
        Spacer(Modifier.width(4.dp))
        Text(after, color = color, fontSize = fontSize, fontWeight = fontWeight, textDecoration = textDecoration)
    }
}

@Composable
fun IconAction(text: String, onClick: () -> Unit, contentDescription: String, enabled: Boolean = true, size: Int = 44) {
    val c = LocalXColors.current
    Box(
        modifier = Modifier
            .size(size.dp)
            .clickable(enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        CenteredGlyph(text, color = if (enabled) c.text else c.tertiary, fontSize = 22.sp)
    }
}

@Composable
fun SectionSwitchRow(
    title: String,
    hint: String? = null,
    checked: Boolean,
    enabled: Boolean = true,
    icon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    tint: Int = 0,
    onCheckedChange: (Boolean) -> Unit,
) {
    val c = LocalXColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = if (hint == null) 52.dp else 64.dp)
            .clickable(enabled = enabled, role = androidx.compose.ui.semantics.Role.Switch) { onCheckedChange(!checked) }
            .padding(start = 16.dp, end = 16.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            com.xgrass.chat.ui.components.SettingsIcon(icon = icon, tint = tint, danger = false)
        }
        Column(Modifier.weight(1f).padding(start = if (icon != null) 12.dp else 0.dp)) {
            Text(
                title,
                color = if (enabled) c.text else c.tertiary,
                style = XType.base(15f, 1.4f, FontWeight.Normal),
            )
            if (hint != null) {
                Spacer(Modifier.height(1.dp))
                Text(hint, style = XType.caption(), color = c.tertiary)
            }
        }
        Spacer(Modifier.width(8.dp))
        XSwitch(checked = checked, onCheckedChange = onCheckedChange, enabled = enabled)
    }
}

@Composable
fun XSwitch(checked: Boolean, onCheckedChange: (Boolean) -> Unit, enabled: Boolean = true) {
    val c = LocalXColors.current
    val track = when {
        !enabled -> c.surfaceStrong
        checked -> c.primary
        else -> c.borderStrong
    }
    Box(
        modifier = Modifier
            .size(48.dp)
            .clickable(enabled = enabled, role = androidx.compose.ui.semantics.Role.Switch) { onCheckedChange(!checked) },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .width(42.dp)
                .height(24.dp)
                .background(track, RoundedCornerShape(12.dp))
                .padding(2.dp),
            contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
        ) {
            Box(Modifier.size(20.dp).background((if (checked) c.primaryForeground else Color.White).copy(alpha = if (enabled) 1f else 0.7f), RoundedCornerShape(10.dp)))
        }
    }
}

@Composable
fun SettingsRow(
    title: String,
    value: String? = null,
    enabled: Boolean = true,
    leading: String? = null,
    danger: Boolean = false,
    onClick: (() -> Unit)? = null,
    subtitle: String? = null,
    icon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    tint: Int = 0,
    tintedIcon: Boolean = true,
    trailing: (@Composable () -> Unit)? = null,
) {
    val c = LocalXColors.current
    val hasValue = !value.isNullOrEmpty()
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = if (subtitle == null) 52.dp else 64.dp)
            .clickable(enabled = enabled && onClick != null, role = androidx.compose.ui.semantics.Role.Button) { onClick?.invoke() }
            .padding(
                start = 16.dp,
                end = when {
                    trailing != null || onClick != null -> 12.dp
                    else -> 16.dp
                },
                top = 6.dp,
                bottom = 6.dp,
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (leading != null) {
            Text(leading, color = c.tertiary, modifier = Modifier.width(28.dp))
        }
        if (icon != null) {
            com.xgrass.chat.ui.components.SettingsIcon(icon = icon, tint = tint, danger = danger, tinted = tintedIcon)
        }
        Column(
            Modifier
                .weight(1f)
                .padding(start = if (icon != null) 12.dp else 0.dp),
        ) {
            Text(
                title,
                color = if (!enabled) c.tertiary else if (danger) c.red else c.text,
                style = XType.base(15f, 1.4f, FontWeight.Normal),
            )
            if (subtitle != null) {
                Spacer(Modifier.height(1.dp))
                Text(subtitle, style = XType.caption(), color = c.tertiary)
            }
        }
        if (hasValue) {
            Spacer(Modifier.width(12.dp))
            Text(
                value.orEmpty(),
                color = c.secondary,
                style = XType.body(),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 150.dp),
                textAlign = TextAlign.End,
            )
        }
        if (trailing != null) {
            Spacer(Modifier.width(8.dp))
            trailing()
        }
        if (onClick != null && trailing == null) {
            Spacer(Modifier.width(4.dp))
            androidx.compose.material3.Icon(
                Icons.Outlined.ChevronRight,
                contentDescription = null,
                tint = c.tertiary,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
fun DividerLine() {
    val c = LocalXColors.current
    Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
}

@Composable
fun Pill(text: String, color: Color, bg: Color) {
    Box(Modifier.background(bg, RoundedCornerShape(999.dp)).padding(horizontal = 8.dp, vertical = 3.dp)) {
        Text(text, color = color, fontSize = 11.sp, lineHeight = 15.sp, maxLines = 1, fontWeight = FontWeight.Medium)
    }
}

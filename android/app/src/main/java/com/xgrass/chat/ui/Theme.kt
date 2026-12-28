package com.xgrass.chat.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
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
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.PaletteId

/**
 * Semantic color tokens resolved from the Orca light/dark canvas mirrored in
 * the Web `styles.css`. Palette presets were retired: every PaletteId maps to
 * the single neutral canvas. Legacy names (`muted`, `inputBg`, `danger`,
 * `warn`) are derived aliases so existing call sites keep compiling.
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

/** Palette presets are retired; every id resolves to the single Orca canvas. */
fun paletteTokens(dark: Boolean, palette: PaletteId): PaletteTokens = orcaTokens(dark)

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
val LocalXFontScale = staticCompositionLocalOf { 1f }

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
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
    val scale = state.fontSize.coerceIn(12, 20) / UiMetrics.chatTextSize
    val typography = MaterialTheme.typography.copy(
        headlineLarge = XType.base(26f * scale, 1.3f, FontWeight.SemiBold).copy(color = colors.text),
        headlineMedium = XType.base(22f * scale, 1.3f, FontWeight.SemiBold).copy(color = colors.text),
        headlineSmall = XType.title20(scale).copy(color = colors.text),
        titleLarge = XType.title18(scale).copy(color = colors.text),
        titleMedium = XType.title16(scale).copy(color = colors.text),
        titleSmall = XType.title14(scale).copy(color = colors.text),
        bodyLarge = XType.chatBody(scale).copy(color = colors.text),
        bodyMedium = XType.body(scale).copy(color = colors.text),
        bodySmall = XType.caption(scale).copy(color = colors.tertiary),
        labelLarge = XType.base(14f * scale, 1.4f, FontWeight.SemiBold).copy(color = colors.text, letterSpacing = 0.1.sp),
        labelMedium = XType.base(12f * scale, 1.35f, FontWeight.SemiBold).copy(color = colors.text, letterSpacing = 0.2.sp),
        labelSmall = XType.micro(scale).copy(color = colors.tertiary, letterSpacing = 0.2.sp),
    )
    CompositionLocalProvider(LocalXColors provides colors, LocalAppLocale provides state.locale, LocalXFontScale provides scale) {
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
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val scope = rememberCoroutineScope()
    val bringIntoView = remember { BringIntoViewRequester() }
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
            keyboardType = if (password && !showPassword) KeyboardType.Password else keyboardType,
            imeAction = resolvedIme,
        ),
        keyboardActions = keyboardActions,
        modifier = modifier
            .then(if (focusRequester != null) Modifier.focusRequester(focusRequester) else Modifier)
            .onFocusChanged { state ->
                focused = state.isFocused
                onFocusChanged?.invoke(state.isFocused)
                if (state.isFocused) {
                    scope.launch {
                        withFrameNanos { }
                        delay(120)
                        runCatching { bringIntoView.bringIntoView() }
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
                    .padding(horizontal = 12.dp, vertical = if (singleLine) 0.dp else 10.dp),
                verticalAlignment = if (singleLine) Alignment.CenterVertically else Alignment.Top,
            ) {
                Box(Modifier.weight(1f), contentAlignment = if (singleLine) Alignment.CenterStart else Alignment.TopStart) {
                    if (value.isEmpty() && placeholder.isNotEmpty()) {
                        Text(placeholder, color = c.caption, style = style)
                    }
                    inner()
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
    BackHandler(enabled = imeVisible) {
        focusManager.clearFocus()
        keyboard?.hide()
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

package com.xgrass.chat.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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

data class XColors(
    val bg: Color,
    val surface: Color,
    val text: Color,
    val muted: Color,
    val bubble: Color,
    val border: Color,
    val inputBg: Color,
    val brand: Color,
    val blue: Color,
    val blueSoft: Color,
    val danger: Color,
    val dangerSoft: Color,
    val warn: Color,
    val codeBg: Color,
    val overlay: Color,
    val dark: Boolean,
)

private data class Swatch(val canvas: String, val card: String, val accent: String)

private fun paletteSwatch(id: PaletteId, dark: Boolean): Swatch = when (id) {
    PaletteId.Neutral -> if (dark) Swatch("#1b1d21", "#2a2b2f", "#f1f2f4") else Swatch("#f1f1f3", "#ffffff", "#333333")
    PaletteId.Warm -> if (dark) Swatch("#221b15", "#342a22", "#eee3d2") else Swatch("#f6efdf", "#fffcf4", "#7a5330")
    PaletteId.Forest -> if (dark) Swatch("#171f18", "#253027", "#cfe5d1") else Swatch("#e9efe4", "#fbfdf8", "#3f6b47")
    PaletteId.Ocean -> if (dark) Swatch("#131e23", "#212f35", "#c6e4ef") else Swatch("#e4eef2", "#fafdfe", "#2f6473")
    PaletteId.Dusk -> if (dark) Swatch("#211a20", "#332931", "#ecd6e9") else Swatch("#f2e9ee", "#fdf9fb", "#7c4a62")
    PaletteId.Graphite -> if (dark) Swatch("#171b20", "#262c33", "#ecf1f5") else Swatch("#e7eaef", "#fafbfc", "#3c4658")
}

private fun colorOf(hex: String): Color = Color(android.graphics.Color.parseColor(hex))

fun buildColors(dark: Boolean, palette: PaletteId): XColors {
    val sw = paletteSwatch(palette, dark)
    if (dark) {
        return XColors(
            bg = if (palette == PaletteId.Neutral) Color(0xFF151517) else colorOf(sw.canvas),
            surface = colorOf(sw.card),
            text = Color(0xFFF4F5F7),
            muted = Color(0xFF9AA0A8),
            bubble = Color(0xFF2A2B2F),
            border = Color(0xFF303035),
            inputBg = Color(0xFF202124),
            brand = colorOf(BrandPaths.GREEN),
            blue = Color(0xFF7AAAFF),
            blueSoft = Color(0xFF243247),
            danger = Color(0xFFF87171),
            dangerSoft = Color(0xFF3A2022),
            warn = Color(0xFFFBBF24),
            codeBg = Color(0xFF1B1C20),
            overlay = Color(0xCC000000),
            dark = true,
        )
    }
    return XColors(
        bg = if (palette == PaletteId.Neutral) Color.White else colorOf(sw.canvas),
        surface = colorOf(sw.card),
        text = Color(0xFF0F1115),
        muted = Color(0xFF6B7280),
        bubble = Color(0xFFF1F3F5),
        border = Color(0xFFE9ECF2),
        inputBg = Color.White,
        brand = colorOf(BrandPaths.GREEN),
        blue = Color(0xFF4176E6),
        blueSoft = Color(0xFFEAF1FF),
        danger = Color(0xFFDC2626),
        dangerSoft = Color(0xFFFEE2E2),
        warn = Color(0xFFB45309),
        codeBg = Color(0xFFF6F7F9),
        overlay = Color(0x80000000),
        dark = false,
    )
}

val LocalXColors = staticCompositionLocalOf { buildColors(false, PaletteId.Neutral) }
val LocalAppLocale = staticCompositionLocalOf { "zh" }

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
        primary = colors.blue, onPrimary = colors.bg, background = colors.bg, onBackground = colors.text,
        surface = colors.surface, onSurface = colors.text, outline = colors.border, error = colors.danger,
    ) else lightColorScheme(
        primary = colors.blue, onPrimary = Color.White, background = colors.bg, onBackground = colors.text,
        surface = colors.surface, onSurface = colors.text, outline = colors.border, error = colors.danger,
    )
    val scale = state.fontSize.coerceIn(12, 20) / 14f
    val typography = MaterialTheme.typography.copy(
        bodyLarge = TextStyle(fontSize = (15 * scale).sp, lineHeight = (22 * scale).sp, color = colors.text),
        bodyMedium = TextStyle(fontSize = (14 * scale).sp, lineHeight = (21 * scale).sp, color = colors.text),
        bodySmall = TextStyle(fontSize = (12 * scale).sp, lineHeight = (17 * scale).sp, color = colors.muted),
        titleMedium = TextStyle(fontSize = (16 * scale).sp, lineHeight = (22 * scale).sp, fontWeight = FontWeight.SemiBold, color = colors.text),
        titleLarge = TextStyle(fontSize = (20 * scale).sp, lineHeight = (26 * scale).sp, fontWeight = FontWeight.SemiBold, color = colors.text),
        labelLarge = TextStyle(fontSize = (14 * scale).sp, lineHeight = (18 * scale).sp, fontWeight = FontWeight.Medium, color = colors.text),
    )
    CompositionLocalProvider(LocalXColors provides colors, LocalAppLocale provides state.locale) {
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
    val bg = when {
        !enabled -> c.border
        danger -> c.dangerSoft
        primary -> c.blue
        else -> Color.Transparent
    }
    val fg = when {
        !enabled -> c.muted
        danger -> c.danger
        primary -> if (c.dark) c.bg else Color.White
        else -> c.text
    }
    Box(
        modifier = modifier
            .heightIn(min = 44.dp)
            .background(bg, RoundedCornerShape(10.dp))
            .then(if (!primary && !danger) Modifier.border(1.dp, c.border, RoundedCornerShape(10.dp)) else Modifier)
            .clickable(enabled = enabled, onClick = onClick)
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
    imeAction: ImeAction = ImeAction.Done,
    onImeAction: (() -> Unit)? = null,
    minHeight: Dp = 46.dp,
    textStyle: TextStyle? = null,
) {
    val c = LocalXColors.current
    val style = textStyle ?: MaterialTheme.typography.bodyMedium
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        enabled = enabled,
        singleLine = singleLine,
        textStyle = style.copy(color = c.text),
        cursorBrush = SolidColor(c.blue),
        visualTransformation = if (password && !showPassword) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = KeyboardOptions(keyboardType = if (password && !showPassword) KeyboardType.Password else keyboardType, imeAction = imeAction),
        keyboardActions = KeyboardActions(onDone = { onImeAction?.invoke() }, onSend = { onImeAction?.invoke() }, onGo = { onImeAction?.invoke() }),
        modifier = modifier,
        decorationBox = { inner ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = minHeight)
                    .background(c.inputBg, RoundedCornerShape(10.dp))
                    .border(1.dp, c.border, RoundedCornerShape(10.dp))
                    .padding(horizontal = 12.dp, vertical = if (singleLine) 0.dp else 10.dp),
                verticalAlignment = if (singleLine) Alignment.CenterVertically else Alignment.Top,
            ) {
                Box(Modifier.weight(1f), contentAlignment = if (singleLine) Alignment.CenterStart else Alignment.TopStart) {
                    if (value.isEmpty() && placeholder.isNotEmpty()) {
                        Text(placeholder, color = c.muted, style = style)
                    }
                    inner()
                }
                trailing?.invoke()
            }
        },
    )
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
            .height(56.dp)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onBack != null) {
            IconAction("‹", onBack, contentDescription = "返回")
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
        CenteredGlyph(text, color = if (enabled) c.text else c.muted, fontSize = 22.sp)
    }
}

@Composable
fun SectionSwitchRow(
    title: String,
    hint: String? = null,
    checked: Boolean,
    enabled: Boolean = true,
    onCheckedChange: (Boolean) -> Unit,
) {
    val c = LocalXColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled) { onCheckedChange(!checked) }
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            if (hint != null) Text(hint, style = MaterialTheme.typography.bodySmall, color = c.muted)
        }
        XSwitch(checked = checked, onCheckedChange = onCheckedChange, enabled = enabled)
    }
}

@Composable
fun XSwitch(checked: Boolean, onCheckedChange: (Boolean) -> Unit, enabled: Boolean = true) {
    val c = LocalXColors.current
    Box(
        modifier = Modifier
            .width(44.dp)
            .height(26.dp)
            .background(if (checked) c.brand else c.border, RoundedCornerShape(13.dp))
            .clickable(enabled = enabled) { onCheckedChange(!checked) }
            .padding(3.dp),
        contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(Modifier.size(20.dp).background(Color.White, RoundedCornerShape(10.dp)))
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
) {
    val c = LocalXColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled && onClick != null) { onClick?.invoke() }
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (leading != null) {
            Text(leading, color = c.muted, modifier = Modifier.width(28.dp))
        }
        Text(
            title,
            color = if (danger) c.danger else if (enabled) c.text else c.muted,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f),
        )
        if (!value.isNullOrEmpty()) {
            Text(
                value, color = c.muted, style = MaterialTheme.typography.bodyMedium,
                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.width(180.dp), textAlign = TextAlign.End,
            )
        }
        if (onClick != null) {
            Spacer(Modifier.width(6.dp))
            CenteredGlyph("›", color = c.muted, fontSize = 20.sp)
        }
    }
}

@Composable
fun DividerLine() {
    val c = LocalXColors.current
    Box(Modifier.fillMaxWidth().height(1.dp).background(c.border))
}

@Composable
fun Pill(text: String, color: Color, bg: Color) {
    Box(Modifier.background(bg, RoundedCornerShape(999.dp)).padding(horizontal = 8.dp, vertical = 2.dp)) {
        Text(text, color = color, fontSize = 11.sp, maxLines = 1)
    }
}

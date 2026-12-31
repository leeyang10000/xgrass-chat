import SwiftUI
import UIKit

struct XColors {
    let bg: Color
    let bgSoft: Color
    let surface: Color
    let surfaceStrong: Color
    let text: Color
    let secondary: Color
    let tertiary: Color
    let caption: Color
    let border: Color
    let borderStrong: Color
    let hover: Color
    let bubble: Color
    let blue: Color
    let blueStrong: Color
    let blueSoft: Color
    let blueBorder: Color
    let green: Color
    let amber: Color
    let red: Color
    let codeBg: Color
    let overlay: Color
    let chatCanvas: Color
    let composerBg: Color
    let composerFocusBorder: Color
    let dark: Bool
    let brand: Color

    static let current = XTheme.colors(dark: false, palette: .neutral)
    var danger: Color { red }
    var muted: Color { secondary }
    var inputBg: Color { surface }
    var warn: Color { amber }
    var primary: Color { dark ? XTheme.color("#E5E5E5") : XTheme.color("#171717") }
    var primaryForeground: Color { dark ? XTheme.color("#171717") : XTheme.color("#FAFAFA") }
    var onDanger: Color { dark ? XTheme.color("#450A0A") : .white }
    var ring: Color { dark ? XTheme.color("#737373") : XTheme.color("#A1A1A1") }
    /// Doubao-like user bubble: saturated blue with white text in both themes.
    var userBubble: Color { XTheme.color("#1368EF") }
    var userBubbleForeground: Color { .white }
    /// 1px `--composer-border`.
    var composerBorder: Color {
        text.opacity(UiMetrics.composerBorderAlpha(dark: dark))
    }
}

struct PaletteTokens {
    var bg: String, bgSoft: String, surface: String, surfaceStrong: String
    var text: String, secondary: String, tertiary: String, caption: String
    var border: String, borderStrong: String, hover: String, bubble: String
    var blue: String, blueStrong: String, blueSoft: String, blueBorder: String
    var green: String, amber: String, red: String, codeBg: String, overlay: String
}

enum XTheme {
    static func color(_ hex: String) -> Color {
        Color(uiColor: uiColor(hex))
    }

    static func uiColor(_ hex: String) -> UIColor {
        var raw = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        if raw.count == 8 {
            let hexValue = UInt64(raw, radix: 16) ?? 0xFF000000
            return UIColor(red: CGFloat((hexValue >> 16) & 0xFF) / 255,
                           green: CGFloat((hexValue >> 8) & 0xFF) / 255,
                           blue: CGFloat(hexValue & 0xFF) / 255,
                           alpha: CGFloat((hexValue >> 24) & 0xFF) / 255)
        }
        if raw.count == 6 {
            let value = UInt64(raw, radix: 16) ?? 0
            return UIColor(red: CGFloat((value >> 16) & 0xFF) / 255,
                           green: CGFloat((value >> 8) & 0xFF) / 255,
                           blue: CGFloat(value & 0xFF) / 255, alpha: 1)
        }
        return .label
    }

    static func neutral(dark: Bool) -> PaletteTokens {
        dark ? PaletteTokens(
            bg: "#0A0A0A", bgSoft: "#171717", surface: "#171717", surfaceStrong: "#262626",
            text: "#F0F0F0", secondary: "#ACACAC", tertiary: "#ACACAC", caption: "#8F8F8F",
            border: "#12FFFFFF", borderStrong: "#24FFFFFF", hover: "#404040", bubble: "#2C2C2C",
            blue: "#4493F8", blueStrong: "#85C7FF", blueSoft: "#214493F8", blueBorder: "#574493F8",
            green: "#86EFAC", amber: "#EAB308", red: "#FF6568", codeBg: "#1E1E1E", overlay: "#AD000000")
            : PaletteTokens(
            bg: "#FFFFFF", bgSoft: "#FAFAFA", surface: "#FFFFFF", surfaceStrong: "#F5F5F5",
            text: "#0A0A0A", secondary: "#696969", tertiary: "#696969", caption: "#919191",
            border: "#E5E5E5", borderStrong: "#D4D4D4", hover: "#F5F5F5", bubble: "#F0F0F0",
            blue: "#0969DA", blueStrong: "#054A9E", blueSoft: "#1C0969DA", blueBorder: "#4D0969DA",
            green: "#147638", amber: "#CA8A04", red: "#E40014", codeBg: "#F6F6F6", overlay: "#8C000000")
    }

    private static let lightOverrides: [PaletteId: [String: String]] = [
        .warm: ["bg": "#F6EFDF", "bg-soft": "#F1E8D6", "surface": "#FFFCF4", "surface-strong": "#EDE1CC",
                "text": "#251D14", "secondary": "#6C5A45", "tertiary": "#8A7863", "caption": "#A4937C",
                "border": "#E6DBC7", "border-strong": "#D9CCB4", "hover": "#EFE4CF", "bubble": "#E9E2D3",
                "blue": "#8A5A2B", "blue-strong": "#6F4520", "blue-soft": "#F3E6D1", "blue-border": "#DDC7A3",
                "code-bg": "#F5EEDF"],
        .forest: ["bg": "#E9EFE4", "bg-soft": "#E2EAD9", "surface": "#FBFDF8", "surface-strong": "#D8E4CE",
                  "text": "#16201A", "secondary": "#4F6054", "tertiary": "#718076", "caption": "#8B998F",
                  "border": "#D8E2CF", "border-strong": "#C6D4BB", "hover": "#DFE8D6", "bubble": "#DCE3D8",
                  "blue": "#3F6B47", "blue-strong": "#315438", "blue-soft": "#E2EFDF", "blue-border": "#BCD3B9",
                  "code-bg": "#EEF3E9"],
        .ocean: ["bg": "#E4EEF2", "bg-soft": "#DCE9EE", "surface": "#FAFDFE", "surface-strong": "#D3E4EA",
                 "text": "#102026", "secondary": "#47616A", "tertiary": "#6B838C", "caption": "#869BA3",
                 "border": "#D2E0E6", "border-strong": "#BFD2DA", "hover": "#D9E7EC", "bubble": "#D7E2E6",
                 "blue": "#2F6473", "blue-strong": "#244F5B", "blue-soft": "#DCEEF4", "blue-border": "#B4D3DE",
                 "code-bg": "#EBF2F5"],
        .dusk: ["bg": "#F2E9EE", "bg-soft": "#EBDFE6", "surface": "#FDF9FB", "surface-strong": "#E4D3DD",
                "text": "#241820", "secondary": "#65505C", "tertiary": "#826D79", "caption": "#998793",
                "border": "#E3D5DD", "border-strong": "#D2C0CB", "hover": "#E9DCE4", "bubble": "#E6DCE2",
                "blue": "#7C4A62", "blue-strong": "#633A4E", "blue-soft": "#F4E3EC", "blue-border": "#DFBFD0",
                "code-bg": "#F5EDF2"],
        .graphite: ["bg": "#E7EAEF", "bg-soft": "#DFE4EA", "surface": "#FAFBFC", "surface-strong": "#D6DDE6",
                    "text": "#141A22", "secondary": "#4C5966", "tertiary": "#6C7987", "caption": "#87939F",
                    "border": "#D7DDE4", "border-strong": "#C4CDD8", "hover": "#DCE2E9", "bubble": "#DADEE3",
                    "blue": "#3C4658", "blue-strong": "#2E3746", "blue-soft": "#E2E8EF", "blue-border": "#C2CCD9",
                    "code-bg": "#EEF1F5"],
    ]

    private static let darkOverrides: [PaletteId: [String: String]] = [
        .warm: ["bg": "#221B15", "bg-soft": "#2A2119", "surface": "#2B221A", "surface-strong": "#3A2E22",
                "text": "#F2E9DC", "secondary": "#B8A891", "tertiary": "#A08F79", "caption": "#857663",
                "border": "#3B2F24", "border-strong": "#4A3C2D", "hover": "#31271E", "bubble": "#403932",
                "blue": "#E0B07A", "blue-strong": "#EFC593", "blue-soft": "#3A2B1C", "blue-border": "#5A452C",
                "code-bg": "#2D241B"],
        .forest: ["bg": "#171F18", "bg-soft": "#1D261D", "surface": "#1D271E", "surface-strong": "#2A362C",
                  "text": "#E8F0E8", "secondary": "#A7B8A9", "tertiary": "#87988A", "caption": "#74867A",
                  "border": "#2B362D", "border-strong": "#3A483B", "hover": "#222D24", "bubble": "#353D36",
                  "blue": "#9ECBA4", "blue-strong": "#B6DDB9", "blue-soft": "#223528", "blue-border": "#36533C",
                  "code-bg": "#20291F"],
        .ocean: ["bg": "#131E23", "bg-soft": "#18252B", "surface": "#18262C", "surface-strong": "#22323A",
                 "text": "#E5F0F4", "secondary": "#A2B8C0", "tertiary": "#8298A1", "caption": "#70868F",
                 "border": "#26363D", "border-strong": "#324750", "hover": "#1D2C32", "bubble": "#323C41",
                 "blue": "#8CC8DC", "blue-strong": "#A9DBEA", "blue-soft": "#16303A", "blue-border": "#2B4A56",
                 "code-bg": "#1A262B"],
        .dusk: ["bg": "#211A20", "bg-soft": "#281F26", "surface": "#281F26", "surface-strong": "#382C34",
                "text": "#F2E8F0", "secondary": "#BDA9B7", "tertiary": "#9C8996", "caption": "#857281",
                "border": "#362B33", "border-strong": "#493A45", "hover": "#2D242B", "bubble": "#3F383E",
                "blue": "#DDA6C6", "blue-strong": "#ECC0D8", "blue-soft": "#35212F", "blue-border": "#533349",
                "code-bg": "#2B2229"],
        .graphite: ["bg": "#171B20", "bg-soft": "#1D2329", "surface": "#1D232A", "surface-strong": "#2A323C",
                    "text": "#E9EEF4", "secondary": "#A7B2C0", "tertiary": "#8793A2", "caption": "#727F8E",
                    "border": "#2A323B", "border-strong": "#374252", "hover": "#222932", "bubble": "#363A3F",
                    "blue": "#9DB4D4", "blue-strong": "#B8CBE6", "blue-soft": "#1E2A3A", "blue-border": "#34465E",
                    "code-bg": "#1F262E"],
    ]

    /// Palette overlays mirror ui/src/styles.css html[data-palette]; --primary
    /// and the semantic state colours stay Orca in every palette.
    static func tokens(dark: Bool, palette: PaletteId) -> PaletteTokens {
        var base = neutral(dark: dark)
        guard let o = (dark ? darkOverrides : lightOverrides)[palette] else { return base }
        func pick(_ key: String, _ fallback: String) -> String { o[key] ?? fallback }
        base.bg = pick("bg", base.bg); base.bgSoft = pick("bg-soft", base.bgSoft)
        base.surface = pick("surface", base.surface); base.surfaceStrong = pick("surface-strong", base.surfaceStrong)
        base.text = pick("text", base.text); base.secondary = pick("secondary", base.secondary)
        base.tertiary = pick("tertiary", base.tertiary); base.caption = pick("caption", base.caption)
        base.border = pick("border", base.border); base.borderStrong = pick("border-strong", base.borderStrong)
        base.hover = pick("hover", base.hover); base.bubble = pick("bubble", base.bubble)
        base.blue = pick("blue", base.blue); base.blueStrong = pick("blue-strong", base.blueStrong)
        base.blueSoft = pick("blue-soft", base.blueSoft); base.blueBorder = pick("blue-border", base.blueBorder)
        base.green = pick("green", base.green); base.amber = pick("amber", base.amber)
        base.red = pick("red", base.red); base.codeBg = pick("code-bg", base.codeBg)
        return base
    }

    /// Locally bundled Geist for chrome; chat body stays on the system UI font.
    static func chromeFont(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        let name: String
        switch weight {
        case .bold: name = "Geist-Bold"
        case .semibold: name = "Geist-SemiBold"
        case .medium: name = "Geist-Medium"
        default: name = "Geist-Regular"
        }
        return Font.custom(name, size: size)
    }

    static func chromeUIFont(_ size: CGFloat, weight: UIFont.Weight = .regular) -> UIFont {
        let name: String
        switch weight {
        case .bold: name = "Geist-Bold"
        case .semibold: name = "Geist-SemiBold"
        case .medium: name = "Geist-Medium"
        default: name = "Geist-Regular"
        }
        return UIFont(name: name, size: size) ?? .systemFont(ofSize: size, weight: weight)
    }

    static func colors(dark: Bool, palette: PaletteId) -> XColors {
        let t = tokens(dark: dark, palette: palette)
        let bg = uiColor(t.bg)
        let text = uiColor(t.text)
        let canvas = bg.mixed(with: text, amount: UiMetrics.chatCanvasMix(dark: dark))
        let composer = canvas.mixed(with: text, amount: UiMetrics.composerMix(dark: dark))
        let composerBorder = text.withAlphaComponent(UiMetrics.composerBorderAlpha(dark: dark))
        let focusBorder = uiColor(t.green).mixed(with: composerBorder, amount: 1 - UiMetrics.composerFocusGreenMix)
        return XColors(bg: color(t.bg), bgSoft: color(t.bgSoft), surface: color(t.surface),
                       surfaceStrong: color(t.surfaceStrong), text: color(t.text), secondary: color(t.secondary),
                       tertiary: color(t.tertiary), caption: color(t.caption), border: color(t.border),
                       borderStrong: color(t.borderStrong), hover: color(t.hover), bubble: color(t.bubble),
                       blue: color(t.blue), blueStrong: color(t.blueStrong), blueSoft: color(t.blueSoft),
                       blueBorder: color(t.blueBorder), green: color(t.green), amber: color(t.amber),
                       red: color(t.red), codeBg: color(t.codeBg), overlay: color(t.overlay),
                       chatCanvas: Color(uiColor: canvas), composerBg: Color(uiColor: composer),
                       composerFocusBorder: Color(uiColor: focusBorder),
                       dark: dark, brand: color("#07C160"))
    }
}

private struct XColorsKey: EnvironmentKey {
    static let defaultValue = XTheme.colors(dark: false, palette: .neutral)
}
private struct XFontScaleKey: EnvironmentKey {
    static let defaultValue: CGFloat = 1.0
}
private struct XChatFontScaleKey: EnvironmentKey {
    static let defaultValue: CGFloat = 1.0
}
private struct XLocaleKey: EnvironmentKey {
    static let defaultValue: String = "zh"
}
private struct XPresentationPolicyKey: EnvironmentKey {
    static let defaultValue = PresentationPolicy.default
}

extension EnvironmentValues {
    var xColors: XColors {
        get { self[XColorsKey.self] }
        set { self[XColorsKey.self] = newValue }
    }
    /// Chrome font scale: host font size (12–20, default 13) / 13.
    var xFontScale: CGFloat {
        get { self[XFontScaleKey.self] }
        set { self[XFontScaleKey.self] = newValue }
    }
    /// Transcript font scale: chat font size / `UiMetrics.chatTextSize` (Doubao-like 16).
    var xChatFontScale: CGFloat {
        get { self[XChatFontScaleKey.self] }
        set { self[XChatFontScaleKey.self] = newValue }
    }
    var xLocale: String {
        get { self[XLocaleKey.self] }
        set { self[XLocaleKey.self] = newValue }
    }
    var xPresentationPolicy: PresentationPolicy {
        get { self[XPresentationPolicyKey.self] }
        set { self[XPresentationPolicyKey.self] = newValue }
    }
}

extension View {
    func xFont(_ size: CGFloat, weight: Font.Weight = .regular, lineRatio: CGFloat = 1.5) -> some View {
        modifier(XFontModifier(size: size, weight: weight, lineRatio: lineRatio))
    }
    func xSurface(_ colors: XColors, radius: CGFloat = UiRadius.md, strong: Bool = false) -> some View {
        self.background(colors.surface)
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous)
                .stroke(strong ? colors.borderStrong : colors.border, lineWidth: strong ? 1 : 0.5))
    }
}

struct XFontModifier: ViewModifier {
    @Environment(\.xFontScale) private var scale
    let size: CGFloat
    let weight: Font.Weight
    let lineRatio: CGFloat

    func body(content: Content) -> some View {
        content.font(XTheme.chromeFont(size * scale, weight: weight))
            .lineSpacing(max(0, size * scale * (lineRatio - 1.2)))
    }
}

enum PaletteResolver {
    static func isDark(mode: ThemeMode, system: ColorScheme) -> Bool {
        switch mode {
        case .system: return system == .dark
        case .light: return false
        case .dark: return true
        }
    }
}

struct LoginGridBackground: View {
    @Environment(\.xColors) private var c

    static let cell: CGFloat = 28

    private var fill: Color { c.bg }
    private var line: Color { c.text.opacity(c.dark ? 0.10 : 0.08) }

    var body: some View {
        Canvas { context, size in
            let step = Self.cell
            var path = Path()
            var x: CGFloat = 0
            while x <= size.width + 0.5 {
                path.move(to: CGPoint(x: x, y: 0))
                path.addLine(to: CGPoint(x: x, y: size.height))
                x += step
            }
            var y: CGFloat = 0
            while y <= size.height + 0.5 {
                path.move(to: CGPoint(x: 0, y: y))
                path.addLine(to: CGPoint(x: size.width, y: y))
                y += step
            }
            context.stroke(path, with: .color(line), lineWidth: 1)
        }
        .background(fill)
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

enum ConnectionPanelMetrics {
    static let maxWidth: CGFloat = 420
    static let radius: CGFloat = 16
    static let gatePadding: CGFloat = 24
}

/// Centered login card matching web `.connection-panel` on the grid gate.
struct ConnectionPanelHost<Content: View>: View {
    var alignment: HorizontalAlignment = .center
    @ViewBuilder var content: () -> Content
    @Environment(\.xColors) private var c

    var body: some View {
        GeometryReader { geo in
            ScrollView {
                content()
                    .frame(maxWidth: .infinity, alignment: Alignment(horizontal: alignment, vertical: .top))
                    .padding(.horizontal, 22)
                    .padding(.top, 24)
                    .padding(.bottom, 20)
                    .frame(maxWidth: ConnectionPanelMetrics.maxWidth, alignment: .top)
                    .background { chrome }
                    .padding(ConnectionPanelMetrics.gatePadding)
                    .frame(maxWidth: .infinity)
                    .frame(minHeight: geo.size.height, alignment: .center)
            }
            .scrollDismissesKeyboard(.never)
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
        }
    }

    private var chrome: some View {
        let shape = RoundedRectangle(cornerRadius: ConnectionPanelMetrics.radius, style: .continuous)
        return shape
            .fill(c.surface)
            .overlay(shape.stroke(c.borderStrong, lineWidth: 1))
            .shadow(color: Color.black.opacity(c.dark ? 0 : 0.04), radius: 2, y: 1)
    }
}

extension UIColor {
    /// sRGB mix matching CSS `color-mix(in srgb, other amount, self)`.
    func mixed(with other: UIColor, amount: CGFloat) -> UIColor {
        let t = min(1, max(0, amount))
        var r1: CGFloat = 0, g1: CGFloat = 0, b1: CGFloat = 0, a1: CGFloat = 0
        var r2: CGFloat = 0, g2: CGFloat = 0, b2: CGFloat = 0, a2: CGFloat = 0
        getRed(&r1, green: &g1, blue: &b1, alpha: &a1)
        other.getRed(&r2, green: &g2, blue: &b2, alpha: &a2)
        return UIColor(red: r1 + (r2 - r1) * t,
                       green: g1 + (g2 - g1) * t,
                       blue: b1 + (b2 - b1) * t,
                       alpha: a1 + (a2 - a1) * t)
    }
}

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
    let dark: Bool
    let brand: Color

    static let current = XTheme.colors(dark: false, palette: .neutral)
    var danger: Color { red }
    var muted: Color { secondary }
    var inputBg: Color { surface }
    var warn: Color { amber }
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
            bg: "#151517", bgSoft: "#1C1D1F", surface: "#202124", surfaceStrong: "#2A2B2F",
            text: "#F4F5F7", secondary: "#A8ADB5", tertiary: "#8A8F98", caption: "#737983",
            border: "#2B2D31", borderStrong: "#373A40", hover: "#27292D", bubble: "#2A2B2F",
            blue: "#7AAAFF", blueStrong: "#9ABBFF", blueSoft: "#1D293F", blueBorder: "#334A74",
            green: "#4ED17E", amber: "#F7AD31", red: "#FF7A7A", codeBg: "#24262A", overlay: "#CC000000")
            : PaletteTokens(
            bg: "#FFFFFF", bgSoft: "#F6F7F9", surface: "#FFFFFF", surfaceStrong: "#F1F3F5",
            text: "#0F1115", secondary: "#61666B", tertiary: "#81858C", caption: "#9AA0A8",
            border: "#E9ECF2", borderStrong: "#DCE1E9", hover: "#F3F5F8", bubble: "#F1F3F5",
            blue: "#4176E6", blueStrong: "#2F63D4", blueSoft: "#EDF3FE", blueBorder: "#C9DAF9",
            green: "#22C55E", amber: "#DD8629", red: "#E5484D", codeBg: "#F5F6F8", overlay: "#73090B0F")
    }

    private static let lightOverrides: [PaletteId: [String: String]] = [
        .warm: ["bg": "#F6EFDF", "bg-soft": "#F1E8D6", "surface": "#FFFCF4", "surface-strong": "#EDE1CC",
                "text": "#251D14", "secondary": "#6C5A45", "tertiary": "#8A7863", "caption": "#A4937C",
                "border": "#E6DBC7", "border-strong": "#D9CCB4", "hover": "#EFE4CF", "bubble": "#F0E6D2",
                "blue": "#8A5A2B", "blue-strong": "#6F4520", "blue-soft": "#F3E6D1", "blue-border": "#DDC7A3",
                "code-bg": "#F5EEDF"],
        .forest: ["bg": "#E9EFE4", "bg-soft": "#E2EAD9", "surface": "#FBFDF8", "surface-strong": "#D8E4CE",
                  "text": "#16201A", "secondary": "#4F6054", "tertiary": "#718076", "caption": "#8B998F",
                  "border": "#D8E2CF", "border-strong": "#C6D4BB", "hover": "#DFE8D6", "bubble": "#E2EAD9",
                  "blue": "#3F6B47", "blue-strong": "#315438", "blue-soft": "#E2EFDF", "blue-border": "#BCD3B9",
                  "code-bg": "#EEF3E9"],
        .ocean: ["bg": "#E4EEF2", "bg-soft": "#DCE9EE", "surface": "#FAFDFE", "surface-strong": "#D3E4EA",
                 "text": "#102026", "secondary": "#47616A", "tertiary": "#6B838C", "caption": "#869BA3",
                 "border": "#D2E0E6", "border-strong": "#BFD2DA", "hover": "#D9E7EC", "bubble": "#DCE9EE",
                 "blue": "#2F6473", "blue-strong": "#244F5B", "blue-soft": "#DCEEF4", "blue-border": "#B4D3DE",
                 "code-bg": "#EBF2F5"],
        .dusk: ["bg": "#F2E9EE", "bg-soft": "#EBDFE6", "surface": "#FDF9FB", "surface-strong": "#E4D3DD",
                "text": "#241820", "secondary": "#65505C", "tertiary": "#826D79", "caption": "#998793",
                "border": "#E3D5DD", "border-strong": "#D2C0CB", "hover": "#E9DCE4", "bubble": "#EBDFE6",
                "blue": "#7C4A62", "blue-strong": "#633A4E", "blue-soft": "#F4E3EC", "blue-border": "#DFBFD0",
                "code-bg": "#F5EDF2"],
        .graphite: ["bg": "#E7EAEF", "bg-soft": "#DFE4EA", "surface": "#FAFBFC", "surface-strong": "#D6DDE6",
                    "text": "#141A22", "secondary": "#4C5966", "tertiary": "#6C7987", "caption": "#87939F",
                    "border": "#D7DDE4", "border-strong": "#C4CDD8", "hover": "#DCE2E9", "bubble": "#DFE4EA",
                    "blue": "#3C4658", "blue-strong": "#2E3746", "blue-soft": "#E2E8EF", "blue-border": "#C2CCD9",
                    "code-bg": "#EEF1F5"],
    ]

    private static let darkOverrides: [PaletteId: [String: String]] = [
        .warm: ["bg": "#221B15", "bg-soft": "#2A2119", "surface": "#2B221A", "surface-strong": "#3A2E22",
                "text": "#F2E9DC", "secondary": "#B8A891", "tertiary": "#A08F79", "caption": "#857663",
                "border": "#3B2F24", "border-strong": "#4A3C2D", "hover": "#31271E", "bubble": "#33291F",
                "blue": "#E0B07A", "blue-strong": "#EFC593", "blue-soft": "#3A2B1C", "blue-border": "#5A452C",
                "code-bg": "#2D241B"],
        .forest: ["bg": "#171F18", "bg-soft": "#1D261D", "surface": "#1D271E", "surface-strong": "#2A362C",
                  "text": "#E8F0E8", "secondary": "#A7B8A9", "tertiary": "#87988A", "caption": "#74867A",
                  "border": "#2B362D", "border-strong": "#3A483B", "hover": "#222D24", "bubble": "#253027",
                  "blue": "#9ECBA4", "blue-strong": "#B6DDB9", "blue-soft": "#223528", "blue-border": "#36533C",
                  "code-bg": "#20291F"],
        .ocean: ["bg": "#131E23", "bg-soft": "#18252B", "surface": "#18262C", "surface-strong": "#22323A",
                 "text": "#E5F0F4", "secondary": "#A2B8C0", "tertiary": "#8298A1", "caption": "#70868F",
                 "border": "#26363D", "border-strong": "#324750", "hover": "#1D2C32", "bubble": "#212F35",
                 "blue": "#8CC8DC", "blue-strong": "#A9DBEA", "blue-soft": "#16303A", "blue-border": "#2B4A56",
                 "code-bg": "#1A262B"],
        .dusk: ["bg": "#211A20", "bg-soft": "#281F26", "surface": "#281F26", "surface-strong": "#382C34",
                "text": "#F2E8F0", "secondary": "#BDA9B7", "tertiary": "#9C8996", "caption": "#857281",
                "border": "#362B33", "border-strong": "#493A45", "hover": "#2D242B", "bubble": "#332931",
                "blue": "#DDA6C6", "blue-strong": "#ECC0D8", "blue-soft": "#35212F", "blue-border": "#533349",
                "code-bg": "#2B2229"],
        .graphite: ["bg": "#171B20", "bg-soft": "#1D2329", "surface": "#1D232A", "surface-strong": "#2A323C",
                    "text": "#E9EEF4", "secondary": "#A7B2C0", "tertiary": "#8793A2", "caption": "#727F8E",
                    "border": "#2A323B", "border-strong": "#374252", "hover": "#222932", "bubble": "#262C33",
                    "blue": "#9DB4D4", "blue-strong": "#B8CBE6", "blue-soft": "#1E2A3A", "blue-border": "#34465E",
                    "code-bg": "#1F262E"],
    ]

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

    static func colors(dark: Bool, palette: PaletteId) -> XColors {
        let t = tokens(dark: dark, palette: palette)
        return XColors(bg: color(t.bg), bgSoft: color(t.bgSoft), surface: color(t.surface),
                       surfaceStrong: color(t.surfaceStrong), text: color(t.text), secondary: color(t.secondary),
                       tertiary: color(t.tertiary), caption: color(t.caption), border: color(t.border),
                       borderStrong: color(t.borderStrong), hover: color(t.hover), bubble: color(t.bubble),
                       blue: color(t.blue), blueStrong: color(t.blueStrong), blueSoft: color(t.blueSoft),
                       blueBorder: color(t.blueBorder), green: color(t.green), amber: color(t.amber),
                       red: color(t.red), codeBg: color(t.codeBg), overlay: color(t.overlay), dark: dark,
                       brand: color("#07C160"))
    }
}

private struct XColorsKey: EnvironmentKey {
    static let defaultValue = XTheme.colors(dark: false, palette: .neutral)
}
private struct XFontScaleKey: EnvironmentKey {
    static let defaultValue: CGFloat = 1.0
}
private struct XLocaleKey: EnvironmentKey {
    static let defaultValue: String = "zh"
}

extension EnvironmentValues {
    var xColors: XColors {
        get { self[XColorsKey.self] }
        set { self[XColorsKey.self] = newValue }
    }
    var xFontScale: CGFloat {
        get { self[XFontScaleKey.self] }
        set { self[XFontScaleKey.self] = newValue }
    }
    var xLocale: String {
        get { self[XLocaleKey.self] }
        set { self[XLocaleKey.self] = newValue }
    }
}

extension View {
    func xFont(_ size: CGFloat, weight: Font.Weight = .regular, lineRatio: CGFloat = 1.5) -> some View {
        modifier(XFontModifier(size: size, weight: weight, lineRatio: lineRatio))
    }
    func xSurface(_ colors: XColors, radius: CGFloat = 14, strong: Bool = false) -> some View {
        self.background(colors.surface)
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous)
                .stroke(strong ? colors.borderStrong : colors.border, lineWidth: 0.5))
    }
}

struct XFontModifier: ViewModifier {
    @Environment(\.xFontScale) private var scale
    let size: CGFloat
    let weight: Font.Weight
    let lineRatio: CGFloat

    func body(content: Content) -> some View {
        content.font(.system(size: size * scale, weight: weight))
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

/// Login/connection gate background matching web `.connection-gate`:
/// harness ink fill plus a 28pt square grid, ignoring canvas palettes.
struct LoginGridBackground: View {
    var dark: Bool

    static let cell: CGFloat = 28

    private var fill: Color { dark ? XTheme.color("#151517") : Color.white }
    private var line: Color { dark ? Color.white.opacity(0.10) : Color.black.opacity(0.08) }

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
            .scrollDismissesKeyboard(.interactively)
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
        }
    }

    private var chrome: some View {
        let shape = RoundedRectangle(cornerRadius: ConnectionPanelMetrics.radius, style: .continuous)
        let fill = c.dark ? XTheme.color("#151517") : Color.white
        let border = c.dark ? Color.white.opacity(0.20) : Color.black.opacity(0.16)
        let shadow = c.dark
            ? Color.black.opacity(0.32)
            : Color(red: 17 / 255, green: 24 / 255, blue: 39 / 255).opacity(0.06)
        return shape
            .fill(fill.opacity(0.92))
            .background(.ultraThinMaterial, in: shape)
            .overlay(shape.stroke(border, lineWidth: 1))
            .shadow(color: shadow, radius: 12, x: 0, y: 8)
    }
}

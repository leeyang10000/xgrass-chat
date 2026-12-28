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
    var primary: Color { dark ? XTheme.color("#E5E5E5") : XTheme.color("#171717") }
    var primaryForeground: Color { dark ? XTheme.color("#171717") : XTheme.color("#FAFAFA") }
    var onDanger: Color { dark ? XTheme.color("#450A0A") : .white }
    var ring: Color { dark ? XTheme.color("#737373") : XTheme.color("#A1A1A1") }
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

    /// Palette presets are retired; every id resolves to the single Orca canvas.
    static func tokens(dark: Bool, palette: PaletteId) -> PaletteTokens {
        neutral(dark: dark)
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
            .scrollDismissesKeyboard(.immediately)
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

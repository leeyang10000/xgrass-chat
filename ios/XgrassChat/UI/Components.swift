import SwiftUI
import UIKit

struct XButton: View {
    enum Kind { case primary, secondary, danger }
    let text: String
    var kind: Kind = .primary
    var enabled: Bool = true
    var fullWidth: Bool = false
    let action: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        Button(action: action) {
            Text(text)
                .font(.system(size: 14 * scale, weight: .semibold))
                .lineLimit(1)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: 44)
                .background(background)
                .foregroundStyle(foreground)
                .clipShape(RoundedRectangle(cornerRadius: UiRadius.sm, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: UiRadius.sm, style: .continuous)
                    .stroke(border, lineWidth: 0.5))
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.55)
    }

    private var background: Color {
        guard enabled else { return c.surfaceStrong }
        switch kind {
        case .primary: return c.primary
        case .secondary: return .clear
        case .danger: return c.red.opacity(0.12)
        }
    }
    private var foreground: Color {
        guard enabled else { return c.caption }
        switch kind {
        case .primary: return c.primaryForeground
        case .secondary: return c.text
        case .danger: return c.red
        }
    }
    private var border: Color {
        switch kind {
        case .primary: return .clear
        case .secondary: return c.borderStrong
        case .danger: return c.red.opacity(0.3)
        }
    }
}

struct XIconButton: View {
    let systemName: String
    var label: String = ""
    var size: CGFloat = 44
    var tint: Color? = nil
    let action: () -> Void
    @Environment(\.xColors) private var c
    var body: some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 18, weight: .medium))
                .foregroundStyle(tint ?? c.text)
                .frame(width: size, height: size)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label.isEmpty ? systemName : label)
    }
}

struct XBanner: View {
    enum Kind { case info, warn, error, success }
    let text: String
    var kind: Kind = .info
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: icon).font(.system(size: 13 * scale, weight: .semibold)).foregroundStyle(color)
            Text(text).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .background(color.opacity(0.1))
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.sm, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.sm, style: .continuous).stroke(color.opacity(0.25), lineWidth: 0.5))
    }
    private var icon: String {
        switch kind { case .info: return "info.circle"; case .warn: return "exclamationmark.triangle"; case .error: return "xmark.octagon"; case .success: return "checkmark.circle" }
    }
    private var color: Color {
        switch kind { case .info: return c.blue; case .warn: return c.amber; case .error: return c.red; case .success: return c.green }
    }
}

struct XGroupTitle: View {
    let text: String
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        Text(text)
            .font(.system(size: 12 * scale, weight: .semibold))
            .foregroundStyle(c.tertiary)
            .padding(.horizontal, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct XCard<Content: View>: View {
    var padding: CGFloat = 14
    @ViewBuilder var content: Content
    @Environment(\.xColors) private var c
    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(c.surface)
            .clipShape(RoundedRectangle(cornerRadius: UiRadius.lg, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: UiRadius.lg, style: .continuous).stroke(c.border, lineWidth: 0.5))
    }
}

struct XFieldLabel: View {
    let text: String
    var hint: String? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(text).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
            if let hint { Text(hint).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct XTextField: View {
    let placeholder: String
    @Binding var text: String
    var secure: Bool = false
    var keyboard: UIKeyboardType = .default
    var autocapitalization: TextInputAutocapitalization = .never
    var axis: Axis = .horizontal
    var lineLimit: ClosedRange<Int> = 1...1
    var enabled: Bool = true
    var submitLabel: SubmitLabel = .done
    var onSubmit: (() -> Void)? = nil
    var textContentType: UITextContentType? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @State private var reveal = false
    @FocusState private var focused: Bool

    var body: some View {
        field
            .font(.system(size: 14 * scale))
            .foregroundStyle(c.text)
            .focused($focused)
            .keyboardType(secure && !reveal ? .default : keyboard)
            .textInputAutocapitalization(autocapitalization)
            .autocorrectionDisabled()
            .textContentType(textContentType)
            .submitLabel(submitLabel)
            .onSubmit { onSubmit?() }
            .disabled(!enabled)
            .padding(.leading, 12)
            .padding(.trailing, secure ? 44 : 12)
            .padding(.vertical, axis == .vertical ? 8 : 0)
            .frame(minHeight: 46, alignment: .leading)
            .contentShape(Rectangle())
            .background(c.bgSoft)
            .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
            .overlay(alignment: .trailing) {
                if secure {
                    Button { reveal.toggle() } label: {
                        Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(c.tertiary)
                            .frame(width: 36, height: 36)
                    }
                    .buttonStyle(.plain)
                    .padding(.trailing, 6)
                    .accessibilityLabel(reveal ? "隐藏" : "显示")
                }
            }
            .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous)
                .stroke(focused && enabled ? c.ring : c.borderStrong, lineWidth: focused && enabled ? 1 : 0.5))
    }

    @ViewBuilder
    private var field: some View {
        if secure && !reveal {
            SecureField(placeholder, text: $text)
        } else if axis == .vertical {
            TextField(placeholder, text: $text, axis: .vertical).lineLimit(lineLimit)
        } else {
            TextField(placeholder, text: $text)
        }
    }
}

struct XSettingRow<Trailing: View>: View {
    let title: String
    var subtitle: String? = nil
    var icon: String? = nil
    @ViewBuilder var trailing: Trailing
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        HStack(spacing: 12) {
            if let icon {
                Image(systemName: icon)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(c.blue)
                    .frame(width: 32, height: 32)
                    .background(c.blueSoft)
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 15 * scale, weight: .medium)).foregroundStyle(c.text)
                if let subtitle {
                    Text(subtitle).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 8)
            trailing
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(minHeight: subtitle == nil ? UiMetrics.settingsRowMinHeight : UiMetrics.settingsRowTwoLine)
    }
}

struct XSettingRowSimple: View {
    let title: String
    var subtitle: String? = nil
    var icon: String? = nil
    var value: String? = nil
    var chevron: Bool = false
    var action: (() -> Void)? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        let content = XSettingRow(title: title, subtitle: subtitle, icon: icon) {
            HStack(spacing: 6) {
                if let value {
                    Text(value).font(.system(size: 13 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                }
                if chevron { Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(c.caption) }
            }
        }
        if let action {
            Button(action: action) { content }.buttonStyle(.plain)
        } else { content }
    }
}

struct XDivider: View {
    @Environment(\.xColors) private var c
    var body: some View { Rectangle().fill(c.border).frame(height: 0.5).padding(.leading, 14) }
}

struct XDialogShell<Content: View, Actions: View>: View {
    let title: String
    var onDismiss: (() -> Void)? = nil
    @ViewBuilder var content: Content
    @ViewBuilder var actions: Actions
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text(title).font(.system(size: 18 * scale, weight: .semibold)).foregroundStyle(c.text)
                    content
                }
                .padding(20)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 520)
            Divider().overlay(c.border)
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                actions
            }
            .padding(14)
        }
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.xl, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.xl, style: .continuous).stroke(c.borderStrong, lineWidth: 0.5))
        .padding(.horizontal, 18)
        .shadow(color: .black.opacity(0.25), radius: 30, y: 12)
    }
}

struct XScreenHeader: View {
    let title: String
    var subtitle: String? = nil
    var onBack: (() -> Void)? = nil
    var trailing: AnyView? = nil
    var fillBackground: Bool = true
    var titleLineLimit: Int? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        HStack(spacing: 6) {
            if let onBack {
                XIconButton(systemName: "chevron.left", label: "返回", action: onBack)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 17 * scale, weight: .semibold)).foregroundStyle(c.text)
                    .lineLimit(titleLineLimit)
                if let subtitle, !subtitle.isEmpty {
                    Text(subtitle).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                }
            }
            Spacer(minLength: 6)
            if let trailing { trailing }
        }
        .padding(.horizontal, onBack == nil ? 16 : 4)
        .frame(minHeight: 52)
        .background(fillBackground ? c.bg : Color.clear)
    }
}

struct XToggleRow: View {
    let title: String
    var subtitle: String? = nil
    let isOn: Binding<Bool>
    var enabled: Bool = true
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        XSettingRow(title: title, subtitle: subtitle) {
            Toggle(title, isOn: isOn)
                .labelsHidden()
                .tint(c.primary)
                .disabled(!enabled)
        }
    }
}

struct XSelectRow: View {
    let label: String
    var hint: String? = nil
    let options: [(String, String)]
    let value: String
    var enabled: Bool = true
    let onSelect: (String) -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @State private var picking = false
    @State private var draft = ""

    private var currentLabel: String {
        options.first { $0.0 == value }?.1 ?? value
    }

    var body: some View {
        Button {
            guard enabled else { return }
            draft = value
            picking = true
        } label: {
            HStack(alignment: .center, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(label).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                    if let hint {
                        Text(hint)
                            .font(.system(size: 12 * scale))
                            .foregroundStyle(c.tertiary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Text(currentLabel)
                    .font(.system(size: 14 * scale))
                    .foregroundStyle(c.secondary)
                    .lineLimit(1)
                Image(systemName: "chevron.right")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(c.caption)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.55)
        .accessibilityLabel(label)
        .accessibilityValue(currentLabel)
        .sheet(isPresented: $picking) {
            VStack(spacing: 0) {
                HStack {
                    Button(locale == "en" ? "Cancel" : "取消") { picking = false }
                        .foregroundStyle(c.secondary)
                    Spacer()
                    Button(locale == "en" ? "Done" : "确定") {
                        if draft != value { onSelect(draft) }
                        picking = false
                    }
                    .fontWeight(.semibold)
                    .foregroundStyle(c.blue)
                }
                .font(.system(size: 16 * scale))
                .padding(.horizontal, 16)
                .frame(height: 48)
                Picker("", selection: $draft) {
                    ForEach(options, id: \.0) { item in
                        Text(item.1).tag(item.0)
                    }
                }
                .pickerStyle(.wheel)
                .labelsHidden()
            }
            .background(c.surface)
            .presentationDetents([.height(280)])
            .presentationDragIndicator(.hidden)
        }
    }
}

struct LoadingPane: View {
    var text: String = "正在加载…"
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        HStack(spacing: 10) {
            ProgressView().tint(c.blue)
            Text(text).font(.system(size: 13 * scale)).foregroundStyle(c.tertiary)
        }
        .frame(maxWidth: .infinity, minHeight: 120)
    }
}

struct ContentUnavailableViewSimple: View {
    let icon: String
    let title: String
    var subtitle: String? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        VStack(spacing: 10) {
            Image(systemName: icon).font(.system(size: 30)).foregroundStyle(c.caption)
            Text(title).font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
            if let subtitle {
                Text(subtitle).font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    .multilineTextAlignment(.center)
            }
        }
        .padding(28)
        .frame(maxWidth: .infinity)
    }
}

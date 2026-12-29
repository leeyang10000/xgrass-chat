import Foundation
import Combine
import SwiftUI
import UIKit

@MainActor
final class AppearanceController: ObservableObject {
    @Published var state: AppearanceState

    private let store: SecureStore

    init(store: SecureStore) {
        self.store = store
        let snap = store.snapshot().prefs
        state = AppearanceState(
            theme: ThemeMode(rawValue: snap["appearance_theme"] ?? "") ?? AppearanceDefaults.theme,
            palette: PaletteId.fromWire(snap["appearance_palette"]),
            locale: snap["locale"] ?? AppearanceDefaults.locale,
            fontSize: min(20, max(12, Int(snap["font_size"] ?? "") ?? AppearanceDefaults.fontSize)),
            chatFontSize: AppearanceDefaults.normalizeChatFontSize(Int(snap["chat_font_size"] ?? "")))
    }

    func setTheme(_ value: ThemeMode) { state.theme = value; persist("appearance_theme", value.rawValue) }
    func setPalette(_ value: PaletteId) { state.palette = value; persist("appearance_palette", value.rawValue) }
    func setLocale(_ value: String) { state.locale = value; persist("locale", value) }
    func setFontSize(_ value: Int) {
        let clamped = min(20, max(12, value))
        state.fontSize = clamped
        persist("font_size", "\(clamped)")
    }
    func setChatFontSize(_ value: Int) {
        let normalized = AppearanceDefaults.normalizeChatFontSize(value)
        state.chatFontSize = normalized
        persist("chat_font_size", "\(normalized)")
    }

    func boolPref(_ key: String, _ fallback: Bool) -> Bool {
        guard let raw = store.snapshot().prefs[key] else { return fallback }
        return raw == "1" || raw == "true"
    }

    func stringPref(_ key: String, _ fallback: String) -> String {
        store.snapshot().prefs[key] ?? fallback
    }

    func setStringPref(_ key: String, _ value: String) { persist(key, value) }
    func setBoolPref(_ key: String, _ value: Bool) { persist(key, value ? "1" : "0") }

    private func persist(_ key: String, _ value: String) {
        store.setPref(key, value)
    }
}

/// Window snapshot used for the 450ms circular appearance reveal.
@MainActor
final class ThemeRevealController: ObservableObject {
    @Published var snapshot: UIImage?
    @Published var origin: CGPoint = .zero
    @Published var progress: CGFloat = 0
    private var token = UUID()

    /// Capture the current window frame before committing a theme/palette change
    /// and clear a growing circle over it from `point` (window coordinates).
    func capture(from point: CGPoint? = nil) {
        guard !UIAccessibility.isReduceMotionEnabled else { return }
        guard let window = UIApplication.shared.connectedScenes
            .compactMap({ $0 as? UIWindowScene })
            .flatMap({ $0.windows })
            .first(where: { $0.isKeyWindow }) ?? UIApplication.shared.connectedScenes
            .compactMap({ $0 as? UIWindowScene })
            .flatMap({ $0.windows })
            .first
        else { return }
        let renderer = UIGraphicsImageRenderer(bounds: window.bounds)
        let image = renderer.image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: false)
        }
        snapshot = image
        origin = point ?? CGPoint(x: window.bounds.midX, y: window.bounds.midY)
        progress = 0
        let id = UUID()
        token = id
        DispatchQueue.main.async {
            withAnimation(.easeInOut(duration: 0.45)) { self.progress = 1 }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                if self.token == id { self.snapshot = nil }
            }
        }
    }
}

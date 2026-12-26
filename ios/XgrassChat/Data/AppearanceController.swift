import Foundation
import Combine

@MainActor
final class AppearanceController: ObservableObject {
    @Published var state: AppearanceState

    private let store: SecureStore
    private let defaults = AppearanceDefaults.self

    init(store: SecureStore) {
        self.store = store
        let snap = store.snapshot().prefs
        state = AppearanceState(
            theme: ThemeMode(rawValue: snap["appearance_theme"] ?? "") ?? .system,
            palette: PaletteId(rawValue: snap["appearance_palette"] ?? "") ?? .neutral,
            locale: snap["locale"] ?? AppearanceDefaults.locale,
            fontSize: min(20, max(12, Int(snap["font_size"] ?? "") ?? 14)))
    }

    func setTheme(_ value: ThemeMode) { state.theme = value; persist("appearance_theme", value.rawValue) }
    func setPalette(_ value: PaletteId) { state.palette = value; persist("appearance_palette", value.rawValue) }
    func setLocale(_ value: String) { state.locale = value; persist("locale", value) }
    func setFontSize(_ value: Int) {
        let clamped = min(20, max(12, value))
        state.fontSize = clamped
        persist("font_size", "\(clamped)")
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

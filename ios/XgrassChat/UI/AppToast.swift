import SwiftUI

enum AppToastKind: Equatable {
    case success, error, info, loading
}

struct AppToastItem: Identifiable, Equatable {
    let id: Int
    var kind: AppToastKind
    var text: String
}

@MainActor
final class AppToastCenter: ObservableObject {
    static let shared = AppToastCenter()

    @Published private(set) var items: [AppToastItem] = []
    private var nextId = 1
    private var dismissers: [Int: Task<Void, Never>] = [:]

    @discardableResult
    func show(_ kind: AppToastKind, _ text: String, duration: TimeInterval? = nil) -> Int {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return 0 }
        let id = nextId
        nextId += 1
        items.append(AppToastItem(id: id, kind: kind, text: trimmed))
        if items.count > 3 { items.removeFirst(items.count - 3) }
        let wait = duration ?? (kind == .loading ? 0 : 2.4)
        scheduleDismiss(id, after: wait)
        return id
    }

    func loading(_ text: String) -> Int { show(.loading, text, duration: 0) }
    func success(_ text: String) { show(.success, text) }
    func error(_ text: String) { show(.error, text, duration: 4) }
    func info(_ text: String) { show(.info, text) }

    func update(_ id: Int, kind: AppToastKind, text: String) {
        guard let index = items.firstIndex(where: { $0.id == id }) else {
            show(kind, text)
            return
        }
        items[index].kind = kind
        items[index].text = text
        scheduleDismiss(id, after: kind == .loading ? 0 : 2.4)
    }

    func dismiss(_ id: Int) {
        dismissers[id]?.cancel()
        dismissers[id] = nil
        items.removeAll { $0.id == id }
    }

    private func scheduleDismiss(_ id: Int, after wait: TimeInterval) {
        dismissers[id]?.cancel()
        guard wait > 0 else { return }
        dismissers[id] = Task {
            try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
            guard !Task.isCancelled else { return }
            dismiss(id)
        }
    }
}

struct AppToastHost: View {
    @ObservedObject private var center = AppToastCenter.shared
    @Environment(\.xColors) private var c
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 8) {
            ForEach(center.items) { item in
                HStack(alignment: .top, spacing: 8) {
                    toastIcon(item.kind)
                    Text(item.text)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(c.secondary)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background(c.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .stroke(item.kind == .error ? c.red.opacity(0.28) : c.border, lineWidth: 1)
                )
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(item.kind == .loading ? .updatesFrequently : [])
            }
        }
        .frame(maxWidth: 360)
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .ignoresSafeArea(.keyboard)
        .allowsHitTesting(false)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: center.items)
    }

    @ViewBuilder
    private func toastIcon(_ kind: AppToastKind) -> some View {
        switch kind {
        case .loading:
            ProgressView()
                .controlSize(.small)
                .tint(c.blue)
                .frame(width: 16, height: 16)
                .padding(.top, 1)
        case .success:
            Image(systemName: "checkmark.circle").font(.system(size: 15, weight: .semibold)).foregroundStyle(c.green)
        case .error:
            Image(systemName: "exclamationmark.circle").font(.system(size: 15, weight: .semibold)).foregroundStyle(c.red)
        case .info:
            Image(systemName: "info.circle").font(.system(size: 15, weight: .semibold)).foregroundStyle(c.blue)
        }
    }
}

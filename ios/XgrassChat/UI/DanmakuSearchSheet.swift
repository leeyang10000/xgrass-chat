import SwiftUI

struct DanmakuToggleIcon: View {
    var on: Bool

    var body: some View {
        Canvas { context, size in
            func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
                CGPoint(x: x / 24 * size.width, y: y / 24 * size.height)
            }
            var tv = Path()
            tv.addRoundedRect(
                in: CGRect(x: 3.5 / 24 * size.width, y: 5 / 24 * size.height,
                           width: 17 / 24 * size.width, height: 12.5 / 24 * size.height),
                cornerSize: CGSize(width: 2 / 24 * size.width, height: 2 / 24 * size.height)
            )
            context.stroke(tv, with: .foreground, lineWidth: 1.8)
            var stand = Path()
            stand.move(to: point(8, 20))
            stand.addLine(to: point(16, 20))
            context.stroke(stand, with: .foreground, style: StrokeStyle(lineWidth: 1.8, lineCap: .round))
            if on {
                for line in [(7.0, 9.2, 14.0), (7.0, 12.2, 17.0), (7.0, 15.2, 12.5)] {
                    var path = Path()
                    path.move(to: point(line.0, line.1))
                    path.addLine(to: point(line.2, line.1))
                    context.stroke(path, with: .foreground, style: StrokeStyle(lineWidth: 1.6, lineCap: .round))
                }
            } else {
                var slash = Path()
                slash.move(to: point(5, 18.5))
                slash.addLine(to: point(19, 5.5))
                context.stroke(slash, with: .foreground, style: StrokeStyle(lineWidth: 1.8, lineCap: .round))
            }
        }
        .frame(width: 18, height: 18)
        .accessibilityHidden(true)
    }
}

struct DanmakuSearchSheet: View {
    @Binding var query: String
    let results: [DanmakuHit]
    let suggestedId: String?
    let status: DanmakuBoxStatus
    let syncingId: String?
    let onSearch: () -> Void
    let onSelect: (DanmakuHit) -> Void
    let onClose: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var en: Bool { locale == "en" }
    private var busy: Bool { status == .searching || status == .syncing }
    private var hint: String {
        switch status {
        case .searching: return en ? "Searching danmaku…" : "正在搜索弹幕…"
        case .syncing: return en ? "Downloading danmaku…" : "正在同步弹幕…"
        case .error: return en ? "Danmaku index is unavailable" : "弹幕索引暂时不可用"
        case .empty: return en ? "No matching danmaku. Try another title." : "没有匹配的弹幕，试试改一下关键词"
        default: return en ? "Fuzzy-search by title" : "按片名模糊搜索"
        }
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    XTextField(
                        placeholder: en ? "Fuzzy-search by title" : "按片名模糊搜索",
                        text: $query,
                        submitLabel: .search,
                        onSubmit: onSearch
                    )
                    XButton(text: en ? "Search" : "搜索", enabled: !busy, action: onSearch)
                }
                Text(hint)
                    .font(.system(size: 12 * scale))
                    .foregroundStyle(c.secondary)
                    .accessibilityAddTraits(.updatesFrequently)
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 4) {
                        ForEach(results) { hit in
                            hitRow(hit)
                        }
                    }
                }
            }
            .padding(16)
            .navigationTitle(en ? "Search danmaku" : "搜索弹幕")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(en ? "Close" : "关闭", action: onClose)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private func hitRow(_ hit: DanmakuHit) -> some View {
        let suggested = hit.id == suggestedId
        let meta = [
            hit.from,
            DanmakuBox.formatSize(hit.size),
            hit.packaged ? (en ? "Pack" : "弹幕包") : "",
        ].filter { !$0.isEmpty }.joined(separator: " · ")
        return Button {
            onSelect(hit)
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(hit.name)
                        .font(.system(size: 13 * scale, weight: .semibold))
                        .foregroundStyle(c.text)
                        .multilineTextAlignment(.leading)
                    if suggested {
                        Text(en ? "Suggested" : "推荐")
                            .font(.system(size: 11 * scale, weight: .semibold))
                            .foregroundStyle(c.blue)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1)
                            .background(c.blueSoft, in: Capsule())
                    }
                    Spacer(minLength: 0)
                }
                Text(syncingId == hit.id ? (en ? "Downloading danmaku…" : "正在同步弹幕…") : meta)
                    .font(.system(size: 12 * scale))
                    .foregroundStyle(c.secondary)
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.horizontal, 8)
            .padding(.vertical, 8)
            .background(suggested ? c.hover : Color.clear, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(.plain)
        .disabled(syncingId != nil)
        .accessibilityLabel(hit.name)
    }
}

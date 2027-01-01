import SwiftUI
import UIKit

struct MessageSelectionActive: PreferenceKey {
    static let defaultValue = false
    static func reduce(value: inout Bool, nextValue: () -> Bool) { value = nextValue() || value }
}

private struct SelectingMessageKey: EnvironmentKey {
    static let defaultValue: Bool? = nil
}

extension EnvironmentValues {
    // Outside a message bubble Markdown keeps its native selection menu.
    var selectingMessage: Bool? {
        get { self[SelectingMessageKey.self] }
        set { self[SelectingMessageKey.self] = newValue }
    }
}

struct MessageRun: TextAttribute {
    let text: String
}

extension Text {
    static func message(_ value: AttributedString, selecting: Bool?) -> Text {
        let text = Text(value)
        return selecting == true ? text.customAttribute(MessageRun(text: String(value.characters))) : text
    }
}

extension View {
    @ViewBuilder
    func nativeSelectionOutsideMessages(_ selecting: Bool?) -> some View {
        if selecting == nil { textSelection(.enabled) } else { self }
    }
}

struct MessageSelectionRequest: Identifiable {
    let id = UUID()
    let messageID: String
    let point: CGPoint?
    var user = false
}

struct MessageSelectionLayout {
    struct Glyph {
        let offset: Int
        let rect: CGRect
    }

    let text: NSString
    let glyphs: [Glyph]

    init(_ layouts: Text.LayoutKey.Value, in proxy: GeometryProxy) {
        var source = ""
        var glyphs: [Glyph] = []
        for item in layouts {
            let runs = item.layout.flatMap { $0 }
            guard let block = runs.lazy.compactMap({ $0[MessageRun.self] }).first,
                  let first = runs.flatMap(\.characterIndices).min() else { continue }
            let origin = proxy[item.origin]
            if !source.isEmpty { source += "\n" }
            let base = source.utf16.count
            source += block.text
            let end = source.utf16.count
            for run in runs {
                let indices = run.characterIndices
                for (slice, index) in zip(run, indices) {
                    let rect = slice.typographicBounds.rect.offsetBy(dx: origin.x, dy: origin.y)
                    let offset = base + first.distance(to: index)
                    if rect.width > 0, offset < end {
                        glyphs.append(Glyph(offset: offset, rect: rect))
                    }
                }
            }
        }
        self.text = source as NSString
        self.glyphs = glyphs
    }

    func nearest(_ point: CGPoint) -> Glyph? {
        func distance(_ glyph: Glyph) -> CGFloat {
            let rect = glyph.rect
            let dx = max(0, rect.minX - point.x, point.x - rect.maxX)
            let dy = max(0, rect.minY - point.y, point.y - rect.maxY)
            return dx + dy * 30
        }
        return glyphs.min { distance($0) < distance($1) }
    }

    static func paragraph(in text: NSString, at offset: Int) -> NSRange {
        var range = text.paragraphRange(for: NSRange(location: offset, length: 0))
        while range.length > 0 && [10, 13].contains(text.character(at: NSMaxRange(range) - 1)) {
            range.length -= 1
        }
        return range
    }

    func lines(in range: NSRange) -> [CGRect] {
        var lines: [CGRect] = []
        for glyph in glyphs where NSLocationInRange(glyph.offset, range) {
            let rect = glyph.rect
            if let last = lines.last, abs(last.midY - rect.midY) < min(last.height, rect.height) * 0.65 {
                lines[lines.count - 1] = last.union(rect)
            } else {
                lines.append(rect)
            }
        }
        return lines
    }
}

struct MessageSelectionOverlay: View {
    let request: MessageSelectionRequest
    let origin: CGPoint
    let layout: MessageSelectionLayout
    let viewport: CGRect
    let dismiss: () -> Void
    @State private var selection: NSRange?
    @GestureState private var dragging = false
    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale
    @ScaledMetric private var labelSize: CGFloat = 14

    private var en: Bool { locale == "en" }

    private var initialRange: NSRange {
        let point = request.point.map { CGPoint(x: $0.x - origin.x, y: $0.y - origin.y) } ?? .zero
        return MessageSelectionLayout.paragraph(in: layout.text, at: layout.nearest(point)?.offset ?? 0)
    }

    var body: some View {
        let range = selection ?? initialRange
        let lines = layout.lines(in: range)
        if let first = lines.first, let last = lines.last, NSMaxRange(range) <= layout.text.length {
            ZStack(alignment: .topLeading) {
                Path { path in
                    for rect in lines { path.addRect(rect.insetBy(dx: 0, dy: -2.5)) }
                }
                .fill((request.user ? c.userBubbleForeground : c.blue).opacity(c.dark ? 0.32 : 0.22))
                .allowsHitTesting(false)
                handle(first, start: true, range: range)
                handle(last, start: false, range: range)
                if !dragging {
                    toolbar(range: range, first: first, last: last)
                }
            }
            .onAppear { selection = range }
            .coordinateSpace(name: "messageSelection")
            .accessibilityAction(.escape, dismiss)
        } else {
            Color.clear.onAppear(perform: dismiss)
        }
    }

    private func handle(_ rect: CGRect, start: Bool, range: NSRange) -> some View {
        let x = start ? rect.minX : rect.maxX
        let y = start ? rect.minY : rect.maxY
        let direction: CGFloat = start ? -1 : 1
        return ZStack {
            Rectangle().frame(width: 2, height: rect.height + 2).offset(y: -direction * rect.height / 2)
            Circle().frame(width: 16, height: 16).offset(y: direction * 7)
        }
        .foregroundStyle(c.blue)
        .frame(width: 44, height: 44)
        .contentShape(Rectangle())
        .gesture(DragGesture(minimumDistance: 0, coordinateSpace: .named("messageSelection"))
            .updating($dragging) { _, active, _ in active = true }
            .onChanged { drag in
                let point = CGPoint(x: drag.location.x, y: drag.location.y - direction * 12)
                guard let glyph = layout.nearest(point) else { return }
                let char = layout.text.rangeOfComposedCharacterSequence(at: glyph.offset)
                let offset = point.x < glyph.rect.midX ? char.location : NSMaxRange(char)
                let lower = start ? offset : range.location
                let upper = start ? NSMaxRange(range) : offset
                if lower < upper { selection = NSRange(location: lower, length: upper - lower) }
            })
        .position(x: x, y: y)
    }

    private func toolbar(range: NSRange, first: CGRect, last: CGRect) -> some View {
        let selected = layout.text.substring(with: range)
        let fontSize = min(18, labelSize)
        let height = 54 + fontSize
        let above = first.minY - 18 - height / 2
        let below = last.maxY + 18 + height / 2
        let preferred = above - height / 2 >= viewport.minY ? above : below
        let center = max(viewport.minY + height / 2, min(preferred, viewport.maxY - height / 2))
        return HStack(spacing: 0) {
            Button {
                UIPasteboard.general.string = selected
                dismiss()
            } label: { action(en ? "Copy" : "复制", "doc.on.doc", fontSize) }
            Button {
                selection = NSRange(location: 0, length: layout.text.length)
            } label: { action(en ? "Select all" : "全选", "checkmark.square", fontSize) }
            ShareLink(item: selected) { action(en ? "Share" : "分享", "arrowshape.turn.up.right", fontSize) }
        }
        .buttonStyle(.plain)
        .foregroundStyle(c.text)
        .padding(.horizontal, 6)
        .frame(height: height)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 15, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 15, style: .continuous).stroke(c.borderStrong, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.16), radius: 12, y: 4)
        .id(range.length == layout.text.length)
        .position(x: viewport.midX, y: center)
        .transaction { $0.animation = nil }
    }

    private func action(_ title: String, _ icon: String, _ size: CGFloat) -> some View {
        VStack(spacing: 5) {
            Image(systemName: icon).font(.system(size: 18, weight: .medium)).frame(height: 22).accessibilityHidden(true)
            Text(title).font(.system(size: size, weight: .medium)).lineLimit(1).minimumScaleFactor(0.75)
        }
        .frame(width: en ? 76 : 60, height: 56)
        .contentShape(Rectangle())
    }
}

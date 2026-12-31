import SwiftUI

private struct FlyingDanmaku: Identifiable, Equatable {
    let id: Int
    let item: DanmakuItem
    let lane: Int
    let born: Date
}

struct DanmakuOverlay: View {
    let items: [DanmakuItem]
    let time: Double
    let playing: Bool
    let enabled: Bool
    let reduceMotion: Bool

    @State private var flying: [FlyingDanmaku] = []
    @State private var lastTime: Double = 0
    @State private var cursor: Int = 0
    @State private var seq: Int = 0
    @State private var laneUntil: [Date] = Array(repeating: .distantPast, count: 8)

    var body: some View {
        TimelineView(.animation(minimumInterval: reduceMotion ? 0.25 : 1 / 30, paused: !playing)) { timeline in
            GeometryReader { geo in
                ZStack(alignment: .topLeading) {
                    ForEach(flying) { row in
                        let age = timeline.date.timeIntervalSince(row.born)
                        danmakuView(row, age: age, size: geo.size)
                    }
                }
            }
        }
        .allowsHitTesting(false)
        .onChange(of: time) { _, next in
            spawn(at: next)
        }
        .onChange(of: enabled) { _, on in
            if !on { flying = [] }
        }
        .onChange(of: items) { _, _ in
            flying = []
            cursor = 0
            lastTime = time
        }
    }

    @ViewBuilder
    private func danmakuView(_ row: FlyingDanmaku, age: Double, size: CGSize) -> some View {
        let color = Color(
            red: Double((row.item.color >> 16) & 0xFF) / 255,
            green: Double((row.item.color >> 8) & 0xFF) / 255,
            blue: Double(row.item.color & 0xFF) / 255
        )
        let label = Text(row.item.text)
            .font(.system(size: 16, weight: .semibold))
            .foregroundStyle(color)
            .shadow(color: .black, radius: 2)
            .lineLimit(1)
        if row.item.mode == "top" {
            label.frame(maxWidth: size.width * 0.8).frame(maxWidth: .infinity, alignment: .top).padding(.top, 18)
        } else if row.item.mode == "bottom" {
            label.frame(maxWidth: size.width * 0.8).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom).padding(.bottom, 72)
        } else {
            let duration = 8.0
            let progress = min(1, max(0, age / duration))
            let x = (1 - progress) * (size.width + 240) - 240
            let y = size.height * (0.08 + Double(row.lane) * 0.07)
            label.offset(x: x, y: y)
        }
    }

    private func spawn(at to: Double) {
        guard enabled else {
            flying = []
            lastTime = to
            return
        }
        if to + 0.35 < lastTime {
            flying = []
            cursor = 0
            laneUntil = Array(repeating: .distantPast, count: 8)
        }
        let from = lastTime
        lastTime = to
        guard to >= from else { return }
        let windowStart = max(from, to - 0.45)
        while cursor < items.count && items[cursor].time < windowStart { cursor += 1 }
        var spawned: [FlyingDanmaku] = []
        let now = Date()
        while cursor < items.count && items[cursor].time <= to {
            let item = items[cursor]
            cursor += 1
            if reduceMotion && item.mode == "scroll" { continue }
            var lane = 0
            if item.mode == "scroll" {
                var best = 0
                var bestAt = Date.distantFuture
                for index in 0..<laneUntil.count {
                    if laneUntil[index] <= now {
                        best = index
                        break
                    }
                    if laneUntil[index] < bestAt {
                        best = index
                        bestAt = laneUntil[index]
                    }
                }
                lane = best
                laneUntil[lane] = now.addingTimeInterval(0.9)
            }
            seq += 1
            spawned.append(FlyingDanmaku(id: seq, item: item, lane: lane, born: now))
            if spawned.count >= 16 { break }
        }
        if !spawned.isEmpty {
            flying = Array((flying + spawned).suffix(48))
        }
        flying.removeAll { row in
            now.timeIntervalSince(row.born) > (row.item.mode == "scroll" ? 8.2 : 4.2)
        }
    }
}

import Foundation
import SwiftUI

enum RelativeTimestamp {
    static func short(_ milliseconds: Int64, now: Date = Date(), locale: String = "zh") -> String {
        guard milliseconds > 0 else { return "" }
        let date = Date(timeIntervalSince1970: Double(milliseconds) / 1000)
        let en = locale == "en"
        let diff = now.timeIntervalSince(date)
        if diff < 60, diff >= -15 { return en ? "Just now" : "刚刚" }

        let calendar = Calendar.current
        let hm = Self.clock(date, seconds: false)
        let dayDiff = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 0
        if dayDiff == 0 { return en ? "Today \(hm)" : "今天 \(hm)" }
        if dayDiff == 1 { return en ? "Yesterday \(hm)" : "昨天 \(hm)" }
        if dayDiff > 1, dayDiff < 7 {
            let weekday = date.formatted(Date.FormatStyle().weekday(.wide).locale(Locale(identifier: en ? "en_US" : "zh_CN")))
            return "\(weekday) \(hm)"
        }
        if calendar.component(.year, from: date) == calendar.component(.year, from: now) {
            if en {
                return "\(date.formatted(Date.FormatStyle().month(.abbreviated).day().locale(Locale(identifier: "en_US")))) \(hm)"
            }
            return "\(calendar.component(.month, from: date))月\(calendar.component(.day, from: date))日 \(hm)"
        }
        if en {
            return "\(Self.ymd(date, dash: true)) \(hm)"
        }
        return "\(calendar.component(.year, from: date))年\(calendar.component(.month, from: date))月\(calendar.component(.day, from: date))日 \(hm)"
    }

    static func exact(_ milliseconds: Int64, locale: String = "zh") -> String {
        guard milliseconds > 0 else { return "" }
        let date = Date(timeIntervalSince1970: Double(milliseconds) / 1000)
        let hms = Self.clock(date, seconds: true)
        if locale == "en" { return "\(Self.ymd(date, dash: true)) \(hms)" }
        let calendar = Calendar.current
        return "\(calendar.component(.year, from: date))年\(calendar.component(.month, from: date))月\(calendar.component(.day, from: date))日 \(hms)"
    }

    private static func clock(_ date: Date, seconds: Bool) -> String {
        let calendar = Calendar.current
        let hour = calendar.component(.hour, from: date)
        let minute = calendar.component(.minute, from: date)
        if !seconds { return String(format: "%02d:%02d", hour, minute) }
        let second = calendar.component(.second, from: date)
        return String(format: "%02d:%02d:%02d", hour, minute, second)
    }

    private static func ymd(_ date: Date, dash: Bool) -> String {
        let calendar = Calendar.current
        let y = calendar.component(.year, from: date)
        let m = calendar.component(.month, from: date)
        let d = calendar.component(.day, from: date)
        if dash { return String(format: "%04d-%02d-%02d", y, m, d) }
        return "\(y)年\(m)月\(d)日"
    }
}

struct TimestampToggle: View {
    let milliseconds: Int64
    var locale: String = "zh"
    @State private var exact = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        let relative = RelativeTimestamp.short(milliseconds, locale: locale)
        let absolute = RelativeTimestamp.exact(milliseconds, locale: locale)
        if relative.isEmpty {
            EmptyView()
        } else {
            Button {
                exact.toggle()
            } label: {
                Text(exact ? absolute : relative)
                    .font(.system(size: 11 * scale))
                    .foregroundStyle(c.tertiary)
                    .padding(.horizontal, 4)
                    .frame(minHeight: 36)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(exact ? absolute : relative)
        }
    }
}

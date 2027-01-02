import SwiftUI

struct HoldSpeakOverlay: View {
    var cancelling: Bool
    var level: Float
    var locale: String
    var reduceMotion: Bool
    var bottomBleed: CGFloat = 0
    @Environment(\.xColors) private var c

    private var hint: String {
        if cancelling {
            return locale == "en" ? "Release to cancel" : "松开取消"
        }
        return locale == "en" ? "Release to send, swipe up to cancel" : "松开发送，上移取消"
    }

    var body: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 36)
            Text(hint)
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(Color.white.opacity(cancelling ? 1 : 0.92))
                .multilineTextAlignment(.center)
                .padding(.horizontal, 24)
                .accessibilityAddTraits(.updatesFrequently)
            Spacer(minLength: 16)
            HoldSpeakWaveform(level: reduceMotion ? 0.35 : level, cancelling: cancelling, reduceMotion: reduceMotion)
                .frame(height: 36)
                .padding(.horizontal, UiMetrics.touchTarget)
                .padding(.bottom, 18 + bottomBleed)
        }
        .frame(maxWidth: .infinity, minHeight: HoldSpeak.overlayHeight + bottomBleed)
        .background {
            UnevenRoundedRectangle(
                topLeadingRadius: 28,
                bottomLeadingRadius: 0,
                bottomTrailingRadius: 0,
                topTrailingRadius: 28,
                style: .continuous
            )
            .fill(
                LinearGradient(
                    stops: cancelling
                        ? [
                            .init(color: c.red.opacity(0.72), location: 0),
                            .init(color: c.red.opacity(0.92), location: 0.45),
                            .init(color: c.red, location: 1),
                        ]
                        : [
                            .init(color: c.bg.opacity(0.78), location: 0),
                            .init(color: c.bg.opacity(0.9), location: 0.32),
                            .init(color: c.blue.opacity(0.96), location: 0.7),
                            .init(color: c.blue, location: 1),
                        ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )
        }
        .allowsHitTesting(false)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(hint)
    }
}

private struct HoldSpeakWaveform: View {
    var level: Float
    var cancelling: Bool
    var reduceMotion: Bool

    var body: some View {
        TimelineView(.animation(minimumInterval: reduceMotion ? 1 : 1.0 / 60.0, paused: reduceMotion)) { context in
            let phase = reduceMotion ? 0.0 : context.date.timeIntervalSinceReferenceDate * 4.2
            Canvas { ctx, size in
                let count = HoldSpeak.barCount(forWidth: Double(size.width))
                let heights = HoldSpeak.barHeights(level: level, count: count, phase: phase)
                let pitch = size.width / CGFloat(max(1, count))
                let barWidth = min(CGFloat(HoldSpeak.barWidth), pitch * 0.58)
                let fill = Color.white.opacity(cancelling ? 0.7 : 0.94)
                for (index, height) in heights.enumerated() {
                    let h = CGFloat(height)
                    let x = CGFloat(index) * pitch + (pitch - barWidth) / 2
                    let y = (size.height - h) / 2
                    let rect = CGRect(x: x, y: y, width: barWidth, height: max(1, h))
                    ctx.fill(
                        Path(roundedRect: rect, cornerRadius: barWidth / 2, style: .continuous),
                        with: .color(fill)
                    )
                }
            }
        }
        .accessibilityHidden(true)
    }
}

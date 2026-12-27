import SwiftUI
import UIKit

/// In-memory thumbs for node-backed images so scrolling does not refetch.
enum AttachmentImageCache {
    static let shared = NSCache<NSString, UIImage>()
}

struct NodeImageThumb: View {
    let path: String
    let name: String
    var size: CGFloat = UiMetrics.userImageThumb
    var load: (String) async -> Data?
    var onTap: () -> Void

    @State private var image: UIImage?
    @State private var failed = false

    var body: some View {
        Button(action: onTap) {
            ZStack {
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(Color.primary.opacity(0.06))
                if let image {
                    Image(uiImage: image)
                        .resizable()
                        .scaledToFill()
                } else if failed {
                    Image(systemName: "photo")
                        .font(.system(size: 22))
                        .foregroundStyle(.secondary)
                } else {
                    ProgressView().scaleEffect(0.8)
                }
            }
            .frame(width: size, height: size)
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(name)
        .task(id: path) { await loadImage() }
    }

    private func loadImage() async {
        if let cached = AttachmentImageCache.shared.object(forKey: path as NSString) {
            image = cached
            return
        }
        guard let data = await load(path), let decoded = UIImage(data: data) else {
            failed = true
            return
        }
        AttachmentImageCache.shared.setObject(decoded, forKey: path as NSString)
        image = decoded
    }
}

struct LocalImageThumb: View {
    let file: PendingAttachment
    var size: CGFloat = UiMetrics.composerImageThumb
    var onTap: () -> Void
    var onRemove: () -> Void

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Button(action: onTap) {
                Group {
                    if let image = UIImage(data: file.data) {
                        Image(uiImage: image).resizable().scaledToFill()
                    } else {
                        Image(systemName: "photo").font(.system(size: 18))
                    }
                }
                .frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            }
            .buttonStyle(.plain)
            Button(action: onRemove) {
                Image(systemName: "xmark.circle.fill")
                    .font(.system(size: 16))
                    .symbolRenderingMode(.palette)
                    .foregroundStyle(.white, Color.black.opacity(0.55))
            }
            .buttonStyle(.plain)
            .offset(x: 4, y: -4)
        }
        .accessibilityLabel(file.name)
    }
}

struct ImageLightboxItem: Identifiable {
    let id = UUID()
    let name: String
    let image: UIImage
}

/// Composes the current pinch/pan onto the last committed transform.
/// Gesture values are always relative to the start of *this* touch, so they
/// must multiply/add the stored scale and offset — assigning them directly
/// jumps back to 1× and the origin on every new gesture.
enum ImageLightboxGestures {
    static let minScale: CGFloat = 0.5
    static let maxScale: CGFloat = 4

    static func clampScale(_ value: CGFloat) -> CGFloat {
        min(maxScale, max(minScale, value))
    }

    static func liveScale(base: CGFloat, magnification: CGFloat) -> CGFloat {
        clampScale(base * magnification)
    }

    static func liveOffset(base: CGSize, translation: CGSize) -> CGSize {
        CGSize(width: base.width + translation.width, height: base.height + translation.height)
    }

    static func commitScale(_ scale: CGFloat) -> (scale: CGFloat, resetOffset: Bool) {
        if scale < 1 { return (1, true) }
        return (clampScale(scale), false)
    }
}

/// Dimmed-mask image preview matching Tauri `ImageLightbox`: tap the mask or
/// the close control to dismiss. Does not push a page.
struct ImageLightboxView: View {
    let item: ImageLightboxItem
    var onClose: () -> Void
    @State private var scale: CGFloat = 1
    @State private var offset: CGSize = .zero
    @State private var pinch: CGFloat = 1
    @State private var drag: CGSize = .zero
    @State private var pinching = false
    /// The in-flight drag started as part of a pinch; discard it so two-finger
    /// movement is not committed as a pan from the origin.
    @State private var dragFromPinch = false
    @Environment(\.xColors) private var c

    private var shownScale: CGFloat {
        ImageLightboxGestures.liveScale(base: scale, magnification: pinch)
    }

    private var shownOffset: CGSize {
        ImageLightboxGestures.liveOffset(base: offset, translation: drag)
    }

    var body: some View {
        ZStack {
            Color.black.opacity(0.72)
                .ignoresSafeArea()
                .onTapGesture { onClose() }
            Image(uiImage: item.image)
                .resizable()
                .scaledToFit()
                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                .shadow(color: .black.opacity(0.35), radius: 28, y: 10)
                .scaleEffect(shownScale)
                .offset(shownOffset)
                .padding(32)
                .gesture(
                    SimultaneousGesture(
                        MagnifyGesture()
                            .onChanged { value in
                                pinching = true
                                pinch = value.magnification
                            }
                            .onEnded { value in
                                let committed = ImageLightboxGestures.commitScale(
                                    ImageLightboxGestures.liveScale(base: scale, magnification: value.magnification)
                                )
                                scale = committed.scale
                                pinch = 1
                                pinching = false
                                drag = .zero
                                if committed.resetOffset {
                                    withAnimation(.easeOut(duration: 0.18)) {
                                        offset = .zero
                                    }
                                }
                            },
                        DragGesture()
                            .onChanged { value in
                                if pinching {
                                    dragFromPinch = true
                                    return
                                }
                                guard !dragFromPinch else { return }
                                drag = value.translation
                            }
                            .onEnded { value in
                                if dragFromPinch {
                                    dragFromPinch = false
                                    drag = .zero
                                    return
                                }
                                let next = ImageLightboxGestures.liveOffset(
                                    base: offset,
                                    translation: value.translation
                                )
                                if shownScale <= 1 {
                                    withAnimation(.easeOut(duration: 0.18)) {
                                        offset = .zero
                                        drag = .zero
                                    }
                                } else {
                                    offset = next
                                    drag = .zero
                                }
                            }
                    )
                )
                .onTapGesture { } // absorb so the mask behind does not close
            VStack {
                HStack {
                    Spacer()
                    Button(action: onClose) {
                        Image(systemName: "xmark")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(c.text)
                            .frame(width: 36, height: 36)
                            .background(c.surface)
                            .clipShape(Circle())
                            .overlay(Circle().stroke(c.borderStrong, lineWidth: 0.5))
                            .shadow(color: .black.opacity(0.18), radius: 8, y: 2)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("关闭")
                    .padding(.trailing, 20).padding(.top, 20)
                }
                Spacer()
            }
        }
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(item.name.isEmpty ? "图片预览" : item.name)
    }
}

struct UserFileChip: View {
    let name: String
    let size: Int64?
    var onTap: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        Button(action: onTap) {
            HStack(spacing: 8) {
                Image(systemName: "doc").font(.system(size: 16))
                VStack(alignment: .leading, spacing: 1) {
                    Text(name).font(.system(size: 13 * scale, weight: .medium)).lineLimit(1)
                    let ext = PreviewKindClassifier.extensionOf(name).uppercased()
                    let meta = size.map { ByteCountFormatter.string(fromByteCount: $0, countStyle: .file) }
                    Text([ext.isEmpty ? "文件" : ext, meta].compactMap { $0 }.joined(separator: " · "))
                        .font(.system(size: 10 * scale)).foregroundStyle(c.tertiary)
                }
            }
            .foregroundStyle(c.text)
            .padding(.horizontal, 12).padding(.vertical, 8)
            .frame(minWidth: 120, maxWidth: 240, alignment: .leading)
            .background(c.surface)
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 14).stroke(c.border, lineWidth: 0.5))
        }
        .buttonStyle(.plain)
    }
}

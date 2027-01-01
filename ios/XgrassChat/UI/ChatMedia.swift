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

/// Pinch/pan math: scale follows the ratio of current finger span to the
/// span at pinch-start, applied onto the scale already on screen. Pan adds
/// this drag's translation to the committed offset — not clamped to a box.
enum ImageLightboxGestures {
    static let minScale: CGFloat = 0.1
    static let maxScale: CGFloat = 16

    static func clampScale(_ value: CGFloat) -> CGFloat {
        min(maxScale, max(minScale, value))
    }

    static func liveScale(base: CGFloat, magnification: CGFloat) -> CGFloat {
        clampScale(base * magnification)
    }

    /// `currentDistance / startDistance` is the live pinch ratio.
    static func scaleForPinch(base: CGFloat, currentDistance: CGFloat, startDistance: CGFloat) -> CGFloat {
        guard startDistance > 0 else { return clampScale(base) }
        return liveScale(base: base, magnification: currentDistance / startDistance)
    }

    static func liveOffset(base: CGSize, translation: CGSize) -> CGSize {
        CGSize(width: base.width + translation.width, height: base.height + translation.height)
    }

    static func commitScale(_ scale: CGFloat) -> (scale: CGFloat, resetOffset: Bool) {
        (clampScale(scale), false)
    }

    /// Aspect-fit into the stage. May upscale so the image can use the full
    /// display area instead of staying at a smaller intrinsic size.
    static func fittedSize(_ imageSize: CGSize, in bounds: CGSize) -> CGSize {
        guard imageSize.width > 0, imageSize.height > 0, bounds.width > 0, bounds.height > 0 else {
            return bounds
        }
        let scale = min(bounds.width / imageSize.width, bounds.height / imageSize.height)
        return CGSize(width: imageSize.width * scale, height: imageSize.height * scale)
    }
}

/// Full-stage pinch/pan. Scale is finger-span ratio; translation is finger
/// travel with no viewport clamp, so the image can cover the whole screen.
final class ZoomableImageCanvas: UIView, UIGestureRecognizerDelegate {
    var onBackgroundTap: (() -> Void)?

    private let imageView = UIImageView()
    private var baseScale: CGFloat = 1
    private var currentScale: CGFloat = 1
    private var pinchStartSpan: CGFloat = 0
    private var offset: CGSize = .zero
    private var panStartOffset: CGSize = .zero
    private var lastBounds: CGSize = .zero

    init(image: UIImage) {
        super.init(frame: .zero)
        backgroundColor = .clear
        clipsToBounds = false
        isOpaque = false
        isMultipleTouchEnabled = true
        imageView.image = image
        imageView.contentMode = .scaleToFill
        imageView.clipsToBounds = false
        imageView.isUserInteractionEnabled = false
        addSubview(imageView)

        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(handlePinch(_:)))
        pinch.delegate = self
        addGestureRecognizer(pinch)

        let pan = UIPanGestureRecognizer(target: self, action: #selector(handlePan(_:)))
        pan.delegate = self
        pan.minimumNumberOfTouches = 1
        pan.maximumNumberOfTouches = 1
        addGestureRecognizer(pan)

        let doubleTap = UITapGestureRecognizer(target: self, action: #selector(handleDoubleTap(_:)))
        doubleTap.numberOfTapsRequired = 2
        addGestureRecognizer(doubleTap)

        let singleTap = UITapGestureRecognizer(target: self, action: #selector(handleSingleTap(_:)))
        singleTap.require(toFail: doubleTap)
        addGestureRecognizer(singleTap)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool { true }

    override func layoutSubviews() {
        super.layoutSubviews()
        let size = bounds.size
        guard size.width > 1, size.height > 1, size != lastBounds else { return }
        lastBounds = size
        layoutImage()
    }

    private func layoutImage() {
        guard let image = imageView.image, image.size.width > 0, image.size.height > 0 else { return }
        let fit = ImageLightboxGestures.fittedSize(image.size, in: bounds.size)
        imageView.bounds = CGRect(origin: .zero, size: fit)
        applyTransform()
    }

    private func applyTransform() {
        imageView.center = CGPoint(x: bounds.midX + offset.width, y: bounds.midY + offset.height)
        imageView.transform = CGAffineTransform(scaleX: currentScale, y: currentScale)
    }

    /// Keep the point under the fingers fixed while scale changes.
    private func zoom(to newScale: CGFloat, around center: CGPoint) {
        let old = max(currentScale, 0.001)
        let factor = newScale / old
        let imageCenter = CGPoint(x: bounds.midX + offset.width, y: bounds.midY + offset.height)
        offset = CGSize(
            width: center.x + (imageCenter.x - center.x) * factor - bounds.midX,
            height: center.y + (imageCenter.y - center.y) * factor - bounds.midY
        )
        currentScale = newScale
        applyTransform()
    }

    private func pinchSpan(_ gesture: UIPinchGestureRecognizer) -> CGFloat {
        guard gesture.numberOfTouches >= 2 else { return 0 }
        let a = gesture.location(ofTouch: 0, in: self)
        let b = gesture.location(ofTouch: 1, in: self)
        return hypot(b.x - a.x, b.y - a.y)
    }

    @objc private func handlePinch(_ gesture: UIPinchGestureRecognizer) {
        switch gesture.state {
        case .began:
            baseScale = currentScale
            pinchStartSpan = pinchSpan(gesture)
        case .changed:
            let span = pinchSpan(gesture)
            let next = pinchStartSpan > 0 && span > 0
                ? ImageLightboxGestures.scaleForPinch(
                    base: baseScale,
                    currentDistance: span,
                    startDistance: pinchStartSpan
                )
                : ImageLightboxGestures.scaleForPinch(
                    base: baseScale,
                    currentDistance: gesture.scale,
                    startDistance: 1
                )
            zoom(to: next, around: gesture.location(in: self))
        case .ended, .cancelled:
            baseScale = currentScale
            pinchStartSpan = 0
        default:
            break
        }
    }

    @objc private func handlePan(_ gesture: UIPanGestureRecognizer) {
        switch gesture.state {
        case .began:
            panStartOffset = offset
        case .changed, .ended, .cancelled:
            let translation = gesture.translation(in: self)
            offset = ImageLightboxGestures.liveOffset(
                base: panStartOffset,
                translation: CGSize(width: translation.x, height: translation.y)
            )
            applyTransform()
        default:
            break
        }
    }

    @objc private func handleDoubleTap(_ gesture: UITapGestureRecognizer) {
        if currentScale > 1.05 || currentScale < 0.95 {
            currentScale = 1
            baseScale = 1
            offset = .zero
            UIView.animate(withDuration: 0.25) { self.applyTransform() }
            return
        }
        zoom(to: 2, around: gesture.location(in: self))
        baseScale = currentScale
    }

    @objc private func handleSingleTap(_ gesture: UITapGestureRecognizer) {
        let point = gesture.location(in: imageView)
        if imageView.bounds.contains(point) { return }
        onBackgroundTap?()
    }
}

struct ZoomableLightboxImage: UIViewRepresentable {
    let image: UIImage
    var onBackgroundTap: (() -> Void)? = nil

    func makeUIView(context: Context) -> ZoomableImageCanvas {
        let view = ZoomableImageCanvas(image: image)
        view.onBackgroundTap = onBackgroundTap
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        view.setContentHuggingPriority(.defaultLow, for: .vertical)
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        return view
    }

    func updateUIView(_ uiView: ZoomableImageCanvas, context: Context) {
        uiView.onBackgroundTap = onBackgroundTap
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: ZoomableImageCanvas, context: Context) -> CGSize? {
        guard let width = proposal.width, let height = proposal.height,
              width.isFinite, height.isFinite, width > 0, height > 0
        else { return nil }
        return CGSize(width: width, height: height)
    }
}

/// Dimmed-mask image preview matching Tauri `ImageLightbox`: tap the mask or
/// the close control to dismiss. Does not push a page.
struct ImageLightboxView: View {
    let item: ImageLightboxItem
    var onClose: () -> Void
    @Environment(\.xColors) private var c

    var body: some View {
        ZStack {
            Color.black.opacity(0.72)
                .ignoresSafeArea()
                .onTapGesture { onClose() }
            ZoomableLightboxImage(image: item.image, onBackgroundTap: onClose)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .ignoresSafeArea()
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

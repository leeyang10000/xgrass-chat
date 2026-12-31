import SwiftUI
import UIKit

/// System camera, used from the composer + menu. Markup is optional after capture.
struct CameraPicker: UIViewControllerRepresentable {
    var onImage: (UIImage) -> Void
    var onCancel: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.delegate = context.coordinator
        picker.allowsEditing = false
        picker.modalPresentationStyle = .fullScreen
        return picker
    }

    func updateUIViewController(_ uiViewController: UIImagePickerController, context: Context) {}

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let parent: CameraPicker
        init(_ parent: CameraPicker) { self.parent = parent }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
            parent.onCancel()
        }

        func imagePickerController(_ picker: UIImagePickerController,
                                   didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            if let image = info[.originalImage] as? UIImage {
                parent.onImage(image)
            } else {
                parent.onCancel()
            }
        }
    }
}

/// Light annotate: pen strokes in image coordinates, then attach.
struct ImageMarkupSheet: View {
    let image: UIImage
    let locale: String
    var onDone: (UIImage) -> Void
    var onCancel: () -> Void

    @State private var strokes: [[CGPoint]] = []
    @State private var current: [CGPoint] = []
    @State private var fitted: CGRect = .zero

    private var en: Bool { locale == "en" }

    var body: some View {
        NavigationStack {
            GeometryReader { geo in
                let rect = Self.fittedRect(imageSize: image.size, in: geo.size)
                ZStack {
                    Color.black.opacity(0.92).ignoresSafeArea()
                    Image(uiImage: image)
                        .resizable()
                        .frame(width: rect.width, height: rect.height)
                        .position(x: rect.midX, y: rect.midY)
                    Canvas { ctx, _ in
                        var path = Path()
                        for stroke in strokes + [current] where stroke.count > 1 {
                            let mapped = stroke.map { Self.viewPoint($0, fitted: rect, imageSize: image.size) }
                            path.addLines(mapped)
                        }
                        ctx.stroke(path, with: .color(.red),
                                   style: StrokeStyle(lineWidth: 3, lineCap: .round, lineJoin: .round))
                    }
                    .contentShape(Rectangle())
                    .gesture(
                        DragGesture(minimumDistance: 0)
                            .onChanged { value in
                                fitted = rect
                                current.append(Self.imagePoint(value.location, fitted: rect, imageSize: image.size))
                            }
                            .onEnded { _ in
                                if current.count > 1 { strokes.append(current) }
                                current = []
                            }
                    )
                }
                .onAppear { fitted = rect }
            }
            .navigationTitle(en ? "Annotate" : "标注")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(en ? "Skip" : "跳过") { onDone(image) }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    HStack {
                        Button(en ? "Undo" : "撤销") {
                            if !current.isEmpty { current = [] }
                            else if !strokes.isEmpty { strokes.removeLast() }
                        }
                        .disabled(strokes.isEmpty && current.isEmpty)
                        Button(en ? "Use" : "使用") { onDone(render()) }
                            .fontWeight(.semibold)
                    }
                }
            }
        }
    }

    private static func fittedRect(imageSize: CGSize, in bounds: CGSize) -> CGRect {
        guard imageSize.width > 0, imageSize.height > 0, bounds.width > 0, bounds.height > 0 else {
            return CGRect(origin: .zero, size: bounds)
        }
        let scale = min(bounds.width / imageSize.width, bounds.height / imageSize.height)
        let size = CGSize(width: imageSize.width * scale, height: imageSize.height * scale)
        return CGRect(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2,
                      width: size.width, height: size.height)
    }

    private static func imagePoint(_ point: CGPoint, fitted: CGRect, imageSize: CGSize) -> CGPoint {
        guard fitted.width > 0, fitted.height > 0 else { return .zero }
        return CGPoint(
            x: (point.x - fitted.minX) / fitted.width * imageSize.width,
            y: (point.y - fitted.minY) / fitted.height * imageSize.height
        )
    }

    private static func viewPoint(_ point: CGPoint, fitted: CGRect, imageSize: CGSize) -> CGPoint {
        guard imageSize.width > 0, imageSize.height > 0 else { return .zero }
        return CGPoint(
            x: fitted.minX + point.x / imageSize.width * fitted.width,
            y: fitted.minY + point.y / imageSize.height * fitted.height
        )
    }

    private func render() -> UIImage {
        let size = image.size
        guard size.width > 0, size.height > 0 else { return image }
        let format = UIGraphicsImageRendererFormat.default()
        format.scale = image.scale
        let renderer = UIGraphicsImageRenderer(size: size, format: format)
        return renderer.image { ctx in
            image.draw(in: CGRect(origin: .zero, size: size))
            let scale = image.scale
            ctx.cgContext.setStrokeColor(UIColor.red.cgColor)
            ctx.cgContext.setLineWidth(max(4, size.width / 240) * scale / image.scale)
            ctx.cgContext.setLineCap(.round)
            ctx.cgContext.setLineJoin(.round)
            for stroke in strokes + [current] where stroke.count > 1 {
                ctx.cgContext.beginPath()
                ctx.cgContext.move(to: stroke[0])
                for point in stroke.dropFirst() { ctx.cgContext.addLine(to: point) }
                ctx.cgContext.strokePath()
            }
        }
    }
}

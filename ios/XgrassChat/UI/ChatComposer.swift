import SwiftUI
import Speech
import AVFoundation
import PhotosUI
import UniformTypeIdentifiers

@MainActor
final class VoiceInputController: ObservableObject {
    @Published var recording = false
    @Published var error: String? = nil
    private var engine: AVAudioEngine?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var onText: ((String) -> Void)?

    static func isAvailable(locale: String) -> Bool {
        SFSpeechRecognizer(locale: Locale(identifier: locale == "en" ? "en-US" : "zh-CN"))?.isAvailable ?? false
    }

    func toggle(locale: String, onText: @escaping (String) -> Void) {
        if recording { stop() } else { Task { await start(locale: locale, onText: onText) } }
    }

    func start(locale: String, onText: @escaping (String) -> Void) async {
        error = nil
        let speechLocale = Locale(identifier: locale == "en" ? "en-US" : "zh-CN")
        guard let recognizer = SFSpeechRecognizer(locale: speechLocale), recognizer.isAvailable else {
            error = "当前设备的语音识别不可用"
            return
        }
        let speechAuth = await withCheckedContinuation { (c: CheckedContinuation<SFSpeechRecognizerAuthorizationStatus, Never>) in
            SFSpeechRecognizer.requestAuthorization { c.resume(returning: $0) }
        }
        guard speechAuth == .authorized else {
            error = "未授予语音识别权限，无法使用语音输入"
            return
        }
        let micGranted = await AVAudioApplication.requestRecordPermission()
        guard micGranted else {
            error = "未授予麦克风权限，无法使用语音输入"
            return
        }
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.record, mode: .measurement, options: .duckOthers)
            try session.setActive(true, options: .notifyOthersOnDeactivation)
            let engine = AVAudioEngine()
            let request = SFSpeechAudioBufferRecognitionRequest()
            request.shouldReportPartialResults = true
            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            input.removeTap(onBus: 0)
            input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
                request.append(buffer)
            }
            engine.prepare()
            try engine.start()
            self.engine = engine
            self.request = request
            self.onText = onText
            recording = true
            task = recognizer.recognitionTask(with: request) { [weak self] result, error in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    if let result {
                        self.onText?(result.bestTranscription.formattedString)
                    }
                    if error != nil, self.recording {
                        self.stop()
                    }
                }
            }
        } catch {
            self.error = "语音输入启动失败：\(error.localizedDescription)"
            stop()
        }
    }

    func stop() {
        engine?.stop()
        if let engine { engine.inputNode.removeTap(onBus: 0) }
        request?.endAudio()
        task?.cancel()
        engine = nil
        request = nil
        task = nil
        recording = false
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}

struct ChatComposerView: View {
    @ObservedObject var chat: ChatController
    @ObservedObject var appearance: AppearanceController
    var onPreviewAttachment: (PendingAttachment) -> Void
    @AppStorage("composerFocusTick") private var focusTick = 0
    @StateObject private var voice = VoiceInputController()
    @State private var showFiles = false
    @State private var showPhotos = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var fileError: String? = nil
    @State private var expanded = false
    @State private var lineCount = 1
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var draftBinding: Binding<String> {
        Binding(get: { chat.state.draft }, set: { chat.updateDraft($0) })
    }
    private var canSend: Bool {
        !chat.state.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !chat.state.draftAttachments.isEmpty
    }
    private var busySendNow: Bool {
        appearance.stringPref("busy_send", AppearanceDefaults.busySend) == "now"
    }
    private var speechAvailable: Bool {
        VoiceInputController.isAvailable(locale: locale)
    }
    private var showExpand: Bool {
        !chat.state.draft.isEmpty && composerShowsExpand(lineCount: lineCount, expanded: expanded)
    }
    private var action: ComposerAction {
        composerAction(busy: chat.state.busy, canSend: canSend, speechAvailable: speechAvailable)
    }

    var body: some View {
        VStack(spacing: 6) {
            if let error = chat.state.submitError ?? voice.error ?? fileError {
                HStack(spacing: 8) {
                    Text(error).font(.system(size: 12 * scale)).foregroundStyle(c.red).lineLimit(3)
                    Spacer()
                    Button("关闭") { chat.clearSubmitError(); voice.error = nil; fileError = nil }
                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                }
                .padding(.horizontal, 14).padding(.vertical, 6)
                .background(c.red.opacity(0.08)).clipShape(RoundedRectangle(cornerRadius: 10))
                .padding(.horizontal, 12)
            }
            if !chat.state.queued.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(chat.state.queued) { item in
                            HStack(spacing: 6) {
                                Text("排队：\(item.text.isEmpty ? "附件" : String(item.text.prefix(24)))")
                                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary).lineLimit(1)
                                Button { chat.removeQueued(item.id) } label: {
                                    Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(c.tertiary)
                                }.buttonStyle(.plain)
                            }
                            .padding(.horizontal, 10).padding(.vertical, 6)
                            .background(c.surface).clipShape(Capsule())
                            .overlay(Capsule().stroke(c.border, lineWidth: 0.5))
                        }
                    }
                    .padding(.horizontal, 14)
                }
            }
            if chat.state.planModeActive { planChipRow }
            composerCard
        }
        .frame(maxWidth: UiMetrics.composerMaxWidth)
        .padding(.vertical, 8)
        .onChange(of: chat.state.draft.isEmpty) { _, empty in
            if empty { expanded = false }
        }
        .fileImporter(isPresented: $showFiles, allowedContentTypes: [.item, .image, .movie], allowsMultipleSelection: true) { result in
            handleImport(result)
        }
        .photosPicker(isPresented: $showPhotos, selection: $photoItems,
                      maxSelectionCount: max(1, 8 - chat.state.draftAttachments.count),
                      matching: .any(of: [.images, .videos]))
        .onChange(of: photoItems) { _, items in
            guard !items.isEmpty else { return }
            photoItems = []
            Task { await ingestPhotoItems(items) }
        }
    }

    private var compactLine: Bool {
        !expanded && lineCount <= 1 && chat.state.draftAttachments.isEmpty
    }

    private var composerCard: some View {
        let radius = compactLine ? UiMetrics.composerRadius : UiMetrics.composerMultilineRadius
        return VStack(spacing: 0) {
            draftAttachmentRow
            HStack(alignment: compactLine ? .center : .bottom, spacing: 4) {
                if chat.state.draft.isEmpty { addMenu }
                composerField
                    .padding(.leading, chat.state.draft.isEmpty ? 0 : 12)
                primaryAction
            }
            .overlay(alignment: .topTrailing) {
                if showExpand { expandButton }
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 8)
        .xSurface(c, radius: radius, strong: true)
        .shadow(color: Color.black.opacity(c.dark ? 0.22 : 0.07), radius: 10, y: 3)
        .padding(.horizontal, UiMetrics.composerInset)
    }

    private var composerField: some View {
        ComposerField(text: draftBinding, lineCount: $lineCount,
                      expanded: expanded, placeholder: "发消息…",
                      fontSize: UiMetrics.composerTextSize * scale,
                      textColor: UIColor(c.text), placeholderColor: UIColor(c.tertiary))
            .frame(maxWidth: .infinity)
    }

    private var expandButton: some View {
        Button {
            withAnimation(.easeInOut(duration: 0.18)) { expanded.toggle() }
        } label: {
            Image(systemName: expanded
                  ? "arrow.down.right.and.arrow.up.left"
                  : "arrow.up.left.and.arrow.down.right")
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(c.secondary)
                .frame(width: UiMetrics.touchTarget, height: 32)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("composer-expand")
        .accessibilityLabel(expanded ? "收起输入框" : "展开输入框")
    }

    @ViewBuilder
    private var draftAttachmentRow: some View {
        if !chat.state.draftAttachments.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(chat.state.draftAttachments) { file in
                        if PreviewKindClassifier.hasImageExtension(file.name), UIImage(data: file.data) != nil {
                            LocalImageThumb(file: file, onTap: { onPreviewAttachment(file) }) {
                                removeDraft(file)
                            }
                        } else {
                            HStack(spacing: 6) {
                                Image(systemName: PreviewKindClassifier.hasVideoExtension(file.name) ? "film" : "doc")
                                    .font(.system(size: 12))
                                VStack(alignment: .leading, spacing: 0) {
                                    Text(file.name).font(.system(size: 12 * scale, weight: .medium)).lineLimit(1)
                                    Text(ByteCountFormatter.string(fromByteCount: Int64(file.data.count), countStyle: .file))
                                        .font(.system(size: 10 * scale)).foregroundStyle(c.tertiary)
                                }
                                Button { removeDraft(file) } label: {
                                    Image(systemName: "xmark.circle.fill").font(.system(size: 14)).foregroundStyle(c.tertiary)
                                }.buttonStyle(.plain)
                            }
                            .foregroundStyle(c.text)
                            .padding(.horizontal, 10).padding(.vertical, 6)
                            .background(c.bgSoft)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .onTapGesture { onPreviewAttachment(file) }
                        }
                    }
                }
            }
            .padding([.top, .horizontal], 10)
        }
    }

    private var addMenu: some View {
        Menu {
            Button {
                openPhotoPicker()
            } label: {
                Label(locale == "en" ? "Photos & Videos" : "照片与视频", systemImage: "photo.on.rectangle")
            }
            Button {
                showFiles = true
            } label: {
                Label(locale == "en" ? "Files" : "文件", systemImage: "doc")
            }
            Button {
                chat.setMode(active: true)
            } label: {
                Label(locale == "en" ? "Plan" : "计划", systemImage: "list.bullet.clipboard")
            }
        } label: {
            actionCircle(systemName: "plus", fill: c.surfaceStrong, icon: c.text,
                         font: .system(size: 18, weight: .medium), accessibility: "添加")
        }
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .accessibilityLabel("添加")
    }

    private var planChipRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                planChip
            }
            .padding(.horizontal, UiMetrics.composerInset)
        }
    }

    private var planChip: some View {
        Button {
            chat.setMode(active: false)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "list.bullet.clipboard")
                    .font(.system(size: 14, weight: .medium))
                Text("计划")
                    .font(.system(size: 14 * scale, weight: .medium))
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(c.tertiary)
            }
            .foregroundStyle(c.text)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(c.surface)
            .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .stroke(c.borderStrong, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
        .accessibilityLabel("退出计划模式")
    }

    @ViewBuilder
    private var primaryAction: some View {
        if voice.recording {
            Button { voice.stop() } label: {
                actionCircle(systemName: "stop.fill", fill: c.red, accessibility: "停止语音输入")
            }.buttonStyle(.plain)
        } else {
            switch action {
            case .stop:
                Button { chat.abort() } label: {
                    actionCircle(systemName: "stop.fill", fill: c.red, accessibility: "停止")
                }.buttonStyle(.plain)
            case .voice:
                Button {
                    voice.toggle(locale: locale) { text in chat.updateDraft(text) }
                } label: {
                    actionCircle(systemName: "waveform", fill: c.blue,
                                 font: .system(size: 16, weight: .medium), accessibility: "语音输入")
                }.buttonStyle(.plain)
            case .send:
                let enabled = composerSendEnabled(canSend: canSend, submitting: chat.state.submitting)
                let label = chat.state.busy ? (busySendNow ? "插话" : "排队") : "发送"
                Button {
                    if chat.sendCurrentDraft() {
                        expanded = false
                        dismissKeyboard()
                    }
                } label: {
                    actionCircle(systemName: "arrow.up", fill: enabled ? c.blue : c.surfaceStrong,
                                 icon: enabled ? (c.dark ? c.bg : .white) : c.caption, accessibility: label)
                }
                .buttonStyle(.plain)
                .disabled(!enabled)
            }
        }
    }

    private func actionCircle(systemName: String, fill: Color, icon: Color? = nil,
                              font: Font = .system(size: 16, weight: .bold), accessibility: String) -> some View {
        Image(systemName: systemName)
            .font(font)
            .foregroundStyle(icon ?? (c.dark ? c.bg : .white))
            .frame(width: UiMetrics.composerActionSize, height: UiMetrics.composerActionSize)
            .background(fill, in: Circle())
            .frame(width: UiMetrics.touchTarget, height: UiMetrics.composerFieldMinHeight)
            .contentShape(Rectangle())
            .accessibilityLabel(accessibility)
    }

    private func removeDraft(_ file: PendingAttachment) {
        if let index = chat.state.draftAttachments.firstIndex(where: { $0.id == file.id }) {
            chat.removeAttachment(at: index)
        }
    }

    private func openPhotoPicker() {
        if chat.state.draftAttachments.count >= 8 {
            fileError = "最多添加 8 个附件"
            return
        }
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 150_000_000)
            showPhotos = true
        }
    }

    private func handleImport(_ result: Result<[URL], Error>) {
        fileError = nil
        switch result {
        case .failure(let error):
            fileError = "选择文件失败：\(error.localizedDescription)"
        case .success(let urls):
            for url in urls {
                addFile(url: url)
            }
        }
    }

    private func ingestPhotoItems(_ items: [PhotosPickerItem]) async {
        fileError = nil
        for item in items {
            await ingestPhotoItem(item)
        }
    }

    private func ingestPhotoItem(_ item: PhotosPickerItem) async {
        let isVideo = item.supportedContentTypes.contains { $0.conforms(to: .movie) || $0.conforms(to: .video) }
        if isVideo {
            do {
                guard let movie = try await item.loadTransferable(type: PickedMovie.self) else {
                    fileError = "无法读取所选视频"
                    return
                }
                defer { try? FileManager.default.removeItem(at: movie.url) }
                let type = item.supportedContentTypes.first { $0.conforms(to: .movie) || $0.conforms(to: .video) }
                let ext = type?.preferredFilenameExtension ?? (movie.url.pathExtension.isEmpty ? "mov" : movie.url.pathExtension)
                addFile(url: movie.url, name: "video-\(UUID().uuidString.prefix(8)).\(ext)", mime: type?.preferredMIMEType)
            } catch {
                fileError = "无法读取所选视频：\(error.localizedDescription)"
            }
            return
        }
        do {
            guard let data = try await item.loadTransferable(type: Data.self) else {
                fileError = "无法读取所选图片"
                return
            }
            let type = item.supportedContentTypes.first
            let ext = type?.preferredFilenameExtension ?? "jpg"
            addFile(name: "image-\(UUID().uuidString.prefix(8)).\(ext)", data: data, mime: type?.preferredMIMEType)
        } catch {
            fileError = "无法读取所选图片：\(error.localizedDescription)"
        }
    }

    private func addFile(url: URL, name: String? = nil, mime: String? = nil) {
        let fileName = name ?? url.lastPathComponent
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            if size > AppConfig.maxAttachmentBytes {
                fileError = "\(fileName) 超过 20 MiB 限制"
                return
            }
            let data = try Data(contentsOf: url, options: .mappedIfSafe)
            addFile(name: fileName, data: data, mime: mime)
        } catch {
            fileError = "无法读取 \(fileName)：\(error.localizedDescription)"
        }
    }

    private func addFile(name: String, data: Data, mime: String?) {
        if data.count > AppConfig.maxAttachmentBytes {
            fileError = "\(name) 超过 20 MiB 限制"
            return
        }
        let resolved = mime.flatMap { $0.isEmpty ? nil : $0 } ?? {
            let inferred = PreviewKindClassifier.mimeForExtension(name)
            return inferred.isEmpty ? nil : inferred
        }()
        chat.addAttachment(PendingAttachment(name: name, data: data, mime: resolved))
    }
}

private struct PickedMovie: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) { received in
            try copyPickedFile(received.file, fallbackExtension: "mov")
        }
        FileRepresentation(importedContentType: .video) { received in
            try copyPickedFile(received.file, fallbackExtension: "mp4")
        }
    }
}

private func copyPickedFile(_ file: URL, fallbackExtension: String) throws -> PickedMovie {
    let ext = file.pathExtension.isEmpty ? fallbackExtension : file.pathExtension
    let dest = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).\(ext)")
    try FileManager.default.copyItem(at: file, to: dest)
    return PickedMovie(url: dest)
}

private struct ComposerField: UIViewRepresentable {
    @Binding var text: String
    @Binding var lineCount: Int
    var expanded: Bool
    var placeholder: String
    var fontSize: CGFloat
    var textColor: UIColor
    var placeholderColor: UIColor

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextView {
        let view = DraftTextView()
        view.delegate = context.coordinator
        view.onLineCountChange = { [weak coordinator = context.coordinator] count in
            DispatchQueue.main.async { coordinator?.parent.lineCount = count }
        }
        view.backgroundColor = .clear
        view.textContainer.lineFragmentPadding = 0
        view.font = .systemFont(ofSize: fontSize)
        view.textColor = textColor
        view.tintColor = textColor
        view.alwaysBounceVertical = false
        view.keyboardDismissMode = .none
        view.returnKeyType = .default
        view.contentInsetAdjustmentBehavior = .never
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        context.coordinator.installPlaceholder(in: view)
        return view
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        if expanded {
            return CGSize(width: width, height: context.environment.verticalSizeClass == .compact ? 180 : 248)
        }
        let height = uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let lineHeight = ceil(uiView.font?.lineHeight ?? fontSize)
        let minimum = UiMetrics.composerFieldMinHeight
        let limit = minimum + CGFloat(UiMetrics.composerMaxLinesMax - 1) * lineHeight
        return CGSize(width: width, height: min(limit, max(minimum, height)))
    }

    func updateUIView(_ view: UITextView, context: Context) {
        if view.text != text { view.text = text }
        let font = UIFont.systemFont(ofSize: fontSize)
        view.font = font
        view.textColor = textColor
        view.tintColor = textColor
        view.textContainerInset = UIEdgeInsets(top: UiMetrics.composerVerticalInset, left: 2,
                                               bottom: UiMetrics.composerVerticalInset, right: 2)
        context.coordinator.parent = self
        context.coordinator.syncPlaceholder(in: view)
    }

    private final class DraftTextView: UITextView {
        var onLineCountChange: ((Int) -> Void)?
        private var lastLineCount = 1

        override func layoutSubviews() {
            super.layoutSubviews()
            guard bounds.width > 0, let font else { return }
            let height = contentSize.height - textContainerInset.top - textContainerInset.bottom
            let count = max(1, Int((height / font.lineHeight).rounded()))
            guard count != lastLineCount else { return }
            lastLineCount = count
            invalidateIntrinsicContentSize()
            onLineCountChange?(count)
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: ComposerField
        var placeholder: UILabel?

        init(_ parent: ComposerField) { self.parent = parent }

        func installPlaceholder(in view: UITextView) {
            let label = UILabel()
            label.text = parent.placeholder
            label.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(label)
            NSLayoutConstraint.activate([
                label.leadingAnchor.constraint(equalTo: view.frameLayoutGuide.leadingAnchor, constant: 2),
                label.centerYAnchor.constraint(equalTo: view.frameLayoutGuide.centerYAnchor)
            ])
            placeholder = label
        }

        func textViewDidChange(_ textView: UITextView) {
            parent.text = textView.text ?? ""
            syncPlaceholder(in: textView)
        }

        func syncPlaceholder(in view: UITextView) {
            placeholder?.isHidden = !(view.text ?? "").isEmpty
            placeholder?.textColor = parent.placeholderColor
            placeholder?.font = view.font
        }
    }
}

import SwiftUI
import Speech
import AVFoundation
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
    @State private var fileError: String? = nil
    @FocusState private var focused: Bool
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
            VStack(spacing: 0) {
                if !chat.state.draftAttachments.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(chat.state.draftAttachments) { file in
                                HStack(spacing: 6) {
                                    Image(systemName: "paperclip").font(.system(size: 11))
                                    VStack(alignment: .leading, spacing: 0) {
                                        Text(file.name).font(.system(size: 12 * scale, weight: .medium)).lineLimit(1)
                                        Text(ByteCountFormatter.string(fromByteCount: Int64(file.data.count), countStyle: .file))
                                            .font(.system(size: 10 * scale)).foregroundStyle(c.tertiary)
                                    }
                                    Button {
                                        if let index = chat.state.draftAttachments.firstIndex(where: { $0.id == file.id }) {
                                            chat.removeAttachment(at: index)
                                        }
                                    } label: {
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
                        .padding(.horizontal, 10).padding(.top, 8)
                    }
                }
                TextField("发消息…", text: draftBinding, axis: .vertical)
                    .lineLimit(2...6)
                    .font(.system(size: UiMetrics.composerTextSize * scale))
                    .foregroundStyle(c.text)
                    .focused($focused)
                    .padding(.horizontal, 10).padding(.vertical, 8)
                    .frame(minHeight: 48)
                    .submitLabel(.return)
                HStack(spacing: 6) {
                    Button { showFiles = true } label: {
                        Image(systemName: "plus").font(.system(size: 19, weight: .medium))
                            .foregroundStyle(c.secondary).frame(width: 44, height: 44)
                    }.buttonStyle(.plain).accessibilityLabel("添加附件")
                    Button {
                        chat.setMode(active: !chat.state.planModeActive)
                    } label: {
                        Image(systemName: chat.state.planModeActive ? "map.fill" : "map")
                            .font(.system(size: 17, weight: .medium))
                            .foregroundStyle(chat.state.planModeActive ? c.blue : c.secondary)
                            .frame(width: 44, height: 44)
                            .background(chat.state.planModeActive ? c.blueSoft : Color.clear)
                            .clipShape(RoundedRectangle(cornerRadius: 12))
                    }.buttonStyle(.plain).accessibilityLabel("计划模式")
                    Button { chat.compact() } label: {
                        Image(systemName: "arrow.down.right.and.arrow.up.left")
                            .font(.system(size: 16, weight: .medium))
                            .foregroundStyle(c.secondary).frame(width: 44, height: 44)
                    }.buttonStyle(.plain).accessibilityLabel("压缩上下文")
                    Spacer(minLength: 4)
                    if voice.recording {
                        Button { voice.stop() } label: {
                            Image(systemName: "stop.circle.fill").font(.system(size: 26)).foregroundStyle(c.red)
                                .frame(width: 44, height: 44)
                        }.buttonStyle(.plain).accessibilityLabel("停止语音输入")
                    } else if !canSend && speechAvailable {
                        Button {
                            voice.toggle(locale: locale) { text in chat.updateDraft(text) }
                        } label: {
                            Image(systemName: "mic").font(.system(size: 18, weight: .medium))
                                .foregroundStyle(c.secondary).frame(width: 44, height: 44)
                        }.buttonStyle(.plain).accessibilityLabel("语音输入")
                    }
                    mainAction
                }
                .padding(.horizontal, 4).padding(.bottom, 2)
            }
            .background(c.surface)
            .clipShape(RoundedRectangle(cornerRadius: UiMetrics.composerRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: UiMetrics.composerRadius, style: .continuous)
                .stroke(focused ? c.blueBorder : c.border, lineWidth: 0.8))
            .padding(.horizontal, UiMetrics.composerInset)
        }
        .padding(.bottom, 6)
        .onAppear { if stateNeedsFocus { focused = true } }
        .fileImporter(isPresented: $showFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            handleImport(result)
        }
    }

    private var stateNeedsFocus: Bool { false }

    @ViewBuilder
    private var mainAction: some View {
        if chat.state.busy && !canSend {
            Button { chat.abort() } label: {
                Image(systemName: "stop.fill").font(.system(size: 15, weight: .bold))
                    .foregroundStyle(c.dark ? c.bg : .white)
                    .frame(width: 44, height: 44)
                    .background(c.red)
                    .clipShape(Circle())
            }.buttonStyle(.plain).accessibilityLabel("停止")
        } else {
            let label: String = {
                if chat.state.busy { return busySendNow ? "插话" : "排队" }
                return "发送"
            }()
            let enabled = canSend && !chat.state.submitting
            Button {
                if chat.sendCurrentDraft() {
                    focused = false
                    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                }
            } label: {
                Text(label)
                    .font(.system(size: 13 * scale, weight: .semibold))
                    .foregroundStyle(c.dark ? c.bg : .white)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 40)
                    .background(enabled ? c.blue : c.surfaceStrong)
                    .clipShape(Capsule())
            }
            .buttonStyle(.plain)
            .disabled(!enabled)
            .opacity(enabled ? 1 : 0.6)
            .accessibilityLabel(label)
        }
    }

    private func handleImport(_ result: Result<[URL], Error>) {
        fileError = nil
        switch result {
        case .failure(let error):
            fileError = "选择文件失败：\(error.localizedDescription)"
        case .success(let urls):
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                do {
                    let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
                    if size > AppConfig.maxAttachmentBytes {
                        fileError = "\(url.lastPathComponent) 超过 20 MiB 限制"
                        continue
                    }
                    let data = try Data(contentsOf: url, options: .mappedIfSafe)
                    if data.count > AppConfig.maxAttachmentBytes {
                        fileError = "\(url.lastPathComponent) 超过 20 MiB 限制"
                        continue
                    }
                    let mime = PreviewKindClassifier.mimeForExtension(url.lastPathComponent)
                    chat.addAttachment(PendingAttachment(name: url.lastPathComponent, data: data,
                                                         mime: mime.isEmpty ? nil : mime))
                } catch {
                    fileError = "无法读取 \(url.lastPathComponent)：\(error.localizedDescription)"
                }
            }
        }
    }
}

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
    var enableSkills: Bool = false
    var skills: [ComposerSkill] = []
    /// When set, the composer binds to a task (or other) session instead of the main agent.
    var hostedState: ChatState? = nil
    var onHostedDraft: ((String) -> Void)? = nil
    var onHostedSend: (() -> Bool)? = nil
    var onHostedCompact: (() -> Void)? = nil
    var onHostedSetMode: ((Bool) -> Void)? = nil
    var onHostedAbort: (() -> Void)? = nil
    var onHostedSkill: ((ComposerSkill) -> Void)? = nil
    @AppStorage("composerFocusTick") private var focusTick = 0
    @StateObject private var voice = VoiceInputController()
    @State private var showFiles = false
    @State private var showPhotos = false
    @State private var showCamera = false
    @State private var markupImage: UIImage? = nil
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var composing = false
    @State private var fileError: String? = nil
    @State private var expanded = false
    @State private var lineCount = 1
    @State private var fieldFocused = false
    @State private var mentionItems: [WorkspaceEntry] = []
    @State private var mentionLoading = false
    @State private var editingQueueId: String? = nil
    @State private var editingQueueText = ""
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var uiState: ChatState { hostedState ?? chat.state }

    private func applyDraft(_ text: String) {
        if let onHostedDraft { onHostedDraft(text) } else { chat.updateDraft(text) }
    }
    private func applySend() -> Bool {
        if let onHostedSend { return onHostedSend() }
        return chat.sendCurrentDraft()
    }
    private func applyCompact() {
        if let onHostedCompact { onHostedCompact() } else { chat.compact() }
    }
    private func applySetMode(_ active: Bool) {
        if let onHostedSetMode { onHostedSetMode(active) } else { chat.setMode(active: active) }
    }
    private func applyAbort() {
        if let onHostedAbort { onHostedAbort() } else { chat.abort() }
    }

    private var slashQuery: String? { ComposerCommands.slashQuery(uiState.draft) }
    private var slashItems: [BuiltinSlashCommand] {
        guard let slashQuery else { return [] }
        return ComposerCommands.filterBuiltinCommands(slashQuery)
    }
    private var skillItems: [ComposerSkill] {
        guard enableSkills, let slashQuery else { return [] }
        return ComposerCommands.filterSkills(skills, query: slashQuery)
    }
    private var seats: ComposerSeats {
        composerSeats(busy: uiState.busy, canSend: canSend, speechAvailable: speechAvailable, recording: voice.recording)
    }
    private var mentionRange: MentionQuery? {
        guard slashQuery == nil else { return nil }
        return ComposerCommands.mentionQuery(uiState.draft, caret: uiState.draft.utf16.count)
    }

    private var draftBinding: Binding<String> {
        Binding(get: { uiState.draft }, set: { applyDraft($0) })
    }
    private var canSend: Bool {
        !uiState.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !uiState.draftAttachments.isEmpty
            || !uiState.draftMentions.isEmpty
            || !uiState.draftQuotes.isEmpty
    }
    private var busySendNow: Bool {
        appearance.stringPref("busy_send", AppearanceDefaults.busySend) == "now"
    }
    private var speechAvailable: Bool {
        VoiceInputController.isAvailable(locale: locale)
    }
    private var showExpand: Bool {
        !uiState.draft.isEmpty && composerShowsExpand(lineCount: lineCount, expanded: expanded)
    }
    var body: some View {
        VStack(spacing: 6) {
            if let error = uiState.submitError ?? voice.error ?? fileError {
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
            if !uiState.queued.isEmpty { queuePanel }
            if slashQuery != nil { slashMenu }
            if mentionRange != nil { mentionMenu }
            if uiState.planModeActive { planChipRow }
            if !uiState.draftMentions.isEmpty || !uiState.draftQuotes.isEmpty { chipRow }
            composerCard
        }
        .frame(maxWidth: UiMetrics.composerMaxWidth)
        .padding(.top, UiMetrics.composerPadTop)
        .padding(.bottom, UiMetrics.composerPadBottom)
        .task(id: mentionRange?.query) {
            guard let range = mentionRange else {
                mentionItems = []
                mentionLoading = false
                return
            }
            mentionLoading = true
            mentionItems = await chat.fetchWorkspaceEntries(query: range.query, limit: 30)
            mentionLoading = false
        }
        .onChange(of: uiState.draft.isEmpty) { _, empty in
            if empty { expanded = false }
        }
        .fileImporter(isPresented: $showFiles, allowedContentTypes: [.item, .image, .movie], allowsMultipleSelection: true) { result in
            handleImport(result)
        }
        .photosPicker(isPresented: $showPhotos, selection: $photoItems,
                      maxSelectionCount: max(1, 8 - uiState.draftAttachments.count),
                      matching: .any(of: [.images, .videos]))
        .onChange(of: photoItems) { _, items in
            guard !items.isEmpty else { return }
            photoItems = []
            Task { await ingestPhotoItems(items) }
        }
        .fullScreenCover(isPresented: $showCamera) {
            CameraPicker(
                onImage: { image in
                    showCamera = false
                    markupImage = image
                },
                onCancel: { showCamera = false }
            )
            .ignoresSafeArea()
        }
        .sheet(isPresented: Binding(
            get: { markupImage != nil },
            set: { if !$0 { markupImage = nil } }
        )) {
            if let image = markupImage {
                ImageMarkupSheet(image: image, locale: locale) { next in
                    markupImage = nil
                    addCapturedImage(next)
                } onCancel: {
                    markupImage = nil
                }
            }
        }
    }

    private var compactLine: Bool {
        !expanded && lineCount <= 1 && uiState.draftAttachments.isEmpty
    }

    private var composerCard: some View {
        let radius = compactLine ? UiMetrics.composerRadius : UiMetrics.composerMultilineRadius
        let glow = fieldFocused && !reduceMotion
        return VStack(spacing: 0) {
            draftAttachmentRow
            HStack(alignment: compactLine ? .center : .bottom, spacing: 4) {
                if uiState.draft.isEmpty { addMenu }
                composerField
                    .padding(.leading, uiState.draft.isEmpty ? 0 : 12)
                seatActions
            }
            .overlay(alignment: .topTrailing) {
                if showExpand { expandButton }
            }
        }
        .padding(6)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous)
            .stroke(glow ? c.green.opacity(0.45) : c.borderStrong, lineWidth: 1))
        .shadow(
            color: glow ? c.green.opacity(0.18) : Color.black.opacity(UiMetrics.composerShadowAlpha(dark: c.dark) * 0.55),
            radius: glow ? 6 : 8,
            y: glow ? 0 : 2
        )
        .shadow(
            color: glow ? c.green.opacity(0.22) : Color.black.opacity(UiMetrics.composerShadowAlpha(dark: c.dark)),
            radius: glow ? 10 : UiMetrics.composerShadow,
            y: glow ? 0 : UiMetrics.composerShadowY
        )
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.15), value: fieldFocused)
        .padding(.horizontal, UiMetrics.composerInset)
    }

    private var composerField: some View {
        ComposerField(text: draftBinding, lineCount: $lineCount,
                      expanded: expanded, placeholder: "发消息…",
                      fontSize: UiMetrics.chatTextSize * scale,
                      textColor: UIColor(c.text), placeholderColor: UIColor(c.tertiary),
                      onFocusChange: { fieldFocused = $0 },
                      onComposingChange: { composing = $0 },
                      onDeleteOnEmpty: {
                          if let last = uiState.draftMentions.last {
                              chat.removeMention(last)
                          }
                      })
            .frame(maxWidth: .infinity)
    }

    private var slashMenu: some View {
        let items = slashItems
        let skillRows = skillItems
        return VStack(alignment: .leading, spacing: 0) {
            Text(locale == "en" ? "Commands" : "内置命令")
                .font(XTheme.chromeFont(11 * scale, weight: .semibold))
                .foregroundStyle(c.tertiary)
                .padding(.horizontal, 12).padding(.vertical, 6)
            if items.isEmpty && skillRows.isEmpty {
                Text(locale == "en" ? "No matching commands" : "没有匹配的命令")
                    .font(XTheme.chromeFont(12 * scale)).foregroundStyle(c.tertiary)
                    .padding(.horizontal, 12).padding(.vertical, 12)
            } else {
                ForEach(items, id: \.name) { command in
                    Button { chooseBuiltin(command) } label: {
                        HStack(spacing: 8) {
                            Text("/\(command.name)")
                                .font(XTheme.chromeFont(14 * scale, weight: .medium))
                                .foregroundStyle(c.text)
                            Text(locale == "en" ? command.descriptionEn : command.descriptionZh)
                                .font(XTheme.chromeFont(12 * scale))
                                .foregroundStyle(c.secondary)
                                .lineLimit(1)
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 12)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                if !skillRows.isEmpty {
                    Text(locale == "en" ? "Skills" : "技能")
                        .font(XTheme.chromeFont(11 * scale, weight: .semibold))
                        .foregroundStyle(c.tertiary)
                        .padding(.horizontal, 12).padding(.vertical, 6)
                    ForEach(skillRows) { skill in
                        Button { chooseSkill(skill) } label: {
                            HStack(spacing: 8) {
                                Text("/\(skill.name)")
                                    .font(XTheme.chromeFont(14 * scale, weight: .medium))
                                    .foregroundStyle(c.text)
                                Text(skill.description)
                                    .font(XTheme.chromeFont(12 * scale))
                                    .foregroundStyle(c.secondary)
                                    .lineLimit(1)
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 12)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.group, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.group, style: .continuous).stroke(c.borderStrong, lineWidth: 0.5))
        .padding(.horizontal, UiMetrics.composerInset)
    }

    private var mentionMenu: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(locale == "en" ? "References" : "引用工作区文件或文件夹")
                .font(.system(size: 11 * scale, weight: .semibold))
                .foregroundStyle(c.tertiary)
                .padding(.horizontal, 12).padding(.vertical, 6)
            if mentionLoading {
                Text(locale == "en" ? "Searching…" : "正在搜索…")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    .padding(.horizontal, 12).padding(.vertical, 12)
            } else if mentionItems.isEmpty {
                Text(locale == "en" ? "No matching files or folders" : "没有匹配的文件或文件夹")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    .padding(.horizontal, 12).padding(.vertical, 12)
            } else {
                ForEach(Array(mentionItems.enumerated()), id: \.offset) { _, entry in
                    Button { chooseMention(entry) } label: {
                        HStack(spacing: 8) {
                            Image(systemName: entry.kind == "dir" ? "folder" : "doc")
                                .font(.system(size: 13)).foregroundStyle(c.tertiary)
                            Text(entry.kind == "dir" ? "\(entry.path)/" : entry.path)
                                .font(.system(size: 14 * scale))
                                .foregroundStyle(c.text)
                                .lineLimit(1)
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 12)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.group, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.group, style: .continuous).stroke(c.borderStrong, lineWidth: 0.5))
        .padding(.horizontal, UiMetrics.composerInset)
    }

    private var chipRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(Array(uiState.draftQuotes.enumerated()), id: \.offset) { index, quote in
                    let firstLine = quote.split(separator: "\n").first.map(String.init) ?? ""
                    let label = firstLine.isEmpty
                        ? (locale == "en" ? "Quote" : "引用")
                        : String(firstLine.prefix(24))
                    composerChip(
                        symbol: "text.quote",
                        label: label,
                        removeLabel: locale == "en" ? "Remove quote" : "移除引用"
                    ) { chat.removeQuote(at: index) }
                }
                ForEach(Array(uiState.draftMentions.enumerated()), id: \.offset) { _, entry in
                    composerChip(
                        symbol: entry.kind == "dir" ? "folder" : "doc",
                        label: "@\(entry.path)",
                        removeLabel: locale == "en" ? "Remove reference" : "移除引用"
                    ) { chat.removeMention(entry) }
                }
            }
            .padding(.horizontal, UiMetrics.composerInset)
        }
    }

    private func composerChip(symbol: String, label: String, removeLabel: String, onRemove: @escaping () -> Void) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).font(.system(size: 13)).foregroundStyle(c.tertiary)
            Text(label).font(.system(size: 12 * scale)).foregroundStyle(c.text).lineLimit(1)
            Button(action: onRemove) {
                Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(c.tertiary)
                    .frame(width: 32, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(removeLabel)
        }
        .padding(.leading, 10)
        .frame(minHeight: 44)
        .background(c.surface)
        .clipShape(Capsule())
        .overlay(Capsule().stroke(c.borderStrong, lineWidth: 0.5))
    }

    private var queuePanel: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(locale == "en" ? "Queued (\(uiState.queued.count))" : "排队（\(uiState.queued.count)）")
                .font(.system(size: 11 * scale, weight: .semibold))
                .foregroundStyle(c.tertiary)
                .padding(.horizontal, 12).padding(.vertical, 6)
            ForEach(uiState.queued) { item in
                let editing = editingQueueId == item.id
                HStack(spacing: 4) {
                    if editing {
                        TextField("", text: $editingQueueText)
                            .font(.system(size: 14 * scale))
                            .foregroundStyle(c.text)
                            .textFieldStyle(.plain)
                            .padding(.horizontal, 4)
                        Button {
                            chat.updateQueued(item.id, text: editingQueueText)
                            editingQueueId = nil
                            editingQueueText = ""
                        } label: {
                            Image(systemName: "checkmark").frame(width: 44, height: 44).foregroundStyle(c.blue)
                        }.buttonStyle(.plain).accessibilityLabel(locale == "en" ? "Save queued message" : "保存排队消息")
                        Button { editingQueueId = nil; editingQueueText = "" } label: {
                            Image(systemName: "xmark").frame(width: 44, height: 44).foregroundStyle(c.tertiary)
                        }.buttonStyle(.plain).accessibilityLabel(locale == "en" ? "Cancel edit" : "取消编辑")
                    } else {
                        Text(item.text.isEmpty ? (locale == "en" ? "(attachments)" : "（附件）") : item.text)
                            .font(.system(size: 14 * scale))
                            .foregroundStyle(c.text)
                            .lineLimit(2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Button { editingQueueId = item.id; editingQueueText = item.text } label: {
                            Image(systemName: "pencil").frame(width: 44, height: 44).foregroundStyle(c.secondary)
                        }.buttonStyle(.plain).accessibilityLabel(locale == "en" ? "Edit queued message" : "编辑排队消息")
                        Button {
                            if editingQueueId == item.id { editingQueueId = nil }
                            chat.removeQueued(item.id)
                        } label: {
                            Image(systemName: "trash").frame(width: 44, height: 44).foregroundStyle(c.red)
                        }.buttonStyle(.plain).accessibilityLabel(locale == "en" ? "Delete queued message" : "删除排队消息")
                        Button { chat.sendQueuedNow(item.id) } label: {
                            Image(systemName: "arrow.up.circle").frame(width: 44, height: 44).foregroundStyle(c.blue)
                        }.buttonStyle(.plain).accessibilityLabel(locale == "en" ? "Send queued message now" : "立即发送")
                    }
                }
                .padding(.horizontal, 10)
                .frame(minHeight: 44)
            }
        }
        .padding(.vertical, 4)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.group, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.group, style: .continuous).stroke(c.border, lineWidth: 0.5))
        .padding(.horizontal, UiMetrics.composerInset)
    }

    private func chooseBuiltin(_ command: BuiltinSlashCommand) {
        if command.name == "compact" {
            applyDraft("")
            applyCompact()
            return
        }
        let rest = ComposerCommands.stripSlashToken(uiState.draft)
        applyDraft(rest)
        applySetMode(command.name == "plan")
    }

    private func chooseSkill(_ skill: ComposerSkill) {
        if let onHostedSkill {
            onHostedSkill(skill)
            return
        }
        applyDraft("/\(skill.name)")
        _ = applySend()
    }

    private func chooseMention(_ entry: WorkspaceEntry) {
        guard hostedState == nil else { return }
        guard let range = mentionRange else { return }
        let stripped = ComposerCommands.stripMentionQuery(uiState.draft, range: range)
        applyDraft(stripped.text)
        chat.addMention(WorkspaceEntry(path: entry.path, kind: entry.kind))
        mentionItems = []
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
        if !uiState.draftAttachments.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(uiState.draftAttachments) { file in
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
                openCamera()
            } label: {
                Label(locale == "en" ? "Camera" : "拍照", systemImage: "camera")
            }
            Button {
                showFiles = true
            } label: {
                Label(locale == "en" ? "Files" : "文件", systemImage: "doc")
            }
            Button {
                applySetMode(true)
            } label: {
                Label(locale == "en" ? "Plan" : "计划", systemImage: "list.bullet.clipboard")
            }
            Button {
                let next = appearance.stringPref("busy_send", AppearanceDefaults.busySend) == "now" ? "queue" : "now"
                appearance.setStringPref("busy_send", next)
            } label: {
                let now = appearance.stringPref("busy_send", AppearanceDefaults.busySend) == "now"
                Label(
                    locale == "en"
                        ? (now ? "While running: steer now (tap to queue)" : "While running: queue (tap to steer now)")
                        : (now ? "运行中发送：插话（点按改为排队）" : "运行中发送：排队（点按改为插话）"),
                    systemImage: "arrow.up.circle"
                )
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
            applySetMode(false)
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
    private var seatActions: some View {
        HStack(spacing: 2) {
            if seats.showMic {
                Button {
                    voice.toggle(locale: locale) { text in applyDraft(text) }
                } label: {
                    if seats.micPrimary {
                        actionCircle(systemName: voice.recording ? "stop.fill" : "waveform",
                                     fill: voice.recording ? c.red : c.primary,
                                     icon: voice.recording ? c.onDanger : c.primaryForeground,
                                     font: .system(size: 16, weight: .medium),
                                     accessibility: voice.recording ? "停止语音输入" : "语音输入")
                    } else {
                        Image(systemName: "waveform")
                            .font(.system(size: 16, weight: .medium))
                            .foregroundStyle(c.text)
                            .frame(width: UiMetrics.composerActionSize, height: UiMetrics.composerActionSize)
                            .overlay(Circle().stroke(c.borderStrong, lineWidth: 1))
                            .frame(width: UiMetrics.touchTarget, height: UiMetrics.composerFieldMinHeight)
                            .contentShape(Rectangle())
                            .accessibilityLabel("语音输入")
                    }
                }.buttonStyle(.plain)
            }
            if seats.showSend {
                let enabled = !seats.sendIsStop && composerSendEnabled(canSend: canSend, submitting: uiState.submitting) || seats.sendIsStop
                let label = seats.sendIsStop ? "停止" : (uiState.busy ? (busySendNow ? "插话" : "排队") : "发送")
                Button {
                    if composing { return }
                    if seats.sendIsStop {
                        applyAbort()
                    } else if applySend() {
                        expanded = false
                        dismissKeyboard()
                    }
                } label: {
                    actionCircle(systemName: seats.sendIsStop ? "stop.fill" : "arrow.up",
                                 fill: seats.sendIsStop ? c.red : (enabled ? c.primary : c.surfaceStrong),
                                 icon: seats.sendIsStop ? c.onDanger : (enabled ? c.primaryForeground : c.caption),
                                 accessibility: label)
                }
                .buttonStyle(.plain)
                .disabled(seats.sendIsStop ? false : !composerSendEnabled(canSend: canSend, submitting: uiState.submitting))
            }
        }
    }

    private func actionCircle(systemName: String, fill: Color, icon: Color,
                              font: Font = .system(size: 16, weight: .bold), accessibility: String) -> some View {
        Image(systemName: systemName)
            .font(font)
            .foregroundStyle(icon)
            .frame(width: UiMetrics.composerActionSize, height: UiMetrics.composerActionSize)
            .background(fill, in: Circle())
            .frame(width: UiMetrics.touchTarget, height: UiMetrics.composerFieldMinHeight)
            .contentShape(Rectangle())
            .accessibilityLabel(accessibility)
    }

    private func removeDraft(_ file: PendingAttachment) {
        if let index = uiState.draftAttachments.firstIndex(where: { $0.id == file.id }) {
            chat.removeAttachment(at: index)
        }
    }

    private func openCamera() {
        if uiState.draftAttachments.count >= 8 {
            fileError = "最多添加 8 个附件"
            return
        }
        guard UIImagePickerController.isSourceTypeAvailable(.camera) else {
            fileError = locale == "en" ? "Camera is not available" : "当前设备没有可用相机"
            return
        }
        showCamera = true
    }

    private func addCapturedImage(_ image: UIImage) {
        let data = image.jpegData(compressionQuality: 0.9) ?? Data()
        addFile(name: "image-\(UUID().uuidString.prefix(8)).jpg", data: data, mime: "image/jpeg")
    }

    private func openPhotoPicker() {
        if uiState.draftAttachments.count >= 8 {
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
    var onFocusChange: ((Bool) -> Void)? = nil
    var onComposingChange: ((Bool) -> Void)? = nil
    var onDeleteOnEmpty: (() -> Void)? = nil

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
            parent.onComposingChange?(textView.markedTextRange != nil)
            syncPlaceholder(in: textView)
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            parent.onFocusChange?(true)
        }

        func textViewDidEndEditing(_ textView: UITextView) {
            parent.onFocusChange?(false)
        }

        func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            parent.onComposingChange?(textView.markedTextRange != nil)
            if text.isEmpty, textView.text.isEmpty, range.length > 0 {
                parent.onDeleteOnEmpty?()
                return false
            }
            return true
        }

        func syncPlaceholder(in view: UITextView) {
            placeholder?.isHidden = !(view.text ?? "").isEmpty
            placeholder?.textColor = parent.placeholderColor
            placeholder?.font = view.font
        }
    }
}

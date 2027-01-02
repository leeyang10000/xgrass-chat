import SwiftUI
import UIKit
import UniformTypeIdentifiers
import UserNotifications

// MARK: - 3 Models

struct ModelsSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @State private var settingsValue: JSONValue = .object([:])
    @State private var providers: ProvidersPayload? = nil
    @State private var loading = true
    @State private var error: String? = nil
    @State private var busy = false
    @State private var notice: String? = nil
    @State private var editorTarget: JSONValue? = nil
    @State private var showEditor = false
    @State private var addWorkerKey = ""
    @State private var deleteTarget: ProviderView? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if loading && providers == nil {
                LoadingPane(text: "加载模型设置…")
            } else if let providers {
                let routes = catalogRoutes(providers)
                let workers = parseWorkers(providers.workerModels)
                let selected = Set(workers.map(\.key))
                let available = routes.filter { !selected.contains($0.key) }
                let chatKey = routeKey(provider: providers.activeProvider, model: providers.activeModel)
                let chatContextK = settingsValue.intOrNull("contextSizeK") ?? defaultContextSizeK
                let workerContextK = settingsValue.intOrNull("workerContextSizeK") ?? chatContextK
                let multiProvider = providers.providers.filter { !$0.models.isEmpty }.count > 1
                Text("添加提供商后即可使用其模型。API 密钥可选。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                SettingsGroup {
                    if providers.providers.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("还没有配置提供商").font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                            Text("添加一个提供商并配置模型后即可开始对话。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 16)
                    } else {
                        ForEach(Array(providers.providers.enumerated()), id: \.element.id) { index, provider in
                            if index > 0 { XDivider() }
                            HStack(spacing: 8) {
                                Button {
                                    editorTarget = providerJSON(provider)
                                    showEditor = true
                                } label: {
                                    HStack(spacing: 6) {
                                        Text(provider.displayName).font(.system(size: 15 * scale, weight: .medium)).foregroundStyle(c.text)
                                        if provider.source == "custom" {
                                            Text("自定义").font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                                        }
                                        if provider.ready {
                                            Circle().fill(c.green).frame(width: 8, height: 8)
                                        }
                                        if provider.id == providers.activeProvider {
                                            Text("使用中").font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
                                        }
                                    }
                                }.buttonStyle(.plain)
                                Spacer()
                                Button("编辑") {
                                    editorTarget = providerJSON(provider)
                                    showEditor = true
                                }.font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                                Button("删除") { deleteTarget = provider }
                                    .font(.system(size: 12 * scale)).foregroundStyle(c.red)
                            }
                            .padding(.horizontal, 14).padding(.vertical, 10)
                        }
                    }
                }
                SettingsGroup {
                    settingsActionRow(title: "添加模型提供商", hint: "从目录或自定义接口添加后即可选用模型。", action: "添加", enabled: !busy) {
                        editorTarget = nil
                        showEditor = true
                    }
                }
                Text("模型分配").font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
                Text("对话与后台 worker 使用同一份模型目录，但可以分别指定。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                if routes.isEmpty {
                    Text("先在上方添加模型提供商。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                } else {
                    SettingsGroup {
                        VStack(alignment: .leading, spacing: 3) {
                            Text("对话模型").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                            Text("主智能体在对话中使用的模型。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 12)
                        XDivider()
                        XSelectRow(
                            label: "对话模型",
                            options: routes.map { ($0.key, routeLabel($0, multiProvider: multiProvider)) },
                            value: chatKey,
                            enabled: !busy
                        ) { key in
                            let parts = key.split(separator: "\0", maxSplits: 1).map(String.init)
                            if parts.count == 2 { Task { await selectChat(provider: parts[0], model: parts[1]) } }
                        }
                        if let efforts = providers.reasoning?.efforts, !efforts.isEmpty {
                            XDivider()
                            XSelectRow(
                                label: "思考强度",
                                options: [("", "模型默认")] + efforts.map { ($0.id, $0.name) },
                                value: providers.thinking,
                                enabled: !busy
                            ) { level in
                                Task { await chooseThinking(level.isEmpty ? nil : level) }
                            }
                        }
                        XDivider()
                        ContextSizeField(
                            label: "对话上下文大小",
                            hint: "主对话使用的上限，填写 K（千 tokens），范围 8–1024。实际上限取模型窗口与此值的较小者；超过后自动压缩较早的历史。",
                            value: chatContextK,
                            saving: busy
                        ) { next in
                            Task { await saveContext(["contextSizeK": .number(Double(next))]) }
                        }
                    }
                    SettingsGroup {
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text("Worker 模型").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                                Spacer()
                                if !workers.isEmpty {
                                    Text("已启用 \(workers.count) 个").font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                                }
                            }
                            Text("主智能体会在分发任务时按难度和速度从中选择。未添加时，对话模型是唯一可用的 worker 模型。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 12)
                        XDivider()
                        XSelectRow(
                            label: "选择要启用的模型",
                            options: [("", "选择要启用的模型")] + available.map { ($0.key, routeLabel($0, multiProvider: multiProvider)) },
                            value: addWorkerKey,
                            enabled: !busy && !available.isEmpty
                        ) { addWorkerKey = $0 }
                        XDivider()
                        settingsActionRow(
                            title: "添加 Worker 模型",
                            hint: addWorkerKey.isEmpty ? "先选择要启用的模型。" : "加入后台 worker 可用目录。",
                            action: "添加",
                            enabled: !busy && !addWorkerKey.isEmpty
                        ) {
                            let parts = addWorkerKey.split(separator: "\0", maxSplits: 1).map(String.init)
                            if parts.count == 2 {
                                Task { await saveWorkers(workers + [WorkerRoute(provider: parts[0], model: parts[1], thinking: nil)]) }
                                addWorkerKey = ""
                            }
                        }
                        if workers.isEmpty {
                            Text("未添加，使用对话模型")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                                .padding(.horizontal, 14).padding(.vertical, 12)
                        } else {
                            ForEach(workers) { worker in
                                XDivider()
                                let route = routes.first { $0.key == worker.key }
                                let name = route.map { modelLabel($0.model) } ?? worker.model
                                let efforts = route.map { modelEffortOptions(providerId: $0.provider.id, model: $0.model, payload: providers) } ?? []
                                HStack {
                                    Text(name).font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text).lineLimit(1)
                                    if worker.key == chatKey {
                                        Text("对话模型").font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                                    }
                                    Spacer()
                                    Button("移除") {
                                        Task { await saveWorkers(workers.filter { $0.key != worker.key }) }
                                    }
                                    .font(.system(size: 12 * scale)).foregroundStyle(c.red)
                                    .disabled(busy)
                                }
                                .padding(.horizontal, 14).padding(.vertical, 10)
                                if !efforts.isEmpty {
                                    XSelectRow(
                                        label: "思考强度",
                                        options: [("", "模型默认")] + efforts,
                                        value: worker.thinking ?? "",
                                        enabled: !busy
                                    ) { level in
                                        Task {
                                            await saveWorkers(workers.map { item in
                                                guard item.key == worker.key else { return item }
                                                return WorkerRoute(provider: item.provider, model: item.model, thinking: level.isEmpty ? nil : level)
                                            })
                                        }
                                    }
                                }
                            }
                        }
                        XDivider()
                        ContextSizeField(
                            label: "Worker 上下文大小",
                            hint: "后台 worker 任务使用的上限，填写 K（千 tokens），范围 8–1024。未单独设置时跟随对话上下文大小。",
                            value: workerContextK,
                            saving: busy
                        ) { next in
                            Task { await saveContext(["workerContextSizeK": .number(Double(next))]) }
                        }
                    }
                }
                Text("模型提供商与 API Key 保存在节点；留空 API Key 不会覆盖已保存的密钥。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
            } else {
                ContentUnavailableViewSimple(icon: "exclamationmark.triangle", title: "加载失败", subtitle: error)
                XButton(text: "重试", kind: .secondary) { Task { await load() } }
            }
        }
        .task { await load() }
        .sheet(isPresented: $showEditor) {
            ProviderEditorView(
                settings: settings,
                editing: editorTarget,
                taken: Set((providers?.providers ?? []).map(\.id))
            ) {
                showEditor = false
                Task { await load() }
            }
        }
        .confirmationDialog("删除提供商「\(deleteTarget?.displayName ?? "")」？", isPresented: Binding(get: { deleteTarget != nil }, set: { if !$0 { deleteTarget = nil } }), titleVisibility: .visible) {
            Button("删除", role: .destructive) {
                if let provider = deleteTarget { Task { await deleteProvider(provider) } }
                deleteTarget = nil
            }
            Button("取消", role: .cancel) { deleteTarget = nil }
        } message: {
            Text("将从节点删除该提供商的配置与 API Key；若为当前提供商，节点会回退到其他可用配置。")
        }
    }

    private func providerJSON(_ provider: ProviderView) -> JSONValue {
        var obj: JSONValue = ["id": .string(provider.id), "displayName": .string(provider.displayName),
                              "baseUrl": .string(provider.baseUrl), "source": .string(provider.source),
                              "models": .array(provider.models.map { $0.toJSON() })]
        if !provider.env.isEmpty { obj.set("env", .array(provider.env.map { .string($0) })) }
        if !provider.baseUrlEnv.isEmpty { obj.set("baseUrlEnv", .array(provider.baseUrlEnv.map { .string($0) })) }
        if let retry = provider.retryMode { obj.set("retryMode", .string(retry)) }
        obj.set("hasApiKey", .bool(provider.hasApiKey))
        return obj
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            async let s = settings.getSettings()
            async let p = settings.getProviders()
            let (sv, pv) = try await (s, p)
            settingsValue = sv
            providers = pv
        } catch { self.error = friendlyError(error) }
    }

    private func deleteProvider(_ provider: ProviderView) async {
        busy = true
        defer { busy = false }
        do {
            providers = try await settings.deleteProvider(id: provider.id)
            notice = "已删除提供商"
        } catch { self.error = friendlyError(error) }
    }

    private func selectChat(provider: String, model: String) async {
        busy = true
        defer { busy = false }
        do {
            providers = try await settings.selectModel(provider: provider, model: model)
        } catch { self.error = friendlyError(error) }
    }

    private func chooseThinking(_ effort: String?) async {
        busy = true
        defer { busy = false }
        do {
            let patch: JSONValue = effort == nil ? ["thinkingClear": true] : ["thinking": .string(effort!)]
            settingsValue = try await settings.applySettings(patch)
            providers = try await settings.getProviders()
        } catch { self.error = friendlyError(error) }
    }

    private func saveWorkers(_ models: [WorkerRoute]) async {
        busy = true
        defer { busy = false }
        do {
            providers = try await settings.setWorkerModels(models.map { $0.json })
        } catch { self.error = friendlyError(error) }
    }

    private func saveContext(_ patch: JSONValue) async {
        busy = true
        defer { busy = false }
        do {
            settingsValue = try await settings.applySettings(patch)
        } catch { self.error = friendlyError(error) }
    }
}

private let defaultContextSizeK = 262
private let thinkingLevels = ["off", "minimal", "low", "medium", "high", "xhigh", "max"]
private let levelLabels: [String: String] = [
    "off": "Off", "minimal": "Minimal", "low": "Low", "medium": "Medium",
    "high": "High", "xhigh": "XHigh", "max": "Max",
]
private let wordCases: [String: String] = [
    "deepseek": "DeepSeek", "minimax": "MiniMax", "openai": "OpenAI",
    "xai": "xAI", "github": "GitHub", "glm": "GLM", "gpt": "GPT", "ai": "AI",
]

private struct WorkerRoute: Identifiable, Equatable {
    let provider: String
    let model: String
    let thinking: String?
    var key: String { "\(provider)\u{0}\(model)" }
    var id: String { key }
    var json: JSONValue {
        var obj: JSONValue = ["provider": .string(provider), "model": .string(model)]
        if let thinking, !thinking.isEmpty { obj.set("thinking", .string(thinking)) }
        return obj
    }
}

private struct CatalogRoute {
    let provider: ProviderView
    let model: ProviderModel
    var key: String { "\(provider.id)\u{0}\(model.id)" }
}

private struct ContextSizeField: View {
    let label: String
    let hint: String
    let value: Int
    let saving: Bool
    let onCommit: (Int) -> Void
    @State private var draft = ""
    @FocusState private var focused: Bool
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(label).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
            Text(hint).font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
            HStack(spacing: 8) {
                TextField("\(defaultContextSizeK)", text: $draft)
                    .keyboardType(.numberPad)
                    .focused($focused)
                    .disabled(saving)
                    .font(.system(size: 14 * scale))
                    .foregroundStyle(c.text)
                    .padding(.horizontal, 12)
                    .frame(minHeight: 46)
                    .background(c.bgSoft)
                    .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
                    .onSubmit { commit() }
                Text("K").font(.system(size: 14 * scale)).foregroundStyle(c.secondary)
            }
        }
        .padding(14)
        .onAppear { draft = "\(value)" }
        .onChange(of: value) { _, next in draft = "\(next)" }
        .onChange(of: focused) { _, isFocused in
            if !isFocused { commit() }
        }
    }

    private func commit() {
        let parsed = Int(draft.trimmingCharacters(in: .whitespacesAndNewlines))
        guard let parsed else {
            draft = "\(value)"
            return
        }
        let next = min(1024, max(8, parsed))
        draft = "\(next)"
        if next != value && !saving { onCommit(next) }
    }
}

private func catalogRoutes(_ payload: ProvidersPayload) -> [CatalogRoute] {
    payload.providers.flatMap { provider in provider.models.map { CatalogRoute(provider: provider, model: $0) } }
}

private func parseWorkers(_ models: [JSONValue]) -> [WorkerRoute] {
    models.compactMap { row in
        let provider = row.str("provider")
        let model = row.str("model")
        guard !provider.isEmpty, !model.isEmpty else { return nil }
        let thinking = row.strOrNull("thinking")
        return WorkerRoute(provider: provider, model: model, thinking: thinking?.isEmpty == false ? thinking : nil)
    }
}

private func routeKey(provider: String?, model: String?) -> String {
    guard let provider, let model, !provider.isEmpty, !model.isEmpty else { return "" }
    return "\(provider)\u{0}\(model)"
}

private func routeLabel(_ route: CatalogRoute, multiProvider: Bool) -> String {
    let name = modelLabel(route.model)
    return multiProvider ? "\(route.provider.displayName) · \(name)" : name
}

private func modelLabel(_ model: ProviderModel) -> String {
    let name = model.name.trimmingCharacters(in: .whitespacesAndNewlines)
    return (!name.isEmpty && name != model.id) ? name : formatModelName(model.id)
}

private func formatModelName(_ id: String) -> String {
    let base = id.split(separator: "/").last.map(String.init) ?? id
    let tokens = base.split { "-_ ".contains($0) }.map(String.init).filter { !$0.isEmpty }
    if tokens.isEmpty { return id }
    let cased = tokens.map(caseToken)
    if tokens.contains(where: { $0.range(of: #"\d\.\d"#, options: .regularExpression) != nil || $0.range(of: #"^v\d"#, options: [.regularExpression, .caseInsensitive]) != nil }) {
        return cased.joined(separator: "-")
    }
    var parts: [String] = []
    for token in cased {
        if let previous = parts.last, previous.allSatisfy(\.isNumber), token.allSatisfy(\.isNumber) {
            parts[parts.count - 1] = "\(previous).\(token)"
        } else {
            parts.append(token)
        }
    }
    return parts.joined(separator: " ")
}

private func caseToken(_ token: String) -> String {
    if let known = wordCases[token.lowercased()] { return known }
    if token.range(of: #"^v\d"#, options: [.regularExpression, .caseInsensitive]) != nil {
        return "V" + token.dropFirst()
    }
    if token.first?.isNumber == true { return token }
    return token.prefix(1).uppercased() + token.dropFirst()
}

private func modelEffortOptions(providerId: String, model: ProviderModel, payload: ProvidersPayload) -> [(String, String)] {
    if let stored = model.reasoningEfforts {
        if stored.boolValue == false { return [] }
        if let object = stored.objectValue {
            return thinkingLevels.compactMap { id in
                object[id] == nil ? nil : (id, levelLabels[id] ?? id)
            }
        }
    }
    if payload.activeProvider == providerId && payload.activeModel == model.id {
        return (payload.reasoning?.efforts ?? []).map { ($0.id, $0.name) }
    }
    return []
}

struct SettingsInfoLine: View {
    let label: String
    let value: String
    var chevron: Bool = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Text(label).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            Spacer(minLength: 8)
            Text(value).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
                .multilineTextAlignment(.trailing).lineLimit(4)
            if chevron { Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(c.caption) }
        }
    }
}

struct ModelPickerView: View {
    @ObservedObject var settings: SettingsRepository
    let payload: ProvidersPayload?
    let onDone: (String) -> Void
    @State private var busy = false
    @State private var error: String? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: "选择模型", onBack: { dismiss() })
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    if let error { XBanner(text: error, kind: .error) }
                    if let payload {
                        if payload.providers.isEmpty {
                            XBanner(text: "暂无提供商，请先添加提供商。", kind: .warn)
                        }
                        ForEach(payload.providers) { provider in
                            VStack(alignment: .leading, spacing: 6) {
                                Text(provider.displayName).font(.system(size: 13 * scale, weight: .semibold)).foregroundStyle(c.text)
                                ForEach(provider.models) { model in
                                    let active = payload.activeProvider == provider.id && payload.activeModel == model.id
                                    Button {
                                        busy = true
                                        Task {
                                            do {
                                                _ = try await settings.selectModel(provider: provider.id, model: model.id)
                                                onDone("已切换当前模型")
                                            } catch { self.error = friendlyError(error) }
                                            busy = false
                                        }
                                    } label: {
                                        HStack {
                                            Text(active ? "✓" : " ").foregroundStyle(c.blue).frame(width: 18)
                                            Text(model.name.isEmpty ? model.id : model.name).font(.system(size: 13 * scale)).foregroundStyle(c.text)
                                            Spacer()
                                        }
                                        .padding(10).background(active ? c.blueSoft : c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 10))
                                    }.buttonStyle(.plain).disabled(busy)
                                }
                            }
                            .padding(12).background(c.surface).clipShape(RoundedRectangle(cornerRadius: 16))
                        }
                    }
                }.padding(16)
            }
        }.background(c.bg.ignoresSafeArea())
    }
}

struct ProviderEditorView: View {
    @ObservedObject var settings: SettingsRepository
    let editing: JSONValue?
    var taken: Set<String> = []
    let onDone: () -> Void
    @State private var name = ""
    @State private var baseUrl = ""
    @State private var apiKey = ""
    @State private var modelsText = ""
    @State private var source = "custom"
    @State private var catalogId = ""
    @State private var env: [String] = []
    @State private var baseUrlEnv: [String] = []
    @State private var busy = false
    @State private var fetching = false
    @State private var error: String? = nil
    @State private var initialized = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.dismiss) private var dismiss

    private var editingId: String? { editing?.strOrNull("id") }
    private var isNew: Bool { editingId == nil }
    private var catalogMode: Bool { isNew && source == "catalog" }
    private var editingProvider: ProviderView? { editing.map { ProviderView.from($0) } }
    private var available: [CatalogProviderEntry] { ProviderCatalog.available(taken: taken) }
    private var selectedCatalog: CatalogProviderEntry? { ProviderCatalog.byId(catalogId) }

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: isNew ? "添加提供商" : "编辑提供商", onBack: { if !busy { dismiss() } })
            SettingsPageScroll {
                if let error { XBanner(text: error, kind: .error) }
                if isNew {
                    addModeRow
                    Text(catalogMode
                         ? "从内置目录中选择 OpenAI、Anthropic、Kimi 等提供商，填入其 API 密钥即可使用。保存后会自动使用该提供商的内置模型列表。"
                         : "连接中转站、自部署服务或其他兼容 OpenAI / Anthropic / Gemini 协议的接口，需填写 API 地址和模型。")
                        .font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                    if catalogMode {
                        if available.isEmpty {
                            Text("目录中的提供商都已添加，可以改用自定义模型 API。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                        } else {
                            XSelectRow(
                                label: "提供商",
                                options: available.map { ($0.id, $0.displayName) },
                                value: catalogId,
                                enabled: !busy
                            ) { pickCatalog($0) }
                        }
                    }
                }
                XFieldLabel(text: "名称")
                XTextField(placeholder: "例如：OpenAI", text: $name)
                XFieldLabel(text: "接口地址", hint: source != "custom" ? "目录提供商可留空，使用内置地址" : "以 http:// 或 https:// 开头")
                XTextField(placeholder: selectedCatalog?.baseUrl.isEmpty == false ? selectedCatalog!.baseUrl : "https://api.example.com/v1", text: $baseUrl)
                XFieldLabel(text: "API Key", hint: editingProvider?.hasApiKey == true ? "已配置密钥；留空保持不变" : "可选")
                XTextField(placeholder: editingProvider?.hasApiKey == true ? "已配置，留空不变" : "输入 API Key", text: $apiKey, secure: true)
                if catalogMode {
                    Text("保存后会自动使用该提供商的内置模型列表。")
                        .font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                } else {
                    HStack {
                        XFieldLabel(text: "模型列表（每行 id 或 id|显示名）")
                        Spacer()
                        XButton(
                            text: fetching ? "获取中…" : "获取模型",
                            kind: .secondary,
                            enabled: !fetching && (!baseUrl.isEmpty || selectedCatalog?.fetchesRemote == true)
                        ) { fetchRemote() }
                    }
                    XTextField(placeholder: "model-id\nmodel-2|显示名", text: $modelsText, axis: .vertical, lineLimit: 4...12)
                }
                XButton(text: busy ? "保存中…" : "保存提供商", kind: .primary, enabled: !busy, fullWidth: true) {
                    save()
                }
            }
        }
        .background(c.bg.ignoresSafeArea())
        .onAppear { bootstrap() }
    }

    private var addModeRow: some View {
        HStack(spacing: 2) {
            addModeChip("第三方模型提供商", selected: catalogMode, enabled: !available.isEmpty) {
                if let first = available.first { pickCatalog(first.id) }
            }
            addModeChip("自定义模型 API", selected: !catalogMode, enabled: true) {
                source = "custom"
                catalogId = ""
                env = []
                baseUrlEnv = []
                if editingId == nil { name = ""; baseUrl = ""; modelsText = "" }
            }
        }
        .padding(3)
        .background(c.bgSoft)
        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).stroke(c.border, lineWidth: 0.5))
    }

    private func addModeChip(_ title: String, selected: Bool, enabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 13 * scale, weight: selected ? .semibold : .medium))
                .foregroundStyle(!enabled ? c.caption : (selected ? c.text : c.secondary))
                .frame(maxWidth: .infinity, minHeight: 44)
                .background(selected ? c.surface : Color.clear)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func bootstrap() {
        guard !initialized else { return }
        initialized = true
        if let provider = editingProvider {
            name = provider.displayName
            baseUrl = provider.baseUrl
            source = provider.source
            env = provider.env
            baseUrlEnv = provider.baseUrlEnv
            modelsText = provider.models.map { model in
                model.name.isEmpty || model.name == model.id ? model.id : "\(model.id)|\(model.name)"
            }.joined(separator: "\n")
            return
        }
        if let first = available.first {
            pickCatalog(first.id)
        } else {
            source = "custom"
        }
    }

    private func pickCatalog(_ id: String) {
        guard let entry = ProviderCatalog.byId(id) else { return }
        catalogId = entry.id
        name = entry.displayName
        baseUrl = ""
        source = "catalog"
        env = entry.env
        baseUrlEnv = entry.baseUrlEnv
        modelsText = ""
        error = nil
    }

    private func parsedModels() -> [ProviderModel] {
        modelsText.split(separator: "\n").compactMap { line in
            let parts = line.split(separator: "|", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
            guard let id = parts.first, !id.isEmpty else { return nil }
            let display = parts.count > 1 && !parts[1].isEmpty ? parts[1] : id
            return ProviderModel(id: id, name: display)
        }
    }

    private func fetchRemote() {
        fetching = true
        error = nil
        Task {
            defer { fetching = false }
            do {
                let remote = try await settings.listRemoteModels(
                    baseUrl: baseUrl.trimmingCharacters(in: .whitespaces),
                    apiKey: apiKey.isEmpty ? nil : apiKey,
                    providerId: catalogId.isEmpty ? editingId : catalogId
                )
                if remote.isEmpty { error = "未获取到模型列表" }
                else {
                    modelsText = remote.map { $0.name.isEmpty || $0.name == $0.id ? $0.id : "\($0.id)|\($0.name)" }.joined(separator: "\n")
                }
            } catch { self.error = friendlyError(error) }
        }
    }

    private func save() {
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let base = baseUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedName.isEmpty else { error = "请填写名称"; return }
        if source == "custom" && isNew && base.isEmpty { error = "请填写接口地址"; return }
        if !base.isEmpty && !base.lowercased().hasPrefix("http://") && !base.lowercased().hasPrefix("https://") {
            error = "接口地址需以 http:// 或 https:// 开头"; return
        }
        let models = parsedModels()
        if source == "custom" && models.isEmpty { error = "至少添加一个模型"; return }
        var body: JSONValue = [
            "displayName": .string(trimmedName),
            "baseUrl": .string(base),
            "source": .string(source),
            "models": .array(models.map { $0.toJSON() }),
        ]
        if !env.isEmpty { body.set("env", .array(env.map { .string($0) })) }
        if !baseUrlEnv.isEmpty { body.set("baseUrlEnv", .array(baseUrlEnv.map { .string($0) })) }
        if let id = editingId {
            body.set("id", .string(id))
        } else if catalogMode {
            guard let catalogId = selectedCatalog?.id, !catalogId.isEmpty else { error = "请选择提供商"; return }
            if taken.contains(catalogId) { error = "该提供商已添加"; return }
            body.set("id", .string(catalogId))
        } else {
            let baseId = trimmedName.lowercased().replacingOccurrences(of: #"[^a-z0-9]+"#, with: "-", options: .regularExpression)
                .trimmingCharacters(in: CharacterSet(charactersIn: "-"))
            body.set("id", .string(baseId.isEmpty ? "provider" : baseId))
        }
        if !apiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            body.set("apiKey", .string(apiKey.trimmingCharacters(in: .whitespacesAndNewlines)))
        }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                _ = try await settings.saveProvider(body)
                onDone()
            } catch { self.error = friendlyError(error) }
        }
    }
}

// MARK: - 4 Search

struct SearchSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @State private var loading = true
    @State private var busy = false
    @State private var error: String? = nil
    @State private var notice: String? = nil
    @State private var provider = "off"
    @State private var mode = "balanced"
    @State private var hasKey = false
    @State private var apiKey = ""
    @State private var confirmClear = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if loading {
                LoadingPane(text: "加载搜索设置…")
            } else {
                Text("模型用这里的服务搜索公开网页。密钥只存在节点，不会发给模型。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                SettingsGroup {
                    XSelectRow(label: "搜索服务", options: [("off", "关闭"), ("bocha", "博查"), ("brave", "Brave"), ("deepseek", "DeepSeek"), ("duckduckgo", "DuckDuckGo")],
                               value: provider, enabled: !busy) { next in
                        let previous = provider
                        provider = next
                        var patch: JSONValue = ["webSearchProvider": .string(next), "webSearchMode": .string(mode)]
                        let trimmed = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
                        if next != "off" && next != "duckduckgo" && !trimmed.isEmpty {
                            patch.set("webSearchApiKey", .string(trimmed))
                        }
                        persist(patch, revert: { provider = previous }, success: {
                            if next != "off" && next != "duckduckgo" && !trimmed.isEmpty {
                                self.apiKey = ""
                                self.hasKey = true
                            }
                        })
                    }
                    if provider != "off" {
                        XDivider()
                        XSelectRow(
                            label: "搜索档位",
                            hint: "speed 只问第一个服务；balanced 失败才换下一个，并跟抓前两条正文；quality 合并多个服务，跟抓前四条。",
                            options: [("speed", "speed · 速度优先"), ("balanced", "balanced · 均衡（默认）"), ("quality", "quality · 质量优先")],
                            value: mode,
                            enabled: !busy
                        ) { next in
                            let previous = mode
                            mode = next
                            persist(["webSearchProvider": .string(provider), "webSearchMode": .string(next)], revert: { mode = previous })
                        }
                        if provider == "duckduckgo" {
                            Text("DuckDuckGo 不需要密钥。它没有官方搜索接口，验证页或国内网络都可能导致搜不到。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                                .padding(.horizontal, 14).padding(.bottom, 12)
                        } else {
                            XDivider()
                            VStack(alignment: .leading, spacing: 6) {
                                Text("API 密钥").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                                if provider == "deepseek" {
                                    Text("使用 DeepSeek 官方 Search / Fetch。密钥只存在节点，不会发给模型。")
                                        .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                                }
                                XTextField(
                                    placeholder: hasKey ? "已保存，输入新密钥后自动更新" : "输入密钥",
                                    text: $apiKey,
                                    secure: true,
                                    enabled: !busy,
                                    onSubmit: { commitKey() }
                                )
                                Text(hasKey ? "已保存密钥；留空保持不变。" : "尚未配置密钥。")
                                    .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                            }
                            .padding(.horizontal, 14).padding(.vertical, 12)
                        }
                    }
                    if hasKey {
                        XDivider()
                        Button("清除密钥") { confirmClear = true }
                            .font(.system(size: 14 * scale))
                            .foregroundStyle(c.red)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 14).padding(.vertical, 14)
                            .disabled(busy)
                    }
                }
            }
        }
        .task { await load() }
        .confirmationDialog("清除搜索密钥？", isPresented: $confirmClear, titleVisibility: .visible) {
            Button("清除", role: .destructive) {
                persist(["webSearchClearKey": .bool(true)], revert: {}, success: { self.hasKey = false; self.apiKey = ""; self.notice = "密钥已清除" })
            }
            Button("取消", role: .cancel) {}
        } message: { Text("将明确清除节点保存的联网搜索 API Key。") }
    }

    private func commitKey() {
        let trimmed = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !busy else { return }
        persist(
            ["webSearchProvider": .string(provider), "webSearchMode": .string(mode), "webSearchApiKey": .string(trimmed)],
            revert: {},
            success: { self.apiKey = ""; self.hasKey = true; self.notice = "密钥已保存" }
        )
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            let raw = try await settings.getSettings()
            provider = raw.str("webSearchProvider", "off").isEmpty ? "off" : raw.str("webSearchProvider", "off")
            mode = raw.str("webSearchMode", "balanced").isEmpty ? "balanced" : raw.str("webSearchMode", "balanced")
            hasKey = raw.bool("webSearchHasKey")
            apiKey = ""
        } catch { self.error = friendlyError(error) }
    }

    private func persist(_ patch: JSONValue, revert: @escaping () -> Void, success: (() -> Void)? = nil) {
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                _ = try await settings.applySettings(patch)
                notice = "已保存"
                success?()
            } catch {
                revert()
                self.error = friendlyError(error)
            }
        }
    }
}

// MARK: - 5 Voice

struct VoiceSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    var api: HarnessAPI?
    var locale: String = "zh"
    @Environment(\.xColors) private var c
    @State private var saving = false

    private var prefs: VoicePrefs { settings.voicePrefs }

    var body: some View {
        SettingsPageScroll {
            Text("语音助手只保存在这台设备上，不会同步到其他客户端。")
                .font(.system(size: 12))
                .foregroundStyle(c.tertiary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 4)
            SettingsGroup {
                XToggleRow(
                    title: "自动朗读回复",
                    subtitle: "助手回复完成后，自动用所选 TTS 模型朗读。",
                    isOn: binding(\.autoTts),
                    enabled: !saving
                )
                XDivider()
                XSelectRow(
                    label: "使用 TTS 模型",
                    hint: "手动朗读和自动朗读都使用这个模型，在节点上运行。",
                    options: VoiceCatalog.ttsIds.map { ($0, VoiceCatalog.ttsLabel($0)) },
                    value: prefs.ttsModel,
                    enabled: !saving
                ) { update(\.ttsModel, $0) }
            }
            SettingsGroup {
                XToggleRow(
                    title: "自动语音识别",
                    subtitle: "连接节点后提前启动所选 ASR 模型。关闭则在按住说话时再启动。",
                    isOn: binding(\.autoAsr),
                    enabled: !saving
                )
                XDivider()
                XSelectRow(
                    label: "使用 ASR 模型",
                    hint: "语音输入使用这个模型识别，在节点上运行。",
                    options: VoiceCatalog.asrIds.map { ($0, VoiceCatalog.asrLabel($0)) },
                    value: prefs.asrModel,
                    enabled: !saving
                ) { update(\.asrModel, $0) }
                XDivider()
                XSelectRow(
                    label: "停止识别后自动发送",
                    hint: "结束语音输入后，把识别结果作为消息发出。",
                    options: [("true", "自动发送"), ("false", "仅填入输入框")],
                    value: prefs.autoAsrSend ? "true" : "false",
                    enabled: !saving
                ) { update(\.autoAsrSend, $0 == "true") }
            }
        }
    }

    private func binding(_ field: WritableKeyPath<VoicePrefs, Bool>) -> Binding<Bool> {
        Binding(get: { prefs[keyPath: field] }, set: { update(field, $0) })
    }

    private func update<Value>(_ field: WritableKeyPath<VoicePrefs, Value>, _ value: Value) {
        let previous = prefs
        var next = previous
        next[keyPath: field] = value
        if next == previous { return }
        settings.setVoicePrefs(next)
        let start = next.modelsToStart(after: previous)
        guard start.autoTts || start.autoAsr, let api else { return }
        saving = true
        Task {
            defer { saving = false }
            await VoiceEnsure.autoStart(api: api, prefs: start, locale: locale)
        }
    }
}

// MARK: - 6 General

struct GeneralSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @ObservedObject var appearance: AppearanceController
    @State private var loading = true
    @State private var saving = false
    @State private var error: String? = nil
    @State private var notice: String? = nil
    @State private var values: [String: String] = [:]
    @State private var codeCollapsed = true
    @State private var unlimitedThinking = true
    @State private var permission = "workspace-write"
    @State private var workdir = ""
    @State private var confirmDanger = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private let appearanceFields: [(key: String, title: String, hint: String, fallback: String, options: [(String, String)])] = [
        ("busySend", "繁忙时的发送行为", "智能体运行时，发送按钮按这里的选项执行。", "queue", [("queue", "排队发送"), ("now", "立即发送")]),
        ("afterDispatch", "分发完任务后", "选择主智能体派发任务后的行为：等待子智能体完成后由主智能体给出简短结论，或立即把输入框交还给你。", "continue", [("continue", "继续"), ("wait", "等待")]),
        ("multiTask", "多任务处理", "选择派发任务的执行方式：并行时不同子智能体同时工作；串行时一次只执行一个任务，其余排队等候。", "parallel", [("serial", "串行"), ("parallel", "并行")]),
        ("onCrashTasks", "应用异常退出后的未完成任务", "应用异常退出后，启动时如何处理仍标记为运行中的任务。", "stop", [("stop", "停止"), ("continue", "继续")]),
        ("onInterrupt", "中断任务", "主智能体中断任务时，是让子智能体收尾，还是立即停止。", "stop", [("stop", "立即停止"), ("message", "告知停止")]),
        ("imageRead", "读取图片方式", "直接读把图片随消息一起发给模型；工具读只给文件路径，模型需要时再调用 read_image。", "tool", [("tool", "工具读"), ("direct", "直接读")]),
        ("transcriptView", "工作步骤展示", "选择希望看到多少工具调用细节", "compact", [("compact", "简洁"), ("standard", "标准"), ("detailed", "详细"), ("verbose", "完全展开")]),
        ("collapseTiming", "工作步骤收起时机", "选择何时自动收起工作步骤", "completion", [("completion", "回答结束后"), ("next-input", "下次有新消息时")]),
        ("foldedReplies", "收起后显示的回复", "工作步骤收起后，保留哪些助手回复", "final", [("all", "全部回复"), ("final", "仅最终回答")]),
    ]

    private var permissionOptions: [(String, String)] {
        [("read-only", "仅可查看"), ("workspace-write", "工作区内修改"), ("danger-full-access", "完全权限")]
    }

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if loading {
                LoadingPane(text: "加载通用设置…")
            } else {
                SettingsGroup {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("工作区").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                        Text("工作目录").font(.system(size: 12 * scale)).foregroundStyle(c.text)
                        XTextField(
                            placeholder: "~/.xgrass-chat/workspace",
                            text: .constant(workdir.isEmpty ? "~/.xgrass-chat/workspace" : workdir),
                            enabled: false
                        )
                        Text("工作目录暂不支持修改。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    }
                    .padding(14)
                }
                SettingsGroup {
                    ForEach(Array(appearanceFields.enumerated()), id: \.element.key) { index, field in
                        if index > 0 { XDivider() }
                        XSelectRow(label: field.title, hint: field.hint, options: field.options, value: current(field.key, field.fallback), enabled: !saving) { next in
                            saveAppearance(field.key, next, fallback: field.fallback)
                        }
                    }
                    XDivider()
                    XSelectRow(
                        label: "代码块默认折叠",
                        hint: "新代码块先收起，可逐块展开",
                        options: [("true", "默认折叠"), ("false", "默认展开")],
                        value: codeCollapsed ? "true" : "false",
                        enabled: !saving
                    ) { next in
                        let nextBool = next == "true"
                        codeCollapsed = nextBool
                        saveAppearance("codeBlockCollapsed", next, fallback: nextBool ? "false" : "true", bool: nextBool)
                    }
                    XDivider()
                    XSelectRow(
                        label: "允许无限思考",
                        hint: "放开思考时长上限，由模型自行安排超长推理；不会因过长而中断本轮另开一轮。明显的重复循环仍会中断。",
                        options: [("true", "允许"), ("false", "不允许")],
                        value: unlimitedThinking ? "true" : "false",
                        enabled: !saving
                    ) { next in
                        let nextBool = next == "true"
                        unlimitedThinking = nextBool
                        saveAppearance(
                            "allowUnlimitedThinking",
                            next,
                            fallback: nextBool ? "false" : "true",
                            bool: nextBool
                        )
                    }
                }
                SettingsGroup {
                    XSelectRow(
                        label: "访问模式",
                        hint: "控制智能体可以读取和修改哪些文件，对之后运行立即生效。",
                        options: permissionOptions,
                        value: permission,
                        enabled: !saving
                    ) { next in
                        if next == "danger-full-access" && permission != "danger-full-access" { confirmDanger = true }
                        else { saveSettings("permission", next) }
                    }
                }
                Text("桌面自启与截图快捷键不适用于 iOS，已隐藏。").font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
            }
        }
        .task { await load() }
        .confirmationDialog("放宽节点权限？", isPresented: $confirmDanger, titleVisibility: .visible) {
            Button("确认放开", role: .destructive) { saveSettings("permission", "danger-full-access") }
            Button("取消", role: .cancel) {}
        } message: { Text("「完全访问」允许节点上的智能体读写工作区之外的文件并执行更高权限操作。请确认你信任当前任务与节点。") }
    }

    private func current(_ field: String, _ fallback: String) -> String {
        if field == "busySend" { return appearance.stringPref("busy_send", AppearanceDefaults.busySend) }
        return values[field] ?? fallback
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            let raw = try await settings.getSettings()
            codeCollapsed = raw.bool("codeBlockCollapsed", true)
            unlimitedThinking = raw.bool("allowUnlimitedThinking", true)
            permission = raw.str("permission", "workspace-write").isEmpty ? "workspace-write" : raw.str("permission", "workspace-write")
            workdir = raw.str("workdir")
            for field in appearanceFields {
                if field.key != "busySend" { values[field.key] = raw.str(field.key, field.fallback) }
            }
        } catch { self.error = friendlyError(error) }
    }

    private func saveAppearance(_ field: String, _ value: String, fallback: String, bool: Bool? = nil) {
        let previous = values[field] ?? fallback
        values[field] = value
        if field == "busySend" { appearance.setStringPref("busy_send", value) }
        if field == "codeBlockCollapsed" { codeCollapsed = bool ?? (value == "1") }
        if field == "allowUnlimitedThinking" { unlimitedThinking = bool ?? (value != "0" && value != "false") }
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                let jsonValue: JSONValue
                if let bool { jsonValue = .bool(bool) }
                else if field == "contextSizeK" { jsonValue = .number(Double(value) ?? 0) }
                else { jsonValue = .string(value) }
                _ = try await settings.applyAppearance([field: jsonValue])
                notice = "已保存"
            } catch {
                self.error = friendlyError(error)
                if field != "busySend" && field != "codeBlockCollapsed" && field != "allowUnlimitedThinking" { values[field] = previous }
                if field == "codeBlockCollapsed" { codeCollapsed = !(bool ?? false) }
                if field == "allowUnlimitedThinking" { unlimitedThinking = !(bool ?? true) }
                notice = nil
            }
        }
    }

    private func saveSettings(_ field: String, _ value: String) {
        let previous = permission
        permission = value
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                _ = try await settings.applySettings(["permission": .string(value)])
                notice = "已保存"
            } catch {
                self.error = friendlyError(error)
                permission = previous
                notice = nil
            }
        }
    }
}

// MARK: - 6 Browser

struct BrowserSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @State private var loading = true
    @State private var saving = false
    @State private var error: String? = nil
    @State private var notice: String? = nil
    @State private var settingsValue: JSONValue = .object([:])
    @State private var pathDraft = ""
    @State private var savedPath = ""
    @State private var confirmClear = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if loading {
                LoadingPane(text: "加载浏览器设置…")
            } else {
                let status = settingsValue.obj("browserStatus")
                let enabled = settingsValue.bool("browserEnabled")
                let persistLogin = settingsValue.bool("browserPersistLogin", true)
                Text("使用节点上已安装的 Microsoft Edge 或 Google Chrome。浏览器运行在节点机器上，不在手机上运行。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                SettingsGroup {
                    XToggleRow(title: "浏览器", subtitle: "允许子智能体在节点上打开和操作网页",
                               isOn: Binding(get: { enabled }, set: { save("browserEnabled", .bool($0)) }), enabled: !saving)
                    if enabled {
                        XDivider()
                        XSelectRow(
                            label: "网页操作授权",
                            hint: "总是允许：直接导航和操作网页，不弹窗。询问用户：操作前按站点询问。",
                            options: [("always", "总是允许"), ("ask", "询问用户")],
                            value: settingsValue.str("browserAutoApprove", "always").isEmpty ? "always" : settingsValue.str("browserAutoApprove", "always"),
                            enabled: !saving
                        ) { save("browserAutoApprove", .string($0)) }
                        let origins = settingsValue.strList("browserAlwaysAllowOrigins")
                        if !origins.isEmpty {
                            Text("已记住来源：\(origins.joined(separator: ", "))").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                                .padding(.horizontal, 14).padding(.bottom, 8)
                        }
                        XDivider()
                        XToggleRow(title: "无头运行", subtitle: "推荐开启。关闭后可显示真实浏览器窗口，便于登录或观察任务。",
                                   isOn: Binding(get: { settingsValue.bool("browserHeadless", true) }, set: { save("browserHeadless", .bool($0)) }), enabled: !saving)
                        XDivider()
                        XToggleRow(title: "记住 worker 浏览器登录",
                                   subtitle: persistLogin ? "所有 worker 任务共用一份仅属于 xgrass 的浏览器资料。" : "每个任务使用隔离的临时浏览器上下文，任务结束即销毁。",
                                   isOn: Binding(get: { persistLogin }, set: { save("browserPersistLogin", .bool($0)) }), enabled: !saving)
                        XDivider()
                        settingsActionRow(
                            title: "清除 worker 浏览器资料",
                            hint: "删除 xgrass worker 专用资料、记住的登录和旧回写残留。有任务正在使用时会拒绝清除。",
                            action: "清除",
                            danger: true,
                            enabled: !saving && !settingsValue.bool("browserProfileBusy") && status?.bool("busy") != true
                        ) { confirmClear = true }
                    }
                }
                if enabled {
                    SettingsGroup {
                        settingsActionRow(
                            title: "本机浏览器引擎",
                            hint: browserStatusHint(status),
                            action: "重新检测",
                            enabled: !saving
                        ) { Task { await recheck() } }
                        if settingsValue.bool("browserRestartRequired") || status?.bool("restartRequired") == true {
                            Text("浏览器路径或无头模式已更改。请重启节点或关闭 Browser 后再使用新设置；已打开的标签不会被自动丢弃。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.amber)
                                .padding(.horizontal, 14).padding(.bottom, 12)
                        }
                        let candidates = status?.objects("candidates") ?? []
                        if !candidates.isEmpty {
                            XDivider()
                            VStack(alignment: .leading, spacing: 8) {
                                Text("检测到的本机引擎").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                                ForEach(Array(candidates.enumerated()), id: \.offset) { _, candidate in
                                    let available = candidate.bool("available")
                                    Text("\(browserSourceLabel(candidate.strOrNull("source"))) · \(candidate.str("path")) · \(available ? "有效" : "不可用")")
                                        .font(.system(size: 12 * scale)).foregroundStyle(available ? c.secondary : c.amber)
                                }
                            }
                            .padding(.horizontal, 14).padding(.vertical, 12)
                        }
                    }
                    SettingsGroup {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("浏览器可执行文件（可选覆盖）").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                            Text("msedge.exe 或 chrome.exe 的完整路径；留空按 Edge → Chrome 自动检测。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                            XTextField(placeholder: "自动检测", text: $pathDraft, enabled: !saving, onSubmit: {
                                if pathDraft.trimmingCharacters(in: .whitespaces) != savedPath {
                                    save("browserExecutablePath", .string(pathDraft.trimmingCharacters(in: .whitespaces)))
                                }
                            })
                            HStack {
                                XButton(text: "应用", kind: .primary, enabled: !saving && pathDraft.trimmingCharacters(in: .whitespaces) != savedPath) {
                                    save("browserExecutablePath", .string(pathDraft.trimmingCharacters(in: .whitespaces)))
                                }
                                if !savedPath.isEmpty {
                                    XButton(text: "自动检测", kind: .secondary, enabled: !saving) {
                                        save("browserExecutablePath", .string(""))
                                    }
                                }
                            }
                        }
                        .padding(.horizontal, 14).padding(.vertical, 12)
                    }
                }
            }
        }
        .task { await load() }
        .confirmationDialog("清理节点浏览器资料？", isPresented: $confirmClear, titleVisibility: .visible) {
            Button("清理", role: .destructive) { clearProfile() }
            Button("取消", role: .cancel) {}
        } message: { Text("将清除节点浏览器保存的 Cookie、登录状态与缓存。") }
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            settingsValue = try await settings.getSettings()
            savedPath = settingsValue.str("browserExecutablePath")
            pathDraft = savedPath
        } catch { self.error = friendlyError(error) }
    }

    private func save(_ field: String, _ value: JSONValue) {
        let previous = settingsValue
        settingsValue.set(field, value)
        if field == "browserExecutablePath" { savedPath = value.stringValue ?? "" }
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                let raw = try await settings.applySettings([field: value])
                if field == "browserExecutablePath" {
                    settingsValue = try await settings.getSettings()
                    savedPath = settingsValue.str("browserExecutablePath")
                    pathDraft = savedPath
                }
                _ = raw
                notice = "已保存"
            } catch {
                settingsValue = previous
                self.error = friendlyError(error)
                notice = nil
            }
        }
    }

    private func clearProfile() {
        saving = true
        Task {
            defer { saving = false }
            do {
                _ = try await settings.clearBrowserProfile()
                notice = "已清理浏览器资料"
            } catch { self.error = friendlyError(error) }
        }
    }

    private func recheck() async {
        saving = true
        error = nil
        defer { saving = false }
        do {
            settingsValue = try await settings.getSettings()
            savedPath = settingsValue.str("browserExecutablePath")
            if pathDraft.trimmingCharacters(in: .whitespaces) == savedPath || pathDraft.isEmpty {
                pathDraft = savedPath
            }
            notice = "已刷新引擎检测"
        } catch { self.error = friendlyError(error) }
    }
}

// MARK: - 7 Desktop

struct DesktopSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @State private var loading = true
    @State private var saving = false
    @State private var error: String? = nil
    @State private var notice: String? = nil
    @State private var settingsValue: JSONValue = .object([:])
    @State private var cuaStatus: JSONValue? = nil
    @State private var confirmSystemInput = false
    @State private var confirmRevoke = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if loading {
                LoadingPane(text: "加载桌面设置…")
            } else {
                let enabled = settingsValue.bool("cuaEnabled")
                let allowed = settingsValue.strList("cuaAlwaysAllowApps")
                Text("允许子智能体观察并操作节点桌面应用。桌面控制运行在节点机器上，手机上不运行本地 CUA。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                SettingsGroup {
                    XToggleRow(title: "桌面", subtitle: "允许子智能体观察并操作桌面应用。桌面同一时刻只交给一个任务。",
                               isOn: Binding(get: { enabled }, set: { save("cuaEnabled", .bool($0)) }), enabled: !saving)
                    if enabled {
                        XDivider()
                        XSelectRow(
                            label: "桌面操作授权",
                            hint: "询问用户（默认）：首次操作未记住的应用时弹窗。总是允许：不再弹窗。",
                            options: [("ask", "询问用户"), ("always", "总是允许")],
                            value: settingsValue.str("cuaAutoApprove", "ask").isEmpty ? "ask" : settingsValue.str("cuaAutoApprove", "ask"),
                            enabled: !saving
                        ) { save("cuaAutoApprove", .string($0)) }
                        XDivider()
                        XToggleRow(title: "允许真实键盘和鼠标", subtitle: "默认关闭。只有任务确实需要真实输入时才打开；它会直接影响节点的真实桌面。",
                                   isOn: Binding(get: { settingsValue.bool("cuaAllowSystemInput") }, set: { next in
                            if next { confirmSystemInput = true } else { save("cuaAllowSystemInput", .bool(false)) }
                        }), enabled: !saving)
                        XDivider()
                        settingsActionRow(
                            title: "驱动状态",
                            hint: cuaStatusHint(cuaStatus),
                            action: "检查",
                            enabled: !saving
                        ) { checkCua() }
                        if !allowed.isEmpty {
                            XDivider()
                            settingsActionRow(
                                title: "已授权的应用",
                                hint: allowed.joined(separator: "、"),
                                action: "全部撤销",
                                danger: true,
                                enabled: !saving
                            ) { confirmRevoke = true }
                        }
                    }
                }
                if enabled {
                    Text("支持 Windows 10/11、macOS 14+、以及 X11/XWayland 的 Linux。原生 Wayland 通常能读无障碍树，但截图或输入可能被拒绝。")
                        .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                }
            }
        }
        .task { await load() }
        .confirmationDialog("允许节点系统级输入？", isPresented: $confirmSystemInput, titleVisibility: .visible) {
            Button("允许", role: .destructive) { save("cuaAllowSystemInput", .bool(true)) }
            Button("取消", role: .cancel) {}
        } message: { Text("系统级输入允许节点桌面控制键盘与鼠标，能操作本机任意应用。请确认你信任该节点与正在运行的任务。") }
        .confirmationDialog("撤销节点桌面授权？", isPresented: $confirmRevoke, titleVisibility: .visible) {
            Button("撤销", role: .destructive) { revokeCua() }
            Button("取消", role: .cancel) {}
        } message: { Text("将清除节点记住的桌面应用与系统输入许可。") }
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            settingsValue = try await settings.getSettings()
            cuaStatus = settingsValue.obj("cuaStatus")
        } catch { self.error = friendlyError(error) }
    }

    private func save(_ field: String, _ value: JSONValue) {
        let previous = settingsValue
        settingsValue.set(field, value)
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                _ = try await settings.applySettings([field: value])
                notice = "已保存"
            } catch {
                settingsValue = previous
                self.error = friendlyError(error)
                notice = nil
            }
        }
    }

    private func checkCua() {
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                cuaStatus = try await settings.checkCua()
                notice = "已检查节点桌面授权状态"
            } catch { self.error = friendlyError(error) }
        }
    }

    private func revokeCua() {
        saving = true
        Task {
            defer { saving = false }
            do {
                _ = try await settings.revokeCua()
                notice = "已撤销授权"
                settingsValue = try await settings.getSettings()
                cuaStatus = settingsValue.obj("cuaStatus")
            } catch { self.error = friendlyError(error) }
        }
    }
}

// MARK: - 8 Proxy

struct ProxySettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @State private var loading = true
    @State private var busy = false
    @State private var error: String? = nil
    @State private var notice: String? = nil
    @State private var saved = ""
    @State private var address = ""
    @State private var enabled = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if loading {
                LoadingPane(text: "加载代理设置…")
            } else {
                Text("配置的是节点访问外网时使用的 HTTP 代理，不会修改手机的网络设置。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                SettingsGroup {
                    XToggleRow(
                        title: "启用代理",
                        subtitle: "模型请求、联网搜索和模型列表共用这个代理；沙箱里的命令不经过它。",
                        isOn: Binding(get: { enabled }, set: { next in
                            enabled = next
                            if next {
                                if !address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                    persist(enabled: true, address: address)
                                }
                            } else {
                                persist(enabled: false, address: address)
                            }
                        }),
                        enabled: !busy
                    )
                }
                SettingsGroup {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("代理地址").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                        XTextField(
                            placeholder: "http://127.0.0.1:7890",
                            text: $address,
                            keyboard: .URL,
                            enabled: enabled && !busy,
                            onSubmit: { commitAddress() }
                        )
                        Text("支持 http:// 和 socks5://。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    }
                    .padding(.horizontal, 14).padding(.vertical, 12)
                }
                Text("国内访问 DuckDuckGo 或部分推理网关时填写；关闭表示直连。进程环境里的 HTTP_PROXY 只在从未设置过代理时作为缺省。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
            }
        }
        .task { await load() }
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            let raw = try await settings.getSettings()
            saved = raw.str("httpProxy").trimmingCharacters(in: .whitespaces)
            enabled = !saved.isEmpty
            if !saved.isEmpty { address = saved }
        } catch { self.error = friendlyError(error) }
    }

    private func commitAddress() {
        guard enabled else { return }
        persist(enabled: true, address: address)
    }

    private func persist(enabled nextEnabled: Bool, address nextAddress: String) {
        let trimmed = nextAddress.trimmingCharacters(in: .whitespacesAndNewlines)
        if nextEnabled && trimmed.isEmpty {
            error = "启用代理时请填写地址。"
            return
        }
        let value = nextEnabled ? trimmed : ""
        if value == saved { return }
        let previousSaved = saved
        let previousEnabled = !saved.isEmpty
        let previousAddress = address
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                let raw = try await settings.applySettings(["httpProxy": .string(value)])
                saved = raw.str("httpProxy", value).trimmingCharacters(in: .whitespaces)
                enabled = !saved.isEmpty
                if !saved.isEmpty { address = saved }
                notice = saved.isEmpty ? "已恢复直连" : "已保存节点代理"
            } catch {
                saved = previousSaved
                enabled = previousEnabled
                address = previousAddress
                self.error = friendlyError(error)
                notice = nil
            }
        }
    }
}

// MARK: - 9 Skills

struct SkillsSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @State private var loading = true
    @State private var busy = false
    @State private var error: String? = nil
    @State private var notice: String? = nil
    @State private var skills: [JSONValue] = []
    @State private var diagnostics: [JSONValue] = []
    @State private var importOpen = false
    @State private var importSource = ""
    @State private var importFileName: String? = nil
    @State private var importFileData: Data? = nil
    @State private var showImportPicker = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if loading {
                LoadingPane(text: "加载技能列表…")
            } else {
                Text("工作区 .xgrass-chat/skills 下的 SKILL.md。模型按目录按需加载；可导入 zip / Markdown，或粘贴 npx skills add 命令，也可对模型隐藏。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                SettingsGroup {
                    settingsActionRow(
                        title: "导入技能",
                        hint: "上传 zip / Markdown，或粘贴 npx skills add 命令。",
                        action: "导入",
                        enabled: !busy
                    ) { importOpen = true }
                }
                SettingsGroup {
                    if skills.isEmpty && diagnostics.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("还没有技能").font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                            Text("导入 zip / Markdown 或粘贴 npx skills add 命令，或把 SKILL.md 放进 .xgrass-chat/skills。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 16)
                    } else {
                        ForEach(Array(skills.enumerated()), id: \.offset) { index, skill in
                            if index > 0 { XDivider() }
                            skillRow(skill)
                        }
                        ForEach(Array(diagnostics.enumerated()), id: \.offset) { index, diag in
                            if !skills.isEmpty || index > 0 { XDivider() }
                            diagnosticRow(diag)
                        }
                    }
                }
            }
        }
        .task { await load() }
        .fileImporter(
            isPresented: $showImportPicker,
            allowedContentTypes: skillImportTypes,
            allowsMultipleSelection: false
        ) { result in
            pickImportFile(result)
        }
        .overlay {
            if importOpen { importDialog }
        }
    }

    private var skillImportTypes: [UTType] {
        var types: [UTType] = [.zip, .plainText, .text]
        if let markdown = UTType(filenameExtension: "md") { types.append(markdown) }
        if let markdown = UTType(filenameExtension: "markdown") { types.append(markdown) }
        return types
    }

    @ViewBuilder
    private func skillRow(_ skill: JSONValue) -> some View {
        let name = skill.str("name")
        let source = skill.str("source", "workspace").isEmpty ? "workspace" : skill.str("source", "workspace")
        let readOnly = source == "builtin" || source == "app"
        let disabled = skill.bool("disableModelInvocation")
        let path = skill.str("path")
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 3) {
                Text(name).font(.system(size: 15 * scale, weight: .medium)).foregroundStyle(c.text)
                if source == "app" {
                    Text("来自应用 \(skill.str("appName").isEmpty ? skill.str("appKey") : skill.str("appName"))")
                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                } else if source == "builtin" {
                    Text("内置").font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                }
                if !skill.str("description").isEmpty {
                    Text(skill.str("description")).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                }
                if !path.isEmpty {
                    Text("来源: \(path)").font(.system(size: 11 * scale)).foregroundStyle(c.caption)
                }
            }
            Spacer(minLength: 8)
            if readOnly {
                Text(source == "app" ? "只读" : "只读（内置）")
                    .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
            } else {
                VStack(alignment: .trailing, spacing: 6) {
                    Text(disabled ? "仅用户" : "模型可用")
                        .font(.system(size: 11 * scale))
                        .foregroundStyle(disabled ? c.tertiary : c.secondary)
                    XButton(text: disabled ? "对模型显示" : "对模型隐藏", kind: .secondary, enabled: !busy) {
                        busy = true
                        Task {
                            defer { busy = false }
                            do {
                                _ = try await settings.toggleSkill(name: name, disabled: !disabled)
                                await load()
                            } catch { self.error = friendlyError(error) }
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }

    private func diagnosticRow(_ diag: JSONValue) -> some View {
        let path = diag.str("path")
        return VStack(alignment: .leading, spacing: 3) {
            Text("\(skillFolderName(path))  SKILL.md 无法解析")
                .font(.system(size: 15 * scale, weight: .medium)).foregroundStyle(c.text)
            Text(diag.str("message")).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            if !path.isEmpty {
                Text(path).font(.system(size: 11 * scale)).foregroundStyle(c.caption)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }

    private var importDialog: some View {
        ZStack {
            Color.black.opacity(0.35).ignoresSafeArea()
                .onTapGesture { closeImport() }
            XDialogShell(title: "导入技能", onDismiss: { closeImport() }) {
                Text("上传包含 SKILL.md 的 zip 包、单个 Markdown 文件，或粘贴 npx skills add 命令 / SKILL.md 内容。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                Button {
                    showImportPicker = true
                } label: {
                    Text(importFileName.map { "已选择 \($0)" } ?? "选择 zip 或 Markdown")
                        .font(.system(size: 13 * scale))
                        .foregroundStyle(c.text)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .background(c.bgSoft)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(c.borderStrong, lineWidth: 0.5))
                }
                .buttonStyle(.plain)
                .disabled(busy)
                if importFileName != nil {
                    XButton(text: "移除", kind: .secondary, enabled: !busy) {
                        importFileName = nil
                        importFileData = nil
                    }
                }
                Text("安装命令或 Markdown").font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                XTextField(
                    placeholder: "npx skills add gamedev-skills/awesome-gamedev-agent-skills -y",
                    text: $importSource,
                    axis: .vertical,
                    lineLimit: 3...8,
                    enabled: !busy && importFileData == nil
                )
            } actions: {
                XButton(text: "取消", kind: .secondary, enabled: !busy) { closeImport() }
                XButton(text: busy ? "导入中…" : "导入", kind: .primary, enabled: !busy) { submitImport() }
            }
        }
    }

    private func closeImport() {
        guard !busy else { return }
        importOpen = false
        importSource = ""
        importFileName = nil
        importFileData = nil
    }

    private func pickImportFile(_ result: Result<[URL], Error>) {
        switch result {
        case .failure(let error):
            self.error = friendlyError(error)
        case .success(let urls):
            guard let url = urls.first else { return }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            do {
                let data = try Data(contentsOf: url)
                let name = url.lastPathComponent
                if !isMarkdownSkillFile(name), data.count > SettingsRepository.maxSkillZipBytes {
                    throw XgrassError.node("压缩包超过 48 MB 上限（中继 64 MB base64 限制）", code: "zip_too_large")
                }
                importFileName = name
                importFileData = data
            } catch { self.error = friendlyError(error) }
        }
    }

    private func submitImport() {
        let source = importSource.trimmingCharacters(in: .whitespacesAndNewlines)
        if importFileData == nil && source.isEmpty {
            error = "请上传 zip / Markdown，或粘贴安装命令。"
            return
        }
        busy = true
        Task {
            defer { busy = false }
            do {
                let result: SkillImportOutcome
                if let data = importFileData, let name = importFileName {
                    if isMarkdownSkillFile(name) {
                        result = try await settings.importSkillMarkdown(String(data: data, encoding: .utf8) ?? "", fileName: name)
                    } else {
                        result = try await settings.importSkillZip(data: data, fileName: name)
                    }
                } else {
                    result = try await settings.importSkillSource(source)
                }
                notice = skillImportMessage(imported: result.imported, skipped: result.skipped)
                error = nil
                closeImportAfterSuccess()
                await load()
            } catch { self.error = friendlyError(error) }
        }
    }

    private func closeImportAfterSuccess() {
        importOpen = false
        importSource = ""
        importFileName = nil
        importFileData = nil
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            let meta = try await settings.getMeta()
            skills = meta.objects("skills")
            diagnostics = meta.objects("skillDiagnostics")
        } catch { self.error = friendlyError(error) }
    }
}

private func isMarkdownSkillFile(_ name: String) -> Bool {
    let lower = name.lowercased()
    return lower.hasSuffix(".md") || lower.hasSuffix(".markdown")
}

private func skillFolderName(_ filePath: String) -> String {
    let parts = filePath.split { $0 == "/" || $0 == "\\" }.map(String.init).filter { !$0.isEmpty }
    let last = parts.last ?? filePath
    if last.lowercased() == "skill.md", parts.count > 1 { return parts[parts.count - 2] }
    return last
}

private func skillImportMessage(imported: [String], skipped: [String]) -> String {
    let base = "已导入 \(imported.count) 个技能"
    return skipped.isEmpty ? base : "\(base) · 已跳过已存在的 \(skipped.joined(separator: ", "))"
}

// MARK: - 10 MCP

struct McpSettingsPage: View {
    @ObservedObject var settings: SettingsRepository
    @State private var loading = true
    @State private var busy = false
    @State private var error: String? = nil
    @State private var notice: String? = nil
    @State private var servers: [JSONValue] = []
    @State private var tools: [String] = []
    @State private var configPath: String? = nil
    @State private var configError: String? = nil
    @State private var showEditor = false
    @State private var editingServer: JSONValue? = nil
    @State private var deleteTarget: String? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            if let configError { XBanner(text: "MCP 配置错误：\(configError)", kind: .warn) }
            if loading {
                LoadingPane(text: "加载 MCP…")
            } else {
                Text("MCP 配置在节点上；应用提供的服务器为只读，不会打开节点远端目录。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                if let configPath, !configPath.isEmpty {
                    Text("配置文件（仅显示）：\(configPath)").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                }
                HStack {
                    Text("MCP 服务器").font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
                    Spacer()
                    Button("添加") {
                        editingServer = nil
                        showEditor = true
                    }.font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.blue)
                }
                SettingsGroup {
                    if servers.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("暂无 MCP 服务器").font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                            Text("添加服务器后，节点上的任务即可调用这些工具。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 16)
                    } else {
                        ForEach(Array(servers.enumerated()), id: \.offset) { index, server in
                            if index > 0 { XDivider() }
                            let name = server.str("name")
                            let source = server.str("source", "config").isEmpty ? "config" : server.str("source", "config")
                            let enabled = server.bool("enabled", true)
                            let readOnly = source == "app"
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(name).font(.system(size: 15 * scale, weight: .medium)).foregroundStyle(c.text)
                                        Text(readOnly ? "应用只读 · \(server.str("appName"))" : "配置 · \(server.str("transport", "stdio"))")
                                            .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                                    }
                                    Spacer()
                                    if readOnly {
                                        Text(enabled ? "已启用" : "已停用").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                                    } else {
                                        Toggle("", isOn: Binding(get: { enabled }, set: { next in
                                            toggle(server, enabled: next)
                                        })).labelsHidden().tint(c.primary).disabled(busy)
                                    }
                                }
                                let transport = server.str("transport", "stdio").isEmpty ? "stdio" : server.str("transport", "stdio")
                                Text(transport == "stdio" ? "\(server.str("command")) \(server.strList("args").joined(separator: " "))" : server.str("url"))
                                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary).lineLimit(2)
                                if let err = server.strOrNull("error"), !err.isEmpty {
                                    Text("错误：\(err)").font(.system(size: 12 * scale)).foregroundStyle(c.red)
                                }
                                if !readOnly {
                                    HStack(spacing: 12) {
                                        Button("编辑") {
                                            editingServer = server
                                            showEditor = true
                                        }.font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                                        Button("删除") { deleteTarget = name }.font(.system(size: 12 * scale)).foregroundStyle(c.red)
                                    }
                                }
                            }
                            .padding(.horizontal, 14).padding(.vertical, 10)
                        }
                    }
                }
                if !tools.isEmpty {
                    XGroupTitle(text: "已暴露工具（\(tools.count)）")
                    SettingsGroup {
                        Text(tools.joined(separator: " · "))
                            .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                            .padding(14)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
        .task { await load() }
        .sheet(isPresented: $showEditor) {
            McpEditorView(settings: settings, editing: editingServer) {
                showEditor = false
                Task { await load() }
            }
        }
        .confirmationDialog("删除 MCP 服务器「\(deleteTarget ?? "")」？", isPresented: Binding(get: { deleteTarget != nil }, set: { if !$0 { deleteTarget = nil } }), titleVisibility: .visible) {
            Button("删除", role: .destructive) {
                if let name = deleteTarget { deleteServer(name) }
                deleteTarget = nil
            }
            Button("取消", role: .cancel) { deleteTarget = nil }
        }
    }

    private func load() async {
        loading = true
        error = nil
        defer { loading = false }
        do {
            let meta = try await settings.getMeta()
            let mcp = meta.obj("mcp") ?? .object([:])
            servers = mcp.objects("servers")
            tools = mcp.strList("tools")
            configPath = mcp.strOrNull("configPath")
            configError = mcp.strOrNull("error").flatMap { $0.isEmpty ? nil : $0 }
        } catch { self.error = friendlyError(error) }
    }

    private func toggle(_ server: JSONValue, enabled: Bool) {
        let name = server.str("name")
        busy = true
        Task {
            defer { busy = false }
            do {
                _ = try await settings.toggleMcp(name: name, enabled: enabled)
                notice = enabled ? "已启用 \(name)" : "已停用 \(name)"
                await load()
            } catch { self.error = friendlyError(error) }
        }
    }

    private func deleteServer(_ name: String) {
        busy = true
        Task {
            defer { busy = false }
            do {
                _ = try await settings.deleteMcp(name: name)
                notice = "已删除 \(name)"
                await load()
            } catch { self.error = friendlyError(error) }
        }
    }
}

struct McpEditorView: View {
    @ObservedObject var settings: SettingsRepository
    let editing: JSONValue?
    let onDone: () -> Void
    @State private var name = ""
    @State private var transport = "stdio"
    @State private var enabled = true
    @State private var command = ""
    @State private var argsText = ""
    @State private var cwd = ""
    @State private var url = ""
    @State private var busy = false
    @State private var error: String? = nil
    @State private var initialized = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: editing == nil ? "添加 MCP 服务器" : "编辑 MCP 服务器", onBack: { if !busy { dismiss() } })
            SettingsPageScroll {
                if let error { XBanner(text: error, kind: .error) }
                XFieldLabel(text: "名称")
                XTextField(placeholder: "例如：filesystem", text: $name)
                SettingsGroup {
                    XSelectRow(label: "传输方式", options: [("stdio", "stdio（本地命令）"), ("http", "HTTP")], value: transport) { transport = $0 }
                }
                XToggleRow(title: "启用", isOn: $enabled)
                if transport == "stdio" {
                    XFieldLabel(text: "启动命令")
                    XTextField(placeholder: "npx", text: $command)
                    XFieldLabel(text: "参数（每行一个）")
                    XTextField(placeholder: "-y\n@modelcontextprotocol/server-filesystem", text: $argsText, axis: .vertical, lineLimit: 3...8)
                    XFieldLabel(text: "工作目录（可选）")
                    XTextField(placeholder: "/path/to/dir", text: $cwd)
                } else {
                    XFieldLabel(text: "服务地址")
                    XTextField(placeholder: "https://example.com/mcp", text: $url)
                }
                XButton(text: busy ? "保存中…" : "保存", kind: .primary, enabled: !busy, fullWidth: true) { save() }
            }
        }
        .background(c.bg.ignoresSafeArea())
        .onAppear {
            guard !initialized else { return }
            initialized = true
            guard let editing else { return }
            name = editing.str("name")
            transport = editing.str("transport", "stdio").isEmpty ? "stdio" : editing.str("transport", "stdio")
            enabled = editing.bool("enabled", true)
            command = editing.str("command")
            argsText = editing.strList("args").joined(separator: "\n")
            cwd = editing.str("cwd")
            url = editing.str("url")
        }
    }

    private func save() {
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedName.isEmpty else { error = "请填写名称"; return }
        var body: JSONValue = ["name": .string(trimmedName), "transport": .string(transport), "enabled": .bool(enabled)]
        if transport == "stdio" {
            let cmd = command.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !cmd.isEmpty else { error = "请填写启动命令"; return }
            body.set("command", .string(cmd))
            let args = argsText.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
            if !args.isEmpty { body.set("args", .array(args.map { .string($0) })) }
            if !cwd.trimmingCharacters(in: .whitespaces).isEmpty { body.set("cwd", .string(cwd.trimmingCharacters(in: .whitespaces))) }
        } else {
            let value = url.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !value.isEmpty else { error = "请填写服务地址"; return }
            body.set("url", .string(value))
        }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                _ = try await settings.saveMcp(body)
                onDone()
            } catch { self.error = friendlyError(error) }
        }
    }
}

// MARK: - 11 Notifications

struct NotificationsSettingsPage: View {
    @ObservedObject var pushManager: PushManager
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private func authText(_ status: UNAuthorizationStatus) -> String {
        switch status {
        case .authorized: return "已授权"
        case .denied: return "已拒绝"
        case .provisional: return "临时授权"
        case .ephemeral: return "临时授权"
        case .notDetermined: return "尚未请求"
        @unknown default: return "未知"
        }
    }

    var body: some View {
        SettingsPageScroll {
            if let error = pushManager.lastError { XBanner(text: error, kind: .warn) }
            Text("通知设置只保存在本机与 Server 设备偏好；聊天已聚焦时不会弹出系统横幅；同一节点同一事件只提示一次。已启用远推的认领节点由远推负责系统横幅，不再用 SSE 补发。")
                .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            if pushManager.authorizationStatus != .authorized && pushManager.authorizationStatus != .provisional {
                XBanner(text: "尚未授予系统通知权限；拒绝权限不会阻塞聊天与连接。", kind: .warn)
                SettingsGroup {
                    settingsActionRow(
                        title: "系统通知权限",
                        hint: "授权后才能在后台收到回复完成、提醒和审批提示。",
                        action: "请求"
                    ) { Task { await pushManager.requestPermissionAndRegister() } }
                }
            }
            XGroupTitle(text: "三类通知")
            SettingsGroup {
                XToggleRow(title: "回复完成", subtitle: "节点回复完成时提示", isOn: Binding(
                    get: { pushManager.prefs.chatDone },
                    set: { next in Task { await pushManager.setPref("chat_done", enabled: next) } }))
                XDivider()
                XToggleRow(title: "提醒到期", subtitle: "计划提醒触发时提示", isOn: Binding(
                    get: { pushManager.prefs.scheduleReminder },
                    set: { next in Task { await pushManager.setPref("schedule_reminder", enabled: next) } }))
                XDivider()
                XToggleRow(title: "等待审批", subtitle: "节点等待用户许可或回答时提示", isOn: Binding(
                    get: { pushManager.prefs.approvalAsk },
                    set: { next in Task { await pushManager.setPref("approval_ask", enabled: next) } }))
            }
            XGroupTitle(text: "系统与推送通道")
            SettingsGroup {
                SettingsInfoLine(label: "系统通知权限", value: authText(pushManager.authorizationStatus))
                    .padding(.horizontal, 14).padding(.vertical, 10)
                XDivider()
                SettingsInfoLine(label: "推送提供方", value: pushManager.registeredProvider)
                    .padding(.horizontal, 14).padding(.vertical, 10)
                XDivider()
                SettingsInfoLine(label: "Firebase", value: pushManager.firebaseConfigured ? "已配置" : "未配置（降级为 none）")
                    .padding(.horizontal, 14).padding(.vertical, 10)
                XDivider()
                SettingsInfoLine(label: "远程注册令牌", value: "仅上传 FCM 注册令牌，不展示令牌内容")
                    .padding(.horizontal, 14).padding(.vertical, 10)
                if let row = pushManager.deviceRowId {
                    XDivider()
                    SettingsInfoLine(label: "设备记录", value: String(row.prefix(14)))
                        .padding(.horizontal, 14).padding(.vertical, 10)
                }
            }
            Text("未授权或开发环境未配置 Firebase 时注册 push_provider=none；通知数据仅含 kind、harness_id、event_id，不含聊天内容或密钥。跨节点通知只打开连接面板，绝不自动批准。")
                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
            SettingsGroup {
                settingsActionRow(
                    title: "推送令牌",
                    hint: "向 Server 重新登记当前设备的推送令牌。",
                    action: "重新登记"
                ) { Task { await pushManager.refreshRegistration() } }
                XDivider()
                settingsActionRow(
                    title: "已送达通知",
                    hint: "清除本应用已经显示的回复、提醒和审批通知。",
                    action: "清除"
                ) { pushManager.cancelPendingDeliveredNotifications() }
            }
            if !pushManager.firebaseConfigured {
                Text("当前未包含 GoogleService-Info.plist 或 Firebase Messaging 未链接，真机远程推送不可用；本地通知需应用在前台/活跃期间由 SSE 触发。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            }
        }
        .task {
            pushManager.refreshAuthorizationStatus()
            await pushManager.syncPrefsFromServer()
        }
    }
}

// MARK: - 12 About

struct AboutSettingsPage: View {
    @ObservedObject var connections: ConnectionController
    let session: SessionInfo?
    @ObservedObject var pushManager: PushManager
    @ObservedObject var appearance: AppearanceController
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private var version: String {
        let short = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "1.0.0"
        let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
        return "v\(short) (\(build))"
    }

    var body: some View {
        SettingsPageScroll {
            SettingsGroup {
                HStack(spacing: 12) {
                    BrandMark(size: 44)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Xgrass Chat").font(.system(size: 18 * scale, weight: .semibold)).foregroundStyle(c.text)
                        Text("原生 iOS 客户端 · iPhone / iOS 17+").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    }
                }
                .padding(14)
            }
            XGroupTitle(text: "应用")
            SettingsGroup {
                aboutInfo("应用版本", version)
                XDivider()
                aboutInfo("开源协议", "Apache License 2.0")
                XDivider()
                aboutInfo("应用包名", Bundle.main.bundleIdentifier ?? "com.xgrass.chat.ios")
                XDivider()
                aboutInfo("构建类型", AppConfig.isDebug ? "Debug" : "Release")
                XDivider()
                aboutInfo("Server 地址", connections.effectiveServerURL)
                XDivider()
                aboutInfo("外观", "\(appearance.state.palette.labelZh) · \(appearance.state.theme.label) · 界面 \(appearance.state.fontSize) · 聊天 \(appearance.state.chatFontSize)")
                XDivider()
                aboutInfo("推送提供方", pushManager.registeredProvider)
            }
            XGroupTitle(text: "节点")
            SettingsGroup {
                aboutInfo("当前节点", session?.label ?? "未连接")
                XDivider()
                aboutInfo("节点 ID", session?.harnessId ?? "—")
                XDivider()
                aboutInfo("节点协议版本", session.map { _ in "v1" } ?? "—")
                XDivider()
                aboutInfo("节点模型", session.map { "\($0.provider)/\($0.model)" } ?? "—")
                XDivider()
                aboutInfo("节点权限", session?.permission.isEmpty == false ? session!.permission : "—")
                XDivider()
                aboutInfo("节点工作目录", session?.workdir.isEmpty == false ? session!.workdir : "—")
                XDivider()
                aboutInfo("节点应用", "仅手机视图，运行在节点")
            }
            XGroupTitle(text: "说明")
            SettingsGroup {
                VStack(alignment: .leading, spacing: 10) {
                    aboutNote("iOS 客户端是远程壳：工具、浏览器、任务与文件都在远端节点执行，不在手机上运行 Harness、CUA、PTY 或 Apps 服务。")
                    aboutNote("应用中心：手机连接节点后可搜索、分类、启停、打开、刷新、关闭节点应用，只保留一个非持久 WKWebView。关闭应用只释放手机视图并撤销该应用会话，不会停止节点应用；停止应用会停止节点上的运行时。")
                    aboutNote("连接与中继：已认领账号节点优先局域网，不可达时回退原生中继。中继请求仅在可信中继节点附带短期票据；证书、身份、协议或鉴权失败不会静默换路重试。")
                    aboutNote("证书限制：应用内信任的私有证书不会放宽 WKWebView 的 TLS 校验；系统不受信的节点证书会明确提示并保留原生聊天，不会跳过校验或降级到 HTTP。")
                    aboutNote("通知：APNs 由系统显示，应用前台聚焦时抑制横幅；通知数据只含 {kind, harness_id, event_id}，不含聊天内容或密钥。跨节点通知只打开连接面板，绝不自动批准。")
                    aboutNote("构建：原生 SwiftUI iPhone 客户端，支持 iOS 17+、横竖屏、动态字体与中英文。")
                }
                .padding(14)
            }
        }
    }

    private func aboutInfo(_ label: String, _ value: String) -> some View {
        SettingsInfoLine(label: label, value: value)
            .padding(.horizontal, 14).padding(.vertical, 10)
    }

    private func aboutNote(_ text: String) -> some View {
        HStack(alignment: .top, spacing: 7) {
            Circle().fill(c.tertiary).frame(width: 4, height: 4).padding(.top, 6)
            Text(text).font(.system(size: 12 * scale)).foregroundStyle(c.secondary).fixedSize(horizontal: false, vertical: true)
        }
    }
}

struct SettingsActionRow: View {
    let title: String
    let hint: String
    let action: String
    var danger: Bool = false
    var enabled: Bool = true
    let onClick: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                Text(hint).font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            Button(action, action: onClick)
                .font(.system(size: 13 * scale, weight: .medium))
                .foregroundStyle(!enabled ? c.caption : (danger ? c.red : c.blue))
                .disabled(!enabled)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .frame(minHeight: 52)
    }
}

func settingsActionRow(
    title: String,
    hint: String,
    action: String,
    danger: Bool = false,
    enabled: Bool = true,
    onClick: @escaping () -> Void
) -> SettingsActionRow {
    SettingsActionRow(title: title, hint: hint, action: action, danger: danger, enabled: enabled, onClick: onClick)
}

private func browserStateLabel(_ state: String) -> String {
    switch state {
    case "ready": return "就绪"
    case "not-installed": return "未找到"
    default: return state.isEmpty ? "未知" : state
    }
}

private func browserSourceLabel(_ source: String?) -> String {
    switch source {
    case "explicit": return "手动路径"
    case "edge": return "自动检测 Edge"
    case "chrome": return "自动检测 Chrome"
    case "none", nil, "": return "无"
    default: return source ?? "无"
    }
}

private func browserModeLabel(_ status: JSONValue?) -> String {
    guard let status else { return "未知" }
    let headless = status.bool("headless", true)
    let displayAvailable = status.has("displayAvailable") ? status.bool("displayAvailable", true) : true
    if headless && !displayAvailable { return "无头（无显示环境，强制）" }
    return headless ? "无头" : "可见窗口"
}

private func browserStatusHint(_ status: JSONValue?) -> String {
    var lines: [String] = []
    let state = browserStateLabel(status?.str("state") ?? "")
    if let reason = status?.strOrNull("reason"), !reason.isEmpty {
        lines.append("\(state) — \(reason)")
    } else {
        lines.append(state)
    }
    if status?.bool("ready") == true, let path = status?.strOrNull("executablePath"), !path.isEmpty {
        var engine = "当前引擎：\(path)（\(browserSourceLabel(status?.strOrNull("source")))"
        if let brand = status?.strOrNull("brand"), !brand.isEmpty { engine += " · \(brand)" }
        engine += "）"
        lines.append(engine)
    }
    var mode = "实际模式：\(browserModeLabel(status))"
    if let note = status?.strOrNull("headlessNote"), !note.isEmpty { mode += " — \(note)" }
    lines.append(mode)
    let running = status?.bool("running") == true ? "运行中" : "未运行"
    let tasks = status?.int("activeTasks") ?? 0
    let user = status?.int("userTabs") ?? 0
    let worker = status?.int("workerTabs") ?? 0
    lines.append("引擎状态：\(running) · \(tasks) 个活动任务，\(user) 个用户标签，\(worker) 个 Agent 标签")
    return lines.joined(separator: "\n")
}

private func cuaStateLabel(_ state: String) -> String {
    switch state {
    case "not-installed": return "未安装"
    case "installing": return "正在安装…"
    case "ready": return "就绪"
    case "limited": return "可用但受限"
    case "failed": return "安装失败"
    case "unavailable": return "此系统不可用"
    default: return state.isEmpty ? "未知" : state
    }
}

private func cuaStatusHint(_ status: JSONValue?) -> String {
    guard let status else { return "尚未检测。" }
    var text = cuaStateLabel(status.str("state"))
    if let version = status.strOrNull("version"), !version.isEmpty { text += " · v\(version)" }
    if let platform = status.strOrNull("platform"), !platform.isEmpty { text += " · \(platform)" }
    if let reason = status.strOrNull("reason"), !reason.isEmpty { text += " — \(reason)" }
    for note in status.strList("notes") where !note.isEmpty {
        text += "\n\(note)"
    }
    return text
}

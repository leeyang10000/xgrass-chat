import Foundation
import Combine

@MainActor
protocol AppViewHost: AnyObject {
    func destroyCurrentView()
    func clearWebStorage(origin: String?)
    func writeCookies(contextURL: String, setCookies: [String]) async -> Bool
}

struct AppExportFile: Identifiable, Equatable {
    let id = UUID()
    let fileName: String
    let data: Data
}

struct AppsListState: Equatable {
    var loading = false
    var loaded = false
    var apps: [AppSummary] = []
    var diagnostics: [AppDiagnostic] = []
    var error: String? = nil
    var busyKey: String? = nil
    var actionError: String? = nil
    var notice: String? = nil
}

enum AppViewerState: Equatable {
    case closed
    case opening(appKey: String, appName: String?, openId: Int64)
    case showing(appKey: String, appName: String, openId: Int64, generation: Int64,
                 origin: String, entry: AppEntry, builtin: Bool, pinnedCertPEM: String?)
    case failed(appKey: String?, appName: String?, message: String, openId: Int64, retryable: Bool)
    case closing(appKey: String, appName: String?, openId: Int64)

    var isOpen: Bool { if case .closed = self { return false }; return true }
}

@MainActor
final class AppsController: ObservableObject {
    @Published private(set) var listState = AppsListState()
    @Published private(set) var viewerState: AppViewerState = .closed
    @Published var exportFile: AppExportFile?

    private let nodeManager: NodeSessionManager
    private let repository: AppsRepository
    weak var host: AppViewHost?
    private var openCounter: Int64 = 0
    private var listSeq = 0
    private var activeKey: String?
    private var activeSession: NodeSession?
    private var displayedKey: String?
    private var displayedSession: NodeSession?
    private var uiVisible = false
    private var pendingOpenKey: String?
    private var lastWorkerEventKey: String?
    private var currentOperation = UUID()
    private var pendingLibraryTaskId: Int?
    private var pendingKnowledgeArtifactId: String?

    init(nodeManager: NodeSessionManager, repository: AppsRepository = AppsRepository()) {
        self.nodeManager = nodeManager
        self.repository = repository
    }

    // MARK: list / lifecycle

    func refreshList() {
        guard let session = nodeManager.current else { return }
        let gen = session.generation
        listSeq += 1
        let seq = listSeq
        listState.loading = true
        listState.error = nil
        Task {
            do {
                let payload = try await repository.listApps(session)
                guard self.nodeManager.isCurrent(gen), seq == self.listSeq else { return }
                self.listState.loading = false
                self.listState.loaded = true
                self.listState.apps = payload.apps
                self.listState.diagnostics = payload.diagnostics
                self.listState.error = nil
            } catch let error as XgrassError {
                guard self.nodeManager.isCurrent(gen), seq == self.listSeq else { return }
                if error.isNodeAuthRejected { self.nodeManager.reportAuthFailure(gen, status: 401); return }
                self.listState.loading = false
                self.listState.error = error.message
            } catch {
                guard self.nodeManager.isCurrent(gen), seq == self.listSeq else { return }
                self.listState.loading = false
                self.listState.error = error.localizedDescription
            }
        }
    }

    func clearActionError() { listState.actionError = nil }
    func reportActionError(_ message: String) { listState.actionError = message }
    func dismissNotice() { listState.notice = nil }

    func toggleApp(_ key: String) {
        guard let session = nodeManager.current, listState.busyKey == nil else { return }
        let existing = listState.apps.first { $0.key == key }
        let running = existing?.isRunning == true
        listState.busyKey = key
        listState.actionError = nil
        Task {
            do {
                let updated = running
                    ? try await repository.stopApp(session, key: key)
                    : try await repository.startApp(session, key: key)
                guard self.nodeManager.isCurrent(session.generation) else { return }
                self.listState.busyKey = nil
                if let index = self.listState.apps.firstIndex(where: { $0.key == key }) {
                    self.listState.apps[index] = updated
                }
                self.listState.notice = running ? "已停止应用" : "已启动应用"
            } catch {
                guard self.nodeManager.isCurrent(session.generation) else { return }
                self.listState.busyKey = nil
                self.listState.actionError = self.friendly(error)
            }
        }
    }

    func installZip(data: Data, fileName: String) {
        guard let session = nodeManager.current, listState.busyKey == nil else { return }
        guard data.count <= AppsRepository.maxAppZipUploadBytes else {
            listState.actionError = "应用压缩包超过 48 MB 上限（中继 64 MB base64 限制）"
            return
        }
        let generation = session.generation
        listState.busyKey = "zip:install"
        listState.actionError = nil
        Task {
            do {
                let summary = try await repository.installZip(session, data: data)
                guard self.nodeManager.isCurrent(generation) else { return }
                self.listState.busyKey = nil
                self.listState.notice = "已安装 \(summary.name.isEmpty ? fileName : summary.name)"
                self.refreshList()
            } catch {
                guard self.nodeManager.isCurrent(generation) else { return }
                self.listState.busyKey = nil
                self.listState.actionError = self.friendly(error)
            }
        }
    }

    func exportZip(_ key: String) {
        guard let session = nodeManager.current, listState.busyKey == nil else { return }
        let generation = session.generation
        listState.busyKey = key
        listState.actionError = nil
        Task {
            do {
                let result = try await repository.exportZip(session, key: key)
                guard self.nodeManager.isCurrent(generation) else { return }
                self.listState.busyKey = nil
                self.exportFile = AppExportFile(fileName: result.fileName, data: result.data)
            } catch {
                guard self.nodeManager.isCurrent(generation) else { return }
                self.listState.busyKey = nil
                self.listState.actionError = self.friendly(error)
            }
        }
    }

    func uninstallApp(_ key: String, purgeData: Bool) {
        guard let session = nodeManager.current, listState.busyKey == nil else { return }
        let generation = session.generation
        listState.busyKey = key
        listState.actionError = nil
        Task {
            do {
                _ = try await repository.uninstallApp(session, key: key, purgeData: purgeData)
                guard self.nodeManager.isCurrent(generation) else { return }
                self.listState.busyKey = nil
                self.listState.notice = "已卸载应用"
                self.refreshList()
            } catch {
                guard self.nodeManager.isCurrent(generation) else { return }
                self.listState.busyKey = nil
                self.listState.actionError = self.friendly(error)
            }
        }
    }

    func openApp(_ key: String) {
        guard AppKeys.parse(key) != nil, let session = nodeManager.current else { return }
        pendingOpenKey = key
        beginOpen(session: session, key: key, source: "manual", workerRecord: nil)
    }

    func retryFailed() {
        if case .failed(let key, _, _, _, _) = viewerState, let key, let session = nodeManager.current {
            beginOpen(session: session, key: key, source: "manual", workerRecord: nil)
        }
    }

    func failView(openId: Int64, message: String) {
        guard case .showing(let key, let name, let id, _, _, _, _, _) = viewerState, id == openId else { return }
        let session = activeSession
        activeKey = nil
        activeSession = nil
        displayedKey = nil
        displayedSession = nil
        host?.destroyCurrentView()
        host?.clearWebStorage(origin: nil)
        if let session, let key = Optional(key) {
            Task { try? await repository.closeApp(session, key: key) }
        }
        viewerState = .failed(appKey: key, appName: name, message: message, openId: openId, retryable: true)
    }

    func refreshActiveApp() {
        if case .showing(let appKey, _, _, _, _, _, _, _) = viewerState {
            if let session = nodeManager.current {
                beginOpen(session: session, key: appKey, source: "manual", workerRecord: nil)
            }
        }
    }

    private func beginOpen(session: NodeSession, key: String, source: String, workerRecord: AppOpenRecord?) {
        openCounter += 1
        let openId = openCounter
        let operation = UUID()
        currentOperation = operation
        let appName = listState.apps.first { $0.key == key }?.name
        let previousKey = activeKey
        let previousSession = activeSession
        viewerState = .opening(appKey: key, appName: appName, openId: openId)
        Task {
            // Tear down any previous view and its isolated cookies/storage first.
            host?.destroyCurrentView()
            host?.clearWebStorage(origin: nil)
            if let previousKey, let previousSession {
                try? await repository.closeApp(previousSession, key: previousKey)
            }
            guard self.currentOperation == operation, self.nodeManager.isCurrent(session.generation) else { return }
            if workerRecord == nil, source == "manual" {
                self.pendingOpenKey = nil
            }
            do {
                let record: AppOpenRecord
                if let workerRecord {
                    record = workerRecord
                } else {
                    record = try await repository.openApp(session, key: key)
                }
                guard self.currentOperation == operation, self.nodeManager.isCurrent(session.generation) else { return }
                let exchange = try await repository.launchFromRecord(session, record: record, expectedKey: key)
                guard self.currentOperation == operation, self.nodeManager.isCurrent(session.generation) else { return }
                let contextURL = AppLaunchPolicy.cookieContextURL(origin: session.origin, entry: exchange.entry)
                let written = await host?.writeCookies(contextURL: contextURL, setCookies: exchange.cookies) ?? false
                guard written else {
                    throw AppFailure(message: "无法写入应用会话 Cookie，请重试", code: "cookie_write_failed", retryable: true)
                }
                guard self.currentOperation == operation, self.nodeManager.isCurrent(session.generation) else { return }
                self.activeKey = key
                self.activeSession = session
                self.displayedKey = key
                self.displayedSession = session
                self.viewerState = .showing(appKey: key, appName: record.app.name.isEmpty ? (appName ?? key) : record.app.name,
                                            openId: openId, generation: session.generation, origin: session.origin,
                                            entry: exchange.entry, builtin: record.app.builtin,
                                            pinnedCertPEM: session.trustedCertPEM)
            } catch {
                guard self.currentOperation == operation, self.nodeManager.isCurrent(session.generation) else { return }
                self.viewerState = .failed(appKey: key, appName: appName, message: self.friendly(error),
                                           openId: openId, retryable: true)
            }
        }
    }

    func closeView() {
        guard case .showing = viewerState else {
            if case .failed = viewerState { viewerState = .closed }
            return
        }
        let operation = UUID()
        currentOperation = operation
        let key = activeKey
        let session = activeSession
        let appName = listState.apps.first { $0.key == key }?.name
        if let key { viewerState = .closing(appKey: key, appName: appName, openId: openCounter) } else { viewerState = .closed }
        activeKey = nil
        activeSession = nil
        displayedKey = nil
        displayedSession = nil
        Task {
            host?.destroyCurrentView()
            host?.clearWebStorage(origin: nil)
            if let key, let session, self.nodeManager.isCurrent(session.generation) {
                try? await repository.closeApp(session, key: key)
            }
            guard self.currentOperation == operation else { return }
            self.viewerState = .closed
        }
    }

    /// Worker `app-open` events arrive on the same SSE stream; deduped by
    /// event id + key and never handled after node switch.
    func onChatEvent(generation: Int64, event: ChatEvent) {
        guard nodeManager.isCurrent(generation), event.type == "app-open" else { return }
        guard let record = AppsParser.parseWorkerOpenEvent(event.raw) else { return }
        let dedupe = "\(generation)|\(event.id)|\(record.app.key)"
        if dedupe == lastWorkerEventKey { return }
        lastWorkerEventKey = dedupe
        guard uiVisible, let session = nodeManager.current, session.generation == generation else {
            pendingOpenKey = record.app.key
            return
        }
        if case .showing(let key, _, _, let gen, _, _, _, _) = viewerState, key == record.app.key, gen == generation { return }
        // Worker SSE is a show request. User/Launchpad opens stay on the
        // originating client; this path POSTs /api/apps/open for a local ticket.
        beginOpen(session: session, key: record.app.key, source: "worker", workerRecord: nil)
    }

    func setUiVisible(_ visible: Bool) {
        uiVisible = visible
        if visible, let key = pendingOpenKey, nodeManager.current != nil {
            pendingOpenKey = nil
            if case .closed = viewerState { openApp(key) }
        }
    }

    func onSessionReset(generation: Int64) {
        currentOperation = UUID()
        pendingOpenKey = nil
        lastWorkerEventKey = nil
        if viewerState.isOpen {
            host?.destroyCurrentView()
            host?.clearWebStorage(origin: nil)
        }
        viewerState = .closed
        listState = AppsListState()
        activeKey = nil
        activeSession = nil
        displayedKey = nil
        displayedSession = nil
    }

    func openLibraryForTask(_ taskId: Int) {
        pendingLibraryTaskId = taskId
        openApp("release:library")
    }

    func consumePendingLibraryTask() -> Int? {
        defer { pendingLibraryTaskId = nil }
        return pendingLibraryTaskId
    }

    func openKnowledgeForArtifact(_ artifactId: String) {
        pendingKnowledgeArtifactId = artifactId
        openApp("release:knowledge")
    }

    func consumePendingKnowledgeArtifact() -> String? {
        defer { pendingKnowledgeArtifactId = nil }
        return pendingKnowledgeArtifactId
    }

    private func friendly(_ error: Error) -> String {
        if let e = error as? XgrassError {
            if e.isNodeAuthRejected { nodeManager.reportAuthFailure(nodeManager.currentGeneration(), status: 401) }
            return e.message.isEmpty ? "操作失败" : e.message
        }
        if let e = error as? AppFailure { return e.message }
        return error.localizedDescription
    }
}

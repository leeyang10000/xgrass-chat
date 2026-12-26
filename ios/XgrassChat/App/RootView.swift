import SwiftUI

struct PreviewRequest: Identifiable, Equatable {
    let id = UUID()
    let source: PreviewSource
}

struct RootView: View {
    @ObservedObject var appearance: AppearanceController
    @ObservedObject var nodeManager: NodeSessionManager
    @ObservedObject var connections: ConnectionController
    @ObservedObject var chat: ChatController
    @ObservedObject var settings: SettingsRepository
    @ObservedObject var apps: AppsController
    @ObservedObject var push: PushManager
    let container: AppContainer

    @Environment(\.colorScheme) private var systemScheme
    @Environment(\.scenePhase) private var scenePhase

    @State private var connectPanelOpen = false
    @State private var settingsOpen = false
    @State private var drawerOpen = false
    @State private var taskId: Int? = nil
    @State private var previews: [PreviewRequest] = []
    @State private var launchpadOpen = false
    @State private var appReturnTarget = "chat"
    @State private var appReturnGeneration: Int64? = nil
    @State private var mismatchTarget: NotificationTarget? = nil
    @State private var didInitialRoute = false

    init(container: AppContainer) {
        self.container = container
        self._appearance = ObservedObject(wrappedValue: container.appearance)
        self._nodeManager = ObservedObject(wrappedValue: container.nodeManager)
        self._connections = ObservedObject(wrappedValue: container.connections)
        self._chat = ObservedObject(wrappedValue: container.chatController)
        self._settings = ObservedObject(wrappedValue: container.settingsRepository)
        self._apps = ObservedObject(wrappedValue: container.appsController)
        self._push = ObservedObject(wrappedValue: container.pushManager)
    }

    private var dark: Bool { PaletteResolver.isDark(mode: appearance.state.theme, system: systemScheme) }
    private var colors: XColors { XTheme.colors(dark: dark, palette: appearance.state.palette) }
    private var fontScale: CGFloat { CGFloat(appearance.state.fontSize) / 14.0 }

    private var session: SessionInfo? { nodeManager.info }
    private var appViewerOpen: Bool { apps.viewerState.isOpen }

    var body: some View {
        ZStack {
            colors.bg.ignoresSafeArea()
            if let session {
                chatRoot(session)
            } else {
                ConnectionScreen(connections: connections, nodeManager: nodeManager, onClose: nil)
            }
            overlays
        }
        .environment(\.xColors, colors)
        .environment(\.xFontScale, fontScale)
        .environment(\.xLocale, appearance.state.locale)
        .preferredColorScheme(appearance.state.theme == .system ? nil : (dark ? .dark : .light))
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active:
                push.setAppActive(true)
                chat.onAppForeground()
                if connections.account != nil { Task { await push.refreshRegistration() } }
            case .background:
                push.setAppActive(false)
            default:
                push.setAppActive(false)
            }
        }
        .onChange(of: nodeManager.info?.generation) { _, newValue in
            if newValue == nil {
                connectPanelOpen = false
                settingsOpen = false
                drawerOpen = false
                taskId = nil
                previews = []
                launchpadOpen = false
                appReturnTarget = "chat"
                appReturnGeneration = nil
            } else if connectPanelOpen {
                connectPanelOpen = false
            }
        }
        .onChange(of: apps.viewerState) { _, state in
            if state.isOpen {
                if launchpadOpen {
                    launchpadOpen = false
                    appReturnTarget = "launchpad"
                    appReturnGeneration = nodeManager.info?.generation
                }
            } else if appReturnTarget == "launchpad", let gen = appReturnGeneration,
                      nodeManager.info?.generation == gen {
                appReturnTarget = "chat"
                appReturnGeneration = nil
                launchpadOpen = true
            }
        }
        .onChange(of: appsUiVisible) { _, visible in
            apps.setUiVisible(visible)
        }
        .onChange(of: push.pendingTarget) { _, _ in routePendingNotification() }
        .onAppear {
            push.setAppActive(scenePhase == .active)
            apps.setUiVisible(appsUiVisible)
            if !didInitialRoute {
                didInitialRoute = true
                routePendingNotification()
            }
        }
        .alert("通知来自其他节点", isPresented: Binding(
            get: { mismatchTarget != nil },
            set: { if !$0 { mismatchTarget = nil; push.consumePendingTarget() } }
        )) {
            Button("取消", role: .cancel) {
                mismatchTarget = nil
                push.consumePendingTarget()
            }
            Button("去连接") {
                mismatchTarget = nil
                push.consumePendingTarget()
                closeAllOverlays()
                connectPanelOpen = true
            }
        } message: {
            Text("当前\(session == nil ? "未连接节点" : "连接的是「\(session?.label ?? "")」")。通知不能直接批准任何操作；需要先在连接面板验证并连接该节点后才能查看对应对话。")
        }
    }

    private var appsUiVisible: Bool {
        scenePhase == .active && session != nil && !connectPanelOpen && !settingsOpen
            && taskId == nil && previews.isEmpty && !launchpadOpen && !drawerOpen
    }

    private var tasksActive: Bool {
        scenePhase == .active && appViewerOpen && !connectPanelOpen && !settingsOpen
            && taskId == nil && previews.isEmpty && !launchpadOpen && !drawerOpen
    }

    private func closeAllOverlays() {
        connectPanelOpen = false
        settingsOpen = false
        drawerOpen = false
        taskId = nil
        previews = []
        launchpadOpen = false
    }

    private func routePendingNotification() {
        guard let target = push.pendingTarget else { return }
        if let session, session.harnessId == target.harnessId, session.generation == nodeManager.current?.generation {
            push.consumePendingTarget()
            closeAllOverlays()
            apps.closeView()
        } else {
            mismatchTarget = target
        }
    }

    @ViewBuilder
    private func chatRoot(_ session: SessionInfo) -> some View {
        ChatScreen(
            chat: chat, appearance: appearance, settings: settings, apps: apps, connections: connections,
            session: session, drawerOpen: $drawerOpen,
            onOpenConnection: { connectPanelOpen = true },
            onOpenSettings: { settingsOpen = true },
            onOpenApps: { launchpadOpen = true; appReturnTarget = "chat"; appReturnGeneration = nil },
            onOpenTask: { taskId = $0 },
            onOpenNodePreview: { path, name, mime in
                previews.append(PreviewRequest(source: .nodeFile(path: path, name: name, mime: mime)))
            },
            onPreviewLocal: { file in
                previews.append(PreviewRequest(source: .localFile(file)))
            },
            onPreviewInline: { name, code in
                previews.append(PreviewRequest(source: .inlineText(displayName: name, text: code, mime: "text/plain")))
            }
        )
    }

    @ViewBuilder
    private var overlays: some View {
        ZStack {
            if session != nil {
                if launchpadOpen {
                    FullScreenOverlay(colors: colors) {
                        AppsLaunchpadScreen(apps: apps, appearance: appearance, onClose: {
                            launchpadOpen = false
                        })
                    }
                }
                if appViewerOpen {
                    FullScreenOverlay(colors: colors) {
                        AppViewerScreen(apps: apps, chat: chat, host: container.appWebHost,
                                        tasksActive: tasksActive,
                                        onOpenTask: { taskId = $0 },
                                        onOpenLibrary: { id in apps.openLibraryForTask(id) },
                                        onOpenKnowledge: { artifact in apps.openKnowledgeForArtifact(artifact) })
                    }
                }
                if connectPanelOpen {
                    FullScreenOverlay(colors: colors) {
                        ConnectionScreen(connections: connections, nodeManager: nodeManager, onClose: {
                            connectPanelOpen = false
                        })
                    }
                }
                if settingsOpen {
                    FullScreenOverlay(colors: colors) {
                        SettingsScreen(connections: connections, appearance: appearance, settings: settings,
                                       pushManager: push, session: session, onClose: { settingsOpen = false })
                    }
                }
                if let id = taskId {
                    FullScreenOverlay(colors: colors) {
                        TaskDetailScreen(repository: container.taskRepository, chat: chat, settings: settings,
                                         taskId: id,
                                         onBack: { taskId = nil },
                                         onOpenPreview: { path, name, mime in
                            if path.isEmpty {
                                // Inline fence preview from task report markdown
                                previews.append(PreviewRequest(source: .inlineText(displayName: name, text: mime.hasPrefix("inline:") ? String(mime.dropFirst(7)) : "", mime: "text/plain")))
                            } else {
                                previews.append(PreviewRequest(source: .nodeFile(path: path, name: name, mime: mime)))
                            }
                        },
                                         onOpenLibrary: { id in taskId = nil; apps.openLibraryForTask(id) })
                    }
                }
                ForEach(previews) { request in
                    FullScreenOverlay(colors: colors) {
                        PreviewScreen(repository: container.previewRepository, source: request.source, onBack: {
                            if !previews.isEmpty { previews.removeLast() }
                        })
                    }
                }
            }
        }
    }
}

struct FullScreenOverlay<Content: View>: View {
    let colors: XColors
    @ViewBuilder var content: Content
    var body: some View {
        ZStack {
            colors.bg.ignoresSafeArea()
            content
        }
    }
}

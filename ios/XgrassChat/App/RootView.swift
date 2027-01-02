import SwiftUI
import UIKit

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
    @State private var lightbox: ImageLightboxItem? = nil
    @State private var lightboxLoadingName: String? = nil
    @State private var launchpadOpen = false
    @State private var appReturnTarget = "chat"
    @State private var appReturnGeneration: Int64? = nil
    @State private var mismatchTarget: NotificationTarget? = nil
    @State private var didInitialRoute = false
    @StateObject private var reveal = ThemeRevealController()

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
    /// Chrome follows host font size (default 13).
    private var fontScale: CGFloat { CGFloat(appearance.state.fontSize) / 13 }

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
        .overlay {
            AppToastHost()
        }
        .background(WindowKeyboardDismissTap())
        .environment(\.xColors, colors)
        .environment(\.xFontScale, fontScale)
        .environment(\.xChatFontScale, CGFloat(appearance.state.chatFontSize) / UiMetrics.chatTextSize)
        .environment(\.xLocale, appearance.state.locale)
        .environment(\.xPresentationPolicy, settings.presentationPolicy)
        .environment(\.font, XTheme.chromeFont(13 * fontScale))
        .environment(\.xAppLogos, container.appLogoLoader)
        .preferredColorScheme(appearance.state.theme == .system ? nil : (dark ? .dark : .light))
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active:
                push.setAppActive(true)
                connections.setAppActive(true)
                chat.onAppForeground()
                if connections.account != nil { Task { await push.refreshRegistration() } }
            case .background:
                push.setAppActive(false)
                connections.setAppActive(false)
            default:
                push.setAppActive(false)
                connections.setAppActive(false)
            }
        }
        .onChange(of: nodeManager.info?.generation) { _, newValue in
            if newValue == nil {
                connectPanelOpen = false
                settingsOpen = false
                drawerOpen = false
                taskId = nil
                previews = []
                lightbox = nil
                lightboxLoadingName = nil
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
        .onChange(of: overlayCoveringChat) { _, covering in
            if covering { drawerOpen = false }
        }
        .onChange(of: push.pendingTarget) { _, _ in routePendingNotification() }
        .onAppear {
            push.setAppActive(scenePhase == .active)
            connections.setAppActive(scenePhase == .active)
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

    private var overlayCoveringChat: Bool {
        connectPanelOpen || settingsOpen || taskId != nil || !previews.isEmpty
            || launchpadOpen || appViewerOpen || lightbox != nil || lightboxLoadingName != nil
    }

    private func closeAllOverlays() {
        connectPanelOpen = false
        settingsOpen = false
        drawerOpen = false
        taskId = nil
        previews = []
        lightbox = nil
        lightboxLoadingName = nil
        launchpadOpen = false
    }

    private func isRasterImage(_ name: String) -> Bool {
        PreviewKindClassifier.hasImageExtension(name) && !PreviewKindClassifier.isSVG(name)
    }

    private func openNodePreview(path: String, name: String, mime: String) {
        if isRasterImage(name) {
            Task { await presentNodeImage(path: path, name: name, mime: mime) }
        } else {
            previews.append(PreviewRequest(source: .nodeFile(path: path, name: name, mime: mime)))
        }
    }

    private func openLocalPreview(_ file: PendingAttachment) {
        if isRasterImage(file.name), let image = UIImage(data: file.data) {
            lightbox = ImageLightboxItem(name: file.name, image: image)
        } else {
            previews.append(PreviewRequest(source: .localFile(file)))
        }
    }

    @MainActor
    private func presentNodeImage(path: String, name: String, mime: String) async {
        if let cached = AttachmentImageCache.shared.object(forKey: path as NSString) {
            lightbox = ImageLightboxItem(name: name, image: cached)
            return
        }
        lightboxLoadingName = name
        if let data = await chat.fetchAttachmentBytes(path: path), let image = UIImage(data: data) {
            AttachmentImageCache.shared.setObject(image, forKey: path as NSString)
            lightboxLoadingName = nil
            lightbox = ImageLightboxItem(name: name, image: image)
        } else {
            lightboxLoadingName = nil
            previews.append(PreviewRequest(source: .nodeFile(path: path, name: name, mime: mime)))
        }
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
            session: session, taskRepository: container.taskRepository, drawerOpen: $drawerOpen,
            drawerSwipeEnabled: !overlayCoveringChat,
            onOpenConnection: { connectPanelOpen = true },
            onOpenSettings: { settingsOpen = true },
            onOpenApps: { launchpadOpen = true; appReturnTarget = "chat"; appReturnGeneration = nil },
            onOpenTask: { taskId = $0 },
            onOpenNodePreview: { path, name, mime in
                openNodePreview(path: path, name: name, mime: mime)
            },
            onPreviewLocal: { file in
                openLocalPreview(file)
            },
            onPreviewInline: { name, code in
                previews.append(PreviewRequest(source: .inlineText(displayName: name, text: code, mime: "text/plain")))
            }
        )
        .ignoresSafeArea(.container)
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
                                       pushManager: push, session: session, reveal: reveal, onClose: { settingsOpen = false })
                    }
                }
                if let id = taskId {
                    FullScreenOverlay(colors: colors) {
                        TaskDetailScreen(repository: container.taskRepository, chat: chat, nodeManager: nodeManager,
                                         store: container.store, settings: settings, appearance: appearance, taskId: id,
                                         onBack: { taskId = nil },
                                         onOpenTask: { taskId = $0 },
                                         onOpenPreview: { path, name, mime in
                            openNodePreview(path: path, name: name, mime: mime)
                        },
                                         onPreviewFence: { name, code in
                            previews.append(PreviewRequest(source: .inlineText(displayName: name, text: code, mime: "text/plain")))
                        })
                        .id(id)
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
            if lightboxLoadingName != nil {
                ZStack {
                    Color.black.opacity(0.7).ignoresSafeArea()
                    ProgressView().tint(.white).scaleEffect(1.2)
                }
                .onTapGesture { lightboxLoadingName = nil }
            }
            if let lightbox {
                ImageLightboxView(item: lightbox) {
                    self.lightbox = nil
                }
            }
            if let snapshot = reveal.snapshot {
                GeometryReader { geo in
                    let maxR = hypot(max(reveal.origin.x, geo.size.width - reveal.origin.x),
                                     max(reveal.origin.y, geo.size.height - reveal.origin.y))
                    let radius = maxR * reveal.progress
                    Image(uiImage: snapshot)
                        .resizable()
                        .scaledToFill()
                        .frame(width: geo.size.width, height: geo.size.height)
                        .clipped()
                        .mask(
                            ZStack {
                                Rectangle().fill(Color.black)
                                Circle()
                                    .frame(width: radius * 2, height: radius * 2)
                                    .position(x: reveal.origin.x, y: reveal.origin.y)
                                    .blendMode(.destinationOut)
                            }
                            .compositingGroup()
                        )
                        .ignoresSafeArea()
                }
                .ignoresSafeArea()
                .allowsHitTesting(false)
                .accessibilityHidden(true)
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

import Foundation
import Combine

@MainActor
final class AppContainer: ObservableObject {
    let store: SecureStore
    let nodeManager: NodeSessionManager
    let previewRepository: PreviewRepository
    let chatController: ChatController
    let connections: ConnectionController
    let settingsRepository: SettingsRepository
    let taskRepository: TaskRepository
    let appearance: AppearanceController
    let appsRepository: AppsRepository
    let appsController: AppsController
    let appWebHost: AppWebHost
    let pushManager: PushManager
    let appLogoLoader: AppLogoLoader
    private var cancellables = Set<AnyCancellable>()

    init(store: SecureStore = KeychainSecureStore()) {
        self.store = store
        let manager = NodeSessionManager()
        self.nodeManager = manager
        let preview = PreviewRepository(nodeManager: manager, store: store)
        self.previewRepository = preview
        let chat = ChatController(nodeManager: manager, store: store)
        self.chatController = chat
        let connection = ConnectionController(store: store, nodeManager: manager, previewRepository: preview)
        self.connections = connection
        self.settingsRepository = SettingsRepository(nodeManager: manager, store: store)
        self.taskRepository = TaskRepository(nodeManager: manager)
        let appearanceController = AppearanceController(store: store)
        self.appearance = appearanceController
        self.appsRepository = AppsRepository()
        let apps = AppsController(nodeManager: manager, repository: appsRepository)
        self.appsController = apps
        // Logos are fetched lazily through the current session's authenticated HarnessAPI.
        let logos = AppLogoLoader(sessionProvider: { [weak manager] in
            guard let session = manager?.current else { return nil }
            return AppLogoSession(generation: session.generation, source: HarnessAppLogoSource(api: session.api))
        })
        logos.onNeedRevisions = { [weak apps] in
            guard let apps, !apps.listState.loaded, !apps.listState.loading else { return }
            apps.refreshList()
        }
        self.appLogoLoader = logos
        let host = AppWebHost()
        self.appWebHost = host
        apps.host = host
        let push = PushManager(store: store)
        self.pushManager = push
        push.configure()
        AppDelegate.pushManager = push
        // Revisions for chat messages (which only carry an app key) come from the loaded app list.
        apps.$listState
            .sink { [weak logos] state in logos?.updateRevisions(state.apps, loaded: state.loaded) }
            .store(in: &cancellables)

        manager.onSessionReset = { [weak self] generation in
            guard let self else { return }
            self.previewRepository.onSessionReset()
            self.chatController.handleSessionReset(generation: generation)
            self.appsController.onSessionReset(generation: generation)
            self.appLogoLoader.reset()
            self.settingsRepository.onSessionReset()
            if let session = self.nodeManager.current {
                Task {
                    _ = try? await self.settingsRepository.getSettings()
                    await VoiceEnsure.autoStart(
                        api: session.api,
                        prefs: self.settingsRepository.voicePrefs,
                        locale: self.appearance.state.locale
                    )
                }
            }
        }
        manager.onNodeAuthFailure = { [weak self] session, status in
            self?.connections.handleNodeAuthFailure(session, status: status)
        }
        chat.voicePrefs = { [weak self] in self?.settingsRepository.voicePrefs ?? VoicePrefs() }
        chat.onNotification = { [weak self] kind, harnessId, eventId in
            self?.pushManager.handleLocalEvent(kind: kind, harnessId: harnessId, eventId: eventId)
        }
        chat.onEvent = { [weak self] generation, event in
            self?.appsController.onChatEvent(generation: generation, event: event)
            self?.taskRepository.handleEvent(generation: generation, event)
        }
        connection.onLogout = { [weak self] in
            await self?.pushManager.unbindOnLogout()
        }
        push.isClaimedNode = { [weak self] harnessId in
            guard let current = self?.nodeManager.current else { return false }
            return current.harnessId == harnessId && current.source.hasPrefix("claimed")
        }
        push.onRoutingTarget = { _ in }

        Task { [weak self] in
            await self?.connections.restoreSession()
            if self?.connections.account != nil {
                await self?.pushManager.refreshRegistration()
            }
        }
    }
}

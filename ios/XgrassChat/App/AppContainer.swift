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
        self.settingsRepository = SettingsRepository(nodeManager: manager)
        self.taskRepository = TaskRepository(nodeManager: manager)
        let appearanceController = AppearanceController(store: store)
        self.appearance = appearanceController
        self.appsRepository = AppsRepository()
        let apps = AppsController(nodeManager: manager, repository: appsRepository)
        self.appsController = apps
        let host = AppWebHost()
        self.appWebHost = host
        apps.host = host
        let push = PushManager(store: store)
        self.pushManager = push
        push.configure()
        AppDelegate.pushManager = push

        manager.onSessionReset = { [weak self] generation in
            guard let self else { return }
            self.previewRepository.onSessionReset()
            self.chatController.handleSessionReset(generation: generation)
            self.appsController.onSessionReset(generation: generation)
            self.settingsRepository.onSessionReset()
            if self.nodeManager.current != nil {
                Task { _ = try? await self.settingsRepository.getSettings() }
            }
        }
        manager.onNodeAuthFailure = { [weak self] session, status in
            self?.connections.handleNodeAuthFailure(session, status: status)
        }
        chat.onNotification = { [weak self] kind, harnessId, eventId in
            self?.pushManager.handleLocalEvent(kind: kind, harnessId: harnessId, eventId: eventId)
        }
        chat.onEvent = { [weak self] generation, event in
            self?.appsController.onChatEvent(generation: generation, event: event)
        }
        connection.onLogout = { [weak self] in
            await self?.pushManager.unbindOnLogout()
        }
        push.isClaimedNode = { [weak self] harnessId in
            guard let current = self?.nodeManager.current else { return false }
            return current.harnessId == harnessId && current.source.hasPrefix("claimed")
        }
        push.onRoutingTarget = { _ in }

        if connection.account != nil {
            Task { [weak self] in
                await self?.connections.refreshKeys()
                await self?.connections.refreshDevices()
                await self?.pushManager.refreshRegistration()
            }
        }
    }
}

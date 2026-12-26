import Foundation
import UserNotifications
import UIKit
import Combine
#if canImport(FirebaseMessaging)
import FirebaseCore
import FirebaseMessaging
#endif

struct NotificationTarget: Equatable, Identifiable {
    let id = UUID()
    let harnessId: String
    let kind: String
    let eventId: String
}

final class AppDelegate: NSObject, UIApplicationDelegate {
    static weak var pushManager: PushManager?

    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        #if canImport(FirebaseMessaging)
        if Bundle.main.path(forResource: "GoogleService-Info", ofType: "plist") != nil,
           FirebaseApp.app() == nil {
            FirebaseApp.configure()
        }
        #endif
        if let userInfo = launchOptions?[.remoteNotification] as? [AnyHashable: Any] {
            Task { @MainActor in
                AppDelegate.pushManager?.handleRemoteUserInfo(userInfo)
            }
        }
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        let hex = deviceToken.map { String(format: "%02x", $0) }.joined()
        Task { @MainActor in
            AppDelegate.pushManager?.handleAPNsToken(hex: hex, raw: deviceToken)
        }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        Task { @MainActor in
            AppDelegate.pushManager?.handleAPNsRegistrationFailure(error)
        }
    }
}

@MainActor
final class PushManager: NSObject, ObservableObject {
    @Published var authorizationStatus: UNAuthorizationStatus = .notDetermined
    @Published var prefs = NotificationPrefs.all
    @Published var registeredProvider: String = "none"
    @Published var deviceRowId: String? = nil
    @Published var lastError: String? = nil
    @Published var pendingTarget: NotificationTarget? = nil
    @Published var firebaseConfigured = false
    @Published var hasLocalPrefs = false

    private let store: SecureStore
    private var fcmToken: String?
    private var apnsTokenHex: String?
    private var seenEvents: [String] = []
    private var seenSet = Set<String>()
    private var refreshTask: Task<Void, Never>?
    var appActive = false
    var isClaimedNode: ((String) -> Bool)?
    var onRoutingTarget: ((NotificationTarget) -> Void)?

    private static let maxSeen = 512

    init(store: SecureStore) {
        self.store = store
        super.init()
        loadLocalPrefs()
        configureFirebaseIfAvailable()
    }

    func configure() {
        AppDelegate.pushManager = self
        UNUserNotificationCenter.current().delegate = self
        refreshAuthorizationStatus()
        #if canImport(FirebaseMessaging)
        if firebaseConfigured {
            Messaging.messaging().delegate = self
        }
        #endif
    }

    private func configureFirebaseIfAvailable() {
        #if canImport(FirebaseMessaging)
        if Bundle.main.path(forResource: "GoogleService-Info", ofType: "plist") != nil {
            if FirebaseApp.app() == nil { FirebaseApp.configure() }
            firebaseConfigured = true
        } else {
            firebaseConfigured = false
        }
        #else
        firebaseConfigured = false
        #endif
    }

    private func loadLocalPrefs() {
        let snap = store.snapshot()
        if let raw = snap.notificationKinds {
            prefs = NotificationPrefs(chatDone: raw["chat_done"] ?? true,
                                      scheduleReminder: raw["schedule_reminder"] ?? true,
                                      approvalAsk: raw["approval_ask"] ?? true)
            hasLocalPrefs = true
        } else if snap.prefs["notify_prefs_set"] == "1" {
            prefs = NotificationPrefs(chatDone: snap.prefs["notify_chat_done"] != "0",
                                      scheduleReminder: snap.prefs["notify_schedule_reminder"] != "0",
                                      approvalAsk: snap.prefs["notify_approval_ask"] != "0")
            hasLocalPrefs = true
        } else {
            prefs = .all
        }
    }

    private func saveLocalPrefs() {
        store.mutate {
            $0.notificationKinds = ["chat_done": prefs.chatDone,
                                    "schedule_reminder": prefs.scheduleReminder,
                                    "approval_ask": prefs.approvalAsk]
            $0.prefs["notify_prefs_set"] = "1"
        }
        hasLocalPrefs = true
    }

    private var pushDeviceId: String {
        if let existing = store.snapshot().prefs["push_device_id"], !existing.isEmpty { return existing }
        let generated = "ios-\(UUID().uuidString.lowercased())"
        store.setPref("push_device_id", generated)
        return generated
    }

    private func makeServerAPI() -> ServerAPI? {
        guard let state = store.accountState, !state.token.isEmpty else { return nil }
        let allowHTTP = AppConfig.isDebug && (URL(string: state.serverURL)?.scheme == "http")
            && Loopback.isLoopbackHost(URL(string: state.serverURL)?.host ?? "")
        return try? ServerAPI(baseURL: state.serverURL, bearer: state.token,
                              allowsHTTP: allowHTTP, clientInstallCredential: store.clientInstallCredential)
    }

    func refreshAuthorizationStatus() {
        UNUserNotificationCenter.current().getNotificationSettings { [weak self] settings in
            Task { @MainActor [weak self] in
                self?.authorizationStatus = settings.authorizationStatus
            }
        }
    }

    /// Request permission and register with APNs. Never crashes on simulator
    /// (APNs registration failure falls back to provider `none`).
    func requestPermissionAndRegister() async {
        do {
            let granted = try await UNUserNotificationCenter.current()
                .requestAuthorization(options: [.alert, .sound, .badge])
            refreshAuthorizationStatus()
            if granted {
                UIApplication.shared.registerForRemoteNotifications()
            } else {
                await refreshRegistration()
            }
        } catch {
            lastError = "通知授权失败：\(error.localizedDescription)"
            await refreshRegistration()
        }
    }

    func handleAPNsToken(hex: String, raw: Data) {
        apnsTokenHex = hex
        #if canImport(FirebaseMessaging)
        if firebaseConfigured {
            Messaging.messaging().apnsToken = raw
            fetchFcmToken()
        } else {
            Task { await refreshRegistration() }
        }
        #else
        // Without Firebase Messaging we cannot obtain an FCM registration
        // token; register provider `none` instead of sending an APNs token.
        Task { await refreshRegistration() }
        #endif
    }

    func handleAPNsRegistrationFailure(_ error: Error) {
        lastError = "APNs 注册失败：\(error.localizedDescription)"
        Task { await refreshRegistration() }
    }

    private func fetchFcmToken() {
        #if canImport(FirebaseMessaging)
        Messaging.messaging().token { [weak self] token, error in
            Task { @MainActor [weak self] in
                guard let self else { return }
                if let token, !token.isEmpty {
                    self.handleFcmToken(token)
                } else {
                    self.lastError = "Firebase 未返回注册令牌：\(error?.localizedDescription ?? "未知错误")"
                    await self.refreshRegistration()
                }
            }
        }
        #endif
    }

    func handleFcmToken(_ token: String) {
        let changed = fcmToken != token
        fcmToken = token
        if changed { Task { await refreshRegistration() } }
    }

    /// Called after login and at app start/foreground to upsert the device row.
    func refreshRegistration() async {
        guard let api = makeServerAPI() else { return }
        let deviceId = pushDeviceId
        let authorized = authorizationStatus == .authorized || authorizationStatus == .provisional || authorizationStatus == .ephemeral
        let provider: String
        let token: String?
        if authorized, firebaseConfigured, let fcmToken, !fcmToken.isEmpty {
            provider = "fcm"
            token = fcmToken
        } else {
            provider = "none"
            token = nil
        }
        do {
            let device = try await api.registerDevice(deviceId: deviceId, pushProvider: provider, pushToken: token)
            deviceRowId = device.id
            registeredProvider = device.pushProvider
            store.setPref("push_registered_device_id", device.id)
            store.setPref("push_registered_provider", device.pushProvider)
            lastError = nil
            await syncPrefsWithServer(api: api, deviceRowId: device.id)
        } catch let error as ServerError {
            if error.status == 409 {
                lastError = "该设备 ID 已属于其他账号，未接管其他账号的设备"
            } else {
                lastError = error.message
            }
        } catch {
            lastError = error.localizedDescription
        }
    }

    func syncPrefsFromServer() async {
        guard let api = makeServerAPI() else { return }
        let id = deviceRowId ?? store.snapshot().prefs["push_registered_device_id"]
        guard let id, !id.isEmpty else { return }
        do {
            let remote = try await api.deviceNotifications(id: id)
            if !hasLocalPrefs { prefs = remote; saveLocalPrefs() }
        } catch {
            // Non-fatal; local switches still apply client-side.
        }
    }

    private func syncPrefsWithServer(api: ServerAPI, deviceRowId: String) async {
        if hasLocalPrefs {
            do {
                let updated = try await api.setDeviceNotifications(id: deviceRowId, prefs: prefs)
                prefs = updated
            } catch {
                // Keep local selection; next explicit toggle retries.
            }
        } else {
            do {
                prefs = try await api.deviceNotifications(id: deviceRowId)
                saveLocalPrefs()
            } catch {
                prefs = .all
            }
        }
    }

    /// Toggle one kind. Optimistically updates local state (and client-side
    /// filtering), persists it, then writes the server preference; rollback
    /// on failure so the server remains the source of truth for delivery.
    func setPref(_ kind: String, enabled: Bool) async {
        let previous = prefs
        switch kind {
        case "chat_done": prefs.chatDone = enabled
        case "schedule_reminder": prefs.scheduleReminder = enabled
        case "approval_ask": prefs.approvalAsk = enabled
        default: return
        }
        saveLocalPrefs()
        guard let api = makeServerAPI() else { return }
        let id = deviceRowId ?? store.snapshot().prefs["push_registered_device_id"]
        guard let id, !id.isEmpty else { return }
        do {
            prefs = try await api.setDeviceNotifications(id: id, prefs: prefs)
            saveLocalPrefs()
        } catch {
            prefs = previous
            saveLocalPrefs()
            lastError = "保存通知偏好失败：\(error.localizedDescription)"
        }
    }

    func allows(kind: String) -> Bool {
        switch kind {
        case "chat_done": return prefs.chatDone
        case "schedule_reminder": return prefs.scheduleReminder
        case "approval_ask": return prefs.approvalAsk
        default: return false
        }
    }

    /// Unbind this device before logout (best-effort, while the session lives).
    func unbindOnLogout() async {
        guard let api = makeServerAPI() else { return }
        let id = deviceRowId ?? store.snapshot().prefs["push_registered_device_id"]
        if let id, !id.isEmpty { try? await api.deleteDevice(id: id) }
        deviceRowId = nil
        registeredProvider = "none"
        store.mutate {
            $0.prefs.removeValue(forKey: "push_registered_device_id")
            $0.prefs.removeValue(forKey: "push_registered_provider")
        }
        cancelPendingDeliveredNotifications()
    }

    func cancelPendingDeliveredNotifications() {
        UNUserNotificationCenter.current().removeAllDeliveredNotifications()
        UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
    }

    // MARK: local notifications / routing

    func handleLocalEvent(kind: String, harnessId: String, eventId: String) {
        guard allows(kind: kind) else { return }
        let key = "\(kind)|\(harnessId)|\(eventId)"
        if seenSet.contains(key) { return }
        markSeen(key)
        // Foreground focused: suppress system banners; the transcript updates live.
        if appActive { return }
        // Claimed nodes with remote push enabled: only the remote push owns the
        // system banner, so never post a duplicate local notification.
        if registeredProvider == "fcm", isClaimedNode?(harnessId) == true { return }
        postLocal(kind: kind, harnessId: harnessId, eventId: eventId)
    }

    private func markSeen(_ key: String) {
        if seenSet.insert(key).inserted {
            seenEvents.append(key)
            if seenEvents.count > Self.maxSeen {
                let removed = seenEvents.removeFirst()
                seenSet.remove(removed)
            }
        }
    }

    private func postLocal(kind: String, harnessId: String, eventId: String) {
        let content = UNMutableNotificationContent()
        content.title = localized("XGRASS_CHAT_TITLE", fallback: "Xgrass")
        switch kind {
        case "chat_done": content.body = localized("XGRASS_CHAT_DONE", fallback: "回复已完成")
        case "schedule_reminder": content.body = localized("XGRASS_REMINDER_DUE", fallback: "提醒到期")
        case "approval_ask": content.body = localized("XGRASS_APPROVAL_WAITING", fallback: "等待审批")
        default: return
        }
        content.sound = .default
        content.userInfo = ["kind": kind, "harness_id": harnessId, "event_id": eventId]
        let request = UNNotificationRequest(identifier: "xgrass-\(kind)-\(eventId)", content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request)
    }

    private func localized(_ key: String, fallback: String) -> String {
        let value = Bundle.main.localizedString(forKey: key, value: fallback, table: nil)
        return value.isEmpty ? fallback : value
    }

    private func handleNotificationUserInfo(_ userInfo: [AnyHashable: Any]) {
        guard let kind = userInfo["kind"] as? String,
              ["chat_done", "schedule_reminder", "approval_ask"].contains(kind),
              let harnessId = userInfo["harness_id"] as? String, !harnessId.isEmpty,
              let eventId = userInfo["event_id"] as? String, !eventId.isEmpty else { return }
        markSeen("\(kind)|\(harnessId)|\(eventId)")
        guard allows(kind: kind) else { return }
        let target = NotificationTarget(harnessId: harnessId, kind: kind, eventId: eventId)
        pendingTarget = target
        onRoutingTarget?(target)
    }

    func consumePendingTarget() { pendingTarget = nil }

    func handleRemoteUserInfo(_ userInfo: [AnyHashable: Any]) {
        handleNotificationUserInfo(userInfo)
    }

    func setAppActive(_ active: Bool) {
        appActive = active
        if active { refreshAuthorizationStatus() }
    }
}

extension PushManager: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            willPresent notification: UNNotification,
                                            withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        let userInfo = notification.request.content.userInfo
        Task { @MainActor [weak self] in
            guard let self else { completionHandler([]); return }
            // Foreground focus suppresses banners; still record dedup keys.
            if let kind = userInfo["kind"] as? String,
               let harnessId = userInfo["harness_id"] as? String,
               let eventId = userInfo["event_id"] as? String {
                self.markSeen("\(kind)|\(harnessId)|\(eventId)")
                if !self.appActive && self.allows(kind: kind) {
                    completionHandler([.banner, .sound, .list])
                    return
                }
            }
            completionHandler(self.appActive ? [] : [.banner, .sound, .list])
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            didReceive response: UNNotificationResponse,
                                            withCompletionHandler completionHandler: @escaping () -> Void) {
        let userInfo = response.notification.request.content.userInfo
        Task { @MainActor [weak self] in
            self?.handleNotificationUserInfo(userInfo)
            completionHandler()
        }
    }
}

#if canImport(FirebaseMessaging)
extension PushManager: MessagingDelegate {
    nonisolated func messaging(_ messaging: Messaging, didReceiveRegistrationToken fcmToken: String?) {
        guard let fcmToken, !fcmToken.isEmpty else { return }
        Task { @MainActor [weak self] in self?.handleFcmToken(fcmToken) }
    }
}
#endif

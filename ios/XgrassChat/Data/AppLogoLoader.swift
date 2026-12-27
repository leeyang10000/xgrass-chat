import Foundation
import UIKit

// MARK: - Policy (pure, unit-testable)

/// Rules for the Harness-published app logo (`app.json` `logo` → AppSummary `logo` revision).
/// The client never invents a logo: it only asks the node for the one the Harness validated.
enum AppLogoPolicy {
    static let maxRevLength = 64
    /// 512×512 opaque PNGs are small; anything bigger is treated as a failure.
    static let maxBytes = 2 * 1024 * 1024
    static let maxPixelSide: CGFloat = 2048

    /// Opaque revision (`[A-Za-z0-9._-]`, 1...64). Anything else means "no logo".
    static func normalizedRev(_ raw: String?) -> String? {
        guard let raw, !raw.isEmpty, raw.utf8.count <= maxRevLength else { return nil }
        for scalar in raw.unicodeScalars {
            switch scalar.value {
            case 0x30...0x39, 0x41...0x5A, 0x61...0x7A, 0x2E, 0x5F, 0x2D: continue
            default: return nil
            }
        }
        return raw
    }

    private static let queryAllowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")

    /// `/api/apps/logo?key=<percent-encoded app.key>[&rev=<rev>]`; nil when the key is not a valid app key.
    /// An invalid `rev` is dropped (the server allows omitting it) rather than sent.
    static func requestPath(key: String, rev: String?) -> String? {
        guard AppKeys.parse(key) != nil,
              let encoded = key.addingPercentEncoding(withAllowedCharacters: queryAllowed) else { return nil }
        var path = "/api/apps/logo?key=" + encoded
        if let rev = normalizedRev(rev) { path += "&rev=" + rev }
        return path
    }

    static func cacheKey(key: String, rev: String?) -> String {
        key + "|" + (normalizedRev(rev) ?? "")
    }

    static func cost(of image: UIImage) -> Int {
        let width = image.cgImage?.width ?? Int(image.size.width * image.scale)
        let height = image.cgImage?.height ?? Int(image.size.height * image.scale)
        return max(1, width * height * 4)
    }

    /// `UIImage(data:)` failure, empty/oversized data or absurd dimensions all count as a failed load.
    static func decode(_ data: Data) -> UIImage? {
        guard !data.isEmpty, data.count <= maxBytes, let image = UIImage(data: data) else { return nil }
        let width = image.size.width * image.scale
        let height = image.size.height * image.scale
        guard width >= 1, height >= 1, width <= maxPixelSide, height <= maxPixelSide else { return nil }
        return image
    }
}

enum AppLogoFetchError: Error, Equatable {
    case notFound        // 404 not_found
    case invalidRequest  // 400 invalid_input / unusable key
    case auth            // 401 / 403
    case transient       // network, TLS, 5xx, relay ticket
    case badImage        // 200 but not a decodable image
}

/// Bounded retry policy: never a request storm, and nothing retries on a timer — a retry only
/// happens when a view asks again after the backoff window has elapsed.
enum AppLogoBackoff {
    static let transientBase: TimeInterval = 5
    static let transientCap: TimeInterval = 300
    static let permanent: TimeInterval = 600
    static let auth: TimeInterval = 60

    static func delay(_ error: AppLogoFetchError, consecutiveFailures n: Int) -> TimeInterval {
        switch error {
        case .notFound, .invalidRequest, .badImage:
            return permanent
        case .auth:
            return auth
        case .transient:
            let exponent = Double(min(max(n - 1, 0), 8))
            return min(transientCap, transientBase * pow(3, exponent))
        }
    }
}

// MARK: - Data source (injectable)

protocol AppLogoSource: Sendable {
    func fetchLogo(key: String, rev: String?) async throws -> Data
}

struct AppLogoSession {
    let generation: Int64
    let source: AppLogoSource
}

/// Fetches through the session's existing authenticated `HarnessAPI` (same bearer, relay ticket,
/// certificate pin and no-redirect policy as the app list) — no separate URLSession.
struct HarnessAppLogoSource: AppLogoSource {
    let api: HarnessAPI

    func fetchLogo(key: String, rev: String?) async throws -> Data {
        guard let path = AppLogoPolicy.requestPath(key: key, rev: rev) else { throw AppLogoFetchError.invalidRequest }
        let response: HTTPResponseData
        do {
            response = try await api.getBinary(path, accept: "image/png", maxBytes: AppLogoPolicy.maxBytes)
        } catch let error as XgrassError {
            throw Self.map(error)
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            throw AppLogoFetchError.transient
        }
        return try Self.interpret(status: response.status, headers: response.headers, body: response.body)
    }

    static func interpret(status: Int, headers: [String: String], body: Data) throws -> Data {
        switch status {
        case 200:
            let type = headers.first { $0.key.lowercased() == "content-type" }?.value.lowercased() ?? ""
            guard type.hasPrefix("image/"), !body.isEmpty else { throw AppLogoFetchError.badImage }
            return body
        case 404: throw AppLogoFetchError.notFound
        case 400: throw AppLogoFetchError.invalidRequest
        case 401, 403: throw AppLogoFetchError.auth
        default: throw AppLogoFetchError.transient
        }
    }

    static func map(_ error: XgrassError) -> Error {
        if error.aborted { return CancellationError() }
        if error.isNodeAuthRejected || error.isNodeForbidden { return AppLogoFetchError.auth }
        if error.status == 404 { return AppLogoFetchError.notFound }
        if error.status == 400 { return AppLogoFetchError.invalidRequest }
        return AppLogoFetchError.transient
    }
}

// MARK: - Bounded cache

/// `NSCache<NSString, UIImage>` (so the system can purge it under memory pressure) plus explicit LRU
/// bookkeeping so the count/cost limits are deterministic instead of NSCache's best-effort ones.
@MainActor
final class AppLogoCache {
    let maxCount: Int
    let maxCost: Int
    private let storage = NSCache<NSString, UIImage>()
    private var costs: [String: Int] = [:]
    private var order: [String] = []   // least recently used first
    private var totalCost = 0

    init(maxCount: Int = 64, maxCost: Int = 24 * 1024 * 1024) {
        self.maxCount = max(1, maxCount)
        self.maxCost = max(1, maxCost)
        // Backstop only (memory-pressure purge). The deterministic limits are enforced by `insert`.
        storage.countLimit = self.maxCount * 2
        storage.totalCostLimit = self.maxCost * 2
    }

    var count: Int { order.count }

    func image(forKey key: String) -> UIImage? {
        guard let image = storage.object(forKey: key as NSString) else {
            if costs[key] != nil { forget(key) }   // purged by the system
            return nil
        }
        if let index = order.firstIndex(of: key) {
            order.remove(at: index)
            order.append(key)
        }
        return image
    }

    func insert(_ image: UIImage, forKey key: String) {
        if costs[key] != nil { forget(key) }
        let cost = AppLogoPolicy.cost(of: image)
        guard cost <= maxCost else { return }   // larger than the whole budget: never cached
        storage.setObject(image, forKey: key as NSString, cost: cost)
        costs[key] = cost
        order.append(key)
        totalCost += cost
        while order.count > 1, order.count > maxCount || totalCost > maxCost {
            forget(order[0])
        }
    }

    func removeAll() {
        storage.removeAllObjects()
        costs.removeAll()
        order.removeAll()
        totalCost = 0
    }

    private func forget(_ key: String) {
        storage.removeObject(forKey: key as NSString)
        if let cost = costs.removeValue(forKey: key) { totalCost -= cost }
        order.removeAll { $0 == key }
    }
}

// MARK: - Loader

/// Loads Harness app logos lazily. Never blocks the app list: callers `await` it from a view `.task`,
/// which is cancelled when the view disappears. Same-key requests are coalesced; the underlying
/// fetch is cancelled only when its last waiter goes away.
@MainActor
final class AppLogoLoader: ObservableObject {
    /// Bumped by `reset()` (node switch / disconnect); views reload on change.
    @Published private(set) var epoch = 0
    /// `app.key` → logo revision from the loaded app list (used where only the key is known, e.g. chat).
    @Published private(set) var revisions: [String: String] = [:]
    @Published private(set) var revisionsKnown = false
    /// Asked (at most once per render pass of an app message) to load the app list when revisions are unknown.
    var onNeedRevisions: (() -> Void)?

    static let maxTrackedFailures = 128

    private struct Failure {
        var count: Int
        var retryAt: TimeInterval
    }

    @MainActor
    private final class Inflight {
        var task: Task<UIImage?, Never>!
        var waiters = 0
        var finished = false
    }

    @MainActor
    private final class Waiter { var released = false }

    private let sessionProvider: @MainActor () -> AppLogoSession?
    private let now: () -> TimeInterval
    private let maxConcurrent: Int
    private let cache: AppLogoCache
    private var inflight: [String: Inflight] = [:]
    private var failures: [String: Failure] = [:]
    private var activeFetches = 0
    private var slotWaiters: [CheckedContinuation<Void, Never>] = []

    init(sessionProvider: @escaping @MainActor () -> AppLogoSession?,
         maxCount: Int = 64, maxCost: Int = 24 * 1024 * 1024, maxConcurrent: Int = 4,
         now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }) {
        self.sessionProvider = sessionProvider
        self.cache = AppLogoCache(maxCount: maxCount, maxCost: maxCost)
        self.maxConcurrent = max(1, maxConcurrent)
        self.now = now
    }

    var cachedCount: Int { cache.count }
    var inflightCount: Int { inflight.count }
    var trackedFailureCount: Int { failures.count }

    // MARK: revisions

    func revision(for key: String) -> String? { revisions[key] }

    func updateRevisions(_ apps: [AppSummary], loaded: Bool) {
        var map: [String: String] = [:]
        for app in apps {
            if let rev = AppLogoPolicy.normalizedRev(app.logo) { map[app.key] = rev }
        }
        if map != revisions { revisions = map }
        if loaded != revisionsKnown { revisionsKnown = loaded }
    }

    func requestRevisions() { onNeedRevisions?() }

    // MARK: loading

    func cachedImage(key: String, rev: String?) -> UIImage? {
        cache.image(forKey: AppLogoPolicy.cacheKey(key: key, rev: rev))
    }

    /// nil means "no logo available right now" — the caller keeps showing the emoji fallback.
    func load(key: String, rev: String?) async -> UIImage? {
        guard AppLogoPolicy.requestPath(key: key, rev: rev) != nil else { return nil }
        let ck = AppLogoPolicy.cacheKey(key: key, rev: rev)
        if let hit = cache.image(forKey: ck) { return hit }
        if let failure = failures[ck], now() < failure.retryAt { return nil }

        let entry: Inflight
        if let existing = inflight[ck], !existing.finished {
            entry = existing
        } else {
            let created = Inflight()
            let startEpoch = epoch
            let normalizedRev = AppLogoPolicy.normalizedRev(rev)
            created.task = Task { [weak self] in
                await self?.run(ck: ck, key: key, rev: normalizedRev, startEpoch: startEpoch, entry: created)
            }
            inflight[ck] = created
            entry = created
        }
        entry.waiters += 1
        let waiter = Waiter()
        return await withTaskCancellationHandler {
            let value = await entry.task.value
            self.release(waiter, from: entry, ck: ck)
            return value
        } onCancel: {
            Task { @MainActor in self.release(waiter, from: entry, ck: ck) }
        }
    }

    /// Node switch / disconnect: logos are per node, so drop everything and cancel in-flight work.
    func reset() {
        epoch += 1
        for entry in inflight.values { entry.task.cancel() }
        inflight.removeAll()
        failures.removeAll()
        cache.removeAll()
        if !revisions.isEmpty { revisions = [:] }
        if revisionsKnown { revisionsKnown = false }
    }

    // MARK: internals

    private func release(_ waiter: Waiter, from entry: Inflight, ck: String) {
        guard !waiter.released else { return }
        waiter.released = true
        entry.waiters -= 1
        if entry.waiters <= 0, !entry.finished {
            entry.task.cancel()
            if inflight[ck] === entry { inflight[ck] = nil }
        }
    }

    private func run(ck: String, key: String, rev: String?, startEpoch: Int, entry: Inflight) async -> UIImage? {
        await acquireSlot()
        defer { releaseSlot() }
        var result: UIImage?
        if !Task.isCancelled, startEpoch == epoch, let session = sessionProvider() {
            do {
                let data = try await session.source.fetchLogo(key: key, rev: rev)
                let stale = Task.isCancelled || startEpoch != epoch
                    || sessionProvider()?.generation != session.generation
                if stale {
                    // Discard: cancelled, or the node changed while the request was in flight.
                } else if let image = AppLogoPolicy.decode(data) {
                    cache.insert(image, forKey: ck)
                    failures[ck] = nil
                    result = image
                } else {
                    recordFailure(ck, .badImage)
                }
            } catch is CancellationError {
                // Cancelled work is not a failure and must not start a backoff window.
            } catch let error as AppLogoFetchError {
                if !Task.isCancelled, startEpoch == epoch { recordFailure(ck, error) }
            } catch {
                if !Task.isCancelled, startEpoch == epoch { recordFailure(ck, .transient) }
            }
        }
        entry.finished = true
        if inflight[ck] === entry { inflight[ck] = nil }
        return result
    }

    private func recordFailure(_ ck: String, _ error: AppLogoFetchError) {
        let next = (failures[ck]?.count ?? 0) + 1
        failures[ck] = Failure(count: next, retryAt: now() + AppLogoBackoff.delay(error, consecutiveFailures: next))
        if failures.count > Self.maxTrackedFailures,
           let oldest = failures.min(by: { $0.value.retryAt < $1.value.retryAt })?.key {
            failures[oldest] = nil
        }
    }

    private func acquireSlot() async {
        if activeFetches < maxConcurrent {
            activeFetches += 1
            return
        }
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            slotWaiters.append(continuation)
        }
    }

    private func releaseSlot() {
        if slotWaiters.isEmpty {
            activeFetches -= 1
        } else {
            slotWaiters.removeFirst().resume()   // hand the slot over
        }
    }
}

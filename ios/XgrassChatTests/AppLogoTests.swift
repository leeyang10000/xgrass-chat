import XCTest
import UIKit
@testable import XgrassChat

// MARK: - Helpers

private func pngData(side: CGFloat = 8) -> Data {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    format.opaque = true
    return UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format).pngData { context in
        UIColor.systemBlue.setFill()
        context.fill(CGRect(x: 0, y: 0, width: side, height: side))
    }
}

private func testImage(side: CGFloat = 8) -> UIImage { UIImage(data: pngData(side: side))! }

private func parse(_ json: String) -> AppSummary {
    AppsParser.parseSummary(JSONValue.parse(json)!)
}

/// Fake data source: scripted results, optional hold gate, call/cancellation/concurrency bookkeeping.
/// All lock use is in synchronous helpers (NSLock must not be taken directly in async code).
final class FakeLogoSource: AppLogoSource, @unchecked Sendable {
    private let lock = NSLock()
    private var calls: [(key: String, rev: String?)] = []
    private var results: [Result<Data, AppLogoFetchError>] = []
    private var holding = false
    private var parked: [CheckedContinuation<Void, Never>] = []
    private var cancelled = false
    private var running = 0
    private var peak = 0

    var callCount: Int { lock.lock(); defer { lock.unlock() }; return calls.count }
    var sawCancellation: Bool { lock.lock(); defer { lock.unlock() }; return cancelled }
    var maxConcurrent: Int { lock.lock(); defer { lock.unlock() }; return peak }
    func call(at index: Int) -> (key: String, rev: String?) { lock.lock(); defer { lock.unlock() }; return calls[index] }

    func enqueue(_ result: Result<Data, AppLogoFetchError>) { lock.lock(); results.append(result); lock.unlock() }
    func hold() { lock.lock(); holding = true; lock.unlock() }
    func releaseAll() {
        lock.lock()
        holding = false
        let waiting = parked
        parked = []
        lock.unlock()
        waiting.forEach { $0.resume() }
    }

    private func begin(_ key: String, _ rev: String?) {
        lock.lock()
        calls.append((key, rev))
        running += 1
        peak = max(peak, running)
        lock.unlock()
    }

    private func park(_ continuation: CheckedContinuation<Void, Never>) {
        lock.lock()
        if holding {
            parked.append(continuation)
            lock.unlock()
        } else {
            lock.unlock()
            continuation.resume()
        }
    }

    private func finish() -> Result<Data, AppLogoFetchError> {
        lock.lock()
        defer { lock.unlock() }
        running -= 1
        if Task.isCancelled { cancelled = true }
        return results.isEmpty ? .failure(.transient) : results.removeFirst()
    }

    func fetchLogo(key: String, rev: String?) async throws -> Data {
        begin(key, rev)
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in park(continuation) }
        return try finish().get()
    }
}

final class TestClock { var now: TimeInterval = 1_000 }

final class SessionBox {
    var source: AppLogoSource?
    var generation: Int64 = 1
    init(_ source: AppLogoSource?) { self.source = source }
}

@MainActor
private func makeLoader(_ box: SessionBox, clock: TestClock = TestClock(), maxCount: Int = 64,
                        maxCost: Int = 24 * 1024 * 1024, maxConcurrent: Int = 4) -> AppLogoLoader {
    AppLogoLoader(sessionProvider: { box.source.map { AppLogoSession(generation: box.generation, source: $0) } },
                  maxCount: maxCount, maxCost: maxCost, maxConcurrent: maxConcurrent, now: { clock.now })
}

private func waitUntil(timeout: TimeInterval = 3, _ condition: () -> Bool) async -> Bool {
    let end = Date().addingTimeInterval(timeout)
    while Date() < end {
        if condition() { return true }
        try? await Task.sleep(nanoseconds: 5_000_000)
    }
    return condition()
}

// MARK: - Parsing, validation, URL construction

final class AppLogoPolicyTests: XCTestCase {
    func testSummaryParsesLogoRevision() {
        let withLogo = parse(#"{"key":"release:browser","id":"browser","name":"Browser","icon":"🌐","logo":"a1.B2_c-3"}"#)
        XCTAssertEqual(withLogo.logo, "a1.B2_c-3")
        XCTAssertEqual(withLogo.icon, "🌐")   // emoji stays as the fallback
        let without = parse(#"{"key":"release:x","id":"x","name":"X","icon":"✅"}"#)
        XCTAssertNil(without.logo)
        XCTAssertEqual(without.icon, "✅")
    }

    func testSummaryTreatsInvalidLogoAsNoLogo() {
        let tooLong = "\"" + String(repeating: "a", count: 65) + "\""
        for bad in ["\"\"", "\"has space\"", "\"a/b\"", "\"a?b\"", "\"a%20b\"", "\"日本\"", "\"a\\n\"", tooLong,
                    "12", "true", "null", "{}", "[]"] {
            let summary = parse("{\"key\":\"release:x\",\"id\":\"x\",\"name\":\"X\",\"icon\":\"🌐\",\"logo\":" + bad + "}")
            XCTAssertNil(summary.logo, bad)
            XCTAssertEqual(summary.icon, "🌐", bad)
            XCTAssertEqual(summary.key, "release:x", bad)
        }
    }

    func testRevisionValidation() {
        let max64 = String(repeating: "a", count: 64)
        for ok in ["a", "A", "0", "a.b", "a_b", "a-b", "v1.2.3-rc_1", max64] {
            XCTAssertEqual(AppLogoPolicy.normalizedRev(ok), ok, ok)
        }
        for bad in [nil, "", " ", "a b", "a+b", "a%41", "a/b", "é", "a\n", String(repeating: "a", count: 65)] as [String?] {
            XCTAssertNil(AppLogoPolicy.normalizedRev(bad), bad ?? "nil")
        }
    }

    func testRequestPathEncodesKeyAndValidatesRev() {
        XCTAssertEqual(AppLogoPolicy.requestPath(key: "release:tasks", rev: "r1"),
                       "/api/apps/logo?key=release%3Atasks&rev=r1")
        XCTAssertEqual(AppLogoPolicy.requestPath(key: "dev:42:notes", rev: nil),
                       "/api/apps/logo?key=dev%3A42%3Anotes")
        // Invalid rev is dropped, never sent.
        XCTAssertEqual(AppLogoPolicy.requestPath(key: "release:tasks", rev: "bad rev&x=1"),
                       "/api/apps/logo?key=release%3Atasks")
        // Invalid keys never produce a request (nothing can be smuggled into the query).
        for bad in ["", "tasks", "release:", "release:../x", "release:a b", "release:UPPER",
                    "release:a&rev=x", "release:a#frag", "dev:0:notes"] {
            XCTAssertNil(AppLogoPolicy.requestPath(key: bad, rev: "r1"), bad)
        }
    }

    func testCacheKeyIncludesKeyAndNormalizedRev() {
        XCTAssertEqual(AppLogoPolicy.cacheKey(key: "release:tasks", rev: "r1"), "release:tasks|r1")
        XCTAssertEqual(AppLogoPolicy.cacheKey(key: "release:tasks", rev: nil), "release:tasks|")
        XCTAssertEqual(AppLogoPolicy.cacheKey(key: "release:tasks", rev: "bad rev"), "release:tasks|")
        XCTAssertNotEqual(AppLogoPolicy.cacheKey(key: "release:tasks", rev: "r1"),
                          AppLogoPolicy.cacheKey(key: "release:tasks", rev: "r2"))
    }

    func testDecodeRejectsGarbageAndOversizedImages() {
        XCTAssertNotNil(AppLogoPolicy.decode(pngData()))
        XCTAssertNil(AppLogoPolicy.decode(Data()))
        XCTAssertNil(AppLogoPolicy.decode(Data("<html>captive portal</html>".utf8)))
        XCTAssertNil(AppLogoPolicy.decode(Data(count: AppLogoPolicy.maxBytes + 1)))
        XCTAssertNil(AppLogoPolicy.decode(pngData(side: 2049)))
    }

    func testBackoffIsBoundedAndEscalates() {
        let seq = (1...7).map { AppLogoBackoff.delay(.transient, consecutiveFailures: $0) }
        XCTAssertEqual(seq, [5, 15, 45, 135, 300, 300, 300])
        XCTAssertEqual(AppLogoBackoff.delay(.transient, consecutiveFailures: 1_000), 300)
        XCTAssertEqual(AppLogoBackoff.delay(.notFound, consecutiveFailures: 1), 600)
        XCTAssertEqual(AppLogoBackoff.delay(.badImage, consecutiveFailures: 3), 600)
        XCTAssertEqual(AppLogoBackoff.delay(.invalidRequest, consecutiveFailures: 1), 600)
        XCTAssertEqual(AppLogoBackoff.delay(.auth, consecutiveFailures: 1), 60)
    }

    func testHttpStatusMapping() {
        let png = ["Content-Type": "image/png"]
        XCTAssertEqual(try HarnessAppLogoSource.interpret(status: 200, headers: png, body: Data([1, 2, 3])), Data([1, 2, 3]))
        XCTAssertEqual(try HarnessAppLogoSource.interpret(status: 200, headers: ["content-type": "IMAGE/PNG"], body: Data([1])), Data([1]))
        let cases: [(Int, [String: String], Data, AppLogoFetchError)] = [
            (200, ["Content-Type": "text/html"], Data([1]), .badImage),
            (200, [:], Data([1]), .badImage),
            (200, png, Data(), .badImage),
            (404, ["Content-Type": "application/json"], Data(#"{"code":"not_found"}"#.utf8), .notFound),
            (400, ["Content-Type": "application/json"], Data(#"{"code":"invalid_input"}"#.utf8), .invalidRequest),
            (401, [:], Data(), .auth),
            (403, [:], Data(), .auth),
            (500, [:], Data(), .transient),
            (502, [:], Data(), .transient),
            (429, [:], Data(), .transient),
        ]
        for (status, headers, body, expected) in cases {
            XCTAssertThrowsError(try HarnessAppLogoSource.interpret(status: status, headers: headers, body: body), "\(status)") {
                XCTAssertEqual($0 as? AppLogoFetchError, expected, "\(status)")
            }
        }
    }

    func testTransportErrorMapping() {
        XCTAssertTrue(HarnessAppLogoSource.map(XgrassError(message: "cancelled", code: "aborted", aborted: true)) is CancellationError)
        XCTAssertEqual(HarnessAppLogoSource.map(XgrassError(message: "no", status: 401)) as? AppLogoFetchError, .auth)
        XCTAssertEqual(HarnessAppLogoSource.map(XgrassError(message: "no", status: 403)) as? AppLogoFetchError, .auth)
        XCTAssertEqual(HarnessAppLogoSource.map(XgrassError(message: "x", status: 404)) as? AppLogoFetchError, .notFound)
        XCTAssertEqual(HarnessAppLogoSource.map(XgrassError(message: "x", network: true)) as? AppLogoFetchError, .transient)
        XCTAssertEqual(HarnessAppLogoSource.map(XgrassError(message: "x", code: "tls_certificate", certificate: true)) as? AppLogoFetchError, .transient)
    }
}

// MARK: - Cache

@MainActor
final class AppLogoCacheTests: XCTestCase {
    func testCountLimitEvictsLeastRecentlyUsed() {
        let cache = AppLogoCache(maxCount: 2, maxCost: 1_000_000)
        cache.insert(testImage(), forKey: "a|1")
        cache.insert(testImage(), forKey: "b|1")
        XCTAssertNotNil(cache.image(forKey: "a|1"))   // a is now most recent
        cache.insert(testImage(), forKey: "c|1")      // evicts b
        XCTAssertNotNil(cache.image(forKey: "a|1"))
        XCTAssertNil(cache.image(forKey: "b|1"))
        XCTAssertNotNil(cache.image(forKey: "c|1"))
        XCTAssertEqual(cache.count, 2)
    }

    func testCostLimitEvictsOldest() {
        let cost = AppLogoPolicy.cost(of: testImage())
        XCTAssertEqual(cost, 8 * 8 * 4)
        let cache = AppLogoCache(maxCount: 100, maxCost: cost * 2 + 1)
        cache.insert(testImage(), forKey: "a|1")
        cache.insert(testImage(), forKey: "b|1")
        cache.insert(testImage(), forKey: "c|1")
        XCTAssertNil(cache.image(forKey: "a|1"))
        XCTAssertNotNil(cache.image(forKey: "b|1"))
        XCTAssertNotNil(cache.image(forKey: "c|1"))
    }

    func testReplacingKeyDoesNotDoubleCount() {
        let cost = AppLogoPolicy.cost(of: testImage())
        let cache = AppLogoCache(maxCount: 10, maxCost: cost * 2)   // room for exactly two
        cache.insert(testImage(), forKey: "a|1")
        cache.insert(testImage(), forKey: "a|1")
        cache.insert(testImage(), forKey: "a|1")
        XCTAssertEqual(cache.count, 1)
        cache.insert(testImage(), forKey: "b|1")
        // If replacements had been double counted, "a|1" would have been evicted by now.
        XCTAssertEqual(cache.count, 2)
        XCTAssertNotNil(cache.image(forKey: "a|1"))
        XCTAssertNotNil(cache.image(forKey: "b|1"))
    }

    func testEntryLargerThanTheWholeBudgetIsNotCached() {
        let cache = AppLogoCache(maxCount: 10, maxCost: 100)   // smaller than one 8×8 image (256 bytes)
        cache.insert(testImage(), forKey: "a|1")
        XCTAssertNil(cache.image(forKey: "a|1"))
        XCTAssertEqual(cache.count, 0)
    }

    func testRemoveAll() {
        let cache = AppLogoCache()
        cache.insert(testImage(), forKey: "a|1")
        cache.removeAll()
        XCTAssertNil(cache.image(forKey: "a|1"))
        XCTAssertEqual(cache.count, 0)
    }
}

// MARK: - Loader behaviour with an injected fake source (no real network)

@MainActor
final class AppLogoLoaderTests: XCTestCase {
    private let key = "release:tasks"

    func testSuccessIsCachedAndNotRefetched() async {
        let source = FakeLogoSource()
        source.enqueue(.success(pngData()))
        let loader = makeLoader(SessionBox(source))
        let first = await loader.load(key: key, rev: "r1")
        XCTAssertNotNil(first)
        XCTAssertNotNil(loader.cachedImage(key: key, rev: "r1"))
        let second = await loader.load(key: key, rev: "r1")
        XCTAssertNotNil(second)
        XCTAssertEqual(source.callCount, 1)
        XCTAssertEqual(source.call(at: 0).key, key)
        XCTAssertEqual(source.call(at: 0).rev, "r1")
        XCTAssertEqual(loader.inflightCount, 0)
    }

    func testNewRevisionIsAFreshCacheEntry() async {
        let source = FakeLogoSource()
        source.enqueue(.success(pngData()))
        source.enqueue(.success(pngData()))
        let loader = makeLoader(SessionBox(source))
        let first = await loader.load(key: key, rev: "r1")
        let second = await loader.load(key: key, rev: "r2")
        XCTAssertNotNil(first)
        XCTAssertNotNil(second)
        XCTAssertEqual(source.callCount, 2)
        XCTAssertEqual(loader.cachedCount, 2)
    }

    func testLoaderEvictsBeyondCountLimit() async {
        let source = FakeLogoSource()
        (0..<3).forEach { _ in source.enqueue(.success(pngData())) }
        let loader = makeLoader(SessionBox(source), maxCount: 2)
        for rev in ["r1", "r2", "r3"] { _ = await loader.load(key: key, rev: rev) }
        XCTAssertEqual(loader.cachedCount, 2)
        XCTAssertNil(loader.cachedImage(key: key, rev: "r1"))
        XCTAssertNotNil(loader.cachedImage(key: key, rev: "r3"))
    }

    func testConcurrentRequestsForSameKeyAreCoalesced() async {
        let source = FakeLogoSource()
        source.hold()
        source.enqueue(.success(pngData()))
        let loader = makeLoader(SessionBox(source))
        let a = Task { await loader.load(key: key, rev: "r1") }
        let b = Task { await loader.load(key: key, rev: "r1") }
        let started = await waitUntil { source.callCount >= 1 }
        XCTAssertTrue(started)
        try? await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertEqual(loader.inflightCount, 1)
        source.releaseAll()
        let (ra, rb) = await (a.value, b.value)
        XCTAssertNotNil(ra)
        XCTAssertNotNil(rb)
        XCTAssertEqual(source.callCount, 1)
        XCTAssertEqual(loader.inflightCount, 0)
    }

    func testTransientFailureBacksOffWithoutRequestStorm() async {
        let source = FakeLogoSource()
        let clock = TestClock()
        source.enqueue(.failure(.transient))
        source.enqueue(.failure(.transient))
        source.enqueue(.success(pngData()))
        let loader = makeLoader(SessionBox(source), clock: clock)
        let first = await loader.load(key: key, rev: "r1")
        XCTAssertNil(first)
        for _ in 0..<10 { _ = await loader.load(key: key, rev: "r1") }   // within the 5s window
        XCTAssertEqual(source.callCount, 1)

        clock.now += 6                                   // first window (5s) elapsed → one retry
        let second = await loader.load(key: key, rev: "r1")
        XCTAssertNil(second)
        XCTAssertEqual(source.callCount, 2)

        clock.now += 6                                   // second window is 15s → still blocked
        let blocked = await loader.load(key: key, rev: "r1")
        XCTAssertNil(blocked)
        XCTAssertEqual(source.callCount, 2)

        clock.now += 10                                  // 16s total ≥ 15s → retry succeeds
        let third = await loader.load(key: key, rev: "r1")
        XCTAssertNotNil(third)
        XCTAssertEqual(source.callCount, 3)
        XCTAssertEqual(loader.trackedFailureCount, 0)    // success clears the failure record
    }

    func testNotFoundAndBadImageUseLongBackoff() async {
        let source = FakeLogoSource()
        let clock = TestClock()
        source.enqueue(.failure(.notFound))
        source.enqueue(.success(Data("not a png".utf8)))
        source.enqueue(.success(pngData()))
        let loader = makeLoader(SessionBox(source), clock: clock)
        let first = await loader.load(key: key, rev: "r1")
        XCTAssertNil(first)
        clock.now += 599
        let blocked = await loader.load(key: key, rev: "r1")
        XCTAssertNil(blocked)
        XCTAssertEqual(source.callCount, 1)
        clock.now += 2
        let decodeFailure = await loader.load(key: key, rev: "r1")   // 200 but undecodable → failure
        XCTAssertNil(decodeFailure)
        XCTAssertEqual(source.callCount, 2)
        XCTAssertNil(loader.cachedImage(key: key, rev: "r1"))
        let blockedAgain = await loader.load(key: key, rev: "r1")
        XCTAssertNil(blockedAgain)
        XCTAssertEqual(source.callCount, 2)
        clock.now += 601
        let recovered = await loader.load(key: key, rev: "r1")
        XCTAssertNotNil(recovered)
    }

    func testInvalidKeyNeverReachesTheNetwork() async {
        let source = FakeLogoSource()
        let loader = makeLoader(SessionBox(source))
        for bad in ["", "bogus", "release:../x"] {
            let result = await loader.load(key: bad, rev: "r1")
            XCTAssertNil(result, bad)
        }
        XCTAssertEqual(source.callCount, 0)
        XCTAssertEqual(loader.trackedFailureCount, 0)
    }

    func testNoSessionIsNotAFailure() async {
        let source = FakeLogoSource()
        source.enqueue(.success(pngData()))
        let box = SessionBox(nil)
        let loader = makeLoader(box)
        let offline = await loader.load(key: key, rev: "r1")
        XCTAssertNil(offline)
        XCTAssertEqual(loader.trackedFailureCount, 0)
        box.source = source
        let online = await loader.load(key: key, rev: "r1")
        XCTAssertNotNil(online)
    }

    func testResetDropsCacheFailuresAndRevisions() async {
        let source = FakeLogoSource()
        source.enqueue(.success(pngData()))
        source.enqueue(.success(pngData()))
        let loader = makeLoader(SessionBox(source))
        loader.updateRevisions([AppSummary(key: key, logo: "r1")], loaded: true)
        _ = await loader.load(key: key, rev: "r1")
        XCTAssertEqual(loader.cachedCount, 1)
        let epoch = loader.epoch
        loader.reset()
        XCTAssertEqual(loader.epoch, epoch + 1)
        XCTAssertEqual(loader.cachedCount, 0)
        XCTAssertTrue(loader.revisions.isEmpty)
        XCTAssertFalse(loader.revisionsKnown)
        let again = await loader.load(key: key, rev: "r1")
        XCTAssertNotNil(again)
        XCTAssertEqual(source.callCount, 2)
    }

    func testResultFromBeforeResetOrNodeSwitchIsDiscarded() async {
        let source = FakeLogoSource()
        source.hold()
        source.enqueue(.success(pngData()))
        let box = SessionBox(source)
        let loader = makeLoader(box)
        let task = Task { await loader.load(key: key, rev: "r1") }
        _ = await waitUntil { source.callCount >= 1 }
        loader.reset()
        source.releaseAll()
        let result = await task.value
        XCTAssertNil(result)
        XCTAssertEqual(loader.cachedCount, 0)

        // Same, but the node changes (generation bump) without an explicit reset.
        source.hold()
        source.enqueue(.success(pngData()))
        let second = Task { await loader.load(key: key, rev: "r1") }
        _ = await waitUntil { source.callCount >= 2 }
        box.generation = 2
        source.releaseAll()
        let switched = await second.value
        XCTAssertNil(switched)
        XCTAssertEqual(loader.cachedCount, 0)
        XCTAssertEqual(loader.trackedFailureCount, 0)
    }

    func testCancelledSoleWaiterCancelsFetchAndRecordsNoFailure() async {
        let source = FakeLogoSource()
        source.hold()
        let loader = makeLoader(SessionBox(source))
        let task = Task { await loader.load(key: key, rev: "r1") }
        _ = await waitUntil { source.callCount >= 1 }
        task.cancel()                                   // view disappeared
        try? await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertEqual(loader.inflightCount, 0)
        source.enqueue(.success(pngData()))
        source.releaseAll()
        let cancelled = await task.value
        XCTAssertNil(cancelled)
        XCTAssertTrue(source.sawCancellation)
        XCTAssertEqual(loader.cachedCount, 0)
        XCTAssertEqual(loader.trackedFailureCount, 0)   // not a failure → no backoff
        source.enqueue(.success(pngData()))
        let retry = await loader.load(key: key, rev: "r1")
        XCTAssertNotNil(retry)
    }

    func testFetchSurvivesWhileAnotherWaiterRemains() async {
        let source = FakeLogoSource()
        source.hold()
        source.enqueue(.success(pngData()))
        let loader = makeLoader(SessionBox(source))
        let a = Task { await loader.load(key: key, rev: "r1") }
        let b = Task { await loader.load(key: key, rev: "r1") }
        _ = await waitUntil { source.callCount >= 1 }
        try? await Task.sleep(nanoseconds: 50_000_000)
        a.cancel()
        try? await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertEqual(loader.inflightCount, 1)
        source.releaseAll()
        let result = await b.value
        _ = await a.value
        XCTAssertNotNil(result)
        XCTAssertFalse(source.sawCancellation)
        XCTAssertEqual(source.callCount, 1)
    }

    func testConcurrentDownloadsAreCapped() async {
        let source = FakeLogoSource()
        source.hold()
        let keys = ["release:a", "release:b", "release:c", "release:d"]
        keys.forEach { _ in source.enqueue(.success(pngData())) }
        let loader = makeLoader(SessionBox(source), maxConcurrent: 2)
        let tasks = keys.map { k in Task { await loader.load(key: k, rev: "r1") } }
        _ = await waitUntil { source.callCount >= 2 }
        try? await Task.sleep(nanoseconds: 80_000_000)
        XCTAssertEqual(source.callCount, 2)             // the other two wait for a slot
        source.releaseAll()
        for task in tasks { let image = await task.value; XCTAssertNotNil(image) }
        XCTAssertEqual(source.callCount, 4)
        XCTAssertEqual(source.maxConcurrent, 2)
    }

    func testRevisionsComeFromTheLoadedAppListOnly() {
        let loader = makeLoader(SessionBox(nil))
        XCTAssertFalse(loader.revisionsKnown)
        loader.updateRevisions([
            AppSummary(key: "release:a", logo: "r1"),
            AppSummary(key: "release:b", logo: nil),
            AppSummary(key: "release:c", logo: "bad rev"),
        ], loaded: true)
        XCTAssertEqual(loader.revision(for: "release:a"), "r1")
        XCTAssertNil(loader.revision(for: "release:b"))   // no logo → emoji fallback
        XCTAssertNil(loader.revision(for: "release:c"))
        XCTAssertNil(loader.revision(for: "release:missing"))
        XCTAssertTrue(loader.revisionsKnown)
    }

    func testRequestRevisionsInvokesHook() {
        let loader = makeLoader(SessionBox(nil))
        var count = 0
        loader.onNeedRevisions = { count += 1 }
        loader.requestRevisions()
        XCTAssertEqual(count, 1)
    }
}

// MARK: - Icon view contract (old call sites stay emoji-only)

@MainActor
final class AppIconCompatibilityTests: XCTestCase {
    func testLegacyInitializerStillWorks() {
        let legacy = AppIconView(icon: "🌐", size: 52)
        XCTAssertNil(legacy.appKey)
        XCTAssertNil(legacy.logo)
        let withLogo = AppIconView(icon: "🌐", appKey: "release:browser", logo: "r1", size: 60)
        XCTAssertEqual(withLogo.appKey, "release:browser")
        XCTAssertEqual(withLogo.logo, "r1")
        XCTAssertEqual(AppIconView.glyph("🌐"), "🌐")
    }
}

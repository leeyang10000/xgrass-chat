import XCTest
@testable import XgrassChat

final class DrawerInteractionPolicyTests: XCTestCase {
    func testDrawerSwipeClaimsFullScreenHorizontalExceptOverflowingScrollers() {
        XCTAssertTrue(DrawerSwipePolicy.isHorizontalIntent(
            translation: CGSize(width: 16, height: 4)))
        XCTAssertFalse(DrawerSwipePolicy.isHorizontalIntent(
            translation: CGSize(width: 4, height: 16)))
        XCTAssertTrue(DrawerSwipePolicy.isHorizontalIntent(
            translation: .zero, velocity: CGSize(width: 400, height: 40)))
        XCTAssertFalse(DrawerSwipePolicy.isHorizontalIntent(
            translation: .zero, velocity: CGSize(width: 40, height: 400)))
        XCTAssertTrue(DrawerSwipePolicy.scrollViewBlocksDrawerSwipe(
            contentWidth: 720, boundsWidth: 320, isScrollEnabled: true),
                      "a table that can scroll sideways must keep the pan")
        XCTAssertFalse(DrawerSwipePolicy.scrollViewBlocksDrawerSwipe(
            contentWidth: 320, boundsWidth: 320, isScrollEnabled: true),
                       "a vertical chat list must not reserve the pan")
        XCTAssertFalse(DrawerSwipePolicy.scrollViewBlocksDrawerSwipe(
            contentWidth: 720, boundsWidth: 320, isScrollEnabled: false))
    }

    func testChatScrimKeepsDrawerOpenWhileKeyboardIsVisible() {
        XCTAssertFalse(DrawerSwipePolicy.chatScrimClosesDrawer(keyboardVisible: true))
        XCTAssertTrue(DrawerSwipePolicy.chatScrimClosesDrawer(keyboardVisible: false))
    }

    func testHorizontalIntentMustBeConfirmedBeforeAnyMovement() {
        var drag = DrawerDragPolicy()
        drag.begin(at: 0)
        XCTAssertFalse(drag.update(translation: CGSize(width: 4, height: 2), width: 280,
                                   visibleProgress: 0))
        XCTAssertFalse(drag.dragging)
        XCTAssertEqual(drag.progress, 0, accuracy: 0.001)

        XCTAssertTrue(drag.update(translation: CGSize(width: 14, height: 2), width: 280,
                                  visibleProgress: 0))
        XCTAssertTrue(drag.dragging)
        XCTAssertEqual(drag.axis, .horizontal)
        XCTAssertEqual(drag.progress, 14.0 / 280.0, accuracy: 0.001)
    }

    func testVerticalGestureNeverMovesOrSettlesDrawer() {
        var drag = DrawerDragPolicy()
        drag.begin(at: 0.2)
        XCTAssertFalse(drag.update(translation: CGSize(width: 2, height: 24), width: 280,
                                   visibleProgress: 0.2))
        XCTAssertEqual(drag.axis, .vertical)
        XCTAssertFalse(drag.dragging)
        XCTAssertEqual(drag.progress, 0.2, accuracy: 0.001)
        XCTAssertNil(drag.settle(translation: CGSize(width: 2, height: 100),
                                 predictedEndTranslation: CGSize(width: 2, height: 400),
                                 width: 280))
        XCTAssertFalse(drag.isActive)
        XCTAssertFalse(drag.dragging)
    }

    func testReverseAndMidAnimationTakeoverUseVisibleProgress() {
        var drag = DrawerDragPolicy()
        drag.begin()
        // The open/close animation is at 75%; confirmation must adopt it.
        XCTAssertTrue(drag.update(translation: CGSize(width: 40, height: 0), width: 200,
                                  visibleProgress: 0.75))
        XCTAssertEqual(drag.progress, 0.95, accuracy: 0.001)
        XCTAssertTrue(drag.update(translation: CGSize(width: -100, height: 0), width: 200))
        XCTAssertEqual(drag.progress, 0.25, accuracy: 0.001)
        XCTAssertEqual(drag.baseProgress, 0.75, accuracy: 0.001)
        // Continuing past the original endpoint clamps instead of jumping.
        XCTAssertTrue(drag.update(translation: CGSize(width: 130, height: 0), width: 200))
        XCTAssertEqual(drag.progress, 1, accuracy: 0.001)
        XCTAssertEqual(drag.cancel(), true)
        XCTAssertFalse(drag.dragging)
        XCTAssertFalse(drag.isActive)
    }

    func testCancelSettlesFromCurrentProgressAndClearsDragging() {
        var drag = DrawerDragPolicy()
        drag.begin(at: 0.2)
        drag.update(translation: CGSize(width: 70, height: 0), width: 200)
        XCTAssertEqual(drag.progress, 0.55, accuracy: 0.001)
        XCTAssertEqual(drag.cancel(), true, "current visible progress is the only settle input")
        XCTAssertFalse(drag.dragging)
        XCTAssertFalse(drag.isActive)

        var low = DrawerDragPolicy()
        low.begin(at: 0.6)
        low.update(translation: CGSize(width: -80, height: 0), width: 200)
        XCTAssertEqual(low.progress, 0.2, accuracy: 0.001)
        XCTAssertEqual(low.cancel(), false)
        XCTAssertFalse(low.dragging)
    }

    func testRapidConsecutiveIncrementsDoNotAccumulateDrift() {
        var drag = DrawerDragPolicy()
        drag.begin(at: 0.25)
        let width: CGFloat = 280
        let translations: [CGFloat] = [12, 45, 120, 260, 400]
        for translation in translations {
            drag.update(translation: CGSize(width: translation, height: 0), width: width)
            let expected = min(1, max(0, 0.25 + translation / width))
            XCTAssertEqual(drag.progress, expected, accuracy: 0.0001)
        }
        let reverse: [CGFloat] = [300, 90, -20]
        for translation in reverse {
            drag.update(translation: CGSize(width: translation, height: 0), width: width)
            let expected = min(1, max(0, 0.25 + translation / width))
            XCTAssertEqual(drag.progress, expected, accuracy: 0.0001)
        }
    }

    func testFlingSettlementUsesBaseProgressAndVelocity() {
        var drag = DrawerDragPolicy()
        drag.begin(at: 1)
        drag.update(translation: CGSize(width: -240, height: 0), width: 280)
        XCTAssertEqual(drag.progress, 40.0 / 280.0, accuracy: 0.001)
        XCTAssertEqual(drag.settle(translation: CGSize(width: -240, height: 0),
                                   predictedEndTranslation: CGSize(width: -1000, height: 0),
                                   width: 280), false)
        XCTAssertFalse(drag.isActive)
    }

    func testDrawerSpringConvergesToTarget() {
        var spring = DrawerSpring(value: 0, velocity: 0, target: 1)
        var settled = false
        for _ in 0..<240 {
            if !spring.step(dt: 1.0 / 60.0) {
                settled = true
                break
            }
        }
        XCTAssertTrue(settled)
        XCTAssertEqual(spring.value, 1, accuracy: 0.0001)
        XCTAssertTrue(DrawerSpring.settled(0.4).isSettled)
    }

    func testDrawerTaskDerivationSharesCountsAndFiltering() {
        let running = TaskCard(taskId: 3, subAgentName: "dev", task: "Build", status: "running")
        let done = TaskCard(taskId: 2, task: "Ship", status: "completed")
        let cached = TaskCard(taskId: 1, task: "Old", status: "pending")
        let derivation = DrawerTaskDerivation.derive(
            pageTasks: [], recentTasks: [running, done], pageTotal: 5, query: "", locale: "zh"
        )
        XCTAssertEqual(derivation.baseTasks.map(\.taskId), [3, 2])
        XCTAssertEqual(derivation.visibleTasks.map(\.taskId), [3, 2])
        XCTAssertEqual(derivation.runningCount, 1)
        XCTAssertEqual(derivation.totalCount, 5)

        let filtered = DrawerTaskDerivation.derive(
            pageTasks: [], recentTasks: [running, done], pageTotal: 5, query: "dev", locale: "zh"
        )
        XCTAssertEqual(filtered.visibleTasks.map(\.taskId), [3])
        XCTAssertEqual(filtered.runningCount, 1)

        let english = DrawerTaskDerivation.derive(
            pageTasks: [], recentTasks: [running, done], pageTotal: 0, query: "completed", locale: "en"
        )
        XCTAssertEqual(english.visibleTasks.map(\.taskId), [2])
        XCTAssertEqual(english.totalCount, 2)

        let paged = DrawerTaskDerivation.derive(
            pageTasks: [cached], recentTasks: [running], pageTotal: 0, query: "", locale: "zh"
        )
        XCTAssertEqual(paged.baseTasks.map(\.taskId), [1], "page tasks replace the recent fallback")
        XCTAssertEqual(paged.runningCount, 1)
    }

    func testDrawerTaskCacheRecomputesOnlyOnRelevantChanges() {
        let cache = DrawerTaskDerivationCache()
        let task = TaskCard(taskId: 1, task: "One", status: "running")
        _ = cache.derivation(pageTasks: [task], recentTasks: [], pageTotal: 1, query: "", locale: "zh")
        XCTAssertEqual(cache.computeCount, 1)
        _ = cache.derivation(pageTasks: [task], recentTasks: [], pageTotal: 1, query: "", locale: "zh")
        XCTAssertEqual(cache.computeCount, 1)
        _ = cache.derivation(pageTasks: [task], recentTasks: [], pageTotal: 1, query: "one", locale: "zh")
        XCTAssertEqual(cache.computeCount, 2)
        _ = cache.derivation(pageTasks: [task], recentTasks: [], pageTotal: 1, query: "one", locale: "en")
        XCTAssertEqual(cache.computeCount, 3)
        var updated = task
        updated.status = "completed"
        _ = cache.derivation(pageTasks: [updated], recentTasks: [], pageTotal: 1, query: "one", locale: "en")
        XCTAssertEqual(cache.computeCount, 4)
    }
}

final class ChatFollowPolicyTests: XCTestCase {
    func testPendingAutoRequestIsInvalidatedByGestureAndStaleTokensAreRejected() {
        var policy = ChatFollowPolicy()
        policy.reset(generation: 7)
        let request = policy.request(.autoFollow, generation: 7, scrollViewScrolling: false)
        XCTAssertEqual(request?.kind, .autoFollow)
        XCTAssertNil(policy.request(.autoFollow, generation: 7, scrollViewScrolling: false),
                     "coalesces while a request is pending")
        policy.userGestureBegan(distance: 10)
        XCTAssertNil(policy.pending)
        XCTAssertFalse(policy.take(request!, scrollViewScrolling: false))
        XCTAssertNil(policy.request(.autoFollow, generation: 7, scrollViewScrolling: false))
        XCTAssertNil(policy.request(.initial, generation: 7, scrollViewScrolling: false))
    }

    func testGenerationChangeAndScrollViewScrollingRejectAutomaticAlignment() {
        var policy = ChatFollowPolicy()
        policy.reset(generation: 1)
        let old = policy.request(.initial, generation: 1, scrollViewScrolling: false)
        XCTAssertNotNil(old)
        policy.reset(generation: 2)
        XCTAssertFalse(policy.take(old!, scrollViewScrolling: false))
        XCTAssertNil(policy.request(.autoFollow, generation: 1, scrollViewScrolling: false))
        XCTAssertNil(policy.request(.autoFollow, generation: 2, scrollViewScrolling: true))
        let fresh = policy.request(.autoFollow, generation: 2, scrollViewScrolling: false)
        XCTAssertNotNil(fresh)
        XCTAssertTrue(policy.take(fresh!, scrollViewScrolling: false))
    }

    func testReadingHistoryDisablesFollowForStreamingAndBusyLikeEvents() {
        var policy = ChatFollowPolicy()
        policy.reset(generation: 3)
        policy.userGestureBegan(distance: 0)
        policy.noteScroll(distance: 140, userScrolling: true)
        XCTAssertFalse(policy.following)
        policy.endUserScroll(distance: 500)
        XCTAssertFalse(policy.following)
        // Repeated automatic triggers (stream deltas, busy, keyboard, image
        // growth, pagination) cannot restore following by themselves.
        XCTAssertNil(policy.request(.autoFollow, generation: 3, scrollViewScrolling: false))
        XCTAssertNil(policy.request(.initial, generation: 3, scrollViewScrolling: false))
        XCTAssertFalse(policy.following)
    }

    func testReleaseInsideNearBottomWithInertiaMovingAwayDoesNotResumeFollow() {
        var policy = ChatFollowPolicy()
        policy.reset(generation: 1)
        policy.userGestureBegan(distance: 10)
        policy.noteScroll(distance: 30, userScrolling: true)
        XCTAssertFalse(policy.following)
        policy.endUserScroll(distance: 30)
        XCTAssertFalse(policy.following)
        policy.noteScroll(distance: 120, userScrolling: true)
        XCTAssertFalse(policy.following)
        policy.endUserScroll(distance: 120)
        XCTAssertFalse(policy.following)
    }

    func testUserReturningToTailRestoresFollow() {
        var policy = ChatFollowPolicy()
        policy.reset(generation: 1)
        policy.userGestureBegan(distance: 200)
        policy.noteScroll(distance: 120, userScrolling: true)
        XCTAssertFalse(policy.following)
        policy.noteScroll(distance: 40, userScrolling: true)
        XCTAssertFalse(policy.following, "follow resumes at gesture end or at the tail")
        policy.endUserScroll(distance: 40)
        XCTAssertTrue(policy.following)
        XCTAssertNotNil(policy.request(.autoFollow, generation: 1, scrollViewScrolling: false))

        policy.userGestureBegan(distance: 100)
        policy.noteScroll(distance: 4, userScrolling: true)
        XCTAssertTrue(policy.following)
        policy.endUserScroll(distance: 4)
        XCTAssertTrue(policy.following)
    }

    func testExplicitBottomCanInterruptWhileOnlyItMayStopScrolling() {
        var policy = ChatFollowPolicy()
        policy.reset(generation: 4)
        policy.userGestureBegan(distance: 300)
        policy.noteScroll(distance: 300, userScrolling: true)
        XCTAssertNil(policy.request(.autoFollow, generation: 4, scrollViewScrolling: true))
        let explicit = policy.request(.explicit, generation: 4, scrollViewScrolling: true)
        XCTAssertEqual(explicit?.kind, .explicit)
        XCTAssertTrue(policy.following)
        XCTAssertTrue(policy.take(explicit!, scrollViewScrolling: true))
        // A new gesture started before the explicit callback runs cancels it.
        let pending = policy.request(.explicit, generation: 4, scrollViewScrolling: true)
        policy.userGestureBegan(distance: 50)
        XCTAssertFalse(policy.take(pending!, scrollViewScrolling: false))
    }

    func testLocalSendRestoresFollowButQueueingIsNotRepresented() {
        var policy = ChatFollowPolicy()
        policy.reset(generation: 1)
        policy.userGestureBegan(distance: 0)
        policy.noteScroll(distance: 200, userScrolling: true)
        policy.endUserScroll(distance: 200)
        XCTAssertFalse(policy.following)
        policy.followForLocalSend()
        XCTAssertTrue(policy.following)
        XCTAssertNotNil(policy.request(.autoFollow, generation: 1, scrollViewScrolling: false))
    }

    func testJumpControlAppearsAfterHalfAViewportOfSlack() {
        XCTAssertEqual(ChatFollowPolicy.showBackViewportFraction, 0.5, accuracy: 0.001)
        XCTAssertFalse(ChatFollowPolicy.shouldShowBack(distance: 200, viewportHeight: 600))
        XCTAssertTrue(ChatFollowPolicy.shouldShowBack(distance: 300, viewportHeight: 600))
        XCTAssertFalse(ChatFollowPolicy.shouldShowBack(distance: 300, viewportHeight: 0))
        XCTAssertTrue(ChatFollowPolicy.nextShowBack(following: false, atBottom: false,
                                                   farFromBottom: false, currentlyShown: true))
        XCTAssertFalse(ChatFollowPolicy.nextShowBack(following: true, atBottom: false,
                                                    farFromBottom: true, currentlyShown: true))
        XCTAssertFalse(ChatFollowPolicy.nextShowBack(following: false, atBottom: true,
                                                    farFromBottom: false, currentlyShown: true))
        XCTAssertEqual(ChatFollowPolicy.visibleViewportHeight(boundsHeight: 800, topInset: 100,
                                                              bottomInset: 140), 560, accuracy: 0.001)
        XCTAssertEqual(ChatFollowPolicy.visibleViewportHeight(boundsHeight: 100, topInset: 80,
                                                              bottomInset: 80), 1, accuracy: 0.001)
        XCTAssertTrue(ChatFollowPolicy.shouldShowBack(
            distance: 280,
            viewportHeight: ChatFollowPolicy.visibleViewportHeight(boundsHeight: 800, topInset: 80,
                                                                   bottomInset: 160)
        ))
    }
}

final class OlderPaginationGuardTests: XCTestCase {
    func testFailureBlocksSameCursorUntilCursorAdvances() {
        var guardState = OlderPaginationGuard()
        guardState.updateZone(true)
        let first = guardState.beginAttempt(cursor: 20)
        XCTAssertTrue(first.allowed)
        XCTAssertFalse(first.retryAfterFailure)
        XCTAssertFalse(guardState.beginAttempt(cursor: 20).allowed, "single request in flight")
        guardState.finishAttempt(currentCursor: 20)
        XCTAssertFalse(guardState.beginAttempt(cursor: 20).allowed,
                       "same failed cursor must not auto-retry in the same zone")
        guardState.noteInFlight(cursor: 20)
        guardState.finishAttempt(currentCursor: 12)
        let next = guardState.beginAttempt(cursor: 12)
        XCTAssertTrue(next.allowed)
        XCTAssertFalse(next.retryAfterFailure)
    }

    func testLeavingAndReenteringPrefetchZoneAllowsOneRetry() {
        var guardState = OlderPaginationGuard()
        guardState.updateZone(true)
        XCTAssertTrue(guardState.beginAttempt(cursor: 20).allowed)
        guardState.finishAttempt(currentCursor: 20)
        XCTAssertFalse(guardState.beginAttempt(cursor: 20).allowed)
        guardState.updateZone(false)
        guardState.updateZone(true)
        let retry = guardState.beginAttempt(cursor: 20)
        XCTAssertTrue(retry.allowed)
        XCTAssertTrue(retry.retryAfterFailure)
        guardState.finishAttempt(currentCursor: 20)
        XCTAssertFalse(guardState.beginAttempt(cursor: 20).allowed)
    }

    func testStalledOrEmptyResponseMarksFailureAndResetClearsState() {
        var guardState = OlderPaginationGuard()
        guardState.updateZone(true)
        guardState.noteInFlight(cursor: 8)
        guardState.finishAttempt(currentCursor: 8)
        XCTAssertEqual(guardState.failedCursor, 8)
        XCTAssertFalse(guardState.beginAttempt(cursor: 8).allowed)
        guardState.reset()
        XCTAssertNil(guardState.failedCursor)
        XCTAssertNil(guardState.inFlightCursor)
        XCTAssertFalse(guardState.inZone)
        guardState.updateZone(true)
        XCTAssertTrue(guardState.beginAttempt(cursor: 8).allowed)
        // A rejected local attempt (e.g. controller guard) must not stick.
        guardState.cancelAttempt()
        XCTAssertNil(guardState.inFlightCursor)
        XCTAssertTrue(guardState.beginAttempt(cursor: 8).allowed)
    }
}

final class TimelineAnchorPolicyTests: XCTestCase {
    func testVisibleAnchorAllowsPartiallyVisibleTopRowWithSignedOffset() {
        let rows: [TimelineAnchorPolicy.RowFrame] = [
            .init(id: "above", minY: -140, maxY: -10),
            .init(id: "partial", minY: -24, maxY: 60),
            .init(id: "second", minY: 60, maxY: 180),
        ]
        let anchor = TimelineAnchorPolicy.selectVisibleAnchor(rows: rows, viewportTop: 0, viewportBottom: 300)
        XCTAssertEqual(anchor, TimelineAnchor(id: "partial", offset: -24))

        let atTop: [TimelineAnchorPolicy.RowFrame] = [
            .init(id: "above", minY: -100, maxY: -2),
            .init(id: "first", minY: 0, maxY: 44),
            .init(id: "second", minY: 44, maxY: 90),
        ]
        XCTAssertEqual(TimelineAnchorPolicy.selectVisibleAnchor(rows: atTop, viewportTop: 0, viewportBottom: 300),
                       TimelineAnchor(id: "first", offset: 0))
        XCTAssertNil(TimelineAnchorPolicy.selectVisibleAnchor(rows: atTop, viewportTop: 400, viewportBottom: 500))
        XCTAssertNil(TimelineAnchorPolicy.selectVisibleAnchor(rows: atTop, viewportTop: 0, viewportBottom: 0))
    }

    func testOnlySameSessionRealPrependQualifies() {
        let index = ["old": 2, "a": 0, "b": 1]
        XCTAssertTrue(TimelineAnchorPolicy.isRealPrepend(oldFirstId: "old", newIndexById: index,
                                                         previousCount: 2, newCount: 3, sameGeneration: true))
        XCTAssertFalse(TimelineAnchorPolicy.isRealPrepend(oldFirstId: "old", newIndexById: index,
                                                          previousCount: 2, newCount: 3, sameGeneration: false))
        XCTAssertFalse(TimelineAnchorPolicy.isRealPrepend(oldFirstId: "missing", newIndexById: index,
                                                          previousCount: 2, newCount: 3, sameGeneration: true))
        XCTAssertFalse(TimelineAnchorPolicy.isRealPrepend(oldFirstId: "a", newIndexById: index,
                                                          previousCount: 3, newCount: 3, sameGeneration: true))
        XCTAssertFalse(TimelineAnchorPolicy.isRealPrepend(oldFirstId: "a", newIndexById: index,
                                                          previousCount: 3, newCount: 4, sameGeneration: true),
                       "first row did not move; a replacement is not a prepend")
    }

    func testSystemPreservedPositionSkipsWriteAndOnlyRemainingDeltaIsCorrected() {
        XCTAssertNil(TimelineAnchorPolicy.correctionDelta(currentOffset: 0, desiredOffset: 0))
        XCTAssertNil(TimelineAnchorPolicy.correctionDelta(currentOffset: -11, desiredOffset: -10.5))
        XCTAssertEqual(TimelineAnchorPolicy.correctionDelta(currentOffset: -10, desiredOffset: -10, tolerance: 1), nil)
        XCTAssertEqual(TimelineAnchorPolicy.correctionDelta(currentOffset: 300, desiredOffset: 0), 300)
        XCTAssertEqual(TimelineAnchorPolicy.correctionDelta(currentOffset: -20, desiredOffset: -26), 6)
    }
}

final class MarkdownBlockCacheTests: XCTestCase {
    override func tearDown() {
        MarkdownBlocks.clearCache()
        super.tearDown()
    }

    func testSettledParseIsCachedAndStreamingPutsAreSkipped() {
        MarkdownBlocks.clearCache()
        let settled = "# Title\n\nHello **world**"
        let first = MarkdownBlocks.parse(settled, cacheable: true)
        XCTAssertEqual(MarkdownBlocks.cachedEntryCount, 1)
        let second = MarkdownBlocks.parse(settled, cacheable: true)
        XCTAssertEqual(first, second)
        XCTAssertEqual(MarkdownBlocks.cachedEntryCount, 1)

        _ = MarkdownBlocks.parse("partial stream", cacheable: false)
        XCTAssertEqual(MarkdownBlocks.cachedEntryCount, 1, "streaming intermediates must not occupy the LRU")
        MarkdownBlocks.clearCache()
        XCTAssertEqual(MarkdownBlocks.cachedEntryCount, 0)
    }
}

final class TimelineTaskRevisionTests: XCTestCase {
    private func event(_ type: String, _ extra: JSONValue = .object([:])) -> ChatEvent {
        var obj: JSONValue = .object(["type": .string(type)])
        for (k, v) in extra.objectValue ?? [:] { obj.set(k, v) }
        return ChatEvent.parse(obj)!
    }

    func testTextDeltasKeepTaskRevisionAndTaskEventsBumpIt() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start"))
        let afterStart = state.taskRevision
        state = ChatReducer.reduce(state, event("text-delta", ["delta": .string("hello")]))
        XCTAssertEqual(state.taskRevision, afterStart)

        state = ChatReducer.reduce(state, event("tool-end", [
            "tool_call_id": .string("t1"), "tool_name": .string("delegate"),
            "details": .object([
                "taskCards": .array([.object([
                    "taskId": .number(7), "task": .string("work"), "status": .string("running"),
                ])]),
            ]),
        ]))
        XCTAssertGreaterThan(state.taskRevision, afterStart)

        let beforeSubagent = state.taskRevision
        state = ChatReducer.reduce(state, event("subagent", [
            "agent": .object(["taskId": .number(7), "name": .string("worker"), "status": .string("completed")]),
        ]))
        XCTAssertGreaterThan(state.taskRevision, beforeSubagent)
    }

    func testHistoryAndPrependBumpTaskRevision() {
        let page: JSONValue = [
            "messages": .array([
                .object(["role": "assistant", "seq": .number(4), "text": .string("new"),
                         "tools": .array([.object([
                             "id": .string("t"), "name": .string("delegate"),
                             "details": .object(["taskCard": .object([
                                 "taskId": .number(9), "task": .string("task"), "status": .string("running"),
                             ])]),
                         ])])]),
            ]),
            "hasMore": true, "beforeSeq": 4,
        ]
        var state = ChatReducer.fromHistory(HistoryPayload.from(page), generation: 1)
        let initialRevision = state.taskRevision
        XCTAssertGreaterThan(initialRevision, 0)
        let older: JSONValue = [
            "messages": .array([
                .object(["role": "assistant", "seq": .number(2), "text": .string("old"),
                         "tools": .array([.object([
                             "id": .string("o"), "name": .string("delegate"),
                             "details": .object(["taskCard": .object([
                                 "taskId": .number(3), "task": .string("older"), "status": .string("completed"),
                             ])]),
                         ])])]),
            ]),
            "hasMore": false, "beforeSeq": 2,
        ]
        state = ChatReducer.prependHistory(state, payload: HistoryPayload.from(older), pageBoundary: 4)
        XCTAssertGreaterThan(state.taskRevision, initialRevision)
        XCTAssertEqual(state.recentTasks.map(\.taskId), [9, 3])
    }
}

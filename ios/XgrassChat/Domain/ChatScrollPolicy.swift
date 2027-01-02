import CoreGraphics
import Foundation

/// Coarse alignment intents for the transcript. Only `.explicit` may interrupt
/// an active scroll gesture; the other two are best-effort and cancellable.
enum TimelineAlignmentKind: Equatable {
    case initial
    case autoFollow
    case explicit
}

struct TimelineAlignmentRequest: Equatable {
    let kind: TimelineAlignmentKind
    let generation: Int64
    let epoch: UInt64
}

/// Deterministic follow/alignment intent state machine used by the timeline
/// coordinator. All high-frequency scroll observations stay in the coordinator;
/// this type only decides whether an automatic alignment is still valid.
struct ChatFollowPolicy: Equatable {
    static let nearBottomThreshold: CGFloat = 80
    static let atBottomThreshold: CGFloat = 8
    static let showBackViewportFraction: CGFloat = 0.5

    static func shouldShowBack(distance: CGFloat, viewportHeight: CGFloat) -> Bool {
        guard viewportHeight > 1 else { return false }
        return distance >= viewportHeight * showBackViewportFraction
    }

    /// Overlay header/composer sit on the scroll view; jump-control distance
    /// should use the readable fold, not the full including-chrome height.
    static func visibleViewportHeight(boundsHeight: CGFloat, topInset: CGFloat,
                                      bottomInset: CGFloat) -> CGFloat {
        max(1, boundsHeight - max(0, topInset) - max(0, bottomInset))
    }

    /// Once shown, keep the jump control until the latest row — not only while idle.
    static func nextShowBack(following: Bool, atBottom: Bool, farFromBottom: Bool,
                             currentlyShown: Bool) -> Bool {
        if following || atBottom { return false }
        return farFromBottom || currentlyShown
    }

    private(set) var following: Bool
    private(set) var userScrolling = false
    private(set) var generation: Int64
    private(set) var epoch: UInt64 = 0
    private(set) var pending: TimelineAlignmentRequest?
    private var lastDistance: CGFloat?
    private(set) var movingAwayFromBottom = false

    init(following: Bool = true, generation: Int64 = 0) {
        self.following = following
        self.generation = generation
    }

    mutating func reset(generation: Int64) {
        self.generation = generation
        following = true
        userScrolling = false
        epoch &+= 1
        pending = nil
        lastDistance = nil
        movingAwayFromBottom = false
    }

    mutating func userGestureBegan(distance: CGFloat) {
        epoch &+= 1
        pending = nil
        userScrolling = true
        lastDistance = max(0, distance)
        movingAwayFromBottom = false
    }

    mutating func noteScroll(distance: CGFloat, userScrolling: Bool) {
        let distance = max(0, distance)
        if let lastDistance {
            if distance > lastDistance + 0.5 { movingAwayFromBottom = true }
            else if distance < lastDistance - 0.5 { movingAwayFromBottom = false }
        }
        lastDistance = distance
        guard userScrolling else { return }
        if distance <= Self.atBottomThreshold {
            following = true
            movingAwayFromBottom = false
        } else if distance > Self.nearBottomThreshold {
            following = false
        } else if movingAwayFromBottom {
            following = false
        }
    }

    mutating func endUserScroll(distance: CGFloat) {
        let distance = max(0, distance)
        lastDistance = distance
        userScrolling = false
        if distance <= Self.atBottomThreshold {
            following = true
        } else if distance <= Self.nearBottomThreshold && !movingAwayFromBottom {
            following = true
        } else if distance > Self.nearBottomThreshold {
            following = false
        }
    }

    mutating func followForLocalSend() {
        following = true
    }

    mutating func request(_ kind: TimelineAlignmentKind, generation: Int64,
                          scrollViewScrolling: Bool) -> TimelineAlignmentRequest? {
        guard generation == self.generation else { return nil }
        if kind == .explicit {
            epoch &+= 1
            following = true
            userScrolling = false
            movingAwayFromBottom = false
            pending = nil
            let request = TimelineAlignmentRequest(kind: .explicit, generation: generation, epoch: epoch)
            pending = request
            return request
        }
        guard following, !userScrolling, !scrollViewScrolling, pending == nil else { return nil }
        let request = TimelineAlignmentRequest(kind: kind, generation: generation, epoch: epoch)
        pending = request
        return request
    }

    mutating func take(_ request: TimelineAlignmentRequest, scrollViewScrolling: Bool) -> Bool {
        guard pending == request, request.generation == generation, request.epoch == epoch else { return false }
        if request.kind != .explicit {
            guard following, !userScrolling, !scrollViewScrolling else {
                pending = nil
                return false
            }
        }
        pending = nil
        return true
    }

    mutating func cancelPending() {
        pending = nil
    }
}

/// Guards older-history pagination so a failed/empty response for the same
/// cursor cannot immediately retry in a loop. Leaving and re-entering the
/// prefetch zone clears the failed cursor and allows one explicit retry.
struct OlderPaginationGuard: Equatable {
    private(set) var inZone = false
    private(set) var inFlightCursor: Int?
    private(set) var failedCursor: Int?
    private(set) var nextAttemptNeedsRetry = false

    mutating func updateZone(_ inside: Bool) {
        if !inZone && inside, failedCursor != nil {
            nextAttemptNeedsRetry = true
            failedCursor = nil
        }
        inZone = inside
    }

    mutating func noteInFlight(cursor: Int) {
        if inFlightCursor == nil { inFlightCursor = cursor }
    }

    mutating func beginAttempt(cursor: Int) -> (allowed: Bool, retryAfterFailure: Bool) {
        guard inFlightCursor == nil, failedCursor != cursor else { return (false, false) }
        inFlightCursor = cursor
        let retry = nextAttemptNeedsRetry
        nextAttemptNeedsRetry = false
        return (true, retry)
    }

    mutating func finishAttempt(currentCursor: Int?) {
        guard let attempted = inFlightCursor else { return }
        inFlightCursor = nil
        if let currentCursor, currentCursor != attempted {
            failedCursor = nil
        } else {
            failedCursor = attempted
        }
    }

    mutating func cancelAttempt() {
        inFlightCursor = nil
    }

    mutating func reset() {
        inZone = false
        inFlightCursor = nil
        failedCursor = nil
        nextAttemptNeedsRetry = false
    }
}

struct TimelineAnchor: Equatable {
    let id: String
    let offset: CGFloat
}

enum TimelineAnchorPolicy {
    struct RowFrame: Equatable {
        let id: String
        let minY: CGFloat
        let maxY: CGFloat
    }

    /// Topmost row that actually intersects the viewport. A row crossing the
    /// top edge keeps its signed (possibly negative) offset.
    static func selectVisibleAnchor(rows: [RowFrame], viewportTop: CGFloat,
                                    viewportBottom: CGFloat) -> TimelineAnchor? {
        guard viewportBottom > viewportTop else { return nil }
        var best: RowFrame?
        for row in rows where row.maxY > viewportTop + 0.5 && row.minY < viewportBottom - 0.5 {
            guard let current = best else { best = row; continue }
            let rowAbove = row.minY <= viewportTop
            let currentAbove = current.minY <= viewportTop
            if rowAbove != currentAbove {
                if rowAbove { best = row }
            } else if rowAbove {
                if row.minY > current.minY { best = row }
            } else if row.minY < current.minY {
                best = row
            }
        }
        guard let best else { return nil }
        return TimelineAnchor(id: best.id, offset: best.minY - viewportTop)
    }

    static func isRealPrepend(oldFirstId: String?, newIndexById: [String: Int],
                              previousCount: Int, newCount: Int, sameGeneration: Bool) -> Bool {
        guard sameGeneration, let oldFirstId, newCount > previousCount,
              let index = newIndexById[oldFirstId], index > 0 else { return false }
        return true
    }

    /// Returns the content-offset delta needed to put the preserved row back at
    /// its desired viewport offset, or nil when the system already kept it.
    static func correctionDelta(currentOffset: CGFloat, desiredOffset: CGFloat,
                                tolerance: CGFloat = 1) -> CGFloat? {
        let delta = currentOffset - desiredOffset
        return abs(delta) <= tolerance ? nil : delta
    }
}

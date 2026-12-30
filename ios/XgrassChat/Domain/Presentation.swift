import Foundation

/// Work-details presentation derived from General settings.
/// Capability table matches Tauri `ui/src/lib/presentation.ts`.
struct PresentationPolicy: Equatable, Sendable {
    var mode: String
    var collapseTiming: String
    var foldedReplies: String
    var foldCompletedTurns: Bool
    var liveProcessDetail: Bool
    var settledReasoningPreview: Bool
    var programCallsOpen: Bool

    var foldNonFinalReplies: Bool { foldedReplies == Presentation.foldedRepliesFinal }

    static let `default` = Presentation.policy()
}

enum Presentation {
    static let viewCompact = "compact"
    static let viewStandard = "standard"
    static let viewDetailed = "detailed"
    static let viewVerbose = "verbose"
    static let collapseCompletion = "completion"
    static let collapseNextInput = "next-input"
    static let foldedRepliesAll = "all"
    static let foldedRepliesFinal = "final"

    static let defaultView = viewCompact
    static let defaultCollapse = collapseCompletion
    static let defaultFoldedReplies = foldedRepliesFinal

    static func normalizeTranscriptView(_ value: String?) -> String {
        switch value {
        case "compact", "standard", "detailed", "verbose": return value!
        case "normal", "expanded": return viewDetailed
        default: return defaultView
        }
    }

    static func normalizeCollapseTiming(_ value: String?) -> String {
        value == collapseNextInput ? collapseNextInput : defaultCollapse
    }

    static func normalizeFoldedReplies(_ value: String?) -> String {
        switch value {
        case foldedRepliesAll, foldedRepliesFinal: return value!
        default: return defaultFoldedReplies
        }
    }

    static func policy(
        mode: String = defaultView,
        collapseTiming: String = defaultCollapse,
        foldedReplies: String = defaultFoldedReplies
    ) -> PresentationPolicy {
        let normalized = normalizeTranscriptView(mode)
        let foldCompleted: Bool
        let liveDetail: Bool
        let settledPreview: Bool
        switch normalized {
        case viewCompact:
            foldCompleted = true; liveDetail = false; settledPreview = false
        case viewStandard, viewDetailed:
            foldCompleted = true; liveDetail = true; settledPreview = true
        case viewVerbose:
            foldCompleted = false; liveDetail = false; settledPreview = true
        default:
            foldCompleted = true; liveDetail = true; settledPreview = true
        }
        return PresentationPolicy(
            mode: normalized,
            collapseTiming: normalizeCollapseTiming(collapseTiming),
            foldedReplies: normalizeFoldedReplies(foldedReplies),
            foldCompletedTurns: foldCompleted,
            liveProcessDetail: liveDetail,
            settledReasoningPreview: settledPreview,
            programCallsOpen: normalized == viewVerbose
        )
    }

    /// History marks an open turn as `interrupted` so a dead reload looks paused.
    /// A still-running task then hydrates that row as live; drop the stale label.
    static func reopenLiveAssistant(_ entry: AssistantEntry) -> AssistantEntry {
        if entry.live && !entry.finalized && entry.stopReason != "interrupted" && entry.stopReason != "aborted" {
            return entry
        }
        var next = entry
        next.live = true
        next.finalized = false
        next.stopReason = "stop"
        return next
    }

    static func defaultProcessExpanded(_ policy: PresentationPolicy, live: Bool, isLatest: Bool) -> Bool {
        if !policy.foldCompletedTurns { return true }
        if live { return true }
        return policy.collapseTiming == collapseNextInput && isLatest
    }

    static func replyParts(text: String, existing: [String] = []) -> [String] {
        if !existing.isEmpty { return existing }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? [] : [text]
    }

    static func mergeReplyParts(_ prev: AssistantEntry, _ incoming: AssistantEntry) -> [String] {
        replyParts(text: prev.text, existing: prev.replyParts)
            + replyParts(text: incoming.text, existing: incoming.replyParts)
    }

    static func visibleReplyText(_ entry: AssistantEntry, policy: PresentationPolicy, processExpanded: Bool) -> String {
        _ = processExpanded
        if !policy.foldNonFinalReplies { return entry.text }
        let running = entry.live && (entry.thinkingRunning || entry.tools.contains { $0.running })
        if running { return "" }
        let parts = entry.replyParts.filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        return parts.count > 1 ? parts.last! : entry.text
    }
}

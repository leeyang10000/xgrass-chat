import Foundation

/// Layered task-preview load, matching Tauri `ui/src/lib/taskPreview.ts`.
///
/// 1. hint — paint task/class fields from the chat card, no network
/// 2. meta — `view=meta` only when there is no hint; never replaces outline
/// 3. outline — `view=outline` replies + process counts, no tool bodies (`full`)
/// 4. turn — `view=turn&seq=` when the user expands a process row
struct PreviewLoadState: Equatable {
    var payload: TaskPreviewPayload? = nil
    var full: Bool = false
}

enum TaskPreview {
    /// Fields the chat cards already have before `/preview` returns.
    /// Summary stays off the hint so the result block waits for outline/live.
    static func hintToPayload(taskId: Int, chat: ChatState) -> TaskPreviewPayload? {
        let card = chat.allTasks.first { $0.taskId == taskId }
            ?? chat.entries.compactMap(\.assistant).flatMap(\.taskCards).first { $0.taskId == taskId }
        let report = chat.entries.compactMap(\.assistant).flatMap(\.taskReports).first { $0.taskId == taskId }
        guard card != nil || report != nil else { return nil }
        return TaskPreviewPayload(
            taskId: taskId,
            taskText: card?.task ?? report?.task ?? "",
            status: card?.status ?? report?.status ?? "",
            subAgentId: card?.subAgentId ?? 0,
            subAgentName: card?.subAgentName ?? report?.subAgentName ?? "",
            classId: card?.classId ?? 0,
            className: card?.className ?? "",
            title: card?.title ?? ""
        )
    }

    static func hintToPayload(_ card: TaskCard) -> TaskPreviewPayload {
        TaskPreviewPayload(taskId: card.taskId, taskText: card.task, status: card.status,
                           subAgentId: card.subAgentId, subAgentName: card.subAgentName,
                           classId: card.classId, className: card.className, title: card.title)
    }

    /// A late metadata response must not replace a complete transcript payload.
    static func applyPreviewResponse(
        _ state: PreviewLoadState,
        incoming: TaskPreviewPayload,
        incomingFull: Bool
    ) -> PreviewLoadState {
        if !incomingFull && state.full { return state }
        return PreviewLoadState(payload: incoming, full: state.full || incomingFull)
    }

    /// Older logs may lack the per-round summary event; keep the trailing
    /// payload fallback visible as one summary-only assistant row.
    static func attachTrailingSummary(_ entries: [ChatEntry], payload: TaskPreviewPayload) -> [ChatEntry] {
        let hasAttached = entries.contains { $0.assistant?.workerSummary != nil }
        guard !hasAttached, let text = payload.summary, !text.isEmpty else { return entries }
        var row = AssistantEntry(
            id: "task-summary-\(payload.taskId)",
            timestamp: Int64(Date().timeIntervalSince1970 * 1000),
            stopReason: "stop",
            live: false,
            finalized: true
        )
        row.presented = mergePresentedFiles([], payload.summaryFiles)
        row.workerSummary = WorkerSummaryCard(
            title: payload.summaryTitle,
            summary: text,
            files: payload.summaryFiles,
            citations: payload.summaryCitations
        )
        return entries + [.assistant(row)]
    }

    /// Live `subagent-summary`: attach to the latest assistant, or start a
    /// summary-only row when the transcript is still empty.
    static func applyWorkerSummary(_ entries: [ChatEntry], summary: WorkerSummaryCard) -> [ChatEntry] {
        if let index = entries.lastIndex(where: { $0.assistant != nil }),
           var assistant = entries[index].assistant {
            var effective = summary
            if effective.citations.isEmpty && !assistant.citations.isEmpty {
                effective = WorkerSummaryCard(title: summary.title, summary: summary.summary,
                                              files: summary.files, citations: assistant.citations)
            }
            assistant.workerSummary = effective
            assistant.presented = mergePresentedFiles(assistant.presented, effective.files)
            var next = entries
            next[index] = .assistant(assistant)
            return next
        }
        var row = AssistantEntry(
            id: "task-summary-live",
            timestamp: Int64(Date().timeIntervalSince1970 * 1000),
            stopReason: "stop",
            live: false,
            finalized: true
        )
        row.presented = mergePresentedFiles([], summary.files)
        row.workerSummary = summary
        return entries + [.assistant(row)]
    }
}

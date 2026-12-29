import Foundation

/// Compact dispatch/report fields used to highlight a task in the reply.
struct TaskMentionRef: Equatable, Sendable {
    var taskId: Int
    var subAgentName: String = ""
    var task: String = ""
    var title: String? = nil
    var status: String = ""
    var subAgentId: Int = 0
    var classId: Int = 0
    var className: String = ""
    var sessionId: String? = nil
}

enum TaskMentionPart: Equatable {
    case text(String)
    case task(TaskMentionRef)
}

/// `任务 #13` / `Task #13`, optional ` · name`, or a bare `#13` that matches a known task.
enum TaskMentions {
    private static let regex = try! NSRegularExpression(
        pattern: #"(?:任务|Task)\s*#(\d+)(?:\s*[·•]\s*[^\s,，。.!！;；:：]+)?|(?<![\w#])#(\d+)\b"#,
        options: [.caseInsensitive]
    )

    static func from(cards: [TaskCard], reports: [TaskReportCard]) -> [TaskMentionRef] {
        var byId: [Int: TaskMentionRef] = [:]
        var order: [Int] = []
        func remember(_ id: Int) {
            if byId[id] == nil { order.append(id) }
        }
        for card in cards {
            remember(card.taskId)
            byId[card.taskId] = TaskMentionRef(
                taskId: card.taskId,
                subAgentName: card.subAgentName,
                task: card.task,
                title: card.title.isEmpty ? nil : card.title,
                status: card.status,
                subAgentId: card.subAgentId,
                classId: card.classId,
                className: card.className,
                sessionId: card.sessionId
            )
        }
        for report in reports {
            remember(report.taskId)
            let previous = byId[report.taskId]
            byId[report.taskId] = TaskMentionRef(
                taskId: report.taskId,
                subAgentName: report.subAgentName.isEmpty ? (previous?.subAgentName ?? "") : report.subAgentName,
                task: report.task.isEmpty ? (previous?.task ?? "") : report.task,
                title: (report.shortTitle?.isEmpty == false ? report.shortTitle : previous?.title),
                status: report.status,
                subAgentId: previous?.subAgentId ?? 0,
                classId: previous?.classId ?? 0,
                className: previous?.className ?? "",
                sessionId: previous?.sessionId
            )
        }
        return order.compactMap { byId[$0] }
    }

    static func split(_ text: String, tasks: [TaskMentionRef]) -> [TaskMentionPart] {
        if text.isEmpty || tasks.isEmpty { return [.text(text)] }
        let byId = Dictionary(uniqueKeysWithValues: tasks.map { ($0.taskId, $0) })
        let ns = text as NSString
        let matches = regex.matches(in: text, range: NSRange(location: 0, length: ns.length))
        var parts: [TaskMentionPart] = []
        var cursor = 0
        for match in matches {
            let idRange = match.range(at: 1).location != NSNotFound ? match.range(at: 1) : match.range(at: 2)
            guard idRange.location != NSNotFound,
                  let id = Int(ns.substring(with: idRange)),
                  let task = byId[id] else { continue }
            if match.range.location > cursor {
                parts.append(.text(ns.substring(with: NSRange(location: cursor, length: match.range.location - cursor))))
            }
            parts.append(.task(task))
            cursor = match.range.location + match.range.length
        }
        if cursor < ns.length {
            parts.append(.text(ns.substring(from: cursor)))
        }
        return parts.isEmpty ? [.text(text)] : parts
    }

    static func mentionedIds(_ text: String, tasks: [TaskMentionRef]) -> Set<Int> {
        var ids = Set<Int>()
        for part in split(text, tasks: tasks) {
            if case .task(let task) = part { ids.insert(task.taskId) }
        }
        return ids
    }

    static func label(_ task: TaskMentionRef, locale: String) -> String {
        let en = locale == "en"
        if !task.subAgentName.isEmpty {
            return en ? "Task #\(task.taskId) · \(task.subAgentName)" : "任务 #\(task.taskId) · \(task.subAgentName)"
        }
        return en ? "Task #\(task.taskId)" : "任务 #\(task.taskId)"
    }

    static func reportFollowOn(_ status: String, locale: String) -> String {
        let en = locale == "en"
        switch status {
        case "failed", "interrupted", "aborted":
            return en ? " was stopped." : " 已被停止。"
        case "completed":
            return en ? " completed." : " 已完成。"
        default:
            return ""
        }
    }
}

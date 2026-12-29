import Foundation

/// Titles, summaries, and counts for process rows. Matches Tauri
/// `toolPresentation` / `processCounts` copy; layout stays in the view layer.
enum ProcessPresentation {
    static func thinkingTitle(running: Bool, locale: String = "zh") -> String {
        if locale == "en" { return running ? "Thinking" : "Thought" }
        return running ? "思考中" : "思考完成"
    }

    static func thinkingPreview(_ text: String, running: Bool) -> String {
        running ? lastLine(text) : firstLine(text)
    }

    static func toolTitle(_ tool: ToolUI, locale: String = "zh") -> String {
        let en = locale == "en"
        let running = tool.running
        switch tool.name {
        case "bash", "powershell", "pwsh", "shell", "exec", "run_command", "terminal":
            return running
                ? (en ? "Running command" : "正在运行命令")
                : (en ? "Run command" : "运行命令")
        case "read", "read_file":
            return running
                ? (en ? "Reading file" : "正在读取文件")
                : (en ? "Read file" : "读取文件")
        case "read_image":
            return running
                ? (en ? "Reading image" : "正在读取图片")
                : (en ? "Read image" : "读取图片")
        case "grep", "glob":
            return running
                ? (en ? "Searching code" : "正在搜索代码")
                : (en ? "Search code" : "搜索代码")
        case "web_fetch":
            return running
                ? (en ? "Fetching page" : "正在访问网页")
                : (en ? "Fetched page" : "已访问网页")
        case "web_search":
            return running
                ? (en ? "Searching web" : "正在搜索网页")
                : (en ? "Searched web" : "已搜索网页")
        case "write", "write_file":
            return writeTitle(tool, running: running, locale: locale)
        case "edit", "edit_file", "apply_patch", "patch":
            return editTitle(tool, running: running, locale: locale)
        case "present", "present_file":
            return running
                ? (en ? "Presenting file" : "正在交付文件")
                : (en ? "Present file" : "交付文件")
        case "ask_user_question":
            return en ? "Question" : "提问"
        case "todo_write", "todo":
            return running
                ? (en ? "Updating todos" : "正在更新清单")
                : (en ? "Update todos" : "更新清单")
        case "exit_plan_mode":
            return running
                ? (en ? "Updating plan" : "正在更新计划")
                : (en ? "Update plan" : "更新计划")
        case "dispatch_task", "send_subagent", "subagent", "job":
            if let title = tool.title, !title.isEmpty { return title }
            return running
                ? (en ? "Coordinating" : "正在协调")
                : (en ? "Subagent" : "子智能体")
        default:
            if let title = tool.title, !title.isEmpty { return title }
            if tool.name.isEmpty { return en ? "Tool" : "工具" }
            return tool.name
        }
    }

    static func toolSummary(_ tool: ToolUI) -> String {
        let args = tool.args
        let path = firstString(args, keys: ["path", "file_path", "filePath", "target"])
        switch tool.name {
        case "bash", "powershell", "pwsh", "shell", "exec", "run_command", "terminal":
            let description = firstString(args, keys: ["description"])
            if !description.isEmpty { return shortText(description) }
            return shortText(firstLine(firstString(args, keys: ["command", "script", "cmd"])))
        case "read", "read_file", "read_image", "present", "present_file":
            return shortText(path)
        case "grep", "glob":
            return shortText(firstString(args, keys: ["pattern", "query"]).isEmpty ? path : firstString(args, keys: ["pattern", "query"]))
        case "web_fetch":
            let url = firstString(args, keys: ["url", "uri"])
            return shortText(url.isEmpty ? firstLine(tool.content) : url)
        case "web_search":
            let query = firstString(args, keys: ["query"])
            return shortText(query.isEmpty ? firstLine(tool.content) : query)
        case "write", "write_file", "edit", "edit_file", "apply_patch", "patch":
            if !path.isEmpty { return shortText((path as NSString).lastPathComponent) }
            return shortText(firstLine(tool.content))
        default:
            if !path.isEmpty { return shortText(path) }
            let fallback = firstString(args, keys: ["command", "query", "pattern", "url", "name", "title"])
            if !fallback.isEmpty { return shortText(firstLine(fallback)) }
            if let title = tool.title, !title.isEmpty, title != tool.name { return shortText(title) }
            return shortText(firstLine(tool.content))
        }
    }

    static func toolSymbol(_ name: String) -> String {
        switch name {
        case "bash", "powershell", "pwsh", "shell", "exec", "run_command", "terminal":
            return "terminal"
        case "read", "read_file", "web_fetch", "web_search":
            return "doc.text"
        case "read_image":
            return "photo"
        case "write", "write_file", "edit", "edit_file", "apply_patch", "patch":
            return "pencil"
        case "present", "present_file", "todo_write", "todo", "schedule_list", "schedule_view":
            return "list.bullet"
        case "ask_user_question":
            return "questionmark.circle"
        case "schedule_create", "schedule_edit", "date":
            return "clock"
        case "dispatch_task", "send_subagent", "subagent", "job", "agent_class", "sub_agent":
            return "clock.arrow.circlepath"
        default:
            return "wrench.and.screwdriver"
        }
    }

    static func thinkingSymbol() -> String { "brain.head.profile" }

    /// Counts when history `processSummary` is missing (live turns, older rows).
    static func counts(thinking: String, tools: [ToolUI], locale: String = "zh") -> String {
        let thoughts = thinking.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? 0 : 1
        var reads = 0, edits = 0, commands = 0, other = 0
        for tool in tools {
            switch tool.name {
            case "read", "read_file", "read_image":
                reads += 1
            case "write", "write_file", "edit", "edit_file", "apply_patch", "patch":
                edits += 1
            case "bash", "powershell", "pwsh", "shell", "exec", "run_command", "terminal":
                commands += 1
            case "", "job":
                break
            default:
                other += 1
            }
        }
        let buckets = ProcessCountBuckets(
            thoughts: thoughts, reads: reads, edits: edits, commands: commands, tools: other)
        return buckets.formatted(locale: locale)
    }

    static func firstLine(_ text: String) -> String {
        if let index = text.firstIndex(of: "\n") {
            return String(text[..<index])
        }
        return text
    }

    static func lastLine(_ text: String) -> String {
        let lines = text.split(whereSeparator: { $0 == "\n" || $0 == "\r" })
        for line in lines.reversed() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if !trimmed.isEmpty { return String(trimmed) }
        }
        return ""
    }

    static func shortText(_ value: String, limit: Int = 80) -> String {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.count <= limit { return trimmed }
        return String(trimmed.prefix(limit))
    }

    private static func firstString(_ args: JSONValue, keys: [String]) -> String {
        for key in keys {
            let value = args.str(key)
            if !value.isEmpty { return value }
        }
        return ""
    }

    private static func writeTitle(_ tool: ToolUI, running: Bool, locale: String) -> String {
        let en = locale == "en"
        let name = fileName(tool)
        if name.isEmpty {
            return running
                ? (en ? "Writing file" : "正在写入文件")
                : (en ? "Write file" : "写入文件")
        }
        return running
            ? (en ? "Writing \(name)" : "正在写入 \(name)")
            : (en ? "Wrote \(name)" : "写入 \(name)")
    }

    private static func editTitle(_ tool: ToolUI, running: Bool, locale: String) -> String {
        let en = locale == "en"
        let name = fileName(tool)
        if name.isEmpty {
            return running
                ? (en ? "Editing file" : "正在修改文件")
                : (en ? "Edit file" : "修改文件")
        }
        return running
            ? (en ? "Editing \(name)" : "正在修改 \(name)")
            : (en ? "Edited \(name)" : "修改 \(name)")
    }

    private static func fileName(_ tool: ToolUI) -> String {
        let path = firstString(tool.args, keys: ["path", "file_path", "filePath", "target"])
        if path.isEmpty { return "" }
        return (path as NSString).lastPathComponent
    }

    static func liveRunningTitle(_ assistant: AssistantEntry, locale: String = "zh") -> String {
        let en = locale == "en"
        if let kind = runningKind(assistant.tools) { return liveLabel(kind, en: en) }
        if assistant.tools.isEmpty { return en ? "Analyzing request" : "正在思考" }
        let title = settledGroupTitle(assistant.tools, en: en)
        return en ? "\(title), thinking about the next step" : "\(title)，正在思考下一步"
    }

    static func runningStatusLabel(_ assistant: AssistantEntry, now: Int64, locale: String = "zh") -> String {
        let duration = TurnMetrics.wallDuration(max(1000, now - assistant.timestamp))
        return "\(liveRunningTitle(assistant, locale: locale)) \(duration) ···"
    }

    private static let kindOrder = [
        "commands", "edit", "write", "present", "read", "readImage", "search",
        "webFetch", "webSearch", "code", "plan", "subagents", "questions", "tools",
    ]

    private static func toolProcessKind(_ name: String) -> String {
        if name == "read" { return "read" }
        if name == "read_image" { return "readImage" }
        if name == "grep" || name == "glob" || name.hasSuffix("_inspect") { return "search" }
        if name == "write" { return "write" }
        if name == "edit" || name == "apply_patch" { return "edit" }
        if name == "present" { return "present" }
        if name == "bash" || name == "powershell" || name == "pwsh" ||
            name == "exec_command" || name == "write_stdin" || name.hasPrefix("terminal_") {
            return "commands"
        }
        if name == "run_code" || name == "cua_run_code" { return "code" }
        if name == "web_search" { return "webSearch" }
        if name == "web_fetch" { return "webFetch" }
        if name == "subagent" || name.hasPrefix("subagent_") || name == "agent_class" ||
            name == "sub_agent" || name == "dispatch_task" || name == "send_subagent" {
            return "subagents"
        }
        if name == "todo_write" || name == "create_goal" || name == "update_goal" || name == "get_goal" {
            return "plan"
        }
        if name == "ask_user_question" || name == "request_user_input" { return "questions" }
        return "tools"
    }

    private static func runningKind(_ tools: [ToolUI]) -> String? {
        var last: String? = nil
        for tool in tools.reversed() where tool.running {
            let kind = toolProcessKind(tool.name)
            if kind == "questions" { return kind }
            if last == nil { last = kind }
        }
        return last
    }

    private static func liveLabel(_ kind: String, en: Bool) -> String {
        switch kind {
        case "read": return en ? "Reading file" : "正在读取"
        case "readImage": return en ? "Reading image" : "正在读取"
        case "write": return en ? "Writing file" : "正在写入"
        case "edit": return en ? "Editing file" : "正在修改"
        case "present": return en ? "Delivering files" : "正在交付"
        case "search": return en ? "Searching code" : "正在搜索"
        case "commands": return en ? "Running command" : "正在运行"
        case "code": return en ? "Running code" : "正在运行"
        case "webSearch": return en ? "Searching web" : "正在搜索"
        case "webFetch": return en ? "Fetching web page" : "正在访问"
        case "plan": return en ? "Updating plan" : "正在更新"
        case "subagents": return en ? "Coordinating subagents" : "正在协调"
        case "questions": return en ? "Waiting for you" : "等待操作"
        default: return en ? "Calling tool" : "正在调用"
        }
    }

    private static func doneLabel(_ kind: String, tools: [ToolUI], en: Bool) -> String {
        if kind != "tools" {
            switch kind {
            case "read": return en ? "Read file" : "已读取文件"
            case "readImage": return en ? "Read image" : "已读取图片"
            case "write": return en ? "Wrote file" : "已写入文件"
            case "edit": return en ? "Edited file" : "修改了文件"
            case "present": return en ? "Delivered files" : "已交付文件"
            case "search": return en ? "Searched code" : "已搜索代码"
            case "commands": return en ? "Ran command" : "执行了命令"
            case "code": return en ? "Ran code" : "运行了代码"
            case "webSearch": return en ? "Searched web" : "已搜索网页"
            case "webFetch": return en ? "Fetched web page" : "已访问网页"
            case "plan": return en ? "Updated plan" : "更新了计划"
            case "subagents": return en ? "Coordinated subagents" : "已协调子智能体"
            case "questions": return en ? "Asked the user" : "向用户提出了问题"
            default: return en ? "Called tool" : "已调用工具"
            }
        }
        let names = Set(tools.filter { toolProcessKind($0.name) == "tools" }.map(\.name))
        if names.count != 1 { return en ? "Called tool" : "已调用工具" }
        let name = names.first ?? ""
        if let title = tools.first(where: { $0.name == name })?.title, !title.isEmpty { return title }
        return name.isEmpty ? (en ? "Called tool" : "已调用工具") : name
    }

    private static func continuation(_ label: String) -> String {
        if label.hasPrefix("已") { return String(label.dropFirst()) }
        guard let first = label.first else { return label }
        return first.lowercased() + label.dropFirst()
    }

    private static func settledGroupTitle(_ tools: [ToolUI], en: Bool) -> String {
        var counts: [String: Int] = [:]
        for tool in tools { counts[toolProcessKind(tool.name), default: 0] += 1 }
        let ranked = counts.sorted {
            if $0.value != $1.value { return $0.value > $1.value }
            return (kindOrder.firstIndex(of: $0.key) ?? 99) < (kindOrder.firstIndex(of: $1.key) ?? 99)
        }
        let labels = ranked.prefix(3).map { doneLabel($0.key, tools: tools, en: en) }
        guard let first = labels.first else { return en ? "Thought" : "思考完成" }
        if labels.count == 1 { return first }
        if labels.count == 2 {
            let second = continuation(labels[1])
            return en ? "\(first) and \(second)" : "\(first)并\(second)"
        }
        let title = ([first] + labels.dropFirst().map(continuation)).joined(separator: en ? ", " : "，")
        if ranked.count > 3 { return en ? "\(title), etc." : "\(title)等" }
        return title
    }
}

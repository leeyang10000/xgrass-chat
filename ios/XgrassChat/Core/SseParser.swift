import Foundation

/// Incremental SSE parser aligned with contracts/v1/sse.json. Handles UTF-8
/// byte chunks split inside code points, CRLF/LF/CR split across chunks,
/// multi-line data, comments/heartbeats and multiline `data:` fields.
struct SseFrame: Equatable, Sendable {
    let event: String
    let data: String
    let id: String
}

final class SseParser {
    private var byteBuffer: [UInt8] = []
    private var lineBuffer = ""
    private var eventName = ""
    private var dataLines: [String] = []
    private var lastId = ""
    private var pendingCR = false

    func push(_ bytes: [UInt8]) -> [SseFrame] {
        guard !bytes.isEmpty else { return [] }
        var frames: [SseFrame] = []
        let merged = byteBuffer + bytes
        byteBuffer = []

        var decoded = ""
        var index = 0
        while index < merged.count {
            let b = merged[index]
            let need: Int
            if b < 0x80 { need = 1 }
            else if b & 0xE0 == 0xC0 { need = 2 }
            else if b & 0xF0 == 0xE0 { need = 3 }
            else if b & 0xF8 == 0xF0 { need = 4 }
            else { need = 1 }
            if index + need > merged.count { break }
            if need == 1 {
                decoded.append(Character(UnicodeScalar(b)))
            } else {
                var ok = true
                for j in 1..<need {
                    if merged[index + j] & 0xC0 != 0x80 { ok = false; break }
                }
                if !ok {
                    decoded.append("\u{FFFD}")
                    index += 1
                    continue
                }
                let slice = Array(merged[index..<(index + need)])
                if let text = String(bytes: slice, encoding: .utf8) {
                    decoded.append(text)
                } else {
                    decoded.append("\u{FFFD}")
                }
            }
            index += need
        }
        if index < merged.count { byteBuffer = Array(merged[index...]) }
        processText(decoded, into: &frames)
        return frames
    }

    func push(_ data: Data) -> [SseFrame] { push([UInt8](data)) }

    func finish() -> [SseFrame] {
        var frames: [SseFrame] = []
        if !byteBuffer.isEmpty {
            if let text = String(bytes: byteBuffer, encoding: .utf8) {
                processText(text, into: &frames)
            }
            byteBuffer = []
        }
        if !lineBuffer.isEmpty {
            handleLine(lineBuffer, into: &frames)
            lineBuffer = ""
        }
        dispatch(&frames)
        return frames
    }

    private func processText(_ text: String, into frames: inout [SseFrame]) {
        // Iterate unicode scalars: Swift `Character` treats CRLF as one
        // grapheme cluster, which would hide line terminators.
        for scalar in text.unicodeScalars {
            if pendingCR {
                pendingCR = false
                if scalar.value == 0x0A { continue }
            }
            switch scalar.value {
            case 0x0A:
                handleLine(lineBuffer, into: &frames)
                lineBuffer = ""
            case 0x0D:
                handleLine(lineBuffer, into: &frames)
                lineBuffer = ""
                pendingCR = true
            default:
                lineBuffer.append(Character(scalar))
            }
        }
    }

    private func handleLine(_ line: String, into frames: inout [SseFrame]) {
        if line.isEmpty { dispatch(&frames); return }
        if line.hasPrefix(":") { return }
        let field: String
        var value: String
        if let colon = line.firstIndex(of: ":") {
            field = String(line[..<colon])
            value = String(line[line.index(after: colon)...])
            if value.hasPrefix(" ") { value.removeFirst() }
        } else {
            field = line
            value = ""
        }
        switch field {
        case "data": dataLines.append(value)
        case "event": eventName = value
        case "id": if !value.contains("\0") { lastId = value }
        default: break
        }
    }

    private func dispatch(_ frames: inout [SseFrame]) {
        if !dataLines.isEmpty {
            frames.append(SseFrame(event: eventName.isEmpty ? "message" : eventName,
                                   data: dataLines.joined(separator: "\n"), id: lastId))
        }
        eventName = ""
        dataLines.removeAll()
    }
}

func parseSseChatEvent(_ frame: SseFrame) -> ChatEvent? {
    if frame.event != "message" && frame.event != "" && frame.event != "chat-event" { return nil }
    guard !frame.data.isEmpty, let value = JSONValue.parse(frame.data) else { return nil }
    return ChatEvent.parse(value)
}

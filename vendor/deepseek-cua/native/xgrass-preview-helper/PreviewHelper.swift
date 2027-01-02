// xgrass CUA live preview helper (macOS 14+).
//
// Captures one CGWindowID with ScreenCaptureKit, scales it to the requested
// long edge, encodes the newest frame as JPEG, and writes length-prefixed
// frames to stdout. Pixels never pass through JSON or the webview IPC: only
// metadata and JPEG bytes travel over this private child-process pipe.
//
// stdout message: [type:u8][length:u32le][payload]
//   type 1 = UTF-8 JSON control/ready/error
//   type 2 = [width:u32le][height:u32le][jpeg bytes]
// stdin command: one JSON object per line: {"method":"resize","maxEdge":360},
//   {"method":"visible","visible":true}, {"method":"quit"}.
// Closing stdin or the target window ends the process.

import CoreGraphics
import Darwin
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

private let stdoutLock = NSLock()

private final class PreviewState: @unchecked Sendable {
    let lock = NSLock()
    var running = true
    var visible = true
    var maxEdge = 360
}

private let state = PreviewState()

private func writeMessage(type: UInt8, payload: Data) {
    stdoutLock.lock()
    defer { stdoutLock.unlock() }
    var header: [UInt8] = [type, 0, 0, 0, 0]
    var length = UInt32(payload.count).littleEndian
    withUnsafeBytes(of: &length) { bytes in
        for index in 0..<4 { header[index + 1] = bytes[index] }
    }
    _ = header.withUnsafeBytes { fwrite($0.baseAddress, 1, 5, stdout) }
    payload.withUnsafeBytes { bytes in
        if let base = bytes.baseAddress, !payload.isEmpty {
            _ = fwrite(base, 1, payload.count, stdout)
        }
    }
    fflush(stdout)
}

private func jsonEscape(_ input: String) -> String {
    var out = ""
    out.reserveCapacity(input.count + 8)
    for scalar in input.unicodeScalars {
        switch scalar {
        case "\"": out += "\\\""
        case "\\": out += "\\\\"
        case "\n": out += "\\n"
        case "\r": out += "\\r"
        case "\t": out += "\\t"
        default:
            if scalar.value < 0x20 {
                out += String(format: "\\u%04x", scalar.value)
            } else {
                out.unicodeScalars.append(scalar)
            }
        }
    }
    return out
}

private func sendJSON(_ json: String) {
    writeMessage(type: 1, payload: Data(json.utf8))
}

private func sendError(code: String, message: String) {
    sendJSON(
        "{\"event\":\"error\",\"code\":\"\(jsonEscape(code))\",\"message\":\"\(jsonEscape(message))\"}"
    )
}

private func writeFrame(width: UInt32, height: UInt32, jpeg: Data) {
    var payload = Data()
    payload.reserveCapacity(8 + jpeg.count)
    var leWidth = width.littleEndian
    var leHeight = height.littleEndian
    withUnsafeBytes(of: &leWidth) { payload.append(contentsOf: $0) }
    withUnsafeBytes(of: &leHeight) { payload.append(contentsOf: $0) }
    payload.append(jpeg)
    writeMessage(type: 2, payload: payload)
}

private func findIntField(_ line: String, name: String, fallback: Int) -> Int {
    let key = "\"\(name)\""
    guard let keyRange = line.range(of: key),
          let colon = line[keyRange.upperBound...].firstIndex(of: ":")
    else { return fallback }
    let rest = line[line.index(after: colon)...].drop { $0 == " " || $0 == "\t" }
    var digits = ""
    for character in rest {
        if character == "-" && digits.isEmpty {
            digits.append(character)
            continue
        }
        guard character.isNumber else { break }
        digits.append(character)
    }
    return Int(digits) ?? fallback
}

private func findBoolField(_ line: String, name: String, fallback: Bool) -> Bool {
    let key = "\"\(name)\""
    guard let keyRange = line.range(of: key),
          let colon = line[keyRange.upperBound...].firstIndex(of: ":")
    else { return fallback }
    let rest = line[line.index(after: colon)...].drop { $0 == " " || $0 == "\t" }
    if rest.hasPrefix("true") { return true }
    if rest.hasPrefix("false") { return false }
    return fallback
}

private func hasMethod(_ line: String, _ method: String) -> Bool {
    line.contains("\"method\":\"\(method)\"") || line.contains("\"method\": \"\(method)\"")
}

private func startCommandReader() {
    DispatchQueue.global(qos: .utility).async {
        while let line = readLine(strippingNewline: true) {
            if hasMethod(line, "quit") {
                state.lock.lock(); state.running = false; state.lock.unlock()
                break
            }
            if hasMethod(line, "resize") {
                let edge = findIntField(line, name: "maxEdge", fallback: 0)
                if (120...1440).contains(edge) {
                    state.lock.lock(); state.maxEdge = edge; state.lock.unlock()
                }
            } else if hasMethod(line, "visible") {
                let next = findBoolField(line, name: "visible", fallback: true)
                state.lock.lock(); state.visible = next; state.lock.unlock()
            }
        }
        state.lock.lock(); state.running = false; state.lock.unlock()
    }
}

private struct WindowMeta {
    var id: CGWindowID
    var pid: pid_t
    var title: String
    var width: Int
    var height: Int
}

private func windowMeta(id: CGWindowID) -> WindowMeta? {
    guard let rows = CGWindowListCopyWindowInfo(.optionIncludingWindow, id) as? [[String: Any]],
          let row = rows.first
    else { return nil }
    let pid = (row[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value ?? 0
    let title = row[kCGWindowName as String] as? String ?? ""
    let bounds = row[kCGWindowBounds as String] as? [String: NSNumber] ?? [:]
    let width = max(1, bounds["Width"]?.intValue ?? 1)
    let height = max(1, bounds["Height"]?.intValue ?? 1)
    return WindowMeta(id: id, pid: pid, title: title, width: width, height: height)
}

private func scaledImage(_ image: CGImage, maxEdge: Int) -> CGImage {
    let width = image.width
    let height = image.height
    let longEdge = max(width, height)
    if longEdge <= maxEdge { return image }
    let scale = Double(maxEdge) / Double(longEdge)
    let outWidth = max(1, Int((Double(width) * scale).rounded()))
    let outHeight = max(1, Int((Double(height) * scale).rounded()))
    let colorSpace = image.colorSpace ?? CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
        data: nil,
        width: outWidth,
        height: outHeight,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
    ) else { return image }
    context.interpolationQuality = .medium
    context.draw(image, in: CGRect(x: 0, y: 0, width: outWidth, height: outHeight))
    return context.makeImage() ?? image
}

private func encodeJPEG(_ image: CGImage, quality: CGFloat) -> Data? {
    let data = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(
        data,
        UTType.jpeg.identifier as CFString,
        1,
        nil
    ) else { return nil }
    let options: [CFString: Any] = [kCGImageDestinationLossyCompressionQuality: quality]
    CGImageDestinationAddImage(destination, image, options as CFDictionary)
    guard CGImageDestinationFinalize(destination) else { return nil }
    return data as Data
}

private enum CaptureFailure: Error, Equatable {
    case missing
    case permission
    case failed(String)
}

private func captureWindow(id: CGWindowID, pid: pid_t) -> Result<CGImage, CaptureFailure> {
    let lock = DispatchSemaphore(value: 0)
    var result: Result<CGImage, CaptureFailure> = .failure(.failed("capture_failed"))
    SCShareableContent.getExcludingDesktopWindows(false, onScreenWindowsOnly: false) { content, error in
        if !CGPreflightScreenCaptureAccess() {
            result = .failure(.permission)
            lock.signal()
            return
        }
        guard let content else {
            result = .failure(.failed(error?.localizedDescription ?? "capture_failed"))
            lock.signal()
            return
        }
        guard let window = content.windows.first(where: { $0.windowID == id }) else {
            result = .failure(.missing)
            lock.signal()
            return
        }
        if pid != 0, let owner = window.owningApplication, owner.processID != pid {
            result = .failure(.missing)
            lock.signal()
            return
        }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let configuration = SCStreamConfiguration()
        let scale = CGFloat(filter.pointPixelScale)
        let width = Int((filter.contentRect.width * scale).rounded(.up))
        let height = Int((filter.contentRect.height * scale).rounded(.up))
        guard width > 0, height > 0 else {
            result = .failure(.failed("invalid_size"))
            lock.signal()
            return
        }
        configuration.width = width
        configuration.height = height
        configuration.showsCursor = false
        if #available(macOS 14.2, *) { configuration.includeChildWindows = false }
        configuration.ignoreShadowsSingleWindow = true
        configuration.ignoreGlobalClipSingleWindow = true
        SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration) { image, error in
            if let image {
                result = .success(image)
            } else {
                result = .failure(.failed(error?.localizedDescription ?? "capture_failed"))
            }
            lock.signal()
        }
    }
    lock.wait()
    return result
}

private func announceReady(_ meta: WindowMeta) {
    sendJSON(
        "{\"event\":\"ready\",\"title\":\"\(jsonEscape(meta.title))\",\"width\":\(meta.width),\"height\":\(meta.height)}"
    )
}

private func isRunning() -> Bool {
    state.lock.lock(); defer { state.lock.unlock() }
    return state.running
}

private func isVisible() -> Bool {
    state.lock.lock(); defer { state.lock.unlock() }
    return state.visible
}

private func currentMaxEdge() -> Int {
    state.lock.lock(); defer { state.lock.unlock() }
    return max(120, min(1440, state.maxEdge))
}

setbuf(stdout, nil)
let arguments = CommandLine.arguments
if arguments.count < 2 {
    sendError(code: "missing-handle", message: "missing window handle")
    exit(2)
}
guard let parsed = UInt32(arguments[1]), parsed > 0 else {
    sendError(code: "window-not-found", message: "The selected window is unavailable.")
    exit(3)
}
let windowID = CGWindowID(parsed)
let fps = arguments.count >= 3 ? max(1, min(15, Int(arguments[2]) ?? 15)) : 15
if arguments.count >= 4, let edge = Int(arguments[3]), (120...1440).contains(edge) {
    state.maxEdge = edge
}

if !CGPreflightScreenCaptureAccess() {
    _ = CGRequestScreenCaptureAccess()
}

guard var meta = windowMeta(id: windowID) else {
    sendError(code: "window-not-found", message: "The selected window is unavailable.")
    exit(3)
}
let ownerPID = meta.pid
startCommandReader()

DispatchQueue.global(qos: .userInitiated).async {
    var current = meta
    announceReady(current)
    let interval = 1.0 / Double(fps)
    var nextFrame = Date()
    var noFrameRounds = 0
    var jpegCount = 0
    let sessionLimit = Date().addingTimeInterval(4)

    loop: while isRunning() {
        guard let live = windowMeta(id: windowID), live.pid == 0 || ownerPID == 0 || live.pid == ownerPID else {
            break
        }
        current = live
        if !isVisible() {
            Thread.sleep(forTimeInterval: 0.03)
            continue
        }
        let now = Date()
        if now < nextFrame {
            Thread.sleep(forTimeInterval: min(0.01, nextFrame.timeIntervalSince(now)))
            continue
        }
        nextFrame = now.addingTimeInterval(interval)
        switch captureWindow(id: windowID, pid: ownerPID) {
        case .success(let image):
            let scaled = scaledImage(image, maxEdge: currentMaxEdge())
            guard let jpeg = encodeJPEG(scaled, quality: 0.62) else { continue }
            jpegCount += 1
            noFrameRounds = 0
            writeFrame(width: UInt32(scaled.width), height: UInt32(scaled.height), jpeg: jpeg)
        case .failure(.permission):
            sendError(code: "permission_denied", message: "Screen Recording permission is required for live preview.")
            Darwin.exit(4)
        case .failure(.missing):
            break loop
        case .failure(.failed(let message)):
            if jpegCount == 0 && Date() > sessionLimit {
                noFrameRounds += 1
                if noFrameRounds >= 2 {
                    sendError(code: "capture-failed", message: message)
                    Darwin.exit(5)
                }
            }
        }
        if jpegCount == 0 && Date() > sessionLimit && noFrameRounds >= 2 {
            sendError(code: "capture-failed", message: "Window capture produced no frames.")
            Darwin.exit(5)
        }
    }
    Darwin.exit(0)
}

CFRunLoopRun()

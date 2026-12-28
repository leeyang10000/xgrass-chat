import Foundation

/// Pure account-device selection used after a successful login/restore load.
/// Matches Android `AccountDeviceSelector`.
enum AccountDeviceDecision: Equatable {
    case connect(ClaimedKey)
    case historyMissing(String)
    case zeroDevices
    case multipleDevices([ClaimedKey])
}

enum AccountDeviceSelector {
    /// Collapse multiple claimed keys for the same harness_id into one device.
    static func dedupe(_ keys: [ClaimedKey]) -> [ClaimedKey] {
        var byHarness: [String: ClaimedKey] = [:]
        var order: [String] = []
        for key in keys {
            let id = key.harnessId.trimmingCharacters(in: .whitespacesAndNewlines)
            if id.isEmpty { continue }
            if let existing = byHarness[id] {
                if rank(key) < rank(existing) { byHarness[id] = key }
            } else {
                byHarness[id] = key
                order.append(id)
            }
        }
        return order.compactMap { byHarness[$0] }
    }

    /// Match web `claimedKeyStatusCopy`: offline/disabled devices stay listed.
    static func statusLabel(_ key: ClaimedKey) -> String {
        let endpoint = key.relayEndpoint?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !endpoint.isEmpty {
            return (key.relayStatus == nil || key.relayStatus == "ready") ? "可连接" : "暂无可用地址"
        }
        switch key.relayStatus {
        case "ready", "connecting": return "连接中"
        case "offline", "revoked", "disabled", "unsupported": return "不在线"
        default: return "暂无可用地址"
        }
    }

    /// Saved history is exact: if its authorization disappeared, never silently
    /// switch (even when only one other device remains). Without history, one
    /// deduped device auto-connects, multiple require choosing, zero guides to
    /// claim/direct.
    static func decide(keys: [ClaimedKey], lastDeviceId: String?) -> AccountDeviceDecision {
        let history = lastDeviceId?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !history.isEmpty {
            if let match = keys.first(where: { $0.harnessId.trimmingCharacters(in: .whitespacesAndNewlines) == history }) {
                return .connect(match)
            }
            return .historyMissing(history)
        }
        let unique = dedupe(keys)
        switch unique.count {
        case 0: return .zeroDevices
        case 1: return .connect(unique[0])
        default: return .multipleDevices(unique)
        }
    }

    private static func rank(_ key: ClaimedKey) -> Int {
        let endpoint = key.relayEndpoint?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !endpoint.isEmpty { return 0 }
        switch key.relayStatus {
        case nil, "ready": return 1
        case "connecting": return 2
        case "disabled", "unsupported": return 3
        default: return 4
        }
    }
}

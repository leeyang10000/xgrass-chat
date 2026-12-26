import Foundation

/// Short-lived Server relay access ticket for one account-claimed device.
/// Tokens stay in memory only, are never persisted/logged, and are renewed
/// single-flight before expiry. `X-Xgrass-Relay-Access` is only attached to
/// requests sent to the verified relay base by `HarnessAPI`.
actor RelayAccess {
    private struct Ticket {
        let id: String
        let token: String
        let renewAt: Date
        let expiresAt: Date
    }

    private let api: ServerAPI
    private let harnessId: String
    private let keyId: String
    private var ticket: Ticket?
    private var inFlight: Task<Ticket, Error>?

    init(api: ServerAPI, harnessId: String, keyId: String) {
        self.api = api
        self.harnessId = harnessId
        self.keyId = keyId
    }

    func ensureToken() async throws -> String {
        if let inFlight {
            return try await inFlight.value.token
        }
        let now = Date()
        if let ticket, ticket.expiresAt > now, now < ticket.renewAt {
            return ticket.token
        }
        let current = ticket
        let api = self.api
        let harnessId = self.harnessId
        let keyId = self.keyId
        let task = Task<Ticket, Error> {
            if let current, current.expiresAt > Date() {
                do {
                    let renewed = try await api.renewRelaySession(id: current.id)
                    return Ticket(id: current.id, token: renewed.accessToken,
                                  renewAt: Self.parseTime(renewed.renewAfter, fallbackSeconds: 4 * 60),
                                  expiresAt: Self.parseTime(renewed.expiresAt, fallbackSeconds: 5 * 60))
                } catch let error as ServerError {
                    if error.status != 401 && error.status != 403 && error.status != 409,
                       current.expiresAt > Date() {
                        // Transient renewal failure: keep using the unexpired
                        // ticket instead of failing the request.
                        return current
                    }
                } catch {
                    if current.expiresAt > Date() { return current }
                }
            }
            do {
                let created = try await api.createRelaySession(harnessId: harnessId, keyId: keyId)
                return Ticket(id: created.id, token: created.accessToken,
                              renewAt: Self.parseTime(created.renewAfter, fallbackSeconds: 4 * 60),
                              expiresAt: Self.parseTime(created.expiresAt, fallbackSeconds: 5 * 60))
            } catch let error as ServerError {
                throw ServerError(message: error.message.isEmpty ? "无法创建中继会话" : error.message,
                                  status: error.status,
                                  code: error.code, network: error.network, source: "relay_ticket",
                                  phase: "ticket_create")
            }
        }
        inFlight = task
        do {
            let next = try await task.value
            inFlight = nil
            ticket = next
            return next.token
        } catch {
            inFlight = nil
            if let server = error as? ServerError,
               server.status == 401 || server.status == 403 || server.status == 409 {
                ticket = nil
            }
            throw error
        }
    }

    /// Best-effort logical release; never blocks disconnect.
    nonisolated func disconnect() {
        Task { await self.releaseTicket() }
    }

    private func releaseTicket() {
        guard let current = ticket else { return }
        ticket = nil
        let api = self.api
        Task { try? await api.endRelaySession(id: current.id) }
    }

    private static func parseTime(_ raw: String?, fallbackSeconds: TimeInterval) -> Date {
        if let raw, !raw.isEmpty {
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            if let date = formatter.date(from: raw) { return date }
            formatter.formatOptions = [.withInternetDateTime]
            if let date = formatter.date(from: raw) { return date }
        }
        return Date().addingTimeInterval(fallbackSeconds)
    }
}

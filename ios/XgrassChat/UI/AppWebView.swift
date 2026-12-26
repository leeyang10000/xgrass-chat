import Foundation
import WebKit

/// UI-owned WebView/cookie operations used by `AppsController`. The controller
/// itself never references a WebView so it stays testable. Only one
/// non-persistent WKWebView is kept for Apps; HTML/SVG previews use a separate
/// scriptless WebView that never shares this data store.
@MainActor
final class AppWebHost: AppViewHost {
    weak var webView: WKWebView?
    let dataStore = WKWebsiteDataStore.nonPersistent()

    func attach(_ view: WKWebView) {
        webView = view
    }

    func destroyCurrentView() {
        if let view = webView {
            view.stopLoading()
            view.loadHTMLString("", baseURL: nil)
            view.navigationDelegate = nil
            view.uiDelegate = nil
            view.configuration.userContentController.removeAllScriptMessageHandlers()
            view.removeFromSuperview()
        }
        webView = nil
    }

    func clearWebStorage(origin: String?) {
        let types = WKWebsiteDataStore.allWebsiteDataTypes()
        dataStore.removeData(ofTypes: types, modifiedSince: .distantPast) {}
        let cookieStore = dataStore.httpCookieStore
        cookieStore.getAllCookies { cookies in
            for cookie in cookies { cookieStore.delete(cookie) }
        }
    }

    func writeCookies(contextURL: String, setCookies: [String]) async -> Bool {
        guard let url = URL(string: contextURL), let host = url.host else { return false }
        var parsed: [HTTPCookie] = []
        for raw in setCookies {
            guard let cookie = Self.cookie(fromSetCookie: raw, host: host, defaultPath: url.path) else { return false }
            parsed.append(cookie)
        }
        for cookie in parsed {
            await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
                dataStore.httpCookieStore.setCookie(cookie) { continuation.resume() }
            }
        }
        return true
    }

    static func cookie(fromSetCookie raw: String, host: String, defaultPath: String) -> HTTPCookie? {
        let parts = raw.split(separator: ";").map { $0.trimmingCharacters(in: .whitespaces) }
        guard let pair = parts.first, let eq = pair.firstIndex(of: "=") else { return nil }
        let name = String(pair[..<eq]).trimmingCharacters(in: .whitespaces)
        let value = String(pair[pair.index(after: eq)...])
        guard !name.isEmpty else { return nil }
        var props: [HTTPCookiePropertyKey: Any] = [
            .name: name, .value: value, .domain: host, .path: defaultPath,
        ]
        for attr in parts.dropFirst() {
            let lower = attr.lowercased()
            if lower.hasPrefix("path=") { props[.path] = String(attr.dropFirst(5)) }
            else if lower.hasPrefix("max-age="), let seconds = Int(attr.dropFirst(8)) {
                props[.expires] = Date().addingTimeInterval(TimeInterval(seconds))
            } else if lower == "secure" { props[.secure] = "TRUE" }
            else if lower == "httponly" { props[HTTPCookiePropertyKey("HttpOnly")] = "TRUE" }
            else if lower.hasPrefix("samesite=") {
                props[HTTPCookiePropertyKey("SameSite")] = String(attr.dropFirst(9))
            }
        }
        return HTTPCookie(properties: props)
    }
}

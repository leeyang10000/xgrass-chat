package com.xgrass.chat.ui.apps

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewDatabase
import com.xgrass.chat.data.AppViewHost
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.util.Collections
import java.util.IdentityHashMap
import kotlin.coroutines.resume

/**
 * Android implementation of the controller's WebView/cookie port. The WebView
 * itself is created and owned by Compose; this class only tracks the current
 * instance for ordered destruction and performs CookieManager/storage work on
 * the main thread.
 *
 * File-preview HTML/SVG uses a separate isolated WebView that is never
 * attached here. Cookie/storage wipe on app close is process-wide; preview
 * pages load from a non-resolvable origin with network blocked, so they do
 * not share node cookies.
 */
class AndroidAppViewHost(private val appContext: Context) : AppViewHost {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var currentWebView: WebView? = null
    private val destroyed = Collections.newSetFromMap(IdentityHashMap<WebView, Boolean>())

    fun attach(webView: WebView) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            currentWebView = webView
        } else {
            mainHandler.post { currentWebView = webView }
        }
    }

    fun detach(webView: WebView) {
        val release: () -> Unit = {
            if (currentWebView === webView) currentWebView = null
            if (destroyed.remove(webView)) {
                // Already destroyed by destroyCurrentView.
            } else {
                runCatching { webView.stopLoading() }
                runCatching { webView.destroy() }
            }
            Unit
        }
        if (Looper.myLooper() == Looper.getMainLooper()) release() else mainHandler.post(release)
    }

    override suspend fun destroyCurrentView() {
        withContext(Dispatchers.Main.immediate) {
            val webView = currentWebView
            currentWebView = null
            if (webView != null) {
                destroyed.add(webView)
                runCatching { webView.stopLoading() }
                runCatching { webView.clearHistory() }
                runCatching { webView.removeAllViews() }
                runCatching { webView.destroy() }
            }
        }
    }

    override suspend fun clearWebStorage(origin: String?) {
        withContext(Dispatchers.Main.immediate) {
            val cookieManager = CookieManager.getInstance()
            removeAllCookiesAwait(cookieManager)
            removeSessionCookiesAwait(cookieManager)
            runCatching { cookieManager.flush() }
            runCatching { WebStorage.getInstance().deleteAllData() }
            runCatching {
                val db = WebViewDatabase.getInstance(appContext)
                @Suppress("DEPRECATION")
                db.clearFormData()
                db.clearHttpAuthUsernamePassword()
            }
            runCatching { WebView.clearClientCertPreferences(null) }
            // Clear WebView HTTP cache (Apps viewer; preview WebViews never network).
            runCatching {
                val probe = WebView(appContext)
                try {
                    probe.clearCache(true)
                } finally {
                    probe.destroy()
                }
            }
        }
    }

    private suspend fun removeAllCookiesAwait(cookieManager: CookieManager) {
        suspendCancellableCoroutine { cont ->
            cookieManager.removeAllCookies { _ ->
                if (cont.isActive) cont.resume(Unit)
            }
        }
    }

    private suspend fun removeSessionCookiesAwait(cookieManager: CookieManager) {
        suspendCancellableCoroutine { cont ->
            cookieManager.removeSessionCookies { _ ->
                if (cont.isActive) cont.resume(Unit)
            }
        }
    }

    override suspend fun writeCookies(contextUrl: String, setCookies: List<String>): Boolean {
        return withContext(Dispatchers.Main.immediate) {
            val cookieManager = CookieManager.getInstance()
            for (cookie in setCookies) {
                val ok = suspendCancellableCoroutine { cont ->
                    cookieManager.setCookie(contextUrl, cookie) { success ->
                        if (cont.isActive) cont.resume(success)
                    }
                }
                if (!ok) return@withContext false
            }
            runCatching { cookieManager.flush() }
            true
        }
    }
}

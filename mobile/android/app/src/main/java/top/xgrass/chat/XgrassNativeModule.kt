package top.xgrass.chat

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebViewDatabase
import androidx.core.content.FileProvider
import com.facebook.react.bridge.ActivityEventListener
import com.facebook.react.bridge.Arguments
import com.facebook.react.bridge.BaseActivityEventListener
import com.facebook.react.bridge.Promise
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.bridge.ReactContextBaseJavaModule
import com.facebook.react.bridge.ReactMethod
import com.facebook.react.bridge.WritableArray
import com.facebook.react.bridge.WritableMap
import com.facebook.react.module.annotations.ReactModule
import com.facebook.react.modules.core.DeviceEventManagerModule
import com.facebook.react.modules.core.PermissionAwareActivity
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

@ReactModule(name = XgrassNativeModule.NAME)
class XgrassNativeModule(reactContext: ReactApplicationContext) :
    ReactContextBaseJavaModule(reactContext) {

    private val appContext = reactContext.applicationContext
    private val prefs = appContext.getSharedPreferences("xgrass_native", android.content.Context.MODE_PRIVATE)
    private val mainHandler = Handler(Looper.getMainLooper())
    private val http = NativeHttp(appContext)
    private val notifications = NativeNotifications(appContext)
    private val pdf = NativePdf(appContext)
    private val discovery = NativeDiscovery(
        context = appContext,
        requestPermission = { permissions, requestCode, onResult ->
            requestPermissionInternal(permissions, requestCode, onResult)
        },
        emit = { payload -> emitMap(EVENT_DISCOVERY, payload) },
    )
    private val voice = NativeVoice(
        context = appContext,
        requestPermission = { permissions, requestCode, onResult ->
            requestPermissionInternal(permissions, requestCode, onResult)
        },
        emit = { payload -> emitMap(EVENT_VOICE, payload) },
    )
    private var pendingPick: Promise? = null

    init {
        instance = this
        reactApplicationContext.addActivityEventListener(object : BaseActivityEventListener() {
            override fun onActivityResult(
                activity: Activity,
                requestCode: Int,
                resultCode: Int,
                data: Intent?,
            ) {
                if (requestCode != REQUEST_PICK_FILE) return
                val pending = pendingPick
                pendingPick = null
                if (pending == null) return
                val uri = if (resultCode == Activity.RESULT_OK) data?.data else null
                if (uri == null) {
                    val result = Arguments.createMap()
                    result.putBoolean("cancelled", true)
                    pending.resolve(result)
                    return
                }
                pending.resolve(readPickedFile(uri))
            }
        })
    }

    override fun getName(): String = NAME

    private fun emitMap(name: String, payload: Map<String, Any?>) {
        val map = Arguments.createMap()
        for ((key, value) in payload) putAny(map, key, value)
        emit(name, map)
    }

    private fun emit(name: String, payload: WritableMap) {
        if (!reactApplicationContext.hasActiveReactInstance()) return
        runCatching {
            reactApplicationContext
                .getJSModule(DeviceEventManagerModule.RCTDeviceEventEmitter::class.java)
                .emit(name, payload)
        }
    }

    private fun putAny(map: WritableMap, key: String, value: Any?) {
        when (value) {
            null -> map.putNull(key)
            is String -> map.putString(key, value)
            is Boolean -> map.putBoolean(key, value)
            is Int -> map.putInt(key, value)
            is Long -> map.putDouble(key, value.toDouble())
            is Float -> map.putDouble(key, value.toDouble())
            is Double -> map.putDouble(key, value)
            is Map<*, *> -> {
                val child = Arguments.createMap()
                for ((k, v) in value) {
                    if (k != null) putAny(child, k.toString(), v)
                }
                map.putMap(key, child)
            }
            is Array<*> -> {
                val arr = Arguments.createArray()
                for (item in value) putAnyArray(arr, item)
                map.putArray(key, arr)
            }
            else -> map.putString(key, value.toString())
        }
    }

    private fun putAnyArray(arr: WritableArray, value: Any?) {
        when (value) {
            null -> arr.pushNull()
            is String -> arr.pushString(value)
            is Boolean -> arr.pushBoolean(value)
            is Int -> arr.pushInt(value)
            is Long -> arr.pushDouble(value.toDouble())
            is Double -> arr.pushDouble(value)
            is Map<*, *> -> {
                val child = Arguments.createMap()
                for ((k, v) in value) {
                    if (k != null) putAny(child, k.toString(), v)
                }
                arr.pushMap(child)
            }
            else -> arr.pushString(value.toString())
        }
    }

    private fun jsonToMap(json: JSONObject): WritableMap {
        val map = Arguments.createMap()
        val keys = json.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            val value = json.opt(key)
            when (value) {
                null, JSONObject.NULL -> map.putNull(key)
                is Boolean -> map.putBoolean(key, value)
                is Int -> map.putInt(key, value)
                is Long -> map.putDouble(key, value.toDouble())
                is Double -> map.putDouble(key, value)
                is String -> map.putString(key, value)
                is JSONObject -> map.putMap(key, jsonToMap(value))
                is JSONArray -> map.putArray(key, jsonToArray(value))
                else -> map.putString(key, value.toString())
            }
        }
        return map
    }

    private fun jsonToArray(array: JSONArray): WritableArray {
        val out = Arguments.createArray()
        for (index in 0 until array.length()) {
            val value = array.opt(index)
            when (value) {
                null, JSONObject.NULL -> out.pushNull()
                is Boolean -> out.pushBoolean(value)
                is Int -> out.pushInt(value)
                is Long -> out.pushDouble(value.toDouble())
                is Double -> out.pushDouble(value)
                is String -> out.pushString(value)
                is JSONObject -> out.pushMap(jsonToMap(value))
                is JSONArray -> out.pushArray(jsonToArray(value))
                else -> out.pushString(value.toString())
            }
        }
        return out
    }

    private fun requestPermissionInternal(
        permissions: Array<String>,
        requestCode: Int,
        onResult: (Boolean) -> Unit,
    ): Boolean {
        val activity = reactApplicationContext.currentActivity
        if (activity !is PermissionAwareActivity) {
            onResult(false)
            return false
        }
        mainHandler.post {
            try {
                activity.requestPermissions(permissions, requestCode) { code, _, grantResults ->
                    if (code != requestCode) {
                        false
                    } else {
                        val granted = grantResults.isNotEmpty() &&
                            grantResults.all { it == PackageManager.PERMISSION_GRANTED }
                        mainHandler.post { onResult(granted) }
                        true
                    }
                }
            } catch (_: Throwable) {
                mainHandler.post { onResult(false) }
            }
        }
        return true
    }

    private fun runBackground(promise: Promise, block: () -> Any?) {
        Thread {
            try {
                val result = block()
                mainHandler.post { promise.resolve(result) }
            } catch (error: Throwable) {
                mainHandler.post {
                    val message = error.message ?: error.javaClass.simpleName
                    promise.reject("E_XGRASS_NATIVE", message, error)
                }
            }
        }.apply {
            isDaemon = true
            start()
        }
    }

    private fun runOnMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else mainHandler.post(block)
    }

    // ------------------------------------------------------------- build info

    @ReactMethod
    fun getBuildInfo(promise: Promise) {
        try {
            val pm = appContext.packageManager
            val packageInfo = pm.getPackageInfo(appContext.packageName, 0)
            val versionName = packageInfo.versionName ?: "0.1.0"
            @Suppress("DEPRECATION")
            val versionCode = if (Build.VERSION.SDK_INT >= 28) {
                packageInfo.longVersionCode
            } else {
                packageInfo.versionCode.toLong()
            }
            val buildType = if (BuildConfig.DEBUG) "debug" else "release"
            val result = Arguments.createMap()
            result.putString("platform", "android")
            result.putString("applicationId", appContext.packageName)
            result.putString("versionName", versionName)
            result.putString("versionCode", versionCode.toString())
            result.putString("buildType", buildType)
            result.putString("serverUrl", BuildConfig.DEFAULT_SERVER_URL)
            result.putString("relayWebOrigin", BuildConfig.RELAY_WEB_ORIGIN)
            result.putString("deviceId", deviceId())
            val token = prefs.getString("remote_push_token", null)
            if (token.isNullOrEmpty()) result.putNull("pushToken") else result.putString("pushToken", token)
            result.putBoolean("hasRemotePush", false)
            val voiceAvailable = runCatching {
                android.speech.SpeechRecognizer.isRecognitionAvailable(appContext)
            }.getOrDefault(false)
            result.putBoolean("hasVoice", voiceAvailable)
            promise.resolve(result)
        } catch (error: Throwable) {
            promise.reject("E_BUILD_INFO", error.message ?: "build info unavailable", error)
        }
    }

    private fun deviceId(): String {
        val existing = prefs.getString("device_id", null)
        if (!existing.isNullOrEmpty()) return existing
        val created = "android-${UUID.randomUUID()}"
        prefs.edit().putString("device_id", created).apply()
        return created
    }

    // ------------------------------------------------------------- transport

    @ReactMethod
    fun httpRequest(requestJson: String, promise: Promise) {
        runBackground(promise) { jsonToMap(http.request(requestJson)) }
    }

    @ReactMethod
    fun cancelHttp(requestId: String) {
        http.cancelHttp(requestId)
    }

    @ReactMethod
    fun openSse(optionsJson: String) {
        try {
            http.openSse(optionsJson) { name, payload -> emitMap(name, payload) }
        } catch (error: Throwable) {
            emitMap(
                EVENT_SSE,
                mapOf(
                    "requestId" to runCatching { JSONObject(optionsJson).optString("requestId") }.getOrDefault(""),
                    "type" to "error",
                    "message" to (error.message ?: "stream_error"),
                    "code" to "stream_error",
                    "network" to false,
                    "certificate" to false,
                ),
            )
        }
    }

    @ReactMethod
    fun cancelSse(requestId: String) {
        http.cancelSse(requestId)
    }

    @ReactMethod
    fun verifyTls(origin: String, pinnedCertPem: String?, allowLoopbackHttp: Boolean, promise: Promise) {
        runBackground(promise) { jsonToMap(http.verifyTls(origin, pinnedCertPem, allowLoopbackHttp)) }
    }

    @ReactMethod
    fun downloadFile(optionsJson: String, promise: Promise) {
        runBackground(promise) { jsonToMap(http.downloadFile(optionsJson)) }
    }

    @ReactMethod
    fun readFileBase64(uri: String, maxBytes: Double, promise: Promise) {
        runBackground(promise) { http.readFileBase64(uri, maxBytes.toLong()) }
    }

    @ReactMethod
    fun writeCacheFile(name: String, base64: String, promise: Promise) {
        runBackground(promise) { http.writeCacheFile(name, base64) }
    }

    @ReactMethod
    fun clearPreviewCache(promise: Promise) {
        runBackground(promise) {
            http.clearPreviewCache()
            null
        }
    }

    // ------------------------------------------------------------- sharing/files

    @ReactMethod
    fun shareFile(path: String, mime: String, title: String, promise: Promise) {
        runOnMain {
            try {
                val file = http.resolveCachePath(path)
                val uri = FileProvider.getUriForFile(appContext, "${appContext.packageName}.fileprovider", file)
                val intent = Intent(Intent.ACTION_SEND).apply {
                    type = mime.ifEmpty { "application/octet-stream" }
                    putExtra(Intent.EXTRA_STREAM, uri)
                    putExtra(Intent.EXTRA_TITLE, title)
                    if (title.isNotEmpty()) putExtra(Intent.EXTRA_SUBJECT, title)
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    clipData = android.content.ClipData.newRawUri(title, uri)
                }
                val chooser = Intent.createChooser(intent, title.ifEmpty { null })
                val activity = reactApplicationContext.currentActivity
                if (activity != null) {
                    activity.startActivity(chooser)
                } else {
                    appContext.startActivity(chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }
                promise.resolve(null)
            } catch (error: Throwable) {
                promise.reject("E_SHARE_FILE", error.message ?: "share failed", error)
            }
        }
    }

    @ReactMethod
    fun shareText(text: String, title: String, promise: Promise) {
        runOnMain {
            try {
                val intent = Intent(Intent.ACTION_SEND).apply {
                    type = "text/plain"
                    putExtra(Intent.EXTRA_TEXT, text)
                    if (title.isNotEmpty()) putExtra(Intent.EXTRA_SUBJECT, title)
                }
                val chooser = Intent.createChooser(intent, title.ifEmpty { null })
                val activity = reactApplicationContext.currentActivity
                if (activity != null) {
                    activity.startActivity(chooser)
                } else {
                    appContext.startActivity(chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }
                promise.resolve(null)
            } catch (error: Throwable) {
                promise.reject("E_SHARE_TEXT", error.message ?: "share failed", error)
            }
        }
    }

    @ReactMethod
    fun copyToClipboard(text: String, promise: Promise) {
        runOnMain {
            try {
                val manager = appContext.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
                manager.setPrimaryClip(android.content.ClipData.newPlainText("Xgrass Chat", text))
                promise.resolve(null)
            } catch (error: Throwable) {
                promise.reject("E_CLIPBOARD", error.message ?: "clipboard unavailable", error)
            }
        }
    }

    private fun readPickedFile(uri: Uri): WritableMap {
        var name = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
        var size: Long? = null
        runCatching {
            appContext.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val nameIndex = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (nameIndex >= 0 && !cursor.isNull(nameIndex)) name = cursor.getString(nameIndex)
                    val sizeIndex = cursor.getColumnIndex(OpenableColumns.SIZE)
                    if (sizeIndex >= 0 && !cursor.isNull(sizeIndex)) size = cursor.getLong(sizeIndex)
                }
            }
        }
        val mime = runCatching { appContext.contentResolver.getType(uri) }.getOrNull()
        return Arguments.createMap().apply {
            putBoolean("cancelled", false)
            putString("name", name)
            putString("uri", uri.toString())
            if (mime != null) putString("mime", mime) else putNull("mime")
            if (size != null) putDouble("size", size!!.toDouble()) else putNull("size")
        }
    }

    @ReactMethod
    fun pickFile(promise: Promise) {
        runOnMain {
            if (pendingPick != null) {
                promise.reject("E_PICK_BUSY", "file picker already open")
                return@runOnMain
            }
            val activity = reactApplicationContext.currentActivity
            if (activity == null) {
                promise.reject("E_NO_ACTIVITY", "activity unavailable")
                return@runOnMain
            }
            try {
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                    putExtra(Intent.EXTRA_ALLOW_MULTIPLE, false)
                }
                pendingPick = promise
                activity.startActivityForResult(intent, REQUEST_PICK_FILE)
            } catch (error: Throwable) {
                pendingPick = null
                promise.reject("E_PICK_FILE", error.message ?: "picker unavailable", error)
            }
        }
    }

    // ------------------------------------------------------------- notifications

    @ReactMethod
    fun getNotificationPermission(promise: Promise) {
        promise.resolve(notifications.permissionStatus())
    }

    @ReactMethod
    fun requestNotificationPermission(promise: Promise) {
        runOnMain {
            if (notifications.hasPermission()) {
                promise.resolve("granted")
                return@runOnMain
            }
            if (Build.VERSION.SDK_INT < 33) {
                promise.resolve(notifications.permissionStatus())
                return@runOnMain
            }
            notifications.markPermissionRequested()
            val settled = AtomicBoolean(false)
            val finish: (String) -> Unit = { result ->
                if (settled.compareAndSet(false, true)) promise.resolve(result)
            }
            val started = requestPermissionInternal(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQUEST_POST_NOTIFICATIONS) { granted ->
                finish(if (granted) "granted" else "denied")
            }
            if (!started) finish("denied")
            mainHandler.postDelayed({ finish(notifications.permissionStatus()) }, 10000)
        }
    }

    @ReactMethod
    fun openNotificationSettings(promise: Promise) {
        runOnMain {
            try {
                notifications.openSettings(reactApplicationContext.currentActivity)
                promise.resolve(null)
            } catch (error: Throwable) {
                promise.reject("E_NOTIFICATION_SETTINGS", error.message ?: "settings unavailable", error)
            }
        }
    }

    @ReactMethod
    fun showLocalNotification(payloadJson: String, promise: Promise) {
        runBackground(promise) {
            notifications.showLocal(payloadJson)
            null
        }
    }

    @ReactMethod
    fun cancelLocalNotification(id: String, promise: Promise) {
        runBackground(promise) {
            notifications.cancelLocal(id)
            null
        }
    }

    @ReactMethod
    fun startForegroundConnection(title: String, body: String, promise: Promise) {
        try {
            XgrassForegroundService.start(appContext, title, body)
            promise.resolve(null)
        } catch (error: Throwable) {
            promise.reject("E_FOREGROUND_SERVICE", error.message ?: "foreground service unavailable", error)
        }
    }

    @ReactMethod
    fun stopForegroundConnection(promise: Promise) {
        XgrassForegroundService.stop(appContext)
        promise.resolve(null)
    }

    @ReactMethod
    fun setRemotePushToken(token: String?, promise: Promise) {
        prefs.edit().apply {
            if (token.isNullOrEmpty()) remove("remote_push_token") else putString("remote_push_token", token)
        }.apply()
        emitMap(EVENT_REMOTE_PUSH_TOKEN, mapOf("token" to token))
        promise.resolve(null)
    }

    // ------------------------------------------------------------- discovery

    @ReactMethod
    fun startDiscovery(promise: Promise) {
        discovery.start()
        promise.resolve(null)
    }

    @ReactMethod
    fun stopDiscovery(promise: Promise) {
        discovery.stop()
        promise.resolve(null)
    }

    // ------------------------------------------------------------- voice

    @ReactMethod
    fun startVoice(promise: Promise) {
        voice.start()
        promise.resolve(null)
    }

    @ReactMethod
    fun stopVoice(promise: Promise) {
        voice.stop()
        promise.resolve(null)
    }

    // ------------------------------------------------------------- PDF

    @ReactMethod
    fun pdfPageCount(path: String, promise: Promise) {
        runBackground(promise) { pdf.pageCount(path) }
    }

    @ReactMethod
    fun pdfPageInfo(path: String, promise: Promise) {
        runBackground(promise) { jsonToMap(pdf.pageInfo(path)) }
    }

    @ReactMethod
    fun pdfRenderPage(path: String, pageIndex: Int, width: Double, promise: Promise) {
        runBackground(promise) { pdf.renderPage(path, pageIndex, width.toInt()) }
    }

    // ------------------------------------------------------------- apps/webview

    @ReactMethod
    fun getAppOpenUrl(appKey: String, promise: Promise) {
        promise.resolve(null)
    }

    @ReactMethod
    fun clearWebViewData(promise: Promise) {
        runOnMain {
            val settled = AtomicBoolean(false)
            val finish = {
                if (settled.compareAndSet(false, true)) promise.resolve(null)
            }
            try {
                val cookieManager = CookieManager.getInstance()
                cookieManager.removeAllCookies {
                    runCatching {
                        cookieManager.flush()
                        WebStorage.getInstance().deleteAllData()
                        WebViewDatabase.getInstance(appContext).clearFormData()
                        WebViewDatabase.getInstance(appContext).clearHttpAuthUsernamePassword()
                    }
                    finish()
                }
                mainHandler.postDelayed({ finish() }, 1500)
            } catch (error: Throwable) {
                promise.reject("E_WEBVIEW_CLEAR", error.message ?: "webview clear failed", error)
            }
        }
    }

    @ReactMethod
    fun setWebViewCookies(url: String, cookiesJson: String, promise: Promise) {
        runOnMain {
            try {
                val parsed = Uri.parse(url)
                if (parsed.scheme != "https" && parsed.scheme != "http") {
                    promise.reject("E_WEBVIEW_COOKIE", "invalid_url")
                    return@runOnMain
                }
                val array = JSONArray(cookiesJson)
                if (array.length() == 0) {
                    promise.resolve(null)
                    return@runOnMain
                }
                val cookies = ArrayList<String>()
                for (i in 0 until array.length()) {
                    var cookie = array.optString(i).trim()
                    if (cookie.startsWith("set-cookie:", ignoreCase = true)) {
                        cookie = cookie.substring("set-cookie:".length).trim()
                    }
                    if (cookie.isEmpty() || cookie.contains('\r') || cookie.contains('\n')) {
                        promise.reject("E_WEBVIEW_COOKIE", "invalid_cookie")
                        return@runOnMain
                    }
                    cookies.add(cookie)
                }
                val cookieManager = CookieManager.getInstance()
                val remaining = AtomicInteger(cookies.size)
                val settled = AtomicBoolean(false)
                val finish = {
                    if (settled.compareAndSet(false, true)) {
                        runCatching { cookieManager.flush() }
                        promise.resolve(null)
                    }
                }
                for (cookie in cookies) {
                    cookieManager.setCookie(url, cookie) {
                        if (remaining.decrementAndGet() <= 0) finish()
                    }
                }
                mainHandler.postDelayed({ finish() }, 2000)
            } catch (error: Throwable) {
                promise.reject("E_WEBVIEW_COOKIE", error.message ?: "cookie write failed", error)
            }
        }
    }

    @ReactMethod
    fun getPendingNotificationTap(promise: Promise) {
        val pending = takePendingTap()
        if (pending == null) {
            promise.resolve(null)
            return
        }
        val map = Arguments.createMap()
        for ((key, value) in pending) map.putString(key, value)
        promise.resolve(map)
    }

    override fun invalidate() {
        runCatching { http.cancelAll() }
        runCatching { discovery.stop() }
        runCatching { voice.destroy() }
        if (instance === this) instance = null
        super.invalidate()
    }

    companion object {
        const val NAME = "XgrassNative"
        const val EVENT_SSE = "XgrassSse"
        const val EVENT_DISCOVERY = "XgrassDiscovery"
        const val EVENT_VOICE = "XgrassVoice"
        const val EVENT_NOTIFICATION_TAP = "XgrassNotificationTap"
        const val EVENT_REMOTE_PUSH_TOKEN = "XgrassRemotePushToken"
        private const val REQUEST_PICK_FILE = 4301
        private const val REQUEST_POST_NOTIFICATIONS = 4303
        private const val MAX_PICK_FILE_BYTES = 20L * 1024L * 1024L

        @Volatile
        private var instance: XgrassNativeModule? = null
        private val pendingTapLock = Any()
        private var pendingTap: Map<String, String>? = null

        @JvmStatic
        fun handleNotificationIntent(intent: Intent?) {
            if (intent == null) return
            val kind = intent.getStringExtra(NativeNotifications.EXTRA_KIND).orEmpty()
            val harnessId = intent.getStringExtra(NativeNotifications.EXTRA_HARNESS_ID).orEmpty()
            val eventId = intent.getStringExtra(NativeNotifications.EXTRA_EVENT_ID).orEmpty()
            if (kind.isEmpty() || harnessId.isEmpty() || eventId.isEmpty()) return
            val payload = mapOf(
                "kind" to kind,
                "harnessId" to harnessId,
                "eventId" to eventId,
            )
            val current = instance
            if (current != null) {
                current.emitTap(payload)
            } else {
                synchronized(pendingTapLock) { pendingTap = payload }
            }
        }

        private fun takePendingTap(): Map<String, String>? = synchronized(pendingTapLock) {
            val value = pendingTap
            pendingTap = null
            value
        }
    }

    private fun emitTap(payload: Map<String, String>) {
        emitMap(EVENT_NOTIFICATION_TAP, payload)
    }
}

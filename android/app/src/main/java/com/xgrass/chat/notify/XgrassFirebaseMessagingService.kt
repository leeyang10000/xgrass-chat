package com.xgrass.chat.notify

import android.app.Service
import android.content.Intent
import android.os.IBinder

/**
 * Optional FCM data-message entry point. Builds without Google services and
 * private credentials keep push_provider = "none"; this service is inert until
 * a Firebase-enabled flavor is configured.
 */
class XgrassFirebaseMessagingService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        stopSelf(startId)
        return START_NOT_STICKY
    }
}

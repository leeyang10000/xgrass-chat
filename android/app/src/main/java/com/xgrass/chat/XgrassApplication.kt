package com.xgrass.chat

import android.app.Application

class XgrassApplication : Application() {
    lateinit var container: AppContainer
        private set

    fun containerOrNull(): AppContainer? = if (::container.isInitialized) container else null

    override fun onCreate() {
        super.onCreate()
        container = AppContainer(this)
    }
}

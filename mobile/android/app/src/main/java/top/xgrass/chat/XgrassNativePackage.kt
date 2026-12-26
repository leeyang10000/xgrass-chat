package top.xgrass.chat

import com.facebook.react.BaseReactPackage
import com.facebook.react.bridge.NativeModule
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.module.model.ReactModuleInfo
import com.facebook.react.module.model.ReactModuleInfoProvider

class XgrassNativePackage : BaseReactPackage() {
    override fun getModule(name: String, reactContext: ReactApplicationContext): NativeModule? =
        if (name == XgrassNativeModule.NAME) XgrassNativeModule(reactContext) else null

    override fun getReactModuleInfoProvider(): ReactModuleInfoProvider =
        ReactModuleInfoProvider {
            mapOf(
                XgrassNativeModule.NAME to ReactModuleInfo(
                    XgrassNativeModule.NAME,
                    XgrassNativeModule::class.java.name,
                    false,
                    false,
                    false,
                    false,
                ),
            )
        }
}

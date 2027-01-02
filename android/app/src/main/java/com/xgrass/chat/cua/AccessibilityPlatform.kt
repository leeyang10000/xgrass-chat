package com.xgrass.chat.cua

/** Delegates to the currently bound XgrassAccessibilityService; denied when unbound. */
object AccessibilityPlatform : ControlPlatform {
    private fun service(): XgrassAccessibilityService? = XgrassAccessibilityService.instance.get()

    override fun accessibilityBound(): Boolean = service()?.accessibilityBound() == true
    override fun foregroundIdentity(): WindowIdentity? = service()?.foregroundIdentity()
    override fun readActiveWindow(): WindowInfo? = service()?.readActiveWindow()
    override fun click(node: WindowNode): Boolean = service()?.click(node) == true
    override fun setText(node: WindowNode, text: String): Boolean = service()?.setText(node, text) == true
    override fun scroll(node: WindowNode?, direction: String): Boolean = service()?.scroll(node, direction) == true
    override fun swipe(direction: String): Boolean = service()?.swipe(direction) == true
    override fun back(): Boolean = service()?.back() == true
    override fun home(): Boolean = service()?.home() == true
    override fun launchPackage(packageName: String): LaunchOutcome =
        service()?.launchPackage(packageName) ?: LaunchOutcome.FAILED
    override fun launchableApps(): List<AppEntry> = service()?.launchableApps().orEmpty()
    override fun apiLevel(): Int = service()?.apiLevel() ?: android.os.Build.VERSION.SDK_INT
    override fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean): WindowFrame? =
        service()?.takeWindowFrame(windowId, isCancelled)
}

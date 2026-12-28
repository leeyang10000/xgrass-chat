import { createRoot } from "react-dom/client";
import "./fonts.css";
import "./screenshot.css";
import { LocaleProvider } from "./lib/locale";
import { ScreenshotOverlay } from "./components/screenshot-overlay";
import { transport } from "./transport";

// Screenshot overlay runs in its own WebView; packaged builds suppress the
// native right-click menu here too (dev/web keep it for debugging).
if (transport.isTauri && import.meta.env.PROD) {
  window.addEventListener(
    "contextmenu",
    (event) => {
      event.preventDefault();
    },
    true,
  );
}

// Windows blits the frozen desktop onto the window before showing it, so the
// page must not paint an opaque backdrop over it. The flag comes from the
// window's init script, set before this module runs.
if (
  (window as unknown as { __XGRASS_SCREENSHOT_NATIVE?: boolean })
    .__XGRASS_SCREENSHOT_NATIVE
) {
  document.documentElement.classList.add("ss-native");
}

// Deliberately no StrictMode / ThemeProvider / router: this page only exists to
// paint a frozen frame and collect one crop, and it must stay cheap to boot.
createRoot(document.getElementById("root")!).render(
  <LocaleProvider>
    <ScreenshotOverlay />
  </LocaleProvider>,
);

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { applyChatFontSize, detectChatFontSize } from "./lib/chatFont";
import { wheelCanScrollFrom } from "./lib/useFollowScroll";
import { LocaleProvider } from "./lib/locale";
import { ThemeProvider } from "./lib/theme";
import { ToastHost } from "./lib/toast";
import { transport } from "./transport";
import { registerWebPwa } from "./pwa";
import "./fonts.css";
import "./markdown/tokens.css";
import "./styles.css";

applyChatFontSize(detectChatFontSize());

// Only the desktop shell mirrors the native window radius; the web build must
// keep its square viewport.
if (transport.isTauri) document.documentElement.classList.add("tauri");

// WKWebView rubber-bands the whole page when a nested scroller is already at
// its edge. CSS overscroll-behavior is ignored here, so leftover wheel deltas
// have to be cancelled or the transparent under-page flashes through.
if (transport.isTauri) {
  document.addEventListener(
    "wheel",
    (event) => {
      if (event.ctrlKey || event.defaultPrevented) return;
      if (Math.abs(event.deltaY) < Math.abs(event.deltaX)) return;
      if (wheelCanScrollFrom(event.target, document.documentElement, event.deltaY)) {
        return;
      }
      event.preventDefault();
    },
    { passive: false },
  );
}

// Packaged Tauri releases never expose the WebView default right-click menu
// (Reload / Inspect). Keep it in `tauri dev` and the web build for debugging.
if (transport.isTauri && import.meta.env.PROD) {
  window.addEventListener(
    "contextmenu",
    (event) => {
      event.preventDefault();
    },
    true,
  );
}

// If an app tab falls back to this document, AppPane will retry on load.
// Mounting App here would start a second login flow inside the tab.
if (window.frameElement?.classList.contains("app-pane-frame")) {
  document.getElementById("xg-splash")?.remove();
} else {
  void registerWebPwa({
    isTauri: transport.isTauri,
    isProd: import.meta.env.PROD,
    serviceWorker: navigator.serviceWorker,
  });

  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <ThemeProvider>
        <LocaleProvider>
          <App />
          <ToastHost />
        </LocaleProvider>
      </ThemeProvider>
    </StrictMode>,
  );
}

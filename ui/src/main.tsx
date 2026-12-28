import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { applyChatFontSize, detectChatFontSize } from "./lib/chatFont";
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

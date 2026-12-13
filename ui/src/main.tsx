import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { applyChatFontSize, detectChatFontSize } from "./lib/chatFont";
import { LocaleProvider } from "./lib/locale";
import { ThemeProvider } from "./lib/theme";
import { transport } from "./transport";
import "@xterm/xterm/css/xterm.css";
import "./markdown/tokens.css";
import "./styles.css";

applyChatFontSize(detectChatFontSize());

// Only the desktop shell mirrors the native window radius; the web build must
// keep its square viewport.
if (transport.isTauri) document.documentElement.classList.add("tauri");

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ThemeProvider>
      <LocaleProvider>
        <App />
      </LocaleProvider>
    </ThemeProvider>
  </StrictMode>,
);

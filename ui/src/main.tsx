import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { applyChatFontSize, detectChatFontSize } from "./lib/chatFont";
import { LocaleProvider } from "./lib/locale";
import { ThemeProvider } from "./lib/theme";
import "@xterm/xterm/css/xterm.css";
import "./markdown/tokens.css";
import "./styles.css";

applyChatFontSize(detectChatFontSize());

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ThemeProvider>
      <LocaleProvider>
        <App />
      </LocaleProvider>
    </ThemeProvider>
  </StrictMode>,
);

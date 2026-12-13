import { createRoot } from "react-dom/client";
import "./screenshot.css";
import { LocaleProvider } from "./lib/locale";
import { ScreenshotOverlay } from "./components/screenshot-overlay";

// Deliberately no StrictMode / ThemeProvider / router: this page only exists to
// paint a frozen frame and collect one crop, and it must stay cheap to boot.
createRoot(document.getElementById("root")!).render(
  <LocaleProvider>
    <ScreenshotOverlay />
  </LocaleProvider>,
);

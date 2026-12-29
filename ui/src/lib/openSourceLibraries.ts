export type OpenSourceLibrary = {
  name: string;
  url: string;
  license: string;
};

/** Well-known third-party software shipped with the desktop client. */
export const OPEN_SOURCE_LIBRARIES: OpenSourceLibrary[] = [
  ["Tauri", "https://github.com/tauri-apps/tauri", "MIT / Apache-2.0 License"],
  ["React", "https://react.dev", "MIT License"],
  ["Vite", "https://vite.dev", "MIT License"],
  ["Lucide", "https://lucide.dev", "ISC License"],
  ["KaTeX", "https://katex.org", "MIT License"],
  ["Shiki", "https://shiki.style", "MIT License"],
  ["PDF.js", "https://mozilla.github.io/pdf.js/", "Apache-2.0 License"],
  ["xterm.js", "https://github.com/xtermjs/xterm.js", "MIT License"],
  ["Tokio", "https://tokio.rs", "MIT License"],
  ["SQLite", "https://www.sqlite.org", "Public Domain"],
  ["DeepSeek Harness", "https://github.com/deepseek-ai/deepseek-harness", "MIT License"],
].map(([name, url, license]) => ({ name, url, license }));

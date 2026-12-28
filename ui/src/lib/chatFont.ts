/** Transcript font size. The chrome stores it on this device; Appearance also writes it to the node so built-in apps can follow. */
export const CHAT_FONT_SIZES = [12, 13, 14, 15, 16, 18] as const;

export type ChatFontSize = (typeof CHAT_FONT_SIZES)[number];

export const DEFAULT_CHAT_FONT_SIZE: ChatFontSize = 13;

const CHAT_FONT_KEY = "xgrass.chatFontSize";

export function normalizeChatFontSize(value: unknown): ChatFontSize {
  const size =
    typeof value === "number" ? value : Number(String(value ?? "").trim());
  return CHAT_FONT_SIZES.includes(size as ChatFontSize)
    ? (size as ChatFontSize)
    : DEFAULT_CHAT_FONT_SIZE;
}

/** Read the persisted size, tolerating unavailable storage. */
export function detectChatFontSize(): ChatFontSize {
  try {
    return normalizeChatFontSize(localStorage.getItem(CHAT_FONT_KEY));
  } catch {
    return DEFAULT_CHAT_FONT_SIZE;
  }
}

// Transcript density changes independently of the surrounding window controls.
const CHAT_METRICS: Record<ChatFontSize, { code: number; padding: string }> = {
  12: { code: 10, padding: "8px 12px" },
  13: { code: 12, padding: "10px 14px" },
  14: { code: 12, padding: "10px 14px" },
  15: { code: 13, padding: "11px 15px" },
  16: { code: 13, padding: "12px 16px" },
  18: { code: 14, padding: "13px 18px" },
};

export function applyChatFontSize(size: ChatFontSize) {
  const { code, padding } = CHAT_METRICS[size];
  const { style } = document.documentElement;
  style.setProperty("--chat-font-size", `${size}px`);
  style.setProperty("--chat-line-height", `${Math.round(size * 20 / 13)}px`);
  style.setProperty("--chat-code-size", `${code}px`);
  style.setProperty("--bubble-padding", padding);
}

/** Apply and remember the choice on this device. */
export function saveChatFontSize(value: unknown): ChatFontSize {
  const size = normalizeChatFontSize(value);
  applyChatFontSize(size);
  try {
    localStorage.setItem(CHAT_FONT_KEY, String(size));
  } catch {
    // Storage can be unavailable in private modes.
  }
  return size;
}

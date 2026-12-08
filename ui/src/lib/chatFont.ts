/** Transcript font size: local storage keeps the switch instant, the database
 * is the durable copy (same contract as theme and locale). */
export const CHAT_FONT_SIZES = [12, 13, 14, 15, 16, 18] as const;

export type ChatFontSize = (typeof CHAT_FONT_SIZES)[number];

export const DEFAULT_CHAT_FONT_SIZE: ChatFontSize = 14;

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

/** Put the size on the root so only the transcript rules can read it. */
export function applyChatFontSize(size: ChatFontSize) {
  document.documentElement.style.setProperty("--chat-font-size", `${size}px`);
}

/** Apply and remember the choice locally, then let the caller persist it. */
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

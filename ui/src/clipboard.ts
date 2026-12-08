/**
 * Write text to the clipboard, preferring the async Clipboard API and falling
 * back to `execCommand('copy')` where it is missing or refused. The boolean
 * result lets a copy control show success feedback only after a real write.
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Fallthrough to the selection-based copy for webviews without
    // clipboard permission.
  }
  // Selecting the fallback textarea moves focus; restore it so keyboard users
  // stay on the copy control.
  const focused = document.activeElement;
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.left = "-9999px";
  area.style.opacity = "0";
  try {
    document.body.append(area);
    area.select();
    return document.execCommand("copy");
  } catch {
    return false;
  } finally {
    area.remove();
    if (focused instanceof HTMLElement) focused.focus({ preventScroll: true });
  }
}

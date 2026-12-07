export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    // Fallthrough to the selection-based copy for webviews without
    // clipboard permission.
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.append(area);
  area.select();
  try {
    document.execCommand("copy");
  } catch {
    // Copy is best-effort; nothing else announces the outcome.
  }
  area.remove();
}

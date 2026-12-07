export async function copyText(text: string, toast: (message: string) => void): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast("已复制");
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
    toast("已复制");
  } catch {
    toast("复制失败");
  }
  area.remove();
}

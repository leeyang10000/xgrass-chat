(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  root.ShareI18n = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var en = {
    title: "Share",
    "files.title": "Files",
    "files.search": "Search files",
    "files.searchPlaceholder": "Search files",
    "files.clearSearch": "Clear search",
    "files.upload": "Upload",
    "files.emptyTitle": "No files yet",
    "files.emptyHint": "Upload a file so every client on this node can open it.",
    "files.noMatches": "No matching files",
    "files.download": "Download {name}",
    "files.delete": "Delete {name}",
    "files.confirmDelete": "Delete {name} from this node? Other clients will lose it too.",
    "files.confirm": "Delete",
    "files.cancel": "Cancel",
    "files.drop": "Drop files here",
    "pad.title": "Shared pad",
    "pad.label": "Shared notepad",
    "pad.placeholder": "Write here. Anyone connected to this node sees the same text.",
    "nav.files": "Files",
    "nav.pad": "Pad",
    "live.live": "Live",
    "live.connecting": "Connecting",
    "live.reconnecting": "Reconnecting",
    "live.stale": "Offline",
    "foot.files": "{count} files",
    "foot.saved": "Saved",
    "foot.saving": "Saving…",
    "error.load": "Could not load Share.",
    "error.save": "Could not save the pad.",
    "error.upload": "Could not upload the file.",
    "error.delete": "Could not delete the file.",
    "error.retry": "Retry",
  };

  var zh = {
    title: "共享",
    "files.title": "文件",
    "files.search": "搜索文件",
    "files.searchPlaceholder": "搜索文件",
    "files.clearSearch": "清除搜索",
    "files.upload": "上传",
    "files.emptyTitle": "还没有文件",
    "files.emptyHint": "上传后，连到本节点的所有客户端都能打开。",
    "files.noMatches": "没有匹配的文件",
    "files.download": "下载 {name}",
    "files.delete": "删除 {name}",
    "files.confirmDelete": "从本节点删除 {name}？其他客户端也会失去这份文件。",
    "files.confirm": "删除",
    "files.cancel": "取消",
    "files.drop": "把文件拖到这里",
    "pad.title": "共享编辑框",
    "pad.label": "共享编辑框",
    "pad.placeholder": "写在这里。连到本节点的任何人看到同一段文字。",
    "nav.files": "文件",
    "nav.pad": "编辑框",
    "live.live": "实时",
    "live.connecting": "连接中",
    "live.reconnecting": "重连中",
    "live.stale": "离线",
    "foot.files": "{count} 个文件",
    "foot.saved": "已保存",
    "foot.saving": "保存中…",
    "error.load": "无法加载共享。",
    "error.save": "无法保存编辑框。",
    "error.upload": "无法上传文件。",
    "error.delete": "无法删除文件。",
    "error.retry": "重试",
  };

  function t(lang, key, params) {
    var dict = lang === "zh" ? zh : en;
    var text = Object.prototype.hasOwnProperty.call(dict, key) ? dict[key]
      : Object.prototype.hasOwnProperty.call(en, key) ? en[key] : key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.split("{" + name + "}").join(String(params[name]));
      });
    }
    return text;
  }

  return { en: en, zh: zh, t: t };
});

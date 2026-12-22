import type { NodeLanStatus } from "./serverClient.ts";

export type NodeLanSummary =
  | "unavailable"
  | "managed_by_cli"
  | "listening"
  | "tls_missing"
  | "error"
  | "off";

/** Pure status summary shared by the Auth LAN switch and its tests. */
export function nodeLanSummary(status: NodeLanStatus | null): NodeLanSummary {
  if (!status) return "unavailable";
  if (status.managed_by_cli) return "managed_by_cli";
  if (status.listening) return "listening";
  if (!status.tls_ready) return "tls_missing";
  if (status.error) return "error";
  return "off";
}

export function nodeLanSummaryLabel(summary: NodeLanSummary, zh: boolean): string {
  switch (summary) {
    case "managed_by_cli":
      return zh ? "启动参数管理中" : "Managed by startup flags";
    case "listening":
      return zh ? "已在局域网可发现" : "Discoverable on LAN";
    case "tls_missing":
      return zh ? "缺少证书无法开启" : "Missing certificate; cannot enable";
    case "error":
      return zh ? "启动失败" : "Failed to start";
    case "unavailable":
      return zh ? "暂无法获取局域网状态" : "LAN status unavailable";
    default:
      return zh ? "未开启" : "Off";
  }
}

import { HarnessError } from "./harnessClient.ts";
import { ServerClientError } from "./serverClient.ts";

export function errText(error: unknown): string {
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error ?? "");
}

/** True for the loopback LAN relay's 403 when the origin has no pinned cert. */
export function isLanProxyPinMiss(error: HarnessError): boolean {
  if (error.status !== 403) return false;
  if (error.code === "lan_unpinned") return true;
  const message = error.message || "";
  return (
    /LAN origin is not pinned/i.test(message) ||
    (/lan[- ]proxy/i.test(message) && /pin/i.test(message)) ||
    /证书未信任|证书未固定|未\s*pin/i.test(message)
  );
}

function needsClientInstallation(error: HarnessError): boolean {
  const message = error.message || "";
  return (
    /client_id/i.test(message) ||
    /trusted client installation/i.test(message) ||
    /sign in again to register/i.test(message)
  );
}

/** Human-readable reason for a 403, keeping distinct node/relay failure codes. */
export function describeForbiddenError(error: HarnessError): string {
  if (error.code === "forbidden_origin") {
    return "Origin 不被节点或中继允许（403）";
  }
  if (isLanProxyPinMiss(error)) {
    return "局域网证书未信任（403）：请重新固定该节点证书";
  }
  if (needsClientInstallation(error)) {
    return "请重新登录以登记客户端安装（403）";
  }
  if (error.code === "remote_denied") {
    const message = error.message || "";
    if (/not allowed for this account|remote access is not allowed/i.test(message)) {
      return "当前账号未被允许远程访问（403）";
    }
    if (/disabled on the harness/i.test(message)) {
      return "该设备未开启远程访问（403）";
    }
    if (/no bound owner/i.test(message)) {
      return "该设备尚未绑定账号（403）";
    }
    if (/no relay allocation|not in the relay pilot/i.test(message)) {
      return "该设备尚未分配中继（403）";
    }
    if (/not allowed for the harness owner/i.test(message)) {
      return "设备所有者未被允许开启中继（403）";
    }
    if (/shared access is not allowed/i.test(message)) {
      return "跨账号共享访问未被允许（403）";
    }
    if (/not available to this account|not claimed by this account/i.test(message)) {
      return "当前账号没有这台设备的授权密钥（403）";
    }
    return "远程访问被拒绝（403）";
  }
  return "该凭据权限不足（403），没有访问此接口的权限";
}

/**
 * LAN transport failures that may fall back to the same device's relay:
 * unpinned lan-proxy, forbidden origin, TLS/certificate or network failures.
 * Credential 401 and node credential-type 403 (code `forbidden`) stay terminal.
 */
export function isLanRelayFallbackError(error: unknown): boolean {
  if (!(error instanceof HarnessError)) return false;
  if (error.status === 401) return false;
  if (error.network) return true;
  if (
    error.code === "network_error" ||
    error.code === "timeout" ||
    error.code === "tls_certificate" ||
    error.code === "response_read_failed"
  ) {
    return true;
  }
  if (error.status === 403) {
    if (error.code === "forbidden_origin") return true;
    if (isLanProxyPinMiss(error)) return true;
    return false;
  }
  return error.status === 495;
}

export function describeConnectError(error: unknown): string {
  if (error instanceof HarnessError) {
    if (error.status === 401) return "Key 无效或已撤销（401）";
    if (error.status === 403) return describeForbiddenError(error);
    if (error.code === "identity_mismatch") {
      return "节点身份不匹配：已拒绝连接，不会静默切换节点";
    }
    if (error.code === "protocol_mismatch") {
      return "节点协议版本不兼容，请升级另一侧";
    }
    if (error.code === "tls_certificate") {
      return `节点 TLS 证书不受信任：${error.message}`;
    }
    if (error.code === "timeout") return "连接节点超时，请检查网络后重试";
    if (error.network) {
      if (/failed to fetch/i.test(error.message)) {
        return `无法连接节点（公网域名未解析、证书未签发或跨域被拦截）：${error.message}`;
      }
      return `无法连接节点（地址不可达或网络被拦截）：${error.message}`;
    }
    return error.message || "连接失败";
  }
  return errText(error) || "连接失败";
}

export function describeServerError(error: unknown): string {
  if (error instanceof ServerClientError) {
    if (error.code === "invite_required") return "请输入邀请码";
    if (error.code === "invite_invalid") return "邀请码无效";
    if (error.code === "invite_expired") return "邀请码已过期";
    if (error.code === "invite_exhausted") return "邀请码使用次数已用完";
    if (error.code === "invite_revoked") return "邀请码已被撤销";
    if (error.code === "email_taken") return "该邮箱已注册";
    if (error.code === "account_disabled") return "账号已被禁用";
    if (error.code === "invalid_credentials") return "邮箱或密码不正确";
    if (error.code === "invalid_email") return "邮箱格式不正确";
    if (error.code === "invalid_password") return "密码至少需要 8 个字符";
    if (error.status === 401) return "登录会话无效或已过期，请重新登录";
    if (error.status === 429) return "请求过于频繁，请稍后再试";
    if (error.network) return `无法连接 Server：${error.message}`;
    return error.message;
  }
  return errText(error);
}

export function sidetrackError(error: unknown): string {
  if (error instanceof HarnessError) return describeConnectError(error);
  if (error instanceof ServerClientError) return describeServerError(error);
  return errText(error) || "连接失败";
}
